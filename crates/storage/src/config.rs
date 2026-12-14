//! Endpoint, credentials, CDN base, and the policy numbers that bound them.
//!
//! The endpoint is explicit (R2, B2, S3 or `MinIO`): the SDK's default resolver would send
//! correctly signed requests to `s3.amazonaws.com`. A bucket is required: models read their
//! inputs by URL, so media must be where they can reach it. [`open_checked`] refuses to start
//! without one, or with one it cannot write.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use looptake_core::Clock;
use url::Url;

use crate::key::StorageKey;
use crate::s3::S3Store;
use crate::store::ObjectStore;

/// Where to read how to set storage up. Every refusal at start-up names it.
pub const SETUP_DOCS: &str = "https://looptake.com/developers/docs/self-host#storage";

/// Why the server cannot start with the storage it was given. Never carries a credential.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error(
        "storage is not configured ({0}). Looptake needs an S3-compatible bucket: set \
         LOOPTAKE_S3_ENDPOINT, LOOPTAKE_S3_REGION, LOOPTAKE_S3_BUCKET, LOOPTAKE_S3_KEY_ID and \
         LOOPTAKE_S3_SECRET. See {SETUP_DOCS}"
    )]
    Config(#[from] ConfigError),
    #[error(
        "the bucket `{bucket}` at {endpoint} cannot be written ({reason}). Check the \
         LOOPTAKE_S3_* values and that the bucket exists. See {SETUP_DOCS}"
    )]
    Unwritable {
        bucket: String,
        endpoint: String,
        reason: String,
    },
}

/// The open store, and what a browser fetches from it.
#[derive(Debug, Clone)]
pub struct Storage {
    pub objects: Arc<dyn ObjectStore>,
    /// The origins other than the site that a browser reads objects from or uploads to: the
    /// bucket and the CDN. The site's content policy must allow them.
    pub browser_origins: Vec<String>,
}

/// The bucket from the environment, proved writable. `site` is the public origin: public media
/// is served from it (`/media/...`, answered by the API) when no CDN base is set.
pub async fn open_checked(site: &Url, clock: Arc<dyn Clock>) -> Result<Storage, SetupError> {
    let config = StorageConfig::from_env()?;
    let mut browser_origins = vec![config.bucket_origin()];
    browser_origins.extend(
        config
            .cdn_base()
            .map(|base| base.origin().ascii_serialization()),
    );
    let bucket = config.bucket().to_owned();
    let endpoint = config.endpoint().to_string();
    let store = S3Store::new(&config.with_site_fallback(site), clock);
    store
        .check_writable()
        .await
        .map_err(|error| SetupError::Unwritable {
            bucket,
            endpoint,
            reason: error.to_string(),
        })?;
    Ok(Storage {
        objects: Arc::new(store),
        browser_origins,
    })
}

/// The site origin as a base that `Url::join` keeps whole.
fn site_base(site: &Url) -> Url {
    let mut base = site.clone();
    base.set_path("/");
    base.set_query(None);
    base.set_fragment(None);
    base
}

/// How long a presigned URL stays valid.
///
/// A presigned URL is a bearer credential until it expires, so its life is bounded by the type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ttl(Duration);

impl Ttl {
    /// `SigV4` allows seven days; the cap here is far lower.
    pub const MAX: Duration = Duration::from_hours(12);

    /// Clamped up to this. A shorter TTL expires before the browser uses it and shows as a bare 403.
    pub const MIN: Duration = Duration::from_secs(5);

    /// Playback and download URLs are refreshed by the client, so they can be short.
    pub const DEFAULT_GET: Duration = Duration::from_mins(15);

    /// Long enough to push a large source video over a domestic uplink.
    pub const DEFAULT_PUT: Duration = Duration::from_mins(30);

    /// Clamps rather than erroring, in both directions. Less access is the safe failure upward, and a
    /// `Result` would only be unwrapped to a default at every call site.
    #[must_use]
    pub fn new(requested: Duration) -> Self {
        Self(requested.clamp(Self::MIN, Self::MAX))
    }

    /// A 15-minute read URL.
    #[must_use]
    pub fn for_get() -> Self {
        Self::new(Self::DEFAULT_GET)
    }

    /// A 30-minute write URL.
    #[must_use]
    pub fn for_put() -> Self {
        Self::new(Self::DEFAULT_PUT)
    }

    #[must_use]
    pub const fn as_duration(self) -> Duration {
        self.0
    }

    #[must_use]
    pub const fn seconds(self) -> u64 {
        self.0.as_secs()
    }
}

impl Default for Ttl {
    fn default() -> Self {
        Self::for_get()
    }
}

/// Static S3 credentials.
///
/// Never `Debug`-printed, never `Display`-ed, never serialised.
#[derive(Clone)]
pub struct Credentials {
    key_id: String,
    secret: String,
}

impl Credentials {
    #[must_use]
    pub fn new(key_id: impl Into<String>, secret: impl Into<String>) -> Self {
        Self {
            key_id: key_id.into(),
            secret: secret.into(),
        }
    }

    pub(crate) fn key_id(&self) -> &str {
        &self.key_id
    }

    pub(crate) fn secret(&self) -> &str {
        &self.secret
    }
}

/// Redacted on purpose, and regression-tested, so `?config` in a log cannot leak a secret.
/// The key id is redacted too: it names the account.
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("key_id", &Redacted)
            .field("secret", &Redacted)
            .finish()
    }
}

struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable {0}")]
    MissingEnv(&'static str),

    #[error("{name} must be an absolute URL: {reason}")]
    NotAUrl { name: &'static str, reason: String },

    #[error("{name} must be https:// (http:// is allowed only on loopback)")]
    InsecureUrl { name: &'static str },

    #[error("{name} must not carry a username, password, query string or fragment")]
    UrlHasExtras { name: &'static str },

    #[error("`{0}` is not a valid S3 bucket name")]
    BadBucket(String),

    #[error("a region is required; R2 uses `auto`")]
    MissingRegion,
}

/// Everything needed to reach the bucket, plus the CDN base that fronts it.
#[derive(Debug, Clone)]
pub struct StorageConfig {
    endpoint: Url,
    region: String,
    bucket: String,
    credentials: Credentials,
    force_path_style: bool,
    cdn_base: Option<Url>,
    max_inline_object_bytes: u64,
}

/// The ceiling on bytes that may pass through this process in one call.
///
/// Not a limit on object size: `put`/`get` buffer the whole body. Larger transfers go
/// browser-to-bucket through [`presigned_put`](crate::ObjectStore::presigned_put).
pub const MAX_INLINE_OBJECT_BYTES: u64 = 256 * 1024 * 1024;

impl StorageConfig {
    /// Validated constructor. Everything that would weaken transport security is refused here.
    pub fn new(
        endpoint: &str,
        region: impl Into<String>,
        bucket: impl Into<String>,
        credentials: Credentials,
        force_path_style: bool,
    ) -> Result<Self, ConfigError> {
        let endpoint = parse_secure_url("LOOPTAKE_S3_ENDPOINT", endpoint)?;
        let region = region.into();
        if region.trim().is_empty() {
            return Err(ConfigError::MissingRegion);
        }
        let bucket = bucket.into();
        if !is_valid_bucket_name(&bucket) {
            return Err(ConfigError::BadBucket(bucket));
        }
        Ok(Self {
            endpoint,
            region,
            bucket,
            credentials,
            force_path_style,
            cdn_base: None,
            max_inline_object_bytes: MAX_INLINE_OBJECT_BYTES,
        })
    }

    /// Attach the CDN origin that fronts the bucket for public media.
    ///
    /// The base path is normalised to end with `/`; otherwise `Url::join` drops its last segment.
    pub fn with_cdn_base(mut self, base: &str) -> Result<Self, ConfigError> {
        let mut url = parse_secure_url("LOOPTAKE_CDN_BASE", base)?;
        // A query or fragment on the base would put the key in the query string. Userinfo would put
        // credentials in a URL handed to a browser.
        if url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
            return Err(ConfigError::UrlHasExtras {
                name: "LOOPTAKE_CDN_BASE",
            });
        }
        if !url.path().ends_with('/') {
            let path = format!("{}/", url.path());
            url.set_path(&path);
        }
        self.cdn_base = Some(url);
        Ok(self)
    }

    /// Serve public media from the site (`/media/...`, answered by the API) when no CDN base is
    /// set. The site is already checked by the binary's configuration, and may be plain HTTP on a
    /// private network.
    #[must_use]
    pub fn with_site_fallback(mut self, site: &Url) -> Self {
        if self.cdn_base.is_none() {
            self.cdn_base = Some(site_base(site));
        }
        self
    }

    /// Override the in-process transfer ceiling. Clamped to [`MAX_INLINE_OBJECT_BYTES`].
    #[must_use]
    pub fn with_max_inline_object_bytes(mut self, bytes: u64) -> Self {
        self.max_inline_object_bytes = bytes.min(MAX_INLINE_OBJECT_BYTES);
        self
    }

    #[must_use]
    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    #[must_use]
    pub fn region(&self) -> &str {
        &self.region
    }

    #[must_use]
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    #[must_use]
    pub const fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    #[must_use]
    pub const fn force_path_style(&self) -> bool {
        self.force_path_style
    }

    #[must_use]
    pub const fn cdn_base(&self) -> Option<&Url> {
        self.cdn_base.as_ref()
    }

    #[must_use]
    pub const fn max_inline_object_bytes(&self) -> u64 {
        self.max_inline_object_bytes
    }

    /// The origin a presigned URL points at: the endpoint, or the bucket's host under it when
    /// addressing is virtual-hosted.
    #[must_use]
    pub fn bucket_origin(&self) -> String {
        let origin = self.endpoint.origin().ascii_serialization();
        if self.force_path_style {
            return origin;
        }
        let scheme = self.endpoint.scheme();
        origin.replacen(
            &format!("{scheme}://"),
            &format!("{scheme}://{}.", self.bucket),
            1,
        )
    }

    /// The unauthenticated CDN URL for an object, if there is one.
    ///
    /// `None` when no CDN base is configured or the key's retention class is not public. The URL has
    /// no signature or expiry; anything that needs authorisation must use
    /// [`presigned_get`](crate::ObjectStore::presigned_get).
    #[must_use]
    pub fn public_url(&self, key: &StorageKey) -> Option<Url> {
        public_url_from(self.cdn_base.as_ref(), key)
    }

    /// Read from the environment, so the secret stays out of the image and the repository.
    pub fn from_env() -> Result<Self, ConfigError> {
        let get = |name: &'static str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::MissingEnv(name))
        };

        let endpoint = get("LOOPTAKE_S3_ENDPOINT")?;
        let region = get("LOOPTAKE_S3_REGION")?;
        let bucket = get("LOOPTAKE_S3_BUCKET")?;
        let key_id = get("LOOPTAKE_S3_KEY_ID")?;
        let secret = get("LOOPTAKE_S3_SECRET")?;
        // R2 and `MinIO` want path style; AWS does not. Opt-in, not sniffed from the hostname.
        let force_path_style = std::env::var("LOOPTAKE_S3_PATH_STYLE")
            .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));

        let config = Self::new(
            &endpoint,
            region,
            bucket,
            Credentials::new(key_id, secret),
            force_path_style,
        )?;
        match std::env::var("LOOPTAKE_CDN_BASE") {
            Ok(base) if !base.trim().is_empty() => config.with_cdn_base(&base),
            _ => Ok(config),
        }
    }
}

/// The one implementation of "what is this object's public URL", shared by [`StorageConfig`] and
/// by both [`ObjectStore`](crate::ObjectStore) implementations.
pub(crate) fn public_url_from(base: Option<&Url>, key: &StorageKey) -> Option<Url> {
    if !key.retention().is_publicly_addressable() {
        return None;
    }
    // Cannot escape the base: key segments are `[A-Za-z0-9._-]` and the base ends in `/`.
    // A join failure is `None`, not a panic.
    base?.join(&key.to_path()).ok()
}

/// Parse a URL and refuse plaintext anywhere it could carry traffic off the machine.
///
/// Plaintext to a remote host would put the `SigV4` signature and every object byte on the wire in
/// the clear. Loopback is the one exception, for a local `MinIO` in development.
fn parse_secure_url(name: &'static str, raw: &str) -> Result<Url, ConfigError> {
    let url = Url::parse(raw).map_err(|error| ConfigError::NotAUrl {
        name,
        reason: error.to_string(),
    })?;
    let host = url.host_str().unwrap_or_default();
    // `*.localhost` resolves to the loopback in browsers, and to a container on a compose
    // network: the bundled `MinIO` is `minio.localhost` to both.
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "minio")
        || host.ends_with(".localhost");
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback => Ok(url),
        _ => Err(ConfigError::InsecureUrl { name }),
    }
}

/// S3 bucket naming rules, enforced so a malformed value cannot become part of a URL.
fn is_valid_bucket_name(name: &str) -> bool {
    if !(3..=63).contains(&name.len()) {
        return false;
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return false;
    }
    let ends_alphanumeric = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
        && name
            .bytes()
            .next_back()
            .is_some_and(|b| b.is_ascii_alphanumeric());
    // An IP-shaped name is reserved and would be ambiguous in a virtual-hosted-style URL.
    let looks_like_ip = name.split('.').count() == 4
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    ends_alphanumeric && !looks_like_ip && !name.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::ObjectKind;
    use looptake_core::{SeededEntropy, TeamId, WorkspaceId};

    fn credentials() -> Credentials {
        Credentials::new("AKIAEXAMPLEKEYID", "super-secret-value")
    }

    fn config() -> StorageConfig {
        StorageConfig::new(
            "https://abc123.r2.cloudflarestorage.com",
            "auto",
            "looptake-media",
            credentials(),
            true,
        )
        .expect("valid config")
    }

    fn media_key() -> StorageKey {
        let entropy = SeededEntropy::for_tests(3);
        StorageKey::new(
            TeamId::generate(&entropy),
            WorkspaceId::generate(&entropy),
            ObjectKind::Render,
            looptake_core::uuid_v4(&entropy),
            "final.mp4",
        )
        .expect("valid key")
    }

    fn invoice_key() -> StorageKey {
        let entropy = SeededEntropy::for_tests(4);
        StorageKey::team_scoped(
            TeamId::generate(&entropy),
            ObjectKind::Invoice,
            looptake_core::uuid_v4(&entropy),
            "2026-08.pdf",
        )
        .expect("valid key")
    }

    #[test]
    fn credentials_never_appear_in_debug_output() {
        let rendered = format!("{:?}", credentials());
        assert!(
            !rendered.contains("super-secret-value"),
            "secret leaked: {rendered}"
        );
        assert!(
            !rendered.contains("AKIAEXAMPLEKEYID"),
            "key id leaked: {rendered}"
        );

        // And not through the struct that holds them either, which is the one somebody logs.
        let rendered = format!("{:?}", config());
        assert!(
            !rendered.contains("super-secret-value"),
            "secret leaked via config: {rendered}"
        );
        assert!(
            !rendered.contains("AKIAEXAMPLEKEYID"),
            "key id leaked via config: {rendered}"
        );
    }

    #[test]
    fn plaintext_endpoints_are_refused_except_on_loopback() {
        let build = |endpoint: &str| {
            StorageConfig::new(endpoint, "auto", "looptake-media", credentials(), true)
        };
        assert!(build("https://abc123.r2.cloudflarestorage.com").is_ok());
        // Plaintext to a remote host puts the SigV4 signature and every object byte in the clear.
        assert!(matches!(
            build("http://abc123.r2.cloudflarestorage.com"),
            Err(ConfigError::InsecureUrl { .. })
        ));
        assert!(build("ftp://example.com").is_err());
        assert!(build("not a url").is_err());
        // Local development against MinIO is the one exception.
        assert!(build("http://127.0.0.1:9000").is_ok());
        assert!(build("http://localhost:9000").is_ok());
    }

    #[test]
    fn bucket_names_are_validated() {
        let build = |bucket: &str| {
            StorageConfig::new(
                "https://s3.example.com",
                "auto",
                bucket,
                credentials(),
                true,
            )
        };
        assert!(build("looptake-media").is_ok());
        assert!(build("ab").is_err(), "too short");
        assert!(build(&"a".repeat(64)).is_err(), "too long");
        assert!(build("Looptake").is_err(), "uppercase");
        assert!(build("-leading").is_err());
        assert!(build("trailing-").is_err());
        assert!(
            build("192.168.1.1").is_err(),
            "ip-shaped names are reserved"
        );
        assert!(build("a..b").is_err());
        // Injection attempts must not survive into a URL.
        assert!(build("bucket/../other").is_err());
        assert!(build("bucket?x=1").is_err());
    }

    #[test]
    fn a_ttl_is_clamped_at_both_ends() {
        // Too long is a standing grant; too short is a URL that 403s in the browser.
        assert_eq!(Ttl::new(Duration::from_hours(720)).as_duration(), Ttl::MAX);
        assert_eq!(Ttl::new(Duration::ZERO).as_duration(), Ttl::MIN);
        assert_eq!(Ttl::new(Duration::from_mins(5)).seconds(), 300);
        assert!(
            Ttl::MAX <= Duration::from_hours(24),
            "the cap must stay under a day"
        );
        assert!(Ttl::for_get().as_duration() <= Ttl::for_put().as_duration());
    }

    #[test]
    fn there_is_no_public_url_without_a_cdn_base() {
        assert_eq!(config().public_url(&media_key()), None);
    }

    #[test]
    fn a_public_url_is_the_cdn_base_plus_the_key() {
        let config = config()
            .with_cdn_base("https://cdn.looptake.com")
            .expect("valid base");
        let key = media_key();
        let url = config
            .public_url(&key)
            .expect("media is publicly addressable");
        assert_eq!(
            url.as_str(),
            format!("https://cdn.looptake.com/{}", key.to_path())
        );
    }

    #[test]
    fn a_cdn_base_with_a_path_keeps_it() {
        // `Url::join` replaces the last segment of a base path without a trailing slash.
        let config = config()
            .with_cdn_base("https://cdn.looptake.com/assets")
            .expect("valid base");
        let key = media_key();
        let url = config.public_url(&key).expect("url");
        assert!(url.path().starts_with("/assets/"), "{url}");
        assert!(url.as_str().ends_with(&key.to_path()), "{url}");
    }

    #[test]
    fn private_retention_classes_never_get_a_public_url() {
        // Refusal must happen inside `public_url`, not at call sites: an invoice URL that escapes once
        // is permanent.
        let config = config()
            .with_cdn_base("https://cdn.looptake.com")
            .expect("valid base");
        assert_eq!(config.public_url(&invoice_key()), None);

        let entropy = SeededEntropy::for_tests(9);
        let scratch = StorageKey::new(
            TeamId::generate(&entropy),
            WorkspaceId::generate(&entropy),
            ObjectKind::Frame,
            looptake_core::uuid_v4(&entropy),
            "frame-000001.png",
        )
        .expect("valid key");
        assert_eq!(config.public_url(&scratch), None);
    }

    #[test]
    fn a_public_url_can_never_escape_the_cdn_base() {
        // Belt and braces over `FileName`'s validation: the joined URL must stay under the base path.
        let config = config()
            .with_cdn_base("https://cdn.looptake.com/media/")
            .expect("valid base");
        let url = config.public_url(&media_key()).expect("url");
        assert_eq!(url.host_str(), Some("cdn.looptake.com"));
        assert!(url.path().starts_with("/media/"), "{url}");
        assert_eq!(url.query(), None);
    }

    #[test]
    fn a_cdn_base_may_not_carry_a_query_fragment_or_credentials() {
        // A query on the base would put the key in the query string; userinfo puts credentials in a
        // browser URL.
        assert!(matches!(
            config().with_cdn_base("https://cdn.looptake.com/?v=1"),
            Err(ConfigError::UrlHasExtras { .. })
        ));
        assert!(matches!(
            config().with_cdn_base("https://cdn.looptake.com/#x"),
            Err(ConfigError::UrlHasExtras { .. })
        ));
        assert!(matches!(
            config().with_cdn_base("https://user:pass@cdn.looptake.com/"),
            Err(ConfigError::UrlHasExtras { .. })
        ));
        // And it must be https, for the same reason the endpoint must be.
        assert!(matches!(
            config().with_cdn_base("http://cdn.looptake.com/"),
            Err(ConfigError::InsecureUrl { .. })
        ));
    }

    #[test]
    fn the_inline_transfer_ceiling_cannot_be_raised_by_configuration() {
        // Lowering it is a deployment choice; raising it would let one upload pin an API worker.
        let raised = config().with_max_inline_object_bytes(u64::MAX);
        assert_eq!(raised.max_inline_object_bytes(), MAX_INLINE_OBJECT_BYTES);
        let lowered = config().with_max_inline_object_bytes(1024);
        assert_eq!(lowered.max_inline_object_bytes(), 1024);
    }
}
