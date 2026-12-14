//! The job queue: enqueue, claim, heartbeat, complete, fail, bury, reclaim.
//!
//! Each call wraps a `security definer` function (`0019`, `0026`): the app role has only `select` on
//! `job_queue`, and `for update skip locked` closes the claim race at the storage layer.
//! Worker calls take [`Unscoped`] and touch one job each; [`enqueue`] takes a [`TeamScope`] and a
//! foreign `p_team_id` arrives as [`DbError::TenantMismatch`]. A heartbeat that returns `false`
//! means the lease is gone: the worker must stop.

use chrono::{DateTime, Utc};
use looptake_core::{JobId, TeamId, WorkspaceId};

use crate::enums::JobStatus;
use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// How long a claim leases a job for, when the caller has no opinion.
///
/// Short on purpose and extended by [`heartbeat`]: a dead worker holds its job, and delays the post,
/// for the length of the lease.
pub const DEFAULT_LEASE_SECONDS: i32 = 60;

/// The default retry budget, matching the column's own default.
pub const DEFAULT_MAX_ATTEMPTS: i32 = 5;

/// The default priority, matching the column's own default. Lower runs first.
///
/// The in-memory double in `apps/api` must match it; a test checks both defaults against `0019`.
pub const DEFAULT_PRIORITY: i32 = 100;

/// The narrowest and widest [`list`] will answer with.
///
/// The floor is one row: an empty page for a limit of zero would read as "your queue is empty".
pub const MIN_LIST_LIMIT: i64 = 1;
/// See [`MIN_LIST_LIMIT`].
pub const MAX_LIST_LIMIT: i64 = 500;

/// A job as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The job's id.
    pub id: JobId,
    /// The team it works for. `None` for jobs that belong to no tenant (trend refresh, expiry sweep).
    pub team_id: Option<TeamId>,
    /// The workspace, when the work is workspace-shaped.
    pub workspace_id: Option<WorkspaceId>,
    /// What kind of work this is. Free text, so a new job kind is a deploy rather than a migration.
    pub kind: String,
    /// The job's input.
    pub payload: serde_json::Value,
    /// Where it is.
    pub status: JobStatus,
    /// Lower runs first.
    pub priority: i32,
    /// The earliest time it may run.
    pub run_at: DateTime<Utc>,
    /// How many times it has been claimed. Incremented by the claim, not by the failure, so a job that
    /// hard-crashes its worker still runs out of attempts.
    pub attempts: i32,
    /// How many claims it gets before it is buried.
    pub max_attempts: i32,
    /// Which worker holds it.
    pub locked_by: Option<String>,
    /// When they took it.
    pub locked_at: Option<DateTime<Utc>>,
    /// When the lease runs out.
    pub lease_expires_at: Option<DateTime<Utc>>,
    /// The last error, from the worker or from the reclaimer.
    pub last_error: Option<String>,
    /// What the job produced.
    pub result: Option<serde_json::Value>,
    /// When it finished.
    pub finished_at: Option<DateTime<Utc>>,
    /// The caller-supplied uniqueness key, if any.
    pub dedupe_key: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Job {
    /// Whether this job will not run again without somebody acting.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }

    /// Whether the job has attempts left after the one it is on.
    #[must_use]
    pub const fn has_retries_left(&self) -> bool {
        self.attempts < self.max_attempts
    }
}

/// What enqueuing needs.
#[derive(Debug, Clone)]
pub struct NewJob {
    /// The id the caller minted. Returned unchanged unless the dedupe key was already live.
    pub id: JobId,
    /// The workspace, when the work is workspace-shaped.
    pub workspace_id: Option<WorkspaceId>,
    /// What kind of work.
    pub kind: String,
    /// The input.
    pub payload: serde_json::Value,
    /// When it may first run. `None` means now.
    pub run_at: Option<DateTime<Utc>>,
    /// Lower runs first. `None` takes the column default.
    pub priority: Option<i32>,
    /// Retry budget. `None` takes the column default.
    pub max_attempts: Option<i32>,
    /// Optional uniqueness: "render this content" enqueued twice while the first is still pending
    /// must be one job.
    pub dedupe_key: Option<String>,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "\
id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
created_at, updated_at";

const ENQUEUE: &str = "select looptake_enqueue_job($1, $2, $3, $4, $5, $6, $7, $8, $9) as id";

const RESCHEDULE_PENDING: &str = "select looptake_reschedule_job($1, $2, $3) as moved";

// The set form of the statement above, for a resume (`0044`). It takes `run_at` from
// `posts.scheduled_time`, so one statement replaces a round trip per post.
const REARM_AUTOMATION_PUBLISHERS: &str =
    "select looptake_rearm_automation_publishers($1, $2, $3) as post_id";

const CLAIM: &str = "\
select id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
       locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
       created_at, updated_at
  from looptake_claim_job($1, $2, $3)";

const HEARTBEAT: &str = "select looptake_heartbeat_job($1, $2, $3) as held";

const COMPLETE: &str = "select looptake_complete_job($1, $2, $3) as completed";

const FAIL: &str = "select looptake_fail_job($1, $2, $3, $4) as status";

const BURY: &str = "select looptake_bury_job($1, $2, $3) as buried";

const RECLAIM: &str = "select looptake_reclaim_expired_jobs($1) as reclaimed";

const SELECT_JOB: &str = "\
select id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
       locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
       created_at, updated_at
  from job_queue
 where id = $1";

const SELECT_TEAM_JOBS: &str = "\
select id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
       locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
       created_at, updated_at
  from job_queue
 where ($1::text is null or status = $1)
 order by created_at desc, id
 limit $2";

pub(crate) fn map(row: &sqlx::postgres::PgRow) -> Result<Job> {
    Ok(Job {
        id: row.id("id")?,
        team_id: row.opt_id("team_id")?,
        workspace_id: row.opt_id("workspace_id")?,
        kind: row.col("kind")?,
        payload: row.col("payload")?,
        status: row.wire("status")?,
        priority: row.col("priority")?,
        run_at: row.col("run_at")?,
        attempts: row.col("attempts")?,
        max_attempts: row.col("max_attempts")?,
        locked_by: row.col("locked_by")?,
        locked_at: row.col("locked_at")?,
        lease_expires_at: row.col("lease_expires_at")?,
        last_error: row.col("last_error")?,
        result: row.col("result")?,
        finished_at: row.col("finished_at")?,
        dedupe_key: row.col("dedupe_key")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Queue work for the scoped team.
///
/// Returns the id of the job now live for this dedupe key: `new.id` when inserted, else the existing
/// job's id. A payload naming another team arrives as [`DbError::TenantMismatch`], which callers
/// render as `not_found` so the id is not confirmed.
pub async fn enqueue(scope: &mut TeamScope<'_>, new: &NewJob) -> Result<JobId> {
    let row = sqlx::query(ENQUEUE)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.map(WorkspaceId::as_uuid))
        .bind(&new.kind)
        .bind(&new.payload)
        .bind(new.run_at)
        .bind(new.priority)
        .bind(new.max_attempts)
        .bind(new.dedupe_key.as_deref())
        .fetch_one(scope.conn())
        .await?;
    row.id::<JobId>("id")
}

/// Move a pending job to a new instant, by the dedupe key that names it.
///
/// Keeps a post's publish job in step with its `scheduled_time` (`0043`). `false` means no pending
/// job holds the key, which is normal: the publisher re-reads `scheduled_time` and `post.reconcile`
/// re-queues a due post with no live job. It is not an error.
///
/// # Errors
///
/// [`DbError`] for a store failure, and [`DbError::TenantMismatch`] when the key names another
/// team's job.
pub async fn reschedule_pending(
    scope: &mut TeamScope<'_>,
    dedupe_key: &str,
    run_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(RESCHEDULE_PENDING)
        .bind(scope.team().as_uuid())
        .bind(dedupe_key)
        .bind(run_at)
        .fetch_one(scope.conn())
        .await?;
    row.col::<bool>("moved")
}

/// Move every **pending** publisher of one automation onto its post's own instant (`0044`).
///
/// `key_prefix` is the publisher's dedupe-key prefix; it is passed in so the key has one owner
/// (`apps/api::jobs::post_publish_key`). Returns the posts whose publisher was moved; the caller
/// queues a publisher for the rest. A `running` job is not touched.
///
/// # Errors
///
/// [`DbError`] for a store failure, and [`DbError::TenantMismatch`] when the automation belongs to
/// another team.
pub async fn rearm_automation_publishers(
    scope: &mut TeamScope<'_>,
    automation_id: looptake_core::AutomationId,
    key_prefix: &str,
) -> Result<Vec<looptake_core::PostId>> {
    let rows = sqlx::query(REARM_AUTOMATION_PUBLISHERS)
        .bind(scope.team().as_uuid())
        .bind(automation_id.as_uuid())
        .bind(key_prefix)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(|row| row.id("post_id")).collect()
}

/// Queue work that belongs to no tenant, or to a tenant the caller names explicitly.
///
/// For the trend refresh and the worker's per-team recurring jobs. With
/// `looptake.team_id` set, the team must still match.
pub async fn enqueue_unscoped(
    db: Unscoped<'_>,
    team_id: Option<TeamId>,
    new: &NewJob,
) -> Result<JobId> {
    let row = sqlx::query(ENQUEUE)
        .bind(new.id.as_uuid())
        .bind(team_id.map(TeamId::as_uuid))
        .bind(new.workspace_id.map(WorkspaceId::as_uuid))
        .bind(&new.kind)
        .bind(&new.payload)
        .bind(new.run_at)
        .bind(new.priority)
        .bind(new.max_attempts)
        .bind(new.dedupe_key.as_deref())
        .fetch_one(db.pool())
        .await?;
    row.id::<JobId>("id")
}

/// Take one job, leasing it for `lease_seconds`.
///
/// `None` means there is nothing to do. `kinds` narrows the claim to a set of job kinds; `None` takes
/// anything.
pub async fn claim(
    db: Unscoped<'_>,
    worker_id: &str,
    lease_seconds: i32,
    kinds: Option<&[String]>,
) -> Result<Option<Job>> {
    if worker_id.is_empty() {
        // An empty worker id would make every heartbeat and completion match other workers' jobs.
        return Err(DbError::InvalidRow {
            detail: "a worker must identify itself to claim a job".to_owned(),
        });
    }
    let row = sqlx::query(CLAIM)
        .bind(worker_id)
        .bind(lease_seconds.max(1))
        .bind(kinds)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Extend the lease on a job this worker still holds.
///
/// **`false` is an instruction, not a warning.** Another worker now owns this job, so this one must
/// stop and must not write a result.
pub async fn heartbeat(
    db: Unscoped<'_>,
    id: JobId,
    worker_id: &str,
    lease_seconds: i32,
) -> Result<bool> {
    let row = sqlx::query(HEARTBEAT)
        .bind(id.as_uuid())
        .bind(worker_id)
        .bind(lease_seconds.max(1))
        .fetch_one(db.pool())
        .await?;
    row.col::<bool>("held")
}

/// Mark a job done. Only the holder of the lease may.
///
/// `false` means the lease was lost before the result arrived, which is the same situation
/// [`heartbeat`] reports: somebody else is doing this job now.
pub async fn complete(
    db: Unscoped<'_>,
    id: JobId,
    worker_id: &str,
    result: Option<&serde_json::Value>,
) -> Result<bool> {
    let row = sqlx::query(COMPLETE)
        .bind(id.as_uuid())
        .bind(worker_id)
        .bind(result)
        .fetch_one(db.pool())
        .await?;
    row.col::<bool>("completed")
}

/// Report a failure and let the queue decide whether it retries.
///
/// Returns [`JobStatus::Pending`] for a retry, [`JobStatus::Dead`] when the attempts ran out, or
/// `None` when this worker no longer holds it.
pub async fn fail(
    db: Unscoped<'_>,
    id: JobId,
    worker_id: &str,
    error: &str,
    retry_in_seconds: Option<i32>,
) -> Result<Option<JobStatus>> {
    let row = sqlx::query(FAIL)
        .bind(id.as_uuid())
        .bind(worker_id)
        .bind(error)
        .bind(retry_in_seconds)
        .fetch_one(db.pool())
        .await?;
    row.opt_wire::<JobStatus>("status")
}

/// Bury a job now, without spending the attempts it has left.
///
/// For failures that will repeat on every attempt, such as a malformed payload
/// (`ProviderError::is_retriable` is false). `false` means this worker no longer holds the job.
pub async fn bury(db: Unscoped<'_>, id: JobId, worker_id: &str, error: &str) -> Result<bool> {
    let row = sqlx::query(BURY)
        .bind(id.as_uuid())
        .bind(worker_id)
        .bind(error)
        .fetch_one(db.pool())
        .await?;
    row.col::<bool>("buried")
}

/// Return jobs whose lease has expired to the queue, or bury them. Returns how many moved.
///
/// The lease is the only liveness signal: without this, a killed worker leaves its job `running`
/// forever.
pub async fn reclaim_expired(db: Unscoped<'_>, limit: i32) -> Result<i32> {
    let row = sqlx::query(RECLAIM)
        .bind(limit.max(1))
        .fetch_one(db.pool())
        .await?;
    row.col::<i32>("reclaimed")
}

/// One job, read through the tenant policy.
///
/// For `GET /api/session/jobs/{id}`. The policy answers `NotFound` for another team's job and for a
/// tenantless one.
pub async fn fetch(scope: &mut TeamScope<'_>, id: JobId) -> Result<Job> {
    let row = sqlx::query(SELECT_JOB)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The scoped team's jobs, newest first, optionally one status.
///
/// Backs `GET /api/session/jobs`. `limit` is clamped to [`MIN_LIST_LIMIT`]..=[`MAX_LIST_LIMIT`] here
/// so every caller gets the same clamp. The tenant policy hides other teams' jobs and tenantless ones.
pub async fn list(
    scope: &mut TeamScope<'_>,
    status: Option<JobStatus>,
    limit: i64,
) -> Result<Vec<Job>> {
    let rows = sqlx::query(SELECT_TEAM_JOBS)
        .bind(status.map(JobStatus::as_str))
        .bind(limit.clamp(MIN_LIST_LIMIT, MAX_LIST_LIMIT))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0019_job_queue.sql");

    #[test]
    fn every_mutation_goes_through_a_function_because_the_role_cannot_write_the_table() {
        // `0025` grants the app only `select` on `job_queue`: a direct update could un-lease a job that a
        // worker is still running.
        let roles = include_str!("../migrations/0025_app_roles.sql");
        assert!(roles.contains("grant select on job_queue to looptake_app"));
        assert!(!roles.contains("insert, update, delete on job_queue"));

        for sql in [
            ENQUEUE,
            CLAIM,
            HEARTBEAT,
            COMPLETE,
            FAIL,
            BURY,
            RECLAIM,
            RESCHEDULE_PENDING,
        ] {
            assert!(sql.starts_with("select "), "{sql}");
            assert!(!sql.contains("update job_queue"), "{sql}");
            assert!(!sql.contains("insert into job_queue"), "{sql}");
        }
    }

    #[test]
    fn moving_a_job_writes_run_at_and_refuses_a_job_a_worker_is_holding() {
        // The one write `apps/api` can make to a queued job: it assigns only `run_at`, and only on a
        // `pending` job.
        let migration = include_str!("../migrations/0043_reschedule_job.sql");
        assert!(
            migration.contains("set run_at = p_run_at"),
            "the move no longer writes run_at"
        );
        assert!(
            migration.contains("and status = 'pending'"),
            "the move would touch a job a worker is holding"
        );
        assert!(
            migration.contains("and team_id = p_team_id"),
            "a security definer write that does not filter on the team crosses tenants"
        );
        // The same scope guard `looptake_enqueue_job` makes.
        assert!(
            migration.contains("p_team_id is distinct from v_scope"),
            "a handler scoped to one team could move another team's job"
        );
        for forbidden in [
            "set status",
            "locked_by =",
            "lease_expires_at =",
            "attempts =",
            "payload =",
        ] {
            assert!(
                !migration.contains(forbidden),
                "`{forbidden}` in a function whose whole safety is that it writes one column"
            );
        }
    }

    #[test]
    fn the_automation_re_arm_writes_one_column_and_spells_no_key() {
        // `0044` holds to the same rules as `0043`: one assignment, pending jobs only, tenancy in the
        // `where`. Checked with the `--` lines removed, so prose in the header does not count as code.
        let migration = include_str!("../migrations/0044_automation_pause.sql");
        let body: String = migration
            .lines()
            .filter(|line| !line.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            body.len() * 3 < migration.len(),
            "the comment stripper stopped matching: {} of {} bytes left",
            body.len(),
            migration.len()
        );
        assert!(
            body.contains("set run_at = p.scheduled_time"),
            "the re-arm must take its instant from the post row, which is the authority"
        );
        for required in [
            "and j.status = 'pending'",
            "and j.team_id = p_team_id",
            "and p.team_id = p_team_id",
            "p_team_id is distinct from v_scope",
        ] {
            assert!(
                body.contains(required),
                "`{required}` missing from the re-arm"
            );
        }
        for forbidden in [
            "set status",
            "locked_by =",
            "lease_expires_at =",
            "attempts =",
            "payload =",
            "delete from job_queue",
        ] {
            assert!(
                !body.contains(forbidden),
                "`{forbidden}` in a function whose whole safety is that it writes one column"
            );
        }
        // The key is a parameter, never a literal: a second spelling of `post.publish:<id>` would allow
        // two live publishers for one post.
        assert!(
            body.contains("j.dedupe_key = p_key_prefix || p.id::text"),
            "the re-arm builds its own key"
        );
        assert!(
            !body.contains("post.publish"),
            "the publish key is spelled in SQL, which makes SQL a third owner of it"
        );
        assert!(
            REARM_AUTOMATION_PUBLISHERS
                .contains("looptake_rearm_automation_publishers($1, $2, $3)"),
            "{REARM_AUTOMATION_PUBLISHERS}"
        );
    }

    #[test]
    fn the_two_named_defaults_are_the_columns_own() {
        // These constants must match the column defaults, because the in-memory double copies them.
        assert!(
            MIGRATION.contains(&format!(
                "priority integer not null default {DEFAULT_PRIORITY}"
            )),
            "the priority column's default is no longer {DEFAULT_PRIORITY}"
        );
        assert!(
            MIGRATION.contains(&format!(
                "max_attempts integer not null default {DEFAULT_MAX_ATTEMPTS}"
            )),
            "the max_attempts column's default is no longer {DEFAULT_MAX_ATTEMPTS}"
        );
        // The enqueue function names every column, so it must coalesce to the same defaults.
        assert!(MIGRATION.contains(&format!("coalesce(p_priority, {DEFAULT_PRIORITY})")));
        assert!(MIGRATION.contains(&format!("coalesce(p_max_attempts, {DEFAULT_MAX_ATTEMPTS})")));
    }

    #[test]
    fn the_dedupe_lookup_is_not_scoped_to_a_team() {
        // The partial unique index is over `dedupe_key` alone, so it is global across teams. A double
        // must search the whole queue, not one team's jobs.
        assert!(MIGRATION.contains(
            "create unique index job_queue_dedupe_key
    on job_queue (dedupe_key)"
        ));
        let enqueue = MIGRATION
            .split("looptake_enqueue_job")
            .nth(1)
            .expect("the enqueue function");
        let lookup = enqueue
            .split("where dedupe_key = p_dedupe_key")
            .nth(1)
            .expect("the dedupe lookup");
        let clause = lookup.split("limit 1").next().unwrap_or_default();
        assert!(
            !clause.contains("team_id"),
            "the dedupe lookup grew a team predicate the index does not have: {clause}"
        );
        assert!(clause.contains("status in ('pending', 'running')"));
    }

    #[test]
    fn the_claim_is_skip_locked_and_not_a_plain_lock() {
        // A plain `for update` makes the second worker wait, so N workers run at one worker's throughput.
        assert!(
            MIGRATION.contains("for update skip locked"),
            "the claim lost its skip locked"
        );
        assert!(MIGRATION.contains("order by c.priority, c.run_at, c.id"));
    }

    #[test]
    fn attempts_are_counted_by_the_claim_and_not_by_the_failure() {
        // Count at claim time, so a job that hard-crashes its worker still runs out of attempts.
        assert!(MIGRATION.contains("attempts = j.attempts + 1"));
        let claim_body = MIGRATION
            .split("looptake_claim_job")
            .nth(1)
            .expect("the claim function");
        assert!(
            claim_body.contains("attempts = j.attempts + 1"),
            "the increment left the claim"
        );
    }

    #[test]
    fn the_reclaimer_buries_a_job_that_has_no_attempts_left() {
        // Otherwise a job whose worker keeps crashing is reclaimed forever and is never buried.
        assert!(
            MIGRATION
                .contains("case when j.attempts >= j.max_attempts then 'dead' else 'pending' end")
        );
        assert!(MIGRATION.contains("lease expired; worker presumed dead"));
    }

    #[test]
    fn the_backoff_is_capped() {
        // Capped backoff, so a retry stays near the incident that caused it.
        assert!(MIGRATION.contains("least(3600, 10 * (2 ^ least(j.attempts, 8)))"));
    }

    #[test]
    fn enqueue_refuses_to_stamp_a_job_for_another_team() {
        // Without this check, a request scoped to team A could queue work stamped for team B.
        assert!(MIGRATION.contains("p_team_id is distinct from v_scope"));
        assert!(MIGRATION.contains("errcode = 'insufficient_privilege'"));
        // And that error code is what this crate turns into a tenant mismatch.
        assert_eq!(
            DbError::TenantMismatch.api_error_type(),
            looptake_core::ApiErrorType::NotFound,
            "a tenant mismatch must never be distinguishable from a missing row"
        );
    }

    #[test]
    fn the_dedupe_index_covers_exactly_the_states_rust_calls_live() {
        // If they drift, enqueue thinks a key is free while the index still holds it.
        assert!(
            MIGRATION.contains("where dedupe_key is not null and status in ('pending', 'running')")
        );
        for status in JobStatus::ALL {
            assert_eq!(
                status.holds_dedupe_key(),
                matches!(status, JobStatus::Pending | JobStatus::Running),
                "{status}"
            );
        }
    }

    #[test]
    fn a_worker_without_a_name_cannot_claim() {
        // An empty worker id would match every other worker's jobs.
        let migration_check = MIGRATION.contains("worker id is required to claim a job");
        assert!(migration_check, "the function's own guard is gone");
    }

    #[test]
    fn burying_is_confined_to_the_worker_role_and_to_the_lease_holder() {
        // `looptake_app` must not be able to bury a job a customer paid for.
        const BURY_MIGRATION: &str = include_str!("../migrations/0026_job_bury.sql");
        assert!(BURY_MIGRATION.contains(
            "grant execute on function looptake_bury_job(uuid, text, text) to looptake_worker"
        ));
        assert!(!BURY_MIGRATION.contains("to looptake_app"));
        // Without `locked_by`, a stale worker could bury a job another worker is running.
        assert!(BURY_MIGRATION.contains("and locked_by = p_worker_id"));
        assert!(BURY_MIGRATION.contains("and status = 'running'"));
        assert!(BURY_MIGRATION.contains("status = 'dead'"));
    }

    #[test]
    fn the_lease_default_is_shorter_than_a_customer_notices() {
        // The lease bounds how long a dead worker holds a job.
        assert_eq!(DEFAULT_LEASE_SECONDS, 60);
        assert_eq!(DEFAULT_MAX_ATTEMPTS, 5);
        assert!(MIGRATION.contains("max_attempts integer not null default 5"));
    }

    #[test]
    fn a_job_that_has_used_its_last_attempt_reports_no_retries_left() {
        let job = Job {
            id: JobId::nil(),
            team_id: None,
            workspace_id: None,
            kind: "render".to_owned(),
            payload: serde_json::json!({}),
            status: JobStatus::Running,
            priority: 100,
            run_at: DateTime::UNIX_EPOCH,
            attempts: 5,
            max_attempts: 5,
            locked_by: Some("worker-1".to_owned()),
            locked_at: None,
            lease_expires_at: None,
            last_error: None,
            result: None,
            finished_at: None,
            dedupe_key: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        };
        assert!(!job.has_retries_left());
        assert!(
            !job.is_terminal(),
            "running is not terminal, even on the last attempt"
        );

        let retriable = Job {
            attempts: 4,
            ..job.clone()
        };
        assert!(retriable.has_retries_left());

        let dead = Job {
            status: JobStatus::Dead,
            ..job
        };
        assert!(dead.is_terminal());
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_JOB.contains(column),
                "`{column}` missing from the read"
            );
            assert!(CLAIM.contains(column), "`{column}` missing from the claim");
        }
    }
}
