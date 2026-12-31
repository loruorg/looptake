//! `GET /me`: introspect the credential.
//!
//! The only endpoint that requires no scope, so it works as a health check; the handler takes
//! [`Auth`], not [`Scoped`](crate::extract::Scoped). The key itself is never returned, only its
//! public id, name and scopes.

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::Auth;
use crate::routes::view;
use crate::state::AppState;
use axum::extract::State;
use axum::response::Response;
use looptake_db::quotas::QuotaMetric;

pub async fn show(State(state): State<AppState>, auth: Auth) -> Result<Response, ApiError> {
    let team = state.store.team(auth.team).await?;
    let (allowance, terms) = crate::routes::common::terms(&state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    let workspace = match auth.workspace_pin {
        // A pinned key reports its pinned workspace as the default: it is the only one it can reach.
        Some(pin) => Some(state.store.workspace(auth.team, pin).await?),
        None => state.store.default_workspace(auth.team).await?,
    };

    let limits = looptake_core::LIMITS;
    let quotas = usage_block(&state, auth.team, &limits).await?;
    let credential = match auth.key {
        // A key introspects as itself.
        Some(id) => {
            let keys = state.store.list_api_keys(auth.team).await?;
            keys.iter().find(|record| record.id == id).map(|record| {
                serde_json::json!({
                    "id": record.id,
                    "name": record.name,
                    "scopes": record.scopes.as_slice().iter().map(|scope| scope.as_str()).collect::<Vec<_>>(),
                    "createdAt": view::stamp(record.created_at),
                    "lastUsedAt": record.last_used_at.map(view::stamp),
                })
            })
        }
        // A session is not a key and must not be described as one.
        None => None,
    };

    Ok(ok(serde_json::json!({
        "team": {
            "id": team.id,
            "name": team.name,
            // False means that every paid call answers `email_unverified`.
            "emailVerified": crate::extract::has_verified_owner(&state, auth.team).await?,
        },
        // The plan and the period's usage, as `GET /usage` reports them.
        "usage": view::usage_summary(&allowance, &reading),
        "quotas": quotas,
        "defaultWorkspace": workspace.as_ref().map(|row| serde_json::json!({
            "id": row.id,
            "name": row.name,
            "websiteUrl": row.website_url,
        })),
        // Only the key's own scopes; a top-level `scopes` is not in the published shape.
        "key": credential,
    })))
}

/// What each usage quota stands at this period, and how much of it is left.
///
/// Every [`QuotaMetric::ALL`] entry appears, even with no `usage_counters` row. `remaining` comes
/// from [`Quota::remaining`] (`None` when unlimited) against [`QuotaMetric::ceiling`], the same
/// value [`crate::routes::common::consume`] checks.
async fn usage_block(
    state: &AppState,
    team: looptake_core::TeamId,
    limits: &looptake_core::Limits,
) -> Result<serde_json::Value, ApiError> {
    let period = crate::routes::common::period_start(state.clock.as_ref());
    let counters = state.store.quota_usage(team, period).await?;
    let rows = QuotaMetric::ALL
        .iter()
        .map(|metric| {
            let used = counters
                .iter()
                .find(|(name, _)| name == metric.as_str())
                .map_or(0, |(_, used)| *used);
            let used = u32::try_from(used).unwrap_or(0);
            let ceiling = metric.ceiling(limits);
            serde_json::json!({
                "metric": metric.as_str(),
                "used": used,
                // `null` on both when the line has no ceiling. See `Quota::remaining`.
                "limit": ceiling.limit(),
                "remaining": ceiling.remaining(used),
            })
        })
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "periodStart": period.to_string(),
        "metrics": rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::QuotaMetric;
    use crate::testing::Harness;

    #[tokio::test]
    async fn a_key_introspects_without_returning_itself() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/me").await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert!(data["team"].get("plan").is_none(), "plans are gone");
        assert_eq!(data["usage"]["plan"]["id"], serde_json::json!("ultra"));
        assert_eq!(data["usage"]["balance"]["used"], serde_json::json!(0));
        assert_eq!(
            data["defaultWorkspace"]["name"],
            serde_json::json!("Northwind")
        );
        assert!(data["key"]["scopes"].is_array());
        // The whole key must not appear anywhere in the body.
        let body = response.text();
        assert!(!body.contains(&harness.key), "the key was echoed back");
    }

    #[tokio::test]
    async fn a_key_of_an_unconfirmed_account_works_and_says_so() {
        // An agent signs up and mints a key alone. Paid work waits for the person's email link.
        let harness = Harness::new().await;
        let password = "correct horse battery staple";
        let signed_up = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": "agent-made@example.com", "password": password }),
            )
            .await;
        let session = harness.session_token_from(&signed_up).expect("a session");
        let made = harness
            .post_as_session(
                &session,
                "/api/session/api-keys",
                serde_json::json!({
                    "password": password,
                    "name": "Looptake CLI",
                    "scopes": ["generations:read", "generations:write"],
                }),
            )
            .await;
        assert_eq!(made.status, 201, "{}", made.body());
        let key = made.data()["key"].as_str().expect("a key").to_owned();

        let me = harness.get_as(&key, "/api/v1/me").await;
        assert_eq!(me.status, 200, "{}", me.body());
        assert_eq!(me.data()["team"]["emailVerified"], serde_json::json!(false));
        assert_eq!(me.data()["usage"]["plan"]["id"], serde_json::json!("free"));
        let refused = harness
            .post_as(
                &key,
                "/api/v1/videos",
                serde_json::json!({ "prompt": "Rain" }),
            )
            .await;
        assert_eq!(refused.error_type().as_deref(), Some("email_unverified"));

        let confirmed = harness.get("/api/v1/me").await;
        assert_eq!(
            confirmed.data()["team"]["emailVerified"],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn me_needs_no_scope_and_still_needs_a_credential() {
        let harness = Harness::new().await;
        // A key with no scopes at all can still introspect: that is what makes it a health check.
        let narrow = harness.mint_key(&[]);
        let response = harness.get_as(&narrow, "/api/v1/me").await;
        assert_eq!(response.status, 200);

        let anonymous = harness.request("GET", "/api/v1/me", None).await;
        assert_eq!(anonymous.status, 401);
    }

    #[tokio::test]
    async fn every_metered_counter_is_published_with_what_is_left_of_it() {
        // Each counter `common::consume` enforces must be readable before the 429.
        let harness = Harness::new().await;
        let period = harness.period();
        harness
            .store
            .set_usage(harness.team, period, QuotaMetric::TurboPosts, 9_991);
        harness
            .store
            .set_usage(harness.team, period, QuotaMetric::ContentPieces, 10_000);

        let usage = harness.get("/api/v1/me").await.data()["quotas"].clone();
        assert_eq!(usage["periodStart"], serde_json::json!("2026-08-01"));

        let metrics = usage["metrics"].as_array().expect("an array").clone();
        assert_eq!(
            metrics.len(),
            QuotaMetric::ALL.len(),
            "one row per metric, in `QuotaMetric::ALL` order: {metrics:?}"
        );
        let row = |name: &str| {
            metrics
                .iter()
                .find(|row| row["metric"] == serde_json::json!(name))
                .unwrap_or_else(|| panic!("{name} is missing from {metrics:?}"))
                .clone()
        };

        // `LIMITS`: 10,000 Turbo posts, 10,000 content pieces, 500 automations a month.
        assert_eq!(row("turbo_posts")["used"], serde_json::json!(9_991));
        assert_eq!(row("turbo_posts")["limit"], serde_json::json!(10_000));
        assert_eq!(row("turbo_posts")["remaining"], serde_json::json!(9));

        // Exactly at the ceiling: nothing left, and `remaining` must not go negative or wrap.
        assert_eq!(row("content_pieces")["used"], serde_json::json!(10_000));
        assert_eq!(row("content_pieces")["remaining"], serde_json::json!(0));

        // A counter with no `usage_counters` row must still appear.
        assert_eq!(row("automations")["used"], serde_json::json!(0));
        assert_eq!(row("automations")["limit"], serde_json::json!(500));
        assert_eq!(row("automations")["remaining"], serde_json::json!(500));

        // The generations ceiling is the wider of Turbo and content pieces: that is what
        // `POST /generations` is checked against.
        assert_eq!(row("generations")["limit"], serde_json::json!(10_000));
    }
}
