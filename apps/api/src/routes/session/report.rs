//! `/api/session/report/{token}`: read a shared analytics report with no account.
//!
//! The token is the credential, so this is in the `Auth` limiter group (throttled per IP). Minting
//! is in `/api/v1` because a report link grants a subset of `analytics:read`. A reader never sees
//! ids, unpublished text or the brand angle, and the period comes off the row, not the request.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{TeamId, WorkspaceId};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::Id;
use crate::routes::view;
use crate::state::AppState;

/// How many posts a shared report lists.
///
/// A top ten, not a data dump; the CSV has the whole table.
const TOP_POSTS: usize = 10;

/// What a token resolved to, once every refusal has passed.
struct Reader {
    team: TeamId,
    workspace: WorkspaceId,
    label: String,
    period_from: chrono::DateTime<chrono::Utc>,
    period_to: chrono::DateTime<chrono::Utc>,
    window_label: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// Turn a presented token into a tenant, or refuse.
///
/// Every failure answers the same [`ApiError::NotFound`], so a probe cannot learn that a report
/// exists.
async fn authenticate(state: &AppState, raw: &str) -> Result<Reader, ApiError> {
    let parsed = crate::review::parse(raw).map_err(|_| ApiError::NotFound)?;
    let now = state.clock.now();

    // The only call outside a team scope: it decides which tenant the request is about.
    let resolved = state
        .store
        .resolve_analytics_report(parsed.batch_id, now)
        .await?
        .ok_or(ApiError::NotFound)?;

    let secret = state
        .sealer
        .open(
            &resolved.secret,
            looptake_providers::SealPurpose::ReportToken,
        )
        .map_err(|_| {
            // A sealed value that will not open is a deployment-key problem; the caller still gets 404.
            tracing::error!(report = %resolved.id, "a shared report's secret could not be opened");
            ApiError::NotFound
        })?;

    crate::review::verify(&parsed, &secret, state.clock.as_ref()).map_err(|error| {
        tracing::info!(report = %resolved.id, %error, "refused a report token");
        ApiError::NotFound
    })?;

    Ok(Reader {
        team: resolved.team_id,
        workspace: resolved.workspace_id,
        label: resolved.recipient_label,
        period_from: resolved.period_from,
        period_to: resolved.period_to,
        window_label: resolved.window_label,
        expires_at: resolved.expires_at,
    })
}

/// `GET /api/session/report/{token}` — the numbers, and nothing else.
pub async fn show(
    State(state): State<AppState>,
    Id(token): Id<String>,
) -> Result<Response, ApiError> {
    let reader = authenticate(&state, &token).await?;

    // Only the workspace name goes out, never its id.
    let workspace = state.store.workspace(reader.team, reader.workspace).await?;

    let totals = state
        .store
        .totals(
            reader.team,
            reader.workspace,
            None,
            reader.period_from,
            reader.period_to,
        )
        .await?;
    let by_platform = state
        .store
        .totals_by_platform(
            reader.team,
            reader.workspace,
            reader.period_from,
            reader.period_to,
        )
        .await?;

    // The same paged read as the dashboard, including the `status = 'posted'` filter that keeps
    // draft captions out.
    let page = state
        .store
        .performance(
            reader.team,
            reader.workspace,
            crate::store::PerformanceQuery {
                network: None,
                from: Some(reader.period_from),
                to: Some(reader.period_to),
                sort: looptake_db::analytics::PostSort::Views,
                order: looptake_db::analytics::SortOrder::Descending,
            },
            looptake_db::Page::of(u32::try_from(TOP_POSTS).unwrap_or(u32::MAX)),
        )
        .await?;

    Ok(ok(serde_json::json!({
        "branding": crate::mail::public_branding(&state, reader.team).await,
        "workspace": workspace.name,
        "sharedWith": reader.label,
        "window": reader.window_label,
        // The closed interval, as minting and `GET /analytics/overview` state it. `period_from` is the
        // excluded end of a `(from, to]` bound.
        "periodStart": view::stamp_micros(looptake_db::analytics::first_instant(reader.period_from)),
        "periodEnd": view::stamp_micros(reader.period_to),
        "expiresAt": view::stamp(reader.expires_at),
        // No follower figure is recorded per post, so this is zero, as in `GET /analytics/overview`.
        "totals": view::totals(&totals, 0),
        "byPlatform": by_platform.iter().map(|row| serde_json::json!({
            "platform": row.network,
            "views": row.totals.views,
            "likes": row.totals.likes,
            "comments": row.totals.comments,
            "shares": row.totals.shares,
            "saves": row.totals.saves,
        })).collect::<Vec<_>>(),
        "topPosts": page.items.iter().map(|row| serde_json::json!({
            "platform": row.network,
            "publishedAt": row.published_at.map(view::stamp),
            // Published by the customer, so already public. No `postId`: see the module docs.
            "caption": row.caption,
            "views": row.views,
            "likes": row.likes,
            "comments": row.comments,
            "shares": row.shares,
            "saves": row.saves,
        })).collect::<Vec<_>>(),
    })))
}

#[cfg(test)]
mod tests {
    use looptake_core::Clock as _;

    use crate::testing::Harness;

    /// Mint a report and return the token out of its URL, with what minting said about it.
    ///
    /// The mint response is the independent statement of the period, so tests compare against it.
    async fn mint(harness: &Harness, body: serde_json::Value) -> (String, serde_json::Value) {
        let minted = harness.post("/api/v1/analytics/reports", body).await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        let data = minted.data();
        let url = data["url"].as_str().expect("a url").to_owned();
        (url.rsplit('/').next().expect("a token").to_owned(), data)
    }

    #[tokio::test]
    async fn a_stranger_with_the_link_sees_the_numbers_and_no_ids() {
        // The whole feature, end to end: no cookie, no key, one signed token in the path.
        let harness = Harness::new().await;
        let (token, _) = mint(
            &harness,
            serde_json::json!({ "recipientLabel": "Dana at Acme", "window": "28d" }),
        )
        .await;

        let page = harness
            .get_raw_json(&format!("/api/session/report/{token}"))
            .await;
        assert_eq!(page.status, 200, "{}", page.body());
        let data = page.data();
        assert_eq!(data["sharedWith"], serde_json::json!("Dana at Acme"));
        assert_eq!(data["window"], serde_json::json!("28d"));
        assert_eq!(data["totals"]["views"], serde_json::json!(4820));
        assert_eq!(data["byPlatform"].as_array().expect("an array").len(), 1);

        let top = data["topPosts"].as_array().expect("an array");
        assert_eq!(top[0]["views"], serde_json::json!(4820));
        assert_eq!(
            top[0]["caption"],
            serde_json::json!("The maths nobody runs before they run out.")
        );

        // No ids or internal notes.
        let body = page.body().to_string();
        assert!(!body.contains("postId"), "{body}");
        assert!(!body.contains("workspaceId"), "{body}");
        assert!(!body.contains("angle"), "{body}");
        assert!(!body.contains(&harness.workspace.to_string()), "{body}");
        assert!(!body.contains(&harness.team.to_string()), "{body}");
    }

    #[tokio::test]
    async fn a_tampered_or_revoked_token_is_the_same_404_as_an_unknown_one() {
        // Every refusal collapses to one answer.
        let harness = Harness::new().await;
        let (token, _) = mint(
            &harness,
            serde_json::json!({ "recipientLabel": "Dana", "window": "7d" }),
        )
        .await;

        let mut parts = token.split('.');
        let id = parts.next().expect("an id").to_owned();
        let expiry = parts.next().expect("an expiry").to_owned();
        let mac = parts.next().expect("a mac").to_owned();

        for spoiled in [
            format!("{id}.{expiry}.{}", "0".repeat(mac.len())),
            // The expiry pushed out, which the signature covers.
            format!("{id}.9999999999.{mac}"),
            // A different report under this report's signature.
            format!("{}.{expiry}.{mac}", uuid::Uuid::nil()),
            "not-a-token".to_owned(),
        ] {
            let response = harness
                .get_raw_json(&format!("/api/session/report/{spoiled}"))
                .await;
            assert_eq!(response.status, 404, "{spoiled} was accepted");
        }

        // And revoking kills the honest one, because it clears the secret it was signed with.
        let uuid = id.parse::<uuid::Uuid>().expect("the id is a uuid");
        assert!(
            harness
                .store
                .analytics_report_secret(uuid)
                .is_some_and(|secret| !secret.is_empty()),
            "the report was minted without a stored secret"
        );

        let killed = harness
            .delete(&format!("/api/v1/analytics/reports/{id}"))
            .await;
        assert_eq!(killed.status, 200, "{}", killed.body());
        assert!(killed.data()["revokedAt"].is_string());
        // Revocation clears the signing secret, so a token fails even without the `revoked_at` check.
        assert_eq!(
            harness.store.analytics_report_secret(uuid).as_deref(),
            Some(&[][..]),
            "revoking left the signing secret in place"
        );

        let after = harness
            .get_raw_json(&format!("/api/session/report/{token}"))
            .await;
        assert_eq!(after.status, 404, "a revoked report still resolved");
    }

    #[tokio::test]
    async fn a_report_link_shows_one_workspace_and_never_the_other() {
        // The token cannot reach another workspace in the same team: the id comes off the row.
        let harness = Harness::new().await;
        let other = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Second brand", "websiteUrl": "https://second.example" }),
            )
            .await;
        assert_eq!(other.status, 201, "{}", other.body());
        let other_id = other.data()["id"].as_str().expect("an id").to_owned();

        let (token, _) = mint(
            &harness,
            serde_json::json!({
                "recipientLabel": "Dana",
                "window": "28d",
                "workspaceId": other_id,
            }),
        )
        .await;

        let page = harness
            .get_raw_json(&format!("/api/session/report/{token}"))
            .await;
        assert_eq!(page.status, 200, "{}", page.body());
        assert_eq!(page.data()["workspace"], serde_json::json!("Second brand"));
        assert_eq!(page.data()["totals"]["views"], serde_json::json!(0));
        assert_eq!(
            page.data()["topPosts"].as_array().map(Vec::len),
            Some(0),
            "{}",
            page.body()
        );
    }

    #[tokio::test]
    async fn the_period_is_frozen_at_mint_and_does_not_follow_the_clock() {
        // The period is frozen at mint (`0037` stores two instants, not a window name).
        let harness = Harness::new().await;
        let (token, minted) = mint(
            &harness,
            serde_json::json!({ "recipientLabel": "Dana", "window": "7d" }),
        )
        .await;
        // Compare against the minted period, so a reader that recomputes the window fails.
        let start = minted["periodStart"].clone();
        let end = minted["periodEnd"].clone();
        assert!(start.is_string() && end.is_string(), "{minted}");

        let before = harness
            .get_raw_json(&format!("/api/session/report/{token}"))
            .await;
        assert_eq!(before.status, 200, "{}", before.body());
        assert_eq!(before.data()["periodStart"], start, "{}", before.body());
        assert_eq!(before.data()["periodEnd"], end, "{}", before.body());
        assert_eq!(before.data()["totals"]["views"], serde_json::json!(4820));

        // Three days later a rolling window would have dropped the post; the frozen period keeps it.
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(3));

        let after = harness
            .get_raw_json(&format!("/api/session/report/{token}"))
            .await;
        assert_eq!(after.status, 200, "{}", after.body());
        assert_eq!(after.data()["periodStart"], start, "the period moved");
        assert_eq!(after.data()["periodEnd"], end, "the period moved");
        assert_eq!(
            after.data()["totals"]["views"],
            serde_json::json!(4820),
            "the answer moved with the clock"
        );
    }
}
