//! Structured content in, a valid [`Deck`] out, one module per format.
//!
//! The model supplies copy; this module supplies geometry, so boxes never overlap or leave the
//! frame. Every deck passes [`Deck::validate`]. Boxes stay inside the platform safe area
//! ([`CONTENT`]), sizes come from one type scale, and slide length follows word count at
//! [`MS_PER_WORD`], the same rate `looptake-agent`'s script writer uses. That timing is a
//! placeholder until there is a voice-over: [`anchor_to_speech`] then moves every slide edge and
//! delayed box onto the word that names it.
//!
//! Each slide's key visual enters with the slide; a secondary element (a body line, a list item
//! after its numeral, a ranked row) waits [`SECOND_BEAT_MS`] or until its word. Type fills the
//! band above the captions ([`ABOVE_CAPTIONS`]), and the one accent colour marks the frame's key
//! element and the spoken word in the captions. A piece with a call to action closes on it: one
//! more beat, the action alone on an accent plate ([`CTA_BOX_ID`]).

pub mod anchor;
pub mod askmeanything;
pub mod cutaway;
pub mod fadein;
pub mod greenscreen;
pub mod grid2x2;
pub mod listicle;
pub mod ranking;
pub mod scenes;
pub mod slideshow;
pub mod splitscreen;
pub mod statvideo;
pub mod walloftext;

use looptake_core::deck::{
    Align, Audio, Background, Captions, DECK_VERSION, Deck, DeckError, Enter, EnterKind, Exit,
    ExitKind, FontFamily, Media, Ratio, Rect, Shadow, Slide, TextBox, TextStyle, TextTransform,
    Transition, TransitionKind, Watermark,
};
use looptake_core::{BrandError, Format, Palette};

pub use anchor::{Fitted, anchor_to_speech, fit_deck};
pub use cutaway::{CUTAWAY_SCRIM, Cutaway, place as place_cutaway};

use crate::color::{Rgba, parse_hex, to_hex};

// ---------------------------------------------------------------------------------------------
// Safe areas
// ---------------------------------------------------------------------------------------------

/// Fraction of the frame the platform's own caption, username and music credit cover.
pub const SAFE_BOTTOM: f64 = 0.18;

/// Fraction of the frame the platform's action rail (like, comment, share) covers.
pub const SAFE_RIGHT: f64 = 0.14;

/// Top inset. Smaller than the others: the top of the frame carries only a thin status area, and
/// pushing the hook further down wastes the part of the frame a thumb has not covered yet.
pub const SAFE_TOP: f64 = 0.07;

/// Left inset. Symmetrical with the top, so a left-aligned composition has a visible margin
/// rather than sitting against the edge.
pub const SAFE_LEFT: f64 = 0.07;

/// The rectangle every composed box stays inside.
///
/// A centred hook sits slightly left of the frame midline: centred in the visible part.
pub const CONTENT: Rect = Rect {
    x: SAFE_LEFT,
    y: SAFE_TOP,
    w: 1.0 - SAFE_LEFT - SAFE_RIGHT,
    h: 1.0 - SAFE_TOP - SAFE_BOTTOM,
};

/// The bottom edge of the safe area.
pub const CONTENT_BOTTOM: f64 = 1.0 - SAFE_BOTTOM;

/// The top of the burned-in caption band, as a fraction of [`CONTENT`]: the bottom of the space a
/// composition fills. Type that stops short of it leaves the frame's lower half empty; type that
/// runs past it sits under the captions.
pub const ABOVE_CAPTIONS: f64 = 0.82;

/// The right edge of the safe area.
pub const CONTENT_RIGHT: f64 = 1.0 - SAFE_RIGHT;

// ---------------------------------------------------------------------------------------------
// Type scale
// ---------------------------------------------------------------------------------------------

/// A single number, in points at 1080. The whole frame is the number.
pub const SIZE_MEGA: f64 = 200.0;

/// A hook or a key word that has the frame to itself: big enough to read at thumbnail size.
pub const SIZE_HOOK: f64 = 120.0;

/// A card headline or a list item.
pub const SIZE_TITLE: f64 = 96.0;

/// A ranked entry, or a line that shares the frame with others.
pub const SIZE_ITEM: f64 = 76.0;

/// Supporting copy: one short line, still legible on a phone held at arm's length.
pub const SIZE_BODY: f64 = 58.0;

/// An eyebrow, a pane label, a source credit.
pub const SIZE_LABEL: f64 = 36.0;

/// A list position: a single digit that is the frame's accent.
pub const SIZE_NUMERAL: f64 = 300.0;

// ---------------------------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------------------------

/// How a hook arrives. Settle, because the hook is on frame 0, which is the thumbnail and what a
/// muted autoplay shows first: it must already read there, so it only scales into place.
pub const ENTER_HOOK: Enter = Enter::new(EnterKind::Settle, 260);

/// How supporting copy arrives.
pub const ENTER_BODY: Enter = Enter::new(EnterKind::Fade, 220);

/// How a newly revealed list item or headline arrives. Short: an entrance that takes longer than
/// a syllable lands after the word it belongs to.
pub const ENTER_ITEM: Enter = Enter::new(EnterKind::Rise, 220);

/// How a number or an accent plate arrives. The overshoot says "look here", so it is kept for the
/// one element per frame that carries the accent.
pub const ENTER_STAT: Enter = Enter::new(EnterKind::Pop, 260);

/// How a number arrives when its slide holds long enough to watch it count: from zero up to the
/// figure in 1.2 s, slowing into it. See [`statvideo::COUNT_HOLD_MS`].
pub const ENTER_COUNT: Enter = Enter::new(EnterKind::Count, 1_200);

/// How an already-revealed element behaves: it is simply there.
pub const ENTER_NONE: Enter = Enter::new(EnterKind::None, 0);

/// How long a secondary element (a body line, a list item after its numeral) waits after its
/// slide's key visual when no voice-over places it. Long enough to read as a second beat, short
/// enough that the frame is never waiting. [`anchor_to_speech`] moves it onto its spoken word.
pub const SECOND_BEAT_MS: u32 = 360;

/// How anything leaves, when it leaves at all.
pub const EXIT_SOFT: Exit = Exit {
    kind: ExitKind::Fade,
    dur_ms: 200,
};

/// The default: elements cut with their slide.
pub const EXIT_NONE: Exit = Exit {
    kind: ExitKind::None,
    dur_ms: 0,
};

/// A hard cut. The default between beats: a cut holds attention and a dissolve spends it.
pub const CUT: Transition = Transition {
    kind: TransitionKind::Cut,
    dur_ms: 0,
};

/// A short dissolve, used where two slides are the same thought.
pub const DISSOLVE: Transition = Transition {
    kind: TransitionKind::Fade,
    dur_ms: 240,
};

/// A long dissolve, used once, by `fadein`, where the dissolve *is* the format.
pub const REVEAL: Transition = Transition {
    kind: TransitionKind::Fade,
    dur_ms: 900,
};

// ---------------------------------------------------------------------------------------------
// Timing
// ---------------------------------------------------------------------------------------------

/// Milliseconds a slide is held per word of its text.
///
/// 2.6 words per second, the rate `looptake-agent`'s script writer uses. The two must agree or
/// slides and voice-over drift apart.
pub const MS_PER_WORD: u32 = 385;

/// Shortest a slide may be held. Below this nothing is read, it is only glimpsed.
pub const MIN_SLIDE_MS: u32 = 1_400;

/// Longest a slide may be held. Above this a static card is dead air, and the drop-off in the
/// first three seconds is the only metric that matters.
pub const MAX_SLIDE_MS: u32 = 6_000;

/// Shortest deck worth publishing. Under five seconds the platforms' own watch-time metric treats
/// a complete view as a bounce.
pub const MIN_DECK_MS: u32 = 5_000;

/// Longest deck this layer composes. Turbo formats are hook-led and lose the audience well before
/// this; anything longer is a Studio piece with a script behind it.
pub const MAX_DECK_MS: u32 = 60_000;

/// Most slides one composition emits.
pub const MAX_SLIDES: usize = 10;

/// Longest a single box's text may be.
///
/// 240 characters at [`SIZE_BODY`] fills the content rectangle; longer copy is truncated here so
/// auto-fit does not shrink it below legibility.
pub const MAX_BOX_CHARS: usize = 240;

/// The id of the box A/B variant generation replaces.
///
/// Every layout has exactly one box with this id; a test enforces it.
pub const HOOK_BOX_ID: &str = "hook";

/// The id prefix of supporting lines.
pub const BODY_BOX_ID: &str = "line";

/// The id of the call to action a piece closes on, alone on its own end beat.
///
/// Decks composed before the end beat used this id for a quiet source credit. They keep it, and
/// [`crate::sfx`] tells the two apart by how the box enters: the action lands on an accent plate,
/// the credit fades in unplated.
pub const CTA_BOX_ID: &str = "cta";

/// The id of a source credit or product name, set quietly under a claim.
pub const SOURCE_BOX_ID: &str = "source";

/// Longest call to action, in characters: six short words. Longer, the end card is a paragraph
/// that shrinks to fit instead of a line read at a glance.
pub const MAX_CTA_CHARS: usize = 48;

/// Height of the band the call to action sits in, as a fraction of the content rectangle. It
/// ends at [`ABOVE_CAPTIONS`], so the plate sits directly above the burned-in words that say it.
pub const CTA_BAND: f64 = 0.3;

/// Most characters of [`Theme::call_to_action`] type that one line of the content width holds.
const CTA_LINE_CHARS: usize = 15;

/// A call to action too long for one line, broken in two at the word boundary nearest its middle.
///
/// Line breaking fills each line before the next, so "Follow for part two" would leave "two" alone
/// on the second line of the plate, which reads as a slip rather than a decision.
fn balanced(cta: &str) -> String {
    let chars = cta.chars().count();
    if chars <= CTA_LINE_CHARS {
        return cta.to_owned();
    }
    let words: Vec<&str> = cta.split(' ').collect();
    let mut left = 0;
    let mut best: Option<(usize, usize)> = None;
    for (index, word) in words.iter().enumerate().take(words.len().saturating_sub(1)) {
        left += word.chars().count() + usize::from(index > 0);
        let right = chars - left - 1;
        if best.is_none_or(|(gap, _)| left.abs_diff(right) < gap) {
            best = Some((left.abs_diff(right), index + 1));
        }
    }
    best.map_or_else(
        || cta.to_owned(),
        |(_, at)| format!("{}\n{}", words[..at].join(" "), words[at..].join(" ")),
    )
}

/// Where the call to action sits in every layout that does not keep its text away from a person.
#[must_use]
pub fn cta_rect() -> Rect {
    stack(ABOVE_CAPTIONS - CTA_BAND, CTA_BAND)
}

/// How long a piece of text takes to read, in milliseconds.
#[must_use]
pub fn read_ms(text: &str) -> u32 {
    #[allow(clippy::cast_possible_truncation)] // A box is capped at 240 characters.
    let words = text.split_whitespace().count().max(1) as u32;
    (words * MS_PER_WORD).clamp(MIN_SLIDE_MS, MAX_SLIDE_MS)
}

/// How long a slide of several texts takes to read.
#[must_use]
pub fn read_ms_all<'a>(texts: impl IntoIterator<Item = &'a str>) -> u32 {
    let total: u32 = texts
        .into_iter()
        .map(|t| {
            #[allow(clippy::cast_possible_truncation)]
            let words = t.split_whitespace().count() as u32;
            words * MS_PER_WORD
        })
        .sum();
    total.clamp(MIN_SLIDE_MS, MAX_SLIDE_MS)
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Why a composition could not be turned into a deck.
///
/// Not `Eq`: [`ComposeError::Invalid`] wraps a [`DeckError`], which holds `f64` values.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ComposeError {
    /// A required piece of copy is missing or blank.
    #[error("`{field}` is required and was empty")]
    MissingCopy {
        /// Which field.
        field: &'static str,
    },

    /// A list is shorter than the layout needs.
    #[error("`{field}` needs at least {min} entries, got {found}")]
    TooFew {
        /// Which field.
        field: &'static str,
        /// The minimum.
        min: usize,
        /// What was supplied.
        found: usize,
    },

    /// A list is longer than the layout can show.
    ///
    /// Refused, not truncated: a dropped item makes a countdown skip a number.
    #[error("`{field}` holds at most {max} entries, got {found}")]
    TooMany {
        /// Which field.
        field: &'static str,
        /// The maximum.
        max: usize,
        /// What was supplied.
        found: usize,
    },

    /// A brand palette colour is not a hex value the renderer accepts.
    #[error(transparent)]
    Palette(#[from] BrandError),

    /// The composed deck failed its own validation: a bug in this module, surfaced early.
    #[error("the composed deck is invalid: {0}")]
    Invalid(#[from] DeckError),
}

// ---------------------------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------------------------

/// The colours a composition draws with, derived from a brand palette.
///
/// A palette has three colours (ground, foreground, accent); the other four are mixed between
/// them, so they suit any brand, light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// The page behind everything.
    pub ground: Rgba,
    /// A surface lifted off the ground: card, plate, badge.
    pub raised: Rgba,
    /// Primary text.
    pub ink: Rgba,
    /// Secondary text: eyebrows, sources, already-revealed list items.
    pub muted: Rgba,
    /// The one signal colour, used for one thing per frame.
    pub accent: Rgba,
    /// Text drawn on top of [`Theme::accent`].
    pub on_accent: Rgba,
    /// The outline colour for text over media, where the background is unknown.
    pub outline: Rgba,
}

impl Theme {
    /// Derive a theme from a brand palette.
    ///
    /// # Errors
    ///
    /// [`ComposeError::Palette`] when a palette colour is not hex (scraped values like
    /// `var(--brand)`).
    pub fn from_palette(palette: &Palette) -> Result<Self, ComposeError> {
        palette.validate()?;
        let ground = parse_hex(&palette.bg).unwrap_or(Rgba::BLACK);
        let ink = parse_hex(&palette.fg).unwrap_or(Rgba::WHITE);
        let accent = parse_hex(&palette.accent).unwrap_or(Rgba::WHITE);
        Ok(Self::derive(ground, ink, accent))
    }

    /// The house theme.
    #[must_use]
    pub fn looptake() -> Self {
        Self::derive(
            parse_hex("#0a0a0c").unwrap_or(Rgba::BLACK),
            parse_hex("#f4f4f6").unwrap_or(Rgba::WHITE),
            parse_hex("#5b5bff").unwrap_or(Rgba::WHITE),
        )
    }

    /// Fill in the derived colours from the three a brand supplies.
    #[must_use]
    pub fn derive(ground: Rgba, ink: Rgba, accent: Rgba) -> Self {
        Self {
            ground,
            raised: mix(ground, ink, 12),
            ink,
            muted: mix(ground, ink, 62),
            accent,
            // Black on a light accent, white on a dark one, by Rec. 709 luminance (not lightness).
            on_accent: if accent.luminance() > 150 {
                Rgba::new(10, 10, 12, 255)
            } else {
                Rgba::WHITE
            },
            outline: if ink.luminance() > 128 {
                Rgba::new(0, 0, 0, 255)
            } else {
                Rgba::WHITE
            },
        }
    }

    /// The deck background this theme composes over: a very shallow vertical gradient.
    ///
    /// 12% toward the raised surface: a flat field looks templated, a strong gradient too.
    #[must_use]
    pub fn background(&self) -> Background {
        Background::Gradient {
            color: to_hex(self.ground),
            color_to: to_hex(mix(self.ground, self.raised, 70)),
            angle_deg: 180.0,
        }
    }

    // -- type styles ---------------------------------------------------------------------------

    /// The hook: the largest type in the composition, set tight and heavy.
    #[must_use]
    ///
    /// Outlined and haloed in the ground colour: over the bare ground both vanish, and over a
    /// still they are a scrim that follows the letters, so the text reads on any image without a
    /// box drawn around it.
    pub fn hook(&self) -> TextStyle {
        TextStyle {
            font: FontFamily::Display,
            size_pt: SIZE_HOOK,
            weight: 800,
            line_height: 1.02,
            align: Align::Center,
            color: to_hex(self.ink),
            stroke: Some(to_hex(self.ground)),
            stroke_width: HALO_STROKE_PX,
            background: None,
            pad_px: 0.0,
            radius_px: 0.0,
            transform: TextTransform::None,
            shadow: Some(Shadow {
                dx: 0.0,
                dy: 4.0,
                blur: HALO_BLUR_PX,
                color: to_hex(with_alpha(self.ground, 0xF0)),
            }),
        }
    }

    /// A card headline.
    #[must_use]
    pub fn title(&self) -> TextStyle {
        TextStyle {
            size_pt: SIZE_TITLE,
            line_height: 1.06,
            ..self.hook()
        }
    }

    /// A list item or ranked entry: the display face, so every line on a frame reads at a glance.
    #[must_use]
    pub fn item(&self) -> TextStyle {
        TextStyle {
            size_pt: SIZE_ITEM,
            line_height: 1.08,
            align: Align::Left,
            ..self.hook()
        }
    }

    /// Supporting copy. Full ink and the heavy display face: a light grey line under a headline
    /// reads as a disabled control, and over a still it does not read at all.
    #[must_use]
    pub fn body(&self) -> TextStyle {
        TextStyle {
            size_pt: SIZE_BODY,
            line_height: 1.12,
            ..self.hook()
        }
    }

    /// An eyebrow: small, upper case, accent coloured.
    #[must_use]
    pub fn label(&self) -> TextStyle {
        TextStyle {
            font: FontFamily::Mono,
            size_pt: SIZE_LABEL,
            weight: 600,
            line_height: 1.0,
            color: to_hex(self.accent),
            transform: TextTransform::Upper,
            shadow: None,
            ..self.hook()
        }
    }

    /// A source credit or footnote: the quietest type in the system.
    #[must_use]
    pub fn footnote(&self) -> TextStyle {
        TextStyle {
            font: FontFamily::Mono,
            size_pt: SIZE_LABEL,
            weight: 500,
            line_height: 1.0,
            color: to_hex(self.muted),
            shadow: None,
            ..self.hook()
        }
    }

    /// The number in a stat video: mono, so digits sit on a fixed pitch and the number does not
    /// wobble as it animates.
    #[must_use]
    pub fn number(&self) -> TextStyle {
        TextStyle {
            font: FontFamily::Mono,
            size_pt: SIZE_MEGA,
            weight: 800,
            line_height: 1.0,
            color: to_hex(self.accent),
            ..self.hook()
        }
    }

    /// Put a style on a plate: a padded, rounded background that wraps the measured text.
    ///
    /// Used where text sits over media of unknown colour; a stroke alone is not legible there.
    #[must_use]
    pub fn plated(&self, style: TextStyle) -> TextStyle {
        TextStyle {
            background: Some(to_hex(with_alpha(self.ground, 0xE6))),
            pad_px: 24.0,
            radius_px: 18.0,
            shadow: Some(Shadow {
                dx: 0.0,
                dy: 8.0,
                blur: 28.0,
                color: shadow_hex(self.ground),
            }),
            ..style
        }
    }

    /// Put a style on an accent plate, for the one element per composition that must be looked at
    /// first.
    #[must_use]
    ///
    /// No outline: the plate already separates the text from whatever is behind it.
    pub fn accented(&self, mut style: TextStyle) -> TextStyle {
        style.color = to_hex(self.on_accent);
        style.stroke = None;
        style.stroke_width = 0.0;
        style.background = Some(to_hex(self.accent));
        style.pad_px = 22.0;
        style.radius_px = 16.0;
        style.shadow = Some(Shadow {
            dx: 0.0,
            dy: 8.0,
            blur: 24.0,
            color: shadow_hex(self.ground),
        });
        style
    }

    /// Add an outline, for text that has to survive being drawn over an unknown clip.
    #[must_use]
    pub fn outlined(&self, style: TextStyle) -> TextStyle {
        TextStyle {
            stroke: Some(to_hex(self.outline)),
            stroke_width: 4.0,
            ..style
        }
    }

    /// The karaoke highlight for this theme: the accent, so the spoken word and the frame's key
    /// element share one colour. Captions sit on a dark plate whatever the theme, so an accent too
    /// dark to read there is lightened toward white.
    #[must_use]
    pub fn caption_highlight(&self) -> String {
        let accent = if self.accent.luminance() >= CAPTION_ACCENT_MIN_LUMINANCE {
            self.accent
        } else {
            mix(self.accent, Rgba::WHITE, 45)
        };
        to_hex(with_alpha(accent, 255))
    }

    /// The call to action: hook-sized type on the accent plate, centred. It is the end card's one
    /// element, so it takes the frame's one accent.
    #[must_use]
    pub fn call_to_action(&self) -> TextStyle {
        self.accented(TextStyle {
            line_height: 1.04,
            ..self.hook()
        })
    }

    /// The same style, dimmed: an already-revealed list item, a question that has been answered.
    #[must_use]
    pub fn dimmed(&self, style: TextStyle) -> TextStyle {
        TextStyle {
            color: to_hex(self.muted),
            ..style
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::looptake()
    }
}

/// Width of the ground-coloured outline on composed text, in pixels at 1080.
const HALO_STROKE_PX: f64 = 5.0;

/// Blur of the ground-coloured halo behind composed text, in pixels at 1080: wide enough to darken
/// a busy still between the strokes of a heavy headline.
const HALO_BLUR_PX: f64 = 44.0;

/// Darkest accent, by Rec. 709 luminance, that reads as a highlight on the caption plate.
const CAPTION_ACCENT_MIN_LUMINANCE: u8 = 96;

/// Mix two colours, `percent` of the way from `a` to `b`.
///
/// Integer maths with a rounded divide, so derived colours (and the deck hash) are reproducible.
#[must_use]
pub fn mix(a: Rgba, b: Rgba, percent: u32) -> Rgba {
    let t = percent.min(100);
    let channel = |x: u8, y: u8| -> u8 {
        let v = u32::from(x) * (100 - t) + u32::from(y) * t;
        #[allow(clippy::cast_possible_truncation)] // The quotient is bounded by 255.
        {
            ((v + 50) / 100) as u8
        }
    };
    Rgba::new(
        channel(a.r, b.r),
        channel(a.g, b.g),
        channel(a.b, b.b),
        channel(a.a, b.a),
    )
}

/// A colour with a different alpha.
#[must_use]
pub const fn with_alpha(color: Rgba, alpha: u8) -> Rgba {
    Rgba::new(color.r, color.g, color.b, alpha)
}

/// The shadow colour for a theme: the ground at two thirds alpha.
///
/// Not black: a shadow darker than the ground looks like a hole on a light brand.
fn shadow_hex(ground: Rgba) -> String {
    to_hex(with_alpha(mix(ground, Rgba::BLACK, 40), 0xB0))
}

// ---------------------------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------------------------

/// Everything about a composed deck that is not its copy or its colours.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The frame shape.
    pub ratio: Ratio,
    /// Frames per second. 30, because all three platforms re-encode short-form to 30 anyway and
    /// 60 doubles render cost for something no viewer receives.
    pub fps: u32,
    /// The soundtrack.
    pub audio: Audio,
    /// Burned-in captions.
    pub captions: Captions,
    /// The corner mark.
    pub watermark: Watermark,
}

impl Options {
    /// Defaults for a format, including its natural aspect ratio.
    #[must_use]
    pub fn for_format(format: Format) -> Self {
        Self {
            ratio: format.default_ratio(),
            ..Self::default()
        }
    }

    /// Attach a soundtrack.
    #[must_use]
    pub fn with_audio(mut self, audio: Audio) -> Self {
        self.audio = audio;
        self
    }

    /// Turn the corner mark on.
    #[must_use]
    pub fn with_watermark(mut self, text: impl Into<String>) -> Self {
        self.watermark = Watermark {
            enabled: true,
            text: text.into(),
            logo: None,
        };
        self
    }

    /// Turn burned-in captions off, for a piece with no narration.
    #[must_use]
    pub fn without_captions(mut self) -> Self {
        self.captions.enabled = false;
        self
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ratio: Ratio::R9x16,
            fps: 30,
            audio: Audio::None,
            captions: Captions::default(),
            watermark: Watermark::default(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Building
// ---------------------------------------------------------------------------------------------

/// Assembles slides into a validated deck.
///
/// Owns `start_ms`, contiguity and total duration so no format computes them by hand.
#[derive(Debug)]
pub(crate) struct DeckBuilder {
    slides: Vec<Slide>,
    cursor: u32,
}

impl DeckBuilder {
    pub(crate) fn new() -> Self {
        Self {
            slides: Vec::new(),
            cursor: 0,
        }
    }

    /// Append a slide of `dur_ms`, followed by `transition` into whatever comes next.
    pub(crate) fn push(
        &mut self,
        dur_ms: u32,
        media: Media,
        boxes: Vec<TextBox>,
        transition: Transition,
    ) {
        let dur = dur_ms.clamp(MIN_SLIDE_MS, MAX_SLIDE_MS);
        let start = self.cursor;
        let end = start.saturating_add(dur);
        self.slides.push(Slide {
            start_ms: start,
            end_ms: end,
            media,
            boxes,
            transition,
        });
        self.cursor = end;
    }

    /// Append a slide that holds several beats, each box entering on its own delay, so it may run
    /// past [`MAX_SLIDE_MS`]: the cap is for a frame where nothing changes, and here something
    /// does every beat.
    pub(crate) fn push_beats(
        &mut self,
        dur_ms: u32,
        media: Media,
        boxes: Vec<TextBox>,
        transition: Transition,
    ) {
        let dur = dur_ms.clamp(MIN_SLIDE_MS, MAX_DECK_MS);
        let start = self.cursor;
        let end = start.saturating_add(dur);
        self.slides.push(Slide {
            start_ms: start,
            end_ms: end,
            media,
            boxes,
            transition,
        });
        self.cursor = end;
    }

    /// Close the piece on its call to action, when it has one: one more beat, the action alone on
    /// [`Theme::call_to_action`] in `rect`, popping in with the beat so anchoring lands it on the
    /// words that say it. A long action is set on two even lines ([`balanced`]).
    ///
    /// A cut into it, so the plate lands on a clean frame rather than inside a dissolve. A
    /// presenter's take runs on under it; a still would restart its push-in at the cut, so any
    /// other end beat is on the deck's ground.
    pub(crate) fn end_on(&mut self, cta: Option<String>, theme: &Theme, rect: Rect) {
        let Some(cta) = cta else {
            return;
        };
        let media = match self.slides.last() {
            Some(Slide {
                media: clip @ Media::Clip { .. },
                ..
            }) => clip.clone(),
            _ => Media::None,
        };
        if let Some(last) = self.slides.last_mut() {
            last.transition = CUT;
        }
        let dur_ms = read_ms(&cta);
        self.push(
            dur_ms,
            media,
            vec![boxed(
                CTA_BOX_ID,
                balanced(&cta),
                rect,
                theme.call_to_action(),
                ENTER_STAT,
            )],
            CUT,
        );
    }

    /// Close the deck.
    pub(crate) fn finish(self, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
        self.finish_up_to(theme, options, MAX_SLIDES)
    }

    /// Close the deck, allowing up to `max_slides`.
    ///
    /// The captions highlight in the theme's accent unless the options name a colour.
    pub(crate) fn finish_up_to(
        mut self,
        theme: &Theme,
        options: &Options,
        max_slides: usize,
    ) -> Result<Deck, ComposeError> {
        if self.slides.is_empty() {
            return Err(ComposeError::MissingCopy { field: "slides" });
        }
        if self.slides.len() > max_slides {
            return Err(ComposeError::TooMany {
                field: "slides",
                max: max_slides,
                found: self.slides.len(),
            });
        }

        // A deck shorter than five seconds is a complete view the platform counts as a bounce, so
        // the last slide is extended rather than the piece being published short.
        if self.cursor < MIN_DECK_MS
            && let Some(last) = self.slides.last_mut()
        {
            last.end_ms = last.start_ms + (MIN_DECK_MS - last.start_ms).max(MIN_SLIDE_MS);
            self.cursor = last.end_ms;
        }
        if self.cursor > MAX_DECK_MS {
            return Err(ComposeError::TooMany {
                field: "durationMs",
                max: MAX_DECK_MS as usize,
                found: self.cursor as usize,
            });
        }

        // The last slide's transition leads nowhere, and a dangling `fade` on it is a difference
        // in the content hash for something no frame ever draws.
        if let Some(last) = self.slides.last_mut() {
            last.transition = CUT;
        }

        let mut captions = options.captions.clone();
        if captions.highlight.is_none() {
            captions.highlight = Some(theme.caption_highlight());
        }
        let deck = Deck {
            version: DECK_VERSION,
            ratio: options.ratio,
            duration_ms: self.cursor,
            fps: options.fps,
            background: theme.background(),
            audio: options.audio.clone(),
            slides: self.slides,
            captions,
            watermark: options.watermark.clone(),
            overlays: Vec::new(),
            // The motion here is the house's own, so its hits get the house's sounds.
            sfx: true,
        };
        deck.validate()?;
        Ok(deck)
    }
}

/// One text box.
pub(crate) fn boxed(
    id: impl Into<String>,
    text: impl Into<String>,
    rect: Rect,
    style: TextStyle,
    enter: Enter,
) -> TextBox {
    TextBox {
        id: id.into(),
        text: text.into(),
        rect,
        style,
        enter,
        exit: EXIT_NONE,
    }
}

/// Collapse whitespace and cap the length.
///
/// A stray newline in generated copy would force a line break mid-hook.
#[must_use]
pub fn clean(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_BOX_CHARS {
        return collapsed;
    }
    // Truncated on a word boundary with an ellipsis, so the cut is visibly deliberate rather than
    // looking like the text ran out.
    let mut out = String::with_capacity(MAX_BOX_CHARS);
    for word in collapsed.split(' ') {
        if out.chars().count() + word.chars().count() + 1 > MAX_BOX_CHARS - 1 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.push('\u{2026}');
    out
}

/// Clean a required field, refusing an empty one.
pub(crate) fn required(field: &'static str, text: &str) -> Result<String, ComposeError> {
    let cleaned = clean(text);
    if cleaned.is_empty() {
        Err(ComposeError::MissingCopy { field })
    } else {
        Ok(cleaned)
    }
}

/// Clean an optional field, dropping an empty one.
pub(crate) fn optional(text: Option<&String>) -> Option<String> {
    text.map(|t| clean(t)).filter(|t| !t.is_empty())
}

/// Clean an optional call to action, refusing one longer than [`MAX_CTA_CHARS`].
///
/// Refused, not truncated: a clipped action ("Tap the link to get…") asks for nothing.
pub(crate) fn call_to_action(text: Option<&String>) -> Result<Option<String>, ComposeError> {
    let Some(cta) = optional(text) else {
        return Ok(None);
    };
    let found = cta.chars().count();
    if found > MAX_CTA_CHARS {
        return Err(ComposeError::TooMany {
            field: "cta",
            max: MAX_CTA_CHARS,
            found,
        });
    }
    Ok(Some(cta))
}

/// Clean a list, refusing one that is the wrong length.
pub(crate) fn list(
    field: &'static str,
    items: &[String],
    min: usize,
    max: usize,
) -> Result<Vec<String>, ComposeError> {
    let cleaned: Vec<String> = items
        .iter()
        .map(|item| clean(item))
        .filter(|item| !item.is_empty())
        .collect();
    if cleaned.len() < min {
        return Err(ComposeError::TooFew {
            field,
            min,
            found: cleaned.len(),
        });
    }
    if cleaned.len() > max {
        return Err(ComposeError::TooMany {
            field,
            max,
            found: cleaned.len(),
        });
    }
    Ok(cleaned)
}

/// A rect inside [`CONTENT`], given in fractions **of the content rectangle**.
///
/// Keeps every layout inside the safe area by construction. `stack(0.0, 0.25)` is the top quarter
/// of the readable area, not of the frame.
#[must_use]
pub fn stack(y: f64, h: f64) -> Rect {
    inset_rect(0.0, y, 1.0, h)
}

/// Smallest extent a box may have, as a fraction of the content rectangle.
///
/// [`Deck::validate`] rejects a box with no area.
const MIN_EXTENT: f64 = 0.01;

/// A rect inside [`CONTENT`], in fractions of the content rectangle on both axes.
///
/// The extent is fixed first, then the origin pulled back to `1.0 - extent`, so the box can never
/// end below the safe area.
#[must_use]
pub fn inset_rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    let clamp01 = |v: f64| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let w = clamp01(w).max(MIN_EXTENT);
    let h = clamp01(h).max(MIN_EXTENT);
    let x = clamp01(x).min(1.0 - w);
    let y = clamp01(y).min(1.0 - h);
    Rect {
        x: CONTENT.x + CONTENT.w * x,
        y: CONTENT.y + CONTENT.h * y,
        w: CONTENT.w * w,
        h: CONTENT.h * h,
    }
}

// ---------------------------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------------------------

/// A composition for any of the formats this crate lays out.
///
/// Lets callers hold any format without a match, and lets tests walk every format.
#[derive(Debug, Clone, PartialEq)]
pub enum Composition {
    /// Full-frame typography.
    WallOfText(walloftext::Input),
    /// A stack of cards.
    Slideshow(slideshow::Input),
    /// A presenter keyed onto a backdrop.
    GreenScreen(greenscreen::Input),
    /// A numbered countdown.
    Listicle(listicle::Input),
    /// A tier list.
    Ranking(ranking::Input),
    /// Two panes.
    SplitScreen(splitscreen::Input),
    /// Four panes.
    Grid2x2(grid2x2::Input),
    /// One image resolving out of the dark.
    FadeIn(fadein::Input),
    /// A question and a straight answer.
    AskMeAnything(askmeanything::Input),
    /// One number, animated.
    StatVideo(statvideo::Input),
}

impl Composition {
    /// Which format this is.
    #[must_use]
    pub fn format(&self) -> Format {
        match self {
            Self::WallOfText(_) => Format::WallOfText,
            Self::Slideshow(_) => Format::Slideshow,
            Self::GreenScreen(_) => Format::GreenScreen,
            Self::Listicle(_) => Format::Listicle,
            Self::Ranking(_) => Format::Ranking,
            Self::SplitScreen(_) => Format::SplitScreen,
            Self::Grid2x2(_) => Format::Grid2x2,
            Self::FadeIn(_) => Format::FadeIn,
            Self::AskMeAnything(_) => Format::AskMeAnything,
            Self::StatVideo(_) => Format::StatVideo,
        }
    }

    /// Close the piece on `cta`, on its own end beat, whatever the format.
    #[must_use]
    pub fn with_cta(mut self, cta: impl Into<String>) -> Self {
        let cta = Some(cta.into());
        match &mut self {
            Self::WallOfText(input) => input.cta = cta,
            Self::Slideshow(input) => input.cta = cta,
            Self::GreenScreen(input) => input.cta = cta,
            Self::Listicle(input) => input.cta = cta,
            Self::Ranking(input) => input.cta = cta,
            Self::SplitScreen(input) => input.cta = cta,
            Self::Grid2x2(input) => input.cta = cta,
            Self::FadeIn(input) => input.cta = cta,
            Self::AskMeAnything(input) => input.cta = cta,
            Self::StatVideo(input) => input.cta = cta,
        }
        self
    }

    /// Build the deck.
    ///
    /// # Errors
    ///
    /// [`ComposeError`] for missing or over-long copy, or a deck that fails validation (a bug here).
    pub fn compose(&self, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
        match self {
            Self::WallOfText(input) => walloftext::compose(input, theme, options),
            Self::Slideshow(input) => slideshow::compose(input, theme, options),
            Self::GreenScreen(input) => greenscreen::compose(input, theme, options),
            Self::Listicle(input) => listicle::compose(input, theme, options),
            Self::Ranking(input) => ranking::compose(input, theme, options),
            Self::SplitScreen(input) => splitscreen::compose(input, theme, options),
            Self::Grid2x2(input) => grid2x2::compose(input, theme, options),
            Self::FadeIn(input) => fadein::compose(input, theme, options),
            Self::AskMeAnything(input) => askmeanything::compose(input, theme, options),
            Self::StatVideo(input) => statvideo::compose(input, theme, options),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The call to action the tests close pieces on: as long as one may be, so it wraps.
    const CTA: &str = "Tap the link in our bio to get a pair this week";

    /// One composition per format, with copy that is realistic rather than minimal (a layout only
    /// breaks on text long enough to wrap), then each again closing on [`CTA`].
    pub(crate) fn every_composition() -> Vec<Composition> {
        let plain = without_cta();
        let closed = plain.iter().cloned().map(|c| c.with_cta(CTA));
        plain.iter().cloned().chain(closed).collect()
    }

    /// One composition per format, none with a call to action.
    fn without_cta() -> Vec<Composition> {
        vec![
            Composition::WallOfText(walloftext::Input::new(
                "Nobody tells you this about shipping daily",
                [
                    "The first ten posts do nothing".to_owned(),
                    "The next ninety compound".to_owned(),
                    "Consistency is the whole strategy".to_owned(),
                ],
            )),
            Composition::Slideshow(slideshow::Input::new(
                "Three ways your website is already content",
                [
                    slideshow::Card::new("Your changelog", "Every shipped feature is a post"),
                    slideshow::Card::new("Your docs", "Every how-to is a tutorial nobody watched"),
                    slideshow::Card::new("Your pricing", "Every objection is a hook"),
                ],
            )),
            Composition::GreenScreen(
                greenscreen::Input::new(
                    "Your competitors post daily. You post monthly.",
                    [
                        "They are not better".to_owned(),
                        "They are just consistent".to_owned(),
                    ],
                )
                .with_clip("https://cdn.example/presenter.mp4"),
            ),
            Composition::Listicle(listicle::Input::new(
                "Five hooks that still work in 2026",
                [
                    "The mistake everyone makes".to_owned(),
                    "What nobody tells beginners".to_owned(),
                    "The one metric that matters".to_owned(),
                    "Why your last launch flopped".to_owned(),
                    "Steal this in ten seconds".to_owned(),
                ],
            )),
            Composition::Ranking(ranking::Input::new(
                "Every growth channel, ranked",
                [
                    ranking::Row::new("S", "Short-form video"),
                    ranking::Row::new("A", "Founder-led posting"),
                    ranking::Row::new("B", "Cold email"),
                    ranking::Row::new("C", "Paid search"),
                ],
            )),
            Composition::SplitScreen(splitscreen::Input::new(
                "Before and after, same team",
                "Twelve hours a week on content",
                "Twelve minutes a week on content",
            )),
            Composition::Grid2x2(grid2x2::Input::new(
                "One brief, four videos",
                [
                    "Hook first".to_owned(),
                    "Proof second".to_owned(),
                    "Objection third".to_owned(),
                    "Call to action".to_owned(),
                ],
            )),
            Composition::FadeIn(fadein::Input::new(
                "The tool your marketing team keeps asking for",
            )),
            Composition::AskMeAnything(askmeanything::Input::new(
                "Does posting daily actually work?",
                "Yes, and the first three weeks are the part everybody quits during.",
            )),
            Composition::StatVideo(statvideo::Input::new("312%", "more reach in ninety days")),
        ]
    }

    fn theme() -> Theme {
        Theme::looptake()
    }

    #[test]
    fn every_format_closes_on_its_call_to_action_alone_and_only_when_it_has_one() {
        let theme = theme();
        for composition in without_cta() {
            let format = composition.format();
            let options = Options::for_format(format);
            let plain = composition.compose(&theme, &options).expect("compose");
            assert!(
                plain
                    .slides
                    .iter()
                    .flat_map(|s| &s.boxes)
                    .all(|b| b.id != CTA_BOX_ID),
                "{format} burned in a call to action nobody wrote"
            );

            let deck = composition
                .with_cta(CTA)
                .compose(&theme, &options)
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            assert_eq!(deck.slides.len(), plain.slides.len() + 1, "{format}");
            let (before, end) = (
                &deck.slides[deck.slides.len() - 2],
                &deck.slides[deck.slides.len() - 1],
            );
            assert_eq!(before.transition, CUT, "{format}: a cut into the end beat");
            assert_eq!(
                end.boxes.len(),
                1,
                "{format}: the action has the beat alone"
            );
            let cta = &end.boxes[0];
            assert_eq!(cta.id, CTA_BOX_ID);
            assert_eq!(
                clean(&cta.text),
                CTA,
                "{format}: the same words, maybe on two lines"
            );
            assert_eq!(cta.enter, ENTER_STAT, "{format}: it lands with its beat");
            assert_eq!(cta.style, theme.call_to_action(), "{format}");
            assert_eq!(cta.style.background, Some(to_hex(theme.accent)));
            if format == Format::GreenScreen {
                assert!(
                    cta.rect.y + cta.rect.h <= 0.5,
                    "{format}: off the presenter"
                );
                assert!(matches!(end.media, Media::Clip { .. }), "the take runs on");
            } else {
                assert_eq!(cta.rect, cta_rect(), "{format}");
                assert_eq!(end.media, Media::None, "{format}");
            }
        }
        // The band ends where the captions start.
        let band = cta_rect();
        assert!((band.y + band.h - (CONTENT.y + CONTENT.h * ABOVE_CAPTIONS)).abs() < 1e-9);
    }

    #[test]
    fn a_long_call_to_action_breaks_in_the_middle_rather_than_after_whatever_fits() {
        assert_eq!(balanced("Follow for more"), "Follow for more");
        assert_eq!(balanced("Follow for part two"), "Follow for\npart two");
        assert_eq!(
            balanced("Tap the link to get a pair"),
            "Tap the link\nto get a pair"
        );
        assert_eq!(
            balanced("Follow for the night routine"),
            "Follow for the\nnight routine"
        );
        assert_eq!(
            balanced("Unsubscribeforeverandever"),
            "Unsubscribeforeverandever"
        );
    }

    #[test]
    fn a_call_to_action_too_long_to_read_at_a_glance_is_refused_and_a_blank_one_dropped() {
        let listicle = || without_cta().remove(3);
        assert_eq!(listicle().format(), Format::Listicle);
        let long = "word ".repeat(10);
        assert_eq!(
            listicle()
                .with_cta(long.trim())
                .compose(&theme(), &Options::default()),
            Err(ComposeError::TooMany {
                field: "cta",
                max: MAX_CTA_CHARS,
                found: 49,
            })
        );
        let blank = listicle()
            .with_cta("   ")
            .compose(&theme(), &Options::default())
            .expect("compose");
        let plain = listicle()
            .compose(&theme(), &Options::default())
            .expect("compose");
        assert_eq!(blank, plain);
    }

    #[test]
    fn every_format_composes_a_deck_that_validates() {
        // A layout that produces an invalid deck must fail here, not in a worker after approval.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format} failed to compose: {err}"));
            deck.validate()
                .unwrap_or_else(|err| panic!("{format} produced an invalid deck: {err}"));
            assert!(
                deck.duration_ms >= MIN_DECK_MS,
                "{format} is only {} ms",
                deck.duration_ms
            );
            assert!(!deck.slides.is_empty());
            assert!(
                deck.slides.len() <= MAX_SLIDES,
                "{format} emitted {} slides",
                deck.slides.len()
            );
        }
    }

    #[test]
    fn no_box_of_any_format_strays_into_the_platform_ui() {
        // Bottom 18%: caption overlay. Right 14%: action rail. Our preview does not show them.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            for (index, slide) in deck.slides.iter().enumerate() {
                for text_box in &slide.boxes {
                    let r = text_box.rect;
                    let id = &text_box.id;
                    assert!(
                        r.x >= SAFE_LEFT - 1e-9,
                        "{format} slide {index} `{id}` x={}",
                        r.x
                    );
                    assert!(
                        r.y >= SAFE_TOP - 1e-9,
                        "{format} slide {index} `{id}` y={}",
                        r.y
                    );
                    assert!(
                        r.x + r.w <= CONTENT_RIGHT + 1e-9,
                        "{format} slide {index} `{id}` runs under the action rail: {}",
                        r.x + r.w
                    );
                    assert!(
                        r.y + r.h <= CONTENT_BOTTOM + 1e-9,
                        "{format} slide {index} `{id}` runs under the caption bar: {}",
                        r.y + r.h
                    );
                }
            }
        }
    }

    #[test]
    fn every_format_has_a_hook_box_and_every_copy_of_it_says_the_same() {
        // A/B variant generation replaces every box called `hook`. A format with none produces
        // variants identical to the original; `fadein` holds its claim across two slides.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            let hooks: Vec<&str> = deck
                .slides
                .iter()
                .flat_map(|s| s.boxes.iter())
                .filter(|b| b.id == HOOK_BOX_ID)
                .map(|b| b.text.as_str())
                .collect();
            assert!(!hooks.is_empty(), "{format} has no `{HOOK_BOX_ID}` box");
            assert!(
                hooks.iter().all(|text| *text == hooks[0]),
                "{format}: {hooks:?}"
            );
            assert!(
                deck.slides[0].boxes.iter().any(|b| b.id == HOOK_BOX_ID),
                "{format}: the hook is on the first slide"
            );
        }
    }

    #[test]
    fn the_first_frame_already_shows_the_hook() {
        // Frame 0 is the thumbnail and what a muted autoplay shows first: never blank.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            let plan = crate::timeline::FramePlan::new(&deck).expect("plan");
            let first = plan.frame_with_boxes(&deck, 0);
            let shown: Vec<&str> = first
                .layers
                .iter()
                .flat_map(|layer| {
                    layer
                        .boxes
                        .iter()
                        .filter(|b| b.alpha == 255)
                        .filter_map(|b| deck.slides[layer.slide].boxes.get(b.index))
                })
                .map(|b| b.id.as_str())
                .collect();
            assert!(shown.contains(&HOOK_BOX_ID), "{format} opens on {shown:?}");
        }
    }

    #[test]
    fn captions_highlight_in_the_accent_unless_the_options_say_otherwise() {
        let theme = theme();
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme, &Options::for_format(format))
                .expect("compose");
            assert_eq!(
                deck.captions.highlight.as_deref(),
                Some(theme.caption_highlight().as_str())
            );
        }
        let mut options = Options::default();
        options.captions.highlight = Some("#ffffff".to_owned());
        let deck = every_composition()[0]
            .compose(&theme, &options)
            .expect("compose");
        assert_eq!(deck.captions.highlight.as_deref(), Some("#ffffff"));

        // A navy accent would vanish on the dark caption plate, so it is lightened.
        let navy = Theme::derive(Rgba::BLACK, Rgba::WHITE, Rgba::new(20, 30, 90, 255));
        let lifted = parse_hex(&navy.caption_highlight()).expect("hex");
        assert!(lifted.luminance() > navy.accent.luminance());
    }

    #[test]
    fn composition_is_a_pure_function_of_its_input() {
        // Decks are cached by content hash, so composition must be deterministic.
        for composition in every_composition() {
            let options = Options::for_format(composition.format());
            let a = composition.compose(&theme(), &options).expect("compose");
            let b = composition.compose(&theme(), &options).expect("compose");
            assert_eq!(a, b, "{} is not deterministic", composition.format());
            assert_eq!(a.content_hash(), b.content_hash());
        }
    }

    #[test]
    fn every_format_uses_at_most_three_sizes_from_the_scale() {
        // At most three clearly different sizes.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            for (index, slide) in deck.slides.iter().enumerate() {
                let mut sizes: Vec<u32> = slide
                    .boxes
                    .iter()
                    .map(|b| {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        {
                            b.style.size_pt.round() as u32
                        }
                    })
                    .collect();
                sizes.sort_unstable();
                sizes.dedup();
                assert!(
                    sizes.len() <= 3,
                    "{format} slide {index} mixes {} type sizes: {sizes:?}",
                    sizes.len()
                );
                for pair in sizes.windows(2) {
                    let ratio = f64::from(pair[1]) / f64::from(pair[0]);
                    assert!(
                        ratio >= 1.25,
                        "{format} slide {index}: {}pt and {}pt are too close to read as a decision",
                        pair[0],
                        pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn every_slide_is_long_enough_to_read_and_never_holds_still_too_long() {
        // A slide may run long when its boxes keep arriving (a ranking's board); what must not
        // run long is a stretch where nothing new arrives.
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&theme(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            for (index, slide) in deck.slides.iter().enumerate() {
                let ms = slide.duration_ms();
                assert!(ms >= MIN_SLIDE_MS, "{format} slide {index} is {ms} ms");
                let mut moments: Vec<u32> = slide.boxes.iter().map(|b| b.enter.at_ms).collect();
                moments.extend([0, ms]);
                moments.sort_unstable();
                for pair in moments.windows(2) {
                    let still = pair[1] - pair[0];
                    assert!(
                        still <= MAX_SLIDE_MS,
                        "{format} slide {index} holds still for {still} ms"
                    );
                }
                assert!(
                    slide.boxes.iter().all(|b| b.enter.at_ms < ms),
                    "{format} slide {index} has a box that never enters"
                );
            }
        }
    }

    #[test]
    fn a_theme_derived_from_a_light_brand_keeps_its_text_readable() {
        // Derived colours must work for a light brand too.
        let light = Palette {
            bg: "#ffffff".to_owned(),
            fg: "#101014".to_owned(),
            accent: "#ffd166".to_owned(),
        };
        let theme = Theme::from_palette(&light).expect("valid palette");
        assert!(theme.ink.luminance() < theme.ground.luminance());
        assert!(theme.muted.luminance() < theme.ground.luminance());
        assert!(theme.muted.luminance() > theme.ink.luminance());
        assert_eq!(
            theme.on_accent.luminance(),
            10,
            "black text on a bright yellow accent"
        );
        // The outline must contrast with the ink, not match it.
        assert_eq!(
            theme.outline.luminance(),
            255,
            "dark ink needs a light outline"
        );
        assert_eq!(
            Theme::looptake().outline.luminance(),
            0,
            "and light ink a dark one"
        );

        let dark = Theme::looptake();
        assert!(dark.ink.luminance() > dark.ground.luminance());
        assert_eq!(
            dark.on_accent,
            Rgba::WHITE,
            "white text on a dark blue accent"
        );
    }

    #[test]
    fn an_unparseable_palette_is_refused_rather_than_substituted() {
        let broken = Palette {
            bg: "var(--brand-bg)".to_owned(),
            fg: "#ffffff".to_owned(),
            accent: "#5b5bff".to_owned(),
        };
        assert!(matches!(
            Theme::from_palette(&broken),
            Err(ComposeError::Palette(_))
        ));
    }

    #[test]
    fn cleaning_copy_collapses_whitespace_and_truncates_on_a_word_boundary() {
        assert_eq!(clean("  two   words \n here "), "two words here");
        assert_eq!(clean(""), "");
        let long = "word ".repeat(100);
        let cleaned = clean(&long);
        assert!(cleaned.chars().count() <= MAX_BOX_CHARS);
        assert!(cleaned.ends_with('\u{2026}'));
        assert!(
            !cleaned.contains("wor\u{2026}"),
            "the cut must land between words"
        );
    }

    #[test]
    fn a_list_that_is_the_wrong_length_is_refused_rather_than_truncated() {
        // Dropping the sixth item of a five-item layout publishes a countdown that skips a number.
        let five: Vec<String> = (0..5).map(|i| format!("item {i}")).collect();
        assert!(list("items", &five, 3, 5).is_ok());
        assert_eq!(
            list("items", &five, 6, 8),
            Err(ComposeError::TooFew {
                field: "items",
                min: 6,
                found: 5
            })
        );
        assert_eq!(
            list("items", &five, 1, 4),
            Err(ComposeError::TooMany {
                field: "items",
                max: 4,
                found: 5
            })
        );
        // Blank entries are dropped before counting.
        let with_blank = vec!["a".to_owned(), "   ".to_owned(), "b".to_owned()];
        assert_eq!(
            list("items", &with_blank, 2, 2).expect("two"),
            vec!["a", "b"]
        );
    }

    #[test]
    fn reading_time_scales_with_the_words_and_stays_inside_the_clamps() {
        assert_eq!(read_ms(""), MIN_SLIDE_MS);
        assert_eq!(
            read_ms("one two three"),
            MIN_SLIDE_MS,
            "short copy still needs a beat"
        );
        assert!(read_ms(&"word ".repeat(10)) > MIN_SLIDE_MS);
        assert_eq!(read_ms(&"word ".repeat(100)), MAX_SLIDE_MS);
    }

    #[test]
    fn the_content_rectangle_clears_both_platform_overlays_exactly() {
        assert!((CONTENT.x + CONTENT.w - CONTENT_RIGHT).abs() < 1e-9);
        assert!((CONTENT.y + CONTENT.h - CONTENT_BOTTOM).abs() < 1e-9);
        assert!(CONTENT.is_inside_frame());

        // And the helper that every layout positions with cannot leave it.
        for (x, y, w, h) in [
            (0.0, 0.0, 1.0, 1.0),
            (0.5, 0.5, 0.9, 0.9),
            (-1.0, 2.0, 5.0, 5.0),
        ] {
            let rect = inset_rect(x, y, w, h);
            assert!(rect.is_inside_frame(), "{rect:?}");
            assert!(rect.x >= CONTENT.x - 1e-9);
            assert!(rect.y >= CONTENT.y - 1e-9);
            assert!(rect.x + rect.w <= CONTENT_RIGHT + 1e-9, "{rect:?}");
            assert!(rect.y + rect.h <= CONTENT_BOTTOM + 1e-9, "{rect:?}");
        }
    }

    #[test]
    fn mixing_is_integer_and_symmetric() {
        let a = Rgba::new(0, 0, 0, 255);
        let b = Rgba::new(255, 255, 255, 255);
        assert_eq!(mix(a, b, 0), a);
        assert_eq!(mix(a, b, 100), b);
        assert_eq!(mix(a, b, 50), Rgba::new(128, 128, 128, 255));
        assert_eq!(mix(a, b, 50), mix(b, a, 50));
        assert_eq!(mix(a, b, 150), b, "an out-of-range percentage clamps");
    }

    #[test]
    fn the_last_slide_never_carries_a_transition_to_nowhere() {
        // It would change the deck's content hash without changing a single frame.
        for composition in every_composition() {
            let deck = composition
                .compose(&theme(), &Options::for_format(composition.format()))
                .expect("compose");
            let last = deck.slides.last().expect("at least one slide");
            assert_eq!(last.transition, CUT, "{}", composition.format());
        }
    }
}
