//! Pulling a customer-supplied media URL (`POST /posts` `videoUrl`, `images`) into bytes we own,
//! once, at post creation: YouTube uploads octets, and a link may expire before publish time.
//!
//! [`MediaFetcher`] goes through [`SiteFetcher`] and its [`UrlGuard`] (SSRF defence, pinned
//! addresses, every redirect hop re-checked), and adds a streamed byte cap, a format allowlist
//! read from the leading bytes ([`MediaType::sniff`]), and a total deadline across all hops.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::Entropy;

use crate::error::{ProviderError, ProviderResult};
use crate::site::{Resolver, SiteFetcher, UrlGuard};

/// The short name this integration is logged under.
const PROVIDER: &str = "media";

/// The longest URL echoed back in a refusal; the URL is attacker-chosen. Same as [`UrlGuard`]'s.
const MAX_ECHOED_URL: usize = 200;

/// The most bytes one media object may be. Below `looptake_storage::MAX_INLINE_OBJECT_BYTES`
/// (256 MiB), so a fetched object can always be stored.
pub const MAX_MEDIA_BYTES: u64 = 200 * 1024 * 1024;

/// The deadline covering the whole fetch, redirects and retries included.
pub const MEDIA_DEADLINE: Duration = Duration::from_mins(3);

/// The deadline covering one request of that fetch. Well under [`MEDIA_DEADLINE`], and enough
/// for a 200 MiB transfer over an ordinary link.
pub const MEDIA_REQUEST_TIMEOUT: Duration = Duration::from_mins(1);

/// A media format we store and publish. A short allowlist of containers the platforms accept;
/// everything else (audio, fonts, PDFs, archives, SVG, HTML) is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MediaType {
    /// ISO base media / MPEG-4.
    Mp4,
    /// `QuickTime`, which is ISO base media with a different brand.
    QuickTime,
    /// Matroska and `WebM`, which share a container.
    WebM,
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF.
    Gif,
    /// WebP.
    WebP,
}

impl MediaType {
    /// Every type, so a coverage test walks them rather than listing them again.
    pub const ALL: [Self; 7] = [
        Self::Mp4,
        Self::QuickTime,
        Self::WebM,
        Self::Png,
        Self::Jpeg,
        Self::Gif,
        Self::WebP,
    ];

    /// The `Content-Type` the object is stored with, chosen from the octets, never the header.
    #[must_use]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Mp4 => "video/mp4",
            Self::QuickTime => "video/quicktime",
            Self::WebM => "video/webm",
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::WebP => "image/webp",
        }
    }

    /// The filename extension the object is stored under. Each is in `looptake_storage::key`'s
    /// allowlist (checked by the worker's ingest test).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::QuickTime => "mov",
            Self::WebM => "webm",
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::WebP => "webp",
        }
    }

    /// Whether this is a video rather than a still.
    #[must_use]
    pub const fn is_video(self) -> bool {
        matches!(self, Self::Mp4 | Self::QuickTime | Self::WebM)
    }

    /// What the leading bytes say this is, or `None` if they say nothing we will store.
    ///
    /// The header is not consulted: the server that chose the body also chose the header, and the
    /// bucket is served under our own domain. For `ftyp` the brand is checked, because `M4A ` is
    /// audio in the same box structure as MP4.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let starts = |prefix: &[u8]| bytes.starts_with(prefix);

        if starts(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            return Some(Self::Png);
        }
        if starts(&[0xFF, 0xD8, 0xFF]) {
            return Some(Self::Jpeg);
        }
        if starts(b"GIF87a") || starts(b"GIF89a") {
            return Some(Self::Gif);
        }
        // A RIFF container names its form at offset 8: `WEBP` is an image, `WAVE` (audio) falls
        // through and is refused.
        if starts(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WEBP" {
            return Some(Self::WebP);
        }
        if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
            let brand = &bytes[8..12];
            return match brand {
                // Audio in a video's clothing.
                b"M4A " | b"M4B " | b"M4P " => None,
                b"qt  " => Some(Self::QuickTime),
                _ => Some(Self::Mp4),
            };
        }
        if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
            // EBML. Matroska and WebM share a container; both are stored as `.webm` (the store's
            // allowlist has no `mkv`).
            return Some(Self::WebM);
        }
        None
    }

    /// A phrase for what the leading bytes look like, for a refusal a customer reads. Names only
    /// common wrong answers (HTML, JSON, PDF, archive, SVG); otherwise "an unrecognised format".
    #[must_use]
    pub fn describe(bytes: &[u8]) -> &'static str {
        let head: Vec<u8> = bytes
            .iter()
            .copied()
            .take(64)
            .map(|byte| byte.to_ascii_lowercase())
            .collect();
        let leading = head
            .iter()
            .position(|byte| !byte.is_ascii_whitespace())
            .unwrap_or(head.len());
        let text = &head[leading..];
        let starts = |prefix: &[u8]| text.starts_with(prefix);

        if starts(b"<!doctype html") || starts(b"<html") || starts(b"<head") {
            return "an HTML page";
        }
        if starts(b"<?xml") || starts(b"<svg") {
            return "an XML or SVG document";
        }
        if starts(b"{") || starts(b"[") {
            return "a JSON document";
        }
        if bytes.starts_with(b"%PDF") {
            return "a PDF";
        }
        if bytes.starts_with(b"PK\x03\x04") {
            return "a ZIP archive";
        }
        if bytes.starts_with(&[0x1F, 0x8B]) {
            return "a gzip archive";
        }
        if bytes.starts_with(b"ID3") || bytes.starts_with(&[0xFF, 0xFB]) {
            return "an audio file";
        }
        if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
            return "an audio file";
        }
        if bytes.is_empty() {
            return "empty";
        }
        "an unrecognised format"
    }
}

impl fmt::Display for MediaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.content_type())
    }
}

/// A sound format the Lab takes as a recording to transcribe, clone or lip-sync, and stores as a
/// take. Kept apart from [`MediaType`]: posts and renders never take audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioType {
    /// MPEG audio, with or without an ID3 tag.
    Mp3,
    /// RIFF `WAVE`.
    Wav,
    /// AAC in an ISO base media container.
    M4a,
    /// Ogg (Vorbis or Opus).
    Ogg,
}

impl AudioType {
    /// Every type, so a coverage test walks them.
    pub const ALL: [Self; 4] = [Self::Mp3, Self::Wav, Self::M4a, Self::Ogg];

    /// The `Content-Type` the object is stored with.
    #[must_use]
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Mp3 => "audio/mpeg",
            Self::Wav => "audio/wav",
            Self::M4a => "audio/mp4",
            Self::Ogg => "audio/ogg",
        }
    }

    /// The filename extension, and the `format` a transcriber is told.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::M4a => "m4a",
            Self::Ogg => "ogg",
        }
    }

    /// What the leading bytes say this is. An MPEG frame header is accepted for layers I to III
    /// only, so ADTS AAC (layer bits zero) and JPEG (checked by its own signature) never match.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let starts = |prefix: &[u8]| bytes.starts_with(prefix);
        if starts(b"ID3") {
            return Some(Self::Mp3);
        }
        if let [0xFF, second, ..] = bytes
            && second & 0xE0 == 0xE0
            && second & 0x06 != 0
        {
            return Some(Self::Mp3);
        }
        if starts(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WAVE" {
            return Some(Self::Wav);
        }
        if bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && matches!(&bytes[8..12], b"M4A " | b"M4B ")
        {
            return Some(Self::M4a);
        }
        if starts(b"OggS") {
            return Some(Self::Ogg);
        }
        None
    }
}

/// A recording or a clip, fetched for its sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedSound {
    /// The URL that finally answered, after any redirects.
    pub url: String,
    /// The audio format, or `None` for a video container (whose picture a dub keeps).
    pub audio: Option<AudioType>,
    pub bytes: Bytes,
}

impl FetchedSound {
    /// Whether the bytes are a clip rather than a recording.
    #[must_use]
    pub const fn is_video(&self) -> bool {
        self.audio.is_none()
    }
}

/// What a recording or clip is, or the refusal naming what the bytes were.
fn sound_of(url: &str, bytes: Bytes) -> ProviderResult<FetchedSound> {
    if let Some(audio) = AudioType::sniff(&bytes) {
        return Ok(FetchedSound {
            url: url.to_owned(),
            audio: Some(audio),
            bytes,
        });
    }
    if MediaType::sniff(&bytes).is_some_and(MediaType::is_video) {
        return Ok(FetchedSound {
            url: url.to_owned(),
            audio: None,
            bytes,
        });
    }
    Err(ProviderError::UnsupportedMedia {
        provider: PROVIDER,
        url: truncate(url),
        found: MediaType::describe(&bytes),
    })
}

/// One media object, fetched and identified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedMedia {
    /// The URL that finally answered, after any redirects.
    pub url: String,
    /// What the leading bytes say it is.
    pub media_type: MediaType,
    /// The body, under [`MAX_MEDIA_BYTES`].
    pub bytes: Bytes,
}

/// Fetching one customer-supplied media URL. Implementations must apply an address guard.
#[async_trait]
pub trait RemoteMedia: Send + Sync + fmt::Debug {
    /// Fetch and identify one URL.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the URL, or any hop of its redirect chain, resolves
    /// somewhere we refuse to connect; [`ProviderError::TooLarge`] past the byte cap;
    /// [`ProviderError::UnsupportedMedia`] when the bytes are not a format we store;
    /// [`ProviderError::Timeout`] past the total deadline.
    async fn fetch(&self, url: &str) -> ProviderResult<FetchedMedia>;

    /// Fetch a recording or a clip for its sound, with the same guard, caps and deadline. An
    /// image, or anything that is not audio or video, is [`ProviderError::UnsupportedMedia`].
    async fn fetch_sound(&self, url: &str) -> ProviderResult<FetchedSound>;
}

/// Media this deployment stores itself, read from the store instead of over the network.
///
/// A self-hosted instance serves its media from a private or loopback address, which the guard
/// refuses. An implementation answers only for URLs that carry their own authority (public media,
/// or a signed URL whose signature it checks), so a URL in a job cannot read another team's file.
#[async_trait]
pub trait OwnMedia: Send + Sync + fmt::Debug {
    /// The bytes behind `url` when it is this deployment's, or `None` to fetch it over the network.
    async fn read(&self, url: &str) -> Option<ProviderResult<Bytes>>;
}

/// The guarded fetcher. The only implementation a running service may use.
#[derive(Debug)]
pub struct MediaFetcher {
    fetcher: SiteFetcher,
    deadline: Duration,
    own: Option<Arc<dyn OwnMedia>>,
}

impl MediaFetcher {
    /// The production fetcher: public addresses only, system DNS, both caps in force.
    #[must_use]
    pub fn new(entropy: Arc<dyn Entropy>) -> Self {
        Self {
            fetcher: SiteFetcher::new(entropy)
                .with_max_page_bytes(MAX_MEDIA_BYTES)
                .with_timeout(MEDIA_REQUEST_TIMEOUT)
                // A content-negotiating CDN would otherwise serve HTML for a good video URL.
                .with_accept("video/*,image/*;q=0.9,*/*;q=0.8"),
            deadline: MEDIA_DEADLINE,
            own: None,
        }
    }

    /// Read this deployment's own media from its store. See [`OwnMedia`].
    #[must_use]
    pub fn with_own(mut self, own: Arc<dyn OwnMedia>) -> Self {
        self.own = Some(own);
        self
    }

    /// Replace the address guard. The only legitimate reason is [`UrlGuard::for_tests`].
    #[must_use]
    pub fn with_guard(mut self, guard: UrlGuard) -> Self {
        self.fetcher = self.fetcher.with_guard(guard);
        self
    }

    /// Replace the resolver, so a test can answer for the host it is attacking us with.
    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<dyn Resolver>) -> Self {
        self.fetcher = self.fetcher.with_resolver(resolver);
        self
    }

    /// Lower the byte cap.
    #[must_use]
    pub fn with_max_bytes(mut self, bytes: u64) -> Self {
        self.fetcher = self.fetcher.with_max_page_bytes(bytes);
        self
    }

    /// Lower the total deadline.
    #[must_use]
    pub const fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Lower the per-request deadline.
    #[must_use]
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.fetcher = self.fetcher.with_timeout(timeout);
        self
    }
}

impl MediaFetcher {
    /// The body at `url` and the URL that answered, through the guard and both deadlines.
    async fn body(&self, url: &str) -> ProviderResult<(String, Bytes)> {
        if let Some(own) = &self.own
            && let Some(read) = own.read(url).await
        {
            return read.map(|bytes| (url.to_owned(), bytes));
        }
        // The guard parses first, so `file:` or `data:` is refused before any DNS. All other
        // checks (resolved address, redirect hops, pinned connection) are `SiteFetcher`'s.
        let target = self.fetcher.guard().parse(url)?;

        // The deadline covers the whole redirect walk, not one request.
        match tokio::time::timeout(self.deadline, self.fetcher.fetch(&target)).await {
            Ok(result) => result.map(|fetched| (fetched.url.to_string(), fetched.body)),
            Err(_) => Err(ProviderError::Timeout {
                provider: PROVIDER,
                timeout: self.deadline,
            }),
        }
    }
}

#[async_trait]
impl RemoteMedia for MediaFetcher {
    async fn fetch(&self, url: &str) -> ProviderResult<FetchedMedia> {
        let (answered, body) = self.body(url).await?;
        let fetched = Fetched {
            url: answered,
            body,
        };

        let Some(media_type) = MediaType::sniff(&fetched.body) else {
            return Err(ProviderError::UnsupportedMedia {
                provider: PROVIDER,
                url: truncate(fetched.url.as_str()),
                found: MediaType::describe(&fetched.body),
            });
        };

        Ok(FetchedMedia {
            url: fetched.url,
            media_type,
            bytes: fetched.body,
        })
    }

    async fn fetch_sound(&self, url: &str) -> ProviderResult<FetchedSound> {
        let (answered, body) = self.body(url).await?;
        sound_of(&answered, body)
    }
}

/// A body and the URL that answered it.
struct Fetched {
    url: String,
    body: Bytes,
}

/// A fetcher that answers from a table, for offline tests. It applies the same sniffing
/// allowlist as the real one, so an HTML page under a `.mp4` URL is refused.
#[derive(Debug, Default)]
pub struct FakeRemoteMedia {
    // `BTreeMap` for a stable order in assertions.
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    failures: Mutex<BTreeMap<String, ProviderError>>,
    /// Answers for URLs a test cannot name (e.g. minted by the video provider), keyed by suffix.
    /// Consulted only after [`Self::objects`] misses.
    suffixes: Mutex<BTreeMap<String, Vec<u8>>>,
    /// The same, for the paths that are about a fetch going wrong.
    suffix_failures: Mutex<BTreeMap<String, ProviderError>>,
    /// Every URL asked for, in order.
    calls: Mutex<Vec<String>>,
}

impl FakeRemoteMedia {
    /// An empty table. Every URL is a [`ProviderError::NotFound`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Serve `bytes` for `url`.
    pub fn insert(&self, url: &str, bytes: impl Into<Vec<u8>>) {
        lock(&self.objects).insert(url.to_owned(), bytes.into());
    }

    /// Fail `url` with `error`, for the paths that are about a fetch going wrong.
    pub fn fail(&self, url: &str, error: ProviderError) {
        lock(&self.failures).insert(url.to_owned(), error);
    }

    /// Serve `bytes` for any URL ending in `suffix` that no [`Self::insert`] already names.
    pub fn insert_suffix(&self, suffix: &str, bytes: impl Into<Vec<u8>>) {
        lock(&self.suffixes).insert(suffix.to_owned(), bytes.into());
    }

    /// Fail any URL ending in `suffix` that no [`Self::fail`] already names.
    pub fn fail_suffix(&self, suffix: &str, error: ProviderError) {
        lock(&self.suffix_failures).insert(suffix.to_owned(), error);
    }

    /// How many fetches have been asked for, per URL.
    #[must_use]
    pub fn fetched(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }
}

/// Take a lock, ignoring poisoning: the test panic that poisoned it is the failure to report.
fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl FakeRemoteMedia {
    /// The bytes the table holds for `url`, or the failure it was told to give.
    fn answer(&self, url: &str) -> ProviderResult<Vec<u8>> {
        lock(&self.calls).push(url.to_owned());
        if let Some(error) = lock(&self.failures).get(url) {
            return Err(error.clone());
        }
        let named = lock(&self.objects).get(url).cloned();
        if named.is_none()
            && let Some((_, error)) = lock(&self.suffix_failures)
                .iter()
                .find(|(suffix, _)| url.ends_with(suffix.as_str()))
        {
            return Err(error.clone());
        }
        let bytes = named
            .or_else(|| {
                lock(&self.suffixes)
                    .iter()
                    .find(|(suffix, _)| url.ends_with(suffix.as_str()))
                    .map(|(_, bytes)| bytes.clone())
            })
            .ok_or_else(|| ProviderError::NotFound {
                provider: PROVIDER,
                resource: truncate(url),
            })?;
        Ok(bytes)
    }
}

#[async_trait]
impl RemoteMedia for FakeRemoteMedia {
    async fn fetch(&self, url: &str) -> ProviderResult<FetchedMedia> {
        let bytes = self.answer(url)?;
        let Some(media_type) = MediaType::sniff(&bytes) else {
            return Err(ProviderError::UnsupportedMedia {
                provider: PROVIDER,
                url: truncate(url),
                found: MediaType::describe(&bytes),
            });
        };
        Ok(FetchedMedia {
            url: url.to_owned(),
            media_type,
            bytes: Bytes::from(bytes),
        })
    }

    async fn fetch_sound(&self, url: &str) -> ProviderResult<FetchedSound> {
        let bytes = self.answer(url)?;
        sound_of(url, Bytes::from(bytes))
    }
}

fn truncate(url: &str) -> String {
    url.chars().take(MAX_ECHOED_URL).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::BlockReason;
    use crate::site::FakeResolver;
    use looptake_core::SeededEntropy;
    use std::net::IpAddr;
    use std::str::FromStr as _;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A minimal but real MP4 header: a `ftyp` box with an `isom` brand.
    fn mp4(extra: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&20_u32.to_be_bytes());
        bytes.extend_from_slice(b"ftyp");
        bytes.extend_from_slice(b"isom");
        bytes.extend_from_slice(&512_u32.to_be_bytes());
        bytes.resize(bytes.len() + extra, 0);
        bytes
    }

    fn png() -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&1080_u32.to_be_bytes());
        bytes.extend_from_slice(&1920_u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    fn entropy() -> Arc<dyn Entropy> {
        Arc::new(SeededEntropy::for_tests(31))
    }

    /// A fetcher pointed at a local `wiremock` server through a host name it has to resolve.
    /// `UrlGuard::for_tests` re-admits loopback only, so the address guard still runs.
    fn fetcher(server: &MockServer) -> (MediaFetcher, String) {
        let uri = server.uri();
        let port = uri.rsplit(':').next().unwrap_or("80").to_owned();
        let resolver = FakeResolver::new()
            .with_host("cdn.example", [IpAddr::from_str("127.0.0.1").expect("ip")]);
        (
            MediaFetcher::new(entropy())
                .with_guard(UrlGuard::for_tests())
                .with_resolver(Arc::new(resolver))
                .with_request_timeout(Duration::from_secs(5)),
            format!("http://cdn.example:{port}"),
        )
    }

    /// What the hand-written server below answers with.
    enum RawResponse {
        /// `Transfer-Encoding: chunked`, `chunks` chunks of `size` bytes, no length header.
        Chunked { chunks: usize, size: usize },
        /// A `Content-Length` of `declared` followed by `body` bytes.
        Declared { declared: u64, body: usize },
    }

    /// A one-connection HTTP server on loopback, framed by hand, because `hyper` (under
    /// `wiremock`) refuses to emit self-contradicting framing. `std::net` because the workspace's
    /// tokio features exclude `net`.
    fn raw_server(response: RawResponse) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let origin = listener.local_addr().expect("addr").to_string();
        let handle = std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            // Enough of the request to know it arrived.
            let mut scratch = [0_u8; 1_024];
            let _ = socket.read(&mut scratch);

            match response {
                RawResponse::Chunked { chunks, size } => {
                    let _ = socket.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                    );
                    for _ in 0..chunks {
                        // Write errors are ignored: the client hangs up at the cap, which is the
                        // behaviour under test.
                        if socket
                            .write_all(format!("{size:x}\r\n").as_bytes())
                            .is_err()
                            || socket.write_all(&vec![0x41_u8; size]).is_err()
                            || socket.write_all(b"\r\n").is_err()
                        {
                            return;
                        }
                    }
                    let _ = socket.write_all(b"0\r\n\r\n");
                }
                RawResponse::Declared { declared, body } => {
                    let _ = socket.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\n\
                             Content-Length: {declared}\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    );
                    let _ = socket.write_all(&vec![0x41_u8; body]);
                }
            }
        });
        (origin, handle)
    }

    /// A fetcher for the hand-written server, addressed by literal loopback. An empty
    /// `FakeResolver` still answers a literal, so the guard stays in the path.
    fn raw_fetcher() -> MediaFetcher {
        MediaFetcher::new(entropy())
            .with_guard(UrlGuard::for_tests())
            .with_resolver(Arc::new(FakeResolver::new()))
            .with_request_timeout(Duration::from_secs(5))
    }

    #[tokio::test]
    async fn a_video_is_fetched_and_identified_from_its_own_bytes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/final.mp4"))
            // Labelled as a stream; the bytes decide, not the header.
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(mp4(64), "application/octet-stream"),
            )
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let fetched = fetcher
            .fetch(&format!("{origin}/final.mp4"))
            .await
            .expect("fetches");

        assert_eq!(fetched.media_type, MediaType::Mp4);
        assert_eq!(fetched.media_type.content_type(), "video/mp4");
        assert!(fetched.media_type.is_video());
    }

    #[tokio::test]
    async fn a_host_that_resolves_into_our_network_is_refused_before_any_bytes_move() {
        // Nothing about `cdn.example` looks wrong; its `A` record is `10.0.0.5`.
        let resolver = FakeResolver::new()
            .with_host("cdn.example", [IpAddr::from_str("10.0.0.5").expect("ip")]);
        let fetcher = MediaFetcher::new(entropy())
            .with_guard(UrlGuard::for_tests())
            .with_resolver(Arc::new(resolver));

        let error = fetcher
            .fetch("http://cdn.example/final.mp4")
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
        assert!(
            error.releases_usage(),
            "a refused URL must release the usage"
        );
    }

    #[tokio::test]
    async fn the_cloud_metadata_service_is_refused_by_literal_address_too() {
        let fetcher = MediaFetcher::new(entropy()).with_resolver(Arc::new(FakeResolver::new()));
        for hostile in [
            "http://169.254.169.254/latest/meta-data/iam/security-credentials/",
            "http://127.0.0.1:6379/",
            "http://[fd00::1]/video.mp4",
            "http://10.0.0.5:5432/",
        ] {
            let error = fetcher.fetch(hostile).await.expect_err("must refuse");
            assert!(
                matches!(
                    error,
                    ProviderError::Blocked {
                        reason: BlockReason::PrivateAddress,
                        ..
                    }
                ),
                "{hostile}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_non_http_scheme_never_reaches_a_resolver() {
        let fetcher = MediaFetcher::new(entropy());
        for hostile in [
            "file:///etc/passwd",
            "data:video/mp4;base64,AAAA",
            "gopher://127.0.0.1:6379/_INFO",
        ] {
            let error = fetcher.fetch(hostile).await.expect_err("must refuse");
            assert!(
                matches!(
                    error,
                    ProviderError::Blocked {
                        reason: BlockReason::UnsupportedScheme,
                        ..
                    }
                ),
                "{hostile}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_redirect_into_our_network_is_refused_on_the_hop_that_does_it() {
        // The URL is public and the `302` is the attack. The walk re-runs the whole guard,
        // resolver included, on every hop.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/final.mp4"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", "http://169.254.169.254/latest/meta-data/"),
            )
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .fetch(&format!("{origin}/final.mp4"))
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
    async fn a_redirect_chain_that_never_ends_is_given_up_on() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/final.mp4"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/final.mp4"))
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .fetch(&format!("{origin}/final.mp4"))
            .await
            .expect_err("must give up");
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
    async fn a_body_over_the_cap_is_refused_rather_than_buffered() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/huge.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(mp4(64_000), "video/mp4"))
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .with_max_bytes(4_096)
            .fetch(&format!("{origin}/huge.mp4"))
            .await
            .expect_err("over the cap");
        assert!(
            matches!(error, ProviderError::TooLarge { limit: 4_096, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_body_that_declares_no_length_at_all_is_still_capped_while_streaming() {
        // Chunked with no length header, as a hostile origin sends: only the streaming counter
        // stands between the worker and its memory. `wiremock` cannot frame this.
        let (origin, handle) = raw_server(RawResponse::Chunked {
            chunks: 64,
            size: 4_096,
        });
        let error = raw_fetcher()
            .with_max_bytes(8_192)
            .fetch(&format!("http://{origin}/endless.mp4"))
            .await
            .expect_err("an undeclared length is not an unbounded one");
        assert!(
            matches!(error, ProviderError::TooLarge { limit: 8_192, .. }),
            "{error:?}"
        );
        handle.join().ok();
    }

    #[tokio::test]
    async fn a_declared_length_over_the_cap_is_refused_before_the_body_is_read() {
        // A declared length over the cap is refused before any transfer. Both checks are needed:
        // this saves bandwidth, the streaming counter cannot be lied past.
        let (origin, handle) = raw_server(RawResponse::Declared {
            declared: 900_000_000,
            body: 32,
        });
        let error = raw_fetcher()
            .with_max_bytes(8_192)
            .fetch(&format!("http://{origin}/huge.mp4"))
            .await
            .expect_err("declared over the cap");
        assert!(
            matches!(error, ProviderError::TooLarge { limit: 8_192, .. }),
            "{error:?}"
        );
        handle.join().ok();
    }

    #[tokio::test]
    async fn an_html_page_labelled_as_a_video_is_refused_on_its_bytes() {
        // An expired signed URL or login wall: a `200` with a page, labelled `video/mp4`.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/gone.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                "<!DOCTYPE html><html><body>Sign in to continue</body></html>".as_bytes(),
                "video/mp4",
            ))
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .fetch(&format!("{origin}/gone.mp4"))
            .await
            .expect_err("not a video");
        match error {
            ProviderError::UnsupportedMedia { found, .. } => assert_eq!(found, "an HTML page"),
            other => panic!("expected UnsupportedMedia, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_server_that_answers_slowly_forever_hits_the_total_deadline() {
        // Redirects each answering just inside the per-request timeout must hit the total deadline.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/slow.mp4"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(400))
                    .set_body_raw(mp4(16), "video/mp4"),
            )
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .with_deadline(Duration::from_millis(50))
            .fetch(&format!("{origin}/slow.mp4"))
            .await
            .expect_err("past the deadline");
        assert!(matches!(error, ProviderError::Timeout { .. }), "{error:?}");
        assert!(error.is_retriable(), "a deadline is worth another attempt");
    }

    #[tokio::test]
    async fn a_404_is_terminal_rather_than_retried_forever() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/missing.mp4"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let (fetcher, origin) = fetcher(&server);
        let error = fetcher
            .fetch(&format!("{origin}/missing.mp4"))
            .await
            .expect_err("nothing there");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[test]
    fn the_allowlist_is_read_from_the_bytes_and_admits_only_publishable_media() {
        assert_eq!(MediaType::sniff(&mp4(0)), Some(MediaType::Mp4));
        assert_eq!(MediaType::sniff(&png()), Some(MediaType::Png));
        assert_eq!(
            MediaType::sniff(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(MediaType::Jpeg)
        );
        assert_eq!(MediaType::sniff(b"GIF89a\0\0"), Some(MediaType::Gif));
        assert_eq!(MediaType::sniff(b"RIFF\0\0\0\0WEBP"), Some(MediaType::WebP));
        assert_eq!(
            MediaType::sniff(&[0x1A, 0x45, 0xDF, 0xA3, 0x01]),
            Some(MediaType::WebM)
        );
        assert_eq!(
            MediaType::sniff(b"\0\0\0\x14ftypqt  "),
            Some(MediaType::QuickTime)
        );

        // Nothing a bucket under our own domain must serve, plus `M4A ` audio in an MP4 container.
        for refused in [
            b"<!DOCTYPE html><html>".as_slice(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\">".as_slice(),
            b"{\"error\":\"not found\"}".as_slice(),
            b"%PDF-1.4".as_slice(),
            b"PK\x03\x04".as_slice(),
            b"RIFF\0\0\0\0WAVE".as_slice(),
            b"\0\0\0\x14ftypM4A ".as_slice(),
            b"ID3\x03".as_slice(),
            b"".as_slice(),
        ] {
            assert_eq!(
                MediaType::sniff(refused),
                None,
                "{:?} was admitted",
                String::from_utf8_lossy(&refused[..refused.len().min(12)])
            );
        }
    }

    #[test]
    fn recordings_are_audio_and_never_a_post_format() {
        for (bytes, expected) in [
            (b"ID3\x04\0\0".as_slice(), AudioType::Mp3),
            (&[0xFF, 0xFB, 0x90, 0x64][..], AudioType::Mp3),
            (&[0xFF, 0xF3, 0x40, 0xC4][..], AudioType::Mp3),
            (b"RIFF\0\0\0\0WAVEfmt ".as_slice(), AudioType::Wav),
            (b"\0\0\0\x14ftypM4A \0\0".as_slice(), AudioType::M4a),
            (b"OggS\0\x02".as_slice(), AudioType::Ogg),
        ] {
            assert_eq!(AudioType::sniff(bytes), Some(expected), "{bytes:?}");
            assert_eq!(
                MediaType::sniff(bytes),
                None,
                "audio is never a post format"
            );
        }
        // ADTS AAC, JPEG and an MP4 video are not recordings.
        for refused in [
            &[0xFF, 0xF1, 0x50, 0x80][..],
            &[0xFF, 0xD8, 0xFF, 0xE0][..],
            b"\0\0\0\x18ftypmp42".as_slice(),
        ] {
            assert_eq!(AudioType::sniff(refused), None, "{refused:?}");
        }
        let mut extensions: Vec<&str> = AudioType::ALL.iter().map(|t| t.extension()).collect();
        extensions.dedup();
        assert_eq!(extensions.len(), AudioType::ALL.len());
    }

    #[tokio::test]
    async fn a_sound_fetch_takes_a_recording_or_a_clip_and_refuses_a_picture() {
        let fake = FakeRemoteMedia::new();
        fake.insert("https://cdn.example/a.mp3", b"ID3\x04rest".to_vec());
        fake.insert("https://cdn.example/a.mp4", mp4(16));
        fake.insert("https://cdn.example/a.png", png());
        let recording = fake
            .fetch_sound("https://cdn.example/a.mp3")
            .await
            .expect("mp3");
        assert_eq!(recording.audio, Some(AudioType::Mp3));
        let clip = fake
            .fetch_sound("https://cdn.example/a.mp4")
            .await
            .expect("mp4");
        assert!(clip.is_video());
        assert!(matches!(
            fake.fetch_sound("https://cdn.example/a.png").await,
            Err(ProviderError::UnsupportedMedia { .. })
        ));
        assert!(fake.fetch("https://cdn.example/a.mp3").await.is_err());
    }

    #[test]
    fn a_refusal_says_what_the_bytes_actually_were() {
        // The message reaches the customer through the job error, so it names what was found.
        assert_eq!(
            MediaType::describe(b"  \n<!doctype html><html>"),
            "an HTML page"
        );
        assert_eq!(MediaType::describe(b"{\"error\":1}"), "a JSON document");
        assert_eq!(MediaType::describe(b"%PDF-1.7"), "a PDF");
        assert_eq!(MediaType::describe(b"PK\x03\x04"), "a ZIP archive");
        assert_eq!(MediaType::describe(b"\0\0\0\x14ftypM4A "), "an audio file");
        assert_eq!(MediaType::describe(b""), "empty");
        assert_eq!(
            MediaType::describe(&[0x00, 0x01, 0x02, 0x03]),
            "an unrecognised format"
        );
    }

    #[test]
    fn every_media_type_has_a_distinct_extension_and_content_type() {
        let mut extensions: Vec<&str> = MediaType::ALL.iter().map(|t| t.extension()).collect();
        extensions.sort_unstable();
        let before = extensions.len();
        extensions.dedup();
        assert_eq!(before, extensions.len(), "two types share an extension");

        for media in MediaType::ALL {
            assert!(
                media
                    .extension()
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
                "{media} would be refused by the storage filename allowlist"
            );
            assert_eq!(
                media.content_type().starts_with("video/"),
                media.is_video(),
                "{media} disagrees with itself about being a video"
            );
        }
    }

    #[tokio::test]
    async fn the_fake_applies_the_same_allowlist_the_real_one_does() {
        // The fake must refuse a login page served as a video.
        let fake = FakeRemoteMedia::new();
        fake.insert("https://cdn.example/v.mp4", mp4(8));
        fake.insert("https://cdn.example/login.mp4", b"<html>hi</html>".to_vec());

        assert_eq!(
            fake.fetch("https://cdn.example/v.mp4")
                .await
                .expect("fetches")
                .media_type,
            MediaType::Mp4
        );
        assert!(matches!(
            fake.fetch("https://cdn.example/login.mp4").await,
            Err(ProviderError::UnsupportedMedia { .. })
        ));
        assert!(matches!(
            fake.fetch("https://cdn.example/absent.mp4").await,
            Err(ProviderError::NotFound { .. })
        ));
    }
}
