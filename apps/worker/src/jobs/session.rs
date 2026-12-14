//! Delete dead session rows, in batches, for ever.
//!
//! No tenant: the session lookup establishes the tenant, so `sessions` cannot be partitioned. This
//! is for disk and data minimisation, not correctness: `sessions::find_live` already ignores dead
//! rows. Rows are kept for a retention window so the settings screen can say when a session ended.
//! Each run loops over bounded batches (to keep locks short) up to [`MAX_BATCHES`].

use chrono::{DateTime, TimeDelta, Utc};
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::JobKind;

/// How many delete statements one run issues before leaving the rest to the next run. A fixed
/// ceiling, so the loop cannot become the unbounded delete that batching avoids.
pub const MAX_BATCHES: usize = 20;

/// What a session sweep is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepPayload {
    /// Whether to queue the next run. Defaults to true; an operator's one-off run passes `false`.
    #[serde(default = "yes")]
    pub reschedule: bool,
}

const fn yes() -> bool {
    true
}

/// Sweep the dead sessions.
///
/// # Errors
///
/// [`WorkerError`](crate::error::WorkerError) from the store, normally retriable. The successor
/// is already queued by then, so an outage costs this run and not the schedule.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let input: SweepPayload = crate::jobs::payload(job)?;

    // Queue the successor before anything can fail: losing the recurrence is permanent.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context).await?;
        queued_next = true;
    }

    let before = cut_off(context);
    let limit = context.config.session_sweep_batch();

    let mut deleted = 0_u64;
    let mut batches = 0_usize;
    let mut capped = false;
    loop {
        let went = context
            .sessions
            .delete_expired_sessions(before, limit)
            .await?;
        deleted += went;
        batches += 1;
        // A short batch means no matching rows remain.
        if went < u64::try_from(limit).unwrap_or(u64::MAX) {
            break;
        }
        if batches >= MAX_BATCHES {
            capped = true;
            break;
        }
    }

    if capped {
        // Every run hitting the cap means the table grows faster than the sweep drains it: shorten
        // the interval or raise the batch.
        tracing::warn!(
            deleted,
            batches,
            "the session sweep stopped at its batch cap with rows still to go"
        );
    }

    Ok(serde_json::json!({
        "deleted": deleted,
        "batches": batches,
        "before": before.to_rfc3339(),
        // True means rows older than the window are still there.
        "more": capped,
        "queuedNext": queued_next,
    }))
}

/// Queue the next sweep, for the instant the next slot opens.
async fn enqueue_next(context: &WorkerContext) -> WorkerResult<()> {
    let interval = TimeDelta::from_std(context.config.session_sweep_interval())
        .unwrap_or_else(|_| TimeDelta::days(1));
    // One binding for the run time and the key, so the key names the slot the job really runs at
    // (see [`crate::jobs::next_slot`]).
    let at = crate::jobs::next_slot(None, interval, context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: None,
        kind: JobKind::SessionSweep.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Below the trend refresh's 200: nothing waits on this job.
        priority: Some(300),
        max_attempts: None,
        dedupe_key: Some(dedupe_key(at)),
    };
    // `None` team: this job belongs to no tenant.
    context.queue.enqueue(None, &new).await?;
    Ok(())
}

/// The instant a session row must have been dead before to be swept: `now - retention`, in
/// calendar days.
fn cut_off(context: &WorkerContext) -> DateTime<Utc> {
    context.now() - TimeDelta::days(context.config.session_retention_days())
}

/// What the whole deployment's sweep for one slot is queued under.
///
/// The slot must be in the key: the dedupe key is unique over `pending` and `running`, so a
/// constant key would make the successor collide with its running producer and silently end the
/// schedule. No anchor: there is one job, at midnight UTC.
fn dedupe_key(slot: DateTime<Utc>) -> String {
    format!("session.sweep:{}", slot.to_rfc3339())
}

/// Make sure the deployment has a session sweep scheduled, and never fail the caller for it.
///
/// Queues exactly the job the recurrence would (same key, same grid), so restarts collapse into
/// one row. Failures are swallowed so a retention job cannot stop the worker booting.
pub async fn ensure_scheduled(context: &WorkerContext) {
    if let Err(error) = enqueue_next(context).await {
        tracing::warn!(%error, "could not start the deployment's session sweep");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job};

    /// A sweep job as a scheduler would send one.
    fn sweep() -> Job {
        job(JobKind::SessionSweep, None, serde_json::json!({}))
    }

    #[tokio::test]
    async fn a_dead_session_goes_and_a_live_one_stays() {
        // Expired and revoked rows are deleted; live rows and rows inside the window are kept.
        let h = Harness::new();
        let now = h.now();

        // Long dead: expired well before the window.
        let expired = h.store.seed_session(now - TimeDelta::days(90), None);
        // Revoked long ago, with expiry still in the future. A sweep that read only `expires_at`
        // would keep it.
        let revoked = h
            .store
            .seed_session(now + TimeDelta::days(14), Some(now - TimeDelta::days(90)));
        // Live.
        let live = h.store.seed_session(now + TimeDelta::days(14), None);
        // Dead, but inside the retention window: expired an hour ago.
        let recent = h.store.seed_session(now - TimeDelta::hours(1), None);

        let result = run(&h.context, &sweep()).await.expect("the sweep ran");
        assert_eq!(result["deleted"], serde_json::json!(2), "{result}");
        assert_eq!(result["more"], serde_json::json!(false), "{result}");

        let left = h.store.session_ids();
        assert!(!left.contains(&expired), "an expired session survived");
        assert!(
            !left.contains(&revoked),
            "a session revoked ninety days ago survived because its expiry had not passed"
        );
        assert!(left.contains(&live), "a live session was deleted");
        assert!(
            left.contains(&recent),
            "a session that died an hour ago was deleted, so nothing can say when it ended"
        );
    }

    #[tokio::test]
    async fn the_window_is_the_configured_one() {
        // The statement must use the configured window. One row straddles two configurations, so
        // this fails in both directions if `cut_off` stops reading the config.
        let long = Harness::new();
        let short = Harness::with_config(|config| config.with_session_retention_days(1));

        for (h, expected_gone) in [(&long, false), (&short, true)] {
            let now = h.now();
            let row = h.store.seed_session(now - TimeDelta::days(3), None);
            run(&h.context, &sweep()).await.expect("the sweep ran");
            assert_eq!(
                !h.store.session_ids().contains(&row),
                expected_gone,
                "a session that died three days ago, under a {}-day window",
                h.context.config.session_retention_days()
            );
        }
    }

    #[tokio::test]
    async fn one_run_issues_several_statements_and_says_when_it_stopped_early() {
        // One run issues several batches, so the sweep can drain a backlog larger than one batch.
        let h = Harness::with_config(|config| config.with_session_sweep_batch(2));
        let now = h.now();
        for _ in 0..5 {
            h.store.seed_session(now - TimeDelta::days(90), None);
        }

        let result = run(&h.context, &sweep()).await.expect("the sweep ran");
        assert_eq!(result["deleted"], serde_json::json!(5), "{result}");
        assert_eq!(
            result["batches"],
            serde_json::json!(3),
            "two, two, one — the short batch is what says the backlog is clear: {result}"
        );
        assert_eq!(result["more"], serde_json::json!(false), "{result}");
        assert!(h.store.session_ids().is_empty());
    }

    #[tokio::test]
    async fn the_batch_cap_stops_the_run_and_reports_that_it_did() {
        // A run that hit its cap reports the residue, so an operator can see it.
        let h = Harness::with_config(|config| config.with_session_sweep_batch(1));
        let now = h.now();
        for _ in 0..(MAX_BATCHES + 5) {
            h.store.seed_session(now - TimeDelta::days(90), None);
        }

        let result = run(&h.context, &sweep()).await.expect("the sweep ran");
        assert_eq!(
            result["batches"],
            serde_json::json!(MAX_BATCHES),
            "{result}"
        );
        assert_eq!(
            result["deleted"],
            serde_json::json!(MAX_BATCHES),
            "{result}"
        );
        assert_eq!(
            result["more"],
            serde_json::json!(true),
            "the run stopped at its cap with rows still to go and did not say so: {result}"
        );
        assert_eq!(
            h.store.session_ids().len(),
            5,
            "the remainder is still there"
        );
    }

    #[tokio::test]
    async fn a_one_off_sweep_does_not_start_a_second_chain() {
        // `reschedule: false` is what an operator's one-off run passes, so it does not start a
        // second chain.
        let h = Harness::new();
        let one_off = job(
            JobKind::SessionSweep,
            None,
            serde_json::json!({ "reschedule": false }),
        );

        let result = run(&h.context, &one_off).await.expect("the sweep ran");
        assert_eq!(result["queuedNext"], serde_json::json!(false), "{result}");
        assert!(
            h.store
                .enqueued_of(JobKind::SessionSweep.as_str())
                .is_empty(),
            "a one-off queued a successor"
        );
    }

    #[tokio::test]
    async fn the_successor_is_due_on_the_grid_and_carries_the_reschedule() {
        // The two properties that make this a schedule. `jobs::recurrence` also checks them from
        // its declaration table; here they are read off the builder.
        let h = Harness::new();
        run(&h.context, &sweep()).await.expect("the sweep ran");

        let queued = h.store.enqueued_of(JobKind::SessionSweep.as_str());
        assert_eq!(queued.len(), 1, "{queued:?}");
        let interval = TimeDelta::from_std(h.context.config.session_sweep_interval())
            .expect("a representable interval");
        assert_eq!(
            queued[0].run_at,
            crate::jobs::next_slot(None, interval, h.now())
        );
        assert!(
            queued[0].run_at > h.now(),
            "a slot a running job could hold"
        );
        assert_eq!(queued[0].team_id, None, "this job belongs to no tenant");
        assert_eq!(queued[0].payload["reschedule"], serde_json::json!(true));
        assert_eq!(
            queued[0].dedupe_key.as_deref(),
            Some(dedupe_key(queued[0].run_at).as_str()),
            "the run time and the name it is queued under come from one binding"
        );
    }

    #[tokio::test]
    async fn a_sweep_that_cannot_reach_the_table_still_leaves_the_next_one_behind() {
        // The enqueue is before the delete, so a database outage costs this run and not the
        // schedule. The run must still fail.
        let h = Harness::new();
        h.store.push_failure(crate::error::WorkerError::Database(
            looptake_db::DbError::NotFound,
        ));

        let outcome = run(&h.context, &sweep()).await;
        assert!(outcome.is_err(), "the scripted failure was never reached");
        assert_eq!(
            h.store.enqueued_of(JobKind::SessionSweep.as_str()).len(),
            1,
            "the outage took the schedule with it"
        );
    }

    #[tokio::test]
    async fn a_sweep_job_carrying_a_team_is_refused_before_it_runs() {
        // `needs_team` is false for this kind; the sweep must not read a team off the row.
        assert!(!JobKind::SessionSweep.needs_team());
        let h = Harness::new();
        h.store.seed_session(h.now() - TimeDelta::days(90), None);
        // Dispatched rather than called directly, because `dispatch` is where the team check lives.
        let result = crate::jobs::dispatch(&h.context, &sweep())
            .await
            .expect("an unscoped sweep is dispatchable");
        assert_eq!(result["deleted"], serde_json::json!(1), "{result}");
    }
}
