//! The team's `ViceVox` connection, and the `ViceVox` accounts it adds to a workspace.
//!
//! Connecting: `POST /vicevox/oauth` sends the person to approve Looptake in `ViceVox`, and `ViceVox`
//! sends them back to `GET /vicevox/oauth/callback`; or `POST /vicevox/api-key` takes a pasted key.
//! Each replaces the team's connection. The rules are in [`crate::vicevox`].

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Redirect, Response};
use looptake_core::{AccountId, WorkspaceId};
use looptake_db::teams::members::Role;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cookie::{self, CookieSpec};
use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, Query, SessionAuth};
use crate::routes::{common, view};
use crate::state::AppState;
use crate::vicevox::{self as connection, Callback, PENDING_COOKIE, PENDING_PATH};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Start {
    return_to: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PastedKey {
    vicevox_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WorkspaceQuery {
    workspace_id: Option<WorkspaceId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Connect {
    account_ids: Vec<Uuid>,
    workspace_id: Option<WorkspaceId>,
}

/// The status, and whether this person may change it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionStatus {
    #[serde(flatten)]
    status: connection::Status,
    can_manage: bool,
}

/// The message a customer reads when the connected-account cap refuses them.
const ACCOUNT_CAP_REACHED: &str = "The team's connected-account limit has been reached. Disconnect an account to connect another.";

fn respond(auth: &SessionAuth, status: connection::Status) -> Response {
    ok(SessionStatus {
        status,
        can_manage: auth.require_role(Role::Admin).is_ok(),
    })
}

/// `GET /vicevox`: the team's connection.
pub(super) async fn show(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    Ok(respond(&auth, connection::status(&state, auth.team).await?))
}

/// `POST /vicevox/oauth`: start an authorization and answer the `ViceVox` page to send the person
/// to. The pending authorization rides in a sealed cookie that only the callback reads.
pub(super) async fn start(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Start>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let started = connection::start(&state, auth.team, user, body.return_to.as_deref()).await?;
    let mut response = ok(serde_json::json!({ "authorizeUrl": started.authorize_url }));
    cookie::attach(
        &mut response,
        &pending_cookie(&state, &started.cookie, connection::PENDING_MINUTES * 60),
    );
    Ok(response)
}

fn pending_cookie<'a>(state: &'a AppState, value: &'a str, max_age: i64) -> CookieSpec<'a> {
    CookieSpec {
        name: PENDING_COOKIE,
        value,
        max_age,
        secure: state.config.secure_cookies,
        domain: None,
        // `Lax`: the browser sends it on the top-level navigation back from `ViceVox`.
        same_site: "Lax",
        path: PENDING_PATH,
    }
}

/// `GET /vicevox/oauth/callback`: `ViceVox` sends the person back here. Always a redirect to the
/// page the start named, with `vicevox=<outcome>`, and the pending cookie cleared.
pub(super) async fn callback(
    State(state): State<AppState>,
    auth: SessionAuth,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Response {
    let pending = cookie::read_from(&headers, PENDING_COOKIE);
    let (outcome, back) = match (auth.require_role(Role::Admin), auth.user) {
        (Ok(()), Some(user)) => {
            connection::finish(&state, auth.team, user, pending.as_deref(), &query).await
        }
        _ => (
            connection::Outcome::Denied,
            connection::DEFAULT_RETURN.to_owned(),
        ),
    };
    let target = format!(
        "{}{}",
        state.config.public_url,
        connection::with_result(&back, outcome.code())
    );
    let mut response = Redirect::to(&target).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    cookie::attach(&mut response, &pending_cookie(&state, "", 0));
    response
}

/// `POST /vicevox/api-key`: connect with a pasted key.
pub(super) async fn api_key(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<PastedKey>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let status =
        connection::connect_api_key(&state, auth.team, auth.user, &body.vicevox_key).await?;
    Ok(respond(&auth, status))
}

/// `DELETE /vicevox`: end Looptake's access in `ViceVox` and forget the connection.
pub(super) async fn disconnect(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    Ok(respond(
        &auth,
        connection::disconnect(&state, auth.team).await?,
    ))
}

/// `GET /vicevox/accounts`: the video accounts the connection can post to, each marked `added`
/// when it posts from this workspace already.
pub(super) async fn accounts(
    State(state): State<AppState>,
    auth: SessionAuth,
    Query(query): Query<WorkspaceQuery>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    let token = connection::access_token(&state, auth.team).await?;
    let discovered = state
        .vicevox
        .accounts(&token)
        .await
        .map_err(|error| connection::provider_refusal(&error))?;
    let held = state.store.accounts(auth.team, workspace.id, None).await?;
    let rows: Vec<_> = discovered
        .into_iter()
        .map(|account| {
            let added = held
                .iter()
                .any(|row| row.is_publishable() && row.remote_account_id == account.id.to_string());
            let mut row = serde_json::json!(account);
            row["added"] = serde_json::json!(added);
            row
        })
        .collect();
    Ok(ok(rows))
}

/// `POST /accounts/vicevox`: add the chosen `ViceVox` accounts to a workspace.
///
/// An account connected before keeps its id: `looptake_db::accounts::connect` refreshes its row,
/// or brings back an expired or revoked one, so posts and automations that name it work again.
pub(super) async fn connect(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Connect>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let mut ids = body.account_ids;
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() || ids.len() > 100 {
        return Err(ApiError::Invalid("Select 1 to 100 ViceVox accounts."));
    }
    let token = connection::access_token(&state, auth.team).await?;
    let mut discovered = state
        .vicevox
        .accounts(&token)
        .await
        .map_err(|error| connection::provider_refusal(&error))?;
    discovered.retain(|account| ids.contains(&account.id));
    if discovered.len() != ids.len() {
        return Err(ApiError::Invalid(
            "ViceVox cannot post video to each selected account. Check the accounts in ViceVox.",
        ));
    }

    let mut connected = Vec::with_capacity(discovered.len());
    for account in discovered {
        let row = state
            .store
            .connect_account(
                auth.team,
                looptake_db::accounts::NewAccount {
                    id: AccountId::generate(state.entropy.as_ref()),
                    workspace_id: workspace.id,
                    vicevox_platform: account.platform,
                    remote_account_id: account.id.to_string(),
                    handle: account
                        .handle
                        .or_else(|| account.label.clone())
                        .unwrap_or_else(|| account.id.to_string()),
                    display_name: account.display_name.or(account.label),
                    avatar_url: None,
                    owner_type: looptake_db::OwnerType::Brand,
                    influencer_id: None,
                    connected_at: state.clock.now(),
                },
                looptake_core::LIMITS.accounts,
            )
            .await
            .map_err(|error| match error {
                looptake_db::DbError::QuotaExhausted { metric: "accounts" } => {
                    ApiError::QuotaLimit(ACCOUNT_CAP_REACHED)
                }
                other => other.into(),
            })?;
        connected.push(view::account(&row));
    }
    Ok(ok(serde_json::Value::Array(connected)))
}

#[cfg(test)]
mod tests;
