//! Platform admin reads and writes.
//!
//! Cross-tenant reads run in a [`PlatformScope`] (see `0060_platform_admin.sql`). Writes to a team
//! run in that team's [`TeamScope`], and their admin audit row is written in the same transaction
//! by [`record_in_team`].

use chrono::{DateTime, Utc};
use looptake_core::{JobId, TeamId, UserId};
use uuid::Uuid;

use crate::audit::AuditEntry;
use crate::error::Result;
use crate::jobs::Job;
use crate::pool::{PLATFORM_SETTING, PlatformScope, SET_LOCAL_SQL, TeamScope, Unscoped};
use crate::row::RowExt as _;
use crate::teams::members::Role;
use crate::usage::UsageEntry;
use crate::users::User;

/// The most rows any admin list returns.
pub const MAX_LIMIT: i64 = 200;

/// Platform totals for the overview screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub users_total: i64,
    pub users_admins: i64,
    pub users_disabled: i64,
    pub users_new: i64,
    pub teams_total: i64,
    pub subscriptions_active: i64,
    /// Provider cost of every job since `since`, in micro-USD.
    pub usage_micros: i64,
    pub jobs_pending: i64,
    pub jobs_running: i64,
    pub jobs_dead: i64,
    pub generations_recent: i64,
}

/// One team in an admin list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSummary {
    pub id: TeamId,
    pub name: String,
    pub slug: String,
    /// The plan of the team's subscription row, if it has one.
    pub plan: Option<String>,
    /// The meter's counted usage in its period, in micro-USD.
    pub usage_micros: i64,
    pub members: i64,
    pub subscription_status: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// A user's membership, for the user detail screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTeam {
    pub team_id: TeamId,
    pub name: String,
    pub role: Role,
}

/// A team member, for the team detail screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMemberRow {
    pub user_id: UserId,
    pub email: String,
    pub role: Role,
}

/// What a job list is narrowed to.
#[derive(Debug, Clone, Default)]
pub struct JobFilter {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub team: Option<TeamId>,
    pub limit: i64,
}

/// A feature flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub key: String,
    pub value: serde_json::Value,
    pub updated_by: Option<UserId>,
    pub updated_at: DateTime<Utc>,
}

/// One admin action, as recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub id: Uuid,
    pub actor_user_id: Option<UserId>,
    pub actor_email: Option<String>,
    pub actor_key_id: Option<Uuid>,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub team_id: Option<TeamId>,
    pub reason: String,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// An admin action to record.
#[derive(Debug, Clone)]
pub struct NewAction {
    pub id: Uuid,
    pub actor_user_id: Option<UserId>,
    pub actor_key_id: Option<Uuid>,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub team_id: Option<TeamId>,
    pub reason: String,
    pub metadata: serde_json::Value,
}

const OVERVIEW: &str = "\
select (select count(*) from users where deleted_at is null) as users_total,
       (select count(*) from users where deleted_at is null and is_platform_admin) as users_admins,
       (select count(*) from users where deleted_at is null and disabled_at is not null) as users_disabled,
       (select count(*) from users where deleted_at is null and created_at >= $1) as users_new,
       (select count(*) from teams where deleted_at is null) as teams_total,
       (select count(*) from subscriptions where status in ('active', 'canceling', 'past_due'))
           as subscriptions_active,
       (select coalesce(sum(micros), 0)::bigint from usage_ledger where created_at >= $1)
           as usage_micros,
       (select count(*) from job_queue where status = 'pending') as jobs_pending,
       (select count(*) from job_queue where status = 'running') as jobs_running,
       (select count(*) from job_queue where status = 'dead') as jobs_dead,
       (select count(*) from generations where created_at >= $1) as generations_recent";

const SEARCH_USERS: &str = "\
select id, email, password_hash, display_name, avatar_url, totp_secret_encrypted,
       totp_confirmed_at, email_verified_at, last_login_at, last_team_id, deleted_at,
       created_at, updated_at, is_platform_admin, disabled_at
  from users
 where $1::text is null or email ilike $1 or display_name ilike $1 or id::text = $2
 order by created_at desc, id desc
 limit $3";

const SELECT_USER: &str = "\
select id, email, password_hash, display_name, avatar_url, totp_secret_encrypted,
       totp_confirmed_at, email_verified_at, last_login_at, last_team_id, deleted_at,
       created_at, updated_at, is_platform_admin, disabled_at
  from users
 where id = $1";

const USER_TEAMS: &str = "\
select t.id, t.name, m.role
  from team_members m
  join teams t on t.id = m.team_id
 where m.user_id = $1
 order by t.created_at, t.id";

const COUNT_LIVE_SESSIONS: &str = "\
select count(*) from sessions where user_id = $1 and revoked_at is null and expires_at > $2";

const SET_DISABLED: &str = "\
update users set disabled_at = $2 where id = $1 and deleted_at is null returning id";

const SET_PLATFORM_ADMIN: &str = "\
update users set is_platform_admin = $2
 where id = $1 and deleted_at is null and is_platform_admin <> $2
returning id";

/// Only while the user is the instance's one account: the first sign-up runs the instance.
const GRANT_FIRST_ADMIN: &str = "\
update users set is_platform_admin = true
 where id = $1 and deleted_at is null and not is_platform_admin
   and not exists (select 1 from users other where other.id <> $1)
returning id";

const REVOKE_SESSIONS: &str = "\
update sessions set revoked_at = $2 where user_id = $1 and revoked_at is null returning id";

const SEARCH_TEAMS: &str = "\
select t.id, t.name, t.slug, t.usage_micros, t.created_at,
       (select count(*) from team_members m where m.team_id = t.id) as members,
       s.plan, s.status as subscription_status
  from teams t left join subscriptions s on s.team_id = t.id
 where t.deleted_at is null
   and ($1::text is null or t.name ilike $1 or t.slug ilike $1 or t.id::text = $2)
 order by t.created_at desc, id desc
 limit $3";

const SELECT_TEAM: &str = "\
select t.id, t.name, t.slug, t.usage_micros, t.created_at,
       (select count(*) from team_members m where m.team_id = t.id) as members,
       s.plan, s.status as subscription_status
  from teams t left join subscriptions s on s.team_id = t.id
 where t.id = $1";

const TEAM_MEMBERS: &str = "\
select m.user_id, u.email, m.role
  from team_members m
  join users u on u.id = m.user_id
 where m.team_id = $1
 order by m.created_at, m.id";

const TEAM_USAGE: &str = "\
select id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, model, ref_id,
       ref_kind, note, created_at
  from usage_ledger
 where team_id = $1
 order by created_at desc, id desc
 limit $2";

const LIST_JOBS: &str = "\
select id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
       locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
       created_at, updated_at
  from job_queue
 where ($1::text is null or status = $1)
   and ($2::text is null or kind = $2)
   and ($3::uuid is null or team_id = $3)
 order by created_at desc, id desc
 limit $4";

const SELECT_JOB: &str = "\
select id, team_id, workspace_id, kind, payload, status, priority, run_at, attempts, max_attempts,
       locked_by, locked_at, lease_expires_at, last_error, result, finished_at, dedupe_key,
       created_at, updated_at
  from job_queue
 where id = $1";

const RETRY_JOB: &str = "select looptake_admin_retry_job($1)";

const CANCEL_JOB: &str = "select looptake_admin_cancel_job($1, $2)";

const LIST_AUDIT: &str = "\
select team_id, id, workspace_id, actor_type, actor_id, actor_label, action, target_type, target_id,
       metadata, ip_address, user_agent, created_at
  from audit_log
 where ($1::uuid is null or team_id = $1)
   and ($2::text is null or action = $2)
 order by created_at desc, id desc
 limit $3";

const INSERT_ACTION: &str = "\
insert into platform_audit (id, actor_user_id, actor_key_id, action, target_type, target_id,
                            team_id, reason, metadata)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

const LIST_ACTIONS: &str = "\
select a.id, a.actor_user_id, u.email as actor_email, a.actor_key_id, a.action, a.target_type,
       a.target_id, a.team_id, a.reason, a.metadata, a.created_at
  from platform_audit a
  left join users u on u.id = a.actor_user_id
 order by a.created_at desc, id desc
 limit $1";

const LIST_FLAGS: &str = "\
select key, value, updated_by, updated_at from feature_flags order by key";

const UPSERT_FLAG: &str = "\
insert into feature_flags (key, value, updated_by)
values ($1, $2, $3)
on conflict (key) do update set value = excluded.value, updated_by = excluded.updated_by
returning key, value, updated_by, updated_at";

/// `%term%`, with the `LIKE` wildcards in the term escaped.
#[must_use]
pub fn like_pattern(term: &str) -> String {
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn clamp(limit: i64) -> i64 {
    limit.clamp(1, MAX_LIMIT)
}

fn map_team(row: &sqlx::postgres::PgRow) -> Result<TeamSummary> {
    Ok(TeamSummary {
        id: row.id("id")?,
        name: row.col("name")?,
        slug: row.col("slug")?,
        plan: row.col("plan")?,
        usage_micros: row.col("usage_micros")?,
        members: row.col("members")?,
        subscription_status: row.col("subscription_status")?,
        created_at: row.col("created_at")?,
    })
}

fn map_action(row: &sqlx::postgres::PgRow) -> Result<Action> {
    Ok(Action {
        id: row.col("id")?,
        actor_user_id: row.opt_id("actor_user_id")?,
        actor_email: row.col("actor_email")?,
        actor_key_id: row.col("actor_key_id")?,
        action: row.col("action")?,
        target_type: row.col("target_type")?,
        target_id: row.col("target_id")?,
        team_id: row.opt_id("team_id")?,
        reason: row.col("reason")?,
        metadata: row.col("metadata")?,
        created_at: row.col("created_at")?,
    })
}

fn map_flag(row: &sqlx::postgres::PgRow) -> Result<Flag> {
    Ok(Flag {
        key: row.col("key")?,
        value: row.col("value")?,
        updated_by: row.opt_id("updated_by")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Platform totals. `since` bounds the "recent" counts.
pub async fn overview(scope: &mut PlatformScope<'_>, since: DateTime<Utc>) -> Result<Overview> {
    let row = sqlx::query(OVERVIEW)
        .bind(since)
        .fetch_one(scope.conn())
        .await?;
    Ok(Overview {
        users_total: row.col("users_total")?,
        users_admins: row.col("users_admins")?,
        users_disabled: row.col("users_disabled")?,
        users_new: row.col("users_new")?,
        teams_total: row.col("teams_total")?,
        subscriptions_active: row.col("subscriptions_active")?,
        usage_micros: row.col("usage_micros")?,
        jobs_pending: row.col("jobs_pending")?,
        jobs_running: row.col("jobs_running")?,
        jobs_dead: row.col("jobs_dead")?,
        generations_recent: row.col("generations_recent")?,
    })
}

/// Users whose email or name contains `term`, or whose id is `term`. Newest first.
pub async fn search_users(
    scope: &mut PlatformScope<'_>,
    term: Option<&str>,
    limit: i64,
) -> Result<Vec<User>> {
    let rows = sqlx::query(SEARCH_USERS)
        .bind(term.map(like_pattern))
        .bind(term)
        .bind(clamp(limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(crate::users::map).collect()
}

/// One user, deleted or not.
pub async fn user(scope: &mut PlatformScope<'_>, id: UserId) -> Result<Option<User>> {
    let row = sqlx::query(SELECT_USER)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(crate::users::map).transpose()
}

/// The teams a user belongs to.
pub async fn user_teams(scope: &mut PlatformScope<'_>, id: UserId) -> Result<Vec<UserTeam>> {
    let rows = sqlx::query(USER_TEAMS)
        .bind(id.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| {
            Ok(UserTeam {
                team_id: row.id("id")?,
                name: row.col("name")?,
                role: row.wire("role")?,
            })
        })
        .collect()
}

/// How many live sessions a user holds.
pub async fn live_sessions(
    scope: &mut PlatformScope<'_>,
    id: UserId,
    now: DateTime<Utc>,
) -> Result<i64> {
    let row = sqlx::query(COUNT_LIVE_SESSIONS)
        .bind(id.as_uuid())
        .bind(now)
        .fetch_one(scope.conn())
        .await?;
    row.col("count")
}

/// Disable (`Some(at)`) or enable (`None`) a user. False when no live user has that id.
pub async fn set_disabled(
    scope: &mut PlatformScope<'_>,
    id: UserId,
    at: Option<DateTime<Utc>>,
) -> Result<bool> {
    let row = sqlx::query(SET_DISABLED)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Revoke every live session a user holds. Returns how many.
pub async fn revoke_sessions(
    scope: &mut PlatformScope<'_>,
    id: UserId,
    at: DateTime<Utc>,
) -> Result<u64> {
    let rows = sqlx::query(REVOKE_SESSIONS)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_all(scope.conn())
        .await?;
    Ok(u64::try_from(rows.len()).unwrap_or(u64::MAX))
}

/// Grant or withdraw the platform admin flag. True when it changed.
///
/// Unscoped: the bootstrap runs at sign-in, before any admin exists.
pub async fn set_platform_admin(db: Unscoped<'_>, id: UserId, admin: bool) -> Result<bool> {
    let row = sqlx::query(SET_PLATFORM_ADMIN)
        .bind(id.as_uuid())
        .bind(admin)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Whether the instance has any account yet. Before the first, anyone may sign up.
pub async fn any_account(db: Unscoped<'_>) -> Result<bool> {
    let found: bool = sqlx::query_scalar("select exists (select 1 from users)")
        .fetch_one(db.pool())
        .await?;
    Ok(found)
}

/// Make `id` a platform admin when it is the only account, so a new instance has an admin. True
/// when it changed.
pub async fn grant_first_admin(db: Unscoped<'_>, id: UserId) -> Result<bool> {
    let row = sqlx::query(GRANT_FIRST_ADMIN)
        .bind(id.as_uuid())
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Teams whose name or slug contains `term`, or whose id is `term`. Newest first.
pub async fn search_teams(
    scope: &mut PlatformScope<'_>,
    term: Option<&str>,
    limit: i64,
) -> Result<Vec<TeamSummary>> {
    let rows = sqlx::query(SEARCH_TEAMS)
        .bind(term.map(like_pattern))
        .bind(term)
        .bind(clamp(limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_team).collect()
}

/// One team.
pub async fn team(scope: &mut PlatformScope<'_>, id: TeamId) -> Result<Option<TeamSummary>> {
    let row = sqlx::query(SELECT_TEAM)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map_team).transpose()
}

/// A team's members.
pub async fn team_members(scope: &mut PlatformScope<'_>, id: TeamId) -> Result<Vec<TeamMemberRow>> {
    let rows = sqlx::query(TEAM_MEMBERS)
        .bind(id.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| {
            Ok(TeamMemberRow {
                user_id: row.id("user_id")?,
                email: row.col("email")?,
                role: row.wire("role")?,
            })
        })
        .collect()
}

/// A team's latest usage rows.
pub async fn team_usage(
    scope: &mut PlatformScope<'_>,
    id: TeamId,
    limit: i64,
) -> Result<Vec<UsageEntry>> {
    let rows = sqlx::query(TEAM_USAGE)
        .bind(id.as_uuid())
        .bind(clamp(limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(crate::usage::map).collect()
}

/// Jobs across every team, newest first.
pub async fn jobs(scope: &mut PlatformScope<'_>, filter: &JobFilter) -> Result<Vec<Job>> {
    let rows = sqlx::query(LIST_JOBS)
        .bind(filter.status.as_deref())
        .bind(filter.kind.as_deref())
        .bind(filter.team.map(TeamId::as_uuid))
        .bind(clamp(filter.limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(crate::jobs::map).collect()
}

/// One job, any team.
pub async fn job(scope: &mut PlatformScope<'_>, id: JobId) -> Result<Option<Job>> {
    let row = sqlx::query(SELECT_JOB)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(crate::jobs::map).transpose()
}

/// Put a dead job back in the queue. False when it is not dead.
pub async fn retry_job(scope: &mut PlatformScope<'_>, id: JobId) -> Result<bool> {
    let row = sqlx::query(RETRY_JOB)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    row.col("looptake_admin_retry_job")
}

/// Cancel a pending job. False when it is not pending.
pub async fn cancel_job(scope: &mut PlatformScope<'_>, id: JobId, reason: &str) -> Result<bool> {
    let row = sqlx::query(CANCEL_JOB)
        .bind(id.as_uuid())
        .bind(reason)
        .fetch_one(scope.conn())
        .await?;
    row.col("looptake_admin_cancel_job")
}

/// Team audit rows across every team, newest first.
pub async fn audit(
    scope: &mut PlatformScope<'_>,
    team: Option<TeamId>,
    action: Option<&str>,
    limit: i64,
) -> Result<Vec<(TeamId, AuditEntry)>> {
    let rows = sqlx::query(LIST_AUDIT)
        .bind(team.map(TeamId::as_uuid))
        .bind(action)
        .bind(clamp(limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| Ok((row.id("team_id")?, crate::audit::map(row)?)))
        .collect()
}

/// Record an admin action in a platform transaction.
pub async fn record(scope: &mut PlatformScope<'_>, new: &NewAction) -> Result<()> {
    insert_action(scope.conn(), new).await
}

/// Record an admin action inside a team transaction, after the team writes are done.
///
/// Turns the platform setting on for the rest of the transaction, so call it last.
pub async fn record_in_team(scope: &mut TeamScope<'_>, new: &NewAction) -> Result<()> {
    sqlx::query(SET_LOCAL_SQL)
        .bind(PLATFORM_SETTING)
        .bind("on")
        .execute(scope.conn())
        .await?;
    insert_action(scope.conn(), new).await
}

async fn insert_action(conn: &mut sqlx::PgConnection, new: &NewAction) -> Result<()> {
    sqlx::query(INSERT_ACTION)
        .bind(new.id)
        .bind(new.actor_user_id.map(UserId::as_uuid))
        .bind(new.actor_key_id)
        .bind(&new.action)
        .bind(&new.target_type)
        .bind(&new.target_id)
        .bind(new.team_id.map(TeamId::as_uuid))
        .bind(&new.reason)
        .bind(&new.metadata)
        .execute(conn)
        .await?;
    Ok(())
}

/// Admin actions, newest first.
pub async fn actions(scope: &mut PlatformScope<'_>, limit: i64) -> Result<Vec<Action>> {
    let rows = sqlx::query(LIST_ACTIONS)
        .bind(clamp(limit))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_action).collect()
}

/// Every feature flag, by key.
pub async fn flags(scope: &mut PlatformScope<'_>) -> Result<Vec<Flag>> {
    let rows = sqlx::query(LIST_FLAGS).fetch_all(scope.conn()).await?;
    rows.iter().map(map_flag).collect()
}

/// Create or replace a flag.
pub async fn set_flag(
    scope: &mut PlatformScope<'_>,
    key: &str,
    value: &serde_json::Value,
    by: Option<UserId>,
) -> Result<Flag> {
    let row = sqlx::query(UPSERT_FLAG)
        .bind(key)
        .bind(value)
        .bind(by.map(UserId::as_uuid))
        .fetch_one(scope.conn())
        .await?;
    map_flag(&row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_term_cannot_widen_itself_with_wildcards() {
        assert_eq!(like_pattern("a%b_c"), "%a\\%b\\_c%");
        assert_eq!(like_pattern("x\\y"), "%x\\\\y%");
    }

    #[test]
    fn job_writes_go_through_the_definer_functions() {
        for sql in [RETRY_JOB, CANCEL_JOB] {
            assert!(sql.starts_with("select "), "{sql}");
        }
        let migration = include_str!("../migrations/0060_platform_admin.sql");
        assert!(migration.contains("and status = 'dead'"));
        assert!(migration.contains("and status = 'pending'"));
        assert!(
            migration
                .matches("if not looptake_platform_scope() then")
                .count()
                >= 2
        );
    }
}
