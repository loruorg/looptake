//! Where a deck's media bytes come from, and where they are decoded into pixels.
//!
//! [`MediaSource`] is a trait so the worker supplies bytes through its storage and HTTP layers;
//! this crate has no HTTP client. [`DirectoryMedia`] reads a local cache, [`MemoryMedia`] is for
//! tests. [`MediaCache::load`] never fails: a missing asset is a warning and the frame renders
//! without it. Images are PNG only (JPEG decoding is not bit-exact); transcoding happens upstream.
//! A clip is saved to a file of its own for the decoder ([`crate::footage`]), deleted with the
//! cache.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use looptake_core::deck::{Background, Deck, Media};
use tiny_skia::Pixmap;

/// The largest asset this crate will decode, in bytes.
///
/// About a 4000x4000 PNG; caps the memory one asset can take.
pub const MAX_MEDIA_BYTES: u64 = 64 * 1024 * 1024;

/// The most pixels a decoded image may have.
///
/// [`MAX_MEDIA_BYTES`] caps compressed size only, and `Pixmap::decode_png` sizes its buffer from
/// the `IHDR` before reading data: a 61-byte file can ask for 3.6 GB. This caps the declared area
/// at 4096x4096, not either side, so wide or tall images still pass.
pub const MAX_MEDIA_PIXELS: u64 = 4096 * 4096;

/// Why an asset could not be turned into pixels.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    /// Nothing is stored under that source.
    #[error("no media at `{src}`")]
    NotFound {
        /// The source string from the deck.
        src: String,
    },

    /// The asset is larger than [`MAX_MEDIA_BYTES`].
    #[error("`{src}` is {bytes} bytes, over the {limit} byte decode limit")]
    TooLarge {
        /// The source string from the deck.
        src: String,
        /// Its size.
        bytes: u64,
        /// The cap.
        limit: u64,
    },

    /// The bytes are an image format this crate does not decode in-process.
    #[error("`{src}` is {found}; only PNG is decoded in-process")]
    UnsupportedFormat {
        /// The source string from the deck.
        src: String,
        /// What the magic bytes say it is.
        found: &'static str,
    },

    /// The header declares more pixels than [`MAX_MEDIA_PIXELS`].
    ///
    /// Distinct from [`MediaError::TooLarge`]: the fix is to export smaller, not compress harder.
    #[error("`{src}` declares {width}x{height} pixels, over the {limit} pixel decode limit")]
    TooManyPixels {
        /// The source string from the deck.
        src: String,
        /// The width its `IHDR` declares.
        width: u32,
        /// The height its `IHDR` declares.
        height: u32,
        /// The cap.
        limit: u64,
    },

    /// The bytes claim to be PNG and are not readable as one.
    #[error("`{src}` could not be decoded: {reason}")]
    Undecodable {
        /// The source string from the deck.
        src: String,
        /// What the decoder said.
        reason: String,
    },

    /// The source could not be read at all.
    #[error("`{src}` could not be read: {reason}")]
    Unreadable {
        /// The source string from the deck.
        src: String,
        /// What the operating system said.
        reason: String,
    },
}

impl MediaError {
    /// The source string this error is about.
    #[must_use]
    pub fn src(&self) -> &str {
        match self {
            Self::NotFound { src }
            | Self::TooLarge { src, .. }
            | Self::TooManyPixels { src, .. }
            | Self::UnsupportedFormat { src, .. }
            | Self::Undecodable { src, .. }
            | Self::Unreadable { src, .. } => src,
        }
    }
}

/// Bytes for a source string.
///
/// Must return the same bytes for the same `src` within one render.
#[async_trait]
pub trait MediaSource: Send + Sync {
    /// Fetch the bytes behind a deck source string.
    async fn fetch(&self, src: &str) -> Result<Vec<u8>, MediaError>;
}

/// An in-memory source, for tests and for callers that already have the bytes (the preview
/// endpoint).
#[derive(Debug, Clone, Default)]
pub struct MemoryMedia {
    // BTree, not Hash: `MediaCache::load` walks its keys when it reports what was missing, and a
    // warning list whose order changes per process is a diff in every log line.
    objects: BTreeMap<String, Vec<u8>>,
}

impl MemoryMedia {
    /// An empty source. Every fetch is a [`MediaError::NotFound`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Store bytes under a source string.
    #[must_use]
    pub fn with(mut self, src: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        self.objects.insert(src.into(), bytes.into());
        self
    }

    /// Store bytes under a source string, in place.
    pub fn insert(&mut self, src: impl Into<String>, bytes: impl Into<Vec<u8>>) {
        self.objects.insert(src.into(), bytes.into());
    }

    /// How many objects it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
}

#[async_trait]
impl MediaSource for MemoryMedia {
    async fn fetch(&self, src: &str) -> Result<Vec<u8>, MediaError> {
        self.objects
            .get(src)
            .cloned()
            .ok_or_else(|| MediaError::NotFound {
                src: src.to_owned(),
            })
    }
}

/// A local cache directory, filled by whoever downloaded the assets.
///
/// The file name is the SHA-256 of the source, never derived from it, so an attacker-influenced
/// source cannot traverse paths. [`DirectoryMedia::path_for`] gives the downloader the same name.
#[derive(Debug, Clone)]
pub struct DirectoryMedia {
    root: PathBuf,
    limit: u64,
}

impl DirectoryMedia {
    /// A source reading from `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            limit: MAX_MEDIA_BYTES,
        }
    }

    /// Lower the decode cap, for a preview worker with less memory than the render worker.
    #[must_use]
    pub const fn with_limit(mut self, limit: u64) -> Self {
        self.limit = limit;
        self
    }

    /// The file a source string is read from.
    #[must_use]
    pub fn path_for(&self, src: &str) -> PathBuf {
        self.root.join(crate::sha256_hex(src.as_bytes()))
    }

    /// The directory being read.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[async_trait]
impl MediaSource for DirectoryMedia {
    async fn fetch(&self, src: &str) -> Result<Vec<u8>, MediaError> {
        let path = self.path_for(src);
        let meta = match tokio::fs::metadata(&path).await {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(MediaError::NotFound {
                    src: src.to_owned(),
                });
            }
            Err(err) => {
                return Err(MediaError::Unreadable {
                    src: src.to_owned(),
                    reason: err.to_string(),
                });
            }
        };
        // Checked before the read rather than after: reading first and measuring afterwards means
        // the oversized file is already in memory by the time we decide to refuse it.
        if meta.len() > self.limit {
            return Err(MediaError::TooLarge {
                src: src.to_owned(),
                bytes: meta.len(),
                limit: self.limit,
            });
        }
        tokio::fs::read(&path)
            .await
            .map_err(|err| MediaError::Unreadable {
                src: src.to_owned(),
                reason: err.to_string(),
            })
    }
}

/// Decode image bytes into a premultiplied pixmap.
///
/// # Errors
///
/// [`MediaError::UnsupportedFormat`] for a format with no decoder here (convert it), and
/// [`MediaError::Undecodable`] for a corrupt PNG.
pub fn decode_image(src: &str, bytes: &[u8]) -> Result<Pixmap, MediaError> {
    if let Some(found) = foreign_format(bytes) {
        return Err(MediaError::UnsupportedFormat {
            src: src.to_owned(),
            found,
        });
    }
    // Check the header first: `decode_png` allocates what it declares. See `MAX_MEDIA_PIXELS`.
    if let Some((width, height)) = png_dimensions(bytes)
        && u64::from(width) * u64::from(height) > MAX_MEDIA_PIXELS
    {
        return Err(MediaError::TooManyPixels {
            src: src.to_owned(),
            width,
            height,
            limit: MAX_MEDIA_PIXELS,
        });
    }
    Pixmap::decode_png(bytes).map_err(|err| MediaError::Undecodable {
        src: src.to_owned(),
        reason: err.to_string(),
    })
}

/// The width and height a PNG's `IHDR` declares, without decoding anything.
///
/// `IHDR` must be the first chunk, so width and height are big-endian `u32`s at bytes 16..24.
/// Returns `None` for anything else; the decoder rejects such files on its own.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Name the format of bytes that are definitely not PNG, so the error can say what to convert.
fn foreign_format(bytes: &[u8]) -> Option<&'static str> {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.starts_with(PNG) {
        return None;
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("JPEG");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("GIF");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("WebP");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        // An MP4/MOV. Almost always a `clip` source that nobody extracted a poster frame from.
        return Some("an ISO base media file (extract a poster frame upstream)");
    }
    if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        return Some("SVG");
    }
    Some("not an image this crate decodes")
}

/// A clip's bytes on disk, where the decoder can seek in them. A pipe cannot be seeked, and an MP4
/// whose index is at the end cannot be read without seeking.
#[derive(Debug)]
struct ClipFile {
    path: PathBuf,
    /// Whether this cache wrote the file, and so deletes it.
    owned: bool,
}

impl Drop for ClipFile {
    fn drop(&mut self) {
        if self.owned {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Numbers the clip files of every cache in this process, so two renders never share one.
static CLIP_FILES: AtomicU64 = AtomicU64::new(0);

/// Every decoded image a deck needs, keyed by its source string, and every clip saved to a file.
///
/// Built once per render, so every frame draws from the same decoded buffer.
#[derive(Default)]
pub struct MediaCache {
    images: BTreeMap<String, Arc<Pixmap>>,
    clips: BTreeMap<String, ClipFile>,
    problems: BTreeMap<String, MediaError>,
}

// `Pixmap` has no `Debug`; list the keys instead of the pixels.
impl std::fmt::Debug for MediaCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaCache")
            .field("images", &self.images.keys().collect::<Vec<_>>())
            .field("clips", &self.clips.keys().collect::<Vec<_>>())
            .field("problems", &self.problems.values().collect::<Vec<_>>())
            .finish()
    }
}

impl MediaCache {
    /// An empty cache. Every lookup misses; every frame draws its background only.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Fetch and decode every image a deck refers to, and save every clip to a file.
    ///
    /// Never fails (see the module header). Sources are fetched in sorted order, so workers issue
    /// the same requests in the same order.
    pub async fn load(deck: &Deck, source: &dyn MediaSource) -> Self {
        let mut cache = Self::default();
        let clips = clip_sources(deck);
        let images = image_sources(deck);
        for src in referenced_sources(deck) {
            let bytes = match source.fetch(&src).await {
                Ok(bytes) => bytes,
                Err(err) => {
                    cache.problems.insert(src, err);
                    continue;
                }
            };
            if clips.contains(&src) {
                match save_clip(&src, &bytes).await {
                    Ok(file) => {
                        cache.clips.insert(src.clone(), file);
                    }
                    Err(err) => {
                        cache.problems.insert(src.clone(), err);
                    }
                }
                // A source named only as a clip is not an image, and saying so would be noise.
                if !images.contains(&src) {
                    continue;
                }
            }
            match decode_image(&src, &bytes) {
                Ok(pixmap) => {
                    cache.images.insert(src, Arc::new(pixmap));
                }
                Err(err) => {
                    cache.problems.insert(src, err);
                }
            }
        }
        cache
    }

    /// Add a clip that is already a file, for a caller that has one (a test, the preview path).
    /// The file is the caller's: the cache does not delete it.
    pub fn insert_clip(&mut self, src: impl Into<String>, path: impl Into<PathBuf>) {
        self.clips.insert(
            src.into(),
            ClipFile {
                path: path.into(),
                owned: false,
            },
        );
    }

    /// The file a clip source was saved to, if it was fetched.
    #[must_use]
    pub fn clip_path(&self, src: &str) -> Option<&Path> {
        self.clips.get(src).map(|file| file.path.as_path())
    }

    /// Add an already-decoded image, for a caller that decoded it elsewhere (the preview path) or
    /// a test that wants a known pattern rather than a PNG fixture.
    pub fn insert(&mut self, src: impl Into<String>, image: Pixmap) {
        self.images.insert(src.into(), Arc::new(image));
    }

    /// The image behind a source, if it decoded.
    #[must_use]
    pub fn image(&self, src: &str) -> Option<&Pixmap> {
        self.images.get(src).map(Arc::as_ref)
    }

    /// Everything that could not be loaded, in source order.
    pub fn problems(&self) -> impl Iterator<Item = &MediaError> {
        self.problems.values()
    }

    /// Human-readable one-liners for the render record.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        self.problems.values().map(ToString::to_string).collect()
    }

    /// How many images decoded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// Whether nothing decoded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}

/// Write a clip's bytes to a fresh file in the temp directory.
async fn save_clip(src: &str, bytes: &[u8]) -> Result<ClipFile, MediaError> {
    let number = CLIP_FILES.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "looptake-clip-{}-{number}-{}",
        std::process::id(),
        &crate::sha256_hex(src.as_bytes())[..16]
    ));
    // Owned before the write, so a half-written file is still deleted.
    let file = ClipFile { path, owned: true };
    tokio::fs::write(&file.path, bytes)
        .await
        .map_err(|err| MediaError::Unreadable {
            src: src.to_owned(),
            reason: format!("the clip could not be saved for decoding: {err}"),
        })?;
    Ok(file)
}

/// Every source a deck shows as a clip.
#[must_use]
pub fn clip_sources(deck: &Deck) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Background::Clip { src, .. } = &deck.background {
        out.insert(src.clone());
    }
    for slide in &deck.slides {
        if let Media::Clip { src, .. } = &slide.media {
            out.insert(src.clone());
        }
    }
    out
}

/// Every source a deck draws as an image: stills, the logo and overlays.
fn image_sources(deck: &Deck) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Background::Image { src, .. } = &deck.background {
        out.insert(src.clone());
    }
    for slide in &deck.slides {
        if let Media::Image { src, .. } = &slide.media {
            out.insert(src.clone());
        }
    }
    if let Some(logo) = &deck.watermark.logo {
        out.insert(logo.clone());
    }
    for overlay in &deck.overlays {
        out.insert(overlay.src.clone());
    }
    out
}

/// Every media source string in a deck, deduplicated and sorted.
#[must_use]
pub fn referenced_sources(deck: &Deck) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    match &deck.background {
        Background::Image { src, .. } | Background::Clip { src, .. } => {
            out.insert(src.clone());
        }
        Background::Color { .. } | Background::Gradient { .. } => {}
    }
    for slide in &deck.slides {
        match &slide.media {
            Media::Image { src, .. } | Media::Clip { src, .. } => {
                out.insert(src.clone());
            }
            Media::None => {}
        }
    }
    if let Some(logo) = &deck.watermark.logo {
        out.insert(logo.clone());
    }
    for overlay in &deck.overlays {
        out.insert(overlay.src.clone());
    }
    out.into_iter().collect()
}

#[cfg(test)]
pub(crate) mod fixtures {
    use tiny_skia::{Color, Pixmap};

    /// A solid-colour PNG, for tests that need real encoded bytes rather than a decoded pixmap.
    pub(crate) fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut pixmap = Pixmap::new(width, height).expect("test pixmap");
        pixmap.fill(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
        pixmap.encode_png().expect("encode test png")
    }

    /// A two-tone PNG, so a cover/contain test can tell which part of the image survived.
    pub(crate) fn png_halves(width: u32, height: u32) -> Vec<u8> {
        let mut pixmap = Pixmap::new(width, height).expect("test pixmap");
        let w = width as usize;
        for (i, pixel) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let left = (i % w) < w / 2;
            pixel.copy_from_slice(if left {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 255, 255]
            });
        }
        pixmap.encode_png().expect("encode test png")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::{Fit, Motion, Ratio};

    fn deck_with_media() -> Deck {
        let mut deck = Deck::new(Ratio::R9x16, 4_000, 30);
        deck.background = Background::Image {
            src: "https://cdn.example/bg.png".to_owned(),
            motion: Motion::None,
        };
        deck.slides[0].media = Media::Image {
            src: "https://cdn.example/shot.png".to_owned(),
            fit: Fit::Cover,
            motion: Motion::None,
        };
        deck
    }

    #[tokio::test]
    async fn a_deck_loads_every_image_it_refers_to() {
        let deck = deck_with_media();
        let source = MemoryMedia::new()
            .with(
                "https://cdn.example/bg.png",
                fixtures::png(8, 8, [10, 10, 12, 255]),
            )
            .with(
                "https://cdn.example/shot.png",
                fixtures::png(4, 4, [255, 0, 0, 255]),
            );
        let cache = MediaCache::load(&deck, &source).await;
        assert_eq!(cache.len(), 2);
        assert!(cache.warnings().is_empty());
        assert_eq!(
            cache.image("https://cdn.example/bg.png").map(Pixmap::width),
            Some(8)
        );
    }

    #[tokio::test]
    async fn a_missing_asset_is_a_warning_rather_than_a_failed_render() {
        // The customer already approved this piece. Failing the job here leaves them with a
        // support ticket instead of a video that is missing one image.
        let deck = deck_with_media();
        let source = MemoryMedia::new().with(
            "https://cdn.example/bg.png",
            fixtures::png(2, 2, [0, 0, 0, 255]),
        );
        let cache = MediaCache::load(&deck, &source).await;
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.warnings().len(), 1);
        assert!(
            cache.warnings()[0].contains("shot.png"),
            "{:?}",
            cache.warnings()
        );
    }

    #[tokio::test]
    async fn the_same_source_named_twice_is_fetched_once() {
        let mut deck = deck_with_media();
        deck.background = Background::Image {
            src: "https://cdn.example/one.png".to_owned(),
            motion: Motion::None,
        };
        deck.slides[0].media = Media::Image {
            src: "https://cdn.example/one.png".to_owned(),
            fit: Fit::Cover,
            motion: Motion::None,
        };
        assert_eq!(
            referenced_sources(&deck),
            vec!["https://cdn.example/one.png".to_owned()]
        );
    }

    #[tokio::test]
    async fn a_clip_is_saved_to_a_file_for_the_decoder_and_deleted_with_the_cache() {
        let mut deck = deck_with_media();
        deck.slides[0].media = Media::Clip {
            src: "https://cdn.example/cut.mp4".to_owned(),
            fit: Fit::Cover,
            trim_ms: 500,
            scrim: 0,
        };
        let mp4 = b"\0\0\0\x18ftypmp42 the rest".to_vec();
        let source = MemoryMedia::new()
            .with(
                "https://cdn.example/bg.png",
                fixtures::png(2, 2, [0, 0, 0, 255]),
            )
            .with("https://cdn.example/cut.mp4", mp4.clone());
        let cache = MediaCache::load(&deck, &source).await;
        assert!(
            cache.warnings().is_empty(),
            "a clip is not a broken image: {:?}",
            cache.warnings()
        );
        let path = cache
            .clip_path("https://cdn.example/cut.mp4")
            .expect("saved")
            .to_owned();
        assert_eq!(std::fs::read(&path).expect("on disk"), mp4);
        drop(cache);
        assert!(!path.exists(), "deleted with the render");
    }

    #[test]
    fn a_jpeg_is_named_as_a_jpeg_rather_than_reported_as_corrupt() {
        // The two failures need different actions: "convert this asset" versus "this upload is
        // damaged". One error for both sends everyone to the wrong place.
        let err = decode_image("a.jpg", b"\xff\xd8\xff\xe0lots more").expect_err("must refuse");
        assert!(
            matches!(err, MediaError::UnsupportedFormat { found: "JPEG", .. }),
            "{err}"
        );

        let mp4 = decode_image("a.mp4", b"\0\0\0\x18ftypmp42rest").expect_err("must refuse");
        assert!(matches!(mp4, MediaError::UnsupportedFormat { .. }), "{mp4}");

        let mut png = fixtures::png(2, 2, [1, 2, 3, 255]);
        png.truncate(20);
        let err = decode_image("a.png", &png).expect_err("must refuse");
        assert!(matches!(err, MediaError::Undecodable { .. }), "{err}");
    }

    /// A structurally valid PNG header, with correct CRCs, declaring `width` x `height` and
    ///
    /// Built by hand with real CRCs, so a decoder reaches the allocation instead of rejecting a
    /// checksum.
    fn png_bomb(width: u32, height: u32) -> Vec<u8> {
        fn crc32(bytes: &[u8]) -> u32 {
            let mut crc = 0xffff_ffff_u32;
            for byte in bytes {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    let mask = 0_u32.wrapping_sub(crc & 1);
                    crc = (crc >> 1) ^ (0xedb8_8320 & mask);
                }
            }
            !crc
        }
        fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(data.len() + 12);
            let len = u32::try_from(data.len()).unwrap_or(0);
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&kind);
            out.extend_from_slice(data);
            let mut crc_input = kind.to_vec();
            crc_input.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
            out
        }

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        // 8-bit RGBA, no interlace: four bytes per pixel, which is what makes the arithmetic bite.
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend_from_slice(&chunk(*b"IHDR", &ihdr));
        out.extend_from_slice(&chunk(*b"IDAT", &[0x78, 0x9c, 0x03, 0x00]));
        out.extend_from_slice(&chunk(*b"IEND", &[]));
        out
    }

    #[test]
    fn a_tiny_file_declaring_an_enormous_image_is_refused_before_it_is_allocated() {
        // A 61-byte file declaring 30000x30000 RGBA must be refused by the header check. The
        // test asserts the check, not the 3.6 GB allocation.
        let bomb = png_bomb(30_000, 30_000);
        assert_eq!(
            bomb.len(),
            61,
            "the fixture is the small end of this attack"
        );

        let err = decode_image("bomb.png", &bomb).expect_err("must refuse");
        match err {
            MediaError::TooManyPixels { width, height, .. } => {
                assert_eq!((width, height), (30_000, 30_000));
            }
            other => panic!("expected TooManyPixels, got {other}"),
        }
    }

    #[test]
    fn the_pixel_cap_is_on_area_rather_than_on_either_side() {
        // A banner is wide and a poster is tall, and refusing either for its shape would reject
        // legitimate brand assets. 8000x2000 is 16 million pixels, inside the cap.
        assert!(matches!(
            decode_image("wide.png", &png_bomb(8_000, 2_000)),
            Err(MediaError::Undecodable { .. }),
            // Undecodable, not TooManyPixels: the header passes the cap and the truncated data
            // stream is then rejected by the decoder, which is the correct division of labour.
        ));
        assert!(matches!(
            decode_image("tall.png", &png_bomb(2_000, 8_000)),
            Err(MediaError::Undecodable { .. })
        ));
        // And just over the line is refused, so the cap is a real boundary rather than a number
        // no input reaches.
        assert!(matches!(
            decode_image("over.png", &png_bomb(4_096, 4_097)),
            Err(MediaError::TooManyPixels { .. })
        ));
        assert!(matches!(
            decode_image("at.png", &png_bomb(4_096, 4_096)),
            Err(MediaError::Undecodable { .. })
        ));
    }

    #[test]
    fn a_real_png_decodes_to_the_pixels_it_encoded() {
        let bytes = fixtures::png(3, 5, [10, 20, 30, 255]);
        let pixmap = decode_image("x", &bytes).expect("decode");
        assert_eq!((pixmap.width(), pixmap.height()), (3, 5));
        let px = pixmap.pixel(1, 1).expect("in range");
        assert_eq!(
            (px.red(), px.green(), px.blue(), px.alpha()),
            (10, 20, 30, 255)
        );
    }

    #[tokio::test]
    async fn a_directory_source_reads_the_hashed_name_and_refuses_traversal() {
        let dir =
            std::env::temp_dir().join(format!("looptake-render-{}", crate::sha256_hex(b"dm")));
        tokio::fs::create_dir_all(&dir).await.expect("temp dir");
        let media = DirectoryMedia::new(&dir);

        // The name is derived, so a source that tries to climb out of the root cannot: it hashes
        // to a 64-character hex name inside the root like every other source.
        let evil = "../../../../etc/passwd";
        let path = media.path_for(evil);
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()).map(str::len),
            Some(64)
        );

        let bytes = fixtures::png(2, 2, [9, 9, 9, 255]);
        tokio::fs::write(media.path_for("https://cdn.example/a.png"), &bytes)
            .await
            .expect("write fixture");
        let got = media
            .fetch("https://cdn.example/a.png")
            .await
            .expect("fetch");
        assert_eq!(got, bytes);
        assert!(matches!(
            media.fetch("https://cdn.example/missing.png").await,
            Err(MediaError::NotFound { .. })
        ));

        let capped = DirectoryMedia::new(&dir).with_limit(4);
        assert!(matches!(
            capped.fetch("https://cdn.example/a.png").await,
            Err(MediaError::TooLarge { .. })
        ));
        tokio::fs::remove_dir_all(&dir).await.ok();
    }
}
