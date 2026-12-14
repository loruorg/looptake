//! `/api/admin`: the platform operator surface.
//!
//! Every route takes [`PlatformAdmin`]: a signed-in platform admin, or a key with the `admin`
//! scope minted by one. Every write records an admin audit row in the same transaction.

use axum::Router;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post, put};
use looptake_core::{JobId, TeamId, UserId};
use looptake_db::admin::{Action, Flag, NewAction, TeamSummary};
use looptake_db::enums::JobStatus;
use serde_json::{Value, json};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, Id, PlatformAdmin, Query};
use crate::ratelimit::Group;
use crate::routes::{common, view};
use crate::state::AppState;

const DEFAULT_LIMIT: i64 = 50;
const MAX_REASON: usize = 500;
const MAX_TERM: usize = 200;
/// An admin plan override is capped so a typo cannot hand out a fortune.
/// The largest budget an admin may set, in USD a period.
const MAX_BUDGET_USD: f64 = 1_000_000.0;
/// How many ledger rows the team detail shows.
const USAGE_ROWS: i64 = 20;

/// Assemble `/api/admin`.
pub fn router(state: &AppState) -> Router<AppState> {
    let routes = Router::new()
        .route("/me", get(me))
        .route("/overview", get(overview))
        .route("/users", get(users))
        .route("/users/{id}", get(user))
        .route("/users/{id}/disable", post(disable_user))
        .route("/users/{id}/enable", post(enable_user))
        .route("/users/{id}/revoke-sessions", post(revoke_sessions))
        .route("/teams", get(teams))
        .route("/teams/{id}", get(team))
        .route("/teams/{id}/plan", put(set_plan))
        .route("/jobs", get(jobs))
        .route("/jobs/{id}/retry", post(retry_job))
        .route("/jobs/{id}/cancel", post(cancel_job))
        .route("/audit", get(audit))
        .route("/actions", get(actions))
        .route("/flags", get(flags))
        .route("/flags/{key}", put(set_flag))
        .route("/signup", get(signup).put(set_signup));
    crate::routes::limited(routes, state, Group::Default)
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reason {
    pub reason: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanBody {
    /// A plan id, or `free` to remove a grant.
    pub plan: Option<String>,
    pub seats: Option<u32>,
    /// When the grant ends. Required for every plan but `free`.
    pub until: Option<chrono::DateTime<chrono::Utc>>,
    /// Enterprise's budget, in USD a period; optional on the other plans.
    pub budget_usd: Option<f64>,
    /// Enterprise's parallel jobs; optional on the other plans.
    pub parallel_jobs: Option<u32>,
    pub reason: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JobQuery {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub team_id: Option<TeamId>,
    pub limit: Option<i64>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditQuery {
    pub team_id: Option<TeamId>,
    pub action: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limit {
    pub limit: Option<i64>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetFlag {
    pub value: Option<Value>,
    pub reason: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetSignup {
    pub who: Option<String>,
    #[serde(default)]
    pub domains: Vec<String>,
}

fn reason(raw: Option<&str>) -> Result<String, ApiError> {
    common::required_text(
        raw,
        MAX_REASON,
        "`reason` is required. Say why, for the audit log.",
        "`reason` is too long.",
    )
}

fn term(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(text) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > MAX_TERM {
        return Err(ApiError::Invalid("`q` is too long."));
    }
    Ok(Some(text.to_owned()))
}

/// The audit row for one admin write.
fn action(
    state: &AppState,
    admin: &PlatformAdmin,
    name: &str,
    target: (&str, String),
    team: Option<TeamId>,
    reason: &str,
    metadata: Value,
) -> NewAction {
    NewAction {
        id: looptake_core::uuid_v4(state.entropy.as_ref()),
        actor_user_id: Some(admin.user),
        actor_key_id: admin.key.map(looptake_core::ApiKeyId::as_uuid),
        action: name.to_owned(),
        target_type: target.0.to_owned(),
        target_id: target.1,
        team_id: team,
        reason: reason.to_owned(),
        metadata,
    }
}

fn user_view(row: &looptake_db::users::User) -> Value {
    json!({
        "id": row.id,
        "email": row.email,
        "displayName": row.display_name,
        "platformAdmin": row.is_platform_admin,
        "disabledAt": row.disabled_at.map(view::stamp),
        "deletedAt": row.deleted_at.map(view::stamp),
        "createdAt": view::stamp(row.created_at),
        "lastLoginAt": row.last_login_at.map(view::stamp),
    })
}

fn team_view(row: &TeamSummary) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "slug": row.slug,
        "plan": row.plan,
        "usageMicros": row.usage_micros,
        "members": row.members,
        "subscriptionStatus": row.subscription_status,
        "createdAt": view::stamp(row.created_at),
    })
}

fn usage_view(row: &looptake_db::usage::UsageEntry) -> Value {
    json!({
        "id": row.id,
        "type": row.entry_type.as_str(),
        "lane": row.lane.as_str(),
        "model": row.model,
        "micros": row.micros,
        "note": row.note,
        "createdAt": view::stamp(row.created_at),
    })
}

fn job_view(row: &looptake_db::jobs::Job) -> Value {
    json!({
        "id": row.id,
        "teamId": row.team_id,
        "kind": row.kind,
        "status": row.status.as_str(),
        "attempts": row.attempts,
        "maxAttempts": row.max_attempts,
        "lastError": row.last_error,
        "runAt": view::stamp(row.run_at),
        "createdAt": view::stamp(row.created_at),
        "finishedAt": row.finished_at.map(view::stamp),
    })
}

fn action_view(row: &Action) -> Value {
    json!({
        "id": row.id,
        "actorUserId": row.actor_user_id,
        "actorEmail": row.actor_email,
        "actorKeyId": row.actor_key_id,
        "action": row.action,
        "targetType": row.target_type,
        "targetId": row.target_id,
        "teamId": row.team_id,
        "reason": row.reason,
        "metadata": row.metadata,
        "createdAt": view::stamp(row.created_at),
    })
}

fn flag_view(row: &Flag) -> Value {
    json!({
        "key": row.key,
        "value": row.value,
        "updatedBy": row.updated_by,
        "updatedAt": view::stamp(row.updated_at),
    })
}

/// `GET /me`: whether this credential is a platform admin, and who.
pub async fn me(State(state): State<AppState>, admin: PlatformAdmin) -> Result<Response, ApiError> {
    let user = state
        .store
        .find_user(admin.user)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(ok(json!({
        "admin": true,
        "user": user_view(&user),
        "viaKey": admin.key.is_some(),
    })))
}

/// `GET /overview`.
pub async fn overview(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
) -> Result<Response, ApiError> {
    let since = state.clock.now() - chrono::Duration::hours(24);
    let row = state.store.admin_overview(since).await?;
    Ok(ok(json!({
        "users": {
            "total": row.users_total,
            "admins": row.users_admins,
            "disabled": row.users_disabled,
            "newLast24h": row.users_new,
        },
        "teams": { "total": row.teams_total },
        "subscriptions": { "active": row.subscriptions_active },
        "usage": { "micros24h": row.usage_micros },
        "jobs": {
            "pending": row.jobs_pending,
            "running": row.jobs_running,
            "dead": row.jobs_dead,
        },
        "generations": { "last24h": row.generations_recent },
    })))
}

/// `GET /users?q=&limit=`.
pub async fn users(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Query(query): Query<Search>,
) -> Result<Response, ApiError> {
    let term = term(query.q.as_deref())?;
    let rows = state
        .store
        .admin_users(term.as_deref(), query.limit.unwrap_or(DEFAULT_LIMIT))
        .await?;
    Ok(ok(
        json!({ "users": rows.iter().map(user_view).collect::<Vec<_>>() }),
    ))
}

/// `GET /users/{id}`.
pub async fn user(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Id(id): Id<UserId>,
) -> Result<Response, ApiError> {
    let row = state
        .store
        .admin_user(id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let teams = state.store.admin_user_teams(id).await?;
    let live = state
        .store
        .admin_live_sessions(id, state.clock.now())
        .await?;
    Ok(ok(json!({
        "user": user_view(&row),
        "teams": teams.iter().map(|team| json!({
            "id": team.team_id,
            "name": team.name,
            "role": team.role.as_str(),
        })).collect::<Vec<_>>(),
        "liveSessions": live,
    })))
}

async fn set_disabled(
    state: &AppState,
    admin: &PlatformAdmin,
    id: UserId,
    body: &Reason,
    disable: bool,
) -> Result<Response, ApiError> {
    let reason = reason(body.reason.as_deref())?;
    if disable && id == admin.user {
        return Err(ApiError::Conflict("You cannot disable your own account."));
    }
    let name = if disable {
        "user.disable"
    } else {
        "user.enable"
    };
    let record = action(
        state,
        admin,
        name,
        ("user", id.to_string()),
        None,
        &reason,
        json!({}),
    );
    let at = disable.then(|| state.clock.now());
    if !state.store.admin_set_disabled(id, at, &record).await? {
        return Err(ApiError::NotFound);
    }
    if disable {
        // A disabled user's sessions stop at the next request anyway; revoke them so the
        // sessions screen agrees.
        let revoke = action(
            state,
            admin,
            "user.revoke_sessions",
            ("user", id.to_string()),
            None,
            &reason,
            json!({ "cause": "disable" }),
        );
        state
            .store
            .admin_revoke_sessions(id, state.clock.now(), &revoke)
            .await?;
    }
    let row = state
        .store
        .admin_user(id)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(ok(json!({ "user": user_view(&row) })))
}

/// `POST /users/{id}/disable`.
pub async fn disable_user(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<UserId>,
    Body(body): Body<Reason>,
) -> Result<Response, ApiError> {
    set_disabled(&state, &admin, id, &body, true).await
}

/// `POST /users/{id}/enable`.
pub async fn enable_user(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<UserId>,
    Body(body): Body<Reason>,
) -> Result<Response, ApiError> {
    set_disabled(&state, &admin, id, &body, false).await
}

/// `POST /users/{id}/revoke-sessions`.
pub async fn revoke_sessions(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<UserId>,
    Body(body): Body<Reason>,
) -> Result<Response, ApiError> {
    let reason = reason(body.reason.as_deref())?;
    state
        .store
        .admin_user(id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let record = action(
        &state,
        &admin,
        "user.revoke_sessions",
        ("user", id.to_string()),
        None,
        &reason,
        json!({}),
    );
    let revoked = state
        .store
        .admin_revoke_sessions(id, state.clock.now(), &record)
        .await?;
    Ok(ok(json!({ "revoked": revoked })))
}

/// `GET /teams?q=&limit=`.
pub async fn teams(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Query(query): Query<Search>,
) -> Result<Response, ApiError> {
    let term = term(query.q.as_deref())?;
    let rows = state
        .store
        .admin_teams(term.as_deref(), query.limit.unwrap_or(DEFAULT_LIMIT))
        .await?;
    Ok(ok(
        json!({ "teams": rows.iter().map(team_view).collect::<Vec<_>>() }),
    ))
}

/// `GET /teams/{id}`.
pub async fn team(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Id(id): Id<TeamId>,
) -> Result<Response, ApiError> {
    let row = state
        .store
        .admin_team(id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let members = state.store.admin_team_members(id).await?;
    let usage = state.store.admin_team_usage(id, USAGE_ROWS).await?;
    Ok(ok(json!({
        "team": team_view(&row),
        "members": members.iter().map(|member| json!({
            "userId": member.user_id,
            "email": member.email,
            "role": member.role.as_str(),
        })).collect::<Vec<_>>(),
        "usage": usage.iter().map(usage_view).collect::<Vec<_>>(),
    })))
}

/// `PUT /teams/{id}/plan`: give a team a plan by hand until a date (Enterprise, support), or
/// `free` to remove the grant. Refused while the team has a live Stripe subscription.
pub async fn set_plan(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<TeamId>,
    Body(body): Body<PlanBody>,
) -> Result<Response, ApiError> {
    let reason = reason(body.reason.as_deref())?;
    let plan: looptake_core::PlanId = body
        .plan
        .as_deref()
        .and_then(|raw| raw.parse().ok())
        .ok_or(ApiError::Invalid("`plan` must be a plan id, or `free`."))?;
    let grant = if plan == looptake_core::PlanId::Free {
        None
    } else {
        let seats = body.seats.unwrap_or_else(|| plan.plan().seat_range().0);
        if !plan.plan().allows_seats(seats) {
            return Err(ApiError::Invalid(
                "`seats` is outside what this plan takes.",
            ));
        }
        let until = body
            .until
            .filter(|until| *until > state.clock.now())
            .ok_or(ApiError::Invalid("`until` must be a future instant."))?;
        let budget_override = match body.budget_usd {
            Some(usd) if usd.is_finite() && (0.0..=MAX_BUDGET_USD).contains(&usd) => {
                Some(looptake_core::micros_for_usd(usd))
            }
            Some(_) => return Err(ApiError::Invalid("`budgetUsd` must be from 0 to 1000000.")),
            None => None,
        };
        if plan == looptake_core::PlanId::Enterprise
            && (budget_override.is_none() || body.parallel_jobs.is_none())
        {
            return Err(ApiError::Invalid(
                "Enterprise needs `budgetUsd` and `parallelJobs`.",
            ));
        }
        Some(looptake_db::subscriptions::Grant {
            plan,
            seats,
            until,
            budget_override,
            parallel_jobs_override: body.parallel_jobs.filter(|jobs| *jobs >= 1),
            note: reason.clone(),
        })
    };
    state
        .store
        .admin_team(id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let record = action(
        &state,
        &admin,
        "team.plan.set",
        ("team", id.to_string()),
        Some(id),
        &reason,
        json!({ "plan": plan.as_str(), "seats": body.seats, "until": body.until,
                "budgetUsd": body.budget_usd, "parallelJobs": body.parallel_jobs }),
    );
    match state
        .store
        .admin_set_plan(id, grant.as_ref(), &record)
        .await
    {
        Ok(()) => {}
        Err(looptake_db::DbError::Conflict { constraint })
            if constraint == looptake_db::subscriptions::STRIPE_LIVE =>
        {
            return Err(ApiError::Conflict(
                "The team pays through Stripe. Change its plan in Stripe, not here.",
            ));
        }
        Err(other) => return Err(other.into()),
    }
    let allowance = crate::routes::common::allowance(&state, id).await?;
    Ok(ok(json!({
        "plan": allowance.plan().map(looptake_core::PlanId::as_str),
        "seats": allowance.seats(),
        "parallelJobs": allowance.parallel_jobs(),
    })))
}

/// `GET /jobs?status=&kind=&teamId=&limit=`.
pub async fn jobs(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Query(query): Query<JobQuery>,
) -> Result<Response, ApiError> {
    let status = query
        .status
        .as_deref()
        .map(|raw| {
            raw.parse::<JobStatus>().map_err(|_| {
                ApiError::Invalid("`status` must be pending, running, succeeded or dead.")
            })
        })
        .transpose()?;
    let kind = term(query.kind.as_deref())?;
    let rows = state
        .store
        .admin_jobs(&looptake_db::admin::JobFilter {
            status: status.map(|status| status.as_str().to_owned()),
            kind,
            team: query.team_id,
            limit: query.limit.unwrap_or(DEFAULT_LIMIT),
        })
        .await?;
    Ok(ok(
        json!({ "jobs": rows.iter().map(job_view).collect::<Vec<_>>() }),
    ))
}

/// `POST /jobs/{id}/retry`: a dead job back to pending.
pub async fn retry_job(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<JobId>,
    Body(body): Body<Reason>,
) -> Result<Response, ApiError> {
    let reason = reason(body.reason.as_deref())?;
    let job = state.store.admin_job(id).await?.ok_or(ApiError::NotFound)?;
    let record = action(
        &state,
        &admin,
        "job.retry",
        ("job", id.to_string()),
        job.team_id,
        &reason,
        json!({ "kind": job.kind }),
    );
    if !state.store.admin_retry_job(id, &record).await? {
        return Err(ApiError::Conflict("Only a dead job can be retried."));
    }
    let job = state.store.admin_job(id).await?.ok_or(ApiError::NotFound)?;
    Ok(ok(json!({ "job": job_view(&job) })))
}

/// `POST /jobs/{id}/cancel`: a pending job to dead.
pub async fn cancel_job(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Id(id): Id<JobId>,
    Body(body): Body<Reason>,
) -> Result<Response, ApiError> {
    let reason = reason(body.reason.as_deref())?;
    let job = state.store.admin_job(id).await?.ok_or(ApiError::NotFound)?;
    let record = action(
        &state,
        &admin,
        "job.cancel",
        ("job", id.to_string()),
        job.team_id,
        &reason,
        json!({ "kind": job.kind }),
    );
    if !state.store.admin_cancel_job(id, &reason, &record).await? {
        return Err(ApiError::Conflict("Only a pending job can be cancelled."));
    }
    let job = state.store.admin_job(id).await?.ok_or(ApiError::NotFound)?;
    Ok(ok(json!({ "job": job_view(&job) })))
}

/// `GET /audit?teamId=&action=&limit=`: team audit rows across every team.
pub async fn audit(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Query(query): Query<AuditQuery>,
) -> Result<Response, ApiError> {
    let action = term(query.action.as_deref())?;
    let rows = state
        .store
        .admin_audit(
            query.team_id,
            action.as_deref(),
            query.limit.unwrap_or(DEFAULT_LIMIT),
        )
        .await?;
    Ok(ok(json!({
        "entries": rows.iter().map(|(team, entry)| json!({
            "id": entry.id,
            "teamId": team,
            "actorType": entry.actor_type.as_str(),
            "actorId": entry.actor_id,
            "actorLabel": entry.actor_label,
            "action": entry.action,
            "targetType": entry.target_type,
            "targetId": entry.target_id,
            "metadata": entry.metadata,
            "createdAt": view::stamp(entry.created_at),
        })).collect::<Vec<_>>(),
    })))
}

/// `GET /actions?limit=`: what platform admins did.
pub async fn actions(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
    Query(query): Query<Limit>,
) -> Result<Response, ApiError> {
    let rows = state
        .store
        .admin_actions(query.limit.unwrap_or(DEFAULT_LIMIT))
        .await?;
    Ok(ok(
        json!({ "entries": rows.iter().map(action_view).collect::<Vec<_>>() }),
    ))
}

/// `GET /flags`.
pub async fn flags(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
) -> Result<Response, ApiError> {
    let rows = state.store.admin_flags().await?;
    Ok(ok(
        json!({ "flags": rows.iter().map(flag_view).collect::<Vec<_>>() }),
    ))
}

/// Whether `key` is a flag name: lowercase letters, digits, `_`, `.`, `-`, up to 64.
fn is_flag_key(key: &str) -> bool {
    let mut chars = key.chars();
    key.len() <= 64
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c))
}

/// `PUT /flags/{key}`.
pub async fn set_flag(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Path(key): Path<String>,
    Body(body): Body<SetFlag>,
) -> Result<Response, ApiError> {
    if !is_flag_key(&key) {
        return Err(ApiError::Invalid(
            "A flag key is lowercase letters, digits, `_`, `.` or `-`, up to 64 characters.",
        ));
    }
    let reason = reason(body.reason.as_deref())?;
    let value = body
        .value
        .ok_or(ApiError::Invalid("`value` is required. Any JSON value."))?;
    let record = action(
        &state,
        &admin,
        "flag.set",
        ("flag", key.clone()),
        None,
        &reason,
        json!({ "value": value }),
    );
    let flag = state
        .store
        .admin_set_flag(&key, &value, Some(admin.user), &record)
        .await?;
    Ok(ok(json!({ "flag": flag_view(&flag) })))
}

/// `GET /signup`: who can sign up without an invite.
pub async fn signup(
    State(state): State<AppState>,
    _admin: PlatformAdmin,
) -> Result<Response, ApiError> {
    Ok(ok(crate::signup::current(&state).await?.to_json()))
}

/// `PUT /signup`: change who can sign up. Audited like any flag.
pub async fn set_signup(
    State(state): State<AppState>,
    admin: PlatformAdmin,
    Body(body): Body<SetSignup>,
) -> Result<Response, ApiError> {
    let policy =
        crate::signup::SignupPolicy::parse(body.who.as_deref().unwrap_or_default(), &body.domains)
            .map_err(ApiError::Invalid)?;
    let value = policy.to_json();
    let record = action(
        &state,
        &admin,
        "flag.set",
        ("flag", crate::signup::FLAG.to_owned()),
        None,
        "Changed who can sign up.",
        json!({ "value": value }),
    );
    state
        .store
        .admin_set_flag(crate::signup::FLAG, &value, Some(admin.user), &record)
        .await?;
    Ok(ok(value))
}

#[cfg(test)]
mod tests {
    use super::is_flag_key;
    use crate::store::{AdminStore as _, IdentityStore as _, InsightStore as _};
    use crate::testing::Harness;
    use serde_json::json;

    #[test]
    fn flag_keys_are_narrow() {
        assert!(is_flag_key("hosted-mcp"));
        assert!(is_flag_key("render.v2_beta"));
        assert!(!is_flag_key("Upper"));
        assert!(!is_flag_key("-lead"));
        assert!(!is_flag_key(""));
        assert!(!is_flag_key(&"a".repeat(65)));
    }

    async fn admin_harness() -> Harness {
        let harness = Harness::new().await;
        assert!(
            harness
                .store
                .set_platform_admin(harness.user, true)
                .await
                .expect("grant")
        );
        harness
    }

    /// Mint a key through the real endpoint, as the harness owner.
    async fn mint(harness: &Harness, scopes: &[&str]) -> crate::testing::Reply {
        harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                json!({ "password": harness.password.clone(), "name": "ops", "scopes": scopes }),
            )
            .await
    }

    #[tokio::test]
    async fn a_non_admin_is_refused_everywhere() {
        let harness = Harness::new().await;
        for path in [
            "/api/admin/overview",
            "/api/admin/users",
            "/api/admin/flags",
        ] {
            let by_session = harness.get_as_session(&harness.session, path).await;
            assert_eq!(by_session.status, 403, "{path}: {}", by_session.body());
            let by_key = harness.get(path).await;
            assert_eq!(by_key.status, 403, "{path}: {}", by_key.body());
            let anonymous = harness.request("GET", path, None).await;
            assert_eq!(anonymous.status, 401, "{path}");
        }
        let write = harness
            .put_as_session(
                &harness.session,
                &format!("/api/admin/teams/{}/plan", harness.team),
                json!({ "plan": "free", "reason": "goodwill" }),
            )
            .await;
        assert_eq!(write.status, 403);
        assert_eq!(
            harness.store.admin_actions(10).await.expect("read").len(),
            0
        );
    }

    #[tokio::test]
    async fn an_admin_reads_the_overview() {
        let harness = admin_harness().await;
        let reply = harness
            .get_as_session(&harness.session, "/api/admin/overview")
            .await;
        assert_eq!(reply.status, 200, "{}", reply.body());
        let data = reply.data();
        assert!(data["users"]["total"].as_i64().expect("users") >= 2);
        assert!(data["users"]["admins"].as_i64().expect("admins") >= 1);
        assert!(data["teams"]["total"].as_i64().expect("teams") >= 2);
    }

    #[tokio::test]
    async fn an_admin_sets_an_enterprise_plan_and_the_audit_says_so() {
        let harness = admin_harness().await;
        let path = format!("/api/admin/teams/{}/plan", harness.team);
        let until =
            looptake_core::Clock::now(harness.clock.as_ref()) + chrono::TimeDelta::days(365);

        let missing = harness
            .put_as_session(&harness.session, &path, json!({ "plan": "enterprise" }))
            .await;
        assert_eq!(missing.status, 400, "a reason is required");
        let no_terms = harness
            .put_as_session(
                &harness.session,
                &path,
                json!({ "plan": "enterprise", "until": until, "reason": "Contract 12" }),
            )
            .await;
        assert_eq!(no_terms.status, 400, "Enterprise needs its terms");

        let set = harness
            .put_as_session(
                &harness.session,
                &path,
                json!({ "plan": "enterprise", "seats": 40, "until": until, "budgetUsd": 2000,
                        "parallelJobs": 100, "reason": "Contract 12" }),
            )
            .await;
        assert_eq!(set.status, 200, "{}", set.text());
        assert_eq!(set.data()["plan"], "enterprise");
        assert_eq!(set.data()["parallelJobs"], 100);
        let allowance = harness.allowance().await;
        assert_eq!(allowance.budget(), Some(2_000_000_000));
        assert_eq!(allowance.seats(), Some(40));

        let removed = harness
            .put_as_session(
                &harness.session,
                &path,
                json!({ "plan": "free", "reason": "Ended" }),
            )
            .await;
        assert_eq!(removed.status, 200, "{}", removed.text());
        assert_eq!(removed.data()["plan"], "free");

        let actions = harness
            .get_as_session(&harness.session, "/api/admin/actions")
            .await;
        let entries = actions.data()["entries"]
            .as_array()
            .expect("entries")
            .clone();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .all(|entry| entry["action"] == "team.plan.set")
        );
    }

    #[tokio::test]
    async fn only_a_platform_admin_mints_an_admin_key_and_it_stops_with_them() {
        let harness = Harness::new().await;
        let refused = mint(&harness, &["admin"]).await;
        assert_eq!(refused.status, 403, "{}", refused.body());

        harness
            .store
            .set_platform_admin(harness.user, true)
            .await
            .expect("grant");
        let minted = mint(&harness, &["admin", "posts:read"]).await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        let scopes = minted.data()["scopes"].clone();
        assert!(scopes.as_array().expect("scopes").contains(&json!("admin")));
        let key = minted.data()["key"].as_str().expect("key").to_owned();

        assert_eq!(
            harness.get_as(&key, "/api/admin/overview").await.status,
            200
        );
        assert_eq!(harness.get_as(&key, "/api/v1/posts").await.status, 200);

        harness
            .store
            .set_platform_admin(harness.user, false)
            .await
            .expect("withdraw");
        assert_eq!(
            harness.get_as(&key, "/api/admin/overview").await.status,
            403
        );
    }

    #[tokio::test]
    async fn a_disabled_user_loses_their_session_and_cannot_sign_in() {
        let harness = admin_harness().await;
        let member = harness
            .store
            .find_user_by_email(&harness.member_email)
            .await
            .expect("lookup")
            .expect("the member");
        let session = harness.member_session();
        assert_eq!(
            harness
                .get_as_session(&session, "/api/session/account")
                .await
                .status,
            200
        );

        let disabled = harness
            .post_as_session(
                &harness.session,
                &format!("/api/admin/users/{}/disable", member.id),
                json!({ "reason": "Abuse report" }),
            )
            .await;
        assert_eq!(disabled.status, 200, "{}", disabled.body());
        assert!(disabled.data()["user"]["disabledAt"].is_string());
        assert_eq!(
            harness
                .get_as_session(&session, "/api/session/account")
                .await
                .status,
            401
        );

        let own = harness
            .post_as_session(
                &harness.session,
                &format!("/api/admin/users/{}/disable", harness.user),
                json!({ "reason": "oops" }),
            )
            .await;
        assert_eq!(own.status, 409);

        let enabled = harness
            .post_as_session(
                &harness.session,
                &format!("/api/admin/users/{}/enable", member.id),
                json!({ "reason": "Resolved" }),
            )
            .await;
        assert_eq!(enabled.status, 200);
        assert!(enabled.data()["user"]["disabledAt"].is_null());
    }

    #[tokio::test]
    async fn a_listed_email_becomes_an_admin_at_sign_up() {
        let harness = Harness::new().await;
        let reply = harness
            .post_anonymous(
                "/api/session/sign-up",
                json!({
                    "email": crate::testing::PLATFORM_ADMIN_EMAIL,
                    "password": "correct horse battery staple",
                }),
            )
            .await;
        assert_eq!(reply.status, 201, "{}", reply.body());
        let session = harness.session_token_from(&reply).expect("a session");
        let account = harness
            .get_as_session(&session, "/api/session/account")
            .await;
        assert_eq!(account.data()["platformAdmin"], true);
        assert_eq!(
            harness
                .get_as_session(&session, "/api/admin/overview")
                .await
                .status,
            200
        );

        let owner = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert_eq!(owner.data()["platformAdmin"], false);
    }

    #[tokio::test]
    async fn a_dead_job_is_retried_and_a_pending_one_cancelled() {
        let harness = admin_harness().await;
        let id = looptake_core::JobId::generate(harness.state.entropy.as_ref());
        harness
            .store
            .enqueue(
                harness.team,
                crate::jobs::usage_period_bootstrap(id, harness.team, None),
            )
            .await
            .expect("enqueue");

        let retry = format!("/api/admin/jobs/{id}/retry");
        let early = harness
            .post_as_session(&harness.session, &retry, json!({ "reason": "stuck" }))
            .await;
        assert_eq!(early.status, 409, "a pending job is not retried");

        assert!(harness.store.finish_job(
            id,
            looptake_db::enums::JobStatus::Dead,
            Some("provider down")
        ));
        let dead = harness
            .get_as_session(&harness.session, "/api/admin/jobs?status=dead")
            .await;
        assert_eq!(dead.status, 200);
        assert_eq!(dead.data()["jobs"][0]["id"], id.to_string());

        let retried = harness
            .post_as_session(
                &harness.session,
                &retry,
                json!({ "reason": "provider back" }),
            )
            .await;
        assert_eq!(retried.status, 200, "{}", retried.body());
        assert_eq!(retried.data()["job"]["status"], "pending");

        let cancelled = harness
            .post_as_session(
                &harness.session,
                &format!("/api/admin/jobs/{id}/cancel"),
                json!({ "reason": "customer asked" }),
            )
            .await;
        assert_eq!(cancelled.status, 200);
        assert_eq!(cancelled.data()["job"]["status"], "dead");

        let bad = harness
            .get_as_session(&harness.session, "/api/admin/jobs?status=lost")
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn flags_are_set_and_read() {
        let harness = admin_harness().await;
        let set = harness
            .put_as_session(
                &harness.session,
                "/api/admin/flags/hosted-mcp",
                json!({ "value": { "enabled": true }, "reason": "launch" }),
            )
            .await;
        assert_eq!(set.status, 200, "{}", set.body());
        let listed = harness
            .get_as_session(&harness.session, "/api/admin/flags")
            .await;
        assert_eq!(listed.data()["flags"][0]["key"], "hosted-mcp");
        assert_eq!(listed.data()["flags"][0]["value"]["enabled"], true);

        let bad = harness
            .put_as_session(
                &harness.session,
                "/api/admin/flags/Bad%20Key",
                json!({ "value": 1, "reason": "x" }),
            )
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn teams_and_users_are_searchable() {
        let harness = admin_harness().await;
        let users = harness
            .get_as_session(
                &harness.session,
                &format!("/api/admin/users?q={}", harness.email),
            )
            .await;
        assert_eq!(users.status, 200);
        assert_eq!(users.data()["users"][0]["email"], harness.email.as_str());

        let team = harness
            .get_as_session(
                &harness.session,
                &format!("/api/admin/teams/{}", harness.team),
            )
            .await;
        assert_eq!(team.status, 200, "{}", team.body());
        assert!(team.data()["members"].as_array().expect("members").len() >= 2);
        assert!(
            team.data()["team"]["plan"] == "ultra",
            "the team's plan: {}",
            team.body()
        );
    }
}
