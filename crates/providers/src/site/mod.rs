//! Website intelligence: read a brand's site and return a [`SiteSnapshot`] (pages, palette, logo).
//!
//! The crawl fetches a URL a stranger chose. Rules: [`UrlGuard`] checks every resolved address,
//! vetted addresses are pinned into the client, redirects are followed by hand and re-checked,
//! `robots.txt` is obeyed, and every buffer is bounded. The budget is 15 pages and 2 MB, spent on
//! the highest [`link_priority`] pages. [`SiteSource`] is the only port; [`FakeSite`] is its fake.

mod crawl;
mod extract;
mod guard;
mod resolver;
pub mod robots;
mod source;

pub use crawl::{
    CrawlLimits, CrawledPage, Fetched, MAX_CACHED_TRANSPORTS, MAX_CRAWL_BYTES, MAX_CRAWL_PAGES,
    MAX_PAGE_BYTES, SiteCrawler, SiteFetcher, SiteSnapshot, SkippedUrl, link_priority,
    normalise_seed,
};
pub use extract::{
    Heading, MAX_BODY_TEXT_CHARS, MAX_CSS_VARIABLES, MAX_HEADINGS, MAX_LINKS_PER_PAGE, PageExtract,
    decode_entities, extract, normalise_colour,
};
pub use guard::{AddressPolicy, UrlGuard, forbidden_reason};
pub use resolver::{FakeResolver, Resolver, SystemResolver};
pub use robots::RobotsTxt;
pub use source::{FakeSite, SiteSource};
