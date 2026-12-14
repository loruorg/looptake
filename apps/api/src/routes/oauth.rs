//! The OAuth 2.1 authorization server for the hosted MCP endpoint, and its discovery documents.
//!
//! - `GET /.well-known/oauth-protected-resource[/mcp]`: RFC 9728.
//! - `GET /.well-known/oauth-authorization-server`, and `/.well-known/openid-configuration` with
//!   the same document: RFC 8414.
//! - `POST /oauth/register`: RFC 7591. `GET /oauth/authorize`, `POST /oauth/token`,
//!   `POST /oauth/revoke` (RFC 7009).
//!
//! The authorization endpoint never redirects to a URI it has not matched against the client's
//! list: a bad client or redirect URI sends the browser to the consent page's error state. Errors
//! here are RFC 6749 JSON, not the API envelope. Every route answers any origin without
//! credentials (see [`crate::routes::router`]), so browser-based clients work.

use std::collections::BTreeMap;

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Redirect, Response};
use axum::routing::{get, post};
use looptake_core::OAuthScope;
use looptake_db::oauth::{Client, ClientKind, Exchange, NewClient, NewToken, TokenKind};
use serde_json::json;
use uuid::Uuid;

use crate::oauth::{
    self as rules, ClientProblem, OAuthError, authenticate_client, no_store, presented_client,
};
use crate::ratelimit::Group;
use crate::state::AppState;

/// The consent page. The authorization endpoint sends the browser here, signed in or not.
pub const CONSENT_PATH: &str = "/app/authorize";

/// The discovery documents may be cached this long, in seconds.
const DISCOVERY_MAX_AGE: &str = "public, max-age=3600";

/// `/.well-known/*` and `/oauth/*`.
pub fn router(state: &AppState) -> Router<AppState> {
    let discovery = Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_server),
        )
        .route(
            "/.well-known/openid-configuration",
            get(authorization_server),
        );
    // Each writes a row before anyone has signed in.
    let connect = Router::new()
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize));
    let token = Router::new()
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke));

    Router::new()
        .merge(discovery)
        .merge(crate::routes::limited(connect, state, Group::Connect))
        .merge(crate::routes::limited(token, state, Group::Token))
}

fn discovery_json(body: &serde_json::Value) -> Response {
    let mut response = axum::Json(body).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(DISCOVERY_MAX_AGE),
    );
    response
}

/// The protected resource metadata for `/mcp`.
#[must_use]
pub fn protected_resource_document(state: &AppState) -> serde_json::Value {
    let issuer = rules::issuer(state);
    json!({
        "resource": rules::resource(state),
        "authorization_servers": [issuer],
        "scopes_supported": OAuthScope::ALL.map(OAuthScope::as_str),
        "bearer_methods_supported": ["header"],
        "resource_name": "Looptake",
        "resource_documentation": format!("{issuer}/developers/docs/mcp"),
    })
}

/// The authorization server metadata.
#[must_use]
pub fn authorization_server_document(state: &AppState) -> serde_json::Value {
    let issuer = rules::issuer(state);
    json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "registration_endpoint": format!("{issuer}/oauth/register"),
        "revocation_endpoint": format!("{issuer}/oauth/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": rules::GRANT_TYPES,
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": rules::AUTH_METHODS,
        "revocation_endpoint_auth_methods_supported": rules::AUTH_METHODS,
        "scopes_supported": OAuthScope::ALL.map(OAuthScope::as_str),
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
        "service_documentation": format!("{issuer}/developers/docs/mcp"),
    })
}

async fn protected_resource(State(state): State<AppState>) -> Response {
    discovery_json(&protected_resource_document(&state))
}

async fn authorization_server(State(state): State<AppState>) -> Response {
    discovery_json(&authorization_server_document(&state))
}

// ─────────────────────────────── registration ───────────────────────────────

/// RFC 7591 client metadata. Unknown members are ignored, as §2 requires.
#[derive(Debug, Default, serde::Deserialize)]
struct Registration {
    redirect_uris: Option<Vec<String>>,
    client_name: Option<String>,
    client_uri: Option<String>,
    logo_uri: Option<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
    token_endpoint_auth_method: Option<String>,
}

fn invalid_metadata(description: &'static str) -> OAuthError {
    OAuthError::bad("invalid_client_metadata", description)
}

/// `POST /oauth/register`.
async fn register(State(state): State<AppState>, body: axum::body::Bytes) -> Response {
    match register_client(&state, &body).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn register_client(state: &AppState, body: &[u8]) -> Result<Response, OAuthError> {
    let metadata: Registration = serde_json::from_slice(body)
        .map_err(|_| invalid_metadata("The body must be a JSON object of client metadata."))?;

    let redirect_uris = metadata.redirect_uris.unwrap_or_default();
    if redirect_uris.is_empty() || redirect_uris.len() > rules::MAX_REDIRECT_URIS {
        return Err(OAuthError::bad(
            "invalid_redirect_uri",
            "redirect_uris must list 1 to 10 URIs.",
        ));
    }
    for uri in &redirect_uris {
        rules::check_redirect_uri(uri)
            .map_err(|reason| OAuthError::bad("invalid_redirect_uri", reason))?;
    }
    let grant_types = rules::check_grant_types(
        metadata.grant_types.as_deref(),
        metadata.response_types.as_deref(),
    )
    .map_err(invalid_metadata)?;
    // RFC 7591 §2: the default is `client_secret_basic`.
    let method = metadata
        .token_endpoint_auth_method
        .unwrap_or_else(|| "client_secret_basic".to_owned());
    if !rules::AUTH_METHODS.contains(&method.as_str()) {
        return Err(invalid_metadata(
            "token_endpoint_auth_method must be none, client_secret_post or client_secret_basic.",
        ));
    }
    for (raw, field) in [
        (&metadata.client_uri, "client_uri"),
        (&metadata.logo_uri, "logo_uri"),
    ] {
        if raw.is_some() && rules::display_url(raw.as_deref()).is_none() {
            return Err(invalid_metadata(if field == "logo_uri" {
                "logo_uri must be an https URL."
            } else {
                "client_uri must be an https URL."
            }));
        }
    }

    let (client_id, _) = rules::mint(state.entropy.as_ref(), rules::CLIENT_PREFIX);
    let secret =
        (method != "none").then(|| rules::mint(state.entropy.as_ref(), rules::SECRET_PREFIX));
    let client = state
        .store
        .register_oauth_client(NewClient {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            client_id,
            kind: ClientKind::Registered,
            client_name: rules::display_name(metadata.client_name.as_deref()),
            client_uri: rules::display_url(metadata.client_uri.as_deref()),
            logo_uri: rules::display_url(metadata.logo_uri.as_deref()),
            redirect_uris,
            grant_types,
            token_endpoint_auth_method: method,
            secret_hash: secret.as_ref().map(|(_, hash)| hash.clone()),
            fetched_at: None,
        })
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "client registration failed");
            OAuthError::server()
        })?;

    let mut body = json!({
        "client_id": client.client_id,
        "client_id_issued_at": client.created_at.timestamp(),
        "redirect_uris": client.redirect_uris,
        "grant_types": client.grant_types,
        "response_types": ["code"],
        "token_endpoint_auth_method": client.token_endpoint_auth_method,
    });
    if let Some(object) = body.as_object_mut() {
        for (name, value) in [
            ("client_name", &client.client_name),
            ("client_uri", &client.client_uri),
            ("logo_uri", &client.logo_uri),
        ] {
            if let Some(value) = value {
                object.insert(name.to_owned(), json!(value));
            }
        }
        if let Some((secret, _)) = secret {
            object.insert("client_secret".to_owned(), json!(secret));
            object.insert("client_secret_expires_at".to_owned(), json!(0));
        }
    }
    let mut response = (StatusCode::CREATED, axum::Json(body)).into_response();
    no_store(response.headers_mut());
    Ok(response)
}

// ─────────────────────────────── authorization ───────────────────────────────

/// Query or form parameters, with any name that came more than once listed apart (RFC 6749 §3.1:
/// a parameter must not repeat).
#[derive(Debug, Default)]
struct Params {
    values: BTreeMap<String, String>,
    repeated: Vec<String>,
}

impl Params {
    fn parse(raw: &[u8]) -> Self {
        let mut params = Self::default();
        for (name, value) in url::form_urlencoded::parse(raw) {
            let name = name.into_owned();
            match params.values.entry(name) {
                std::collections::btree_map::Entry::Occupied(entry) => {
                    params.repeated.push(entry.key().clone());
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(value.into_owned());
                }
            }
        }
        params
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    fn repeats(&self, name: &str) -> bool {
        self.repeated.iter().any(|repeated| repeated == name)
    }
}

/// Send the browser to the consent page's error state. Used whenever the redirect URI cannot be
/// trusted, so nothing is sent to it.
fn error_page(state: &AppState, code: &'static str) -> Response {
    let target = format!("{}{CONSENT_PATH}?error={code}", rules::issuer(state));
    let mut response = Redirect::to(&target).into_response();
    no_store(response.headers_mut());
    response
}

/// Send the error to the client, as RFC 6749 §4.1.2.1 says, now that the redirect URI is trusted.
fn error_redirect(
    state: &AppState,
    redirect_uri: &str,
    code: &str,
    description: &str,
    client_state: Option<&str>,
) -> Response {
    let mut params = vec![("error", code), ("error_description", description)];
    if let Some(value) = client_state {
        params.push(("state", value));
    }
    let mut response =
        Redirect::to(&rules::redirect_with(state, redirect_uri, &params)).into_response();
    no_store(response.headers_mut());
    response
}

/// `GET /oauth/authorize`.
async fn authorize(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let params = Params::parse(query.unwrap_or_default().as_bytes());

    // Until the client and the redirect URI are known, an error goes to our own page.
    if params.repeats("client_id") || params.repeats("redirect_uri") {
        return error_page(&state, "invalid_request");
    }
    let Some(client_id) = params.get("client_id") else {
        return error_page(&state, "unknown_client");
    };
    let client = match rules::resolve_client(&state, client_id).await {
        Ok(client) => client,
        Err(ClientProblem::Unknown) => return error_page(&state, "unknown_client"),
        Err(ClientProblem::Metadata) => return error_page(&state, "client_metadata"),
        Err(ClientProblem::Internal) => return error_page(&state, "server_error"),
    };
    let redirect_uri = match params.get("redirect_uri") {
        Some(presented) => match rules::matching_redirect(&client.redirect_uris, presented) {
            // The URI as presented: a loopback one carries the port the app is listening on.
            Some(_) => presented.to_owned(),
            None => return error_page(&state, "invalid_redirect"),
        },
        None => match client.redirect_uris.as_slice() {
            [only] => only.clone(),
            _ => return error_page(&state, "invalid_redirect"),
        },
    };

    let client_state = params.get("state");
    let fail = |code: &str, description: &str| {
        error_redirect(&state, &redirect_uri, code, description, client_state)
    };
    if let Some(name) = params.repeated.first() {
        tracing::debug!(parameter = %name, "authorization request repeats a parameter");
        return fail("invalid_request", "A parameter appears more than once.");
    }
    if params.get("response_type") != Some("code") {
        return fail("unsupported_response_type", "response_type must be code.");
    }
    if !client
        .grant_types
        .iter()
        .any(|grant| grant == "authorization_code")
    {
        return fail(
            "unauthorized_client",
            "This client may not use the authorization code grant.",
        );
    }
    let Some(client_state) = client_state.filter(|value| value.len() <= rules::MAX_STATE_LEN)
    else {
        return fail("invalid_request", "state is required.");
    };
    if params.get("code_challenge_method") != Some("S256") {
        return fail(
            "invalid_request",
            "PKCE is required: code_challenge_method must be S256.",
        );
    }
    let Some(challenge) = params
        .get("code_challenge")
        .filter(|value| rules::is_challenge(value))
    else {
        return fail(
            "invalid_request",
            "code_challenge must be an S256 challenge.",
        );
    };
    let resource = rules::resource(&state);
    if params
        .get("resource")
        .is_some_and(|asked| !resource_matches(asked, &resource))
    {
        return fail(
            "invalid_target",
            "resource must be this server's MCP endpoint.",
        );
    }
    let words = rules::requested_scopes(params.get("scope"));

    let now = state.clock.now();
    let request = match state
        .store
        .create_oauth_request(
            looptake_db::oauth::Request {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                client: client.id,
                redirect_uri: redirect_uri.clone(),
                scopes: rules::scope_strings(&words),
                state: client_state.to_owned(),
                code_challenge: challenge.to_owned(),
                resource,
                expires_at: now + chrono::Duration::minutes(rules::REQUEST_TTL_MINUTES),
                created_at: now,
            },
            now,
        )
        .await
    {
        Ok(request) => request,
        Err(error) => {
            tracing::error!(error = %error, "authorization request could not be stored");
            return fail(
                "server_error",
                "The request could not be stored. Try again.",
            );
        }
    };

    let consent = format!("{CONSENT_PATH}?request={}", request.id);
    let target = if crate::extract::resolve_session(&headers, &state)
        .await
        .is_ok()
    {
        consent
    } else {
        format!(
            "/app/sign-in?next={}",
            percent_encoding::utf8_percent_encode(&consent, percent_encoding::NON_ALPHANUMERIC)
        )
    };
    let mut response = Redirect::to(&format!("{}{target}", rules::issuer(&state))).into_response();
    no_store(response.headers_mut());
    response
}

/// Whether a `resource` parameter names the MCP endpoint. A trailing slash is the same resource.
fn resource_matches(asked: &str, resource: &str) -> bool {
    asked.trim_end_matches('/') == resource
}

// ─────────────────────────────── token ───────────────────────────────

/// Read a token or revocation request body: form-encoded as RFC 6749 says, or a JSON object of
/// strings, which some clients send.
fn token_params(headers: &HeaderMap, body: &[u8]) -> Result<Params, OAuthError> {
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    if !json {
        return Ok(Params::parse(body));
    }
    let object: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(body)
        .map_err(|_| OAuthError::bad("invalid_request", "The body could not be read."))?;
    let mut params = Params::default();
    for (name, value) in object {
        if let serde_json::Value::String(text) = value {
            params.values.insert(name, text);
        }
    }
    Ok(params)
}

fn invalid_grant(description: &'static str) -> OAuthError {
    OAuthError::bad("invalid_grant", description)
}

/// `POST /oauth/token`.
async fn token(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match exchange(&state, &headers, &body).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn exchange(
    state: &AppState,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, OAuthError> {
    let params = token_params(headers, body)?;
    if !params.repeated.is_empty() {
        return Err(OAuthError::bad(
            "invalid_request",
            "A parameter appears more than once.",
        ));
    }
    let presented = presented_client(
        headers,
        params.get("client_id"),
        params.get("client_secret"),
    )?;
    let client = authenticate_client(state, &presented).await?;
    match params.get("grant_type") {
        Some("authorization_code") => code_grant(state, &client, &params).await,
        Some("refresh_token") => refresh_grant(state, &client, &params).await,
        Some(_) => Err(OAuthError::bad(
            "unsupported_grant_type",
            "grant_type must be authorization_code or refresh_token.",
        )),
        None => Err(OAuthError::bad(
            "invalid_request",
            "grant_type is required.",
        )),
    }
}

/// Whether the person behind a grant can still act for its team.
async fn still_a_member(
    state: &AppState,
    team: looptake_core::TeamId,
    user: looptake_core::UserId,
) -> Result<bool, OAuthError> {
    let active = state
        .store
        .find_user(user)
        .await
        .map_err(|_| OAuthError::server())?
        .is_some_and(|row| row.is_active());
    if !active {
        return Ok(false);
    }
    Ok(state
        .store
        .membership(team, user)
        .await
        .map_err(|_| OAuthError::server())?
        .is_some())
}

/// The tokens one exchange issues, and the response that hands them out.
fn issue(
    state: &AppState,
    client: &Client,
    grant: Uuid,
    words: &[OAuthScope],
) -> (Vec<NewToken>, Response) {
    let now = state.clock.now();
    let (access, access_hash) = rules::mint(state.entropy.as_ref(), rules::ACCESS_PREFIX);
    let mut tokens = vec![NewToken {
        id: looptake_core::uuid_v4(state.entropy.as_ref()),
        grant_id: grant,
        kind: TokenKind::Access,
        token_hash: access_hash,
        expires_at: now + chrono::Duration::seconds(rules::ACCESS_TTL_SECONDS),
    }];
    let mut body = json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": rules::ACCESS_TTL_SECONDS,
        "scope": rules::scope_wire(words),
    });
    // A client that did not register the refresh grant gets none.
    if client
        .grant_types
        .iter()
        .any(|grant| grant == "refresh_token")
    {
        let (refresh, refresh_hash) = rules::mint(state.entropy.as_ref(), rules::REFRESH_PREFIX);
        tokens.push(NewToken {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            grant_id: grant,
            kind: TokenKind::Refresh,
            token_hash: refresh_hash,
            expires_at: now + chrono::Duration::days(rules::REFRESH_TTL_DAYS),
        });
        if let Some(object) = body.as_object_mut() {
            object.insert("refresh_token".to_owned(), json!(refresh));
        }
    }
    let mut response = axum::Json(body).into_response();
    no_store(response.headers_mut());
    (tokens, response)
}

async fn code_grant(
    state: &AppState,
    client: &Client,
    params: &Params,
) -> Result<Response, OAuthError> {
    let code = params
        .get("code")
        .ok_or(OAuthError::bad("invalid_request", "code is required."))?;
    let verifier = params.get("code_verifier").ok_or(OAuthError::bad(
        "invalid_request",
        "code_verifier is required: PKCE is mandatory.",
    ))?;
    let code_hash = crate::crypto::digest(code);
    let record = state
        .store
        .find_oauth_code(&code_hash)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "code lookup failed");
            OAuthError::server()
        })?
        .ok_or(invalid_grant("The code is not valid."))?;

    // Checked before the code is spent, so a stolen code without its verifier burns nothing.
    if record.client != client.id {
        return Err(invalid_grant("The code was issued to another client."));
    }
    if params
        .get("redirect_uri")
        .is_some_and(|uri| uri != record.redirect_uri)
    {
        return Err(invalid_grant(
            "redirect_uri does not match the authorization request.",
        ));
    }
    if params
        .get("resource")
        .is_some_and(|asked| !resource_matches(asked, &record.resource))
    {
        return Err(OAuthError::bad(
            "invalid_target",
            "resource must be this server's MCP endpoint.",
        ));
    }
    if !rules::pkce_matches(verifier, &record.code_challenge) {
        return Err(invalid_grant("code_verifier does not match the challenge."));
    }
    let now = state.clock.now();
    let replayed = record.used_at.is_some();
    if !replayed && (record.expires_at <= now || record.grant_revoked_at.is_some()) {
        return Err(invalid_grant("The code has expired."));
    }
    if !replayed && !still_a_member(state, record.team_id, record.user_id).await? {
        return Err(invalid_grant(
            "The account behind this code can no longer sign in.",
        ));
    }

    let words = rules::stored_scopes(&record.scopes);
    let (tokens, response) = issue(state, client, record.grant_id, &words);
    let outcome = state
        .store
        .exchange_oauth_code(record.team_id, &code_hash, record.grant_id, tokens, now)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "code exchange failed");
            OAuthError::server()
        })?;
    match outcome {
        Exchange::Issued => Ok(response),
        Exchange::Replayed => {
            tracing::warn!(grant = %record.grant_id, "an authorization code was used twice; grant revoked");
            Err(invalid_grant("The code has already been used."))
        }
    }
}

async fn refresh_grant(
    state: &AppState,
    client: &Client,
    params: &Params,
) -> Result<Response, OAuthError> {
    let presented = params.get("refresh_token").ok_or(OAuthError::bad(
        "invalid_request",
        "refresh_token is required.",
    ))?;
    if !client
        .grant_types
        .iter()
        .any(|grant| grant == "refresh_token")
    {
        return Err(OAuthError::bad(
            "unauthorized_client",
            "This client may not use the refresh token grant.",
        ));
    }
    let record = state
        .store
        .authenticate_oauth_token(&crate::crypto::digest(presented))
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "refresh token lookup failed");
            OAuthError::server()
        })?
        .filter(|record| record.kind == TokenKind::Refresh)
        .ok_or(invalid_grant("The refresh token is not valid."))?;
    if record.client != client.id {
        return Err(invalid_grant(
            "The refresh token was issued to another client.",
        ));
    }
    let words = rules::stored_scopes(&record.scopes);
    if let Some(asked) = params.get("scope") {
        let wider = asked
            .split_ascii_whitespace()
            .filter_map(OAuthScope::parse)
            .any(|word| !words.contains(&word));
        if wider {
            return Err(OAuthError::bad(
                "invalid_scope",
                "A refresh cannot add scopes to the grant.",
            ));
        }
    }
    let now = state.clock.now();
    let replayed = record.used_at.is_some();
    if !replayed
        && (record.revoked_at.is_some()
            || record.grant_revoked_at.is_some()
            || record.expires_at <= now)
    {
        return Err(invalid_grant(
            "The refresh token has expired or was revoked.",
        ));
    }
    if !replayed && !still_a_member(state, record.team_id, record.user_id).await? {
        return Err(invalid_grant(
            "The account behind this grant can no longer sign in.",
        ));
    }

    let (tokens, response) = issue(state, client, record.grant_id, &words);
    let outcome = state
        .store
        .rotate_oauth_refresh(record.team_id, record.id, record.grant_id, tokens, now)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "refresh rotation failed");
            OAuthError::server()
        })?;
    match outcome {
        Exchange::Issued => Ok(response),
        Exchange::Replayed => {
            tracing::warn!(grant = %record.grant_id, "a refresh token was used twice; grant revoked");
            Err(invalid_grant("The refresh token has already been used."))
        }
    }
}

// ─────────────────────────────── revocation ───────────────────────────────

/// `POST /oauth/revoke`. 200 whether or not the token was known (RFC 7009 §2.2).
async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match revoke_token(&state, &headers, &body).await {
        Ok(()) => {
            let mut response = StatusCode::OK.into_response();
            no_store(response.headers_mut());
            response
        }
        Err(error) => error.into_response(),
    }
}

async fn revoke_token(
    state: &AppState,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(), OAuthError> {
    let params = token_params(headers, body)?;
    let presented = presented_client(
        headers,
        params.get("client_id"),
        params.get("client_secret"),
    )?;
    let client = authenticate_client(state, &presented).await?;
    let token = params
        .get("token")
        .ok_or(OAuthError::bad("invalid_request", "token is required."))?;
    if !token.starts_with(rules::ACCESS_PREFIX) && !token.starts_with(rules::REFRESH_PREFIX) {
        return Ok(());
    }
    let Some(record) = state
        .store
        .authenticate_oauth_token(&crate::crypto::digest(token))
        .await
        .map_err(|_| OAuthError::server())?
    else {
        return Ok(());
    };
    // Another client's token is left alone, and the answer is the same.
    if record.client != client.id {
        return Ok(());
    }
    let now = state.clock.now();
    let result = match record.kind {
        // A refresh token ends the grant and every access token under it (RFC 7009 §2.1).
        TokenKind::Refresh => {
            state
                .store
                .revoke_oauth_grant(record.team_id, record.grant_id, now)
                .await
        }
        TokenKind::Access => {
            state
                .store
                .revoke_oauth_token(record.team_id, record.id, now)
                .await
        }
    };
    result.map_err(|error| {
        tracing::error!(error = %error, "revocation failed");
        OAuthError::server()
    })
}

#[cfg(test)]
mod tests;
