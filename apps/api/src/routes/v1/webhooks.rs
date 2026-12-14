//! `/webhooks`: events pushed to a URL you own.
//!
//! `webhooks:write` covers listing, creating, editing and deleting; there is no read scope.
//! The signing secret appears only in the create response. It is sealed at rest and only the
//! worker opens it, to sign deliveries. The listing exists for delivery history: the last
//! [`RECENT_DELIVERIES`] outcomes with their attempts, plus failure and disablement state.

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

/// The events we emit. A subscription to any other event would never receive a delivery.
pub const EVENTS: &[&str] = &[
    "post.published",
    "post.failed",
    "content.ready",
    "usage.threshold",
    "lab.item.finished",
];

/// Bytes of entropy in a signing secret. 32, base64url, prefixed so it is recognisable in a log.
const SECRET_BYTES: usize = 32;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `PATCH /webhooks/{id}` — the three things a subscription can be corrected to.
///
/// No `workspaceId`: the delivery history belongs to one workspace, so moving an endpoint is a new
/// subscription.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
    pub active: Option<bool>,
}

/// How many delivery outcomes each endpoint carries in a listing.
///
/// Bounded so the response size does not grow with a customer's traffic.
pub const RECENT_DELIVERIES: i64 = 5;

/// Whether this credential may see and act on a subscription scoped to `workspace`.
///
/// A key pinned to one workspace sees only subscriptions scoped to that workspace. A team-wide
/// subscription (`workspace_id` null) receives every workspace's events, so it is outside the pin.
fn within_pin(auth: &crate::extract::Auth, workspace: Option<WorkspaceId>) -> bool {
    match auth.workspace_pin {
        None => true,
        Some(pin) => workspace == Some(pin),
    }
}

pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WebhooksWrite>,
) -> Result<Response, ApiError> {
    let rows: Vec<_> = state
        .store
        .webhooks(auth.team)
        .await?
        .into_iter()
        .filter(|row| within_pin(&auth, row.workspace_id))
        .collect();

    // One read per endpoint, so each endpoint gets its own last five deliveries.
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let deliveries = state
            .store
            .webhook_deliveries(auth.team, row.id, RECENT_DELIVERIES)
            .await?;
        // `secretLast4` is returned only by the create; the listing does not open the sealed secret.
        out.push(view::webhook(row, None, &deliveries));
    }
    Ok(ok(out))
}

pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WebhooksWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let url = common::web_url(body.url.as_deref().unwrap_or_default(), "url")?;
    // HTTPS only: the events carry post ids and the team's usage.
    if !url.starts_with("https://") {
        return Err(ApiError::Invalid("`url` must be an https URL."));
    }

    let events = body.events.unwrap_or_default();
    if events.is_empty() {
        return Err(ApiError::Invalid("`events` must name at least one event."));
    }
    for event in &events {
        if !EVENTS.contains(&event.as_str()) {
            return Err(ApiError::Invalid(
                "`events` must be post.published, post.failed, content.ready, usage.threshold or lab.item.finished.",
            ));
        }
    }

    // `resolve_workspace` returns `Some(pin)` for a pinned key that named nothing, so a pinned key
    // cannot register a team-wide endpoint that would feed it every workspace's events.
    let workspace = match auth.resolve_workspace(body.workspace_id)? {
        Some(id) => Some(common::workspace(&state, &auth, Some(id)).await?.id),
        None => None,
    };

    let secret = format!("whsec_{}", state.entropy.token(SECRET_BYTES));
    let sealed = state
        .sealer
        .seal(
            &secret,
            crate::crypto::SealPurpose::WebhookSecret,
            state.entropy.as_ref(),
        )
        .map_err(|_| ApiError::Internal)?;

    let webhook = state
        .store
        .create_webhook(
            auth.team,
            looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace,
            &url,
            &sealed,
            &events,
        )
        .await?;

    let mut value = view::webhook(&webhook, last4(&secret), &[]);
    if let Some(object) = value.as_object_mut() {
        // The only response that carries this value.
        object.insert("secret".to_owned(), serde_json::json!(secret));
    }
    Ok(created(value))
}

/// `PATCH /webhooks/{id}` — correct a subscription instead of replacing it.
///
/// Delete-and-recreate would lose the signing secret (never readable again) and the delivery
/// history (`on delete cascade`). `active: true` also clears a failure disablement, which is the
/// only way back for a disabled endpoint; `UPDATE_WEBHOOK` does it in one statement.
/// A subscription outside a pinned key's workspace is a `404`, not a `403`, as in [`delete_one`].
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WebhooksWrite>,
    Id(id): Id<uuid::Uuid>,
    Body(body): Body<Update>,
) -> Result<Response, ApiError> {
    let url = match body.url.as_deref() {
        Some(value) => {
            let url = common::web_url(value, "url")?;
            // HTTPS only, as in the create.
            if !url.starts_with("https://") {
                return Err(ApiError::Invalid("`url` must be an https URL."));
            }
            Some(url)
        }
        None => None,
    };

    let events = match body.events {
        Some(events) => {
            // An empty array is refused: `subscribers` reads `{}` as "every event", which would
            // widen a subscription the caller meant to narrow.
            if events.is_empty() {
                return Err(ApiError::Invalid("`events` must name at least one event."));
            }
            for event in &events {
                if !EVENTS.contains(&event.as_str()) {
                    return Err(ApiError::Invalid(
                        "`events` must be post.published, post.failed, content.ready, usage.threshold or lab.item.finished.",
                    ));
                }
            }
            Some(events)
        }
        None => None,
    };

    let edit = crate::store::WebhookEdit {
        url,
        events,
        active: body.active,
    };
    if edit.is_empty() {
        // An empty `PATCH` is refused: a 200 would report an edit that did not happen.
        return Err(ApiError::Invalid(
            "Send at least one of `url`, `events` or `active`.",
        ));
    }

    // The pin, before the write, so a pinned key cannot redirect another workspace's endpoint.
    let visible = state
        .store
        .webhooks(auth.team)
        .await?
        .into_iter()
        .any(|row| row.id == id && within_pin(&auth, row.workspace_id));
    if !visible {
        return Err(ApiError::NotFound);
    }

    let webhook = state.store.update_webhook(auth.team, id, &edit).await?;
    let deliveries = state
        .store
        .webhook_deliveries(auth.team, webhook.id, RECENT_DELIVERIES)
        .await?;
    // Same shape as a listing row. `secretLast4` stays null: an edit does not re-mint the secret.
    Ok(ok(view::webhook(&webhook, None, &deliveries)))
}

pub async fn delete_one(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WebhooksWrite>,
    Id(id): Id<uuid::Uuid>,
) -> Result<Response, ApiError> {
    // Read before deleting, so a pinned key cannot unsubscribe another workspace's endpoint.
    // The store has no single-subscription read, so this lists. Outside the pin is a not-found.
    let visible = state
        .store
        .webhooks(auth.team)
        .await?
        .into_iter()
        .any(|row| row.id == id && within_pin(&auth, row.workspace_id));
    if !visible {
        return Err(ApiError::NotFound);
    }

    if !state.store.delete_webhook(auth.team, id).await? {
        return Err(ApiError::NotFound);
    }
    Ok(ok(serde_json::json!({ "id": id, "deleted": true })))
}

/// The last four characters of a secret, for identifying it in a list.
fn last4(secret: &str) -> Option<&str> {
    secret.get(secret.len().saturating_sub(4)..)
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn the_secret_appears_once_and_never_again() {
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({
                    "url": "https://northwind.example/hooks/looptake",
                    "events": ["post.published", "post.failed"],
                }),
            )
            .await;
        assert_eq!(created.status, 201);

        let secret = created.data()["secret"]
            .as_str()
            .expect("the create returns the secret")
            .to_owned();
        assert!(secret.starts_with("whsec_"));

        let listed = harness.get("/api/v1/webhooks").await;
        let body = listed.text();
        assert!(
            !body.contains(&secret),
            "the secret must not be readable from a key that leaked"
        );
        assert!(!body.contains("\"secret\""));
    }

    #[tokio::test]
    async fn a_pinned_key_cannot_see_or_delete_another_workspaces_endpoint() {
        // A key pinned to one workspace must not list, read or unsubscribe another workspace's
        // endpoints.
        let harness = Harness::new().await;

        let second = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Second brand", "websiteUrl": "https://second.example" }),
            )
            .await;
        assert_eq!(second.status, 201, "{}", second.body());
        let second_id = second.data()["id"].as_str().expect("an id").to_owned();

        // An endpoint belonging to the *other* brand, registered by the unpinned owner key.
        let theirs = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({
                    "url": "https://second-brand.example/hooks",
                    "events": ["post.published"],
                    "workspaceId": second_id,
                }),
            )
            .await;
        assert_eq!(theirs.status, 201, "{}", theirs.body());
        let theirs_id = theirs.data()["id"].as_str().expect("an id").to_owned();

        let pinned =
            harness.mint_key_pinned_to(&[looptake_core::Scope::WebhooksWrite], harness.workspace);

        let listed = harness.get_as(&pinned, "/api/v1/webhooks").await;
        assert_eq!(listed.status, 200, "{}", listed.body());
        assert!(
            !listed.text().contains("second-brand.example"),
            "a pinned key read another workspace's endpoint: {}",
            listed.body()
        );

        let deleted = harness
            .delete_as(&pinned, &format!("/api/v1/webhooks/{theirs_id}"))
            .await;
        assert_eq!(
            deleted.status,
            404,
            "a pinned key unsubscribed another workspace's endpoint: {}",
            deleted.body()
        );

        // The endpoint is still subscribed: the owner key can still see it.
        let owner_view = harness.get("/api/v1/webhooks").await;
        assert!(owner_view.text().contains("second-brand.example"));
    }

    #[tokio::test]
    async fn a_pinned_key_cannot_register_a_team_wide_endpoint() {
        // An absent `workspaceId` from a pinned key means the pinned workspace, not every
        // workspace.
        let harness = Harness::new().await;
        let second = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Second brand", "websiteUrl": "https://second.example" }),
            )
            .await;
        assert_eq!(second.status, 201, "{}", second.body());
        let second_id = second.data()["id"].as_str().expect("an id").to_owned();

        let pinned =
            harness.mint_key_pinned_to(&[looptake_core::Scope::WebhooksWrite], harness.workspace);
        let created = harness
            .post_as(
                &pinned,
                "/api/v1/webhooks",
                serde_json::json!({
                    "url": "https://agency.example/everything",
                    "events": ["post.published"],
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        assert_eq!(
            created.data()["workspaceId"].as_str(),
            Some(harness.workspace.to_string().as_str()),
            "a pinned key registered an endpoint outside its workspace: {}",
            created.body()
        );

        // Naming the other workspace outright is the not-found the pin already gave.
        let refused = harness
            .post_as(
                &pinned,
                "/api/v1/webhooks",
                serde_json::json!({
                    "url": "https://agency.example/theirs",
                    "events": ["post.published"],
                    "workspaceId": second_id,
                }),
            )
            .await;
        assert_eq!(refused.status, 404, "{}", refused.body());
    }

    #[tokio::test]
    async fn the_listing_says_what_happened_to_recent_deliveries() {
        // The delivery history: whether we sent, what the server answered, and why we stopped.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "https://northwind.example/h", "events": ["post.published"] }),
            )
            .await;
        let id: uuid::Uuid = created.data()["id"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .expect("an id");

        let at = chrono::DateTime::parse_from_rfc3339("2026-08-13T09:00:00Z")
            .map(|value| value.with_timezone(&chrono::Utc))
            .expect("an instant");
        harness.store.put_webhook_delivery(
            harness.team,
            looptake_db::webhooks::Delivery {
                id: uuid::Uuid::from_u128(0x9001),
                webhook_id: id,
                event: "post.published".to_owned(),
                payload: serde_json::json!({ "event": "post.published" }),
                status: looptake_db::enums::DeliveryStatus::Failed,
                attempts: 2,
                response_status: Some(500),
                response_body: Some("upstream down".to_owned()),
                last_error: Some("the endpoint answered 500".to_owned()),
                attempt_log: vec![
                    looptake_db::webhooks::Attempt {
                        at,
                        status: None,
                        latency_ms: 10_004,
                        error: Some("webhook: the call timed out".to_owned()),
                    },
                    looptake_db::webhooks::Attempt {
                        at,
                        status: Some(500),
                        latency_ms: 87,
                        error: Some("the endpoint answered 500".to_owned()),
                    },
                ],
                next_attempt_at: None,
                delivered_at: None,
                created_at: at,
            },
        );

        let listed = harness.get("/api/v1/webhooks").await;
        let endpoint = &listed.data()[0];
        let delivery = &endpoint["deliveries"][0];
        assert_eq!(delivery["status"], serde_json::json!("failed"));
        assert_eq!(delivery["attempts"], serde_json::json!(2));
        assert_eq!(delivery["responseStatus"], serde_json::json!(500));
        // Both attempts, not only the last: the first often explains the second.
        assert_eq!(
            delivery["attemptLog"].as_array().map(Vec::len),
            Some(2),
            "{delivery}"
        );
        assert_eq!(delivery["attemptLog"][0]["status"], serde_json::json!(null));
        assert_eq!(
            delivery["attemptLog"][0]["latencyMs"],
            serde_json::json!(10_004)
        );
        assert_eq!(endpoint["status"], serde_json::json!("active"));
        assert_eq!(endpoint["failureCount"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn another_teams_endpoint_has_no_readable_history() {
        // Another team's endpoint answers as one that does not exist.
        let harness = Harness::new().await;
        harness.store.put_webhook_delivery(
            looptake_core::TeamId::nil(),
            looptake_db::webhooks::Delivery {
                id: uuid::Uuid::from_u128(0x9002),
                webhook_id: uuid::Uuid::from_u128(0x9003),
                event: "post.failed".to_owned(),
                payload: serde_json::json!({}),
                status: looptake_db::enums::DeliveryStatus::Delivered,
                attempts: 1,
                response_status: Some(200),
                response_body: None,
                last_error: None,
                attempt_log: Vec::new(),
                next_attempt_at: None,
                delivered_at: None,
                created_at: chrono::DateTime::UNIX_EPOCH,
            },
        );
        let listed = harness.get("/api/v1/webhooks").await;
        assert_eq!(listed.data().as_array().map(Vec::len), Some(0));
        assert!(!listed.text().contains("post.failed"));
    }

    #[tokio::test]
    async fn a_plain_http_endpoint_is_refused() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "http://northwind.example/hook", "events": ["post.failed"] }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn an_unknown_event_is_refused_rather_than_silently_dropped() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "https://x.example/h", "events": ["post.exploded"] }),
            )
            .await;
        assert_eq!(response.status, 400);

        let empty = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "https://x.example/h", "events": [] }),
            )
            .await;
        assert_eq!(empty.status, 400);
    }

    #[tokio::test]
    async fn deleting_one_that_is_not_yours_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .delete(&format!("/api/v1/webhooks/{}", uuid::Uuid::nil()))
            .await;
        assert_eq!(response.status, 404);
    }

    /// Create one endpoint through the API and hand back its id.
    async fn subscribe(harness: &Harness, url: &str, events: serde_json::Value) -> uuid::Uuid {
        let created = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": url, "events": events }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        created.data()["id"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .expect("an id")
    }

    /// Put the endpoint into the state a run of failures leaves it in.
    ///
    /// Through the store, because failing a delivery is the worker's job.
    fn disable(harness: &Harness, id: uuid::Uuid) {
        let (mut row, secret) = harness
            .store
            .webhook_rows()
            .into_iter()
            .find(|(row, _)| row.id == id)
            .expect("the endpoint was just created");
        row.failure_count = 10;
        row.disabled_at = Some(chrono::DateTime::UNIX_EPOCH);
        row.disabled_reason = Some("10 consecutive failures".to_owned());
        harness.store.put_webhook(row, secret);
    }

    #[tokio::test]
    async fn switching_a_disabled_endpoint_back_on_is_the_only_way_back() {
        // A disabled endpoint gets no deliveries, so `record_success` can never clear it.
        // `active: true` is the way back.
        let harness = Harness::new().await;
        let id = subscribe(
            &harness,
            "https://northwind.example/hooks/looptake",
            serde_json::json!(["post.published"]),
        )
        .await;
        disable(&harness, id);

        let before = harness.get("/api/v1/webhooks").await;
        assert_eq!(before.data()[0]["status"], serde_json::json!("disabled"));

        let resumed = harness
            .patch(
                &format!("/api/v1/webhooks/{id}"),
                serde_json::json!({ "active": true }),
            )
            .await;
        assert_eq!(resumed.status, 200, "{}", resumed.body());
        assert_eq!(resumed.data()["status"], serde_json::json!("active"));
        assert_eq!(resumed.data()["failureCount"], serde_json::json!(0));
        assert_eq!(resumed.data()["disabledAt"], serde_json::json!(null));
        assert_eq!(resumed.data()["disabledReason"], serde_json::json!(null));

        // Check the row, not the echo: `subscribers` reads `active and disabled_at is null`.
        let (row, _) = harness
            .store
            .webhook_rows()
            .into_iter()
            .find(|(row, _)| row.id == id)
            .expect("the row is still there");
        assert!(row.active, "the switch did not reach the row");
        assert_eq!(row.disabled_at, None, "the disablement survived the resume");
        assert_eq!(row.disabled_reason, None);
        assert_eq!(
            row.failure_count, 0,
            "a streak of nine would disable it again on the first failure after it came back"
        );
    }

    #[tokio::test]
    async fn pausing_an_endpoint_keeps_the_history_that_says_why_we_stopped() {
        // Only an explicit `true` clears the disablement. Switching an endpoint off does not fix
        // it, and `disabledReason` must survive.
        let harness = Harness::new().await;
        let id = subscribe(
            &harness,
            "https://northwind.example/h",
            serde_json::json!(["post.published"]),
        )
        .await;
        disable(&harness, id);

        let paused = harness
            .patch(
                &format!("/api/v1/webhooks/{id}"),
                serde_json::json!({ "active": false }),
            )
            .await;
        assert_eq!(paused.status, 200, "{}", paused.body());
        assert_eq!(
            paused.data()["disabledReason"],
            serde_json::json!("10 consecutive failures"),
            "pausing threw away the reason: {}",
            paused.body()
        );
        assert_eq!(paused.data()["failureCount"], serde_json::json!(10));
    }

    #[tokio::test]
    async fn changing_one_event_keeps_the_subscription_and_its_history() {
        // Narrowing events in place keeps the signing secret and the delivery history.
        let harness = Harness::new().await;
        let id = subscribe(
            &harness,
            "https://northwind.example/h",
            serde_json::json!(["post.published", "post.failed"]),
        )
        .await;
        let secret = harness
            .store
            .webhook_rows()
            .into_iter()
            .find(|(row, _)| row.id == id)
            .map(|(_, secret)| secret)
            .expect("a sealed secret");

        harness.store.put_webhook_delivery(
            harness.team,
            looptake_db::webhooks::Delivery {
                id: uuid::Uuid::from_u128(0x9101),
                webhook_id: id,
                event: "post.published".to_owned(),
                payload: serde_json::json!({ "event": "post.published" }),
                status: looptake_db::enums::DeliveryStatus::Delivered,
                attempts: 1,
                response_status: Some(200),
                response_body: None,
                last_error: None,
                attempt_log: Vec::new(),
                next_attempt_at: None,
                delivered_at: None,
                created_at: chrono::DateTime::UNIX_EPOCH,
            },
        );

        let narrowed = harness
            .patch(
                &format!("/api/v1/webhooks/{id}"),
                serde_json::json!({ "events": ["post.published"] }),
            )
            .await;
        assert_eq!(narrowed.status, 200, "{}", narrowed.body());
        assert_eq!(
            narrowed.data()["events"],
            serde_json::json!(["post.published"]),
            "the list replaces rather than merges: {}",
            narrowed.body()
        );
        assert_eq!(
            narrowed.data()["id"].as_str(),
            Some(id.to_string().as_str()),
            "the identity changed, which is what delete-and-recreate does"
        );
        assert_eq!(
            narrowed.data()["deliveries"].as_array().map(Vec::len),
            Some(1),
            "the delivery history went with the edit: {}",
            narrowed.body()
        );
        assert_eq!(
            harness
                .store
                .webhook_rows()
                .into_iter()
                .find(|(row, _)| row.id == id)
                .map(|(_, kept)| kept),
            Some(secret),
            "the signing secret was re-minted, so every delivery now fails verification"
        );
        // The secret is still not readable after an edit.
        assert!(!narrowed.text().contains("\"secret\""));
    }

    #[tokio::test]
    async fn the_url_can_be_corrected_and_a_collision_is_a_conflict() {
        // `webhooks_team_url_key` allows one subscription per URL per team, for edits as for
        // creates.
        let harness = Harness::new().await;
        let first = subscribe(
            &harness,
            "https://northwind.example/one",
            serde_json::json!(["post.published"]),
        )
        .await;
        let second = subscribe(
            &harness,
            "https://northwind.example/two",
            serde_json::json!(["post.published"]),
        )
        .await;

        let moved = harness
            .patch(
                &format!("/api/v1/webhooks/{first}"),
                serde_json::json!({ "url": "https://northwind.example/moved" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["url"],
            serde_json::json!("https://northwind.example/moved")
        );

        let collision = harness
            .patch(
                &format!("/api/v1/webhooks/{second}"),
                serde_json::json!({ "url": "https://northwind.example/moved" }),
            )
            .await;
        assert_eq!(collision.status, 409, "{}", collision.body());
        assert_eq!(collision.error_type().as_deref(), Some("conflict"));

        // Keeping its own URL is not a collision with itself.
        let idempotent = harness
            .patch(
                &format!("/api/v1/webhooks/{first}"),
                serde_json::json!({ "url": "https://northwind.example/moved" }),
            )
            .await;
        assert_eq!(idempotent.status, 200, "{}", idempotent.body());
    }

    #[tokio::test]
    async fn a_second_subscription_for_one_url_is_refused() {
        // A second subscription for the same URL is a 409, in the double as in Postgres.
        let harness = Harness::new().await;
        subscribe(
            &harness,
            "https://northwind.example/dup",
            serde_json::json!(["post.published"]),
        )
        .await;
        let again = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "https://northwind.example/dup", "events": ["post.failed"] }),
            )
            .await;
        assert_eq!(again.status, 409, "{}", again.body());
    }

    #[tokio::test]
    async fn an_edit_that_asks_for_nothing_and_the_bodies_that_are_refused() {
        let harness = Harness::new().await;
        let id = subscribe(
            &harness,
            "https://northwind.example/h",
            serde_json::json!(["post.published"]),
        )
        .await;
        let path = format!("/api/v1/webhooks/{id}");

        for (body, why) in [
            (
                serde_json::json!({}),
                "an empty body reports an edit that did not happen",
            ),
            (
                serde_json::json!({ "url": "http://northwind.example/h" }),
                "a plain-HTTP endpoint puts post ids and captions on the wire in clear",
            ),
            (
                serde_json::json!({ "events": [] }),
                "an empty list means every event in the column, so honouring it would widen a \
                 subscription somebody was narrowing",
            ),
            (
                serde_json::json!({ "events": ["post.exploded"] }),
                "an event we never emit is a customer waiting for a delivery that cannot come",
            ),
            (
                serde_json::json!({ "url": "not a url" }),
                "the same URL rule the create applies",
            ),
        ] {
            let response = harness.patch(&path, body.clone()).await;
            assert_eq!(response.status, 400, "{body}: {why} — {}", response.body());
        }

        // None of it changed the row.
        let listed = harness.get("/api/v1/webhooks").await;
        assert_eq!(
            listed.data()[0]["events"],
            serde_json::json!(["post.published"])
        );
        assert_eq!(
            listed.data()[0]["url"],
            serde_json::json!("https://northwind.example/h")
        );
    }

    #[tokio::test]
    async fn editing_one_that_is_not_yours_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .patch(
                &format!("/api/v1/webhooks/{}", uuid::Uuid::nil()),
                serde_json::json!({ "active": false }),
            )
            .await;
        assert_eq!(response.status, 404, "{}", response.body());
    }

    #[tokio::test]
    async fn a_pinned_key_cannot_redirect_another_workspaces_endpoint() {
        // Asserted separately: this redirects another workspace's feed, not only reads it.
        let harness = Harness::new().await;
        let second = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Second brand", "websiteUrl": "https://second.example" }),
            )
            .await;
        assert_eq!(second.status, 201, "{}", second.body());
        let second_id = second.data()["id"].as_str().expect("an id").to_owned();

        let theirs = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({
                    "url": "https://second-brand.example/hooks",
                    "events": ["post.published"],
                    "workspaceId": second_id,
                }),
            )
            .await;
        assert_eq!(theirs.status, 201, "{}", theirs.body());
        let theirs_id = theirs.data()["id"].as_str().expect("an id").to_owned();

        let pinned =
            harness.mint_key_pinned_to(&[looptake_core::Scope::WebhooksWrite], harness.workspace);
        let hijack = harness
            .patch_as(
                &pinned,
                &format!("/api/v1/webhooks/{theirs_id}"),
                serde_json::json!({ "url": "https://agency.example/theirs" }),
            )
            .await;
        assert_eq!(hijack.status, 404, "{}", hijack.body());

        let owner_view = harness.get("/api/v1/webhooks").await;
        assert!(
            owner_view.text().contains("second-brand.example"),
            "the endpoint was redirected: {}",
            owner_view.body()
        );
        assert!(!owner_view.text().contains("agency.example"));
    }

    #[tokio::test]
    async fn a_full_round_trip() {
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/webhooks",
                serde_json::json!({ "url": "https://x.example/h", "events": ["content.ready"] }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let listed = harness.get("/api/v1/webhooks").await;
        assert_eq!(listed.data().as_array().expect("an array").len(), 1);

        let deleted = harness.delete(&format!("/api/v1/webhooks/{id}")).await;
        assert_eq!(deleted.status, 200);
        assert_eq!(deleted.data()["deleted"], serde_json::json!(true));
        assert_eq!(
            harness
                .get("/api/v1/webhooks")
                .await
                .data()
                .as_array()
                .expect("an array")
                .len(),
            0
        );
    }
}
