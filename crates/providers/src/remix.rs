//! What a viral video link says about itself: title, caption, author and thumbnail.
//!
//! TikTok and YouTube answer public oEmbed. Instagram's oEmbed needs a token, so other links fall
//! back to the page's `og:` tags through the guarded crawler. Only metadata is read; the media is
//! never downloaded.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::site::{SiteSource, UrlGuard};

const PROVIDER: &str = "oembed";
const MAX_FIELD: usize = 2_000;

/// Where a link points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourcePlatform {
    TikTok,
    YouTube,
    Instagram,
    Web,
}

impl SourcePlatform {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TikTok => "tiktok",
            Self::YouTube => "youtube",
            Self::Instagram => "instagram",
            Self::Web => "web",
        }
    }

    /// Read the platform off a URL's host.
    #[must_use]
    pub fn detect(url: &url::Url) -> Self {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
        if is("tiktok.com") {
            Self::TikTok
        } else if is("youtube.com") || is("youtu.be") {
            Self::YouTube
        } else if is("instagram.com") {
            Self::Instagram
        } else {
            Self::Web
        }
    }

    /// The public oEmbed endpoint for `url`, when the platform has one that needs no token.
    #[must_use]
    pub fn oembed_url(self, url: &str) -> Option<String> {
        let base = match self {
            Self::TikTok => "https://www.tiktok.com/oembed",
            Self::YouTube => "https://www.youtube.com/oembed",
            Self::Instagram | Self::Web => return None,
        };
        let mut endpoint = url::Url::parse(base).ok()?;
        endpoint
            .query_pairs_mut()
            .append_pair("url", url)
            .append_pair("format", "json");
        Some(endpoint.into())
    }
}

/// What was read about a source video.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMeta {
    pub url: String,
    pub platform: Option<SourcePlatform>,
    pub title: Option<String>,
    pub caption: Option<String>,
    pub author: Option<String>,
    pub author_url: Option<String>,
    pub thumbnail_url: Option<String>,
}

impl SourceMeta {
    /// Whether anything beyond the URL is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.caption.is_none() && self.author.is_none()
    }
}

fn clean(value: Option<&str>) -> Option<String> {
    let text: String = value?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_FIELD)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn https_only(value: Option<&str>) -> Option<String> {
    clean(value).filter(|url| url.starts_with("https://"))
}

/// Parse an oEmbed answer. TikTok puts the caption in `title`; YouTube puts the video title there.
#[must_use]
pub fn parse_oembed(url: &str, platform: SourcePlatform, value: &Value) -> SourceMeta {
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    let title = clean(field("title"));
    let (title, caption) = match platform {
        SourcePlatform::TikTok => (None, title),
        _ => (title, None),
    };
    SourceMeta {
        url: url.to_owned(),
        platform: Some(platform),
        title,
        caption,
        author: clean(field("author_name")),
        author_url: https_only(field("author_url")),
        thumbnail_url: https_only(field("thumbnail_url")),
    }
}

/// Build metadata from a page's `<title>`, description and `og:` tags.
#[must_use]
pub fn from_page(
    url: &str,
    platform: SourcePlatform,
    title: Option<&str>,
    description: Option<&str>,
    meta: &BTreeMap<String, String>,
) -> SourceMeta {
    let tag = |name: &str| meta.get(name).map(String::as_str);
    SourceMeta {
        url: url.to_owned(),
        platform: Some(platform),
        title: clean(tag("og:title").or(tag("twitter:title")).or(title)),
        caption: clean(
            tag("og:description")
                .or(tag("twitter:description"))
                .or(description),
        ),
        author: clean(tag("og:site_name")),
        author_url: None,
        thumbnail_url: https_only(tag("og:image").or(tag("twitter:image"))),
    }
}

/// Reads a source link's metadata.
#[async_trait]
pub trait SourceResolver: Send + Sync + fmt::Debug {
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] for a URL the guard refuses. A source that answers nothing
    /// useful is not an error: the result is just the URL.
    async fn resolve(&self, url: &str) -> ProviderResult<SourceMeta>;
}

/// oEmbed first, then the page's tags.
pub struct HttpSourceResolver {
    transport: HttpTransport,
    site: Arc<dyn SiteSource>,
}

impl fmt::Debug for HttpSourceResolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpSourceResolver").finish_non_exhaustive()
    }
}

impl HttpSourceResolver {
    #[must_use]
    pub fn new(transport: HttpTransport, site: Arc<dyn SiteSource>) -> Self {
        Self { transport, site }
    }
}

#[async_trait]
impl SourceResolver for HttpSourceResolver {
    async fn resolve(&self, raw: &str) -> ProviderResult<SourceMeta> {
        let parsed = UrlGuard::public().parse(raw)?;
        let url = parsed.as_str().to_owned();
        let platform = SourcePlatform::detect(&parsed);
        if let Some(endpoint) = platform.oembed_url(&url) {
            match self
                .transport
                .send_json::<Value, _>(PROVIDER, |client| client.get(&endpoint))
                .await
            {
                Ok(value) => {
                    let meta = parse_oembed(&url, platform, &value);
                    if !meta.is_empty() {
                        return Ok(meta);
                    }
                }
                Err(error) => tracing::info!(%error, "oEmbed did not answer; reading the page"),
            }
        }
        match self.site.crawl(&url).await {
            Ok(snapshot) => Ok(snapshot.home().map_or_else(
                || SourceMeta {
                    url: url.clone(),
                    platform: Some(platform),
                    ..SourceMeta::default()
                },
                |page| {
                    from_page(
                        &url,
                        platform,
                        page.extract.title.as_deref(),
                        page.extract.description.as_deref(),
                        &page.extract.meta,
                    )
                },
            )),
            Err(error @ ProviderError::Blocked { .. }) => Err(error),
            Err(error) => {
                tracing::info!(%error, "the source page could not be read");
                Ok(SourceMeta {
                    url,
                    platform: Some(platform),
                    ..SourceMeta::default()
                })
            }
        }
    }
}

/// Answers from a map, for tests.
#[derive(Debug, Default)]
pub struct FakeSourceResolver {
    answers: Mutex<BTreeMap<String, SourceMeta>>,
}

impl FakeSourceResolver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, meta: SourceMeta) {
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(meta.url.clone(), meta);
    }
}

#[async_trait]
impl SourceResolver for FakeSourceResolver {
    async fn resolve(&self, url: &str) -> ProviderResult<SourceMeta> {
        let parsed = UrlGuard::public().parse(url)?;
        Ok(self
            .answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(url)
            .cloned()
            .unwrap_or(SourceMeta {
                url: url.to_owned(),
                platform: Some(SourcePlatform::detect(&parsed)),
                ..SourceMeta::default()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn platform(raw: &str) -> SourcePlatform {
        SourcePlatform::detect(&url::Url::parse(raw).expect("url"))
    }

    #[test]
    fn platforms_are_read_off_the_host() {
        assert_eq!(
            platform("https://www.tiktok.com/@a/video/1"),
            SourcePlatform::TikTok
        );
        assert_eq!(platform("https://youtu.be/abc"), SourcePlatform::YouTube);
        assert_eq!(
            platform("https://m.youtube.com/shorts/abc"),
            SourcePlatform::YouTube
        );
        assert_eq!(
            platform("https://www.instagram.com/reel/abc/"),
            SourcePlatform::Instagram
        );
        assert_eq!(
            platform("https://nottiktok.com/x"),
            SourcePlatform::Web,
            "a suffix match needs a dot"
        );
    }

    #[test]
    fn oembed_urls_are_encoded_and_instagram_has_none() {
        let url = SourcePlatform::TikTok
            .oembed_url("https://www.tiktok.com/@a/video/1?lang=en&x=1")
            .expect("tiktok");
        assert!(url.starts_with("https://www.tiktok.com/oembed?url=https%3A%2F%2Fwww.tiktok.com"));
        assert!(url.contains("%26x%3D1"));
        assert!(
            SourcePlatform::YouTube
                .oembed_url("https://youtu.be/a")
                .is_some()
        );
        assert!(
            SourcePlatform::Instagram
                .oembed_url("https://instagram.com/reel/a")
                .is_none()
        );
    }

    #[test]
    fn tiktok_oembed_puts_the_caption_in_title() {
        let value = serde_json::json!({
            "version": "1.0",
            "type": "video",
            "title": "3 things  I wish I knew #running",
            "author_name": "runcoach",
            "author_url": "https://www.tiktok.com/@runcoach",
            "thumbnail_url": "https://p16.tiktokcdn.com/thumb.jpeg",
            "html": "<blockquote>...</blockquote>"
        });
        let meta = parse_oembed(
            "https://www.tiktok.com/@runcoach/video/1",
            SourcePlatform::TikTok,
            &value,
        );
        assert_eq!(meta.title, None);
        assert_eq!(
            meta.caption.as_deref(),
            Some("3 things I wish I knew #running")
        );
        assert_eq!(meta.author.as_deref(), Some("runcoach"));
        assert!(meta.thumbnail_url.is_some());
    }

    #[test]
    fn youtube_oembed_keeps_the_title_and_drops_plain_http() {
        let value = serde_json::json!({
            "title": "Why your sourdough is flat",
            "author_name": "Bread Lab",
            "author_url": "http://youtube.com/@breadlab",
            "thumbnail_url": "https://i.ytimg.com/vi/x/hqdefault.jpg"
        });
        let meta = parse_oembed("https://youtu.be/x", SourcePlatform::YouTube, &value);
        assert_eq!(meta.title.as_deref(), Some("Why your sourdough is flat"));
        assert_eq!(meta.caption, None);
        assert_eq!(meta.author_url, None, "only https is kept");
        assert!(!meta.is_empty());
    }

    #[test]
    fn og_tags_win_over_the_title() {
        let mut meta = BTreeMap::new();
        meta.insert("og:title".to_owned(), "Reel by @chef".to_owned());
        meta.insert(
            "og:description".to_owned(),
            "Crispy rice in 5 minutes".to_owned(),
        );
        meta.insert(
            "og:image".to_owned(),
            "https://cdn.example/x.jpg".to_owned(),
        );
        let source = from_page(
            "https://www.instagram.com/reel/a/",
            SourcePlatform::Instagram,
            Some("Instagram"),
            None,
            &meta,
        );
        assert_eq!(source.title.as_deref(), Some("Reel by @chef"));
        assert_eq!(source.caption.as_deref(), Some("Crispy rice in 5 minutes"));
        assert_eq!(
            source.thumbnail_url.as_deref(),
            Some("https://cdn.example/x.jpg")
        );
    }

    #[tokio::test]
    async fn the_fake_still_refuses_a_file_url() {
        let fake = FakeSourceResolver::new();
        assert!(fake.resolve("file:///etc/passwd").await.is_err());
        let meta = fake.resolve("https://youtu.be/a").await.expect("meta");
        assert_eq!(meta.platform, Some(SourcePlatform::YouTube));
    }
}
