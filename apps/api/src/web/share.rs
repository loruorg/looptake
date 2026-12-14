//! Share pages, their player and oEmbed: `/s/<token>`, `/embed/<token>` and `/oembed?url=`.
//!
//! Pure: no store and no network. The handlers in [`super`] read the share with
//! [`crate::routes::session::share::read`] and the shell from the built site (`s.html` for a page,
//! `embed.html` for a player), and this module fills the shell in. The handlers answer:
//! - Any method but `GET` and `HEAD` on these paths: 405 with `allow: GET, HEAD`.
//! - A page or a player: 200 with [`render`]'s HTML, `cache-control:` [`SHARE_CACHE_CONTROL`],
//!   `x-robots-tag: noindex, nofollow` and the shell's own headers from `public/_headers` (only
//!   the player may be framed).
//! - A token with no live share (`ApiError::NotFound`), and an [`is_shell_path`] that is not a
//!   [`share_path`]: the site's 404 page, status 404, `cache-control: no-store`.
//! - Any other error reading the share: 502, `text/plain`, [`UNAVAILABLE`], `no-store`.
//! - `/oembed`: [`OEmbedQuery::read`], then the share, then 200 with [`oembed`] as JSON and
//!   [`SHARE_CACHE_CONTROL`]. A refusal is [`OEmbedRefusal::status`] with
//!   `{"error": OEmbedRefusal::message}` and `no-store`. Every answer has
//!   `access-control-allow-origin: *`.
//!
//! Nothing is cached on the server, so a revoked link is a 404 on the next request. `origin` is the
//! site's public origin with no trailing slash, as [`crate::routes::v1::shares`] builds the links.

use axum::http::StatusCode;
use lol_html::errors::RewritingError;
use lol_html::html_content::ContentType;
use lol_html::{RewriteStrSettings, element, rewrite_str};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::ApiError;
use crate::routes::session::share::{MediaKind, PublicShare, ShareMedium, Size, is_token};

/// How long a browser may keep a share page or an oEmbed answer. A revoked link is gone after it.
pub const SHARE_CACHE_CONTROL: &str = "public, max-age=60";

/// [`SHARE_CACHE_CONTROL`]'s age, as oEmbed's `cache_age`.
const MAX_AGE: u32 = 60;

/// The card a link preview shows when the media has no picture of its own.
pub const DEFAULT_POSTER: &str = "/og/default.png";

/// [`DEFAULT_POSTER`]'s pixels.
const POSTER: Size = Size {
    width: 1200,
    height: 630,
};

/// The box an oEmbed player fits in when the consumer names none.
pub const EMBED_MAX: u32 = 640;

/// The height of the player's title bar, under the media.
pub const EMBED_BAR: u32 = 40;

/// The height of an audio player's media.
pub const EMBED_AUDIO: u32 = 72;

/// The widest an audio player is.
const AUDIO_WIDTH: u32 = 480;

/// The length a description and a quoted prompt are cut to.
const DESCRIPTION_MAX: usize = 160;

/// The length a share's title is cut to in `<title>`.
const TITLE_MAX: usize = 60;

/// The name `apps/web/src/lib/site.ts` gives the site.
const SITE_NAME: &str = "Looptake";

/// The body of a page or a player that cannot be read now.
pub const UNAVAILABLE: &str = "This share cannot be shown now. Try again in a minute.";

/// The Open Graph tags each shell carries, which [`render`] rewrites rather than adds.
const SHELL_TAGS: [&str; 5] = [
    "og:type",
    "og:site_name",
    "og:title",
    "og:description",
    "og:url",
];

// The elements of the shells that [`render`] fills, by data attribute. A contract with
// `SHARE_SLOTS` in `apps/web/src/lib/share.ts`, which the shells (`pages/s`, `pages/embed`) carry:
// change both together.
const MEDIA_SLOT: &str = "[data-share-media]";
const TITLE_SLOT: &str = "[data-share-title]";
const MODEL_SLOT: &str = "[data-share-model]";
const PROMPT_SLOT: &str = "[data-share-prompt]";

/// What `encodeURIComponent` leaves as it is.
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// A share page (every file) or its player (the first, for an iframe on another site).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Page,
    Embed,
}

/// The mode and token of `/s/<token>` or `/embed/<token>`, with or without a trailing slash.
pub fn share_path(path: &str) -> Option<(Mode, &str)> {
    let (mode, rest) = match path.strip_prefix("/s/") {
        Some(rest) => (Mode::Page, rest),
        None => (Mode::Embed, path.strip_prefix("/embed/")?),
    };
    let token = rest.strip_suffix('/').unwrap_or(rest);
    is_token(token).then_some((mode, token))
}

/// The shells (`/s`, `/embed`, their `.html` files) and every path under them. None is a page of
/// its own: each that is not a [`share_path`] is a 404.
pub fn is_shell_path(path: &str) -> bool {
    ["/s", "/embed"].iter().any(|shell| {
        path.strip_prefix(shell)
            .is_some_and(|rest| rest.is_empty() || rest == ".html" || rest.starts_with('/'))
    })
}

/// The token of a share page or player address on this site (or its `www.` host), or `None`.
pub fn token_from_share_url(raw: &str, origin: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = host_of(&Url::parse(origin).ok()?)?;
    let theirs = host_of(&url)?;
    if theirs != host && theirs != format!("www.{host}") {
        return None;
    }
    share_path(url.path()).map(|(_, token)| token.to_owned())
}

/// A URL's host and port, as a browser's `URL.host` is.
fn host_of(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// The page, the player and the oEmbed address of a token.
#[derive(Debug, PartialEq, Eq)]
struct Urls {
    page: String,
    embed: String,
    oembed: String,
}

fn urls(origin: &str, token: &str) -> Urls {
    let page = format!("{origin}/s/{token}");
    Urls {
        embed: format!("{origin}/embed/{token}"),
        oembed: format!(
            "{origin}/oembed?url={}&format=json",
            utf8_percent_encode(&page, URI_COMPONENT)
        ),
        page,
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(character),
        }
    }
    out
}

/// `text` on one line, cut to `max` characters with an ellipsis.
fn cut(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let kept: String = flat.chars().take(max - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The media type of a file, from its extension, for `og:video:type` and `og:audio:type`.
fn media_type(url: &str, kind: MediaKind) -> Option<&'static str> {
    let url = Url::parse(url).ok()?;
    let (_, extension) = url.path().rsplit('/').next()?.rsplit_once('.')?;
    if extension.is_empty() || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(match extension.to_ascii_lowercase().as_str() {
        "mp4" => "video/mp4",
        "webm" if kind == MediaKind::Audio => "audio/webm",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        _ => return None,
    })
}

fn first_image(share: &PublicShare) -> Option<&ShareMedium> {
    share
        .media()
        .iter()
        .find(|medium| medium.kind == MediaKind::Image)
}

/// A player's pixels, its title bar included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EmbedSize {
    width: u32,
    height: u32,
}

/// Whole pixels from a positive length.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped to u32's range first"
)]
fn pixels(length: f64) -> u32 {
    length.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// The player's size for a medium, fitted in `max_width` by `max_height`, the title bar included.
fn embed_size(medium: &ShareMedium, max_width: f64, max_height: f64) -> EmbedSize {
    let room_width = pixels(max_width).max(1);
    let room_height = pixels(max_height).max(EMBED_BAR + 1);
    if medium.kind == MediaKind::Audio {
        return EmbedSize {
            width: room_width.min(AUDIO_WIDTH),
            height: EMBED_AUDIO + EMBED_BAR,
        };
    }
    let Size { width, height } = medium.size.unwrap_or(Size {
        width: 16,
        height: 9,
    });
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = (f64::from(room_width) / width).min(f64::from(room_height - EMBED_BAR) / height);
    EmbedSize {
        width: pixels(width * scale),
        height: pixels(height * scale) + EMBED_BAR,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attr {
    Property,
    Name,
}

/// One `<meta>` in a share page's head.
#[derive(Debug)]
struct Tag {
    attr: Attr,
    key: &'static str,
    content: String,
}

fn property(key: &'static str, content: impl Into<Option<String>>) -> Option<Tag> {
    content.into().map(|content| Tag {
        attr: Attr::Property,
        key,
        content,
    })
}

fn name(key: &'static str, content: impl Into<Option<String>>) -> Option<Tag> {
    content.into().map(|content| Tag {
        attr: Attr::Name,
        key,
        content,
    })
}

/// The title, description, canonical address and tags of a share page or its player.
#[derive(Debug)]
struct Head {
    title: String,
    description: String,
    canonical: String,
    tags: Vec<Tag>,
    oembed: String,
}

impl Head {
    fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|tag| tag.key == key)
            .map(|tag| tag.content.as_str())
    }
}

fn head(share: &PublicShare, origin: &str, token: &str) -> Head {
    let urls = urls(origin, token);
    let first = share.first();
    let description = cut(
        &share.prompt.clone().unwrap_or_else(|| {
            let what = match first.kind {
                MediaKind::Image => "An image",
                MediaKind::Video => "A video",
                MediaKind::Audio => "An audio clip",
            };
            let made = share
                .model
                .as_ref()
                .map_or_else(String::new, |model| format!(" made with {}", model.name));
            format!("{what}{made}, shared from {SITE_NAME}.")
        }),
        DESCRIPTION_MAX,
    );
    let (picture, picture_size) = first_image(share).map_or_else(
        || (format!("{origin}{DEFAULT_POSTER}"), Some(POSTER)),
        |image| (image.url.clone(), image.size),
    );

    let og_type = if first.kind == MediaKind::Video {
        "video.other"
    } else {
        "website"
    };
    let mut tags: Vec<Tag> = [
        property("og:type", og_type.to_owned()),
        property("og:site_name", SITE_NAME.to_owned()),
        property("og:title", share.title.clone()),
        property("og:description", description.clone()),
        property("og:url", urls.page.clone()),
        property("og:image", picture.clone()),
        property(
            "og:image:width",
            picture_size.map(|size| size.width.to_string()),
        ),
        property(
            "og:image:height",
            picture_size.map(|size| size.height.to_string()),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let played = match first.kind {
        MediaKind::Video => Some(("og:video", "og:video:secure_url", "og:video:type")),
        MediaKind::Audio => Some(("og:audio", "og:audio:secure_url", "og:audio:type")),
        MediaKind::Image => None,
    };
    if let Some((file, secure, kind)) = played {
        let player = embed_size(first, f64::from(EMBED_MAX), f64::from(EMBED_MAX));
        let video = first.size.filter(|_| first.kind == MediaKind::Video);
        tags.extend(
            [
                property(file, first.url.clone()),
                property(
                    secure,
                    first.url.starts_with("https://").then(|| first.url.clone()),
                ),
                property(kind, media_type(&first.url, first.kind).map(str::to_owned)),
                property("og:video:width", video.map(|size| size.width.to_string())),
                property("og:video:height", video.map(|size| size.height.to_string())),
                name("twitter:card", "player".to_owned()),
                name("twitter:player", urls.embed.clone()),
                name("twitter:player:width", player.width.to_string()),
                name("twitter:player:height", player.height.to_string()),
            ]
            .into_iter()
            .flatten(),
        );
    } else {
        tags.extend(name("twitter:card", "summary_large_image".to_owned()));
    }
    tags.extend(
        [
            name("twitter:title", share.title.clone()),
            name("twitter:description", description.clone()),
            name("twitter:image", picture),
        ]
        .into_iter()
        .flatten(),
    );
    Head {
        title: format!("{} | {SITE_NAME}", cut(&share.title, TITLE_MAX)),
        description,
        canonical: urls.page,
        tags,
        oembed: urls.oembed,
    }
}

/// The tags a shell's head gains: every tag of `head` but [`SHELL_TAGS`], and the oEmbed link.
fn head_html(head: &Head) -> String {
    let mut lines: Vec<String> = head
        .tags
        .iter()
        .filter(|tag| !SHELL_TAGS.contains(&tag.key))
        .map(|tag| {
            let attr = match tag.attr {
                Attr::Property => "property",
                Attr::Name => "name",
            };
            format!(
                r#"<meta {attr}="{}" content="{}" />"#,
                escape_html(tag.key),
                escape_html(&tag.content)
            )
        })
        .collect();
    lines.push(format!(
        r#"<link rel="alternate" type="application/json+oembed" href="{}" title="{}" />"#,
        escape_html(&head.oembed),
        escape_html(&head.title)
    ));
    lines.join("\n")
}

fn medium_html(medium: &ShareMedium, title: &str) -> String {
    let src = escape_html(&medium.url);
    let size = medium
        .size
        .map_or_else(String::new, |Size { width, height }| {
            format!(r#" width="{width}" height="{height}""#)
        });
    match medium.kind {
        MediaKind::Image => format!(
            r#"<img src="{src}" alt="{}"{size} decoding="async" />"#,
            escape_html(title)
        ),
        MediaKind::Video => {
            format!(r#"<video src="{src}"{size} controls playsinline preload="metadata"></video>"#)
        }
        MediaKind::Audio => format!(r#"<audio src="{src}" controls preload="metadata"></audio>"#),
    }
}

/// The media of a page (every file) or of the player (the first).
fn media_html(share: &PublicShare, mode: Mode) -> String {
    let shown = match mode {
        Mode::Page => share.media(),
        Mode::Embed => std::slice::from_ref(share.first()),
    };
    shown
        .iter()
        .map(|medium| medium_html(medium, &share.title))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The line under a page's title that names the model, or `None` for a file not made in the Lab.
fn model_line(share: &PublicShare) -> Option<String> {
    share
        .model
        .as_ref()
        .map(|model| format!("Model: {}", model.name))
}

/// The iframe that embeds a player: the oEmbed `html`, which the app copies as embed code.
fn iframe_html(embed_url: &str, title: &str, size: EmbedSize) -> String {
    format!(
        r#"<iframe src="{}" width="{}" height="{}" title="{}" style="border:0" allow="fullscreen; picture-in-picture" allowfullscreen loading="lazy"></iframe>"#,
        escape_html(embed_url),
        size.width,
        size.height,
        escape_html(title)
    )
}

/// A shell (`s.html` or `embed.html`) filled with a share: the head's title, description,
/// canonical address and tags, and the elements at the slots.
pub fn render(
    shell: &str,
    share: &PublicShare,
    origin: &str,
    token: &str,
    mode: Mode,
) -> Result<String, RewritingError> {
    let head = head(share, origin, token);
    let added = head_html(&head);
    let media = media_html(share, mode);
    let model = model_line(share);
    rewrite_str(
        shell,
        RewriteStrSettings::new()
            .append_element_content_handler(element!("title", |el| {
                el.set_inner_content(&head.title, ContentType::Text);
                Ok(())
            }))
            .append_element_content_handler(element!(r#"meta[name="description"]"#, |el| {
                el.set_attribute("content", &escape_html(&head.description))?;
                Ok(())
            }))
            .append_element_content_handler(element!(r#"link[rel="canonical"]"#, |el| {
                el.set_attribute("href", &escape_html(&head.canonical))?;
                Ok(())
            }))
            .append_element_content_handler(element!(r#"meta[property^="og:"]"#, |el| {
                let content = el
                    .get_attribute("property")
                    .and_then(|key| head.tag(&key).map(escape_html));
                if let Some(content) = content {
                    el.set_attribute("content", &content)?;
                }
                Ok(())
            }))
            .append_element_content_handler(element!("head", |el| {
                el.append(&added, ContentType::Html);
                Ok(())
            }))
            .append_element_content_handler(element!(MEDIA_SLOT, |el| {
                el.set_inner_content(&media, ContentType::Html);
                Ok(())
            }))
            .append_element_content_handler(element!(TITLE_SLOT, |el| {
                el.set_inner_content(&share.title, ContentType::Text);
                Ok(())
            }))
            .append_element_content_handler(element!(MODEL_SLOT, |el| {
                match &model {
                    Some(line) => el.set_inner_content(line, ContentType::Text),
                    None => el.remove(),
                }
                Ok(())
            }))
            .append_element_content_handler(element!(PROMPT_SLOT, |el| {
                match &share.prompt {
                    Some(prompt) => el.set_inner_content(prompt, ContentType::Text),
                    None => el.remove(),
                }
                Ok(())
            })),
    )
}

/// oEmbed's `type`: a video for a video, otherwise rich.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum OEmbedKind {
    Video,
    Rich,
}

/// The oEmbed answer for a share: a player in an iframe, fitted in the consumer's box.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OEmbed {
    version: &'static str,
    #[serde(rename = "type")]
    kind: OEmbedKind,
    title: String,
    provider_name: &'static str,
    provider_url: String,
    width: u32,
    height: u32,
    html: String,
    cache_age: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    thumbnail_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thumbnail_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thumbnail_height: Option<u32>,
}

/// The oEmbed answer for `token`'s share, fitted in `max_width` by `max_height` ([`EMBED_MAX`]
/// each when not given). A thumbnail is the first image.
pub fn oembed(
    share: &PublicShare,
    origin: &str,
    token: &str,
    max_width: Option<f64>,
    max_height: Option<f64>,
) -> OEmbed {
    let first = share.first();
    let room = f64::from(EMBED_MAX);
    let size = embed_size(first, max_width.unwrap_or(room), max_height.unwrap_or(room));
    let picture = first_image(share);
    let thumbnail = picture.and_then(|image| image.size);
    OEmbed {
        version: "1.0",
        kind: if first.kind == MediaKind::Video {
            OEmbedKind::Video
        } else {
            OEmbedKind::Rich
        },
        title: share.title.clone(),
        provider_name: SITE_NAME,
        provider_url: format!("{origin}/"),
        width: size.width,
        height: size.height,
        html: iframe_html(&urls(origin, token).embed, &share.title, size),
        cache_age: MAX_AGE,
        thumbnail_url: picture.map(|image| image.url.clone()),
        thumbnail_width: thumbnail.map(|size| size.width),
        thumbnail_height: thumbnail.map(|size| size.height),
    }
}

/// `/oembed`'s query. Every field is text, so the extractor refuses nothing: a size that is not a
/// positive number is no limit.
#[derive(Debug, Default, Deserialize)]
pub struct OEmbedQuery {
    url: Option<String>,
    format: Option<String>,
    maxwidth: Option<String>,
    maxheight: Option<String>,
}

/// What a valid `/oembed` query asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct OEmbedAsk {
    pub token: String,
    pub max_width: Option<f64>,
    pub max_height: Option<f64>,
}

/// Why `/oembed` gives no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OEmbedRefusal {
    /// A `format` other than `json`.
    Format,
    /// The `url` is not a share on this site, or its share is unknown or revoked.
    NoShare,
    /// The share could not be read.
    Unavailable,
}

impl OEmbedRefusal {
    pub const fn status(self) -> StatusCode {
        match self {
            Self::Format => StatusCode::NOT_IMPLEMENTED,
            Self::NoShare => StatusCode::NOT_FOUND,
            Self::Unavailable => StatusCode::BAD_GATEWAY,
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::Format => "Only format=json is served.",
            Self::NoShare => "No share at that URL.",
            Self::Unavailable => "Try again in a minute.",
        }
    }
}

/// A failed [`crate::routes::session::share::read`].
impl From<ApiError> for OEmbedRefusal {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::NotFound => Self::NoShare,
            _ => Self::Unavailable,
        }
    }
}

impl OEmbedQuery {
    /// The token and box asked for, or why the query has no answer.
    pub fn read(&self, origin: &str) -> Result<OEmbedAsk, OEmbedRefusal> {
        if self
            .format
            .as_deref()
            .is_some_and(|format| !format.is_empty() && format != "json")
        {
            return Err(OEmbedRefusal::Format);
        }
        let token = token_from_share_url(self.url.as_deref().unwrap_or_default(), origin)
            .ok_or(OEmbedRefusal::NoShare)?;
        let bound = |raw: Option<&str>| {
            raw.and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
        };
        Ok(OEmbedAsk {
            token,
            max_width: bound(self.maxwidth.as_deref()),
            max_height: bound(self.maxheight.as_deref()),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::routes::session::share::ShareModel;

    const ORIGIN: &str = "https://looptake.com";
    const TOKEN: &str = "Xq3t9LkA0bPz7wRm2YcV1g";

    fn medium(url: &str, kind: MediaKind, size: Option<(u32, u32)>) -> ShareMedium {
        ShareMedium {
            url: url.to_owned(),
            kind,
            size: size.map(|(width, height)| Size { width, height }),
            seconds: None,
        }
    }

    fn share(
        title: &str,
        media: Vec<ShareMedium>,
        model: Option<&str>,
        prompt: Option<&str>,
    ) -> PublicShare {
        PublicShare::new(
            title.to_owned(),
            media,
            model.map(|name| ShareModel {
                id: "bytedance/seedance-2.5".to_owned(),
                name: name.to_owned(),
            }),
            prompt.map(str::to_owned),
        )
        .expect("a share")
    }

    /// A take with its model, as `GET /api/session/share/{token}` answers it.
    fn take() -> PublicShare {
        share(
            "Fox in the snow",
            vec![medium(
                "https://cdn.looptake.com/media/fox.mp4",
                MediaKind::Video,
                Some((720, 1280)),
            )],
            Some("Seedance 2.5"),
            None,
        )
    }

    /// An upload with none.
    fn upload() -> PublicShare {
        share(
            "Shop front <1>",
            vec![
                medium(
                    "https://cdn.looptake.com/media/shop.png",
                    MediaKind::Image,
                    Some((1080, 1920)),
                ),
                medium(
                    "https://cdn.looptake.com/media/shop-2.png",
                    MediaKind::Image,
                    None,
                ),
            ],
            None,
            None,
        )
    }

    fn tag_of(share: &PublicShare, key: &str) -> Option<String> {
        head(share, ORIGIN, TOKEN).tag(key).map(str::to_owned)
    }

    fn default_size(medium: &ShareMedium) -> EmbedSize {
        embed_size(medium, f64::from(EMBED_MAX), f64::from(EMBED_MAX))
    }

    #[test]
    fn a_share_path_is_a_page_or_a_player_and_its_token() {
        assert_eq!(
            share_path(&format!("/s/{TOKEN}")),
            Some((Mode::Page, TOKEN))
        );
        assert_eq!(
            share_path(&format!("/embed/{TOKEN}/")),
            Some((Mode::Embed, TOKEN))
        );
        assert_eq!(share_path(&format!("/s/{TOKEN}/more")), None);
        assert_eq!(share_path(&format!("/s/{TOKEN}A")), None);
        assert_eq!(share_path("/s/Xq3t9LkA0bPz7wRm2YcV1$"), None);
        for shell in ["/s", "/s/", "/s.html", "/embed", "/embed.html", "/s/short"] {
            assert!(is_shell_path(shell), "{shell}");
        }
        for other in ["/share", "/sitemap.xml", "/embedded", "/"] {
            assert!(!is_shell_path(other), "{other}");
        }
    }

    #[test]
    fn the_addresses_of_a_token_are_the_page_the_player_and_the_oembed_query() {
        assert_eq!(
            urls(ORIGIN, TOKEN),
            Urls {
                page: format!("{ORIGIN}/s/{TOKEN}"),
                embed: format!("{ORIGIN}/embed/{TOKEN}"),
                oembed: format!(
                    "{ORIGIN}/oembed?url=https%3A%2F%2Flooptake.com%2Fs%2F{TOKEN}&format=json"
                ),
            }
        );
    }

    #[test]
    fn oembed_takes_a_page_or_a_player_on_this_site_and_nothing_else() {
        let token = |raw: &str| token_from_share_url(raw, ORIGIN);
        assert_eq!(
            token(&format!("{ORIGIN}/s/{TOKEN}")).as_deref(),
            Some(TOKEN)
        );
        assert_eq!(
            token(&format!("https://www.looptake.com/embed/{TOKEN}?t=1")).as_deref(),
            Some(TOKEN)
        );
        assert_eq!(token(&format!("https://evil.example/s/{TOKEN}")), None);
        assert_eq!(token(&format!("https://looptake.com:8443/s/{TOKEN}")), None);
        assert_eq!(token(&format!("{ORIGIN}/report/{TOKEN}")), None);
        assert_eq!(token("not a url"), None);
    }

    #[test]
    fn a_video_preview_is_a_player_card_with_the_video_its_type_size_and_the_site_card() {
        let share = take();
        let head = head(&share, ORIGIN, TOKEN);
        assert_eq!(head.title, "Fox in the snow | Looptake");
        assert_eq!(
            head.description,
            "A video made with Seedance 2.5, shared from Looptake."
        );
        assert_eq!(head.canonical, format!("{ORIGIN}/s/{TOKEN}"));
        let fox = "https://cdn.looptake.com/media/fox.mp4";
        assert_eq!(head.tag("og:type"), Some("video.other"));
        assert_eq!(head.tag("og:video"), Some(fox));
        assert_eq!(head.tag("og:video:secure_url"), Some(fox));
        assert_eq!(head.tag("og:video:type"), Some("video/mp4"));
        assert_eq!(head.tag("og:video:width"), Some("720"));
        assert_eq!(
            head.tag("og:image"),
            Some(format!("{ORIGIN}{DEFAULT_POSTER}").as_str())
        );
        assert_eq!(head.tag("twitter:card"), Some("player"));
        assert_eq!(
            head.tag("twitter:player"),
            Some(format!("{ORIGIN}/embed/{TOKEN}").as_str())
        );
        assert_eq!(
            head.tag("twitter:player:height"),
            Some(default_size(share.first()).height.to_string().as_str())
        );
    }

    #[test]
    fn an_image_preview_is_a_large_picture_card_of_the_image_itself() {
        let share = upload();
        assert_eq!(tag_of(&share, "og:type").as_deref(), Some("website"));
        assert_eq!(
            tag_of(&share, "og:image").as_deref(),
            Some("https://cdn.looptake.com/media/shop.png")
        );
        assert_eq!(tag_of(&share, "og:image:height").as_deref(), Some("1920"));
        assert_eq!(
            tag_of(&share, "twitter:card").as_deref(),
            Some("summary_large_image")
        );
        assert_eq!(tag_of(&share, "og:video"), None);
        assert_eq!(
            head(&share, ORIGIN, TOKEN).description,
            "An image, shared from Looptake."
        );
    }

    #[test]
    fn a_shown_prompt_is_the_description_on_one_line_and_cut_to_160_characters() {
        let prompt = format!("A fox\nin the snow. {}", "Slow. ".repeat(40));
        let mut share = take();
        share.prompt = Some(prompt);
        let description = head(&share, ORIGIN, TOKEN).description;
        assert!(
            description.starts_with("A fox in the snow. Slow."),
            "{description}"
        );
        assert_eq!(description.chars().count(), 160);
        assert!(description.ends_with('…'));
    }

    #[test]
    fn the_head_gains_every_tag_the_shell_does_not_carry_escaped_and_the_oembed_link() {
        let head = head(&upload(), ORIGIN, TOKEN);
        let html = head_html(&head);
        for key in SHELL_TAGS {
            assert!(
                !html.contains(&format!("\"{key}\"")),
                "{key} is rewritten, not added"
            );
        }
        assert!(html.contains(
            r#"<meta property="og:image" content="https://cdn.looptake.com/media/shop.png" />"#
        ));
        assert!(
            html.contains(r#"content="Shop front &lt;1&gt;""#),
            "the title is escaped"
        );
        assert!(html.ends_with(&format!(
            r#"<link rel="alternate" type="application/json+oembed" href="{}" title="Shop front &lt;1&gt; | Looptake" />"#,
            escape_html(&head.oembed)
        )));
    }

    #[test]
    fn a_page_shows_every_file_and_the_player_only_the_first_with_the_title_as_alt_text() {
        let share = upload();
        let page = media_html(&share, Mode::Page);
        assert_eq!(page.matches("<img").count(), 2);
        assert!(page.contains(r#"alt="Shop front &lt;1&gt;" width="1080" height="1920""#));
        assert_eq!(media_html(&share, Mode::Embed).matches("<img").count(), 1);
        assert_eq!(
            media_html(&take(), Mode::Embed),
            r#"<video src="https://cdn.looptake.com/media/fox.mp4" width="720" height="1280" controls playsinline preload="metadata"></video>"#
        );
        let audio = share_of_audio();
        assert_eq!(
            media_html(&audio, Mode::Page),
            r#"<audio src="https://cdn.looptake.com/j.mp3" controls preload="metadata"></audio>"#
        );
        assert_eq!(
            tag_of(&audio, "og:audio:type").as_deref(),
            Some("audio/mpeg")
        );
    }

    fn share_of_audio() -> PublicShare {
        share(
            "Jingle",
            vec![medium(
                "https://cdn.looptake.com/j.mp3",
                MediaKind::Audio,
                None,
            )],
            None,
            None,
        )
    }

    #[test]
    fn the_model_line_names_a_lab_model_and_an_upload_has_none() {
        assert_eq!(model_line(&take()).as_deref(), Some("Model: Seedance 2.5"));
        assert_eq!(model_line(&upload()), None);
    }

    #[test]
    fn the_slots_are_the_ones_the_shells_carry() {
        // The shells mark their slots with `SHARE_SLOTS`. A name that drifts leaves a slot empty.
        let web = include_str!("../../../web/src/lib/share.ts");
        for slot in [MEDIA_SLOT, TITLE_SLOT, MODEL_SLOT, PROMPT_SLOT] {
            let attribute = slot.trim_start_matches('[').trim_end_matches(']');
            assert!(web.contains(&format!("'{attribute}'")), "{attribute}");
        }
    }

    #[test]
    fn the_player_keeps_the_shape_of_the_media_inside_the_box_with_the_title_bar_under_it() {
        let vertical = medium("https://x.test/a.mp4", MediaKind::Video, Some((720, 1280)));
        assert_eq!(
            default_size(&vertical),
            EmbedSize {
                width: 338,
                height: EMBED_MAX
            }
        );
        let wide = medium("https://x.test/a.mp4", MediaKind::Video, Some((1920, 1080)));
        assert_eq!(
            embed_size(&wide, 480.0, 1000.0),
            EmbedSize {
                width: 480,
                height: 270 + EMBED_BAR
            }
        );
        let bare = medium("https://x.test/a.mp4", MediaKind::Video, None);
        assert_eq!(
            embed_size(&bare, 640.0, 2000.0),
            EmbedSize {
                width: 640,
                height: 360 + EMBED_BAR
            }
        );
        let audio = medium("https://x.test/a.mp3", MediaKind::Audio, None);
        assert_eq!(
            default_size(&audio),
            EmbedSize {
                width: 480,
                height: EMBED_AUDIO + EMBED_BAR
            }
        );
    }

    #[test]
    fn oembed_is_a_video_for_a_video_and_rich_otherwise_an_iframe_of_the_player_sized_to_fit() {
        let share = take();
        let video =
            serde_json::to_value(oembed(&share, ORIGIN, TOKEN, Some(400.0), None)).expect("json");
        let size = embed_size(share.first(), 400.0, f64::from(EMBED_MAX));
        assert_eq!(video["type"], "video");
        assert_eq!(video["version"], "1.0");
        assert_eq!(video["provider_name"], "Looptake");
        assert_eq!(video["provider_url"], format!("{ORIGIN}/"));
        assert_eq!(
            (video["width"].clone(), video["height"].clone()),
            (json!(size.width), json!(size.height))
        );
        assert!(video["html"].as_str().expect("html").starts_with(&format!(
            r#"<iframe src="{ORIGIN}/embed/{TOKEN}" width="{}" height="{}""#,
            size.width, size.height
        )));
        assert_eq!(
            video.get("thumbnail_url"),
            None,
            "a video has no picture of its own"
        );
        assert_eq!(video["cache_age"], 60);
        assert_eq!(SHARE_CACHE_CONTROL, format!("public, max-age={MAX_AGE}"));

        let image =
            serde_json::to_value(oembed(&upload(), ORIGIN, TOKEN, None, None)).expect("json");
        assert_eq!(image["type"], "rich");
        assert_eq!(
            [
                image["thumbnail_url"].clone(),
                image["thumbnail_width"].clone(),
                image["thumbnail_height"].clone()
            ],
            [
                json!("https://cdn.looptake.com/media/shop.png"),
                json!(1080),
                json!(1920)
            ]
        );
        assert!(
            image["html"]
                .as_str()
                .expect("html")
                .contains(r#"title="Shop front &lt;1&gt;""#)
        );
    }

    #[test]
    fn the_embed_code_is_the_oembed_iframe_escaped() {
        let share = upload();
        let answer = oembed(&share, ORIGIN, TOKEN, None, None);
        let size = EmbedSize {
            width: answer.width,
            height: answer.height,
        };
        assert_eq!(
            iframe_html(&format!("{ORIGIN}/embed/{TOKEN}"), &share.title, size),
            answer.html
        );
        assert_eq!(
            iframe_html(
                r#"https://looptake.com/embed/x"y"#,
                "a<b",
                EmbedSize {
                    width: 10,
                    height: 20
                }
            ),
            r#"<iframe src="https://looptake.com/embed/x&quot;y" width="10" height="20" title="a&lt;b" style="border:0" allow="fullscreen; picture-in-picture" allowfullscreen loading="lazy"></iframe>"#
        );
    }

    #[test]
    fn an_oembed_query_names_a_share_here_in_json_with_an_optional_box() {
        let query = |pairs: Value| -> OEmbedQuery { serde_json::from_value(pairs).expect("query") };
        let page = format!("{ORIGIN}/s/{TOKEN}");
        assert_eq!(
            query(json!({ "url": page, "maxwidth": " 400 ", "maxheight": "-1" })).read(ORIGIN),
            Ok(OEmbedAsk {
                token: TOKEN.to_owned(),
                max_width: Some(400.0),
                max_height: None
            })
        );
        assert_eq!(
            query(json!({ "url": page, "format": "xml" })).read(ORIGIN),
            Err(OEmbedRefusal::Format)
        );
        assert!(
            query(json!({ "url": page, "format": "" }))
                .read(ORIGIN)
                .is_ok()
        );
        assert_eq!(
            query(json!({ "url": "https://evil.example/" })).read(ORIGIN),
            Err(OEmbedRefusal::NoShare)
        );
        assert_eq!(
            OEmbedQuery::default().read(ORIGIN),
            Err(OEmbedRefusal::NoShare)
        );
        assert_eq!(
            OEmbedRefusal::from(ApiError::NotFound).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            OEmbedRefusal::from(ApiError::Internal).status(),
            StatusCode::BAD_GATEWAY
        );
    }

    /// The parts of the shells `render` reads, as `pages/s` and `pages/embed` build them.
    const SHELL: &str = r#"<!doctype html>
<html lang="en">
<head>
<title>A shared take</title>
<meta name="description" content="Somebody shared a file." />
<link rel="canonical" href="https://looptake.com/s" />
<meta property="og:type" content="website" />
<meta property="og:site_name" content="Looptake" />
<meta property="og:title" content="A shared take" />
<meta property="og:description" content="Somebody shared a file." />
<meta property="og:url" content="https://looptake.com/s" />
</head>
<body>
<main>
<div class="lt-share-media" data-share-media></div>
<h1 data-share-title>A shared take</h1>
<p data-share-model>Model</p>
<p data-share-prompt></p>
</main>
</body>
</html>"#;

    #[test]
    fn render_fills_the_head_and_the_slots_and_removes_what_the_share_lacks() {
        let page = render(SHELL, &upload(), ORIGIN, TOKEN, Mode::Page).expect("rendered");
        assert!(
            page.contains("<title>Shop front &lt;1&gt; | Looptake</title>"),
            "{page}"
        );
        assert!(
            page.contains(
                r#"<meta name="description" content="An image, shared from Looptake." />"#
            )
        );
        assert!(page.contains(&format!(
            r#"<link rel="canonical" href="{ORIGIN}/s/{TOKEN}" />"#
        )));
        assert!(page.contains(r#"<meta property="og:title" content="Shop front &lt;1&gt;" />"#));
        assert!(page.contains(&format!(
            r#"<meta property="og:url" content="{ORIGIN}/s/{TOKEN}" />"#
        )));
        assert_eq!(page.matches("og:title").count(), 1, "rewritten, not added");
        let added = page.find(r#"<meta property="og:image""#).expect("og:image");
        let link = page
            .find("application/json+oembed")
            .expect("the oEmbed link");
        assert!(added < link && link < page.find("</head>").expect("a head"));
        assert!(page.contains(
            r#"<div class="lt-share-media" data-share-media><img src="https://cdn.looptake.com/media/shop.png""#
        ));
        assert_eq!(page.matches("<img").count(), 2);
        assert!(page.contains("<h1 data-share-title>Shop front &lt;1&gt;</h1>"));
        assert!(!page.contains("data-share-model"), "an upload has no model");
        assert!(!page.contains("data-share-prompt"), "nor a prompt");

        let mut shared = take();
        shared.prompt = Some("A fox <in> the snow".to_owned());
        let player = render(SHELL, &shared, ORIGIN, TOKEN, Mode::Embed).expect("rendered");
        assert_eq!(player.matches("<video").count(), 1);
        assert!(player.contains("<p data-share-model>Model: Seedance 2.5</p>"));
        assert!(player.contains("<p data-share-prompt>A fox &lt;in&gt; the snow</p>"));
        assert!(player.contains(r#"<meta name="twitter:card" content="player" />"#));
    }
}
