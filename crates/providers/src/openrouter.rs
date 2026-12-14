//! `OpenRouter`'s client. Its chat is [`crate::completions`]; its media calls are the
//! `OpenRouter` adapter in [`crate::gateway`], with the bodies in [`crate::lab`] and
//! [`crate::lab_audio`].

use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::speech::WordTiming;
use serde_json::Value;

use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::secret::ApiKey;

pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub const OPENROUTER_REFERER: &str = "https://looptake.com";
pub const OPENROUTER_TITLE: &str = "Looptake";

const PROVIDER: &str = "openrouter";
/// Base64 media inflates a body well past the transport's default cap.
pub const MEDIA_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;
/// A video, an image or a track can take minutes to make and to download.
pub const MEDIA_TIMEOUT: Duration = Duration::from_mins(3);

/// The shared client: base URL, key and attribution headers.
#[derive(Clone)]
pub struct OpenRouter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    api_key: ApiKey,
}

impl fmt::Debug for OpenRouter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenRouter")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl OpenRouter {
    #[must_use]
    pub fn new(transport: HttpTransport, api_key: ApiKey) -> Self {
        let media = transport
            .clone()
            .with_max_response_bytes(MEDIA_RESPONSE_BYTES)
            .with_timeout(MEDIA_TIMEOUT);
        Self {
            transport,
            media,
            base_url: OPENROUTER_BASE_URL.to_owned(),
            api_key,
        }
    }

    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        base_url
            .into()
            .trim_end_matches('/')
            .clone_into(&mut self.base_url);
        self
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn headers(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder
            .bearer_auth(self.api_key.expose())
            .header("HTTP-Referer", OPENROUTER_REFERER)
            .header("X-Title", OPENROUTER_TITLE)
    }

    pub(crate) async fn post_json(
        &self,
        path: &str,
        body: &Value,
        media: bool,
    ) -> ProviderResult<Value> {
        let url = self.url(path);
        let transport = if media { &self.media } else { &self.transport };
        let value: Value = transport
            .send_json(PROVIDER, |client| {
                self.headers(client.post(&url)).json(body)
            })
            .await?;
        reject_error_body(&value)?;
        Ok(value)
    }

    /// A POST whose answer is media, with its headers (a speech call's generation id is one).
    pub(crate) async fn post_media(
        &self,
        path: &str,
        body: &Value,
    ) -> ProviderResult<crate::http::HttpResponse> {
        let url = self.url(path);
        self.media
            .send(PROVIDER, |client| {
                self.headers(client.post(&url)).json(body)
            })
            .await
    }

    pub(crate) async fn post_raw(&self, path: &str, body: &Value) -> ProviderResult<Bytes> {
        let url = self.url(path);
        let response = self
            .media
            .send(PROVIDER, |client| {
                self.headers(client.post(&url)).json(body)
            })
            .await?;
        Ok(response.body)
    }

    pub(crate) async fn get_json(&self, path: &str) -> ProviderResult<Value> {
        let url = self.url(path);
        let value: Value = self
            .transport
            .send_json(PROVIDER, |client| self.headers(client.get(&url)))
            .await?;
        reject_error_body(&value)?;
        Ok(value)
    }

    /// The bytes at `path`, fetched with our key, up to the media cap.
    pub(crate) async fn get_content(&self, path: &str) -> ProviderResult<Bytes> {
        let url = self.url(path);
        let response = self
            .media
            .clone()
            .with_max_response_bytes(crate::media::MAX_MEDIA_BYTES)
            .send(PROVIDER, |client| self.headers(client.get(&url)))
            .await?;
        Ok(response.body)
    }
}

/// `OpenRouter` can answer 200 with `{"error": {...}}` when the upstream failed mid-request.
fn reject_error_body(value: &Value) -> ProviderResult<()> {
    let Some(error) = value.get("error").filter(|error| !error.is_null()) else {
        return Ok(());
    };
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("upstream error")
        .to_owned();
    let code = error.get("code").and_then(Value::as_u64).unwrap_or(502);
    let status = u16::try_from(code).unwrap_or(502);
    Err(match status {
        429 => ProviderError::RateLimited {
            provider: PROVIDER,
            retry_after: None,
            message,
        },
        401 | 403 => ProviderError::Unauthorized { provider: PROVIDER },
        400..=499 => ProviderError::Rejected {
            provider: PROVIDER,
            status,
            code: None,
            message,
        },
        _ => ProviderError::Unavailable {
            provider: PROVIDER,
            status,
            message,
        },
    })
}

/// Split a `data:<mime>;base64,<payload>` URL into its type and bytes.
#[must_use]
pub fn decode_data_url(url: &str) -> Option<(String, Vec<u8>)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    let bytes = STANDARD.decode(payload.trim()).ok()?;
    Some((mime.to_owned(), bytes))
}

// ---------------------------------------------------------------------------------------------
// Word timings.
// ---------------------------------------------------------------------------------------------

/// Spread `text`'s words over `duration_ms`, weighted by length. For providers with no
/// alignment.
#[must_use]
pub fn estimate_word_timings(text: &str, duration_ms: u32) -> Vec<WordTiming> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || duration_ms == 0 {
        return Vec::new();
    }
    // A short base per word keeps one-letter words visible; punctuation adds a pause.
    let weight = |word: &str| -> u64 {
        let chars = u64::try_from(word.chars().count()).unwrap_or(1);
        let pause = if word.ends_with(['.', '!', '?']) {
            4
        } else if word.ends_with([',', ';', ':']) {
            2
        } else {
            0
        };
        3 + chars + pause
    };
    let total: u64 = words.iter().map(|word| weight(word)).sum();
    let span = u64::from(duration_ms.saturating_sub(1));
    let mut cursor = 0_u64;
    let mut timings = Vec::with_capacity(words.len());
    for word in words {
        let end = (cursor + span * weight(word) / total.max(1)).max(cursor + 1);
        let start_ms = u32::try_from(cursor).unwrap_or(u32::MAX);
        let end_ms = u32::try_from(end).unwrap_or(u32::MAX).min(duration_ms);
        timings.push(WordTiming::new(word, start_ms, end_ms));
        cursor = end;
    }
    timings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_timings_are_ordered_and_inside_the_clip() {
        let words = estimate_word_timings("One. Two, three four!", 2_000);
        assert_eq!(words.len(), 4);
        looptake_core::validate_timings(&words, Some(2_000)).expect("valid");
    }
}
