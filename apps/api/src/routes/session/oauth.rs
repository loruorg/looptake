//! The person's side of OAuth: the consent decision and the connected apps list.
//!
//! Any member may connect a client. The grant acts for the session's team, and every request it
//! makes is cut down to what the member's role grants (see `extract::resolve_oauth`), so a
//! connection never does more than the person could. The decision is the one write here that a
//! forged page could want, so it also checks `Origin`.

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::Response;
use looptake_core::OAuthScope;
use looptake_db::oauth::{NewCode, NewGrant};
use uuid::Uuid;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, Id, SessionAuth};
use crate::oauth as rules;
use crate::routes::view;
use crate::state::AppState;

/// Why a decision was refused for its origin.
const CROSS_SITE: &str = "This decision has to come from the Looptake consent page.";

/// `POST /oauth/decision`.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decision {
    pub request: Uuid,
    pub approve: bool,
}

/// Refuse a state-changing request that a browser says came from another site.
///
/// `SameSite=Lax` already keeps the cookie off a cross-site POST; this is the second lock on the
/// one route that mints a credential.
fn same_origin(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let allowed = |origin: &str| {
        origin == rules::issuer(state)
            || state
                .config
                .allowed_origins
                .iter()
                .any(|allowed| allowed.trim_end_matches('/') == origin)
    };
    let same_site_fetch = headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        == Some("same-origin");
    match origin {
        Some(origin) if allowed(origin) => Ok(()),
        None if same_site_fetch => Ok(()),
        _ => Err(ApiError::ForbiddenCredential(CROSS_SITE)),
    }
}

fn scope_view(words: &[OAuthScope]) -> Vec<serde_json::Value> {
    words
        .iter()
        .map(|word| serde_json::json!({ "name": word.as_str(), "label": word.label() }))
        .collect()
}

async fn client_of(state: &AppState, id: Uuid) -> Result<looptake_db::oauth::Client, ApiError> {
    state
        .store
        .oauth_client(id)
        .await?
        .ok_or(ApiError::NotFound)
}

/// `GET /oauth/requests/{id}`: what the consent page shows.
pub async fn request(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let pending = state
        .store
        .oauth_request(id, state.clock.now())
        .await?
        .ok_or(ApiError::NotFound)?;
    let client = client_of(&state, pending.client).await?;
    let team = state.store.team(auth.team).await?;
    Ok(ok(serde_json::json!({
        "id": pending.id,
        "client": {
            "name": rules::shown_name(client.client_name.as_deref(), &client.client_id),
            "uri": client.client_uri,
            "logoUri": client.logo_uri,
        },
        "redirectHost": rules::redirect_host(&pending.redirect_uri),
        "scopes": scope_view(&rules::stored_scopes(&pending.scopes)),
        "team": { "id": team.id, "name": team.name },
        "expiresAt": view::stamp(pending.expires_at),
    })))
}

/// `POST /oauth/decision`: approve or deny, once. Answers where to send the browser.
pub async fn decide(
    State(state): State<AppState>,
    auth: SessionAuth,
    headers: HeaderMap,
    Body(body): Body<Decision>,
) -> Result<Response, ApiError> {
    same_origin(&headers, &state)?;
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let now = state.clock.now();
    let pending = state
        .store
        .take_oauth_request(body.request, now)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !body.approve {
        let redirect = rules::redirect_with(
            &state,
            &pending.redirect_uri,
            &[
                ("error", "access_denied"),
                ("error_description", "The person declined the request."),
                ("state", &pending.state),
            ],
        );
        return Ok(ok(serde_json::json!({ "redirectTo": redirect })));
    }

    let (code, code_hash) = rules::mint(state.entropy.as_ref(), rules::CODE_PREFIX);
    state
        .store
        .create_oauth_grant(
            auth.team,
            NewGrant {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                user_id: user,
                client: pending.client,
                scopes: pending.scopes.clone(),
                resource: pending.resource.clone(),
            },
            NewCode {
                code_hash,
                redirect_uri: pending.redirect_uri.clone(),
                code_challenge: pending.code_challenge.clone(),
                expires_at: now + chrono::Duration::minutes(rules::CODE_TTL_MINUTES),
            },
        )
        .await?;
    let redirect = rules::redirect_with(
        &state,
        &pending.redirect_uri,
        &[("code", &code), ("state", &pending.state)],
    );
    Ok(ok(serde_json::json!({ "redirectTo": redirect })))
}

/// `GET /oauth/apps`: the clients this person has connected for this team.
pub async fn apps(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let rows = state
        .store
        .oauth_apps(auth.team, user, state.clock.now())
        .await?;
    let apps: Vec<serde_json::Value> = rows
        .iter()
        .map(|app| {
            serde_json::json!({
                "id": app.client,
                "name": rules::shown_name(app.client_name.as_deref(), &app.client_id),
                "uri": app.client_uri,
                "logoUri": app.logo_uri,
                "scopes": scope_view(&rules::stored_scopes(&app.scopes)),
                "lastUsedAt": app.last_used_at.map(view::stamp),
                "createdAt": view::stamp(app.created_at),
            })
        })
        .collect();
    Ok(ok(serde_json::json!({ "apps": apps })))
}

/// `DELETE /oauth/apps/{id}`: revoke every grant and token this person gave the client.
pub async fn revoke(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let revoked = state
        .store
        .revoke_oauth_app(auth.team, user, id, state.clock.now())
        .await?;
    if revoked == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(ok(serde_json::json!({ "revoked": revoked })))
}
