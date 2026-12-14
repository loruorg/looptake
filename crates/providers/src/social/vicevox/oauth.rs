//! The `ViceVox` OAuth 2.1 authorization server, as a client: discovery (RFC 8414), registration
//! (RFC 7591), the code grant with PKCE S256, the refresh grant, and revocation (RFC 7009).
//!
//! The server answers errors as RFC 6749 JSON. `invalid_grant`, `invalid_client` and
//! `unauthorized_client` become [`ProviderError::Unauthorized`]: the grant or the client is gone,
//! and only a new connection helps.

use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use looptake_core::Entropy;
use reqwest::{Client, RequestBuilder, StatusCode, header};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tokio::sync::OnceCell;
use url::form_urlencoded;

use crate::{ApiKey, ProviderError, ProviderResult};

use super::{BASE, malformed, transport};
use crate::social::PROVIDER;

/// The name the consent page shows.
const CLIENT_NAME: &str = "Looptake";

/// Bytes of entropy in a PKCE verifier and in a `state`. 32 bytes is 43 base64url characters.
const RANDOM_BYTES: usize = 32;

/// The authorization server's metadata. Only the fields Looptake uses.
#[derive(Debug, Clone, Deserialize)]
struct Metadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: String,
    revocation_endpoint: String,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
}

/// A client registration, as `ViceVox` answered it.
pub struct Registration {
    /// The issued `client_id`.
    pub client_id: String,
    /// The client secret. `ViceVox` issues one for `client_secret_basic`.
    pub client_secret: Option<ApiKey>,
}

impl fmt::Debug for Registration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registration")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// The client credentials the token and revocation endpoints take.
#[derive(Clone, Copy)]
pub struct ClientAuth<'a> {
    /// The `client_id`.
    pub client_id: &'a str,
    /// The secret, sent as HTTP Basic. `None` for a public client.
    pub secret: Option<&'a ApiKey>,
}

impl fmt::Debug for ClientAuth<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientAuth")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// What the token endpoint gives for a code or a refresh token.
pub struct Tokens {
    /// The access token: a `ViceVox` API key that works for [`Self::expires_in`].
    pub access: ApiKey,
    /// The refresh token. It replaces the one sent; the old one now revokes the grant.
    pub refresh: ApiKey,
    /// How long the access token works.
    pub expires_in: Duration,
    /// The permissions the grant has. The person may have cleared some on the consent page.
    pub scopes: Vec<String>,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("expires_in", &self.expires_in)
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
struct RegistrationAnswer {
    client_id: String,
    client_secret: Option<String>,
}

#[derive(Deserialize)]
struct OAuthProblem {
    error: Option<String>,
    error_description: Option<String>,
}

/// A started authorization: where to send the person, and what to keep until they come back.
pub struct Authorization {
    /// The consent page address, with every parameter.
    pub url: String,
    /// The `state` sent. The callback must bring back the same value.
    pub state: String,
    /// The PKCE verifier. Sent with the code, never before.
    pub verifier: ApiKey,
}

impl fmt::Debug for Authorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authorization")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// The `ViceVox` authorization server.
pub struct OAuth {
    http: Client,
    issuer: String,
    metadata: OnceCell<Metadata>,
}

impl fmt::Debug for OAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuth")
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

impl OAuth {
    /// The production server, `https://api.vicevox.com`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Transport`] when the HTTP client cannot be built.
    pub fn new() -> ProviderResult<Self> {
        Self::at(BASE)
    }

    /// A server at `issuer`. Tests point it at a mock.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Transport`] when the HTTP client cannot be built.
    pub fn at(issuer: &str) -> ProviderResult<Self> {
        Ok(Self {
            http: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(transport)?,
            issuer: issuer.trim_end_matches('/').to_owned(),
            metadata: OnceCell::new(),
        })
    }

    /// The issuer, which the callback's `iss` must equal.
    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Read the metadata once per process. A failed read is tried again on the next call.
    async fn metadata(&self) -> ProviderResult<&Metadata> {
        self.metadata
            .get_or_try_init(|| async {
                let url = format!("{}/.well-known/oauth-authorization-server", self.issuer);
                let metadata: Metadata = answer(self.http.get(url)).await?;
                if metadata.issuer.trim_end_matches('/') != self.issuer {
                    return Err(malformed("the OAuth metadata names another issuer"));
                }
                if !metadata
                    .code_challenge_methods_supported
                    .iter()
                    .any(|method| method == "S256")
                {
                    return Err(malformed("the OAuth server does not support PKCE S256"));
                }
                Ok(metadata)
            })
            .await
    }

    /// Register this instance as a client, with one redirect URI. `client_uri` is the instance's
    /// public address when it is https; the consent page shows it.
    ///
    /// `ViceVox` takes 20 registrations an hour from one network, so a caller stores the answer
    /// and registers again only for a new redirect URI.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Rejected`] with `invalid_redirect_uri` when `ViceVox` refuses the address.
    pub async fn register(
        &self,
        redirect_uri: &str,
        client_uri: Option<&str>,
    ) -> ProviderResult<Registration> {
        let metadata = self.metadata().await?;
        let mut body = serde_json::json!({
            "client_name": CLIENT_NAME,
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "client_secret_basic",
        });
        if let Some(uri) = client_uri {
            body["client_uri"] = serde_json::json!(uri);
        }
        let registered: RegistrationAnswer =
            answer(self.http.post(&metadata.registration_endpoint).json(&body)).await?;
        Ok(Registration {
            client_id: registered.client_id,
            client_secret: registered.client_secret.map(ApiKey::new).transpose()?,
        })
    }

    /// Start an authorization: a fresh `state` and PKCE pair, and the consent page address that
    /// asks for `scopes`.
    ///
    /// # Errors
    ///
    /// When the metadata cannot be read.
    pub async fn authorize(
        &self,
        client_id: &str,
        redirect_uri: &str,
        scopes: &[&str],
        entropy: &dyn Entropy,
    ) -> ProviderResult<Authorization> {
        let metadata = self.metadata().await?;
        let state = random(entropy);
        let verifier = random(entropy);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = url::Url::parse(&metadata.authorization_endpoint)
            .map_err(|_| malformed("the authorization endpoint is not a URL"))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(Authorization {
            url: url.into(),
            state,
            verifier: ApiKey::new(verifier)?,
        })
    }

    /// Exchange a code for tokens.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unauthorized`] when the code is spent, expired or not this client's.
    pub async fn exchange(
        &self,
        client: ClientAuth<'_>,
        code: &str,
        verifier: &ApiKey,
        redirect_uri: &str,
    ) -> ProviderResult<Tokens> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier.expose()),
        ];
        self.token(client, &form).await
    }

    /// Trade a refresh token for new tokens. The refresh token sent stops working: sent again, it
    /// revokes the grant. A caller runs one refresh per grant at a time.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unauthorized`] when the grant is revoked or the token is from an earlier
    /// generation.
    pub async fn refresh(
        &self,
        client: ClientAuth<'_>,
        refresh: &ApiKey,
    ) -> ProviderResult<Tokens> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.expose()),
        ];
        self.token(client, &form).await
    }

    /// Revoke a token and with it the whole grant. Revoking a token that no longer works succeeds.
    ///
    /// # Errors
    ///
    /// When `ViceVox` cannot be reached or refuses the client.
    pub async fn revoke(&self, client: ClientAuth<'_>, token: &ApiKey) -> ProviderResult<()> {
        let metadata = self.metadata().await?;
        let request = form_post(
            &self.http,
            &metadata.revocation_endpoint,
            client,
            &[("token", token.expose())],
        );
        checked(request).await.map(|_| ())
    }

    async fn token(&self, client: ClientAuth<'_>, form: &[(&str, &str)]) -> ProviderResult<Tokens> {
        let metadata = self.metadata().await?;
        let request = form_post(&self.http, &metadata.token_endpoint, client, form);
        let tokens: TokenAnswer = answer(request).await?;
        Ok(Tokens {
            access: ApiKey::new(tokens.access_token)?,
            refresh: ApiKey::new(tokens.refresh_token)?,
            expires_in: Duration::from_secs(tokens.expires_in),
            scopes: tokens.scope.split_whitespace().map(str::to_owned).collect(),
        })
    }
}

/// 32 random bytes, base64url without padding.
fn random(entropy: &dyn Entropy) -> String {
    let mut bytes = [0_u8; RANDOM_BYTES];
    entropy.fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A form `POST` with the client's credentials as HTTP Basic, each part form-encoded first
/// (RFC 6749, section 2.3.1).
fn form_post(
    http: &Client,
    url: &str,
    client: ClientAuth<'_>,
    form: &[(&str, &str)],
) -> RequestBuilder {
    let mut body = form_urlencoded::Serializer::new(String::new());
    body.extend_pairs(form.iter().copied());
    let mut request = http
        .post(url)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json");
    match client.secret {
        Some(secret) => {
            let encode =
                |value: &str| form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>();
            let pair = format!("{}:{}", encode(client.client_id), encode(secret.expose()));
            request = request.header(
                header::AUTHORIZATION,
                format!("Basic {}", STANDARD.encode(pair)),
            );
        }
        None => {
            body.append_pair("client_id", client.client_id);
        }
    }
    request.body(body.finish())
}

async fn checked(request: RequestBuilder) -> ProviderResult<reqwest::Response> {
    let reply = request.send().await.map_err(transport)?;
    let status = reply.status();
    if status.is_success() {
        return Ok(reply);
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderError::RateLimited {
            provider: PROVIDER,
            retry_after: reply
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok())
                .map(Duration::from_secs),
            message: "ViceVox rate limit".to_owned(),
        });
    }
    if status.is_server_error() {
        return Err(ProviderError::Unavailable {
            provider: PROVIDER,
            status: status.as_u16(),
            message: "ViceVox service error".to_owned(),
        });
    }
    let problem = reply.json::<OAuthProblem>().await.ok();
    let code = problem.as_ref().and_then(|problem| problem.error.clone());
    if matches!(
        code.as_deref(),
        Some("invalid_grant" | "invalid_client" | "unauthorized_client")
    ) {
        return Err(ProviderError::Unauthorized { provider: PROVIDER });
    }
    Err(ProviderError::Rejected {
        provider: PROVIDER,
        status: status.as_u16(),
        message: problem
            .and_then(|problem| problem.error_description)
            .unwrap_or_else(|| "ViceVox refused the request".to_owned()),
        code,
    })
}

async fn answer<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> ProviderResult<T> {
    checked(request)
        .await?
        .json()
        .await
        .map_err(|_| malformed("unexpected JSON"))
}

#[cfg(test)]
pub(crate) mod tests;
