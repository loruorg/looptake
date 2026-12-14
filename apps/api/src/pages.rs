//! Reading a product page for an app that starts from a link (Click to ad): its headline, its
//! summary and its main picture. Guarded like every customer-chosen URL: public addresses only,
//! pinned DNS, a size cap and a short deadline.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use looptake_core::Entropy;
use url::Url;

use crate::error::ApiError;

/// The most of a page read, in bytes.
const MAX_PAGE_BYTES: u64 = 3 * 1024 * 1024;

/// How long a page may take.
const PAGE_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest headline and summary kept, in characters.
const MAX_TITLE_CHARS: usize = 120;
const MAX_SUMMARY_CHARS: usize = 300;

/// What an app reads from a product page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub summary: String,
    /// The page's main picture (`og:image`), absolute. `None` when it names none.
    pub image: Option<String>,
}

#[async_trait]
pub trait PageReader: Send + Sync {
    /// Read the page at `url`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Invalid`] for a URL that is refused, does not answer or is not a page.
    async fn read(&self, url: &str) -> Result<Page, ApiError>;
}

/// The guarded HTTP reader.
#[derive(Debug)]
pub struct HttpPages {
    fetcher: looptake_providers::SiteFetcher,
}

impl HttpPages {
    #[must_use]
    pub fn new(entropy: Arc<dyn Entropy>) -> Self {
        Self {
            fetcher: looptake_providers::SiteFetcher::new(entropy)
                .with_max_page_bytes(MAX_PAGE_BYTES)
                .with_timeout(PAGE_TIMEOUT),
        }
    }
}

fn clipped(text: &str, most: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(most)
        .collect()
}

/// The parts of a page an app uses, from its HTML.
#[must_use]
pub fn page_of(html: &str, base: &Url) -> Page {
    let extract = looptake_providers::site::extract(html, base);
    let image = extract
        .meta
        .get("og:image")
        .or_else(|| extract.meta.get("twitter:image"))
        .and_then(|raw| base.join(raw.trim()).ok())
        .filter(|url| url.scheme() == "https")
        .map(String::from);
    Page {
        title: clipped(extract.headline().unwrap_or_default(), MAX_TITLE_CHARS),
        summary: clipped(extract.summary().unwrap_or_default(), MAX_SUMMARY_CHARS),
        image,
    }
}

#[async_trait]
impl PageReader for HttpPages {
    async fn read(&self, url: &str) -> Result<Page, ApiError> {
        let parsed = Url::parse(url).map_err(|_| ApiError::Invalid("`url` is not a URL."))?;
        let fetched = self.fetcher.fetch(&parsed).await.map_err(|error| {
            tracing::info!(error = %error, "product page not read");
            ApiError::Invalid("The product page could not be read. Check the link and try again.")
        })?;
        if !(200..300).contains(&fetched.status) || !fetched.is_html() {
            return Err(ApiError::Invalid(
                "The product page could not be read. Check the link and try again.",
            ));
        }
        let page = page_of(&fetched.text(), &fetched.url);
        if page.title.is_empty() {
            return Err(ApiError::Invalid(
                "The product page has no title to write the ad from.",
            ));
        }
        Ok(page)
    }
}

/// A reader for tests: every URL is the same page.
#[derive(Debug, Clone)]
pub struct FakePages(pub Page);

impl Default for FakePages {
    fn default() -> Self {
        Self(Page {
            title: "Trail bottle, 750 ml".to_owned(),
            summary: "A steel bottle that keeps water cold for a day.".to_owned(),
            image: Some("https://shop.example/bottle.jpg".to_owned()),
        })
    }
}

#[async_trait]
impl PageReader for FakePages {
    async fn read(&self, _url: &str) -> Result<Page, ApiError> {
        Ok(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gives_its_title_summary_and_absolute_picture() {
        let base = Url::parse("https://shop.example/p/bottle").expect("url");
        let page = page_of(
            r#"<html><head><title>Trail bottle</title>
               <meta name="description" content="Keeps water   cold.">
               <meta property="og:image" content="/img/bottle.jpg"></head><body></body></html>"#,
            &base,
        );
        assert_eq!(page.title, "Trail bottle");
        assert_eq!(page.summary, "Keeps water cold.");
        assert_eq!(
            page.image.as_deref(),
            Some("https://shop.example/img/bottle.jpg")
        );
    }
}
