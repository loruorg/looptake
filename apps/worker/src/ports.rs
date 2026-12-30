//! What a consumer is allowed to ask of the world outside it.
//!
//! The database is behind ports so tests can produce failure sequencing (a reclaim after a crash,
//! a lost lease, a repeated refund) that a real Postgres cannot. [`crate::postgres::PgStore`] and
//! [`crate::memory::MemoryStore`] enforce the same preconditions; a permissive double hides bugs.
//! Ports are worker-shaped: one call per question a consumer asks. See [`TargetClaim`].

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use looptake_agent::{Suggestion, UsedAngle};
use looptake_core::{
    AccountId, AssetId, AutomationId, AutomationStatus, BrandContext, Cadence, ContentId, Format,
    GenerationId, InfluencerId, JobId, Platform, PostId, PostStatus, Ratio, RenderStatus,
    SafetyRule, TeamId, Trend, TrendKind, VideoId, VideoStatus, WorkspaceId,
};
use looptake_db::JobStatus;
use looptake_db::assets::Probe;
use looptake_db::content::{Content, MediaAsset};
use looptake_db::creations::Creation;
use looptake_db::enums::AssetKind;
use looptake_db::generations::NewGeneration;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::posts::PostTarget;
use looptake_db::trends::NewObservation;
use looptake_providers::{AccountCredentials, ApiKey, Insights, ProviderResult, PublishHandle};
use uuid::Uuid;

use crate::error::WorkerResult;

// -------------------------------------------------------------------------------------------
// The queue
// -------------------------------------------------------------------------------------------

/// Claim, keep, finish and give back a job.
///
/// A thin port over `looptake_db::jobs` (the `security definer` functions in `0019`). A trait so
/// tests can make [`Self::heartbeat`] answer `false`.
#[async_trait]
pub trait JobQueue: Send + Sync + fmt::Debug {
    /// Take one job, leasing it for `lease`.
    ///
    /// `None` means the queue is empty, which is the common case and must stay cheap.
    async fn claim(
        &self,
        worker_id: &str,
        lease: Duration,
        kinds: Option<&[String]>,
    ) -> WorkerResult<Option<Job>>;

    /// Extend the lease on a job this worker still holds.
    ///
    /// `false` means another worker owns the job: stop and do not write a result.
    async fn heartbeat(&self, id: JobId, worker_id: &str, lease: Duration) -> WorkerResult<bool>;

    /// Mark a job done. `false` means the lease was lost before the result arrived.
    async fn complete(
        &self,
        id: JobId,
        worker_id: &str,
        result: Option<&serde_json::Value>,
    ) -> WorkerResult<bool>;

    /// Report a failure and let the queue decide whether it retries.
    ///
    /// Returns [`JobStatus::Pending`] for a retry, [`JobStatus::Dead`] once the attempts run out,
    /// or `None` when this worker no longer holds it. The database makes the decision.
    async fn fail(
        &self,
        id: JobId,
        worker_id: &str,
        error: &str,
        retry_in: Option<Duration>,
    ) -> WorkerResult<Option<JobStatus>>;

    /// Bury a job now, without spending the attempts it has left.
    ///
    /// For errors that fail the same way on every attempt, where backoff only keeps the customer
    /// charged for longer. `false` means the lease was lost, as [`Self::complete`] reports it.
    async fn bury(&self, id: JobId, worker_id: &str, error: &str) -> WorkerResult<bool>;

    /// Return expired leases to the queue, or bury them. Answers with how many moved.
    async fn reclaim_expired(&self, limit: i32) -> WorkerResult<i32>;

    /// Queue work. `team` is `None` for the jobs that belong to no tenant.
    async fn enqueue(&self, team: Option<TeamId>, new: &NewJob) -> WorkerResult<JobId>;
}

// -------------------------------------------------------------------------------------------
// Rendering
// -------------------------------------------------------------------------------------------

/// Whether this worker may render, and why not when it may not.
///
/// A reclaimed render job is the normal case; the three answers are re-render, succeed without
/// work, and stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderClaim {
    /// The row moved to `rendering` and this worker owns it.
    Proceed,
    /// Somebody already finished this render. The job is complete, and the usage stays counted.
    AlreadyReady,
    /// The render is already recorded as failed. Re-running would race the refund that failure
    /// triggered.
    AlreadyFailed,
}

/// A finished render, as the content row records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyRender {
    /// Every file produced, in a stable order.
    pub media: Vec<MediaAsset>,
    /// The primary output.
    pub output_url: String,
    /// Its poster frame.
    pub thumbnail_url: Option<String>,
    /// The durable object key for the output.
    ///
    /// Not optional: `ready` means `GET /content/{id}/download` has a file of ours to sign.
    pub storage_key: String,
    /// Length of the finished video.
    pub duration_ms: Option<i32>,
    /// When it finished, from the injected clock.
    pub at: DateTime<Utc>,
}

/// A studio render as the consumer that runs it needs to see it.
///
/// `request` is the customer's body, stored verbatim so the worker renders what was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioJob {
    /// The `studio_renders` row.
    pub id: Uuid,
    /// The content row this produces.
    pub content_id: ContentId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Which endpoint made it, as `content.studio_kind` spells it.
    pub kind: String,
    /// The caller's body.
    pub request: serde_json::Value,
    /// Where the row is.
    pub status: RenderStatus,
    /// The provider's own job id, once one attempt has submitted.
    ///
    /// A reclaimed job that finds one polls; re-submitting charges the customer twice at the
    /// provider.
    pub provider_job_id: Option<String>,
    /// What the reservation took, in micro-USD, and zero once a release has stamped the row.
    pub usage_micros: i64,
}

/// A content row whose render has not finished, as the reconciliation sweep needs to see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StalledRender {
    /// The content row.
    pub id: ContentId,
    /// Its workspace, which the re-queued job is filed under.
    pub workspace_id: WorkspaceId,
    /// Where the row is: `pending` or `rendering`, and nothing else can appear here.
    ///
    /// Reported, not acted on: neither value says whether a job still exists. The dedupe key in
    /// the insert decides whether anything is queued.
    pub status: RenderStatus,
    /// Which consumer owns it.
    pub work: StalledWork,
}

/// The three shapes a content row's render can take, and what each one needs re-queued.
///
/// One generic re-queue would be wrong for two: a Studio row has no deck, and a fetched row has
/// nothing on it to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StalledWork {
    /// A deck render. Everything it needs is the `deck` column, so `content.render` rebuilds
    /// exactly from the row.
    Deck,
    /// A Studio render.
    Studio {
        /// The `studio_renders` row, which the consumer checks the job against.
        studio_render_id: Uuid,
    },
    /// A row whose media was named by URLs on the job payload and nowhere else.
    ///
    /// The row records no sources until the fetch finishes, so a lost `media.ingest` cannot be
    /// rebuilt. Counted, not repaired.
    Fetched,
}

/// The content rows a render job reads and writes.
#[async_trait]
pub trait ContentStore: Send + Sync + fmt::Debug {
    /// One content row.
    async fn load(&self, team: TeamId, id: ContentId) -> WorkerResult<Content>;

    /// Move the row into `rendering`, or explain why this worker must not.
    async fn begin_render(&self, team: TeamId, id: ContentId) -> WorkerResult<RenderClaim>;

    /// Record the output and move the row to `ready`.
    async fn finish_render(
        &self,
        team: TeamId,
        id: ContentId,
        ready: &ReadyRender,
    ) -> WorkerResult<()>;

    /// Record the failure and move the row to `failed`.
    async fn fail_render(&self, team: TeamId, id: ContentId, error: &str) -> WorkerResult<()>;

    /// The studio render that produces `content`.
    ///
    /// Keyed by the content row, which `0013` uniquely indexes.
    async fn studio_job(&self, team: TeamId, content: ContentId) -> WorkerResult<StudioJob>;

    /// Write the provider's job id onto the row, before anything is polled.
    ///
    /// As with [`PostStore::record_handle`], this lets a reclaimed job know it already submitted.
    async fn record_studio_submission(
        &self,
        team: TeamId,
        content: ContentId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()>;

    /// Move a studio row to a terminal status.
    async fn settle_studio(
        &self,
        team: TeamId,
        content: ContentId,
        status: RenderStatus,
        error: Option<&str>,
    ) -> WorkerResult<()>;

    /// The team's unfinished renders, oldest first, at most `limit`.
    ///
    /// The read behind [`crate::jobs::reconcile`]'s second sweep. Oldest first, so a bounded sweep
    /// does not keep dropping the same row. Reports every unfinished row; the caller queues under a
    /// dedupe key and `0019`'s unique index decides.
    async fn stalled(&self, team: TeamId, limit: i64) -> WorkerResult<Vec<StalledRender>>;
}

// -------------------------------------------------------------------------------------------
// Assets
// -------------------------------------------------------------------------------------------

/// An asset, in the terms the ingest needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetSubject {
    /// The asset.
    pub id: AssetId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Where the file is: the address the customer gave, until this job replaces it with ours.
    pub url: String,
    /// What the caller declared it was.
    pub kind: AssetKind,
    /// Whether it has already been measured. A reclaimed probe that finds a byte count skips the
    /// fetch.
    pub bytes: Option<i64>,
    /// The object we hold for it, once we hold one.
    ///
    /// A job that died after the upload left a key and no `bytes`; re-running must overwrite the
    /// same content-addressed key.
    pub storage_key: Option<String>,
    /// Where it came from. An upload is already in our bucket, and is measured from there.
    pub source: looptake_db::AssetSource,
}

/// The asset rows the ingest reads and writes.
#[async_trait]
pub trait AssetStore: Send + Sync + fmt::Debug {
    /// One asset.
    async fn asset(&self, team: TeamId, id: AssetId) -> WorkerResult<AssetSubject>;

    /// Point the row at the object this job stored, and at the URL that reaches it.
    ///
    /// `expires_at` is `None` for a permanent URL (a CDN base) and `Some` for a presigned one,
    /// which the API re-signs when it ages out. Carried, not derived.
    async fn record_object(
        &self,
        team: TeamId,
        id: AssetId,
        storage_key: &str,
        url: &str,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> WorkerResult<()>;

    /// Record what the probe measured, and the kind it detected when that disagreed with the
    /// declared one.
    async fn record_probe(
        &self,
        team: TeamId,
        id: AssetId,
        probe: &Probe,
        kind: Option<AssetKind>,
    ) -> WorkerResult<()>;
}

// -------------------------------------------------------------------------------------------
// Influencers
// -------------------------------------------------------------------------------------------

/// An influencer, in the terms the preview render needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfluencerSubject {
    /// The influencer.
    pub id: InfluencerId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Display name, which is what the preview's line is written around.
    pub name: String,
    /// The reference portrait every render is driven from.
    pub image_url: String,
    /// Free text the customer wrote, used as prompt context.
    pub description: Option<String>,
    /// As described. Free text, not an enum — it is prompt input.
    pub gender: Option<String>,
    /// 13..=99, enforced by the schema.
    pub age: Option<i32>,
    /// As described.
    pub ethnicity: Option<String>,
    /// The voice, once one has been chosen. `None` on a fresh row: the catalogue belongs to the
    /// speech provider, so the worker picks one.
    pub voice_id: Option<String>,
    /// Where the preview render is.
    pub status: VideoStatus,
    /// The provider's own job id, once one attempt has submitted. A reclaimed job that finds one
    /// polls it; re-submitting is a second charge at the provider.
    pub provider_job_id: Option<String>,
}

/// An influencer video, in the terms the render needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoSubject {
    /// The video row.
    pub id: VideoId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Who is speaking.
    pub influencer_id: InfluencerId,
    /// What they say.
    pub script: String,
    /// BCP-47-ish tag.
    pub language: String,
    /// The requested length the charge was reserved against.
    pub duration_s: i32,
    /// Where the render is.
    pub status: VideoStatus,
    /// What was reserved, in micro-USD. Carried so the settle can count the delivered duration
    /// without re-deriving the price.
    pub usage_micros: i64,
    /// The provider's own job id, once one attempt has submitted. A reclaimed job polls it;
    /// re-submitting a per-second render charges twice at the provider.
    pub provider_job_id: Option<String>,
}

/// A finished influencer video, as the row records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyVideo {
    /// The video.
    pub video_url: String,
    /// Its poster frame.
    pub thumbnail_url: Option<String>,
    /// The delivered length, which is billed per second: eleven seconds delivered for a
    /// ten-second request bills eleven.
    pub duration_s: i32,
    /// The final charge, computed from the delivered duration.
    pub usage_micros: i64,
}

/// The influencer rows the two influencer consumers read and write.
///
/// One trait for one table pair with one lifecycle; both claim through [`RenderClaim`].
#[async_trait]
pub trait InfluencerStore: Send + Sync + fmt::Debug {
    /// One influencer.
    async fn influencer(&self, team: TeamId, id: InfluencerId) -> WorkerResult<InfluencerSubject>;

    /// Move the preview into `processing`, or explain why this worker must not.
    async fn begin_preview(&self, team: TeamId, id: InfluencerId) -> WorkerResult<RenderClaim>;

    /// Write the provider's job id onto the row, before anything is polled.
    ///
    /// Same rule as [`ContentStore::record_studio_submission`].
    async fn record_preview_submission(
        &self,
        team: TeamId,
        id: InfluencerId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()>;

    /// Record the finished preview, the voice that was chosen, and move the row to `ready`.
    async fn finish_preview(
        &self,
        team: TeamId,
        id: InfluencerId,
        preview_video_url: &str,
        voice_id: Option<&str>,
    ) -> WorkerResult<()>;

    /// Record the failure and move the preview to `failed`.
    async fn fail_preview(&self, team: TeamId, id: InfluencerId, error: &str) -> WorkerResult<()>;

    /// One video.
    async fn video(&self, team: TeamId, id: VideoId) -> WorkerResult<VideoSubject>;

    /// Move the video into `processing`, or explain why this worker must not.
    async fn begin_video(&self, team: TeamId, id: VideoId) -> WorkerResult<RenderClaim>;

    /// Write the provider's job id onto the video row, before anything is polled.
    async fn record_video_submission(
        &self,
        team: TeamId,
        id: VideoId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()>;

    /// Record the output and move the row to `ready`.
    async fn finish_video(&self, team: TeamId, id: VideoId, ready: &ReadyVideo)
    -> WorkerResult<()>;

    /// Record the failure and move the row to `failed`.
    async fn fail_video(&self, team: TeamId, id: VideoId, error: &str) -> WorkerResult<()>;
}

// -------------------------------------------------------------------------------------------
// Brand contexts
// -------------------------------------------------------------------------------------------

/// Storing a workspace's derived brand context.
///
/// Separate from [`AutomationStore::brand_context`], which reads it: every generator reads, and
/// only one job may write.
#[async_trait]
pub trait BrandStore: Send + Sync + fmt::Debug {
    /// Replace the workspace's context with a freshly derived one, or record that it has not moved.
    ///
    /// `id` is minted by the consumer (this crate has no ambient randomness) and used only for a
    /// new row. The store compares and writes in one transaction, so there is no race between
    /// read and write.
    async fn save(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        id: Uuid,
        context: &BrandContext,
    ) -> WorkerResult<BrandWrite>;

    /// The team's contexts last crawled before `before`, oldest first, at most `limit`.
    ///
    /// Scoped to one team: `brand_contexts` has forced row-level security, so an unscoped sweep
    /// reads zero rows. See [`crate::jobs::brand_refresh`].
    async fn stale(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<StaleBrand>>;
}

/// What a save did to the row.
///
/// Not a `bool`, so the job result says which one happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrandWrite {
    /// The derived context differed from the stored one, so the row was replaced.
    Rewritten,
    /// The derived context matched the stored one on everything but `refreshed_at`, so only
    /// `refreshed_at` moved.
    Unchanged,
}

/// A workspace whose brand context is old enough to re-read.
///
/// Narrow on purpose: the sweep needs only these fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleBrand {
    /// The workspace to re-read.
    pub workspace_id: WorkspaceId,
    /// The address the last crawl read, which is where the next one starts.
    ///
    /// From the context, not the workspace row: `POST /brand/analyze` may have been repointed.
    pub source_url: String,
    /// When it was last read. Carried so the sweep can say how far behind it was.
    pub refreshed_at: DateTime<Utc>,
}

// -------------------------------------------------------------------------------------------
// Publishing
// -------------------------------------------------------------------------------------------

/// A scheduled post whose time has passed, as the reconciliation sees it.
///
/// Narrow on purpose: publish from [`PostStore::publish_plan`], not from this read. `sandbox` is
/// read off the row (`0035`) so an `lt_test_` post never reaches a real audience, whoever queued
/// its publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuePost {
    /// The post.
    pub id: PostId,
    /// Its workspace, which the publish job is stamped with.
    pub workspace_id: WorkspaceId,
    /// When it was due. Always `Some` for a `scheduled` post: `0014`'s
    /// `posts_scheduled_needs_time` refuses the row otherwise.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// The content row holding its media, when it has one.
    ///
    /// Lets the sweep ask the source rather than the [`Self::render_status`] mirror, which a render
    /// recovered by [`crate::jobs::reconcile`] never updates (the content row does not name its
    /// posts).
    pub content_id: Option<ContentId>,
    /// Whether its media exists yet, as the `posts` row records it.
    ///
    /// A mirror of the content row's status, not the fact — see [`Self::content_id`].
    pub render_status: RenderStatus,
    /// Whether a human still has to agree. `None` means no approval was ever required.
    pub approval_status: Option<looptake_core::ApprovalStatus>,
    /// Whether this post reaches no platform.
    pub sandbox: bool,
}

/// Everything one publish needs, in one read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishPlan {
    /// The post.
    pub post_id: PostId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Where the post is overall.
    pub status: PostStatus,
    /// The earliest instant this may go out. `None` for `asap`.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// The caption body, without hashtags.
    pub caption: String,
    /// The hashtags, separate because the platform limit applies to the two joined.
    pub hashtags: Vec<String>,
    /// The object key the rendered video is stored under. The publisher reads the file from the
    /// bucket and uploads it to `ViceVox`. `None` when the render has not produced one: a terminal
    /// failure for the publish, since the render job owns that.
    pub media_key: Option<String>,
    /// Whether a human still has to agree before this post may reach a platform.
    ///
    /// `None` means no approval was demanded; it must not read as "unapproved". Checked here as
    /// well as by the API, because an approval can be revoked after the job was queued.
    pub approval: Option<looptake_core::ApprovalStatus>,
    /// Whether the post's workspace has been archived.
    ///
    /// Read at publish time, not carried on [`crate::jobs::publish::PublishPayload`]: archiving
    /// happens after the job was queued, and a payload copy could not see it.
    pub workspace_archived: bool,
    /// Whether the automation that scheduled this post is being held.
    ///
    /// Read at publish time, for the same reason as [`Self::workspace_archived`]. `false` for a
    /// post no automation owns.
    pub automation_paused: bool,
    /// The video's real length, for the platform's pre-flight check.
    pub duration_s: Option<u32>,
    /// The video's aspect ratio, for the same check.
    pub ratio: Option<Ratio>,
    /// The frame to ask for as the cover, through `Content::cover_ms`: the poster of a video
    /// Looptake rendered or cut. `None` for an upload.
    pub cover_ms: Option<u32>,
    /// What the account holder stated about this video, read off the post row.
    ///
    /// Not on [`crate::jobs::publish::PublishPayload`]: the network holds the customer to a
    /// declaration, so it must have exactly one source.
    pub declarations: looptake_core::Declarations,
    /// One row per selected account.
    pub targets: Vec<PublishTarget>,
}

/// The words one attempt is about to send, borrowed from the plan it read.
///
/// `PATCH /posts/{id}` can land between reading the plan and claiming a target.
/// `looptake_db::posts::CLAIM_TARGET` compares these values with the row, so a stale attempt is
/// refused. Pass what will be published, never the stored text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendingText<'a> {
    /// The caption body, without hashtags.
    pub caption: &'a str,
    /// The hashtags, separate for the reason [`PublishPlan::hashtags`] gives.
    pub hashtags: &'a [String],
    /// This target's override of the two above, as its row carries it.
    ///
    /// The inputs, not the composed words: composition lives once in `looptake_core::CopyOverride`,
    /// and comparing inputs also catches an edit that composes identically.
    pub over: &'a looptake_core::CopyOverride,
}

impl PublishPlan {
    /// The words this plan will publish to one target, for [`PostStore::claim_target`].
    ///
    /// A method, so a caller cannot mix values from two plans. Takes the target because each
    /// target row carries its own override.
    #[must_use]
    pub fn sending_text<'a>(&'a self, target: &'a PublishTarget) -> SendingText<'a> {
        SendingText {
            caption: &self.caption,
            hashtags: &self.hashtags,
            over: &target.copy,
        }
    }

    /// Which hold, if any, this plan was read under. See [`HoldReason`].
    ///
    /// The early, cheap answer, before the vault is opened. Not the guard: that is
    /// `looptake_db::posts::CLAIM_TARGET`, which answers [`TargetClaim::Held`] with the same enum.
    #[must_use]
    pub fn hold(&self) -> Option<HoldReason> {
        HoldReason::of(
            self.status,
            self.approval,
            self.workspace_archived,
            self.automation_paused,
        )
    }
}

/// One account a post goes to, as the publisher sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishTarget {
    /// The `post_targets` row id. The unit of idempotency: one row per `(post, account)`.
    pub id: Uuid,
    /// The connected `ViceVox` account.
    pub account_id: AccountId,
    /// The account's network, such as `tiktok`. It sets the limits the post must meet.
    pub network: String,
    /// Where this target is.
    pub status: PostStatus,
    /// This target's own words, where a customer wrote them.
    ///
    /// Off the row. Read through `looptake_core::CopyOverride`, never by hand.
    pub copy: looptake_core::CopyOverride,
    /// `ViceVox`'s handle for an in-flight or finished publish, once there is one.
    pub platform_post_id: Option<String>,
}

/// Why a post that is otherwise ready must not be sent right now.
///
/// Each hold leaves the post where it is and ends an attempt with a skip, which releases `0019`'s
/// dedupe key so the human action that lifts it can queue a new publisher. The plan-level checks
/// in `crate::jobs::publish`, `CLAIM_TARGET` and the test doubles all answer with this enum, and
/// the operator-facing message is written only here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldReason {
    /// The post is a held draft: the customer saved it unfinished and has not released it.
    ///
    /// First, because it is the author saying the post is not finished. Reachable: a draft with
    /// something to render gets a render job, which hands off to publish when the video lands.
    Held,
    /// Approval is switched on for the workspace and nobody has decided yet.
    AwaitingApproval,
    /// A reviewer refused it.
    Rejected,
    /// The post's workspace was archived.
    WorkspaceArchived,
    /// The automation that scheduled it is paused.
    AutomationPaused,
}

impl HoldReason {
    /// What the job records, and the only place each sentence is written.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Held => {
                "this post is still a draft, so it was not published. Publishing it from the \
                 composer — or `POST /posts/{id}/publish` — releases it, and it then goes out at \
                 whatever time it already carries."
            }
            Self::AwaitingApproval => {
                "this post was still waiting for approval when its scheduled time arrived, so it \
                 was not published. Approving it publishes it."
            }
            Self::Rejected => {
                "a reviewer rejected this post, so it was not published. Re-open the rejection to \
                 review it again."
            }
            Self::WorkspaceArchived => {
                "this post's workspace was archived before its scheduled time arrived, so it was \
                 not published. Restoring the workspace makes it publishable again; the post keeps \
                 its slot and nothing was cancelled."
            }
            Self::AutomationPaused => {
                "the automation that scheduled this post was paused before its scheduled time \
                 arrived, so it was not published. Resuming the automation moves this post and the \
                 rest of its calendar forward by however long the pause lasted; nothing was \
                 cancelled."
            }
        }
    }

    /// Which hold, if any, applies — asked of the four facts and in one order, everywhere.
    ///
    /// Order: the post's own status (a held draft), the decision about this post, the brand, the
    /// schedule. `approval` is `None` when no approval was demanded; the answer comes from
    /// `looptake_core::ApprovalStatus::may_publish`, not a copy of it.
    #[must_use]
    pub fn of(
        status: PostStatus,
        approval: Option<looptake_core::ApprovalStatus>,
        workspace_archived: bool,
        automation_paused: bool,
    ) -> Option<Self> {
        // Through `PostStatus::is_held`, the one definition shared with
        // `looptake_db::posts::CLAIM_TARGET` and `apps/api::jobs::publisher_is_owed`.
        if status.is_held() {
            return Some(Self::Held);
        }
        if !looptake_core::ApprovalStatus::may_publish(approval) {
            return Some(
                if approval == Some(looptake_core::ApprovalStatus::Rejected) {
                    Self::Rejected
                } else {
                    Self::AwaitingApproval
                },
            );
        }
        if workspace_archived {
            return Some(Self::WorkspaceArchived);
        }
        if automation_paused {
            return Some(Self::AutomationPaused);
        }
        None
    }
}

#[cfg(test)]
mod hold_reason_tests {
    use super::HoldReason;

    /// Every hold, for a test that has to be exhaustive to be worth anything.
    const ALL: [HoldReason; 5] = [
        HoldReason::Held,
        HoldReason::AwaitingApproval,
        HoldReason::Rejected,
        HoldReason::WorkspaceArchived,
        HoldReason::AutomationPaused,
    ];

    #[test]
    fn every_hold_says_one_sentence_a_customer_can_read() {
        // Checks the shape of each whole message, which a `contains` on a fragment cannot see.
        for reason in ALL {
            let message = reason.message();
            assert!(!message.is_empty(), "{reason:?} says nothing");
            assert!(
                !message.contains("  "),
                "{reason:?} carries a run of spaces, which is what a lost `\\` continuation looks \
                 like: {message:?}"
            );
            assert!(
                !message.contains(['\n', '\t']),
                "{reason:?} is not one paragraph: {message:?}"
            );
            assert_eq!(
                message.trim(),
                message,
                "{reason:?} has edge whitespace: {message:?}"
            );
            assert!(
                message.ends_with('.'),
                "{reason:?} is not a sentence: {message:?}"
            );
            // Each one has to tell the reader how to undo the hold.
            assert!(
                message.len() > 60,
                "{reason:?} is too short to say what to do about it: {message:?}"
            );
        }
        // And they are four different sentences: a hold must not be reported as another hold.
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                assert_ne!(
                    a.message(),
                    b.message(),
                    "{a:?} and {b:?} say the same thing"
                );
            }
        }
    }
}

/// Whether this worker may call `publish` for a target, and what to do instead when it may not.
///
/// A duplicate post cannot be recalled, so "has this been sent" is answered by a row that
/// survives a worker's death, not by anything the job carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetClaim {
    /// The row moved `scheduled → publishing` and no handle was recorded, so nothing has been sent.
    /// **Exactly one worker can receive this**, because the transition is a compare-and-set.
    Claimed,

    /// The row was already `publishing` and carries the platform's handle. Poll that handle;
    /// publishing again would be the duplicate.
    Resume {
        /// The handle to poll with.
        handle: PublishHandle,
    },

    /// The row is `publishing` with no handle: whether the `POST` left the process is unknowable.
    ///
    /// The one window the design cannot close; see [`crate::jobs::publish`].
    Unresolved,

    /// The post no longer wants this target sent: it has been cancelled, or rescheduled into the
    /// future, since this job read its plan.
    ///
    /// Not [`Self::Settled`]: the target is untouched and still claimable after the new `run_at`.
    /// Checked by the claiming statement, atomically with the claim.
    Withdrawn,

    /// The post still wants this target sent, but its caption or hashtags changed after this job
    /// read its plan.
    ///
    /// The post is still due and the target untouched, so the attempt defers and the next one
    /// reads the plan again.
    Stale,

    /// The post still wants this target sent and something is holding it. See [`HoldReason`].
    ///
    /// Only a human can lift a hold, so the attempt skips, which completes the job and releases
    /// the dedupe key. Carries the reason so the recorded message is correct.
    Held {
        /// Which hold refused the claim.
        reason: HoldReason,
    },

    /// The target is already finished — posted, failed or cancelled. Nothing to do.
    Settled {
        /// What it settled as.
        status: PostStatus,
    },
}

/// How a publish ended, in the terms the target row records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishOutcome {
    /// [`PostStatus::Posted`] or [`PostStatus::Failed`].
    pub status: PostStatus,
    /// The platform's id for the finished post.
    pub remote_id: Option<String>,
    /// The public URL.
    pub post_url: Option<String>,
    /// The platform's own failure text, safe to show a customer.
    pub error: Option<String>,
    /// When it went live.
    pub published_at: Option<DateTime<Utc>>,
}

impl PublishOutcome {
    /// A target that reached the network.
    #[must_use]
    pub fn posted(
        remote_id: impl Into<String>,
        post_url: Option<String>,
        at: DateTime<Utc>,
    ) -> Self {
        Self {
            status: PostStatus::Posted,
            remote_id: Some(remote_id.into()),
            post_url,
            error: None,
            published_at: Some(at),
        }
    }

    /// A target the platform refused, or that we refused to send.
    #[must_use]
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            status: PostStatus::Failed,
            remote_id: None,
            post_url: None,
            error: Some(error.into()),
            published_at: None,
        }
    }

    /// Keep the handle already stored on the row while recording a failure against it.
    ///
    /// The handle is how an operator asks the platform what happened.
    #[must_use]
    pub fn with_remote_id(mut self, remote_id: impl Into<String>) -> Self {
        self.remote_id = Some(remote_id.into());
        self
    }
}

/// A merged analytics snapshot.
///
/// [`Insights`] reports `None` for a metric the platform does not expose. Writing `0` would look
/// like a real zero, so the previous value is carried forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalyticsSnapshot {
    /// Views or plays.
    pub views: i64,
    /// Likes.
    pub likes: i64,
    /// Comments.
    pub comments: i64,
    /// Shares.
    pub shares: i64,
    /// Saves.
    pub saves: i64,
    /// When the platform was asked.
    pub fetched_at: DateTime<Utc>,
}

impl AnalyticsSnapshot {
    /// Fold a fresh reading over what the row already holds.
    #[must_use]
    pub fn merge(previous: &PostTarget, insights: &Insights) -> Self {
        Self {
            views: insights.views.unwrap_or(previous.views),
            likes: insights.likes.unwrap_or(previous.likes),
            comments: insights.comments.unwrap_or(previous.comments),
            shares: insights.shares.unwrap_or(previous.shares),
            saves: insights.saves.unwrap_or(previous.saves),
            fetched_at: insights.fetched_at,
        }
    }
}

/// The post rows the publisher and the analytics poller read and write.
#[async_trait]
pub trait PostStore: Send + Sync + fmt::Debug {
    /// A post, its targets and its rendered media, in one read.
    async fn publish_plan(&self, team: TeamId, post: PostId) -> WorkerResult<PublishPlan>;

    /// Try to become the one worker allowed to publish this target, with these words.
    ///
    /// The `scheduled → publishing` move **must** be a compare-and-set: two racing callers get one
    /// [`TargetClaim::Claimed`]. The claim **must** be refused with [`TargetClaim::Stale`] when the
    /// post no longer says `sending`. The post id is passed because targets are indexed by post.
    async fn claim_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        sending: SendingText<'_>,
    ) -> WorkerResult<TargetClaim>;

    /// Write the platform's handle onto the target row.
    ///
    /// Called the instant the platform returns it, before anything is polled. This turns
    /// [`TargetClaim::Unresolved`] into [`TargetClaim::Resume`] for the next attempt.
    async fn record_handle(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        handle: &PublishHandle,
    ) -> WorkerResult<()>;

    /// Record a terminal result for one target.
    async fn settle_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        outcome: &PublishOutcome,
    ) -> WorkerResult<()>;

    /// Recompute the post's status from its targets and store it.
    ///
    /// Uses `looptake_db::posts::derive_status`, the single definition of `partial`.
    async fn refresh_post_status(&self, team: TeamId, post: PostId) -> WorkerResult<PostStatus>;

    /// Move a post's render status, for the deck-based publish flow.
    async fn set_post_render_status(
        &self,
        team: TeamId,
        post: PostId,
        to: RenderStatus,
        error: Option<&str>,
    ) -> WorkerResult<()>;

    /// Published targets whose analytics snapshot is older than `before`, never-fetched first.
    async fn stale_analytics(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<PostTarget>>;

    /// Scheduled posts whose time has come, oldest first.
    ///
    /// The read behind [`crate::jobs::reconcile`], for posts with no job about them. Filters only
    /// on `scheduled` and time; the consumer decides whether each may publish, through
    /// [`looptake_core::ApprovalStatus::may_publish`] and [`looptake_core::RenderStatus`].
    async fn due(&self, team: TeamId, now: DateTime<Utc>, limit: i64)
    -> WorkerResult<Vec<DuePost>>;

    /// Replace a target's analytics snapshot.
    async fn record_analytics(
        &self,
        team: TeamId,
        target: Uuid,
        snapshot: &AnalyticsSnapshot,
    ) -> WorkerResult<bool>;
}

// -------------------------------------------------------------------------------------------
// Accounts
// -------------------------------------------------------------------------------------------

/// What every [`AccountStore`] answers with when the account is not `connected`: disconnected
/// here (revoked), or stopped (expired).
///
/// A contract: [`crate::jobs::publish`] matches on this value to tell a disconnected account from
/// a misconfiguration.
pub const NO_ACCESS_TOKEN: &str = "this account has no stored access token";

/// Opening a connected account's credentials, and marking a `ViceVox` connection that stopped
/// working.
///
/// Narrow, so no whole account row reaches code that logs. An account posts with its team's
/// `ViceVox` connection; the plaintext token lives for one provider call, and
/// `looptake_providers::Connector` owns the sealing and the refresh.
#[async_trait]
pub trait AccountStore: Send + Sync + fmt::Debug {
    /// The credentials for one account: the team's access token, refreshed when due, and the
    /// account's `ViceVox` id.
    ///
    /// An account that is not `connected` **must** fail with
    /// [`looptake_providers::ProviderError::Config`] carrying [`NO_ACCESS_TOKEN`], without opening
    /// a token, because [`crate::jobs::publish`] matches on that value. A team without a working
    /// connection fails with [`looptake_providers::NOT_CONNECTED`] or
    /// [`looptake_providers::RECONNECT`].
    async fn credentials(
        &self,
        team: TeamId,
        account: AccountId,
    ) -> WorkerResult<AccountCredentials>;

    /// `ViceVox` refused `used` ([`looptake_providers::ProviderError::Unauthorized`]): mark the
    /// team's connection for a reconnect, with [`looptake_providers::REFUSED`].
    ///
    /// A network failure is a retry, not a refusal. Answers `false` when nothing changed: a refresh
    /// replaced `used` since it was read (the old token stops at once), or the connection is gone
    /// or already marked.
    async fn refused(&self, team: TeamId, used: &ApiKey) -> WorkerResult<bool>;
}

// -------------------------------------------------------------------------------------------
// Usage
// -------------------------------------------------------------------------------------------

/// What a settlement is against.
///
/// The `ref_kind` half of the ledger's one-settlement-per-reference index. A closed enum, because a
/// typo in the kind would open a second settlement for the same object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UsageSubject {
    /// A `content` row: a Turbo render that failed.
    Content,
    /// A `studio_renders` row: a Studio generation that failed.
    StudioRender,
    /// An `influencer_videos` row.
    InfluencerVideo,
    /// An `influencers` row: the preview `POST /influencers` reserves for.
    ///
    /// Not [`Self::InfluencerVideo`]: the reservation writes `ref_kind = "influencer"` against the
    /// influencer's id, and the settlement must stamp that row.
    Influencer,
    /// A prompt-first video (`creations`).
    Creation,
    /// One Lab item (`lab_items`): zero on failure, the receipt on success.
    LabItem,
}

impl UsageSubject {
    /// Every subject, so a round-trip test walks them rather than listing them again.
    pub const ALL: [Self; 6] = [
        Self::Content,
        Self::StudioRender,
        Self::InfluencerVideo,
        Self::Influencer,
        Self::Creation,
        Self::LabItem,
    ];

    /// The stable token stored in `usage_ledger.ref_kind`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::StudioRender => "studio_render",
            Self::InfluencerVideo => "influencer_video",
            Self::Influencer => "influencer",
            Self::Creation => looptake_db::creations::REF_KIND,
            Self::LabItem => looptake_db::lab::ITEM_REF_KIND,
        }
    }

    /// Parse the token back. `None` for a token this build does not know.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

impl fmt::Display for UsageSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One settlement to make: bring a job's usage to `total`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settlement {
    /// The ledger row's id, minted by the caller from the injected entropy.
    pub entry_id: Uuid,
    /// What the job used, in micro-USD: zero when it failed, the receipt when it did not.
    pub total: i64,
    pub subject: UsageSubject,
    /// The object's id, which with `subject` is the uniqueness key.
    pub ref_id: Uuid,
    /// Why, for the team's usage history.
    pub note: Option<String>,
}

/// What the period housekeeping did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Housekeeping {
    /// The period the team is in now. Its `end` is when the next run is due.
    pub period: looptake_core::BillingPeriod,
    /// The meter's counted usage, re-derived from the ledger.
    pub used: i64,
    /// How many quota-counter rows the retention sweep took.
    pub quota_rows_pruned: u64,
}

/// Prompt-first videos (`POST /videos`).
#[async_trait]
pub trait CreationStore: Send + Sync + fmt::Debug {
    /// One creation.
    async fn creation(&self, team: TeamId, id: Uuid) -> WorkerResult<Creation>;

    /// Write its progress and results.
    async fn save_creation(&self, team: TeamId, creation: &Creation) -> WorkerResult<Creation>;

    /// Store every candidate as a suggestion and accept the chosen ones into content rows, in one
    /// transaction. Content comes back in `chosen` order.
    async fn record_creation(
        &self,
        team: TeamId,
        candidates: &[NewGeneration],
        chosen: &[(GenerationId, ContentId)],
    ) -> WorkerResult<Vec<Content>>;

    /// Mark it failed, unless it already finished.
    async fn fail_creation(&self, team: TeamId, id: Uuid, error: &str) -> WorkerResult<()>;

    /// Create the scheduled post a bulk row asked for, publishing `content`.
    async fn schedule_creation(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        post: PostId,
        content: ContentId,
        copy: &CreationCopy,
        schedule: &looptake_db::creations::CreationSchedule,
    ) -> WorkerResult<()>;
}

/// A Lab item and the run it belongs to, as the job reads them.
#[derive(Debug, Clone, PartialEq)]
pub struct LabJob {
    pub run: looptake_db::lab::LabRun,
    pub item: looptake_db::lab::LabItem,
}

/// Lab items (`POST /lab/runs`).
#[async_trait]
pub trait LabStore: Send + Sync + fmt::Debug {
    /// One item and its run.
    async fn lab_job(&self, team: TeamId, item: Uuid) -> WorkerResult<LabJob>;

    /// Take a parallel-job slot for an item: atomically, so two workers cannot both take the last
    /// one, and in the team's creation order. A running item resumes the slot it holds.
    async fn claim_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::lab::ItemClaim>;

    /// Add `note` to a running item's `params` before its provider job is submitted: what a
    /// chained item made first. A no-op once the job id is saved.
    async fn note_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        note: &serde_json::Value,
    ) -> WorkerResult<()>;

    /// Save the provider's job id before the first poll, once.
    async fn record_lab_submission(
        &self,
        team: TeamId,
        item: Uuid,
        provider_job_id: &str,
    ) -> WorkerResult<()>;

    /// Mark it succeeded with its outputs and bill. `None` when it had already finished.
    async fn finish_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        settlement: &looptake_db::lab::Settlement,
    ) -> WorkerResult<Option<looptake_db::lab::LabItem>>;

    /// Mark it failed, unless it already finished.
    async fn fail_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        error: &str,
        at: DateTime<Utc>,
    ) -> WorkerResult<()>;
}

/// Lab plans (`POST /lab/chains`).
#[async_trait]
pub trait ChainStore: Send + Sync + fmt::Debug {
    /// Move a plan on under its lock, in one transaction, with [`crate::chain::move_on`]: settle
    /// its running steps, start the ready ones, make its post. The plan as it stands after.
    async fn advance_lab_chain(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_db::lab_chains::LabChain>;
}

/// Productions (`/productions`) and the cast library they read Elements from.
#[async_trait]
pub trait ProductionStore: Send + Sync + fmt::Debug {
    /// One production as it stands.
    async fn production(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_core::production::Production>;

    /// Save a production read at its revision. `None` when it changed since: read it again.
    async fn save_production(
        &self,
        team: TeamId,
        production: &looptake_core::production::Production,
    ) -> WorkerResult<Option<looptake_core::production::Production>>;

    /// Under the production's lock, in one transaction, with [`crate::production::move_takes`]:
    /// settle its running takes from their items and start the waiting ones. The production as
    /// it stands after.
    async fn advance_takes(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_core::production::Production>;

    /// A series' bible. `None` for a series that is gone.
    async fn bible(
        &self,
        team: TeamId,
        series: Uuid,
    ) -> WorkerResult<Option<looptake_core::production::series::Bible>>;

    /// Record a finished episode in its series' bible.
    async fn remember_episode(
        &self,
        team: TeamId,
        series: Uuid,
        note: looptake_core::production::series::EpisodeNote,
    ) -> WorkerResult<()>;

    /// Elements by id from the workspace's cast library, in that order. Unknown ids are left out.
    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> WorkerResult<Vec<looptake_core::production::cast::CastMember>>;

    /// Save new Elements to the cast library under their own ids. One already there is kept.
    async fn add_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        members: &[looptake_core::production::cast::CastMember],
    ) -> WorkerResult<()>;
}

/// The words a scheduled creation posts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreationCopy {
    pub caption: String,
    pub hashtags: Vec<String>,
    /// One id per schedule target, in order.
    pub target_ids: Vec<Uuid>,
}

/// Settling jobs, recording language-model calls, and the period housekeeping. Every method
/// works out the team's allowance itself, from the deployment's billing mode.
#[async_trait]
pub trait UsageStore: Send + Sync + fmt::Debug {
    /// Settle `request`, at most once per reference, and stamp the object's row. See
    /// `looptake_db::usage::settle`.
    async fn settle(
        &self,
        team: TeamId,
        request: &Settlement,
    ) -> WorkerResult<looptake_db::usage::Settled>;

    /// What is left of the team's period, in micro-USD. `None` with no budget (billing off).
    async fn left(&self, team: TeamId, at: DateTime<Utc>) -> WorkerResult<Option<i64>>;

    /// What the team may use at `at`: its plan, or unlimited with billing off.
    async fn allowance(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_core::Allowance>;

    /// Record a call that already ran. Never refused: the provider is paid.
    async fn record(
        &self,
        team: TeamId,
        usage: &looptake_db::usage::NewUsage,
    ) -> WorkerResult<looptake_db::usage::Moved>;

    /// Re-derive the meter from the ledger and drop quota counters for months before
    /// `keep_quotas_from`.
    async fn housekeep(
        &self,
        team: TeamId,
        keep_quotas_from: NaiveDate,
        at: DateTime<Utc>,
    ) -> WorkerResult<Housekeeping>;
}

// -------------------------------------------------------------------------------------------
// Automations
// -------------------------------------------------------------------------------------------

/// An automation, in the terms the generator needs.
///
/// `settings` is free-form JSON; this is the subset the pipeline reads, parsed once so a malformed
/// setting is a terminal payload error.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomationSubject {
    /// The automation.
    pub id: AutomationId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Where it is in its life.
    pub status: AutomationStatus,
    /// Whether the automation's workspace has been archived.
    ///
    /// Read when the subject is loaded, as for [`PublishPlan::workspace_archived`].
    /// [`crate::jobs::launch`] refuses on it; [`crate::jobs::automation`] does not, since a
    /// suggestion reaches no audience and refusing would strand the automation in `generating`.
    pub workspace_archived: bool,
    /// When to post.
    pub cadence: Cadence,
    /// The customer's own instruction, if they gave one.
    pub prompt: Option<String>,
    /// Force every post to one format, or `None` for the mix.
    pub format: Option<Format>,
    /// How many posts this run should plan.
    pub max_posts: usize,
    /// The networks in [`Platform::NETWORKS`] that the selected accounts post to, which the planner
    /// fits the copy to. Empty fits it to all three.
    pub networks: Vec<Platform>,
    /// The connected `ViceVox` accounts the customer picked, parsed out of `selected_accounts`.
    pub accounts: Vec<AccountId>,
    /// The zone the cadence is written in, carried onto each post so the calendar agrees with the
    /// customer's own clock.
    pub timezone: String,
    /// The declarations every post this automation schedules is created with.
    ///
    /// Copied onto each slot's row, so the publisher reads them from the post row only.
    pub declarations: looptake_core::Declarations,
    /// The last local day the cadence has been expanded to, or `None` while it has been expanded
    /// to no day at all.
    ///
    /// The column [`AutomationStore::finished`] sweeps on; carried here so the doubles answer the
    /// sweep as the SQL does.
    pub scheduled_through: Option<NaiveDate>,
}

/// A suggestion an automation is holding for review, in the terms the launcher needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewedSuggestion {
    /// The generation row.
    pub id: GenerationId,
    /// Its body, which becomes the post's caption.
    pub post_caption: String,
    /// Its hashtags.
    pub hashtags: Vec<String>,
    /// Whether it carries a deck. One without is a Studio piece and cannot be launched by this
    /// path, because nothing has made its media.
    pub has_deck: bool,
    /// The brand-safety rule that withheld this suggestion, when one did.
    ///
    /// `None` means cleared or not generated, as the null column does; see
    /// `crates/db/src/generations.rs`.
    pub withheld: Option<SafetyRule>,
}

/// One post a launch is about to create.
///
/// Every id is minted by the consumer from the injected entropy, so a launch is reproducible under
/// [`SeededEntropy`](looptake_core::SeededEntropy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedPost {
    /// The suggestion this publishes.
    pub generation_id: GenerationId,
    /// The content row it is accepted into.
    pub content_id: ContentId,
    /// The post row.
    pub post_id: PostId,
    /// When it goes out.
    pub scheduled_time: DateTime<Utc>,
    /// The zone that instant was written in.
    pub timezone: String,
    /// The caption body.
    pub caption: String,
    /// The hashtags.
    pub hashtags: Vec<String>,
    /// One target row per selected account, with its id already minted.
    pub targets: Vec<(Uuid, AccountId)>,
    /// The approval state each scheduled post starts in.
    ///
    /// `Some(Pending)` when the workspace required approval at launch, `None` otherwise. Decided
    /// once in `apps/api` and carried, so the worker cannot reach a different answer.
    pub approval_status: Option<looptake_core::ApprovalStatus>,
}

/// A suggestion with the id it will be stored under.
///
/// The id is minted by the consumer from the injected entropy, so a batch is reproducible under
/// [`SeededEntropy`](looptake_core::SeededEntropy).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedGeneration {
    /// The row id.
    pub id: GenerationId,
    /// When this post publishes.
    pub scheduled_for: DateTime<Utc>,
    /// The suggestion itself, deck included.
    pub suggestion: Suggestion,
}

/// A launched automation whose cadence has run out, as the sweep sees it.
///
/// The horizon lets the sweep say in its result why each row was taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedAutomation {
    /// Which automation.
    pub id: AutomationId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// The last local day its cadence scheduled anything for.
    pub scheduled_through: NaiveDate,
}

/// The rows an automation generation job reads and writes.
#[async_trait]
pub trait AutomationStore: Send + Sync + fmt::Debug {
    /// One automation, in generator terms.
    async fn load(&self, team: TeamId, id: AutomationId) -> WorkerResult<AutomationSubject>;

    /// Move an automation between states.
    async fn set_status(
        &self,
        team: TeamId,
        id: AutomationId,
        from: AutomationStatus,
        to: AutomationStatus,
    ) -> WorkerResult<()>;

    /// One team's `launched` automations whose last scheduled day is over, oldest horizon first.
    ///
    /// `today` must come from [`crate::jobs::automation_sweep::completed_through`], so the last day
    /// has ended in every UTC offset; the predicate is `scheduled_through < $1`. Scoped by team:
    /// `automations` has forced row-level security.
    async fn finished(
        &self,
        team: TeamId,
        today: NaiveDate,
        limit: i64,
    ) -> WorkerResult<Vec<FinishedAutomation>>;

    /// The workspace's brand context.
    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<BrandContext>;

    /// Angles this workspace has already published, newest first, so a daily automation does not
    /// repeat itself.
    async fn recent_angles(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<UsedAngle>>;

    /// Store a generated batch against the automation, returning how many rows were written.
    async fn store_batch(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        automation: AutomationId,
        batch: &[PlannedGeneration],
    ) -> WorkerResult<usize>;

    /// Record how far the cadence has been expanded, so `extend` knows where to resume.
    async fn set_scheduled_through(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> WorkerResult<()>;

    /// The suggestions this automation is still holding, oldest first.
    ///
    /// Only unscheduled ones. This filter is the launcher's idempotency: a re-run finds its posts
    /// gone from the list.
    async fn reviewed(
        &self,
        team: TeamId,
        id: AutomationId,
        limit: usize,
    ) -> WorkerResult<Vec<ReviewedSuggestion>>;

    /// Accept one suggestion into content and schedule the post that publishes it.
    ///
    /// One method, so the content row, post, targets and the generation's move to `scheduled` land
    /// together.
    async fn schedule_post(
        &self,
        team: TeamId,
        automation: AutomationId,
        workspace: WorkspaceId,
        plan: &PlannedPost,
    ) -> WorkerResult<()>;
}

// -------------------------------------------------------------------------------------------
// Webhooks
// -------------------------------------------------------------------------------------------

/// A subscription, as the dispatcher sees it.
///
/// Whether an endpoint wants an event is decided only by [`WebhookStore::subscribers`]'s `where`
/// clause, which the dashboard also uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookEndpoint {
    /// The subscription.
    pub id: Uuid,
    /// Where deliveries are posted. HTTPS, enforced by the column and by the API.
    pub url: String,
}

/// A delivery to attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingDelivery {
    /// The `webhook_deliveries` row. Also the `Looptake-Delivery` header, and therefore the
    /// idempotency key a receiver deduplicates on.
    pub id: Uuid,
    /// The subscription it belongs to.
    pub webhook_id: Uuid,
    /// Where it goes.
    pub url: String,
    /// The event name, for the `Looptake-Event` header.
    pub event: String,
    /// The body, exactly as it was written when the event happened.
    ///
    /// Read from the row, not rebuilt, because the signature is over these bytes.
    pub payload: serde_json::Value,
    /// How many attempts have already been recorded.
    pub attempts: i32,
    /// Where the delivery is. A settled one is not attempted again.
    pub status: looptake_db::enums::DeliveryStatus,
}

/// What one attempt did, and what should happen next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptVerdict {
    /// A 2xx. The endpoint has it.
    Accepted,
    /// Worth sending again: a connection failure, a 5xx, or a 429.
    Retry {
        /// When, recorded on the row so `GET /webhooks` can say so.
        next_attempt_at: DateTime<Utc>,
        /// The ceiling the row's own counter is compared against.
        max_attempts: i32,
    },
    /// Never worth sending again: the endpoint looked at the payload and refused it.
    ///
    /// A 4xx other than 429: a retry sends the same bytes and is refused the same way.
    Refused {
        /// What to record, on the delivery and — when this disables the endpoint — next to
        /// `disabled_at`.
        reason: String,
    },
}

/// One attempt, in the terms the row records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptOutcome {
    /// The instant, the status, the latency and the transport error.
    pub attempt: looptake_db::webhooks::Attempt,
    /// What the endpoint said, already truncated.
    pub response_body: Option<String>,
    /// What happens next.
    pub verdict: AttemptVerdict,
}

/// Where a delivery stands after an attempt was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryProgress {
    /// Pending (another attempt is due), delivered, or failed.
    pub status: looptake_db::enums::DeliveryStatus,
    /// The row's own attempt count, after this one.
    pub attempts: i32,
    /// Whether that failure was the one that switched the endpoint off.
    pub endpoint_disabled: bool,
}

/// The subscription and delivery rows the webhook consumer reads and writes.
#[async_trait]
pub trait WebhookStore: Send + Sync + fmt::Debug {
    /// The endpoints that should receive `event` from `workspace`.
    async fn subscribers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        event: &str,
    ) -> WorkerResult<Vec<WebhookEndpoint>>;

    /// Write one delivery row, holding the bytes that will be signed.
    async fn queue_delivery(
        &self,
        team: TeamId,
        id: Uuid,
        webhook: Uuid,
        event: &str,
        payload: &serde_json::Value,
    ) -> WorkerResult<()>;

    /// One delivery, by id.
    async fn delivery(&self, team: TeamId, id: Uuid) -> WorkerResult<PendingDelivery>;

    /// The subscription's signing secret, opened.
    ///
    /// An [`ApiKey`], whose `Debug` does not print the secret. It lives for one HMAC.
    async fn signing_secret(&self, team: TeamId, webhook: Uuid) -> WorkerResult<ApiKey>;

    /// Record what an attempt did, and let the row decide what state that leaves it in.
    ///
    /// One method, so the delivery status and the endpoint's failure streak move together. The
    /// streak advances once per delivery that ends `failed`, so
    /// [`FAILURE_LIMIT`](looptake_db::webhooks::FAILURE_LIMIT) counts events, not attempts.
    async fn record_attempt(
        &self,
        team: TeamId,
        delivery: Uuid,
        webhook: Uuid,
        outcome: &AttemptOutcome,
    ) -> WorkerResult<DeliveryProgress>;
}

// -------------------------------------------------------------------------------------------
// Trends
// -------------------------------------------------------------------------------------------

/// One reading from a trend feed, before it is an [`looptake_core::Trend`].
///
/// No id or observation instant: the worker mints them from the injected entropy and clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendObservation {
    /// What kind of thing it is.
    pub kind: TrendKind,
    /// What it is called, as the platform spells it.
    pub title: String,
    /// How big it is, in whatever [`TrendKind::metric_label`] counts.
    pub metric: i64,
}

/// Where the daily trend refresh gets its readings.
///
/// A deployment points this at a licensed data source, or a self-hosted install pushes readings
/// into the job payload. See [`crate::jobs::trends`].
#[async_trait]
pub trait TrendFeed: Send + Sync + fmt::Debug {
    /// The feed's short name, for error attribution and the job result.
    fn name(&self) -> &'static str;

    /// Today's readings for one platform.
    ///
    /// Returns [`ProviderError`](looptake_providers::ProviderError) so the retriable/terminal split
    /// matches every other outbound call.
    async fn observe(&self, platform: Platform) -> ProviderResult<Vec<TrendObservation>>;
}

/// The trend library's storage. Unscoped: trends belong to no tenant.
#[async_trait]
pub trait TrendStore: Send + Sync + fmt::Debug {
    /// Upsert today's observations, returning how many rows were written.
    async fn record(&self, observations: &[NewObservation]) -> WorkerResult<usize>;

    /// The library as it stands, newest first.
    async fn recent(&self, platform: Option<Platform>, limit: i64) -> WorkerResult<Vec<Trend>>;

    /// Drop observations older than `keep_from`, returning how many went.
    async fn prune(&self, keep_from: NaiveDate) -> WorkerResult<u64>;
}

/// Retention on the `sessions` table. Unscoped: a session belongs to a person, not to a tenant.
///
/// Delete only, by design: the worker must not read session metadata (token digest, address,
/// browser string), since it sends data to third-party providers.
#[async_trait]
pub trait SessionStore: Send + Sync + fmt::Debug {
    /// Delete at most `limit` sessions that expired or were revoked before `before`. Returns how
    /// many rows went.
    ///
    /// `limit` bounds one statement; the caller issues several. An unbounded delete would stall
    /// logins. See `looptake_db::sessions::delete_expired`.
    async fn delete_expired_sessions(&self, before: DateTime<Utc>, limit: i64)
    -> WorkerResult<u64>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(views: i64, likes: i64) -> PostTarget {
        PostTarget {
            id: Uuid::nil(),
            post_id: PostId::nil(),
            account_id: AccountId::nil(),
            status: PostStatus::Posted,
            platform_post_id: Some("vv_1".to_owned()),
            post_url: None,
            last_error: None,
            copy: looptake_core::CopyOverride::default(),
            views,
            likes,
            comments: 3,
            shares: 4,
            saves: 5,
            analytics_fetched_at: None,
            published_at: None,
        }
    }

    #[test]
    fn a_metric_the_network_does_not_report_keeps_its_last_known_value() {
        // ViceVox reports no saves, and some networks no shares; writing zero would look like a
        // real zero.
        let previous = target(1_000, 50);
        let fresh = Insights {
            views: Some(1_500),
            likes: Some(80),
            comments: Some(9),
            shares: None,
            saves: None,
            fetched_at: DateTime::UNIX_EPOCH,
        };
        let merged = AnalyticsSnapshot::merge(&previous, &fresh);
        assert_eq!(merged.views, 1_500);
        assert_eq!(merged.likes, 80);
        assert_eq!(merged.comments, 9);
        assert_eq!(
            merged.shares, 4,
            "an unreported metric must not become zero"
        );
        assert_eq!(merged.saves, 5);
    }

    #[test]
    fn an_empty_reading_changes_nothing_but_the_timestamp() {
        // A post that reports no counts yet looks like this; the row keeps the last observed numbers.
        let previous = target(2_000, 100);
        let fresh = Insights::empty(DateTime::UNIX_EPOCH);
        let merged = AnalyticsSnapshot::merge(&previous, &fresh);
        assert_eq!(merged.views, 2_000);
        assert_eq!(merged.likes, 100);
        assert_eq!(merged.fetched_at, DateTime::UNIX_EPOCH);
    }

    #[test]
    fn refund_subjects_round_trip_and_are_distinct() {
        // The ledger's uniqueness index keys on this token; a collision would let one object be
        // refunded under two kinds.
        let mut seen = std::collections::BTreeSet::new();
        for subject in UsageSubject::ALL {
            assert!(seen.insert(subject.as_str()), "duplicate {subject}");
            assert_eq!(UsageSubject::parse(subject.as_str()), Some(subject));
        }
        assert_eq!(UsageSubject::parse("nonsense"), None);
    }

    #[test]
    fn a_failure_that_had_a_handle_keeps_it() {
        // The handle is the only thing that lets an operator ask ViceVox what happened.
        let outcome = PublishOutcome::failed("the post was refused").with_remote_id("vv_9");
        assert_eq!(outcome.status, PostStatus::Failed);
        assert_eq!(outcome.remote_id.as_deref(), Some("vv_9"));
        assert!(outcome.published_at.is_none());
    }
}

// -------------------------------------------------------------------------------------------
// Notifications and brand kits
// -------------------------------------------------------------------------------------------

// -------------------------------------------------------------------------------------------
// Auto top-up
// -------------------------------------------------------------------------------------------

/// Who a team notification can reach, and how the team signs its mail.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Audience {
    pub recipients: Vec<looptake_db::notifications::Recipient>,
    /// White-label sender, when the team has one switched on and its plan allows it.
    pub sender: Option<looptake_providers::email::templates::Sender>,
    /// Whether the team ever ran a job.
    pub active: bool,
}

/// Read the people a team notification can go to.
#[async_trait]
pub trait NotifyStore: Send + Sync + fmt::Debug {
    async fn audience(&self, team: TeamId) -> WorkerResult<Audience>;

    /// Take a member's one mail about usage in three days, and make the token of its unsubscribe
    /// link. `None` when the last such mail is too recent.
    async fn nudge(
        &self,
        team: TeamId,
        user: looptake_core::UserId,
        event: looptake_db::notifications::Event,
        at: DateTime<Utc>,
        entropy: &dyn looptake_core::Entropy,
    ) -> WorkerResult<Option<String>>;
}

/// Read a workspace's brand kit, with its logo resolved to a media source.
#[async_trait]
pub trait BrandKitStore: Send + Sync + fmt::Debug {
    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<Option<looptake_core::BrandKit>>;
}

/// Elements a job fills in: a product read from its page. See `looptake_db::elements`.
#[async_trait]
pub trait ElementWriter: Send + Sync + fmt::Debug {
    /// Write the next version of an element and make it current. A missing element is
    /// `NotFound`: the customer deleted it while the job ran.
    async fn revise_element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        body: &looptake_core::ElementBody,
        note: &str,
    ) -> WorkerResult<()>;
}
