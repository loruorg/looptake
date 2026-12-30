//! Configuration, read once at boot, with every failure fatal.
//!
//! Security-relevant values have no default: a fallback would run production on a development
//! setting (an app key in the source tree, CORS off). Required fields
//! abort with the variable's name. [`Config`]'s `Debug` and `ConfigError` never print a secret
//! or a value.

/// Environment variable names, in one place so a deployment checklist has something to read. The
/// application key is not here: the caller resolves it (`looptake_providers::AppKey`).
pub const ENV_DATABASE_URL: &str = "DATABASE_URL";
/// The canonical public origin, e.g. `https://looptake.com`. Interpolated into every `statusUrl`.
/// The session cookie is `Secure` exactly when it is `https://`.
pub const ENV_PUBLIC_URL: &str = "LOOPTAKE_PUBLIC_URL";
/// Comma-separated origins allowed to send credentialed browser requests. Default: the public
/// origin.
pub const ENV_ALLOWED_ORIGINS: &str = "LOOPTAKE_ALLOWED_ORIGINS";
/// `None` means a host-only session cookie, which is stricter than any domain we could guess.
pub const ENV_COOKIE_DOMAIN: &str = "LOOPTAKE_COOKIE_DOMAIN";
pub const ENV_BIND: &str = "LOOPTAKE_BIND";

/// Comma-separated emails granted platform admin at sign-up and sign-in.
pub const ENV_ADMIN_EMAILS: &str = "LOOPTAKE_ADMIN_EMAILS";

/// Every variable this binary reads.
pub const ENV_STRIPE_SECRET_KEY: &str = "LOOPTAKE_STRIPE_SECRET_KEY";
pub const ENV_STRIPE_WEBHOOK_SECRET: &str = "LOOPTAKE_STRIPE_WEBHOOK_SECRET";
pub const ENV_TURMITE_URL: &str = "LOOPTAKE_TURMITE_URL";
pub const ENV_TURMITE_API_KEY: &str = "LOOPTAKE_TURMITE_API_KEY";
pub const ENV_TURMITE_IPN_SECRET: &str = "LOOPTAKE_TURMITE_IPN_SECRET";

pub const ALL_ENV: &[&str] = &[
    ENV_DATABASE_URL,
    ENV_PUBLIC_URL,
    ENV_ALLOWED_ORIGINS,
    ENV_COOKIE_DOMAIN,
    ENV_BIND,
    ENV_STRIPE_SECRET_KEY,
    ENV_STRIPE_WEBHOOK_SECRET,
    ENV_TURMITE_URL,
    ENV_TURMITE_API_KEY,
    ENV_TURMITE_IPN_SECRET,
    ENV_ADMIN_EMAILS,
];

/// Stripe keys. Both or neither: billing is off without them.
#[derive(Clone)]
pub struct StripeKeys {
    pub secret_key: String,
    pub webhook_secret: String,
    /// Crypto payments for the same plans.
    pub turmite: Option<TurmiteKeys>,
}

/// A project on a Turmite payment server. All three or none.
#[derive(Clone)]
pub struct TurmiteKeys {
    /// Where the server answers, e.g. `https://pay.example.com`.
    pub url: String,
    pub api_key: String,
    pub ipn_secret: String,
}

impl std::fmt::Debug for TurmiteKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurmiteKeys").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for StripeKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeKeys").finish_non_exhaustive()
    }
}

/// Bytes in the application key. 32, because it is fed to HKDF and to a 256-bit AEAD.
pub use looptake_providers::APP_KEY_BYTES;

/// Why the process must not start.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    /// Never carries the value. See the module docs.
    #[error("{name} is not valid: {reason}")]
    Invalid {
        name: &'static str,
        reason: &'static str,
    },
    /// The mail settings. The message names the variable and never carries its value.
    #[error("mail: {0}")]
    Mail(String),
}

/// The resolved settings.
pub struct Config {
    pub database_url: String,
    /// 32 bytes, already decoded. See [`ENV_APP_KEY`].
    pub app_key: [u8; APP_KEY_BYTES],
    /// Canonical public origin with no trailing slash, e.g. `https://looptake.com`.
    pub public_url: String,
    pub allowed_origins: Vec<String>,
    pub cookie_domain: Option<String>,
    pub bind: String,
    /// `true` when the public origin is `https://`. See [`ENV_PUBLIC_URL`].
    pub secure_cookies: bool,
    pub stripe: Option<StripeKeys>,
    /// Lowercased. See [`ENV_ADMIN_EMAILS`].
    pub admin_emails: Vec<String>,
    /// Whether mail can reach a user. Without it, sign-up asks for no verified address.
    pub mail: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("public_url", &self.public_url)
            .field("allowed_origins", &self.allowed_origins)
            .field("cookie_domain", &self.cookie_domain)
            .field("bind", &self.bind)
            .field("secure_cookies", &self.secure_cookies)
            .field("stripe", &self.stripe.is_some())
            .field("mail", &self.mail)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// Read from the environment, refusing to produce a half-configured value. `app_key` is the
    /// deployment's application key, which the caller resolves.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] on the first missing or unusable variable. The process is expected to log
    /// it and exit non-zero.
    pub fn from_env(app_key: &looptake_providers::AppKey) -> Result<Self, ConfigError> {
        let database_url = required(ENV_DATABASE_URL)?;
        let public_url = parse_public_url(&required(ENV_PUBLIC_URL)?)?;
        let allowed_origins = match std::env::var(ENV_ALLOWED_ORIGINS) {
            Ok(raw) if !raw.trim().is_empty() => parse_origins(&raw)?,
            _ => vec![public_url.clone()],
        };

        let cookie_domain = std::env::var(ENV_COOKIE_DOMAIN)
            .ok()
            .filter(|domain| !domain.trim().is_empty());

        // A browser drops a `Secure` cookie set over plain HTTP, so the scheme decides.
        let secure_cookies = public_url.starts_with("https://");

        let mail = looptake_providers::MailTransport::from_env()
            .map_err(|error| ConfigError::Mail(error.to_string()))?
            .is_some();

        Ok(Self {
            database_url,
            app_key: *app_key.bytes(),
            public_url,
            allowed_origins,
            cookie_domain,
            bind: std::env::var(ENV_BIND).unwrap_or_else(|_| "0.0.0.0:8080".to_owned()),
            secure_cookies,
            stripe: parse_stripe()?,
            admin_emails: parse_admin_emails(&std::env::var(ENV_ADMIN_EMAILS).unwrap_or_default()),
            mail,
        })
    }

    /// The API base every `statusUrl` is built from: the public origin plus `/api/v1`.
    #[must_use]
    pub fn api_base(&self) -> String {
        format!("{}/api/v1", self.public_url)
    }
}

/// `A@x.com, b@y.com` to `["a@x.com", "b@y.com"]`.
#[must_use]
pub fn parse_admin_emails(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|entry| entry.trim().to_lowercase())
        .filter(|entry| entry.contains('@'))
        .collect()
}

fn required(name: &'static str) -> Result<String, ConfigError> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ConfigError::Missing(name)),
    }
}

fn parse_public_url(raw: &str) -> Result<String, ConfigError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(ConfigError::Invalid {
            name: ENV_PUBLIC_URL,
            reason: "must be an absolute http(s) origin",
        });
    }
    if trimmed.contains(char::is_whitespace) {
        return Err(ConfigError::Invalid {
            name: ENV_PUBLIC_URL,
            reason: "must not contain whitespace",
        });
    }
    Ok(trimmed.to_owned())
}

/// Split the comma-separated origin list and refuse a wildcard.
///
/// `*` is refused: browsers reject credentialed CORS with a wildcard origin anyway.
fn parse_origins(raw: &str) -> Result<Vec<String>, ConfigError> {
    let entries: Vec<String> = raw
        .split(',')
        .map(|entry| entry.trim().trim_end_matches('/').to_owned())
        .filter(|entry| !entry.is_empty())
        .collect();

    if entries.is_empty() {
        return Err(ConfigError::Invalid {
            name: ENV_ALLOWED_ORIGINS,
            reason: "must list at least one origin",
        });
    }
    if entries.iter().any(|entry| entry == "*") {
        return Err(ConfigError::Invalid {
            name: ENV_ALLOWED_ORIGINS,
            reason: "a wildcard origin cannot carry credentials; list the origins",
        });
    }
    Ok(entries)
}

/// Read the Stripe keys, refusing a half-configured pair.
fn parse_stripe() -> Result<Option<StripeKeys>, ConfigError> {
    let read = |name| {
        std::env::var(name)
            .ok()
            .filter(|v: &String| !v.trim().is_empty())
    };
    let turmite = turmite_keys(
        read(ENV_TURMITE_URL),
        read(ENV_TURMITE_API_KEY),
        read(ENV_TURMITE_IPN_SECRET),
    )?;
    match (read(ENV_STRIPE_SECRET_KEY), read(ENV_STRIPE_WEBHOOK_SECRET)) {
        (Some(secret_key), Some(webhook_secret)) => Ok(Some(StripeKeys {
            secret_key,
            webhook_secret,
            turmite,
        })),
        // Crypto pays for the plans, and there are none without Stripe.
        (None, None) if turmite.is_some() => Err(ConfigError::Missing(ENV_STRIPE_SECRET_KEY)),
        (None, None) => Ok(None),
        (Some(_), None) => Err(ConfigError::Missing(ENV_STRIPE_WEBHOOK_SECRET)),
        (None, Some(_)) => Err(ConfigError::Missing(ENV_STRIPE_SECRET_KEY)),
    }
}

/// The Turmite project, refusing a half-configured one: a key without the webhook secret would take
/// money for plans that never start.
fn turmite_keys(
    url: Option<String>,
    api_key: Option<String>,
    ipn_secret: Option<String>,
) -> Result<Option<TurmiteKeys>, ConfigError> {
    match (url, api_key, ipn_secret) {
        (None, None, None) => Ok(None),
        (Some(url), Some(api_key), Some(ipn_secret)) => Ok(Some(TurmiteKeys {
            url,
            api_key,
            ipn_secret,
        })),
        (None, _, _) => Err(ConfigError::Missing(ENV_TURMITE_URL)),
        (_, None, _) => Err(ConfigError::Missing(ENV_TURMITE_API_KEY)),
        (_, _, None) => Err(ConfigError::Missing(ENV_TURMITE_IPN_SECRET)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turmite_project_needs_its_url_its_key_and_its_secret() {
        let some = |value: &str| Some(value.to_owned());
        assert!(matches!(turmite_keys(None, None, None), Ok(None)));
        assert!(matches!(
            turmite_keys(some("https://pay.test"), some("k"), some("s")),
            Ok(Some(_))
        ));
        for (url, key, secret, missing) in [
            (None, some("k"), some("s"), ENV_TURMITE_URL),
            (some("u"), None, some("s"), ENV_TURMITE_API_KEY),
            (some("u"), some("k"), None, ENV_TURMITE_IPN_SECRET),
        ] {
            assert!(matches!(
                turmite_keys(url, key, secret),
                Err(ConfigError::Missing(name)) if name == missing
            ));
        }
    }

    #[test]
    fn admin_emails_are_trimmed_lowercased_and_need_an_at() {
        assert_eq!(
            parse_admin_emails(" Ops@Looptake.com, ,nobody, b@x.io "),
            vec!["ops@looptake.com".to_owned(), "b@x.io".to_owned()]
        );
        assert_eq!(parse_admin_emails(""), Vec::<String>::new());
    }

    #[test]
    fn the_public_url_is_normalised_and_checked() {
        assert_eq!(
            parse_public_url("https://looptake.com/").expect("valid"),
            "https://looptake.com"
        );
        assert!(parse_public_url("looptake.com").is_err());
        assert!(parse_public_url("https://looptake .com").is_err());
    }

    #[test]
    fn a_wildcard_origin_is_refused() {
        assert!(parse_origins("*").is_err());
        assert!(parse_origins("").is_err());
        assert_eq!(
            parse_origins("https://looptake.com/, https://www.looptake.com").expect("valid"),
            vec!["https://looptake.com", "https://www.looptake.com"]
        );
    }

    #[test]
    fn the_api_base_is_derived_from_the_public_origin() {
        let config = Config {
            database_url: String::new(),
            app_key: [0; APP_KEY_BYTES],
            public_url: "https://looptake.com".to_owned(),
            allowed_origins: Vec::new(),
            cookie_domain: None,
            bind: String::new(),
            secure_cookies: true,
            stripe: None,
            admin_emails: Vec::new(),
            mail: false,
        };
        assert_eq!(config.api_base(), "https://looptake.com/api/v1");
    }

    #[test]
    fn the_debug_impl_hides_every_secret() {
        let config = Config {
            database_url: "postgres://user:password@host/db".to_owned(),
            app_key: [9; APP_KEY_BYTES],
            public_url: "https://looptake.com".to_owned(),
            allowed_origins: vec!["https://looptake.com".to_owned()],
            cookie_domain: None,
            bind: "0.0.0.0:8080".to_owned(),
            secure_cookies: true,
            stripe: Some(StripeKeys {
                secret_key: "sk_live_shhh".to_owned(),
                webhook_secret: "whsec_shhh".to_owned(),
                turmite: Some(TurmiteKeys {
                    url: "https://pay.test".to_owned(),
                    api_key: "tm_shhh".to_owned(),
                    ipn_secret: "ipn_shhh".to_owned(),
                }),
            }),
            admin_emails: Vec::new(),
            mail: true,
        };
        let text = format!("{config:?}");
        assert!(!text.contains("password"), "{text}");
        assert!(!text.contains("shhh"), "{text}");
    }
}
