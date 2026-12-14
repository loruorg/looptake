//! The site port: [`SiteSource`], implemented by [`SiteCrawler`] and the in-memory [`FakeSite`].
//!
//! `crates/agent` uses only this port, so every crawl goes through
//! [`UrlGuard`](crate::site::UrlGuard). [`FakeSite`] holds HTML and runs the real [`extract`], so
//! tests assert on text the extractor really produces.

use std::collections::BTreeMap;

use async_trait::async_trait;
use url::Url;

use crate::error::{BlockReason, ProviderError, ProviderResult};
use crate::site::crawl::{CrawledPage, SiteCrawler, SiteSnapshot, link_priority, normalise_seed};
use crate::site::extract;
use crate::site::guard::UrlGuard;

/// The short name a fake reads a site under.
const FAKE_PROVIDER: &str = "fake-site";

/// Reads a website. Budget, link scoring, redirects and address checks belong to the
/// implementation; for a different budget, build a [`SiteCrawler`] with other
/// [`CrawlLimits`](crate::site::CrawlLimits).
#[async_trait]
pub trait SiteSource: Send + Sync {
    /// Read `url` and everything worth reading that it links to.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the URL itself is refused — a bad scheme, a private
    /// address, a `robots.txt` that disallows it — and whatever the transport reported when the
    /// seed page could not be fetched. A page that fails *after* the seed is recorded in
    /// [`SiteSnapshot::skipped`] rather than failing the read.
    async fn crawl(&self, url: &str) -> ProviderResult<SiteSnapshot>;
}

#[async_trait]
impl SiteSource for SiteCrawler {
    async fn crawl(&self, url: &str) -> ProviderResult<SiteSnapshot> {
        Self::crawl(self, url).await
    }
}

#[async_trait]
impl<T: SiteSource + ?Sized> SiteSource for std::sync::Arc<T> {
    async fn crawl(&self, url: &str) -> ProviderResult<SiteSnapshot> {
        (**self).crawl(url).await
    }
}

/// A [`SiteSource`] backed by a map of URL to HTML. Offline: no DNS, sockets or `robots.txt`. It
/// still applies [`UrlGuard::parse`], so a hostile URL is refused as in production.
#[derive(Debug, Default)]
pub struct FakeSite {
    pages: BTreeMap<String, String>,
    depth_limit: u32,
}

impl FakeSite {
    /// An empty site. Every read is a 404.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pages: BTreeMap::new(),
            depth_limit: 2,
        }
    }

    /// Add a page.
    #[must_use]
    pub fn page(mut self, url: impl Into<String>, html: impl Into<String>) -> Self {
        self.pages.insert(url.into(), html.into());
        self
    }

    /// Read only the seed, as a site whose links all fail would behave.
    #[must_use]
    pub const fn without_links(mut self) -> Self {
        self.depth_limit = 0;
        self
    }

    /// The stored HTML for `url`, matching with and without a trailing slash, as a real site does.
    fn html(&self, url: &Url) -> Option<&str> {
        let exact = url.as_str();
        let trimmed = exact.trim_end_matches('/');
        self.pages
            .get(exact)
            .or_else(|| self.pages.get(trimmed))
            .or_else(|| self.pages.get(&format!("{trimmed}/")))
            .map(String::as_str)
    }
}

#[async_trait]
impl SiteSource for FakeSite {
    async fn crawl(&self, url: &str) -> ProviderResult<SiteSnapshot> {
        let guard = UrlGuard::for_tests();
        let seed = normalise_seed(url)
            .ok_or_else(|| ProviderError::Blocked {
                url: url.chars().take(96).collect(),
                reason: BlockReason::Unparseable,
            })
            .and_then(|normalised| guard.parse(&normalised))?;

        let Some(html) = self.html(&seed) else {
            // The seed failing means there is nothing to analyse.
            return Err(ProviderError::NotFound {
                provider: FAKE_PROVIDER,
                resource: seed.to_string(),
            });
        };

        let origin = seed.origin().ascii_serialization();
        let mut snapshot = SiteSnapshot {
            seed_url: seed.to_string(),
            origin: origin.clone(),
            pages: Vec::new(),
            skipped: Vec::new(),
            total_bytes: 0,
            robots_unavailable: false,
            sitemaps: Vec::new(),
        };

        let root = extract::extract(html, &seed);
        // Same-origin links, best first, as the real crawler orders its frontier.
        let mut queue: Vec<Url> = Vec::new();
        if self.depth_limit > 0 {
            let mut candidates: Vec<Url> = root
                .links
                .iter()
                .filter_map(|link| Url::parse(link).ok())
                .filter(|link| link.origin().ascii_serialization() == origin)
                .filter(|link| link.as_str() != seed.as_str())
                .collect();
            candidates.sort_by(|a, b| {
                link_priority(b)
                    .cmp(&link_priority(a))
                    .then_with(|| a.as_str().cmp(b.as_str()))
            });
            candidates.dedup_by(|a, b| a.as_str() == b.as_str());
            queue = candidates;
        }

        snapshot.total_bytes = html.len() as u64;
        snapshot.pages.push(CrawledPage {
            url: seed.to_string(),
            status: 200,
            bytes: html.len(),
            depth: 0,
            extract: root,
        });

        for link in queue {
            let Some(body) = self.html(&link) else {
                snapshot.skipped.push(crate::site::SkippedUrl {
                    url: link.to_string(),
                    reason: "not_found".to_owned(),
                });
                continue;
            };
            snapshot.total_bytes = snapshot.total_bytes.saturating_add(body.len() as u64);
            snapshot.pages.push(CrawledPage {
                url: link.to_string(),
                status: 200,
                bytes: body.len(),
                depth: 1,
                extract: extract::extract(body, &link),
            });
        }

        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r#"<!doctype html><html><head>
        <title>Looptake — marketing that ships while you build</title>
        <meta property="og:image" content="https://looptake.com/og/home.png">
        <style>:root{--brand-accent:#5b5bff;--brand-bg:#0a0a0c;--brand-text:#f4f4f6}</style>
        </head><body>
        <nav><a href="/login">Log in</a><a href="/pricing">Pricing</a><a href="/about">About</a></nav>
        <h1>Add your website. Looptake turns it into a daily content engine.</h1>
        <p>Customers publish 30 posts a month without touching a timeline.</p>
        </body></html>"#;

    fn site() -> FakeSite {
        FakeSite::new()
            .page("https://looptake.com/", HOME)
            .page(
                "https://looptake.com/about",
                "<h1>About</h1><p>We started after shipping four products nobody heard about.</p>",
            )
            .page(
                "https://looptake.com/pricing",
                "<h1>Pricing</h1><p>Plans start at twenty-four dollars a month.</p>",
            )
    }

    #[tokio::test]
    async fn the_fake_reads_the_seed_and_its_same_site_links() {
        let snapshot = site().crawl("looptake.com").await.expect("crawl");
        let read: Vec<&str> = snapshot
            .pages
            .iter()
            .map(|page| page.url.as_str())
            .collect();
        assert_eq!(read[0], "https://looptake.com/");
        assert!(read.contains(&"https://looptake.com/about"), "{read:?}");
        assert!(read.contains(&"https://looptake.com/pricing"), "{read:?}");
    }

    #[tokio::test]
    async fn the_fake_runs_the_real_extractor_over_its_pages() {
        // Grounding checks downstream compare model quotes against exactly this text, so it must be
        // real extractor output, block breaks included.
        let snapshot = site().crawl("https://looptake.com/").await.expect("crawl");
        let home = snapshot.home().expect("a seed page");
        assert!(
            home.extract
                .text
                .contains("Customers publish 30 posts a month")
        );
        assert!(
            home.extract.text.contains('\n'),
            "block boundaries must survive"
        );
        assert_eq!(
            home.extract.headline(),
            Some("Looptake — marketing that ships while you build")
        );
        assert_eq!(
            snapshot.logo_url(),
            Some("https://looptake.com/og/home.png")
        );
        assert_eq!(snapshot.suggest_palette().accent, "#5b5bff");
    }

    #[tokio::test]
    async fn a_hostile_scheme_is_refused_by_the_same_guard_production_uses() {
        // This value comes from a customer form field; `file:///etc/passwd` is an SSRF, not a typo.
        for hostile in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://looptake.com",
        ] {
            let error = site().crawl(hostile).await.expect_err("must refuse");
            assert!(
                matches!(error, ProviderError::Blocked { .. }),
                "{hostile}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_seed_that_is_not_there_is_fatal_and_a_link_that_is_not_is_skipped() {
        let error = FakeSite::new()
            .crawl("https://looptake.com")
            .await
            .expect_err("no seed");
        assert!(matches!(error, ProviderError::NotFound { .. }), "{error:?}");
        assert!(error.releases_usage(), "there is nothing to charge for");

        let partial = FakeSite::new()
            .page("https://looptake.com/", HOME)
            .crawl("https://looptake.com")
            .await
            .expect("crawl");
        assert_eq!(partial.pages.len(), 1, "the seed still produced a snapshot");
        assert!(
            !partial.skipped.is_empty(),
            "and the pages it could not read are reported"
        );
    }

    #[tokio::test]
    async fn the_frontier_is_ordered_by_the_same_scoring_the_real_crawler_uses() {
        // `link_priority` is the real crawler's scoring: pricing above about, `/login` refused.
        let snapshot = site().crawl("https://looptake.com/").await.expect("crawl");
        let read: Vec<&str> = snapshot
            .pages
            .iter()
            .map(|page| page.url.as_str())
            .collect();
        let pricing = read
            .iter()
            .position(|url| url.ends_with("/pricing"))
            .expect("pricing");
        let about = read
            .iter()
            .position(|url| url.ends_with("/about"))
            .expect("about");
        assert!(pricing < about, "{read:?}");
        assert!(!read.iter().any(|url| url.ends_with("/login")), "{read:?}");
    }
}
