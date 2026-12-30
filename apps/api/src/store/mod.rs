//! The data port: what a handler may ask of storage, and nothing else.
//!
//! Handlers speak to these traits, so HTTP-layer behaviour is testable without a database. [`pg`]
//! implements them over `looptake-db`; [`memory`] over `BTreeMap`s. Methods are use cases, not
//! CRUD: work that must be atomic is one method, so it can be one transaction. Both implementations
//! return lists in the published order (newest first).

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use looptake_core::{
    AccountId, AccountStatus, ApiKeyId, AssetId, AutomationId, ContentId, Format, GenerationId,
    GenerationStatus, InfluencerId, JobId, Platform, PostId, PostStatus, Quota, TeamId, TrendKind,
    UserId, VideoId, WorkspaceId,
};
use looptake_db::{DbError, Page, Paginated};
use uuid::Uuid;

pub mod admin;
pub mod memory;
pub mod pg;
pub mod providers;
pub mod vicevox;

pub use admin::AdminStore;
pub use providers::ProviderStore;
pub use vicevox::ViceVoxStore;

pub use memory::MemoryStore;
pub use pg::PgStore;

/// Every store method fails the same way the database does.
///
/// `DbError` already maps onto the published error types, which the worker and CLI also read.
pub type Result<T> = std::result::Result<T, DbError>;

/// The rows an automation's post listing will page through before giving up.
///
/// Filtered reads of an automation's posts are assembled in memory (the schema filters by
/// automation or by status, not both); this caps that scan.
pub const MAX_AUTOMATION_SCAN: usize = 1_000;

/// What `posts.render_status` starts at, given the content row the new post names.
///
/// Both stores call this so they agree. `None` (no content row, or one this scope cannot read) is
/// `Ready`: nothing would ever queue a render for it.
#[must_use]
pub const fn initial_post_render_status(
    content: Option<looptake_core::RenderStatus>,
) -> looptake_core::RenderStatus {
    match content {
        None => looptake_core::RenderStatus::Ready,
        Some(status) => status,
    }
}

// ─────────────────────────────── command shapes ───────────────────────────────

/// Everything a sign-up creates, in one transaction: the user, their team, the owner membership
/// and the first workspace.
///
/// One method, so a crash cannot leave a user with no team. A new team starts on Free.
#[derive(Debug, Clone)]
pub struct NewTenant {
    pub user: looptake_db::users::NewUser,
    pub team_id: TeamId,
    pub team_name: String,
    pub team_slug: String,
    pub membership_id: Uuid,
    /// The first workspace. `None` when the sign-up carried no website, which is allowed: the
    /// dashboard's first screen is the one that asks for it.
    pub workspace: Option<looptake_db::workspaces::NewWorkspace>,
}

/// What a sign-up produced.
#[derive(Debug, Clone)]
pub struct Tenant {
    pub user: looptake_db::users::User,
    pub team: looptake_db::teams::Team,
    pub workspace: Option<looptake_db::workspaces::Workspace>,
}

/// A usage reservation, taken **before** the work and settled by the worker when the work ends.
///
/// The store takes it in the same transaction as the rows it pays for, under the team's row lock
/// (`looptake_db::usage::reserve`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reservation {
    /// The ledger row's id, minted by the caller so the response can name it.
    pub entry_id: Uuid,
    pub kind: looptake_core::UsageKind,
    pub lane: looptake_core::Lane,
    /// Micro-USD, already multiplied out by [`looptake_core::UsageKind::cost`].
    pub micros: i64,
    /// What the usage is against, so the settle can find it.
    pub ref_id: Uuid,
    pub ref_kind: &'static str,
    /// The team's allowance, as the meter checks it.
    pub terms: looptake_db::usage::Terms,
}

/// A studio render request: the content row, the render row, the reservation and the job, all of
/// which must land together or not at all.
#[derive(Debug, Clone)]
pub struct StudioReservation {
    pub workspace_id: WorkspaceId,
    pub content_id: ContentId,
    pub format: Format,
    pub studio_id: Uuid,
    pub kind: looptake_db::content::StudioKind,
    /// The caller's body, stored verbatim so the worker renders what was asked for rather than
    /// what a lossy projection of it remembered.
    pub request: serde_json::Value,
    pub influencer_id: Option<InfluencerId>,
    pub name: Option<String>,
    pub reservation: Reservation,
    pub job: looptake_db::jobs::NewJob,
}

/// A prompt-first video: the row, its reservation and the job, in one transaction.
#[derive(Debug, Clone)]
pub struct CreationReservation {
    pub creation: looptake_db::creations::NewCreation,
    /// `None` when nothing is charged up front.
    pub reservation: Option<Reservation>,
    pub job: looptake_db::jobs::NewJob,
}

/// An influencer preview: the row, its subject's consent, its reservation and the render job.
///
/// The consent record lands in the same transaction, so a likeness of a real person never exists
/// without its release.
#[derive(Debug, Clone)]
pub struct InfluencerReservation {
    pub influencer: looptake_db::influencers::NewInfluencer,
    /// The attestation, for a likeness of a real person.
    ///
    /// `None` for a wholly synthetic character: there is no subject. That claim is recorded in
    /// `audit`, which is append-only.
    pub consent: Option<looptake_db::influencers::consent::NewConsentRecord>,
    /// The audit entry, written in the same transaction. Every likeness that comes into existence
    /// leaves one, whatever its subject.
    pub audit: looptake_db::audit::NewAuditEntry,
    pub reservation: Reservation,
    pub job: looptake_db::jobs::NewJob,
    /// The most likenesses this workspace may hold, from the team's plan.
    ///
    /// Checked inside the transaction after the debit, which holds the team's row lock, so
    /// concurrent creates cannot exceed the cap. A refusal rolls the debit back.
    pub cap: looptake_core::Quota,
}

/// A talking-head video: the row, its reservation and the job.
#[derive(Debug, Clone)]
pub struct VideoReservation {
    pub video: looptake_db::influencers::NewInfluencerVideo,
    pub reservation: Reservation,
    pub job: looptake_db::jobs::NewJob,
}

/// One model's share of a Lab run: the item, its reservation and its job.
#[derive(Debug, Clone)]
pub struct LabItemReservation {
    pub item: looptake_db::lab::NewLabItem,
    /// Against the item's id, so its settlement refunds against its own spend.
    pub reservation: Reservation,
    pub job: looptake_db::jobs::NewJob,
}

/// A Lab run: the run, every item, every item's debit and job, all of which land together or not
/// at all.
#[derive(Debug, Clone)]
pub struct LabReservation {
    pub run: looptake_db::lab::NewLabRun,
    pub items: Vec<LabItemReservation>,
    /// The most items the team may have queued or running at once, these included.
    ///
    /// Not the parallel-job limit: past that, items wait as `queued` and the worker starts them in
    /// order. This cap only bounds the queue. Checked inside the transaction after the debits,
    /// which hold the team's row lock, so concurrent runs see each other. A refusal is
    /// [`looptake_db::DbError::QuotaExhausted`] with [`LAB_QUEUE_METRIC`] and rolls the debits back.
    pub queue_limit: u32,
}

/// The metric a run refused at the queue cap names.
pub const LAB_QUEUE_METRIC: &str = "lab_queue";

/// The queue cap both stores check: `active` items already in flight plus `wanted` more.
///
/// # Errors
///
/// [`looptake_db::DbError::QuotaExhausted`] past the cap.
pub fn within_queue_limit(active: i64, wanted: usize, limit: u32) -> Result<()> {
    let wanted = i64::try_from(wanted).unwrap_or(i64::MAX);
    if active.saturating_add(wanted) > i64::from(limit) {
        return Err(DbError::QuotaExhausted {
            metric: LAB_QUEUE_METRIC,
        });
    }
    Ok(())
}

/// Fold what an influencer's deletion took into the audit entry that records it.
///
/// Shared by both stores. Keys are camelCase because `audit_log.metadata` is served verbatim.
/// These counts are the only record of the delete that outlives it; `postsUnlinked` counts the
/// posts whose `influencer_id` was set null. Generations, renders and automations are not counted.
fn deletion_metadata(
    mut audit: looptake_db::audit::NewAuditEntry,
    deleted: looptake_db::influencers::Deleted,
) -> looptake_db::audit::NewAuditEntry {
    if let Some(object) = audit.metadata.as_object_mut() {
        object.insert("videosDeleted".to_owned(), deleted.videos.into());
        object.insert(
            "consentRecordsDeleted".to_owned(),
            deleted.consent_records.into(),
        );
        object.insert("postsUnlinked".to_owned(), deleted.posts_unlinked.into());
    }
    audit
}

/// The filters `GET /posts` accepts.
#[derive(Debug, Clone, Default)]
pub struct PostFilter {
    pub status: Option<PostStatus>,
    /// The review queue. Separate from `status`: a post can be `scheduled` and pending approval.
    pub approval: Option<looptake_db::posts::ApprovalFilter>,
    pub automation_id: Option<AutomationId>,
    /// One likeness, so the posts published under it can be listed when consent is withdrawn.
    pub influencer_id: Option<InfluencerId>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

/// What archiving a workspace stops, as `POST /workspaces/{id}/archive` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WithheldWork {
    /// Posts that hold a slot and will not publish while the workspace is archived.
    ///
    /// Not cancelled: restoring the workspace makes them publishable on the slots they hold.
    pub scheduled_posts: i64,
    /// Launched automations whose next run will refuse to schedule anything.
    ///
    /// Not cancelled: `AutomationStatus::Cancelled` is terminal and would take their posts with it.
    pub launched_automations: i64,
}

/// The filters `GET /assets` accepts.
pub use looptake_db::assets::Filter as AssetFilter;

/// What `PATCH /assets/{id}` may change, with "leave it alone" expressible for each.
///
/// `category` is a nested option: clearing it and not mentioning it are different requests.
#[derive(Debug, Clone, Default)]
pub struct AssetEdit {
    /// A new display name, or `None` to keep the one it has.
    pub name: Option<String>,
    /// `Some(Some(..))` to file it, `Some(None)` to clear the grouping, `None` to leave it.
    pub category: Option<Option<String>>,
    /// Whether the Turbo formats may draw on it, or `None` to leave that alone.
    pub turbo_enabled: Option<bool>,
    /// The customer's liked mark, or `None` to leave it alone.
    pub liked: Option<bool>,
}

impl AssetEdit {
    /// Whether anything about the label changed, which is the half [`looptake_db::assets::rename`]
    /// writes. Turbo membership and the liked mark are other statements and not this question.
    #[must_use]
    pub const fn touches_label(&self) -> bool {
        self.name.is_some() || self.category.is_some()
    }

    /// Whether the request asked for nothing at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        !self.touches_label() && self.turbo_enabled.is_none() && self.liked.is_none()
    }
}

/// What a delete leaves behind for its caller to clean up.
///
/// The workspace comes back with the key because the object prefix needs both and the row is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedAsset {
    /// Which workspace's library it was in.
    pub workspace_id: WorkspaceId,
    /// The object to remove from the bucket, when there was one. `None` for a row the ingest never
    /// reached — its bytes were never ours and are still at the customer's own address.
    pub storage_key: Option<String>,
}

/// What `PATCH /webhooks/{id}` may change, with "leave it alone" expressible for each.
///
/// No `description` field: nothing in the product reads or serves it.
#[derive(Debug, Clone, Default)]
pub struct WebhookEdit {
    /// A new HTTPS URL, or `None` to keep the one it has.
    pub url: Option<String>,
    /// The complete new event list, or `None` to leave the subscription alone. Replaces rather
    /// than merges: "stop sending me `post.failed`" has no other spelling.
    pub events: Option<Vec<String>>,
    /// `Some(true)` resumes an endpoint **and** clears any disablement, `Some(false)` pauses it,
    /// `None` leaves the switch alone.
    pub active: Option<bool>,
}

impl WebhookEdit {
    /// Whether the request asked for nothing at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.url.is_none() && self.events.is_none() && self.active.is_none()
    }
}

/// The filters `GET /analytics/posts` accepts.
#[derive(Debug, Clone)]
pub struct PerformanceQuery {
    /// The account network, such as `tiktok`.
    pub network: Option<&'static str>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub sort: looptake_db::analytics::PostSort,
    pub order: looptake_db::analytics::SortOrder,
}

/// What an automation cancellation did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelOutcome {
    pub cancelled_posts: u64,
    pub kept_posts: u64,
}

/// What resuming a held automation did.
///
/// `shifted_posts` is split exactly across the other four, decided by the queue's
/// `job_queue_dedupe_key` (`0019`):
///
/// * [`Self::rearmed`] — a pending publisher held the key; its `run_at` was moved. A second
///   enqueue would be swallowed by the dedupe and publish at the old instant.
/// * [`Self::queued`] — no live job held the key (its slot passed during the hold), so one was
///   queued.
/// * [`Self::not_owed`] — nothing to send yet; its render will queue the publisher. See
///   [`crate::jobs::publisher_is_owed`].
/// * [`Self::held_by_a_worker`] — a running publisher holds the key; it re-reads the scheduled
///   time and skips, and `post.reconcile` queues it later. Normally zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResumeOutcome {
    /// Posts whose instant moved, which is every post the run still had waiting.
    pub shifted_posts: u64,
    /// Of those, the ones whose queued publisher was moved with them.
    pub rearmed: u64,
    /// Of those, the ones that needed a publisher queued.
    pub queued: u64,
    /// Of those, the ones a worker is holding right now.
    pub held_by_a_worker: u64,
    /// Of those, the ones with nothing to publish yet, whose render owes them a publisher.
    pub not_owed: u64,
    /// How long the hold lasted, to the second. `now - paused_at`.
    pub held_for: chrono::TimeDelta,
    /// The earliest instant the resumed calendar now holds.
    pub first_post_at: Option<DateTime<Utc>>,
}

/// Where an idempotency key stands. Mirrors [`looptake_db::idempotency::Idempotency`] so the
/// memory implementation need not construct a database type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyState {
    /// First use. The caller owns the key and must complete or release it.
    Fresh,
    /// Same key, same body, and the response is already known.
    Replay {
        status_code: i32,
        body: serde_json::Value,
    },
    /// Same key, same body, and the first attempt has not answered yet.
    InFlight,
    /// Same key, different body: a 409.
    Mismatch,
}

// ─────────────────────────────── the traits ───────────────────────────────

/// Sessions, users, teams' members and API keys: everything that answers "who is this".
#[async_trait::async_trait]
pub trait IdentityStore: Send + Sync {
    /// Resolve a key by the SHA-256 of its secret. Returns `None` for an unknown digest.
    ///
    /// Revocation and expiry are **not** filtered here — the record carries them and
    /// [`looptake_db::api_keys::AuthenticatedKey::is_usable`] decides, so there is one definition of
    /// "usable" and the extractor applies it rather than reimplementing it.
    async fn authenticate_key(
        &self,
        key_hash: &[u8],
    ) -> Result<Option<looptake_db::api_keys::AuthenticatedKey>>;

    /// Record that a key was used. Best effort: a failure here must not fail the request.
    async fn touch_key(&self, id: ApiKeyId, at: DateTime<Utc>) -> Result<()>;

    async fn create_api_key(
        &self,
        team: TeamId,
        new: looptake_db::api_keys::NewApiKey,
    ) -> Result<looptake_db::api_keys::ApiKeyRecord>;

    async fn list_api_keys(&self, team: TeamId)
    -> Result<Vec<looptake_db::api_keys::ApiKeyRecord>>;

    async fn revoke_api_key(&self, team: TeamId, id: ApiKeyId, at: DateTime<Utc>) -> Result<bool>;

    /// Relabel a key, returning the row as it now reads.
    ///
    /// `None` when this team has no such key or it is revoked: a revoked key's name is incident
    /// evidence and must not change.
    async fn rename_api_key(
        &self,
        team: TeamId,
        id: ApiKeyId,
        name: &str,
    ) -> Result<Option<looptake_db::api_keys::ApiKeyRecord>>;

    async fn find_user_by_email(&self, email: &str) -> Result<Option<looptake_db::users::User>>;

    async fn find_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>>;

    /// Create the user, the team, the membership and the first workspace together.
    async fn create_tenant(&self, new: NewTenant) -> Result<Tenant>;

    async fn record_login(&self, id: UserId, at: DateTime<Utc>) -> Result<()>;

    /// Replace the password hash and end every session this user has. Returns how many were live.
    ///
    /// One method, so a handler cannot rotate the password and leave old sessions alive. Not
    /// atomic (the identity tables have no transaction); sessions are revoked first, so a partial
    /// failure signs the user out rather than leaving old sessions behind a new password.
    async fn change_password(
        &self,
        id: UserId,
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<u64>;

    /// Every session this user has, newest activity first, dead ones included.
    ///
    /// Capped by [`looptake_db::sessions::LIST_LIMIT`]. `current` sorts first so the cap cannot
    /// drop it.
    async fn user_sessions(
        &self,
        id: UserId,
        current: Uuid,
    ) -> Result<Vec<looptake_db::sessions::Session>>;

    /// How many of this user's other sessions are signed in, **uncapped**.
    ///
    /// Not derived from [`Self::user_sessions`], whose list is capped.
    async fn count_live_other_sessions(
        &self,
        id: UserId,
        keep: Uuid,
        now: DateTime<Utc>,
    ) -> Result<i64>;

    /// Sign out every session of this user except `keep`. Returns how many were live.
    ///
    /// Separate from [`Self::change_password`], which must always end every session.
    async fn revoke_other_sessions(&self, id: UserId, keep: Uuid, at: DateTime<Utc>)
    -> Result<u64>;

    /// Store a sealed TOTP secret without confirming it. An unconfirmed secret is not a second
    /// factor — see [`looptake_db::users::User::has_totp`].
    ///
    /// `false` means a confirmed enrolment already stands and nothing was written; only
    /// [`Self::disable_totp`] removes a factor.
    async fn start_totp(&self, id: UserId, sealed_secret: &[u8]) -> Result<bool>;

    /// Confirm enrolment and store its recovery codes, hashed, as one act.
    ///
    /// `code_hashes` pairs a caller-minted row id with the SHA-256 of one code.
    async fn confirm_totp(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        code_hashes: &[(Uuid, String)],
    ) -> Result<()>;

    /// Spend one recovery code by its hash. `false` means it was not this user's, or was spent.
    async fn redeem_recovery_code(
        &self,
        id: UserId,
        code_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<bool>;

    /// How many of this user's recovery codes are unspent.
    async fn recovery_codes_remaining(&self, id: UserId) -> Result<i64>;

    /// Remove the second factor and its recovery codes, as one act.
    ///
    /// The `bool` is not "was enrolled": the statement matches on `id` alone, so `false` only means
    /// *no such user*. Read `has_totp()` first to know whether a factor was removed.
    async fn disable_totp(&self, id: UserId) -> Result<bool>;

    /// Replace this person's display name and avatar.
    ///
    /// Both are always written: `None` clears. The caller passes through unchanged fields.
    /// `false` means the account is closed.
    async fn set_profile(
        &self,
        id: UserId,
        display_name: Option<&str>,
        avatar_url: Option<&str>,
    ) -> Result<bool>;

    /// Close an account: redact the `users` row and drop its recovery codes, as one act.
    ///
    /// Closes a person, never a team: memberships and team data survive. See
    /// `looptake_db::users::soft_delete`. `false` means the account was already closed.
    async fn close_account(&self, id: UserId, at: DateTime<Utc>) -> Result<bool>;

    async fn create_session(
        &self,
        new: looptake_db::sessions::NewSession,
    ) -> Result<looptake_db::sessions::Session>;

    /// A live session for this token digest, or `None`. Revoked and expired sessions are already
    /// excluded.
    async fn find_session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::sessions::Session>>;

    async fn touch_session(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<()>;

    async fn revoke_session(&self, id: Uuid, at: DateTime<Utc>) -> Result<()>;

    /// Every team this person belongs to, oldest membership first.
    ///
    /// On [`IdentityStore`] because the caller does not know a team yet. Capped at
    /// `looptake_db::teams::members::MEMBERSHIP_LIMIT`; `0042_own_memberships.sql` admits the rows.
    async fn memberships(
        &self,
        user: UserId,
    ) -> Result<Vec<looptake_db::teams::members::TeamMember>>;

    /// Point a live session at another team, and remember it as where this person lands next time.
    ///
    /// **The caller must have proved membership of `team` first**; this only writes. Two
    /// non-atomic statements: the session first, then `users.last_team_id` (a preference).
    /// `false` means the session is revoked, expired or gone: a 401.
    async fn switch_team(&self, session: Uuid, user: UserId, team: TeamId) -> Result<bool>;
}

/// Teams, their members and their workspaces.
#[async_trait::async_trait]
pub trait TenantStore: Send + Sync {
    async fn team(&self, team: TeamId) -> Result<looptake_db::teams::Team>;

    async fn rename_team(
        &self,
        team: TeamId,
        name: &str,
        slug: &str,
    ) -> Result<looptake_db::teams::Team>;

    /// Members with the user rows they name, because every screen that lists membership lists an
    /// email address and a second round trip per member is a screen that loads in a second.
    async fn members(
        &self,
        team: TeamId,
    ) -> Result<
        Vec<(
            looptake_db::teams::members::TeamMember,
            Option<looptake_db::users::User>,
        )>,
    >;

    async fn membership(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<Option<looptake_db::teams::members::TeamMember>>;

    /// Stamp `accepted_at` on a pending invitation. `false` when it was already accepted.
    ///
    /// Idempotent in the statement. Called by the team switch: choosing to work in the team is the
    /// acceptance.
    async fn accept_membership(
        &self,
        team: TeamId,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<bool>;

    async fn add_member(
        &self,
        team: TeamId,
        id: Uuid,
        user: UserId,
        role: looptake_db::teams::members::Role,
        invited_by: Option<UserId>,
        invited_at: DateTime<Utc>,
    ) -> Result<looptake_db::teams::members::TeamMember>;

    async fn set_member_role(
        &self,
        team: TeamId,
        user: UserId,
        role: looptake_db::teams::members::Role,
    ) -> Result<looptake_db::teams::members::TeamMember>;

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<()>;

    async fn owner_count(&self, team: TeamId) -> Result<i64>;

    async fn workspaces(&self, team: TeamId) -> Result<Vec<looptake_db::workspaces::Workspace>>;

    async fn workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace>;

    async fn default_workspace(
        &self,
        team: TeamId,
    ) -> Result<Option<looptake_db::workspaces::Workspace>>;

    async fn create_workspace(
        &self,
        team: TeamId,
        new: looptake_db::workspaces::NewWorkspace,
    ) -> Result<looptake_db::workspaces::Workspace>;

    /// Live workspaces only, against `Limits::workspaces`. Archiving frees the slot.
    async fn count_workspaces(&self, team: TeamId) -> Result<i64>;

    /// The team's workspace holding `slug`, matched case-insensitively like `workspaces_slug_key`.
    ///
    /// Only for `PATCH /workspaces/{id}` to report a taken handle; not for addressing a workspace.
    async fn workspace_by_slug(
        &self,
        team: TeamId,
        slug: &str,
    ) -> Result<Option<looptake_db::workspaces::Workspace>>;

    /// Apply a partial update and answer with the row as it now reads.
    ///
    /// Nullable fields stay `Option<Option<String>>` so "leave it" and "clear it" stay distinct.
    async fn update_workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
        patch: looptake_db::workspaces::WorkspacePatch,
    ) -> Result<looptake_db::workspaces::Workspace>;

    /// Archive a workspace: it stops accepting work and gives up the default flag.
    ///
    /// Nothing inside it is cancelled. See `looptake_db::workspaces::archive` for why, and
    /// `apps/worker/src/jobs/publish.rs` for what stops the work instead.
    async fn archive_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::workspaces::Workspace>;

    /// Un-archive a workspace. It does not regain the default flag.
    async fn restore_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace>;

    /// Point every request that omits `workspaceId` at this workspace.
    ///
    /// `NotFound`, before anything commits, when the id is not a live workspace of this team.
    async fn set_default_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace>;

    /// What archiving this workspace would stop, counted so the response can say so.
    ///
    /// Posts and automations are counted apart because they resume differently.
    async fn withheld_by_archiving(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<WithheldWork>;

    /// Turn the approval requirement on or off for one workspace.
    ///
    /// Its own method so it cannot change by accident alongside a rename. Touches one column,
    /// never a post.
    async fn set_workspace_approval(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        required: bool,
    ) -> Result<looptake_db::workspaces::Workspace>;

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<looptake_db::brand::StoredBrandContext>>;

    /// Throw a workspace's brand context away. `false` when there was none.
    async fn delete_brand_context(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool>;

    /// A page of the team's audit log, newest first.
    async fn audit(
        &self,
        team: TeamId,
        filter: &AuditFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::audit::AuditEntry>>;

    /// Everything ever recorded about one object, newest first, capped.
    ///
    /// Uses the `(team_id, target_type, target_id)` index from `0023`; not paged.
    async fn audit_for_target(
        &self,
        team: TeamId,
        target_type: &str,
        target_id: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::audit::AuditEntry>>;
}

/// The filters a compliance question asks of the audit log.
///
/// Every field optional and `None` meaning "no restriction", which is exactly what
/// `looptake_db::audit::SELECT_ENTRIES` does with a null bind. The window is **half-open**: `from`
/// is inclusive and `to` is exclusive, so two adjacent months requested one after the other
/// neither repeat a row nor skip one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    /// One dotted action name, matched exactly.
    pub action: Option<String>,
    /// One actor — a user id or an API key id, as `actor_id` stores it.
    pub actor_id: Option<Uuid>,
    /// Inclusive lower bound on `created_at`.
    pub from: Option<DateTime<Utc>>,
    /// Exclusive upper bound on `created_at`.
    pub to: Option<DateTime<Utc>>,
}

/// What a new short link needs. UTM fields are named so source and medium cannot be transposed.
#[derive(Debug, Clone)]
pub struct NewAttributionLink {
    /// The row id, minted by the caller from the injected entropy.
    pub id: Uuid,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The post it attributes.
    pub post_id: Option<PostId>,
    /// The path segment, 4-32 URL-safe characters.
    pub slug: String,
    /// Where it sends people.
    pub target_url: String,
    /// `utm_source`, which is the network the post went to.
    pub utm_source: Option<String>,
    /// `utm_medium`.
    pub utm_medium: Option<String>,
    /// `utm_campaign`.
    pub utm_campaign: Option<String>,
}

/// The library: social accounts, assets, influencers and the trend feed.
#[async_trait::async_trait]
pub trait CatalogStore: Send + Sync {
    async fn accounts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<AccountStatus>,
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>>;

    async fn accounts_by_id(
        &self,
        team: TeamId,
        ids: &[AccountId],
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>>;

    /// Connect an account, or refresh the connection that already exists.
    ///
    /// `cap` is the team's `Limits::accounts`; the count and the insert are one transaction.
    /// `DbError::QuotaExhausted { metric: "accounts" }` when there is no slot.
    async fn connect_account(
        &self,
        team: TeamId,
        new: looptake_db::accounts::NewAccount,
        cap: looptake_core::Quota,
    ) -> Result<looptake_db::accounts::SocialAccount>;

    /// Disconnect an account: mark it revoked **and clear the key it holds**.
    ///
    /// The row stays because posts still name it. Disconnecting must delete the sealed `ViceVox`
    /// key; an implementation that leaves it behind is wrong.
    async fn revoke_account(&self, team: TeamId, id: AccountId) -> Result<()>;

    /// Live connections this team holds, against `Limits::accounts`. Per team, not per workspace.
    ///
    /// [`Self::connect_account`] enforces the cap.
    async fn count_connected(&self, team: TeamId) -> Result<i64>;

    async fn assets(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: AssetFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::assets::Asset>>;

    async fn create_asset(
        &self,
        team: TeamId,
        new: looptake_db::assets::NewAsset,
    ) -> Result<looptake_db::assets::Asset>;

    /// Re-sign a row whose presigned URL has aged out, and record when the new one dies.
    ///
    /// Called by the read path. `looptake_db::assets::refresh_url` refuses rows we hold no object
    /// for, so this cannot overwrite a customer's own URL.
    async fn refresh_asset_url(
        &self,
        team: TeamId,
        id: AssetId,
        url: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()>;

    /// Apply a `PATCH /assets/{id}` in one transaction and return the row as it now stands.
    ///
    /// `DbError::NotFound` for another team's asset, the same as for a missing one.
    async fn update_asset(
        &self,
        team: TeamId,
        id: AssetId,
        edit: &AssetEdit,
    ) -> Result<looptake_db::assets::Asset>;

    /// Delete the row, and report the object the caller now has to remove.
    ///
    /// Row first, object second: a failed object delete leaves an orphan a prefix sweep can find,
    /// not a row with no file.
    async fn delete_asset(&self, team: TeamId, id: AssetId) -> Result<DeletedAsset>;

    /// One asset.
    async fn asset(&self, team: TeamId, id: AssetId) -> Result<looptake_db::assets::Asset>;

    async fn influencers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        niche: Option<&str>,
        search: Option<&str>,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::Influencer>>;

    async fn influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
    ) -> Result<looptake_db::influencers::Influencer>;

    /// Create an influencer, record what its subject consented to, reserve its usage and queue
    /// the preview, atomically.
    async fn create_influencer(
        &self,
        team: TeamId,
        reservation: InfluencerReservation,
    ) -> Result<looptake_db::influencers::Influencer>;

    /// Delete an influencer and audit the deletion, atomically, reporting what the cascade took.
    ///
    /// The cascade removes the consent history, so the audit entry, with the counts in
    /// [`looptake_db::influencers::Deleted`], is the only record left.
    async fn delete_influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::Deleted>;

    /// Append a consent decision, move the likeness's status to match, and audit it — atomically.
    /// The record names an influencer or a character element.
    ///
    /// A record without the status change would be a withdrawal that stops nothing, and an audit
    /// row for a rolled-back decision would be false.
    async fn record_consent(
        &self,
        team: TeamId,
        record: looptake_db::influencers::consent::NewConsentRecord,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::consent::ConsentRecord>;

    /// One likeness's consent history, newest first. Every record, never only the latest.
    async fn consent_history(
        &self,
        team: TeamId,
        target: looptake_db::influencers::consent::ConsentTarget,
    ) -> Result<Vec<looptake_db::influencers::consent::ConsentRecord>>;

    async fn influencer_videos(
        &self,
        team: TeamId,
        influencer: InfluencerId,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::InfluencerVideo>>;

    async fn video(
        &self,
        team: TeamId,
        id: VideoId,
    ) -> Result<looptake_db::influencers::InfluencerVideo>;

    /// Queue a talking-head render, taking its per-second reservation, atomically.
    async fn create_video(
        &self,
        team: TeamId,
        reservation: VideoReservation,
    ) -> Result<looptake_db::influencers::InfluencerVideo>;

    /// The trend library is not tenant-scoped: it is the same feed for everybody.
    async fn trends(
        &self,
        platform: Option<Platform>,
        kind: Option<TrendKind>,
        page: Page,
    ) -> Result<Paginated<looptake_db::trends::Observation>>;
}

/// Suggestions, accepted content and studio renders.
#[async_trait::async_trait]
pub trait ContentStore: Send + Sync {
    async fn create_generations(
        &self,
        team: TeamId,
        batch: Vec<looptake_db::generations::NewGeneration>,
    ) -> Result<Vec<looptake_db::generations::Generation>>;

    /// Suggestions an automation owns are always excluded, by the schema's own statement.
    async fn generations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<GenerationStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::generations::Generation>>;

    async fn generation(
        &self,
        team: TeamId,
        id: GenerationId,
    ) -> Result<looptake_db::generations::Generation>;

    /// Turn a suggestion into content. Accepting twice returns the first content piece.
    async fn accept_generation(
        &self,
        team: TeamId,
        id: GenerationId,
        content_id: ContentId,
    ) -> Result<looptake_db::content::Content>;

    async fn content(&self, team: TeamId, id: ContentId) -> Result<looptake_db::content::Content>;

    /// Open the content row a media post publishes from.
    ///
    /// Created **`pending`** with no media: the URLs are the customer's until `media.ingest`
    /// fetches them through the SSRF guard and stores our own object key.
    async fn create_media_content(
        &self,
        team: TeamId,
        id: ContentId,
        workspace: WorkspaceId,
        format: Format,
    ) -> Result<looptake_db::content::Content>;

    /// Reserve, create and queue a studio render in one transaction.
    async fn start_studio(
        &self,
        team: TeamId,
        reservation: StudioReservation,
    ) -> Result<looptake_db::content::Content>;

    /// Reserve, create and queue a prompt-first video.
    async fn start_creation(
        &self,
        team: TeamId,
        reservation: CreationReservation,
    ) -> Result<looptake_db::creations::Creation>;

    async fn creation(&self, team: TeamId, id: Uuid) -> Result<looptake_db::creations::Creation>;

    /// Several creations in one transaction: all of them or none.
    async fn start_creations(
        &self,
        team: TeamId,
        reservations: Vec<CreationReservation>,
    ) -> Result<Vec<looptake_db::creations::Creation>>;

    /// Every row of one bulk batch, oldest first.
    async fn creation_batch(
        &self,
        team: TeamId,
        batch: Uuid,
    ) -> Result<Vec<looptake_db::creations::Creation>>;
}

/// The Lab: runs and their items, and looks.
#[async_trait::async_trait]
pub trait LabStore: Send + Sync {
    /// Reserve, create and queue a run in one transaction. See [`LabReservation`].
    async fn start_lab_run(
        &self,
        team: TeamId,
        reservation: LabReservation,
    ) -> Result<looptake_db::lab::RunWithItems>;

    async fn lab_run(&self, team: TeamId, id: Uuid) -> Result<looptake_db::lab::RunWithItems>;

    /// One workspace's runs that pass the query's filters, newest first.
    async fn lab_runs(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: looptake_db::lab::RunQuery,
    ) -> Result<looptake_db::lab::RunPage>;

    /// Like a take or stamp its download, and carry the liked mark to its library copies. `None`
    /// when the team has no succeeded item with this id.
    async fn mark_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        marks: looptake_db::lab::ItemMarks,
    ) -> Result<Option<looptake_db::lab::LabItem>>;

    /// One item and the run it belongs to.
    async fn lab_item(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> Result<(looptake_db::lab::LabRun, looptake_db::lab::LabItem)>;

    /// Items still queued or running, across the team.
    async fn active_lab_items(&self, team: TeamId) -> Result<i64>;

    /// Take a parallel-job slot for an item, as the worker does: under the team's lock, in
    /// creation order, within `slots`.
    async fn claim_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        slots: looptake_db::lab::Slots,
    ) -> Result<looptake_db::lab::ItemClaim>;

    async fn looks(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<looptake_db::lab::Look>>;

    async fn look(&self, team: TeamId, id: Uuid) -> Result<looptake_db::lab::Look>;

    async fn create_look(
        &self,
        team: TeamId,
        new: looptake_db::lab::NewLook,
    ) -> Result<looptake_db::lab::Look>;

    /// `false` when there was nothing to delete.
    async fn delete_look(&self, team: TeamId, id: Uuid) -> Result<bool>;

    /// Write a plan the customer ran and queue its first `lab.chain` job, in one transaction. The
    /// worker starts its steps; nothing is reserved here.
    async fn start_lab_chain(
        &self,
        team: TeamId,
        chain: looptake_db::lab_chains::NewLabChain,
        job: looptake_db::jobs::NewJob,
    ) -> Result<looptake_db::lab_chains::LabChain>;

    async fn lab_chain(&self, team: TeamId, id: Uuid) -> Result<looptake_db::lab_chains::LabChain>;

    /// A workspace's latest plans, newest first, at most `limit`.
    async fn lab_chains(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<looptake_db::lab_chains::LabChain>>;
}

/// A new element and, for a character or a voice, what its likeness leaves behind: one
/// transaction, so a likeness of a real person never exists without its release.
#[derive(Debug, Clone)]
pub struct ElementCreation {
    pub element: looptake_db::elements::NewElement,
    /// The attestation, for a likeness of a real person.
    pub consent: Option<looptake_db::influencers::consent::NewConsentRecord>,
    /// Written for every character and voice, whatever its subject; `None` for a location, prop,
    /// product, outfit or style, which are nobody's likeness.
    pub audit: Option<looptake_db::audit::NewAuditEntry>,
}

/// The next version of an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVersion {
    pub body: looptake_core::ElementBody,
    /// What changed, in the editor's words.
    pub note: String,
    /// The version the editor started from, when they said: a newer current version is a
    /// conflict, so two editors cannot overwrite each other.
    pub based_on: Option<i32>,
}

/// What an edit changes: the content, the handle, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElementEdit {
    Version(NewVersion),
    Handle(looptake_core::Handle),
    Both(NewVersion, looptake_core::Handle),
}

impl ElementEdit {
    /// The version part, if any.
    #[must_use]
    pub const fn version(&self) -> Option<&NewVersion> {
        match self {
            Self::Version(version) | Self::Both(version, _) => Some(version),
            Self::Handle(_) => None,
        }
    }

    /// The handle part, if any.
    #[must_use]
    pub const fn handle(&self) -> Option<&looptake_core::Handle> {
        match self {
            Self::Handle(handle) | Self::Both(_, handle) => Some(handle),
            Self::Version(_) => None,
        }
    }
}

/// Elements and their versions. See `looptake_db::elements`.
#[async_trait::async_trait]
pub trait ElementStore: Send + Sync {
    /// Create an element at version 1, with its consent record and audit entry. A handle the
    /// workspace has is a conflict on `elements_handle_unique`.
    async fn create_element(
        &self,
        team: TeamId,
        creation: ElementCreation,
    ) -> Result<looptake_db::elements::Element>;

    /// A workspace's elements at their current versions, newest first.
    async fn list_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: looptake_db::elements::ElementQuery,
    ) -> Result<Vec<looptake_db::elements::Element>>;

    async fn element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
    ) -> Result<looptake_db::elements::Element>;

    /// The workspace's elements with these handles, at their current versions.
    async fn elements_by_handle(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        handles: Vec<String>,
    ) -> Result<Vec<looptake_db::elements::Element>>;

    /// Every version, newest first.
    async fn element_versions(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
    ) -> Result<Vec<looptake_db::elements::ElementVersion>>;

    async fn element_version(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        version: i32,
    ) -> Result<looptake_db::elements::ElementVersion>;

    /// Apply an edit. A stale `based_on` is a conflict on `element_versions_based_on`.
    async fn edit_element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        edit: ElementEdit,
    ) -> Result<looptake_db::elements::Element>;

    /// `false` when there was nothing to delete.
    async fn delete_element(&self, team: TeamId, id: looptake_core::ElementId) -> Result<bool>;
}

/// OAuth for the hosted MCP server. See `looptake_db::oauth`.
///
/// Clients and pending requests precede a tenant. Codes and tokens are looked up by hash before
/// one; every write to a grant, code or token names the team, as the bearer check found it.
#[async_trait::async_trait]
pub trait OAuthStore: Send + Sync {
    async fn register_oauth_client(
        &self,
        new: looptake_db::oauth::NewClient,
    ) -> Result<looptake_db::oauth::Client>;

    /// Store or refresh a metadata-document client. `None` when the URL already names a
    /// registered client.
    async fn upsert_metadata_client(
        &self,
        new: looptake_db::oauth::NewClient,
    ) -> Result<Option<looptake_db::oauth::Client>>;

    async fn oauth_client_by_client_id(
        &self,
        client_id: &str,
    ) -> Result<Option<looptake_db::oauth::Client>>;

    async fn oauth_client(&self, id: Uuid) -> Result<Option<looptake_db::oauth::Client>>;

    async fn create_oauth_request(
        &self,
        new: looptake_db::oauth::Request,
        now: DateTime<Utc>,
    ) -> Result<looptake_db::oauth::Request>;

    /// A request that has not expired.
    async fn oauth_request(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::oauth::Request>>;

    /// Remove a live request and return it, once.
    async fn take_oauth_request(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::oauth::Request>>;

    /// Store a grant and its first code, together.
    async fn create_oauth_grant(
        &self,
        team: TeamId,
        grant: looptake_db::oauth::NewGrant,
        code: looptake_db::oauth::NewCode,
    ) -> Result<()>;

    /// A code by hash, spent and expired ones included.
    async fn find_oauth_code(
        &self,
        code_hash: &[u8],
    ) -> Result<Option<looptake_db::oauth::CodeRecord>>;

    /// Spend a code and store its tokens, or revoke its grant when it was spent already.
    async fn exchange_oauth_code(
        &self,
        team: TeamId,
        code_hash: &[u8],
        grant: Uuid,
        tokens: Vec<looptake_db::oauth::NewToken>,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::oauth::Exchange>;

    /// A token by hash, revoked, rotated and expired ones included.
    async fn authenticate_oauth_token(
        &self,
        token_hash: &[u8],
    ) -> Result<Option<looptake_db::oauth::TokenRecord>>;

    /// Record that a grant was used. Best effort.
    async fn touch_oauth_grant(&self, grant: Uuid, at: DateTime<Utc>) -> Result<()>;

    /// Spend a refresh token and store its successors, or revoke its grant when it was spent.
    async fn rotate_oauth_refresh(
        &self,
        team: TeamId,
        token: Uuid,
        grant: Uuid,
        tokens: Vec<looptake_db::oauth::NewToken>,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::oauth::Exchange>;

    /// Revoke a grant and every token under it.
    async fn revoke_oauth_grant(&self, team: TeamId, grant: Uuid, at: DateTime<Utc>) -> Result<()>;

    /// Revoke one token.
    async fn revoke_oauth_token(&self, team: TeamId, token: Uuid, at: DateTime<Utc>) -> Result<()>;

    /// The clients this person has live grants for in this team.
    async fn oauth_apps(
        &self,
        team: TeamId,
        user: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::oauth::ConnectedApp>>;

    /// Revoke every grant this person gave one client in this team. Returns how many were live.
    async fn revoke_oauth_app(
        &self,
        team: TeamId,
        user: UserId,
        client: Uuid,
        at: DateTime<Utc>,
    ) -> Result<u64>;
}

/// One row of an imported file, as the store takes it.
///
/// [`ScheduleStore::import_posts`] sets `post.content_id` from `content.id`, so a caller cannot
/// pair a post with the wrong media.
#[derive(Debug, Clone)]
pub struct ImportedPost {
    /// The row `media.ingest` will fetch the customer's video into. Created `pending`, with
    /// nothing on it, exactly as `create_media_content` creates one.
    pub content: looptake_db::content::NewContent,
    /// The post. Its `content_id` is overwritten by the store; whatever the caller put there is
    /// ignored.
    pub post: looptake_db::posts::NewPost,
}

/// Posts, their targets, the calendar and automations.
#[async_trait::async_trait]
pub trait ScheduleStore: Send + Sync {
    /// Create a post and its targets, for a real audience. See [`Self::create_post_in`].
    async fn create_post(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
    ) -> Result<looptake_db::posts::PostWithTargets>;

    /// Create a post and its targets for a named audience.
    ///
    /// `sandbox` is whether the calling credential may reach a platform; it describes the caller,
    /// not the post. The default body ignores it (`sandbox = false`); [`pg::PgStore`] and
    /// [`memory::MemoryStore`] override it.
    async fn create_post_in(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
        sandbox: bool,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        let _ = sandbox;
        self.create_post(team, new).await
    }

    /// Create a whole imported file's posts and their content rows, all or none.
    ///
    /// No default body: a looping default would silently not be atomic. Content rows are created
    /// here, inside the transaction, so a refused file leaves nothing behind.
    async fn import_posts(
        &self,
        team: TeamId,
        rows: Vec<ImportedPost>,
        sandbox: bool,
    ) -> Result<Vec<looptake_db::posts::PostWithTargets>>;

    async fn posts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: PostFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>>;

    async fn post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::PostWithTargets>;

    /// Record an approval decision on one post, guarded on the state the caller read.
    ///
    /// Compare-and-set, so two concurrent reviewers produce one decision. `note` is three-valued
    /// (see [`looptake_db::posts::NoteUpdate`]) so "no change" and "clear" stay distinct.
    async fn set_post_approval(
        &self,
        team: TeamId,
        id: PostId,
        from: looptake_core::ApprovalStatus,
        to: looptake_core::ApprovalStatus,
        decider: looptake_db::posts::Decider,
        at: DateTime<Utc>,
        note: looptake_db::posts::NoteUpdate,
    ) -> Result<looptake_db::posts::Post>;

    /// Mint an external review link and attach a set of posts to it, together.
    ///
    /// Returns the batch and the posts that **actually** moved; posts already decided or out with
    /// another reviewer are left alone and omitted.
    async fn create_approval_batch(
        &self,
        team: TeamId,
        new: looptake_db::approvals::NewApprovalBatch,
        posts: Vec<PostId>,
    ) -> Result<(looptake_db::approvals::ApprovalBatch, Vec<PostId>)>;

    /// The workspace's review links, newest first, capped at `looptake_db::approvals::LIST_LIMIT`.
    async fn approval_batches(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<looptake_db::approvals::ApprovalBatch>>;

    /// How many posts each review link in a workspace covers, as `(batch id, count)`.
    ///
    /// A batch with no posts is **absent**, not zero.
    async fn approval_batch_post_counts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<(Uuid, i64)>>;

    /// Kill a review link, clearing the secret every token for it was signed with.
    async fn revoke_approval_batch(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::approvals::ApprovalBatch>;

    /// Resolve a review token's batch **before any tenant is known**.
    ///
    /// No `team` parameter: this call decides the tenant. `None` for unknown, expired and revoked
    /// alike, so a guessed id reveals nothing.
    async fn resolve_approval_batch(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::approvals::ResolvedBatch>>;

    /// Every post one review link covers.
    async fn posts_in_batch(
        &self,
        team: TeamId,
        batch: Uuid,
    ) -> Result<Vec<looptake_db::posts::Post>>;

    /// Mint the short link a post carries, and answer with it.
    ///
    /// Separate from [`Self::create_post`] so a slug-collision retry does not re-create the post.
    async fn create_attribution_link(
        &self,
        team: TeamId,
        new: NewAttributionLink,
    ) -> Result<looptake_db::posts::links::AttributionLink>;

    /// Every link attached to a post, so `GET /posts/{id}` can show the one it carries.
    async fn attribution_links(
        &self,
        team: TeamId,
        post: PostId,
    ) -> Result<Vec<looptake_db::posts::links::AttributionLink>>;

    /// Resolve a slug for an anonymous visitor and count the click, in one step.
    ///
    /// Takes no team: knowing the slug is the only authorisation. `None` for unknown or expired.
    async fn resolve_attribution_link(
        &self,
        slug: &str,
    ) -> Result<Option<looptake_db::posts::links::ResolvedLink>>;

    /// Cancel a post that is still `scheduled`. Any other status is a conflict, decided by the
    /// state machine rather than by the handler.
    async fn cancel_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post>;

    /// Move a post to a new instant, and move the publisher that was queued for the old one.
    ///
    /// Row and job move together; otherwise the dedupe index would keep the old publish time.
    /// `timezone: None` keeps the post's zone. Moving an approved post re-opens its approval.
    ///
    /// # Errors
    ///
    /// [`looptake_db::DbError::NotFound`] when no post of this team under this id is `draft` or
    /// `scheduled`, which is also what a post the publisher already holds answers.
    async fn reschedule_post(
        &self,
        team: TeamId,
        id: PostId,
        at: DateTime<Utc>,
        timezone: Option<&str>,
    ) -> Result<looptake_db::posts::Post>;

    /// Release a held draft, and its targets with it.
    ///
    /// Targets move too, because `CLAIM_TARGET` compares their stored status. Takes no instant:
    /// the draft's own schedule decides `queued` or `scheduled`. Queues nothing; the caller queues
    /// the publisher through `routes::v1::posts::requeue_publish` from the returned row.
    ///
    /// # Errors
    ///
    /// [`looptake_db::DbError::NotFound`] when no post of this team under this id is a held `draft`.
    async fn release_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post>;

    /// Replace a post's caption or its hashtags, while it has not started publishing.
    ///
    /// One write: the publisher reads the words from the row when it runs. Each field is
    /// three-valued (see `looptake_db::posts::PostEdit`); `declarations` is replaced whole. Changed
    /// words re-open an approval. Returns the targets too, which hold the `perPlatform` text.
    ///
    /// # Errors
    ///
    /// [`looptake_db::DbError::NotFound`] when no post of this team under this id is `draft` or
    /// `scheduled` with no target started, which is also what a post the publisher already holds
    /// answers.
    async fn edit_post(
        &self,
        team: TeamId,
        id: PostId,
        edit: looptake_db::posts::PostEdit<'_>,
    ) -> Result<looptake_db::posts::PostWithTargets>;

    async fn calendar(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::posts::Post>>;

    /// The poster frames of several pieces of content, for a listing of posts.
    async fn thumbnails(
        &self,
        team: TeamId,
        contents: &[ContentId],
    ) -> Result<HashMap<ContentId, String>>;

    /// The targets of several posts at once, so a listing is two queries rather than one per row.
    async fn targets_for(
        &self,
        team: TeamId,
        posts: &[PostId],
    ) -> Result<Vec<looptake_db::posts::PostTarget>>;

    async fn create_automation(
        &self,
        team: TeamId,
        new: looptake_db::automations::NewAutomation,
    ) -> Result<looptake_db::automations::Automation>;

    async fn automations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        page: Page,
    ) -> Result<Paginated<looptake_db::automations::Automation>>;

    async fn automation(
        &self,
        team: TeamId,
        id: AutomationId,
    ) -> Result<looptake_db::automations::Automation>;

    async fn update_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        patch: looptake_db::automations::AutomationPatch,
    ) -> Result<looptake_db::automations::Automation>;

    /// Move an automation between states, and enqueue the job that state implies, together.
    async fn advance_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        from: looptake_core::AutomationStatus,
        to: looptake_core::AutomationStatus,
        at: DateTime<Utc>,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<looptake_db::automations::Automation>;

    async fn extend_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> Result<NaiveDate>;

    /// Hold a launched run, and say how many posts are held with it.
    ///
    /// Only a `launched -> paused` compare-and-set; posts and jobs are untouched. Readers of the
    /// automation's status (`SELECT_DUE`, `CLAIM_TARGET`, the worker's `refuse_paused`) enforce the
    /// hold. Not gated on an active workspace: stopping is never blocked.
    ///
    /// # Errors
    ///
    /// [`looptake_db::DbError::NotFound`] when this id is not a `launched` automation of this team,
    /// which is also the answer a second pause gets.
    async fn pause_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, u64)>;

    /// Give a held run back, moving its remaining calendar forward by the length of the hold.
    ///
    /// One transaction: shift scheduled posts by `now - paused_at`, re-arm pending publishers and
    /// queue missing ones (see [`ResumeOutcome`]), then the `paused -> launched` compare-and-set,
    /// which makes a racing second resume roll back. `entropy` mints ids for the queued publishers.
    ///
    /// # Errors
    ///
    /// [`looptake_db::DbError::NotFound`] when this id is not a `paused` automation of this team.
    async fn resume_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
        entropy: &dyn looptake_core::Entropy,
    ) -> Result<(looptake_db::automations::Automation, ResumeOutcome)>;

    /// Cancel a run and every post it scheduled that has not published yet.
    async fn cancel_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, CancelOutcome)>;

    async fn automation_posts(
        &self,
        team: TeamId,
        id: AutomationId,
        status: Option<PostStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>>;

    async fn count_automations_since(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
    ) -> Result<i64>;
}

/// The usage meter, the abuse-limit quotas and the idempotency register: whether a request may
/// use something, and what to do if it already has.
#[async_trait::async_trait]
pub trait UsageStore: Send + Sync {
    /// The team's subscription and creation time, which its allowance is worked out from.
    async fn subscription(&self, team: TeamId) -> Result<looptake_db::subscriptions::Loaded>;

    /// The meter for `terms`, without writing.
    async fn usage_reading(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<looptake_db::usage::Reading>;

    /// A page of the usage ledger, newest first, optionally one period.
    async fn usage_history(
        &self,
        team: TeamId,
        period_start: Option<DateTime<Utc>>,
        page: Page,
    ) -> Result<Paginated<looptake_db::usage::UsageEntry>>;

    /// A period's usage by workspace and by model.
    async fn usage_breakdown(
        &self,
        team: TeamId,
        period_start: DateTime<Utc>,
    ) -> Result<(
        Vec<looptake_db::usage::Group>,
        Vec<looptake_db::usage::Group>,
    )>;

    /// Record a call that already ran. Never refused. See `looptake_db::usage::record`.
    async fn record_usage(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
        usage: &looptake_db::usage::NewUsage,
    ) -> Result<looptake_db::usage::Moved>;

    /// Claim the highest `usage.threshold` reached and not yet sent this period.
    async fn claim_usage_threshold(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<Option<(u8, looptake_core::Meter)>>;

    /// Take `wanted` units of a usage quota, or take none.
    ///
    /// Check and increment are one atomic operation. Fails with
    /// [`looptake_db::DbError::QuotaExhausted`]: `429 quota_exceeded`, never a 402.
    async fn consume_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
        limit: Quota,
    ) -> Result<i32>;

    /// Give `wanted` units of a usage quota back, for work that did not happen.
    ///
    /// Inverse of [`Self::consume_quota`], so a later 402 does not spend quota. `Ok(None)` when
    /// there was no counter; it runs on a failure path and must not fail the request.
    async fn release_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
    ) -> Result<Option<i32>>;

    /// Every quota counter this team has moved in `period_start`, as `(metric, used)`.
    ///
    /// Only stored rows; `GET /me` fills untouched metrics from
    /// [`looptake_db::quotas::QuotaMetric::ALL`].
    async fn quota_usage(
        &self,
        team: TeamId,
        period_start: NaiveDate,
    ) -> Result<Vec<(String, i32)>>;

    /// Claim an idempotency key for this endpoint and body.
    async fn begin_key(
        &self,
        team: TeamId,
        id: Uuid,
        key: &str,
        endpoint: &str,
        body: &serde_json::Value,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<KeyState>;

    /// Store the response a claimed key produced, so a retry replays it.
    async fn complete_key(
        &self,
        team: TeamId,
        key: &str,
        status_code: i32,
        body: &serde_json::Value,
        at: DateTime<Utc>,
    ) -> Result<bool>;

    /// Give a claimed key back after a failure, so the caller may retry with the same key
    /// instead of getting `in flight` until it expires.
    async fn release_key(&self, team: TeamId, key: &str) -> Result<bool>;
}

/// Analytics, webhooks and the job queue.
#[async_trait::async_trait]
pub trait InsightStore: Send + Sync {
    async fn totals(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        network: Option<&'static str>,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<looptake_db::analytics::Totals>;

    async fn totals_by_platform(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::analytics::PlatformTotals>>;

    async fn performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        page: Page,
    ) -> Result<Paginated<looptake_db::analytics::PostPerformance>>;

    /// Every row matching a performance filter at once, up to `cap + 1`.
    ///
    /// Not [`Self::performance`]: [`Page`] clamps `limit` to 100 for every listing. With `cap + 1`
    /// rows the caller refuses rather than truncating; see `looptake_db::analytics::export`.
    async fn export_performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        cap: i64,
    ) -> Result<Vec<looptake_db::analytics::PostPerformance>>;

    /// Mint a shared analytics report's row. A report covers a period, so nothing is attached.
    async fn create_analytics_report(
        &self,
        team: TeamId,
        new: looptake_db::reports::NewAnalyticsReport,
    ) -> Result<looptake_db::reports::AnalyticsReport>;

    /// Kill a shared report, clearing the secret every token for it was signed with.
    async fn revoke_analytics_report(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::reports::AnalyticsReport>;

    /// Resolve a report token's row **before any tenant is known**, like
    /// [`Self::resolve_approval_batch`]. `None` for unknown, expired and revoked alike.
    async fn resolve_analytics_report(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::reports::ResolvedReport>>;

    async fn webhooks(&self, team: TeamId) -> Result<Vec<looptake_db::webhooks::Webhook>>;

    async fn create_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        workspace: Option<WorkspaceId>,
        url: &str,
        secret_encrypted: &[u8],
        events: &[String],
    ) -> Result<looptake_db::webhooks::Webhook>;

    /// One endpoint's recent delivery outcomes, newest first.
    async fn webhook_deliveries(
        &self,
        team: TeamId,
        webhook: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::webhooks::Delivery>>;

    /// Change one subscription's URL, event list or on/off state.
    ///
    /// `Ok` carries the row as it now stands, so the caller answers with what was stored rather
    /// than with what was asked for.
    async fn update_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        edit: &WebhookEdit,
    ) -> Result<looptake_db::webhooks::Webhook>;

    async fn delete_webhook(&self, team: TeamId, id: Uuid) -> Result<bool>;

    /// Hand work to `apps/worker`.
    async fn enqueue(&self, team: TeamId, job: looptake_db::jobs::NewJob) -> Result<JobId>;

    /// The team's own queue, newest first, optionally one status.
    ///
    /// Not paginated: a queue is read from the top, and an offset moves while the queue is written.
    async fn jobs(
        &self,
        team: TeamId,
        status: Option<looptake_db::enums::JobStatus>,
        limit: i64,
    ) -> Result<Vec<looptake_db::jobs::Job>>;

    /// One of the team's jobs.
    ///
    /// `DbError::NotFound` for a missing id, another team's job, or an untenanted job: the RLS
    /// policy in `0001` admits none of them.
    async fn job(&self, team: TeamId, id: JobId) -> Result<looptake_db::jobs::Job>;
}

/// Invitations, account tokens, brand kits, branding, comments and notification settings.
#[async_trait::async_trait]
pub trait CollabStore: Send + Sync {
    /// Queue a job that belongs to no team, such as an email.
    async fn enqueue_untenanted(&self, job: looptake_db::jobs::NewJob) -> Result<JobId>;

    /// Store a password reset token digest, replacing any earlier one. `false` for no account.
    async fn set_reset_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool>;

    /// Spend a reset token, set the password and sign every session out. `None` for an unknown,
    /// spent or expired token.
    async fn reset_password(
        &self,
        digest: &[u8],
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<UserId>>;

    /// Store an email verification token digest. `false` when already verified.
    async fn set_verify_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool>;

    /// Spend a verification token. `None` for an unknown, spent or expired token.
    async fn verify_email(&self, digest: &[u8], at: DateTime<Utc>) -> Result<Option<UserId>>;

    /// Mark an address verified with no link: for an instance that cannot send mail. `false` when
    /// it already was.
    async fn mark_email_verified(&self, user: UserId, at: DateTime<Utc>) -> Result<bool>;

    async fn create_invitation(
        &self,
        team: TeamId,
        new: looptake_db::invitations::NewInvitation,
    ) -> Result<looptake_db::invitations::Invitation>;

    async fn invitations(&self, team: TeamId) -> Result<Vec<looptake_db::invitations::Invitation>>;

    async fn invitation(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> Result<looptake_db::invitations::Invitation>;

    async fn invitation_by_token(
        &self,
        team: TeamId,
        digest: &[u8],
    ) -> Result<Option<looptake_db::invitations::Invitation>>;

    async fn count_open_invitations(&self, team: TeamId, now: DateTime<Utc>) -> Result<i64>;

    async fn revoke_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::invitations::Invitation>;

    async fn reissue_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        digest: &[u8],
        expires_at: DateTime<Utc>,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::invitations::Invitation>;

    /// Mark an invitation accepted and add the membership, atomically. `NotFound` when it is no
    /// longer open; `Conflict` when the person is already a member.
    async fn accept_invitation(
        &self,
        team: TeamId,
        invitation: Uuid,
        member_id: Uuid,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::teams::members::TeamMember>;

    /// Limit a member to some workspaces, or `None` for all.
    async fn set_member_access(
        &self,
        team: TeamId,
        user: UserId,
        workspaces: Option<Vec<WorkspaceId>>,
    ) -> Result<looptake_db::teams::members::TeamMember>;

    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<looptake_db::brand_kits::StoredBrandKit>>;

    async fn save_brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        fields: looptake_db::brand_kits::BrandKitFields,
    ) -> Result<looptake_db::brand_kits::StoredBrandKit>;

    async fn delete_brand_kit(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool>;

    async fn branding(&self, team: TeamId) -> Result<Option<looptake_db::branding::TeamBranding>>;

    async fn save_branding(
        &self,
        team: TeamId,
        fields: looptake_db::branding::BrandingFields,
    ) -> Result<looptake_db::branding::TeamBranding>;

    async fn comments(
        &self,
        team: TeamId,
        subject_type: looptake_db::comments::SubjectType,
        subject_id: Uuid,
    ) -> Result<Vec<looptake_db::comments::Comment>>;

    async fn comment(&self, team: TeamId, id: Uuid) -> Result<looptake_db::comments::Comment>;

    async fn create_comment(
        &self,
        team: TeamId,
        new: looptake_db::comments::NewComment,
    ) -> Result<looptake_db::comments::Comment>;

    async fn delete_comment(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::comments::Comment>;

    async fn notification_preferences(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<looptake_db::notifications::Preferences>;

    async fn save_notification_preferences(
        &self,
        team: TeamId,
        user: UserId,
        preferences: looptake_db::notifications::Preferences,
    ) -> Result<looptake_db::notifications::Preferences>;

    async fn notification_recipients(
        &self,
        team: TeamId,
    ) -> Result<Vec<looptake_db::notifications::Recipient>>;
}

/// What applying one webhook event did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// The event id was handled before. Nothing was written.
    Duplicate,
    Done,
}

/// The Stripe customer, the subscription mirror, the old receipts and the spend caps.
#[async_trait::async_trait]
pub trait BillingStore: Send + Sync {
    /// The team's Stripe customer, once a Checkout has made one.
    async fn billing_customer(&self, team: TeamId) -> Result<Option<String>>;

    /// Top-up receipts from before plans, newest first.
    async fn receipts(
        &self,
        team: TeamId,
        page: Page,
    ) -> Result<Paginated<looptake_db::billing::Receipt>>;

    /// The team cap and one per live workspace, with what the period spent against each.
    async fn spend_caps(
        &self,
        team: TeamId,
        period_start: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::usage::Cap>>;

    async fn save_spend_cap(
        &self,
        team: TeamId,
        workspace: Option<WorkspaceId>,
        micros: Option<i64>,
    ) -> Result<()>;

    /// Mirror a Stripe subscription in one transaction, once per event id: remember the
    /// customer, and replace the team's subscription row.
    async fn apply_subscription_event(
        &self,
        team: TeamId,
        event_id: &str,
        event_type: &str,
        customer: Option<&str>,
        subscription: &looptake_core::Subscription,
    ) -> Result<Applied>;

    /// Write a crypto order, before its invoice opens.
    async fn open_order(
        &self,
        team: TeamId,
        id: Uuid,
        purchase: looptake_core::Purchase,
        amount_cents: i64,
    ) -> Result<()>;

    /// Mark a crypto order paid, give the team its plan and queue the mails before its end (with
    /// `job_ids`), in one transaction, at most once.
    async fn pay_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [looptake_core::JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<looptake_db::orders::Payment>;

    /// Mark a paid crypto order refunded and take its time off the team's plan, in one transaction,
    /// at most once. `None` when nothing changed.
    async fn refund_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [looptake_core::JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<Option<looptake_core::Subscription>>;

    /// The team's paid crypto orders as receipts, newest first.
    async fn order_receipts(
        &self,
        team: TeamId,
        limit: u32,
    ) -> Result<Vec<looptake_db::billing::Receipt>>;
}

/// Share links: a public page and an embed for one Lab take or asset. See `looptake_db::shares`.
#[async_trait::async_trait]
pub trait ShareStore: Send + Sync {
    /// The live link of one item, if it is shared.
    async fn share_link(
        &self,
        team: TeamId,
        target: looptake_db::shares::ShareTarget,
    ) -> Result<Option<looptake_db::shares::ShareLink>>;

    /// Share an item, or change its link's title or prompt setting. `true` when this call made
    /// the link. A foreign key error when the item is not this team's.
    async fn put_share_link(
        &self,
        team: TeamId,
        edit: looptake_db::shares::ShareEdit,
    ) -> Result<(looptake_db::shares::ShareLink, bool)>;

    /// Revoke an item's link. `false` when it had none.
    async fn delete_share_link(
        &self,
        team: TeamId,
        target: looptake_db::shares::ShareTarget,
    ) -> Result<bool>;

    /// Resolve a token **before any tenant is known**, like [`InsightStore::resolve_analytics_report`].
    /// `None` for an unknown and a revoked token alike.
    async fn resolve_share_link(
        &self,
        token: &str,
    ) -> Result<Option<looptake_db::shares::ResolvedShare>>;
}

/// Productions and series. See `looptake_db::productions` and `looptake_core::production`.
///
/// A save names the revision it read: one that lost a race is refused with
/// [`DbError::Conflict`] on [`looptake_db::productions::REVISION_CONFLICT`]. A save that moves a
/// stage queues the worker's look in the same transaction.
#[async_trait::async_trait]
pub trait ProductionStore: Send + Sync {
    /// Write a new production, and its first look when one is given.
    async fn create_production(
        &self,
        team: TeamId,
        production: looptake_core::production::Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<looptake_core::production::Production>;

    async fn production(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> Result<looptake_core::production::Production>;

    /// A workspace's productions, newest change first.
    async fn productions(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: looptake_db::productions::ListFilter,
    ) -> Result<Vec<looptake_core::production::Production>>;

    /// Save a production read at its revision, and queue a look when one is given.
    async fn save_production(
        &self,
        team: TeamId,
        production: &looptake_core::production::Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<looptake_core::production::Production>;

    /// `false` when there was nothing to delete.
    async fn delete_production(&self, team: TeamId, id: Uuid) -> Result<bool>;

    /// The number the next episode of a series gets.
    async fn next_episode(&self, team: TeamId, series: Uuid) -> Result<u32>;

    async fn create_series(
        &self,
        team: TeamId,
        series: looptake_db::productions::Series,
    ) -> Result<looptake_db::productions::Series>;

    async fn series(&self, team: TeamId, id: Uuid) -> Result<looptake_db::productions::Series>;

    async fn series_list(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<looptake_db::productions::Series>>;

    async fn save_series(
        &self,
        team: TeamId,
        series: &looptake_db::productions::Series,
    ) -> Result<looptake_db::productions::Series>;

    /// Elements by id from the workspace's cast library, in that order. Unknown ids are left out.
    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> Result<Vec<looptake_core::production::cast::CastMember>>;
}

/// Everything a handler may ask of storage.
///
/// A supertrait rather than one enormous trait, so an implementation can be written and read one
/// concern at a time, and so `Arc<dyn Store>` is still a single field in [`crate::AppState`].
pub trait Store:
    IdentityStore
    + TenantStore
    + CatalogStore
    + ContentStore
    + LabStore
    + ElementStore
    + ProductionStore
    + OAuthStore
    + ScheduleStore
    + UsageStore
    + InsightStore
    + CollabStore
    + BillingStore
    + ShareStore
    + AdminStore
    + ProviderStore
    + ViceVoxStore
{
}

impl<T> Store for T where
    T: IdentityStore
        + TenantStore
        + CatalogStore
        + ContentStore
        + LabStore
        + ElementStore
        + ProductionStore
        + OAuthStore
        + ScheduleStore
        + UsageStore
        + InsightStore
        + CollabStore
        + BillingStore
        + ShareStore
        + AdminStore
        + ProviderStore
        + ViceVoxStore
{
}

/// One page of an already-filtered, already-sorted list.
///
/// Shared by both implementations: the memory store pages everything this way, and the Postgres
/// store needs it for the two listings the schema cannot filter and sort in one statement.
pub(crate) fn page_of<T: Clone>(items: &[T], page: Page) -> Paginated<T> {
    let total = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let offset = usize::try_from(page.offset()).unwrap_or(usize::MAX);
    let slice = items
        .iter()
        .skip(offset)
        .take(page.limit() as usize)
        .cloned()
        .collect();
    Paginated::new(slice, total, page)
}

/// The one place a "no rows" answer becomes a not-found.
///
/// The tenancy rule: another team's row is indistinguishable from a missing one.
pub(crate) fn missing<T>() -> Result<T> {
    Err(DbError::NotFound)
}

#[cfg(test)]
mod tests {
    use looptake_core::RenderStatus;

    use super::initial_post_render_status;

    #[test]
    fn a_post_reusing_a_finished_piece_does_not_start_life_waiting_for_a_render() {
        // A `ready` content row queues a publish at once, so no render ever updates this post.
        assert_eq!(
            initial_post_render_status(Some(RenderStatus::Ready)),
            RenderStatus::Ready
        );
    }

    #[test]
    fn a_post_with_no_media_of_ours_is_not_waiting_on_anything() {
        // No content row, or one this scope cannot read: nothing to render, so not `pending`.
        assert_eq!(initial_post_render_status(None), RenderStatus::Ready);
    }

    #[test]
    fn a_piece_that_is_still_being_made_is_carried_across_unchanged() {
        // Every other state is the content row's own answer.
        for status in [
            RenderStatus::Pending,
            RenderStatus::Rendering,
            RenderStatus::Failed,
        ] {
            assert_eq!(initial_post_render_status(Some(status)), status);
        }
    }
}
