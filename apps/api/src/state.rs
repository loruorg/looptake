//! What every handler is given, and the durations it is given them for.
//!
//! One struct, cloned per request, holding `Arc`s. Durations and limits are constants here so
//! they are easy to find and audit.

use std::sync::Arc;

use chrono::Duration;
use looptake_core::{Clock, Entropy};

use crate::config::Config;
use crate::crypto::Sealer;
use crate::ports::{AudioExtractor, Suggester};
use crate::ratelimit::Limiter;
use crate::store::Store;

/// How long a session cookie lives without use, in days. The window slides on use.
pub const SESSION_DAYS: i64 = 30;

/// How long a stored idempotent response can be replayed, in hours.
pub const IDEMPOTENCY_HOURS: i64 = 24;

/// The biggest request body either surface accepts, in bytes.
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// The issuer an authenticator app displays.
pub const TOTP_ISSUER: &str = "Looptake";

/// Everything a handler needs.
#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn Store>,
    pub clock: Arc<dyn Clock>,
    /// Session tokens, API keys, TOTP secrets and webhook secrets all come from here. Injected so a
    /// test can assert on the value.
    pub entropy: Arc<dyn Entropy>,
    /// Seals the secrets this API stores. See [`crate::crypto::Sealer`].
    pub sealer: Sealer,
    /// Seals, refreshes and revokes the teams' `ViceVox` credentials. Its vault is a different key
    /// from `sealer`; both derive from the application key.
    pub connector: Arc<looptake_providers::Connector>,
    /// The `ViceVox` API.
    pub vicevox: Arc<looptake_providers::ViceVox>,
    pub suggester: Arc<dyn Suggester>,
    /// The model the Lab's Advisor, Director and Looks write with.
    pub chat: Arc<dyn looptake_providers::ChatProvider>,
    /// Which provider runs which model: what `GET /models` reports as available.
    pub router: Arc<looptake_providers::Router>,
    pub extractor: Arc<dyn AudioExtractor>,
    /// Finished media lives here; `GET /content/{id}/download` signs a URL into it.
    pub storage: Arc<dyn looptake_storage::ObjectStore>,
    pub limiter: Arc<Limiter>,
    pub config: Arc<Settings>,
    /// Reads an OAuth client's metadata document when its `client_id` is a URL. Guarded like every
    /// customer-chosen URL.
    pub client_metadata: Arc<dyn crate::oauth::ClientMetadataSource>,
    /// Reads a product page for an app that starts from a link. Guarded the same way.
    pub pages: Arc<dyn crate::pages::PageReader>,
    /// How this deployment bills: Stripe, or off when the Stripe env is unset.
    pub billing: crate::billing::Billing,
}

/// The parts of [`Config`] a handler is allowed to see.
///
/// A projection, so no database URL or OAuth client secret reaches a handler.
#[derive(Debug, Clone)]
pub struct Settings {
    /// `https://looptake.com`, no trailing slash.
    pub public_url: String,
    /// `https://looptake.com/api/v1`. Interpolated into every `statusUrl`.
    pub api_base: String,
    pub cookie_domain: Option<String>,
    /// `false` only on a deployment served over plain HTTP.
    pub secure_cookies: bool,
    /// Origins allowed to send credentialed browser requests.
    pub allowed_origins: Vec<String>,
    /// Lowercased emails granted platform admin at sign-up and sign-in.
    pub admin_emails: Vec<String>,
    /// Whether mail can reach a user. Without it, a new address counts as verified.
    pub mail: bool,
}

impl Settings {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            public_url: config.public_url.clone(),
            api_base: config.api_base(),
            cookie_domain: config.cookie_domain.clone(),
            secure_cookies: config.secure_cookies,
            allowed_origins: config.allowed_origins.clone(),
            admin_emails: config.admin_emails.clone(),
            mail: config.mail,
        }
    }
}

impl std::fmt::Debug for AppState {
    /// Hand-written so no key, cipher or connection string can reach a log through a state dump.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// How long a new session lasts.
    #[must_use]
    pub fn session_ttl(&self) -> Duration {
        Duration::days(SESSION_DAYS)
    }

    /// How long a stored idempotent response can be replayed.
    #[must_use]
    pub fn idempotency_ttl(&self) -> Duration {
        Duration::hours(IDEMPOTENCY_HOURS)
    }

    /// The absolute URL of a path under `/api/v1`, for a `statusUrl`.
    #[must_use]
    pub fn api_url(&self, path: &str) -> String {
        format!("{}{path}", self.config.api_base)
    }

    /// The short URL a post's attribution link resolves from.
    ///
    /// On the public origin, not under `/api/v1`: it must be short enough for a bio. `robots.txt`
    /// disallows `/go?` so crawlers do not inflate the click count.
    #[must_use]
    pub fn short_url(&self, slug: &str) -> String {
        format!("{}/go/{slug}", self.config.public_url.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_idempotency_window_outlives_any_plausible_retry() {
        // A replay window must cover an overnight outage.
        const { assert!(IDEMPOTENCY_HOURS >= 24) };
    }
}
