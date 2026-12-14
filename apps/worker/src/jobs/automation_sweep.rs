//! Move a launched automation to `completed` once its last day is over.
//!
//! One recurring job per team: `automations` is under forced row-level security, so no unscoped
//! query can see every team's finished runs. Anchored on launch (see [`ensure_scheduled`]).
//! `scheduled_through` is a local date, so the sweep waits until that day is over everywhere
//! ([`completed_through`]). It cancels no posts and touches only `launched` rows.

use chrono::{NaiveDate, TimeDelta};
use looptake_core::{AutomationStatus, TeamId};
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{JobKind, payload, team};

/// How many of a team's finished automations one sweep completes.
///
/// A bound on one statement, not a throttle. The rest clear on the next sweep, oldest first.
const BATCH: i64 = 50;

/// How long after a local day ends that day is over in every inhabited UTC offset.
///
/// The westernmost civil offset is UTC−12, so local day `D` ends at `D + 1 day, 12:00` UTC.
const WESTERNMOST_OFFSET_HOURS: i64 = 12;

/// What a sweep job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepPayload {
    /// Whether to queue the next sweep. `false` for a one-off run triggered by hand.
    #[serde(default = "yes")]
    pub reschedule: bool,
    /// How many finished automations to complete, overriding [`BATCH`].
    #[serde(default)]
    pub limit: Option<i64>,
}

const fn yes() -> bool {
    true
}

/// The latest local date whose day has certainly ended, given the instant this sweep runs at.
///
/// `SELECT_FINISHED` is `scheduled_through < $1`, so returning `D` sweeps every automation whose
/// last day is `D - 1` or earlier, i.e. ended at least twelve hours ago in UTC.
#[must_use]
pub fn completed_through(now: chrono::DateTime<chrono::Utc>) -> NaiveDate {
    (now - TimeDelta::hours(WESTERNMOST_OFFSET_HOURS)).date_naive()
}

/// Complete every automation of one team whose cadence has run out.
///
/// # Errors
///
/// [`crate::error::WorkerError`]. A job with no team is a terminal payload error; a store failure
/// is whatever the port reported.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: SweepPayload = payload(job)?;

    // Before anything that can fail: this job is the only producer of this job, so a failure
    // above here would end this team's sweep permanently.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context, job, team).await?;
        queued_next = true;
    }

    let through = completed_through(context.now());
    let limit = input.limit.unwrap_or(BATCH);
    let finished = context.automations.finished(team, through, limit).await?;

    let mut completed = 0_usize;
    for row in &finished {
        // Compare-and-set on the row's own status (`where id = $1 and status = $2`), so a run
        // cancelled between the read and this write is skipped, not moved to `completed`.
        match context
            .automations
            .set_status(
                team,
                row.id,
                AutomationStatus::Launched,
                AutomationStatus::Completed,
            )
            .await
        {
            Ok(()) => {
                completed += 1;
                tracing::info!(
                    automation_id = %row.id,
                    workspace_id = %row.workspace_id,
                    scheduled_through = %row.scheduled_through,
                    "completed an automation whose last day has passed"
                );
            }
            Err(error) => {
                // One automation, not the sweep. The next run is already queued and the row is
                // still `launched`, so it is found again.
                tracing::warn!(
                    automation_id = %row.id,
                    %error,
                    "could not complete an automation whose last day has passed"
                );
            }
        }
    }

    Ok(serde_json::json!({
        // The date the predicate was evaluated against, not `now`.
        "through": through,
        "finished": finished.len(),
        // Can differ from `finished`: a run cancelled between the read and the write is not counted.
        "completed": completed,
        "queuedNext": queued_next,
    }))
}

/// What one team's sweep for one slot is queued under.
///
/// The slot must be in the key: the dedupe key is unique over pending and running jobs, so a
/// successor keyed on the team alone collides with the running job and is never inserted. The
/// prefix is this kind's wire name, so it cannot collide with another chain of the team.
fn dedupe_key(team: TeamId, slot: chrono::DateTime<chrono::Utc>) -> String {
    format!("automation.sweep:{team}:{}", slot.to_rfc3339())
}

/// Make sure this team has an automation sweep running, and never fail the caller for it.
///
/// Called from the launch consumer, the only route into `launched`, so a team that never launches
/// costs nothing and a lost chain comes back on the next launch. A queue error is logged and
/// swallowed: it must not fail the launch. The dedupe key makes a repeat call a no-op.
pub async fn ensure_scheduled(context: &WorkerContext, job: &Job, team: TeamId) {
    if let Err(error) = enqueue_next(context, job, team).await {
        tracing::warn!(%team, %error, "could not start this team's automation sweep");
    }
}

/// Queue this team's next sweep, for the slot its grid opens next.
async fn enqueue_next(context: &WorkerContext, job: &Job, team: TeamId) -> WorkerResult<()> {
    // One binding, used as both the run time and the dedupe key, so the key names the slot it runs at.
    let at = crate::jobs::next_slot(Some(team), TimeDelta::days(1), context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::AutomationSweep.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Behind everything a customer is waiting for.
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
    use crate::harness::{Harness, automation, automation_id, job, other_team, team};
    use crate::ports::AutomationStore as _;
    use looptake_core::AutomationId;

    fn sweep_job(payload: serde_json::Value) -> Job {
        job(JobKind::AutomationSweep, Some(team()), payload)
    }

    fn date(value: &str) -> NaiveDate {
        value
            .parse()
            .unwrap_or_else(|error| panic!("`{value}` is not a date: {error}"))
    }

    /// A launched automation whose cadence was expanded to `through`.
    fn launched(h: &Harness, owner: looptake_core::TeamId, id: AutomationId, through: &str) {
        let mut subject = automation(id, date("2026-02-01"));
        subject.status = AutomationStatus::Launched;
        subject.scheduled_through = Some(date(through));
        h.store.seed_automation(owner, subject);
    }

    #[tokio::test]
    async fn an_automation_whose_last_day_has_passed_is_completed() {
        // The harness epoch is 2026-03-01T09:00:00Z, so the sweep's own date is 2026-02-28 and a
        // run whose last day was 2026-02-20 is a week over.
        let h = Harness::new();
        launched(&h, team(), automation_id(1), "2026-02-20");

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["finished"], serde_json::json!(1));
        assert_eq!(result["completed"], serde_json::json!(1));

        let subject = h
            .store
            .load(team(), automation_id(1))
            .await
            .expect("the automation");
        assert_eq!(
            subject.status,
            AutomationStatus::Completed,
            "a run that ended a week ago still says it is running"
        );
    }

    #[tokio::test]
    async fn an_automation_still_inside_its_cadence_is_left_alone() {
        // Completing a run that is still posting would tell the customer their campaign is over.
        let h = Harness::new();
        launched(&h, team(), automation_id(1), "2026-03-20");

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["finished"], serde_json::json!(0));
        assert_eq!(result["completed"], serde_json::json!(0));
        assert_eq!(
            h.store
                .load(team(), automation_id(1))
                .await
                .expect("the automation")
                .status,
            AutomationStatus::Launched
        );
    }

    #[tokio::test]
    async fn the_day_named_by_the_horizon_is_not_swept_until_it_is_over_everywhere() {
        // At 09:00 UTC, an automation whose last day is 2026-02-28 still has posts to publish west
        // of UTC-9. `completed_through` answers 2026-02-28, the predicate is strict, and the row
        // is left.
        let h = Harness::new();
        launched(&h, team(), automation_id(1), "2026-02-28");

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(
            result["through"],
            serde_json::json!("2026-02-28"),
            "the sweep swept against a date it was not handed"
        );
        assert_eq!(
            result["finished"],
            serde_json::json!(0),
            "a run whose last day is still in progress in Honolulu was called finished"
        );
    }

    #[test]
    fn the_horizon_waits_out_the_westernmost_offset() {
        // A local day D is over everywhere at D+1 12:00 UTC; one second earlier it is not.
        let over = "2026-03-02T12:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .expect("an instant");
        assert_eq!(
            completed_through(over),
            date("2026-03-02"),
            "the sweep would leave a day that has ended everywhere"
        );
        assert_eq!(
            completed_through(over - TimeDelta::seconds(1)),
            date("2026-03-01"),
            "the sweep would take a day still running at UTC-12"
        );
        // With `scheduled_through < $1`, the boundary instant is the first at which a run ending
        // 2026-03-01 is swept.
        assert!(date("2026-03-01") < completed_through(over));
        assert!(date("2026-03-01") >= completed_through(over - TimeDelta::seconds(1)));
    }

    #[tokio::test]
    async fn an_automation_that_never_launched_is_not_completed() {
        // The predicate is `status = 'launched'`. A `review` run with an expired horizon never
        // launched, so it must not be marked complete.
        let h = Harness::new();
        let mut subject = automation(automation_id(1), date("2026-02-01"));
        subject.status = AutomationStatus::Review;
        subject.scheduled_through = Some(date("2026-02-20"));
        h.store.seed_automation(team(), subject);

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["finished"], serde_json::json!(0));
        assert_eq!(
            h.store
                .load(team(), automation_id(1))
                .await
                .expect("the automation")
                .status,
            AutomationStatus::Review
        );
    }

    #[tokio::test]
    async fn the_sweep_reads_only_the_team_it_was_queued_for() {
        // `automations` has forced row-level security; the double must filter by team too, since
        // this sweep writes.
        let h = Harness::new();
        launched(&h, other_team(), automation_id(2), "2026-02-20");

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["finished"], serde_json::json!(0));
        assert_eq!(
            h.store
                .load(other_team(), automation_id(2))
                .await
                .expect("the automation")
                .status,
            AutomationStatus::Launched
        );
    }

    #[tokio::test]
    async fn the_oldest_horizon_is_completed_first() {
        // `order by scheduled_through, id` spends a truncated batch on the runs that ended longest
        // ago. The double reproduces the order including the `id` tiebreak.
        let h = Harness::new();
        launched(&h, team(), automation_id(1), "2026-02-20");
        launched(&h, team(), automation_id(2), "2026-02-05");

        let result = run(&h.context, &sweep_job(serde_json::json!({ "limit": 1 })))
            .await
            .expect("the sweep runs");
        assert_eq!(
            result["finished"],
            serde_json::json!(1),
            "the limit was ignored"
        );
        assert_eq!(
            h.store
                .load(team(), automation_id(2))
                .await
                .expect("the automation")
                .status,
            AutomationStatus::Completed,
            "the sweep spent its one slot on the later of the two"
        );
        assert_eq!(
            h.store
                .load(team(), automation_id(1))
                .await
                .expect("the automation")
                .status,
            AutomationStatus::Launched
        );
    }

    #[tokio::test]
    async fn a_sweep_with_nothing_to_do_still_leaves_the_next_one_behind_it() {
        // The enqueue sits above every read, so an empty world still queues the successor.
        let h = Harness::new();

        let result = run(&h.context, &sweep_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["queuedNext"], serde_json::json!(true));

        let queued = h.store.enqueued_of(JobKind::AutomationSweep.as_str());
        assert_eq!(queued.len(), 1, "the chain ended on generation one");
        assert_eq!(queued[0].payload["reschedule"], serde_json::json!(true));
    }

    #[test]
    fn a_payload_reschedules_by_default() {
        // `#[serde(default)]` with no default function would deserialise `false` here.
        let parsed: SweepPayload =
            serde_json::from_value(serde_json::json!({})).expect("a minimal payload");
        assert!(parsed.reschedule);
        assert_eq!(parsed.limit, None);

        let hand_run: SweepPayload =
            serde_json::from_value(serde_json::json!({ "reschedule": false, "limit": 5 }))
                .expect("an operator's payload");
        assert!(!hand_run.reschedule);
        assert_eq!(hand_run.limit, Some(5));
    }
}
