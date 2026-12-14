//! Where the daily trend refresh gets its readings, in production.
//!
//! [`HttpTrendFeed`] fetches a configured JSON endpoint through the shared [`HttpTransport`].
//! [`PushOnlyFeed`] returns nothing, for deployments whose readings arrive in the job payload.
//! [`MisconfiguredFeed`] fails loudly, so "no trends" and "broken trends" differ in the logs.

use async_trait::async_trait;
use looptake_core::{Platform, TrendKind};
use looptake_providers::{HttpTransport, ProviderError, ProviderResult};
use serde::Deserialize;

use crate::ports::{TrendFeed, TrendObservation};

/// The provider name these failures are attributed to.
const PROVIDER: &str = "trend-feed";

/// The wire shape [`HttpTrendFeed`] expects: four fields, deliberately provider-neutral so any
/// feed, aggregator or static file can produce it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct FeedResponse {
    trends: Vec<FeedRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeedRow {
    kind: TrendKind,
    title: String,
    metric: i64,
}

/// A trend feed over HTTP.
#[derive(Debug, Clone)]
pub struct HttpTrendFeed {
    transport: HttpTransport,
    base_url: String,
    api_key: Option<String>,
}

impl HttpTrendFeed {
    /// A feed at `base_url`. The platform is appended as `?platform=…` (or `&platform=…`), so the
    /// base may carry its own path and query.
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: impl Into<String>) -> Self {
        Self {
            transport,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: None,
        }
    }

    /// Send `Authorization: Bearer …` with every request.
    #[must_use]
    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        let key = api_key.into();
        self.api_key = (!key.trim().is_empty()).then_some(key);
        self
    }

    /// The base URL, for the start-up log.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[async_trait]
impl TrendFeed for HttpTrendFeed {
    fn name(&self) -> &'static str {
        "http"
    }

    async fn observe(&self, platform: Platform) -> ProviderResult<Vec<TrendObservation>> {
        let url = platform_url(&self.base_url, platform);
        let key = self.api_key.clone();

        let response: FeedResponse = self
            .transport
            .send_json(PROVIDER, move |client| {
                let request = client.get(&url);
                match &key {
                    Some(key) => request.bearer_auth(key),
                    None => request,
                }
            })
            .await?;

        Ok(response
            .trends
            .into_iter()
            .filter(|row| !row.title.trim().is_empty())
            // A zero metric can never rank and would only use up the caller's `limit`.
            .filter(|row| row.metric > 0)
            .map(|row| TrendObservation {
                kind: row.kind,
                title: row.title.trim().to_owned(),
                metric: row.metric,
            })
            .collect())
    }
}

/// The URL for one platform.
///
/// Built by hand because the configured base may already carry a query. The platform token is a
/// fixed string, so nothing needs escaping.
fn platform_url(base: &str, platform: Platform) -> String {
    let separator = if base.contains('?') { '&' } else { '?' };
    format!("{base}{separator}platform={}", platform.as_str())
}

/// A feed for a deployment whose readings arrive in the job payload. Answers with nothing.
///
/// [`crate::main`] picks it only when no feed URL is configured, and logs that at start-up.
#[derive(Debug, Clone, Copy, Default)]
pub struct PushOnlyFeed;

#[async_trait]
impl TrendFeed for PushOnlyFeed {
    fn name(&self) -> &'static str {
        "push"
    }

    async fn observe(&self, _platform: Platform) -> ProviderResult<Vec<TrendObservation>> {
        Ok(Vec::new())
    }
}

/// A feed that refuses, for a deployment that configured a URL this build cannot parse.
///
/// Fails loudly into `last_error`, unlike [`PushOnlyFeed`].
#[derive(Debug, Clone, Copy)]
pub struct MisconfiguredFeed {
    reason: &'static str,
}

impl MisconfiguredFeed {
    /// A feed that answers every call with `reason`.
    #[must_use]
    pub const fn new(reason: &'static str) -> Self {
        Self { reason }
    }
}

#[async_trait]
impl TrendFeed for MisconfiguredFeed {
    fn name(&self) -> &'static str {
        "misconfigured"
    }

    async fn observe(&self, _platform: Platform) -> ProviderResult<Vec<TrendObservation>> {
        Err(ProviderError::Config(self.reason))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_shape_is_four_fields_and_nothing_else() {
        // A small, provider-neutral shape any feed source can produce.
        let parsed: FeedResponse = serde_json::from_str(
            r#"{"trends":[{"kind":"sound","title":"Blue Hour","metric":91000}]}"#,
        )
        .expect("the documented shape");
        assert_eq!(parsed.trends.len(), 1);
        assert_eq!(parsed.trends[0].kind, TrendKind::Sound);
    }

    #[test]
    fn a_base_that_already_carries_a_query_gets_an_ampersand() {
        // The base may carry its own query; a second `?` breaks some servers.
        assert_eq!(
            platform_url("https://feed.example/trends", Platform::TikTok),
            "https://feed.example/trends?platform=tiktok"
        );
        assert_eq!(
            platform_url(
                "https://feed.example/trends?tenant=looptake",
                Platform::YouTube
            ),
            "https://feed.example/trends?tenant=looptake&platform=youtube"
        );
    }

    #[tokio::test]
    async fn a_push_only_feed_is_empty_rather_than_failing() {
        // Its readings come from the job payload, so failing would bury a working refresh.
        let feed = PushOnlyFeed;
        assert!(
            feed.observe(Platform::TikTok)
                .await
                .expect("push feeds do not fail")
                .is_empty()
        );
        assert_eq!(feed.name(), "push");
    }

    #[tokio::test]
    async fn a_misconfigured_feed_fails_rather_than_pretending_to_be_a_push_deployment() {
        // An empty `GET /trends` must not hide a misconfiguration in the logs.
        let feed = MisconfiguredFeed::new("LOOPTAKE_TRENDS_FEED_URL is not a URL");
        let error = feed
            .observe(Platform::TikTok)
            .await
            .expect_err("a misconfigured feed refuses");
        assert!(matches!(error, ProviderError::Config(_)));
        assert!(
            !error.is_retriable(),
            "a configuration error is not fixed by trying again"
        );
    }
}

/// Web-search readings, for a deployment with no licensed feed. Unknown kinds are dropped.
#[derive(Debug, Clone)]
pub struct WebSearchFeed {
    gateway: std::sync::Arc<looptake_providers::Gateway>,
}

impl WebSearchFeed {
    #[must_use]
    pub const fn new(gateway: std::sync::Arc<looptake_providers::Gateway>) -> Self {
        Self { gateway }
    }
}

#[async_trait]
impl TrendFeed for WebSearchFeed {
    fn name(&self) -> &'static str {
        "web-search"
    }

    async fn observe(&self, platform: Platform) -> ProviderResult<Vec<TrendObservation>> {
        let readings = self.gateway.trends(platform.as_str()).await?;
        Ok(readings
            .into_iter()
            .filter_map(|reading| {
                Some(TrendObservation {
                    kind: reading.kind.parse::<TrendKind>().ok()?,
                    title: reading.title,
                    metric: reading.metric,
                })
            })
            .collect())
    }
}
