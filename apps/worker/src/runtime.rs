//! The loop: claim, lease, dispatch, settle.
//!
//! A claim leases the job; a heartbeat extends it at a third of the interval. A heartbeat that
//! returns `false` stops the work at once: the lease is gone and continuing makes a second writer.
//! A terminal error buries the job now and queues a refund read off the payload. Known gap: a lease
//! buried by the SQL reclaim sweep gets no refund. [`Shutdown`] is checked only between claims.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use looptake_core::JobId;
use looptake_db::JobStatus;
use looptake_db::jobs::{Job, NewJob};
use tokio::sync::Notify;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, ReleaseHint, dispatch};

/// A cooperative stop signal shared by every task in the process.
///
/// An `AtomicBool` so the loop can poll between claims, and a [`Notify`] to wake an idle sleeper.
#[derive(Debug, Clone, Default)]
pub struct Shutdown {
    stopping: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl Shutdown {
    /// A signal that has not fired.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask every worker to stop claiming. Idempotent: a second `SIGTERM` changes nothing.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Whether the process is draining.
    #[must_use]
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Wait until [`Self::stop`] is called.
    pub async fn wait(&self) {
        if self.is_stopping() {
            return;
        }
        self.notify.notified().await;
    }
}

/// When the next reclaim sweep is due.
///
/// A wall-clock deadline, not a count of idle waits, so a worker under load still sweeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReclaimTimer {
    due_at: DateTime<Utc>,
    every: chrono::TimeDelta,
}

impl ReclaimTimer {
    /// A timer whose first sweep is `every` after `now`.
    ///
    /// Not due at once: the whole fleet starts together after a deploy.
    fn starting_at(now: DateTime<Utc>, every: Duration) -> Self {
        let every = chrono::TimeDelta::from_std(every).unwrap_or(chrono::TimeDelta::MAX);
        Self {
            due_at: deadline(now, every),
            every,
        }
    }

    /// Whether a sweep is due, re-arming when it is.
    ///
    /// Re-armed from `now`, so a worker blocked for an hour sweeps once, not once per interval.
    fn due(&mut self, now: DateTime<Utc>) -> bool {
        if now < self.due_at {
            return false;
        }
        self.due_at = deadline(now, self.every);
        true
    }
}

/// `now + every`, saturating rather than panicking.
///
/// A huge `LOOPTAKE_WORKER_RECLAIM_SECONDS` must degrade to "never sweeps", not crash the worker.
fn deadline(now: DateTime<Utc>, every: chrono::TimeDelta) -> DateTime<Utc> {
    now.checked_add_signed(every)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// How one job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// The consumer produced a result and the queue accepted it.
    Succeeded,
    /// There was nothing to do — the work was already done by somebody else.
    Skipped {
        /// Why.
        reason: String,
    },
    /// The job goes back on the queue after `retry_in`.
    Retried {
        /// How long the queue was told to wait.
        retry_in: Duration,
    },
    /// The job is in the dead-letter, with its error preserved on the row.
    Buried {
        /// Whether a [`crate::jobs::release`] job was queued: it gives back any usage and records the
        /// failure on the row the job was about.
        released: bool,
    },
    /// The lease was gone. Nothing was written and another worker owns the job.
    Abandoned,
}

/// What one turn of the loop did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobReport {
    /// Which job.
    pub id: JobId,
    /// Its kind, as stored.
    pub kind: String,
    /// Which attempt this was.
    pub attempts: i32,
    /// How it ended.
    pub outcome: JobOutcome,
    /// The consumer's own error, when there was one.
    pub error: Option<String>,
}

/// One worker: a claim loop over the shared context.
#[derive(Debug, Clone)]
pub struct Worker {
    context: WorkerContext,
    shutdown: Shutdown,
}

impl Worker {
    /// A worker over `context`, stopped by `shutdown`.
    #[must_use]
    pub const fn new(context: WorkerContext, shutdown: Shutdown) -> Self {
        Self { context, shutdown }
    }

    /// The context this worker runs against.
    #[must_use]
    pub const fn context(&self) -> &WorkerContext {
        &self.context
    }

    /// The stop signal.
    #[must_use]
    pub const fn shutdown(&self) -> &Shutdown {
        &self.shutdown
    }

    /// Claim and run jobs until [`Shutdown::stop`].
    ///
    /// Returns how many jobs ran. A failed claim is logged and retried after the idle interval,
    /// so a short database blip does not stop the worker.
    pub async fn run(&self) -> WorkerResult<u64> {
        let mut ran = 0_u64;
        let mut sweep =
            ReclaimTimer::starting_at(self.context.now(), self.context.config.reclaim_interval());

        tracing::info!(
            worker_id = self.context.worker_id(),
            lease_seconds = self.context.config.lease().as_secs(),
            kinds = ?self.context.config.kinds(),
            "worker started"
        );

        self.start_the_deployments_recurrences().await;

        while !self.shutdown.is_stopping() {
            self.reclaim_if_due(&mut sweep).await;

            match self.run_once().await {
                Ok(Some(report)) => {
                    ran += 1;
                    // Log the reason for every failure; a buried job is what an operator looks for,
                    // so it is not `info`.
                    if matches!(report.outcome, JobOutcome::Buried { .. }) {
                        tracing::error!(
                            job_id = %report.id,
                            kind = %report.kind,
                            attempts = report.attempts,
                            outcome = ?report.outcome,
                            error = report.error.as_deref().unwrap_or("none recorded"),
                            "job buried"
                        );
                    } else {
                        tracing::info!(
                            job_id = %report.id,
                            kind = %report.kind,
                            attempts = report.attempts,
                            outcome = ?report.outcome,
                            error = report.error.as_deref(),
                            "job settled"
                        );
                    }
                }
                Ok(None) => {
                    self.context
                        .sleeper
                        .sleep(self.context.config.idle_backoff())
                        .await;
                }
                Err(error) => {
                    // The queue is unreachable. Back off and continue rather than exit.
                    tracing::error!(%error, "could not claim a job");
                    self.context
                        .sleeper
                        .sleep(self.context.config.idle_backoff())
                        .await;
                }
            }
        }

        tracing::info!(worker_id = self.context.worker_id(), ran, "worker stopped");
        Ok(ran)
    }

    /// Queue generation one of every recurrence that belongs to the deployment, not to a tenant.
    ///
    /// Covers each kind whose `JobKind::needs_team` is false; never a walk over teams. Gated on the
    /// configured kinds so the log names the process that runs the work. Each call is idempotent
    /// (keyed on the slot) and swallows its own failure: this must never stop a worker starting.
    async fn start_the_deployments_recurrences(&self) {
        if self.claims(JobKind::Trends) {
            crate::jobs::trends::ensure_scheduled(&self.context).await;
        }
        if self.claims(JobKind::SessionSweep) {
            crate::jobs::session::ensure_scheduled(&self.context).await;
        }
    }

    /// Whether this worker's configured kinds include `kind`.
    fn claims(&self, kind: JobKind) -> bool {
        self.context
            .config
            .kinds()
            .is_none_or(|kinds| kinds.iter().any(|configured| configured == kind.as_str()))
    }

    /// Claim at most one job and run it to a settled state.
    ///
    /// `None` means the queue was empty. Public because tests drive it: one job, one outcome.
    pub async fn run_once(&self) -> WorkerResult<Option<JobReport>> {
        let Some(job) = self
            .context
            .queue
            .claim(
                self.context.worker_id(),
                self.context.config.lease(),
                self.context.config.kinds(),
            )
            .await?
        else {
            return Ok(None);
        };

        let result = self.execute(&job).await;
        Ok(Some(self.settle(&job, result).await?))
    }

    /// Run the consumer while keeping the lease alive.
    ///
    /// `biased` so the work is polled first; otherwise an instant test sleeper lets the heartbeat
    /// branch win and spin.
    async fn execute(&self, job: &Job) -> WorkerResult<serde_json::Value> {
        let lease = self.context.config.lease();
        let interval = self.context.config.heartbeat_interval();

        let work = dispatch(&self.context, job);
        tokio::pin!(work);

        loop {
            tokio::select! {
                biased;
                outcome = &mut work => return outcome,
                () = self.context.sleeper.sleep(interval) => {
                    let held = self
                        .context
                        .queue
                        .heartbeat(job.id, self.context.worker_id(), lease)
                        .await?;
                    if !held {
                        // Another worker owns this job now; continuing would make two writers.
                        tracing::warn!(
                            job_id = %job.id,
                            "the lease was lost mid-job; abandoning without writing a result"
                        );
                        return Err(WorkerError::LeaseLost);
                    }
                }
            }
        }
    }

    /// Tell the queue how the job ended.
    async fn settle(
        &self,
        job: &Job,
        result: WorkerResult<serde_json::Value>,
    ) -> WorkerResult<JobReport> {
        let report = |outcome, error| JobReport {
            id: job.id,
            kind: job.kind.clone(),
            attempts: job.attempts,
            outcome,
            error,
        };

        let error = match result {
            Ok(value) => {
                let held = self
                    .context
                    .queue
                    .complete(job.id, self.context.worker_id(), Some(&value))
                    .await?;
                return Ok(report(
                    if held {
                        JobOutcome::Succeeded
                    } else {
                        JobOutcome::Abandoned
                    },
                    None,
                ));
            }
            Err(error) => error,
        };

        if error.abandons_job() {
            // No queue write: this worker does not own the row and must not reset its backoff.
            return Ok(report(JobOutcome::Abandoned, Some(error.to_string())));
        }

        if let WorkerError::Skipped { reason } = &error {
            let held = self
                .context
                .queue
                .complete(
                    job.id,
                    self.context.worker_id(),
                    Some(&serde_json::json!({ "skipped": reason })),
                )
                .await?;
            return Ok(report(
                if held {
                    JobOutcome::Skipped {
                        reason: reason.clone(),
                    }
                } else {
                    JobOutcome::Abandoned
                },
                None,
            ));
        }

        let message = error.to_string();

        if error.is_retriable() {
            let retry_in = self.context.backoff.delay_with_hint(
                job.attempts,
                error.retry_after(),
                self.context.entropy.as_ref(),
            );
            let status = self
                .context
                .queue
                .fail(job.id, self.context.worker_id(), &message, Some(retry_in))
                .await?;

            return Ok(match status {
                // The attempts ran out and the queue buried it; the refund is ours to queue.
                Some(JobStatus::Dead) => {
                    let released = self.queue_release(job, &message).await;
                    report(JobOutcome::Buried { released }, Some(message))
                }
                Some(_) => report(JobOutcome::Retried { retry_in }, Some(message)),
                None => report(JobOutcome::Abandoned, Some(message)),
            });
        }

        // Terminal now, without spending the attempts it has left.
        let buried = self
            .context
            .queue
            .bury(job.id, self.context.worker_id(), &message)
            .await?;
        if !buried {
            return Ok(report(JobOutcome::Abandoned, Some(message)));
        }
        let released = self.queue_release(job, &message).await;
        Ok(report(JobOutcome::Buried { released }, Some(message)))
    }

    /// Return expired leases to the queue, if a sweep is due.
    ///
    /// Every worker sweeps, so there is no single point of failure. Never fatal.
    async fn reclaim_if_due(&self, sweep: &mut ReclaimTimer) {
        if !sweep.due(self.context.now()) {
            return;
        }
        match self
            .context
            .queue
            .reclaim_expired(self.context.config.reclaim_limit())
            .await
        {
            Ok(0) => {}
            Ok(moved) => tracing::warn!(moved, "returned expired leases to the queue"),
            Err(error) => tracing::error!(%error, "the reclaim sweep failed"),
        }
    }

    /// Queue the cleanup the dying job's payload asks for, if it asks for one.
    ///
    /// Best-effort and never fatal: the job is already buried with its error. A release that could
    /// not be queued is logged at `error` because it holds the team's usage.
    async fn queue_release(&self, job: &Job, reason: &str) -> bool {
        let Some(hint) = ReleaseHint::from_payload(&job.payload) else {
            return false;
        };
        let Some(team) = job.team_id else {
            tracing::error!(job_id = %job.id, "a release was asked for by a job with no team");
            return false;
        };
        if hint.subject().is_none() {
            tracing::error!(
                job_id = %job.id,
                kind = %hint.kind,
                "a release names a subject this worker does not know"
            );
            return false;
        }

        let new = NewJob {
            id: JobId::from_uuid(self.context.uuid()),
            workspace_id: job.workspace_id,
            kind: JobKind::Release.as_str().to_owned(),
            payload: serde_json::json!({
                "kind": hint.kind,
                "refId": hint.ref_id,
                "reason": reason,
            }),
            run_at: None,
            // First: until this runs, the team's meter holds usage it did not use.
            priority: Some(10),
            max_attempts: None,
            dedupe_key: Some(hint.dedupe_key()),
        };

        match self.context.queue.enqueue(Some(team), &new).await {
            Ok(_) => true,
            Err(error) => {
                tracing::error!(
                    job_id = %job.id,
                    ref_id = %hint.ref_id,
                    %error,
                    "could not queue a release for a buried job"
                );
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use looptake_core::{Format, RenderStatus};

    use super::*;
    use crate::backoff::Backoff;
    use crate::harness::{Harness, content_id, deck, team, workspace};
    use crate::memory::content_row;
    use crate::ports::JobQueue as _;

    /// A render job that will fail terminally: the row exists, holds usage, and has no deck.
    fn broken_render(h: &Harness, micros: i64) -> looptake_core::JobId {
        let id = content_id(1);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::TalkingHead, None, micros),
        );
        h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({
                "contentId": id,
                "release": { "kind": "content", "refId": id.as_uuid() }
            }),
        )
    }

    #[tokio::test]
    async fn a_finished_job_is_completed_with_its_result_on_the_row() {
        let h = Harness::new();
        let id = content_id(2);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({ "contentId": id }),
        );

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert_eq!(report.outcome, JobOutcome::Succeeded);

        let job = h.store.job(job_id).expect("the job");
        assert_eq!(job.status, JobStatus::Succeeded);
        assert!(
            job.result.is_some(),
            "a completed job records what it produced"
        );
        assert!(job.last_error.is_none());
    }

    #[tokio::test]
    async fn an_empty_queue_claims_nothing_and_reports_nothing() {
        let h = Harness::new();
        assert!(h.worker().run_once().await.expect("the loop ran").is_none());
    }

    #[tokio::test]
    async fn a_terminal_failure_is_buried_immediately_rather_than_retried_five_times() {
        // A row with no deck fails the same way on every attempt; backoff only keeps the customer
        // charged for longer.
        let h = Harness::new();
        let job_id = broken_render(&h, 10);

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert_eq!(report.outcome, JobOutcome::Buried { released: true });

        let job = h.store.job(job_id).expect("the job");
        assert_eq!(job.status, JobStatus::Dead, "buried on the first attempt");
        assert_eq!(job.attempts, 1);
        assert!(
            job.last_error.is_some(),
            "the dead-letter row exists to be read: the error must be preserved"
        );
    }

    #[tokio::test]
    async fn a_buried_job_queues_the_refund_its_payload_asked_for() {
        // Read off the payload, because a killed worker never runs consumer code.
        let h = Harness::new();
        broken_render(&h, 10);

        h.worker().run_once().await.expect("the loop ran");

        let refunds = h.store.enqueued_of(crate::jobs::JobKind::Release.as_str());
        assert_eq!(refunds.len(), 1);
        assert_eq!(refunds[0].payload["kind"], serde_json::json!("content"));
        assert!(
            refunds[0]
                .dedupe_key
                .as_deref()
                .is_some_and(|key| key.starts_with("release:content:")),
            "the dedupe key is what stops two refunds queueing for one failure"
        );
        assert!(
            refunds[0].priority < 100,
            "a customer whose generation failed is looking at a balance that is wrong until this runs"
        );
    }

    #[tokio::test]
    async fn a_job_with_nothing_to_refund_is_buried_without_queueing_one() {
        // Publishing uses nothing, so most buried jobs hold nothing.
        let h = Harness::new();
        h.store.seed_pending(
            Some(team()),
            "content.rendered",
            serde_json::json!({ "contentId": content_id(3) }),
        );

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert_eq!(report.outcome, JobOutcome::Buried { released: false });
        assert!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_refund_that_dies_does_not_queue_a_refund_of_itself() {
        // A refund payload must carry no `refund` block of its own; otherwise a refund that dies
        // would queue a refund of itself under the key it holds.
        let h = Harness::new();
        h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Release.as_str(),
            // The exact shape `queue_release` writes, plus a subject this build cannot parse so the
            // job is buried on its first attempt rather than succeeding.
            serde_json::json!({
                "kind": "hologram",
                "refId": content_id(4).as_uuid(),
                "reason": "the model declined to produce this content",
            }),
        );

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert_eq!(
            report.outcome,
            JobOutcome::Buried { released: false },
            "a buried refund must not queue a second refund"
        );
        assert!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .is_empty(),
            "the refund kind is not self-re-enqueueing, and nothing may make it so quietly"
        );
    }

    #[tokio::test]
    async fn an_unknown_job_kind_is_buried_loudly_rather_than_marked_done() {
        // An old build can receive a kind a new build introduced during a rolling deploy. It must
        // not mark the job succeeded, or the work never happens.
        let h = Harness::new();
        let job_id = h
            .store
            .seed_pending(Some(team()), "video.transcode", serde_json::json!({}));

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert!(matches!(report.outcome, JobOutcome::Buried { .. }));
        assert!(
            h.store
                .job(job_id)
                .and_then(|job| job.last_error)
                .is_some_and(|error| error.contains("video.transcode")),
            "the message has to name the kind or nobody can act on it"
        );
    }

    #[tokio::test]
    async fn a_retriable_failure_comes_back_with_an_exponential_jittered_delay() {
        // Only what the provider calls retriable. The delay is a range because the jitter is real.
        let h = Harness::new();
        let id = content_id(4);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );
        h.store.push_failure(WorkerError::Provider(
            looptake_providers::ProviderError::Timeout {
                provider: "postgres",
                timeout: std::time::Duration::from_secs(5),
            },
        ));
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({ "contentId": id }),
        );

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");

        let JobOutcome::Retried { retry_in } = report.outcome else {
            panic!("expected a retry, got {:?}", report.outcome);
        };
        assert!(
            retry_in >= Backoff::DEFAULT_BASE / 2 && retry_in <= Backoff::DEFAULT_BASE,
            "the first retry is one jittered base delay: {retry_in:?}"
        );

        let job = h.store.job(job_id).expect("the job");
        assert_eq!(job.status, JobStatus::Pending);
        assert_eq!(
            job.run_at,
            h.now() + chrono::TimeDelta::from_std(retry_in).unwrap_or_default()
        );
        assert!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_job_that_exhausts_its_retries_is_buried_and_refunded() {
        // The other path to the dead-letter: the retry budget ran out. The usage is still released.
        let h = Harness::new();
        let id = content_id(5);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 10),
        );
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({
                "contentId": id,
                "release": { "kind": "content", "refId": id.as_uuid() }
            }),
        );
        // On its last attempt already, which is what the fifth claim looks like.
        h.store.seed_job(looptake_db::jobs::Job {
            attempts: 4,
            max_attempts: 5,
            ..h.store.job(job_id).expect("the job")
        });
        h.store.push_failure(WorkerError::Provider(
            looptake_providers::ProviderError::Timeout {
                provider: "postgres",
                timeout: std::time::Duration::from_secs(5),
            },
        ));

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert_eq!(report.outcome, JobOutcome::Buried { released: true });
        assert_eq!(
            h.store.job(job_id).map(|job| job.status),
            Some(JobStatus::Dead)
        );
        assert_eq!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_job_whose_work_was_already_done_completes_rather_than_failing() {
        // A reclaimed job finding its work done is normal: neither fail nor refund it.
        let h = Harness::new();
        let id = content_id(6);
        let mut row = content_row(id, workspace(), Format::Slideshow, Some(deck()), 10);
        row.render_status = RenderStatus::Ready;
        h.store.seed_content(team(), row);
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({
                "contentId": id,
                "release": { "kind": "content", "refId": id.as_uuid() }
            }),
        );

        let report = h
            .worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("a job was claimed");
        assert!(matches!(report.outcome, JobOutcome::Skipped { .. }));
        assert_eq!(
            h.store.job(job_id).map(|job| job.status),
            Some(JobStatus::Succeeded)
        );
        assert!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .is_empty(),
            "the customer has the video; the usage bought something"
        );
    }

    #[tokio::test]
    async fn a_job_whose_lease_was_taken_is_abandoned_without_a_queue_write() {
        // Another worker owns the job now; writing a result would make two writers.
        let h = Harness::new();
        let id = content_id(7);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({ "contentId": id }),
        );

        let worker = h.worker();
        // Claim it, then hand it to somebody else exactly as a reclaim would.
        let claimed = h
            .store
            .claim("worker-under-test", std::time::Duration::from_mins(1), None)
            .await
            .expect("claim")
            .expect("a job");
        h.store.steal_lease(job_id, "another-worker");

        let report = worker
            .settle(&claimed, Ok(serde_json::json!({ "done": true })))
            .await
            .expect("settling a lost job does not fail");
        assert_eq!(report.outcome, JobOutcome::Abandoned);

        let job = h.store.job(job_id).expect("the job");
        assert_eq!(
            job.status,
            JobStatus::Running,
            "the row still belongs to the worker that took it"
        );
        assert_eq!(job.locked_by.as_deref(), Some("another-worker"));
    }

    #[tokio::test]
    async fn a_draining_worker_finishes_the_job_in_hand_and_claims_nothing_more() {
        // Dropping the in-flight job on SIGTERM would leave it leased for the rest of its lease.
        let h = Harness::new();
        for n in 10..13 {
            let id = content_id(n);
            h.store.seed_content(
                team(),
                content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
            );
            h.store.seed_pending(
                Some(team()),
                crate::jobs::JobKind::Render.as_str(),
                serde_json::json!({ "contentId": id }),
            );
        }

        let worker = h.worker();
        let shutdown = worker.shutdown().clone();
        // Stop before the loop starts: it must not claim anything at all.
        shutdown.stop();
        assert_eq!(worker.run().await.expect("the loop returns"), 0);
        assert_eq!(
            h.store.claim_count(),
            0,
            "a draining worker must not claim new work"
        );

        // And a worker that is not draining picks the same queue up.
        let ran = h.worker();
        assert!(ran.run_once().await.expect("the loop ran").is_some());
    }

    #[tokio::test]
    async fn a_worker_that_never_goes_idle_still_returns_expired_leases() {
        // A worker that always finds work must still sweep expired leases.
        let h = Harness::new();
        let worker = h.worker();

        // A job leased by a worker that died: running, and its lease is in the past.
        let stranded = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({ "contentId": content_id(20) }),
        );
        h.store.seed_job(looptake_db::jobs::Job {
            status: JobStatus::Running,
            locked_by: Some("a-worker-that-died".to_owned()),
            lease_expires_at: Some(h.now() - chrono::TimeDelta::seconds(1)),
            ..h.store.job(stranded).expect("the job")
        });

        let interval = h.context.config.reclaim_interval();
        let mut sweep = ReclaimTimer::starting_at(h.now(), interval);

        // Turn one, with work in hand and no wait at all. Nothing is due yet.
        worker.reclaim_if_due(&mut sweep).await;
        assert_eq!(
            h.store.job(stranded).map(|job| job.status),
            Some(JobStatus::Running),
            "a sweep on the first turn is the whole fleet asking at once"
        );

        // Time passes because the worker is working, not waiting.
        h.advance(
            chrono::TimeDelta::from_std(interval).unwrap_or_default() + TimeDelta::seconds(1),
        );
        worker.reclaim_if_due(&mut sweep).await;
        assert_eq!(
            h.store.job(stranded).map(|job| job.status),
            Some(JobStatus::Pending),
            "an expired lease must come back whether or not this worker is busy"
        );
        assert!(
            h.store
                .job(stranded)
                .and_then(|job| job.locked_by)
                .is_none(),
            "a reclaimed job belongs to nobody"
        );
    }

    #[tokio::test]
    async fn a_job_the_sweep_buries_is_a_refund_this_loop_cannot_queue() {
        // Known gap: `looptake_reclaim_expired_jobs` buries a lease with no attempts left in SQL,
        // and `settle` never runs for it, so no refund is queued. When `crates/db` can return the
        // buried rows, this test must change to demand a refund.
        let h = Harness::new();
        let worker = h.worker();
        let id = content_id(21);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::TalkingHead, None, 10),
        );
        let job_id = h.store.seed_pending(
            Some(team()),
            crate::jobs::JobKind::Render.as_str(),
            serde_json::json!({
                "contentId": id,
                "release": { "kind": "content", "refId": id.as_uuid() }
            }),
        );
        // Leased by a worker that died on its last attempt: the only shape the sweep buries.
        h.store.seed_job(looptake_db::jobs::Job {
            status: JobStatus::Running,
            attempts: 5,
            max_attempts: 5,
            locked_by: Some("a-worker-that-died".to_owned()),
            lease_expires_at: Some(h.now() - chrono::TimeDelta::seconds(1)),
            ..h.store.job(job_id).expect("the job")
        });

        let interval = h.context.config.reclaim_interval();
        let mut sweep = ReclaimTimer::starting_at(h.now(), interval);
        h.advance(
            chrono::TimeDelta::from_std(interval).unwrap_or_default() + TimeDelta::seconds(1),
        );
        worker.reclaim_if_due(&mut sweep).await;

        assert_eq!(
            h.store.job(job_id).map(|job| job.status),
            Some(JobStatus::Dead),
            "a lease with no attempts left is buried by the sweep, not re-queued"
        );
        assert!(
            h.store
                .enqueued_of(crate::jobs::JobKind::Release.as_str())
                .is_empty(),
            "if this is no longer empty the gap is closed and this test has to say so"
        );
    }

    #[test]
    fn the_sweep_is_due_once_an_interval_however_often_it_is_asked() {
        // Asked too early it must answer no; asked after a long stall, yes exactly once.
        let start = DateTime::parse_from_rfc3339(crate::harness::EPOCH)
            .map_or(DateTime::UNIX_EPOCH, |value| value.with_timezone(&Utc));
        let every = Duration::from_secs(30);
        let mut sweep = ReclaimTimer::starting_at(start, every);

        assert!(!sweep.due(start), "nothing has elapsed");
        assert!(!sweep.due(start + TimeDelta::seconds(29)));
        assert!(sweep.due(start + TimeDelta::seconds(30)));
        assert!(
            !sweep.due(start + TimeDelta::seconds(30)),
            "one sweep per interval, not one per ask"
        );
        assert!(sweep.due(start + TimeDelta::seconds(61)));

        // An hour lost to a stalled query is one sweep, not a hundred and twenty.
        let mut sweep = ReclaimTimer::starting_at(start, every);
        assert!(sweep.due(start + TimeDelta::hours(1)));
        assert!(!sweep.due(start + TimeDelta::hours(1)));
        assert!(sweep.due(start + TimeDelta::hours(1) + TimeDelta::seconds(30)));
    }

    #[test]
    fn an_absurd_reclaim_interval_never_sweeps_rather_than_panicking() {
        // `chrono`'s `Add` panics on overflow; a config typo must not stop the worker starting.
        let start = DateTime::UNIX_EPOCH;
        let mut sweep = ReclaimTimer::starting_at(start, Duration::from_secs(u64::MAX));
        assert!(!sweep.due(DateTime::<Utc>::MAX_UTC - TimeDelta::seconds(1)));
    }

    #[tokio::test]
    async fn a_shutdown_signal_is_idempotent_and_wakes_a_waiter() {
        // A second SIGTERM while draining must not do anything different.
        let shutdown = Shutdown::new();
        assert!(!shutdown.is_stopping());

        let waiter = shutdown.clone();
        let handle = tokio::spawn(async move { waiter.wait().await });

        shutdown.stop();
        shutdown.stop();
        assert!(shutdown.is_stopping());
        handle.await.expect("the waiter woke");

        // Waiting after the fact returns immediately rather than blocking forever on a signal that
        // has already been sent.
        shutdown.wait().await;
    }

    // ── generation one of the deployment's own recurrence ────────────────────
    //
    // These tests drive `Worker::run`, to prove the bootstrap is on the path that runs. Shutdown is
    // set first, so the claim loop never turns.

    /// A worker over `h` that stops before claiming anything, and what it queued of `kind`.
    async fn start_and_stop_for(h: &Harness, kind: JobKind) -> Vec<looptake_db::jobs::Job> {
        let worker = h.worker();
        worker.shutdown().stop();
        worker.run().await.expect("the loop ran");
        h.store.enqueued_of(kind.as_str())
    }

    /// The trend half of [`start_and_stop_for`], which most of these tests want.
    async fn start_and_stop(h: &Harness) -> Vec<looptake_db::jobs::Job> {
        start_and_stop_for(h, JobKind::Trends).await
    }

    #[tokio::test]
    async fn starting_a_worker_starts_the_trend_refresh() {
        // The trend refresh has no tenant to hang a bootstrap on; nothing else queues the first.
        let h = Harness::new();
        assert!(
            h.store.enqueued_of(JobKind::Trends.as_str()).is_empty(),
            "nothing should have queued a refresh before a worker started"
        );

        let queued = start_and_stop(&h).await;

        assert_eq!(queued.len(), 1, "{queued:?}");
        // The successor's own slot: every producer computes the same key, so restarts keep one row.
        let interval = chrono::TimeDelta::from_std(h.context.config.trend_interval())
            .unwrap_or_else(|_| chrono::TimeDelta::days(1));
        let slot = crate::jobs::next_slot(None, interval, h.now());
        assert_eq!(queued[0].run_at, slot);
        assert!(
            queued[0].run_at > h.now(),
            "a slot at or before now is one a running job could hold"
        );
        assert_eq!(queued[0].team_id, None, "this job belongs to no tenant");
        assert_eq!(
            queued[0].payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
    }

    #[tokio::test]
    async fn a_second_worker_starting_does_not_start_a_second_chain() {
        // Every worker runs this after a deploy, and a crash loop every few seconds. The key
        // is the grid slot, not `now`, so the queue holds one trend fetch.
        let h = Harness::new();
        start_and_stop(&h).await;
        h.advance(TimeDelta::seconds(5));
        let queued = start_and_stop(&h).await;

        assert_eq!(
            queued.len(),
            1,
            "a restart queued a second deployment-wide refresh: {queued:?}"
        );
    }

    #[tokio::test]
    async fn a_worker_that_does_not_claim_trend_refreshes_does_not_start_one() {
        // A process that never claims this kind should not schedule it.
        let h = Harness::new();
        let narrowed = WorkerContext {
            config: h
                .context
                .config
                .clone()
                .with_kinds(vec![JobKind::Publish.as_str().to_owned()]),
            ..h.context.clone()
        };
        let worker = Worker::new(narrowed, Shutdown::new());
        worker.shutdown().stop();
        worker.run().await.expect("the loop ran");

        assert!(
            h.store.enqueued_of(JobKind::Trends.as_str()).is_empty(),
            "a publish-only worker scheduled the deployment's trend refresh"
        );
    }

    #[tokio::test]
    async fn starting_a_worker_starts_the_session_sweep() {
        // Without this bootstrap, expired sessions are never deleted.
        let h = Harness::new();
        assert!(
            h.store
                .enqueued_of(JobKind::SessionSweep.as_str())
                .is_empty(),
            "nothing should have queued a sweep before a worker started"
        );

        let queued = start_and_stop_for(&h, JobKind::SessionSweep).await;

        assert_eq!(queued.len(), 1, "{queued:?}");
        let interval = chrono::TimeDelta::from_std(h.context.config.session_sweep_interval())
            .unwrap_or_else(|_| chrono::TimeDelta::days(1));
        assert_eq!(
            queued[0].run_at,
            crate::jobs::next_slot(None, interval, h.now())
        );
        assert!(
            queued[0].run_at > h.now(),
            "a slot at or before now is one a running job could hold"
        );
        assert_eq!(queued[0].team_id, None, "this job belongs to no tenant");
        assert_eq!(
            queued[0].payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
    }

    #[tokio::test]
    async fn a_restart_does_not_start_a_second_session_sweep_chain() {
        // Asserted separately: the two jobs compute slots from different intervals.
        let h = Harness::new();
        start_and_stop_for(&h, JobKind::SessionSweep).await;
        h.advance(TimeDelta::seconds(5));
        let queued = start_and_stop_for(&h, JobKind::SessionSweep).await;

        assert_eq!(
            queued.len(),
            1,
            "a restart queued a second deployment-wide sweep: {queued:?}"
        );
    }

    #[tokio::test]
    async fn each_tenantless_recurrence_is_gated_on_its_own_kind() {
        // Each narrowed worker must start its own kind and not the other, in both directions; a
        // single shared gate would pass either half alone.
        for (claimed, other) in [
            (JobKind::Trends, JobKind::SessionSweep),
            (JobKind::SessionSweep, JobKind::Trends),
        ] {
            let h = Harness::new();
            let narrowed = WorkerContext {
                config: h
                    .context
                    .config
                    .clone()
                    .with_kinds(vec![claimed.as_str().to_owned()]),
                ..h.context.clone()
            };
            let worker = Worker::new(narrowed, Shutdown::new());
            worker.shutdown().stop();
            worker.run().await.expect("the loop ran");

            assert_eq!(
                h.store.enqueued_of(claimed.as_str()).len(),
                1,
                "a worker narrowed to `{claimed}` did not start it"
            );
            assert!(
                h.store.enqueued_of(other.as_str()).is_empty(),
                "a worker narrowed to `{claimed}` started `{other}` as well"
            );
        }
    }
}
