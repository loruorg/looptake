//! The ports, over the real database.
//!
//! Each port call opens its own scope and commits before returning: a job holds provider calls
//! that must not pin a pooled connection. So no transaction spans two port calls, and two writes
//! that must not come apart are one port call. Every write commits explicitly (`sqlx` rolls back
//! on drop). Sealed tokens are opened here and nowhere else.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use looptake_agent::UsedAngle;
use looptake_core::{
    AccountId, AssetId, AutomationId, AutomationStatus, BrandContext, Clock, ContentId,
    InfluencerId, JobId, Platform, PostId, PostStatus, RenderStatus, TeamId, Trend, VideoId,
    VideoStatus, WorkspaceId,
};
use looptake_db::assets::Probe;
use looptake_db::content::Content;
use looptake_db::enums::AssetKind;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::posts::{PostTarget, derive_status};
use looptake_db::trends::NewObservation;
use looptake_db::{Db, DbError, JobStatus, Page, TeamScope};
use looptake_providers::{
    AccountCredentials, ApiKey, ConnectionError, ConnectionLock, ConnectionStore, Connector,
    SealPurpose, Sealer,
};
use uuid::Uuid;

use crate::error::{WorkerError, WorkerResult};
use crate::ports::{
    AccountStore, AnalyticsSnapshot, AssetStore, AssetSubject, AttemptOutcome, AttemptVerdict,
    AutomationStore, AutomationSubject, BrandStore, BrandWrite, ContentStore, DeliveryProgress,
    FinishedAutomation, HoldReason, Housekeeping, InfluencerStore, InfluencerSubject, JobQueue,
    PendingDelivery, PlannedGeneration, PlannedPost, PostStore, PublishOutcome, PublishPlan,
    PublishTarget, ReadyRender, ReadyVideo, RenderClaim, ReviewedSuggestion, SessionStore,
    Settlement, StaleBrand, StalledRender, StalledWork, StudioJob, TargetClaim, TrendStore,
    UsageStore, UsageSubject, VideoSubject, WebhookEndpoint, WebhookStore,
};

/// Every port, over Postgres.
#[derive(Clone)]
pub struct PgStore {
    db: Db,
    /// Opens and refreshes the teams' `ViceVox` tokens.
    connector: Arc<Connector>,
    /// Opens the secrets *we* minted, such as a webhook signing key. A different key and
    /// construction from the connector's vault; see `looptake_providers::seal`.
    sealer: Sealer,
    clock: Arc<dyn Clock>,
    /// How this deployment bills, which decides every team's allowance.
    billing: looptake_core::BillingMode,
}

impl std::fmt::Debug for PgStore {
    /// Hand-written: the connector holds a key and `Arc<dyn Clock>` has no `Debug`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgStore").finish_non_exhaustive()
    }
}

impl PgStore {
    /// A store over `db`, opening `ViceVox` tokens with `connector`.
    ///
    /// No entropy here: consumers mint every id from [`WorkerContext`](crate::WorkerContext), so a
    /// job is reproducible under a seeded source.
    #[must_use]
    pub fn new(db: Db, connector: Arc<Connector>, sealer: Sealer, clock: Arc<dyn Clock>) -> Self {
        Self {
            db,
            connector,
            sealer,
            clock,
            billing: looptake_core::BillingMode::Plans,
        }
    }

    /// The same store under `billing`: [`looptake_core::BillingMode::Off`] on a self-hosted
    /// instance without Stripe.
    #[must_use]
    pub const fn with_billing(mut self, billing: looptake_core::BillingMode) -> Self {
        self.billing = billing;
        self
    }

    /// The scoped team's meter terms at `at`, read inside the caller's transaction.
    async fn terms(
        &self,
        scope: &mut looptake_db::TeamScope<'_>,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::usage::Terms> {
        let loaded = looptake_db::subscriptions::load(scope).await?;
        Ok(looptake_db::usage::Terms::of(
            &loaded.allowance(self.billing, at),
        ))
    }

    /// The pool, for the health check in `main`.
    #[must_use]
    pub const fn db(&self) -> &Db {
        &self.db
    }

    /// Open a scope for `team`.
    ///
    /// [`Db::scope`], not [`Db::scope_as`]: a worker acts with no user, and the audit row must not
    /// invent one.
    async fn scope(&self, team: TeamId) -> WorkerResult<TeamScope<'_>> {
        Ok(self.db.scope(team).await?)
    }
}

#[async_trait]
impl JobQueue for PgStore {
    async fn claim(
        &self,
        worker_id: &str,
        lease: std::time::Duration,
        kinds: Option<&[String]>,
    ) -> WorkerResult<Option<Job>> {
        Ok(looptake_db::jobs::claim(self.db.unscoped(), worker_id, seconds(lease), kinds).await?)
    }

    async fn heartbeat(
        &self,
        id: JobId,
        worker_id: &str,
        lease: std::time::Duration,
    ) -> WorkerResult<bool> {
        Ok(looptake_db::jobs::heartbeat(self.db.unscoped(), id, worker_id, seconds(lease)).await?)
    }

    async fn complete(
        &self,
        id: JobId,
        worker_id: &str,
        result: Option<&serde_json::Value>,
    ) -> WorkerResult<bool> {
        Ok(looptake_db::jobs::complete(self.db.unscoped(), id, worker_id, result).await?)
    }

    async fn fail(
        &self,
        id: JobId,
        worker_id: &str,
        error: &str,
        retry_in: Option<std::time::Duration>,
    ) -> WorkerResult<Option<JobStatus>> {
        Ok(looptake_db::jobs::fail(
            self.db.unscoped(),
            id,
            worker_id,
            error,
            retry_in.map(seconds),
        )
        .await?)
    }

    async fn bury(&self, id: JobId, worker_id: &str, error: &str) -> WorkerResult<bool> {
        Ok(looptake_db::jobs::bury(self.db.unscoped(), id, worker_id, error).await?)
    }

    async fn reclaim_expired(&self, limit: i32) -> WorkerResult<i32> {
        Ok(looptake_db::jobs::reclaim_expired(self.db.unscoped(), limit).await?)
    }

    async fn enqueue(&self, team: Option<TeamId>, new: &NewJob) -> WorkerResult<JobId> {
        // `enqueue_unscoped`: the worker's transaction has no `looptake.team_id`, so the team it is
        // told is the team it stamps. Some jobs (the trend refresh) have no team to scope to.
        Ok(looptake_db::jobs::enqueue_unscoped(self.db.unscoped(), team, new).await?)
    }
}

#[async_trait]
impl ContentStore for PgStore {
    async fn load(&self, team: TeamId, id: ContentId) -> WorkerResult<Content> {
        let mut scope = self.scope(team).await?;
        let content = looptake_db::content::fetch(&mut scope, id)
            .await
            .map_err(missing("the content row"))?;
        scope.commit().await?;
        Ok(content)
    }

    async fn begin_render(&self, team: TeamId, id: ContentId) -> WorkerResult<RenderClaim> {
        let mut scope = self.scope(team).await?;
        let content = looptake_db::content::fetch(&mut scope, id)
            .await
            .map_err(missing("the content row"))?;

        let claim = match content.render_status {
            RenderStatus::Ready => RenderClaim::AlreadyReady,
            RenderStatus::Failed => RenderClaim::AlreadyFailed,
            // Already `rendering`: a reclaimed job finding its previous attempt. A render is pure
            // and content-addressed, so re-running it writes the same bytes.
            RenderStatus::Rendering => RenderClaim::Proceed,
            RenderStatus::Pending => {
                looptake_db::content::set_render_status(
                    &mut scope,
                    id,
                    RenderStatus::Pending,
                    RenderStatus::Rendering,
                    None,
                )
                .await?;
                RenderClaim::Proceed
            }
        };
        scope.commit().await?;
        Ok(claim)
    }

    async fn finish_render(
        &self,
        team: TeamId,
        id: ContentId,
        ready: &ReadyRender,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::content::mark_ready(
            &mut scope,
            id,
            RenderStatus::Rendering,
            &ready.media,
            &ready.output_url,
            ready.thumbnail_url.as_deref(),
            Some(ready.storage_key.as_str()),
            ready.duration_ms,
            ready.at,
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn fail_render(&self, team: TeamId, id: ContentId, error: &str) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let content = looptake_db::content::fetch(&mut scope, id)
            .await
            .map_err(missing("the content row"))?;
        if content.render_status == RenderStatus::Failed {
            // Already failed: the refund job can reach here after the render job marked the row.
            // Tolerated so a completed refund is not turned into a retry.
            scope.commit().await?;
            return Ok(());
        }
        looptake_db::content::mark_failed(&mut scope, id, content.render_status, error).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn studio_job(&self, team: TeamId, content: ContentId) -> WorkerResult<StudioJob> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::content::find_studio_render(&mut scope, content).await?;
        scope.commit().await?;

        let row = row.ok_or(WorkerError::Missing {
            subject: "the studio render",
        })?;
        Ok(StudioJob {
            id: row.id,
            content_id: content,
            workspace_id: row.workspace_id,
            kind: row.kind.as_str().to_owned(),
            request: row.request,
            status: row.status,
            provider_job_id: row.provider_job_id,
            usage_micros: row.usage_micros,
        })
    }

    async fn record_studio_submission(
        &self,
        team: TeamId,
        content: ContentId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::content::find_studio_render(&mut scope, content)
            .await?
            .ok_or(WorkerError::Missing {
                subject: "the studio render",
            })?;
        // `false` means the row is no longer pending: another attempt submitted it. The caller
        // polls that id rather than paying the provider twice.
        let claimed =
            looptake_db::content::claim_studio_render(&mut scope, row.id, provider, job_id).await?;
        scope.commit().await?;
        if !claimed {
            tracing::warn!(
                studio_render_id = %row.id,
                "a studio render was already submitted; this attempt will poll rather than re-submit"
            );
        }
        Ok(())
    }

    async fn settle_studio(
        &self,
        team: TeamId,
        content: ContentId,
        status: RenderStatus,
        error: Option<&str>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::content::find_studio_render(&mut scope, content)
            .await?
            .ok_or(WorkerError::Missing {
                subject: "the studio render",
            })?;
        if row.status != status {
            looptake_db::content::set_studio_status(&mut scope, row.id, row.status, status, error)
                .await?;
        }
        scope.commit().await?;
        Ok(())
    }

    async fn stalled(&self, team: TeamId, limit: i64) -> WorkerResult<Vec<StalledRender>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::content::pending(&mut scope, limit).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            // The deck first, and the studio lookup only when there is none, matching
            // `jobs/render.rs`, which refuses a row with no deck.
            let work = if row.deck.is_some() {
                StalledWork::Deck
            } else if let Some(studio) =
                looptake_db::content::find_studio_render(&mut scope, row.id).await?
            {
                StalledWork::Studio {
                    studio_render_id: studio.id,
                }
            } else {
                StalledWork::Fetched
            };
            out.push(StalledRender {
                id: row.id,
                workspace_id: row.workspace_id,
                status: row.render_status,
                work,
            });
        }
        scope.commit().await?;
        Ok(out)
    }
}

#[async_trait]
impl AssetStore for PgStore {
    async fn asset(&self, team: TeamId, id: AssetId) -> WorkerResult<AssetSubject> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::assets::fetch(&mut scope, id)
            .await
            .map_err(missing("the asset"))?;
        scope.commit().await?;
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
        id: AssetId,
        storage_key: &str,
        url: &str,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::assets::record_object(&mut scope, id, storage_key, url, expires_at).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn record_probe(
        &self,
        team: TeamId,
        id: AssetId,
        probe: &Probe,
        kind: Option<AssetKind>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::assets::record_probe(&mut scope, id, probe, kind).await?;
        scope.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl InfluencerStore for PgStore {
    async fn influencer(&self, team: TeamId, id: InfluencerId) -> WorkerResult<InfluencerSubject> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch(&mut scope, id)
            .await
            .map_err(missing("the influencer"))?;
        scope.commit().await?;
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
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch(&mut scope, id)
            .await
            .map_err(missing("the influencer"))?;
        let claim = match row.status {
            VideoStatus::Ready => RenderClaim::AlreadyReady,
            VideoStatus::Failed => RenderClaim::AlreadyFailed,
            // A reclaimed job finding its previous attempt; this attempt polls the provider job.
            VideoStatus::Processing => RenderClaim::Proceed,
            VideoStatus::Queued => {
                looptake_db::influencers::set_status(
                    &mut scope,
                    id,
                    VideoStatus::Queued,
                    VideoStatus::Processing,
                    None,
                    None,
                )
                .await?;
                RenderClaim::Proceed
            }
        };
        scope.commit().await?;
        Ok(claim)
    }

    async fn record_preview_submission(
        &self,
        team: TeamId,
        id: InfluencerId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        // `false` means another attempt submitted first; the caller polls that id.
        let claimed =
            looptake_db::influencers::claim_preview_render(&mut scope, id, provider, job_id)
                .await?;
        scope.commit().await?;
        if !claimed {
            tracing::warn!(
                influencer_id = %id,
                "an influencer preview was already submitted; this attempt will poll rather than re-submit"
            );
        }
        Ok(())
    }

    async fn finish_preview(
        &self,
        team: TeamId,
        id: InfluencerId,
        preview_video_url: &str,
        voice_id: Option<&str>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        // The voice first, because `set_status` is guarded on the status it read. `choose_voice` is
        // deterministic, so a reclaim writes the same id.
        if let Some(voice) = voice_id {
            looptake_db::influencers::set_voice(&mut scope, id, voice).await?;
        }
        looptake_db::influencers::set_status(
            &mut scope,
            id,
            VideoStatus::Processing,
            VideoStatus::Ready,
            Some(preview_video_url),
            None,
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn fail_preview(&self, team: TeamId, id: InfluencerId, error: &str) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch(&mut scope, id)
            .await
            .map_err(missing("the influencer"))?;
        if row.status == VideoStatus::Failed {
            scope.commit().await?;
            return Ok(());
        }
        looptake_db::influencers::set_status(
            &mut scope,
            id,
            row.status,
            VideoStatus::Failed,
            None,
            Some(error),
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn video(&self, team: TeamId, id: VideoId) -> WorkerResult<VideoSubject> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch_video(&mut scope, id)
            .await
            .map_err(missing("the influencer video"))?;
        scope.commit().await?;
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
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch_video(&mut scope, id)
            .await
            .map_err(missing("the influencer video"))?;
        let claim = match row.status {
            VideoStatus::Ready => RenderClaim::AlreadyReady,
            VideoStatus::Failed => RenderClaim::AlreadyFailed,
            VideoStatus::Processing => RenderClaim::Proceed,
            VideoStatus::Queued => {
                looptake_db::influencers::start_video(&mut scope, id).await?;
                RenderClaim::Proceed
            }
        };
        scope.commit().await?;
        Ok(claim)
    }

    async fn record_video_submission(
        &self,
        team: TeamId,
        id: VideoId,
        provider: &str,
        job_id: &str,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let claimed =
            looptake_db::influencers::claim_video_render(&mut scope, id, provider, job_id).await?;
        scope.commit().await?;
        if !claimed {
            tracing::warn!(
                video_id = %id,
                "an influencer video was already submitted; this attempt will poll rather than re-submit"
            );
        }
        Ok(())
    }

    async fn finish_video(
        &self,
        team: TeamId,
        id: VideoId,
        ready: &ReadyVideo,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::influencers::mark_ready(
            &mut scope,
            id,
            VideoStatus::Processing,
            &ready.video_url,
            ready.thumbnail_url.as_deref(),
            ready.duration_s,
            ready.usage_micros,
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn fail_video(&self, team: TeamId, id: VideoId, error: &str) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::influencers::fetch_video(&mut scope, id)
            .await
            .map_err(missing("the influencer video"))?;
        if row.status == VideoStatus::Failed {
            scope.commit().await?;
            return Ok(());
        }
        looptake_db::influencers::mark_failed(&mut scope, id, row.status, error).await?;
        scope.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl BrandStore for PgStore {
    async fn save(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        id: Uuid,
        context: &BrandContext,
    ) -> WorkerResult<BrandWrite> {
        // The workspace is on the context; naming it lets an implementation refuse a mismatch.
        if context.workspace_id != workspace {
            return Err(WorkerError::payload(
                "the derived context names a different workspace",
            ));
        }
        let mut scope = self.scope(team).await?;
        // Read, compare and write in one transaction, so a concurrent crawl cannot make this one
        // skip a change.
        let stored = looptake_db::brand::find(&mut scope, workspace).await?;
        let write = if stored
            .as_ref()
            .is_some_and(|row| unchanged(&row.context, context))
        {
            // Unchanged: only `refreshed_at` moves. It comes off the derived context, not the
            // clock, because the crawl may have finished minutes ago.
            looptake_db::brand::mark_refreshed(&mut scope, workspace, context.refreshed_at).await?;
            BrandWrite::Unchanged
        } else {
            looptake_db::brand::upsert(&mut scope, id, context).await?;
            BrandWrite::Rewritten
        };
        scope.commit().await?;
        Ok(write)
    }

    async fn stale(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<StaleBrand>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::brand::stale(&mut scope, before, limit).await?;
        scope.commit().await?;
        Ok(rows
            .into_iter()
            .map(|row| StaleBrand {
                workspace_id: row.context.workspace_id,
                source_url: row.context.source_url,
                refreshed_at: row.context.refreshed_at,
            })
            .collect())
    }
}

/// Whether a freshly derived context says the same thing as the stored one.
///
/// Everything but `refreshed_at`. Clone-and-overwrite plus `PartialEq`, so a new field cannot be
/// left out of the comparison. [`crate::memory::MemoryStore`] calls this same function.
pub fn unchanged(stored: &BrandContext, derived: &BrandContext) -> bool {
    let mut derived = derived.clone();
    derived.refreshed_at = stored.refreshed_at;
    *stored == derived
}

#[async_trait]
impl PostStore for PgStore {
    async fn publish_plan(&self, team: TeamId, post: PostId) -> WorkerResult<PublishPlan> {
        let mut scope = self.scope(team).await?;
        let stored = looptake_db::posts::fetch(&mut scope, post)
            .await
            .map_err(missing("the post"))?;

        // The rendered media, read in the same scope so the plan is one round trip.
        let content = match stored.post.content_id {
            Some(id) => Some(
                looptake_db::content::fetch(&mut scope, id)
                    .await
                    .map_err(missing("the content row"))?,
            ),
            None => None,
        };
        // The archive flag, read now rather than off the payload: the customer may archive the
        // brand after this job was queued. See `PublishPlan::workspace_archived`.
        let workspace = looptake_db::workspaces::fetch(&mut scope, stored.post.workspace_id)
            .await
            .map_err(missing("the post's workspace"))?;
        // The automation hold, read at publish time for the same reason: a customer can pause a
        // run after its slots were queued.
        let paused = match stored.post.automation_id {
            Some(id) => {
                looptake_db::automations::fetch(&mut scope, id)
                    .await
                    .map_err(missing("the post's automation"))?
                    .status
                    == looptake_core::AutomationStatus::Paused
            }
            None => false,
        };
        // The network of each target's account, which sets the limits it must meet.
        let ids: Vec<AccountId> = stored
            .targets
            .iter()
            .map(|target| target.account_id)
            .collect();
        let accounts = looptake_db::accounts::fetch_many(&mut scope, &ids).await?;
        scope.commit().await?;

        let mut targets = Vec::with_capacity(stored.targets.len());
        for target in &stored.targets {
            let account = accounts
                .iter()
                .find(|account| account.id == target.account_id)
                .ok_or(WorkerError::Missing {
                    subject: "the connected account",
                })?;
            targets.push(PublishTarget {
                id: target.id,
                account_id: target.account_id,
                network: account.vicevox_platform.clone(),
                status: target.status,
                copy: target.copy.clone(),
                platform_post_id: target.platform_post_id.clone(),
            });
        }

        // Through `Content::publish_measurements`, the same derivation `POST /posts/preview` shows,
        // so the two cannot disagree.
        let (duration_s, ratio) = content.as_ref().map_or(
            (None, None),
            looptake_db::content::Content::publish_measurements,
        );

        Ok(PublishPlan {
            post_id: stored.post.id,
            workspace_id: stored.post.workspace_id,
            status: stored.post.status,
            scheduled_time: stored.post.scheduled_time,
            caption: stored.post.caption.clone(),
            hashtags: stored.post.hashtags.clone(),
            media_key: content.as_ref().and_then(|c| c.storage_key.clone()),
            approval: stored.post.approval_status,
            workspace_archived: !workspace.is_active(),
            automation_paused: paused,
            duration_s,
            ratio,
            cover_ms: content
                .as_ref()
                .and_then(looptake_db::content::Content::cover_ms),
            declarations: stored.post.declarations,
            targets,
        })
    }

    async fn claim_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        sending: crate::ports::SendingText<'_>,
    ) -> WorkerResult<TargetClaim> {
        let mut scope = self.scope(team).await?;
        let row = find_target(&mut scope, post, target).await?;

        let claim = match row.status {
            // The compare-and-set. `claim_target_for_publish` binds the expected target status in
            // its `where`, so of two racing workers one updates and the other gets `NotFound`,
            // which is re-read below. The same statement also checks the post is not cancelled or
            // moved. See `looptake_db::posts::CLAIM_TARGET`.
            PostStatus::Scheduled | PostStatus::Queued => {
                match looptake_db::posts::claim_target_for_publish(
                    &mut scope,
                    post,
                    target,
                    row.status,
                    self.clock.now(),
                    sending.caption,
                    sending.hashtags,
                    sending.over,
                )
                .await
                {
                    Ok(_) => TargetClaim::Claimed,
                    Err(DbError::NotFound) => {
                        let now = find_target(&mut scope, post, target).await?;
                        // Several losses arrive as the same `NotFound`; the rows tell them
                        // apart. If the target moved, another worker won. If not, one of the post's
                        // clauses refused. Holds are asked through `HoldReason::of` so this and
                        // `jobs::publish` cannot answer differently.
                        if matches!(now.status, PostStatus::Scheduled | PostStatus::Queued) {
                            // One read of the post answers the post-side questions: `Held` skips,
                            // `Withdrawn` hands the post to the reconcile sweep, `Stale` defers
                            // seconds because only its words changed.
                            let post_now = looptake_db::posts::fetch(&mut scope, post)
                                .await
                                .map_err(missing("the post"))?
                                .post;
                            // The workspace and the automation, read as `publish_plan` reads them.
                            // Only the losing path pays for these reads.
                            let archived =
                                looptake_db::workspaces::fetch(&mut scope, post_now.workspace_id)
                                    .await
                                    .map_or(true, |workspace| !workspace.is_active());
                            let paused = match post_now.automation_id {
                                Some(id) => looptake_db::automations::fetch(&mut scope, id)
                                    .await
                                    .is_ok_and(|run| {
                                        run.status == looptake_core::AutomationStatus::Paused
                                    }),
                                None => false,
                            };
                            // The same order `jobs::publish` refuses in: cancelled or moved first
                            // (terminal), then holds, then stale. `Withdrawn` is the fallback,
                            // because the reconcile sweep is the safe place for an unnamed loss.
                            let withdrawn = post_now.status == PostStatus::Cancelled
                                || post_now
                                    .scheduled_time
                                    .is_some_and(|at| at > self.clock.now());
                            if withdrawn {
                                TargetClaim::Withdrawn
                            } else if let Some(reason) = HoldReason::of(
                                post_now.status,
                                post_now.approval_status,
                                archived,
                                paused,
                            ) {
                                TargetClaim::Held { reason }
                            } else if post_now.caption == sending.caption
                                && post_now.hashtags == sending.hashtags
                            {
                                TargetClaim::Withdrawn
                            } else {
                                TargetClaim::Stale
                            }
                        } else {
                            classify(&now)
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            _ => classify(&row),
        };
        scope.commit().await?;
        Ok(claim)
    }

    async fn record_handle(
        &self,
        team: TeamId,
        _post: PostId,
        target: Uuid,
        handle: &looptake_providers::PublishHandle,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        // A statement of its own, not `set_target_status`: the state machine forbids
        // `publishing → publishing`. The `where` requires the row to still be `publishing`, which
        // makes it a compare-and-set. See `posts::RECORD_TARGET_HANDLE` for the whole account.
        looptake_db::posts::record_target_handle(&mut scope, target, handle.as_str())
            .await
            .map_err(missing("the post target"))?;
        scope.commit().await?;
        Ok(())
    }

    async fn settle_target(
        &self,
        team: TeamId,
        post: PostId,
        target: Uuid,
        outcome: &PublishOutcome,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let row = find_target(&mut scope, post, target).await?;
        looptake_db::posts::set_target_status(
            &mut scope,
            target,
            row.status,
            outcome.status,
            outcome.remote_id.as_deref(),
            outcome.post_url.as_deref(),
            outcome.error.as_deref(),
            outcome.published_at,
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn refresh_post_status(&self, team: TeamId, post: PostId) -> WorkerResult<PostStatus> {
        let mut scope = self.scope(team).await?;
        let stored = looptake_db::posts::fetch(&mut scope, post)
            .await
            .map_err(missing("the post"))?;
        // The one definition of `partial`, shared with the API.
        let derived = derive_status(&stored.targets);

        if derived != stored.post.status {
            let published_at = (derived == PostStatus::Posted).then(|| self.clock.now());
            looptake_db::posts::set_status(
                &mut scope,
                post,
                stored.post.status,
                derived,
                None,
                published_at,
            )
            .await?;
        }
        scope.commit().await?;
        Ok(derived)
    }

    async fn set_post_render_status(
        &self,
        team: TeamId,
        post: PostId,
        to: RenderStatus,
        _error: Option<&str>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::posts::set_render_status(&mut scope, post, to).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn stale_analytics(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<PostTarget>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::posts::stale_analytics(&mut scope, before, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn due(
        &self,
        team: TeamId,
        now: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<crate::ports::DuePost>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::posts::due(&mut scope, now, limit).await?;
        scope.commit().await?;
        // Projected here with no filtering. Whether a due post may be published is decided once,
        // in `crate::jobs::reconcile`.
        Ok(rows
            .into_iter()
            .map(|row| crate::ports::DuePost {
                id: row.id,
                workspace_id: row.workspace_id,
                content_id: row.content_id,
                scheduled_time: row.scheduled_time,
                render_status: row.render_status,
                approval_status: row.approval_status,
                sandbox: row.sandbox,
            })
            .collect())
    }

    async fn record_analytics(
        &self,
        team: TeamId,
        target: Uuid,
        snapshot: &AnalyticsSnapshot,
    ) -> WorkerResult<bool> {
        let mut scope = self.scope(team).await?;
        let written = looptake_db::posts::set_target_analytics(
            &mut scope,
            target,
            snapshot.views,
            snapshot.likes,
            snapshot.comments,
            snapshot.shares,
            snapshot.saves,
            snapshot.fetched_at,
        )
        .await?;
        scope.commit().await?;
        Ok(written)
    }
}

#[async_trait]
impl AccountStore for PgStore {
    async fn credentials(
        &self,
        team: TeamId,
        account: AccountId,
    ) -> WorkerResult<AccountCredentials> {
        let mut scope = self.scope(team).await?;
        let stored = looptake_db::accounts::fetch(&mut scope, account)
            .await
            .map_err(missing("the connected account"))?;
        scope.commit().await?;
        // A disconnected or stopped account opens nothing: a configuration failure, not a `401`.
        // The message is `crate::ports::NO_ACCESS_TOKEN` because `crate::jobs::publish` matches on
        // it.
        if !stored.is_publishable() {
            return Err(WorkerError::Provider(
                looptake_providers::ProviderError::Config(crate::ports::NO_ACCESS_TOKEN),
            ));
        }
        let key = self
            .connector
            .access_token(self, team)
            .await
            .map_err(connection_error)?;
        Ok(AccountCredentials::new(key, stored.remote_account_id)?)
    }

    async fn refused(&self, team: TeamId, used: &ApiKey) -> WorkerResult<bool> {
        self.connector
            .refused(self, team, used)
            .await
            .map_err(connection_error)
    }
}

fn connection_error(error: ConnectionError<looptake_db::DbError>) -> WorkerError {
    match error {
        ConnectionError::Store(error) => error.into(),
        ConnectionError::Provider(error) => WorkerError::Provider(error),
    }
}

/// The team's connection under its row lock, until the scope commits or drops.
struct LockedConnection<'a> {
    scope: TeamScope<'a>,
    connection: Option<looptake_core::Connection>,
}

#[async_trait]
impl ConnectionLock for LockedConnection<'_> {
    type Error = looptake_db::DbError;

    fn connection(&self) -> Option<&looptake_core::Connection> {
        self.connection.as_ref()
    }

    async fn renew(
        self: Box<Self>,
        grant: &looptake_core::OAuthGrant,
        scopes: &[String],
    ) -> Result<(), Self::Error> {
        let Self { mut scope, .. } = *self;
        looptake_db::vicevox::renew(&mut scope, grant, scopes).await?;
        scope.commit().await
    }

    async fn needs_reconnect(self: Box<Self>, reason: &str) -> Result<(), Self::Error> {
        let Self { mut scope, .. } = *self;
        looptake_db::vicevox::needs_reconnect(&mut scope, reason).await?;
        scope.commit().await
    }
}

#[async_trait]
impl ConnectionStore for PgStore {
    type Error = looptake_db::DbError;

    async fn connection(
        &self,
        team: TeamId,
    ) -> Result<Option<looptake_core::Connection>, Self::Error> {
        let mut scope = self.db.scope(team).await?;
        let connection = looptake_db::vicevox::fetch(&mut scope).await?;
        scope.commit().await?;
        Ok(connection)
    }

    async fn lock(
        &self,
        team: TeamId,
    ) -> Result<Box<dyn ConnectionLock<Error = Self::Error> + '_>, Self::Error> {
        let mut scope = self.db.scope(team).await?;
        let connection = looptake_db::vicevox::lock(&mut scope).await?;
        Ok(Box::new(LockedConnection { scope, connection }))
    }
}

/// A plan's or a production's writes, inside the transaction that holds its lock.
struct PgRunWrites<'a, 'b> {
    scope: &'a mut TeamScope<'b>,
    at: DateTime<Utc>,
    terms: looptake_db::usage::Terms,
}

#[async_trait]
impl crate::chain::RunWrites for PgRunWrites<'_, '_> {
    async fn start(&mut self, rows: &crate::chain::StepRun) -> WorkerResult<bool> {
        let reserved = rows.item.reserved_micros;
        // A hold of nothing writes nothing.
        if reserved > 0 {
            let usage = looptake_db::usage::NewUsage::new(
                rows.entry_id,
                looptake_core::UsageKind::Lab,
                rows.item.lane,
                reserved,
                Some(rows.item.id),
                looptake_db::lab::ITEM_REF_KIND,
            )
            .with_model(rows.item.model.clone());
            match looptake_db::usage::reserve(self.scope, &self.terms, &usage, self.at).await {
                Ok(_) => {}
                // A refused reservation writes no row, so the transaction goes on.
                Err(DbError::Core(looptake_core::CoreError::Usage(_))) => return Ok(false),
                Err(other) => return Err(other.into()),
            }
        }
        looptake_db::lab::create_run(self.scope, &rows.run).await?;
        looptake_db::lab::create_item(self.scope, &rows.item).await?;
        looptake_db::jobs::enqueue(self.scope, &rows.job).await?;
        Ok(true)
    }
}

#[async_trait]
impl crate::chain::ChainWrites for PgRunWrites<'_, '_> {
    async fn post(&mut self, rows: &crate::chain::StepPost) -> WorkerResult<()> {
        looptake_db::content::create(self.scope, &rows.content).await?;
        looptake_db::posts::create_in(self.scope, &rows.post, rows.sandbox).await?;
        looptake_db::jobs::enqueue(self.scope, &rows.job).await?;
        Ok(())
    }
}

#[async_trait]
impl crate::ports::ProductionStore for PgStore {
    async fn production(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_core::production::Production> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::productions::get(&mut scope, id)
            .await
            .map_err(missing("the production"))?;
        scope.commit().await?;
        Ok(row)
    }

    async fn save_production(
        &self,
        team: TeamId,
        production: &looptake_core::production::Production,
    ) -> WorkerResult<Option<looptake_core::production::Production>> {
        let mut scope = self.scope(team).await?;
        match looptake_db::productions::save(&mut scope, production).await {
            Ok(row) => {
                scope.commit().await?;
                Ok(Some(row))
            }
            Err(DbError::Conflict { constraint })
                if constraint == looptake_db::productions::REVISION_CONFLICT =>
            {
                Ok(None)
            }
            Err(other) => Err(missing("the production")(other)),
        }
    }

    async fn advance_takes(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_core::production::Production> {
        let mut scope = self.scope(team).await?;
        let terms = self.terms(&mut scope, at).await?;
        let mut production = looptake_db::productions::lock(&mut scope, id)
            .await
            .map_err(missing("the production"))?;
        let mut items = Vec::new();
        for item in crate::production::running_items(&production) {
            items.push(looptake_db::lab::item(&mut scope, item).await?);
        }
        let before = production.clone();
        crate::production::move_takes(
            &mut production,
            &items,
            mint,
            &mut PgRunWrites {
                scope: &mut scope,
                at,
                terms,
            },
        )
        .await?;
        if production == before {
            scope.commit().await?;
            return Ok(production);
        }
        let saved = looptake_db::productions::save(&mut scope, &production).await?;
        scope.commit().await?;
        Ok(saved)
    }

    async fn bible(
        &self,
        team: TeamId,
        series: Uuid,
    ) -> WorkerResult<Option<looptake_core::production::series::Bible>> {
        let mut scope = self.scope(team).await?;
        let found = match looptake_db::productions::get_series(&mut scope, series).await {
            Ok(row) => Some(row.bible),
            Err(DbError::NotFound) => None,
            Err(other) => return Err(other.into()),
        };
        scope.commit().await?;
        Ok(found)
    }

    async fn remember_episode(
        &self,
        team: TeamId,
        series: Uuid,
        note: looptake_core::production::series::EpisodeNote,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        match looptake_db::productions::get_series(&mut scope, series).await {
            Ok(mut row) => {
                row.bible.remember(note);
                looptake_db::productions::save_series(&mut scope, &row).await?;
            }
            Err(DbError::NotFound) => {}
            Err(other) => return Err(other.into()),
        }
        scope.commit().await?;
        Ok(())
    }

    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> WorkerResult<Vec<looptake_core::production::cast::CastMember>> {
        let mut scope = self.scope(team).await?;
        let found = looptake_db::productions::elements(&mut scope, workspace, ids).await?;
        scope.commit().await?;
        Ok(found)
    }

    async fn add_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        members: &[looptake_core::production::cast::CastMember],
    ) -> WorkerResult<()> {
        for member in members {
            // One transaction each, so a member already in the library does not undo the rest.
            let mut scope = self.scope(team).await?;
            match looptake_db::productions::add_member(&mut scope, workspace, member).await {
                Ok(()) => scope.commit().await?,
                Err(DbError::Conflict { .. } | DbError::InvalidRow { .. }) => {}
                Err(other) => return Err(other.into()),
            }
        }
        Ok(())
    }
}

#[async_trait]
impl crate::ports::ChainStore for PgStore {
    async fn advance_lab_chain(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
        mint: &(dyn Fn() -> Uuid + Send + Sync),
    ) -> WorkerResult<looptake_db::lab_chains::LabChain> {
        let mut scope = self.scope(team).await?;
        let terms = self.terms(&mut scope, at).await?;
        let mut chain = looptake_db::lab_chains::lock(&mut scope, id)
            .await
            .map_err(missing("the plan"))?;
        let mut items = Vec::new();
        for item in chain.steps.iter().filter_map(|step| step.item_id) {
            items.push(looptake_db::lab::item(&mut scope, item).await?);
        }
        crate::chain::move_on(
            &mut chain,
            &items,
            at,
            mint,
            &mut PgRunWrites {
                scope: &mut scope,
                at,
                terms,
            },
        )
        .await?;
        let saved = looptake_db::lab_chains::save(&mut scope, &chain).await?;
        scope.commit().await?;
        Ok(saved)
    }
}

#[async_trait]
impl crate::ports::LabStore for PgStore {
    async fn lab_job(&self, team: TeamId, item: Uuid) -> WorkerResult<crate::ports::LabJob> {
        let mut scope = self.scope(team).await?;
        let item = looptake_db::lab::item(&mut scope, item)
            .await
            .map_err(missing("the lab item"))?;
        let run = looptake_db::lab::run(&mut scope, item.run_id)
            .await
            .map_err(missing("the lab run"))?
            .run;
        scope.commit().await?;
        Ok(crate::ports::LabJob { run, item })
    }

    async fn claim_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_db::lab::ItemClaim> {
        let mut scope = self.scope(team).await?;
        let loaded = looptake_db::subscriptions::load(&mut scope).await?;
        let slots = looptake_db::lab::Slots::of(&loaded.allowance(self.billing, at));
        let claim = looptake_db::lab::claim_item(&mut scope, item, slots, at)
            .await
            .map_err(missing("the lab item"))?;
        scope.commit().await?;
        Ok(claim)
    }

    async fn note_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        note: &serde_json::Value,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::lab::note_item(&mut scope, item, note).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn record_lab_submission(
        &self,
        team: TeamId,
        item: Uuid,
        provider_job_id: &str,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::lab::record_submission(&mut scope, item, provider_job_id).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn finish_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        settlement: &looptake_db::lab::Settlement,
    ) -> WorkerResult<Option<looptake_db::lab::LabItem>> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::lab::finish_item(&mut scope, item, settlement).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn fail_lab_item(
        &self,
        team: TeamId,
        item: Uuid,
        error: &str,
        at: DateTime<Utc>,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::lab::fail_item(&mut scope, item, error, at).await?;
        scope.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl crate::ports::CreationStore for PgStore {
    async fn creation(
        &self,
        team: TeamId,
        id: Uuid,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::creations::get(&mut scope, id)
            .await
            .map_err(missing("the creation"))?;
        scope.commit().await?;
        Ok(row)
    }

    async fn save_creation(
        &self,
        team: TeamId,
        creation: &looptake_db::creations::Creation,
    ) -> WorkerResult<looptake_db::creations::Creation> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::creations::save(&mut scope, creation)
            .await
            .map_err(missing("the creation"))?;
        scope.commit().await?;
        Ok(row)
    }

    async fn record_creation(
        &self,
        team: TeamId,
        candidates: &[looptake_db::generations::NewGeneration],
        chosen: &[(looptake_core::GenerationId, ContentId)],
    ) -> WorkerResult<Vec<Content>> {
        let mut scope = self.scope(team).await?;
        let created = looptake_db::generations::create_many(&mut scope, candidates).await?;
        let mut out = Vec::with_capacity(chosen.len());
        for (generation_id, content_id) in chosen {
            let Some(generation) = created.iter().find(|row| row.id == *generation_id) else {
                return Err(WorkerError::payload(
                    "a chosen hook is not among the candidates",
                ));
            };
            let content = looptake_db::content::create(
                &mut scope,
                &looptake_db::content::NewContent {
                    id: *content_id,
                    workspace_id: generation.workspace_id,
                    generation_id: Some(generation.id),
                    format: generation.format,
                    deck: generation.deck.clone(),
                    usage_micros: 0,
                },
            )
            .await?;
            looptake_db::generations::accept(&mut scope, generation.id, *content_id).await?;
            out.push(content);
        }
        scope.commit().await?;
        Ok(out)
    }

    async fn schedule_creation(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        post: PostId,
        content: ContentId,
        copy: &crate::ports::CreationCopy,
        schedule: &looptake_db::creations::CreationSchedule,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let new = schedule.post(
            workspace,
            post,
            content,
            copy.caption.clone(),
            copy.hashtags.clone(),
            &copy.target_ids,
        );
        looptake_db::posts::create_in(&mut scope, &new, schedule.sandbox).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn fail_creation(&self, team: TeamId, id: Uuid, error: &str) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        let mut row = looptake_db::creations::get(&mut scope, id)
            .await
            .map_err(missing("the creation"))?;
        if !row.is_terminal() {
            "failed".clone_into(&mut row.status);
            row.error = Some(error.to_owned());
            looptake_db::creations::save(&mut scope, &row).await?;
        }
        scope.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl UsageStore for PgStore {
    async fn settle(
        &self,
        team: TeamId,
        request: &Settlement,
    ) -> WorkerResult<looptake_db::usage::Settled> {
        let mut scope = self.scope(team).await?;
        let at = self.clock.now();
        let terms = self.terms(&mut scope, at).await?;
        let settled = looptake_db::usage::settle(
            &mut scope,
            &terms,
            request.entry_id,
            request.ref_id,
            request.subject.as_str(),
            request.total,
            request.note.as_deref(),
            at,
        )
        .await?;

        // Stamped in the same scope as the ledger row, so a retry sees both or neither.
        if matches!(settled, looptake_db::usage::Settled::Written(_)) {
            match request.subject {
                UsageSubject::Content => {
                    looptake_db::content::mark_refunded(
                        &mut scope,
                        ContentId::from_uuid(request.ref_id),
                        at,
                    )
                    .await?;
                }
                UsageSubject::StudioRender => {
                    looptake_db::content::mark_studio_refunded(&mut scope, request.ref_id, at)
                        .await?;
                }
                UsageSubject::InfluencerVideo => {
                    looptake_db::influencers::mark_refunded(
                        &mut scope,
                        looptake_core::VideoId::from_uuid(request.ref_id),
                        at,
                    )
                    .await?;
                }
                UsageSubject::Creation => {
                    looptake_db::creations::mark_refunded(&mut scope, request.ref_id, at).await?;
                }
                UsageSubject::LabItem => {
                    looptake_db::lab::mark_refunded(&mut scope, request.ref_id, at).await?;
                }
                UsageSubject::Influencer => {
                    looptake_db::influencers::mark_preview_refunded(
                        &mut scope,
                        looptake_core::InfluencerId::from_uuid(request.ref_id),
                        at,
                    )
                    .await?;
                }
            }
        }
        scope.commit().await?;
        Ok(settled)
    }

    async fn allowance(
        &self,
        team: TeamId,
        at: DateTime<Utc>,
    ) -> WorkerResult<looptake_core::Allowance> {
        let mut scope = self.scope(team).await?;
        let loaded = looptake_db::subscriptions::load(&mut scope).await?;
        scope.commit().await?;
        Ok(loaded.allowance(self.billing, at))
    }

    async fn left(&self, team: TeamId, at: DateTime<Utc>) -> WorkerResult<Option<i64>> {
        let mut scope = self.scope(team).await?;
        let terms = self.terms(&mut scope, at).await?;
        let reading = looptake_db::usage::reading(&mut scope, &terms).await?;
        scope.commit().await?;
        Ok(reading.meter.left())
    }

    async fn record(
        &self,
        team: TeamId,
        usage: &looptake_db::usage::NewUsage,
    ) -> WorkerResult<looptake_db::usage::Moved> {
        let mut scope = self.scope(team).await?;
        let at = self.clock.now();
        let terms = self.terms(&mut scope, at).await?;
        let moved = looptake_db::usage::record(&mut scope, &terms, usage, at).await?;
        scope.commit().await?;
        Ok(moved)
    }

    async fn housekeep(
        &self,
        team: TeamId,
        keep_quotas_from: NaiveDate,
        at: DateTime<Utc>,
    ) -> WorkerResult<Housekeeping> {
        let mut scope = self.scope(team).await?;
        let terms = self.terms(&mut scope, at).await?;
        // One transaction for both, so a failure leaves neither half applied.
        let used = looptake_db::usage::recompute(&mut scope).await?;
        let pruned = looptake_db::quotas::prune_usage(&mut scope, keep_quotas_from).await?;
        let period = looptake_db::usage::reading(&mut scope, &terms)
            .await?
            .period;
        scope.commit().await?;
        Ok(Housekeeping {
            period,
            used,
            quota_rows_pruned: pruned,
        })
    }
}

#[async_trait]
impl AutomationStore for PgStore {
    async fn load(&self, team: TeamId, id: AutomationId) -> WorkerResult<AutomationSubject> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::automations::fetch(&mut scope, id)
            .await
            .map_err(missing("the automation"))?;
        // Read now, not trusted from the payload: the archive can land between launch and this job.
        // See `AutomationSubject::workspace_archived`.
        let workspace = looptake_db::workspaces::fetch(&mut scope, row.workspace_id)
            .await
            .map_err(missing("the automation's workspace"))?;
        let accounts = selected_accounts(&row.selected_accounts);
        let networks = networks(
            looptake_db::accounts::fetch_many(&mut scope, &accounts)
                .await?
                .iter()
                .map(|account| account.vicevox_platform.as_str()),
        );
        scope.commit().await?;

        Ok(AutomationSubject {
            id: row.id,
            workspace_id: row.workspace_id,
            status: row.status,
            workspace_archived: !workspace.is_active(),
            timezone: row.cadence.timezone.name().to_owned(),
            cadence: row.cadence,
            prompt: setting_str(&row.settings, "prompt"),
            format: setting_str(&row.settings, "format").and_then(|value| value.parse().ok()),
            max_posts: setting_usize(&row.settings, "maxPosts")
                .unwrap_or(looptake_agent::MAX_PLANNED_POSTS),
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
        let mut scope = self.scope(team).await?;
        let at = self.clock.now();
        looptake_db::automations::set_status(&mut scope, id, from, to, at).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn finished(
        &self,
        team: TeamId,
        today: NaiveDate,
        limit: i64,
    ) -> WorkerResult<Vec<FinishedAutomation>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::automations::finished(&mut scope, today, limit).await?;
        scope.commit().await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                // `SELECT_FINISHED` only returns rows with `scheduled_through`; `filter_map` rather
                // than `expect` because a worker panic holds the lease until it expires.
                row.scheduled_through.map(|through| FinishedAutomation {
                    id: row.id,
                    workspace_id: row.workspace_id,
                    scheduled_through: through,
                })
            })
            .collect())
    }

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<BrandContext> {
        let mut scope = self.scope(team).await?;
        let stored = looptake_db::brand::find(&mut scope, workspace).await?;
        scope.commit().await?;
        stored.map(|row| row.context).ok_or(WorkerError::Missing {
            subject: "the workspace's brand context",
        })
    }

    async fn recent_angles(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<Vec<UsedAngle>> {
        let mut scope = self.scope(team).await?;
        let page = Page::of(u32::try_from(limit.clamp(1, 200)).unwrap_or(200));
        let listed =
            looptake_db::generations::list(&mut scope, workspace, None, None, page).await?;
        scope.commit().await?;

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

        let mut scope = self.scope(team).await?;
        // All-or-nothing in one scope, so a half-generated automation cannot reach review.
        let created = looptake_db::generations::create_many(&mut scope, &rows).await?;
        scope.commit().await?;
        Ok(created.len())
    }

    async fn set_scheduled_through(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::automations::extend_through(&mut scope, id, through).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn reviewed(
        &self,
        team: TeamId,
        id: AutomationId,
        limit: usize,
    ) -> WorkerResult<Vec<ReviewedSuggestion>> {
        let mut scope = self.scope(team).await?;
        let page = Page::of(u32::try_from(limit.clamp(1, 500)).unwrap_or(100));
        // Only rows nobody has scheduled yet. The filter is in the statement because `limit` is
        // `slots.len()`: filtering after the window would return too few rows on a reclaim.
        let listed =
            looptake_db::generations::list_pending_for_automation(&mut scope, id, page).await?;
        scope.commit().await?;

        Ok(listed
            .items
            .into_iter()
            .map(|row| {
                // Read before the struct below moves a field out of `row`, through the one
                // accessor that defines "withheld".
                let withheld = row.withholding().map(|finding| finding.rule);
                ReviewedSuggestion {
                    id: row.id,
                    post_caption: if row.post_caption.trim().is_empty() {
                        row.caption.clone()
                    } else {
                        row.post_caption.clone()
                    },
                    hashtags: row.hashtags,
                    has_deck: row.deck.is_some(),
                    withheld,
                }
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
        let mut scope = self.scope(team).await?;

        let generation = looptake_db::generations::fetch(&mut scope, plan.generation_id)
            .await
            .map_err(missing("the suggestion"))?;
        let Some(deck) = generation.deck.clone() else {
            return Err(WorkerError::payload(
                "a suggestion with no deck cannot be scheduled",
            ));
        };
        // The brand-safety gate is not re-checked here: `looptake_db::generations::accept`
        // refuses a withheld suggestion with `DbError::Withheld`, which rolls back the whole
        // transaction. `jobs::launch` also filters withheld suggestions out first.

        // Content, post, targets and the suggestion's move in one transaction, so a crash cannot
        // leave a post with no content or a suggestion with no post.
        looptake_db::content::create(
            &mut scope,
            &looptake_db::content::NewContent {
                id: plan.content_id,
                workspace_id: workspace,
                generation_id: Some(plan.generation_id),
                format: generation.format,
                deck: Some(deck),
                usage_micros: 0,
            },
        )
        .await?;
        looptake_db::generations::accept(&mut scope, plan.generation_id, plan.content_id).await?;
        looptake_db::generations::set_status(
            &mut scope,
            plan.generation_id,
            looptake_core::GenerationStatus::Accepted,
            looptake_core::GenerationStatus::Scheduled,
        )
        .await?;
        // The automation's own declarations, copied onto every slot. Read from the row in this
        // transaction.
        let automation_row = looptake_db::automations::fetch(&mut scope, automation)
            .await
            .map_err(missing("the automation"))?;
        looptake_db::posts::create(
            &mut scope,
            &looptake_db::posts::NewPost {
                id: plan.post_id,
                workspace_id: workspace,
                content_id: Some(plan.content_id),
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(plan.scheduled_time),
                // Never held: a launched automation's slots were reviewed by a human. Pausing is
                // `AutomationStatus::Paused`'s job.
                held: false,
                timezone: plan.timezone.clone(),
                caption: plan.caption.clone(),
                hashtags: plan.hashtags.clone(),
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: Some(automation),
                idempotency_key: None,
                approval_status: plan.approval_status,
                declarations: automation_row.declarations,
                targets: plan
                    .targets
                    .iter()
                    .map(|(id, account)| looptake_db::posts::NewPostTarget {
                        id: *id,
                        account_id: *account,
                        // Empty on purpose: a target's own words belong on the post, once its
                        // caption exists (`PATCH /posts/{id}`'s `perPlatform`).
                        copy: looptake_core::CopyOverride::default(),
                    })
                    .collect(),
            },
        )
        .await?;
        scope.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl WebhookStore for PgStore {
    async fn subscribers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        event: &str,
    ) -> WorkerResult<Vec<WebhookEndpoint>> {
        let mut scope = self.scope(team).await?;
        let rows = looptake_db::webhooks::subscribers(&mut scope, workspace, event).await?;
        scope.commit().await?;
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
        let mut scope = self.scope(team).await?;
        // `next_attempt_at` is null: the first attempt runs as a queued job. The column records the
        // intent for later retries, shown by `GET /webhooks`.
        looptake_db::webhooks::enqueue_delivery(&mut scope, id, webhook, event, payload, None)
            .await?;
        scope.commit().await?;
        Ok(())
    }

    async fn delivery(&self, team: TeamId, id: Uuid) -> WorkerResult<PendingDelivery> {
        let mut scope = self.scope(team).await?;
        let row = looptake_db::webhooks::fetch_delivery(&mut scope, id)
            .await
            .map_err(missing("the webhook delivery"))?;
        // The URL comes from the subscription, so retries use a corrected endpoint.
        let endpoint = looptake_db::webhooks::fetch(&mut scope, row.webhook_id)
            .await
            .map_err(missing("the webhook subscription"))?;
        scope.commit().await?;
        Ok(PendingDelivery {
            id: row.id,
            webhook_id: row.webhook_id,
            url: endpoint.url,
            event: row.event,
            payload: row.payload,
            attempts: row.attempts,
            status: row.status,
        })
    }

    async fn signing_secret(&self, team: TeamId, webhook: Uuid) -> WorkerResult<ApiKey> {
        let mut scope = self.scope(team).await?;
        let sealed = looptake_db::webhooks::fetch_secret(&mut scope, webhook)
            .await
            .map_err(missing("the webhook subscription"))?;
        scope.commit().await?;

        // The only place a webhook signing secret exists in clear. It lives for one HMAC, in an
        // `ApiKey` whose `Debug` refuses to print it.
        let secret = self.sealer.open(&sealed, SealPurpose::WebhookSecret)?;
        Ok(ApiKey::new(secret)?)
    }

    async fn record_attempt(
        &self,
        team: TeamId,
        delivery: Uuid,
        webhook: Uuid,
        outcome: &AttemptOutcome,
    ) -> WorkerResult<DeliveryProgress> {
        let now = self.clock.now();
        let mut scope = self.scope(team).await?;

        let status = match &outcome.verdict {
            AttemptVerdict::Accepted => {
                let recorded = looptake_db::webhooks::mark_delivered(
                    &mut scope,
                    delivery,
                    &outcome.attempt,
                    outcome.response_body.as_deref(),
                )
                .await?;
                if !recorded {
                    // Settled by somebody else: the `and status = 'pending'` guard working.
                    let row = looptake_db::webhooks::fetch_delivery(&mut scope, delivery).await?;
                    scope.commit().await?;
                    return Ok(DeliveryProgress {
                        status: row.status,
                        attempts: row.attempts,
                        endpoint_disabled: false,
                    });
                }
                looptake_db::enums::DeliveryStatus::Delivered
            }
            AttemptVerdict::Retry {
                next_attempt_at,
                max_attempts,
            } => {
                looptake_db::webhooks::mark_attempt_failed(
                    &mut scope,
                    delivery,
                    &outcome.attempt,
                    outcome.response_body.as_deref(),
                    outcome.attempt.error.as_deref().unwrap_or("no response"),
                    *max_attempts,
                    *next_attempt_at,
                )
                .await?
            }
            AttemptVerdict::Refused { reason } => {
                // `max_attempts = 1` makes this attempt the last one, since the statement decides
                // terminality from the row's own counter.
                looptake_db::webhooks::mark_attempt_failed(
                    &mut scope,
                    delivery,
                    &outcome.attempt,
                    outcome.response_body.as_deref(),
                    reason,
                    1,
                    now,
                )
                .await?
            }
        };

        // The endpoint's streak moves in the same transaction as the delivery's status.
        let mut endpoint_disabled = false;
        match status {
            looptake_db::enums::DeliveryStatus::Delivered => {
                looptake_db::webhooks::record_success(&mut scope, webhook, now).await?;
            }
            looptake_db::enums::DeliveryStatus::Failed => {
                let reason =
                    crate::jobs::webhook::disabled_reason(looptake_db::webhooks::FAILURE_LIMIT);
                let (streak, disabled) =
                    looptake_db::webhooks::record_failure(&mut scope, webhook, now, &reason)
                        .await?;
                // Reported on the transition only, so an endpoint that is already off does not log
                // a new line per event.
                endpoint_disabled = disabled && streak == looptake_db::webhooks::FAILURE_LIMIT;
            }
            looptake_db::enums::DeliveryStatus::Pending => {}
        }

        let row = looptake_db::webhooks::fetch_delivery(&mut scope, delivery).await?;
        scope.commit().await?;
        Ok(DeliveryProgress {
            status: row.status,
            attempts: row.attempts,
            endpoint_disabled,
        })
    }
}

#[async_trait]
impl TrendStore for PgStore {
    async fn record(&self, observations: &[NewObservation]) -> WorkerResult<usize> {
        // Not one transaction: a partial day of trends is better than none, and the upsert is
        // idempotent.
        let stored = looptake_db::trends::upsert_many(self.db.unscoped(), observations).await?;
        Ok(stored.len())
    }

    async fn recent(&self, platform: Option<Platform>, limit: i64) -> WorkerResult<Vec<Trend>> {
        let page = Page::of(u32::try_from(limit.clamp(1, 500)).unwrap_or(200));
        let listed =
            looptake_db::trends::list(self.db.unscoped(), platform, None, None, page).await?;
        Ok(listed
            .items
            .into_iter()
            .map(|observation| observation.trend)
            .collect())
    }

    async fn prune(&self, keep_from: NaiveDate) -> WorkerResult<u64> {
        Ok(looptake_db::trends::prune(self.db.unscoped(), keep_from).await?)
    }
}

#[async_trait]
impl SessionStore for PgStore {
    async fn delete_expired_sessions(
        &self,
        before: DateTime<Utc>,
        limit: i64,
    ) -> WorkerResult<u64> {
        // `unscoped`: `sessions` has no tenant policy, because the session lookup establishes the
        // tenant.
        Ok(looptake_db::sessions::delete_expired(self.db.unscoped(), before, limit).await?)
    }
}

/// Read one target row, turning "no row" into this crate's own missing error.
///
/// Read by `post_id`; a post has few targets, so filtering in the process is cheap.
async fn find_target(
    scope: &mut TeamScope<'_>,
    post: PostId,
    target: Uuid,
) -> WorkerResult<PostTarget> {
    looptake_db::posts::list_targets(scope, post)
        .await?
        .into_iter()
        .find(|row| row.id == target)
        .ok_or(WorkerError::Missing {
            subject: "the post target",
        })
}

/// What a target that is not claimable is.
fn classify(row: &PostTarget) -> TargetClaim {
    match row.status {
        PostStatus::Publishing => {
            row.platform_post_id
                .clone()
                .map_or(TargetClaim::Unresolved, |handle| TargetClaim::Resume {
                    handle: looptake_providers::PublishHandle::new(handle),
                })
        }
        status => TargetClaim::Settled { status },
    }
}

/// Turn `NotFound` into a named missing subject, leaving every other failure alone.
fn missing(subject: &'static str) -> impl Fn(DbError) -> WorkerError {
    move |error| match error {
        DbError::NotFound => WorkerError::Missing { subject },
        other => WorkerError::Database(other),
    }
}

/// A string setting off an automation's free-form `settings` object.
fn setting_str(settings: &serde_json::Value, key: &str) -> Option<String> {
    settings
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// A positive integer setting.
fn setting_usize(settings: &serde_json::Value, key: &str) -> Option<usize> {
    settings
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
}

/// The accounts a customer picked, out of `automations.selected_accounts`.
///
/// The column is `{"vicevox": ["<uuid>"]}`, as `POST /posts` takes. Any other key is ignored. An id
/// that does not parse is dropped rather than failing the launch.
fn selected_accounts(selected: &serde_json::Value) -> Vec<AccountId> {
    selected
        .get(Platform::ViceVox.as_str())
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().and_then(|raw| raw.parse::<AccountId>().ok()))
        .collect()
}

/// The networks in [`Platform::NETWORKS`] among the accounts' `vicevox_platform` values, sorted
/// and without repeats. A network copy fitting does not know (Reddit, `LinkedIn`) is left out.
fn networks<'a>(accounts: impl Iterator<Item = &'a str>) -> Vec<Platform> {
    let mut networks: Vec<Platform> = accounts
        .filter_map(|network| network.parse::<Platform>().ok())
        .filter(|network| Platform::NETWORKS.contains(network))
        .collect();
    networks.sort_unstable();
    networks.dedup();
    networks
}

/// Whole seconds, floored at one, as the queue functions take them.
///
/// `looptake_claim_job` raises on a lease of zero.
fn seconds(duration: std::time::Duration) -> i32 {
    i32::try_from(duration.as_secs()).unwrap_or(i32::MAX).max(1)
}

#[async_trait]
impl crate::ports::NotifyStore for PgStore {
    async fn audience(&self, team: TeamId) -> WorkerResult<crate::ports::Audience> {
        let mut scope = self.scope(team).await?;
        let recipients = looptake_db::notifications::recipients(&mut scope).await?;
        let branding = looptake_db::branding::find(&mut scope).await?;
        let active = looptake_db::usage::any(&mut scope).await?;
        scope.commit().await?;
        Ok(crate::ports::Audience {
            recipients,
            sender: crate::jobs::email::sender_for(branding.as_ref()),
            active,
        })
    }

    async fn nudge(
        &self,
        team: TeamId,
        user: looptake_core::UserId,
        event: looptake_db::notifications::Event,
        at: DateTime<Utc>,
        entropy: &dyn looptake_core::Entropy,
    ) -> WorkerResult<Option<String>> {
        let token = self.sealer.seal(
            &format!("{team} {user} {}", event.as_str()),
            looptake_providers::SealPurpose::Unsubscribe,
            entropy,
        )?;
        let mut scope = self.scope(team).await?;
        let claimed = looptake_db::notifications::claim_nudge(&mut scope, user, at).await?;
        scope.commit().await?;
        Ok(claimed.then(|| {
            base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token)
        }))
    }
}

#[async_trait]
impl crate::ports::BrandKitStore for PgStore {
    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> WorkerResult<Option<looptake_core::BrandKit>> {
        let mut scope = self.scope(team).await?;
        let Some(stored) = looptake_db::brand_kits::find(&mut scope, workspace).await? else {
            scope.commit().await?;
            return Ok(None);
        };
        let logo = match stored.logo_asset_id {
            Some(id) => match looptake_db::assets::fetch(&mut scope, id).await {
                Ok(asset) => Some(asset.url),
                Err(looptake_db::DbError::NotFound) => None,
                Err(error) => return Err(error.into()),
            },
            None => None,
        };
        let name = looptake_db::workspaces::fetch(&mut scope, workspace)
            .await?
            .name;
        scope.commit().await?;
        Ok(Some(stored.to_kit(logo, &name)))
    }
}

#[async_trait]
impl crate::ports::ElementWriter for PgStore {
    async fn revise_element(
        &self,
        team: TeamId,
        id: looptake_core::ElementId,
        body: &looptake_core::ElementBody,
        note: &str,
    ) -> WorkerResult<()> {
        let mut scope = self.scope(team).await?;
        looptake_db::elements::revise(&mut scope, id, body, note, None).await?;
        scope.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This file's own source, with this test module cut off the end.
    ///
    /// These functions need a live Postgres, so some checks read the source instead. The cut stops
    /// the needles below from matching themselves.
    fn source_above_the_tests() -> &'static str {
        include_str!("postgres.rs")
            .split("\n#[cfg(test)]\n")
            .next()
            .unwrap_or_default()
    }

    /// The same region with every comment body and string-literal body blanked.
    ///
    /// A "is this called" assertion must read this, not [`source_above_the_tests`], or a comment
    /// can satisfy it. Offsets and newlines survive, so [`literal_target_transitions`] reads the
    /// right lines. The lexer is a copy of the one in `crates/db/src/posts.rs`'s tests.
    fn code_above_the_tests() -> String {
        blank_comments_and_literals(source_above_the_tests())
    }

    /// The same lexer over any source, so a scan can ask its question of another file.
    fn blank_comments_and_literals(source: &str) -> String {
        fn blank(out: &mut [u8], from: usize, to: usize) {
            for byte in &mut out[from..to] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        let src = source.as_bytes();
        let mut out = src.to_vec();
        let mut i = 0_usize;
        while i < src.len() {
            match src[i] {
                b'/' if src.get(i + 1) == Some(&b'/') => {
                    let end = src[i..]
                        .iter()
                        .position(|byte| *byte == b'\n')
                        .map_or(src.len(), |at| i + at);
                    blank(&mut out, i, end);
                    i = end;
                }
                b'/' if src.get(i + 1) == Some(&b'*') => {
                    let mut at = i + 2;
                    while at + 1 < src.len() && !(src[at] == b'*' && src[at + 1] == b'/') {
                        at += 1;
                    }
                    let end = (at + 2).min(src.len());
                    blank(&mut out, i, end);
                    i = end;
                }
                b'r' if i == 0 || !(src[i - 1].is_ascii_alphanumeric() || src[i - 1] == b'_') => {
                    let mut at = i + 1;
                    let mut hashes = 0_usize;
                    while src.get(at) == Some(&b'#') {
                        hashes += 1;
                        at += 1;
                    }
                    if src.get(at) != Some(&b'"') {
                        i += 1;
                        continue;
                    }
                    let open = at + 1;
                    let mut end = src.len();
                    let mut scan = open;
                    while scan < src.len() {
                        if src[scan] == b'"'
                            && (0..hashes).all(|h| src.get(scan + 1 + h) == Some(&b'#'))
                        {
                            end = scan;
                            break;
                        }
                        scan += 1;
                    }
                    blank(&mut out, open, end);
                    i = (end + 1 + hashes).min(src.len());
                }
                b'"' => {
                    let open = i + 1;
                    let mut at = open;
                    while at < src.len() {
                        if src[at] == b'\\' {
                            at += 2;
                            continue;
                        }
                        if src[at] == b'"' {
                            break;
                        }
                        at += 1;
                    }
                    let end = at.min(src.len());
                    blank(&mut out, open, end);
                    i = (end + 1).min(src.len());
                }
                // A quote is a character literal only in the two shapes below; everything else is a
                // lifetime. Stepping over `'"'` whole stops it opening a string.
                b'\'' => {
                    if src.get(i + 1) == Some(&b'\\') {
                        i = src[i + 1..]
                            .iter()
                            .position(|byte| *byte == b'\'')
                            .map_or(src.len(), |at| i + at + 2);
                    } else if src.get(i + 2) == Some(&b'\'') {
                        i += 3;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        String::from_utf8(out).unwrap_or_else(|_| source.to_owned())
    }

    #[test]
    fn a_needle_in_a_comment_does_not_answer_for_the_code() {
        // A phrase that exists in this file only inside comments. If the stripper is working it is
        // gone from the code view and present in the raw one.
        const IN_A_COMMENT: &str = "the whole account";

        let code = code_above_the_tests();
        let raw = source_above_the_tests();
        assert!(
            raw.contains(IN_A_COMMENT),
            "the fixture phrase left this file; pick another comment-only phrase"
        );
        assert!(
            !code.contains(IN_A_COMMENT),
            "comments still answer for code, so every `contains` assertion below can be satisfied \
             by writing the needle in a comment"
        );
        // Offsets survive, which is what `literal_target_transitions` depends on.
        assert_eq!(code.len(), raw.len());
        assert_eq!(code.lines().count(), raw.lines().count());
        // And the real calls are still there, so the stripper has not eaten the thing it measures.
        assert!(code.contains("posts::claim_target_for_publish("));
    }

    #[test]
    fn the_publish_plan_reads_the_declarations_off_the_post_row() {
        // `PublishPlan.declarations` is what reaches the platform; no default may replace the
        // customer's own value.
        let source = code_above_the_tests();
        assert!(
            source.contains("declarations: stored.post.declarations,"),
            "the plan must carry the row's own declarations"
        );
        // Assembled from two pieces so this line does not contain the string it forbids.
        let invented = concat!("declarations: looptake_core::Declarations", "::default()");
        assert!(
            !source.contains(invented),
            "nothing here may substitute a default for a statement the customer made"
        );
    }

    #[test]
    fn a_scheduled_slot_takes_the_automations_declarations() {
        // These rows are written long after the automation was edited, so the automation row is
        // the only source.
        assert!(
            code_above_the_tests().contains("declarations: automation_row.declarations,"),
            "a slot must inherit the run's declarations rather than starting silent"
        );
    }

    #[test]
    fn only_the_vicevox_key_selects_accounts() {
        // Every account is a ViceVox account; a key written for a removed direct connection names
        // nothing this worker can publish to.
        let ids = [
            "00000000-0000-0000-0000-000000000401",
            "00000000-0000-0000-0000-000000000402",
        ];
        let selected = serde_json::json!({
            "vicevox": [ids[0], "not-an-id", ids[1]],
            "tiktok": ["00000000-0000-0000-0000-000000000403"],
        });
        let parsed: Vec<String> = selected_accounts(&selected)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(parsed, ids);
        assert!(selected_accounts(&serde_json::json!({ "vicevox": [] })).is_empty());
        assert!(selected_accounts(&serde_json::json!("nonsense")).is_empty());
    }

    #[test]
    fn copy_is_fitted_to_the_networks_it_knows() {
        // Reddit has no limits in `Platform`, so it tightens nothing; a repeated network counts once.
        assert_eq!(
            networks(["youtube", "reddit", "tiktok", "youtube"].into_iter()),
            vec![Platform::TikTok, Platform::YouTube]
        );
        // `vicevox` parses as a platform but is not a network.
        assert!(networks(["vicevox", "linkedin"].into_iter()).is_empty());
    }

    #[test]
    fn automation_settings_are_read_leniently() {
        // `settings` is free-form on the table so a new generator knob is a deploy rather than a
        // migration. A blank string is not a prompt, and a zero is not a post count.
        let settings = serde_json::json!({
            "prompt": "  launch week  ",
            "format": "listicle",
            "maxPosts": 0
        });
        assert_eq!(
            setting_str(&settings, "prompt").as_deref(),
            Some("launch week")
        );
        assert_eq!(setting_usize(&settings, "maxPosts"), None);
        assert_eq!(setting_str(&settings, "missing"), None);
        assert_eq!(
            setting_str(&settings, "format")
                .and_then(|value| value.parse::<looptake_core::Format>().ok()),
            Some(looptake_core::Format::Listicle)
        );
    }

    #[test]
    fn a_lease_never_reaches_the_queue_as_zero() {
        // `looptake_claim_job` raises on a lease of zero, and the raise costs a round trip to learn
        // something we already knew.
        assert_eq!(seconds(std::time::Duration::ZERO), 1);
        assert_eq!(seconds(std::time::Duration::from_millis(900)), 1);
        assert_eq!(seconds(std::time::Duration::from_mins(1)), 60);
    }

    /// Every `(from, to)` this file hands `set_target_status` as two literals, and whether
    /// `looptake_core` permits it.
    ///
    /// Empty now. A call site that passes two `PostStatus::` literals must be filed here; a row
    /// filed `false` is a defect. `publishing → publishing` must stay out of the state machine.
    const LITERAL_TARGET_TRANSITIONS: &[(PostStatus, PostStatus, bool)] = &[];

    /// The `(from, to)` pairs passed to `set_target_status` as two `PostStatus::` literals.
    ///
    /// Calls whose `from` is a variable — the compare-and-set in `claim_target`, the settle — carry
    /// one literal or none and are not decidable from the source, so they are not collected. The
    /// count of *call sites* is asserted separately, so a rename that makes this scan match nothing
    /// fails loudly instead of reporting a clean sweep.
    fn literal_target_transitions() -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        for chunk in code_above_the_tests()
            .split("posts::set_target_status(")
            .skip(1)
        {
            // The argument list. Eight lines is past the two statuses at every call site here and
            // short of anything that follows the call.
            let args = chunk.lines().take(8).collect::<Vec<_>>().join("\n");
            let literals: Vec<String> = args
                .match_indices("PostStatus::")
                .map(|(at, needle)| {
                    args[at + needle.len()..]
                        .chars()
                        .take_while(char::is_ascii_alphanumeric)
                        .collect()
                })
                .collect();
            if let [from, to, ..] = literals.as_slice() {
                pairs.push((from.clone(), to.clone()));
            }
        }
        pairs
    }

    #[test]
    fn every_stand_in_for_the_claim_reads_an_unreadable_workspace_as_archived() {
        // `CLAIM_TARGET` joins `workspaces` and requires `w.archived_at is null`, so an unreadable
        // workspace refuses the claim. Every stand-in must read it as archived: this classifier and
        // `tests/e2e/src/bridge.rs`. A double that answers differently from the SQL is a defect.
        // Comments are blanked on both sides so prose cannot answer for code.
        let here = code_above_the_tests();
        assert!(
            here.contains("map_or(true, |workspace| !workspace.is_active())"),
            "the publish classifier no longer reads an unreadable workspace as archived, so a \
             refusal `CLAIM_TARGET` makes for a missing workspace row is reported as something else"
        );
        let bridge = blank_comments_and_literals(include_str!("../../../tests/e2e/src/bridge.rs"));
        assert!(
            bridge.contains("map_or(true, |row| !row.is_active())"),
            "the e2e bridge reads an unreadable workspace as NOT archived and claims the target; \
             `CLAIM_TARGET`'s join refuses it"
        );
        assert!(
            !bridge.contains("is_ok_and(|row| !row.is_active())"),
            "the e2e bridge is back to the spelling that let a double say yes where the statement \
             says no"
        );
    }

    #[test]
    fn every_literal_target_transition_is_filed_with_the_answer_the_state_machine_gives() {
        let source = code_above_the_tests();
        // One call site remains (the settle), with a variable `from`. The claim uses
        // `posts::claim_target_for_publish` because it must also check the post. See
        // `looptake_db::posts::CLAIM_TARGET`.
        assert!(
            source.matches("posts::set_target_status(").count() >= 1,
            "the scan matched almost nothing, which means it is measuring its own spelling"
        );
        assert!(
            source.contains("posts::claim_target_for_publish("),
            "the claim went back through `set_target_status`, which cannot express it: that \
             statement asks nothing about the post, so a post cancelled or rescheduled after this \
             job read its plan would be claimed and published anyway. See \
             `looptake_db::posts::CLAIM_TARGET`"
        );
        assert!(
            source.contains("posts::record_target_handle("),
            "the handle write went back through `set_target_status`, which cannot express it: see \
             LITERAL_TARGET_TRANSITIONS"
        );
        // The loser's path has no test against SQL, so check that it asks the shared
        // `HoldReason::of` rather than a private copy.
        assert!(
            source.contains("HoldReason::of("),
            "the claim's loser-classifier re-derives which hold refused it instead of asking \
             `HoldReason::of`, which is the one function `jobs::publish`'s plan-level refusals and \
             both test doubles also ask. A second copy of that list is how a paused run's post came \
             to be reported as cancelled"
        );
        assert!(
            source.contains("TargetClaim::Held { reason }"),
            "a hold that refused the claim is being reported as one of the losses it is not"
        );

        let found = literal_target_transitions();
        let filed: Vec<(String, String)> = LITERAL_TARGET_TRANSITIONS
            .iter()
            .map(|(from, to, _)| (from.as_str().to_owned(), to.as_str().to_owned()))
            .collect();
        // Wire strings rather than enum names, so the comparison reads the same in the failure
        // message as it does in the ledger above.
        let found: Vec<(String, String)> = found
            .into_iter()
            .map(|(from, to)| (from.to_lowercase(), to.to_lowercase()))
            .collect();
        assert_eq!(
            found, filed,
            "the ledger and the source disagree; a pair added here must be filed, and a pair that \
             disappears must take its row with it"
        );

        for (from, to, permitted) in LITERAL_TARGET_TRANSITIONS {
            assert_eq!(
                from.can_transition_to(*to),
                *permitted,
                "`{}` → `{}` changed meaning: the ledger says {permitted}",
                from.as_str(),
                to.as_str()
            );
        }
    }
}
