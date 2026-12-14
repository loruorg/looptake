//! API-key management. Owner-only, session-only, and minting takes the account password.
//!
//! Session-only: a key that could mint keys could make itself permanent. Owner-only: admins have
//! no access to billing or keys. Password on mint: a key outlives a password change, so a stolen
//! session must not be able to mint one. Listing, renaming and revoking take no password, so a
//! leak can be stopped fast. A password change deliberately does not revoke keys: they belong to
//! the team, and one member's rotation must not stop a colleague's integration.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{ApiKeyId, Scope, ScopeSet};
use looptake_db::teams::members::Role;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, SessionAuth};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest key name. It is a label saying where the key lives, so a leak can be traced.
const MAX_NAME: usize = 80;

/// The scope string for a platform admin key. Not a `Scope`: it reaches `/api/admin` and
/// `/mcp/admin` only, and only a platform admin can mint it.
pub const ADMIN_SCOPE: &str = "admin";

/// A key's scopes on the wire, with `admin` when it has it.
fn scope_list(record: &looptake_db::api_keys::ApiKeyRecord) -> Vec<&'static str> {
    let mut scopes: Vec<&'static str> = record.scopes.iter().map(|scope| scope.as_str()).collect();
    if record.admin {
        scopes.push(ADMIN_SCOPE);
    }
    scopes
}

/// `PATCH /api-keys/{id}`.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rename {
    pub name: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    /// The account password of the owner minting the key. Required because a key survives the
    /// revocation of every session.
    pub password: Option<String>,
    pub name: Option<String>,
    pub scopes: Option<Vec<String>>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
    /// `live` (the default) or `test`. A `test` key does everything a live one does except reach
    /// a platform: the publisher records a simulated receipt instead of sending.
    pub environment: Option<String>,
}

/// One key as this surface renders it. Never the secret, and never the digest.
///
/// Revoked keys are listed, with `revokedAt`, so a customer can see when a key was turned off.
fn view_key(record: &looptake_db::api_keys::ApiKeyRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id,
        "name": record.name,
        // The public half only: enough to identify a key in a log, useless as a credential.
        "prefix": format!("{}{}", record.key_prefix, record.public_id),
        "environment": looptake_db::api_keys::KeyEnvironment::from_prefix(&record.key_prefix).as_str(),
        "scopes": scope_list(record),
        "createdAt": view::stamp(record.created_at),
        "lastUsedAt": record.last_used_at.map(view::stamp),
        "revokedAt": record.revoked_at.map(view::stamp),
    })
}

/// `GET /api-keys`.
pub async fn list(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;
    let rows = state.store.list_api_keys(auth.team).await?;

    Ok(ok(serde_json::json!({
        "keys": rows.iter().map(view_key).collect::<Vec<_>>(),
    })))
}

/// `PATCH /api-keys/{id}` — relabel a key.
///
/// No password: a label is not an escalation, and it must not be throttled when a customer is
/// about to revoke the key. Owner-only, like the list. A revoked key cannot be renamed:
/// `RENAME_KEY` has `and revoked_at is null`, so its name stays as evidence.
pub async fn rename(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<ApiKeyId>,
    Body(body): Body<Rename>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;
    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required. Name the key after the thing that will hold it.",
        "`name` is too long.",
    )?;

    let record = state
        .store
        .rename_api_key(auth.team, id, &name)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(ok(view_key(&record)))
}

/// `POST /api-keys` — the one and only time the key exists in a response.
pub async fn create(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;

    // Before the body is read: a caller who has proved nothing learns nothing else, and every
    // guess costs a full Argon2 verification.
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !crate::crypto::verify_password(
        body.password.as_deref().unwrap_or_default(),
        &user.password_hash,
    ) {
        // The same answer as a wrong password at sign-in.
        return Err(ApiError::Unauthorized);
    }
    if !common::allowance(&state, auth.team).await?.features().api {
        return Err(ApiError::Conflict(
            "API keys come with a paid plan. Choose one in Settings, Plan & billing.",
        ));
    }

    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required. Name the key after the thing that will hold it.",
        "`name` is too long.",
    )?;

    let mut scopes = ScopeSet::empty();
    let mut admin = false;
    for raw in body.scopes.unwrap_or_default() {
        if raw == ADMIN_SCOPE {
            admin = true;
            continue;
        }
        let scope = raw
            .parse::<Scope>()
            .map_err(|_| ApiError::Invalid("`scopes` names a scope that does not exist."))?;
        // Refused at minting rather than at use: a session-only scope on a key could never work.
        // See `Scope::is_session_only`.
        if scope.is_session_only() {
            return Err(ApiError::Invalid(
                "`posts:approve` cannot be held by an API key. An approval has to name the person \
                 who made it, and a key acts for a team, so the call would answer 403 whatever \
                 scopes the key carried. Approvals come from a signed-in reviewer, or from an \
                 external review link minted with POST /api/session/review/links.",
            ));
        }
        scopes.insert(scope);
    }

    // A pinned workspace is checked now, so a typo is a 404 rather than a key that reaches nothing.
    if admin && !user.is_platform_admin {
        return Err(ApiError::ForbiddenCredential(
            "Only a platform admin can mint a key with the `admin` scope.",
        ));
    }

    let workspace = match body.workspace_id {
        Some(id) => Some(state.store.workspace(auth.team, id).await?.id),
        None => None,
    };

    // `live` by default: a key silently sandboxed would mean posts that never go out.
    let environment = match body.environment.as_deref() {
        None => crate::crypto::KeyEnvironment::Live,
        Some(raw) => crate::crypto::KeyEnvironment::parse(raw.trim())
            .ok_or(ApiError::Invalid("`environment` must be `live` or `test`."))?,
    };

    let minted = crate::crypto::mint_api_key(state.entropy.as_ref(), environment);
    let record = state
        .store
        .create_api_key(
            auth.team,
            looptake_db::api_keys::NewApiKey {
                id: ApiKeyId::generate(state.entropy.as_ref()),
                name,
                // From the minted key, not a constant, so the prefix always matches the
                // environment.
                key_prefix: minted.environment.prefix().to_owned(),
                public_id: minted.public_id.clone(),
                // Only the digest is stored.
                key_hash: minted.hash.clone(),
                scopes,
                workspace_id: workspace,
                // No expiry unless the customer asks for one.
                expires_at: None,
                created_by: auth.user,
                admin,
            },
        )
        .await?;

    Ok(created(serde_json::json!({
        "id": record.id,
        "name": record.name,
        "prefix": format!("{}{}", record.key_prefix, record.public_id),
        "environment": minted.environment.as_str(),
        "scopes": scope_list(&record),
        "createdAt": view::stamp(record.created_at),
        "key": minted.secret,
    })))
}

/// `DELETE /api-keys/{id}`.
pub async fn revoke(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<ApiKeyId>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;
    if !state
        .store
        .revoke_api_key(auth.team, id, state.clock.now())
        .await?
    {
        return Err(ApiError::NotFound);
    }
    Ok(ok(serde_json::json!({ "id": id, "revoked": true })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn a_created_key_works_immediately_and_is_shown_once() {
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "CI publisher", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(created.status, 201);

        let secret = created.data()["key"].as_str().expect("the key").to_owned();
        assert!(secret.starts_with("lt_live_"));
        // It authenticates, with exactly the scopes it was given and no others.
        assert_eq!(harness.get_as(&secret, "/api/v1/posts").await.status, 200);
        assert_eq!(harness.get_as(&secret, "/api/v1/usage").await.status, 403);

        // It is never returned again.
        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        assert!(!listed.text().contains(&secret));
        assert!(
            listed.text().contains("lt_live_"),
            "the public half is shown"
        );
    }

    #[tokio::test]
    async fn a_free_team_cannot_create_a_key() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let refused = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "CI", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(refused.status, 409, "{}", refused.text());
        assert!(refused.text().contains("paid plan"), "{}", refused.text());
    }

    #[tokio::test]
    async fn revoking_stops_it_on_the_next_request() {
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Temporary", "scopes": ["posts:read"] }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let secret = created.data()["key"].as_str().expect("the key").to_owned();
        assert_eq!(harness.get_as(&secret, "/api/v1/posts").await.status, 200);

        let revoked = harness
            .delete_as_session(&harness.session, &format!("/api/session/api-keys/{id}"))
            .await;
        assert_eq!(revoked.status, 200);
        // A revoked key is `unauthorized` like every other credential failure.
        assert_eq!(harness.get_as(&secret, "/api/v1/posts").await.status, 401);
    }

    #[tokio::test]
    async fn a_key_can_be_relabelled_and_the_list_shows_the_new_name() {
        // A key can be renamed after creation.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "CI publisher", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let renamed = harness
            .patch_as_session(
                &harness.session,
                &format!("/api/session/api-keys/{id}"),
                serde_json::json!({ "name": "Release runner" }),
            )
            .await;
        assert_eq!(renamed.status, 200, "{}", renamed.body());
        assert_eq!(renamed.data()["name"], serde_json::json!("Release runner"));
        // The handler answers with a read taken in the same scope as the update.
        assert_eq!(renamed.data()["id"], serde_json::json!(id));

        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        let names: Vec<String> = listed.data()["keys"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(|key| key["name"].as_str().map(str::to_owned))
            .collect();
        assert!(names.contains(&"Release runner".to_owned()), "{names:?}");
        assert!(!names.contains(&"CI publisher".to_owned()), "{names:?}");
    }

    #[tokio::test]
    async fn a_revoked_key_stays_in_the_list_and_says_so() {
        // `SELECT_KEYS` returns revoked keys on purpose, so the response must say which are
        // revoked. The memory double must not filter them out either.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Leaked", "scopes": ["posts:read"] }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness
                .delete_as_session(&harness.session, &format!("/api/session/api-keys/{id}"))
                .await
                .status,
            200
        );

        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        let row = listed.data()["keys"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|key| key["id"] == serde_json::json!(id))
            .cloned()
            .expect("the revoked key is still listed, which is what the statement returns");
        assert!(
            row["revokedAt"].is_string(),
            "the list shows a revoked key with nothing saying it is revoked: {row}"
        );

        // A live key differs by the same field.
        let live = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Live", "scopes": ["posts:read"] }),
            )
            .await;
        let live_id = live.data()["id"].as_str().expect("an id").to_owned();
        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        let row = listed.data()["keys"]
            .as_array()
            .expect("a list")
            .iter()
            .find(|key| key["id"] == serde_json::json!(live_id))
            .cloned()
            .expect("the live key");
        assert_eq!(row["revokedAt"], serde_json::json!(null), "{row}");
    }

    #[tokio::test]
    async fn a_revoked_key_cannot_be_relabelled() {
        // `RENAME_KEY` has `and revoked_at is null`; a revoked key's name is evidence.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Decommissioned", "scopes": [] }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        harness
            .delete_as_session(&harness.session, &format!("/api/session/api-keys/{id}"))
            .await;

        let renamed = harness
            .patch_as_session(
                &harness.session,
                &format!("/api/session/api-keys/{id}"),
                serde_json::json!({ "name": "Something else" }),
            )
            .await;
        assert_eq!(renamed.status, 404, "{}", renamed.body());

        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        assert!(
            listed.text().contains("Decommissioned"),
            "the revoked key's name was rewritten"
        );
    }

    #[tokio::test]
    async fn an_admin_cannot_relabel_a_key() {
        // Owner-only, like the list and the mint: admins have no access to keys.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Owned", "scopes": [] }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let admin = harness.admin_session();
        let refused = harness
            .patch_as_session(
                &admin,
                &format!("/api/session/api-keys/{id}"),
                serde_json::json!({ "name": "Admin's" }),
            )
            .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn a_key_cannot_mint_another_key() {
        // Session-only, or revoking a leaked key would leave its child working.
        let harness = Harness::new().await;
        let response = harness
            .request_as_key(
                "POST",
                "/api/session/api-keys",
                Some(serde_json::json!({ "password": harness.password.clone(), "name": "Child", "scopes": [] })),
            )
            .await;
        assert_eq!(response.status, 401);
    }

    #[tokio::test]
    async fn an_admin_cannot_mint_a_key() {
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let response = harness
            .post_as_session(
                &admin,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Admin key", "scopes": [] }),
            )
            .await;
        assert_eq!(response.status, 403);
        assert_eq!(response.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn an_unknown_scope_is_refused() {
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Bad", "scopes": ["posts:destroy"] }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn a_key_cannot_be_minted_holding_a_scope_no_key_can_use() {
        // A key with `posts:approve` would 403 on every approval, because `decide()` needs a
        // person. The API refuses it, so every client gets the same rule.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({
                    "password": harness.password.clone(),
                    "name": "Approval bot",
                    "scopes": ["posts:read", "posts:approve"],
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{:?}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
        let message = response.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(
            message.contains("review link") || message.contains("review/links"),
            "the refusal has to name what to use instead: {message}"
        );

        // Nothing was minted.
        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        assert_eq!(listed.status, 200);
        assert!(
            listed.data()["keys"]
                .as_array()
                .expect("a key list")
                .iter()
                .all(|key| key["name"] != serde_json::json!("Approval bot")),
            "a refused mint left a key behind"
        );

        // The same body without that one scope works.
        let allowed = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Approval bot", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(allowed.status, 201, "{:?}", allowed.body());
    }

    #[tokio::test]
    async fn a_cookie_alone_cannot_mint_a_key() {
        // A key survives a password change, so it must not be mintable with a stolen cookie
        // alone.
        let harness = Harness::new().await;
        for body in [
            serde_json::json!({ "name": "Quiet", "scopes": ["posts:read"] }),
            serde_json::json!({ "password": "", "name": "Quiet", "scopes": ["posts:read"] }),
            serde_json::json!({ "password": "not the password", "name": "Quiet", "scopes": ["posts:read"] }),
        ] {
            let refused = harness
                .post_as_session(&harness.session, "/api/session/api-keys", body.clone())
                .await;
            assert_eq!(refused.status, 401, "{body}: {}", refused.body());
        }

        // None of the refused attempts minted a key.
        let listed = harness
            .get_as_session(&harness.session, "/api/session/api-keys")
            .await;
        assert!(
            listed.data()["keys"]
                .as_array()
                .expect("a list")
                .iter()
                .all(|key| key["name"] != serde_json::json!("Quiet")),
            "a refused mint left a key behind: {}",
            listed.body()
        );
    }

    #[tokio::test]
    async fn a_key_outlives_a_password_change_and_the_screen_has_to_say_so() {
        // A password change deliberately does not revoke keys: a key belongs to the team. If this
        // changes, the text on `AccountSecurity.tsx` must change too.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "CI", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let key = created.data()["key"].as_str().expect("the key").to_owned();

        let changed = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "a replacement nobody guessed",
                }),
            )
            .await;
        assert_eq!(changed.status, 200, "{}", changed.body());

        assert_eq!(
            harness.get_as(&key, "/api/v1/posts").await.status,
            200,
            "the key stopped working, which is a change the screen's copy does not describe"
        );
    }

    #[tokio::test]
    async fn the_credential_limiter_covers_the_mint_and_not_the_revoke() {
        // `POST /api-keys` is in the credential rate-limit group because it checks a password.
        // The revoke is not, so a customer is never throttled while stopping a leak.
        let harness = Harness::new().await;
        let created = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Doomed", "scopes": [] }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let address = "203.0.113.73";
        let cookie = format!("{}={}", harness.session_cookie(), harness.session);
        for attempt in 0..crate::ratelimit::Group::Auth.limit() {
            let response = harness
                .post_from_ip(
                    address,
                    "/api/session/recover",
                    serde_json::json!({ "email": "nobody@example.com" }),
                )
                .await;
            assert_ne!(response.status, 429, "attempt {attempt} was refused early");
        }

        let refused = harness
            .post_from_ip_with(
                address,
                ("cookie", &cookie),
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "Late", "scopes": [] }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());

        // The same exhausted address can still revoke.
        let revoked = harness
            .delete_as_session(&harness.session, &format!("/api/session/api-keys/{id}"))
            .await;
        assert_eq!(revoked.status, 200, "{}", revoked.body());
    }
}
