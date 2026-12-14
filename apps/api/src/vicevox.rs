//! The team's `ViceVox` connection, as the session API and `/api/v1` show and change it.
//!
//! One connection per team, made with OAuth (the person approves Looptake in `ViceVox`) or with a
//! pasted API key. The instance registers itself with `ViceVox` once, on the first OAuth start, with
//! the redirect URI on its public address. `looptake_providers::Connector` seals, refreshes and
//! revokes; this module decides what a person sees.

use chrono::{DateTime, Duration, Utc};
use looptake_core::{
    Connection, ConnectionMethod, ConnectionState, Credential, OAuthClient, TeamId, UserId,
    VICEVOX_POSTING_SCOPES, VICEVOX_SCOPES,
};
use looptake_db::vicevox::NewConnection;
use looptake_providers::{ApiKey, ConnectionError, ProviderError};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::ApiError;
use crate::state::AppState;

/// Where `ViceVox` sends the browser back, under the public address.
pub const CALLBACK_PATH: &str = "/api/session/vicevox/oauth/callback";

/// The cookie that keeps a started authorization until the browser comes back.
pub const PENDING_COOKIE: &str = "looptake_vicevox_oauth";

/// The path the pending cookie is sent to: the start and the callback, nothing else.
pub const PENDING_PATH: &str = "/api/session/vicevox/oauth";

/// How long a person has to approve in `ViceVox`. `ViceVox` keeps a code for as long.
pub const PENDING_MINUTES: i64 = 10;

/// Where the browser goes back to when the start named no page.
pub const DEFAULT_RETURN: &str = "/app/accounts";

/// The longest `returnTo` kept.
const MAX_RETURN_LEN: usize = 512;

/// The refusal when a key does not look like a `ViceVox` API key.
const NOT_A_KEY: &str = "Enter a ViceVox API key. It starts with btk1_.";

/// The status of the team's connection.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `None` when the team has never connected, or disconnected.
    pub connection: Option<ConnectionView>,
    /// Whether this instance can connect with OAuth.
    pub oauth: OAuthAvailability,
}

/// One connection, without its secrets.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionView {
    /// `oauth` or `key`.
    pub method: &'static str,
    /// `connected` or `needsReconnect`.
    pub status: &'static str,
    /// The `ViceVox` organization's name, when `ViceVox` said it.
    pub organization: Option<String>,
    /// The permissions it holds.
    pub scopes: Vec<String>,
    /// The permissions Looptake asks for and did not get.
    pub missing_scopes: Vec<&'static str>,
    /// Why it needs a reconnect.
    pub message: Option<String>,
    /// When it was made.
    pub connected_at: DateTime<Utc>,
}

/// Whether OAuth works on this instance, and why not.
#[derive(Debug, Serialize)]
pub struct OAuthAvailability {
    /// `false` when `ViceVox` cannot redirect to this instance.
    pub available: bool,
    /// Why not, in words a person can act on.
    pub reason: Option<&'static str>,
}

fn view(connection: &Connection) -> ConnectionView {
    let (status, message) = match &connection.state {
        ConnectionState::Connected(_) => ("connected", None),
        ConnectionState::NeedsReconnect { reason, .. } => ("needsReconnect", Some(reason.clone())),
    };
    ConnectionView {
        method: match connection.method() {
            ConnectionMethod::OAuth => "oauth",
            ConnectionMethod::ApiKey => "key",
        },
        status,
        organization: connection.organization.clone(),
        scopes: connection.scopes.clone(),
        missing_scopes: looptake_core::vicevox::missing_scopes(&connection.scopes),
        message,
        connected_at: connection.connected_at,
    }
}

/// The redirect URI this instance registers and sends.
#[must_use]
pub fn redirect_uri(state: &AppState) -> String {
    format!("{}{CALLBACK_PATH}", state.config.public_url)
}

/// Why `ViceVox` cannot redirect to `public_url`, or `None` when it can. `ViceVox` takes https,
/// or http on a loopback or private network host (RFC 1918, IPv6 ULA, `.local`).
#[must_use]
pub fn oauth_blocker(public_url: &str) -> Option<&'static str> {
    let Ok(url) = Url::parse(public_url) else {
        return Some("This instance has no valid public address. Use an API key.");
    };
    let private = match url.host() {
        Some(url::Host::Domain(name)) => {
            name == "localhost"
                || name.strip_suffix(".local").is_some_and(|label| {
                    !label.is_empty()
                        && label.split('.').all(|part| {
                            !part.is_empty()
                                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                })
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        None => false,
    };
    match url.scheme() {
        "https" => None,
        "http" if private => None,
        _ => Some(
            "ViceVox can send you back only to an https address or a private network address, and this instance uses public http. Use an API key, or serve Looptake over https.",
        ),
    }
}

/// The team's connection status.
///
/// # Errors
///
/// A store failure.
pub async fn status(state: &AppState, team: TeamId) -> Result<Status, ApiError> {
    let connection = state.store.connection(team).await?;
    let blocker = oauth_blocker(&state.config.public_url);
    Ok(Status {
        connection: connection.as_ref().map(view),
        oauth: OAuthAvailability {
            available: blocker.is_none(),
            reason: blocker,
        },
    })
}

/// The access token for `team`, refreshed when due.
///
/// # Errors
///
/// [`ApiError::Invalid`] with what to do when the team has no working connection.
pub async fn access_token(state: &AppState, team: TeamId) -> Result<ApiKey, ApiError> {
    state
        .connector
        .access_token(state.store.as_ref(), team)
        .await
        .map_err(|error| match error {
            ConnectionError::Provider(error) => provider_refusal(&error),
            ConnectionError::Store(error) => error.into(),
        })
}

/// What a person reads when a `ViceVox` call fails.
#[must_use]
pub fn provider_refusal(error: &ProviderError) -> ApiError {
    match error {
        ProviderError::Config(looptake_providers::NOT_CONNECTED) => {
            ApiError::Invalid(looptake_providers::NOT_CONNECTED)
        }
        ProviderError::Config(looptake_providers::RECONNECT) => {
            ApiError::Invalid(looptake_providers::RECONNECT)
        }
        ProviderError::Unauthorized { .. } => ApiError::Invalid(looptake_providers::REFUSED),
        ProviderError::Rejected { status: 403, .. } => ApiError::Invalid(
            "ViceVox did not give Looptake permission to read accounts, upload media and post. Connect again and allow them.",
        ),
        _ => ApiError::Invalid("Looptake could not reach ViceVox. Try again."),
    }
}

/// Connect the team with a pasted API key, replacing any connection.
///
/// The key is checked with `ViceVox` first. A key without the permissions to post is refused.
///
/// # Errors
///
/// [`ApiError::Invalid`] for a key that is malformed, refused or too narrow.
pub async fn connect_api_key(
    state: &AppState,
    team: TeamId,
    actor: Option<UserId>,
    raw: &str,
) -> Result<Status, ApiError> {
    let key = parse_key(raw)?;
    let identity = state
        .vicevox
        .identity(&key)
        .await
        .map_err(|error| match error {
            ProviderError::Unauthorized { .. } => ApiError::Invalid("ViceVox refused the API key."),
            other => provider_refusal(&other),
        })?;
    if !identity.scopes.is_empty()
        && VICEVOX_POSTING_SCOPES
            .iter()
            .any(|needed| !identity.scopes.iter().any(|held| held == needed))
    {
        return Err(ApiError::Invalid(
            "Give the ViceVox key the content_read, content_write and content_publish permissions.",
        ));
    }
    let credential = state.connector.api_key(team, &key)?;
    replace(
        state,
        team,
        &NewConnection {
            credential: &credential,
            scopes: &identity.scopes,
            organization: identity.organization.as_deref(),
            connected_by: actor,
            connected_at: state.clock.now(),
        },
    )
    .await?;
    status(state, team).await
}

/// Store a new connection, then revoke the grant it replaced so no unused grant stays in `ViceVox`.
async fn replace(state: &AppState, team: TeamId, new: &NewConnection<'_>) -> Result<(), ApiError> {
    let previous = state.store.connection(team).await?;
    state.store.save_vicevox_connection(team, new).await?;
    if let Some(credential) = previous.as_ref().and_then(Connection::credential) {
        revoke_quietly(state, team, credential).await;
    }
    Ok(())
}

/// End Looptake's access in `ViceVox` and forget the connection. Accounts keep their rows and post
/// again once the team connects again.
///
/// # Errors
///
/// A store failure. A `ViceVox` that cannot be reached is logged, not returned: the connection is
/// gone here either way.
pub async fn disconnect(state: &AppState, team: TeamId) -> Result<Status, ApiError> {
    let previous = state.store.connection(team).await?;
    state.store.delete_vicevox_connection(team).await?;
    if let Some(credential) = previous.as_ref().and_then(Connection::credential) {
        revoke_quietly(state, team, credential).await;
    }
    status(state, team).await
}

async fn revoke_quietly(state: &AppState, team: TeamId, credential: &Credential) {
    if let Err(error) = state.connector.revoke(team, credential).await {
        tracing::warn!(%team, %error, "could not revoke a ViceVox grant");
    }
}

fn parse_key(raw: &str) -> Result<ApiKey, ApiError> {
    let value = raw.trim();
    if !value.starts_with("btk1_")
        || value.len() != 60
        || !value.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(ApiError::Invalid(NOT_A_KEY));
    }
    ApiKey::new(value).map_err(|_| ApiError::Invalid(NOT_A_KEY))
}

// ─────────────────────────────── OAuth ───────────────────────────────

/// What a started authorization keeps, sealed in a cookie bound to the team and the person.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    state: String,
    verifier: String,
    return_to: String,
    expires_at: DateTime<Utc>,
}

/// A started authorization: where to send the browser and the cookie to set.
#[derive(Debug)]
pub struct Started {
    /// The `ViceVox` consent page.
    pub authorize_url: String,
    /// The sealed pending authorization, the cookie's value.
    pub cookie: String,
}

/// The page to return to: an app path, never another site. Anything else is the Accounts page.
#[must_use]
pub fn return_path(requested: Option<&str>) -> String {
    requested
        .filter(|path| {
            (*path == "/app" || path.starts_with("/app/"))
                && path.len() <= MAX_RETURN_LEN
                && !path.contains("//")
                && !path.contains('\\')
                && path.bytes().all(|b| b.is_ascii_graphic())
        })
        .unwrap_or(DEFAULT_RETURN)
        .to_owned()
}

/// `path` with `vicevox=<code>` added, for the page to say how the connection went.
#[must_use]
pub fn with_result(path: &str, code: &str) -> String {
    let separator = if path.contains('?') { '&' } else { '?' };
    let (base, fragment) = path
        .split_once('#')
        .map_or((path, None), |(base, f)| (base, Some(f)));
    let mut out = format!("{base}{separator}vicevox={code}");
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

/// The client this instance registered with `ViceVox`, registering it on first use.
async fn client(state: &AppState) -> Result<OAuthClient, ApiError> {
    let oauth = state.connector.oauth();
    let redirect = redirect_uri(state);
    if let Some(client) = state
        .store
        .vicevox_client(oauth.issuer(), &redirect)
        .await?
    {
        return Ok(client);
    }
    let client_uri = state
        .config
        .public_url
        .starts_with("https://")
        .then_some(state.config.public_url.as_str());
    let registration = oauth
        .register(&redirect, client_uri)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "ViceVox refused to register this instance");
            match error {
                ProviderError::Rejected { .. } => ApiError::Invalid(
                    "ViceVox did not accept this instance's address. Use an API key.",
                ),
                ProviderError::RateLimited { .. } => {
                    ApiError::Invalid("ViceVox is busy. Try again in an hour, or use an API key.")
                }
                _ => ApiError::Invalid("Looptake could not reach ViceVox. Try again."),
            }
        })?;
    let client = state.connector.client(&registration, &redirect)?;
    Ok(state
        .store
        .save_vicevox_client(oauth.issuer(), &client)
        .await?)
}

/// Start an authorization for `user` on `team`.
///
/// # Errors
///
/// [`ApiError::Invalid`] when this instance cannot use OAuth or `ViceVox` cannot be reached.
pub async fn start(
    state: &AppState,
    team: TeamId,
    user: UserId,
    return_to: Option<&str>,
) -> Result<Started, ApiError> {
    if let Some(reason) = oauth_blocker(&state.config.public_url) {
        return Err(ApiError::Invalid(reason));
    }
    let client = client(state).await?;
    let started = state
        .connector
        .oauth()
        .authorize(
            &client.client_id,
            &client.redirect_uri,
            &VICEVOX_SCOPES,
            state.entropy.as_ref(),
        )
        .await
        .map_err(|error| {
            tracing::warn!(%error, "could not start a ViceVox authorization");
            ApiError::Invalid("Looptake could not reach ViceVox. Try again.")
        })?;
    let pending = Pending {
        state: started.state,
        verifier: started.verifier.expose().to_owned(),
        return_to: return_path(return_to),
        expires_at: state.clock.now() + Duration::minutes(PENDING_MINUTES),
    };
    let plaintext = serde_json::to_string(&pending)
        .map_err(|_| ApiError::Invalid("Looptake could not start the connection. Try again."))?;
    let cookie = state
        .connector
        .seal_pending(team, user, &plaintext)?
        .into_string();
    Ok(Started {
        authorize_url: started.url,
        cookie,
    })
}

/// What the callback's query carries.
#[derive(Debug, Default, Deserialize)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
}

/// How a callback ended, as the `vicevox` code the page reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Connected,
    /// The person did not approve, or may not approve.
    Denied,
    /// No pending authorization, or it is older than [`PENDING_MINUTES`].
    Expired,
    /// Anything else: a mismatched state, a refused code, an unreachable `ViceVox`.
    Failed,
}

impl Outcome {
    /// The code the page reads.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::Failed => "failed",
        }
    }
}

/// Finish an authorization: check the callback against the pending one, exchange the code and
/// store the connection. Answers the outcome and the page to go back to.
pub async fn finish(
    state: &AppState,
    team: TeamId,
    user: UserId,
    cookie: Option<&str>,
    callback: &Callback,
) -> (Outcome, String) {
    let pending = cookie.and_then(|sealed| {
        let opened = state
            .connector
            .open_pending(team, user, &looptake_core::SealedToken::from_stored(sealed))
            .ok()?;
        serde_json::from_str::<Pending>(opened.expose()).ok()
    });
    let Some(pending) = pending else {
        return (Outcome::Expired, DEFAULT_RETURN.to_owned());
    };
    let outcome = finish_pending(state, team, user, &pending, callback).await;
    (outcome, pending.return_to)
}

async fn finish_pending(
    state: &AppState,
    team: TeamId,
    user: UserId,
    pending: &Pending,
    callback: &Callback,
) -> Outcome {
    if pending.expires_at <= state.clock.now() {
        return Outcome::Expired;
    }
    let same_state = callback.state.as_deref().is_some_and(|presented| {
        crate::crypto::constant_time_eq(presented.as_bytes(), pending.state.as_bytes())
    });
    if !same_state {
        return Outcome::Failed;
    }
    let oauth = state.connector.oauth();
    if callback
        .iss
        .as_deref()
        .is_some_and(|iss| iss.trim_end_matches('/') != oauth.issuer())
    {
        return Outcome::Failed;
    }
    if let Some(error) = &callback.error {
        tracing::info!(%team, error, "the ViceVox authorization was not approved");
        return if error == "access_denied" {
            Outcome::Denied
        } else {
            Outcome::Failed
        };
    }
    let Some(code) = callback.code.as_deref() else {
        return Outcome::Failed;
    };
    match connect_code(state, team, user, code, &pending.verifier).await {
        Ok(()) => Outcome::Connected,
        Err(error) => {
            tracing::warn!(%team, error = %error, "could not finish a ViceVox authorization");
            Outcome::Failed
        }
    }
}

async fn connect_code(
    state: &AppState,
    team: TeamId,
    user: UserId,
    code: &str,
    verifier: &str,
) -> Result<(), ApiError> {
    let oauth = state.connector.oauth();
    let client = state
        .store
        .vicevox_client(oauth.issuer(), &redirect_uri(state))
        .await?
        .ok_or(ApiError::NotFound)?;
    let verifier = ApiKey::new(verifier)?;
    let (grant, scopes) = state
        .connector
        .exchange(team, &client, code, &verifier)
        .await?;
    let credential = Credential::OAuth(grant);
    let access = state.connector.open_access(team, &credential)?;
    // The name is a nicety: without it the connection still works.
    let organization = match state.vicevox.identity(&access).await {
        Ok(identity) => identity.organization,
        Err(error) => {
            tracing::warn!(%team, %error, "could not read the ViceVox organization");
            None
        }
    };
    replace(
        state,
        team,
        &NewConnection {
            credential: &credential,
            scopes: &scopes,
            organization: organization.as_deref(),
            connected_by: Some(user),
            connected_at: state.clock.now(),
        },
    )
    .await
}

#[cfg(test)]
mod tests;
