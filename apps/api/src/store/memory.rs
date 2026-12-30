//! The in-memory [`Store`](super::Store): the whole API, testable with no Postgres.
//!
//! Not a Postgres emulator: no foreign keys, no row-level security, and a "transaction" is one lock
//! held for one method. It reproduces what a handler can observe: tenancy (another team's row is
//! [`DbError::NotFound`]), atomic reservations (a 402 leaves nothing behind) and newest-first
//! order. Where it cannot reproduce something it fails loudly.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use looptake_core::{
    AccountId, AccountStatus, ApiKeyId, AutomationId, AutomationStatus, Clock, ContentId,
    GenerationId, GenerationStatus, InfluencerId, JobId, Platform, PostId, PostStatus, Quota,
    RenderStatus, TeamId, TrendKind, UserId, VideoId, VideoStatus, WorkspaceId,
};
use looptake_db::influencers::consent::ConsentTarget;
use looptake_db::{DbError, Page, Paginated};
use parking_lot::Mutex;
use uuid::Uuid;

mod billing;
mod collab;
mod elements;
mod lab;
mod oauth;
mod productions;
mod providers;
mod share;
mod vicevox;

use super::{
    AssetFilter, CancelOutcome, InfluencerReservation, KeyState, MAX_AUTOMATION_SCAN, NewTenant,
    PerformanceQuery, PostFilter, Reservation, Result, StudioReservation, Tenant, VideoReservation,
    WebhookEdit, missing, page_of,
};

/// A claimed idempotency key and, once the request answers, the response it produced.
#[derive(Debug, Clone)]
struct KeyRow {
    fingerprint: String,
    status_code: Option<i32>,
    body: Option<serde_json::Value>,
    expires_at: DateTime<Utc>,
}

/// `looptake_db::idempotency::delete_expired` over the map, on the same trigger.
///
/// Same predicate (`expires_at < now`, strict), same batch bound, oldest first. `for update skip
/// locked` is not reproduced: this store has one lock, so there is no second writer.
fn sweep_expired_keys(inner: &mut Inner, team: TeamId, now: DateTime<Utc>) -> usize {
    let mut expired: Vec<((TeamId, String), DateTime<Utc>)> = inner
        .keys
        .iter()
        .filter(|((row_team, _), row)| *row_team == team && row.expires_at < now)
        .map(|(map_key, row)| (map_key.clone(), row.expires_at))
        .collect();
    // `order by expires_at, id`, with the client's key standing in for the id the fake has no
    // column for. Both are unique within a team, which is the property the tiebreak is for.
    expired.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.1.cmp(&b.0.1)));
    expired
        .truncate(usize::try_from(looptake_db::idempotency::MAX_SWEEP_BATCH).unwrap_or(usize::MAX));
    for (map_key, _) in &expired {
        inner.keys.remove(map_key);
    }
    expired.len()
}

/// Everything the fake holds. One struct behind one lock: the alternative is a lock per table and
/// a deadlock the first time a method touches two of them, which is every method that reserves.
#[derive(Debug, Default)]
struct Inner {
    users: Vec<looptake_db::users::User>,
    /// The session and the SHA-256 of its token. Stored beside rather than inside, because the
    /// row the database returns deliberately does not carry the digest.
    sessions: Vec<(looptake_db::sessions::Session, Vec<u8>)>,
    api_keys: Vec<(looptake_db::api_keys::ApiKeyRecord, Vec<u8>)>,
    /// Recovery codes: the user, the SHA-256 of the code, and when it was spent.
    ///
    /// Rows rather than a count, so a test can check that a code actually redeems.
    recovery_codes: Vec<(UserId, String, Option<DateTime<Utc>>)>,
    teams: Vec<looptake_db::teams::Team>,
    members: Vec<looptake_db::teams::members::TeamMember>,
    workspaces: Vec<looptake_db::workspaces::Workspace>,
    brand: Vec<(WorkspaceId, looptake_db::brand::StoredBrandContext)>,
    accounts: Vec<looptake_db::accounts::SocialAccount>,
    assets: Vec<looptake_db::assets::Asset>,
    influencers: Vec<looptake_db::influencers::Influencer>,
    /// Consent decisions, oldest first, as the append-only table holds them. Kept apart from the
    /// influencer's status so a test can catch a withdrawal recorded without the status moving.
    consents: Vec<(TeamId, looptake_db::influencers::consent::ConsentRecord)>,
    /// The audit trail. Append-only here too — there is no accessor that edits one — because a
    /// double that let a test rewrite an audit row is a double that hides the day the code does.
    audit: Vec<(TeamId, looptake_db::audit::AuditEntry)>,
    videos: Vec<looptake_db::influencers::InfluencerVideo>,
    trends: Vec<looptake_db::trends::Observation>,
    generations: Vec<looptake_db::generations::Generation>,
    contents: Vec<looptake_db::content::Content>,
    studio: Vec<looptake_db::content::StudioRender>,
    creations: Vec<(TeamId, looptake_db::creations::Creation)>,
    lab_runs: Vec<(TeamId, looptake_db::lab::LabRun)>,
    lab_items: Vec<(TeamId, looptake_db::lab::LabItem)>,
    lab_chains: Vec<(TeamId, looptake_db::lab_chains::LabChain)>,
    looks: Vec<(TeamId, looptake_db::lab::Look)>,
    /// Elements at their current versions, and every version, as the two tables hold them.
    elements: Vec<(TeamId, looptake_db::elements::Element)>,
    element_versions: Vec<(
        TeamId,
        looptake_core::ElementId,
        looptake_db::elements::ElementVersion,
    )>,
    productions: Vec<(TeamId, looptake_core::production::Production)>,
    series: Vec<(TeamId, looptake_db::productions::Series)>,
    /// OAuth clients, pending requests, grants, codes and tokens.
    oauth: oauth::Tables,
    posts: Vec<looptake_db::posts::Post>,
    targets: Vec<looptake_db::posts::PostTarget>,
    links: Vec<(TeamId, looptake_db::posts::links::AttributionLink)>,
    /// Review batches, with the sealed secret beside the row exactly as `webhooks` keeps its own —
    /// the struct the database returns deliberately does not carry it, and a double that folded it
    /// in would let a test read a secret through a path production has no equivalent of.
    approval_batches: Vec<(TeamId, looptake_db::approvals::ApprovalBatch, Vec<u8>)>,
    /// Shared analytics reports, kept exactly as `approval_batches` are and for the same reason.
    analytics_reports: Vec<(TeamId, looptake_db::reports::AnalyticsReport, Vec<u8>)>,
    share_links: Vec<(TeamId, looptake_db::shares::ShareLink)>,
    providers: providers::Providers,
    automations: Vec<looptake_db::automations::Automation>,
    /// The usage meter and ledger, per team (`teams.usage_*` and `usage_ledger`).
    books: BTreeMap<TeamId, looptake_db::usage::Book>,
    /// `subscriptions`.
    subscriptions: BTreeMap<TeamId, looptake_core::Subscription>,
    orders: Vec<billing::Order>,
    webhooks: Vec<(looptake_db::webhooks::Webhook, Vec<u8>)>,
    /// Delivery outcomes. Written by `apps/worker` in production and seeded here, because the
    /// shape `GET /webhooks` returns for a *failed* delivery is the one worth asserting and no
    /// API handler can produce one.
    webhook_deliveries: Vec<(TeamId, looptake_db::webhooks::Delivery)>,
    usage: BTreeMap<(TeamId, NaiveDate, &'static str), i32>,
    keys: BTreeMap<(TeamId, String), KeyRow>,
    /// Queued work, oldest first, so a test can assert that a 202 actually left something for the
    /// worker rather than merely saying it had.
    jobs: Vec<QueuedJob>,
    /// Re-arms of already queued jobs, as `(team, dedupe key, the new run instant)`.
    ///
    /// A log, because `drain_queued_jobs` drains [`Self::jobs`]: a re-arm written after the drain
    /// would find no row. See `drain_rescheduled`.
    rescheduled: Vec<(Option<TeamId>, String, DateTime<Utc>)>,
    /// Password reset and verification digests, beside the user rows as the columns are.
    user_tokens: Vec<collab::AccountToken>,
    /// Invitations, with the token digest beside the row.
    invitations: Vec<(looptake_db::invitations::Invitation, Vec<u8>)>,
    brand_kits: Vec<looptake_db::brand_kits::StoredBrandKit>,
    branding: Vec<looptake_db::branding::TeamBranding>,
    comments: Vec<looptake_db::comments::Comment>,
    notification_prefs: BTreeMap<(TeamId, UserId), looptake_db::notifications::Preferences>,
    /// Stripe customer per team.
    billing_customers: BTreeMap<TeamId, String>,
    /// `topups`, as the billing history reads them.
    receipts: Vec<looptake_db::billing::Receipt>,
    /// Handled webhook event ids, per team as `billing_events` scopes them.
    billing_events: std::collections::BTreeSet<String>,
    /// `platform_audit`, oldest first.
    platform_actions: Vec<looptake_db::admin::Action>,
    /// `feature_flags`.
    flags: BTreeMap<String, looptake_db::admin::Flag>,
}

/// A queued job as this double holds it.
///
/// The [`looptake_db::jobs::NewJob`] request plus the columns `looptake_enqueue_job` fills in, so
/// [`MemoryStore::queued_jobs`] stays exact and a read can order by `created_at desc`.
#[derive(Debug, Clone)]
struct QueuedJob {
    /// The tenant, or `None` for work that belongs to nobody. Nothing in `apps/api` enqueues an
    /// unscoped job — the trend refresh and the session sweep are the worker's — but the field is
    /// the column, and the queue read has to exclude a null the way the policy does.
    team: Option<TeamId>,
    /// The request, untouched, so `queued_jobs()` can hand it back byte for byte.
    new: looptake_db::jobs::NewJob,
    created_at: DateTime<Utc>,
    status: looptake_db::enums::JobStatus,
    attempts: i32,
    last_error: Option<String>,
    finished_at: Option<DateTime<Utc>>,
}

impl QueuedJob {
    /// The row a read returns, with the four `coalesce`s `looptake_enqueue_job` applies.
    ///
    /// The integer defaults are named constants in `looptake_db::jobs` that a test checks against
    /// the migration's column defaults.
    fn row(&self) -> looptake_db::jobs::Job {
        looptake_db::jobs::Job {
            id: self.new.id,
            team_id: self.team,
            workspace_id: self.new.workspace_id,
            kind: self.new.kind.clone(),
            payload: if self.new.payload.is_null() {
                serde_json::json!({})
            } else {
                self.new.payload.clone()
            },
            status: self.status,
            priority: self
                .new
                .priority
                .unwrap_or(looptake_db::jobs::DEFAULT_PRIORITY),
            run_at: self.new.run_at.unwrap_or(self.created_at),
            attempts: self.attempts,
            max_attempts: self
                .new
                .max_attempts
                .unwrap_or(looptake_db::jobs::DEFAULT_MAX_ATTEMPTS),
            // A job this double holds is never leased: nothing in `apps/api` claims one. The
            // worker's own fake is `apps/worker/src/memory.rs`, and it is where a lease is modelled.
            locked_by: None,
            locked_at: None,
            lease_expires_at: None,
            last_error: self.last_error.clone(),
            result: None,
            finished_at: self.finished_at,
            dedupe_key: self.new.dedupe_key.clone(),
            created_at: self.created_at,
            updated_at: self.finished_at.unwrap_or(self.created_at),
        }
    }
}

/// The fake.
pub struct MemoryStore {
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
    /// How many more `enqueue` calls succeed before one fails, or `None` for the normal double.
    ///
    /// The only fault injection here, for an enqueue that fails after `POST /posts/import` commits.
    /// One operation, a countdown, and off by default.
    break_enqueue_after: Mutex<Option<usize>>,
    /// The teams' `ViceVox` connections, outside `inner`: a refresh holds a team's lock across an
    /// `await`.
    vicevox: looptake_providers::MemoryConnections,
    /// `vicevox_oauth_clients`: the issuer and the registration.
    vicevox_clients: Mutex<Vec<(String, looptake_core::OAuthClient)>>,
}

impl std::fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.lock();
        f.debug_struct("MemoryStore")
            .field("teams", &inner.teams.len())
            .field("workspaces", &inner.workspaces.len())
            .field("jobs", &inner.jobs.len())
            .finish_non_exhaustive()
    }
}

impl MemoryStore {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            inner: Mutex::new(Inner::default()),
            break_enqueue_after: Mutex::new(None),
            vicevox: looptake_providers::MemoryConnections::default(),
            vicevox_clients: Mutex::new(Vec::new()),
        }
    }

    /// Arm the enqueue fault: the next `n` calls succeed and the one after that fails.
    ///
    /// `n = 0` fails the very next call. It disarms once it fires, so a test drives exactly one
    /// failure.
    pub fn break_enqueue_after(&self, n: usize) {
        *self.break_enqueue_after.lock() = Some(n);
    }

    /// Jobs queued so far, oldest first.
    #[must_use]
    pub fn queued_jobs(&self) -> Vec<(Option<TeamId>, looptake_db::jobs::NewJob)> {
        self.inner
            .lock()
            .jobs
            .iter()
            .map(|row| (row.team, row.new.clone()))
            .collect()
    }

    /// Move a queued job to a terminal state, the way the worker would. `false` when there is no
    /// such job.
    ///
    /// A test door, because `apps/api` never claims jobs. It sets `finished_at` with the status, as
    /// `looptake_complete_job` and `looptake_bury_job` do.
    pub fn finish_job(
        &self,
        id: JobId,
        status: looptake_db::enums::JobStatus,
        last_error: Option<&str>,
    ) -> bool {
        let at = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner.jobs.iter_mut().find(|row| row.new.id == id) else {
            return false;
        };
        row.status = status;
        row.attempts = row.attempts.max(1);
        row.last_error = last_error.map(str::to_owned);
        row.finished_at = status.is_terminal().then_some(at);
        true
    }

    /// Every usage row of every team, oldest first. Used by the tests that assert a refusal wrote
    /// nothing.
    #[must_use]
    pub fn usage_rows(&self) -> Vec<looptake_db::usage::UsageEntry> {
        self.inner
            .lock()
            .books
            .values()
            .flat_map(|book| book.rows.clone())
            .collect()
    }

    /// Every post, for the tests that assert what a cancellation touched.
    #[must_use]
    pub fn post_rows(&self) -> Vec<looptake_db::posts::Post> {
        self.inner.lock().posts.clone()
    }

    // ── seeding ────────────────────────────────────────────────────────────
    //
    // Public because `crate::testing` builds fixtures with them. They insert exactly what they are
    // given, with no corrections.

    pub fn put_team(&self, team: looptake_db::teams::Team) {
        self.inner.lock().teams.push(team);
    }

    pub fn put_user(&self, user: looptake_db::users::User) {
        self.inner.lock().users.push(user);
    }

    /// Take back a user's email verification, as an account that signed up with mail on and never
    /// opened the link.
    pub fn unverify_email(&self, id: UserId) {
        if let Some(user) = self.inner.lock().users.iter_mut().find(|row| row.id == id) {
            user.email_verified_at = None;
        }
    }

    /// Close an account from a synchronous test, through the production closure.
    ///
    /// Calls [`close_user`], as [`IdentityStore::close_account`] does, so a test cannot produce a
    /// row no production path can.
    pub fn soft_delete_user(&self, id: UserId, at: DateTime<Utc>) {
        close_user(&mut self.inner.lock(), id, at);
    }

    /// Leave `team` with `owner` as its only member, no API keys and no work of its own.
    ///
    /// Each removal is one a customer can do from a screen. `Harness::new` seeds a busy team, and
    /// account closure must also be tested against a team it is allowed to close.
    pub fn strip_to_solo_owner(&self, team: TeamId, owner: UserId) {
        let mut inner = self.inner.lock();
        let workspaces: Vec<WorkspaceId> = inner
            .workspaces
            .iter()
            .filter(|row| row.team_id == team)
            .map(|row| row.id)
            .collect();
        inner
            .members
            .retain(|row| row.team_id != team || row.user_id == owner);
        inner.api_keys.retain(|(row, _)| row.team_id != team);
        inner
            .posts
            .retain(|row| !workspaces.contains(&row.workspace_id));
        inner
            .automations
            .retain(|row| !workspaces.contains(&row.workspace_id));
    }

    pub fn put_member(&self, member: looptake_db::teams::members::TeamMember) {
        self.inner.lock().members.push(member);
    }

    pub fn put_workspace(&self, workspace: looptake_db::workspaces::Workspace) {
        self.inner.lock().workspaces.push(workspace);
    }

    pub fn put_brand(&self, workspace: WorkspaceId, brand: looptake_db::brand::StoredBrandContext) {
        self.inner.lock().brand.push((workspace, brand));
    }

    /// A delivery outcome, as `apps/worker` would have written it. Upserted by id.
    ///
    /// No handler in this process writes one, so tests and the `tests/e2e` bridge use this to make
    /// a delivery visible through `GET /webhooks`.
    pub fn put_webhook_delivery(&self, team: TeamId, delivery: looptake_db::webhooks::Delivery) {
        let mut inner = self.inner.lock();
        inner
            .webhook_deliveries
            .retain(|(_, row)| row.id != delivery.id);
        inner.webhook_deliveries.push((team, delivery));
    }

    /// Seed a review link, without minting a token for it.
    ///
    /// For tests of the listing bound, which cannot go through the mint route. The secret is empty:
    /// only `resolve_approval_batch` reads it, keyed on a token this cannot produce.
    pub fn put_approval_batch(&self, team: TeamId, batch: looptake_db::approvals::ApprovalBatch) {
        let mut inner = self.inner.lock();
        inner
            .approval_batches
            .retain(|(_, row, _)| row.id != batch.id);
        inner.approval_batches.push((team, batch, Vec::new()));
    }

    /// Every delivery, oldest first. The consumer half of this table's reads.
    #[must_use]
    pub fn webhook_delivery_rows(&self) -> Vec<(TeamId, looptake_db::webhooks::Delivery)> {
        self.inner.lock().webhook_deliveries.clone()
    }

    /// A subscription and its sealed secret. Upserted by id, so a failure streak can be moved.
    pub fn put_webhook(&self, webhook: looptake_db::webhooks::Webhook, secret_encrypted: Vec<u8>) {
        let mut inner = self.inner.lock();
        inner.webhooks.retain(|(row, _)| row.id != webhook.id);
        inner.webhooks.push((webhook, secret_encrypted));
    }

    /// Every subscription with its sealed secret.
    ///
    /// For the worker's double, which opens the secret. Nothing in `apps/api` calls this.
    #[must_use]
    pub fn webhook_rows(&self) -> Vec<(looptake_db::webhooks::Webhook, Vec<u8>)> {
        self.inner.lock().webhooks.clone()
    }

    /// Every idempotency key the store is holding, as `(team, key)`, oldest expiry first.
    ///
    /// No route reads this table, so tests of the retention sweep use this.
    #[must_use]
    pub fn idempotency_keys(&self) -> Vec<(TeamId, String)> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .keys
            .iter()
            .map(|(map_key, row)| (map_key.clone(), row.expires_at))
            .collect();
        rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.1.cmp(&b.0.1)));
        rows.into_iter().map(|(map_key, _)| map_key).collect()
    }

    pub fn put_api_key(&self, record: looptake_db::api_keys::ApiKeyRecord, hash: Vec<u8>) {
        self.inner.lock().api_keys.push((record, hash));
    }

    pub fn put_session(&self, session: looptake_db::sessions::Session, token_hash: Vec<u8>) {
        self.inner.lock().sessions.push((session, token_hash));
    }

    /// Every session row this store holds, for a test that has to judge a sweep by what it left.
    #[must_use]
    pub fn session_rows(&self) -> Vec<looptake_db::sessions::Session> {
        self.inner
            .lock()
            .sessions
            .iter()
            .map(|(session, _)| session.clone())
            .collect()
    }

    /// The worker's retention sweep, as this double performs it: delete at most `limit` sessions
    /// that expired or were revoked before `before`, oldest expiry first.
    ///
    /// On the API's store because `tests/e2e` shares one world between API and worker. Matches
    /// `DELETE_EXPIRED` in `looptake_db::sessions`: `revoked_at` has its own comparison, order is
    /// by `expires_at`, and `limit` is clamped to `1..=10_000`, so zero deletes one row.
    pub fn sweep_sessions(&self, before: DateTime<Utc>, limit: i64) -> u64 {
        let mut inner = self.inner.lock();
        let mut doomed: Vec<(DateTime<Utc>, Uuid)> = inner
            .sessions
            .iter()
            .filter(|(session, _)| {
                session.expires_at < before || session.revoked_at.is_some_and(|at| at < before)
            })
            .map(|(session, _)| (session.expires_at, session.id))
            .collect();
        doomed.sort_unstable();
        doomed.truncate(usize::try_from(limit.clamp(1, 10_000)).unwrap_or(usize::MAX));
        let going: std::collections::BTreeSet<Uuid> = doomed.iter().map(|(_, id)| *id).collect();
        inner
            .sessions
            .retain(|(session, _)| !going.contains(&session.id));
        going.len() as u64
    }

    /// Give `team` a `ViceVox` connection, for a test's setup.
    pub fn seed_vicevox(&self, team: TeamId, connection: looptake_core::Connection) {
        self.vicevox.seed(team, connection);
    }

    /// The team's `ViceVox` connection as stored, without waiting for a refresh that holds it.
    #[must_use]
    pub fn vicevox_connection(&self, team: TeamId) -> Option<looptake_core::Connection> {
        self.vicevox.peek(team)
    }

    /// The team a workspace belongs to.
    #[must_use]
    pub fn workspace_team(&self, workspace: WorkspaceId) -> Option<TeamId> {
        self.inner
            .lock()
            .workspaces
            .iter()
            .find(|row| row.id == workspace)
            .map(|row| row.team_id)
    }

    pub fn put_account(&self, account: looptake_db::accounts::SocialAccount) {
        self.inner.lock().accounts.push(account);
    }

    /// `SET_STATUS` over the map, including its `where ... and status = $2` guard.
    ///
    /// The guard makes [`AccountStatus::can_transition_to`] atomic. `false` means the row moved or
    /// does not exist; callers read that as "nothing to do".
    pub fn set_account_status(
        &self,
        account: looptake_core::AccountId,
        from: AccountStatus,
        to: AccountStatus,
        last_error: Option<&str>,
    ) -> bool {
        if !from.can_transition_to(to) {
            return false;
        }
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .accounts
            .iter_mut()
            .find(|row| row.id == account && row.status == from)
        else {
            return false;
        };
        row.status = to;
        row.last_error = last_error.map(str::to_owned);
        row.updated_at = now;
        true
    }

    pub fn put_asset(&self, asset: looptake_db::assets::Asset) {
        self.inner.lock().assets.push(asset);
    }

    pub fn put_influencer(&self, influencer: looptake_db::influencers::Influencer) {
        self.inner.lock().influencers.push(influencer);
    }

    pub fn put_video(&self, video: looptake_db::influencers::InfluencerVideo) {
        self.inner.lock().videos.push(video);
    }

    /// Every influencer row in the store, across every tenant.
    ///
    /// Unscoped on purpose: to assert that a cross-tenant refusal removed nothing, a test needs a
    /// read that no policy narrows.
    #[must_use]
    pub fn influencer_ids(&self) -> Vec<looptake_core::InfluencerId> {
        self.inner
            .lock()
            .influencers
            .iter()
            .map(|row| row.id)
            .collect()
    }

    /// Every consent record written so far, oldest first.
    ///
    /// So a test can check that creating a likeness recorded the release and the attesting actor.
    #[must_use]
    pub fn consent_rows(&self) -> Vec<looptake_db::influencers::consent::ConsentRecord> {
        self.inner
            .lock()
            .consents
            .iter()
            .map(|(_, record)| record.clone())
            .collect()
    }

    /// Every audit entry written so far, oldest first.
    #[must_use]
    pub fn audit_rows(&self) -> Vec<looptake_db::audit::AuditEntry> {
        self.inner
            .lock()
            .audit
            .iter()
            .map(|(_, entry)| entry.clone())
            .collect()
    }

    pub fn put_generation(&self, generation: looptake_db::generations::Generation) {
        self.inner.lock().generations.push(generation);
    }

    pub fn put_content(&self, content: looptake_db::content::Content) {
        self.inner.lock().contents.push(content);
    }

    pub fn put_post(
        &self,
        post: looptake_db::posts::Post,
        targets: Vec<looptake_db::posts::PostTarget>,
    ) {
        let mut inner = self.inner.lock();
        inner.posts.push(post);
        inner.targets.extend(targets);
    }

    /// The sealed secret a shared report was minted with, if the row still holds one.
    ///
    /// Test-only: lets a test check that revocation clears the key, which no observable path shows.
    #[cfg(test)]
    pub fn analytics_report_secret(&self, id: Uuid) -> Option<Vec<u8>> {
        self.inner
            .lock()
            .analytics_reports
            .iter()
            .find(|(_, report, _)| report.id == id)
            .map(|(_, _, secret)| secret.clone())
    }

    /// When a post is due, as the row holds it.
    ///
    /// Test-only: a resume's whole observable effect on a post is this column, and reading it back
    /// through the paginated listing would test the projection, not the write.
    #[cfg(test)]
    pub fn post_time(&self, post: PostId) -> Option<DateTime<Utc>> {
        self.inner
            .lock()
            .posts
            .iter()
            .find(|row| row.id == post)
            .and_then(|row| row.scheduled_time)
    }

    pub fn put_automation(&self, automation: looptake_db::automations::Automation) {
        self.inner.lock().automations.push(automation);
    }

    pub fn put_trend(&self, trend: looptake_db::trends::Observation) {
        self.inner.lock().trends.push(trend);
    }

    /// A team's meter and ledger, as `looptake_db::usage` keeps them.
    #[must_use]
    pub fn usage_book(&self, team: TeamId) -> looptake_db::usage::Book {
        self.inner
            .lock()
            .books
            .get(&team)
            .cloned()
            .unwrap_or_default()
    }

    /// Give a team a subscription, as the webhook or an admin's grant would.
    pub fn put_subscription(&self, team: TeamId, subscription: looptake_core::Subscription) {
        self.inner.lock().subscriptions.insert(team, subscription);
    }

    /// Take a team's subscription away: it is on Free.
    pub fn drop_subscription(&self, team: TeamId) {
        self.inner.lock().subscriptions.remove(&team);
    }

    /// The team's subscription row, if it has one.
    #[must_use]
    pub fn subscription_of(&self, team: TeamId) -> Option<looptake_core::Subscription> {
        self.inner.lock().subscriptions.get(&team).cloned()
    }

    /// A top-up receipt from before plans.
    pub fn put_receipt(&self, receipt: looptake_db::billing::Receipt) {
        self.inner.lock().receipts.push(receipt);
    }

    /// Every language-model record, as `(ref_kind, micros)`, oldest first.
    #[must_use]
    pub fn language_model_records(&self, team: TeamId) -> Vec<(String, i64)> {
        self.inner.lock().books.get(&team).map_or_default(|book| {
            book.rows
                .iter()
                .filter(|row| row.kind == Some(looptake_core::UsageKind::LanguageModel))
                .map(|row| (row.ref_kind.clone().unwrap_or_default(), row.micros))
                .collect()
        })
    }

    /// The team's unfinished renders, oldest first, as `looptake_db::content::pending` returns
    /// them.
    ///
    /// Here because the `tests/e2e` bridge answers `ContentStore::stalled` from this store. Order
    /// (`created_at, id`) and clamp match the statement.
    #[must_use]
    pub fn stalled_content(&self, team: TeamId, limit: i64) -> Vec<looptake_db::content::Content> {
        let inner = self.inner.lock();
        let mut rows: Vec<looptake_db::content::Content> = inner
            .contents
            .iter()
            .filter(|row| {
                inner.owns(team, row.workspace_id)
                    && matches!(
                        row.render_status,
                        looptake_core::RenderStatus::Pending
                            | looptake_core::RenderStatus::Rendering
                    )
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| (row.created_at, row.id.as_uuid()));
        rows.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(1));
        rows
    }

    /// One content row by id, so a fixture can be seeded as a near-copy of another.
    #[must_use]
    pub fn content_row(&self, id: ContentId) -> Option<looptake_db::content::Content> {
        self.inner
            .lock()
            .contents
            .iter()
            .find(|row| row.id == id)
            .cloned()
    }

    /// Seed a team's meter with `used` micro-USD in the period `terms` counts.
    pub fn set_used(&self, team: TeamId, terms: &looptake_db::usage::Terms, used: i64) {
        let mut inner = self.inner.lock();
        let book = inner.books.entry(team).or_default();
        book.period_start = Some(terms.period.start);
        book.used = used;
    }

    /// The period housekeeping `usage.period` runs: drop the quota counters before
    /// `keep_quota_from`. Returns how many went.
    pub fn prune_quotas(&self, team: TeamId, keep_quota_from: NaiveDate) -> u64 {
        let mut inner = self.inner.lock();
        let before = inner.usage.len();
        inner
            .usage
            .retain(|(owner, period, _), _| *owner != team || *period >= keep_quota_from);
        (before - inner.usage.len()) as u64
    }

    /// Put a usage counter at `used` for a period, for the tests that need a specific 429
    /// boundary.
    pub fn set_usage(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        used: i32,
    ) {
        self.inner
            .lock()
            .usage
            .insert((team, period_start, metric.as_str()), used);
    }

    /// What a usage counter stands at, which no endpoint publishes.
    ///
    /// Lets a test tell which counter an accept moved: both plan lines refuse with the same 429.
    #[must_use]
    pub fn usage_of(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
    ) -> i32 {
        self.inner
            .lock()
            .usage
            .get(&(team, period_start, metric.as_str()))
            .copied()
            .unwrap_or(0)
    }

    // ── the other half of the same database ────────────────────────────────
    //
    // In production `apps/api` and `apps/worker` are two processes over one Postgres. What follows
    // is the worker's reach, so an end-to-end test can drive the real consumers over the same rows.
    //
    // These are deliberately dumb: state machines, compare-and-set and refund-once rules stay in
    // the caller that owns them.

    /// Take every queued job, leaving the queue empty.
    ///
    /// The seam between the two processes: it moves each `NewJob` this crate enqueued to the
    /// worker's queue.
    pub fn drain_queued_jobs(&self) -> Vec<(Option<TeamId>, looptake_db::jobs::NewJob)> {
        std::mem::take(&mut self.inner.lock().jobs)
            .into_iter()
            .map(|row| (row.team, row.new))
            .collect()
    }

    /// Take every re-arm this crate has made to a job it already queued, leaving none.
    ///
    /// The other half of [`Self::drain_queued_jobs`]: the job may already have crossed the seam, so
    /// a re-arm (`looptake_reschedule_job` in production) must cross it too, or the worker
    /// publishes at the old time. Returned as `(team, dedupe key, run instant)`, the SQL function's
    /// shape.
    pub fn drain_rescheduled(&self) -> Vec<(Option<TeamId>, String, DateTime<Utc>)> {
        std::mem::take(&mut self.inner.lock().rescheduled)
    }

    /// Edit one content row in place. `None` when there is no such row.
    pub fn with_content<R>(
        &self,
        id: ContentId,
        edit: impl FnOnce(&mut looptake_db::content::Content) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner.contents.iter_mut().find(|row| row.id == id).map(edit)
    }

    /// One asset row.
    #[must_use]
    pub fn asset_row(&self, id: looptake_core::AssetId) -> Option<looptake_db::assets::Asset> {
        self.inner
            .lock()
            .assets
            .iter()
            .find(|row| row.id == id)
            .cloned()
    }

    /// Edit one asset row in place. The probe is the only writer of its measured columns, and it
    /// runs in the other process.
    pub fn with_asset<R>(
        &self,
        id: looptake_core::AssetId,
        edit: impl FnOnce(&mut looptake_db::assets::Asset) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner.assets.iter_mut().find(|row| row.id == id).map(edit)
    }

    /// Edit one influencer row in place.
    ///
    /// `tests/e2e` writes the preview render's `preview_video_url` and `voice_id` through this.
    pub fn with_influencer<R>(
        &self,
        id: InfluencerId,
        edit: impl FnOnce(&mut looptake_db::influencers::Influencer) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .influencers
            .iter_mut()
            .find(|row| row.id == id)
            .map(edit)
    }

    /// Edit one creation in place.
    pub fn with_creation<R>(
        &self,
        id: uuid::Uuid,
        edit: impl FnOnce(&mut looptake_db::creations::Creation) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .creations
            .iter_mut()
            .find(|(_, row)| row.id == id)
            .map(|(_, row)| edit(row))
    }

    /// Hand one creation to another team.
    pub fn give_creation_to(&self, id: uuid::Uuid, team: TeamId) {
        let mut inner = self.inner.lock();
        if let Some(entry) = inner.creations.iter_mut().find(|(_, row)| row.id == id) {
            entry.0 = team;
        }
    }

    /// Edit one influencer video row in place.
    pub fn with_video<R>(
        &self,
        id: VideoId,
        edit: impl FnOnce(&mut looptake_db::influencers::InfluencerVideo) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner.videos.iter_mut().find(|row| row.id == id).map(edit)
    }

    /// One post row.
    #[must_use]
    pub fn post_row(&self, id: PostId) -> Option<looptake_db::posts::Post> {
        self.inner
            .lock()
            .posts
            .iter()
            .find(|row| row.id == id)
            .cloned()
    }

    /// Edit one post row in place.
    pub fn with_post<R>(
        &self,
        id: PostId,
        edit: impl FnOnce(&mut looptake_db::posts::Post) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner.posts.iter_mut().find(|row| row.id == id).map(edit)
    }

    /// Every target of one post, in insertion order.
    #[must_use]
    pub fn target_rows(&self, post: PostId) -> Vec<looptake_db::posts::PostTarget> {
        self.inner
            .lock()
            .targets
            .iter()
            .filter(|row| row.post_id == post)
            .cloned()
            .collect()
    }

    /// Every post belonging to one team, across every workspace in it.
    ///
    /// Team-wide, the grain of `looptake_db::posts::due`, where row-level security is the whole
    /// scope.
    #[must_use]
    pub fn team_posts(&self, team: TeamId) -> Vec<looptake_db::posts::Post> {
        let inner = self.inner.lock();
        inner
            .posts
            .iter()
            .filter(|post| inner.owns(team, post.workspace_id))
            .cloned()
            .collect()
    }

    /// Every automation belonging to one team, across every workspace in it.
    ///
    /// Team-wide, like [`Self::team_posts`]. The `tests/e2e` bridge answers
    /// `AutomationStore::finished` from this.
    #[must_use]
    pub fn team_automations(&self, team: TeamId) -> Vec<looptake_db::automations::Automation> {
        let inner = self.inner.lock();
        inner
            .automations
            .iter()
            .filter(|row| inner.owns(team, row.workspace_id))
            .cloned()
            .collect()
    }

    /// Every target belonging to one team, through the posts that own them.
    #[must_use]
    pub fn team_targets(&self, team: TeamId) -> Vec<looptake_db::posts::PostTarget> {
        let inner = self.inner.lock();
        inner
            .targets
            .iter()
            .filter(|target| {
                inner
                    .posts
                    .iter()
                    .any(|post| post.id == target.post_id && inner.owns(team, post.workspace_id))
            })
            .cloned()
            .collect()
    }

    /// Edit one post target in place.
    pub fn with_target<R>(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut looptake_db::posts::PostTarget) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner.targets.iter_mut().find(|row| row.id == id).map(edit)
    }

    /// Settle a job's usage, as `looptake_db::usage::settle` does against Postgres.
    pub fn settle_usage(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
        id: Uuid,
        ref_id: Uuid,
        ref_kind: &str,
        total: i64,
        note: Option<&str>,
        at: DateTime<Utc>,
    ) -> looptake_db::usage::Settled {
        self.inner
            .lock()
            .books
            .entry(team)
            .or_default()
            .settle(team, terms, id, ref_id, ref_kind, total, note, at)
    }

    /// One workspace's suggestions belonging to an automation, oldest first.
    ///
    /// Same order and predicate as `generations::SELECT_PENDING_FOR_AUTOMATION`.
    #[must_use]
    pub fn automation_generations(
        &self,
        automation: AutomationId,
    ) -> Vec<looptake_db::generations::Generation> {
        let mut rows: Vec<_> = self
            .inner
            .lock()
            .generations
            .iter()
            .filter(|row| row.automation_id == Some(automation))
            .cloned()
            .collect();
        rows.sort_by_key(|row| (row.created_at, row.id));
        rows
    }

    /// Edit one suggestion in place.
    pub fn with_generation<R>(
        &self,
        id: GenerationId,
        edit: impl FnOnce(&mut looptake_db::generations::Generation) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .generations
            .iter_mut()
            .find(|row| row.id == id)
            .map(edit)
    }

    /// The studio render that produces one content row.
    #[must_use]
    pub fn studio_row(&self, content: ContentId) -> Option<looptake_db::content::StudioRender> {
        self.inner
            .lock()
            .studio
            .iter()
            .find(|row| row.content_id == Some(content))
            .cloned()
    }

    /// Edit one studio render in place, found by the content it produces.
    pub fn with_studio<R>(
        &self,
        content: ContentId,
        edit: impl FnOnce(&mut looptake_db::content::StudioRender) -> R,
    ) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .studio
            .iter_mut()
            .find(|row| row.content_id == Some(content))
            .map(edit)
    }

    /// Replace a workspace's brand context, as `brand_contexts`' one-row-per-workspace upsert does.
    pub fn upsert_brand(
        &self,
        workspace: WorkspaceId,
        brand: looptake_db::brand::StoredBrandContext,
    ) {
        let mut inner = self.inner.lock();
        inner.brand.retain(|(id, _)| *id != workspace);
        inner.brand.push((workspace, brand));
    }
}

// ─────────────────────────────── shared helpers ───────────────────────────────

impl Inner {
    /// The team a workspace belongs to, or a not-found for an id from another tenant.
    fn team_of(&self, workspace: WorkspaceId) -> Result<TeamId> {
        self.workspaces
            .iter()
            .find(|row| row.id == workspace)
            .map(|row| row.team_id)
            .ok_or(DbError::NotFound)
    }

    /// Whether a workspace is inside `team`. The tenancy check every read repeats, written once.
    fn owns(&self, team: TeamId, workspace: WorkspaceId) -> bool {
        self.team_of(workspace).is_ok_and(|owner| owner == team)
    }

    /// Where one asset of `team` sits in the vector, if it is theirs at all.
    ///
    /// The tenant filter every asset write uses, in place of row-level security.
    fn asset_index(&self, team: TeamId, id: looptake_core::AssetId) -> Option<usize> {
        self.assets
            .iter()
            .position(|row| row.id == id && self.owns(team, row.workspace_id))
    }

    /// The network of an account, as `join social_accounts a on a.id = t.account_id` reads it.
    fn network_of(&self, account: AccountId) -> Option<&str> {
        self.accounts
            .iter()
            .find(|row| row.id == account)
            .map(|row| row.vicevox_platform.as_str())
    }

    /// Live connections this **team** holds, across every workspace in it.
    ///
    /// Per team, the grain `/pricing` sells. Only `connected` rows hold a slot, so disconnecting
    /// frees one in the same write.
    fn connected_in_team(&self, team: TeamId) -> i64 {
        let count = self
            .accounts
            .iter()
            .filter(|row| {
                row.status == AccountStatus::Connected && self.owns(team, row.workspace_id)
            })
            .count();
        i64::try_from(count).unwrap_or(i64::MAX)
    }

    /// Put a team's meter back as it was before a refused batch.
    fn restore_book(&mut self, team: TeamId, saved: Option<looptake_db::usage::Book>) {
        match saved {
            Some(book) => {
                self.books.insert(team, book);
            }
            None => {
                self.books.remove(&team);
            }
        }
    }

    fn reserve(
        &mut self,
        team: TeamId,
        reservation: &Reservation,
        workspace: WorkspaceId,
        model: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        // A reservation of nothing writes nothing, as `PgStore` does.
        if reservation.micros == 0 && reservation.lane.counts() {
            return Ok(());
        }
        let mut usage = looptake_db::usage::NewUsage::new(
            reservation.entry_id,
            reservation.kind,
            reservation.lane,
            reservation.micros,
            Some(reservation.ref_id),
            reservation.ref_kind,
        )
        .with_workspace(workspace);
        usage.model = model.map(str::to_owned);
        self.books
            .entry(team)
            .or_default()
            .write(team, &reservation.terms, &usage, true, at)
            .map(|_| ())
    }

    /// Enqueue, honouring the dedupe key the way `looptake_enqueue_job` does.
    ///
    /// Returns the id now live for the key: the new job's, or the existing one's. The predicate is
    /// [`looptake_db::enums::JobStatus::holds_dedupe_key`] (the `0019` partial index), so a key
    /// frees up once its job finishes. The search is not team-scoped, as the index is table-wide.
    fn queue(&mut self, team: TeamId, job: looptake_db::jobs::NewJob, at: DateTime<Utc>) -> JobId {
        if let Some(key) = job.dedupe_key.as_deref()
            && let Some(live) = self.jobs.iter().find(|row| {
                row.new.dedupe_key.as_deref() == Some(key) && row.status.holds_dedupe_key()
            })
        {
            return live.new.id;
        }
        let id = job.id;
        self.jobs.push(QueuedJob {
            team: Some(team),
            new: job,
            created_at: at,
            status: looptake_db::enums::JobStatus::Pending,
            attempts: 0,
            last_error: None,
            finished_at: None,
        });
        id
    }

    /// Append a consent record, applying the rules the schema applies.
    ///
    /// The three refusals are the schema's two CHECK constraints and `consent::record`'s own
    /// validation, so the double does not accept what Postgres refuses.
    fn record_consent(
        &mut self,
        team: TeamId,
        new: looptake_db::influencers::consent::NewConsentRecord,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::influencers::consent::ConsentRecord> {
        if new.action.requires_artefact() && new.artefact_key.is_none() {
            return Err(DbError::InvalidRow {
                detail: "an attestation must carry the release or recorded statement it rests on"
                    .to_owned(),
            });
        }
        if new.subject_kind == looptake_core::SubjectKind::Synthetic && new.artefact_key.is_some() {
            return Err(DbError::InvalidRow {
                detail: "a synthetic character has nobody to hold a release from".to_owned(),
            });
        }
        if new.statement.trim().is_empty() {
            return Err(DbError::InvalidRow {
                detail: "a consent record must say what was attested".to_owned(),
            });
        }

        let record = looptake_db::influencers::consent::ConsentRecord {
            id: new.id,
            workspace_id: new.workspace_id,
            target: new.target,
            action: new.action,
            subject_kind: new.subject_kind,
            subject_name: new.subject_name,
            statement: new.statement,
            artefact_key: new.artefact_key,
            artefact_kind: new.artefact_kind,
            artefact_bytes: new.artefact_bytes,
            artefact_sha256: new.artefact_sha256,
            actor_type: new.actor_type,
            actor_id: new.actor_id,
            actor_label: new.actor_label,
            ip_address: new.ip_address,
            user_agent: new.user_agent,
            created_at: at,
        };
        self.consents.push((team, record.clone()));
        Ok(record)
    }

    /// Append an audit entry. There is no counterpart that edits or removes one, deliberately:
    /// `0025` grants the application `insert, select` on `audit_log` and nothing else.
    fn record_audit(
        &mut self,
        team: TeamId,
        new: looptake_db::audit::NewAuditEntry,
        at: DateTime<Utc>,
    ) {
        self.audit.push((
            team,
            looptake_db::audit::AuditEntry {
                id: new.id,
                workspace_id: new.workspace_id,
                actor_type: new.actor_type,
                actor_id: new.actor_id,
                actor_label: new.actor_label,
                action: new.action,
                target_type: new.target_type,
                target_id: new.target_id,
                metadata: new.metadata,
                ip_address: new.ip_address,
                user_agent: new.user_agent,
                created_at: at,
            },
        ));
    }
}

// ─────────────────────────────── identity ───────────────────────────────

#[async_trait::async_trait]
impl super::IdentityStore for MemoryStore {
    async fn authenticate_key(
        &self,
        key_hash: &[u8],
    ) -> Result<Option<looptake_db::api_keys::AuthenticatedKey>> {
        let inner = self.inner.lock();
        Ok(inner
            .api_keys
            .iter()
            .find(|(_, hash)| crate::crypto::constant_time_eq(hash, key_hash))
            .map(|(record, _)| looptake_db::api_keys::AuthenticatedKey {
                id: record.id,
                team_id: record.team_id,
                name: record.name.clone(),
                key_prefix: record.key_prefix.clone(),
                public_id: record.public_id.clone(),
                scopes: record.scopes.clone(),
                workspace_id: record.workspace_id,
                expires_at: record.expires_at,
                revoked_at: record.revoked_at,
                admin: record.admin,
                created_by: record.created_by,
            }))
    }

    async fn touch_key(&self, id: ApiKeyId, at: DateTime<Utc>) -> Result<()> {
        let mut inner = self.inner.lock();
        if let Some((record, _)) = inner.api_keys.iter_mut().find(|(row, _)| row.id == id) {
            record.last_used_at = Some(at);
        }
        Ok(())
    }

    async fn create_api_key(
        &self,
        team: TeamId,
        new: looptake_db::api_keys::NewApiKey,
    ) -> Result<looptake_db::api_keys::ApiKeyRecord> {
        let now = self.clock.now();
        let record = looptake_db::api_keys::ApiKeyRecord {
            id: new.id,
            team_id: team,
            name: new.name,
            key_prefix: new.key_prefix,
            public_id: new.public_id,
            scopes: new.scopes,
            workspace_id: new.workspace_id,
            last_used_at: None,
            expires_at: new.expires_at,
            revoked_at: None,
            created_by: new.created_by,
            created_at: now,
            admin: new.admin,
        };
        self.inner
            .lock()
            .api_keys
            .push((record.clone(), new.key_hash));
        Ok(record)
    }

    /// `SELECT_KEYS` verbatim: every key of the scoped team, newest first, **revoked ones
    /// included**, so a customer can see when a key was turned off.
    async fn list_api_keys(
        &self,
        team: TeamId,
    ) -> Result<Vec<looptake_db::api_keys::ApiKeyRecord>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .api_keys
            .iter()
            .filter(|(record, _)| record.team_id == team)
            .map(|(record, _)| record.clone())
            .collect();
        rows.sort_by_key(|row| Reverse(row.created_at));
        Ok(rows)
    }

    async fn revoke_api_key(&self, team: TeamId, id: ApiKeyId, at: DateTime<Utc>) -> Result<bool> {
        let mut inner = self.inner.lock();
        let Some((record, _)) = inner
            .api_keys
            .iter_mut()
            .find(|(row, _)| row.id == id && row.team_id == team)
        else {
            return Ok(false);
        };
        if record.revoked_at.is_some() {
            return Ok(false);
        }
        record.revoked_at = Some(at);
        Ok(true)
    }

    async fn rename_api_key(
        &self,
        team: TeamId,
        id: ApiKeyId,
        name: &str,
    ) -> Result<Option<looptake_db::api_keys::ApiKeyRecord>> {
        let mut inner = self.inner.lock();
        let Some((record, _)) = inner
            .api_keys
            .iter_mut()
            .find(|(row, _)| row.id == id && row.team_id == team)
        else {
            return Ok(None);
        };
        // `RENAME_KEY`'s own `and revoked_at is null`, reproduced. A double that renamed a revoked
        // key would let a test pass against a statement that matches nothing.
        if record.revoked_at.is_some() {
            return Ok(None);
        }
        name.clone_into(&mut record.name);
        Ok(Some(record.clone()))
    }

    async fn find_user_by_email(&self, email: &str) -> Result<Option<looptake_db::users::User>> {
        let inner = self.inner.lock();
        let needle = email.trim().to_lowercase();
        Ok(inner
            .users
            .iter()
            .find(|row| row.email.to_lowercase() == needle && row.deleted_at.is_none())
            .cloned())
    }

    async fn find_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>> {
        let inner = self.inner.lock();
        // Deleted rows are returned, as `users::find_by_id` returns them: the audit log and
        // invoices refer to accounts that are gone. `resolve_session` guards against them itself.
        // `find_user_by_email` does filter, so login cannot tell a deleted account from an unknown
        // one.
        Ok(inner.users.iter().find(|row| row.id == id).cloned())
    }

    async fn create_tenant(&self, new: NewTenant) -> Result<Tenant> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();

        // The unique index on `users.email` is the real defence; this reproduces the answer it
        // gives, so the sign-up handler's conflict path is reachable in a test.
        let needle = new.user.email.trim().to_lowercase();
        if inner
            .users
            .iter()
            .any(|row| row.email.to_lowercase() == needle)
        {
            return Err(DbError::Conflict {
                constraint: "users_email_key".to_owned(),
            });
        }

        let user = looptake_db::users::User {
            id: new.user.id,
            email: new.user.email,
            password_hash: new.user.password_hash,
            display_name: new.user.display_name,
            avatar_url: None,
            totp_secret_encrypted: None,
            totp_confirmed_at: None,
            email_verified_at: None,
            last_login_at: None,
            last_team_id: Some(new.team_id),
            deleted_at: None,
            created_at: now,
            updated_at: now,
            is_platform_admin: false,
            disabled_at: None,
        };
        let team = looptake_db::teams::Team {
            id: new.team_id,
            name: new.team_name,
            slug: new.team_slug,
            deleted_at: None,
            created_at: now,
            updated_at: now,
        };
        let member = looptake_db::teams::members::TeamMember {
            id: new.membership_id,
            team_id: new.team_id,
            user_id: user.id,
            role: looptake_db::teams::members::Role::Owner,
            invited_by: None,
            invited_at: None,
            accepted_at: Some(now),
            workspace_ids: None,
            created_at: now,
        };
        let workspace = new
            .workspace
            .map(|spec| looptake_db::workspaces::Workspace {
                id: spec.id,
                team_id: new.team_id,
                name: spec.name,
                slug: spec.slug,
                website_url: spec.website_url,
                logo_url: None,
                timezone: spec.timezone,
                is_default: spec.is_default,
                approval_required: false,
                archived_at: None,
                created_at: now,
                updated_at: now,
            });

        inner.users.push(user.clone());
        inner.teams.push(team);
        inner.members.push(member);
        if let Some(workspace) = workspace.clone() {
            inner.workspaces.push(workspace);
        }

        let team = inner
            .teams
            .iter()
            .find(|row| row.id == new.team_id)
            .cloned()
            .ok_or(DbError::NotFound)?;

        Ok(Tenant {
            user,
            team,
            workspace,
        })
    }

    async fn record_login(&self, id: UserId, at: DateTime<Utc>) -> Result<()> {
        let mut inner = self.inner.lock();
        if let Some(user) = inner.users.iter_mut().find(|row| row.id == id) {
            user.last_login_at = Some(at);
        }
        Ok(())
    }

    async fn change_password(
        &self,
        id: UserId,
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        let mut inner = self.inner.lock();
        // Revoke first, then set, as the trait requires. Already-revoked rows are not counted or
        // re-stamped, and the requesting session is not spared.
        let mut revoked = 0_u64;
        for (session, _) in &mut inner.sessions {
            if session.user_id == id && session.revoked_at.is_none() {
                session.revoked_at = Some(at);
                revoked += 1;
            }
        }
        // `where id = $1 and deleted_at is null`. A deleted account is a row the statement does not
        // match, and this must be a failure rather than a silent no-op reported as a change.
        let Some(user) = inner
            .users
            .iter_mut()
            .find(|row| row.id == id && row.deleted_at.is_none())
        else {
            return missing();
        };
        password_hash.clone_into(&mut user.password_hash);
        Ok(revoked)
    }

    async fn user_sessions(
        &self,
        id: UserId,
        current: Uuid,
    ) -> Result<Vec<looptake_db::sessions::Session>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .sessions
            .iter()
            .filter(|(session, _)| session.user_id == id)
            .map(|(session, _)| session.clone())
            .collect();
        // `order by case when id = $2 then 0 else 1 end, last_seen_at desc, id desc limit 100`. The
        // pinned session sorts first so the cap cannot drop it (`false` sorts before `true`). The
        // cap is imported from the statement. The `id` tiebreak matters because `FixedClock` makes
        // every session tie. See `tie_order_tests::the_session_list_ties_by_id_at_its_cap`.
        rows.sort_by_key(|row| {
            (
                row.id != current,
                Reverse(row.last_seen_at),
                Reverse(row.id),
            )
        });
        rows.truncate(looptake_db::sessions::LIST_LIMIT);
        Ok(rows)
    }

    async fn count_live_other_sessions(
        &self,
        id: UserId,
        keep: Uuid,
        now: DateTime<Utc>,
    ) -> Result<i64> {
        let inner = self.inner.lock();
        // `where user_id = $1 and id <> $2 and revoked_at is null and expires_at > $3`. Counted
        // over every row, because the statement has no `limit`.
        let live = inner
            .sessions
            .iter()
            .filter(|(session, _)| {
                session.user_id == id && session.id != keep && session.is_live(now)
            })
            .count();
        // `count(*)` is `bigint`. `try_from`, not `as`, so the count cannot wrap negative.
        Ok(i64::try_from(live).unwrap_or(i64::MAX))
    }

    async fn revoke_other_sessions(
        &self,
        id: UserId,
        keep: Uuid,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        let mut inner = self.inner.lock();
        let mut revoked = 0_u64;
        for (session, _) in &mut inner.sessions {
            // `where user_id = $1 and id <> $2 and revoked_at is null`. The `id <> $2` is the whole
            // difference between this and the revocation a password change makes.
            if session.user_id == id && session.id != keep && session.revoked_at.is_none() {
                session.revoked_at = Some(at);
                revoked += 1;
            }
        }
        Ok(revoked)
    }

    async fn start_totp(&self, id: UserId, sealed_secret: &[u8]) -> Result<bool> {
        let mut inner = self.inner.lock();
        let Some(user) = inner.users.iter_mut().find(|row| row.id == id) else {
            return missing();
        };
        // `where id = $1 and deleted_at is null and totp_confirmed_at is null`: a confirmed factor
        // is not removable here, and `totp_confirmed_at` is not in the statement's `set` list
        // either.
        if user.deleted_at.is_some() || user.totp_confirmed_at.is_some() {
            return Ok(false);
        }
        user.totp_secret_encrypted = Some(sealed_secret.to_vec());
        Ok(true)
    }

    async fn confirm_totp(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        code_hashes: &[(Uuid, String)],
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        let Some(user) = inner.users.iter_mut().find(|row| row.id == id) else {
            return missing();
        };
        if user.totp_secret_encrypted.is_none() {
            return missing();
        }
        user.totp_confirmed_at = Some(at);
        // Clear-then-insert, as `replace_recovery_codes` does it: a customer looking at ten fresh
        // codes must not also still hold ten stale ones.
        inner.recovery_codes.retain(|(owner, _, _)| *owner != id);
        for (_, hash) in code_hashes {
            inner.recovery_codes.push((id, hash.clone(), None));
        }
        Ok(())
    }

    async fn redeem_recovery_code(
        &self,
        id: UserId,
        code_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        let mut inner = self.inner.lock();
        // Scoped to the user and to an unspent row, as the single SQL statement is.
        let Some(row) = inner
            .recovery_codes
            .iter_mut()
            .find(|(owner, hash, used)| *owner == id && hash == code_hash && used.is_none())
        else {
            return Ok(false);
        };
        row.2 = Some(at);
        Ok(true)
    }

    async fn recovery_codes_remaining(&self, id: UserId) -> Result<i64> {
        let inner = self.inner.lock();
        Ok(i64::try_from(
            inner
                .recovery_codes
                .iter()
                .filter(|(owner, _, used)| *owner == id && used.is_none())
                .count(),
        )
        .unwrap_or(i64::MAX))
    }

    /// Clear the secret and drop the codes, and answer the way `DISABLE_TOTP` answers.
    ///
    /// Two things are deliberately not guarded, because the statement does not guard them:
    /// enrolment (an unenrolled user's row still matches) and `deleted_at` (`SOFT_DELETE` has
    /// already nulled the secret, and `SessionAuth` refuses an inactive user). If the statement
    /// gains either filter, add it here too.
    async fn disable_totp(&self, id: UserId) -> Result<bool> {
        let mut inner = self.inner.lock();
        let Some(user) = inner.users.iter_mut().find(|row| row.id == id) else {
            return Ok(false);
        };
        user.totp_secret_encrypted = None;
        user.totp_confirmed_at = None;
        inner.recovery_codes.retain(|(owner, _, _)| *owner != id);
        Ok(true)
    }

    async fn set_profile(
        &self,
        id: UserId,
        display_name: Option<&str>,
        avatar_url: Option<&str>,
    ) -> Result<bool> {
        let mut inner = self.inner.lock();
        let Some(user) = inner.users.iter_mut().find(|row| row.id == id) else {
            return Ok(false);
        };
        // `and deleted_at is null` in `UPDATE_PROFILE`. A closed account is not editable, and a
        // double that let it be edited would make the statement's predicate untestable here.
        if user.deleted_at.is_some() {
            return Ok(false);
        }
        user.display_name = display_name.map(str::to_owned);
        user.avatar_url = avatar_url.map(str::to_owned);
        Ok(true)
    }

    async fn close_account(&self, id: UserId, at: DateTime<Utc>) -> Result<bool> {
        Ok(close_user(&mut self.inner.lock(), id, at))
    }

    async fn create_session(
        &self,
        new: looptake_db::sessions::NewSession,
    ) -> Result<looptake_db::sessions::Session> {
        let now = self.clock.now();
        let session = looptake_db::sessions::Session {
            id: new.id,
            user_id: new.user_id,
            team_id: new.team_id,
            user_agent: new.user_agent,
            ip_address: new.ip_address,
            expires_at: new.expires_at,
            revoked_at: None,
            last_seen_at: now,
            created_at: now,
        };
        self.inner
            .lock()
            .sessions
            .push((session.clone(), new.token_hash));
        Ok(session)
    }

    async fn find_session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::sessions::Session>> {
        let inner = self.inner.lock();
        Ok(inner
            .sessions
            .iter()
            .find(|(session, hash)| {
                session.is_live(now) && crate::crypto::constant_time_eq(hash, token_hash)
            })
            .map(|(session, _)| session.clone()))
    }

    async fn touch_session(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        // `where id = $1 and revoked_at is null and expires_at > $2`, so an expired or revoked
        // session cannot be made live again.
        if let Some((session, _)) = inner
            .sessions
            .iter_mut()
            .find(|(row, _)| row.id == id && row.is_live(now))
        {
            session.last_seen_at = now;
            session.expires_at = expires_at;
        }
        Ok(())
    }

    async fn revoke_session(&self, id: Uuid, at: DateTime<Utc>) -> Result<()> {
        let mut inner = self.inner.lock();
        // `where id = $1 and revoked_at is null`, so a second revoke does not move the `revokedAt`
        // the sessions screen renders.
        if let Some((session, _)) = inner
            .sessions
            .iter_mut()
            .find(|(row, _)| row.id == id && row.revoked_at.is_none())
        {
            session.revoked_at = Some(at);
        }
        Ok(())
    }

    async fn memberships(
        &self,
        user: UserId,
    ) -> Result<Vec<looptake_db::teams::members::TeamMember>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .members
            .iter()
            .filter(|row| row.user_id == user)
            .cloned()
            .collect();
        // `order by created_at, id`, then `limit 50`, as the statement does. The `id` tiebreak
        // keeps the `limit` deterministic (see `total_order_tests` in `crates/db/src/lib.rs`).
        rows.sort_by_key(|row| (row.created_at, row.id));
        rows.truncate(looptake_db::teams::members::MEMBERSHIP_LIMIT);
        Ok(rows)
    }

    async fn switch_team(&self, session: Uuid, user: UserId, team: TeamId) -> Result<bool> {
        let mut inner = self.inner.lock();
        // `where id = $1 and revoked_at is null`, and deliberately not `is_live`: the statement
        // ignores the expiry, so this does too.
        let Some((row, _)) = inner
            .sessions
            .iter_mut()
            .find(|(row, _)| row.id == session && row.revoked_at.is_none())
        else {
            return Ok(false);
        };
        row.team_id = Some(team);
        // `update users set last_team_id = $2 where id = $1` — no `deleted_at is null` predicate in
        // the statement, so none here. Best effort in `PgStore` and unconditional here for the same
        // reason: it is where the next sign-in lands, not what this session may do.
        if let Some(row) = inner.users.iter_mut().find(|row| row.id == user) {
            row.last_team_id = Some(team);
        }
        Ok(true)
    }
}

// ─────────────────────────────── tenancy ───────────────────────────────

#[async_trait::async_trait]
impl super::TenantStore for MemoryStore {
    async fn team(&self, team: TeamId) -> Result<looptake_db::teams::Team> {
        let inner = self.inner.lock();
        inner
            .teams
            .iter()
            .find(|row| row.id == team && row.deleted_at.is_none())
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn rename_team(
        &self,
        team: TeamId,
        name: &str,
        slug: &str,
    ) -> Result<looptake_db::teams::Team> {
        let mut inner = self.inner.lock();
        let Some(row) = inner.teams.iter_mut().find(|row| row.id == team) else {
            return missing();
        };
        name.clone_into(&mut row.name);
        slug.clone_into(&mut row.slug);
        Ok(row.clone())
    }

    async fn members(
        &self,
        team: TeamId,
    ) -> Result<
        Vec<(
            looptake_db::teams::members::TeamMember,
            Option<looptake_db::users::User>,
        )>,
    > {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .members
            .iter()
            .filter(|row| row.team_id == team)
            .map(|member| {
                let user = inner
                    .users
                    .iter()
                    .find(|user| user.id == member.user_id)
                    .cloned();
                (member.clone(), user)
            })
            .collect();
        // Oldest first: the owner who created the team is the first row on the screen, which is
        // the order a person expects a membership list in.
        rows.sort_by_key(|(member, _)| member.created_at);
        Ok(rows)
    }

    async fn membership(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<Option<looptake_db::teams::members::TeamMember>> {
        let inner = self.inner.lock();
        Ok(inner
            .members
            .iter()
            .find(|row| row.team_id == team && row.user_id == user)
            .cloned())
    }

    async fn accept_membership(
        &self,
        team: TeamId,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        let mut inner = self.inner.lock();
        // `where user_id = $1 and accepted_at is null`, inside the team's own scope. The second
        // predicate is what makes it idempotent, and a double without it would move the join date
        // every time somebody switched back into a team they already belonged to.
        let Some(row) = inner
            .members
            .iter_mut()
            .find(|row| row.team_id == team && row.user_id == user && row.accepted_at.is_none())
        else {
            return Ok(false);
        };
        row.accepted_at = Some(at);
        Ok(true)
    }

    async fn add_member(
        &self,
        team: TeamId,
        id: Uuid,
        user: UserId,
        role: looptake_db::teams::members::Role,
        invited_by: Option<UserId>,
        invited_at: DateTime<Utc>,
    ) -> Result<looptake_db::teams::members::TeamMember> {
        let mut inner = self.inner.lock();
        if inner
            .members
            .iter()
            .any(|row| row.team_id == team && row.user_id == user)
        {
            return Err(DbError::Conflict {
                constraint: "team_members_unique".to_owned(),
            });
        }
        let member = looptake_db::teams::members::TeamMember {
            id,
            team_id: team,
            user_id: user,
            role,
            invited_by,
            invited_at: Some(invited_at),
            // An invitation is outstanding until the person signs in, which is what the dashboard
            // renders as `invited` rather than `active`.
            accepted_at: None,
            workspace_ids: None,
            created_at: invited_at,
        };
        inner.members.push(member.clone());
        Ok(member)
    }

    async fn set_member_role(
        &self,
        team: TeamId,
        user: UserId,
        role: looptake_db::teams::members::Role,
    ) -> Result<looptake_db::teams::members::TeamMember> {
        let mut inner = self.inner.lock();
        let Some(member) = inner
            .members
            .iter_mut()
            .find(|row| row.team_id == team && row.user_id == user)
        else {
            return missing();
        };
        member.role = role;
        Ok(member.clone())
    }

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<()> {
        let mut inner = self.inner.lock();
        let before = inner.members.len();
        inner
            .members
            .retain(|row| !(row.team_id == team && row.user_id == user));
        if inner.members.len() == before {
            return missing();
        }
        Ok(())
    }

    async fn owner_count(&self, team: TeamId) -> Result<i64> {
        let inner = self.inner.lock();
        let count = inner
            .members
            .iter()
            .filter(|row| {
                row.team_id == team && row.role == looptake_db::teams::members::Role::Owner
            })
            .count();
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// Archived rows included, as `SELECT_ALL` returns them, so an archived workspace can be listed
    /// and restored.
    async fn workspaces(&self, team: TeamId) -> Result<Vec<looptake_db::workspaces::Workspace>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .workspaces
            .iter()
            .filter(|row| row.team_id == team)
            .cloned()
            .collect();
        // Live before archived, then the default, then oldest first — `SELECT_ALL`'s
        // `archived_at nulls first, is_default desc, created_at`, which is what the switcher
        // renders. A `bool` sorts false before true, so "is archived" ascending is "live first".
        rows.sort_by(|a, b| {
            a.archived_at
                .is_some()
                .cmp(&b.archived_at.is_some())
                .then(b.is_default.cmp(&a.is_default))
                .then(a.created_at.cmp(&b.created_at))
        });
        Ok(rows)
    }

    async fn workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let inner = self.inner.lock();
        inner
            .workspaces
            .iter()
            .find(|row| row.id == id && row.team_id == team)
            .cloned()
            .ok_or(DbError::NotFound)
    }

    /// `SELECT_DEFAULT` exactly: `where is_default and archived_at is null`, and `None` otherwise.
    ///
    /// No fallback to the oldest workspace: `ARCHIVE` clears `is_default`, so "no default" is a
    /// real answer. The API then answers `invalid_input` naming `workspaceId` (see
    /// `crate::routes::common::workspace`).
    async fn default_workspace(
        &self,
        team: TeamId,
    ) -> Result<Option<looptake_db::workspaces::Workspace>> {
        let inner = self.inner.lock();
        Ok(inner
            .workspaces
            .iter()
            .find(|row| row.team_id == team && row.is_default && row.archived_at.is_none())
            .cloned())
    }

    async fn create_workspace(
        &self,
        team: TeamId,
        new: looptake_db::workspaces::NewWorkspace,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if new.is_default {
            // `looptake_db::workspaces::create` runs `CLEAR_DEFAULT` before the insert, because
            // `0007`'s partial unique index on `(team_id) where is_default` would refuse a second
            // default.
            for row in &mut inner.workspaces {
                if row.team_id == team && row.id != new.id {
                    row.is_default = false;
                }
            }
        }
        // `0007`'s `workspaces_slug_key` is `unique (team_id, lower(slug))`. The insert refuses
        // first, as the index does.
        if inner
            .workspaces
            .iter()
            .any(|row| row.team_id == team && row.slug.eq_ignore_ascii_case(&new.slug))
        {
            return Err(DbError::Conflict {
                constraint: "workspaces_slug_key".to_owned(),
            });
        }
        let workspace = looptake_db::workspaces::Workspace {
            id: new.id,
            team_id: team,
            name: new.name,
            slug: new.slug,
            website_url: new.website_url,
            logo_url: None,
            timezone: new.timezone,
            is_default: new.is_default,
            approval_required: false,
            archived_at: None,
            created_at: now,
            updated_at: now,
        };
        inner.workspaces.push(workspace.clone());
        Ok(workspace)
    }

    /// Live workspaces only, as `COUNT_ACTIVE` counts them: archiving frees the plan slot.
    async fn count_workspaces(&self, team: TeamId) -> Result<i64> {
        let inner = self.inner.lock();
        let count = inner
            .workspaces
            .iter()
            .filter(|row| row.team_id == team && row.archived_at.is_none())
            .count();
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    async fn workspace_by_slug(
        &self,
        team: TeamId,
        slug: &str,
    ) -> Result<Option<looptake_db::workspaces::Workspace>> {
        let inner = self.inner.lock();
        // `lower(slug) = lower($1)`, which is how `workspaces_slug_key` is built. A double that
        // compared case-sensitively would report a handle free that the index refuses.
        Ok(inner
            .workspaces
            .iter()
            .find(|row| row.team_id == team && row.slug.eq_ignore_ascii_case(slug))
            .cloned())
    }

    async fn update_workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
        patch: looptake_db::workspaces::WorkspacePatch,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut inner = self.inner.lock();
        if !inner
            .workspaces
            .iter()
            .any(|row| row.id == id && row.team_id == team)
        {
            return missing();
        }
        // The same index the insert refuses on. The handler pre-checks with `workspace_by_slug` for
        // a better message, but this is what decides.
        if let Some(slug) = patch.slug.as_deref()
            && inner.workspaces.iter().any(|row| {
                row.team_id == team && row.id != id && row.slug.eq_ignore_ascii_case(slug)
            })
        {
            return Err(DbError::Conflict {
                constraint: "workspaces_slug_key".to_owned(),
            });
        }
        let Some(row) = inner
            .workspaces
            .iter_mut()
            .find(|row| row.id == id && row.team_id == team)
        else {
            return missing();
        };
        // `UPDATE_WORKSPACE`'s shape: `coalesce($n, column)` for the three non-null fields, and a
        // "was this mentioned" flag beside the value for the two nullable ones. Written per field
        // on purpose.
        if let Some(name) = patch.name {
            row.name = name;
        }
        if let Some(slug) = patch.slug {
            row.slug = slug;
        }
        if let Some(website_url) = patch.website_url {
            row.website_url = website_url;
        }
        if let Some(logo_url) = patch.logo_url {
            row.logo_url = logo_url;
        }
        if let Some(timezone) = patch.timezone {
            row.timezone = timezone;
        }
        Ok(row.clone())
    }

    async fn set_workspace_approval(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        required: bool,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .workspaces
            .iter_mut()
            .find(|row| row.id == workspace && row.team_id == team && row.archived_at.is_none())
        else {
            return missing();
        };
        row.approval_required = required;
        row.updated_at = now;
        Ok(row.clone())
    }

    /// `ARCHIVE`: stamps `archived_at`, gives up the default flag, and touches nothing else.
    ///
    /// `archived_at is null` in the statement's `where` is why a second archive is `NotFound`
    /// rather than a silent re-stamp that moves the date.
    async fn archive_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .workspaces
            .iter_mut()
            .find(|row| row.id == workspace && row.team_id == team && row.archived_at.is_none())
        else {
            return missing();
        };
        row.archived_at = Some(at);
        // The half that makes "this team has no default" reachable. `find_default` reads
        // `is_default and archived_at is null`, so leaving the flag on would leave the slot filled
        // by a workspace nothing can publish to.
        row.is_default = false;
        row.updated_at = at;
        Ok(row.clone())
    }

    /// `RESTORE`: clears `archived_at`, and deliberately does not hand back the default flag.
    async fn restore_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .workspaces
            .iter_mut()
            .find(|row| row.id == workspace && row.team_id == team && row.archived_at.is_some())
        else {
            return missing();
        };
        row.archived_at = None;
        row.updated_at = now;
        Ok(row.clone())
    }

    /// `CLEAR_DEFAULT` then `SET_DEFAULT`, in that order and with the same refusal.
    ///
    /// A miss must leave the old default standing. Postgres rolls the clear back; this store has no
    /// transaction, so it finds the target row before it changes anything.
    async fn set_default_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner
            .workspaces
            .iter()
            .any(|row| row.id == workspace && row.team_id == team && row.archived_at.is_none())
        {
            return missing();
        }
        for row in &mut inner.workspaces {
            if row.team_id == team {
                let wanted = row.id == workspace;
                if row.is_default != wanted {
                    row.is_default = wanted;
                    row.updated_at = now;
                }
            }
        }
        inner
            .workspaces
            .iter()
            .find(|row| row.id == workspace && row.team_id == team)
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn withheld_by_archiving(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<super::WithheldWork> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let scheduled_posts = inner
            .posts
            .iter()
            .filter(|row| {
                row.workspace_id == workspace && row.status == looptake_core::PostStatus::Scheduled
            })
            .count();
        let launched_automations = inner
            .automations
            .iter()
            .filter(|row| {
                row.workspace_id == workspace
                    && row.status == looptake_core::AutomationStatus::Launched
            })
            .count();
        Ok(super::WithheldWork {
            scheduled_posts: i64::try_from(scheduled_posts).unwrap_or(i64::MAX),
            launched_automations: i64::try_from(launched_automations).unwrap_or(i64::MAX),
        })
    }

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<looptake_db::brand::StoredBrandContext>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        Ok(inner
            .brand
            .iter()
            .find(|(id, _)| *id == workspace)
            .map(|(_, context)| context.clone()))
    }

    async fn delete_brand_context(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool> {
        let mut inner = self.inner.lock();
        // The same order Postgres takes: the workspace first, so another tenant's id is a
        // not-found rather than "there was no context".
        if !inner.owns(team, workspace) {
            return missing();
        }
        let before = inner.brand.len();
        inner.brand.retain(|(id, _)| *id != workspace);
        Ok(inner.brand.len() != before)
    }

    async fn audit(
        &self,
        team: TeamId,
        filter: &super::AuditFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::audit::AuditEntry>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .audit
            .iter()
            .filter(|(owner, _)| *owner == team)
            .map(|(_, entry)| entry)
            // Every predicate below is `looptake_db::audit::SELECT_ENTRIES`, clause for clause. A
            // null bind there matches every row, which is what `is_none_or` says here.
            .filter(|entry| {
                filter
                    .action
                    .as_deref()
                    .is_none_or(|wanted| entry.action == wanted)
            })
            .filter(|entry| {
                filter
                    .actor_id
                    .is_none_or(|who| entry.actor_id == Some(who))
            })
            // Half-open, matching `created_at >= $3 and created_at < $4`. Closing the upper bound
            // here would make two adjacent windows both return a row that lands exactly on the
            // boundary, which in an audit log reads as a duplicated event.
            .filter(|entry| filter.from.is_none_or(|from| entry.created_at >= from))
            .filter(|entry| filter.to.is_none_or(|to| entry.created_at < to))
            .cloned()
            .collect();
        // `created_at desc, id desc`: a batch writes several entries in the same instant, and
        // without the `id` tiebreak page boundaries could repeat or skip an entry.
        rows.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        Ok(page_of(&rows, page))
    }

    async fn audit_for_target(
        &self,
        team: TeamId,
        target_type: &str,
        target_id: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::audit::AuditEntry>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .audit
            .iter()
            .filter(|(owner, _)| *owner == team)
            .map(|(_, entry)| entry)
            .filter(|entry| {
                entry.target_type.as_deref() == Some(target_type)
                    && entry.target_id == Some(target_id)
            })
            .cloned()
            .collect();
        rows.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        // The same clamp the statement applies, and applied for the same reason: a caller asking
        // for zero rows means the caller has a bug, and answering it with an empty history is the
        // one answer that looks like "nothing ever happened to this".
        rows.truncate(usize::try_from(limit.clamp(1, 500)).unwrap_or(500));
        Ok(rows)
    }
}

// ─────────────────────────────── catalogue ───────────────────────────────

#[async_trait::async_trait]
impl super::CatalogStore for MemoryStore {
    async fn accounts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<AccountStatus>,
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .accounts
            .iter()
            .filter(|row| row.workspace_id == workspace)
            .filter(|row| status.is_none_or(|wanted| row.status == wanted))
            .cloned()
            .collect();
        // `order by vicevox_platform, handle`, as `looptake_db::accounts::list`.
        rows.sort_by(|a, b| {
            (a.vicevox_platform.as_str(), a.handle.as_str())
                .cmp(&(b.vicevox_platform.as_str(), b.handle.as_str()))
        });
        Ok(rows)
    }

    async fn accounts_by_id(
        &self,
        team: TeamId,
        ids: &[AccountId],
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>> {
        let inner = self.inner.lock();
        Ok(inner
            .accounts
            .iter()
            .filter(|row| ids.contains(&row.id) && inner.owns(team, row.workspace_id))
            .cloned()
            .collect())
    }

    async fn connect_account(
        &self,
        team: TeamId,
        new: looptake_db::accounts::NewAccount,
        cap: looptake_core::Quota,
    ) -> Result<looptake_db::accounts::SocialAccount> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        // `looptake_db::accounts::connect` refuses this before the upsert. No constraint can,
        // because `influencer_id` is nullable for brand-owned rows.
        if new.owner_type.requires_influencer() && new.influencer_id.is_none() {
            return Err(DbError::InvalidRow {
                detail: "an influencer-owned account must name its influencer".to_owned(),
            });
        }

        // The plan's connected-account cap, as in `looptake_db::accounts::connect`:
        //   * `Unlimited` asks nothing.
        //   * A connect that only refreshes a live connection is exempt, so a team at its cap can
        //     still replace a key. Reviving an expired or revoked row takes a slot.
        //   * `>=`, not `>`: a team over its cap after a downgrade keeps its accounts but cannot
        //     add one.
        let same_account = |row: &looptake_db::accounts::SocialAccount| {
            row.workspace_id == new.workspace_id && row.remote_account_id == new.remote_account_id
        };
        let live = inner
            .accounts
            .iter()
            .position(|row| same_account(row) && row.status == AccountStatus::Connected);
        if let Some(limit) = cap.limit()
            && live.is_none()
        {
            let held = inner.connected_in_team(team);
            if held >= i64::from(limit) {
                return Err(DbError::QuotaExhausted { metric: "accounts" });
            }
        }

        // The live row, else `REVIVE_ACCOUNT`'s newest expired or revoked row of this remote
        // account (`order by connected_at desc, id`), else a new row.
        let existing = live.or_else(|| {
            inner
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, row)| same_account(row))
                .max_by(|(_, a), (_, b)| {
                    a.connected_at
                        .cmp(&b.connected_at)
                        .then_with(|| b.id.as_uuid().cmp(&a.id.as_uuid()))
                })
                .map(|(index, _)| index)
        });
        if let Some(index) = existing {
            // Exactly the `do update` set list, `owner_type` and `influencer_id` included, and the
            // status a revive sets.
            let existing = &mut inner.accounts[index];
            existing.status = AccountStatus::Connected;
            existing.handle = new.handle;
            existing.vicevox_platform = new.vicevox_platform;
            existing.display_name = new.display_name;
            existing.avatar_url = new.avatar_url;
            existing.owner_type = new.owner_type;
            existing.influencer_id = new.influencer_id;
            existing.connected_at = new.connected_at;
            existing.last_error = None;
            existing.updated_at = now;
            return Ok(existing.clone());
        }
        let account = looptake_db::accounts::SocialAccount {
            id: new.id,
            workspace_id: new.workspace_id,
            vicevox_platform: new.vicevox_platform,
            remote_account_id: new.remote_account_id,
            handle: new.handle,
            display_name: new.display_name,
            avatar_url: new.avatar_url,
            owner_type: new.owner_type,
            influencer_id: new.influencer_id,
            status: AccountStatus::Connected,
            connected_at: new.connected_at,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        inner.accounts.push(account.clone());
        Ok(account)
    }

    /// `DISCONNECT` over the map. `social_accounts` keeps the row.
    async fn revoke_account(&self, team: TeamId, id: AccountId) -> Result<()> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .accounts
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        inner.accounts[index].status = AccountStatus::Revoked;
        inner.accounts[index].last_error = None;
        inner.accounts[index].updated_at = now;
        Ok(())
    }

    async fn count_connected(&self, team: TeamId) -> Result<i64> {
        Ok(self.inner.lock().connected_in_team(team))
    }

    async fn assets(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: AssetFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::assets::Asset>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .assets
            .iter()
            .filter(|row| row.workspace_id == workspace)
            .filter(|row| filter.kind.is_none_or(|wanted| row.kind == wanted))
            .filter(|row| {
                filter
                    .category
                    .as_deref()
                    .is_none_or(|wanted| row.category.as_deref() == Some(wanted))
            })
            .filter(|row| {
                filter
                    .turbo_enabled
                    .is_none_or(|wanted| row.turbo_enabled == wanted)
            })
            .filter(|row| filter.source.is_none_or(|wanted| row.source == wanted))
            .filter(|row| filter.liked.is_none_or(|wanted| row.liked == wanted))
            .filter(|row| {
                // `ilike '%words%'` on the name or the category, with the wildcards taken literally.
                filter.search.as_deref().is_none_or(|words| {
                    let words = words.to_lowercase();
                    row.name.to_lowercase().contains(&words)
                        || row
                            .category
                            .as_deref()
                            .is_some_and(|category| category.to_lowercase().contains(&words))
                })
            })
            .filter(|row| filter.from.is_none_or(|from| row.created_at >= from))
            .filter(|row| filter.to.is_none_or(|to| row.created_at < to))
            .cloned()
            .collect();
        // `assets::SELECT_ASSETS` is `order by created_at desc, id desc`. The tiebreak is copied
        // here rather than left to `sort_by_key`'s stability, because a stable sort ties by
        // *insertion order*, which is a key Postgres does not have and cannot agree with.
        rows.sort_by_key(|row| Reverse((row.created_at, row.id)));
        Ok(page_of(&rows, page))
    }

    async fn create_asset(
        &self,
        team: TeamId,
        new: looptake_db::assets::NewAsset,
    ) -> Result<looptake_db::assets::Asset> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        let asset = looptake_db::assets::Asset {
            id: new.id,
            workspace_id: new.workspace_id,
            kind: new.kind,
            category: new.category,
            name: new.name,
            url: new.url,
            url_expires_at: new.url_expires_at,
            storage_key: new.storage_key,
            bytes: new.bytes,
            width: new.width,
            height: new.height,
            duration_ms: new.duration_ms,
            checksum: new.checksum,
            turbo_enabled: new.turbo_enabled,
            source: new.source,
            liked: false,
            lab_item_id: None,
            created_at: now,
            updated_at: now,
        };
        if inner.assets.iter().any(|row| row.id == asset.id) {
            // The primary key: a second insert with one id is the unique violation Postgres raises.
            return Err(looptake_db::DbError::Conflict {
                constraint: "assets_pkey".to_owned(),
            });
        }
        inner.assets.push(asset.clone());
        Ok(asset)
    }

    async fn refresh_asset_url(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        url: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner.asset_index(team, id) else {
            // `refresh_url` answers `false` for a row that is not there and does not raise, because
            // the caller is a listing that has already decided what to show.
            return Ok(());
        };
        // The statement's two guards: `REFRESH_URL` is `where storage_key is not null and
        // url_expires_at is not null`, so a customer's own URL is never replaced with a signed one.
        let row = &mut inner.assets[index];
        if row.storage_key.is_none() || row.url_expires_at.is_none() {
            return Ok(());
        }
        url.clone_into(&mut row.url);
        row.url_expires_at = Some(expires_at);
        row.updated_at = now;
        Ok(())
    }

    async fn update_asset(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        edit: &super::AssetEdit,
    ) -> Result<looptake_db::assets::Asset> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner.asset_index(team, id) else {
            return missing();
        };
        let row = &mut inner.assets[index];
        if edit.touches_label() {
            // Merge, not replace: `RENAME_ASSET` writes both columns and the half the request did
            // not mention is read off the row, so a `PATCH` carrying only a name leaves the
            // category alone.
            if let Some(name) = edit.name.clone() {
                row.name = name;
            }
            if let Some(category) = edit.category.clone() {
                row.category = category;
            }
        }
        if let Some(enabled) = edit.turbo_enabled {
            row.turbo_enabled = enabled;
        }
        if let Some(liked) = edit.liked {
            row.liked = liked;
        }
        let row = row.clone();
        // `LIKE_LAB_TAKE`: a Lab copy's mark goes back to its take.
        if let (Some(liked), Some(item)) = (edit.liked, row.lab_item_id)
            && let Some((_, take)) = inner.lab_items.iter_mut().find(|(_, take)| take.id == item)
        {
            take.liked = liked;
        }
        let row = &mut inner.assets[index];
        // `looptake_attach_updated_at('assets')` moves this on any update, and only on one: an edit
        // that changed nothing must not move the timestamp either, which is why this sits under the
        // same emptiness test the handler refuses on.
        if !edit.is_empty() {
            row.updated_at = now;
        }
        Ok(row.clone())
    }

    async fn asset(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
    ) -> Result<looptake_db::assets::Asset> {
        let inner = self.inner.lock();
        match inner.asset_index(team, id) {
            Some(index) => Ok(inner.assets[index].clone()),
            None => missing(),
        }
    }

    async fn delete_asset(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
    ) -> Result<super::DeletedAsset> {
        let mut inner = self.inner.lock();
        let Some(index) = inner.asset_index(team, id) else {
            return missing();
        };
        let row = inner.assets.remove(index);
        Ok(super::DeletedAsset {
            workspace_id: row.workspace_id,
            storage_key: row.storage_key,
        })
    }

    async fn influencers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        niche: Option<&str>,
        search: Option<&str>,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::Influencer>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let needle = search.map(str::to_lowercase);
        let mut rows: Vec<_> = inner
            .influencers
            .iter()
            .filter(|row| row.workspace_id == workspace)
            .filter(|row| niche.is_none_or(|wanted| row.niche.as_deref() == Some(wanted)))
            .filter(|row| {
                needle.as_deref().is_none_or(|wanted| {
                    row.name.to_lowercase().contains(wanted)
                        || row
                            .description
                            .as_deref()
                            .is_some_and(|text| text.to_lowercase().contains(wanted))
                        || row
                            .tags
                            .iter()
                            .any(|tag| tag.to_lowercase().contains(wanted))
                })
            })
            .cloned()
            .collect();
        // `influencers::SELECT_INFLUENCERS` is `order by created_at desc, id desc`.
        rows.sort_by_key(|row| Reverse((row.created_at, row.id)));
        Ok(page_of(&rows, page))
    }

    async fn influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
    ) -> Result<looptake_db::influencers::Influencer> {
        let inner = self.inner.lock();
        inner
            .influencers
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn create_influencer(
        &self,
        team: TeamId,
        reservation: InfluencerReservation,
    ) -> Result<looptake_db::influencers::Influencer> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, reservation.influencer.workspace_id) {
            return missing();
        }
        // The cap, in the same operation as the insert, so count-then-insert is atomic.
        //
        // It runs before the debit here and after it in Postgres (where the debit takes the row
        // lock and a refusal rolls it back). The mutex makes the two equivalent.
        if let Some(limit) = reservation.cap.limit() {
            let held = inner
                .influencers
                .iter()
                .filter(|row| row.workspace_id == reservation.influencer.workspace_id)
                .count();
            if held >= limit as usize {
                return Err(DbError::QuotaExhausted {
                    metric: "influencers",
                });
            }
        }

        // The debit, and its failure returns before anything is written: no row, no job, no charge.
        inner.reserve(
            team,
            &reservation.reservation,
            reservation.influencer.workspace_id,
            None,
            now,
        )?;

        let new = reservation.influencer;
        let influencer = looptake_db::influencers::Influencer {
            id: new.id,
            workspace_id: new.workspace_id,
            name: new.name,
            image_url: new.image_url,
            description: new.description,
            niche: new.niche,
            gender: new.gender,
            age: new.age,
            ethnicity: new.ethnicity,
            tags: new.tags,
            voice_id: new.voice_id,
            status: VideoStatus::Queued,
            consent_status: Some(new.consent_status),
            usage_micros: new.usage_micros,
            preview_video_url: None,
            refunded_at: None,
            provider: None,
            provider_job_id: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        // The same rules the statements enforce, so the double does not accept what Postgres
        // refuses.
        if let Some(consent) = reservation.consent {
            let record = inner.record_consent(team, consent, now)?;
            // Not an assertion about the caller so much as about this fake: the create path and
            // the consent path have to leave the influencer in the same state, and they are two
            // pieces of code.
            debug_assert_eq!(
                record.action.resulting_status(),
                new.consent_status,
                "the attestation and the row disagree about where consent stands"
            );
        }
        inner.influencers.push(influencer.clone());
        inner.record_audit(team, reservation.audit, now);
        inner.queue(team, reservation.job, now);
        Ok(influencer)
    }

    async fn delete_influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::Deleted> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(position) = inner
            .influencers
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            // Another tenant's id is a not-found here for the same reason it is one in Postgres:
            // there the delete simply matches no row, because row-level security has already
            // narrowed the table.
            return missing();
        };

        // The cascades `0010` and `0030` declare, performed by hand because a `Vec` has none. Both
        // are counted before they are drained, which is the same ordering `influencers::delete`
        // uses and for the same reason: after the cascade there is nothing left to count.
        let videos = i64::try_from(
            inner
                .videos
                .iter()
                .filter(|row| row.influencer_id == id)
                .count(),
        )
        .unwrap_or(i64::MAX);
        let consent_records = i64::try_from(
            inner
                .consents
                .iter()
                .filter(|(_, record)| record.target == ConsentTarget::Influencer(id))
                .count(),
        )
        .unwrap_or(i64::MAX);
        // Not a cascade, but counted: `0014:38` nulls the pointer instead of taking the row. Taken
        // before the null-out below, as `influencers::delete` does.
        let posts_unlinked = i64::try_from(
            inner
                .posts
                .iter()
                .filter(|row| row.influencer_id == Some(id))
                .count(),
        )
        .unwrap_or(i64::MAX);
        inner.videos.retain(|row| row.influencer_id != id);
        inner
            .consents
            .retain(|(_, record)| record.target != ConsentTarget::Influencer(id));

        // The other cascade, which removes nothing. `0012` (generations), `0013` (studio_renders),
        // `0014` (posts) and `0015` (automations) declare `influencer_id ... on delete set null`,
        // so each row keeps itself and loses its pointer. `content` has no `influencer_id` column.
        // These pointers are serialised and filtered on, so they must be nulled here as in
        // Postgres.
        for row in &mut inner.posts {
            if row.influencer_id == Some(id) {
                row.influencer_id = None;
            }
        }
        for row in &mut inner.generations {
            if row.influencer_id == Some(id) {
                row.influencer_id = None;
            }
        }
        for row in &mut inner.studio {
            if row.influencer_id == Some(id) {
                row.influencer_id = None;
            }
        }
        for row in &mut inner.automations {
            if row.influencer_id == Some(id) {
                row.influencer_id = None;
            }
        }

        // `owner_type` is deliberately not rewritten, as in Postgres: the post was published as a
        // presenter, and there is no presenter left (see `OwnerType::requires_influencer`).
        //
        // Social accounts keep their `influencer_id`: `social_accounts.influencer_id` in `0009` has
        // no foreign key, so Postgres does not clear it either. Production only connects
        // brand-owned accounts.
        inner.influencers.remove(position);
        inner.record_audit(
            team,
            super::deletion_metadata(
                audit,
                looptake_db::influencers::Deleted {
                    videos,
                    consent_records,
                    posts_unlinked,
                },
            ),
            now,
        );

        Ok(looptake_db::influencers::Deleted {
            videos,
            consent_records,
            posts_unlinked,
        })
    }

    async fn record_consent(
        &self,
        team: TeamId,
        record: looptake_db::influencers::consent::NewConsentRecord,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::consent::ConsentRecord> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.has_likeness(team, record.target) {
            return missing();
        }
        let status = record.action.resulting_status();
        let target = record.target;
        let written = inner.record_consent(team, record, now)?;
        // The status moves with the record, in one place, because the two facts must not be able
        // to disagree: a history entry with no status change is a withdrawal that stops nothing.
        inner.set_likeness_status(target, status, now);
        inner.record_audit(team, audit, now);
        Ok(written)
    }

    async fn consent_history(
        &self,
        team: TeamId,
        target: ConsentTarget,
    ) -> Result<Vec<looptake_db::influencers::consent::ConsentRecord>> {
        let inner = self.inner.lock();
        if !inner.has_likeness(team, target) {
            return missing();
        }
        // Newest first, like the statement. A fake whose order differs from production is a fake
        // that hides the bug where a reader takes `data[0]` as the current decision.
        let mut rows: Vec<_> = inner
            .consents
            .iter()
            .filter(|(owner, record)| *owner == team && record.target == target)
            .map(|(_, record)| record.clone())
            .collect();
        rows.reverse();
        Ok(rows)
    }

    async fn influencer_videos(
        &self,
        team: TeamId,
        influencer: InfluencerId,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::InfluencerVideo>> {
        let inner = self.inner.lock();
        if !inner
            .influencers
            .iter()
            .any(|row| row.id == influencer && inner.owns(team, row.workspace_id))
        {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .videos
            .iter()
            .filter(|row| row.influencer_id == influencer)
            .cloned()
            .collect();
        // `influencers::SELECT_VIDEOS` is `order by created_at desc, id desc`.
        rows.sort_by_key(|row| Reverse((row.created_at, row.id)));
        Ok(page_of(&rows, page))
    }

    async fn video(
        &self,
        team: TeamId,
        id: VideoId,
    ) -> Result<looptake_db::influencers::InfluencerVideo> {
        let inner = self.inner.lock();
        inner
            .videos
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn create_video(
        &self,
        team: TeamId,
        reservation: VideoReservation,
    ) -> Result<looptake_db::influencers::InfluencerVideo> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.influencers.iter().any(|row| {
            row.id == reservation.video.influencer_id && inner.owns(team, row.workspace_id)
        }) {
            return missing();
        }
        inner.reserve(
            team,
            &reservation.reservation,
            reservation.video.workspace_id,
            None,
            now,
        )?;

        let new = reservation.video;
        let video = looptake_db::influencers::InfluencerVideo {
            id: new.id,
            workspace_id: new.workspace_id,
            influencer_id: new.influencer_id,
            script: new.script,
            language: new.language,
            duration_s: new.duration_s,
            mode: new.mode,
            status: VideoStatus::Queued,
            video_url: None,
            thumbnail_url: None,
            usage_micros: new.usage_micros,
            refunded_at: None,
            provider: None,
            provider_job_id: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        inner.videos.push(video.clone());
        inner.queue(team, reservation.job, now);
        Ok(video)
    }

    async fn trends(
        &self,
        platform: Option<Platform>,
        kind: Option<TrendKind>,
        page: Page,
    ) -> Result<Paginated<looptake_db::trends::Observation>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .trends
            .iter()
            .filter(|row| platform.is_none_or(|wanted| row.trend.platform == wanted))
            .filter(|row| kind.is_none_or(|wanted| row.trend.kind == wanted))
            .cloned()
            .collect();
        rows.sort_by_key(|row| Reverse(row.trend.observed_at));
        Ok(page_of(&rows, page))
    }
}

// ─────────────────────────────── content ───────────────────────────────

#[async_trait::async_trait]
impl super::ContentStore for MemoryStore {
    async fn create_generations(
        &self,
        team: TeamId,
        batch: Vec<looptake_db::generations::NewGeneration>,
    ) -> Result<Vec<looptake_db::generations::Generation>> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let mut created = Vec::with_capacity(batch.len());
        for new in batch {
            if !inner.owns(team, new.workspace_id) {
                return missing();
            }
            let generation = looptake_db::generations::Generation {
                id: new.id,
                workspace_id: new.workspace_id,
                format: new.format,
                caption: new.caption,
                post_caption: new.post_caption,
                hashtags: new.hashtags,
                why: new.why,
                angle: new.angle,
                deck: new.deck,
                status: GenerationStatus::Pending,
                automation_id: new.automation_id,
                influencer_id: new.influencer_id,
                remix_source_id: new.remix_source_id,
                score: new.score,
                review: new.review,
                content_id: None,
                created_at: now,
                updated_at: now,
            };
            inner.generations.push(generation.clone());
            created.push(generation);
        }
        Ok(created)
    }

    async fn generations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<GenerationStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::generations::Generation>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .generations
            .iter()
            .filter(|row| row.workspace_id == workspace)
            // Not a filter the caller can turn off. An automation holds hundreds of suggestions
            // that belong to its review queue, and `api-spec.ts` promises they are excluded here.
            .filter(|row| row.automation_id.is_none())
            .filter(|row| status.is_none_or(|wanted| row.status == wanted))
            .cloned()
            .collect();
        // `generations::SELECT_REVIEW_QUEUE` is `order by created_at desc, id desc`.
        rows.sort_by_key(|row| Reverse((row.created_at, row.id)));
        Ok(page_of(&rows, page))
    }

    async fn generation(
        &self,
        team: TeamId,
        id: GenerationId,
    ) -> Result<looptake_db::generations::Generation> {
        let inner = self.inner.lock();
        inner
            .generations
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn accept_generation(
        &self,
        team: TeamId,
        id: GenerationId,
        content_id: ContentId,
    ) -> Result<looptake_db::content::Content> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .generations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };

        // Accepting twice returns the first piece. `api-spec.ts` promises it, and a second content
        // row would be a second render and a second charge for one button press.
        if let Some(existing) = inner.generations[index].content_id
            && let Some(content) = inner
                .contents
                .iter()
                .find(|row| row.id == existing)
                .cloned()
        {
            return Ok(content);
        }

        // The brand-safety gate, as in `looptake_db::generations::accept`, and in the same order:
        // after the second-accept short-circuit, because an already-accepted row never reaches the
        // `update`.
        if let Some(finding) = inner.generations[index].withholding() {
            return Err(DbError::Withheld { rule: finding.rule });
        }

        let generation = inner.generations[index].clone();
        let content = looptake_db::content::Content {
            id: content_id,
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
        inner.generations[index].content_id = Some(content_id);
        inner.generations[index].status = GenerationStatus::Accepted;
        inner.generations[index].updated_at = now;
        inner.contents.push(content.clone());
        Ok(content)
    }

    async fn content(&self, team: TeamId, id: ContentId) -> Result<looptake_db::content::Content> {
        let inner = self.inner.lock();
        inner
            .contents
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn create_media_content(
        &self,
        team: TeamId,
        id: ContentId,
        workspace: WorkspaceId,
        format: looptake_core::Format,
    ) -> Result<looptake_db::content::Content> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let content = looptake_db::content::Content {
            id,
            workspace_id: workspace,
            generation_id: None,
            format,
            deck: None,
            // Pending, with nothing on it. The customer's URLs stay theirs until `media.ingest`
            // fetches them through the SSRF guard and writes our own object key.
            render_status: RenderStatus::Pending,
            output_url: None,
            media: Vec::new(),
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
        inner.contents.push(content.clone());
        Ok(content)
    }

    async fn start_studio(
        &self,
        team: TeamId,
        reservation: StudioReservation,
    ) -> Result<looptake_db::content::Content> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, reservation.workspace_id) {
            return missing();
        }
        inner.reserve(
            team,
            &reservation.reservation,
            reservation.workspace_id,
            None,
            now,
        )?;

        let content = looptake_db::content::Content {
            id: reservation.content_id,
            workspace_id: reservation.workspace_id,
            generation_id: None,
            format: reservation.format,
            deck: None,
            render_status: RenderStatus::Pending,
            media: Vec::new(),
            output_url: None,
            thumbnail_url: None,
            storage_key: None,
            duration_ms: None,
            content_hash: None,
            usage_micros: reservation.reservation.micros,
            refunded_at: None,
            rendered_at: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        let render = looptake_db::content::StudioRender {
            id: reservation.studio_id,
            workspace_id: reservation.workspace_id,
            content_id: Some(reservation.content_id),
            kind: reservation.kind,
            request: reservation.request,
            status: RenderStatus::Pending,
            provider: None,
            provider_job_id: None,
            usage_micros: reservation.reservation.micros,
            refunded_at: None,
            influencer_id: reservation.influencer_id,
            name: reservation.name,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        inner.contents.push(content.clone());
        inner.studio.push(render);
        inner.queue(team, reservation.job, now);
        Ok(content)
    }

    async fn start_creation(
        &self,
        team: TeamId,
        reservation: super::CreationReservation,
    ) -> Result<looptake_db::creations::Creation> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, reservation.creation.workspace_id) {
            return missing();
        }
        if let Some(spend) = &reservation.reservation {
            inner.reserve(team, spend, reservation.creation.workspace_id, None, now)?;
        }
        let row = looptake_db::creations::Creation::queued(&reservation.creation, now);
        inner.creations.push((team, row.clone()));
        inner.queue(team, reservation.job, now);
        Ok(row)
    }

    async fn creation(
        &self,
        team: TeamId,
        id: uuid::Uuid,
    ) -> Result<looptake_db::creations::Creation> {
        self.inner
            .lock()
            .creations
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row.clone())
            .map_or_else(missing, Ok)
    }

    async fn start_creations(
        &self,
        team: TeamId,
        reservations: Vec<super::CreationReservation>,
    ) -> Result<Vec<looptake_db::creations::Creation>> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if reservations
            .iter()
            .any(|r| !inner.owns(team, r.creation.workspace_id))
        {
            return missing();
        }
        // All or nothing, as the transaction is: a refusal leaves the meter as it was.
        let saved = inner.books.get(&team).cloned();
        for reservation in &reservations {
            if let Some(spend) = &reservation.reservation
                && let Err(error) =
                    inner.reserve(team, spend, reservation.creation.workspace_id, None, now)
            {
                inner.restore_book(team, saved);
                return Err(error);
            }
        }
        let mut rows = Vec::with_capacity(reservations.len());
        for reservation in reservations {
            let row = looptake_db::creations::Creation::queued(&reservation.creation, now);
            inner.creations.push((team, row.clone()));
            inner.queue(team, reservation.job, now);
            rows.push(row);
        }
        Ok(rows)
    }

    async fn creation_batch(
        &self,
        team: TeamId,
        batch: uuid::Uuid,
    ) -> Result<Vec<looptake_db::creations::Creation>> {
        Ok(self
            .inner
            .lock()
            .creations
            .iter()
            .filter(|(owner, row)| *owner == team && row.batch_id == Some(batch))
            .map(|(_, row)| row.clone())
            .collect())
    }
}

// ─────────────────────────────── schedule ───────────────────────────────

/// The render status a new post is displayed with, read off the content row it names.
///
/// One function, so the two creation paths cannot answer it differently.
fn mirrored_render_status(
    inner: &Inner,
    new: &looptake_db::posts::NewPost,
) -> Option<looptake_core::RenderStatus> {
    new.content_id
        .and_then(|id| inner.contents.iter().find(|row| row.id == id))
        .map(|row| row.render_status)
}

/// A `pending` content row, as `create_media_content` above makes one, without storing it.
///
/// Separate so [`MemoryStore::import_posts`] can build the whole file before committing any of it.
fn media_content(
    new: &looptake_db::content::NewContent,
    now: chrono::DateTime<chrono::Utc>,
) -> looptake_db::content::Content {
    looptake_db::content::Content {
        id: new.id,
        workspace_id: new.workspace_id,
        generation_id: new.generation_id,
        format: new.format,
        deck: new.deck.clone(),
        render_status: RenderStatus::Pending,
        output_url: None,
        media: Vec::new(),
        thumbnail_url: None,
        storage_key: None,
        duration_ms: None,
        content_hash: None,
        usage_micros: new.usage_micros,
        refunded_at: None,
        rendered_at: None,
        last_error: None,
        created_at: now,
        updated_at: now,
    }
}

/// One post and its targets, as this store would store them, without storing them.
///
/// Separated from the insert so that [`MemoryStore::import_posts`] can build a whole file before
/// committing any of it. Nothing here reads or writes `Inner`, which is what makes that possible.
fn built_post(
    new: looptake_db::posts::NewPost,
    sandbox: bool,
    now: chrono::DateTime<chrono::Utc>,
    mirrored: Option<looptake_core::RenderStatus>,
) -> looptake_db::posts::PostWithTargets {
    let render_status = super::initial_post_render_status(mirrored);

    // `create_in`'s derivation, called rather than copied: `looptake_db::posts::initial_status` is
    // the one place that answers.
    let status = looptake_db::posts::initial_status(new.held, new.schedule_kind);
    let targets: Vec<_> = new
        .targets
        .iter()
        .map(|target| looptake_db::posts::PostTarget {
            id: target.id,
            post_id: new.id,
            account_id: target.account_id,
            status,
            platform_post_id: None,
            post_url: None,
            last_error: None,
            copy: target.copy.clone(),
            views: 0,
            likes: 0,
            comments: 0,
            shares: 0,
            saves: 0,
            analytics_fetched_at: None,
            published_at: None,
        })
        .collect();

    let post = looptake_db::posts::Post {
        id: new.id,
        workspace_id: new.workspace_id,
        content_id: new.content_id,
        status,
        render_status,
        schedule_kind: new.schedule_kind,
        scheduled_time: new.scheduled_time,
        timezone: new.timezone,
        caption: new.caption,
        hashtags: new.hashtags,
        owner_type: new.owner_type,
        influencer_id: new.influencer_id,
        automation_id: new.automation_id,
        idempotency_key: new.idempotency_key,
        approval_status: new.approval_status,
        declarations: new.declarations,
        approval_batch_id: None,
        approval_decided_by: None,
        approval_decided_at: None,
        approval_note: None,
        // Carried from the request, exactly as the column is. A double that dropped this
        // would make every test's post look live and hide the defect `0035` exists for.
        sandbox,
        published_at: None,
        last_error: None,
        created_at: now,
        updated_at: now,
    };
    looptake_db::posts::PostWithTargets { post, targets }
}

#[async_trait::async_trait]
impl super::ScheduleStore for MemoryStore {
    async fn create_post(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        self.create_post_in(team, new, false).await
    }

    async fn create_post_in(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
        sandbox: bool,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        // Mirrored from the content row because `GET /posts` returns it on every item. The rule is
        // `super::initial_post_render_status`, which `PgStore` uses too.
        let mirrored = mirrored_render_status(&inner, &new);
        let row = built_post(new, sandbox, now, mirrored);
        inner.posts.push(row.post.clone());
        inner.targets.extend(row.targets.clone());
        Ok(row)
    }

    async fn import_posts(
        &self,
        team: TeamId,
        rows: Vec<super::ImportedPost>,
        sandbox: bool,
    ) -> Result<Vec<looptake_db::posts::PostWithTargets>> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        // Every row is built before any row is stored, this store's version of one transaction: a
        // workspace that is not the caller's on row 40 leaves nothing behind.
        let mut contents = Vec::with_capacity(rows.len());
        let mut built = Vec::with_capacity(rows.len());
        for mut row in rows {
            if !inner.owns(team, row.post.workspace_id) {
                return missing();
            }
            let content = media_content(&row.content, now);
            // From the row that was just built, not from the caller. See `ImportedPost`.
            row.post.content_id = Some(content.id);
            let mirrored = Some(content.render_status);
            contents.push(content);
            built.push(built_post(row.post, sandbox, now, mirrored));
        }
        inner.contents.extend(contents);
        for row in &built {
            inner.posts.push(row.post.clone());
            inner.targets.extend(row.targets.clone());
        }
        Ok(built)
    }

    async fn posts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: PostFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .posts
            .iter()
            .filter(|row| row.workspace_id == workspace)
            .filter(|row| filter.status.is_none_or(|wanted| row.status == wanted))
            // `ApprovalFilter::matches` rather than a second copy of the branch: the SQL and this
            // double have to agree that `none` is "nobody was asked" and not "not yet approved",
            // and a double that answered that its own way would pass a suite the server fails.
            .filter(|row| {
                filter
                    .approval
                    .is_none_or(|wanted| wanted.matches(row.approval_status))
            })
            .filter(|row| {
                filter
                    .automation_id
                    .is_none_or(|wanted| row.automation_id == Some(wanted))
            })
            // `= Some(wanted)`, never null-tolerant: `influencer_id = $6` in Postgres excludes
            // brand-owned posts and posts whose persona was deleted.
            .filter(|row| {
                filter
                    .influencer_id
                    .is_none_or(|wanted| row.influencer_id == Some(wanted))
            })
            // `Post::in_window`: `coalesce(scheduled_time, created_at)` on both bounds, both
            // inclusive, as `SELECT_POSTS` binds.
            .filter(|row| row.in_window(filter.from, filter.to))
            .cloned()
            .collect();
        // Newest scheduled time first, which is what a calendar sync reads.
        rows.sort_by_key(|row| Reverse((row.scheduled_time, row.created_at)));
        Ok(page_of(&rows, page))
    }

    async fn post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::PostWithTargets> {
        let inner = self.inner.lock();
        let Some(post) = inner
            .posts
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
        else {
            return missing();
        };
        let targets = inner
            .targets
            .iter()
            .filter(|row| row.post_id == id)
            .cloned()
            .collect();
        Ok(looptake_db::posts::PostWithTargets { post, targets })
    }

    async fn set_post_approval(
        &self,
        team: TeamId,
        id: PostId,
        from: looptake_core::ApprovalStatus,
        to: looptake_core::ApprovalStatus,
        decider: looptake_db::posts::Decider,
        at: DateTime<Utc>,
        note: looptake_db::posts::NoteUpdate,
    ) -> Result<looptake_db::posts::Post> {
        // The state machine runs here as well as in Postgres, because a permissive double is worse
        // than none: the whole suite would go green while `rejected -> approved` was legal, and the
        // first real reviewer to overturn a refusal would find out in production.
        from.transition_to(to)
            .map_err(|error| looptake_db::DbError::Core(error.into()))?;

        let mut inner = self.inner.lock();
        // Tenancy and the compare-and-set are one condition, as they are in Postgres: the policy
        // and the `where approval_status = $2` are clauses of the same statement, so "not yours"
        // and "somebody decided first" produce the same nothing.
        let owned = inner
            .posts
            .iter()
            .any(|row| row.id == id && inner.owns(team, row.workspace_id));
        if !owned {
            return missing();
        }
        let Some(post) = inner
            .posts
            .iter_mut()
            .find(|row| row.id == id && row.approval_status == Some(from))
        else {
            return missing();
        };
        // The same three-valued write `SET_APPROVAL` performs: `NoteUpdate::Keep` leaves the stored
        // note alone, so re-opening a refusal with nothing typed keeps its reason.
        let (decided_by, recorded, replace) = match &decider {
            looptake_db::posts::Decider::Member(user) => (
                Some(*user),
                note.text().map(str::to_owned),
                !matches!(note, looptake_db::posts::NoteUpdate::Keep),
            ),
            looptake_db::posts::Decider::External { label, .. } => (
                None,
                Some(match note.text().map(str::trim) {
                    Some(reason) if !reason.is_empty() => format!("{label}: {reason}"),
                    _ => label.clone(),
                }),
                true,
            ),
        };
        post.approval_status = Some(to);
        post.approval_decided_by = decided_by;
        post.approval_decided_at = Some(at);
        if replace {
            post.approval_note = recorded;
        }
        post.updated_at = at;
        Ok(post.clone())
    }

    async fn create_approval_batch(
        &self,
        team: TeamId,
        new: looptake_db::approvals::NewApprovalBatch,
        posts: Vec<PostId>,
    ) -> Result<(looptake_db::approvals::ApprovalBatch, Vec<PostId>)> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        if new.recipient_label.trim().is_empty() {
            return Err(looptake_db::DbError::InvalidRow {
                detail: "a review link must say who it is for".to_owned(),
            });
        }
        let batch = looptake_db::approvals::ApprovalBatch {
            id: new.id,
            workspace_id: new.workspace_id,
            created_by: new.created_by,
            recipient_label: new.recipient_label.trim().to_owned(),
            expires_at: new.expires_at,
            revoked_at: None,
            created_at: now,
        };

        // The same four conditions `ATTACH_TO_BATCH` applies: a decided post, one already with
        // another reviewer, or one from a sibling workspace must not join this link. RLS keys on
        // `team_id` only, so the workspace clause is explicit on both sides
        // (`the_attach_is_bounded_by_the_workspace` in `crates/db`).
        let mut attached = Vec::new();
        for row in &mut inner.posts {
            if posts.contains(&row.id)
                && row.workspace_id == new.workspace_id
                && row.approval_status == Some(looptake_core::ApprovalStatus::Pending)
                && row.approval_batch_id.is_none()
            {
                row.approval_batch_id = Some(batch.id);
                attached.push(row.id);
            }
        }
        inner
            .approval_batches
            .push((team, batch.clone(), new.secret));
        Ok((batch, attached))
    }

    async fn approval_batches(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<looptake_db::approvals::ApprovalBatch>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .approval_batches
            .iter()
            .filter(|(owner, batch, _)| *owner == team && batch.workspace_id == workspace)
            .map(|(_, batch, _)| batch.clone())
            .collect();
        // `order by created_at desc, id desc limit 100`, as the statement does. Links minted in one
        // transaction share `created_at` (`now()` is the transaction timestamp).
        rows.sort_by_key(|batch| (Reverse(batch.created_at), Reverse(batch.id)));
        rows.truncate(looptake_db::approvals::LIST_LIMIT);
        Ok(rows)
    }

    async fn approval_batch_post_counts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<(Uuid, i64)>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut counts: std::collections::BTreeMap<Uuid, i64> = std::collections::BTreeMap::new();
        for post in inner
            .posts
            .iter()
            .filter(|post| post.workspace_id == workspace)
        {
            // `where approval_batch_id is not null`, then `group by`. A batch with nothing attached
            // produces no row at all, exactly as the statement does — an explicit zero here would
            // be the double answering a question Postgres was never asked.
            if let Some(batch) = post.approval_batch_id {
                *counts.entry(batch).or_default() += 1;
            }
        }
        Ok(counts.into_iter().collect())
    }

    async fn revoke_approval_batch(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::approvals::ApprovalBatch> {
        let mut inner = self.inner.lock();
        let Some((_, batch, secret)) = inner
            .approval_batches
            .iter_mut()
            .find(|(owner, batch, _)| *owner == team && batch.id == id)
        else {
            return missing();
        };
        // Clearing the secret is what actually ends the link; the stamp is what the dashboard
        // reads. `coalesce` on the instant, so a second revoke does not move the answer to "when
        // did we cut this off".
        secret.clear();
        batch.revoked_at = Some(batch.revoked_at.unwrap_or(at));
        Ok(batch.clone())
    }

    async fn resolve_approval_batch(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::approvals::ResolvedBatch>> {
        let inner = self.inner.lock();
        Ok(inner
            .approval_batches
            .iter()
            // The same predicate `looptake_resolve_approval_batch` applies, including the non-null
            // secret: a revoked link whose row is still there must resolve to nothing here too.
            .find(|(_, batch, secret)| batch.id == id && batch.is_live(now) && !secret.is_empty())
            .map(
                |(team, batch, secret)| looptake_db::approvals::ResolvedBatch {
                    id: batch.id,
                    team_id: *team,
                    workspace_id: batch.workspace_id,
                    secret: secret.clone(),
                    recipient_label: batch.recipient_label.clone(),
                    expires_at: batch.expires_at,
                },
            ))
    }

    async fn posts_in_batch(
        &self,
        team: TeamId,
        batch: Uuid,
    ) -> Result<Vec<looptake_db::posts::Post>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .posts
            .iter()
            .filter(|row| {
                row.approval_batch_id == Some(batch) && inner.owns(team, row.workspace_id)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| (row.scheduled_time, row.id));
        Ok(rows)
    }

    async fn create_attribution_link(
        &self,
        team: TeamId,
        new: super::NewAttributionLink,
    ) -> Result<looptake_db::posts::links::AttributionLink> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        // The same rule the CHECK in `0021` enforces, checked here for the same reason it is
        // checked in `crates/db`: the short URL is shown to the customer before the row exists.
        if !looptake_db::posts::links::is_valid_slug(&new.slug) {
            return Err(DbError::InvalidRow {
                detail: format!(
                    "a short link slug must be {}",
                    looptake_db::posts::links::SLUG_PATTERN_DESCRIPTION
                ),
            });
        }
        // Globally unique, not per team: an anonymous visitor supplies no tenant, so the slug is
        // the entire lookup key and a collision across two teams is one link resolving to the
        // wrong customer's site.
        if inner.links.iter().any(|(_, row)| row.slug == new.slug) {
            return Err(DbError::Conflict {
                constraint: "attribution_links_slug_key".to_owned(),
            });
        }
        let link = looptake_db::posts::links::AttributionLink {
            id: new.id,
            workspace_id: new.workspace_id,
            post_id: new.post_id,
            slug: new.slug,
            target_url: new.target_url,
            utm_source: new.utm_source,
            utm_medium: new.utm_medium,
            utm_campaign: new.utm_campaign,
            utm_content: None,
            utm_term: None,
            clicks: 0,
            last_click_at: None,
            expires_at: None,
            created_at: now,
        };
        inner.links.push((team, link.clone()));
        Ok(link)
    }

    async fn attribution_links(
        &self,
        team: TeamId,
        post: PostId,
    ) -> Result<Vec<looptake_db::posts::links::AttributionLink>> {
        let inner = self.inner.lock();
        Ok(inner
            .links
            .iter()
            .filter(|(owner, row)| *owner == team && row.post_id == Some(post))
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn resolve_attribution_link(
        &self,
        slug: &str,
    ) -> Result<Option<looptake_db::posts::links::ResolvedLink>> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some((team, link)) = inner
            .links
            .iter_mut()
            .find(|(_, row)| row.slug == slug && row.expires_at.is_none_or(|at| at > now))
        else {
            return Ok(None);
        };
        // Folded into the resolve, exactly as `RESOLVE` does it: a separate update after a
        // successful select loses a click every time the process restarts mid-request.
        link.clicks += 1;
        link.last_click_at = Some(now);
        Ok(Some(looptake_db::posts::links::ResolvedLink {
            id: link.id,
            team_id: *team,
            workspace_id: link.workspace_id,
            post_id: link.post_id,
            target_url: link.target_url.clone(),
            utm_source: link.utm_source.clone(),
            utm_medium: link.utm_medium.clone(),
            utm_campaign: link.utm_campaign.clone(),
            utm_content: link.utm_content.clone(),
            utm_term: link.utm_term.clone(),
        }))
    }

    async fn cancel_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .posts
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `CANCEL_POST`'s predicate. `NotFound` when it matches no row; the handler turns that into
        // the `409` the contract publishes after reading the post. `draft` is cancellable.
        let current = inner.posts[index].status;
        if !current.has_not_started() {
            return missing();
        }
        // `NO_TARGET_HAS_STARTED`. The post row is not what says the publisher holds this post —
        // it reads `scheduled` for the whole upload — so the question is put to the target rows,
        // exactly as `CANCEL_POST` puts it.
        if inner
            .targets
            .iter()
            .any(|row| row.post_id == id && !row.status.has_not_started())
        {
            return missing();
        }
        inner.posts[index].status = current.transition_to(PostStatus::Cancelled)?;
        inner.posts[index].updated_at = now;
        // `CANCEL_POST_TARGETS`, in what production runs as the same transaction, so the targets
        // read `cancelled` too.
        for target in inner
            .targets
            .iter_mut()
            .filter(|row| row.post_id == id && row.status.has_not_started())
        {
            target.status = PostStatus::Cancelled;
        }
        Ok(inner.posts[index].clone())
    }

    async fn reschedule_post(
        &self,
        team: TeamId,
        id: PostId,
        at: DateTime<Utc>,
        timezone: Option<&str>,
    ) -> Result<looptake_db::posts::Post> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .posts
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `RESCHEDULE`'s predicate, and the safety property: a post the publisher claimed is
        // `publishing` and matches no row. `NotFound`, which the handler turns into a 409.
        let current = inner.posts[index].status;
        if !current.has_not_started() {
            return missing();
        }
        // `NO_TARGET_HAS_STARTED`, the half of `RESCHEDULE` that is the actual compare-and-set. The
        // clause above is not: `posts.status` stays `scheduled` until `refresh_post_status` runs
        // after the publisher's whole target loop, so a post being uploaded right now passes it.
        if inner
            .targets
            .iter()
            .any(|row| row.post_id == id && !row.status.has_not_started())
        {
            return missing();
        }

        inner.posts[index].scheduled_time = Some(at);
        inner.posts[index].schedule_kind = looptake_db::enums::ScheduleKind::Scheduled;
        // `timezone = coalesce($3, timezone)`. Absent is not empty: a caller who said nothing about
        // the zone keeps the one the post was written in.
        if let Some(zone) = timezone {
            zone.clone_into(&mut inner.posts[index].timezone);
        }
        // Which states a move commits: `looptake_db::posts::rescheduled_status`, called rather than
        // copied.
        if let Some(to) = looptake_db::posts::rescheduled_status(current) {
            inner.posts[index].status = current.transition_to(to)?;
        }
        inner.posts[index].updated_at = now;

        // The approval a move invalidates. `looptake_db::posts::reschedule` carries the argument;
        // what matters here is that the double writes the same three nulls and the same note, or a
        // route test would assert an attribution production never produces.
        if inner.posts[index].approval_status == Some(looptake_core::ApprovalStatus::Approved) {
            looptake_core::ApprovalStatus::Approved
                .transition_to(looptake_core::ApprovalStatus::Pending)?;
            inner.posts[index].approval_status = Some(looptake_core::ApprovalStatus::Pending);
            inner.posts[index].approval_decided_by = None;
            inner.posts[index].approval_decided_at = None;
            inner.posts[index].approval_note = Some(looptake_db::posts::reopened_note(at));
        }

        // And the publisher queued for the instant that is no longer this post's.
        // `looptake_reschedule_job`'s predicate: this key, this team, and `pending` only — a job a
        // worker is holding is not re-armed, because its `run_at` no longer schedules anything.
        let key = crate::jobs::post_publish_key(id);
        for job in &mut inner.jobs {
            if job.team == Some(team)
                && job.new.dedupe_key.as_deref() == Some(key.as_str())
                && job.status == looptake_db::enums::JobStatus::Pending
            {
                job.new.run_at = Some(at);
            }
        }
        // And recorded, because the vector above is drained (see `drain_rescheduled`), or the
        // worker would publish at the old instant.
        inner.rescheduled.push((Some(team), key, at));

        Ok(inner.posts[index].clone())
    }

    async fn release_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .posts
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `SET_POST_STATUS`'s `where id = $1 and status = $2` with `draft` as the expected `from`.
        // `NotFound` when no row matches; the handler turns it into a 409.
        let current = inner.posts[index].status;
        if !current.is_held() {
            return missing();
        }
        // `released_status`, called rather than copied, as `initial_status` and
        // `rescheduled_status` are.
        let to = looptake_db::posts::released_status(&inner.posts[index]);
        inner.posts[index].status = current.transition_to(to)?;
        inner.posts[index].updated_at = now;
        // `RELEASE_POST_TARGETS`, in what production runs as the same transaction, and it is not
        // cosmetic: `CLAIM_TARGET` binds a target's stored status as the `from` half of its own
        // compare-and-set, so a target left at `draft` is one the publisher will never claim.
        for target in inner
            .targets
            .iter_mut()
            .filter(|row| row.post_id == id && row.status.is_held())
        {
            target.status = to;
        }
        Ok(inner.posts[index].clone())
    }

    async fn edit_post(
        &self,
        team: TeamId,
        id: PostId,
        edit: looptake_db::posts::PostEdit<'_>,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .posts
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `EDIT_TEXT`'s predicate, both halves, in the order the statement asks them.
        let current = inner.posts[index].status;
        if !current.has_not_started() {
            return missing();
        }
        // `NO_TARGET_HAS_STARTED`, which is the half that is the actual compare-and-set: the post
        // row still reads `scheduled` for the whole of a platform round trip.
        if inner
            .targets
            .iter()
            .any(|row| row.post_id == id && !row.status.has_not_started())
        {
            return missing();
        }

        // `coalesce($2, caption)` and `coalesce($3, hashtags)`. Absent keeps; the empty value
        // clears, because both columns are `not null` and the empty value is a value.
        let before_caption = inner.posts[index].caption.clone();
        let before_hashtags = inner.posts[index].hashtags.clone();
        if let Some(caption) = edit.caption {
            caption.clone_into(&mut inner.posts[index].caption);
        }
        if let Some(hashtags) = edit.hashtags {
            inner.posts[index].hashtags = hashtags.to_vec();
        }
        inner.posts[index].updated_at = now;

        // `EDIT_TARGET_TEXT`: `perPlatform.vicevox` is written to every target of the post.
        let before_copy = target_copy(&inner.targets, id);
        if let Some(written) = edit.copy {
            for row in inner.targets.iter_mut().filter(|row| row.post_id == id) {
                row.copy = written.clone();
            }
        }

        // `EDIT_DECLARATIONS` assigns all five rather than merging: null means "not stated", so a
        // statement can be withdrawn.
        let before_declarations = inner.posts[index].declarations;
        if let Some(declarations) = edit.declarations {
            inner.posts[index].declarations = declarations;
        }

        // Against the *stored* values, exactly as `edit_post` compares them: a screen that submits
        // every field it rendered has changed nothing when the customer changed nothing, and a
        // reviewer's decision must not be thrown away for that.
        let changed = inner.posts[index].caption != before_caption
            || inner.posts[index].hashtags != before_hashtags
            || inner.posts[index].declarations != before_declarations
            || target_copy(&inner.targets, id) != before_copy;

        // The approval an edit invalidates, and the double writes the same three nulls and the same
        // sentence the statement does — a route test asserting an attribution production never
        // produces is the divergence this file exists to avoid.
        if changed
            && inner.posts[index].approval_status == Some(looptake_core::ApprovalStatus::Approved)
        {
            looptake_core::ApprovalStatus::Approved
                .transition_to(looptake_core::ApprovalStatus::Pending)?;
            inner.posts[index].approval_status = Some(looptake_core::ApprovalStatus::Pending);
            inner.posts[index].approval_decided_by = None;
            inner.posts[index].approval_decided_at = None;
            inner.posts[index].approval_note = Some(looptake_db::posts::edited_note(now));
        }

        let post = inner.posts[index].clone();
        let mut targets: Vec<looptake_db::posts::PostTarget> = inner
            .targets
            .iter()
            .filter(|row| row.post_id == id)
            .cloned()
            .collect();
        // `SELECT_TARGETS` order, which is `id`. A double that returned insertion order would let a
        // route test depend on a sequence production does not promise.
        targets.sort_by_key(|row| row.id);
        Ok(looptake_db::posts::PostWithTargets { post, targets })
    }

    async fn calendar(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::posts::Post>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .posts
            .iter()
            .filter(|row| row.workspace_id == workspace)
            // `posts::SELECT_CALENDAR`'s predicate, all three clauses: scheduled, not `cancelled`,
            // and inside the range with an inclusive upper bound (`<= $3`).
            .filter(|row| row.scheduled_time.is_some_and(|at| at >= from && at <= to))
            .filter(|row| row.status != PostStatus::Cancelled)
            .cloned()
            .collect();
        // Oldest first: a calendar reads forwards. No `id` tiebreak, because the statement has none
        // (`posts::SELECT_CALENDAR` is on `looptake_db::total_order_tests::WITHOUT_TOTAL_ORDER`).
        rows.sort_by_key(|row| row.scheduled_time);
        // The statement's `limit $4`: `PgStore::calendar` binds `MAX_AUTOMATION_SCAN`. Truncated
        // after the sort, as `limit` applies to the ordered rows.
        rows.truncate(MAX_AUTOMATION_SCAN);
        Ok(rows)
    }

    async fn thumbnails(
        &self,
        team: TeamId,
        contents: &[ContentId],
    ) -> Result<HashMap<ContentId, String>> {
        let inner = self.inner.lock();
        Ok(inner
            .contents
            .iter()
            .filter(|row| contents.contains(&row.id) && inner.owns(team, row.workspace_id))
            .filter_map(|row| Some((row.id, row.thumbnail_url.clone()?)))
            .collect())
    }

    async fn targets_for(
        &self,
        team: TeamId,
        posts: &[PostId],
    ) -> Result<Vec<looptake_db::posts::PostTarget>> {
        let inner = self.inner.lock();
        let visible: Vec<PostId> = inner
            .posts
            .iter()
            .filter(|row| posts.contains(&row.id) && inner.owns(team, row.workspace_id))
            .map(|row| row.id)
            .collect();
        Ok(inner
            .targets
            .iter()
            .filter(|row| visible.contains(&row.post_id))
            .cloned()
            .collect())
    }

    async fn create_automation(
        &self,
        team: TeamId,
        new: looptake_db::automations::NewAutomation,
    ) -> Result<looptake_db::automations::Automation> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        let automation = looptake_db::automations::Automation {
            id: new.id,
            workspace_id: new.workspace_id,
            name: new.name,
            status: AutomationStatus::Draft,
            cadence: new.cadence,
            selected_accounts: new.selected_accounts,
            settings: new.settings,
            owner_type: new.owner_type,
            influencer_id: new.influencer_id,
            tiktok_options: new.tiktok_options,
            declarations: new.declarations,
            scheduled_through: None,
            launched_at: None,
            paused_at: None,
            completed_at: None,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        };
        inner.automations.push(automation.clone());
        Ok(automation)
    }

    async fn automations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        page: Page,
    ) -> Result<Paginated<looptake_db::automations::Automation>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .automations
            .iter()
            .filter(|row| row.workspace_id == workspace)
            .cloned()
            .collect();
        // `automations::SELECT_AUTOMATIONS` is `order by created_at desc, id desc`.
        rows.sort_by_key(|row| Reverse((row.created_at, row.id)));
        Ok(page_of(&rows, page))
    }

    async fn automation(
        &self,
        team: TeamId,
        id: AutomationId,
    ) -> Result<looptake_db::automations::Automation> {
        let inner = self.inner.lock();
        inner
            .automations
            .iter()
            .find(|row| row.id == id && inner.owns(team, row.workspace_id))
            .cloned()
            .ok_or(DbError::NotFound)
    }

    async fn update_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        patch: looptake_db::automations::AutomationPatch,
    ) -> Result<looptake_db::automations::Automation> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        let row = &mut inner.automations[index];
        if let Some(name) = patch.name {
            row.name = name;
        }
        if let Some(cadence) = patch.cadence {
            row.cadence = cadence;
        }
        if let Some(accounts) = patch.selected_accounts {
            row.selected_accounts = accounts;
        }
        if let Some(settings) = patch.settings {
            row.settings = settings;
        }
        if let Some(options) = patch.tiktok_options {
            row.tiktok_options = options;
        }
        // Assigned whole, with no `coalesce`: the statement writes `null` back when the caller
        // sends one.
        if let Some(declarations) = patch.declarations {
            row.declarations = declarations;
        }
        if let Some((owner_type, influencer_id)) = patch.owner {
            row.owner_type = owner_type;
            row.influencer_id = influencer_id;
        }
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn advance_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        from: AutomationStatus,
        to: AutomationStatus,
        at: DateTime<Utc>,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<looptake_db::automations::Automation> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // A compare-and-set on the status: two `launch` calls racing must not both schedule the
        // month, and the second one has to see that the first already moved it.
        if inner.automations[index].status != from {
            return Err(DbError::Core(looptake_core::CoreError::Transition(
                looptake_core::IllegalTransition {
                    machine: "automation",
                    from: inner.automations[index].status.as_str(),
                    to: to.as_str(),
                },
            )));
        }
        let next = from.transition_to(to)?;
        inner.automations[index].status = next;
        inner.automations[index].updated_at = at;
        match next {
            AutomationStatus::Launched => inner.automations[index].launched_at = Some(at),
            AutomationStatus::Cancelled => inner.automations[index].cancelled_at = Some(at),
            AutomationStatus::Completed => inner.automations[index].completed_at = Some(at),
            _ => {}
        }
        if let Some(job) = job {
            inner.queue(team, job, at);
        }
        Ok(inner.automations[index].clone())
    }

    async fn extend_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> Result<NaiveDate> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `where status in ('generating', 'review', 'launched')`, as `EXTEND_THROUGH` says.
        // `generating` must be allowed: the generate consumer records its horizon before moving the
        // run to `review`.
        let status = inner.automations[index].status;
        if !matches!(
            status,
            AutomationStatus::Generating | AutomationStatus::Review | AutomationStatus::Launched
        ) {
            return Err(DbError::Core(looptake_core::CoreError::Transition(
                looptake_core::IllegalTransition {
                    machine: "automation",
                    from: status.as_str(),
                    to: "extended",
                },
            )));
        }
        // `greatest`, so extending twice never walks the horizon backwards: an extend that raced
        // with another one must not un-schedule the days the loser already created.
        let horizon = inner.automations[index]
            .scheduled_through
            .map_or(through, |current| current.max(through));
        inner.automations[index].scheduled_through = Some(horizon);
        Ok(horizon)
    }

    async fn pause_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, u64)> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `set_status`'s two guards, in the statement's order: the machine first, then `where
        // status = $2`. A second pause (`paused -> paused`) is a transition error, rendered as a
        // 409.
        let current = inner.automations[index].status;
        let next = current.transition_to(AutomationStatus::Paused)?;
        inner.automations[index].status = next;
        inner.automations[index].paused_at = Some(at);
        inner.automations[index].updated_at = at;

        // Nothing else is written. Not a post, not a job — see `0044`: the queued publishers are
        // held exactly where they are, and what makes the hold real is that the readers ask the
        // automation's status.
        let held = inner
            .posts
            .iter()
            .filter(|row| row.automation_id == Some(id) && row.status == PostStatus::Scheduled)
            .count();
        Ok((
            inner.automations[index].clone(),
            u64::try_from(held).unwrap_or(u64::MAX),
        ))
    }

    async fn resume_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
        entropy: &dyn looptake_core::Entropy,
    ) -> Result<(looptake_db::automations::Automation, super::ResumeOutcome)> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        // `RESUME`'s `where id = $1 and status = 'paused'`, which answers `NotFound` rather than a
        // transition error for the same reason `reschedule_post` does: a statement that matches no
        // row does not know why.
        if inner.automations[index].status != AutomationStatus::Paused {
            return missing();
        }
        let Some(paused_at) = inner.automations[index].paused_at else {
            return missing();
        };
        let held_for = (at - paused_at).max(chrono::TimeDelta::zero());

        // 1. The rows, which are the authority. `SHIFT_AUTOMATION_POSTS`'s three predicates, and
        //    the third — `NO_TARGET_HAS_STARTED` — is the one that matters: a post the publisher is
        //    uploading right now still reads `scheduled` on its own row.
        let started: std::collections::BTreeSet<PostId> = inner
            .targets
            .iter()
            .filter(|row| !row.status.has_not_started())
            .map(|row| row.post_id)
            .collect();
        let mut moved: Vec<(PostId, DateTime<Utc>)> = Vec::new();
        for post in inner.posts.iter_mut().filter(|row| {
            row.automation_id == Some(id)
                && row.status == PostStatus::Scheduled
                && row.scheduled_time.is_some()
        }) {
            if started.contains(&post.id) {
                continue;
            }
            let Some(when) = post.scheduled_time.map(|when| when + held_for) else {
                continue;
            };
            post.scheduled_time = Some(when);
            post.updated_at = at;
            moved.push((post.id, when));
        }
        moved.sort_by_key(|(post, when)| (*when, *post));

        // 2. The queue, made to agree with the rows. Pending jobs are moved and nothing else is,
        //    which is `looptake_rearm_automation_publishers`'s predicate; everything the move did not
        //    name gets one queued, and the enqueue's own answer says whether it inserted.
        let mut outcome = super::ResumeOutcome {
            shifted_posts: u64::try_from(moved.len()).unwrap_or(u64::MAX),
            held_for,
            first_post_at: moved.first().map(|(_, when)| *when),
            ..super::ResumeOutcome::default()
        };
        let workspace = inner.automations[index].workspace_id;
        for (post, when) in moved.iter().copied() {
            let key = crate::jobs::post_publish_key(post);
            let mut rearmed = false;
            for job in &mut inner.jobs {
                if job.team == Some(team)
                    && job.new.dedupe_key.as_deref() == Some(key.as_str())
                    && job.status == looptake_db::enums::JobStatus::Pending
                {
                    job.new.run_at = Some(when);
                    rearmed = true;
                }
            }
            if rearmed {
                // Recorded for the same reason `reschedule_post` records its own: `drain_queued_jobs`
                // empties the vector above, so a re-arm written after the drain would be lost
                // where production has one durable row.
                inner.rescheduled.push((Some(team), key, when));
                outcome.rearmed += 1;
                continue;
            }
            // The same three questions `requeue_publish` asks, through the same function, because
            // a run held before its renders finished has posts with nothing to send. Neither
            // branch counts them: nothing was queued and nothing is held, because nothing was owed.
            let Some(row) = inner.posts.iter().find(|row| row.id == post).cloned() else {
                continue;
            };
            if !crate::jobs::publisher_is_owed(&row) {
                outcome.not_owed += 1;
                continue;
            }
            let sandbox = row.sandbox;
            let job_id = looptake_core::JobId::generate(entropy);
            let job = crate::jobs::post_publish(job_id, workspace, post, Some(when), sandbox, None);
            if inner.queue(team, job, at) == job_id {
                outcome.queued += 1;
            } else {
                // The key was live after all, so a worker is holding it. `looptake_enqueue_job` hands
                // back the existing job's id and inserts nothing, and reading that answer is how
                // the two cases are told apart without a second read.
                outcome.held_by_a_worker += 1;
            }
        }

        // 3. The compare-and-set everything above commits under, and the horizon walked forward by
        //    the whole days of the hold, rounded up — completing a resumed run early is the failure
        //    that cannot be undone.
        let next = AutomationStatus::Paused.transition_to(AutomationStatus::Launched)?;
        let held_days = held_for
            .num_days()
            .saturating_add(i64::from(held_for.num_seconds() % 86_400 != 0));
        inner.automations[index].status = next;
        inner.automations[index].paused_at = None;
        inner.automations[index].updated_at = at;
        if let Some(through) = inner.automations[index].scheduled_through {
            inner.automations[index].scheduled_through =
                through.checked_add_days(chrono::Days::new(u64::try_from(held_days).unwrap_or(0)));
        }
        Ok((inner.automations[index].clone(), outcome))
    }

    async fn cancel_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, CancelOutcome)> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .automations
            .iter()
            .position(|row| row.id == id && inner.owns(team, row.workspace_id))
        else {
            return missing();
        };
        let current = inner.automations[index].status;
        if current == AutomationStatus::Cancelled {
            return Err(DbError::Core(looptake_core::CoreError::Transition(
                looptake_core::IllegalTransition {
                    machine: "automation",
                    from: current.as_str(),
                    to: AutomationStatus::Cancelled.as_str(),
                },
            )));
        }
        let next = current.transition_to(AutomationStatus::Cancelled)?;
        inner.automations[index].status = next;
        inner.automations[index].cancelled_at = Some(at);
        inner.automations[index].updated_at = at;

        // Posts that already went out are left alone: unpublishing is not something this API can
        // promise, and pretending otherwise is worse than saying so.
        let mut cancelled = 0_u64;
        let mut kept = 0_u64;
        for post in inner
            .posts
            .iter_mut()
            .filter(|row| row.automation_id == Some(id))
        {
            if post.status.has_not_started() {
                post.status = PostStatus::Cancelled;
                post.updated_at = at;
                cancelled += 1;
            } else {
                kept += 1;
            }
        }
        Ok((
            inner.automations[index].clone(),
            CancelOutcome {
                cancelled_posts: cancelled,
                kept_posts: kept,
            },
        ))
    }

    async fn automation_posts(
        &self,
        team: TeamId,
        id: AutomationId,
        status: Option<PostStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>> {
        let inner = self.inner.lock();
        if !inner
            .automations
            .iter()
            .any(|row| row.id == id && inner.owns(team, row.workspace_id))
        {
            return missing();
        }
        let mut rows: Vec<_> = inner
            .posts
            .iter()
            .filter(|row| row.automation_id == Some(id))
            .filter(|row| status.is_none_or(|wanted| row.status == wanted))
            .take(MAX_AUTOMATION_SCAN)
            .cloned()
            .collect();
        rows.sort_by_key(|row| row.scheduled_time);
        Ok(page_of(&rows, page))
    }

    async fn count_automations_since(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
    ) -> Result<i64> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        let count = inner
            .automations
            .iter()
            .filter(|row| row.workspace_id == workspace && row.created_at >= since)
            .count();
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }
}

// ─────────────────────────────── ledger ───────────────────────────────

#[async_trait::async_trait]
impl super::UsageStore for MemoryStore {
    async fn subscription(&self, team: TeamId) -> Result<looptake_db::subscriptions::Loaded> {
        let inner = self.inner.lock();
        let created = inner
            .teams
            .iter()
            .find(|row| row.id == team)
            .map(|row| row.created_at)
            .ok_or(DbError::NotFound)?;
        Ok(looptake_db::subscriptions::Loaded {
            subscription: inner.subscriptions.get(&team).cloned(),
            team_created_at: created,
        })
    }

    async fn usage_reading(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<looptake_db::usage::Reading> {
        Ok(self
            .inner
            .lock()
            .books
            .get(&team)
            .cloned()
            .unwrap_or_default()
            .reading(terms))
    }

    async fn usage_history(
        &self,
        team: TeamId,
        period_start: Option<DateTime<Utc>>,
        page: Page,
    ) -> Result<Paginated<looptake_db::usage::UsageEntry>> {
        let mut rows: Vec<_> = self
            .inner
            .lock()
            .books
            .get(&team)
            .map_or_default(|book| book.rows.clone())
            .into_iter()
            .filter(|row| period_start.is_none_or(|start| row.period_start == start))
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_at, row.id)));
        let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
        let items = rows
            .into_iter()
            .skip(usize::try_from(page.offset()).unwrap_or(0))
            .take(page.limit() as usize)
            .collect();
        Ok(Paginated::new(items, total, page))
    }

    async fn usage_breakdown(
        &self,
        team: TeamId,
        period_start: DateTime<Utc>,
    ) -> Result<(
        Vec<looptake_db::usage::Group>,
        Vec<looptake_db::usage::Group>,
    )> {
        let inner = self.inner.lock();
        let rows: Vec<_> = inner
            .books
            .get(&team)
            .map_or_default(|book| book.rows.clone())
            .into_iter()
            .filter(|row| row.period_start == period_start)
            .collect();
        let mut by_workspace: BTreeMap<Option<WorkspaceId>, i64> = BTreeMap::new();
        let mut by_model: BTreeMap<String, i64> = BTreeMap::new();
        for row in &rows {
            *by_workspace.entry(row.workspace_id).or_default() += row.micros;
            let key = row
                .model
                .clone()
                .or_else(|| row.kind.map(|kind| kind.as_str().to_owned()))
                .unwrap_or_else(|| "other".to_owned());
            *by_model.entry(key).or_default() += row.micros;
        }
        let name_of = |id: Option<WorkspaceId>| match id {
            None => "Team".to_owned(),
            Some(id) => inner
                .workspaces
                .iter()
                .find(|workspace| workspace.id == id)
                .map_or_else(|| "Deleted workspace".to_owned(), |w| w.name.clone()),
        };
        let mut workspaces: Vec<_> = by_workspace
            .into_iter()
            .filter(|(_, micros)| *micros != 0)
            .map(|(id, micros)| looptake_db::usage::Group {
                id: id.map(|id| id.to_string()),
                name: name_of(id),
                micros,
            })
            .collect();
        let mut models: Vec<_> = by_model
            .into_iter()
            .filter(|(_, micros)| *micros != 0)
            .map(|(id, micros)| looptake_db::usage::Group {
                name: id.clone(),
                id: Some(id),
                micros,
            })
            .collect();
        workspaces.sort_by_key(|group| std::cmp::Reverse(group.micros));
        models.sort_by_key(|group| std::cmp::Reverse(group.micros));
        Ok((workspaces, models))
    }

    async fn record_usage(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
        usage: &looptake_db::usage::NewUsage,
    ) -> Result<looptake_db::usage::Moved> {
        let now = self.clock.now();
        self.inner
            .lock()
            .books
            .entry(team)
            .or_default()
            .write(team, terms, usage, false, now)
    }

    async fn claim_usage_threshold(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<Option<(u8, looptake_core::Meter)>> {
        Ok(self
            .inner
            .lock()
            .books
            .entry(team)
            .or_default()
            .claim_threshold(terms))
    }

    async fn consume_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
        limit: Quota,
    ) -> Result<i32> {
        let mut inner = self.inner.lock();
        let key = (team, period_start, metric.as_str());
        let used = u32::try_from(inner.usage.get(&key).copied().unwrap_or(0)).unwrap_or(u32::MAX);
        if !limit.allows_batch(used, wanted) {
            return Err(DbError::QuotaExhausted {
                metric: metric.as_str(),
            });
        }
        let next = i32::try_from(used.saturating_add(wanted)).unwrap_or(i32::MAX);
        inner.usage.insert(key, next);
        Ok(next)
    }

    async fn release_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
    ) -> Result<Option<i32>> {
        let mut inner = self.inner.lock();
        let key = (team, period_start, metric.as_str());
        // No counter is no answer to give back to, exactly as the UPDATE in `0035` matching no row
        // is. Creating one here would record a unit that was never taken.
        let Some(used) = inner.usage.get(&key).copied() else {
            return Ok(None);
        };
        // The migration's `greatest(used - p_wanted, 0)`. This runs on a failure path, so it must
        // not fail a second time.
        let next = used
            .saturating_sub(i32::try_from(wanted).unwrap_or(i32::MAX))
            .max(0);
        inner.usage.insert(key, next);
        Ok(Some(next))
    }

    /// `SELECT_USAGE` over the map: this team, this period, metric order.
    ///
    /// The statement's `order by metric` is reproduced because the order reaches a response body.
    async fn quota_usage(
        &self,
        team: TeamId,
        period_start: NaiveDate,
    ) -> Result<Vec<(String, i32)>> {
        let inner = self.inner.lock();
        let mut rows: Vec<(String, i32)> = inner
            .usage
            .iter()
            .filter(|((row_team, row_period, _), _)| {
                *row_team == team && *row_period == period_start
            })
            .map(|((_, _, metric), used)| ((*metric).to_owned(), *used))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(rows)
    }

    /// `endpoint` is unused here and load-bearing in Postgres, where it is stored on the row so a
    /// replayed response can be attributed. The fake needs no attribution: a key replayed against a
    /// different endpoint is already a fingerprint mismatch, because the body it hashes differs.
    async fn begin_key(
        &self,
        team: TeamId,
        _id: Uuid,
        key: &str,
        _endpoint: &str,
        body: &serde_json::Value,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<KeyState> {
        let fingerprint = looptake_db::idempotency::body_fingerprint(body);
        let mut inner = self.inner.lock();
        let map_key = (team, key.to_owned());

        // An expired claim is not a claim: a key past its window must be reusable, or a client that
        // retries a day later is stuck. `looptake_db::idempotency::CLAIM_KEY` applies the same
        // rule; change both together.
        if inner
            .keys
            .get(&map_key)
            .is_some_and(|row| row.expires_at <= now)
        {
            inner.keys.remove(&map_key);
        }

        match inner.keys.get(&map_key) {
            None => {
                inner.keys.insert(
                    map_key,
                    KeyRow {
                        fingerprint,
                        status_code: None,
                        body: None,
                        expires_at,
                    },
                );
                // The retention sweep, on the same trigger as `store::pg`: the claim that grew the
                // table clears a few expired rows. After the insert, so the row just claimed is
                // never a candidate.
                sweep_expired_keys(&mut inner, team, now);
                Ok(KeyState::Fresh)
            }
            Some(stored) if stored.fingerprint != fingerprint => Ok(KeyState::Mismatch),
            Some(stored) => match (stored.status_code, stored.body.clone()) {
                (Some(status_code), Some(body)) => Ok(KeyState::Replay { status_code, body }),
                _ => Ok(KeyState::InFlight),
            },
        }
    }

    /// `COMPLETE_KEY` over the map, **including its `and completed_at is null` guard**.
    ///
    /// A stored response is written once and never rewritten, so a replay returns the answer the
    /// customer already had. `status_code.is_some()` stands for `completed_at is not null`.
    async fn complete_key(
        &self,
        team: TeamId,
        key: &str,
        status_code: i32,
        body: &serde_json::Value,
        _at: DateTime<Utc>,
    ) -> Result<bool> {
        let mut inner = self.inner.lock();
        let Some(row) = inner.keys.get_mut(&(team, key.to_owned())) else {
            return Ok(false);
        };
        if row.status_code.is_some() {
            // Already answered. `false` rather than an error, exactly as `idempotency::complete`
            // reports it: two writers finishing the same request is not a fault, and the first
            // one's answer is the one the customer received.
            return Ok(false);
        }
        row.status_code = Some(status_code);
        row.body = Some(body.clone());
        Ok(true)
    }

    /// `RELEASE_KEY` over the map, **including its `and completed_at is null` guard**.
    ///
    /// Releasing runs on the error path. Without the guard it could drop the record of a request
    /// that succeeded, and a retry would run the work and the spend again.
    async fn release_key(&self, team: TeamId, key: &str) -> Result<bool> {
        let mut inner = self.inner.lock();
        let map_key = (team, key.to_owned());
        if inner
            .keys
            .get(&map_key)
            .is_some_and(|row| row.status_code.is_some())
        {
            return Ok(false);
        }
        Ok(inner.keys.remove(&map_key).is_some())
    }
}

// ─────────────────────────────── insight ───────────────────────────────

#[async_trait::async_trait]
impl super::InsightStore for MemoryStore {
    async fn totals(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        network: Option<&'static str>,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<looptake_db::analytics::Totals> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        Ok(sum_targets(&inner, workspace, network, from, to))
    }

    async fn totals_by_platform(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::analytics::PlatformTotals>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        // `group by a.vicevox_platform order by a.vicevox_platform`: one row per network that
        // published in the window.
        let mut networks: Vec<&str> = inner
            .accounts
            .iter()
            .map(|account| account.vicevox_platform.as_str())
            .collect();
        networks.sort_unstable();
        networks.dedup();
        Ok(networks
            .into_iter()
            .map(|network| looptake_db::analytics::PlatformTotals {
                network: network.to_owned(),
                totals: sum_targets(&inner, workspace, Some(network), from, to),
            })
            .filter(|row| row.totals.results > 0)
            .collect())
    }

    async fn performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        page: Page,
    ) -> Result<Paginated<looptake_db::analytics::PostPerformance>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        Ok(page_of(&performance_rows(&inner, workspace, &query), page))
    }

    async fn export_performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        cap: i64,
    ) -> Result<Vec<looptake_db::analytics::PostPerformance>> {
        let inner = self.inner.lock();
        if !inner.owns(team, workspace) {
            return missing();
        }
        // `cap + 1`, exactly as `looptake_db::analytics::export` binds it, so the double can produce
        // the overflow the handler refuses on. A memory store that quietly returned the cap would
        // make the one branch that matters unreachable in every test that uses it.
        let mut rows = performance_rows(&inner, workspace, &query);
        rows.truncate(usize::try_from(cap.saturating_add(1)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn create_analytics_report(
        &self,
        team: TeamId,
        new: looptake_db::reports::NewAnalyticsReport,
    ) -> Result<looptake_db::reports::AnalyticsReport> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        // The same two refusals `looptake_db::reports::create` applies before the insert, because the
        // double has to be able to fail the same way: an unlabelled report and a backwards period
        // are both `InvalidRow` in Postgres and would otherwise be silently accepted here.
        if new.recipient_label.trim().is_empty() {
            return Err(looptake_db::DbError::InvalidRow {
                detail: "a shared report must say who it is for".to_owned(),
            });
        }
        if new.period_to <= new.period_from {
            return Err(looptake_db::DbError::InvalidRow {
                detail: "a shared report's period must run forwards".to_owned(),
            });
        }
        let report = looptake_db::reports::AnalyticsReport {
            id: new.id,
            workspace_id: new.workspace_id,
            created_by: new.created_by,
            recipient_label: new.recipient_label.trim().to_owned(),
            period_from: new.period_from,
            period_to: new.period_to,
            window_label: new.window_label,
            expires_at: new.expires_at,
            revoked_at: None,
            created_at: now,
        };
        inner
            .analytics_reports
            .push((team, report.clone(), new.secret));
        Ok(report)
    }

    async fn revoke_analytics_report(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::reports::AnalyticsReport> {
        let mut inner = self.inner.lock();
        let Some((_, report, secret)) = inner
            .analytics_reports
            .iter_mut()
            .find(|(owner, report, _)| *owner == team && report.id == id)
        else {
            return missing();
        };
        // Clearing the secret is what actually ends the link; the stamp is what a dashboard reads.
        // `coalesce` on the instant, so a second revoke does not move the answer to "when did we cut
        // this off".
        secret.clear();
        report.revoked_at = Some(report.revoked_at.unwrap_or(at));
        Ok(report.clone())
    }

    async fn resolve_analytics_report(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::reports::ResolvedReport>> {
        let inner = self.inner.lock();
        Ok(inner
            .analytics_reports
            .iter()
            // The same predicate `looptake_resolve_analytics_report` applies, including the non-null
            // secret: a revoked report whose row is still there must resolve to nothing here too.
            .find(|(_, report, secret)| {
                report.id == id && report.is_live(now) && !secret.is_empty()
            })
            .map(
                |(team, report, secret)| looptake_db::reports::ResolvedReport {
                    id: report.id,
                    team_id: *team,
                    workspace_id: report.workspace_id,
                    secret: secret.clone(),
                    recipient_label: report.recipient_label.clone(),
                    period_from: report.period_from,
                    period_to: report.period_to,
                    window_label: report.window_label.clone(),
                    expires_at: report.expires_at,
                },
            ))
    }

    async fn webhooks(&self, team: TeamId) -> Result<Vec<looptake_db::webhooks::Webhook>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .webhooks
            .iter()
            .filter(|(row, _)| row.team_id == team)
            .map(|(row, _)| row.clone())
            .collect();
        rows.sort_by_key(|row| Reverse(row.created_at));
        Ok(rows)
    }

    async fn create_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        workspace: Option<WorkspaceId>,
        url: &str,
        secret_encrypted: &[u8],
        events: &[String],
    ) -> Result<looptake_db::webhooks::Webhook> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if let Some(workspace) = workspace
            && !inner.owns(team, workspace)
        {
            return missing();
        }
        // `webhooks_team_url_key` (`0020`): a second subscription for the same URL is a 409.
        if inner
            .webhooks
            .iter()
            .any(|(row, _)| row.team_id == team && row.url == url)
        {
            return Err(DbError::Conflict {
                constraint: "webhooks_team_url_key".to_owned(),
            });
        }
        let webhook = looptake_db::webhooks::Webhook {
            id,
            team_id: team,
            workspace_id: workspace,
            url: url.to_owned(),
            events: events.to_vec(),
            description: None,
            active: true,
            failure_count: 0,
            disabled_at: None,
            disabled_reason: None,
            last_delivery_at: None,
            created_at: now,
        };
        inner
            .webhooks
            .push((webhook.clone(), secret_encrypted.to_vec()));
        Ok(webhook)
    }

    async fn webhook_deliveries(
        &self,
        team: TeamId,
        webhook: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::webhooks::Delivery>> {
        let inner = self.inner.lock();
        if !inner
            .webhooks
            .iter()
            .any(|(row, _)| row.id == webhook && row.team_id == team)
        {
            // Another team's endpoint and one that does not exist are the same answer, exactly as
            // row-level security makes them.
            return Ok(Vec::new());
        }
        let mut rows: Vec<_> = inner
            .webhook_deliveries
            .iter()
            .filter(|(owner, row)| *owner == team && row.webhook_id == webhook)
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| Reverse(row.created_at));
        rows.truncate(usize::try_from(limit.max(0)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn update_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        edit: &WebhookEdit,
    ) -> Result<looptake_db::webhooks::Webhook> {
        let mut inner = self.inner.lock();
        // The rule `looptake_db::webhooks::update` states before it reaches its statement, and the
        // column's own CHECK behind that. Ahead of the not-found so that the two stores refuse an
        // http URL for an unknown id the same way.
        if let Some(url) = edit.url.as_deref()
            && !url.starts_with("https://")
        {
            return Err(DbError::InvalidRow {
                detail: "a webhook URL must be https".to_owned(),
            });
        }
        // The same index the create is refused by, minus this row: moving an endpoint to a URL it
        // already has is not a collision with itself. Taken as a value before the mutable borrow
        // below, which is the only reason it is a `let` rather than the `if` it reads as.
        let collides = edit.url.as_deref().is_some_and(|url| {
            inner
                .webhooks
                .iter()
                .any(|(row, _)| row.team_id == team && row.id != id && row.url == url)
        });
        // The existence check and the borrow in one, so there is no `expect` between them claiming
        // a row a moment-old read saw.
        let Some((row, _)) = inner
            .webhooks
            .iter_mut()
            .find(|(row, _)| row.id == id && row.team_id == team)
        else {
            // Another team's endpoint and one that does not exist are the same answer, exactly as
            // row-level security makes them.
            return missing();
        };
        // Below the not-found on purpose: an id this tenant cannot see is a 404 whatever URL the
        // body carries, or the conflict would confirm that somebody else's endpoint exists.
        if collides {
            return Err(DbError::Conflict {
                constraint: "webhooks_team_url_key".to_owned(),
            });
        }
        if let Some(url) = &edit.url {
            row.url.clone_from(url);
        }
        if let Some(events) = &edit.events {
            // Replaces rather than merges, which is `coalesce($3, events)`.
            row.events.clone_from(events);
        }
        if let Some(active) = edit.active {
            row.active = active;
            if active {
                // `UPDATE_WEBHOOK`'s three `case when $6` clauses. Without them a disabled endpoint
                // stays disabled for ever, because delivery is what clears a disablement and a
                // disabled endpoint is delivered nothing.
                row.failure_count = 0;
                row.disabled_at = None;
                row.disabled_reason = None;
            }
        }
        Ok(row.clone())
    }

    async fn delete_webhook(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.webhooks.len();
        inner
            .webhooks
            .retain(|(row, _)| !(row.id == id && row.team_id == team));
        Ok(inner.webhooks.len() != before)
    }

    async fn enqueue(&self, team: TeamId, job: looptake_db::jobs::NewJob) -> Result<JobId> {
        // The armed fault, checked before the write so a failing enqueue really does queue
        // nothing — which is what a lost connection does and what the caller has to survive.
        {
            let mut countdown = self.break_enqueue_after.lock();
            if let Some(remaining) = *countdown {
                if remaining == 0 {
                    *countdown = None;
                    return Err(looptake_db::DbError::decode(
                        "job",
                        "MemoryStore::break_enqueue_after fired",
                    ));
                }
                *countdown = Some(remaining - 1);
            }
        }
        let at = self.clock.now();
        Ok(self.inner.lock().queue(team, job, at))
    }

    async fn jobs(
        &self,
        team: TeamId,
        status: Option<looptake_db::enums::JobStatus>,
        limit: i64,
    ) -> Result<Vec<looptake_db::jobs::Job>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .jobs
            .iter()
            // The policy, spelled out: `team_id = looptake_current_team_id()`. A tenantless job is
            // NULL against that and a policy admits a row only on true, so `Some(team)` rather than
            // "this team or nobody" is the faithful reading and not a stricter one.
            .filter(|row| row.team == Some(team))
            .filter(|row| status.is_none_or(|wanted| row.status == wanted))
            .map(QueuedJob::row)
            .collect();
        // `order by created_at desc`, then id: two jobs enqueued in one transaction share a
        // timestamp.
        rows.sort_by_key(|row| (Reverse(row.created_at), row.id));
        rows.truncate(
            usize::try_from(limit.clamp(
                looptake_db::jobs::MIN_LIST_LIMIT,
                looptake_db::jobs::MAX_LIST_LIMIT,
            ))
            .unwrap_or(0),
        );
        Ok(rows)
    }

    async fn job(&self, team: TeamId, id: JobId) -> Result<looptake_db::jobs::Job> {
        let inner = self.inner.lock();
        inner
            .jobs
            .iter()
            .find(|row| row.new.id == id && row.team == Some(team))
            .map(QueuedJob::row)
            .map_or_else(missing, Ok)
    }
}

/// One post's per-platform words, in a shape two readings can be compared by.
///
/// Keyed by target row id, not platform, as `looptake_db::posts`' own `target_copy` is: a post
/// whose target rows were replaced must not read as unchanged.
fn target_copy(
    targets: &[looptake_db::posts::PostTarget],
    post: PostId,
) -> Vec<(uuid::Uuid, looptake_core::CopyOverride)> {
    let mut copy: Vec<(uuid::Uuid, looptake_core::CopyOverride)> = targets
        .iter()
        .filter(|row| row.post_id == post)
        .map(|row| (row.id, row.copy.clone()))
        .collect();
    copy.sort_by_key(|(id, _)| *id);
    copy
}

/// Close an account, column for column with `users::SOFT_DELETE`, and drop its recovery codes.
///
/// Shared by the synchronous test door and `IdentityStore::close_account`, so both produce one
/// state. `false` when there is no such account or it was already closed.
fn close_user(inner: &mut Inner, id: UserId, at: DateTime<Utc>) -> bool {
    let Some(user) = inner.users.iter_mut().find(|row| row.id == id) else {
        return false;
    };
    if user.deleted_at.is_some() {
        return false;
    }
    user.deleted_at = Some(at);
    user.email = format!("deleted-{}@deleted.invalid", user.id.as_uuid());
    user.password_hash = String::new();
    user.display_name = None;
    user.avatar_url = None;
    user.totp_secret_encrypted = None;
    user.totp_confirmed_at = None;
    user.email_verified_at = None;
    user.last_team_id = None;
    inner.recovery_codes.retain(|(owner, _, _)| *owner != id);
    true
}

/// Sum one workspace's target rows into the analytics totals.
///
/// Shared by `totals` and `totals_by_platform`, so the total is always the sum of its parts.
fn sum_targets(
    inner: &Inner,
    workspace: WorkspaceId,
    network: Option<&str>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> looptake_db::analytics::Totals {
    let mut totals = looptake_db::analytics::Totals::default();
    for target in &inner.targets {
        let Some(published) = target.published_at else {
            continue;
        };
        // `(from, to]`, matching `OVERVIEW_FROM`: the window ends now, and a post published at that
        // instant belongs inside it (see `crates/db/src/analytics.rs`).
        if published <= from || published > to {
            continue;
        }
        if network.is_some_and(|wanted| inner.network_of(target.account_id) != Some(wanted)) {
            continue;
        }
        if !inner
            .posts
            .iter()
            .any(|row| row.id == target.post_id && row.workspace_id == workspace)
        {
            continue;
        }
        totals.views += target.views;
        totals.likes += target.likes;
        totals.comments += target.comments;
        totals.shares += target.shares;
        totals.saves += target.saves;
        totals.results += 1;
    }
    totals
}

/// The per-post analytics rows for one workspace, filtered and ordered.
///
/// Shared by `performance` and `export_performance`, so the CSV and the JSON select the same rows
/// (in Postgres both use `POSTS_BODY` with the same `order_fragment`).
fn performance_rows(
    inner: &Inner,
    workspace: WorkspaceId,
    query: &PerformanceQuery,
) -> Vec<looptake_db::analytics::PostPerformance> {
    use looptake_db::analytics::{PostSort, SortOrder};

    let mut rows: Vec<looptake_db::analytics::PostPerformance> = inner
        .targets
        .iter()
        .filter_map(|target| {
            let post = inner
                .posts
                .iter()
                .find(|row| row.id == target.post_id && row.workspace_id == workspace)?;
            let network = inner.network_of(target.account_id)?;
            if query.network.is_some_and(|wanted| wanted != network) {
                return None;
            }
            let published = target.published_at;
            // `published_at > $2`, exclusive, as `crates/db/src/analytics.rs` binds it.
            if query
                .from
                .is_some_and(|bound| published.is_none_or(|at| at <= bound))
            {
                return None;
            }
            // `published_at <= $3`, inclusive. Unchanged, and named so the pair reads as a
            // half-open interval rather than as two independent comparisons.
            if query
                .to
                .is_some_and(|bound| published.is_none_or(|at| at > bound))
            {
                return None;
            }
            let generation = post.content_id.and_then(|content_id| {
                inner
                    .contents
                    .iter()
                    .find(|row| row.id == content_id)
                    .and_then(|content| content.generation_id)
                    .and_then(|id| inner.generations.iter().find(|row| row.id == id))
            });
            Some(looptake_db::analytics::PostPerformance {
                post_id: post.id,
                network: network.to_owned(),
                format: generation.map(|row| row.format),
                angle: generation.and_then(|row| row.angle.clone()),
                caption: post.caption.clone(),
                published_at: published,
                views: target.views,
                likes: target.likes,
                comments: target.comments,
                shares: target.shares,
                saves: target.saves,
                // Attribution clicks come from the short-link table, which this API never
                // writes. Zero rather than a fabricated number.
                clicks: 0,
            })
        })
        .collect();

    rows.sort_by(|a, b| {
        let ordering = match query.sort {
            PostSort::Views => a.views.cmp(&b.views),
            PostSort::Likes => a.likes.cmp(&b.likes),
            PostSort::Comments => a.comments.cmp(&b.comments),
            PostSort::Shares => a.shares.cmp(&b.shares),
            PostSort::Saves => a.saves.cmp(&b.saves),
            PostSort::Clicks => a.clicks.cmp(&b.clicks),
            PostSort::PublishedAt => a.published_at.cmp(&b.published_at),
        };
        match query.order {
            SortOrder::Ascending => ordering,
            SortOrder::Descending => ordering.reverse(),
        }
    });
    rows
}

#[cfg(test)]
mod tie_order_tests {
    //! The five paginated listings this store doubles tie by `id`, as their statements do, and so
    //! do the two capped listings with no pages (`GET /api/session/sessions` and `GET
    //! /api/session/review/links`), where the `limit` is the boundary.
    //!
    //! `sort_by_key` is stable, so without the tiebreak the order would fall back to insertion
    //! order. [`crate::testing::NOW`] is a [`looptake_core::FixedClock`], so every `created_at` is
    //! equal. The Postgres half is checked as text by `looptake_db::total_order_tests`.

    use looptake_db::Page;
    use uuid::Uuid;

    use crate::store::{AssetFilter, CatalogStore as _, ContentStore as _, ScheduleStore as _};
    use crate::testing::Harness;

    /// Three ids seeded in an order that is deliberately not their sort order.
    ///
    /// Inserted `1, 3, 2` and above the fixture row's v7 id, so "descending by id" and insertion
    /// order disagree on the first pair.
    const SEEDED: [u128; 3] = [
        0xf000_0000_0000_0000_0000_0000_0000_0001,
        0xf000_0000_0000_0000_0000_0000_0000_0003,
        0xf000_0000_0000_0000_0000_0000_0000_0002,
    ];

    /// One id per seeded row, as a typed id.
    fn seeded<T: Copy>(make: impl Fn(Uuid) -> T) -> Vec<T> {
        SEEDED.into_iter().map(Uuid::from_u128).map(make).collect()
    }

    /// Two pages' worth of ids, in the order the listing returned them.
    fn assert_partitioned_and_descending(ids: &[Uuid], listing: &str) {
        assert_eq!(
            ids.len(),
            4,
            "{listing}: two pages of two should be four rows, not {}",
            ids.len()
        );
        for pair in ids.windows(2) {
            assert!(
                pair[0] > pair[1],
                "{listing} broke a tie by something other than `id desc`, so the row it drops at a \
                 page boundary is not the row Postgres drops: {ids:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_review_link_list_ties_by_id_at_its_cap() {
        // The second capped listing with no pages: `approvals::list`, capped and tie-broken by id.
        use crate::store::ScheduleStore as _;

        const BASE: u128 = 0xf000_0000_0000_0000_0000_0000_0000_0000;

        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let seeded = looptake_db::approvals::LIST_LIMIT + 2;

        // Ascending, so insertion order and `id desc` disagree on every pair — the property the
        // module header says a stable sort over one equal key would otherwise hide.
        for index in 0..seeded {
            harness.store.put_approval_batch(
                harness.team,
                looptake_db::approvals::ApprovalBatch {
                    id: Uuid::from_u128(BASE + index as u128),
                    workspace_id: harness.workspace,
                    created_by: Some(harness.user),
                    recipient_label: format!("Reviewer {index}"),
                    expires_at: now + chrono::Duration::days(7),
                    revoked_at: None,
                    created_at: now,
                },
            );
        }

        let rows = harness
            .store
            .approval_batches(harness.team, harness.workspace)
            .await
            .expect("the list");
        assert_eq!(
            rows.len(),
            looptake_db::approvals::LIST_LIMIT,
            "the double is not applying the statement's own cap"
        );
        for pair in rows.windows(2) {
            assert!(
                pair[0].id > pair[1].id,
                "the list broke a tie by something other than `id desc`, so the link it drops at \
                 the cap is not the one Postgres drops"
            );
        }
    }

    #[tokio::test]
    async fn the_session_list_ties_by_id_at_its_cap() {
        // The one in this module with no pages. `sessions::SELECT_FOR_USER` is capped at
        // `LIST_LIMIT`, so the cap decides which session is dropped. With a fixed clock every
        // `last_seen_at` is equal, so `id` is the only key that works.
        use crate::store::IdentityStore as _;

        // Above the fixture session's own id or below it, whichever it happens to be: the
        // assertions below are about the seeded run's own ends and hold either way.
        const BASE: u128 = 0xf000_0000_0000_0000_0000_0000_0000_0000;

        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let seeded = looptake_db::sessions::LIST_LIMIT + 5;

        // Pushed in ASCENDING id order, so "the order they went in" and "descending by id"
        // disagree on every pair. A stable sort over one equal key returns the first of those,
        // which is the defect this test exists for and the one the module header describes.
        for index in 0..seeded {
            harness.store.put_session(
                looptake_db::sessions::Session {
                    id: Uuid::from_u128(BASE + index as u128),
                    user_id: harness.user,
                    team_id: Some(harness.team),
                    user_agent: None,
                    ip_address: None,
                    expires_at: now + chrono::Duration::days(30),
                    revoked_at: None,
                    last_seen_at: now,
                    created_at: now,
                },
                vec![u8::try_from(index % 251).unwrap_or(0); 32],
            );
        }

        // An id no row carries, so the "current session first" key selects nothing and only the
        // tiebreak works. The next test covers the pin.
        let rows = harness
            .store
            .user_sessions(harness.user, Uuid::from_u128(1))
            .await
            .expect("the list");
        assert_eq!(
            rows.len(),
            looptake_db::sessions::LIST_LIMIT,
            "the double is not applying the statement's own cap"
        );
        for pair in rows.windows(2) {
            assert!(
                pair[0].id > pair[1].id,
                "the list broke a tie by something other than `id desc`, so the session it drops \
                 at the cap is not the one Postgres drops"
            );
        }

        let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
        assert!(
            ids.contains(&Uuid::from_u128(BASE + (seeded as u128 - 1))),
            "the highest id was dropped at the cap"
        );
        assert!(
            !ids.contains(&Uuid::from_u128(BASE)),
            "the lowest id survived a cap it is over the far side of"
        );

        // And the pin. The row the cap drops above is passed as the current session, and now it
        // must be in the list: first, and exactly once (`order by case when id = $2 then 0 else 1
        // end`).
        let dropped = Uuid::from_u128(BASE);
        let pinned = harness
            .store
            .user_sessions(harness.user, dropped)
            .await
            .expect("the list");
        assert_eq!(pinned.len(), looptake_db::sessions::LIST_LIMIT);
        assert_eq!(pinned[0].id, dropped, "the current session was not pinned");
        assert_eq!(
            pinned.iter().filter(|row| row.id == dropped).count(),
            1,
            "the pin duplicated the row instead of moving it"
        );
        // The pin sorts, it does not filter: the other 99 places are still the top of the same
        // list, in the same order.
        for pair in pinned[1..].windows(2) {
            assert!(pair[0].id > pair[1].id, "the tail lost its tiebreak");
        }
    }

    #[tokio::test]
    async fn the_asset_library_ties_by_id_across_its_page_boundary() {
        let harness = Harness::new().await;
        let filter = || AssetFilter::default();
        let seed = harness
            .store
            .assets(
                harness.team,
                harness.workspace,
                filter(),
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("the fixture asset")
            .items
            .remove(0);
        for id in seeded(looptake_core::AssetId::from_uuid) {
            let mut row = seed.clone();
            row.id = id;
            harness.store.put_asset(row);
        }

        let mut ids = Vec::new();
        for page in [1, 2] {
            let chunk = harness
                .store
                .assets(
                    harness.team,
                    harness.workspace,
                    filter(),
                    Page::new(Some(page), Some(2)),
                )
                .await
                .expect("a page");
            assert_eq!(chunk.total, 4);
            ids.extend(chunk.items.iter().map(|row| row.id.as_uuid()));
        }
        assert_partitioned_and_descending(&ids, "assets::SELECT_ASSETS");
    }

    #[tokio::test]
    async fn the_review_queue_ties_by_id_across_its_page_boundary() {
        // The listing this matters most for. A batch is written by one transaction, so the whole
        // batch shares one `created_at` and the queue is a single tie group rather than a list
        // with occasional ties in it.
        let harness = Harness::new().await;
        let seed = harness
            .store
            .generations(
                harness.team,
                harness.workspace,
                None,
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("the fixture suggestion")
            .items
            .remove(0);
        for id in seeded(looptake_core::GenerationId::from_uuid) {
            let mut row = seed.clone();
            row.id = id;
            harness.store.put_generation(row);
        }

        let mut ids = Vec::new();
        for page in [1, 2] {
            let chunk = harness
                .store
                .generations(
                    harness.team,
                    harness.workspace,
                    None,
                    Page::new(Some(page), Some(2)),
                )
                .await
                .expect("a page");
            assert_eq!(chunk.total, 4);
            ids.extend(chunk.items.iter().map(|row| row.id.as_uuid()));
        }
        assert_partitioned_and_descending(&ids, "generations::SELECT_REVIEW_QUEUE");
    }

    #[tokio::test]
    async fn the_automation_listing_ties_by_id_across_its_page_boundary() {
        let harness = Harness::new().await;
        let seed = harness
            .store
            .automations(
                harness.team,
                harness.workspace,
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("the fixture automation")
            .items
            .remove(0);
        for id in seeded(looptake_core::AutomationId::from_uuid) {
            let mut row = seed.clone();
            row.id = id;
            harness.store.put_automation(row);
        }

        let mut ids = Vec::new();
        for page in [1, 2] {
            let chunk = harness
                .store
                .automations(
                    harness.team,
                    harness.workspace,
                    Page::new(Some(page), Some(2)),
                )
                .await
                .expect("a page");
            assert_eq!(chunk.total, 4);
            ids.extend(chunk.items.iter().map(|row| row.id.as_uuid()));
        }
        assert_partitioned_and_descending(&ids, "automations::SELECT_AUTOMATIONS");
    }

    #[tokio::test]
    async fn the_influencer_listing_ties_by_id_across_its_page_boundary() {
        let harness = Harness::new().await;
        let seed = harness
            .store
            .influencers(
                harness.team,
                harness.workspace,
                None,
                None,
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("the fixture influencer")
            .items
            .remove(0);
        for id in seeded(looptake_core::InfluencerId::from_uuid) {
            let mut row = seed.clone();
            row.id = id;
            harness.store.put_influencer(row);
        }

        let mut ids = Vec::new();
        for page in [1, 2] {
            let chunk = harness
                .store
                .influencers(
                    harness.team,
                    harness.workspace,
                    None,
                    None,
                    Page::new(Some(page), Some(2)),
                )
                .await
                .expect("a page");
            assert_eq!(chunk.total, 4);
            ids.extend(chunk.items.iter().map(|row| row.id.as_uuid()));
        }
        assert_partitioned_and_descending(&ids, "influencers::SELECT_INFLUENCERS");
    }

    #[tokio::test]
    async fn the_video_listing_ties_by_id_across_its_page_boundary() {
        let harness = Harness::new().await;
        let seed = harness
            .store
            .influencer_videos(
                harness.team,
                harness.influencer,
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("the fixture video")
            .items
            .remove(0);
        for id in seeded(looptake_core::VideoId::from_uuid) {
            let mut row = seed.clone();
            row.id = id;
            harness.store.put_video(row);
        }

        let mut ids = Vec::new();
        for page in [1, 2] {
            let chunk = harness
                .store
                .influencer_videos(
                    harness.team,
                    harness.influencer,
                    Page::new(Some(page), Some(2)),
                )
                .await
                .expect("a page");
            assert_eq!(chunk.total, 4);
            ids.extend(chunk.items.iter().map(|row| row.id.as_uuid()));
        }
        assert_partitioned_and_descending(&ids, "influencers::SELECT_VIDEOS");
    }
}

#[cfg(test)]
mod search_tests {
    //! What `?search=` matches, asserted against this store.
    //!
    //! `influencers::SELECT_INFLUENCERS` searches name, description and tags, and
    //! `looptake_db::influencers::tests::the_search_columns_are_the_ones_the_api_publishes` checks
    //! the statement. This keeps the double the same. There is no database in `cargo test`.

    use looptake_db::Page;

    use crate::store::CatalogStore as _;
    use crate::testing::Harness;

    /// The one fixture influencer, given a description and a tag nothing else shares.
    async fn found(harness: &Harness, needle: &str) -> usize {
        harness
            .store
            .influencers(
                harness.team,
                harness.workspace,
                None,
                Some(needle),
                Page::new(Some(1), Some(50)),
            )
            .await
            .expect("a page")
            .items
            .len()
    }

    #[tokio::test]
    async fn a_search_matches_a_description_and_a_tag_and_not_only_a_name() {
        let harness = Harness::new().await;
        let id = harness
            .store
            .influencer_ids()
            .into_iter()
            .next()
            .expect("the fixture influencer");
        harness.store.with_influencer(id, |row| {
            row.name = "Ada".to_owned();
            row.description = Some("a chandler by trade".to_owned());
            row.tags = vec!["evergreen".to_owned()];
        });

        assert_eq!(found(&harness, "ada").await, 1, "the name, case-folded");
        assert_eq!(found(&harness, "chandler").await, 1, "the description");
        assert_eq!(found(&harness, "evergreen").await, 1, "a tag");
        assert_eq!(
            found(&harness, "cooper").await,
            0,
            "a word in none of the three has to match nothing, or the three above prove only that \
             the filter is absent"
        );
    }
}

#[cfg(test)]
mod session_predicate_tests {
    //! What the session statements refuse, asserted against this store.
    //!
    //! Every route resolves its session through `find_session`, which filters on liveness, so no
    //! route test can reach these. `touch_session` must match `TOUCH_SESSION` (`where id = $1 and
    //! revoked_at is null and expires_at > $2`), and `revoke_session` must match `REVOKE_ONE`'s
    //! `and revoked_at is null`.

    use chrono::Duration;
    use uuid::Uuid;

    use crate::store::IdentityStore as _;
    use crate::testing::Harness;

    /// One session row for the harness owner, `offset` from now on its expiry.
    fn put(
        harness: &Harness,
        id: Uuid,
        offset: Duration,
        revoked_at: Option<chrono::DateTime<chrono::Utc>>,
    ) {
        let now = harness.state.clock.now();
        harness.store.put_session(
            looptake_db::sessions::Session {
                id,
                user_id: harness.user,
                team_id: Some(harness.team),
                user_agent: None,
                ip_address: None,
                expires_at: now + offset,
                revoked_at,
                last_seen_at: now - Duration::hours(1),
                created_at: now - Duration::days(2),
            },
            vec![7_u8; 32],
        );
    }

    /// The row this store holds under `id`.
    fn row(harness: &Harness, id: Uuid) -> looptake_db::sessions::Session {
        harness
            .store
            .session_rows()
            .into_iter()
            .find(|row| row.id == id)
            .expect("the seeded row")
    }

    #[tokio::test]
    async fn touching_a_dead_session_does_not_bring_it_back() {
        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let expired = Uuid::from_u128(0x_dead_0001);
        let revoked = Uuid::from_u128(0x_dead_0002);
        let live = Uuid::from_u128(0x_dead_0003);
        put(&harness, expired, -Duration::minutes(1), None);
        put(&harness, revoked, Duration::days(30), Some(now));
        put(&harness, live, Duration::days(30), None);

        let pushed = now + Duration::days(30);
        for id in [expired, revoked, live] {
            harness
                .store
                .touch_session(id, now, pushed)
                .await
                .expect("the store answered");
        }

        assert!(
            !row(&harness, expired).is_live(now),
            "an expired session was slid forward, which Postgres refuses"
        );
        assert!(
            !row(&harness, revoked).is_live(now),
            "a revoked session was slid forward"
        );
        // And the live one is touched, so this is a predicate rather than a method that does
        // nothing — the direction a stricter double would fail in.
        let touched = row(&harness, live);
        assert_eq!(touched.last_seen_at, now);
        assert_eq!(touched.expires_at, pushed);
    }

    #[tokio::test]
    async fn revoking_a_revoked_session_does_not_move_the_stamp() {
        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let id = Uuid::from_u128(0x_dead_0004);
        put(&harness, id, Duration::days(30), None);

        harness
            .store
            .revoke_session(id, now)
            .await
            .expect("the store answered");
        assert_eq!(row(&harness, id).revoked_at, Some(now));

        let later = now + Duration::hours(3);
        harness
            .store
            .revoke_session(id, later)
            .await
            .expect("the store answered");
        assert_eq!(
            row(&harness, id).revoked_at,
            Some(now),
            "the second revoke re-stamped a row `REVOKE_ONE` would not have matched, so the \
             sessions screen would report the wrong time for when the device was signed out"
        );
    }
}

impl Inner {
    fn record_action(&mut self, new: &looptake_db::admin::NewAction, at: DateTime<Utc>) {
        let actor_email = new
            .actor_user_id
            .and_then(|id| self.users.iter().find(|user| user.id == id))
            .map(|user| user.email.clone());
        self.platform_actions.push(looptake_db::admin::Action {
            id: new.id,
            actor_user_id: new.actor_user_id,
            actor_email,
            actor_key_id: new.actor_key_id,
            action: new.action.clone(),
            target_type: new.target_type.clone(),
            target_id: new.target_id.clone(),
            team_id: new.team_id,
            reason: new.reason.clone(),
            metadata: new.metadata.clone(),
            created_at: at,
        });
    }

    fn team_summary(&self, team: &looptake_db::teams::Team) -> looptake_db::admin::TeamSummary {
        looptake_db::admin::TeamSummary {
            id: team.id,
            name: team.name.clone(),
            slug: team.slug.clone(),
            plan: self
                .subscriptions
                .get(&team.id)
                .map(|row| row.plan.as_str().to_owned()),
            usage_micros: self.books.get(&team.id).map_or(0, |book| book.used),
            members: i64::try_from(
                self.members
                    .iter()
                    .filter(|row| row.team_id == team.id)
                    .count(),
            )
            .unwrap_or(i64::MAX),
            subscription_status: self
                .subscriptions
                .get(&team.id)
                .map(|row| row.status.as_str().to_owned()),
            created_at: team.created_at,
        }
    }
}

/// `ilike '%term%'` on a lowercased haystack.
fn matches_term(term: Option<&str>, fields: &[Option<&str>], id: Uuid) -> bool {
    let Some(term) = term else { return true };
    let needle = term.to_lowercase();
    id.to_string() == term
        || fields
            .iter()
            .flatten()
            .any(|field| field.to_lowercase().contains(&needle))
}

fn admin_limit(limit: i64) -> usize {
    usize::try_from(limit.clamp(1, looptake_db::admin::MAX_LIMIT)).unwrap_or(0)
}

#[async_trait::async_trait]
impl super::AdminStore for MemoryStore {
    async fn admin_overview(&self, since: DateTime<Utc>) -> Result<looptake_db::admin::Overview> {
        let inner = self.inner.lock();
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let live = || inner.users.iter().filter(|user| user.deleted_at.is_none());
        let used: i64 = inner
            .books
            .values()
            .flat_map(|book| book.rows.iter())
            .filter(|row| row.created_at >= since)
            .map(|row| row.micros)
            .sum();
        let jobs = |status: looptake_db::enums::JobStatus| {
            count(inner.jobs.iter().filter(|row| row.status == status).count())
        };
        Ok(looptake_db::admin::Overview {
            users_total: count(live().count()),
            users_admins: count(live().filter(|user| user.is_platform_admin).count()),
            users_disabled: count(live().filter(|user| user.disabled_at.is_some()).count()),
            users_new: count(live().filter(|user| user.created_at >= since).count()),
            teams_total: count(
                inner
                    .teams
                    .iter()
                    .filter(|team| team.deleted_at.is_none())
                    .count(),
            ),
            subscriptions_active: count(
                inner
                    .subscriptions
                    .values()
                    .filter(|row| row.status != looptake_core::SubscriptionStatus::Canceled)
                    .count(),
            ),
            usage_micros: used,
            jobs_pending: jobs(looptake_db::enums::JobStatus::Pending),
            jobs_running: jobs(looptake_db::enums::JobStatus::Running),
            jobs_dead: jobs(looptake_db::enums::JobStatus::Dead),
            generations_recent: count(
                inner
                    .generations
                    .iter()
                    .filter(|row| row.created_at >= since)
                    .count(),
            ),
        })
    }

    async fn admin_users(
        &self,
        term: Option<&str>,
        limit: i64,
    ) -> Result<Vec<looptake_db::users::User>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .users
            .iter()
            .filter(|user| {
                matches_term(
                    term,
                    &[Some(&user.email), user.display_name.as_deref()],
                    user.id.as_uuid(),
                )
            })
            .cloned()
            .collect();
        rows.sort_by_key(|user| (Reverse(user.created_at), Reverse(user.id)));
        rows.truncate(admin_limit(limit));
        Ok(rows)
    }

    async fn admin_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>> {
        Ok(self
            .inner
            .lock()
            .users
            .iter()
            .find(|user| user.id == id)
            .cloned())
    }

    async fn admin_user_teams(&self, id: UserId) -> Result<Vec<looptake_db::admin::UserTeam>> {
        let inner = self.inner.lock();
        Ok(inner
            .members
            .iter()
            .filter(|row| row.user_id == id)
            .filter_map(|row| {
                inner
                    .teams
                    .iter()
                    .find(|team| team.id == row.team_id)
                    .map(|team| looptake_db::admin::UserTeam {
                        team_id: team.id,
                        name: team.name.clone(),
                        role: row.role,
                    })
            })
            .collect())
    }

    async fn admin_live_sessions(&self, id: UserId, now: DateTime<Utc>) -> Result<i64> {
        let inner = self.inner.lock();
        Ok(i64::try_from(
            inner
                .sessions
                .iter()
                .filter(|(session, _)| session.user_id == id && session.is_live(now))
                .count(),
        )
        .unwrap_or(i64::MAX))
    }

    async fn admin_set_disabled(
        &self,
        id: UserId,
        at: Option<DateTime<Utc>>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(user) = inner
            .users
            .iter_mut()
            .find(|user| user.id == id && user.deleted_at.is_none())
        else {
            return Ok(false);
        };
        user.disabled_at = at;
        inner.record_action(action, now);
        Ok(true)
    }

    async fn admin_revoke_sessions(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<u64> {
        let mut inner = self.inner.lock();
        let mut revoked = 0_u64;
        for (session, _) in &mut inner.sessions {
            if session.user_id == id && session.revoked_at.is_none() {
                session.revoked_at = Some(at);
                revoked += 1;
            }
        }
        inner.record_action(action, at);
        Ok(revoked)
    }

    async fn set_platform_admin(&self, id: UserId, admin: bool) -> Result<bool> {
        let mut inner = self.inner.lock();
        Ok(inner
            .users
            .iter_mut()
            .find(|user| user.id == id && user.deleted_at.is_none())
            .is_some_and(|user| {
                let changed = user.is_platform_admin != admin;
                user.is_platform_admin = admin;
                changed
            }))
    }

    async fn any_account(&self) -> Result<bool> {
        Ok(!self.inner.lock().users.is_empty())
    }

    async fn grant_first_admin(&self, id: UserId) -> Result<bool> {
        let mut inner = self.inner.lock();
        if inner.users.iter().any(|user| user.id != id) {
            return Ok(false);
        }
        Ok(inner
            .users
            .iter_mut()
            .find(|user| user.id == id && user.deleted_at.is_none() && !user.is_platform_admin)
            .is_some_and(|user| {
                user.is_platform_admin = true;
                true
            }))
    }

    async fn admin_teams(
        &self,
        term: Option<&str>,
        limit: i64,
    ) -> Result<Vec<looptake_db::admin::TeamSummary>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .teams
            .iter()
            .filter(|team| team.deleted_at.is_none())
            .filter(|team| {
                matches_term(
                    term,
                    &[Some(&team.name), Some(&team.slug)],
                    team.id.as_uuid(),
                )
            })
            .map(|team| inner.team_summary(team))
            .collect();
        rows.sort_by_key(|team| (Reverse(team.created_at), Reverse(team.id)));
        rows.truncate(admin_limit(limit));
        Ok(rows)
    }

    async fn admin_team(&self, id: TeamId) -> Result<Option<looptake_db::admin::TeamSummary>> {
        let inner = self.inner.lock();
        Ok(inner
            .teams
            .iter()
            .find(|team| team.id == id)
            .map(|team| inner.team_summary(team)))
    }

    async fn admin_team_members(
        &self,
        id: TeamId,
    ) -> Result<Vec<looptake_db::admin::TeamMemberRow>> {
        let inner = self.inner.lock();
        Ok(inner
            .members
            .iter()
            .filter(|row| row.team_id == id)
            .filter_map(|row| {
                inner
                    .users
                    .iter()
                    .find(|user| user.id == row.user_id)
                    .map(|user| looptake_db::admin::TeamMemberRow {
                        user_id: user.id,
                        email: user.email.clone(),
                        role: row.role,
                    })
            })
            .collect())
    }

    async fn admin_team_usage(
        &self,
        id: TeamId,
        limit: i64,
    ) -> Result<Vec<looptake_db::usage::UsageEntry>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .books
            .get(&id)
            .map_or_default(|book| book.rows.clone());
        rows.sort_by_key(|row| (Reverse(row.created_at), Reverse(row.id)));
        rows.truncate(admin_limit(limit));
        Ok(rows)
    }

    async fn admin_set_plan(
        &self,
        team: TeamId,
        grant: Option<&looptake_db::subscriptions::Grant>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<()> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.teams.iter().any(|row| row.id == team) {
            return missing();
        }
        let stripe_live = inner.subscriptions.get(&team).is_some_and(|row| {
            row.stripe_id().is_some() && row.status != looptake_core::SubscriptionStatus::Canceled
        });
        match grant {
            Some(_) if stripe_live => {
                return Err(DbError::Conflict {
                    constraint: looptake_db::subscriptions::STRIPE_LIVE.to_owned(),
                });
            }
            Some(grant) => {
                inner.subscriptions.insert(
                    team,
                    looptake_core::Subscription {
                        plan: grant.plan,
                        interval: looptake_core::Interval::Monthly,
                        seats: grant.seats,
                        status: looptake_core::SubscriptionStatus::Active,
                        source: looptake_core::Source::Grant,
                        started_at: now,
                        period_start: now,
                        period_end: grant.until,
                        budget_override: grant.budget_override,
                        parallel_jobs_override: grant.parallel_jobs_override,
                    },
                );
            }
            None => {
                if inner
                    .subscriptions
                    .get(&team)
                    .is_some_and(|row| row.source == looptake_core::Source::Grant)
                {
                    inner.subscriptions.remove(&team);
                }
            }
        }
        inner.record_action(action, now);
        Ok(())
    }

    async fn admin_jobs(
        &self,
        filter: &looptake_db::admin::JobFilter,
    ) -> Result<Vec<looptake_db::jobs::Job>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .jobs
            .iter()
            .filter(|row| {
                filter
                    .status
                    .as_deref()
                    .is_none_or(|status| row.status.as_str() == status)
            })
            .filter(|row| {
                filter
                    .kind
                    .as_deref()
                    .is_none_or(|kind| row.new.kind == kind)
            })
            .filter(|row| filter.team.is_none_or(|team| row.team == Some(team)))
            .map(QueuedJob::row)
            .collect();
        rows.sort_by_key(|row| (Reverse(row.created_at), Reverse(row.id)));
        rows.truncate(admin_limit(filter.limit));
        Ok(rows)
    }

    async fn admin_job(&self, id: JobId) -> Result<Option<looptake_db::jobs::Job>> {
        Ok(self
            .inner
            .lock()
            .jobs
            .iter()
            .find(|row| row.new.id == id)
            .map(QueuedJob::row))
    }

    async fn admin_retry_job(
        &self,
        id: JobId,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .jobs
            .iter_mut()
            .find(|row| row.new.id == id && row.status == looptake_db::enums::JobStatus::Dead)
        else {
            return Ok(false);
        };
        row.status = looptake_db::enums::JobStatus::Pending;
        row.attempts = 0;
        row.finished_at = None;
        inner.record_action(action, now);
        Ok(true)
    }

    async fn admin_cancel_job(
        &self,
        id: JobId,
        reason: &str,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .jobs
            .iter_mut()
            .find(|row| row.new.id == id && row.status == looptake_db::enums::JobStatus::Pending)
        else {
            return Ok(false);
        };
        row.status = looptake_db::enums::JobStatus::Dead;
        row.last_error = Some(format!("cancelled by an operator: {reason}"));
        row.finished_at = Some(now);
        inner.record_action(action, now);
        Ok(true)
    }

    async fn admin_audit(
        &self,
        team: Option<TeamId>,
        action: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(TeamId, looptake_db::audit::AuditEntry)>> {
        let inner = self.inner.lock();
        let mut rows: Vec<_> = inner
            .audit
            .iter()
            .filter(|(owner, _)| team.is_none_or(|team| *owner == team))
            .filter(|(_, entry)| action.is_none_or(|action| entry.action == action))
            .cloned()
            .collect();
        rows.sort_by_key(|(_, entry)| (Reverse(entry.created_at), Reverse(entry.id)));
        rows.truncate(admin_limit(limit));
        Ok(rows)
    }

    async fn admin_actions(&self, limit: i64) -> Result<Vec<looptake_db::admin::Action>> {
        let inner = self.inner.lock();
        let mut rows = inner.platform_actions.clone();
        rows.sort_by_key(|row| (Reverse(row.created_at), Reverse(row.id)));
        rows.truncate(admin_limit(limit));
        Ok(rows)
    }

    async fn admin_flags(&self) -> Result<Vec<looptake_db::admin::Flag>> {
        Ok(self.inner.lock().flags.values().cloned().collect())
    }

    async fn admin_set_flag(
        &self,
        key: &str,
        value: &serde_json::Value,
        by: Option<UserId>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<looptake_db::admin::Flag> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let flag = looptake_db::admin::Flag {
            key: key.to_owned(),
            value: value.clone(),
            updated_by: by,
            updated_at: now,
        };
        inner.flags.insert(key.to_owned(), flag.clone());
        inner.record_action(action, now);
        Ok(flag)
    }
}
