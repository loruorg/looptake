//! The worker's ports, over the API's store.
//!
//! In production `apps/api` and `apps/worker` share one Postgres. This adapter puts one in-memory
//! database behind both trait families, so the rows the API writes are the rows the consumers read.
//! It enforces the real rules: the publish compare-and-set (of two racing callers, exactly one gets
//! `Claimed`), one settlement per reference, and tenancy (another team's row is `NotFound`). `ViceVox`
//! tokens are sealed and opened with the real `Connector`, so a binding mismatch fails here.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use looptake_agent::UsedAngle;
use looptake_api::store::{
    CatalogStore as _, ContentStore as _, ScheduleStore as _, TenantStore as _,
};
use looptake_core::{
    AccountId, AutomationId, AutomationStatus, BrandContext, Clock, ContentId, GenerationStatus,
    InfluencerId, JobId, Platform, PostId, PostStatus, RenderStatus, TeamId, Trend, VideoId,
    VideoStatus, WorkspaceId,
};
use looptake_db::content::Content;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::posts::{PostTarget, derive_status};
use looptake_db::trends::NewObservation;
use looptake_db::{DbError, JobStatus};
use looptake_providers::{
    AccountCredentials, ApiKey, ConnectionError, Connector, ProviderError, PublishHandle,
    SealPurpose, Sealer,
};
use looptake_worker::{
    AccountStore, AnalyticsSnapshot, AssetStore, AssetSubject, AttemptOutcome, AttemptVerdict,
    AutomationStore, AutomationSubject, BrandStore, ContentStore, DeliveryProgress, HoldReason,
    InfluencerStore, InfluencerSubject, JobQueue, PendingDelivery, PlannedPost, PostStore,
    PublishOutcome, ReadyRender, ReadyVideo, RenderClaim, ReviewedSuggestion, SessionStore,
    Settlement, StalledRender, StalledWork, StudioJob, TargetClaim, TrendStore, UsageStore,
    VideoSubject, WebhookEndpoint, WebhookStore, WorkerError, WorkerResult,
};
use parking_lot::Mutex;
use uuid::Uuid;

use looptake_worker::ports::{
    BrandWrite, Housekeeping, NO_ACCESS_TOKEN, PlannedGeneration, PublishPlan, PublishTarget,
    StaleBrand,
};

/// One in-memory database, behind both crates' ports.
pub struct Bridge {
    store: Arc<looptake_api::store::MemoryStore>,
    clock: Arc<dyn Clock>,
    /// The `job_queue` table's leasing half: lease, attempt counter and dead-letter status.
    /// [`Self::sync`] makes queued jobs claimable; it runs inside `claim`.
    jobs: Mutex<BTreeMap<Uuid, Job>>,
    /// Trend observations, which belong to no tenant and which the API store keeps read-only.
    trends: Mutex<Vec<NewObservation>>,
    /// Opens the webhook signing secret `apps/api` sealed. Built from the same application key the
    /// `AppState` uses, so one side's ciphertext must be the other side's plaintext.
    sealer: Sealer,
    /// Opens and refreshes the `ViceVox` tokens `apps/api` sealed. Kept apart from
    /// [`Self::sealer`], as in `apps/worker::PgStore`.
    connector: Arc<Connector>,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("jobs", &self.jobs.lock().len())
            .finish_non_exhaustive()
    }
}

impl Bridge {
    /// A bridge over `store`.
    #[must_use]
    pub fn new(
        store: Arc<looptake_api::store::MemoryStore>,
        clock: Arc<dyn Clock>,
        sealer: Sealer,
        connector: Arc<Connector>,
    ) -> Self {
        Self {
            store,
            clock,
            jobs: Mutex::new(BTreeMap::new()),
            trends: Mutex::new(Vec::new()),
            sealer,
            connector,
        }
    }

    /// The team's allowance at `at`, as the API works it out: plans, since the world sells them.
    async fn terms(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::usage::Terms> {
        use looptake_api::store::UsageStore as _;
        let loaded = self.store.subscription(team).await?;
        Ok(looptake_db::usage::Terms::of(
            &loaded.allowance(looptake_core::BillingMode::Plans, at),
        ))
    }

    /// One account of this team, or the not-found every tenancy answer here uses.
    async fn account_row(
        &self,
        team: TeamId,
        account: AccountId,
    ) -> WorkerResult<looptake_db::accounts::SocialAccount> {
        let rows = self
            .store
            .accounts_by_id(team, &[account])
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the connected account",
            })?;
        rows.into_iter().next().ok_or(WorkerError::Missing {
            subject: "the connected account",
        })
    }

    /// Move everything the API has queued into the claimable half of the queue.
    fn sync(&self) {
        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        for (team, new) in self.store.drain_queued_jobs() {
            // One live job per dedupe key, matching `job_queue_dedupe_key`.
            if let Some(key) = &new.dedupe_key
                && jobs.values().any(|job| {
                    job.dedupe_key.as_ref() == Some(key) && job.status.holds_dedupe_key()
                })
            {
                continue;
            }
            jobs.insert(
                new.id.as_uuid(),
                Job {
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
                },
            );
        }

        // `POST /posts/{id}/reschedule` also moves the queued publisher, as
        // `looptake_reschedule_job` does: this key, this team, and `pending` only (a leased job's
        // `run_at` no longer schedules anything). Without this a pulled-forward post would publish
        // at the old time.
        for (team, key, run_at) in self.store.drain_rescheduled() {
            for job in jobs.values_mut() {
                if job.team_id == team
                    && job.dedupe_key.as_deref() == Some(key.as_str())
                    && job.status == JobStatus::Pending
                {
                    job.run_at = run_at;
                    job.updated_at = now;
                }
            }
        }
    }

    /// Every job in the queue, whatever its status.
    #[must_use]
    pub fn queued(&self) -> Vec<Job> {
        self.sync();
        self.jobs.lock().values().cloned().collect()
    }

    /// Move a queued job to the front, for a scenario that must choose which of several equal
    /// jobs runs first rather than leave it to their random ids.
    pub fn prioritise(&self, id: JobId) {
        self.sync();
        if let Some(job) = self.jobs.lock().get_mut(&id.as_uuid()) {
            job.priority = 0;
        }
    }

    /// One job as stored, for a test that wants to see how it ended.
    #[must_use]
    pub fn job(&self, id: JobId) -> Option<Job> {
        self.jobs.lock().get(&id.as_uuid()).cloned()
    }

    /// The team a post belongs to, or a not-found.
    async fn post_team(&self, team: TeamId, post: PostId) -> WorkerResult<()> {
        self.store
            .post(team, post)
            .await
            .map(|_| ())
            .map_err(|_| WorkerError::Missing {
                subject: "the post",
            })
    }
}

// ─────────────────────────────── the queue ───────────────────────────────

#[async_trait]
impl JobQueue for Bridge {
    async fn claim(
        &self,
        worker_id: &str,
        lease: Duration,
        kinds: Option<&[String]>,
    ) -> WorkerResult<Option<Job>> {
        if worker_id.is_empty() {
            return Err(WorkerError::Database(DbError::InvalidRow {
                detail: "a worker must identify itself to claim a job".to_owned(),
            }));
        }
        self.sync();

        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        let mut ready: Vec<&mut Job> = jobs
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
        job.attempts += 1;
        job.updated_at = now;
        Ok(Some(job.clone()))
    }

    async fn heartbeat(&self, id: JobId, worker_id: &str, lease: Duration) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        let Some(job) = jobs.get_mut(&id.as_uuid()) else {
            return Ok(false);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(false);
        }
        job.lease_expires_at = Some(now + chrono::TimeDelta::from_std(lease).unwrap_or_default());
        Ok(true)
    }

    async fn complete(
        &self,
        id: JobId,
        worker_id: &str,
        result: Option<&serde_json::Value>,
    ) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        let Some(job) = jobs.get_mut(&id.as_uuid()) else {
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
        let mut jobs = self.jobs.lock();
        let Some(job) = jobs.get_mut(&id.as_uuid()) else {
            return Ok(None);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(None);
        }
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
        Ok(Some(job.status))
    }

    async fn bury(&self, id: JobId, worker_id: &str, error: &str) -> WorkerResult<bool> {
        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        let Some(job) = jobs.get_mut(&id.as_uuid()) else {
            return Ok(false);
        };
        if job.status != JobStatus::Running || job.locked_by.as_deref() != Some(worker_id) {
            return Ok(false);
        }
        job.status = JobStatus::Dead;
        job.last_error = Some(error.to_owned());
        job.locked_by = None;
        job.lease_expires_at = None;
        job.finished_at = Some(now);
        Ok(true)
    }

    /// Reclaim expired leases, burying the ones with no attempts left, as
    /// `looptake_reclaim_expired_jobs` does. Without the burial no lost job is reachable here.
    ///
    /// Not modelled: the SQL also pushes `run_at` out by exponential backoff, so a reclaimed job
    /// is claimable at once here and not in production.
    async fn reclaim_expired(&self, limit: i32) -> WorkerResult<i32> {
        let now = self.clock.now();
        let mut jobs = self.jobs.lock();
        let mut moved = 0_i32;
        for job in jobs.values_mut() {
            if moved >= limit.max(1) {
                break;
            }
            if job.status != JobStatus::Running
                || job.lease_expires_at.is_none_or(|expiry| expiry >= now)
            {
                continue;
            }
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
        self.sync();
        let mut jobs = self.jobs.lock();
        if let Some(key) = &new.dedupe_key
            && let Some(existing) = jobs
                .values()
                .find(|job| job.dedupe_key.as_ref() == Some(key) && job.status.holds_dedupe_key())
        {
            return Ok(existing.id);
        }
        jobs.insert(
            new.id.as_uuid(),
            Job {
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
            },
        );
        Ok(new.id)
    }
}

// ─────────────────────────────── content ───────────────────────────────

#[async_trait]
impl ContentStore for Bridge {
    async fn load(&self, team: TeamId, id: ContentId) -> WorkerResult<Content> {
        self.store
            .content(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the content row",
            })
    }

    async fn begin_render(&self, team: TeamId, id: ContentId) -> WorkerResult<RenderClaim> {
        let row = ContentStore::load(self, team, id).await?;
        match row.render_status {
            RenderStatus::Ready => Ok(RenderClaim::AlreadyReady),
            RenderStatus::Failed => Ok(RenderClaim::AlreadyFailed),
            // A row already `rendering` is this job's own earlier attempt: a render is a pure
            // function of its deck and its output is content-addressed, so there is nothing to undo.
            RenderStatus::Rendering => Ok(RenderClaim::Proceed),
            RenderStatus::Pending => {
                let next = RenderStatus::Pending.transition_to(RenderStatus::Rendering)?;
                self.store.with_content(id, |content| {
                    content.render_status = next;
                });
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
        let row = ContentStore::load(self, team, id).await?;
        let next = row.render_status.transition_to(RenderStatus::Ready)?;
        self.store.with_content(id, |content| {
            content.render_status = next;
            content.media.clone_from(&ready.media);
            content.output_url = Some(ready.output_url.clone());
            content.thumbnail_url.clone_from(&ready.thumbnail_url);
            content.storage_key = Some(ready.storage_key.clone());
            content.duration_ms = ready.duration_ms;
            content.rendered_at = Some(ready.at);
            content.last_error = None;
            content.updated_at = ready.at;
        });
        Ok(())
    }

    async fn fail_render(&self, team: TeamId, id: ContentId, error: &str) -> WorkerResult<()> {
        let row = ContentStore::load(self, team, id).await?;
        if row.render_status == RenderStatus::Failed {
            // Tolerated: the refund job can arrive after the render job marked the row, and a
            // second writer of the same fact must not turn a completed refund into a retried one.
            return Ok(());
        }
        let next = row.render_status.transition_to(RenderStatus::Failed)?;
        let at = self.clock.now();
        self.store.with_content(id, |content| {
            content.render_status = next;
            content.last_error = Some(error.to_owned());
            content.updated_at = at;
        });
        Ok(())
    }

    async fn studio_job(&self, team: TeamId, content: ContentId) -> WorkerResult<StudioJob> {
        // The content read is the tenancy check: a studio row is reached through the piece it
        // produces, and that piece is team-scoped.
        let row = ContentStore::load(self, team, content).await?;
        let studio = self.store.studio_row(content).ok_or(WorkerError::Missing {
            subject: "the studio render",
        })?;
        Ok(StudioJob {
            id: studio.id,
            content_id: content,
            workspace_id: row.workspace_id,
            kind: studio.kind.as_str().to_owned(),
            request: studio.request,
            status: studio.status,
            provider_job_id: studio.provider_job_id,
            usage_micros: studio.usage_micros,
        })
    }

    async fn record_studio_submission(
        &self,
        team: TeamId,
        content: ContentId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        ContentStore::load(self, team, content).await?;
        let current =
            self.store
                .studio_row(content)
                .map(|row| row.status)
                .ok_or(WorkerError::Missing {
                    subject: "the studio render",
                })?;
        // `pending → rendering` with the provider's id, in one step as `claim_studio_render` does;
        // otherwise the settle would be an illegal transition.
        let next = match current {
            RenderStatus::Pending => {
                RenderStatus::Pending.transition_to(RenderStatus::Rendering)?
            }
            other => other,
        };
        self.store.with_studio(content, |row| {
            row.status = next;
            row.provider = Some(provider.to_owned());
            row.provider_job_id = Some(job_id.to_owned());
        });
        Ok(())
    }

    async fn settle_studio(
        &self,
        team: TeamId,
        content: ContentId,
        status: RenderStatus,
        error: Option<&str>,
    ) -> WorkerResult<()> {
        ContentStore::load(self, team, content).await?;
        let current =
            self.store
                .studio_row(content)
                .map(|row| row.status)
                .ok_or(WorkerError::Missing {
                    subject: "the studio render",
                })?;
        if current == status {
            return Ok(());
        }
        let next = current.transition_to(status)?;
        self.store.with_studio(content, |row| {
            row.status = next;
            row.last_error = error.map(ToOwned::to_owned);
        });
        Ok(())
    }

    async fn stalled(&self, team: TeamId, limit: i64) -> WorkerResult<Vec<StalledRender>> {
        Ok(self
            .store
            .stalled_content(team, limit)
            .into_iter()
            .map(|row| {
                // The deck first and the studio row second, in `PgStore::stalled`'s order:
                // `render.rs` refuses a row with no deck, so the deck decides which consumer owns it.
                let work = if row.deck.is_some() {
                    StalledWork::Deck
                } else if let Some(studio) = self.store.studio_row(row.id) {
                    StalledWork::Studio {
                        studio_render_id: studio.id,
                    }
                } else {
                    StalledWork::Fetched
                };
                StalledRender {
                    id: row.id,
                    workspace_id: row.workspace_id,
                    status: row.render_status,
                    work,
                }
            })
            .collect())
    }
}

#[async_trait]
impl AssetStore for Bridge {
    async fn asset(&self, team: TeamId, id: looptake_core::AssetId) -> WorkerResult<AssetSubject> {
        // Read off the store's row directly (no `assets::fetch` on the API store trait); the
        // tenancy check is the same: the asset's workspace must be the caller's.
        let row = self.store.asset_row(id).ok_or(WorkerError::Missing {
            subject: "the asset",
        })?;
        self.store
            .workspace(team, row.workspace_id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the asset",
            })?;
        Ok(AssetSubject {
            id: row.id,
            workspace_id: row.workspace_id,
            url: row.url,
            kind: row.kind,
            bytes: row.bytes,
            storage_key: row.storage_key,
            source: row.source,
        })
    }

    async fn record_object(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        storage_key: &str,
        url: &str,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> WorkerResult<()> {
        AssetStore::asset(self, team, id).await?;
        self.store.with_asset(id, |row| {
            // All three, unconditionally, as `RECORD_OBJECT` writes them: one fact about where the
            // bytes are.
            row.storage_key = Some(storage_key.to_owned());
            url.clone_into(&mut row.url);
            row.url_expires_at = expires_at;
        });
        Ok(())
    }

    async fn record_probe(
        &self,
        team: TeamId,
        id: looptake_core::AssetId,
        probe: &looptake_db::assets::Probe,
        kind: Option<looptake_db::enums::AssetKind>,
    ) -> WorkerResult<()> {
        AssetStore::asset(self, team, id).await?;
        self.store.with_asset(id, |row| {
            // `coalesce`, as `RECORD_PROBE` writes it: a probe that read the size and not the
            // dimensions must not null out what an earlier attempt managed to read.
            row.bytes = probe.bytes.or(row.bytes);
            row.width = probe.width.or(row.width);
            row.height = probe.height.or(row.height);
            row.duration_ms = probe.duration_ms.or(row.duration_ms);
            if let Some(digest) = probe.checksum {
                row.checksum = Some(digest.iter().fold(
                    String::with_capacity(64),
                    |mut out, byte| {
                        use std::fmt::Write as _;
                        let _ = write!(out, "{byte:02x}");
                        out
                    },
                ));
            }
            if let Some(kind) = kind {
                row.kind = kind;
            }
        });
        Ok(())
    }
}

/// The claim decision both influencer renders make, from a [`VideoStatus`].
///
/// The same three answers `ContentStore::begin_render` gives: `queued → processing` proceeds, an
/// in-flight `processing` is a reclaim and proceeds, and the two terminal states do not run.
fn influencer_claim(status: VideoStatus) -> WorkerResult<(RenderClaim, VideoStatus)> {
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
impl InfluencerStore for Bridge {
    async fn influencer(&self, team: TeamId, id: InfluencerId) -> WorkerResult<InfluencerSubject> {
        // The store's own team-scoped read is the tenancy check, exactly as row-level security is
        // in production: another team's influencer is `NotFound`, not `Forbidden`.
        let row = self
            .store
            .influencer(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the influencer",
            })?;
        Ok(InfluencerSubject {
            id: row.id,
            workspace_id: row.workspace_id,
            name: row.name,
            image_url: row.image_url,
            description: row.description,
            gender: row.gender,
            age: row.age,
            ethnicity: row.ethnicity,
            voice_id: row.voice_id,
            status: row.status,
            provider_job_id: row.provider_job_id,
        })
    }

    async fn begin_preview(&self, team: TeamId, id: InfluencerId) -> WorkerResult<RenderClaim> {
        let current = InfluencerStore::influencer(self, team, id).await?.status;
        let (claim, next) = influencer_claim(current)?;
        let at = self.clock.now();
        self.store.with_influencer(id, |row| {
            row.status = next;
            row.updated_at = at;
        });
        Ok(claim)
    }

    async fn record_preview_submission(
        &self,
        team: TeamId,
        id: InfluencerId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        InfluencerStore::influencer(self, team, id).await?;
        self.store.with_influencer(id, |row| {
            // First writer wins, as `claim_preview_render`'s `provider_job_id is null` does it.
            if row.provider_job_id.is_none() {
                row.provider = Some(provider.to_owned());
                row.provider_job_id = Some(job_id.to_owned());
            }
        });
        Ok(())
    }

    async fn finish_preview(
        &self,
        team: TeamId,
        id: InfluencerId,
        preview_video_url: &str,
        voice_id: Option<&str>,
    ) -> WorkerResult<()> {
        let current = InfluencerStore::influencer(self, team, id).await?.status;
        let next = current.transition_to(VideoStatus::Ready)?;
        let at = self.clock.now();
        self.store.with_influencer(id, |row| {
            row.status = next;
            row.preview_video_url = Some(preview_video_url.to_owned());
            if let Some(voice) = voice_id {
                row.voice_id = Some(voice.to_owned());
            }
            row.last_error = None;
            row.updated_at = at;
        });
        Ok(())
    }

    async fn fail_preview(&self, team: TeamId, id: InfluencerId, error: &str) -> WorkerResult<()> {
        let current = InfluencerStore::influencer(self, team, id).await?.status;
        if current == VideoStatus::Failed {
            return Ok(());
        }
        let next = current.transition_to(VideoStatus::Failed)?;
        let at = self.clock.now();
        self.store.with_influencer(id, |row| {
            row.status = next;
            row.last_error = Some(error.to_owned());
            row.updated_at = at;
        });
        Ok(())
    }

    async fn video(&self, team: TeamId, id: VideoId) -> WorkerResult<VideoSubject> {
        let row = self
            .store
            .video(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the influencer video",
            })?;
        Ok(VideoSubject {
            id: row.id,
            workspace_id: row.workspace_id,
            influencer_id: row.influencer_id,
            script: row.script,
            language: row.language,
            duration_s: row.duration_s,
            status: row.status,
            usage_micros: row.usage_micros,
            provider_job_id: row.provider_job_id,
        })
    }

    async fn begin_video(&self, team: TeamId, id: VideoId) -> WorkerResult<RenderClaim> {
        let current = InfluencerStore::video(self, team, id).await?.status;
        let (claim, next) = influencer_claim(current)?;
        let at = self.clock.now();
        self.store.with_video(id, |row| {
            row.status = next;
            row.updated_at = at;
        });
        Ok(claim)
    }

    async fn record_video_submission(
        &self,
        team: TeamId,
        id: VideoId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        InfluencerStore::video(self, team, id).await?;
        self.store.with_video(id, |row| {
            if row.provider_job_id.is_none() {
                row.provider = Some(provider.to_owned());
                row.provider_job_id = Some(job_id.to_owned());
            }
        });
        Ok(())
    }

    async fn finish_video(
        &self,
        team: TeamId,
        id: VideoId,
        ready: &ReadyVideo,
    ) -> WorkerResult<()> {
        let current = InfluencerStore::video(self, team, id).await?.status;
        let next = current.transition_to(VideoStatus::Ready)?;
        let at = self.clock.now();
        self.store.with_video(id, |row| {
            row.status = next;
            row.video_url = Some(ready.video_url.clone());
            row.thumbnail_url.clone_from(&ready.thumbnail_url);
            // The delivered duration and the charge computed from it, written together, so billing
            // reconciliation never sees `ready` with the estimate.
            row.duration_s = ready.duration_s;
            row.usage_micros = ready.usage_micros;
            row.last_error = None;
            row.updated_at = at;
        });
        Ok(())
    }

    async fn fail_video(&self, team: TeamId, id: VideoId, error: &str) -> WorkerResult<()> {
        let current = InfluencerStore::video(self, team, id).await?.status;
        if current == VideoStatus::Failed {
            return Ok(());
        }
        let next = current.transition_to(VideoStatus::Failed)?;
        let at = self.clock.now();
        self.store.with_video(id, |row| {
            row.status = next;
            row.last_error = Some(error.to_owned());
            row.updated_at = at;
        });
        Ok(())
    }
}

#[async_trait]
impl BrandStore for Bridge {
    async fn save(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        id: Uuid,
        context: &BrandContext,
    ) -> WorkerResult<BrandWrite> {
        // Through the store's own scoped read, so a job stamped for the wrong team cannot write a
        // brand context into another customer's workspace.
        self.store
            .brand_context(team, workspace)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the workspace",
            })?;
        let stored = self
            .store
            .brand_context(team, workspace)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the workspace",
            })?;
        let now = self.clock.now();

        // The branch, through `looptake_worker::brand_context_unchanged`, so all three
        // implementations ask one function and "nothing changed" is reachable here.
        if let Some(row) = stored.as_ref()
            && looptake_worker::brand_context_unchanged(&row.context, context)
        {
            // `mark_refreshed`'s half: the date moves and the thirteen content columns do not.
            // Written onto the stored row so the two branches leave different state.
            let mut kept = row.clone();
            kept.context.refreshed_at = context.refreshed_at;
            kept.updated_at = now;
            self.store.upsert_brand(workspace, kept);
            return Ok(BrandWrite::Unchanged);
        }

        self.store.upsert_brand(
            workspace,
            looptake_db::brand::StoredBrandContext {
                // `INSERT_CONTEXT`'s `on conflict` clause does not set `id`, so a re-analysis keeps
                // the id the row already had; `id` is used only when the row is new.
                id: stored.as_ref().map_or(id, |row| row.id),
                context: context.clone(),
                created_at: stored.as_ref().map_or(now, |row| row.created_at),
                updated_at: now,
            },
        );
        Ok(BrandWrite::Rewritten)
    }

    /// Workspaces whose brand context is stale, as `SELECT_STALE` reads them:
    /// `refreshed_at < $1`, `order by refreshed_at, id`, `limit $2`.
    ///
    /// Tenancy comes from scoped reads: the team's own workspaces through
    /// [`TenantStore::workspaces`], then [`looptake_api::store::CatalogStore::brand_context`].
    async fn stale(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<StaleBrand>> {
        let workspaces = self
            .store
            .workspaces(team)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the team",
            })?;

        let mut due: Vec<(DateTime<Utc>, Uuid, StaleBrand)> = Vec::new();
        for workspace in workspaces {
            let Some(stored) =
                self.store
                    .brand_context(team, workspace.id)
                    .await
                    .map_err(|_| WorkerError::Missing {
                        subject: "the workspace",
                    })?
            else {
                continue;
            };
            // `refreshed_at < $1`, strictly, which is `BrandContext::is_stale`'s strict `>` from
            // the other side.
            if stored.context.refreshed_at >= before {
                continue;
            }
            due.push((
                stored.context.refreshed_at,
                workspace.id.as_uuid(),
                StaleBrand {
                    workspace_id: stored.context.workspace_id,
                    source_url: stored.context.source_url.clone(),
                    refreshed_at: stored.context.refreshed_at,
                },
            ));
        }
        // `order by refreshed_at, id`: oldest first so no workspace stays unseen at the batch
        // boundary, with the id as tie-break.
        due.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        due.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(usize::MAX));
        Ok(due.into_iter().map(|(_, _, row)| row).collect())
    }
}

// ─────────────────────────────── posts ───────────────────────────────

#[async_trait]
impl PostStore for Bridge {
    async fn publish_plan(&self, team: TeamId, post: PostId) -> WorkerResult<PublishPlan> {
        let row = self
            .store
            .post(team, post)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the post",
            })?;
        let content = match row.post.content_id {
            Some(id) => self.store.content(team, id).await.ok(),
            None => None,
        };
        // The archive flag, read off the workspace row as `PgStore::publish_plan` reads it, never
        // carried on the payload: the archive can land after the job was queued.
        let workspace = self
            .store
            .workspace(team, row.post.workspace_id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the post's workspace",
            })?;

        // The hold, read off the automation row as `PgStore::publish_plan` reads it, only for a
        // post an automation owns. A run can be paused after its slots were queued.
        let automation_paused = match row.post.automation_id {
            Some(id) => self
                .store
                .automation(team, id)
                .await
                .is_ok_and(|run| run.status == looptake_core::AutomationStatus::Paused),
            None => false,
        };

        // Through `Content::publish_measurements`, as `PgStore::publish_plan` does. Duration rounds
        // up (`div_ceil`): a 180 001 ms render is 181 s, which YouTube Shorts refuses.
        let (duration_s, ratio) = content.as_ref().map_or(
            (None, None),
            looptake_db::content::Content::publish_measurements,
        );

        // Each target's network, off its account, as `PgStore::publish_plan` reads it.
        let mut targets = Vec::with_capacity(row.targets.len());
        for target in &row.targets {
            let account = self.account_row(team, target.account_id).await?;
            targets.push(PublishTarget {
                id: target.id,
                account_id: target.account_id,
                network: account.vicevox_platform,
                status: target.status,
                // The target's own words, off the row, as in production.
                copy: target.copy.clone(),
                platform_post_id: target.platform_post_id.clone(),
            });
        }

        Ok(PublishPlan {
            post_id: row.post.id,
            workspace_id: row.post.workspace_id,
            status: row.post.status,
            scheduled_time: row.post.scheduled_time,
            caption: row.post.caption.clone(),
            hashtags: row.post.hashtags.clone(),
            media_key: content.as_ref().and_then(|c| c.storage_key.clone()),
            approval: row.post.approval_status,
            workspace_archived: !workspace.is_active(),
            automation_paused,
            declarations: row.post.declarations,
            duration_s,
            ratio,
            cover_ms: content
                .as_ref()
                .and_then(looptake_db::content::Content::cover_ms),
            targets,
        })
    }

    async fn claim_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        sending: looptake_worker::ports::SendingText<'_>,
    ) -> WorkerResult<TargetClaim> {
        self.post_team(team, post).await?;
        let current = self
            .store
            .with_target(target, |row| {
                (row.status, row.platform_post_id.clone(), row.copy.clone())
            })
            .ok_or(WorkerError::Missing {
                subject: "the post target",
            })?;

        match current.0 {
            // The compare-and-set. Of two workers holding the same job, exactly one arrives here
            // with the row still `scheduled`, and it is the only one that may call `publish`.
            PostStatus::Scheduled | PostStatus::Queued => {
                // `CLAIM_TARGET`'s post-side half: every clause the statement checks (cancel,
                // reschedule, edit, reject, archive, automation hold), so the suite cannot pass
                // over a defect the statement refuses. One read; an absent post row is refused, as
                // `exists (select 1 from posts ...)` refuses it.
                let now = self.clock.now();
                let Some(state) = self.store.with_post(post, |row| {
                    (
                        row.status,
                        row.scheduled_time,
                        row.caption.clone(),
                        row.hashtags.clone(),
                        row.approval_status,
                        row.workspace_id,
                        row.automation_id,
                    )
                }) else {
                    return Ok(TargetClaim::Withdrawn);
                };
                let (status, scheduled_time, caption, hashtags, approval, workspace, automation) =
                    state;
                // The order is `PgStore`'s: cancelled-or-moved first because it is terminal, the
                // holds next, the words last.
                if status == PostStatus::Cancelled || scheduled_time.is_some_and(|at| at > now) {
                    return Ok(TargetClaim::Withdrawn);
                }
                // `map_or(true, …)`: an unreadable workspace counts as `archived`, because
                // `CLAIM_TARGET` joins `workspaces ... and w.archived_at is null` and a missing row
                // refuses the claim. Matches `apps/worker/src/postgres.rs`.
                let archived = self
                    .store
                    .workspace(team, workspace)
                    .await
                    .map_or(true, |row| !row.is_active());
                let paused = match automation {
                    Some(id) => self
                        .store
                        .automation(team, id)
                        .await
                        .is_ok_and(|run| run.status == looptake_core::AutomationStatus::Paused),
                    None => false,
                };
                if let Some(reason) = HoldReason::of(status, approval, archived, paused) {
                    return Ok(TargetClaim::Held { reason });
                }
                // The words: `PATCH /posts/{id}` is legal between the plan read and this claim, so
                // they can go stale alone. Two of the three are the target's (`perPlatform` writes
                // `post_targets`). Compare the three stored columns against the three the plan
                // carried, as `CLAIM_TARGET` does, not the composed string.
                if caption != sending.caption
                    || hashtags != sending.hashtags
                    || &current.2 != sending.over
                {
                    return Ok(TargetClaim::Stale);
                }
                let next = current.0.transition_to(PostStatus::Publishing)?;
                self.store.with_target(target, |row| {
                    row.status = next;
                    row.published_at = None;
                });
                Ok(TargetClaim::Claimed)
            }
            PostStatus::Publishing => {
                Ok(current
                    .1
                    .map_or(TargetClaim::Unresolved, |handle| TargetClaim::Resume {
                        handle: PublishHandle::new(handle),
                    }))
            }
            status => Ok(TargetClaim::Settled { status }),
        }
    }

    async fn record_handle(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        handle: &PublishHandle,
    ) -> WorkerResult<()> {
        self.post_team(team, post).await?;
        // `looptake_db::posts::RECORD_TARGET_HANDLE`'s `where id = $1 and status = 'publishing'`.
        let mut written = false;
        let found = self.store.with_target(target, |row| {
            if row.status == PostStatus::Publishing {
                row.platform_post_id = Some(handle.as_str().to_owned());
                written = true;
            }
        });
        if found.is_none() || !written {
            return Err(WorkerError::Missing {
                subject: "the post target",
            });
        }
        Ok(())
    }

    async fn settle_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        outcome: &PublishOutcome,
    ) -> WorkerResult<()> {
        self.post_team(team, post).await?;
        let current =
            self.store
                .with_target(target, |row| row.status)
                .ok_or(WorkerError::Missing {
                    subject: "the post target",
                })?;
        let next = current.transition_to(outcome.status)?;
        self.store.with_target(target, |row| {
            row.status = next;
            if let Some(remote_id) = &outcome.remote_id {
                row.platform_post_id = Some(remote_id.clone());
            }
            row.post_url.clone_from(&outcome.post_url);
            row.last_error.clone_from(&outcome.error);
            row.published_at = outcome.published_at;
        });
        Ok(())
    }

    async fn refresh_post_status(&self, team: TeamId, post: PostId) -> WorkerResult<PostStatus> {
        self.post_team(team, post).await?;
        // `derive_status`, not a second definition: the API renders this column and the worker
        // writes it, so both must agree about `partial`.
        let derived = derive_status(&self.store.target_rows(post));
        let at = self.clock.now();
        self.store.with_post(post, |row| {
            row.status = derived;
            row.updated_at = at;
            if derived == PostStatus::Posted && row.published_at.is_none() {
                row.published_at = Some(at);
            }
        });
        Ok(derived)
    }

    async fn set_post_render_status(
        &self,
        team: TeamId,
        post: PostId,
        to: RenderStatus,
        error: Option<&str>,
    ) -> WorkerResult<()> {
        self.post_team(team, post).await?;
        self.store.with_post(post, |row| {
            row.render_status = to;
            if let Some(error) = error {
                row.last_error = Some(error.to_owned());
            }
        });
        Ok(())
    }

    async fn stale_analytics(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<PostTarget>> {
        let mut rows: Vec<PostTarget> = self
            .store
            .team_targets(team)
            .into_iter()
            .filter(|row| row.status == PostStatus::Posted && row.platform_post_id.is_some())
            .filter(|row| row.analytics_fetched_at.is_none_or(|at| at < before))
            .collect();
        // Only targets of a connected account, as `SELECT_STALE_ANALYTICS` reads them.
        let ids: Vec<AccountId> = rows.iter().map(|row| row.account_id).collect();
        let connected: Vec<AccountId> = self
            .store
            .accounts_by_id(team, &ids)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the connected account",
            })?
            .into_iter()
            .filter(looptake_db::accounts::SocialAccount::is_publishable)
            .map(|account| account.id)
            .collect();
        rows.retain(|row| connected.contains(&row.account_id));
        // Never-fetched first: a post nobody has any numbers for is the one whose dashboard row
        // currently reads zero.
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
    ) -> WorkerResult<Vec<looptake_worker::DuePost>> {
        // A predicate over rows the API store already holds: a post the API scheduled and the
        // queue lost must be one the reconciliation finds. An empty answer would prove nothing.
        let candidates: Vec<looptake_db::posts::Post> = self
            .store
            .team_posts(team)
            .into_iter()
            // `SELECT_DUE`'s predicate exactly, and nothing more. Approval and render readiness are
            // the consumer's questions, asked once above every store.
            .filter(|row| row.status == PostStatus::Scheduled)
            .filter(|row| row.scheduled_time.is_some_and(|at| at <= now))
            .collect();
        // `SELECT_DUE` also excludes posts whose automation is held. Read once per distinct run,
        // because the hold is a property of the run.
        let mut held: std::collections::BTreeSet<looptake_core::AutomationId> =
            std::collections::BTreeSet::new();
        let runs: std::collections::BTreeSet<looptake_core::AutomationId> = candidates
            .iter()
            .filter_map(|row| row.automation_id)
            .collect();
        for id in runs {
            if self
                .store
                .automation(team, id)
                .await
                .is_ok_and(|run| run.status == looptake_core::AutomationStatus::Paused)
            {
                held.insert(id);
            }
        }
        let mut rows: Vec<looptake_worker::DuePost> = candidates
            .into_iter()
            .filter(|row| !row.automation_id.is_some_and(|id| held.contains(&id)))
            .map(|row| looptake_worker::DuePost {
                id: row.id,
                workspace_id: row.workspace_id,
                content_id: row.content_id,
                scheduled_time: row.scheduled_time,
                render_status: row.render_status,
                approval_status: row.approval_status,
                sandbox: row.sandbox,
            })
            .collect();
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
        let owned = self
            .store
            .team_targets(team)
            .into_iter()
            .any(|row| row.id == target);
        if !owned {
            return Ok(false);
        }
        self.store.with_target(target, |row| {
            row.views = snapshot.views;
            row.likes = snapshot.likes;
            row.comments = snapshot.comments;
            row.shares = snapshot.shares;
            row.saves = snapshot.saves;
            row.analytics_fetched_at = Some(snapshot.fetched_at);
        });
        Ok(true)
    }
}

// ─────────────────────────────── accounts and usage ───────────────────────────────

#[async_trait]
impl AccountStore for Bridge {
    async fn credentials(
        &self,
        team: TeamId,
        account: AccountId,
    ) -> WorkerResult<AccountCredentials> {
        let row = self.account_row(team, account).await?;
        // An account that is not connected is the answer `apps/worker::PgStore` gives without
        // opening a token: a `401` would send somebody to reconnect an account that was never
        // connected. The constant, because `looptake_worker::jobs::publish` matches on it.
        if !row.is_publishable() {
            return Err(WorkerError::Provider(ProviderError::Config(
                NO_ACCESS_TOKEN,
            )));
        }
        // The team's token `apps/api` sealed, opened with the real vault.
        let key = self
            .connector
            .access_token(self.store.as_ref(), team)
            .await
            .map_err(connection_error)?;
        Ok(AccountCredentials::new(key, row.remote_account_id)?)
    }

    async fn refused(&self, team: TeamId, used: &ApiKey) -> WorkerResult<bool> {
        self.connector
            .refused(self.store.as_ref(), team, used)
            .await
            .map_err(connection_error)
    }
}

fn connection_error(error: ConnectionError<looptake_db::DbError>) -> WorkerError {
    match error {
        ConnectionError::Store(error) => WorkerError::from(error),
        ConnectionError::Provider(error) => WorkerError::Provider(error),
    }
}

#[async_trait]
impl looptake_worker::CreationStore for Bridge {
    async fn creation(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        looptake_api::store::ContentStore::creation(&*self.store, team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the creation",
            })
    }

    async fn save_creation(
        &self,
        team: TeamId,
        creation: &looptake_db::creations::Creation,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        looptake_worker::CreationStore::creation(self, team, creation.id).await?;
        let at = self.clock.now();
        self.store
            .with_creation(creation.id, |row| {
                let refunded_at = row.refunded_at.or(creation.refunded_at);
                *row = creation.clone();
                row.refunded_at = refunded_at;
                row.updated_at = at;
                row.clone()
            })
            .ok_or(WorkerError::Missing {
                subject: "the creation",
            })
    }

    async fn record_creation(
        &self,
        team: TeamId,
        candidates: &[looptake_db::generations::NewGeneration],
        chosen: &[(looptake_core::GenerationId, ContentId)],
    ) -> WorkerResult<Vec<Content>> {
        use looptake_api::store::ContentStore as _;
        self.store
            .create_generations(team, candidates.to_vec())
            .await
            .map_err(WorkerError::Database)?;
        let mut out = Vec::with_capacity(chosen.len());
        for (generation, content) in chosen {
            out.push(
                self.store
                    .accept_generation(team, *generation, *content)
                    .await
                    .map_err(WorkerError::Database)?,
            );
        }
        Ok(out)
    }

    async fn schedule_creation(
        &self,
        team: TeamId,
        workspace: looptake_core::WorkspaceId,
        post: looptake_core::PostId,
        content: ContentId,
        copy: &looptake_worker::CreationCopy,
        schedule: &looptake_db::creations::CreationSchedule,
    ) -> WorkerResult<()> {
        let new = schedule.post(
            workspace,
            post,
            content,
            copy.caption.clone(),
            copy.hashtags.clone(),
            &copy.target_ids,
        );
        looptake_api::store::ScheduleStore::create_post_in(
            &*self.store,
            team,
            new,
            schedule.sandbox,
        )
        .await
        .map(|_| ())
        .map_err(WorkerError::Database)
    }

    async fn fail_creation(&self, team: TeamId, id: Uuid, error: &str) -> WorkerResult<()> {
        looptake_worker::CreationStore::creation(self, team, id).await?;
        self.store.with_creation(id, |row| {
            if !row.is_terminal() {
                "failed".clone_into(&mut row.status);
                row.error = Some(error.to_owned());
            }
        });
        Ok(())
    }
}

#[async_trait]
impl looptake_worker::ports::LabStore for Bridge {
    async fn lab_job(
        &self,
        team: TeamId,
        item: Uuid,
    ) -> WorkerResult<looptake_worker::ports::LabJob> {
        let (run, item) = looptake_api::store::LabStore::lab_item(&*self.store, team, item)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the lab item",
            })?;
        Ok(looptake_worker::ports::LabJob { run, item })
    }

    async fn claim_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::lab::ItemClaim> {
        use looptake_api::store::{LabStore as _, UsageStore as _};
        // The slots, as `PgStore::claim_lab_item` reads them: from the team's allowance.
        let loaded = self.store.subscription(team).await?;
        let slots =
            looptake_db::lab::Slots::of(&loaded.allowance(looptake_core::BillingMode::Plans, at));
        self.store
            .claim_lab_item(team, item, slots)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the lab item",
            })
    }

    async fn note_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        note: &serde_json::Value,
    ) -> WorkerResult<()> {
        looptake_worker::ports::LabStore::lab_job(self, team, item).await?;
        self.store.with_lab_item(item, |row| {
            if row.provider_job_id.is_none()
                && let (Some(params), Some(note)) = (row.params.as_object_mut(), note.as_object())
            {
                for (key, value) in note {
                    params.insert(key.clone(), value.clone());
                }
            }
        });
        Ok(())
    }

    async fn record_lab_submission(
        &self,
        team: TeamId,
        item: Uuid,
        provider_job_id: &str,
    ) -> WorkerResult<()> {
        looptake_worker::ports::LabStore::lab_job(self, team, item).await?;
        self.store.with_lab_item(item, |row| {
            if row.provider_job_id.is_none() {
                row.provider_job_id = Some(provider_job_id.to_owned());
            }
        });
        Ok(())
    }

    async fn finish_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        settlement: &looptake_db::lab::Settlement,
    ) -> WorkerResult<Option<looptake_db::lab::LabItem>> {
        looptake_worker::ports::LabStore::lab_job(self, team, item).await?;
        Ok(self
            .store
            .with_lab_item(item, |row| {
                if !row.status.is_active() {
                    return None;
                }
                row.status = looptake_db::lab::ItemStatus::Succeeded;
                row.outputs = settlement.outputs.clone();
                row.provider_usd = settlement.provider_usd;
                row.cost_micros = Some(settlement.cost_micros);
                row.finished_at = Some(settlement.at);
                row.error = None;
                Some(row.clone())
            })
            .flatten())
    }

    async fn fail_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        error: &str,
        at: DateTime<Utc>,
    ) -> WorkerResult<()> {
        looptake_worker::ports::LabStore::lab_job(self, team, item).await?;
        self.store.with_lab_item(item, |row| {
            if row.status.is_active() {
                row.status = looptake_db::lab::ItemStatus::Failed;
                row.error = Some(error.to_owned());
                row.cost_micros = Some(0);
                row.finished_at = Some(at);
            }
        });
        Ok(())
    }
}

/// A plan's writes, through the API's own store: a step starts as `POST /lab/runs` starts a run.
struct BridgeChainWrites<'a> {
    store: &'a looptake_api::store::MemoryStore,
    team: TeamId,
    /// The team's allowance, as the meter checks a step's hold.
    terms: looptake_db::usage::Terms,
}

#[async_trait]
impl looptake_worker::chain::RunWrites for BridgeChainWrites<'_> {
    async fn start(&mut self, rows: &looptake_worker::chain::StepRun) -> WorkerResult<bool> {
        use looptake_api::store::LabStore as _;
        let reservation = looptake_api::store::LabReservation {
            run: rows.run.clone(),
            items: vec![looptake_api::store::LabItemReservation {
                item: rows.item.clone(),
                reservation: looptake_api::store::Reservation {
                    entry_id: rows.entry_id,
                    kind: looptake_core::UsageKind::Lab,
                    lane: rows.item.lane,
                    micros: rows.item.reserved_micros,
                    ref_id: rows.item.id,
                    ref_kind: looptake_db::lab::ITEM_REF_KIND,
                    terms: self.terms,
                },
                job: rows.job.clone(),
            }],
            queue_limit: u32::MAX,
        };
        match self.store.start_lab_run(self.team, reservation).await {
            Ok(_) => Ok(true),
            Err(DbError::Core(looptake_core::CoreError::Usage(_))) => Ok(false),
            Err(other) => Err(WorkerError::Database(other)),
        }
    }
}

#[async_trait]
impl looptake_worker::chain::ChainWrites for BridgeChainWrites<'_> {
    async fn post(&mut self, rows: &looptake_worker::chain::StepPost) -> WorkerResult<()> {
        self.store
            .create_media_content(
                self.team,
                rows.content.id,
                rows.content.workspace_id,
                rows.content.format,
            )
            .await?;
        self.store
            .create_post_in(self.team, rows.post.clone(), rows.sandbox)
            .await?;
        looptake_api::store::InsightStore::enqueue(self.store, self.team, rows.job.clone()).await?;
        Ok(())
    }
}

#[async_trait]
impl looptake_worker::ports::ChainStore for Bridge {
    async fn advance_lab_chain(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_db::lab_chains::LabChain> {
        use looptake_api::store::LabStore as _;
        let mut chain = self
            .store
            .lab_chain(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the plan",
            })?;
        let mut items = Vec::new();
        for item in chain.steps.iter().filter_map(|step| step.item_id) {
            items.push(self.store.lab_item(team, item).await?.1);
        }
        let terms = self.terms(team, at).await?;
        looptake_worker::chain::move_on(
            &mut chain,
            &items,
            at,
            mint,
            &mut BridgeChainWrites {
                store: &self.store,
                team,
                terms,
            },
        )
        .await?;
        chain.updated_at = at;
        self.store.with_lab_chain(id, |row| *row = chain.clone());
        Ok(chain)
    }
}

#[async_trait]
impl looptake_worker::ports::ProductionStore for Bridge {
    async fn production(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_core::production::Production> {
        use looptake_api::store::ProductionStore as _;
        self.store
            .production(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the production",
            })
    }

    async fn save_production(
        &self,
        team: TeamId,
        production: &looptake_core::production::Production,
    ) -> WorkerResult<Option<looptake_core::production::Production>> {
        use looptake_api::store::ProductionStore as _;
        match self.store.save_production(team, production, None).await {
            Ok(saved) => Ok(Some(saved)),
            Err(DbError::Conflict { .. }) => Ok(None),
            Err(other) => Err(WorkerError::Database(other)),
        }
    }

    async fn advance_takes(
        &self,
        team: TeamId,
        id: Uuid,
        _at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_core::production::Production> {
        use looptake_api::store::LabStore as _;
        let mut production =
            looptake_worker::ports::ProductionStore::production(self, team, id).await?;
        let mut items = Vec::new();
        for item in looptake_worker::production::running_items(&production) {
            items.push(self.store.lab_item(team, item).await?.1);
        }
        let before = production.clone();
        let terms = self.terms(team, self.clock.now()).await?;
        looptake_worker::production::move_takes(
            &mut production,
            &items,
            mint,
            &mut BridgeChainWrites {
                store: &self.store,
                team,
                terms,
            },
        )
        .await?;
        if production == before {
            return Ok(production);
        }
        looptake_worker::ports::ProductionStore::save_production(self, team, &production)
            .await?
            .ok_or_else(|| WorkerError::deferred("the production changed", Duration::from_secs(1)))
    }

    async fn bible(
        &self,
        team: TeamId,
        series: Uuid,
    ) -> WorkerResult<Option<looptake_core::production::series::Bible>> {
        use looptake_api::store::ProductionStore as _;
        match self.store.series(team, series).await {
            Ok(row) => Ok(Some(row.bible)),
            Err(DbError::NotFound) => Ok(None),
            Err(other) => Err(WorkerError::Database(other)),
        }
    }

    async fn remember_episode(
        &self,
        team: TeamId,
        series: Uuid,
        note: looptake_core::production::series::EpisodeNote,
    ) -> WorkerResult<()> {
        use looptake_api::store::ProductionStore as _;
        let mut row = match self.store.series(team, series).await {
            Ok(row) => row,
            Err(DbError::NotFound) => return Ok(()),
            Err(other) => return Err(WorkerError::Database(other)),
        };
        row.bible.remember(note);
        self.store.save_series(team, &row).await?;
        Ok(())
    }

    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> WorkerResult<Vec<looptake_core::production::cast::CastMember>> {
        use looptake_api::store::ProductionStore as _;
        Ok(self.store.elements(team, workspace, ids).await?)
    }

    async fn add_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        members: &[looptake_core::production::cast::CastMember],
    ) -> WorkerResult<()> {
        use looptake_api::store::ElementStore as _;
        for member in members {
            let id = looptake_core::ElementId::from_uuid(member.element);
            if self.store.element(team, id).await.is_ok() {
                continue;
            }
            let candidates = looptake_db::productions::handle_candidates(member);
            let taken: Vec<String> = self
                .store
                .elements_by_handle(team, workspace, candidates.clone())
                .await?
                .into_iter()
                .map(|row| row.handle.as_str().to_owned())
                .collect();
            let Some(handle) = candidates
                .iter()
                .find(|candidate| !taken.contains(candidate))
                .and_then(|free| looptake_core::Handle::parse(free).ok())
            else {
                continue;
            };
            let Ok(element) = looptake_db::productions::element_of(workspace, member, handle)
            else {
                continue;
            };
            match self
                .store
                .create_element(
                    team,
                    looptake_api::store::ElementCreation {
                        element,
                        consent: None,
                        audit: None,
                    },
                )
                .await
            {
                Ok(_) | Err(DbError::Conflict { .. } | DbError::InvalidRow { .. }) => {}
                Err(other) => return Err(WorkerError::Database(other)),
            }
        }
        Ok(())
    }
}

#[async_trait]
impl UsageStore for Bridge {
    async fn settle(
        &self,
        team: TeamId,
        request: &Settlement,
    ) -> WorkerResult<looptake_db::usage::Settled> {
        let at = self.clock.now();
        let terms = self.terms(team, at).await?;
        let settled = self.store.settle_usage(
            team,
            &terms,
            request.entry_id,
            request.ref_id,
            request.subject.as_str(),
            request.total,
            request.note.as_deref(),
            at,
        );
        // Stamped alongside the settlement, as `PgStore::settle` does in one transaction, so a
        // released object stops reporting what it held.
        if matches!(settled, looptake_db::usage::Settled::Written(_)) {
            match request.subject {
                looptake_worker::UsageSubject::Content => {
                    self.store
                        .with_content(ContentId::from_uuid(request.ref_id), |row| {
                            row.refunded_at = Some(at);
                        });
                }
                looptake_worker::UsageSubject::StudioRender => {}
                looptake_worker::UsageSubject::Creation => {
                    self.store.with_creation(request.ref_id, |row| {
                        row.refunded_at.get_or_insert(at);
                    });
                }
                looptake_worker::UsageSubject::LabItem => {
                    self.store.with_lab_item(request.ref_id, |row| {
                        row.refunded_at.get_or_insert(at);
                    });
                }
                looptake_worker::UsageSubject::InfluencerVideo => {
                    self.store
                        .with_video(VideoId::from_uuid(request.ref_id), |row| {
                            row.refunded_at = Some(at);
                            row.usage_micros = 0;
                        });
                }
                looptake_worker::UsageSubject::Influencer => {
                    self.store
                        .with_influencer(InfluencerId::from_uuid(request.ref_id), |row| {
                            row.refunded_at = Some(at);
                            row.usage_micros = 0;
                        });
                }
            }
        }
        Ok(settled)
    }

    async fn allowance(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_core::Allowance> {
        use looptake_api::store::UsageStore as _;
        let loaded = self.store.subscription(team).await?;
        Ok(loaded.allowance(looptake_core::BillingMode::Plans, at))
    }

    async fn left(&self, team: TeamId, at: DateTime<Utc>) -> WorkerResult<Option<i64>> {
        use looptake_api::store::UsageStore as _;
        let terms = self.terms(team, at).await?;
        Ok(self.store.usage_reading(team, &terms).await?.meter.left())
    }

    async fn record(
        &self,
        team: TeamId,
        usage: &looptake_db::usage::NewUsage,
    ) -> WorkerResult<looptake_db::usage::Moved> {
        use looptake_api::store::UsageStore as _;
        let terms = self.terms(team, self.clock.now()).await?;
        Ok(self.store.record_usage(team, &terms, usage).await?)
    }

    async fn housekeep(
        &self,
        team: TeamId,
        keep_quotas_from: NaiveDate,
        at: DateTime<Utc>,
    ) -> WorkerResult<Housekeeping> {
        use looptake_api::store::UsageStore as _;
        let terms = self.terms(team, at).await?;
        let reading = self.store.usage_reading(team, &terms).await?;
        Ok(Housekeeping {
            period: reading.period,
            used: reading.meter.used,
            quota_rows_pruned: self.store.prune_quotas(team, keep_quotas_from),
        })
    }
}

// ─────────────────────────────── automations ───────────────────────────────

#[async_trait]
impl AutomationStore for Bridge {
    async fn load(&self, team: TeamId, id: AutomationId) -> WorkerResult<AutomationSubject> {
        let row = self
            .store
            .automation(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the automation",
            })?;
        let accounts = selected_accounts(&row.selected_accounts);
        // `PgStore::load`'s rule: the networks in `Platform::NETWORKS` among the accounts, sorted,
        // without repeats. A network copy fitting does not know is left out.
        let rows = self
            .store
            .accounts_by_id(team, &accounts)
            .await
            .map_err(WorkerError::Database)?;
        let mut networks: Vec<Platform> = rows
            .iter()
            .filter_map(|account| account.vicevox_platform.parse::<Platform>().ok())
            .filter(|network| Platform::NETWORKS.contains(network))
            .collect();
        networks.sort_unstable();
        networks.dedup();

        let workspace = self
            .store
            .workspace(team, row.workspace_id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the automation's workspace",
            })?;

        Ok(AutomationSubject {
            id: row.id,
            workspace_id: row.workspace_id,
            status: row.status,
            workspace_archived: !workspace.is_active(),
            max_posts: row
                .cadence
                .nominal_slot_count()
                .min(looptake_agent::MAX_PLANNED_POSTS),
            timezone: row.cadence.timezone.name().to_owned(),
            cadence: row.cadence,
            prompt: setting(&row.settings, "prompt"),
            format: setting(&row.settings, "format").and_then(|value| value.parse().ok()),
            networks,
            accounts,
            declarations: row.declarations,
            scheduled_through: row.scheduled_through,
        })
    }

    async fn set_status(
        &self,
        team: TeamId,
        id: AutomationId,
        from: AutomationStatus,
        to: AutomationStatus,
    ) -> WorkerResult<()> {
        // The store's own compare-and-set, which is what `POST /automations/{id}/launch` uses: two
        // callers racing must not both move it.
        self.store
            .advance_automation(team, id, from, to, self.clock.now(), None)
            .await
            .map_err(|error| match error {
                DbError::Core(looptake_core::CoreError::Transition(_)) => {
                    WorkerError::skipped(format!("the automation is not `{}`", from.as_str()))
                }
                other => WorkerError::Database(other),
            })?;
        Ok(())
    }

    async fn finished(
        &self,
        team: TeamId,
        today: NaiveDate,
        limit: i64,
    ) -> WorkerResult<Vec<looptake_worker::FinishedAutomation>> {
        // A predicate over rows the API store holds: `SELECT_FINISHED`'s three clauses and its
        // `order by scheduled_through, id`. An empty answer would prove nothing.
        let mut rows: Vec<looptake_worker::FinishedAutomation> = self
            .store
            .team_automations(team)
            .into_iter()
            .filter(|row| row.status == AutomationStatus::Launched)
            .filter_map(|row| {
                row.scheduled_through
                    .filter(|through| *through < today)
                    .map(|through| looptake_worker::FinishedAutomation {
                        id: row.id,
                        workspace_id: row.workspace_id,
                        scheduled_through: through,
                    })
            })
            .collect();
        rows.sort_by(|a, b| {
            a.scheduled_through
                .cmp(&b.scheduled_through)
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(usize::try_from(limit.clamp(1, 1_000)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<BrandContext> {
        self.store
            .brand_context(team, workspace)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the workspace",
            })?
            .map(|stored| stored.context)
            .ok_or(WorkerError::Missing {
                subject: "the brand context",
            })
    }

    async fn recent_angles(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<UsedAngle>> {
        let page = looptake_db::Page::of(u32::try_from(limit.clamp(1, 200)).unwrap_or(200));
        let listed = self
            .store
            .generations(team, workspace, None, page)
            .await
            .map_err(WorkerError::Database)?;
        Ok(listed
            .items
            .into_iter()
            .filter(|row| row.created_at >= since)
            .filter_map(|row| row.angle.map(|title| UsedAngle::new(title, row.created_at)))
            .collect())
    }

    async fn store_batch(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        automation: AutomationId,
        batch: &[PlannedGeneration],
    ) -> WorkerResult<usize> {
        let rows: Vec<looptake_db::generations::NewGeneration> = batch
            .iter()
            .map(|planned| looptake_db::generations::NewGeneration {
                id: planned.id,
                workspace_id: workspace,
                format: planned.suggestion.format,
                caption: planned.suggestion.caption.clone(),
                post_caption: planned.suggestion.post_caption.clone(),
                hashtags: planned.suggestion.hashtags.clone(),
                why: Some(planned.suggestion.why.clone()),
                angle: Some(planned.suggestion.angle.clone()),
                deck: Some(planned.suggestion.deck.clone()),
                automation_id: Some(automation),
                influencer_id: None,
                remix_source_id: None,
                score: Some(i32::from(planned.suggestion.total_score())),
                review: Some(planned.suggestion.review.clone()),
            })
            .collect();
        let created = self
            .store
            .create_generations(team, rows)
            .await
            .map_err(WorkerError::Database)?;
        Ok(created.len())
    }

    async fn set_scheduled_through(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> WorkerResult<()> {
        self.store
            .extend_automation(team, id, through)
            .await
            .map_err(WorkerError::Database)?;
        Ok(())
    }

    async fn reviewed(
        &self,
        team: TeamId,
        id: AutomationId,
        limit: usize,
    ) -> WorkerResult<Vec<ReviewedSuggestion>> {
        // The scoped read first, so a job stamped for another team reads nothing.
        self.store
            .automation(team, id)
            .await
            .map_err(|_| WorkerError::Missing {
                subject: "the automation",
            })?;
        Ok(self
            .store
            .automation_generations(id)
            .into_iter()
            // Only the ones nobody has scheduled: an `accepted` or `scheduled` row already has a
            // post, and returning it would be a launch that scheduled the month twice.
            .filter(|row| row.status == GenerationStatus::Pending)
            .take(limit)
            .map(|row| ReviewedSuggestion {
                post_caption: if row.post_caption.trim().is_empty() {
                    row.caption.clone()
                } else {
                    row.post_caption.clone()
                },
                id: row.id,
                hashtags: row.hashtags,
                has_deck: row.deck.is_some(),
                withheld: row
                    .review
                    .as_ref()
                    .and_then(looptake_core::SafetyReview::withholding)
                    .map(|finding| finding.rule),
            })
            .collect())
    }

    async fn schedule_post(
        &self,
        team: TeamId,
        automation: AutomationId,
        workspace: WorkspaceId,
        plan: &PlannedPost,
    ) -> WorkerResult<()> {
        let row =
            self.store
                .automation(team, automation)
                .await
                .map_err(|_| WorkerError::Missing {
                    subject: "the automation",
                })?;
        if row.workspace_id != workspace {
            // The plan and the automation disagree about where these posts belong. A not-found
            // rather than a message, because that is what a cross-tenant read answers.
            return Err(WorkerError::Database(DbError::NotFound));
        }

        // The brand-safety gate, before the accept below, as in `PgStore::schedule_post`: a
        // withheld suggestion must not be scheduled.
        if let Some(finding) = self
            .store
            .generation(team, plan.generation_id)
            .await
            .ok()
            .and_then(|row| row.review)
            .as_ref()
            .and_then(looptake_core::SafetyReview::withholding)
        {
            return Err(WorkerError::payload(format!(
                "brand-safety review withheld this suggestion: {}",
                finding.rule
            )));
        }

        // The suggestion moves out of the review queue in the same step that accepts it, which is
        // what makes a re-run of the launch job find nothing left to schedule.
        self.store
            .accept_generation(team, plan.generation_id, plan.content_id)
            .await
            .map_err(WorkerError::Database)?;
        self.store
            .with_generation(plan.generation_id, |generation| {
                generation.status = GenerationStatus::Scheduled;
            });

        // The declarations a slot inherits from its run.
        let automation_row = self.store.automation(team, automation).await;

        self.store
            .create_post(
                team,
                looptake_db::posts::NewPost {
                    id: plan.post_id,
                    workspace_id: workspace,
                    content_id: Some(plan.content_id),
                    schedule_kind: looptake_db::ScheduleKind::Scheduled,
                    scheduled_time: Some(plan.scheduled_time),
                    // `PgStore::schedule_post`'s value: a launched run's slots are a calendar a
                    // human already approved, so they are not held as drafts.
                    held: false,
                    timezone: plan.timezone.clone(),
                    caption: plan.caption.clone(),
                    hashtags: plan.hashtags.clone(),
                    owner_type: looptake_db::OwnerType::Brand,
                    influencer_id: None,
                    automation_id: Some(automation),
                    approval_status: plan.approval_status,
                    idempotency_key: None,
                    // Off the automation row, as `PgStore::schedule_post` does it.
                    declarations: automation_row
                        .as_ref()
                        .map_or_default(|row| row.declarations),
                    targets: plan
                        .targets
                        .iter()
                        .map(|(id, account)| looptake_db::posts::NewPostTarget {
                            id: *id,
                            account_id: *account,
                            // Silent, as `apps/worker`'s automation scheduler writes it: the
                            // posts come from suggestions nobody has read, so a target's own words
                            // would be a template over text that does not exist yet.
                            copy: looptake_core::CopyOverride::default(),
                        })
                        .collect(),
                },
            )
            .await
            .map_err(WorkerError::Database)?;
        Ok(())
    }
}

// ─────────────────────────────── webhooks ───────────────────────────────

#[async_trait]
impl WebhookStore for Bridge {
    async fn subscribers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        event: &str,
    ) -> WorkerResult<Vec<WebhookEndpoint>> {
        let mut rows: Vec<looptake_db::webhooks::Webhook> = self
            .store
            .webhook_rows()
            .into_iter()
            .map(|(row, _)| row)
            .filter(|row| row.team_id == team && row.wants(event) && row.covers(workspace))
            .collect();
        rows.sort_by_key(|row| row.created_at);
        Ok(rows
            .into_iter()
            .map(|row| WebhookEndpoint {
                id: row.id,
                url: row.url,
            })
            .collect())
    }

    async fn queue_delivery(
        &self,
        team: TeamId,
        id: Uuid,
        webhook: Uuid,
        event: &str,
        payload: &serde_json::Value,
    ) -> WorkerResult<()> {
        self.store.put_webhook_delivery(
            team,
            looptake_db::webhooks::Delivery {
                id,
                webhook_id: webhook,
                event: event.to_owned(),
                payload: payload.clone(),
                status: looptake_db::enums::DeliveryStatus::Pending,
                attempts: 0,
                response_status: None,
                response_body: None,
                last_error: None,
                attempt_log: Vec::new(),
                next_attempt_at: None,
                delivered_at: None,
                created_at: self.clock.now(),
            },
        );
        Ok(())
    }

    async fn delivery(&self, team: TeamId, id: Uuid) -> WorkerResult<PendingDelivery> {
        let row = self
            .store
            .webhook_delivery_rows()
            .into_iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        let url = self
            .store
            .webhook_rows()
            .into_iter()
            .find(|(hook, _)| hook.id == row.webhook_id && hook.team_id == team)
            .map(|(hook, _)| hook.url)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        Ok(PendingDelivery {
            id: row.id,
            webhook_id: row.webhook_id,
            url,
            event: row.event,
            payload: row.payload,
            attempts: row.attempts,
            status: row.status,
        })
    }

    async fn signing_secret(&self, team: TeamId, webhook: Uuid) -> WorkerResult<ApiKey> {
        // Opened, not read: proves the ciphertext one side wrote is the plaintext the other side
        // signs with.
        let sealed = self
            .store
            .webhook_rows()
            .into_iter()
            .find(|(hook, _)| hook.id == webhook && hook.team_id == team)
            .map(|(_, secret)| secret)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        let secret = self
            .sealer
            .open(&sealed, SealPurpose::WebhookSecret)
            .map_err(WorkerError::Provider)?;
        Ok(ApiKey::new(secret).map_err(WorkerError::Provider)?)
    }

    async fn record_attempt(
        &self,
        team: TeamId,
        delivery: Uuid,
        webhook: Uuid,
        outcome: &AttemptOutcome,
    ) -> WorkerResult<DeliveryProgress> {
        let now = self.clock.now();
        let mut row = self
            .store
            .webhook_delivery_rows()
            .into_iter()
            .find(|(owner, row)| *owner == team && row.id == delivery)
            .map(|(_, row)| row)
            .ok_or(WorkerError::Database(DbError::NotFound))?;
        if row.status != looptake_db::enums::DeliveryStatus::Pending {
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
                row.status = looptake_db::enums::DeliveryStatus::Delivered;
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
                    row.status = looptake_db::enums::DeliveryStatus::Failed;
                    row.next_attempt_at = None;
                    true
                } else {
                    row.next_attempt_at = Some(*next_attempt_at);
                    false
                }
            }
            AttemptVerdict::Refused { reason } => {
                row.status = looptake_db::enums::DeliveryStatus::Failed;
                row.last_error = Some(reason.clone());
                row.next_attempt_at = None;
                true
            }
        };
        let status = row.status;
        let attempts = row.attempts;
        self.store.put_webhook_delivery(team, row);

        let mut endpoint_disabled = false;
        if settled
            && let Some((mut hook, secret)) = self
                .store
                .webhook_rows()
                .into_iter()
                .find(|(hook, _)| hook.id == webhook && hook.team_id == team)
        {
            hook.last_delivery_at = Some(now);
            if status == looptake_db::enums::DeliveryStatus::Delivered {
                hook.failure_count = 0;
                hook.disabled_at = None;
                hook.disabled_reason = None;
            } else {
                hook.failure_count += 1;
                if hook.failure_count >= looptake_db::webhooks::FAILURE_LIMIT
                    && hook.disabled_at.is_none()
                {
                    hook.disabled_at = Some(now);
                    hook.disabled_reason = Some(looptake_worker::jobs::webhook::disabled_reason(
                        hook.failure_count,
                    ));
                    endpoint_disabled = true;
                }
            }
            self.store.put_webhook(hook, secret);
        }

        Ok(DeliveryProgress {
            status,
            attempts,
            endpoint_disabled,
        })
    }
}

// ─────────────────────────────── trends ───────────────────────────────

#[async_trait]
impl TrendStore for Bridge {
    async fn record(&self, observations: &[NewObservation]) -> WorkerResult<usize> {
        self.trends.lock().extend(observations.iter().cloned());
        Ok(observations.len())
    }

    async fn recent(&self, platform: Option<Platform>, limit: i64) -> WorkerResult<Vec<Trend>> {
        let mut rows: Vec<Trend> = self
            .trends
            .lock()
            .iter()
            .map(|observation| observation.trend.clone())
            .filter(|trend| platform.is_none_or(|wanted| trend.platform == wanted))
            .collect();
        rows.truncate(usize::try_from(limit.max(0)).unwrap_or(usize::MAX));
        Ok(rows)
    }

    async fn prune(&self, keep_from: NaiveDate) -> WorkerResult<u64> {
        let mut rows = self.trends.lock();
        let before = rows.len();
        rows.retain(|observation| observation.observed_on >= keep_from);
        Ok((before - rows.len()) as u64)
    }
}

#[async_trait]
impl SessionStore for Bridge {
    /// The retention sweep, against the API's own session rows. Delegates to `self.store` so the
    /// deletion touches the rows a customer holds a cookie for.
    async fn delete_expired_sessions(
        &self,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<u64> {
        Ok(self.store.sweep_sessions(before, limit))
    }
}

/// One `settings` value, as a string.
fn setting(settings: &serde_json::Value, key: &str) -> Option<String> {
    settings
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// The accounts out of `automations.selected_accounts`: its `vicevox` list, the only key the API
/// accepts. An id that does not parse is dropped, as in `PgStore`.
fn selected_accounts(selected: &serde_json::Value) -> Vec<AccountId> {
    selected
        .get(Platform::ViceVox.as_str())
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().and_then(|raw| raw.parse::<AccountId>().ok()))
        .collect()
}

#[async_trait]
impl looptake_worker::ports::NotifyStore for Bridge {
    async fn audience(&self, team: TeamId) -> WorkerResult<looptake_worker::ports::Audience> {
        use looptake_api::store::CollabStore as _;
        let recipients = self.store.notification_recipients(team).await?;
        let branding = self.store.branding(team).await?;
        Ok(looptake_worker::ports::Audience {
            recipients,
            sender: looptake_worker::jobs::email::sender_for(branding.as_ref()),
            active: true,
        })
    }

    async fn nudge(
        &self,
        _team: looptake_core::TeamId,
        _user: looptake_core::UserId,
        event: looptake_db::notifications::Event,
        _at: chrono::DateTime<chrono::Utc>,
        _entropy: &dyn looptake_core::Entropy,
    ) -> WorkerResult<Option<String>> {
        Ok(Some(event.as_str().to_owned()))
    }
}

#[async_trait]
impl looptake_worker::ports::BrandKitStore for Bridge {
    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: looptake_core::WorkspaceId,
    ) -> WorkerResult<Option<looptake_core::BrandKit>> {
        use looptake_api::store::{CollabStore as _, TenantStore as _};
        let Some(stored) = self.store.brand_kit(team, workspace).await? else {
            return Ok(None);
        };
        let logo = stored
            .logo_asset_id
            .and_then(|id| self.store.asset_row(id))
            .filter(|row| row.workspace_id == workspace)
            .map(|row| row.url);
        let name = self.store.workspace(team, workspace).await?.name;
        Ok(Some(stored.to_kit(logo, &name)))
    }
}

#[async_trait]
impl looptake_worker::ports::ElementWriter for Bridge {
    async fn revise_element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        body: &looptake_core::ElementBody,
        note: &str,
    ) -> WorkerResult<()> {
        use looptake_api::store::ElementStore as _;
        self.store
            .edit_element(
                team,
                id,
                looptake_api::store::ElementEdit::Version(looptake_api::store::NewVersion {
                    body: body.clone(),
                    note: note.to_owned(),
                    based_on: None,
                }),
            )
            .await?;
        Ok(())
    }
}
