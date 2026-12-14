//! The deck: a deterministic, editable description of a video.
//!
//! JSON, versioned, and hashed to a stable content id. The same deck must render byte-identical
//! frames on any machine, so output is cacheable by hash. Geometry is normalised to the frame
//! (`0.0..=1.0`), so preview and final render share one layout. Floats are `f64`: `f32` rounding
//! can differ across machines at `.5` pixel boundaries and change the frame hash.

use std::collections::BTreeSet;

use crate::idempotency::{canonical_json, sha256_hex};

/// The deck schema version this build understands. An unknown version is refused so a newer deck
/// fails loudly on an old worker instead of silently dropping fields.
pub const DECK_VERSION: u32 = 1;

/// Lowest frame rate a deck may declare. Below 24, motion reads as stepping.
pub const MIN_FPS: u32 = 24;

/// Highest frame rate a deck may declare. The platforms do not keep frames above 60.
pub const MAX_FPS: u32 = 60;

/// The longest a deck may run, in milliseconds.
///
/// Ten minutes is TikTok's ceiling. Longer decks are rejected before the render is paid for.
pub const MAX_DECK_DURATION_MS: u32 = 10 * 60 * 1_000;

/// How far outside `0.0..=1.0` a normalised coordinate may stray before it is an error.
///
/// `0.08 + 0.92` is `1.0000000000000002` in binary, so a strict `<= 1.0` would reject a centred
/// box. One part in a million is far below a pixel.
pub const RECT_TOLERANCE: f64 = 1e-6;

/// The frame shape a deck is composed for.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
    strum::EnumIter,
)]
pub enum Ratio {
    /// Vertical. The default, because short-form video is watched full-screen on a phone.
    #[default]
    #[serde(rename = "9:16")]
    R9x16,
    /// Square.
    #[serde(rename = "1:1")]
    R1x1,
    /// Landscape.
    #[serde(rename = "16:9")]
    R16x9,
}

impl Ratio {
    /// Every ratio.
    pub const ALL: [Self; 3] = [Self::R9x16, Self::R1x1, Self::R16x9];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::R9x16 => "9:16",
            Self::R1x1 => "1:1",
            Self::R16x9 => "16:9",
        }
    }

    /// Render dimensions at 1080-class resolution, as `(width, height)`: 1080 on the short edge.
    /// Higher does not survive the platforms' re-encode.
    #[must_use]
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::R9x16 => (1080, 1920),
            Self::R1x1 => (1080, 1080),
            Self::R16x9 => (1920, 1080),
        }
    }
}

impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the three supported ratios.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a supported aspect ratio")]
pub struct UnknownRatio(pub String);

impl std::str::FromStr for Ratio {
    type Err = UnknownRatio;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|ratio| ratio.as_str() == s)
            .ok_or_else(|| UnknownRatio(s.chars().take(32).collect()))
    }
}

/// What fills the frame behind everything else.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Background {
    /// A flat colour.
    Color {
        /// Hex, `#rgb`, `#rrggbb` or `#rrggbbaa`.
        color: String,
    },
    /// A still image, cover-fitted.
    Image {
        /// Asset URL.
        src: String,
        /// How it moves across the deck.
        #[serde(default, skip_serializing_if = "Motion::is_none")]
        motion: Motion,
    },
    /// A video clip, cover-fitted and looped to the deck duration: one deck-long take does not
    /// exist, and a loop of the clip reads as ambient footage.
    Clip {
        /// Asset URL.
        src: String,
        /// Where in the clip playback starts, and where each loop starts again. Left out of the
        /// JSON when zero, so a deck written before trims existed keeps its content hash.
        #[serde(default, skip_serializing_if = "is_zero")]
        trim_ms: u32,
    },
    /// A linear gradient. `color` is the start stop and `colorTo` the end stop.
    Gradient {
        /// Start stop.
        color: String,
        /// End stop.
        color_to: String,
        /// Direction in degrees, clockwise from "up".
        #[serde(default = "default_gradient_angle")]
        angle_deg: f64,
    },
}

/// Top to bottom, which is the direction every dark-mode gradient in the design system runs.
fn default_gradient_angle() -> f64 {
    180.0
}

impl Default for Background {
    /// The brand ground colour. A delivered MP4 has no alpha, so the default cannot be transparent.
    fn default() -> Self {
        Self::Color {
            color: GROUND_COLOR.to_owned(),
        }
    }
}

/// The brand ground colour, used as the default deck background.
pub const GROUND_COLOR: &str = "#0a0a0c";

/// The soundtrack.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Audio {
    /// Silent. Still a deliberate choice: most short-form is watched with sound on.
    #[default]
    None,
    /// A music or effects track.
    Track {
        /// Asset URL.
        src: String,
        /// Gain in decibels, relative to the source. Negative ducks it under narration.
        #[serde(default)]
        gain_db: f64,
    },
    /// Synthesised narration.
    Tts {
        /// Rendered speech URL.
        src: String,
        /// Gain in decibels.
        #[serde(default)]
        gain_db: f64,
    },
}

/// How media is scaled into its frame.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Fill the frame, cropping the overflow. The default: letterboxing reads as a repost.
    #[default]
    Cover,
    /// Fit inside the frame, leaving the background visible.
    Contain,
}

/// How a still moves while it is on screen.
///
/// Left out of the JSON when `none`, so a deck written before motion existed keeps its content
/// hash and renders as it always did.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum Motion {
    /// Held as is.
    #[default]
    None,
    /// A slow push-in about the centre: from full size to 6% larger across the time it is on
    /// screen. A held still reads as a frozen frame; a slow move reads as footage.
    PushIn,
}

impl Motion {
    /// Whether this is the default, which the JSON leaves out.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// The media on a single slide.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Media {
    /// Nothing above the deck background.
    #[default]
    None,
    /// A still.
    Image {
        /// Asset URL.
        src: String,
        /// Scaling behaviour.
        #[serde(default)]
        fit: Fit,
        /// How it moves across its slide.
        #[serde(default, skip_serializing_if = "Motion::is_none")]
        motion: Motion,
    },
    /// A clip, played from `trimMs` when its slide starts. A slide that outlasts the clip holds
    /// its last frame: a loop jumps back in time mid-sentence, and a held frame reads as a pause.
    Clip {
        /// Asset URL.
        src: String,
        /// Scaling behaviour.
        #[serde(default)]
        fit: Fit,
        /// Where in the clip playback starts. Generated footage often opens on still frames, and
        /// a clip split across two slides continues on the second from where the first left off.
        /// Left out of the JSON when zero, so a deck written before trims existed keeps its hash.
        #[serde(default, skip_serializing_if = "is_zero")]
        trim_ms: u32,
        /// How much of the deck's ground colour is laid over the footage, in percent, so the text
        /// on it stays readable. Zero (the default, left out of the JSON) shows it as shot.
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        scrim: u8,
    },
}

/// The most a scrim may cover footage, in percent: at 100 the clip would not show at all.
pub const MAX_SCRIM: u8 = 90;

/// A normalised rectangle: `0.0` is the left/top edge of the frame, `1.0` the right/bottom.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// A rect inset by `margin` on every side.
    #[must_use]
    pub fn inset(margin: f64) -> Self {
        Self {
            x: margin,
            y: margin,
            w: 1.0 - margin * 2.0,
            h: 1.0 - margin * 2.0,
        }
    }

    /// Pixel coordinates in a frame of `(width, height)`, as `(x, y, w, h)`.
    ///
    /// Rounded, not truncated: truncation biases every box up and left.
    #[must_use]
    pub fn to_pixels(self, width: u32, height: u32) -> (f64, f64, f64, f64) {
        let (w, h) = (f64::from(width), f64::from(height));
        (
            (self.x * w).round(),
            (self.y * h).round(),
            (self.w * w).round(),
            (self.h * h).round(),
        )
    }

    /// Whether every coordinate is finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.w.is_finite() && self.h.is_finite()
    }

    /// Whether the rect has positive area and lies inside the frame, within [`RECT_TOLERANCE`].
    #[must_use]
    pub fn is_inside_frame(self) -> bool {
        self.is_finite()
            && self.w > 0.0
            && self.h > 0.0
            && self.x >= -RECT_TOLERANCE
            && self.y >= -RECT_TOLERANCE
            && self.x + self.w <= 1.0 + RECT_TOLERANCE
            && self.y + self.h <= 1.0 + RECT_TOLERANCE
    }
}

/// Which typeface a box uses. Concrete font files are the render crate's business; a deck names a
/// role so the same deck can be re-rendered after a rebrand.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum FontFamily {
    /// The tight geometric face used for headlines.
    #[default]
    Display,
    /// The neutral grotesque used for running text.
    Body,
    /// Mono, for code and numbers.
    Mono,
}

/// Horizontal alignment inside a box.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    /// Ragged right.
    Left,
    /// Centred. The default: a hook that is centred survives being cropped by a platform's UI
    /// overlay, and a left-aligned one does not.
    #[default]
    Center,
    /// Ragged left.
    Right,
}

/// A case transform applied at render time rather than baked into the text.
///
/// Kept separate so the editable caption and the derived `post_caption` stay in normal case.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TextTransform {
    /// As typed.
    #[default]
    None,
    /// Upper case.
    Upper,
}

/// A drop shadow behind a text box.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shadow {
    /// Horizontal offset in pixels at render resolution.
    pub dx: f64,
    /// Vertical offset in pixels at render resolution.
    pub dy: f64,
    /// Blur radius in pixels.
    pub blur: f64,
    /// Shadow colour, usually with alpha.
    pub color: String,
}

/// Everything about how a text box looks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    /// Typeface role.
    pub font: FontFamily,
    /// Type size in points at render resolution.
    pub size_pt: f64,
    /// Weight, 100..=900.
    pub weight: u16,
    /// Line height as a multiple of the type size.
    pub line_height: f64,
    /// Horizontal alignment.
    pub align: Align,
    /// Fill colour.
    pub color: String,
    /// Outline colour, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    /// Outline width in pixels.
    #[serde(default)]
    pub stroke_width: f64,
    /// Plate colour behind the text, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Padding inside the plate, in pixels.
    #[serde(default)]
    pub pad_px: f64,
    /// Corner radius of the plate, in pixels.
    #[serde(default)]
    pub radius_px: f64,
    /// Case transform.
    #[serde(default)]
    pub transform: TextTransform,
    /// Drop shadow, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
}

impl Default for TextStyle {
    /// The house hook style: large, heavy, centred, white on the ground colour with a hairline
    /// stroke so it stays readable over any clip.
    fn default() -> Self {
        Self {
            font: FontFamily::Display,
            size_pt: 64.0,
            weight: 800,
            line_height: 1.05,
            align: Align::Center,
            color: "#ffffff".to_owned(),
            stroke: Some("#000000".to_owned()),
            stroke_width: 3.0,
            background: None,
            pad_px: 0.0,
            radius_px: 0.0,
            transform: TextTransform::None,
            shadow: None,
        }
    }
}

/// How a box arrives.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum EnterKind {
    /// Already there.
    #[default]
    None,
    /// Opacity ramp.
    Fade,
    /// Slides up while fading in.
    Rise,
    /// Overshoots its scale and settles.
    Pop,
    /// Characters appear one at a time.
    Typewriter,
    /// The first number in the text counts up from zero to its value, easing out, with its
    /// prefix, suffix, decimals and separators kept. Text with no number arrives as `none`.
    Count,
    /// Fully opaque from its first frame and scaling down into place. For the box that has to be
    /// readable on frame 0, which is the thumbnail and what a muted autoplay shows first.
    Settle,
}

/// How a box leaves.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ExitKind {
    /// Cuts with the slide.
    #[default]
    None,
    /// Opacity ramp.
    Fade,
}

/// Entrance animation.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enter {
    /// Which animation.
    pub kind: EnterKind,
    /// How long it takes.
    pub dur_ms: u32,
    /// How long after its slide starts the box waits, hidden, before it enters.
    ///
    /// Lets a box land on the word that names it rather than on the slide edge. Left out of the
    /// JSON when zero, so a deck written before delays existed keeps its content hash. A delay at
    /// or past the slide's end means the box is never drawn.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at_ms: u32,
}

impl Enter {
    /// An entrance that starts with its slide.
    #[must_use]
    pub const fn new(kind: EnterKind, dur_ms: u32) -> Self {
        Self {
            kind,
            dur_ms,
            at_ms: 0,
        }
    }

    /// The same entrance, starting `at_ms` into its slide.
    #[must_use]
    pub const fn at(self, at_ms: u32) -> Self {
        Self { at_ms, ..self }
    }
}

impl Default for Enter {
    fn default() -> Self {
        Self::new(EnterKind::None, 240)
    }
}

/// Whether a delay is the default, which the JSON leaves out.
#[allow(clippy::trivially_copy_pass_by_ref)] // `skip_serializing_if` passes a reference.
const fn is_zero(ms: &u32) -> bool {
    *ms == 0
}

/// Whether a percentage is the default, which the JSON leaves out.
#[allow(clippy::trivially_copy_pass_by_ref)] // `skip_serializing_if` passes a reference.
const fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

/// Exit animation.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exit {
    /// Which animation.
    pub kind: ExitKind,
    /// How long it takes.
    pub dur_ms: u32,
}

impl Default for Exit {
    fn default() -> Self {
        Self {
            kind: ExitKind::None,
            dur_ms: 160,
        }
    }
}

/// How one slide becomes the next.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TransitionKind {
    /// Hard cut. The default, and usually right: a cut holds attention and a dissolve spends it.
    #[default]
    Cut,
    /// Cross dissolve.
    Fade,
    /// Push.
    Slide,
}

/// Transition out of a slide.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    /// Which transition.
    pub kind: TransitionKind,
    /// How long it takes. Ignored for `cut`.
    pub dur_ms: u32,
}

impl Default for Transition {
    fn default() -> Self {
        Self {
            kind: TransitionKind::Cut,
            dur_ms: 200,
        }
    }
}

/// One block of text on a slide.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextBox {
    /// Stable identifier, unique within its slide.
    ///
    /// The editor and A/B variant generation (which replaces the box `hook`) address boxes by id.
    pub id: String,
    /// The text.
    pub text: String,
    /// Where it sits, normalised to the frame.
    pub rect: Rect,
    /// How it looks.
    pub style: TextStyle,
    /// How it arrives.
    #[serde(default)]
    pub enter: Enter,
    /// How it leaves.
    #[serde(default)]
    pub exit: Exit,
}

/// One segment of the deck's timeline.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    /// Start, in milliseconds from the beginning of the deck.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
    /// Media behind the text.
    #[serde(default)]
    pub media: Media,
    /// Text boxes, painted in order.
    #[serde(default)]
    pub boxes: Vec<TextBox>,
    /// Transition into the following slide.
    #[serde(default)]
    pub transition: Transition,
}

impl Slide {
    /// Duration in milliseconds.
    #[must_use]
    pub const fn duration_ms(&self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

/// Burned-in captions.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Captions {
    /// Whether to burn them in.
    pub enabled: bool,
    /// Which caption treatment.
    pub style: CaptionStyle,
    /// Vertical position of the caption baseline, normalised.
    pub position: f64,
    /// Text colour. `None` keeps the house look. The optional fields are skipped when empty so
    /// existing decks keep their hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    /// Outline colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    /// The spoken word's colour in karaoke captions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    /// Typeface role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontFamily>,
}

impl Default for Captions {
    /// On, and low enough to clear the platform UI. Most short-form is watched muted first, so
    /// captions off is a decision, not a default.
    fn default() -> Self {
        Self {
            enabled: true,
            style: CaptionStyle::Karaoke,
            position: 0.78,
            fill: None,
            stroke: None,
            highlight: None,
            font: None,
        }
    }
}

/// How captions are drawn.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum CaptionStyle {
    /// Word-by-word highlight, timed to the audio.
    #[default]
    Karaoke,
    /// A whole phrase at a time.
    Block,
}

/// The corner mark.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watermark {
    /// Whether to draw it.
    pub enabled: bool,
    /// What it says.
    pub text: String,
    /// A logo drawn instead of the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
}

/// An image placed in a rect for part of the timeline, such as an outro logo.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overlay {
    /// The image.
    pub src: String,
    /// Where it sits, normalised. The image is fitted inside.
    pub rect: Rect,
    /// Start, in milliseconds.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
}

impl Default for Watermark {
    /// Off: a watermark on a customer's post is their decision.
    fn default() -> Self {
        Self {
            enabled: false,
            text: "looptake.com".to_owned(),
            logo: None,
        }
    }
}

/// A complete render blueprint.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deck {
    /// Schema version. See [`DECK_VERSION`].
    pub version: u32,
    /// Frame shape.
    pub ratio: Ratio,
    /// Total length in milliseconds.
    pub duration_ms: u32,
    /// Frames per second.
    pub fps: u32,
    /// What is behind everything.
    #[serde(default)]
    pub background: Background,
    /// The soundtrack.
    #[serde(default)]
    pub audio: Audio,
    /// The timeline. Must be contiguous and cover `0..duration_ms`.
    pub slides: Vec<Slide>,
    /// Burned-in captions.
    #[serde(default)]
    pub captions: Captions,
    /// The corner mark.
    #[serde(default)]
    pub watermark: Watermark,
    /// Images over the slides, under the captions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
    /// Sound effects on the animation hits, mixed under the voice: a whoosh on each new slide, a
    /// pop when a key box lands, a tick on a staged reveal, a ding on the call to action.
    ///
    /// Off unless set, and left out of the JSON when off, so a deck written before sound effects
    /// existed keeps its content hash and renders as it did.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sfx: bool,
}

/// Whether a switch is off, which the JSON leaves out.
#[allow(clippy::trivially_copy_pass_by_ref)] // `skip_serializing_if` passes a reference.
const fn is_false(on: &bool) -> bool {
    !*on
}

impl Deck {
    /// A valid single-slide deck, for callers that build a composition up field by field.
    ///
    /// Returns something [`Deck::validate`] accepts.
    #[must_use]
    pub fn new(ratio: Ratio, duration_ms: u32, fps: u32) -> Self {
        Self {
            version: DECK_VERSION,
            ratio,
            duration_ms,
            fps,
            background: Background::default(),
            audio: Audio::default(),
            slides: vec![Slide {
                start_ms: 0,
                end_ms: duration_ms,
                media: Media::default(),
                boxes: Vec::new(),
                transition: Transition::default(),
            }],
            captions: Captions::default(),
            watermark: Watermark::default(),
            overlays: Vec::new(),
            sfx: false,
        }
    }

    /// A stable content id: lowercase hex SHA-256 over the canonical JSON encoding.
    ///
    /// Canonical means sorted keys and no insignificant whitespace, so key order (which
    /// `preserve_order` keeps through JSONB and client round-trips) does not change the hash. This
    /// is the render cache key, so it must also be collision-resistant.
    #[must_use]
    pub fn content_hash(&self) -> String {
        let canonical = match serde_json::to_value(self) {
            Ok(value) => canonical_json(&value),
            // Unreachable for this closed type. The fallback still derives from the deck's contents,
            // since a constant would make every deck collide.
            Err(_) => format!("deck-serialise-failed:{self:?}"),
        };
        sha256_hex(canonical.as_bytes())
    }

    /// Total frames the renderer will emit.
    ///
    /// Computed in `u64` and narrowed once: `duration_ms * fps` in `u32` overflows at about 71
    /// seconds of 60 fps, and overflow checks are on in release.
    #[must_use]
    pub fn frame_count(&self) -> u32 {
        let frames = u64::from(self.duration_ms) * u64::from(self.fps) / 1_000;
        u32::try_from(frames).unwrap_or(u32::MAX)
    }

    /// The slide covering `ms`, if any.
    #[must_use]
    pub fn slide_at_ms(&self, ms: u32) -> Option<&Slide> {
        self.slides
            .iter()
            .find(|slide| slide.start_ms <= ms && ms < slide.end_ms)
    }

    /// Check every invariant the renderer relies on.
    ///
    /// The gate between a customer-supplied deck and paid work. Anything it lets through, the
    /// renderer would have to guess at, and guesses can differ between workers.
    ///
    /// # Errors
    ///
    /// The first violation found, in a fixed order so the same bad deck always reports the same
    /// problem.
    pub fn validate(&self) -> Result<(), DeckError> {
        if self.version != DECK_VERSION {
            return Err(DeckError::UnsupportedVersion {
                found: self.version,
                supported: DECK_VERSION,
            });
        }
        if self.duration_ms == 0 {
            return Err(DeckError::ZeroDuration);
        }
        if self.duration_ms > MAX_DECK_DURATION_MS {
            return Err(DeckError::DurationTooLong {
                found_ms: self.duration_ms,
                max_ms: MAX_DECK_DURATION_MS,
            });
        }
        if !(MIN_FPS..=MAX_FPS).contains(&self.fps) {
            return Err(DeckError::FpsOutOfRange {
                found: self.fps,
                min: MIN_FPS,
                max: MAX_FPS,
            });
        }

        self.validate_background()?;
        self.validate_audio()?;

        let Some(first) = self.slides.first() else {
            return Err(DeckError::NoSlides);
        };
        if first.start_ms != 0 {
            return Err(DeckError::CoverageGapAtStart {
                first_start_ms: first.start_ms,
            });
        }

        let mut previous: Option<&Slide> = None;
        for (index, slide) in self.slides.iter().enumerate() {
            if slide.start_ms >= slide.end_ms {
                return Err(DeckError::EmptySlide {
                    index,
                    start_ms: slide.start_ms,
                    end_ms: slide.end_ms,
                });
            }
            if slide.end_ms > self.duration_ms {
                return Err(DeckError::SlideOutsideDeck {
                    index,
                    end_ms: slide.end_ms,
                    duration_ms: self.duration_ms,
                });
            }
            if let Some(prev) = previous {
                if slide.start_ms < prev.start_ms {
                    return Err(DeckError::SlidesOutOfOrder {
                        index,
                        previous_start_ms: prev.start_ms,
                        start_ms: slide.start_ms,
                    });
                }
                if slide.start_ms != prev.end_ms {
                    return Err(DeckError::SlidesNotContiguous {
                        index,
                        previous_end_ms: prev.end_ms,
                        start_ms: slide.start_ms,
                    });
                }
            }
            validate_slide_boxes(index, slide)?;
            previous = Some(slide);
        }

        // `previous` is `Some` here because `first` proved the list is non-empty; the fallback
        // keeps the function total without an unwrap.
        let last_end_ms = previous.map_or(0, |slide| slide.end_ms);
        if last_end_ms != self.duration_ms {
            return Err(DeckError::CoverageGapAtEnd {
                last_end_ms,
                duration_ms: self.duration_ms,
            });
        }

        if !self.captions.position.is_finite() || !(0.0..=1.0).contains(&self.captions.position) {
            return Err(DeckError::CaptionPositionOutOfFrame {
                position: self.captions.position,
            });
        }
        for (field, value) in [
            ("captions.fill", &self.captions.fill),
            ("captions.stroke", &self.captions.stroke),
            ("captions.highlight", &self.captions.highlight),
        ] {
            if let Some(value) = value {
                check_color(field, value)?;
            }
        }
        if let Some(logo) = &self.watermark.logo {
            check_src("watermark.logo", logo)?;
        }
        for (index, overlay) in self.overlays.iter().enumerate() {
            check_src("overlay.src", &overlay.src)?;
            if !overlay.rect.is_finite()
                || !overlay.rect.is_inside_frame()
                || overlay.start_ms >= overlay.end_ms
                || overlay.end_ms > self.duration_ms
            {
                return Err(DeckError::OverlayOutOfRange { index });
            }
        }

        Ok(())
    }

    fn validate_background(&self) -> Result<(), DeckError> {
        match &self.background {
            Background::Color { color } => check_color("background.color", color),
            Background::Image { src, .. } | Background::Clip { src, .. } => {
                check_src("background.src", src)
            }
            Background::Gradient {
                color,
                color_to,
                angle_deg,
            } => {
                check_color("background.color", color)?;
                check_color("background.colorTo", color_to)?;
                if !angle_deg.is_finite() {
                    return Err(DeckError::NonFiniteNumber {
                        field: "background.angleDeg",
                    });
                }
                Ok(())
            }
        }
    }

    fn validate_audio(&self) -> Result<(), DeckError> {
        match &self.audio {
            Audio::None => Ok(()),
            Audio::Track { src, gain_db } | Audio::Tts { src, gain_db } => {
                check_src("audio.src", src)?;
                if gain_db.is_finite() {
                    Ok(())
                } else {
                    Err(DeckError::NonFiniteNumber {
                        field: "audio.gainDb",
                    })
                }
            }
        }
    }
}

fn validate_slide_boxes(slide_index: usize, slide: &Slide) -> Result<(), DeckError> {
    match &slide.media {
        Media::None => {}
        Media::Image { src, .. } => check_src("slide.media.src", src)?,
        Media::Clip { src, scrim, .. } => {
            check_src("slide.media.src", src)?;
            if *scrim > MAX_SCRIM {
                return Err(DeckError::ScrimTooDark {
                    slide: slide_index,
                    scrim: *scrim,
                    max: MAX_SCRIM,
                });
            }
        }
    }

    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    for (box_index, text_box) in slide.boxes.iter().enumerate() {
        if text_box.id.is_empty() {
            return Err(DeckError::EmptyBoxId {
                slide: slide_index,
                box_index,
            });
        }
        if !seen_ids.insert(text_box.id.as_str()) {
            return Err(DeckError::DuplicateBoxId {
                slide: slide_index,
                id: text_box.id.clone(),
            });
        }
        if !text_box.rect.is_finite() {
            return Err(DeckError::NonFiniteNumber { field: "box.rect" });
        }
        if !text_box.rect.is_inside_frame() {
            return Err(DeckError::BoxOutOfFrame {
                slide: slide_index,
                box_index,
                id: text_box.id.clone(),
                rect: text_box.rect,
            });
        }

        let style = &text_box.style;
        if !style.size_pt.is_finite() || style.size_pt <= 0.0 {
            return Err(DeckError::NonPositiveTypeSize {
                slide: slide_index,
                box_index,
                size_pt: style.size_pt,
            });
        }
        if !style.line_height.is_finite() || style.line_height <= 0.0 {
            return Err(DeckError::NonFiniteNumber {
                field: "box.style.lineHeight",
            });
        }
        if !style.stroke_width.is_finite()
            || !style.pad_px.is_finite()
            || !style.radius_px.is_finite()
        {
            return Err(DeckError::NonFiniteNumber { field: "box.style" });
        }
        check_color("box.style.color", &style.color)?;
        if let Some(stroke) = &style.stroke {
            check_color("box.style.stroke", stroke)?;
        }
        if let Some(background) = &style.background {
            check_color("box.style.background", background)?;
        }
        if let Some(shadow) = &style.shadow {
            if !shadow.dx.is_finite() || !shadow.dy.is_finite() || !shadow.blur.is_finite() {
                return Err(DeckError::NonFiniteNumber {
                    field: "box.style.shadow",
                });
            }
            check_color("box.style.shadow.color", &shadow.color)?;
        }
    }
    Ok(())
}

fn check_src(field: &'static str, src: &str) -> Result<(), DeckError> {
    if src.trim().is_empty() {
        Err(DeckError::EmptySource { field })
    } else {
        Ok(())
    }
}

fn check_color(field: &'static str, value: &str) -> Result<(), DeckError> {
    if is_hex_color(value) {
        Ok(())
    } else {
        Err(DeckError::InvalidColor {
            field,
            value: value.chars().take(32).collect(),
        })
    }
}

/// Whether `s` is a hex colour the renderer accepts: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
///
/// Named colours and `rgb()` are not accepted: fewer syntaxes, fewer ways for implementations to
/// disagree.
#[must_use]
pub fn is_hex_color(s: &str) -> bool {
    let Some(digits) = s.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// Why a deck cannot be rendered.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DeckError {
    /// The deck declares a schema version this build does not implement.
    #[error("deck version {found} is not supported; this build renders version {supported}")]
    UnsupportedVersion {
        /// The version on the deck.
        found: u32,
        /// The version this build implements.
        supported: u32,
    },

    /// `durationMs` is zero. Every platform rejects a zero-length video.
    #[error("durationMs must be greater than zero")]
    ZeroDuration,

    /// `durationMs` is longer than any destination platform accepts.
    #[error("durationMs {found_ms} exceeds the {max_ms} ms ceiling")]
    DurationTooLong {
        /// The declared duration.
        found_ms: u32,
        /// The ceiling.
        max_ms: u32,
    },

    /// `fps` is outside [`MIN_FPS`]..=[`MAX_FPS`].
    #[error("fps {found} is outside the supported {min}..={max} range")]
    FpsOutOfRange {
        /// The declared frame rate.
        found: u32,
        /// Lowest accepted.
        min: u32,
        /// Highest accepted.
        max: u32,
    },

    /// The deck has no slides.
    #[error("a deck must have at least one slide")]
    NoSlides,

    /// A slide ends at or before it starts.
    #[error("slide {index}: startMs {start_ms} is not before endMs {end_ms}")]
    EmptySlide {
        /// Position in the slide list.
        index: usize,
        /// Declared start.
        start_ms: u32,
        /// Declared end.
        end_ms: u32,
    },

    /// A slide runs past the end of the deck.
    #[error("slide {index} ends at {end_ms} ms, past the deck's {duration_ms} ms")]
    SlideOutsideDeck {
        /// Position in the slide list.
        index: usize,
        /// Declared end.
        end_ms: u32,
        /// The deck duration.
        duration_ms: u32,
    },

    /// A slide starts before the one listed ahead of it.
    #[error("slide {index} starts at {start_ms} ms, before slide {} at {previous_start_ms} ms", index.saturating_sub(1))]
    SlidesOutOfOrder {
        /// Position in the slide list.
        index: usize,
        /// Where the preceding slide starts.
        previous_start_ms: u32,
        /// Where this slide starts.
        start_ms: u32,
    },

    /// There is a gap or an overlap between two slides.
    #[error(
        "slide {index} starts at {start_ms} ms but the previous slide ends at {previous_end_ms} ms"
    )]
    SlidesNotContiguous {
        /// Position in the slide list.
        index: usize,
        /// Where the preceding slide ends.
        previous_end_ms: u32,
        /// Where this slide starts.
        start_ms: u32,
    },

    /// The first slide does not start at zero.
    #[error("the first slide starts at {first_start_ms} ms; the timeline must start at 0")]
    CoverageGapAtStart {
        /// Where the first slide starts.
        first_start_ms: u32,
    },

    /// The slides stop before the deck does.
    #[error("slides cover {last_end_ms} ms of a {duration_ms} ms deck")]
    CoverageGapAtEnd {
        /// Where the last slide ends.
        last_end_ms: u32,
        /// The deck duration.
        duration_ms: u32,
    },

    /// A text box has no id.
    #[error("slide {slide}, box {box_index}: a box must have an id")]
    EmptyBoxId {
        /// Slide index.
        slide: usize,
        /// Box index within the slide.
        box_index: usize,
    },

    /// Two boxes on one slide share an id.
    #[error("slide {slide}: two boxes share the id `{id}`")]
    DuplicateBoxId {
        /// Slide index.
        slide: usize,
        /// The repeated id.
        id: String,
    },

    /// A box's rect is outside the frame or has no area.
    #[error("slide {slide}, box `{id}`: rect {rect:?} leaves the frame")]
    BoxOutOfFrame {
        /// Slide index.
        slide: usize,
        /// Box index within the slide.
        box_index: usize,
        /// The box id.
        id: String,
        /// The offending rect.
        rect: Rect,
    },

    /// A box's type size is zero, negative or not a number.
    #[error("slide {slide}, box {box_index}: sizePt {size_pt} must be positive")]
    NonPositiveTypeSize {
        /// Slide index.
        slide: usize,
        /// Box index within the slide.
        box_index: usize,
        /// The offending size.
        size_pt: f64,
    },

    /// A colour is not `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
    #[error("{field}: `{value}` is not a hex colour")]
    InvalidColor {
        /// Which field.
        field: &'static str,
        /// The offending value, truncated.
        value: String,
    },

    /// An overlay sits outside the frame or the timeline.
    #[error("overlay {index} is outside the frame or the timeline")]
    OverlayOutOfRange {
        /// Which overlay.
        index: usize,
    },

    /// A media or audio source is empty.
    #[error("{field} must not be empty")]
    EmptySource {
        /// Which field.
        field: &'static str,
    },

    /// A clip's scrim would hide the footage it is laid over.
    #[error("slide {slide}: a scrim of {scrim}% hides the clip; at most {max}%")]
    ScrimTooDark {
        /// Which slide.
        slide: usize,
        /// The scrim asked for.
        scrim: u8,
        /// The ceiling, [`MAX_SCRIM`].
        max: u8,
    },

    /// A number is `NaN` or infinite.
    ///
    /// `serde_json` writes both as `null`, so decks differing only there would hash identically.
    #[error("{field} must be a finite number")]
    NonFiniteNumber {
        /// Which field.
        field: &'static str,
    },

    /// The caption baseline is outside the frame.
    #[error("captions.position {position} must be between 0 and 1")]
    CaptionPositionOutOfFrame {
        /// The offending position.
        position: f64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn hook_box(id: &str) -> TextBox {
        TextBox {
            id: id.to_owned(),
            text: "The one thing nobody tells you".to_owned(),
            rect: Rect {
                x: 0.08,
                y: 0.12,
                w: 0.84,
                h: 0.3,
            },
            style: TextStyle::default(),
            enter: Enter::new(EnterKind::Rise, 240),
            exit: Exit::default(),
        }
    }

    fn two_slide_deck() -> Deck {
        Deck {
            version: DECK_VERSION,
            ratio: Ratio::R9x16,
            duration_ms: 8_000,
            fps: 30,
            background: Background::Color {
                color: "#0b0b0f".to_owned(),
            },
            audio: Audio::Track {
                src: "https://cdn.example/track.m4a".to_owned(),
                gain_db: -6.0,
            },
            slides: vec![
                Slide {
                    start_ms: 0,
                    end_ms: 2_500,
                    media: Media::None,
                    boxes: vec![hook_box("hook")],
                    transition: Transition {
                        kind: TransitionKind::Fade,
                        dur_ms: 200,
                    },
                },
                Slide {
                    start_ms: 2_500,
                    end_ms: 8_000,
                    media: Media::Image {
                        src: "https://cdn.example/shot.png".to_owned(),
                        fit: Fit::Cover,
                        motion: Motion::None,
                    },
                    boxes: vec![hook_box("body")],
                    transition: Transition::default(),
                },
            ],
            captions: Captions::default(),
            watermark: Watermark::default(),
            overlays: Vec::new(),
            sfx: false,
        }
    }

    #[test]
    fn a_realistic_deck_validates() {
        two_slide_deck()
            .validate()
            .expect("the reference deck must be valid");
        Deck::new(Ratio::R9x16, 8_000, 30)
            .validate()
            .expect("the constructor must produce a valid deck");
    }

    #[test]
    fn key_order_does_not_change_the_content_hash() {
        // Key order must not change the hash: `preserve_order` keeps it through JSONB round-trips.
        let forwards = r##"{
            "version": 1,
            "ratio": "9:16",
            "durationMs": 4000,
            "fps": 30,
            "background": {"kind": "color", "color": "#0b0b0f"},
            "slides": [
                {"startMs": 0, "endMs": 4000, "boxes": [
                    {"id": "hook", "text": "hi",
                     "rect": {"x": 0.1, "y": 0.1, "w": 0.8, "h": 0.2},
                     "style": {"font": "display", "sizePt": 64, "weight": 800,
                               "lineHeight": 1.05, "align": "center", "color": "#ffffff"}}
                ]}
            ]
        }"##;
        let backwards = r##"{
            "fps": 30,
            "slides": [
                {"boxes": [
                    {"style": {"color": "#ffffff", "align": "center", "lineHeight": 1.05,
                               "weight": 800, "sizePt": 64, "font": "display"},
                     "rect": {"h": 0.2, "w": 0.8, "y": 0.1, "x": 0.1},
                     "text": "hi", "id": "hook"}
                ], "endMs": 4000, "startMs": 0}
            ],
            "background": {"color": "#0b0b0f", "kind": "color"},
            "durationMs": 4000,
            "ratio": "9:16",
            "version": 1
        }"##;

        let a: Deck = serde_json::from_str(forwards).expect("parse a");
        let b: Deck = serde_json::from_str(backwards).expect("parse b");
        assert_eq!(a, b, "the two documents describe the same deck");
        assert_eq!(a.content_hash(), b.content_hash());

        // And directly on the JSON, where the insertion order really is different in memory.
        let raw_a: Value = serde_json::from_str(forwards).expect("value a");
        let raw_b: Value = serde_json::from_str(backwards).expect("value b");
        assert_ne!(
            raw_a.to_string(),
            raw_b.to_string(),
            "preconditions: preserve_order must be keeping the two orders distinct"
        );
        assert_eq!(canonical_json(&raw_a), canonical_json(&raw_b));
    }

    #[test]
    fn the_content_hash_changes_when_the_content_does() {
        // The other half of the property: a hash that ignores real edits serves last week's video.
        let base = two_slide_deck();
        let baseline = base.content_hash();

        let mut edited = base.clone();
        edited.slides[0].boxes[0].text = "A different hook entirely".to_owned();
        assert_ne!(
            baseline,
            edited.content_hash(),
            "text must be part of the hash"
        );

        let mut retimed = base.clone();
        retimed.slides[0].end_ms = 2_600;
        retimed.slides[1].start_ms = 2_600;
        assert_ne!(
            baseline,
            retimed.content_hash(),
            "timing must be part of the hash"
        );

        let mut restyled = base.clone();
        restyled.slides[0].boxes[0].style.color = "#00e5a0".to_owned();
        assert_ne!(
            baseline,
            restyled.content_hash(),
            "style must be part of the hash"
        );

        let mut resized = base;
        resized.ratio = Ratio::R1x1;
        assert_ne!(
            baseline,
            resized.content_hash(),
            "ratio must be part of the hash"
        );
    }

    #[test]
    fn the_content_hash_is_stable_across_a_json_round_trip() {
        // A deck is stored as JSONB and re-read by the worker; the hash must survive that.
        let deck = two_slide_deck();
        let encoded = serde_json::to_string(&deck).expect("encode");
        let decoded: Deck = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(deck.content_hash(), decoded.content_hash());
        assert_eq!(deck.content_hash().len(), 64);
    }

    #[test]
    fn the_wire_shape_is_the_one_in_the_spec() {
        // The documented example deck, field for field. These names are stored and public, so a
        // rename is a migration and a breaking change.
        let deck = two_slide_deck();
        let value = serde_json::to_value(&deck).expect("encode");
        let object = value.as_object().expect("a deck is an object");
        for key in [
            "version",
            "ratio",
            "durationMs",
            "fps",
            "background",
            "audio",
            "slides",
            "captions",
            "watermark",
        ] {
            assert!(object.contains_key(key), "missing `{key}` in {value}");
        }
        assert_eq!(object["ratio"], serde_json::json!("9:16"));
        assert_eq!(object["background"]["kind"], serde_json::json!("color"));
        assert_eq!(object["audio"]["gainDb"], serde_json::json!(-6.0));
        let slide = &object["slides"][0];
        assert_eq!(slide["startMs"], serde_json::json!(0));
        assert_eq!(slide["endMs"], serde_json::json!(2500));
        assert_eq!(slide["transition"]["kind"], serde_json::json!("fade"));
        let text_box = &slide["boxes"][0];
        assert_eq!(text_box["rect"]["w"], serde_json::json!(0.84));
        assert_eq!(text_box["style"]["sizePt"], serde_json::json!(64.0));
        assert_eq!(text_box["style"]["lineHeight"], serde_json::json!(1.05));
        assert_eq!(text_box["enter"]["durMs"], serde_json::json!(240));
    }

    #[test]
    fn every_ratio_is_1080_class() {
        assert_eq!(Ratio::R9x16.dimensions(), (1080, 1920));
        assert_eq!(Ratio::R1x1.dimensions(), (1080, 1080));
        assert_eq!(Ratio::R16x9.dimensions(), (1920, 1080));
        for ratio in Ratio::ALL {
            let (w, h) = ratio.dimensions();
            assert_eq!(w.min(h), 1080, "{ratio}: the short edge must be 1080");
            let json = serde_json::to_string(&ratio).expect("encode");
            assert_eq!(json, format!("\"{}\"", ratio.as_str()));
            assert_eq!(ratio.as_str().parse::<Ratio>().expect("parse"), ratio);
        }
        assert!("4:3".parse::<Ratio>().is_err());
    }

    #[test]
    fn a_zero_length_deck_is_rejected() {
        // Every platform rejects a zero-length file.
        let mut deck = two_slide_deck();
        deck.duration_ms = 0;
        assert_eq!(deck.validate(), Err(DeckError::ZeroDuration));
    }

    #[test]
    fn frame_rates_outside_the_supported_band_are_rejected() {
        for fps in [0_u32, 1, 23, 61, 120, 1_000] {
            let mut deck = two_slide_deck();
            deck.fps = fps;
            assert_eq!(
                deck.validate(),
                Err(DeckError::FpsOutOfRange {
                    found: fps,
                    min: 24,
                    max: 60
                }),
                "fps {fps} must be refused"
            );
        }
        for fps in [24_u32, 30, 60] {
            let mut deck = two_slide_deck();
            deck.fps = fps;
            deck.validate()
                .unwrap_or_else(|e| panic!("fps {fps} must be accepted: {e}"));
        }
    }

    #[test]
    fn slides_out_of_time_order_are_rejected() {
        // The renderer walks the list once, so out-of-order slides would composite wrongly.
        let mut deck = two_slide_deck();
        deck.slides.swap(0, 1);
        let err = deck.validate().expect_err("must reject");
        assert!(
            matches!(
                err,
                DeckError::CoverageGapAtStart { .. } | DeckError::SlidesOutOfOrder { .. }
            ),
            "{err}"
        );

        // Start at zero with a contiguous first hand-off, so the order check fires, not coverage.
        let deck = Deck {
            slides: vec![
                Slide {
                    start_ms: 0,
                    end_ms: 1_000,
                    ..two_slide_deck().slides[0].clone()
                },
                Slide {
                    start_ms: 1_000,
                    end_ms: 2_000,
                    ..two_slide_deck().slides[1].clone()
                },
                Slide {
                    start_ms: 500,
                    end_ms: 3_000,
                    ..two_slide_deck().slides[1].clone()
                },
            ],
            duration_ms: 3_000,
            ..two_slide_deck()
        };
        assert_eq!(
            deck.validate(),
            Err(DeckError::SlidesOutOfOrder {
                index: 2,
                previous_start_ms: 1_000,
                start_ms: 500
            })
        );
    }

    #[test]
    fn a_timeline_with_a_hole_in_it_is_rejected() {
        // A gap would render as bare background.
        let mut deck = two_slide_deck();
        deck.slides[1].start_ms = 3_000;
        assert_eq!(
            deck.validate(),
            Err(DeckError::SlidesNotContiguous {
                index: 1,
                previous_end_ms: 2_500,
                start_ms: 3_000
            })
        );
    }

    #[test]
    fn a_timeline_that_stops_short_of_the_duration_is_rejected() {
        let mut deck = two_slide_deck();
        deck.duration_ms = 12_000;
        assert_eq!(
            deck.validate(),
            Err(DeckError::CoverageGapAtEnd {
                last_end_ms: 8_000,
                duration_ms: 12_000
            })
        );
    }

    #[test]
    fn a_timeline_that_does_not_start_at_zero_is_rejected() {
        let mut deck = two_slide_deck();
        deck.slides[0].start_ms = 100;
        assert_eq!(
            deck.validate(),
            Err(DeckError::CoverageGapAtStart {
                first_start_ms: 100
            })
        );
    }

    #[test]
    fn a_slide_of_no_duration_is_rejected() {
        let mut deck = two_slide_deck();
        deck.slides[0].end_ms = 0;
        assert_eq!(
            deck.validate(),
            Err(DeckError::EmptySlide {
                index: 0,
                start_ms: 0,
                end_ms: 0
            })
        );
    }

    #[test]
    fn a_box_that_leaves_the_frame_is_rejected() {
        // Off-frame text is invisible in both preview and render.
        for rect in [
            Rect {
                x: 0.5,
                y: 0.1,
                w: 0.6,
                h: 0.2,
            }, // runs off the right edge
            Rect {
                x: -0.05,
                y: 0.1,
                w: 0.5,
                h: 0.2,
            }, // starts left of the frame
            Rect {
                x: 0.1,
                y: 0.9,
                w: 0.5,
                h: 0.2,
            }, // runs off the bottom
            Rect {
                x: 0.1,
                y: 0.1,
                w: 0.0,
                h: 0.2,
            }, // no width
            Rect {
                x: 0.1,
                y: 0.1,
                w: 0.5,
                h: -0.2,
            }, // negative height
        ] {
            let mut deck = two_slide_deck();
            deck.slides[0].boxes[0].rect = rect;
            let err = deck.validate().expect_err("must reject");
            assert!(
                matches!(err, DeckError::BoxOutOfFrame { .. }),
                "{rect:?}: {err}"
            );
        }
    }

    #[test]
    fn a_box_that_exactly_fills_the_frame_is_accepted() {
        // `0.08 + 0.92` is `1.0000000000000002`; the tolerance accepts it.
        let mut deck = two_slide_deck();
        deck.slides[0].boxes[0].rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        deck.validate().expect("a full-frame box is legal");

        deck.slides[0].boxes[0].rect = Rect {
            x: 0.08,
            y: 0.0,
            w: 0.92,
            h: 1.0,
        };
        deck.validate()
            .expect("decimal arithmetic must not fail a valid rect");
    }

    #[test]
    fn two_boxes_on_one_slide_cannot_share_an_id() {
        // The editor addresses boxes by id, and variant generation replaces the box called `hook`.
        // A duplicate makes both operations pick one arbitrarily.
        let mut deck = two_slide_deck();
        deck.slides[0].boxes.push(hook_box("hook"));
        assert_eq!(
            deck.validate(),
            Err(DeckError::DuplicateBoxId {
                slide: 0,
                id: "hook".to_owned()
            })
        );

        // The same id on a *different* slide is fine: ids are addresses within a slide.
        let mut deck = two_slide_deck();
        deck.slides[1].boxes = vec![hook_box("hook")];
        deck.validate().expect("ids are scoped to their slide");
    }

    #[test]
    fn colours_must_be_hex() {
        assert!(is_hex_color("#fff"));
        assert!(is_hex_color("#ffff"));
        assert!(is_hex_color("#0b0b0f"));
        assert!(is_hex_color("#000000cc"));
        assert!(!is_hex_color("white"));
        assert!(!is_hex_color("rgb(0,0,0)"));
        assert!(!is_hex_color("#12345"));
        assert!(!is_hex_color("#gggggg"));
        assert!(!is_hex_color(""));

        let mut deck = two_slide_deck();
        deck.slides[0].boxes[0].style.color = "red".to_owned();
        assert_eq!(
            deck.validate(),
            Err(DeckError::InvalidColor {
                field: "box.style.color",
                value: "red".to_owned()
            })
        );
    }

    #[test]
    fn non_finite_numbers_are_rejected_because_json_cannot_carry_them() {
        // `serde_json` writes NaN and Infinity as `null`, so they would hash identically.
        let mut deck = two_slide_deck();
        deck.slides[0].boxes[0].rect.x = f64::NAN;
        assert_eq!(
            deck.validate(),
            Err(DeckError::NonFiniteNumber { field: "box.rect" })
        );

        let mut deck = two_slide_deck();
        deck.audio = Audio::Track {
            src: "https://cdn.example/t.m4a".to_owned(),
            gain_db: f64::INFINITY,
        };
        assert_eq!(
            deck.validate(),
            Err(DeckError::NonFiniteNumber {
                field: "audio.gainDb"
            })
        );

        let mut deck = two_slide_deck();
        deck.slides[0].boxes[0].style.size_pt = f64::NAN;
        assert!(matches!(
            deck.validate().expect_err("must reject"),
            DeckError::NonPositiveTypeSize { .. }
        ));
    }

    #[test]
    fn an_empty_media_source_is_rejected() {
        let mut deck = two_slide_deck();
        deck.slides[1].media = Media::Clip {
            src: "   ".to_owned(),
            fit: Fit::Cover,
            trim_ms: 0,
            scrim: 0,
        };
        assert_eq!(
            deck.validate(),
            Err(DeckError::EmptySource {
                field: "slide.media.src"
            })
        );
    }

    #[test]
    fn an_unknown_deck_version_is_refused_rather_than_rendered() {
        // Otherwise a newer deck would render with its new fields silently dropped.
        let mut deck = two_slide_deck();
        deck.version = 2;
        assert_eq!(
            deck.validate(),
            Err(DeckError::UnsupportedVersion {
                found: 2,
                supported: 1
            })
        );
    }

    #[test]
    fn a_deck_longer_than_any_platform_accepts_is_refused_before_it_is_rendered() {
        let mut deck = two_slide_deck();
        deck.duration_ms = MAX_DECK_DURATION_MS + 1;
        deck.slides[1].end_ms = MAX_DECK_DURATION_MS + 1;
        assert_eq!(
            deck.validate(),
            Err(DeckError::DurationTooLong {
                found_ms: MAX_DECK_DURATION_MS + 1,
                max_ms: MAX_DECK_DURATION_MS
            })
        );
    }

    #[test]
    fn frame_count_does_not_overflow_on_a_long_deck() {
        // `duration_ms * fps` in `u32` overflows at about 71 seconds of 60 fps.
        let deck = Deck::new(Ratio::R9x16, MAX_DECK_DURATION_MS, 60);
        assert_eq!(deck.frame_count(), 36_000);
        assert_eq!(Deck::new(Ratio::R9x16, 8_000, 30).frame_count(), 240);
    }

    #[test]
    fn slide_lookup_uses_half_open_intervals() {
        // The boundary is where a renderer double-paints or drops a frame: at 2500 ms exactly,
        // one slide has ended and the next has started.
        let deck = two_slide_deck();
        assert_eq!(deck.slide_at_ms(0).map(|s| s.end_ms), Some(2_500));
        assert_eq!(deck.slide_at_ms(2_499).map(|s| s.end_ms), Some(2_500));
        assert_eq!(deck.slide_at_ms(2_500).map(|s| s.end_ms), Some(8_000));
        assert_eq!(deck.slide_at_ms(8_000), None, "the end is exclusive");
    }

    #[test]
    fn rects_map_to_pixels_symmetrically() {
        // Rounded, not truncated.
        let (w, h) = Ratio::R9x16.dimensions();
        let rect = Rect::inset(0.1);
        let (x, y, rw, rh) = rect.to_pixels(w, h);
        assert_eq!((x, rw), (108.0, 864.0));
        assert_eq!((y, rh), (192.0, 1536.0));
        // Compared by difference, not float equality.
        assert!(
            (x + rw - (f64::from(w) - x)).abs() < 0.5,
            "left and right margins must match"
        );
        assert!(
            (y + rh - (f64::from(h) - y)).abs() < 0.5,
            "top and bottom margins must match"
        );
    }

    #[test]
    fn a_caption_baseline_outside_the_frame_is_rejected() {
        let mut deck = two_slide_deck();
        deck.captions.position = 1.4;
        assert_eq!(
            deck.validate(),
            Err(DeckError::CaptionPositionOutOfFrame { position: 1.4 })
        );
    }

    #[test]
    fn a_still_without_motion_encodes_and_hashes_as_it_did_before_motion_existed() {
        // Renders are cached by content hash: a deck stored before `motion` must not re-render.
        let old = serde_json::json!({"kind": "image", "src": "s", "fit": "cover"});
        let media: Media = serde_json::from_value(old.clone()).expect("an old still parses");
        assert_eq!(serde_json::to_value(&media).expect("encode"), old);
        let background = serde_json::json!({"kind": "image", "src": "s"});
        let parsed: Background = serde_json::from_value(background.clone()).expect("parses");
        assert_eq!(serde_json::to_value(&parsed).expect("encode"), background);

        let pushed = Media::Image {
            src: "s".to_owned(),
            fit: Fit::Cover,
            motion: Motion::PushIn,
        };
        assert_eq!(
            serde_json::to_value(&pushed).expect("encode")["motion"],
            serde_json::json!("pushIn")
        );
    }

    #[test]
    fn a_deck_without_sound_effects_encodes_and_hashes_as_it_did_before_they_existed() {
        // Renders are cached by content hash: a deck stored before `sfx` must not re-render.
        let deck = two_slide_deck();
        let old = serde_json::to_value(&deck).expect("encode");
        assert!(old.get("sfx").is_none(), "off is left out: {old}");
        let parsed: Deck = serde_json::from_value(old.clone()).expect("an old deck parses");
        assert!(!parsed.sfx);
        assert_eq!(serde_json::to_value(&parsed).expect("encode"), old);
        assert_eq!(
            parsed.content_hash(),
            sha256_hex(canonical_json(&old).as_bytes()),
            "the hash of the old JSON, byte for byte"
        );

        let mut on = deck.clone();
        on.sfx = true;
        assert_ne!(on.content_hash(), deck.content_hash());
        let encoded = serde_json::to_value(&on).expect("encode");
        assert_eq!(encoded["sfx"], serde_json::json!(true));
        let back: Deck = serde_json::from_value(encoded).expect("round trip");
        assert_eq!(back, on);
    }

    #[test]
    fn a_clip_without_a_trim_or_scrim_encodes_and_hashes_as_it_did_before_they_existed() {
        // Renders are cached by content hash: a deck stored before `trimMs` must not re-render.
        let old = serde_json::json!({"kind": "clip", "src": "c.mp4", "fit": "cover"});
        let media: Media = serde_json::from_value(old.clone()).expect("an old clip parses");
        assert_eq!(serde_json::to_value(&media).expect("encode"), old);
        let background = serde_json::json!({"kind": "clip", "src": "c.mp4"});
        let parsed: Background = serde_json::from_value(background.clone()).expect("parses");
        assert_eq!(serde_json::to_value(&parsed).expect("encode"), background);

        let trimmed = Media::Clip {
            src: "c.mp4".to_owned(),
            fit: Fit::Cover,
            trim_ms: 500,
            scrim: 35,
        };
        let value = serde_json::to_value(&trimmed).expect("encode");
        assert_eq!(value["trimMs"], serde_json::json!(500));
        assert_eq!(value["scrim"], serde_json::json!(35));
    }

    #[test]
    fn a_scrim_that_would_hide_the_clip_is_refused() {
        let mut deck = two_slide_deck();
        deck.slides[1].media = Media::Clip {
            src: "c.mp4".to_owned(),
            fit: Fit::Cover,
            trim_ms: 0,
            scrim: MAX_SCRIM,
        };
        assert_eq!(deck.validate(), Ok(()));
        deck.slides[1].media = Media::Clip {
            src: "c.mp4".to_owned(),
            fit: Fit::Cover,
            trim_ms: 0,
            scrim: MAX_SCRIM + 1,
        };
        assert_eq!(
            deck.validate(),
            Err(DeckError::ScrimTooDark {
                slide: 1,
                scrim: MAX_SCRIM + 1,
                max: MAX_SCRIM
            })
        );
    }

    #[test]
    fn an_entrance_without_a_delay_encodes_and_hashes_as_it_did_before_delays_existed() {
        // Renders are cached by content hash: a deck stored before `atMs` must not re-render.
        let old = serde_json::json!({"kind": "rise", "durMs": 240});
        let enter: Enter = serde_json::from_value(old.clone()).expect("an old entrance parses");
        assert_eq!(enter, Enter::new(EnterKind::Rise, 240));
        assert_eq!(serde_json::to_value(enter).expect("encode"), old);

        let mut deck = two_slide_deck();
        let before = deck.content_hash();
        deck.slides[0].boxes[0].enter = deck.slides[0].boxes[0].enter.at(0);
        assert_eq!(deck.content_hash(), before, "a zero delay is the old deck");
        deck.slides[0].boxes[0].enter = deck.slides[0].boxes[0].enter.at(600);
        assert_ne!(deck.content_hash(), before);
        let encoded = serde_json::to_value(&deck).expect("encode");
        assert_eq!(
            encoded["slides"][0]["boxes"][0]["enter"]["atMs"],
            serde_json::json!(600)
        );
        let back: Deck = serde_json::from_value(encoded).expect("round trip");
        assert_eq!(back, deck);
    }

    #[test]
    fn every_variant_of_every_tagged_enum_round_trips() {
        // A missing `rename_all_fields` on a tagged enum encodes fine and fails to parse back.
        let cases: Vec<Value> = vec![
            serde_json::to_value(Background::Color {
                color: "#fff".to_owned(),
            })
            .expect("bg"),
            serde_json::to_value(Background::Image {
                src: "s".to_owned(),
                motion: Motion::None,
            })
            .expect("bg"),
            serde_json::to_value(Background::Image {
                src: "s".to_owned(),
                motion: Motion::PushIn,
            })
            .expect("bg"),
            serde_json::to_value(Background::Clip {
                src: "s".to_owned(),
                trim_ms: 0,
            })
            .expect("bg"),
            serde_json::to_value(Background::Clip {
                src: "s".to_owned(),
                trim_ms: 500,
            })
            .expect("bg"),
            serde_json::to_value(Background::Gradient {
                color: "#000".to_owned(),
                color_to: "#fff".to_owned(),
                angle_deg: 45.0,
            })
            .expect("bg"),
        ];
        for value in cases {
            let back: Background = serde_json::from_value(value.clone()).expect("round trip");
            assert_eq!(serde_json::to_value(&back).expect("re-encode"), value);
        }
        assert_eq!(
            serde_json::to_value(Background::Gradient {
                color: "#000".to_owned(),
                color_to: "#fff".to_owned(),
                angle_deg: 45.0,
            })
            .expect("encode")["colorTo"],
            serde_json::json!("#fff")
        );

        for audio in [
            Audio::None,
            Audio::Track {
                src: "s".to_owned(),
                gain_db: -6.0,
            },
            Audio::Tts {
                src: "s".to_owned(),
                gain_db: 0.0,
            },
        ] {
            let value = serde_json::to_value(&audio).expect("encode");
            assert_eq!(
                serde_json::from_value::<Audio>(value).expect("decode"),
                audio
            );
        }

        for media in [
            Media::None,
            Media::Image {
                src: "s".to_owned(),
                fit: Fit::Contain,
                motion: Motion::None,
            },
            Media::Image {
                src: "s".to_owned(),
                fit: Fit::Cover,
                motion: Motion::PushIn,
            },
            Media::Clip {
                src: "s".to_owned(),
                fit: Fit::Cover,
                trim_ms: 0,
                scrim: 0,
            },
            Media::Clip {
                src: "s".to_owned(),
                fit: Fit::Contain,
                trim_ms: 500,
                scrim: 35,
            },
        ] {
            let value = serde_json::to_value(&media).expect("encode");
            assert_eq!(
                serde_json::from_value::<Media>(value).expect("decode"),
                media
            );
        }
    }

    #[test]
    fn optional_style_fields_are_omitted_rather_than_null() {
        // Omitted and `null` hash differently, and a deck written by the agent must hash the same
        // as the identical deck a customer edits in the browser.
        let mut deck = two_slide_deck();
        deck.slides[0].boxes[0].style.stroke = None;
        deck.slides[0].boxes[0].style.shadow = None;
        deck.slides[0].boxes[0].style.background = None;
        let value = serde_json::to_value(&deck).expect("encode");
        let style = &value["slides"][0]["boxes"][0]["style"];
        assert!(style.get("stroke").is_none(), "{style}");
        assert!(style.get("shadow").is_none(), "{style}");
        assert!(style.get("background").is_none(), "{style}");
    }
}
