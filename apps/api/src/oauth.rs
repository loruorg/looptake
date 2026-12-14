//! OAuth 2.1 for the hosted MCP server: the rules, apart from the routes.
//!
//! The issuer is the public origin and the one protected resource is `<origin>/mcp`, both derived
//! from `LOOPTAKE_PUBLIC_URL`. Credentials are opaque random strings with a recognisable prefix,
//! stored as SHA-256. PKCE is S256 only. A client is either registered (RFC 7591) or names an https
//! URL whose JSON metadata we read (Client ID Metadata Documents), through the same address guard
//! every customer-chosen URL goes through.

use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use looptake_core::{Entropy, OAuthScope};
use looptake_db::oauth::{Client, ClientKind, NewClient};
use sha2::Digest as _;
use url::Url;

use crate::state::AppState;

/// The access token prefix. The bearer check routes on it.
pub const ACCESS_PREFIX: &str = "lt_oauth_";
/// The refresh token prefix.
pub const REFRESH_PREFIX: &str = "lt_refresh_";
/// The authorization code prefix.
pub const CODE_PREFIX: &str = "lt_code_";
/// The prefix of a `client_id` we issue.
pub const CLIENT_PREFIX: &str = "lt_client_";
/// The prefix of a client secret we issue.
pub const SECRET_PREFIX: &str = "lt_secret_";

/// Bytes of entropy in every credential.
pub const SECRET_BYTES: usize = 32;

/// How long an access token works.
pub const ACCESS_TTL_SECONDS: i64 = 3_600;
/// How long a refresh token works. Each rotation starts a new window.
pub const REFRESH_TTL_DAYS: i64 = 30;
/// How long a code can be exchanged.
pub const CODE_TTL_MINUTES: i64 = 10;
/// How long an authorization request waits for sign-in and a decision.
pub const REQUEST_TTL_MINUTES: i64 = 10;
/// How long a metadata document is trusted before it is read again.
pub const METADATA_TTL_MINUTES: i64 = 60;
/// The largest metadata document read.
pub const MAX_METADATA_BYTES: u64 = 5 * 1024;
/// How long a metadata fetch may take.
pub const METADATA_TIMEOUT: Duration = Duration::from_secs(5);

/// The most redirect URIs one client may register.
pub const MAX_REDIRECT_URIS: usize = 10;
/// The longest URL accepted anywhere in a client's metadata.
pub const MAX_URL_LEN: usize = 2_048;
/// The longest client name kept.
pub const MAX_CLIENT_NAME: usize = 200;
/// The longest `state` accepted.
pub const MAX_STATE_LEN: usize = 1_024;

/// The grant types this server issues for.
pub const GRANT_TYPES: [&str; 2] = ["authorization_code", "refresh_token"];
/// The client authentication methods at the token endpoint.
pub const AUTH_METHODS: [&str; 3] = ["none", "client_secret_post", "client_secret_basic"];

/// Schemes a redirect URI may never use, whatever else it looks like. A browser would run, read or
/// open them in our origin's tab.
const FORBIDDEN_SCHEMES: &[&str] = &[
    "about",
    "blob",
    "data",
    "file",
    "filesystem",
    "ftp",
    "javascript",
    "mailto",
    "sms",
    "tel",
    "vbscript",
    "view-source",
    "ws",
    "wss",
];

/// The authorization server's identifier: the public origin.
#[must_use]
pub fn issuer(state: &AppState) -> String {
    state.config.public_url.trim_end_matches('/').to_owned()
}

/// The protected resource: the hosted MCP endpoint.
#[must_use]
pub fn resource(state: &AppState) -> String {
    format!("{}/mcp", issuer(state))
}

/// Where a client reads the protected resource metadata.
#[must_use]
pub fn resource_metadata_url(state: &AppState) -> String {
    format!("{}/.well-known/oauth-protected-resource/mcp", issuer(state))
}

/// Every scope word, space-separated, as a challenge advertises them.
#[must_use]
pub fn all_scopes_wire() -> String {
    scope_wire(&OAuthScope::ALL)
}

/// Scope words as the wire carries them.
#[must_use]
pub fn scope_wire(words: &[OAuthScope]) -> String {
    words
        .iter()
        .map(|word| word.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words a request asked for, in canonical order.
///
/// Unknown words are ignored (RFC 6749 §3.3 lets the server narrow a request), so a client that
/// also asks for `openid` or `offline_access` still connects; the token response says what was
/// granted. Nothing known, or no `scope` at all, is every word.
#[must_use]
pub fn requested_scopes(raw: Option<&str>) -> Vec<OAuthScope> {
    let asked: Vec<OAuthScope> = raw
        .unwrap_or_default()
        .split_ascii_whitespace()
        .filter_map(OAuthScope::parse)
        .collect();
    let words: Vec<OAuthScope> = OAuthScope::ALL
        .into_iter()
        .filter(|word| asked.contains(word))
        .collect();
    if words.is_empty() {
        OAuthScope::ALL.to_vec()
    } else {
        words
    }
}

/// Stored words back to scopes. A word the code no longer knows is dropped, never widened.
#[must_use]
pub fn stored_scopes(words: &[String]) -> Vec<OAuthScope> {
    OAuthScope::ALL
        .into_iter()
        .filter(|word| words.iter().any(|stored| stored == word.as_str()))
        .collect()
}

/// Words as the tables store them.
#[must_use]
pub fn scope_strings(words: &[OAuthScope]) -> Vec<String> {
    words.iter().map(|word| word.as_str().to_owned()).collect()
}

/// A fresh credential: the string to hand out once, and its SHA-256.
#[must_use]
pub fn mint(entropy: &dyn Entropy, prefix: &str) -> (String, Vec<u8>) {
    let secret = format!("{prefix}{}", entropy.token(SECRET_BYTES));
    let hash = crate::crypto::digest(&secret);
    (secret, hash)
}

/// Whether a PKCE challenge has the S256 shape: 43 characters of unpadded base64url.
#[must_use]
pub fn is_challenge(challenge: &str) -> bool {
    challenge.len() == 43
        && challenge
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Whether `verifier` answers `challenge` under S256 (RFC 7636 §4.6).
#[must_use]
pub fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    let well_formed = (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'));
    if !well_formed {
        return false;
    }
    let computed = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
    crate::crypto::constant_time_eq(computed.as_bytes(), challenge.as_bytes())
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Check one redirect URI a client registers.
///
/// Accepted: https; http on a loopback host (`127.0.0.1`, `[::1]`, `localhost`) for a native app
/// (RFC 8252 §7.3); a private-use scheme such as `com.example.app:/callback` (§7.1). Never a
/// fragment, credentials in the URL, or a scheme a browser would run or open.
///
/// # Errors
///
/// A fixed sentence saying what is wrong.
pub fn check_redirect_uri(raw: &str) -> Result<Url, &'static str> {
    if raw.is_empty() || raw.len() > MAX_URL_LEN {
        return Err("Each redirect URI must be between 1 and 2048 characters.");
    }
    let url = Url::parse(raw).map_err(|_| "A redirect URI is not an absolute URL.")?;
    if url.fragment().is_some() || raw.contains('#') {
        return Err("A redirect URI must not contain a fragment.");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("A redirect URI must not contain a user name or password.");
    }
    match url.scheme() {
        "https" if url.host().is_some() => Ok(url),
        "https" => Err("An https redirect URI needs a host."),
        "http" if is_loopback_host(&url) => Ok(url),
        "http" => {
            Err("An http redirect URI must use a loopback host: 127.0.0.1, [::1] or localhost.")
        }
        scheme if FORBIDDEN_SCHEMES.contains(&scheme) => {
            Err("A redirect URI uses a scheme that cannot carry an authorization response.")
        }
        _ => Ok(url),
    }
}

/// The registered redirect URI `presented` matches, if any.
///
/// Exact string comparison, except that a loopback http URI matches on any port (RFC 8252 §7.3):
/// a native app picks a free port each time.
#[must_use]
pub fn matching_redirect<'a>(registered: &'a [String], presented: &str) -> Option<&'a str> {
    if let Some(exact) = registered.iter().find(|uri| *uri == presented) {
        return Some(exact.as_str());
    }
    let asked = Url::parse(presented).ok()?;
    if asked.scheme() != "http" || !is_loopback_host(&asked) || asked.fragment().is_some() {
        return None;
    }
    registered
        .iter()
        .find(|uri| {
            Url::parse(uri).is_ok_and(|candidate| {
                candidate.scheme() == "http"
                    && is_loopback_host(&candidate)
                    && candidate.host_str() == asked.host_str()
                    && candidate.path() == asked.path()
                    && candidate.query() == asked.query()
            })
        })
        .map(String::as_str)
}

/// What a person is shown as the place a client sends them back to: the host, or the scheme for a
/// private-use URI.
#[must_use]
pub fn redirect_host(uri: &str) -> String {
    match Url::parse(uri) {
        Ok(url) => match url.host_str() {
            Some(host) if matches!(url.scheme(), "http" | "https") => match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            },
            Some(host) => format!("{}://{host}", url.scheme()),
            None => format!("{}:", url.scheme()),
        },
        Err(_) => String::new(),
    }
}

/// `redirect_uri` with authorization response parameters appended, `iss` always among them
/// (RFC 9207).
#[must_use]
pub fn redirect_with(state: &AppState, redirect_uri: &str, params: &[(&str, &str)]) -> String {
    let Ok(mut url) = Url::parse(redirect_uri) else {
        return redirect_uri.to_owned();
    };
    {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in params {
            pairs.append_pair(name, value);
        }
        pairs.append_pair("iss", &issuer(state));
    }
    url.to_string()
}

/// Whether a `client_id` names a metadata document rather than a registered client.
#[must_use]
pub fn is_metadata_client_id(client_id: &str) -> bool {
    client_id.starts_with("https://")
}

/// Check a metadata document URL before anything is fetched.
///
/// https, a path, no fragment, no credentials, no dot segments, at most 2048 characters.
///
/// # Errors
///
/// A fixed sentence.
pub fn check_metadata_url(raw: &str) -> Result<Url, &'static str> {
    if raw.len() > MAX_URL_LEN {
        return Err("The client_id URL is too long.");
    }
    let url = Url::parse(raw).map_err(|_| "The client_id is not a URL.")?;
    let dot_segment = raw
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .split('/')
        .skip(3)
        .any(|segment| segment == "." || segment == "..");
    if url.scheme() != "https"
        || url.host().is_none()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() == "/"
        || dot_segment
    {
        return Err("A client_id URL must be https, with a path and no fragment.");
    }
    Ok(url)
}

/// The metadata document's fields this server reads.
#[derive(Debug, serde::Deserialize)]
struct MetadataDocument {
    client_id: String,
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    client_uri: Option<String>,
    logo_uri: Option<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
    token_endpoint_auth_method: Option<String>,
    client_secret: Option<serde_json::Value>,
}

/// An optional https URL from client metadata. Anything else is dropped rather than refused: it is
/// decoration, and the redirect host is what the consent page relies on.
#[must_use]
pub fn display_url(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.len() > MAX_URL_LEN {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.host().is_some()).then(|| raw.to_owned())
}

/// What a person is shown as a client's name: its own, else the host of a metadata document URL,
/// else a plain placeholder. Never a registered client's opaque id.
#[must_use]
pub fn shown_name(client_name: Option<&str>, client_id: &str) -> String {
    if let Some(name) = client_name.filter(|name| !name.is_empty()) {
        return name.to_owned();
    }
    if is_metadata_client_id(client_id)
        && let Some(host) = Url::parse(client_id)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
    {
        return host;
    }
    "Unnamed app".to_owned()
}

/// A client name, trimmed and cut to [`MAX_CLIENT_NAME`] characters.
#[must_use]
pub fn display_name(raw: Option<&str>) -> Option<String> {
    let name: String = raw?.trim().chars().take(MAX_CLIENT_NAME).collect();
    (!name.is_empty()).then_some(name)
}

/// Check the grant and response types a client declares. `None` is the default: both grants,
/// `code`.
///
/// # Errors
///
/// A fixed sentence.
pub fn check_grant_types(
    grant_types: Option<&[String]>,
    response_types: Option<&[String]>,
) -> Result<Vec<String>, &'static str> {
    let grants: Vec<String> = match grant_types {
        None => GRANT_TYPES
            .iter()
            .map(|grant| (*grant).to_owned())
            .collect(),
        Some(list) => list.to_vec(),
    };
    if grants
        .iter()
        .any(|grant| !GRANT_TYPES.contains(&grant.as_str()))
    {
        return Err("grant_types may only hold authorization_code and refresh_token.");
    }
    if !grants.iter().any(|grant| grant == "authorization_code") {
        return Err("grant_types must include authorization_code.");
    }
    if let Some(list) = response_types
        && list.iter().any(|kind| kind != "code")
    {
        return Err("response_types may only hold code.");
    }
    let mut grants = grants;
    grants.sort_unstable();
    grants.dedup();
    Ok(grants)
}

/// Read a metadata document into a client.
///
/// # Errors
///
/// A fixed sentence: the document is not JSON, names another `client_id`, declares a secret or a
/// method that needs one, or lists a redirect URI [`check_redirect_uri`] refuses.
pub fn client_from_metadata(
    url: &str,
    body: &[u8],
    id: uuid::Uuid,
    now: DateTime<Utc>,
) -> Result<NewClient, &'static str> {
    let document: MetadataDocument =
        serde_json::from_slice(body).map_err(|_| "The client metadata document is not valid.")?;
    if document.client_id != url {
        return Err("The client metadata document names a different client_id.");
    }
    if document.client_secret.is_some()
        || document
            .token_endpoint_auth_method
            .as_deref()
            .is_some_and(|method| method != "none")
    {
        return Err("A client metadata document client must be public: no secret.");
    }
    if document.redirect_uris.is_empty() || document.redirect_uris.len() > MAX_REDIRECT_URIS {
        return Err("The client metadata document must list 1 to 10 redirect URIs.");
    }
    for uri in &document.redirect_uris {
        check_redirect_uri(uri)?;
    }
    let grant_types = check_grant_types(
        document.grant_types.as_deref(),
        document.response_types.as_deref(),
    )?;
    Ok(NewClient {
        id,
        client_id: url.to_owned(),
        kind: ClientKind::Metadata,
        client_name: display_name(document.client_name.as_deref()),
        client_uri: display_url(document.client_uri.as_deref()),
        logo_uri: display_url(document.logo_uri.as_deref()),
        redirect_uris: document.redirect_uris,
        grant_types,
        token_endpoint_auth_method: "none".to_owned(),
        secret_hash: None,
        fetched_at: Some(now),
    })
}

/// Why a metadata document could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataFetchError {
    /// The address guard refused the URL or one of its addresses. Nothing was sent.
    Refused,
    /// The server answered with something other than a small JSON document at that exact URL.
    Unusable,
}

/// Reading a client's metadata document. Implementations must apply the address guard.
#[async_trait::async_trait]
pub trait ClientMetadataSource: Send + Sync + std::fmt::Debug {
    /// The document's bytes.
    async fn fetch(&self, url: &Url) -> Result<Vec<u8>, MetadataFetchError>;
}

/// The guarded fetcher: public addresses only, pinned DNS, a size cap and a short deadline.
#[derive(Debug)]
pub struct HttpClientMetadata {
    fetcher: looptake_providers::SiteFetcher,
}

impl HttpClientMetadata {
    /// The production fetcher.
    #[must_use]
    pub fn new(entropy: std::sync::Arc<dyn Entropy>) -> Self {
        Self {
            fetcher: looptake_providers::SiteFetcher::new(entropy)
                .with_accept("application/json")
                .with_max_page_bytes(MAX_METADATA_BYTES)
                .with_timeout(METADATA_TIMEOUT),
        }
    }

    /// Replace the resolver, so a test can say where a host points.
    #[must_use]
    pub fn with_resolver(
        mut self,
        resolver: std::sync::Arc<dyn looptake_providers::Resolver>,
    ) -> Self {
        self.fetcher = self.fetcher.with_resolver(resolver);
        self
    }
}

#[async_trait::async_trait]
impl ClientMetadataSource for HttpClientMetadata {
    async fn fetch(&self, url: &Url) -> Result<Vec<u8>, MetadataFetchError> {
        let fetched = match self.fetcher.fetch(url).await {
            Ok(fetched) => fetched,
            Err(looptake_providers::ProviderError::Blocked { reason, .. }) => {
                tracing::info!(reason = ?reason, "client metadata URL refused");
                return Err(MetadataFetchError::Refused);
            }
            Err(error) => {
                tracing::info!(error = %error, "client metadata fetch failed");
                return Err(MetadataFetchError::Unusable);
            }
        };
        // No redirects: the document must live at the URL that is its own `client_id`.
        let json = fetched
            .content_type
            .as_deref()
            .is_some_and(|kind| kind == "application/json" || kind.ends_with("+json"));
        if fetched.url != *url || fetched.status != 200 || !json {
            return Err(MetadataFetchError::Unusable);
        }
        Ok(fetched.body.to_vec())
    }
}

/// Documents served from a table, for tests. Records what was asked for.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Default)]
pub struct FakeClientMetadata {
    documents: parking_lot::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
    fetched: parking_lot::Mutex<Vec<String>>,
}

#[cfg(any(test, feature = "testing"))]
impl FakeClientMetadata {
    /// Serve `body` at `url`.
    pub fn insert(&self, url: &str, body: impl Into<Vec<u8>>) {
        self.documents.lock().insert(url.to_owned(), body.into());
    }

    /// Every URL fetched, in order.
    #[must_use]
    pub fn fetched(&self) -> Vec<String> {
        self.fetched.lock().clone()
    }
}

#[cfg(any(test, feature = "testing"))]
#[async_trait::async_trait]
impl ClientMetadataSource for FakeClientMetadata {
    async fn fetch(&self, url: &Url) -> Result<Vec<u8>, MetadataFetchError> {
        self.fetched.lock().push(url.to_string());
        self.documents
            .lock()
            .get(url.as_str())
            .cloned()
            .ok_or(MetadataFetchError::Unusable)
    }
}

/// Why a client could not be resolved at the authorization endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientProblem {
    /// No such client.
    Unknown,
    /// Its metadata document could not be read or is not valid.
    Metadata,
    /// The store failed.
    Internal,
}

/// The client a `client_id` names, reading or re-reading its metadata document when it is a URL.
///
/// A document is cached as a client row and read again once it is [`METADATA_TTL_MINUTES`] old.
/// A failed re-read refuses the client rather than trusting the old copy.
///
/// # Errors
///
/// [`ClientProblem`].
pub async fn resolve_client(state: &AppState, client_id: &str) -> Result<Client, ClientProblem> {
    let stored = state
        .store
        .oauth_client_by_client_id(client_id)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "client lookup failed");
            ClientProblem::Internal
        })?;
    if !is_metadata_client_id(client_id) {
        return stored.ok_or(ClientProblem::Unknown);
    }

    let now = state.clock.now();
    if let Some(client) = &stored
        && client.kind == ClientKind::Metadata
        && client
            .fetched_at
            .is_some_and(|at| now - at < chrono::Duration::minutes(METADATA_TTL_MINUTES))
    {
        return Ok(client.clone());
    }

    let url = check_metadata_url(client_id).map_err(|_| ClientProblem::Metadata)?;
    let body = state
        .client_metadata
        .fetch(&url)
        .await
        .map_err(|_| ClientProblem::Metadata)?;
    let id = stored.as_ref().map_or_else(
        || looptake_core::uuid_v4(state.entropy.as_ref()),
        |client| client.id,
    );
    let new = client_from_metadata(client_id, &body, id, now).map_err(|reason| {
        tracing::info!(reason, "client metadata document refused");
        ClientProblem::Metadata
    })?;
    state
        .store
        .upsert_metadata_client(new)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "client metadata could not be stored");
            ClientProblem::Internal
        })?
        .ok_or(ClientProblem::Unknown)
}

/// An OAuth error response: RFC 6749 §5.2 JSON, never the API envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthError {
    pub status: StatusCode,
    pub code: &'static str,
    pub description: &'static str,
    /// Answer `invalid_client` with a Basic challenge, because the client tried Basic.
    pub basic_challenge: bool,
}

impl OAuthError {
    /// A 400 with this code.
    #[must_use]
    pub const fn bad(code: &'static str, description: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code,
            description,
            basic_challenge: false,
        }
    }

    /// `invalid_client`: 401.
    #[must_use]
    pub const fn invalid_client(basic: bool) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "invalid_client",
            description: "Client authentication failed.",
            basic_challenge: basic,
        }
    }

    /// `server_error`: 500. The cause is logged where it happened.
    #[must_use]
    pub const fn server() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "server_error",
            description: "The request could not be completed. Try again.",
            basic_challenge: false,
        }
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.code, "error_description": self.description });
        let mut response = (self.status, axum::Json(body)).into_response();
        no_store(response.headers_mut());
        if self.basic_challenge {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Basic realm=\"looptake\""),
            );
        }
        response
    }
}

/// `Cache-Control: no-store` and `Pragma: no-cache`, on every response that carries a credential.
pub fn no_store(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
}

/// The client credentials a token or revocation request presented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedClient {
    pub client_id: String,
    pub secret: Option<String>,
    /// Whether they came in an `Authorization: Basic` header.
    pub basic: bool,
}

/// Read client credentials from `Authorization: Basic` or the form (RFC 6749 §2.3.1).
///
/// # Errors
///
/// `invalid_client` for a malformed Basic header, two different ids, or no id at all.
pub fn presented_client(
    headers: &HeaderMap,
    form_id: Option<&str>,
    form_secret: Option<&str>,
) -> Result<PresentedClient, OAuthError> {
    let basic = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value
                .strip_prefix("Basic ")
                .or_else(|| value.strip_prefix("basic "))
        });
    if let Some(encoded) = basic {
        let decoded = STANDARD
            .decode(encoded.trim())
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(OAuthError::invalid_client(true))?;
        let (id, secret) = decoded
            .split_once(':')
            .ok_or(OAuthError::invalid_client(true))?;
        let decode = |part: &str| {
            percent_encoding::percent_decode_str(&part.replace('+', " "))
                .decode_utf8()
                .map(std::borrow::Cow::into_owned)
                .map_err(|_| OAuthError::invalid_client(true))
        };
        let id = decode(id)?;
        let secret = decode(secret)?;
        if form_id.is_some_and(|other| other != id) {
            return Err(OAuthError::invalid_client(true));
        }
        return Ok(PresentedClient {
            client_id: id,
            secret: Some(secret),
            basic: true,
        });
    }
    let id = form_id
        .filter(|id| !id.is_empty())
        .ok_or(OAuthError::invalid_client(false))?;
    Ok(PresentedClient {
        client_id: id.to_owned(),
        secret: form_secret
            .filter(|secret| !secret.is_empty())
            .map(str::to_owned),
        basic: false,
    })
}

/// The client a token or revocation request authenticates as.
///
/// A confidential client must present its secret; a public client is identified by its id alone
/// and PKCE does the rest. Only stored clients: a metadata-document client was read at the
/// authorization endpoint.
///
/// # Errors
///
/// `invalid_client`, or `server_error` when the store fails.
pub async fn authenticate_client(
    state: &AppState,
    presented: &PresentedClient,
) -> Result<Client, OAuthError> {
    let client = state
        .store
        .oauth_client_by_client_id(&presented.client_id)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "client lookup failed");
            OAuthError::server()
        })?
        .ok_or(OAuthError::invalid_client(presented.basic))?;
    if let Some(expected) = &client.secret_hash {
        let given = presented
            .secret
            .as_deref()
            .map_or_default(crate::crypto::digest);
        if !crate::crypto::constant_time_eq(&given, expected) {
            return Err(OAuthError::invalid_client(presented.basic));
        }
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_is_s256_and_nothing_else() {
        // RFC 7636 appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(is_challenge(challenge));
        assert!(pkce_matches(verifier, challenge));
        // The plain method would compare the verifier itself.
        assert!(!pkce_matches(verifier, verifier));
        assert!(!pkce_matches("short", challenge));
        assert!(!pkce_matches(&format!("{verifier}!"), challenge));
        assert!(!is_challenge("too-short"));
        assert!(!is_challenge(&format!("{}=", &challenge[..42])));
    }

    #[test]
    fn redirect_uris_are_https_loopback_or_a_private_scheme() {
        for good in [
            "https://client.example/callback",
            "http://127.0.0.1/callback",
            "http://localhost:8787/callback",
            "http://[::1]:9000/cb",
            "com.example.app:/oauth",
            "cursor://anysphere.cursor-mcp/oauth/callback",
        ] {
            assert!(check_redirect_uri(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "/relative",
            "http://client.example/callback",
            "http://10.0.0.1/callback",
            "https://client.example/callback#frag",
            "https://user:pass@client.example/cb",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,hi",
            "file:///etc/passwd",
            "vbscript:x",
        ] {
            assert!(check_redirect_uri(bad).is_err(), "{bad}");
        }
        assert!(check_redirect_uri(&format!("https://a.example/{}", "x".repeat(2_100))).is_err());
    }

    #[test]
    fn a_loopback_redirect_matches_on_any_port_and_nothing_else_is_loose() {
        let registered = vec![
            "http://localhost/callback".to_owned(),
            "https://client.example/cb".to_owned(),
        ];
        assert_eq!(
            matching_redirect(&registered, "http://localhost:51234/callback"),
            Some("http://localhost/callback")
        );
        assert_eq!(
            matching_redirect(&registered, "https://client.example/cb"),
            Some("https://client.example/cb")
        );
        for refused in [
            "http://localhost:51234/other",
            "http://127.0.0.1:51234/callback",
            "https://client.example/cb/",
            "https://client.example:8443/cb",
            "https://client.example/cb?x=1",
            "http://evil.example/callback",
        ] {
            assert_eq!(matching_redirect(&registered, refused), None, "{refused}");
        }
    }

    #[test]
    fn scopes_are_narrowed_never_refused() {
        assert_eq!(requested_scopes(None), OAuthScope::ALL.to_vec());
        assert_eq!(requested_scopes(Some("")), OAuthScope::ALL.to_vec());
        assert_eq!(
            requested_scopes(Some("publish openid read offline_access")),
            vec![OAuthScope::Read, OAuthScope::Publish]
        );
        assert_eq!(requested_scopes(Some("openid")), OAuthScope::ALL.to_vec());
        assert_eq!(
            stored_scopes(&["publish".to_owned(), "gone".to_owned()]),
            vec![OAuthScope::Publish]
        );
        assert_eq!(all_scopes_wire(), "read create publish");
    }

    #[test]
    fn metadata_urls_are_https_with_a_path() {
        assert!(check_metadata_url("https://client.example/oauth/client.json").is_ok());
        for bad in [
            "http://client.example/client.json",
            "https://client.example/",
            "https://client.example",
            "https://client.example/a/../client.json",
            "https://client.example/./client.json",
            "https://client.example/client.json#x",
            "https://user@client.example/client.json",
        ] {
            assert!(check_metadata_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_metadata_document_must_name_itself_and_hold_no_secret() {
        let url = "https://client.example/client.json";
        let now = DateTime::parse_from_rfc3339("2026-10-29T12:00:00Z")
            .expect("instant")
            .with_timezone(&Utc);
        let id = uuid::Uuid::nil();
        let good = serde_json::json!({
            "client_id": url,
            "client_name": "  Example  ",
            "logo_uri": "http://insecure.example/logo.png",
            "redirect_uris": ["http://127.0.0.1/callback"],
        });
        let client = client_from_metadata(url, good.to_string().as_bytes(), id, now)
            .expect("a valid document");
        assert_eq!(client.client_name.as_deref(), Some("Example"));
        assert_eq!(client.logo_uri, None, "an http logo is dropped");
        assert_eq!(client.token_endpoint_auth_method, "none");
        assert_eq!(
            client.grant_types,
            vec!["authorization_code", "refresh_token"]
        );

        for bad in [
            serde_json::json!({ "client_id": "https://other.example/client.json", "redirect_uris": ["https://a.example/cb"] }),
            serde_json::json!({ "client_id": url, "redirect_uris": [] }),
            serde_json::json!({ "client_id": url, "redirect_uris": ["javascript:x"] }),
            serde_json::json!({ "client_id": url, "redirect_uris": ["https://a.example/cb"], "client_secret": "s" }),
            serde_json::json!({ "client_id": url, "redirect_uris": ["https://a.example/cb"], "token_endpoint_auth_method": "private_key_jwt" }),
            serde_json::json!({ "client_id": url, "redirect_uris": ["https://a.example/cb"], "grant_types": ["client_credentials"] }),
        ] {
            assert!(
                client_from_metadata(url, bad.to_string().as_bytes(), id, now).is_err(),
                "{bad}"
            );
        }
        assert!(client_from_metadata(url, b"not json", id, now).is_err());
    }

    #[test]
    fn basic_credentials_are_url_decoded_and_must_agree_with_the_form() {
        let mut headers = HeaderMap::new();
        let encoded = STANDARD.encode("lt_client_a%2Bb:s%3Acret");
        headers.insert(
            header::AUTHORIZATION,
            format!("Basic {encoded}").parse().expect("header"),
        );
        let presented = presented_client(&headers, None, None).expect("basic");
        assert_eq!(presented.client_id, "lt_client_a+b");
        assert_eq!(presented.secret.as_deref(), Some("s:cret"));
        assert!(presented.basic);
        assert!(presented_client(&headers, Some("lt_client_other"), None).is_err());

        let none = presented_client(&HeaderMap::new(), Some("lt_client_x"), None).expect("form");
        assert_eq!(none.secret, None);
        assert!(presented_client(&HeaderMap::new(), None, None).is_err());
    }

    #[test]
    fn the_shown_host_is_the_host() {
        assert_eq!(redirect_host("https://client.example/cb"), "client.example");
        assert_eq!(redirect_host("http://127.0.0.1:8080/cb"), "127.0.0.1:8080");
        assert_eq!(
            redirect_host("cursor://anysphere.cursor-mcp/cb"),
            "cursor://anysphere.cursor-mcp"
        );
        assert_eq!(redirect_host("com.example.app:/oauth"), "com.example.app:");
    }
}
