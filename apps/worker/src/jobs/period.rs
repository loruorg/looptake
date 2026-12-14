//! One team's period housekeeping: re-derive the usage meter from the ledger and prune old quota
//! counters, then queue the next run for the next period boundary.
//!
//! The meter itself resets on the first write of a new period (`looptake_db::usage`), so this job
//! moves no usage. One recurring job per team (forced RLS stops enumeration) re-enqueues itself.
//! Delivery is at-least-once; both steps are idempotent, and the successor's dedupe key carries the
//! boundary.

use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{JobKind, payload, team};

/// What a period job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodPayload {
    /// Whether to queue the next period's run. `false` for a one-off sweep triggered by hand.
    #[serde(default = "yes")]
    pub reschedule: bool,
}

const fn yes() -> bool {
    true
}

/// Reconcile one team's meter and queue its next run.
///
/// # Errors
///
/// [`WorkerError`](crate::error::WorkerError). A store that will not answer is retriable; a job
/// with no team is a terminal payload error, because the scope cannot be opened without one.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: PeriodPayload = payload(job)?;
    let now = context.now();
    let done = context
        .usage
        .housekeep(team, keep_quotas_from(now), now)
        .await?;

    let mut queued_next = false;
    if input.reschedule {
        // The boundary the store derived from the team's allowance, not one this file guessed.
        enqueue_next(context, job, team, done.period.end).await?;
        queued_next = true;
    }

    Ok(serde_json::json!({
        "periodStart": done.period.start,
        "nextPeriodStart": done.period.end,
        "used": done.used,
        "queuedNext": queued_next,
        // Old months' counters removed. Usually zero.
        "quotasPruned": done.quota_rows_pruned,
    }))
}

/// How long a month's quota counters are kept: 400 days, so twelve whole months always survive.
const QUOTA_RETENTION_DAYS: i64 = 400;

/// The oldest month whose counters are still kept at `now`.
fn keep_quotas_from(now: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    now.date_naive() - chrono::TimeDelta::days(QUOTA_RETENTION_DAYS)
}

/// What one team's run for one period is queued under.
///
/// The period is in the key: the dedupe key is unique over pending and running jobs, so a
/// team-only key would collide with the running job and drop its successor.
fn dedupe_key(team: looptake_core::TeamId, period_start: chrono::DateTime<chrono::Utc>) -> String {
    format!("usage.period:{team}:{}", period_start.to_rfc3339())
}

/// Queue this team's next run, for the instant its next period opens.
async fn enqueue_next(
    context: &WorkerContext,
    job: &Job,
    team: looptake_core::TeamId,
    at: chrono::DateTime<chrono::Utc>,
) -> WorkerResult<()> {
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::Period.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Behind customer-facing work; housekeeping is not urgent.
        priority: Some(200),
        max_attempts: None,
        dedupe_key: Some(dedupe_key(team, at)),
    };
    context.queue.enqueue(Some(team), &new).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team};

    #[tokio::test]
    async fn a_run_reconciles_and_queues_the_next_one_at_the_boundary() {
        let harness = Harness::new();
        harness
            .store
            .seed_team(team(), harness.now() - chrono::TimeDelta::days(40));
        let output = run(
            &harness.context,
            &job(JobKind::Period, Some(team()), serde_json::json!({})),
        )
        .await
        .expect("runs");
        assert_eq!(output["queuedNext"], true);
        let next = harness.store.enqueued_of(JobKind::Period.as_str());
        assert_eq!(next.len(), 1);
        assert_eq!(
            serde_json::json!(next[0].run_at),
            output["nextPeriodStart"],
            "queued for the boundary"
        );
        assert!(next[0].run_at > harness.now());
    }

    #[tokio::test]
    async fn a_one_off_sweep_leaves_no_successor() {
        let harness = Harness::new();
        harness
            .store
            .seed_team(team(), harness.now() - chrono::TimeDelta::days(40));
        run(
            &harness.context,
            &job(
                JobKind::Period,
                Some(team()),
                serde_json::json!({ "reschedule": false }),
            ),
        )
        .await
        .expect("runs");
        assert!(
            harness
                .store
                .enqueued_of(JobKind::Period.as_str())
                .is_empty()
        );
    }

    #[test]
    fn twelve_whole_months_of_counters_survive() {
        let now = chrono::DateTime::parse_from_rfc3339("2027-03-31T12:00:00Z")
            .expect("an instant")
            .to_utc();
        assert!(
            keep_quotas_from(now) <= chrono::NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date")
        );
    }
}
