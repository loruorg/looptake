//! The deck-to-video engine: layout, rasterisation, frame planning and encoding.
//!
//! Invariant: the same deck renders byte-identical frames on any machine, because renders are
//! cached under [`Deck::content_hash`]. Hence integer-only maths ([`num`], [`color`],
//! [`timeline`]), embedded fonts, a frozen grapheme table and a bit-exact ffmpeg mux.
//! [`encode::NullEncoder`] hashes frames without ffmpeg, for tests.

pub mod assets;
pub mod beats;
pub mod captions;
pub mod clip;
pub mod clip_tools;
pub mod color;
pub mod compose;
pub mod count;
pub mod dub;
pub mod encode;
pub mod fonts;
pub mod footage;
pub mod frames;
pub mod loudness;
pub mod mark;
pub mod num;
pub mod raster;
pub mod sequence;
pub mod sfx;
pub mod subtitles;
pub mod text;
pub mod thumbnail;
pub mod timeline;

use looptake_core::deck::Deck;

pub use assets::{DirectoryMedia, MediaCache, MediaError, MediaSource, MemoryMedia};
pub use captions::{CaptionCue, CaptionScript, CueLimits, CueLine, CueWord};
pub use clip::{
    ClipCaptionStyle, ClipError, ClipInfo, ClipTool, CutSpec, FakeClipTool, FfmpegClipTool,
    ass_captions,
};
pub use color::Rgba;
pub use compose::{ComposeError, Composition, Options as ComposeOptions, Theme};
pub use encode::{
    AudioInput, AudioKind, EncodeError, EncodeManifest, EncodeOptions, EncodedVideo, Encoder,
    FfmpegEncoder, FrameError, FrameSource, FrameSpec, NullEncoder,
};
pub use fonts::{FontError, FontSet};
pub use footage::{
    FakeFootage, FfmpegFootage, FootageDecoder, FootageError, FootageRequest, FootageStream,
    NO_FOOTAGE, NoFootage,
};
pub use mark::Mark;
pub use raster::{CaptionDesign, FrameRenderer, WatermarkDesign};
pub use text::{PxRect, TextLayout};
pub use timeline::{BoxState, FramePlan, FrameState, SlideLayer};

/// Why a render could not be produced.
///
/// A missing asset is not an error: the render goes on and records a warning.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// The deck does not satisfy its own invariants.
    #[error(transparent)]
    Deck(#[from] looptake_core::deck::DeckError),

    /// A typeface could not be loaded.
    #[error(transparent)]
    Font(#[from] FontError),

    /// The caption track is unusable.
    #[error(transparent)]
    Captions(#[from] looptake_core::speech::TimingError),

    /// The encoder failed.
    #[error(transparent)]
    Encode(#[from] EncodeError),

    /// A pixel buffer could not be allocated.
    #[error("could not allocate a {width}x{height} frame buffer")]
    Allocation {
        /// Frame width.
        width: u32,
        /// Frame height.
        height: u32,
    },

    /// The poster image could not be encoded.
    #[error("the poster frame could not be encoded: {reason}")]
    Poster {
        /// What the PNG encoder said.
        reason: String,
    },
}

/// Everything a render needs that is not the deck itself.
///
/// Fonts and media are borrowed: a worker holds one of each for its lifetime.
pub struct RenderAssets<'a> {
    /// The three faces.
    pub fonts: &'a FontSet,
    /// Where image bytes come from.
    pub media: &'a dyn MediaSource,
    /// Word-level timings for burned-in captions, when there are any.
    ///
    /// Captions enabled with no timings is a warning, not a failure; nothing is burned in.
    pub captions: Option<&'a CaptionScript>,
    /// The audio to mux, already downloaded to a local file.
    pub audio: Option<AudioInput>,
    /// Percentage of the deck's native resolution to render at. 100 for a delivery render.
    ///
    /// Below 100 is a preview, encoded with faster settings.
    pub scale_percent: u32,
    /// Caption typography.
    pub caption_design: CaptionDesign,
    /// Corner-mark typography and placement.
    pub watermark_design: WatermarkDesign,
    /// Decodes clip media. [`NO_FOOTAGE`] by default: clips draw nothing and are reported.
    pub footage: &'a dyn FootageDecoder,
    /// Draw the "Made with Looptake" mark on every frame: the team is on the Free plan.
    pub mark: bool,
}

impl std::fmt::Debug for RenderAssets<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderAssets")
            .field("fonts", &self.fonts)
            .field(
                "captions",
                &self.captions.map(CaptionScript::words).map(<[_]>::len),
            )
            .field("audio", &self.audio)
            .field("scale_percent", &self.scale_percent)
            .field("mark", &self.mark)
            .finish_non_exhaustive()
    }
}

impl<'a> RenderAssets<'a> {
    /// A full-resolution render with the house caption and watermark styling.
    #[must_use]
    pub fn new(fonts: &'a FontSet, media: &'a dyn MediaSource) -> Self {
        Self {
            fonts,
            media,
            captions: None,
            audio: None,
            scale_percent: 100,
            caption_design: CaptionDesign::house(),
            watermark_design: WatermarkDesign::house(),
            footage: &NO_FOOTAGE,
            mark: false,
        }
    }

    /// Draw the "Made with Looptake" mark, or not.
    #[must_use]
    pub const fn marked(mut self, mark: bool) -> Self {
        self.mark = mark;
        self
    }

    /// Draw clip media with frames from this decoder.
    #[must_use]
    pub fn with_footage(mut self, decoder: &'a dyn FootageDecoder) -> Self {
        self.footage = decoder;
        self
    }

    /// Burn in captions from this word-timing track.
    #[must_use]
    pub fn with_captions(mut self, script: &'a CaptionScript) -> Self {
        self.captions = Some(script);
        self
    }

    /// Mux this audio file.
    #[must_use]
    pub fn with_audio(mut self, audio: AudioInput) -> Self {
        self.audio = Some(audio);
        self
    }

    /// Render at a percentage of native resolution.
    #[must_use]
    pub fn at_scale(mut self, scale_percent: u32) -> Self {
        self.scale_percent = scale_percent.clamp(1, 100);
        self
    }

    /// The encode settings this render should use. See [`RenderAssets::scale_percent`].
    #[must_use]
    pub fn encode_options(&self, spec: FrameSpec, content_hash: &str) -> EncodeOptions {
        let options = EncodeOptions::new(spec, content_hash);
        if self.scale_percent < 100 {
            options.preview()
        } else {
            options
        }
    }
}

/// A poster image cut from the render.
pub struct Poster {
    /// PNG bytes.
    pub bytes: Vec<u8>,
    /// Always `image/png`.
    pub content_type: &'static str,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Which frame it was cut from.
    pub frame_index: u32,
    /// The instant of the video it shows, in milliseconds: the middle of its frame, so a platform
    /// that rounds a cover timestamp either way still lands on it.
    pub at_ms: u32,
}

impl std::fmt::Debug for Poster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Poster")
            .field("bytes", &self.bytes.len())
            .field("content_type", &self.content_type)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frame_index", &self.frame_index)
            .field("at_ms", &self.at_ms)
            .finish()
    }
}

/// The result of a render.
#[derive(Debug)]
pub struct RenderOutput {
    /// The encoded video, or the manifest from a [`NullEncoder`].
    pub video: EncodedVideo,
    /// The poster frame.
    pub poster: Poster,
    /// The deck's content hash: the cache key this output is stored under.
    pub content_hash: String,
    /// What was rendered.
    pub spec: FrameSpec,
    /// Everything that went wrong without being fatal, in a stable order.
    ///
    /// Order is stable so that retries compare equal.
    pub warnings: Vec<String>,
    /// Whether the frames carry the "Made with Looptake" mark.
    pub marked: bool,
}

impl RenderOutput {
    /// The name the files are stored under: the content hash, with `-marked` when the frames carry
    /// the mark, so a clean render of the same deck never shares a URL with a marked one.
    #[must_use]
    pub fn stem(&self) -> String {
        if self.marked {
            format!("{}-marked", self.content_hash)
        } else {
            self.content_hash.clone()
        }
    }
}

/// Render a deck to a video, a poster and a content hash.
///
/// # Errors
///
/// [`RenderError`]. The deck is validated first; after that only the encoder or a frame buffer
/// allocation can fail.
pub async fn render_deck(
    deck: &Deck,
    assets: &RenderAssets<'_>,
    encoder: &dyn Encoder,
) -> Result<RenderOutput, RenderError> {
    let plan = FramePlan::with_scale(deck, assets.scale_percent)?;
    let media = MediaCache::load(deck, assets.media).await;

    let mut warnings = media.warnings();
    let cues = match (deck.captions.enabled, assets.captions) {
        (true, Some(script)) if !script.is_empty() => script.cues(deck.captions.style),
        (true, _) => {
            warnings.push(
                "captions are enabled on this deck but no word timings were supplied; none were burned in"
                    .to_owned(),
            );
            Vec::new()
        }
        (false, _) => Vec::new(),
    };

    let mark = assets
        .mark
        .then(|| Mark::for_frame(assets.fonts, plan.width(), plan.height()))
        .flatten();
    let marked = mark.is_some();
    let renderer = FrameRenderer::with_design(
        deck,
        &plan,
        assets.fonts,
        &media,
        &cues,
        assets.caption_design.clone().for_captions(&deck.captions),
        assets.watermark_design.clone(),
    )
    .with_footage(assets.footage)
    .with_mark(mark);
    warnings.extend(renderer.overflowing_boxes());

    let spec = FrameSpec {
        width: plan.width(),
        height: plan.height(),
        fps: plan.fps(),
        frame_count: plan.frame_count(),
    };
    let content_hash = deck.content_hash();
    let cues = if deck.sfx {
        let words = assets.captions.map_or(&[][..], CaptionScript::words);
        sfx::cue_map(deck, words)
    } else {
        Vec::new()
    };
    let options = assets.encode_options(spec, &content_hash).with_sfx(cues);

    let mut frames = PlanFrames {
        renderer: &renderer,
        spec,
        next: 0,
    };
    let video = encoder
        .encode(&mut frames, assets.audio.as_ref(), &options)
        .await?;

    let (poster_bytes, poster_index) = renderer.poster_png()?;
    // After the frames: a clip's problem is found when its first frame is decoded.
    warnings.extend(renderer.footage_warnings());

    Ok(RenderOutput {
        video,
        poster: Poster {
            bytes: poster_bytes,
            content_type: "image/png",
            width: plan.width(),
            height: plan.height(),
            frame_index: poster_index,
            at_ms: frame_middle_ms(poster_index, plan.fps()),
        },
        content_hash,
        spec,
        warnings,
        marked,
    })
}

/// The middle of frame `index` at `fps`, in whole milliseconds.
fn frame_middle_ms(index: u32, fps: u32) -> u32 {
    let ms = (2 * u64::from(index) + 1) * 1_000 / (2 * u64::from(fps.max(1)));
    u32::try_from(ms).unwrap_or(u32::MAX)
}

/// The adapter between a [`FrameRenderer`] and an [`Encoder`].
///
/// Composes on demand, so peak memory is one frame however long the deck is.
struct PlanFrames<'a> {
    renderer: &'a FrameRenderer<'a>,
    spec: FrameSpec,
    next: u32,
}

impl FrameSource for PlanFrames<'_> {
    fn spec(&self) -> FrameSpec {
        self.spec
    }

    fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool, FrameError> {
        if self.next >= self.spec.frame_count {
            return Ok(false);
        }
        let index = self.next;
        self.renderer
            .render_rgba(index, out)
            .map_err(|err| FrameError {
                index,
                reason: err.to_string(),
            })?;
        self.next += 1;
        Ok(true)
    }
}

/// Lowercase hex, for a digest.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut acc, byte| {
            // Writing to a String cannot fail; ignore the result to stay panic-free.
            let _ = write!(acc, "{byte:02x}");
            acc
        })
}

/// SHA-256 as lowercase hex.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::fixtures;
    use looptake_core::deck::{
        Background, Captions, Enter, EnterKind, Fit, Media, Motion, Ratio, Rect, Slide, TextBox,
        TextStyle, Transition, TransitionKind, Watermark,
    };
    use looptake_core::speech::WordTiming;

    fn fonts() -> FontSet {
        FontSet::embedded().expect("embedded faces parse")
    }

    /// A deck exercising every part of the pipeline at once: a gradient background, an image, two
    /// slides with a crossfade, animated text, captions and a watermark.
    fn full_deck() -> Deck {
        Deck {
            version: looptake_core::deck::DECK_VERSION,
            ratio: Ratio::R9x16,
            duration_ms: 3_000,
            fps: 30,
            background: Background::Gradient {
                color: "#0a0a0c".to_owned(),
                color_to: "#141419".to_owned(),
                angle_deg: 180.0,
            },
            audio: looptake_core::deck::Audio::None,
            slides: vec![
                Slide {
                    start_ms: 0,
                    end_ms: 1_500,
                    media: Media::None,
                    boxes: vec![TextBox {
                        id: "hook".to_owned(),
                        text: "Marketing that ships while you build".to_owned(),
                        rect: Rect {
                            x: 0.08,
                            y: 0.18,
                            w: 0.78,
                            h: 0.34,
                        },
                        style: TextStyle::default(),
                        enter: Enter::new(EnterKind::Rise, 320),
                        exit: looptake_core::deck::Exit::default(),
                    }],
                    transition: Transition {
                        kind: TransitionKind::Fade,
                        dur_ms: 300,
                    },
                },
                Slide {
                    start_ms: 1_500,
                    end_ms: 3_000,
                    media: Media::Image {
                        src: "shot".to_owned(),
                        fit: Fit::Cover,
                        motion: Motion::None,
                    },
                    boxes: vec![TextBox {
                        id: "cta".to_owned(),
                        text: "looptake.com".to_owned(),
                        rect: Rect {
                            x: 0.08,
                            y: 0.55,
                            w: 0.78,
                            h: 0.16,
                        },
                        style: TextStyle {
                            size_pt: 44.0,
                            ..TextStyle::default()
                        },
                        enter: Enter::new(EnterKind::Typewriter, 600),
                        exit: looptake_core::deck::Exit::default(),
                    }],
                    transition: Transition::default(),
                },
            ],
            captions: Captions {
                enabled: true,
                ..Captions::default()
            },
            watermark: Watermark {
                enabled: true,
                text: "looptake.com".to_owned(),
                logo: None,
            },
            overlays: Vec::new(),
            sfx: false,
        }
    }

    fn media() -> MemoryMedia {
        MemoryMedia::new().with("shot", fixtures::png_halves(64, 64))
    }

    fn script() -> CaptionScript {
        CaptionScript::new(vec![
            WordTiming::new("marketing", 200, 700),
            WordTiming::new("that", 720, 900),
            WordTiming::new("ships.", 920, 1_400),
            WordTiming::new("every", 1_800, 2_100),
            WordTiming::new("single", 2_120, 2_400),
            WordTiming::new("day.", 2_420, 2_800),
        ])
        .expect("monotonic timings")
    }

    /// Preview scale keeps memory low; determinism does not depend on resolution.
    fn assets<'a>(
        fonts: &'a FontSet,
        media: &'a MemoryMedia,
        script: &'a CaptionScript,
    ) -> RenderAssets<'a> {
        RenderAssets::new(fonts, media)
            .with_captions(script)
            .at_scale(15)
    }

    fn brand_kit() -> looptake_core::BrandKit {
        use looptake_core::{CaptionKit, CaptionPlacement, OutroKit};
        looptake_core::BrandKit {
            logo: Some("logo".to_owned()),
            primary_color: Some("#ff0066".to_owned()),
            secondary_color: Some("#1a1a1a".to_owned()),
            text_color: Some("#ffffff".to_owned()),
            font: looptake_core::FontFamily::Body,
            captions: CaptionKit {
                preset: looptake_core::CaptionStyle::Karaoke,
                fill: Some("#fff4cc".to_owned()),
                stroke: Some("#101010".to_owned()),
                highlight: Some("#ff0066".to_owned()),
                placement: CaptionPlacement::Middle,
            },
            voice_id: Some("narrator-1".to_owned()),
            outro: Some(OutroKit {
                text: "Follow @acme".to_owned(),
                logo: true,
            }),
            watermark: true,
            watermark_text: "acme".to_owned(),
        }
    }

    #[test]
    fn a_brand_kit_is_applied_to_the_render_plan() {
        let mut deck = full_deck();
        brand_kit().apply(&mut deck);
        let plan = FramePlan::new(&deck).expect("the branded deck is valid");
        let design = CaptionDesign::house().for_captions(&deck.captions);
        let outro = plan.frame_with_boxes(&deck, plan.frame_count() - 1);

        insta::assert_json_snapshot!(
            "brand_kit_plan",
            serde_json::json!({
                "durationMs": deck.duration_ms,
                "frameCount": plan.frame_count(),
                "captions": deck.captions,
                "captionDesign": { "base": design.base, "active": design.active },
                "watermark": deck.watermark,
                "overlays": deck.overlays,
                "outroSlide": deck.slides.last(),
                "outroFrame": outro,
                "sources": crate::assets::referenced_sources(&deck),
            })
        );
    }

    #[tokio::test]
    async fn the_brand_logo_is_drawn_on_the_outro_and_as_the_watermark() {
        let mut deck = full_deck();
        brand_kit().apply(&mut deck);
        let media = media().with("logo", fixtures::png(32, 32, [255, 0, 0, 255]));
        let cache = MediaCache::load(&deck, &media).await;
        let plan = FramePlan::with_scale(&deck, 25).expect("valid");
        let faces = fonts();
        let renderer = FrameRenderer::with_design(
            &deck,
            &plan,
            &faces,
            &cache,
            &[],
            CaptionDesign::house().for_captions(&deck.captions),
            WatermarkDesign::house(),
        );
        let frame = renderer
            .render(plan.frame_count() - 1)
            .expect("the last frame renders");
        let red = |x: f64, y: f64| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let px = frame
                .pixel(
                    (x * f64::from(frame.width())) as u32,
                    (y * f64::from(frame.height())) as u32,
                )
                .expect("inside the frame");
            px.red() > 180 && px.green() < 90 && px.blue() < 90
        };
        assert!(red(0.5, 0.4), "the outro logo is missing");
        // The mark is left-aligned in its rect, which starts at x 0.06 and is 0.05 tall.
        assert!(red(0.065, 0.06), "the watermark logo is missing");
        assert!(!red(0.4, 0.06), "the watermark logo is not left-aligned");
    }

    #[tokio::test]
    async fn rendering_the_same_deck_twice_produces_identical_frames() {
        // Core property: two independent renders of one deck give identical frames, because the
        // render cache is content-addressed and never invalidated.
        let (fonts_a, media_a, script_a) = (fonts(), media(), script());
        // A second FontSet and a second media source, so nothing can be carried over in a cache.
        let (fonts_b, media_b, script_b) = (fonts(), media(), script());
        let deck = full_deck();
        let encoder = NullEncoder::new();

        let first = render_deck(&deck, &assets(&fonts_a, &media_a, &script_a), &encoder)
            .await
            .expect("first render");
        let second = render_deck(&deck, &assets(&fonts_b, &media_b, &script_b), &encoder)
            .await
            .expect("second render");

        let a = first
            .video
            .manifest
            .as_ref()
            .expect("null encoder reports a manifest");
        let b = second
            .video
            .manifest
            .as_ref()
            .expect("null encoder reports a manifest");
        assert_eq!(
            a.frames_sha256, b.frames_sha256,
            "the frame sequence differed"
        );
        assert_eq!(a.frame_hashes, b.frame_hashes);
        assert_eq!(a.frame_hashes.len(), first.spec.frame_count as usize);
        assert_eq!(
            first.poster.bytes, second.poster.bytes,
            "the poster differed"
        );
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.content_hash, deck.content_hash());
    }

    #[tokio::test]
    async fn a_marked_render_carries_the_mark_on_every_frame_and_the_poster() {
        let (fonts, media, script) = (fonts(), media(), script());
        let deck = full_deck();
        let encoder = NullEncoder::new();
        let plain = render_deck(&deck, &assets(&fonts, &media, &script), &encoder)
            .await
            .expect("render");
        let marked = render_deck(
            &deck,
            &assets(&fonts, &media, &script).marked(true),
            &encoder,
        )
        .await
        .expect("render");

        let hashes = |output: &RenderOutput| {
            output
                .video
                .manifest
                .as_ref()
                .expect("manifest")
                .frame_hashes
                .clone()
        };
        let (a, b) = (hashes(&plain), hashes(&marked));
        assert!(a.iter().zip(&b).all(|(plain, marked)| plain != marked));
        assert_ne!(plain.poster.bytes, marked.poster.bytes);
        assert_eq!(plain.content_hash, marked.content_hash);
        assert_eq!(marked.stem(), format!("{}-marked", plain.stem()));
    }

    #[tokio::test]
    async fn changing_one_word_changes_exactly_the_frames_that_show_it() {
        // An edit must change the output, or the cache serves a stale video.
        let (fonts, media, script) = (fonts(), media(), script());
        let deck = full_deck();
        let mut edited = full_deck();
        edited.slides[0].boxes[0].text = "Marketing that ships while you sleep".to_owned();

        let assets = assets(&fonts, &media, &script);
        let encoder = NullEncoder::new();
        let before = render_deck(&deck, &assets, &encoder).await.expect("render");
        let after = render_deck(&edited, &assets, &encoder)
            .await
            .expect("render");

        let a = before
            .video
            .manifest
            .as_ref()
            .expect("manifest")
            .frame_hashes
            .clone();
        let b = after
            .video
            .manifest
            .as_ref()
            .expect("manifest")
            .frame_hashes
            .clone();
        assert_ne!(a, b);
        assert_ne!(before.content_hash, after.content_hash);

        // Frames after the second slide has fully taken over show none of slide one's text.
        let tail_a = &a[a.len() - 5..];
        let tail_b = &b[b.len() - 5..];
        assert_eq!(
            tail_a, tail_b,
            "an edit to slide one must not change slide two's frames"
        );
    }

    #[tokio::test]
    async fn a_render_produces_a_poster_and_a_manifest_that_describe_the_same_video() {
        let (fonts, media, script) = (fonts(), media(), script());
        let deck = full_deck();
        let out = render_deck(&deck, &assets(&fonts, &media, &script), &NullEncoder::new())
            .await
            .expect("render");

        assert_eq!(out.spec.frame_count, 90);
        assert_eq!(out.spec.fps, 30);
        assert_eq!(out.video.duration_ms, 3_000);
        assert_eq!(out.poster.content_type, "image/png");
        assert_eq!(
            (out.poster.width, out.poster.height),
            (out.spec.width, out.spec.height)
        );
        // Frame 9 of 90 at 30 fps spans 300..333 ms; the cover asks for its middle.
        assert_eq!((out.poster.frame_index, out.poster.at_ms), (9, 316));
        let decoded =
            tiny_skia::Pixmap::decode_png(&out.poster.bytes).expect("the poster must be a png");
        assert_eq!(decoded.width(), out.spec.width);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[tokio::test]
    async fn a_missing_asset_is_a_warning_and_the_video_is_still_produced() {
        let (fonts, script) = (fonts(), script());
        let empty = MemoryMedia::new();
        let deck = full_deck();
        let out = render_deck(
            &deck,
            &RenderAssets::new(&fonts, &empty)
                .with_captions(&script)
                .at_scale(15),
            &NullEncoder::new(),
        )
        .await
        .expect("a missing image must not fail the render");
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("shot"));
        assert!(!out.video.bytes.is_empty());
    }

    #[tokio::test]
    async fn captions_enabled_without_timings_is_reported_rather_than_faked() {
        let (fonts, media) = (fonts(), media());
        let deck = full_deck();
        let out = render_deck(
            &deck,
            &RenderAssets::new(&fonts, &media).at_scale(15),
            &NullEncoder::new(),
        )
        .await
        .expect("render");
        assert!(
            out.warnings.iter().any(|w| w.contains("no word timings")),
            "{:?}",
            out.warnings
        );
    }

    #[tokio::test]
    async fn an_invalid_deck_costs_nothing_because_it_never_reaches_the_rasteriser() {
        let (fonts, media) = (fonts(), media());
        let mut deck = full_deck();
        deck.fps = 1;
        let err = render_deck(
            &deck,
            &RenderAssets::new(&fonts, &media),
            &NullEncoder::new(),
        )
        .await
        .expect_err("must refuse");
        assert!(matches!(err, RenderError::Deck(_)), "{err}");
    }

    #[tokio::test]
    async fn a_preview_scale_renders_smaller_and_encodes_cheaper() {
        let (fonts, media, script) = (fonts(), media(), script());
        let deck = full_deck();
        let preview = render_deck(&deck, &assets(&fonts, &media, &script), &NullEncoder::new())
            .await
            .expect("render");
        assert!(preview.spec.width < 1080);
        assert_eq!(
            preview.spec.width % 2,
            0,
            "4:2:0 cannot encode an odd width"
        );
        assert!(
            preview
                .video
                .argv
                .windows(2)
                .any(|w| w[0] == "-preset" && w[1] == "veryfast"),
            "a preview must not be encoded at delivery settings: {:?}",
            preview.video.argv
        );
        // The content hash is the deck's, not the render's: the same deck previewed and delivered
        // is one piece of content at two resolutions.
        assert_eq!(preview.content_hash, deck.content_hash());
    }

    #[tokio::test]
    async fn audio_reaches_the_encoder_with_its_gain() {
        let (fonts, media, script) = (fonts(), media(), script());
        let deck = full_deck();
        let assets = assets(&fonts, &media, &script)
            .with_audio(AudioInput::new("/var/tmp/vo.m4a", AudioKind::Tts).with_gain_db(-6.0));
        let out = render_deck(&deck, &assets, &NullEncoder::new())
            .await
            .expect("render");
        let manifest = out.video.manifest.as_ref().expect("manifest");
        assert_eq!(
            manifest.audio.as_ref().map(|a| a.path.as_str()),
            Some("/var/tmp/vo.m4a")
        );
        assert!(
            out.video.argv.contains(
                &"loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000,volume=-6.0dB,\
              alimiter=limit=0.891:level=false,apad"
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn sound_effects_follow_the_deck_and_the_narration() {
        let (fonts, media, script) = (fonts(), media(), script());
        let voice = AudioInput::new("/var/tmp/vo.m4a", AudioKind::Tts);
        let assets = assets(&fonts, &media, &script).with_audio(voice);
        let render = |deck: Deck| {
            let assets = &assets;
            async move {
                render_deck(&deck, assets, &NullEncoder::new())
                    .await
                    .expect("render")
            }
        };

        // Off, the deck encodes as it did before sound effects existed.
        let off = render(full_deck()).await;
        let manifest = off.video.manifest.as_ref().expect("manifest");
        assert!(manifest.sfx.is_empty());
        assert!(!off.video.argv.contains(&"-filter_complex".to_owned()));

        // On: the hook on the first frame is an impact, the second slide a whoosh. Its box types
        // in with the slide, which the whoosh already marks.
        let mut deck = full_deck();
        deck.sfx = true;
        let on = render(deck).await;
        let manifest = on.video.manifest.as_ref().expect("manifest");
        assert_eq!(
            manifest.sfx,
            vec![
                sfx::Cue {
                    at_ms: 0,
                    sound: sfx::Sound::Impact
                },
                sfx::Cue {
                    at_ms: 1_500,
                    sound: sfx::Sound::Whoosh
                }
            ]
        );
        assert!(on.video.argv.contains(&"-filter_complex".to_owned()));
        assert_eq!(
            on.video.manifest.as_ref().map(|m| &m.frames_sha256),
            off.video.manifest.as_ref().map(|m| &m.frames_sha256),
            "sound effects change the sound, not a pixel"
        );
        assert_ne!(
            on.content_hash, off.content_hash,
            "and they are a different render"
        );
    }

    #[test]
    fn the_hex_helper_matches_the_known_sha256_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(hex(&[0x00, 0x0f, 0xff]), "000fff");
    }
}
