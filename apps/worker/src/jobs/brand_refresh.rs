//! Re-read one team's brand contexts once they have gone stale.
//!
//! One recurring job per team: `brand_contexts` has forced row-level security, so no unscoped query
//! sees every team's stale rows. The sweep queues ordinary `brand.analyze` jobs under the API's
//! dedupe key instead of crawling itself. [`BATCH`] stays above any team's workspace count so a
//! broken site cannot starve the rest; the horizon is `BRAND_CONTEXT_MAX_AGE_DAYS`.

use chrono::TimeDelta;
use looptake_core::TeamId;
use looptake_core::brand::BRAND_CONTEXT_MAX_AGE_DAYS;
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{JobKind, payload, team};

/// How many of a team's stale contexts one sweep queues.
///
/// Above the workspace cap, so oldest-first ordering never leaves a workspace unseen.
/// [`the_batch_cannot_be_smaller_than_a_team`] keeps that true.
const BATCH: i64 = 200;

/// What a brand refresh job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshPayload {
    /// Whether to queue the next sweep. `false` for a one-off run triggered by hand.
    #[serde(default = "yes")]
    pub reschedule: bool,
    /// How many stale contexts to queue crawls for, overriding [`BATCH`].
    #[serde(default)]
    pub limit: Option<i64>,
}

const fn yes() -> bool {
    true
}

/// Queue a re-crawl for every brand context of one team that has gone stale.
///
/// # Errors
///
/// [`crate::error::WorkerError`]. A job with no team is a terminal payload error; a store or queue
/// failure is whatever the port reported.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: RefreshPayload = payload(job)?;

    // Before anything that can fail: this job is the only producer of this job, so a failure
    // above here would end this team's refresh permanently.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context, job, team).await?;
        queued_next = true;
    }

    let horizon = context.now() - TimeDelta::days(BRAND_CONTEXT_MAX_AGE_DAYS);
    let limit = input.limit.unwrap_or(BATCH);
    let due = context.brand.stale(team, horizon, limit).await?;

    let mut queued = 0_usize;
    for row in &due {
        let new = NewJob {
            id: looptake_core::JobId::from_uuid(context.uuid()),
            workspace_id: Some(row.workspace_id),
            kind: JobKind::Brand.as_str().to_owned(),
            // Same shape as the API's `brand_analyze`. The URL is the one the last crawl read, not
            // `workspaces.website_url`: a re-analysis may have pointed at a new address.
            payload: serde_json::json!({ "workspaceId": row.workspace_id, "url": row.source_url }),
            run_at: None,
            // Behind everything a customer is waiting for.
            priority: Some(200),
            max_attempts: None,
            // The API's key, exactly: a crawl the customer just asked for and one this sweep wants
            // are the same work, so only one may run.
            dedupe_key: Some(format!("brand.analyze:{}", row.workspace_id)),
        };
        // One workspace, not the sweep. The next run is already queued and the context is still
        // stale, so it will be found again.
        match context.queue.enqueue(Some(team), &new).await {
            Ok(_) => {
                queued += 1;
                tracing::info!(
                    workspace_id = %row.workspace_id,
                    refreshed_at = %row.refreshed_at,
                    "queued a re-crawl for a brand context that has gone stale"
                );
            }
            Err(error) => {
                tracing::warn!(
                    workspace_id = %row.workspace_id,
                    %error,
                    "could not queue a re-crawl for a stale brand context"
                );
            }
        }
    }

    Ok(serde_json::json!({
        "stale": due.len(),
        // Not the same as `stale`: a deduped enqueue still counts. This is "workspaces sent to the
        // queue", not "workspaces re-read".
        "queued": queued,
        "queuedNext": queued_next,
    }))
}

/// What one team's sweep for one slot is queued under.
///
/// The slot must be in the key: the dedupe key is unique over pending and running jobs, so a
/// successor keyed on the team alone collides with the running job and is never inserted. The
/// prefix keeps it apart from the `brand.analyze:<workspace>` keys the sweep queues.
fn dedupe_key(team: TeamId, slot: chrono::DateTime<chrono::Utc>) -> String {
    format!("brand.refresh:{team}:{}", slot.to_rfc3339())
}

/// Make sure this team has a brand refresh running, and never fail the caller for it.
///
/// Called after the first successful crawl, where every brand context is created, so a team with
/// no context costs nothing and a lost chain comes back on the next crawl. A queue error is logged
/// and swallowed: it must not fail the analysis. The dedupe key makes a repeat call a no-op.
pub async fn ensure_scheduled(context: &WorkerContext, job: &Job, team: TeamId) {
    if let Err(error) = enqueue_next(context, job, team).await {
        tracing::warn!(%team, %error, "could not start this team's brand refresh");
    }
}

/// Queue this team's next sweep, for the slot its grid opens next.
async fn enqueue_next(context: &WorkerContext, job: &Job, team: TeamId) -> WorkerResult<()> {
    // One binding, used as both the run time and the dedupe key, so the key names the slot it runs at.
    let at = crate::jobs::next_slot(Some(team), TimeDelta::days(1), context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::BrandRefresh.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Behind everything a customer is waiting for, like the crawls it queues.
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
    use crate::harness::{Harness, job, other_team, team, workspace};
    use looptake_core::{BrandContext, ContentAngle, Palette, WorkspaceId};

    fn refresh_job(payload: serde_json::Value) -> Job {
        job(JobKind::BrandRefresh, Some(team()), payload)
    }

    /// A usable context for `workspace`, last crawled at `refreshed_at`.
    fn context_for(workspace: WorkspaceId, refreshed_at: &str) -> BrandContext {
        BrandContext {
            workspace_id: workspace,
            identity: "Inventory forecasting for independent retailers".to_owned(),
            audience: "Owner-operators running one to five shops".to_owned(),
            tone: "Direct, numerate, no jargon".to_owned(),
            value_props: vec!["Reorders before the shelf empties".to_owned()],
            content_angles: vec![ContentAngle {
                title: "The cost of one stockout".to_owned(),
                premise: "One stockout costs more than a year of forecasting".to_owned(),
                proof: "Northwind reorders before the shelf empties".to_owned(),
                audience_pain: "Shelves empty before the reorder lands".to_owned(),
            }],
            keywords: vec!["inventory forecasting".to_owned()],
            competitors: vec!["Inventory Planner".to_owned()],
            palette: Palette::looptake(),
            logo_url: None,
            source_url: "https://northwind.example/".to_owned(),
            refreshed_at: instant(refreshed_at),
        }
    }

    fn instant(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap_or_else(|error| panic!("`{rfc3339}` is not an instant: {error}"))
            .with_timezone(&chrono::Utc)
    }

    /// A workspace id that is not [`workspace()`], so a second row can be seeded.
    fn other_workspace() -> WorkspaceId {
        WorkspaceId::from_uuid(uuid::Uuid::from_u128(0x0B_2A_11_D0))
    }

    #[tokio::test]
    async fn a_context_older_than_the_horizon_is_queued_for_a_re_crawl() {
        // The harness epoch is 2026-03-01; a context read on 2026-01-01 is sixty days old, past
        // the thirty-day horizon.
        let h = Harness::new();
        h.store.seed_brand(
            team(),
            workspace(),
            context_for(workspace(), "2026-01-01T09:00:00Z"),
        );

        let result = run(&h.context, &refresh_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["stale"], serde_json::json!(1));
        assert_eq!(result["queued"], serde_json::json!(1));

        let crawls = h.store.enqueued_of(JobKind::Brand.as_str());
        assert_eq!(crawls.len(), 1, "the sweep queued no crawl");
        assert_eq!(
            crawls[0].payload["workspaceId"],
            serde_json::json!(workspace())
        );
        // The address the last crawl read, not the workspace's sign-up URL.
        assert_eq!(
            crawls[0].payload["url"],
            serde_json::json!("https://northwind.example/")
        );
        assert_eq!(
            crawls[0].dedupe_key.as_deref(),
            Some(format!("brand.analyze:{}", workspace()).as_str()),
            "a sweep that minted its own namespace would crawl a site the customer is already \
             crawling"
        );
    }

    #[tokio::test]
    async fn a_context_inside_the_horizon_is_left_alone() {
        // A crawl is a model call; re-reading fresh sites would spend money for unchanged copy.
        let h = Harness::new();
        h.store.seed_brand(
            team(),
            workspace(),
            context_for(workspace(), "2026-02-25T09:00:00Z"),
        );

        let result = run(&h.context, &refresh_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["stale"], serde_json::json!(0));
        assert!(
            h.store.enqueued_of(JobKind::Brand.as_str()).is_empty(),
            "a context four days old was re-crawled"
        );
    }

    #[tokio::test]
    async fn the_sweep_reads_only_the_team_it_was_queued_for() {
        // `brand_contexts` has forced row-level security; the double must filter by team too, as a
        // leak here would queue crawls for another tenant.
        let h = Harness::new();
        h.store.seed_brand(
            other_team(),
            other_workspace(),
            context_for(other_workspace(), "2026-01-01T09:00:00Z"),
        );

        let result = run(&h.context, &refresh_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["stale"], serde_json::json!(0));
        assert!(h.store.enqueued_of(JobKind::Brand.as_str()).is_empty());
    }

    #[tokio::test]
    async fn the_oldest_context_is_queued_first() {
        // `order by refreshed_at, id` spends the batch on what has waited longest. The double
        // reproduces the order including the `id` tiebreak.
        let h = Harness::new();
        h.store.seed_brand(
            team(),
            workspace(),
            context_for(workspace(), "2026-01-05T09:00:00Z"),
        );
        h.store.seed_brand(
            team(),
            other_workspace(),
            context_for(other_workspace(), "2026-01-01T09:00:00Z"),
        );

        let result = run(&h.context, &refresh_job(serde_json::json!({ "limit": 1 })))
            .await
            .expect("the sweep runs");
        assert_eq!(
            result["stale"],
            serde_json::json!(1),
            "the limit was ignored"
        );

        let crawls = h.store.enqueued_of(JobKind::Brand.as_str());
        assert_eq!(crawls.len(), 1);
        assert_eq!(
            crawls[0].payload["workspaceId"],
            serde_json::json!(other_workspace()),
            "the sweep spent its one slot on the newer of the two"
        );
    }

    #[test]
    fn the_horizon_is_the_one_the_domain_type_measures_against() {
        // `BrandContext::is_stale` (strict `>`) and `refreshed_at < $1` must agree: a horizon of
        // `now - MAX_AGE` handed to a strict `<` is the same test from the other side.
        let now = instant("2026-03-01T09:00:00Z");
        let horizon = now - TimeDelta::days(BRAND_CONTEXT_MAX_AGE_DAYS);
        let clock = looptake_core::FixedClock::new(now);

        // `SELECT_STALE`'s predicate, spelled out so the comparison is visible.
        let sql_sweeps = |refreshed_at: chrono::DateTime<chrono::Utc>| refreshed_at < horizon;

        // Exactly at the boundary: fresh on both readings.
        let boundary = context_for(workspace(), "2026-01-30T09:00:00Z");
        assert_eq!(boundary.refreshed_at, horizon, "the fixture drifted");
        assert!(
            !boundary.needs_refresh(&clock),
            "the domain type calls the boundary stale and the SQL does not"
        );
        assert!(
            !sql_sweeps(boundary.refreshed_at),
            "the SQL would sweep a context the domain type calls fresh"
        );

        // One second older: stale on both.
        let older = context_for(workspace(), "2026-01-30T08:59:59Z");
        assert!(older.needs_refresh(&clock));
        assert!(sql_sweeps(older.refreshed_at));
    }

    #[test]
    fn the_batch_cannot_be_smaller_than_a_team() {
        // Oldest-first with a limit is safe only while every stale context a team can hold fits
        // in one sweep. A cap with more workspaces than `BATCH` fails here.
        let ceiling = looptake_core::LIMITS
            .workspaces
            .limit()
            .map(i64::from)
            .expect("workspaces are capped");
        assert!(
            BATCH >= ceiling,
            "a team may now hold {ceiling} workspaces and one sweep queues at most {BATCH}, so a \
             workspace whose crawl keeps failing can hold the oldest slot and starve the rest"
        );
    }
}
