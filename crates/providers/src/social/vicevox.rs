//! Video posts through the public `ViceVox` API, and the connection that authorizes them.
//!
//! [`ViceVox`] takes an [`ApiKey`] on every call and does not care where it came from:
//! [`connection::Connector`] gives a pasted key or an OAuth access token, refreshed when due.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use looptake_core::{Clock, NetworkLimits, Visibility};
use reqwest::{Client, Method, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::{ApiKey, ProviderError, ProviderResult};

use super::{
    AccountCredentials, Insights, PROVIDER, PublishHandle, PublishReceipt, PublishRequest,
    PublishState, SocialPlatform, StagedMedia, UploadSource,
};

pub mod connection;
pub mod oauth;

const BASE: &str = "https://api.vicevox.com";
/// How long a metrics read may run inside its request. The HTTP timeout is 2 minutes.
const READ_WAIT: Duration = Duration::from_secs(90);
/// A read that ended after [`READ_WAIT`] answers the next try in this window without a new run.
const READ_MAX_AGE_SECS: u64 = 3_600;
/// More tries of the post action after a transient failure. The `Idempotency-Key` makes each
/// try return the same action.
const POST_RETRIES: u32 = 2;

#[derive(Debug, Deserialize)]
struct Me {
    workspace_grants: Vec<WorkspaceGrant>,
    /// The token's scopes. `ViceVox` sends them for an API key or an OAuth access token.
    #[serde(default)]
    scopes: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Organizations {
    organizations: Vec<Organization>,
}

#[derive(Debug, Deserialize)]
struct Organization {
    name: String,
    is_current: bool,
}

/// Who a token acts for in `ViceVox`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The organization's name.
    pub organization: Option<String>,
    /// The token's permissions.
    pub scopes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceGrant {
    workspace_id: Uuid,
    permissions: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AccountPage {
    accounts: Vec<Account>,
    next_cursor: Option<String>,
}

/// A social account visible to the `ViceVox` API key.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Account {
    /// `ViceVox` account ID.
    pub id: Uuid,
    /// `ViceVox` workspace ID.
    pub workspace_id: Uuid,
    /// Social platform.
    pub platform: String,
    /// Public handle.
    pub handle: Option<String>,
    /// Account name.
    pub display_name: Option<String>,
    /// Account label in `ViceVox`.
    pub label: Option<String>,
    /// Session status.
    pub status: String,
    /// Actions this platform supports.
    pub actions: Vec<String>,
}

impl Account {
    /// The account is signed in and accepts video in the standard post action.
    pub fn accepts_video(&self) -> bool {
        self.status == "active" && self.posts_video()
    }

    /// The platform takes video in the standard post action. `ViceVox` checks the session.
    fn posts_video(&self) -> bool {
        self.actions.iter().any(|kind| kind == "post")
            && looptake_core::ACCOUNT_NETWORKS.contains(&self.platform.as_str())
    }
}

/// Check whether the platform can use the requested publication settings.
pub fn validate_options(
    platform: &str,
    visibility: Visibility,
    destination: Option<&str>,
) -> ProviderResult<()> {
    post_visibility(platform, visibility)?;
    if matches!(platform, "reddit" | "discord") && destination.is_none() {
        return Err(unsupported(
            "posting on this platform without a destination",
        ));
    }
    if destination.is_some()
        && !matches!(
            platform,
            "facebook" | "linkedin" | "pinterest" | "reddit" | "discord"
        )
    {
        return Err(unsupported("selecting a destination on this platform"));
    }
    Ok(())
}

/// A field of a request that `ViceVox` sends only to some networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The title.
    Title,
    /// The cover frame.
    Cover,
    /// TikTok's interaction switches, sent as `allow_comments` and `allow_reuse`.
    Interaction,
    /// The made-for-kids declaration.
    MadeForKids,
    /// The paid partnership declaration (`declarations.brandedContent`).
    PaidPartnership,
    /// The own brand declaration (`declarations.brandOrganic`).
    OwnBrand,
    /// The AI label, from `declarations.aiGenerated`.
    AiGenerated,
    /// YouTube's AI label, from `declarations.containsSyntheticMedia`.
    SyntheticMedia,
}

/// Whether `ViceVox` sends `field` to an account on `network`.
///
/// The post body and `POST /posts/preview` both ask this, so the preview shows what is sent.
#[must_use]
pub fn sends(network: &str, field: Field) -> bool {
    match field {
        Field::Title => NetworkLimits::of(network).sends_title(),
        Field::MadeForKids | Field::SyntheticMedia => network == "youtube",
        Field::Cover | Field::AiGenerated => matches!(network, "tiktok" | "instagram"),
        Field::Interaction | Field::PaidPartnership | Field::OwnBrand => network == "tiktok",
    }
}

fn post_visibility(platform: &str, visibility: Visibility) -> ProviderResult<Option<&'static str>> {
    match (platform, visibility) {
        ("youtube" | "tiktok", Visibility::Private) | ("mastodon", Visibility::Followers) => {
            Ok(Some("private"))
        }
        ("youtube" | "mastodon", Visibility::Unlisted) => Ok(Some("unlisted")),
        ("tiktok", Visibility::Followers) => Ok(Some("friends")),
        ("linkedin", Visibility::Followers) => Ok(Some("connections")),
        ("youtube" | "tiktok" | "linkedin" | "mastodon", Visibility::Public) => Ok(Some("public")),
        (_, Visibility::Public) => Ok(None),
        _ => Err(unsupported("the requested visibility on this platform")),
    }
}

#[derive(Debug, Deserialize)]
struct Media {
    id: Uuid,
    status: String,
    failure_code: Option<String>,
    /// Sent back as is, as the version a restore expects.
    updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UploadIntent {
    asset: Media,
    upload_url: Option<String>,
    required_headers: Option<std::collections::BTreeMap<String, String>>,
    duplicate: Option<Duplicate>,
}

/// The workspace already has these bytes. An archived copy must be restored before a post uses it.
#[derive(Debug, Deserialize)]
struct Duplicate {
    archived: bool,
}

/// An error answer of the `ViceVox` API (`application/problem+json`).
#[derive(Debug, Deserialize)]
struct Problem {
    code: Option<String>,
    detail: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Action {
    id: Uuid,
    status: String,
    result: Option<Value>,
    error: Option<ActionError>,
}

#[derive(Debug, Deserialize)]
struct ActionError {
    code: Option<String>,
    message: Option<String>,
}

impl Action {
    fn receipt(self) -> PublishReceipt {
        let handle = PublishHandle::new(self.id.to_string());
        let mut receipt = PublishReceipt::pending(handle);
        match self.status.as_str() {
            "succeeded" => {
                receipt.state = PublishState::Published;
                if let Some(result) = self.result {
                    receipt.permalink = result["url"]
                        .as_str()
                        .and_then(|url| reqwest::Url::parse(url).ok())
                        .filter(|url| url.scheme() == "https")
                        .map(|url| url.to_string());
                    receipt.remote_id = result["id"].as_str().map(str::to_owned);
                }
                // Some platforms confirm the post without returning an ID.
                if receipt.remote_id.is_none() {
                    receipt.remote_id = receipt
                        .permalink
                        .clone()
                        .or_else(|| Some(self.id.to_string()));
                }
            }
            "failed" | "canceled" => {
                receipt.state = PublishState::Failed;
                receipt.error = Some(self.error.as_ref().map_or_else(
                    || format!("ViceVox action {} was {}.", self.id, self.status),
                    |error| {
                        format!(
                            "ViceVox action {}: {}. {}",
                            self.id,
                            error.code.as_deref().unwrap_or("failed"),
                            error.message.as_deref().unwrap_or_default()
                        )
                    },
                ));
            }
            _ => {}
        }
        receipt
    }
}

/// The `ViceVox` REST client.
pub struct ViceVox {
    http: Client,
    base: String,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for ViceVox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViceVox").finish_non_exhaustive()
    }
}

impl ViceVox {
    /// Connect to the public API.
    pub fn new(clock: Arc<dyn Clock>) -> ProviderResult<Self> {
        Self::at(BASE, clock)
    }

    /// Connect to the API at `base`. Tests point it at a mock.
    pub fn at(base: &str, clock: Arc<dyn Clock>) -> ProviderResult<Self> {
        Ok(Self {
            http: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_mins(2))
                .build()
                .map_err(transport)?,
            base: base.trim_end_matches('/').to_owned(),
            clock,
        })
    }

    fn request(&self, method: Method, path: &str, key: &ApiKey) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(key.expose())
    }

    /// The organization a token acts in and the permissions it holds.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unauthorized`] when `ViceVox` refuses the token.
    pub async fn identity(&self, key: &ApiKey) -> ProviderResult<Identity> {
        let me: Me = response(self.request(Method::GET, "/v1/me", key)).await?;
        // The name is a nicety: a token that may not read it still connects.
        let organization =
            match response::<Organizations>(self.request(Method::GET, "/v1/me/organizations", key))
                .await
            {
                Ok(list) => list
                    .organizations
                    .into_iter()
                    .find(|organization| organization.is_current)
                    .map(|organization| organization.name),
                Err(ProviderError::Unauthorized { .. }) => {
                    return Err(ProviderError::Unauthorized { provider: PROVIDER });
                }
                Err(_) => None,
            };
        Ok(Identity {
            organization,
            scopes: me.scopes.unwrap_or_default(),
        })
    }

    /// Discover accounts in workspaces where the key can upload and publish.
    pub async fn accounts(&self, key: &ApiKey) -> ProviderResult<Vec<Account>> {
        let me: Me = response(self.request(Method::GET, "/v1/me", key)).await?;
        let mut accounts = Vec::new();
        for grant in me.workspace_grants {
            if !["content_read", "content_write", "content_publish"]
                .iter()
                .all(|scope| {
                    grant
                        .permissions
                        .iter()
                        .any(|permission| permission == scope)
                })
            {
                continue;
            }
            let path = format!("/v1/workspaces/{}/accounts", grant.workspace_id);
            let mut cursor = None::<String>;
            loop {
                let mut request = self
                    .request(Method::GET, &path, key)
                    .query(&[("limit", "100"), ("status", "active")]);
                if let Some(cursor) = &cursor {
                    request = request.query(&[("cursor", cursor)]);
                }
                let page: AccountPage = response(request).await?;
                accounts.extend(page.accounts.into_iter().filter(Account::accepts_video));
                if page.next_cursor.is_none() || page.next_cursor == cursor {
                    break;
                }
                cursor = page.next_cursor;
            }
        }
        Ok(accounts)
    }

    async fn account(&self, credentials: &AccountCredentials) -> ProviderResult<Account> {
        let id = account_id(credentials)?;
        let request = self.request(
            Method::GET,
            &format!("/v1/accounts/{id}"),
            &credentials.api_key,
        );
        response(request).await
    }

    async fn upload(
        &self,
        key: &ApiKey,
        workspace: Uuid,
        source: &UploadSource,
    ) -> ProviderResult<Uuid> {
        let UploadSource { data, mime } = source;
        let path = format!("/v1/workspaces/{workspace}/media");
        let ext = match mime.as_str() {
            "video/mp4" => "mp4",
            "video/quicktime" => "mov",
            _ => return Err(unsupported("uploading a file other than MP4 or MOV")),
        };
        let checksum = crate::image::hex_prefix(&Sha256::digest(data), 32);
        let intent: UploadIntent = response(self.request(Method::POST, &path, key).json(&json!({
            "filename": format!("looptake-{}.{ext}", &checksum[..16]),
            "mime_type": mime,
            "bytes": data.len(),
            "checksum_sha256": checksum,
        })))
        .await?;

        let path = format!("{path}/{}", intent.asset.id);
        let mut asset = intent.asset;
        if intent.duplicate.is_some_and(|duplicate| duplicate.archived) {
            let version = asset.updated_at.clone().unwrap_or_default();
            asset = response(
                self.request(Method::POST, &format!("{path}/restore"), key)
                    .query(&[("expected_updated_at", version)]),
            )
            .await?;
        }
        if let Some(url) = intent.upload_url {
            let url = reqwest::Url::parse(&url).map_err(|_| malformed("invalid upload URL"))?;
            if url.scheme() != "https" && self.base == BASE {
                return Err(malformed("upload URL requires HTTPS"));
            }
            let mut put = self.http.put(url).body(data.clone());
            for (name, value) in intent.required_headers.unwrap_or_default() {
                put = put.header(name, value);
            }
            checked(put).await?;
            asset = response(self.request(Method::POST, &format!("{path}/finalize"), key)).await?;
        }
        for _ in 0..30 {
            match asset.status.as_str() {
                "ready" => return Ok(asset.id),
                "processing" => {}
                _ => {
                    return Err(ProviderError::ContentRefused {
                        provider: PROVIDER,
                        reason: format!(
                            "ViceVox media is {}. {}",
                            asset.status,
                            asset.failure_code.as_deref().unwrap_or_default()
                        ),
                    });
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            asset = response(self.request(Method::GET, &path, key)).await?;
        }
        Err(ProviderError::Timeout {
            provider: PROVIDER,
            timeout: Duration::from_mins(1),
        })
    }

    async fn start_action(
        &self,
        credentials: &AccountCredentials,
        body: &Value,
        idempotency: Option<&str>,
    ) -> ProviderResult<Action> {
        let id = account_id(credentials)?;
        let path = format!("/v1/accounts/{id}/actions");
        let mut request = self
            .request(Method::POST, &path, &credentials.api_key)
            .json(body);
        if let Some(key) = idempotency {
            request = request.header("Idempotency-Key", key);
        }
        response(request).await.map_err(|error| match error {
            // A unique key that is still in use, or one used for another body: an action can exist.
            ProviderError::Rejected {
                status: 409,
                message,
                ..
            } => ProviderError::Unavailable {
                provider: PROVIDER,
                status: 409,
                message,
            },
            other => other,
        })
    }

    /// Start the post action. With an `Idempotency-Key`, a transient failure is tried again: each
    /// try returns the same action, so the post goes out once.
    async fn start_post(
        &self,
        credentials: &AccountCredentials,
        body: &Value,
        idempotency: Option<&str>,
    ) -> ProviderResult<Action> {
        let mut tries = 0;
        loop {
            match self.start_action(credentials, body, idempotency).await {
                Err(error)
                    if idempotency.is_some() && error.is_retriable() && tries < POST_RETRIES =>
                {
                    tries += 1;
                    tokio::time::sleep(Duration::from_secs(u64::from(tries))).await;
                }
                other => return other,
            }
        }
    }

    /// Check the request and the account, and upload the video. Nothing reaches the audience.
    async fn staged(
        &self,
        credentials: &AccountCredentials,
        request: &PublishRequest,
    ) -> ProviderResult<StagedMedia> {
        request.validate()?;
        let account = self.account(credentials).await?;
        if !account.posts_video() {
            return Err(unsupported("publishing video to this account"));
        }
        validate_options(
            &account.platform,
            request.privacy,
            request.destination.as_deref(),
        )?;
        let id = self
            .upload(&credentials.api_key, account.workspace_id, &request.media)
            .await?;
        Ok(StagedMedia {
            id: id.to_string(),
            platform: account.platform,
        })
    }
}

fn account_id(credentials: &AccountCredentials) -> ProviderResult<Uuid> {
    credentials
        .remote_id
        .parse()
        .map_err(|_| malformed("invalid ViceVox account ID"))
}

fn post_body(platform: &str, request: &PublishRequest, asset: &str) -> ProviderResult<Value> {
    let mut body = json!({"type": "post", "text": request.body_text(), "media": [asset],
        "allow_duplicate": true});
    if let Some(visibility) = post_visibility(platform, request.privacy)? {
        body["visibility"] = json!(visibility);
    }
    if let Some(destination) = &request.destination {
        body["destination"] = json!(destination);
    }
    let sent = |field| sends(platform, field);
    // Never cut: `PublishRequest::compose` derives a title that fits, and `PublishRequest::validate`
    // checks a written one.
    if sent(Field::Title)
        && let Some(title) = &request.title
    {
        body["title"] = json!(title);
    }
    if sent(Field::Cover)
        && let Some(ms) = request.cover_timestamp_ms
    {
        body["cover_at"] = json!(f64::from(ms) / 1000.0);
    }
    if sent(Field::Interaction) {
        if request.interaction.disable_comment {
            body["allow_comments"] = json!(false);
        }
        if request.interaction.disable_duet || request.interaction.disable_stitch {
            body["allow_reuse"] = json!(false);
        }
    }
    let declarations = request.declarations;
    for (field, key, value) in [
        (
            Field::MadeForKids,
            "made_for_kids",
            declarations.made_for_kids,
        ),
        (
            Field::PaidPartnership,
            "paid_partnership",
            declarations.branded_content,
        ),
        (Field::OwnBrand, "own_brand", declarations.brand_organic),
        (
            Field::AiGenerated,
            "ai_generated",
            declarations.ai_generated,
        ),
        (
            Field::SyntheticMedia,
            "ai_generated",
            declarations.contains_synthetic_media,
        ),
    ] {
        if sent(field)
            && let Some(value) = value
        {
            body[key] = json!(value);
        }
    }
    Ok(body)
}

#[async_trait::async_trait]
impl SocialPlatform for ViceVox {
    async fn stage(
        &self,
        credentials: &AccountCredentials,
        mut request: PublishRequest,
    ) -> ProviderResult<PublishRequest> {
        request.staged = Some(self.staged(credentials, &request).await?);
        Ok(request)
    }

    async fn publish(
        &self,
        credentials: &AccountCredentials,
        request: &PublishRequest,
    ) -> ProviderResult<PublishReceipt> {
        let staged = match &request.staged {
            Some(staged) => staged.clone(),
            // Nothing was posted yet, so a failure here is a refusal that created nothing.
            None => self
                .staged(credentials, request)
                .await
                .map_err(|error| before_post(&error))?,
        };
        let body = post_body(&staged.platform, request, &staged.id)?;
        Ok(self
            .start_post(credentials, &body, request.idempotency_key.as_deref())
            .await?
            .receipt())
    }

    async fn poll_publish_status(
        &self,
        credentials: &AccountCredentials,
        handle: &PublishHandle,
    ) -> ProviderResult<PublishReceipt> {
        let id: Uuid = handle
            .as_str()
            .parse()
            .map_err(|_| malformed("invalid action ID"))?;
        let action: Action = response(self.request(
            Method::GET,
            &format!("/v1/actions/{id}"),
            &credentials.api_key,
        ))
        .await?;
        Ok(action.receipt())
    }

    async fn fetch_insights(
        &self,
        credentials: &AccountCredentials,
        post: &str,
    ) -> ProviderResult<Insights> {
        let account = self.account(credentials).await?;
        if !account.actions.iter().any(|action| action == "read_post") {
            return Err(unsupported("reading metrics for this post"));
        }
        // One browser read per refresh. `max_age` lets a retry use a read that ended after `wait`.
        let action = self
            .start_action(
                credentials,
                &json!({
                    "type": "read_post", "target": post, "replies": 0,
                    "wait": READ_WAIT.as_secs(), "max_age": READ_MAX_AGE_SECS,
                }),
                None,
            )
            .await?;
        match action.status.as_str() {
            "succeeded" => {}
            "failed" | "canceled" => {
                let error = action.error.unwrap_or(ActionError {
                    code: None,
                    message: None,
                });
                return Err(ProviderError::Rejected {
                    provider: PROVIDER,
                    status: 422,
                    message: error.message.unwrap_or_else(|| {
                        format!("ViceVox read {} was {}.", action.id, action.status)
                    }),
                    code: error.code,
                });
            }
            _ => {
                return Err(ProviderError::Timeout {
                    provider: PROVIDER,
                    timeout: READ_WAIT,
                });
            }
        }
        let item = action
            .result
            .map_or_default(|result| result["item"].clone());
        let counts = &item["counts"];
        Ok(Insights {
            views: counts["views"].as_i64(),
            likes: counts["likes"].as_i64(),
            comments: counts["replies"].as_i64(),
            shares: counts["reposts"].as_i64(),
            saves: None,
            fetched_at: self.clock.now(),
        })
    }
}

fn before_post(error: &ProviderError) -> ProviderError {
    ProviderError::ContentRefused {
        provider: PROVIDER,
        reason: error.to_string(),
    }
}

fn unsupported(capability: &'static str) -> ProviderError {
    ProviderError::Unsupported {
        provider: PROVIDER,
        capability,
    }
}

fn malformed(detail: &'static str) -> ProviderError {
    ProviderError::Malformed {
        provider: PROVIDER,
        detail: detail.to_owned(),
    }
}

fn transport(error: reqwest::Error) -> ProviderError {
    ProviderError::Transport {
        provider: PROVIDER,
        message: error.without_url().to_string(),
    }
}

async fn checked(request: RequestBuilder) -> ProviderResult<reqwest::Response> {
    let reply = request.send().await.map_err(transport)?;
    let status = reply.status();
    if status.is_success() {
        return Ok(reply);
    }
    let reason = |message: &str| message.to_owned();
    Err(match status {
        StatusCode::UNAUTHORIZED => ProviderError::Unauthorized { provider: PROVIDER },
        StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited {
            provider: PROVIDER,
            retry_after: reply
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok())
                .map(Duration::from_secs),
            message: reason("ViceVox rate limit"),
        },
        status if status.is_server_error() => ProviderError::Unavailable {
            provider: PROVIDER,
            status: status.as_u16(),
            message: reason("ViceVox service error"),
        },
        _ => {
            let problem = reply.json::<Problem>().await.ok();
            ProviderError::Rejected {
                provider: PROVIDER,
                status: status.as_u16(),
                code: problem.as_ref().and_then(|problem| problem.code.clone()),
                message: problem
                    .and_then(|problem| problem.detail)
                    .unwrap_or_else(|| reason("ViceVox refused the request")),
            }
        }
    })
}

async fn response<T: DeserializeOwned>(request: RequestBuilder) -> ProviderResult<T> {
    checked(request)
        .await?
        .json()
        .await
        .map_err(|_| malformed("unexpected JSON"))
}

#[cfg(test)]
mod tests;
