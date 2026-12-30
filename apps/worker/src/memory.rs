//! An in-memory implementation of every port, for driving the consumers without a database.
//!
//! Not a permissive double: it enforces the same preconditions as [`crate::postgres::PgStore`]
//! (tenancy answers [`DbError::NotFound`], status moves go through `transition_to`, the publish
//! compare-and-set, one refund per `(ref_id, subject)`). [`MemoryStore::steal_lease`] and
//! [`MemoryStore::strand_target`] produce the states only a dying worker leaves.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use looptake_agent::UsedAngle;
use looptake_core::{
    AccountId, AutomationId, AutomationStatus, BrandContext, Clock, ContentId, Format, JobId,
    Platform, PostId, PostStatus, RenderStatus, TeamId, Trend, TrendId, TrendKind, VideoStatus,
    WorkspaceId, fold_title,
};
use looptake_db::content::{Content, MediaAsset};
use looptake_db::enums::DeliveryStatus;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::posts::{PostTarget, derive_status};
use looptake_db::trends::NewObservation;
use looptake_db::{DbError, JobStatus};
use looptake_providers::{AccountCredentials, ApiKey, ProviderError, PublishHandle};
use uuid::Uuid;

use crate::error::{WorkerError, WorkerResult};
use crate::ports::{
    AccountStore, AnalyticsSnapshot, AssetStore, AssetSubject as InfluencerAssetSeed,
    AttemptOutcome, AttemptVerdict, AutomationStore, AutomationSubject, BrandStore, BrandWrite,
    ContentStore, DeliveryProgress, FinishedAutomation, HoldReason, Housekeeping, InfluencerStore,
    InfluencerSubject, JobQueue, PendingDelivery, PlannedGeneration, PlannedPost, PostStore,
    PublishOutcome, PublishPlan, PublishTarget, ReadyRender, ReadyVideo, RenderClaim,
    ReviewedSuggestion, SendingText, SessionStore, Settlement, StaleBrand, StalledRender,
    StalledWork, StudioJob, TargetClaim, TrendStore, UsageStore, VideoSubject, WebhookEndpoint,
    WebhookStore,
};
use looptake_db::assets::Probe;
use looptake_db::enums::AssetKind;

/// The object key [`PostSeed::ready`] says its video is under.
///
/// The harness stores bytes there, so a seeded post has a file to upload.
pub const SEEDED_VIDEO_KEY: &str = "media/00000000-0000-0000-0000-000000000001/\
    00000000-0000-0000-0000-000000000010/render/00000000-0000-0000-0000-000000000700/video.mp4";

/// The network [`MemoryStore::seed_account`] puts an account on: `FakePlatform::new`'s.
pub const DEFAULT_NETWORK: &str = "tiktok";

/// A post, as this store holds it.
///
/// Flatter than the real `posts` table: only the fields the publisher reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostSeed {
    /// The post.
    pub id: PostId,
    /// Its workspace.
    pub workspace_id: WorkspaceId,
    /// Where it is.
    pub status: PostStatus,
    /// The content row holding its media, when it has one.
    ///
    /// Needed because `PostStore::due` reads it, and [`crate::jobs::reconcile`] uses it to tell a post
    /// waiting on a render from one whose render finished.
    pub content_id: Option<looptake_core::ContentId>,
    /// Where its render is, as the `posts` row records it — a mirror of the content row's status.
    pub render_status: RenderStatus,
    /// When it may publish. `None` is `asap`.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// The caption body.
    pub caption: String,
    /// The hashtags.
    pub hashtags: Vec<String>,
    /// The object key the video is stored under, which the publisher uploads from.
    pub media_key: Option<String>,
    /// Its length in seconds.
    pub duration_s: Option<u32>,
    /// Its aspect ratio.
    pub ratio: Option<looptake_core::Ratio>,
    /// Whether a human still has to agree before this may publish. `None` means none was demanded.
    pub approval: Option<looptake_core::ApprovalStatus>,
    /// What the account holder stated about this video.
    pub declarations: looptake_core::Declarations,
    /// Whether this post reaches no platform, as `0035` records it on the row.
    ///
    /// Needed because `PostStore::due` reads it: a sweep that lost it would publish a sandbox post for
    /// real.
    pub sandbox: bool,
    /// The automation that scheduled it, when one did.
    ///
    /// `SELECT_DUE` and `CLAIM_TARGET` join through it to honour a held run.
    pub automation_id: Option<looptake_core::AutomationId>,
}

impl PostSeed {
    /// A scheduled post with a rendered video behind it, stored under [`SEEDED_VIDEO_KEY`].
    #[must_use]
    pub fn ready(id: PostId, workspace_id: WorkspaceId) -> Self {
        Self {
            id,
            workspace_id,
            status: PostStatus::Scheduled,
            content_id: None,
            render_status: RenderStatus::Ready,
            scheduled_time: None,
            caption: "A caption".to_owned(),
            hashtags: Vec::new(),
            media_key: Some(SEEDED_VIDEO_KEY.to_owned()),
            duration_s: Some(12),
            ratio: Some(looptake_core::Ratio::R9x16),
            approval: None,
            sandbox: false,
            automation_id: None,
            // Stated, so a test can see a declaration reach the publish. `declaring` overrides it.
            declarations: looptake_core::Declarations {
                made_for_kids: Some(false),
                ..looptake_core::Declarations::default()
            },
        }
    }

    /// Point this post at a content row.
    ///
    /// A builder so a test can make the post row and the content row disagree.
    #[must_use]
    pub const fn holding(mut self, content: looptake_core::ContentId) -> Self {
        self.content_id = Some(content);
        self
    }

    /// State something else, or state nothing.
    ///
    /// The `Declarations::default()` case is a post nobody answered for.
    #[must_use]
    pub const fn declaring(mut self, declarations: looptake_core::Declarations) -> Self {
        self.declarations = declarations;
        self
    }

    /// Say which automation scheduled this post. Most posts in this crate are scheduled by hand.
    #[must_use]
    pub const fn scheduled_by(mut self, automation: looptake_core::AutomationId) -> Self {
        self.automation_id = Some(automation);
        self
    }

    /// Put this post behind an approval gate in the given state.
    #[must_use]
    pub const fn awaiting(mut self, approval: looptake_core::ApprovalStatus) -> Self {
        self.approval = Some(approval);
        self
    }

    /// Set the caption.
    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = caption.into();
        self
    }

    /// Set the hashtags.
    #[must_use]
    pub fn with_hashtags<I: IntoIterator<Item = S>, S: Into<String>>(mut self, tags: I) -> Self {
        self.hashtags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Store the video under another object key.
    #[must_use]
    pub fn with_media_key(mut self, key: impl Into<String>) -> Self {
        self.media_key = Some(key.into());
        self
    }

    /// Leave the video out of storage, as a render that never stored its output would.
    #[must_use]
    pub fn without_media_key(mut self) -> Self {
        self.media_key = None;
        self
    }

    /// Set the publish time.
    #[must_use]
    pub const fn at(mut self, at: DateTime<Utc>) -> Self {
        self.scheduled_time = Some(at);
        self
    }
}

/// A connected account, as this store holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredAccount {
    team: TeamId,
    /// The `ViceVox` key, in the clear because this double has no vault.
    ///
    /// `Option` because `looptake_db::accounts::disconnect` writes null.
    api_key: Option<String>,
    /// The `ViceVox` account id.
    remote_id: String,
    /// The account's network.
    network: String,
    /// Whether the connection currently works.
    status: looptake_core::AccountStatus,
    /// The last thing that stopped publishing, as the row keeps it.
    last_error: Option<String>,
}

/// A stored trend observation, keyed the way the daily unique index is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredTrend {
    trend: Trend,
    observed_on: NaiveDate,
}

/// A session row, as the retention sweep sees one.
///
/// Only the two instants the sweep's `where` clause reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredSession {
    /// Absolute expiry.
    expires_at: DateTime<Utc>,
    /// When it was revoked, if it was.
    revoked_at: Option<DateTime<Utc>>,
}

/// A post an automation launch created, as this store holds it.
///
/// Richer than [`PostSeed`] because a launch is judged on columns the publisher never reads — which
/// instant it landed on, which accounts it fanned out to, whether it is still `scheduled`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationPost {
    /// The post row.
    pub id: PostId,
    /// Where it is.
    pub status: PostStatus,
    /// When it publishes.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// The zone that instant was written in.
    pub timezone: String,
    /// The suggestion behind it.
    pub generation_id: looptake_core::GenerationId,
    /// The content it publishes.
    pub content_id: ContentId,
    /// One row per selected account.
    pub targets: Vec<PostTarget>,
}

/// A team, as this store holds it: its subscription and its usage meter.
///
/// A team this double was not told about runs as with billing off: no budget, no parallel limit.
#[derive(Debug, Clone)]
pub struct TeamRow {
    pub subscription: Option<looptake_core::Subscription>,
    pub book: looptake_db::usage::Book,
    /// When the team signed up: what Free periods count from.
    pub created_at: DateTime<Utc>,
}

impl TeamRow {
    /// What the team may use at `at`, under plans.
    #[must_use]
    pub fn allowance(&self, at: DateTime<Utc>) -> looptake_core::Allowance {
        looptake_core::Allowance::of(
            looptake_core::BillingMode::Plans,
            self.subscription.as_ref(),
            self.created_at,
            at,
        )
    }
}

/// The allowance of a team this double was not told about: billing off.
fn unseeded(at: DateTime<Utc>) -> looptake_core::Allowance {
    looptake_core::Allowance::of(looptake_core::BillingMode::Off, None, at, at)
}

#[derive(Debug, Default)]
struct State {
    audiences: BTreeMap<TeamId, crate::ports::Audience>,
    /// When each member got the last mail about usage.
    nudged: BTreeMap<(TeamId, looptake_core::UserId), DateTime<Utc>>,
    brand_kits: BTreeMap<(TeamId, WorkspaceId), looptake_core::BrandKit>,
    jobs: BTreeMap<Uuid, Job>,
    enqueued: Vec<Job>,
    content: BTreeMap<Uuid, (TeamId, Content)>,
    posts: BTreeMap<Uuid, (TeamId, PostSeed, Vec<Uuid>)>,
    targets: BTreeMap<Uuid, (TeamId, PostTarget)>,
    accounts: BTreeMap<Uuid, StoredAccount>,
    /// Teams whose `ViceVox` connection `ViceVox` refused, as `vicevox_connections` marks one
    /// `needs_reconnect`.
    refused_connections: BTreeMap<TeamId, String>,
    teams: BTreeMap<Uuid, TeamRow>,
    /// The books of teams this double was not told about.
    unseeded_books: BTreeMap<TeamId, looptake_db::usage::Book>,
    automations: BTreeMap<Uuid, (TeamId, AutomationSubject)>,
    /// Workspace -> (owner, the `brand_contexts` row id, the context).
    ///
    /// The row id is kept for the `order by refreshed_at, id` tiebreak, and a re-analysis keeps the
    /// id it already had.
    brands: BTreeMap<Uuid, (TeamId, Uuid, BrandContext)>,
    /// Element versions jobs wrote, in order: the team, the element, the content and the note.
    element_versions: Vec<(
        TeamId,
        looptake_core::ElementId,
        looptake_core::ElementBody,
        String,
    )>,
    /// `usage_counters`, keyed as the table's own unique index is: `(team, period, metric)`.
    ///
    /// Only [`MemoryStore::seed_usage`] writes it; it gives the retention half of
    /// [`UsageStore::reconcile`] rows to prune.
    usage: BTreeMap<(Uuid, chrono::NaiveDate, String), i32>,
    angles: BTreeMap<Uuid, Vec<UsedAngle>>,
    generations: Vec<(TeamId, AutomationId, PlannedGeneration)>,
    reviewed: BTreeMap<Uuid, (TeamId, Vec<ReviewedSuggestion>)>,
    automation_posts: BTreeMap<Uuid, Vec<AutomationPost>>,
    studio: BTreeMap<Uuid, (TeamId, StudioJob)>,
    influencers: BTreeMap<Uuid, (TeamId, InfluencerRow)>,
    assets: BTreeMap<Uuid, (TeamId, AssetRow)>,
    videos: BTreeMap<Uuid, (TeamId, VideoRow)>,
    creations: BTreeMap<Uuid, (TeamId, looptake_db::creations::Creation)>,
    /// Lab items and their runs, by item id.
    lab: BTreeMap<Uuid, (TeamId, crate::ports::LabJob)>,
    /// Lab plans, by id.
    chains: BTreeMap<Uuid, (TeamId, looptake_db::lab_chains::LabChain)>,
    /// What plans' post steps wrote, in order.
    chain_posts: Vec<(TeamId, crate::chain::StepPost)>,
    /// Productions, by id.
    productions: BTreeMap<Uuid, (TeamId, looptake_core::production::Production)>,
    /// Series bibles, by series id.
    bibles: BTreeMap<Uuid, (TeamId, looptake_core::production::series::Bible)>,
    /// The cast library, by Element id: the workspace and the Element.
    elements: BTreeMap<
        Uuid,
        (
            TeamId,
            WorkspaceId,
            looptake_core::production::cast::CastMember,
        ),
    >,
    created_generations: Vec<(TeamId, looptake_db::generations::NewGeneration)>,
    scheduled_creations: Vec<(PostId, ContentId, looptake_db::creations::CreationSchedule)>,
    trends: BTreeMap<(Platform, TrendKind, String, NaiveDate), StoredTrend>,
    /// Session rows, for the retention sweep and for nothing else.
    ///
    /// Only what `sessions::delete_expired` reads; see [`crate::ports::SessionStore`].
    sessions: BTreeMap<Uuid, StoredSession>,
    /// The workspaces a customer has archived.
    ///
    /// One set, not per-row flags, because Postgres keeps this fact only on the `workspaces` row.
    archived_workspaces: std::collections::BTreeSet<Uuid>,
    webhooks: BTreeMap<Uuid, StoredWebhook>,
    deliveries: BTreeMap<Uuid, (TeamId, looptake_db::webhooks::Delivery)>,
    failures: VecDeque<WorkerError>,
    claims: u64,
    /// A submission another worker lands in the window between this worker's read of a row and its
    /// claim of that row. See [`MemoryStore::submit_between_read_and_claim`].
    raced_submission: Option<String>,
}

/// Every port, backed by `BTreeMap`s.
///
/// `BTreeMap`, not `HashMap`, so assertions that read collections in order are deterministic.
pub struct MemoryStore {
    clock: std::sync::Arc<dyn Clock>,
    state: Mutex<State>,
}

impl std::fmt::Debug for MemoryStore {
    /// Hand-written because `Arc<dyn Clock>` has no `Debug`, and the counts are what a failing
    /// test actually wants printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.lock();
        f.debug_struct("MemoryStore")
            .field("jobs", &state.jobs.len())
            .field("content", &state.content.len())
            .field("targets", &state.targets.len())
            .finish_non_exhaustive()
    }
}

impl MemoryStore {
    /// An empty store driven by `clock`.
    #[must_use]
    pub fn new(clock: std::sync::Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::new(State::default()),
        }
    }

    /// Seed who a team's notifications reach.
    pub fn set_audience(&self, team: TeamId, audience: crate::ports::Audience) {
        self.lock().audiences.insert(team, audience);
    }

    /// Seed a workspace's brand kit.
    pub fn set_brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        kit: looptake_core::BrandKit,
    ) {
        self.lock().brand_kits.insert((team, workspace), kit);
    }

    /// Take the lock, recovering from poisoning: a poisoned lock only means an assertion failed
    /// elsewhere, and propagating it would cascade into every test sharing the store.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Fail the next *data* port call — a read or a write, never a queue operation.
    ///
    /// The queue is exempt so the failure tests the consumer's error handling, not the loop's.
    pub fn push_failure(&self, error: WorkerError) {
        self.lock().failures.push_back(error);
    }

    /// Pop a scripted failure, if one is queued.
    fn scripted(&self) -> Option<WorkerError> {
        self.lock().failures.pop_front()
    }

    /// How many claims have been served, so a test can prove an idle loop stopped claiming.
    #[must_use]
    pub fn claim_count(&self) -> u64 {
        self.lock().claims
    }

    // -- seeding -----------------------------------------------------------------------------

    /// Put a job on the queue directly, bypassing the enqueue path.
    pub fn seed_job(&self, job: Job) {
        self.lock().jobs.insert(job.id.as_uuid(), job);
    }

    /// A pending job of `kind` for `team`, runnable now.
    pub fn seed_pending(
        &self,
        team: Option<TeamId>,
        kind: &str,
        payload: serde_json::Value,
    ) -> JobId {
        let sequence = u128::try_from(self.lock().jobs.len()).unwrap_or(0);
        let id = JobId::from_uuid(Uuid::from_u128(sequence + 1));
        let now = self.clock.now();
        self.seed_job(Job {
            id,
            team_id: team,
            workspace_id: None,
            kind: kind.to_owned(),
            payload,
            status: JobStatus::Pending,
            priority: 100,
            run_at: now,
            attempts: 0,
            max_attempts: looptake_db::jobs::DEFAULT_MAX_ATTEMPTS,
            locked_by: None,
            locked_at: None,
            lease_expires_at: None,
            last_error: None,
            result: None,
            finished_at: None,
            dedupe_key: None,
            created_at: now,
            updated_at: now,
        });
        id
    }

    /// Store a Lab item and its run.
    pub fn seed_lab_item(&self, team: TeamId, job: crate::ports::LabJob) {
        self.lock().lab.insert(job.item.id, (team, job));
    }

    /// Edit a seeded Lab item.
    pub fn with_lab_item_mut(&self, id: Uuid, edit: impl FnOnce(&mut looptake_db::lab::LabItem)) {
        if let Some((_, job)) = self.lock().lab.get_mut(&id) {
            edit(&mut job.item);
        }
    }

    /// A Lab item as it stands.
    #[must_use]
    pub fn lab_item_row(&self, id: Uuid) -> Option<looptake_db::lab::LabItem> {
        self.lock().lab.get(&id).map(|(_, job)| job.item.clone())
    }

    /// A Lab item and its run, as they stand.
    #[must_use]
    pub fn lab_job_row(&self, id: Uuid) -> Option<crate::ports::LabJob> {
        self.lock().lab.get(&id).map(|(_, job)| job.clone())
    }

    /// Store a production.
    pub fn seed_production(&self, team: TeamId, production: looptake_core::production::Production) {
        self.lock()
            .productions
            .insert(production.id, (team, production));
    }

    /// A production as it stands.
    #[must_use]
    pub fn production_row(&self, id: Uuid) -> Option<looptake_core::production::Production> {
        self.lock()
            .productions
            .get(&id)
            .map(|(_, production)| production.clone())
    }

    /// Store a series bible.
    pub fn seed_bible(
        &self,
        team: TeamId,
        series: Uuid,
        bible: looptake_core::production::series::Bible,
    ) {
        self.lock().bibles.insert(series, (team, bible));
    }

    /// A series bible as it stands.
    #[must_use]
    pub fn bible_row(&self, series: Uuid) -> Option<looptake_core::production::series::Bible> {
        self.lock()
            .bibles
            .get(&series)
            .map(|(_, bible)| bible.clone())
    }

    /// Put an Element in the cast library.
    pub fn seed_element(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        member: looptake_core::production::cast::CastMember,
    ) {
        self.lock()
            .elements
            .insert(member.element, (team, workspace, member));
    }

    /// Every Element in the cast library.
    #[must_use]
    pub fn element_rows(&self) -> Vec<looptake_core::production::cast::CastMember> {
        self.lock()
            .elements
            .values()
            .map(|(_, _, member)| member.clone())
            .collect()
    }

    /// Store a Lab plan.
    pub fn seed_lab_chain(&self, team: TeamId, chain: looptake_db::lab_chains::LabChain) {
        self.lock().chains.insert(chain.id, (team, chain));
    }

    /// A Lab plan as it stands.
    #[must_use]
    pub fn lab_chain_row(&self, id: Uuid) -> Option<looptake_db::lab_chains::LabChain> {
        self.lock().chains.get(&id).map(|(_, chain)| chain.clone())
    }

    /// What plans' post steps wrote, in order.
    #[must_use]
    pub fn chain_posts(&self) -> Vec<crate::chain::StepPost> {
        self.lock()
            .chain_posts
            .iter()
            .map(|(_, rows)| rows.clone())
            .collect()
    }

    /// Store a content row.
    pub fn seed_creation(&self, team: TeamId, creation: looptake_db::creations::Creation) {
        self.lock().creations.insert(creation.id, (team, creation));
    }

    /// Edit a seeded creation.
    pub fn with_creation_mut(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut looptake_db::creations::Creation),
    ) {
        if let Some((_, row)) = self.lock().creations.get_mut(&id) {
            edit(row);
        }
    }

    /// A creation as it stands.
    #[must_use]
    pub fn creation_row(&self, id: Uuid) -> Option<looptake_db::creations::Creation> {
        self.lock().creations.get(&id).map(|(_, row)| row.clone())
    }

    /// Posts scheduled by bulk rows.
    #[must_use]
    pub fn scheduled_creations(
        &self,
    ) -> Vec<(PostId, ContentId, looptake_db::creations::CreationSchedule)> {
        self.lock().scheduled_creations.clone()
    }

    /// Suggestions written by prompt-first videos.
    #[must_use]
    pub fn created_generations(&self) -> Vec<looptake_db::generations::NewGeneration> {
        self.lock()
            .created_generations
            .iter()
            .map(|(_, row)| row.clone())
            .collect()
    }

    pub fn seed_content(&self, team: TeamId, content: Content) {
        self.lock()
            .content
            .insert(content.id.as_uuid(), (team, content));
    }

    /// Every language-model record, as `(team, feature, micros)`, oldest first.
    #[must_use]
    pub fn records(&self) -> Vec<(TeamId, String, i64)> {
        let state = self.lock();
        state
            .teams
            .iter()
            .map(|(id, row)| (TeamId::from_uuid(*id), &row.book))
            .chain(
                state
                    .unseeded_books
                    .iter()
                    .map(|(team, book)| (*team, book)),
            )
            .flat_map(|(team, book)| {
                book.rows
                    .iter()
                    .filter(|row| row.kind == Some(looptake_core::UsageKind::LanguageModel))
                    .map(move |row| (team, row.ref_kind.clone().unwrap_or_default(), row.micros))
            })
            .collect()
    }

    /// Store a team that signed up at `created_at`, on Free with an empty meter.
    pub fn seed_team(&self, team: TeamId, created_at: DateTime<Utc>) {
        self.lock().teams.insert(
            team.as_uuid(),
            TeamRow {
                subscription: None,
                book: looptake_db::usage::Book::default(),
                created_at,
            },
        );
    }

    /// Give a seeded team a subscription.
    pub fn set_subscription(&self, team: TeamId, subscription: looptake_core::Subscription) {
        if let Some(row) = self.lock().teams.get_mut(&team.as_uuid()) {
            row.subscription = Some(subscription);
        }
    }

    /// Seed a seeded team's meter with `used` micro-USD in its current period.
    pub fn set_used(&self, team: TeamId, used: i64, at: DateTime<Utc>) {
        if let Some(row) = self.lock().teams.get_mut(&team.as_uuid()) {
            let terms = looptake_db::usage::Terms::of(&row.allowance(at));
            row.book.period_start = Some(terms.period.start);
            row.book.used = used;
        }
    }

    /// Reserve usage as the API does before it queues a job.
    pub fn reserve_usage(&self, team: TeamId, usage: &looptake_db::usage::NewUsage) {
        let at = self.clock.now();
        self.with_book(team, at, |book, terms| {
            book.write(team, terms, usage, true, at)
        })
        .unwrap_or_else(|error| panic!("the reservation fixture failed: {error}"));
    }

    /// A team's meter and ledger, for a test that has to assert on them directly.
    #[must_use]
    pub fn usage_book(&self, team: TeamId) -> looptake_db::usage::Book {
        let state = self.lock();
        state.teams.get(&team.as_uuid()).map_or_else(
            || state.unseeded_books.get(&team).cloned().unwrap_or_default(),
            |row| row.book.clone(),
        )
    }

    /// Every settlement written, as `(ref_id, subject) -> micros` (negative: given back).
    #[must_use]
    pub fn settlements(&self) -> BTreeMap<(Uuid, String), i64> {
        let state = self.lock();
        state
            .teams
            .values()
            .map(|row| &row.book)
            .chain(state.unseeded_books.values())
            .flat_map(|book| book.rows.iter())
            .filter(|row| row.entry_type == looptake_db::usage::EntryType::Settle)
            .filter_map(|row| Some(((row.ref_id?, row.ref_kind.clone()?), row.micros)))
            .collect()
    }

    /// Store a post and its targets.
    pub fn seed_post(&self, team: TeamId, post: PostSeed, targets: Vec<PostTarget>) {
        let ids: Vec<Uuid> = targets.iter().map(|target| target.id).collect();
        let mut state = self.lock();
        for target in targets {
            state.targets.insert(target.id, (team, target));
        }
        state.posts.insert(post.id.as_uuid(), (team, post, ids));
    }

    /// Drop a post row and leave its target rows behind.
    ///
    /// No route can produce this (`0014` cascades); it checks the double refuses the claim as
    /// `CLAIM_TARGET` does.
    #[cfg(test)]
    pub fn orphan_the_targets_of(&self, post: PostId) {
        self.lock().posts.remove(&post.as_uuid());
    }

    /// Store a connected `ViceVox` account on [`DEFAULT_NETWORK`] with a plaintext key.
    ///
    /// Plaintext here and sealed in Postgres: the vault is `crates/providers`' business, and a
    /// double that re-implemented `XChaCha20Poly1305` would be testing the double's crypto.
    pub fn seed_account(&self, team: TeamId, id: AccountId, key: impl Into<String>) {
        self.seed_account_on(team, id, key, DEFAULT_NETWORK);
    }

    /// The same, on a named network.
    pub fn seed_account_on(
        &self,
        team: TeamId,
        id: AccountId,
        key: impl Into<String>,
        network: &str,
    ) {
        self.lock().accounts.insert(
            id.as_uuid(),
            StoredAccount {
                team,
                api_key: Some(key.into()),
                remote_id: format!("remote_{}", id.as_uuid().as_u128()),
                network: network.to_owned(),
                status: looptake_core::AccountStatus::Connected,
                last_error: None,
            },
        );
    }

    /// Mark a seeded account `expired`, as the worker does when `ViceVox` refuses its key.
    pub fn expire_account(&self, id: AccountId) {
        if let Some(row) = self.lock().accounts.get_mut(&id.as_uuid()) {
            row.status = looptake_core::AccountStatus::Expired;
        }
    }

    /// Leave a seeded connection in the state `DELETE /api/session/accounts/{id}` leaves.
    ///
    /// As `looptake_db::accounts::disconnect` writes: `revoked`, the key null, the row kept so
    /// `post_targets` still resolve.
    pub fn disconnect_account(&self, id: AccountId) {
        if let Some(row) = self.lock().accounts.get_mut(&id.as_uuid()) {
            row.status = looptake_core::AccountStatus::Revoked;
            row.api_key = None;
        }
    }

    /// The row's status and its last error.
    #[must_use]
    pub fn account_state(
        &self,
        id: AccountId,
    ) -> Option<(looptake_core::AccountStatus, Option<String>)> {
        self.lock()
            .accounts
            .get(&id.as_uuid())
            .map(|row| (row.status, row.last_error.clone()))
    }

    /// Why the team's `ViceVox` connection needs a reconnect, if it does.
    #[must_use]
    pub fn reconnect_reason(&self, team: TeamId) -> Option<String> {
        self.lock().refused_connections.get(&team).cloned()
    }

    /// Store an automation.
    pub fn seed_automation(&self, team: TeamId, automation: AutomationSubject) {
        self.lock()
            .automations
            .insert(automation.id.as_uuid(), (team, automation));
    }

    /// Archive a workspace, as `POST /workspaces/{id}/archive` does.
    ///
    /// Touches no post and no automation: work is withheld when it would run.
    pub fn archive_workspace(&self, workspace: WorkspaceId) {
        self.lock().archived_workspaces.insert(workspace.as_uuid());
    }

    /// Un-archive it, as `POST /workspaces/{id}/restore` does.
    pub fn restore_workspace(&self, workspace: WorkspaceId) {
        self.lock().archived_workspaces.remove(&workspace.as_uuid());
    }

    /// Store a workspace's brand context.
    ///
    /// The row id is derived from the workspace, unique per workspace for the
    /// `order by refreshed_at, id` tiebreak.
    /// The element versions jobs wrote, oldest first.
    pub fn element_versions(
        &self,
    ) -> Vec<(
        TeamId,
        looptake_core::ElementId,
        looptake_core::ElementBody,
        String,
    )> {
        self.lock().element_versions.clone()
    }

    pub fn seed_brand(&self, team: TeamId, workspace: WorkspaceId, brand: BrandContext) {
        let id = workspace.as_uuid();
        self.lock()
            .brands
            .insert(workspace.as_uuid(), (team, id, brand));
    }

    /// Record a quota counter for one team, period and metric, as `looptake_consume_quota` would.
    pub fn seed_usage(
        &self,
        team: TeamId,
        period_start: chrono::NaiveDate,
        metric: &str,
        used: i32,
    ) {
        self.lock()
            .usage
            .insert((team.as_uuid(), period_start, metric.to_owned()), used);
    }

    /// Every counter still stored for a team, oldest period first.
    pub fn usage_periods(&self, team: TeamId) -> Vec<chrono::NaiveDate> {
        let mut found: Vec<chrono::NaiveDate> = self
            .lock()
            .usage
            .keys()
            .filter(|(owner, _, _)| *owner == team.as_uuid())
            .map(|(_, period, _)| *period)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Store the angles a workspace has already used.
    pub fn seed_angles(&self, workspace: WorkspaceId, angles: Vec<UsedAngle>) {
        self.lock().angles.insert(workspace.as_uuid(), angles);
    }

    /// Store an automation's review queue.
    pub fn seed_reviewed(
        &self,
        team: TeamId,
        automation: AutomationId,
        suggestions: Vec<ReviewedSuggestion>,
    ) {
        let mut state = self.lock();
        let entry = state
            .reviewed
            .entry(automation.as_uuid())
            .or_insert_with(|| (team, Vec::new()));
        entry.0 = team;
        entry.1.extend(suggestions);
    }

    /// Store a studio render row.
    pub fn seed_studio(&self, team: TeamId, studio: StudioJob) {
        self.lock().studio.insert(studio.id, (team, studio));
    }

    /// Store an asset, as `POST /assets` leaves it: a URL, a declared kind, nothing measured.
    pub fn seed_asset(&self, team: TeamId, asset: InfluencerAssetSeed) {
        self.lock().assets.insert(
            asset.id.as_uuid(),
            (
                team,
                AssetRow {
                    subject: asset,
                    probe: Probe::default(),
                    detected_kind: None,
                    url_expires_at: None,
                },
            ),
        );
    }

    /// Where one asset's object went, and how long its URL lasts.
    ///
    /// The whole triple `record_object` writes, so a test can check the URL as well as the key.
    #[must_use]
    pub fn asset_object(
        &self,
        id: looptake_core::AssetId,
    ) -> Option<(
        Option<String>,
        String,
        Option<chrono::DateTime<chrono::Utc>>,
    )> {
        self.lock().assets.get(&id.as_uuid()).map(|(_, row)| {
            (
                row.subject.storage_key.clone(),
                row.subject.url.clone(),
                row.url_expires_at,
            )
        })
    }

    /// What the probe recorded against one asset.
    #[must_use]
    pub fn asset_probe(&self, id: looptake_core::AssetId) -> Option<Probe> {
        self.lock()
            .assets
            .get(&id.as_uuid())
            .map(|(_, row)| row.probe)
    }

    /// Store an influencer, as `POST /influencers` leaves it: `queued`, no preview, no voice.
    pub fn seed_influencer(&self, team: TeamId, influencer: InfluencerSubject) {
        self.lock().influencers.insert(
            influencer.id.as_uuid(),
            (
                team,
                InfluencerRow {
                    subject: influencer,
                    preview_video_url: None,
                    last_error: None,
                },
            ),
        );
    }

    /// One influencer row, as this store holds it.
    #[must_use]
    pub fn influencer_row(&self, id: looptake_core::InfluencerId) -> Option<InfluencerRow> {
        self.lock()
            .influencers
            .get(&id.as_uuid())
            .map(|(_, row)| row.clone())
    }

    /// Store an influencer video, as `POST /influencers/{id}/videos` leaves it.
    pub fn seed_video(&self, team: TeamId, video: VideoSubject) {
        self.lock().videos.insert(
            video.id.as_uuid(),
            (
                team,
                VideoRow {
                    subject: video,
                    video_url: None,
                    thumbnail_url: None,
                    last_error: None,
                },
            ),
        );
    }

    /// One influencer video row.
    #[must_use]
    pub fn video_row(&self, id: looptake_core::VideoId) -> Option<VideoRow> {
        self.lock()
            .videos
            .get(&id.as_uuid())
            .map(|(_, row)| row.clone())
    }

    /// The posts one automation has scheduled, in publishing order.
    #[must_use]
    pub fn automation_post_rows(&self, automation: AutomationId) -> Vec<AutomationPost> {
        let mut rows = self
            .lock()
            .automation_posts
            .get(&automation.as_uuid())
            .cloned()
            .unwrap_or_default();
        rows.sort_by_key(|row| row.scheduled_time);
        rows
    }

    /// One post as this store holds it, declarations included.
    ///
    /// Shows what a launch wrote onto the post row, which the publisher reads.
    #[must_use]
    pub fn post_seed(&self, id: PostId) -> Option<PostSeed> {
        self.lock()
            .posts
            .get(&id.as_uuid())
            .map(|(_, seed, _)| seed.clone())
    }

    /// One studio render row.
    #[must_use]
    pub fn studio_row(&self, id: Uuid) -> Option<StudioJob> {
        self.lock().studio.get(&id).map(|(_, row)| row.clone())
    }

    // -- fault injection ---------------------------------------------------------------------

    /// Hand a running job to another worker, as a reclaim would.
    ///
    /// The only way to exercise "the heartbeat returned false", which is the instruction that
    /// stops a worker writing a result for a job it no longer owns.
    pub fn steal_lease(&self, id: JobId, new_owner: &str) {
        if let Some(job) = self.lock().jobs.get_mut(&id.as_uuid()) {
            job.locked_by = Some(new_owner.to_owned());
        }
    }

    /// Have the next render claim find that somebody else has already paid the provider.
    ///
    /// Simulates a second worker submitting between this worker's read and its claim; a consumer that
    /// trusted the read would submit (and pay for) a second render. `job_id` should be an id the video
    /// fake really issued.
    pub fn submit_between_read_and_claim(&self, job_id: &str) {
        self.lock().raced_submission = Some(job_id.to_owned());
    }

    /// Put a target into the unresolvable window: `publishing` with no handle.
    ///
    /// This is what a worker that died between the compare-and-set and the platform's answer
    /// leaves behind, and it is the state [`crate::jobs::publish`] refuses to retry.
    pub fn strand_target(&self, target: Uuid) {
        if let Some((_, row)) = self.lock().targets.get_mut(&target) {
            row.status = PostStatus::Publishing;
            row.platform_post_id = None;
        }
    }

    // -- inspection --------------------------------------------------------------------------

    /// One job, as stored.
    #[must_use]
    pub fn job(&self, id: JobId) -> Option<Job> {
        self.lock().jobs.get(&id.as_uuid()).cloned()
    }

    /// Every job enqueued through the port, in order.
    #[must_use]
    pub fn enqueued(&self) -> Vec<Job> {
        self.lock().enqueued.clone()
    }

    /// Every job enqueued of one kind.
    #[must_use]
    pub fn enqueued_of(&self, kind: &str) -> Vec<Job> {
        self.lock()
            .enqueued
            .iter()
            .filter(|job| job.kind == kind)
            .cloned()
            .collect()
    }

    /// Subscribe an endpoint, returning its id.
    ///
    /// Ids are `0x600 + n` so a failing assertion prints something a person can match against the
    /// order they were seeded in.
    pub fn seed_webhook(&self, seed: WebhookSeed) -> Uuid {
        let now = self.clock.now();
        let mut state = self.lock();
        let sequence = u128::try_from(state.webhooks.len()).unwrap_or(0);
        let id = Uuid::from_u128(0x600 + sequence);
        state.webhooks.insert(
            id,
            StoredWebhook {
                team: seed.team,
                row: looptake_db::webhooks::Webhook {
                    id,
                    team_id: seed.team,
                    workspace_id: seed.workspace,
                    url: seed.url,
                    events: seed.events,
                    description: None,
                    active: seed.active,
                    failure_count: seed.failures,
                    disabled_at: None,
                    disabled_reason: None,
                    last_delivery_at: None,
                    // Ordered by creation, so a fan-out over several endpoints is deterministic.
                    created_at: now
                        + chrono::TimeDelta::milliseconds(i64::try_from(sequence).unwrap_or(0)),
                },
                secret: seed.secret,
            },
        );
        id
    }

    /// One subscription, as stored.
    #[must_use]
    pub fn webhook(&self, id: Uuid) -> Option<looptake_db::webhooks::Webhook> {
        self.lock()
            .webhooks
            .get(&id)
            .map(|stored| stored.row.clone())
    }

    /// Every delivery for one endpoint, with the status it is in, newest last.
    #[must_use]
    pub fn deliveries_for(&self, webhook: Uuid) -> Vec<(Uuid, DeliveryStatus)> {
        self.lock()
            .deliveries
            .values()
            .filter(|(_, row)| row.webhook_id == webhook)
            .map(|(_, row)| (row.id, row.status))
            .collect()
    }

    /// One delivery's recorded attempts.
    #[must_use]
    pub fn attempt_log(&self, delivery: Uuid) -> Vec<looptake_db::webhooks::Attempt> {
        self.lock()
            .deliveries
            .get(&delivery)
            .map_or_default(|(_, row)| row.attempt_log.clone())
    }

    /// One content row.
    #[must_use]
    pub fn content_row(&self, id: ContentId) -> Option<Content> {
        self.lock()
            .content
            .get(&id.as_uuid())
            .map(|(_, content)| content.clone())
    }

    /// One post target.
    #[must_use]
    pub fn target(&self, id: Uuid) -> Option<PostTarget> {
        self.lock().targets.get(&id).map(|(_, row)| row.clone())
    }

    /// Change one target row directly, as `PATCH /posts/{id}` does to its override.
    pub fn with_target(&self, id: Uuid, edit: impl FnOnce(&mut PostTarget)) {
        if let Some((_, row)) = self.lock().targets.get_mut(&id) {
            edit(row);
        }
    }

    /// One post's status.
    #[must_use]
    pub fn post_status(&self, id: PostId) -> Option<PostStatus> {
        self.lock()
            .posts
            .get(&id.as_uuid())
            .map(|(_, post, _)| post.status)
    }

    /// One post's approval state.
    ///
    /// `Some(None)` is a post that was never gated; `None` is a post that does not exist.
    pub fn post_approval(&self, id: PostId) -> Option<Option<looptake_core::ApprovalStatus>> {
        self.lock()
            .posts
            .get(&id.as_uuid())
            .map(|(_, post, _)| post.approval)
    }

    /// One post's *render* status, which is a different question from its post status.
    ///
    /// A post whose media could never be fetched is still `scheduled`; this column reaching `failed`
    /// is what tells the customer to stop polling.
    #[must_use]
    pub fn post_render_status(&self, id: PostId) -> Option<RenderStatus> {
        self.lock()
            .posts
            .get(&id.as_uuid())
            .map(|(_, post, _)| post.render_status)
    }

    /// Every generation stored by an automation batch.
    #[must_use]
    pub fn generations(&self) -> Vec<PlannedGeneration> {
        self.lock()
            .generations
            .iter()
            .map(|(_, _, planned)| planned.clone())
            .collect()
    }

    /// One automation, as stored.
    #[must_use]
    pub fn automation(&self, id: AutomationId) -> Option<AutomationSubject> {
        self.lock()
            .automations
            .get(&id.as_uuid())
            .map(|(_, subject)| subject.clone())
    }

    /// Every trend in the library, newest first.
    #[must_use]
    pub fn trend_rows(&self) -> Vec<Trend> {
        let state = self.lock();
        let mut rows: Vec<Trend> = state
            .trends
            .values()
            .map(|stored| stored.trend.clone())
            .collect();
        rows.sort_by(|a, b| {
            b.observed_at
                .cmp(&a.observed_at)
                .then(b.metric.cmp(&a.metric))
                .then(a.title.cmp(&b.title))
        });
        rows
    }

    /// Seed one session row, returning its id.
    ///
    /// Ids are `0x5e5 + n` so a failing assertion shows the seed order.
    pub fn seed_session(
        &self,
        expires_at: DateTime<Utc>,
        revoked_at: Option<DateTime<Utc>>,
    ) -> Uuid {
        let mut state = self.lock();
        let sequence = u128::try_from(state.sessions.len()).unwrap_or(0);
        let id = Uuid::from_u128(0x5e5 + sequence);
        state.sessions.insert(
            id,
            StoredSession {
                expires_at,
                revoked_at,
            },
        );
        id
    }

    /// Every session id still in the table, so a sweep is judged by what it left, not only by the
    /// count it returned.
    #[must_use]
    pub fn session_ids(&self) -> Vec<Uuid> {
        self.lock().sessions.keys().copied().collect()
    }

    // -- shared guards -----------------------------------------------------------------------

    /// The tenancy check every read makes. `NotFound` for both causes; see the module docs.
    fn same_team(expected: TeamId, actual: TeamId) -> WorkerResult<()> {
        if expected == actual {
            Ok(())
        } else {
            Err(WorkerError::Database(DbError::NotFound))
        }
    }
}

#[async_trait]
impl JobQueue for MemoryStore {
    async fn claim(
        &self,
        worker_id: &str,
        lease: Duration,
        kinds: Option<&[String]>,
    ) -> WorkerResult<Option<Job>> {
        if worker_id.is_empty() {
            // The same refusal `looptake_db::jobs::claim` makes, and for the same reason: an empty
            // worker id would make every heartbeat and every completion match every other
            // worker's jobs.
            return Err(WorkerError::Database(DbError::InvalidRow {
                detail: "a worker must identify itself to claim a job".to_owned(),
            }));
        }

        let now = self.clock.now();
        let mut state = self.lock();
        state.claims += 1;

        // `order by priority, run_at, id`, exactly as the claim function does.
        let mut ready: Vec<&mut Job> = state
            .jobs
            .values_mut()
            .filter(|job| job.status == JobStatus::Pending && job.run_at <= now)
            .filter(|job| kinds.is_none_or(|kinds| kinds.contains(&job.kind)))
            .collect();
        ready.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then(a.run_at.cmp(&b.run_at))
                .then(a.id.as_uuid().cmp(&b.id.as_uuid()))
        });

        let Some(job) = ready.into_iter().next() else {
            return Ok(None);
        };
        job.status = JobStatus::Running;
        job.locked_by = Some(worker_id.to_owned());
        job.locked_at = Some(now);
        job.lease_expires_at = Some(now + chrono::TimeDelta::from_std(lease).unwrap_or_default());
        // Counted by the claim, not by the failure: a worker that dies holding a lease never
        // reports anything, so counting at failure time lets it retry forever.
        job.attempts += 1;
        job.updated_at = now;
        Ok(Some(job.clone()))
    }

    async fn heartbeat(&self, id: JobId, worker_id: &str, lease: Duration) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(&id.as_uuid()) else {
            return Ok(false);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(false);
        }
        job.lease_expires_at = Some(now + chrono::TimeDelta::from_std(lease).unwrap_or_default());
        job.updated_at = now;
        Ok(true)
    }

    async fn complete(
        &self,
        id: JobId,
        worker_id: &str,
        result: Option<&serde_json::Value>,
    ) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(&id.as_uuid()) else {
            return Ok(false);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(false);
        }
        job.status = JobStatus::Succeeded;
        job.result = result.cloned();
        job.finished_at = Some(now);
        job.locked_by = None;
        job.lease_expires_at = None;
        job.last_error = None;
        job.updated_at = now;
        Ok(true)
    }

    async fn fail(
        &self,
        id: JobId,
        worker_id: &str,
        error: &str,
        retry_in: Option<Duration>,
    ) -> WorkerResult<Option<JobStatus>> {
        let now = self.clock.now();
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(&id.as_uuid()) else {
            return Ok(None);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(None);
        }
        // The bury/retry decision as `looptake_fail_job` makes it: attempts were incremented by the
        // claim, so a job on its last attempt is buried rather than re-queued to fail again.
        let buried = job.attempts >= job.max_attempts;
        job.status = if buried {
            JobStatus::Dead
        } else {
            JobStatus::Pending
        };
        job.last_error = Some(error.to_owned());
        job.locked_by = None;
        job.locked_at = None;
        job.lease_expires_at = None;
        job.finished_at = buried.then_some(now);
        if !buried {
            let delay = retry_in.unwrap_or(Duration::from_secs(10));
            job.run_at = now + chrono::TimeDelta::from_std(delay).unwrap_or_default();
        }
        job.updated_at = now;
        Ok(Some(job.status))
    }

    async fn bury(&self, id: JobId, worker_id: &str, error: &str) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(&id.as_uuid()) else {
            return Ok(false);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(false);
        }
        job.status = JobStatus::Dead;
        job.last_error = Some(error.to_owned());
        job.locked_by = None;
        job.locked_at = None;
        job.lease_expires_at = None;
        job.finished_at = Some(now);
        job.updated_at = now;
        Ok(true)
    }

    async fn reclaim_expired(&self, limit: i32) -> WorkerResult<i32> {
        let now = self.clock.now();
        let mut state = self.lock();
        let mut moved = 0_i32;
        for job in state.jobs.values_mut() {
            if moved >= limit.max(1) {
                break;
            }
            if job.status != JobStatus::Running
                || job.lease_expires_at.is_none_or(|expiry| expiry >= now)
            {
                continue;
            }
            // A reclaimed job with no attempts left is buried, so a job that keeps crashing its
            // worker reaches the dead-letter view rather than being reclaimed forever.
            let buried = job.attempts >= job.max_attempts;
            job.status = if buried {
                JobStatus::Dead
            } else {
                JobStatus::Pending
            };
            job.locked_by = None;
            job.locked_at = None;
            job.lease_expires_at = None;
            job.finished_at = buried.then_some(now);
            job.last_error = job
                .last_error
                .clone()
                .or_else(|| Some("lease expired; worker presumed dead".to_owned()));
            job.updated_at = now;
            moved += 1;
        }
        Ok(moved)
    }

    async fn enqueue(&self, team: Option<TeamId>, new: &NewJob) -> WorkerResult<JobId> {
        let now = self.clock.now();
        let mut state = self.lock();

        // One live job per dedupe key, matching `job_queue_dedupe_key`: the same work enqueued
        // twice while the first is still pending is one job, and the caller gets that job's id.
        if let Some(key) = &new.dedupe_key
            && let Some(existing) = state
                .jobs
                .values()
                .find(|job| job.dedupe_key.as_ref() == Some(key) && job.status.holds_dedupe_key())
        {
            return Ok(existing.id);
        }

        let job = Job {
            id: new.id,
            team_id: team,
            workspace_id: new.workspace_id,
            kind: new.kind.clone(),
            payload: new.payload.clone(),
            status: JobStatus::Pending,
            priority: new.priority.unwrap_or(100),
            run_at: new.run_at.unwrap_or(now),
            attempts: 0,
            max_attempts: new
                .max_attempts
                .unwrap_or(looptake_db::jobs::DEFAULT_MAX_ATTEMPTS),
            locked_by: None,
            locked_at: None,
            lease_expires_at: None,
            last_error: None,
            result: None,
            finished_at: None,
            dedupe_key: new.dedupe_key.clone(),
            created_at: now,
            updated_at: now,
        };
        state.jobs.insert(job.id.as_uuid(), job.clone());
        state.enqueued.push(job);
        Ok(new.id)
    }
}

#[async_trait]
impl ContentStore for MemoryStore {
    async fn load(&self, team: TeamId, id: ContentId) -> WorkerResult<Content> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, content) = state
            .content
            .get(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the content row",
            })?;
        Self::same_team(team, *owner)?;
        Ok(content.clone())
    }

    async fn begin_render(&self, team: TeamId, id: ContentId) -> WorkerResult<RenderClaim> {
        let mut state = self.lock();
        // A second worker's submission, landing between this one's read of the studio row and its
        // claim of the content row. The two are different rows in Postgres as well, which is why
        // the raced id is written here and read there.
        if let Some(job_id) = state.raced_submission.take()
            && let Some((_, studio)) = state
                .studio
                .values_mut()
                .find(|(_, studio)| studio.content_id == id)
            && studio.provider_job_id.is_none()
        {
            // The winner's whole write: `claim_studio_render` sets `rendering` and the id in one
            // statement.
            if studio.status == RenderStatus::Pending {
                studio.status = RenderStatus::Pending.transition_to(RenderStatus::Rendering)?;
            }
            studio.provider_job_id = Some(job_id);
        }
        let (owner, content) =
            state
                .content
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the content row",
                })?;
        Self::same_team(team, *owner)?;
        match content.render_status {
            RenderStatus::Ready => Ok(RenderClaim::AlreadyReady),
            RenderStatus::Failed => Ok(RenderClaim::AlreadyFailed),
            // Already `rendering` means this job was reclaimed from a worker that had it. There is
            // no self-transition to make and nothing to undo: the render is idempotent and its
            // output is content-addressed, so re-running it produces the same bytes.
            RenderStatus::Rendering => Ok(RenderClaim::Proceed),
            RenderStatus::Pending => {
                content.render_status =
                    RenderStatus::Pending.transition_to(RenderStatus::Rendering)?;
                Ok(RenderClaim::Proceed)
            }
        }
    }

    async fn finish_render(
        &self,
        team: TeamId,
        id: ContentId,
        ready: &ReadyRender,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        let (owner, content) =
            state
                .content
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the content row",
                })?;
        Self::same_team(team, *owner)?;
        content.render_status = content.render_status.transition_to(RenderStatus::Ready)?;
        content.media.clone_from(&ready.media);
        content.output_url = Some(ready.output_url.clone());
        content.thumbnail_url.clone_from(&ready.thumbnail_url);
        content.storage_key = Some(ready.storage_key.clone());
        content.duration_ms = ready.duration_ms;
        content.rendered_at = Some(ready.at);
        content.last_error = None;
        content.updated_at = ready.at;
        Ok(())
    }

    async fn fail_render(&self, team: TeamId, id: ContentId, error: &str) -> WorkerResult<()> {
        let now = self.clock.now();
        let mut state = self.lock();
        let (owner, content) =
            state
                .content
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the content row",
                })?;
        Self::same_team(team, *owner)?;
        if content.render_status == RenderStatus::Failed {
            // Already failed. Tolerated rather than refused because the refund job reaches here
            // after the render job has already marked the row, and a second writer of the same
            // fact must not turn a completed refund into a retried one.
            return Ok(());
        }
        content.render_status = content.render_status.transition_to(RenderStatus::Failed)?;
        content.last_error = Some(error.to_owned());
        content.updated_at = now;
        Ok(())
    }

    async fn studio_job(&self, team: TeamId, content: ContentId) -> WorkerResult<StudioJob> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, row) = state
            .studio
            .values()
            .find(|(_, row)| row.content_id == content)
            .ok_or(WorkerError::Missing {
                subject: "the studio render",
            })?;
        Self::same_team(team, *owner)?;
        Ok(row.clone())
    }

    async fn record_studio_submission(
        &self,
        team: TeamId,
        content: ContentId,
        _provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .studio
            .values_mut()
            .find(|(_, row)| row.content_id == content)
            .ok_or(WorkerError::Missing {
                subject: "the studio render",
            })?;
        Self::same_team(team, *owner)?;
        // `pending → rendering` alongside the provider's id, exactly as `claim_studio_render` does
        // it in one statement. A row still saying `pending` after a submission is one whose settle
        // is an illegal transition.
        if row.status == RenderStatus::Pending {
            row.status = RenderStatus::Pending.transition_to(RenderStatus::Rendering)?;
        }
        row.provider_job_id = Some(job_id.to_owned());
        Ok(())
    }

    async fn settle_studio(
        &self,
        team: TeamId,
        content: ContentId,
        status: RenderStatus,
        _error: Option<&str>,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .studio
            .values_mut()
            .find(|(_, row)| row.content_id == content)
            .ok_or(WorkerError::Missing {
                subject: "the studio render",
            })?;
        Self::same_team(team, *owner)?;
        // Tolerated rather than refused when it is already there: the refund job and this consumer
        // can both reach a failed row, and a second writer of the same fact must not error.
        if row.status != status {
            row.status = row.status.transition_to(status)?;
        }
        Ok(())
    }

    async fn stalled(&self, team: TeamId, limit: i64) -> WorkerResult<Vec<StalledRender>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let mut rows: Vec<&Content> = state
            .content
            .values()
            // Filtered rather than refused, unlike every other method here: this is a listing, and
            // `content::pending` runs inside a `TeamScope` where row-level security removes another
            // team's rows without anybody being told about them.
            .filter(|(owner, _)| *owner == team)
            .map(|(_, content)| content)
            .filter(|content| {
                matches!(
                    content.render_status,
                    RenderStatus::Pending | RenderStatus::Rendering
                )
            })
            .collect();
        // `order by created_at, id`, as `SELECT_PENDING`. A `Vec` sort must break its own ties to agree
        // with Postgres.
        rows.sort_by(|left, right| {
            (left.created_at, left.id.as_uuid()).cmp(&(right.created_at, right.id.as_uuid()))
        });
        let out = rows
            .into_iter()
            // The same clamp `content::pending` applies to its bind, so a `limit` of zero or of
            // three thousand means here what it means there.
            .take(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(1))
            .map(|content| {
                let work = if content.deck.is_some() {
                    StalledWork::Deck
                } else if let Some((_, studio)) = state
                    .studio
                    .values()
                    .find(|(_, studio)| studio.content_id == content.id)
                {
                    StalledWork::Studio {
                        studio_render_id: studio.id,
                    }
                } else {
                    StalledWork::Fetched
                };
                StalledRender {
                    id: content.id,
                    workspace_id: content.workspace_id,
                    status: content.render_status,
                    work,
                }
            })
            .collect();
        Ok(out)
    }
}

#[async_trait]
impl BrandStore for MemoryStore {
    async fn save(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        id: Uuid,
        context: &BrandContext,
    ) -> WorkerResult<BrandWrite> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        if context.workspace_id != workspace {
            return Err(WorkerError::payload(
                "the derived context names a different workspace",
            ));
        }
        let mut state = self.lock();
        // The same comparison function `PgStore::save` uses, so "unchanged" means the same here.
        if let Some((owner, _, existing)) = state.brands.get_mut(&workspace.as_uuid())
            && *owner == team
            && crate::postgres::unchanged(existing, context)
        {
            // `mark_refreshed`'s half: only `refreshed_at` moves, so the two branches leave different
            // states.
            existing.refreshed_at = context.refreshed_at;
            return Ok(BrandWrite::Unchanged);
        }
        // An upsert, one row per workspace: a re-analysis replaces the context. `id` is used only when
        // the row is new, as in `INSERT_CONTEXT`.
        let existing_id = state.brands.get(&workspace.as_uuid()).map(|(_, id, _)| *id);
        state.brands.insert(
            workspace.as_uuid(),
            (team, existing_id.unwrap_or(id), context.clone()),
        );
        Ok(BrandWrite::Rewritten)
    }

    async fn stale(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<StaleBrand>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let mut due: Vec<(DateTime<Utc>, Uuid, StaleBrand)> = state
            .brands
            .values()
            // The tenant filter Postgres does not need because the policy does it. A double that
            // skipped it would let a test pass while the sweep read another team's workspaces.
            .filter(|(owner, _, _)| *owner == team)
            .filter(|(_, _, context)| context.refreshed_at < before)
            .map(|(_, id, context)| {
                (
                    context.refreshed_at,
                    *id,
                    StaleBrand {
                        workspace_id: context.workspace_id,
                        source_url: context.source_url.clone(),
                        refreshed_at: context.refreshed_at,
                    },
                )
            })
            .collect();
        // `order by refreshed_at, id`, oldest first, then the clamp `looptake_db::brand::stale` applies:
        // the order stops one workspace starving the rest, `id` makes it total, and the clamp bounds the
        // batch.
        due.sort_by_key(|(refreshed_at, id, _)| (*refreshed_at, *id));
        due.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(1));
        Ok(due.into_iter().map(|(_, _, row)| row).collect())
    }
}

#[async_trait]
impl PostStore for MemoryStore {
    async fn publish_plan(&self, team: TeamId, post: PostId) -> WorkerResult<PublishPlan> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, seed, target_ids) =
            state
                .posts
                .get(&post.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the post",
                })?;
        Self::same_team(team, *owner)?;

        let targets = target_ids
            .iter()
            .filter_map(|id| state.targets.get(id))
            .map(|(_, row)| PublishTarget {
                id: row.id,
                account_id: row.account_id,
                // A target whose account a test did not seed is on `FakePlatform`'s network.
                network: state
                    .accounts
                    .get(&row.account_id.as_uuid())
                    .map_or(DEFAULT_NETWORK, |account| account.network.as_str())
                    .to_owned(),
                status: row.status,
                copy: row.copy.clone(),
                platform_post_id: row.platform_post_id.clone(),
            })
            .collect();

        Ok(PublishPlan {
            post_id: seed.id,
            workspace_id: seed.workspace_id,
            status: seed.status,
            scheduled_time: seed.scheduled_time,
            caption: seed.caption.clone(),
            hashtags: seed.hashtags.clone(),
            media_key: seed.media_key.clone(),
            duration_s: seed.duration_s,
            ratio: seed.ratio,
            approval: seed.approval,
            // From the workspace set, never the seed: Postgres reads it from `workspaces` too.
            workspace_archived: state
                .archived_workspaces
                .contains(&seed.workspace_id.as_uuid()),
            // From the automation set, never the seed: Postgres reads it from `automations` too.
            automation_paused: seed.automation_id.is_some_and(|id| {
                state
                    .automations
                    .get(&id.as_uuid())
                    .is_some_and(|(_, subject)| {
                        subject.status == looptake_core::AutomationStatus::Paused
                    })
            }),
            // Off the content row, as Postgres reads it.
            cover_ms: seed
                .content_id
                .and_then(|id| state.content.get(&id.as_uuid()))
                .and_then(|(_, content)| content.cover_ms()),
            declarations: seed.declarations,
            targets,
        })
    }

    async fn claim_target(
        &self,
        team: TeamId,
        _post: PostId,
        target: Uuid,
        sending: SendingText<'_>,
    ) -> WorkerResult<TargetClaim> {
        let now = self.clock.now();
        let mut state = self.lock();
        let (owner, row) = state.targets.get(&target).ok_or(WorkerError::Missing {
            subject: "the post target",
        })?;
        Self::same_team(team, *owner)?;

        let post_id = row.post_id;
        let target_status = row.status;
        let handle = row.platform_post_id.clone();
        match target_status {
            // The compare-and-set. Of two workers holding the same job, exactly one arrives here
            // with the row still `scheduled`, and it is the only one that may call `publish`.
            PostStatus::Scheduled | PostStatus::Queued => {
                // `CLAIM_TARGET`'s post-side half, asked here because the caller asked it several awaits
                // ago. One read and `is_some_and`: a missing post row is refused, as
                // `exists (select 1 from posts ...)` refuses it.
                let Some((_, post, _)) = state.posts.get(&post_id.as_uuid()) else {
                    return Ok(TargetClaim::Withdrawn);
                };
                // The four post-side clauses, in `PgStore`'s order: cancelled-or-moved, holds, then words.
                //
                // A post cancelled or pushed into the future since the plan was read is not claimed.
                if post.status == PostStatus::Cancelled
                    || post.scheduled_time.is_some_and(|at| at > now)
                {
                    return Ok(TargetClaim::Withdrawn);
                }
                // The holds, through `HoldReason::of` so this and `jobs::publish`'s plan-level refusals
                // cannot answer differently.
                if let Some(reason) = HoldReason::of(
                    post.status,
                    post.approval,
                    // Off the workspace set and the automation map, never off the seed, as in
                    // `publish_plan`.
                    state
                        .archived_workspaces
                        .contains(&post.workspace_id.as_uuid()),
                    post.automation_id.is_some_and(|id| {
                        state
                            .automations
                            .get(&id.as_uuid())
                            .is_some_and(|(_, subject)| {
                                subject.status == looptake_core::AutomationStatus::Paused
                            })
                    }),
                ) {
                    return Ok(TargetClaim::Held { reason });
                }
                // Does the post still say what this attempt is about to send? `PATCH /posts/{id}` is legal
                // between the plan read and this claim. The target's own words (`0045`) are compared as
                // `CLAIM_TARGET` compares them: the three stored columns, not the string they compose to.
                let stored_copy = state
                    .targets
                    .get(&target)
                    .map_or_else(looptake_core::CopyOverride::default, |(_, row)| {
                        row.copy.clone()
                    });
                if post.caption != sending.caption
                    || post.hashtags != sending.hashtags
                    || &stored_copy != sending.over
                {
                    return Ok(TargetClaim::Stale);
                }
                let next = target_status.transition_to(PostStatus::Publishing)?;
                let (_, row) = state.targets.get_mut(&target).ok_or(WorkerError::Missing {
                    subject: "the post target",
                })?;
                row.status = next;
                row.published_at = None;
                Ok(TargetClaim::Claimed)
            }
            PostStatus::Publishing => {
                Ok(
                    handle.map_or(TargetClaim::Unresolved, |handle| TargetClaim::Resume {
                        handle: PublishHandle::new(handle),
                    }),
                )
            }
            status => Ok(TargetClaim::Settled { status }),
        }
    }

    async fn record_handle(
        &self,
        team: TeamId,
        _post: PostId,
        target: Uuid,
        handle: &PublishHandle,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state.targets.get_mut(&target).ok_or(WorkerError::Missing {
            subject: "the post target",
        })?;
        Self::same_team(team, *owner)?;
        // The statement's `where id = $1 and status = 'publishing'`: a target another worker has
        // already settled must not have a handle written onto it.
        if row.status != PostStatus::Publishing {
            return Err(WorkerError::Missing {
                subject: "the post target",
            });
        }
        row.platform_post_id = Some(handle.as_str().to_owned());
        Ok(())
    }

    async fn settle_target(
        &self,
        team: TeamId,
        _post: PostId,
        target: Uuid,
        outcome: &PublishOutcome,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state.targets.get_mut(&target).ok_or(WorkerError::Missing {
            subject: "the post target",
        })?;
        Self::same_team(team, *owner)?;
        row.status = row.status.transition_to(outcome.status)?;
        if let Some(remote_id) = &outcome.remote_id {
            row.platform_post_id = Some(remote_id.clone());
        }
        row.post_url.clone_from(&outcome.post_url);
        row.last_error.clone_from(&outcome.error);
        row.published_at = outcome.published_at;
        Ok(())
    }

    async fn refresh_post_status(&self, team: TeamId, post: PostId) -> WorkerResult<PostStatus> {
        let mut state = self.lock();
        let (owner, _, target_ids) = state
            .posts
            .get(&post.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the post",
            })?
            .clone();
        Self::same_team(team, owner)?;

        let targets: Vec<PostTarget> = target_ids
            .iter()
            .filter_map(|id| state.targets.get(id))
            .map(|(_, row)| row.clone())
            .collect();
        // The one definition of `partial`, shared with the API. A second one here is how the
        // dashboard and the worker come to disagree about a half-published post.
        let derived = derive_status(&targets);
        if let Some((_, seed, _)) = state.posts.get_mut(&post.as_uuid()) {
            seed.status = derived;
        }
        Ok(derived)
    }

    async fn set_post_render_status(
        &self,
        team: TeamId,
        post: PostId,
        to: RenderStatus,
        _error: Option<&str>,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, seed, _) =
            state
                .posts
                .get_mut(&post.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the post",
                })?;
        Self::same_team(team, *owner)?;
        // A bare assignment with no state guard, matching `looptake_db::posts::set_render_status`: the
        // guard is on the content row, and this must allow `pending → ready` in one job.
        seed.render_status = to;
        Ok(())
    }

    async fn stale_analytics(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<PostTarget>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let mut rows: Vec<PostTarget> = state
            .targets
            .values()
            .filter(|(owner, _)| *owner == team)
            .map(|(_, row)| row.clone())
            .filter(|row| row.status == PostStatus::Posted && row.platform_post_id.is_some())
            .filter(|row| row.analytics_fetched_at.is_none_or(|at| at < before))
            // `SELECT_STALE_ANALYTICS`'s `exists`: only targets of a connected account.
            .filter(|row| {
                state
                    .accounts
                    .get(&row.account_id.as_uuid())
                    .is_some_and(|account| {
                        account.status == looptake_core::AccountStatus::Connected
                    })
            })
            .collect();
        // Never-fetched first, then oldest: a post nobody has any numbers for is the one whose
        // dashboard row currently reads zero.
        rows.sort_by(|a, b| {
            a.analytics_fetched_at
                .cmp(&b.analytics_fetched_at)
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(usize::try_from(limit.max(0)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn due(
        &self,
        team: TeamId,
        now: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<crate::ports::DuePost>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let mut rows: Vec<crate::ports::DuePost> = state
            .posts
            .values()
            .filter(|(owner, _, _)| *owner == team)
            // The predicate of `SELECT_DUE`: `status = 'scheduled'` and a time that has come. Nothing
            // about approval or the render, because Postgres filters on neither.
            .filter(|(_, post, _)| post.status == PostStatus::Scheduled)
            .filter(|(_, post, _)| post.scheduled_time.is_some_and(|at| at <= now))
            // And a held run's slot is not due, as in `SELECT_DUE`.
            .filter(|(_, post, _)| {
                !post.automation_id.is_some_and(|id| {
                    state
                        .automations
                        .get(&id.as_uuid())
                        .is_some_and(|(_, subject)| {
                            subject.status == looptake_core::AutomationStatus::Paused
                        })
                })
            })
            .map(|(_, post, _)| crate::ports::DuePost {
                id: post.id,
                workspace_id: post.workspace_id,
                content_id: post.content_id,
                scheduled_time: post.scheduled_time,
                render_status: post.render_status,
                approval_status: post.approval,
                sandbox: post.sandbox,
            })
            .collect();
        // Oldest first, like `order by scheduled_time`.
        rows.sort_by(|a, b| {
            a.scheduled_time
                .cmp(&b.scheduled_time)
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn record_analytics(
        &self,
        team: TeamId,
        target: Uuid,
        snapshot: &AnalyticsSnapshot,
    ) -> WorkerResult<bool> {
        let mut state = self.lock();
        let Some((owner, row)) = state.targets.get_mut(&target) else {
            return Ok(false);
        };
        Self::same_team(team, *owner)?;
        row.views = snapshot.views;
        row.likes = snapshot.likes;
        row.comments = snapshot.comments;
        row.shares = snapshot.shares;
        row.saves = snapshot.saves;
        row.analytics_fetched_at = Some(snapshot.fetched_at);
        Ok(true)
    }
}

#[async_trait]
impl AccountStore for MemoryStore {
    async fn credentials(
        &self,
        team: TeamId,
        account: AccountId,
    ) -> WorkerResult<AccountCredentials> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let stored = state
            .accounts
            .get(&account.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the connected account",
            })?;
        Self::same_team(team, stored.team)?;

        // The same arm and `&'static str` as `PgStore::credentials`; `crate::jobs::publish` compares
        // against `crate::ports::NO_ACCESS_TOKEN`. An account that is not connected is not read.
        if stored.status == looptake_core::AccountStatus::Connected
            && state.refused_connections.contains_key(&team)
        {
            return Err(WorkerError::Provider(
                looptake_providers::ProviderError::Config(looptake_providers::RECONNECT),
            ));
        }
        let Some(key) = stored
            .api_key
            .as_deref()
            .filter(|_| stored.status == looptake_core::AccountStatus::Connected)
        else {
            return Err(WorkerError::Provider(
                looptake_providers::ProviderError::Config(crate::ports::NO_ACCESS_TOKEN),
            ));
        };
        Ok(AccountCredentials::new(
            ApiKey::new(key)?,
            stored.remote_id.clone(),
        )?)
    }

    async fn refused(&self, team: TeamId, used: &ApiKey) -> WorkerResult<bool> {
        if let Some(scripted) = self.scripted() {
            return Err(scripted);
        }
        let mut state = self.lock();
        // A connected account of the team holds the token: the stand-in for the team's connection.
        let current = state.accounts.values().any(|row| {
            row.team == team
                && row.status == looptake_core::AccountStatus::Connected
                && row.api_key.as_deref() == Some(used.expose())
        });
        if !current || state.refused_connections.contains_key(&team) {
            return Ok(false);
        }
        state
            .refused_connections
            .insert(team, looptake_providers::REFUSED.to_owned());
        Ok(true)
    }
}

/// A plan's writes against the maps, each under the lock and none across an await.
struct MemoryRunWrites<'a> {
    store: &'a MemoryStore,
    team: TeamId,
    at: DateTime<Utc>,
}

#[async_trait]
impl crate::chain::RunWrites for MemoryRunWrites<'_> {
    async fn start(&mut self, rows: &crate::chain::StepRun) -> WorkerResult<bool> {
        {
            let mut state = self.store.lock();
            let at = self.at;
            let reservation = looptake_db::usage::NewUsage::new(
                rows.item.id,
                looptake_core::UsageKind::Lab,
                rows.item.lane,
                rows.item.reserved_micros,
                Some(rows.item.id),
                looptake_db::lab::ITEM_REF_KIND,
            );
            let team = self.team;
            let (book, allowance) = match state.teams.get_mut(&team.as_uuid()) {
                Some(row) => {
                    let allowance = row.allowance(at);
                    (&mut row.book, allowance)
                }
                None => (state.unseeded_books.entry(team).or_default(), unseeded(at)),
            };
            let terms = looptake_db::usage::Terms::of(&allowance);
            if rows.item.reserved_micros > 0
                && book.write(team, &terms, &reservation, true, at).is_err()
            {
                return Ok(false);
            }
            state.lab.insert(
                rows.item.id,
                (
                    self.team,
                    crate::ports::LabJob {
                        run: rows.run.row(self.at),
                        item: looptake_db::lab::LabItem::queued(&rows.item, self.at),
                    },
                ),
            );
        }
        self.store.enqueue(Some(self.team), &rows.job).await?;
        Ok(true)
    }
}

#[async_trait]
impl crate::chain::ChainWrites for MemoryRunWrites<'_> {
    async fn post(&mut self, rows: &crate::chain::StepPost) -> WorkerResult<()> {
        self.store
            .lock()
            .chain_posts
            .push((self.team, rows.clone()));
        self.store.enqueue(Some(self.team), &rows.job).await?;
        Ok(())
    }
}

#[async_trait]
impl crate::ports::ChainStore for MemoryStore {
    async fn advance_lab_chain(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_db::lab_chains::LabChain> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let (mut chain, items) = {
            let state = self.lock();
            let chain = state
                .chains
                .get(&id)
                .filter(|(owner, _)| *owner == team)
                .map(|(_, chain)| chain.clone())
                .ok_or(WorkerError::Missing {
                    subject: "the plan",
                })?;
            let items: Vec<looptake_db::lab::LabItem> = chain
                .steps
                .iter()
                .filter_map(|step| step.item_id)
                .filter_map(|item| state.lab.get(&item).map(|(_, job)| job.item.clone()))
                .collect();
            (chain, items)
        };
        crate::chain::move_on(
            &mut chain,
            &items,
            at,
            mint,
            &mut MemoryRunWrites {
                store: self,
                team,
                at,
            },
        )
        .await?;
        chain.updated_at = at;
        self.lock().chains.insert(id, (team, chain.clone()));
        Ok(chain)
    }
}

#[async_trait]
impl crate::ports::LabStore for MemoryStore {
    async fn lab_job(&self, team: TeamId, item: Uuid) -> WorkerResult<crate::ports::LabJob> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        self.lock()
            .lab
            .get(&item)
            .filter(|(owner, _)| *owner == team)
            .map(|(_, job)| job.clone())
            .ok_or(WorkerError::Missing {
                subject: "the lab item",
            })
    }

    async fn claim_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::lab::ItemClaim> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        let allowance = state
            .teams
            .get(&team.as_uuid())
            .map_or_else(|| unseeded(at), |row| row.allowance(at));
        let slots = looptake_db::lab::Slots::of(&allowance);
        let target = state
            .lab
            .get(&item)
            .filter(|(owner, _)| *owner == team)
            .map(|(_, job)| job.item.clone())
            .ok_or(WorkerError::Missing {
                subject: "the lab item",
            })?;
        let claim = looptake_db::lab::decide(
            &target,
            state
                .lab
                .values()
                .filter(|(owner, _)| *owner == team)
                .map(|(_, job)| &job.item),
            slots,
        );
        if matches!(claim, looptake_db::lab::ItemClaim::Started(_))
            && target.status == looptake_db::lab::ItemStatus::Queued
            && let Some((_, job)) = state.lab.get_mut(&item)
        {
            job.item.status = looptake_db::lab::ItemStatus::Running;
            job.item.started_at.get_or_insert(at);
            return Ok(looptake_db::lab::ItemClaim::Started(job.item.clone()));
        }
        Ok(claim)
    }

    async fn note_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        note: &serde_json::Value,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        if let Some((owner, job)) = state.lab.get_mut(&item)
            && *owner == team
            && job.item.provider_job_id.is_none()
            && job.item.status == looptake_db::lab::ItemStatus::Running
            && let (Some(params), Some(note)) = (job.item.params.as_object_mut(), note.as_object())
        {
            for (key, value) in note {
                params.insert(key.clone(), value.clone());
            }
        }
        Ok(())
    }

    async fn record_lab_submission(
        &self,
        team: TeamId,
        item: Uuid,
        provider_job_id: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        if let Some((owner, job)) = state.lab.get_mut(&item)
            && *owner == team
            && job.item.provider_job_id.is_none()
        {
            job.item.provider_job_id = Some(provider_job_id.to_owned());
        }
        Ok(())
    }

    async fn finish_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        settlement: &looptake_db::lab::Settlement,
    ) -> WorkerResult<Option<looptake_db::lab::LabItem>> {
        let mut state = self.lock();
        let (_, job) = state
            .lab
            .get_mut(&item)
            .filter(|(owner, _)| *owner == team)
            .ok_or(WorkerError::Missing {
                subject: "the lab item",
            })?;
        if !job.item.status.is_active() {
            return Ok(None);
        }
        job.item.status = looptake_db::lab::ItemStatus::Succeeded;
        job.item.outputs = settlement.outputs.clone();
        job.item.provider_usd = settlement.provider_usd;
        job.item.cost_micros = Some(settlement.cost_micros);
        job.item.finished_at = Some(settlement.at);
        job.item.error = None;
        job.item.transcript.clone_from(&settlement.transcript);
        Ok(Some(job.item.clone()))
    }

    async fn fail_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        error: &str,
        at: DateTime<Utc>,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        if let Some((owner, job)) = state.lab.get_mut(&item)
            && *owner == team
            && job.item.status.is_active()
        {
            job.item.status = looptake_db::lab::ItemStatus::Failed;
            job.item.error = Some(error.to_owned());
            job.item.cost_micros = Some(0);
            job.item.finished_at = Some(at);
        }
        Ok(())
    }
}

#[async_trait]
impl crate::ports::CreationStore for MemoryStore {
    async fn creation(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        self.lock()
            .creations
            .get(&id)
            .filter(|(owner, _)| *owner == team)
            .map(|(_, row)| row.clone())
            .ok_or(WorkerError::Missing {
                subject: "the creation",
            })
    }

    async fn save_creation(
        &self,
        team: TeamId,
        creation: &looptake_db::creations::Creation,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let now = self.clock.now();
        let mut state = self.lock();
        let Some((owner, row)) = state.creations.get_mut(&creation.id) else {
            return Err(WorkerError::Missing {
                subject: "the creation",
            });
        };
        if *owner != team {
            return Err(WorkerError::Missing {
                subject: "the creation",
            });
        }
        let refunded_at = row.refunded_at.or(creation.refunded_at);
        *row = creation.clone();
        row.refunded_at = refunded_at;
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn record_creation(
        &self,
        team: TeamId,
        candidates: &[looptake_db::generations::NewGeneration],
        chosen: &[(looptake_core::GenerationId, ContentId)],
    ) -> WorkerResult<Vec<Content>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let now = self.clock.now();
        let mut state = self.lock();
        let mut out = Vec::with_capacity(chosen.len());
        for (generation_id, content_id) in chosen {
            let Some(generation) = candidates.iter().find(|row| row.id == *generation_id) else {
                return Err(WorkerError::payload(
                    "a chosen hook is not among the candidates",
                ));
            };
            let content = Content {
                id: *content_id,
                workspace_id: generation.workspace_id,
                generation_id: Some(generation.id),
                format: generation.format,
                deck: generation.deck.clone(),
                render_status: RenderStatus::Pending,
                media: Vec::new(),
                output_url: None,
                thumbnail_url: None,
                storage_key: None,
                duration_ms: None,
                content_hash: None,
                usage_micros: 0,
                refunded_at: None,
                rendered_at: None,
                last_error: None,
                created_at: now,
                updated_at: now,
            };
            state
                .content
                .insert(content_id.as_uuid(), (team, content.clone()));
            out.push(content);
        }
        state
            .created_generations
            .extend(candidates.iter().map(|row| (team, row.clone())));
        Ok(out)
    }

    async fn schedule_creation(
        &self,
        _team: TeamId,
        _workspace: WorkspaceId,
        post: PostId,
        content: ContentId,
        _copy: &crate::ports::CreationCopy,
        schedule: &looptake_db::creations::CreationSchedule,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        self.lock()
            .scheduled_creations
            .push((post, content, schedule.clone()));
        Ok(())
    }

    async fn fail_creation(&self, team: TeamId, id: Uuid, error: &str) -> WorkerResult<()> {
        if let Some(scripted) = self.scripted() {
            return Err(scripted);
        }
        let mut state = self.lock();
        match state.creations.get_mut(&id) {
            Some((owner, row)) if *owner == team => {
                if !row.is_terminal() {
                    "failed".clone_into(&mut row.status);
                    row.error = Some(error.to_owned());
                }
                Ok(())
            }
            _ => Err(WorkerError::Missing {
                subject: "the creation",
            }),
        }
    }
}

impl MemoryStore {
    /// The team's book and allowance at `at`, unseeded teams running as with billing off.
    fn with_book<R>(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
        act: impl FnOnce(&mut looptake_db::usage::Book, &looptake_db::usage::Terms) -> R,
    ) -> R {
        let mut state = self.lock();
        let (book, allowance) = match state.teams.get_mut(&team.as_uuid()) {
            Some(row) => {
                let allowance = row.allowance(at);
                (&mut row.book, allowance)
            }
            None => (state.unseeded_books.entry(team).or_default(), unseeded(at)),
        };
        act(book, &looptake_db::usage::Terms::of(&allowance))
    }
}

#[async_trait]
impl UsageStore for MemoryStore {
    async fn settle(
        &self,
        team: TeamId,
        request: &Settlement,
    ) -> WorkerResult<looptake_db::usage::Settled> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let at = self.clock.now();
        let settled = self.with_book(team, at, |book, terms| {
            book.settle(
                team,
                terms,
                request.entry_id,
                request.ref_id,
                request.subject.as_str(),
                request.total,
                request.note.as_deref(),
                at,
            )
        });
        // Stamped with the settlement, as `PgStore::settle` does in one transaction.
        if matches!(settled, looptake_db::usage::Settled::Written(_)) {
            let mut state = self.lock();
            match request.subject {
                crate::ports::UsageSubject::Creation => {
                    if let Some((_, row)) = state.creations.get_mut(&request.ref_id) {
                        row.refunded_at.get_or_insert(at);
                    }
                }
                crate::ports::UsageSubject::LabItem => {
                    if let Some((_, job)) = state.lab.get_mut(&request.ref_id) {
                        job.item.refunded_at.get_or_insert(at);
                    }
                }
                _ => {}
            }
        }
        Ok(settled)
    }

    async fn left(&self, team: TeamId, at: DateTime<Utc>) -> WorkerResult<Option<i64>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        Ok(self.with_book(team, at, |book, terms| book.reading(terms).meter.left()))
    }

    async fn allowance(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_core::Allowance> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        Ok(self
            .lock()
            .teams
            .get(&team.as_uuid())
            .map_or_else(|| unseeded(at), |row| row.allowance(at)))
    }

    async fn record(
        &self,
        team: TeamId,
        usage: &looptake_db::usage::NewUsage,
    ) -> WorkerResult<looptake_db::usage::Moved> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let at = self.clock.now();
        self.with_book(team, at, |book, terms| {
            book.write(team, terms, usage, false, at)
        })
        .map_err(WorkerError::Database)
    }

    async fn housekeep(
        &self,
        team: TeamId,
        keep_quotas_from: chrono::NaiveDate,
        at: DateTime<Utc>,
    ) -> WorkerResult<Housekeeping> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let (period, used) = self.with_book(team, at, |book, terms| {
            (book.reading(terms).period, book.used)
        });
        let mut state = self.lock();
        let before = state.usage.len();
        state.usage.retain(|(owner, period, _), _| {
            *owner != team.as_uuid() || *period >= keep_quotas_from
        });
        let pruned = before - state.usage.len();
        Ok(Housekeeping {
            period,
            used,
            quota_rows_pruned: pruned as u64,
        })
    }
}

/// An asset as this store holds it: what the port exposes plus whatever a probe has measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRow {
    /// What the port hands a consumer.
    pub subject: InfluencerAssetSeed,
    /// What the probe measured, or all `None` before it ran.
    pub probe: Probe,
    /// The kind the octets said it was, when that disagreed with the declared one.
    pub detected_kind: Option<AssetKind>,
    /// When the row's URL stops working. Held here rather than on the subject because the ingest
    /// writes it and no consumer reads it — the API's listing does, off the row itself.
    pub url_expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[async_trait]
impl AssetStore for MemoryStore {
    async fn asset(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
    ) -> WorkerResult<InfluencerAssetSeed> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, row) = state
            .assets
            .get(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the asset",
            })?;
        Self::same_team(team, *owner)?;
        let mut subject = row.subject.clone();
        // The port's `bytes` is "has this been measured", which is the probe's answer once it has
        // one and the row's declared value before that.
        subject.bytes = row.probe.bytes.or(subject.bytes);
        Ok(subject)
    }

    async fn record_object(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        storage_key: &str,
        url: &str,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .assets
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the asset",
            })?;
        Self::same_team(team, *owner)?;
        // All three, unconditionally, exactly as `RECORD_OBJECT` writes them: one fact about where the
        // bytes are, so no `coalesce`.
        row.subject.storage_key = Some(storage_key.to_owned());
        url.clone_into(&mut row.subject.url);
        row.url_expires_at = expires_at;
        Ok(())
    }

    async fn record_probe(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        probe: &Probe,
        kind: Option<AssetKind>,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .assets
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the asset",
            })?;
        Self::same_team(team, *owner)?;
        // `coalesce`, exactly as `RECORD_PROBE` writes it: a probe that read the byte count and not
        // the pixel dimensions must not null out dimensions an earlier attempt managed to read.
        row.probe.bytes = probe.bytes.or(row.probe.bytes);
        row.probe.width = probe.width.or(row.probe.width);
        row.probe.height = probe.height.or(row.probe.height);
        row.probe.duration_ms = probe.duration_ms.or(row.probe.duration_ms);
        row.probe.checksum = probe.checksum.or(row.probe.checksum);
        if let Some(kind) = kind {
            row.subject.kind = kind;
            row.detected_kind = Some(kind);
        }
        Ok(())
    }
}

/// An influencer as this store holds it: the subject the port exposes plus the two columns the
/// preview render writes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfluencerRow {
    /// What the port hands a consumer.
    pub subject: InfluencerSubject,
    /// The finished preview.
    pub preview_video_url: Option<String>,
    /// Why it failed.
    pub last_error: Option<String>,
}

/// An influencer video as this store holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRow {
    /// What the port hands a consumer.
    pub subject: VideoSubject,
    /// The finished video.
    pub video_url: Option<String>,
    /// Its poster frame.
    pub thumbnail_url: Option<String>,
    /// Why it failed.
    pub last_error: Option<String>,
}

/// The claim decision both influencer renders make, from a [`VideoStatus`].
///
/// `queued` and `processing` (a reclaim; the render is idempotent) proceed; the two terminal states
/// are the two reasons not to run, carried by [`RenderClaim`].
fn claim_from(status: VideoStatus) -> WorkerResult<(RenderClaim, VideoStatus)> {
    Ok(match status {
        VideoStatus::Ready => (RenderClaim::AlreadyReady, status),
        VideoStatus::Failed => (RenderClaim::AlreadyFailed, status),
        VideoStatus::Processing => (RenderClaim::Proceed, status),
        VideoStatus::Queued => (
            RenderClaim::Proceed,
            VideoStatus::Queued.transition_to(VideoStatus::Processing)?,
        ),
    })
}

#[async_trait]
impl InfluencerStore for MemoryStore {
    async fn influencer(
        &self,
        team: TeamId,
        id: looptake_core::InfluencerId,
    ) -> WorkerResult<InfluencerSubject> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, row) = state
            .influencers
            .get(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer",
            })?;
        Self::same_team(team, *owner)?;
        Ok(row.subject.clone())
    }

    async fn begin_preview(
        &self,
        team: TeamId,
        id: looptake_core::InfluencerId,
    ) -> WorkerResult<RenderClaim> {
        let mut state = self.lock();
        let raced = state.raced_submission.take();
        let (owner, row) =
            state
                .influencers
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the influencer",
                })?;
        Self::same_team(team, *owner)?;
        let (claim, status) = claim_from(row.subject.status)?;
        row.subject.status = status;
        if let Some(job_id) = raced {
            row.subject.provider_job_id.get_or_insert(job_id);
        }
        Ok(claim)
    }

    async fn record_preview_submission(
        &self,
        team: TeamId,
        id: looptake_core::InfluencerId,
        _provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) =
            state
                .influencers
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the influencer",
                })?;
        Self::same_team(team, *owner)?;
        // First writer wins, exactly as `claim_preview_render`'s `provider_job_id is null` does it.
        // A second one overwriting would strand the first submission at the provider — still
        // running, still billed, and now unpollable.
        if row.subject.provider_job_id.is_none() {
            row.subject.provider_job_id = Some(job_id.to_owned());
        }
        Ok(())
    }

    async fn finish_preview(
        &self,
        team: TeamId,
        id: looptake_core::InfluencerId,
        preview_video_url: &str,
        voice_id: Option<&str>,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        let (owner, row) =
            state
                .influencers
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the influencer",
                })?;
        Self::same_team(team, *owner)?;
        row.subject.status = row.subject.status.transition_to(VideoStatus::Ready)?;
        row.preview_video_url = Some(preview_video_url.to_owned());
        if let Some(voice) = voice_id {
            row.subject.voice_id = Some(voice.to_owned());
        }
        row.last_error = None;
        Ok(())
    }

    async fn fail_preview(
        &self,
        team: TeamId,
        id: looptake_core::InfluencerId,
        error: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) =
            state
                .influencers
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the influencer",
                })?;
        Self::same_team(team, *owner)?;
        if row.subject.status == VideoStatus::Failed {
            // Already failed. Tolerated for the same reason `fail_render` tolerates it: the refund
            // path reaches here after the render job has already marked the row, and a second
            // writer of the same fact must not turn a completed refund into a retried one.
            return Ok(());
        }
        row.subject.status = row.subject.status.transition_to(VideoStatus::Failed)?;
        row.last_error = Some(error.to_owned());
        Ok(())
    }

    async fn video(&self, team: TeamId, id: looptake_core::VideoId) -> WorkerResult<VideoSubject> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, row) = state
            .videos
            .get(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Self::same_team(team, *owner)?;
        Ok(row.subject.clone())
    }

    async fn begin_video(
        &self,
        team: TeamId,
        id: looptake_core::VideoId,
    ) -> WorkerResult<RenderClaim> {
        let mut state = self.lock();
        let raced = state.raced_submission.take();
        let (owner, row) = state
            .videos
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Self::same_team(team, *owner)?;
        let (claim, status) = claim_from(row.subject.status)?;
        row.subject.status = status;
        if let Some(job_id) = raced {
            row.subject.provider_job_id.get_or_insert(job_id);
        }
        Ok(claim)
    }

    async fn record_video_submission(
        &self,
        team: TeamId,
        id: looptake_core::VideoId,
        _provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .videos
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Self::same_team(team, *owner)?;
        if row.subject.provider_job_id.is_none() {
            row.subject.provider_job_id = Some(job_id.to_owned());
        }
        Ok(())
    }

    async fn finish_video(
        &self,
        team: TeamId,
        id: looptake_core::VideoId,
        ready: &ReadyVideo,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        let (owner, row) = state
            .videos
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Self::same_team(team, *owner)?;
        row.subject.status = row.subject.status.transition_to(VideoStatus::Ready)?;
        row.video_url = Some(ready.video_url.clone());
        row.thumbnail_url.clone_from(&ready.thumbnail_url);
        // The *delivered* duration and the charge computed from it, exactly as `mark_ready` writes
        // them in one statement. A row that says `ready` while still carrying the estimate is one
        // the billing reconciliation disagrees with forever.
        row.subject.duration_s = ready.duration_s;
        row.subject.usage_micros = ready.usage_micros;
        row.last_error = None;
        Ok(())
    }

    async fn fail_video(
        &self,
        team: TeamId,
        id: looptake_core::VideoId,
        error: &str,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, row) = state
            .videos
            .get_mut(&id.as_uuid())
            .ok_or(WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Self::same_team(team, *owner)?;
        if row.subject.status == VideoStatus::Failed {
            return Ok(());
        }
        row.subject.status = row.subject.status.transition_to(VideoStatus::Failed)?;
        row.last_error = Some(error.to_owned());
        Ok(())
    }
}

#[async_trait]
impl AutomationStore for MemoryStore {
    async fn load(&self, team: TeamId, id: AutomationId) -> WorkerResult<AutomationSubject> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, subject) =
            state
                .automations
                .get(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the automation",
                })?;
        Self::same_team(team, *owner)?;
        let mut subject = subject.clone();
        // Overwritten from the workspace set, not the seed, as `PgStore::load` reads `workspaces` beside
        // the automation.
        subject.workspace_archived = state
            .archived_workspaces
            .contains(&subject.workspace_id.as_uuid());
        Ok(subject)
    }

    async fn set_status(
        &self,
        team: TeamId,
        id: AutomationId,
        from: AutomationStatus,
        to: AutomationStatus,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, subject) =
            state
                .automations
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the automation",
                })?;
        Self::same_team(team, *owner)?;
        if subject.status != from {
            return Err(WorkerError::skipped(format!(
                "the automation is `{}`, not `{}`",
                subject.status.as_str(),
                from.as_str()
            )));
        }
        subject.status = from.transition_to(to)?;
        Ok(())
    }

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<BrandContext> {
        let state = self.lock();
        let (owner, _, brand) =
            state
                .brands
                .get(&workspace.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the brand context",
                })?;
        Self::same_team(team, *owner)?;
        Ok(brand.clone())
    }

    async fn recent_angles(
        &self,
        _team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<UsedAngle>> {
        let state = self.lock();
        let mut angles: Vec<UsedAngle> = state
            .angles
            .get(&workspace.as_uuid())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|angle| angle.used_at >= since)
            .collect();
        angles.truncate(usize::try_from(limit.max(0)).unwrap_or(usize::MAX));
        Ok(angles)
    }

    async fn store_batch(
        &self,
        team: TeamId,
        _workspace: WorkspaceId,
        automation: AutomationId,
        batch: &[PlannedGeneration],
    ) -> WorkerResult<usize> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        for planned in batch {
            state.generations.push((team, automation, planned.clone()));
        }
        Ok(batch.len())
    }

    async fn set_scheduled_through(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        let (owner, subject) =
            state
                .automations
                .get_mut(&id.as_uuid())
                .ok_or(WorkerError::Missing {
                    subject: "the automation",
                })?;
        Self::same_team(team, *owner)?;
        // `EXTEND_THROUGH` is `greatest($2, coalesce(scheduled_through, $2))`: two racing extends must
        // not walk the horizon backwards.
        *subject = AutomationSubject {
            scheduled_through: Some(
                subject
                    .scheduled_through
                    .map_or(through, |held| held.max(through)),
            ),
            ..subject.clone()
        };
        Ok(())
    }

    async fn finished(
        &self,
        team: TeamId,
        today: NaiveDate,
        limit: i64,
    ) -> WorkerResult<Vec<FinishedAutomation>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        // `automations::SELECT_FINISHED`'s predicate, all three clauses of it, and its order.
        let mut due: Vec<FinishedAutomation> = state
            .automations
            .values()
            .filter(|(owner, _)| *owner == team)
            .filter(|(_, subject)| subject.status == AutomationStatus::Launched)
            .filter_map(|(_, subject)| {
                subject
                    .scheduled_through
                    .filter(|through| *through < today)
                    .map(|through| FinishedAutomation {
                        id: subject.id,
                        workspace_id: subject.workspace_id,
                        scheduled_through: through,
                    })
            })
            .collect();
        due.sort_by(|a, b| {
            a.scheduled_through
                .cmp(&b.scheduled_through)
                .then_with(|| a.id.as_uuid().cmp(&b.id.as_uuid()))
        });
        due.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(1));
        Ok(due)
    }

    async fn reviewed(
        &self,
        team: TeamId,
        id: AutomationId,
        limit: usize,
    ) -> WorkerResult<Vec<ReviewedSuggestion>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let Some((owner, rows)) = state.reviewed.get(&id.as_uuid()) else {
            return Ok(Vec::new());
        };
        Self::same_team(team, *owner)?;
        Ok(rows.iter().take(limit).cloned().collect())
    }

    async fn schedule_post(
        &self,
        team: TeamId,
        automation: AutomationId,
        workspace: WorkspaceId,
        plan: &PlannedPost,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let now = self.clock.now();
        let mut state = self.lock();

        let Some((owner, queue)) = state.reviewed.get_mut(&automation.as_uuid()) else {
            return Err(WorkerError::Missing {
                subject: "the automation's review queue",
            });
        };
        if *owner != team {
            return Err(WorkerError::Database(DbError::NotFound));
        }
        // The brand-safety gate. `looptake_db::generations::accept` refuses a withheld suggestion in
        // Postgres; this store runs no statement, so the check is explicit here.
        //
        // Refused *before* the retain below, so a withheld suggestion is not also silently dropped
        // out of the review queue.
        if let Some(rule) = queue
            .iter()
            .find(|row| row.id == plan.generation_id)
            .and_then(|row| row.withheld)
        {
            return Err(WorkerError::payload(format!(
                "brand-safety review withheld this suggestion: {rule}"
            )));
        }
        // Out of the review queue in the same critical section that writes the post. That is the
        // launcher's idempotency: a re-run cannot see a suggestion it has already scheduled.
        let before = queue.len();
        queue.retain(|row| row.id != plan.generation_id);
        if queue.len() == before {
            return Err(WorkerError::skipped(
                "that suggestion is already scheduled".to_owned(),
            ));
        }

        let targets: Vec<PostTarget> = plan
            .targets
            .iter()
            .map(|(id, account)| target_row(*id, plan.post_id, *account))
            .collect();

        // Read before the writes below take a mutable borrow, off the automation as
        // `PgStore::schedule_post` reads it.
        let declarations = state
            .automations
            .get(&automation.as_uuid())
            .map_or_default(|(_, subject)| subject.declarations);

        let content = Content {
            created_at: now,
            updated_at: now,
            ..content_row(
                plan.content_id,
                workspace,
                Format::Slideshow,
                Some(looptake_core::Deck::new(
                    looptake_core::Ratio::R9x16,
                    1_000,
                    looptake_core::MIN_FPS,
                )),
                0,
            )
        };
        state
            .content
            .insert(plan.content_id.as_uuid(), (team, content));
        for target in &targets {
            state.targets.insert(target.id, (team, target.clone()));
        }
        state.posts.insert(
            plan.post_id.as_uuid(),
            (
                team,
                PostSeed {
                    id: plan.post_id,
                    workspace_id: workspace,
                    status: PostStatus::Scheduled,
                    // The content row this launch just inserted, which is what `apps/api` writes
                    // onto the post for the same rows.
                    content_id: Some(plan.content_id),
                    render_status: RenderStatus::Pending,
                    scheduled_time: Some(plan.scheduled_time),
                    caption: plan.caption.clone(),
                    hashtags: plan.hashtags.clone(),
                    media_key: None,
                    duration_s: None,
                    ratio: None,
                    approval: plan.approval_status,
                    declarations,
                    // A launch's slots are live posts: `automation.launch` carries no sandbox decision, so
                    // this is the same `false` the API writes.
                    sandbox: false,
                    // The column `apps/api` writes for the same rows, and the one a hold is read
                    // through: without it every post this double schedules would look
                    // hand-scheduled to `due` and to `publish_plan`.
                    automation_id: Some(automation),
                },
                targets.iter().map(|target| target.id).collect(),
            ),
        );
        state
            .automation_posts
            .entry(automation.as_uuid())
            .or_default()
            .push(AutomationPost {
                id: plan.post_id,
                status: PostStatus::Scheduled,
                scheduled_time: Some(plan.scheduled_time),
                timezone: plan.timezone.clone(),
                generation_id: plan.generation_id,
                content_id: plan.content_id,
                targets,
            });
        Ok(())
    }
}

#[async_trait]
impl TrendStore for MemoryStore {
    async fn record(&self, observations: &[NewObservation]) -> WorkerResult<usize> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        for observation in observations {
            // The daily unique index: `(platform, kind, lower(title), observed_on)`. A second run
            // of the day's refresh updates the row rather than adding a fourth copy of one sound.
            let key = (
                observation.trend.platform,
                observation.trend.kind,
                observation.trend.title.to_lowercase(),
                observation.observed_on,
            );
            state.trends.insert(
                key,
                StoredTrend {
                    trend: observation.trend.clone(),
                    observed_on: observation.observed_on,
                },
            );
        }
        Ok(observations.len())
    }

    async fn recent(&self, platform: Option<Platform>, limit: i64) -> WorkerResult<Vec<Trend>> {
        let mut rows: Vec<Trend> = self
            .trend_rows()
            .into_iter()
            .filter(|trend| platform.is_none_or(|wanted| trend.platform == wanted))
            .collect();
        rows.truncate(usize::try_from(limit.max(0)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn prune(&self, keep_from: NaiveDate) -> WorkerResult<u64> {
        let mut state = self.lock();
        let before = state.trends.len();
        state
            .trends
            .retain(|_, stored| stored.observed_on >= keep_from);
        Ok((before - state.trends.len()) as u64)
    }
}

#[async_trait]
impl SessionStore for MemoryStore {
    /// The same rows `sessions::delete_expired`'s statement selects, in the same order, under the
    /// same clamp.
    ///
    /// `revoked_at` has its own comparison (a revoked session is dead before it expires), the order is
    /// `expires_at, id` (`expires_at` is not unique), and `limit.clamp(1, 10_000)` means zero still
    /// deletes one row.
    async fn delete_expired_sessions(
        &self,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<u64> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let mut state = self.lock();
        let mut doomed: Vec<(DateTime<Utc>, Uuid)> = state
            .sessions
            .iter()
            .filter(|(_, row)| {
                row.expires_at < before || row.revoked_at.is_some_and(|at| at < before)
            })
            .map(|(id, row)| (row.expires_at, *id))
            .collect();
        doomed.sort_unstable();
        doomed.truncate(usize::try_from(limit.clamp(1, 10_000)).unwrap_or(usize::MAX));
        for (_, id) in &doomed {
            state.sessions.remove(id);
        }
        Ok(doomed.len() as u64)
    }
}

#[async_trait]
impl WebhookStore for MemoryStore {
    async fn subscribers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        event: &str,
    ) -> WorkerResult<Vec<WebhookEndpoint>> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        // `wants` and `covers` are `looptake_db::webhooks`' own methods, the same two the dispatch
        // query spells in SQL.
        let mut rows: Vec<(DateTime<Utc>, WebhookEndpoint)> = self
            .lock()
            .webhooks
            .values()
            .filter(|stored| stored.team == team)
            .filter(|stored| stored.row.wants(event) && stored.row.covers(workspace))
            .map(|stored| {
                (
                    stored.row.created_at,
                    WebhookEndpoint {
                        id: stored.row.id,
                        url: stored.row.url.clone(),
                    },
                )
            })
            .collect();
        // Oldest first, matching `order by created_at`: a fan-out whose order differs between the
        // two implementations is a test that asserts on the first delivery and passes by accident.
        rows.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.id.cmp(&right.1.id)));
        Ok(rows.into_iter().map(|(_, endpoint)| endpoint).collect())
    }

    async fn queue_delivery(
        &self,
        team: TeamId,
        id: Uuid,
        webhook: Uuid,
        event: &str,
        payload: &serde_json::Value,
    ) -> WorkerResult<()> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let now = self.clock.now();
        let mut state = self.lock();
        // The subscription has to exist and be this team's, or the delivery row would outlive
        // the endpoint it belongs to and `GET /webhooks` would never show it to anybody.
        if state
            .webhooks
            .get(&webhook)
            .is_none_or(|stored| stored.team != team)
        {
            return Err(WorkerError::Database(DbError::NotFound));
        }
        state.deliveries.insert(
            id,
            (
                team,
                looptake_db::webhooks::Delivery {
                    id,
                    webhook_id: webhook,
                    event: event.to_owned(),
                    payload: payload.clone(),
                    status: DeliveryStatus::Pending,
                    attempts: 0,
                    response_status: None,
                    response_body: None,
                    last_error: None,
                    attempt_log: Vec::new(),
                    next_attempt_at: None,
                    delivered_at: None,
                    created_at: now,
                },
            ),
        );
        Ok(())
    }

    async fn delivery(&self, team: TeamId, id: Uuid) -> WorkerResult<PendingDelivery> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let state = self.lock();
        let (owner, row) = state
            .deliveries
            .get(&id)
            .filter(|(owner, _)| *owner == team)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        let url = state
            .webhooks
            .get(&row.webhook_id)
            .filter(|stored| stored.team == *owner)
            .map(|stored| stored.row.url.clone())
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        Ok(PendingDelivery {
            id: row.id,
            webhook_id: row.webhook_id,
            url,
            event: row.event.clone(),
            payload: row.payload.clone(),
            attempts: row.attempts,
            status: row.status,
        })
    }

    async fn signing_secret(&self, team: TeamId, webhook: Uuid) -> WorkerResult<ApiKey> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let secret = self
            .lock()
            .webhooks
            .get(&webhook)
            .filter(|stored| stored.team == team)
            .map(|stored| stored.secret.clone())
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        Ok(ApiKey::new(secret)?)
    }

    async fn record_attempt(
        &self,
        team: TeamId,
        delivery: Uuid,
        webhook: Uuid,
        outcome: &AttemptOutcome,
    ) -> WorkerResult<DeliveryProgress> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        let now = self.clock.now();
        let mut state = self.lock();

        let (_, row) = state
            .deliveries
            .get_mut(&delivery)
            .filter(|(owner, _)| *owner == team)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        if row.status != DeliveryStatus::Pending {
            // The `and status = 'pending'` guard both statements carry. Two workers racing on one
            // delivery produce one write and one no-op, rather than a delivered row that also
            // records a failure.
            return Ok(DeliveryProgress {
                status: row.status,
                attempts: row.attempts,
                endpoint_disabled: false,
            });
        }

        row.attempts += 1;
        row.response_status = outcome.attempt.status;
        row.response_body.clone_from(&outcome.response_body);
        row.attempt_log.push(outcome.attempt.clone());
        if row.attempt_log.len() > looptake_db::webhooks::ATTEMPT_LOG_LIMIT {
            row.attempt_log.remove(0);
        }

        let settled = match &outcome.verdict {
            AttemptVerdict::Accepted => {
                row.status = DeliveryStatus::Delivered;
                row.delivered_at = Some(outcome.attempt.at);
                row.next_attempt_at = None;
                row.last_error = None;
                true
            }
            AttemptVerdict::Retry {
                next_attempt_at,
                max_attempts,
            } => {
                row.last_error.clone_from(&outcome.attempt.error);
                if row.attempts >= *max_attempts {
                    row.status = DeliveryStatus::Failed;
                    row.next_attempt_at = None;
                    true
                } else {
                    row.next_attempt_at = Some(*next_attempt_at);
                    false
                }
            }
            AttemptVerdict::Refused { reason } => {
                row.status = DeliveryStatus::Failed;
                row.last_error = Some(reason.clone());
                row.next_attempt_at = None;
                true
            }
        };
        let status = row.status;
        let attempts = row.attempts;

        // The endpoint's streak moves with the delivery's status, in the same critical section.
        let mut endpoint_disabled = false;
        if settled && let Some(stored) = state.webhooks.get_mut(&webhook) {
            stored.row.last_delivery_at = Some(now);
            if status == DeliveryStatus::Delivered {
                stored.row.failure_count = 0;
                stored.row.disabled_at = None;
                stored.row.disabled_reason = None;
            } else {
                stored.row.failure_count += 1;
                if stored.row.failure_count >= looptake_db::webhooks::FAILURE_LIMIT
                    && stored.row.disabled_at.is_none()
                {
                    stored.row.disabled_at = Some(now);
                    stored.row.disabled_reason = Some(crate::jobs::webhook::disabled_reason(
                        stored.row.failure_count,
                    ));
                    endpoint_disabled = true;
                }
            }
        }

        Ok(DeliveryProgress {
            status,
            attempts,
            endpoint_disabled,
        })
    }
}

/// A subscription and its plaintext secret.
///
/// In the clear here and sealed in Postgres; this checks the port's secret keys the signature.
#[derive(Debug, Clone)]
struct StoredWebhook {
    team: TeamId,
    row: looptake_db::webhooks::Webhook,
    secret: String,
}

/// A subscription to seed.
#[derive(Debug, Clone)]
pub struct WebhookSeed {
    team: TeamId,
    url: String,
    events: Vec<String>,
    workspace: Option<WorkspaceId>,
    secret: String,
    failures: i32,
    active: bool,
}

impl WebhookSeed {
    /// A team-wide endpoint subscribed to every event, with no failures behind it.
    #[must_use]
    pub fn new(team: TeamId, url: impl Into<String>) -> Self {
        Self {
            team,
            url: url.into(),
            events: Vec::new(),
            workspace: None,
            secret: "whsec_seeded".to_owned(),
            failures: 0,
            active: true,
        }
    }

    /// Narrow it to some events. Empty means all, exactly as the column does.
    #[must_use]
    pub fn with_events<I: IntoIterator<Item = S>, S: Into<String>>(mut self, events: I) -> Self {
        self.events = events.into_iter().map(Into::into).collect();
        self
    }

    /// Narrow it to one workspace.
    #[must_use]
    pub const fn with_workspace(mut self, workspace: WorkspaceId) -> Self {
        self.workspace = Some(workspace);
        self
    }

    /// Set the signing secret, so a test can verify a signature it computed itself.
    #[must_use]
    pub fn with_secret(mut self, secret: impl Into<String>) -> Self {
        self.secret = secret.into();
        self
    }

    /// Start it with a failure streak already behind it, for the disablement tests.
    #[must_use]
    pub const fn with_failures(mut self, failures: i32) -> Self {
        self.failures = failures;
        self
    }

    /// Switch it off, as a customer would.
    #[must_use]
    pub const fn switched_off(mut self) -> Self {
        self.active = false;
        self
    }
}

/// A trend feed that answers from a fixed script, for tests and for a deployment that pushes its
/// own readings.
#[derive(Debug, Default)]
pub struct FakeTrendFeed {
    readings: Mutex<BTreeMap<Platform, Vec<crate::ports::TrendObservation>>>,
    errors: Mutex<VecDeque<ProviderError>>,
}

impl FakeTrendFeed {
    /// A feed with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer `readings` for `platform`.
    #[must_use]
    pub fn with(self, platform: Platform, readings: Vec<crate::ports::TrendObservation>) -> Self {
        self.set(platform, readings);
        self
    }

    /// Replace one platform's readings.
    pub fn set(&self, platform: Platform, readings: Vec<crate::ports::TrendObservation>) {
        self.readings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(platform, readings);
    }

    /// Fail the next call.
    pub fn push_error(&self, error: ProviderError) {
        self.errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(error);
    }
}

#[async_trait]
impl crate::ports::TrendFeed for FakeTrendFeed {
    fn name(&self) -> &'static str {
        "fake-trends"
    }

    async fn observe(
        &self,
        platform: Platform,
    ) -> looptake_providers::ProviderResult<Vec<crate::ports::TrendObservation>> {
        if let Some(error) = self
            .errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
        {
            return Err(error);
        }
        Ok(self
            .readings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&platform)
            .cloned()
            .unwrap_or_default())
    }
}

/// Build a content row with the fields a render job reads and defaults elsewhere.
///
/// A free function rather than a `Default` impl on `looptake_db::content::Content`: that struct is
/// the shape of a table, and a default for it would be a row that never existed.
#[must_use]
pub fn content_row(
    id: ContentId,
    workspace_id: WorkspaceId,
    format: Format,
    deck: Option<looptake_core::Deck>,
    usage_micros: i64,
) -> Content {
    Content {
        id,
        workspace_id,
        generation_id: None,
        format,
        deck,
        render_status: RenderStatus::Pending,
        media: Vec::<MediaAsset>::new(),
        output_url: None,
        thumbnail_url: None,
        storage_key: None,
        duration_ms: None,
        content_hash: None,
        usage_micros,
        refunded_at: None,
        rendered_at: None,
        last_error: None,
        created_at: DateTime::UNIX_EPOCH,
        updated_at: DateTime::UNIX_EPOCH,
    }
}

/// Build a post target in the state a scheduled post starts in.
#[must_use]
pub fn target_row(id: Uuid, post_id: PostId, account_id: AccountId) -> PostTarget {
    PostTarget {
        id,
        post_id,
        account_id,
        status: PostStatus::Scheduled,
        platform_post_id: None,
        post_url: None,
        last_error: None,
        copy: looptake_core::CopyOverride::default(),
        views: 0,
        likes: 0,
        comments: 0,
        shares: 0,
        saves: 0,
        analytics_fetched_at: None,
        published_at: None,
    }
}

/// Build a trend row from a reading, minting the id from injected entropy.
#[must_use]
pub fn trend_from(
    observation: &crate::ports::TrendObservation,
    platform: Platform,
    id: TrendId,
    observed_at: DateTime<Utc>,
) -> Trend {
    let _ = fold_title(&observation.title);
    Trend {
        id,
        platform,
        kind: observation.kind,
        title: observation.title.clone(),
        metric: observation.metric,
        observed_at,
    }
}

#[async_trait]
impl crate::ports::NotifyStore for MemoryStore {
    async fn audience(&self, team: TeamId) -> WorkerResult<crate::ports::Audience> {
        Ok(self
            .lock()
            .audiences
            .get(&team)
            .cloned()
            .unwrap_or_default())
    }

    async fn nudge(
        &self,
        team: TeamId,
        user: looptake_core::UserId,
        event: looptake_db::notifications::Event,
        at: DateTime<Utc>,
        _entropy: &dyn looptake_core::Entropy,
    ) -> WorkerResult<Option<String>> {
        let mut state = self.lock();
        let least = chrono::TimeDelta::days(looptake_db::notifications::NUDGE_DAYS);
        if state
            .nudged
            .get(&(team, user))
            .is_some_and(|last| *last > at - least)
        {
            return Ok(None);
        }
        state.nudged.insert((team, user), at);
        Ok(Some(format!("token-{}", event.as_str())))
    }
}

#[async_trait]
impl crate::ports::BrandKitStore for MemoryStore {
    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<Option<looptake_core::BrandKit>> {
        Ok(self.lock().brand_kits.get(&(team, workspace)).cloned())
    }
}

#[async_trait]
impl crate::ports::ElementWriter for MemoryStore {
    async fn revise_element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        body: &looptake_core::ElementBody,
        note: &str,
    ) -> WorkerResult<()> {
        self.lock()
            .element_versions
            .push((team, id, body.clone(), note.to_owned()));
        Ok(())
    }
}

#[async_trait]
impl crate::ports::ProductionStore for MemoryStore {
    async fn production(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_core::production::Production> {
        if let Some(error) = self.scripted() {
            return Err(error);
        }
        self.lock()
            .productions
            .get(&id)
            .filter(|(owner, _)| *owner == team)
            .map(|(_, production)| production.clone())
            .ok_or(WorkerError::Missing {
                subject: "the production",
            })
    }

    async fn save_production(
        &self,
        team: TeamId,
        production: &looptake_core::production::Production,
    ) -> WorkerResult<Option<looptake_core::production::Production>> {
        let now = self.clock.now();
        let mut state = self.lock();
        let Some((owner, stored)) = state.productions.get_mut(&production.id) else {
            return Err(WorkerError::Missing {
                subject: "the production",
            });
        };
        if *owner != team {
            return Err(WorkerError::Missing {
                subject: "the production",
            });
        }
        if stored.revision != production.revision {
            return Ok(None);
        }
        let mut saved = production.clone();
        saved.revision += 1;
        saved.updated_at = now;
        *stored = saved.clone();
        Ok(Some(saved))
    }

    async fn advance_takes(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_core::production::Production> {
        let mut production = crate::ports::ProductionStore::production(self, team, id).await?;
        let items: Vec<looptake_db::lab::LabItem> = {
            let state = self.lock();
            crate::production::running_items(&production)
                .into_iter()
                .filter_map(|item| state.lab.get(&item).map(|(_, job)| job.item.clone()))
                .collect()
        };
        let before = production.clone();
        crate::production::move_takes(
            &mut production,
            &items,
            mint,
            &mut MemoryRunWrites {
                store: self,
                team,
                at,
            },
        )
        .await?;
        if production == before {
            return Ok(production);
        }
        let saved = crate::ports::ProductionStore::save_production(self, team, &production).await?;
        saved.ok_or_else(|| {
            WorkerError::deferred("the production changed", std::time::Duration::from_secs(1))
        })
    }

    async fn bible(
        &self,
        team: TeamId,
        series: Uuid,
    ) -> WorkerResult<Option<looptake_core::production::series::Bible>> {
        Ok(self
            .lock()
            .bibles
            .get(&series)
            .filter(|(owner, _)| *owner == team)
            .map(|(_, bible)| bible.clone()))
    }

    async fn remember_episode(
        &self,
        team: TeamId,
        series: Uuid,
        note: looptake_core::production::series::EpisodeNote,
    ) -> WorkerResult<()> {
        if let Some((owner, bible)) = self.lock().bibles.get_mut(&series)
            && *owner == team
        {
            bible.remember(note);
        }
        Ok(())
    }

    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> WorkerResult<Vec<looptake_core::production::cast::CastMember>> {
        let state = self.lock();
        Ok(ids
            .iter()
            .filter_map(|id| state.elements.get(id))
            .filter(|(owner, space, _)| *owner == team && *space == workspace)
            .map(|(_, _, member)| member.clone())
            .collect())
    }

    async fn add_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        members: &[looptake_core::production::cast::CastMember],
    ) -> WorkerResult<()> {
        let mut state = self.lock();
        for member in members {
            state
                .elements
                .entry(member.element)
                .or_insert_with(|| (team, workspace, member.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::FixedClock;

    use super::*;
    use crate::ports::UsageSubject;

    fn store() -> (Arc<MemoryStore>, Arc<FixedClock>) {
        let clock = Arc::new(FixedClock::new(DateTime::UNIX_EPOCH));
        let store = Arc::new(MemoryStore::new(clock.clone()));
        (store, clock)
    }

    fn team() -> TeamId {
        TeamId::from_uuid(Uuid::from_u128(1))
    }

    /// The words `PostSeed::ready` seeds, which is what a claim in these tests is about to send.
    ///
    /// Passing these claims; passing anything else is `Stale`.
    fn seeded_words() -> SendingText<'static> {
        SendingText {
            caption: "A caption",
            hashtags: &[],
            over: &SILENT,
        }
    }

    /// A target that publishes the post's own words, which is what `target_row` seeds.
    static SILENT: looptake_core::CopyOverride = looptake_core::CopyOverride {
        caption: None,
        hashtags: None,
        title: None,
        visibility: None,
        destination: None,
    };

    #[tokio::test]
    async fn a_claim_leases_one_job_and_counts_the_attempt() {
        // Counting on the claim, not on the failure, is what stops a job that hard-crashes its
        // worker retrying forever.
        let (store, _clock) = store();
        let id = store.seed_pending(Some(team()), "render", serde_json::json!({}));

        let claimed = store
            .claim("worker-1", Duration::from_mins(1), None)
            .await
            .expect("claim")
            .expect("a job");
        assert_eq!(claimed.id, id);
        assert_eq!(claimed.attempts, 1);
        assert_eq!(claimed.locked_by.as_deref(), Some("worker-1"));

        let second = store
            .claim("worker-2", Duration::from_mins(1), None)
            .await
            .expect("claim");
        assert!(second.is_none(), "a leased job must not be claimed twice");
    }

    #[tokio::test]
    async fn a_heartbeat_from_the_wrong_worker_is_refused() {
        // `false` is the instruction that stops a worker writing a result for a job it lost.
        let (store, _clock) = store();
        let id = store.seed_pending(Some(team()), "render", serde_json::json!({}));
        store
            .claim("worker-1", Duration::from_mins(1), None)
            .await
            .expect("claim");

        assert!(
            store
                .heartbeat(id, "worker-1", Duration::from_mins(1))
                .await
                .expect("heartbeat")
        );
        store.steal_lease(id, "worker-2");
        assert!(
            !store
                .heartbeat(id, "worker-1", Duration::from_mins(1))
                .await
                .expect("heartbeat")
        );
        assert!(
            !store
                .complete(id, "worker-1", None)
                .await
                .expect("complete"),
            "a worker that lost its lease must not be able to complete the job"
        );
    }

    #[tokio::test]
    async fn the_last_attempt_is_buried_rather_than_re_queued() {
        // A job re-queued on its last attempt fails again immediately and never reaches anybody's
        // dead-letter view.
        let (store, _clock) = store();
        let id = store.seed_pending(Some(team()), "render", serde_json::json!({}));
        {
            let mut state = store.lock();
            if let Some(job) = state.jobs.get_mut(&id.as_uuid()) {
                job.max_attempts = 1;
            }
        }
        store
            .claim("worker-1", Duration::from_mins(1), None)
            .await
            .expect("claim");

        let status = store
            .fail(id, "worker-1", "no", Some(Duration::from_secs(10)))
            .await
            .expect("fail");
        assert_eq!(status, Some(JobStatus::Dead));
        let job = store.job(id).expect("the job");
        assert_eq!(job.last_error.as_deref(), Some("no"));
        assert!(
            job.finished_at.is_some(),
            "a buried job is finished, and the error is preserved for the API to show"
        );
    }

    #[tokio::test]
    async fn an_expired_lease_comes_back_to_the_queue() {
        let (store, clock) = store();
        let id = store.seed_pending(Some(team()), "render", serde_json::json!({}));
        store
            .claim("worker-1", Duration::from_mins(1), None)
            .await
            .expect("claim");

        assert_eq!(store.reclaim_expired(10).await.expect("reclaim"), 0);
        clock.advance(chrono::TimeDelta::seconds(61));
        assert_eq!(store.reclaim_expired(10).await.expect("reclaim"), 1);

        let job = store.job(id).expect("the job");
        assert_eq!(job.status, JobStatus::Pending);
        assert_eq!(
            job.last_error.as_deref(),
            Some("lease expired; worker presumed dead")
        );
    }

    #[tokio::test]
    async fn a_dedupe_key_collapses_two_enqueues_into_one_job() {
        let (store, _clock) = store();
        let first = JobId::from_uuid(Uuid::from_u128(11));
        let second = JobId::from_uuid(Uuid::from_u128(12));
        let new = |id| NewJob {
            id,
            workspace_id: None,
            kind: "usage.release".to_owned(),
            payload: serde_json::json!({}),
            run_at: None,
            priority: None,
            max_attempts: None,
            dedupe_key: Some("refund:content:1".to_owned()),
        };

        assert_eq!(
            store.enqueue(Some(team()), &new(first)).await.expect("one"),
            first
        );
        assert_eq!(
            store
                .enqueue(Some(team()), &new(second))
                .await
                .expect("two"),
            first,
            "the caller gets the live job's id, not a second job"
        );
    }

    #[tokio::test]
    async fn a_read_scoped_to_the_wrong_team_answers_not_found() {
        // The same answer row-level security gives, and for the same reason: "that belongs to
        // another team" confirms the id is real.
        let (store, _clock) = store();
        let content = ContentId::from_uuid(Uuid::from_u128(5));
        store.seed_content(
            team(),
            content_row(
                content,
                WorkspaceId::from_uuid(Uuid::from_u128(6)),
                Format::Slideshow,
                None,
                0,
            ),
        );

        let stranger = TeamId::from_uuid(Uuid::from_u128(999));
        let error = ContentStore::load(store.as_ref(), stranger, content)
            .await
            .expect_err("cross-tenant read");
        assert!(matches!(error, WorkerError::Database(DbError::NotFound)));
    }

    #[tokio::test]
    async fn only_one_of_two_workers_can_claim_a_publish_target() {
        // The property the whole publish design rests on.
        let (store, _clock) = store();
        let post = PostId::from_uuid(Uuid::from_u128(20));
        let target = Uuid::from_u128(21);
        store.seed_post(
            team(),
            PostSeed::ready(post, WorkspaceId::from_uuid(Uuid::from_u128(6))),
            vec![target_row(
                target,
                post,
                AccountId::from_uuid(Uuid::from_u128(22)),
            )],
        );

        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("first"),
            TargetClaim::Claimed
        );
        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("second"),
            TargetClaim::Unresolved,
            "the second worker must not be told it may publish"
        );

        store
            .record_handle(team(), post, target, &PublishHandle::new("tt_1"))
            .await
            .expect("handle");
        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("third"),
            TargetClaim::Resume {
                handle: PublishHandle::new("tt_1")
            },
            "once the handle is on the row a reclaim polls rather than publishes"
        );
    }

    #[tokio::test]
    async fn a_claim_is_refused_when_the_post_no_longer_says_what_the_claimer_will_send() {
        // `CLAIM_TARGET`'s third clause: the post is not cancelled or moved, but the words this caller
        // would publish are not the words in the row.
        let (store, _clock) = store();
        let post = PostId::from_uuid(Uuid::from_u128(40));
        let target = Uuid::from_u128(41);
        store.seed_post(
            team(),
            PostSeed::ready(post, WorkspaceId::from_uuid(Uuid::from_u128(6))),
            vec![target_row(
                target,
                post,
                AccountId::from_uuid(Uuid::from_u128(42)),
            )],
        );

        assert_eq!(
            store
                .claim_target(
                    team(),
                    post,
                    target,
                    SendingText {
                        caption: "the caption this attempt read before the customer fixed it",
                        hashtags: &[],
                        over: &SILENT,
                    },
                )
                .await
                .expect("the claim"),
            TargetClaim::Stale,
            "an attempt holding replaced words was allowed to publish them"
        );
        // Untouched, which is the difference between deferring and quarantining: nothing was
        // consumed, so the next attempt claims this row normally.
        assert_eq!(
            store.target(target).expect("the target").status,
            PostStatus::Scheduled
        );

        // The hashtags are half the string the platform receives, and a guard that compared only
        // the caption would let a corrected tag list be published as the old one.
        assert_eq!(
            store
                .claim_target(
                    team(),
                    post,
                    target,
                    SendingText {
                        caption: "A caption",
                        hashtags: &["#stale".to_owned()],
                        over: &SILENT,
                    },
                )
                .await
                .expect("the claim"),
            TargetClaim::Stale
        );

        // And the words that are stored still claim, or this guard would refuse every publish in
        // the product rather than the one it exists for.
        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("the claim"),
            TargetClaim::Claimed
        );
    }

    #[tokio::test]
    async fn a_claim_is_refused_when_this_platforms_own_words_have_changed_under_it() {
        // `CLAIM_TARGET`'s fourth, fifth and sixth clauses (`0045`). `perPlatform` writes
        // `post_targets`, so the post's own caption and hashtags are unchanged by the edit and only the
        // override comparison can refuse.
        let (store, _clock) = store();
        let post = PostId::from_uuid(Uuid::from_u128(140));
        let target = Uuid::from_u128(141);
        let mut row = target_row(target, post, AccountId::from_uuid(Uuid::from_u128(142)));
        row.copy = looptake_core::CopyOverride {
            caption: Some("what TikTok says now".to_owned()),
            ..looptake_core::CopyOverride::default()
        };
        store.seed_post(
            team(),
            PostSeed::ready(post, WorkspaceId::from_uuid(Uuid::from_u128(6))),
            vec![row],
        );

        // An attempt holding the words this platform had before the edit. The post's own caption is
        // exactly what is stored, which is the whole point: nothing the post-level clauses compare
        // has moved.
        let before = looptake_core::CopyOverride {
            caption: Some("what TikTok said when this job read its plan".to_owned()),
            ..looptake_core::CopyOverride::default()
        };
        assert_eq!(
            store
                .claim_target(
                    team(),
                    post,
                    target,
                    SendingText {
                        caption: "A caption",
                        hashtags: &[],
                        over: &before,
                    },
                )
                .await
                .expect("the claim"),
            TargetClaim::Stale,
            "an attempt holding this platform's replaced words was allowed to publish them"
        );

        // And the inputs rather than the string they compose to, which is what `CLAIM_TARGET`
        // compares and therefore what this has to compare. An override that says the same words the
        // post already says composes identically and is still a write this attempt did not see.
        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("the claim"),
            TargetClaim::Stale,
            "a silent override was accepted against a row that carries one"
        );

        // The stored triple still claims, or this guard refuses every post that has per-platform
        // words rather than the one attempt it exists for.
        let stored = looptake_core::CopyOverride {
            caption: Some("what TikTok says now".to_owned()),
            ..looptake_core::CopyOverride::default()
        };
        assert_eq!(
            store
                .claim_target(
                    team(),
                    post,
                    target,
                    SendingText {
                        caption: "A caption",
                        hashtags: &[],
                        over: &stored,
                    },
                )
                .await
                .expect("the claim"),
            TargetClaim::Claimed
        );
    }

    #[tokio::test]
    async fn a_handle_is_refused_for_a_target_that_is_not_publishing() {
        // `looptake_db::posts::RECORD_TARGET_HANDLE`'s `where id = $1 and status = 'publishing'`.
        let (store, _clock) = store();
        let post = PostId::from_uuid(Uuid::from_u128(92));
        let target = Uuid::from_u128(93);
        store.seed_post(
            team(),
            PostSeed::ready(post, WorkspaceId::from_uuid(Uuid::from_u128(1))),
            vec![target_row(
                target,
                post,
                AccountId::from_uuid(Uuid::from_u128(94)),
            )],
        );

        // `scheduled` is not `publishing`, so nothing may be written.
        store
            .record_handle(team(), post, target, &PublishHandle::new("tt_early"))
            .await
            .expect_err("a target nobody claimed must not acquire a handle");
        assert_eq!(
            store.target(target).expect("the target").platform_post_id,
            None
        );

        // Claimed, and now it may.
        assert_eq!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("claim"),
            TargetClaim::Claimed
        );
        store
            .record_handle(team(), post, target, &PublishHandle::new("tt_1"))
            .await
            .expect("a claimed target takes its handle");

        // Settled, and it may not again: a handle written onto a finished row is how a settled
        // target starts answering `Resume` and gets polled for a publish that already ended.
        store
            .settle_target(
                team(),
                post,
                target,
                &PublishOutcome::failed("the platform said no".to_owned()),
            )
            .await
            .expect("settle");
        store
            .record_handle(team(), post, target, &PublishHandle::new("tt_2"))
            .await
            .expect_err("a settled target must not acquire a handle");
        assert_eq!(
            store
                .target(target)
                .expect("the target")
                .platform_post_id
                .as_deref(),
            Some("tt_1")
        );
    }

    #[tokio::test]
    async fn a_refused_token_marks_the_teams_connection_once() {
        // `vicevox_connections` moves to `needs_reconnect` once; a second refusal changes nothing,
        // and no account of the team opens until the team connects again.
        let (store, _clock) = store();
        let account = AccountId::from_uuid(Uuid::from_u128(89));
        store.seed_account(team(), account, "vicevox-key");
        let used = ApiKey::new("vicevox-key").expect("key");

        assert!(store.refused(team(), &used).await.expect("marked"));
        assert!(!store.refused(team(), &used).await.expect("already marked"));
        assert_eq!(
            store.reconnect_reason(team()).as_deref(),
            Some(looptake_providers::REFUSED)
        );
        assert_eq!(
            store.account_state(account),
            Some((looptake_core::AccountStatus::Connected, None)),
            "the account itself is fine"
        );
        let error = store
            .credentials(team(), account)
            .await
            .expect_err("the connection needs a reconnect");
        assert!(
            error.to_string().contains(looptake_providers::RECONNECT),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_refusal_of_a_replaced_token_changes_nothing() {
        // A refresh stops the old access token at once, so a call that was on the way meets a
        // `401` that says nothing about the grant.
        let (store, _clock) = store();
        let account = AccountId::from_uuid(Uuid::from_u128(90));
        store.seed_account(team(), account, "the-current-key");

        assert!(
            !store
                .refused(team(), &ApiKey::new("an-older-key").expect("key"))
                .await
                .expect("a stale token is not a failure")
        );
        assert_eq!(store.reconnect_reason(team()), None);
    }

    #[tokio::test]
    async fn a_disconnected_account_opens_no_credentials_and_says_so_in_the_shared_words() {
        // `PgStore::credentials` refuses a null token; this double must refuse it the same way, or
        // `crate::jobs::publish`'s disconnected branch is untested.
        let (store, _clock) = store();
        let account = AccountId::from_uuid(Uuid::from_u128(91));
        store.seed_account(team(), account, "vicevox-key");
        store
            .credentials(team(), account)
            .await
            .expect("a connected account opens");

        store.disconnect_account(account);
        let error = store
            .credentials(team(), account)
            .await
            .expect_err("a disconnected account has nothing to open");

        assert!(
            error.to_string().contains(crate::ports::NO_ACCESS_TOKEN),
            "the message `jobs::publish` matches on: {error}"
        );
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_settlement_is_written_once_per_reference() {
        let (store, _clock) = store();
        let ref_id = Uuid::from_u128(30);
        let usage = looptake_db::usage::NewUsage::new(
            Uuid::from_u128(29),
            looptake_core::UsageKind::StudioRender,
            looptake_core::Lane::Metered,
            10,
            Some(ref_id),
            UsageSubject::Content.as_str(),
        );
        UsageStore::record(store.as_ref(), team(), &usage)
            .await
            .expect("a reservation");
        let request = Settlement {
            entry_id: Uuid::from_u128(31),
            total: 0,
            subject: UsageSubject::Content,
            ref_id,
            note: None,
        };
        assert_eq!(
            UsageStore::settle(store.as_ref(), team(), &request)
                .await
                .expect("first")
                .released(),
            10
        );
        assert!(
            matches!(
                UsageStore::settle(store.as_ref(), team(), &request)
                    .await
                    .expect("second"),
                looptake_db::usage::Settled::AlreadySettled(_)
            ),
            "a retried settlement must be a no-op"
        );
        assert_eq!(store.settlements().len(), 1);
    }

    #[tokio::test]
    async fn a_target_whose_post_is_gone_is_not_claimable() {
        // `CLAIM_TARGET` asks `exists (select 1 from posts p where p.id = post_targets.post_id
        // ...)`, so a target with no post is refused. Unreachable in production (`0014` cascades), but a
        // fail-open double would hide refusals in every other claim test.
        let (store, _clock) = store();
        let post = PostId::from_uuid(Uuid::from_u128(90));
        let target = Uuid::from_u128(91);
        store.seed_post(
            team(),
            PostSeed::ready(post, WorkspaceId::from_uuid(Uuid::from_u128(92))),
            vec![target_row(
                target,
                post,
                AccountId::from_uuid(Uuid::from_u128(93)),
            )],
        );
        store.orphan_the_targets_of(post);

        assert_ne!(
            store
                .claim_target(team(), post, target, seeded_words())
                .await
                .expect("the claim"),
            TargetClaim::Claimed,
            "the double claims a target whose post is gone, where the statement refuses it"
        );
    }
}
