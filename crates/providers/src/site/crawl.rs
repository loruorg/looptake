//! Fetching the pages, in the order that spends a small budget well.
//!
//! [`SiteFetcher`] fetches one URL safely: guard, DNS pinning (`resolve_to_addrs`, so the
//! connection goes only where the check looked) and a manual redirect walk. [`SiteCrawler`]
//! decides which URLs, in what order, and when to stop. Kept apart so crawl strategy changes
//! cannot weaken an address check.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use looptake_core::{Entropy, Palette};
use url::Url;

use crate::error::{BlockReason, ProviderError, ProviderResult};
use crate::http::{HttpTransport, RetryPolicy, USER_AGENT, default_client_builder};
use crate::site::extract::{self, PageExtract};
use crate::site::guard::UrlGuard;
use crate::site::resolver::{Resolver, SystemResolver};
use crate::site::robots::RobotsTxt;

/// The short name this integration is logged under.
const PROVIDER: &str = "site";

/// Pages one crawl will read.
pub const MAX_CRAWL_PAGES: usize = 15;

/// Bytes one crawl will read across every page.
pub const MAX_CRAWL_BYTES: u64 = 2 * 1024 * 1024;

/// Bytes one page may be. Well under the crawl total, so one huge page cannot use the budget.
pub const MAX_PAGE_BYTES: u64 = 768 * 1024;

/// Redirect hops followed before a URL is refused.
const MAX_REDIRECTS: usize = 5;

/// How deep from the seed page links are followed. Deeper pages on a marketing site are mostly
/// archive pagination.
const MAX_DEPTH: u32 = 2;

/// The longest a site's `Crawl-delay` can slow us down, per page. A larger value is capped, so it
/// cannot hold a worker's job lease.
const MAX_CRAWL_DELAY: Duration = Duration::from_millis(1_500);

/// File extensions that are never a page worth reading.
const SKIP_EXTENSIONS: [&str; 26] = [
    ".pdf", ".zip", ".gz", ".tar", ".rar", ".dmg", ".exe", ".mp4", ".mov", ".webm", ".mp3", ".wav",
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico", ".css", ".js", ".json",
    ".xml", ".rss", ".woff2",
];

/// One page the crawl read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawledPage {
    /// The URL that finally answered, after any redirects.
    pub url: String,
    /// The HTTP status of that answer.
    pub status: u16,
    /// How many bytes it cost the budget.
    pub bytes: usize,
    /// How far from the seed page it was found.
    pub depth: u32,
    /// What was extracted from it.
    pub extract: PageExtract,
}

/// A URL the crawl deliberately did not read. Returned so the customer can see why (usually
/// `robots.txt` or a redirect off the origin).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedUrl {
    /// The URL.
    pub url: String,
    /// The stable reason token, from [`BlockReason::as_str`].
    pub reason: String,
}

/// What one crawl found.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteSnapshot {
    /// The URL the customer gave us, after normalisation.
    pub seed_url: String,
    /// The origin every page came from.
    pub origin: String,
    /// The pages, in the order they were read — seed first.
    pub pages: Vec<CrawledPage>,
    /// URLs that were refused, with why.
    pub skipped: Vec<SkippedUrl>,
    /// Bytes read in total.
    pub total_bytes: u64,
    /// Whether `robots.txt` could not be read, which is why only one page may have been fetched.
    pub robots_unavailable: bool,
    /// Every `Sitemap:` line the site advertised.
    pub sitemaps: Vec<String>,
}

impl SiteSnapshot {
    /// The seed page, which is the one the customer actually pointed at.
    #[must_use]
    pub fn home(&self) -> Option<&CrawledPage> {
        self.pages.first()
    }

    /// The best logo candidate across every page. Earliest page wins: the home page header holds
    /// the real logo; deeper pages may show partners' marks.
    #[must_use]
    pub fn logo_url(&self) -> Option<&str> {
        self.pages
            .iter()
            .find_map(|page| page.extract.logo_url.as_deref())
    }

    /// Every colour-valued CSS custom property, with the pages that declared it counted. A
    /// [`BTreeMap`] so the prompt it feeds is byte-stable and cacheable.
    #[must_use]
    pub fn colour_variables(&self) -> BTreeMap<String, (String, usize)> {
        let mut out: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for page in &self.pages {
            for (name, value) in &page.extract.css_variables {
                out.entry(name.clone())
                    .and_modify(|(_, count)| *count += 1)
                    .or_insert_with(|| (value.clone(), 1));
            }
        }
        out
    }

    /// A palette for the deck, derived from the site's own variables. Named properties (e.g.
    /// `--brand-primary`) beat frequency. Anything unresolved or invalid falls back to the house
    /// palette, so the renderer can always parse the result.
    #[must_use]
    pub fn suggest_palette(&self) -> Palette {
        let variables = self.colour_variables();
        let pick = |needles: &[&str]| -> Option<String> {
            // Sorted by name inside the `BTreeMap`, so ties resolve identically on every machine.
            needles.iter().find_map(|needle| {
                variables.iter().find_map(|(name, (value, _))| {
                    name.to_ascii_lowercase()
                        .contains(needle)
                        .then(|| value.clone())
                })
            })
        };

        let mut palette = Palette::looptake();
        if let Some(accent) = pick(&["accent", "brand", "primary"]) {
            palette.accent = accent;
        }
        if let Some(bg) = pick(&["background", "-bg", "ground", "surface"]) {
            palette.bg = bg;
        }
        if let Some(fg) = pick(&["foreground", "-fg", "text", "ink"]) {
            palette.fg = fg;
        }
        // A scraped palette can be nonsense (three greys, `bg` equal to `fg`); use the house one.
        if palette.bg == palette.fg || palette.validate().is_err() {
            return Palette::looptake();
        }
        palette
    }
}

/// One page, fetched safely.
#[derive(Debug, Clone)]
pub struct Fetched {
    /// The URL that answered, after redirects.
    pub url: Url,
    /// Its status.
    pub status: u16,
    /// The `Content-Type`, lowercased, without parameters.
    pub content_type: Option<String>,
    /// The body, capped at [`MAX_PAGE_BYTES`].
    pub body: Bytes,
}

impl Fetched {
    /// Whether the body is markup worth extracting from. A missing `Content-Type` counts as HTML.
    #[must_use]
    pub fn is_html(&self) -> bool {
        self.content_type.as_deref().is_none_or(|kind| {
            kind.starts_with("text/html") || kind.starts_with("application/xhtml")
        })
    }

    /// The body as text, lossily.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// What a page fetch asks a server for. Without it a content-negotiating site may return JSON.
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8";

/// How many per-host transports the fetcher keeps. A crawl needs one; this only bounds the map.
/// See [`SiteFetcher::remember`].
pub const MAX_CACHED_TRANSPORTS: usize = 64;

/// Fetches one URL, with every safety rule applied.
pub struct SiteFetcher {
    entropy: Arc<dyn Entropy>,
    guard: UrlGuard,
    resolver: Arc<dyn Resolver>,
    timeout: Duration,
    max_page_bytes: u64,
    /// The `Accept` header. A field because [`crate::media::MediaFetcher`] uses the same fetch
    /// and asks for media.
    accept: &'static str,
    /// One transport per `host:port`, so a crawl reuses one connection pool and one set of vetted
    /// addresses.
    transports: Mutex<BTreeMap<String, HttpTransport>>,
}

impl fmt::Debug for SiteFetcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiteFetcher")
            .field("guard", &self.guard)
            .field("timeout", &self.timeout)
            .field("max_page_bytes", &self.max_page_bytes)
            .field("accept", &self.accept)
            .finish_non_exhaustive()
    }
}

impl SiteFetcher {
    /// The production fetcher: public addresses only, system DNS.
    #[must_use]
    pub fn new(entropy: Arc<dyn Entropy>) -> Self {
        Self {
            entropy,
            guard: UrlGuard::public(),
            resolver: Arc::new(SystemResolver),
            timeout: Duration::from_secs(15),
            max_page_bytes: MAX_PAGE_BYTES,
            accept: HTML_ACCEPT,
            transports: Mutex::new(BTreeMap::new()),
        }
    }

    /// Replace the address guard. The only legitimate reason is [`UrlGuard::for_tests`].
    #[must_use]
    pub fn with_guard(mut self, guard: UrlGuard) -> Self {
        self.guard = guard;
        self
    }

    /// Replace the resolver.
    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<dyn Resolver>) -> Self {
        self.resolver = resolver;
        self
    }

    /// Replace the per-page deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Replace the per-page byte cap.
    #[must_use]
    pub fn with_max_page_bytes(mut self, max_page_bytes: u64) -> Self {
        self.max_page_bytes = max_page_bytes;
        self
    }

    /// Replace the `Accept` header this fetcher sends. Clears the transport cache, which holds the
    /// old header.
    #[must_use]
    pub fn with_accept(mut self, accept: &'static str) -> Self {
        self.accept = accept;
        self.transports = Mutex::new(BTreeMap::new());
        self
    }

    /// The guard in force, so a crawler can apply the same policy to a link before queueing it.
    #[must_use]
    pub const fn guard(&self) -> UrlGuard {
        self.guard
    }

    /// Fetch a URL, following redirects by hand and re-checking every hop.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the URL, or any hop of its redirect chain, is refused;
    /// otherwise whatever the transport reported.
    pub async fn fetch(&self, url: &Url) -> ProviderResult<Fetched> {
        let mut current = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.fetch_once(&current).await?;

            let redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
            let location = response.header("location").map(str::to_owned);
            let Some(location) = redirect.then_some(location).flatten() else {
                let content_type = response
                    .header("content-type")
                    .map(|value| {
                        value
                            .split(';')
                            .next()
                            .unwrap_or_default()
                            .trim()
                            .to_ascii_lowercase()
                    })
                    .filter(|value| !value.is_empty());
                return Ok(Fetched {
                    url: current,
                    status: response.status,
                    content_type,
                    body: response.body,
                });
            };

            // Resolved against the answering URL (`Location` is often relative), then re-parsed so
            // the next iteration re-runs the whole guard.
            let next = current
                .join(&location)
                .map_err(|_| blocked(&location, BlockReason::Unparseable))?;
            self.guard.check_shape(&next)?;
            current = next;
        }
        Err(blocked(current.as_str(), BlockReason::TooManyRedirects))
    }

    /// One request, with the address check and the DNS pinning.
    async fn fetch_once(&self, url: &Url) -> ProviderResult<crate::http::HttpResponse> {
        // Resolved and checked on every hop: the DNS answer can change between hops.
        let addresses = self.guard.resolve_via(url, self.resolver.as_ref()).await?;
        let host = url.host_str().unwrap_or_default().to_owned();
        let key = format!("{host}:{}", url.port_or_known_default().unwrap_or(0));

        let cached = self.lock().get(&key).cloned();
        let transport = if let Some(transport) = cached {
            transport
        } else {
            let client = default_client_builder()
                // The connection can only go to the addresses just checked.
                .resolve_to_addrs(&host, &addresses)
                .build()
                .map_err(|_| ProviderError::Config("could not build the crawler client"))?;
            let transport = HttpTransport::new(client, Arc::clone(&self.entropy))
                .with_timeout(self.timeout)
                .with_max_response_bytes(self.max_page_bytes)
                // Two attempts, not four: a customer is waiting.
                .with_retry(RetryPolicy {
                    max_attempts: 2,
                    ..RetryPolicy::standard()
                });
            self.remember(key, &transport);
            transport
        };

        let target = url.as_str().to_owned();
        let accept = self.accept;
        transport
            .send(PROVIDER, |client| {
                client
                    .get(&target)
                    // Override the client default of `application/json`.
                    .header(reqwest::header::ACCEPT, accept)
                    .header(reqwest::header::ACCEPT_LANGUAGE, "en;q=0.9,*;q=0.5")
                    .header(reqwest::header::USER_AGENT, USER_AGENT)
            })
            .await
    }

    /// Cache one host's transport, keeping the map bounded. The key comes from customer URLs and
    /// redirects, so an unbounded map would grow for the life of the worker. "Clear when full"
    /// instead of LRU: a crawl visits one host, and a miss costs one TLS handshake.
    fn remember(&self, key: String, transport: &HttpTransport) {
        let mut cache = self.lock();
        if cache.len() >= MAX_CACHED_TRANSPORTS {
            cache.clear();
        }
        cache.insert(key, transport.clone());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, HttpTransport>> {
        self.transports
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// How many pages, and how many bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawlLimits {
    /// Pages read, including the seed.
    pub max_pages: usize,
    /// Bytes read across all of them.
    pub max_bytes: u64,
    /// Link depth from the seed.
    pub max_depth: u32,
}

impl Default for CrawlLimits {
    fn default() -> Self {
        Self {
            max_pages: MAX_CRAWL_PAGES,
            max_bytes: MAX_CRAWL_BYTES,
            max_depth: MAX_DEPTH,
        }
    }
}

/// Reads a site.
#[derive(Debug)]
pub struct SiteCrawler {
    fetcher: SiteFetcher,
    limits: CrawlLimits,
    honour_crawl_delay: bool,
}

impl SiteCrawler {
    /// A crawler over `fetcher`, with the shipping limits.
    #[must_use]
    pub fn new(fetcher: SiteFetcher) -> Self {
        Self {
            fetcher,
            limits: CrawlLimits::default(),
            honour_crawl_delay: true,
        }
    }

    /// Replace the limits.
    #[must_use]
    pub fn with_limits(mut self, limits: CrawlLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Stop sleeping between pages. Tests only: ignoring a site's delay gets egress addresses
    /// blocked.
    #[must_use]
    pub fn without_crawl_delay(mut self) -> Self {
        self.honour_crawl_delay = false;
        self
    }

    /// The fetcher underneath, for a caller that needs one page rather than a crawl.
    #[must_use]
    pub const fn fetcher(&self) -> &SiteFetcher {
        &self.fetcher
    }

    /// Read a site, starting from what the customer pasted.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the seed URL itself is refused: a bad scheme, a private
    /// address, a `robots.txt` that disallows it. Later page failures go to
    /// [`SiteSnapshot::skipped`] instead of failing the crawl.
    pub async fn crawl(&self, raw_url: &str) -> ProviderResult<SiteSnapshot> {
        let seed = normalise_seed(raw_url)
            .ok_or_else(|| blocked(raw_url, BlockReason::Unparseable))
            .and_then(|url| self.fetcher.guard().parse(&url))?;
        let origin = seed.origin().ascii_serialization();

        let (robots, robots_unavailable) = self.read_robots(&seed).await;
        if !robots.allows(&path_and_query(&seed)) {
            // The seed is checked like every other URL, so a customer who disallowed their own
            // site gets a refusal naming `robots.txt`.
            return Err(blocked(seed.as_str(), BlockReason::RobotsDisallowed));
        }

        let mut snapshot = SiteSnapshot {
            seed_url: seed.to_string(),
            origin: origin.clone(),
            pages: Vec::new(),
            skipped: Vec::new(),
            total_bytes: 0,
            robots_unavailable,
            sitemaps: robots.sitemaps().to_vec(),
        };

        let mut visited: BTreeSet<String> = BTreeSet::new();
        visited.insert(seed.to_string());
        let mut frontier: Vec<(Url, u32)> = vec![(seed.clone(), 0)];
        let delay = robots
            .crawl_delay_ms()
            .map(Duration::from_millis)
            .map(|delay| delay.min(MAX_CRAWL_DELAY));

        while let Some((url, depth)) = pop_best(&mut frontier) {
            if snapshot.pages.len() >= self.limits.max_pages
                || snapshot.total_bytes >= self.limits.max_bytes
            {
                break;
            }
            if let Some(delay) =
                delay.filter(|_| self.honour_crawl_delay && !snapshot.pages.is_empty())
            {
                tokio::time::sleep(delay).await;
            }

            let fetched = match self.fetcher.fetch(&url).await {
                Ok(fetched) => fetched,
                Err(error) => {
                    if snapshot.pages.is_empty() {
                        // The seed failing means there is nothing to analyse.
                        return Err(error);
                    }
                    snapshot.skipped.push(SkippedUrl {
                        url: url.to_string(),
                        reason: skip_reason(&error).to_owned(),
                    });
                    continue;
                }
            };

            if !fetched.is_html() {
                snapshot.skipped.push(SkippedUrl {
                    url: url.to_string(),
                    reason: "not_html".to_owned(),
                });
                continue;
            }

            let bytes = fetched.body.len();
            snapshot.total_bytes = snapshot
                .total_bytes
                .saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
            let page = extract::extract(&fetched.text(), &fetched.url);

            // When the rules are unknown, read only the page the customer pointed at.
            let may_follow = !robots_unavailable && !page.nofollow && depth < self.limits.max_depth;
            if may_follow {
                for link in &page.links {
                    let Ok(candidate) = Url::parse(link) else {
                        continue;
                    };
                    if !same_site(&seed, &candidate) || !is_page_url(&candidate) {
                        continue;
                    }
                    if !robots.allows(&path_and_query(&candidate)) {
                        if visited.insert(candidate.to_string()) {
                            snapshot.skipped.push(SkippedUrl {
                                url: candidate.to_string(),
                                reason: BlockReason::RobotsDisallowed.as_str().to_owned(),
                            });
                        }
                        continue;
                    }
                    if visited.insert(candidate.to_string()) {
                        frontier.push((candidate, depth + 1));
                    }
                }
            }

            snapshot.pages.push(CrawledPage {
                url: fetched.url.to_string(),
                status: fetched.status,
                bytes,
                depth,
                extract: page,
            });
        }

        Ok(snapshot)
    }

    /// Read `robots.txt`. Returns the rules and whether they are *unknown*. A `404` is not
    /// "disallow everything" and a `500` is not "allow everything".
    async fn read_robots(&self, seed: &Url) -> (RobotsTxt, bool) {
        let Ok(url) = seed.join("/robots.txt") else {
            return (RobotsTxt::allow_all(), false);
        };
        // Cases follow the error taxonomy, not the status code: `Exhausted` is a `5xx` that used
        // its retries, which still means "we do not know".
        match self.fetcher.fetch(&url).await {
            // `RobotsTxt::parse` truncates an over-long file itself.
            Ok(response) => (RobotsTxt::parse(&response.text(), USER_AGENT), false),
            // A definite `4xx`: the site has no rules for us.
            Err(
                ProviderError::NotFound { .. }
                | ProviderError::Unauthorized { .. }
                | ProviderError::Rejected { .. },
            ) => (RobotsTxt::allow_all(), false),
            // `5xx`, timeout, reset, spent retries: rules unknown. Read only the seed page.
            Err(_) => (RobotsTxt::allow_all(), true),
        }
    }
}

/// Take the most promising URL from the frontier. A linear scan (the frontier is small); ties
/// break on the URL string so every worker reads the same pages in the same order.
fn pop_best(frontier: &mut Vec<(Url, u32)>) -> Option<(Url, u32)> {
    let best = frontier
        .iter()
        .enumerate()
        .min_by_key(|(_, (url, depth))| (-link_priority(url), *depth, url.to_string()))
        .map(|(index, _)| index)?;
    Some(frontier.swap_remove(best))
}

/// Paths whose content actually describes a brand, and what each is worth.
const VALUABLE: [(&str, i64); 12] = [
    ("/product", 90),
    ("/pricing", 88),
    ("/features", 86),
    ("/about", 84),
    ("/solutions", 80),
    ("/use-case", 78),
    ("/customers", 74),
    ("/how-it-works", 72),
    ("/why", 66),
    ("/case-stud", 64),
    ("/blog", 40),
    ("/docs", 30),
];

/// Paths that are legally required and say nothing about the brand.
const WORTHLESS: [&str; 16] = [
    "/privacy",
    "/terms",
    "/legal",
    "/cookie",
    "/login",
    "/signin",
    "/sign-in",
    "/signup",
    "/register",
    "/cart",
    "/checkout",
    "/account",
    "/careers",
    "/jobs",
    "/support/ticket",
    "/unsubscribe",
];

/// How much a URL is worth reading, higher is better. Spends the budget on brand pages such as
/// `/pricing`, not on legal pages such as `/privacy`.
#[must_use]
pub fn link_priority(url: &Url) -> i64 {
    let path = url.path().trim_end_matches('/').to_ascii_lowercase();
    if path.is_empty() {
        return 100;
    }

    if WORTHLESS.iter().any(|needle| path.contains(needle)) {
        return -50;
    }
    if let Some((_, score)) = VALUABLE.iter().find(|(needle, _)| path.contains(needle)) {
        return *score;
    }

    // Everything else scores by shallowness: deep paths are mostly archives.
    let segments = i64::try_from(path.matches('/').count()).unwrap_or(i64::MAX);
    (50 - segments.saturating_mul(12)).max(1)
}

/// Whether a URL belongs to the site being analysed. `www.brand.example` and `brand.example` are
/// the same site.
fn same_site(seed: &Url, candidate: &Url) -> bool {
    fn root(host: &str) -> String {
        let host = host.to_ascii_lowercase();
        host.strip_prefix("www.").unwrap_or(&host).to_owned()
    }
    if !matches!(candidate.scheme(), "http" | "https") {
        return false;
    }
    root(seed.host_str().unwrap_or_default()) == root(candidate.host_str().unwrap_or_default())
}

/// Whether a URL looks like a page rather than an asset.
fn is_page_url(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    !SKIP_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// The path and query, as `robots.txt` matches them.
fn path_and_query(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

/// Turn what a customer pasted into something parseable: `looptake.com`, `www.looptake.com/` and
/// ` https://looptake.com ` are all accepted.
#[must_use]
pub fn normalise_seed(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return Some(trimmed.to_owned());
    }
    // A bare `mailto:` or `javascript:` must not get `https://` prefixed and become a fetch.
    if trimmed.contains(':')
        && !trimmed
            .split(':')
            .nth(1)
            .is_some_and(|rest| rest.starts_with("//"))
    {
        let head = trimmed.split(':').next().unwrap_or_default();
        if head.chars().all(|c| c.is_ascii_alphabetic()) && !head.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    Some(format!("https://{trimmed}"))
}

/// A short, stable reason token for a page the crawl gave up on.
fn skip_reason(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Blocked { reason, .. } => reason.as_str(),
        ProviderError::Timeout { .. } => "timeout",
        ProviderError::TooLarge { .. } => "too_large",
        ProviderError::NotFound { .. } => "not_found",
        ProviderError::RateLimited { .. } => "rate_limited",
        ProviderError::Unavailable { .. } | ProviderError::Exhausted { .. } => "unavailable",
        _ => "unreachable",
    }
}

/// A refusal carrying a truncated URL.
fn blocked(url: &str, reason: BlockReason) -> ProviderError {
    ProviderError::Blocked {
        url: url.chars().take(200).collect(),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::resolver::FakeResolver;
    use looptake_core::SeededEntropy;
    use std::fmt::Write as _;
    use std::net::IpAddr;
    use std::str::FromStr as _;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn entropy() -> Arc<dyn Entropy> {
        Arc::new(SeededEntropy::for_tests(19))
    }

    /// A crawler pointed at a local `wiremock` server. `UrlGuard::for_tests` re-admits loopback
    /// only, so the guard still runs.
    fn crawler(server: &MockServer) -> (SiteCrawler, String) {
        let uri = server.uri();
        let port = uri.rsplit(':').next().unwrap_or("80").to_owned();
        let host = format!("brand.example:{port}");
        let resolver = FakeResolver::new().with_host(
            "brand.example",
            [IpAddr::from_str("127.0.0.1").expect("ip")],
        );
        let fetcher = SiteFetcher::new(entropy())
            .with_guard(UrlGuard::for_tests())
            .with_resolver(Arc::new(resolver))
            .with_timeout(Duration::from_secs(5));
        (
            SiteCrawler::new(fetcher).without_crawl_delay(),
            format!("http://{host}"),
        )
    }

    #[test]
    fn the_per_host_transport_cache_does_not_grow_for_the_life_of_the_process() {
        // The key comes from customer URLs; an unbounded map would grow until restart.
        let fetcher = SiteFetcher::new(entropy());
        let transport =
            HttpTransport::new(default_client_builder().build().expect("client"), entropy());
        for n in 0..(MAX_CACHED_TRANSPORTS * 3) {
            fetcher.remember(format!("host{n}.example:443"), &transport);
            assert!(
                fetcher.lock().len() <= MAX_CACHED_TRANSPORTS,
                "the cache reached {} entries",
                fetcher.lock().len()
            );
        }

        // And the entry just written is found by the next page of the same crawl.
        assert!(fetcher.lock().contains_key(&format!(
            "host{}.example:443",
            MAX_CACHED_TRANSPORTS * 3 - 1
        )));
    }

    async fn mount_html(server: &MockServer, at: &str, body: &str) {
        Mock::given(method("GET"))
            .and(path(at.to_owned()))
            // `set_body_raw`: `set_body_string` would force `text/plain`.
            .respond_with(ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html"))
            .mount(server)
            .await;
    }

    async fn mount_robots(server: &MockServer, body: &str, status: u16) {
        Mock::given(method("GET"))
            .and(path("/robots.txt"))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body.to_owned(), "text/plain"))
            .mount(server)
            .await;
    }

    const HOME: &str = r#"<html><head><title>Brand — ship faster</title>
        <meta name="description" content="Marketing that ships while you build.">
        <style>:root{--brand-primary:#5b5bff;--surface:#0a0a0c;--text-strong:#f4f4f6}</style></head>
        <body><img src="/logo.svg" alt="Brand logo">
        <h1>Marketing that ships</h1><p>Paste a URL and get posts.</p>
        <a href="/pricing">Pricing</a>
        <a href="/privacy">Privacy</a>
        <a href="/admin/secret">Admin</a>
        <a href="https://competitor.example/">Competitor</a>
        <a href="/brochure.pdf">Brochure</a>
        </body></html>"#;

    #[tokio::test]
    async fn a_crawl_reads_the_seed_and_the_pages_worth_reading() {
        let server = MockServer::start().await;
        mount_robots(&server, "User-agent: *\nDisallow: /admin\n", 200).await;
        mount_html(&server, "/", HOME).await;
        mount_html(
            &server,
            "/pricing",
            "<h1>Pricing</h1><p>From $24 a month.</p>",
        )
        .await;
        mount_html(&server, "/privacy", "<h1>Privacy</h1>").await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");

        assert_eq!(
            snapshot.pages[0].extract.title.as_deref(),
            Some("Brand — ship faster")
        );
        let urls: Vec<&str> = snapshot
            .pages
            .iter()
            .map(|page| page.url.as_str())
            .collect();
        assert!(urls.iter().any(|url| url.ends_with("/pricing")), "{urls:?}");
        // Priority, not discovery order: `/privacy` must be read last of the three.
        let pricing = urls.iter().position(|url| url.ends_with("/pricing"));
        let privacy = urls.iter().position(|url| url.ends_with("/privacy"));
        assert!(pricing < privacy, "{urls:?}");
    }

    #[tokio::test]
    async fn robots_disallow_is_obeyed_and_reported() {
        // The skip reason must be reported; it is usually the customer's own `robots.txt`.
        let server = MockServer::start().await;
        mount_robots(&server, "User-agent: *\nDisallow: /admin\n", 200).await;
        mount_html(&server, "/", HOME).await;
        mount_html(&server, "/admin/secret", "<h1>should never be read</h1>").await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");

        assert!(
            !snapshot
                .pages
                .iter()
                .any(|page| page.url.contains("/admin"))
        );
        assert!(
            snapshot
                .skipped
                .iter()
                .any(|skip| skip.url.contains("/admin") && skip.reason == "robots_disallowed"),
            "{:?}",
            snapshot.skipped
        );
    }

    #[tokio::test]
    async fn a_site_that_disallows_the_seed_gets_a_named_refusal() {
        let server = MockServer::start().await;
        mount_robots(&server, "User-agent: *\nDisallow: /\n", 200).await;
        mount_html(&server, "/", HOME).await;

        let (crawler, origin) = crawler(&server);
        let error = crawler.crawl(&origin).await.expect_err("refused");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::RobotsDisallowed,
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(error.releases_usage());
    }

    #[tokio::test]
    async fn an_unreadable_robots_file_reads_the_seed_and_follows_nothing() {
        // A `500` means "we do not know the rules", so do not crawl further.
        let server = MockServer::start().await;
        mount_robots(&server, "", 503).await;
        mount_html(&server, "/", HOME).await;
        mount_html(&server, "/pricing", "<h1>Pricing</h1>").await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("the seed still reads");
        assert_eq!(snapshot.pages.len(), 1);
        assert!(snapshot.robots_unavailable);
    }

    #[tokio::test]
    async fn a_missing_robots_file_is_not_a_disallow() {
        let server = MockServer::start().await;
        mount_robots(&server, "not found", 404).await;
        mount_html(&server, "/", HOME).await;
        mount_html(&server, "/pricing", "<h1>Pricing</h1>").await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");
        assert_eq!(
            snapshot.pages.len(),
            2,
            "a 404 means nothing was asked of us"
        );
        assert!(!snapshot.robots_unavailable);
    }

    #[tokio::test]
    async fn the_crawl_stays_on_the_site_it_was_asked_about() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        mount_html(&server, "/", HOME).await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");
        assert!(
            !snapshot
                .pages
                .iter()
                .any(|page| page.url.contains("competitor.example")),
            "an off-origin link is not part of this brand"
        );
    }

    #[tokio::test]
    async fn assets_are_not_mistaken_for_pages() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        mount_html(&server, "/", HOME).await;
        Mock::given(method("GET"))
            .and(path("/brochure.pdf"))
            .respond_with(ResponseTemplate::new(200).set_body_string("%PDF-1.4"))
            .expect(0)
            .mount(&server)
            .await;

        let (crawler, origin) = crawler(&server);
        crawler.crawl(&origin).await.expect("crawls");
        drop(server);
    }

    #[tokio::test]
    async fn the_page_and_byte_budgets_hold() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        let links: String = (0..40).fold(String::new(), |mut html, index| {
            let _ = write!(html, "<a href=\"/p{index}\">p{index}</a>");
            html
        });
        mount_html(&server, "/", &format!("<h1>Home</h1>{links}")).await;
        for index in 0..40 {
            mount_html(&server, &format!("/p{index}"), "<p>filler</p>").await;
        }

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler
            .with_limits(CrawlLimits {
                max_pages: 4,
                ..CrawlLimits::default()
            })
            .crawl(&origin)
            .await
            .expect("crawls");
        assert_eq!(snapshot.pages.len(), 4);
        assert!(snapshot.total_bytes < MAX_CRAWL_BYTES);
    }

    #[tokio::test]
    async fn a_redirect_to_the_metadata_service_is_refused_on_the_second_hop() {
        // The URL is public and the `302` is the attack. The walk re-runs the whole guard,
        // resolver included, on each hop.
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "http://169.254.169.254/"),
            )
            .mount(&server)
            .await;

        let (crawler, origin) = crawler(&server);
        let error = crawler.crawl(&origin).await.expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_public_name_resolving_into_our_network_never_gets_a_connection() {
        // Nothing about `brand.example` looks wrong; its `A` record is `10.0.0.5`.
        let resolver = FakeResolver::new()
            .with_host("brand.example", [IpAddr::from_str("10.0.0.5").expect("ip")]);
        let fetcher = SiteFetcher::new(entropy())
            .with_guard(UrlGuard::for_tests())
            .with_resolver(Arc::new(resolver));

        let error = SiteCrawler::new(fetcher)
            .without_crawl_delay()
            .crawl("brand.example")
            .await
            .expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_redirect_loop_terminates() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/"))
            .mount(&server)
            .await;

        let (crawler, origin) = crawler(&server);
        let error = crawler.crawl(&origin).await.expect_err("must give up");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::TooManyRedirects,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_page_that_fails_after_the_seed_does_not_fail_the_crawl() {
        // A failed later page is skipped, not fatal.
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        mount_html(&server, "/", HOME).await;
        Mock::given(method("GET"))
            .and(path("/pricing"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("the crawl survives");
        assert_eq!(snapshot.pages.len(), 1);
        assert!(
            snapshot
                .skipped
                .iter()
                .any(|skip| skip.url.ends_with("/pricing"))
        );
    }

    #[tokio::test]
    async fn a_non_html_response_is_skipped_rather_than_extracted() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw("{}".as_bytes(), "application/json"),
            )
            .mount(&server)
            .await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");
        assert!(snapshot.pages.is_empty());
        assert_eq!(snapshot.skipped[0].reason, "not_html");
    }

    #[tokio::test]
    async fn an_oversized_page_is_refused_rather_than_buffered() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        mount_html(&server, "/", &"x".repeat(20_000)).await;

        let resolver = FakeResolver::new().with_host(
            "brand.example",
            [IpAddr::from_str("127.0.0.1").expect("ip")],
        );
        let uri = server.uri();
        let port = uri.rsplit(':').next().unwrap_or("80").to_owned();
        let fetcher = SiteFetcher::new(entropy())
            .with_guard(UrlGuard::for_tests())
            .with_resolver(Arc::new(resolver))
            .with_max_page_bytes(4_096);

        let error = SiteCrawler::new(fetcher)
            .without_crawl_delay()
            .crawl(&format!("http://brand.example:{port}"))
            .await
            .expect_err("over the cap");
        assert!(matches!(error, ProviderError::TooLarge { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn the_snapshot_yields_a_palette_and_a_logo() {
        let server = MockServer::start().await;
        mount_robots(&server, "", 404).await;
        mount_html(&server, "/", HOME).await;

        let (crawler, origin) = crawler(&server);
        let snapshot = crawler.crawl(&origin).await.expect("crawls");

        assert!(
            snapshot
                .logo_url()
                .is_some_and(|url| url.ends_with("/logo.svg"))
        );
        let palette = snapshot.suggest_palette();
        assert_eq!(
            palette.accent, "#5b5bff",
            "the site said which colour is the brand"
        );
        assert_eq!(palette.bg, "#0a0a0c");
        assert_eq!(palette.fg, "#f4f4f6");
        palette
            .validate()
            .expect("a scraped palette must still be renderable");
    }

    #[test]
    fn a_scraped_palette_that_is_unreadable_falls_back_to_the_house_one() {
        // White on white would render a blank video.
        let mut snapshot = SiteSnapshot {
            seed_url: "https://brand.example/".to_owned(),
            origin: "https://brand.example".to_owned(),
            pages: Vec::new(),
            skipped: Vec::new(),
            total_bytes: 0,
            robots_unavailable: false,
            sitemaps: Vec::new(),
        };
        let mut variables = BTreeMap::new();
        variables.insert("--surface".to_owned(), "#ffffff".to_owned());
        variables.insert("--text".to_owned(), "#ffffff".to_owned());
        snapshot.pages.push(CrawledPage {
            url: "https://brand.example/".to_owned(),
            status: 200,
            bytes: 10,
            depth: 0,
            extract: PageExtract {
                css_variables: variables,
                ..PageExtract::default()
            },
        });
        assert_eq!(snapshot.suggest_palette(), Palette::looptake());
    }

    #[test]
    fn link_priority_spends_the_budget_on_the_pages_that_describe_the_brand() {
        let url = |raw: &str| Url::parse(raw).expect("valid");
        assert!(
            link_priority(&url("https://b.example/"))
                > link_priority(&url("https://b.example/pricing"))
        );
        assert!(
            link_priority(&url("https://b.example/pricing"))
                > link_priority(&url("https://b.example/blog/2024/a-post"))
        );
        assert!(
            link_priority(&url("https://b.example/privacy")) < 0,
            "legal boilerplate"
        );
        assert!(link_priority(&url("https://b.example/login")) < 0);
    }

    #[test]
    fn what_people_actually_type_into_a_website_field_is_accepted() {
        // A bare domain is accepted.
        assert_eq!(
            normalise_seed("looptake.com").as_deref(),
            Some("https://looptake.com")
        );
        assert_eq!(
            normalise_seed("  www.looptake.com/ ").as_deref(),
            Some("https://www.looptake.com/")
        );
        assert_eq!(
            normalise_seed("http://looptake.com").as_deref(),
            Some("http://looptake.com")
        );
        assert_eq!(normalise_seed("").as_deref(), None);
        // A hostile scheme does not get `https://` prefixed.
        assert_eq!(
            normalise_seed("javascript:alert(1)").as_deref(),
            Some("javascript:alert(1)")
        );
        assert!(
            UrlGuard::public()
                .parse(&normalise_seed("file:///etc/passwd").unwrap_or_default())
                .is_err()
        );
    }

    #[test]
    fn www_and_the_bare_domain_are_the_same_site() {
        // The home page often redirects between the two spellings.
        let seed = Url::parse("https://brand.example/").expect("valid");
        assert!(same_site(
            &seed,
            &Url::parse("https://www.brand.example/x").expect("valid")
        ));
        assert!(same_site(
            &seed,
            &Url::parse("http://brand.example/x").expect("valid")
        ));
        assert!(!same_site(
            &seed,
            &Url::parse("https://other.example/x").expect("valid")
        ));
        assert!(!same_site(
            &seed,
            &Url::parse("https://evil.brand.example.co/").expect("valid")
        ));
    }
}
