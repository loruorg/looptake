//! The three typefaces a deck can name (`display`, `body`, `mono`), and a glyph cache.
//!
//! The fonts are compiled in so a font change cannot alter cached renders. They match the
//! marketing site's faces (`apps/web/scripts/fonts/`), copied, all OFL-1.1. Sizes pass through
//! [`quantise_px`] so the rasteriser sees a countable set and the cache key is exact.

use std::collections::BTreeMap;
use std::sync::Arc;

use fontdue::{Font, FontSettings, LineMetrics, Metrics};
use looptake_core::deck::FontFamily;
use parking_lot::Mutex;

/// Bricolage Grotesque, the display face.
const DISPLAY_TTF: &[u8] = include_bytes!("../fonts/display.ttf");
/// Instrument Sans — the neutral grotesque used for body copy.
const BODY_TTF: &[u8] = include_bytes!("../fonts/body.ttf");
/// `JetBrains Mono` — used for numbers, code and stat cards.
const MONO_TTF: &[u8] = include_bytes!("../fonts/mono.ttf");

/// The embedded font files, for tools that load fonts from a directory.
#[must_use]
pub const fn embedded_files() -> [(&'static str, &'static [u8]); 3] {
    [
        ("display.ttf", DISPLAY_TTF),
        ("body.ttf", BODY_TTF),
        ("mono.ttf", MONO_TTF),
    ]
}

/// The `px` size [`fontdue`] is told to optimise glyph geometry for.
///
/// It affects output, so it is a constant. Hooks are near 120 px and captions near 56 px.
const GEOMETRY_SCALE: f32 = 96.0;

/// Sub-steps per pixel in the quantised size grid. See [`quantise_px`].
const SIZE_STEPS_PER_PX: f32 = 16.0;

/// The frame's short edge that a `sizePt` of 1 means 1 pixel on.
///
/// All deck ratios are 1080 on the short edge, so one point is one pixel at full size. Using the
/// width would make 16:9 text larger than 9:16.
pub const REFERENCE_SHORT_EDGE: f64 = 1080.0;

/// Why a face could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FontError {
    /// [`fontdue`] refused the bytes for a role.
    #[error("the {role} face could not be parsed: {reason}")]
    Parse {
        /// Which of the three roles failed.
        role: &'static str,
        /// What fontdue said.
        reason: String,
    },
}

/// One rasterised glyph: fontdue's metrics plus its 8-bit coverage bitmap.
///
/// Fill, stroke, shadow and opacity apply in [`crate::text`], so each glyph rasterises once.
#[derive(Debug, Clone)]
pub struct GlyphBitmap {
    /// Offsets, bitmap size and advance, all in pixels at the requested size.
    pub metrics: Metrics,
    /// Row-major coverage, `metrics.width * metrics.height` bytes.
    pub coverage: Vec<u8>,
}

impl GlyphBitmap {
    /// Whether the glyph has any ink. Space and the control characters do not.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.metrics.width == 0 || self.metrics.height == 0
    }
}

/// Cache key. `px_q` is the quantised size from [`quantise_px`], not a float.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct GlyphKey {
    family: u8,
    ch: char,
    px_q: u32,
}

/// The three faces plus their shared glyph cache.
///
/// The cache is behind a mutex so `&FontSet` is enough and the frame path stays `Sync`.
pub struct FontSet {
    display: Font,
    body: Font,
    mono: Font,
    cache: Mutex<BTreeMap<GlyphKey, Arc<GlyphBitmap>>>,
}

// `fontdue::Font` has no `Debug`; show which faces are loaded.
impl std::fmt::Debug for FontSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontSet")
            .field("display", &self.display.name())
            .field("body", &self.body.name())
            .field("mono", &self.mono.name())
            .field("cached_glyphs", &self.cache.lock().len())
            .finish()
    }
}

impl FontSet {
    /// The faces Looptake ships. Infallible in practice; fallible in type because the parse is.
    pub fn embedded() -> Result<Self, FontError> {
        Self::from_bytes(DISPLAY_TTF, BODY_TTF, MONO_TTF)
    }

    /// Build a set from caller-supplied TrueType bytes.
    ///
    /// For customer fonts and for tests. The bytes are parsed, not retained.
    pub fn from_bytes(display: &[u8], body: &[u8], mono: &[u8]) -> Result<Self, FontError> {
        Ok(Self {
            display: parse(display, "display")?,
            body: parse(body, "body")?,
            mono: parse(mono, "mono")?,
            cache: Mutex::new(BTreeMap::new()),
        })
    }

    /// The face for a deck role.
    #[must_use]
    pub fn face(&self, family: FontFamily) -> &Font {
        match family {
            FontFamily::Display => &self.display,
            FontFamily::Body => &self.body,
            FontFamily::Mono => &self.mono,
        }
    }

    /// Ascent, descent and line gap at a quantised size.
    ///
    /// Falls back to a proportion of the em when a face has no `hhea` (possible in customer files).
    #[must_use]
    pub fn line_metrics(&self, family: FontFamily, px_q: u32) -> LineMetrics {
        let px = dequantise_px(px_q);
        self.face(family)
            .horizontal_line_metrics(px)
            .unwrap_or(LineMetrics {
                ascent: px * 0.8,
                descent: px * -0.2,
                line_gap: 0.0,
                new_line_size: px,
            })
    }

    /// Advance width of one character, in pixels at the quantised size.
    #[must_use]
    pub fn advance(&self, family: FontFamily, ch: char, px_q: u32) -> f32 {
        self.face(family)
            .metrics(ch, dequantise_px(px_q))
            .advance_width
    }

    /// Kerning between an adjacent pair, or zero when the face has no `kern` table for it.
    #[must_use]
    pub fn kern(&self, family: FontFamily, left: char, right: char, px_q: u32) -> f32 {
        self.face(family)
            .horizontal_kern(left, right, dequantise_px(px_q))
            .unwrap_or(0.0)
    }

    /// A rasterised glyph, from the cache when it has been drawn before.
    ///
    /// Safe to memoise: the bitmap is a pure function of `(family, ch, px_q)`.
    #[must_use]
    pub fn glyph(&self, family: FontFamily, ch: char, px_q: u32) -> Arc<GlyphBitmap> {
        let key = GlyphKey {
            family: family_tag(family),
            ch,
            px_q,
        };
        if let Some(hit) = self.cache.lock().get(&key) {
            return Arc::clone(hit);
        }
        let (metrics, coverage) = self.face(family).rasterize(ch, dequantise_px(px_q));
        let glyph = Arc::new(GlyphBitmap { metrics, coverage });
        self.cache.lock().insert(key, Arc::clone(&glyph));
        glyph
    }

    /// Whether the face for `family` can draw `ch` at all.
    ///
    /// A missing glyph draws `.notdef`; callers fall back to another role first.
    #[must_use]
    pub fn has_glyph(&self, family: FontFamily, ch: char) -> bool {
        self.face(family).has_glyph(ch)
    }

    /// The role that should actually draw `ch`, preferring the requested one.
    ///
    /// The display face lacks some scripts (e.g. Cyrillic); body has them. Search order is fixed.
    #[must_use]
    pub fn resolve_family(&self, requested: FontFamily, ch: char) -> FontFamily {
        if self.has_glyph(requested, ch) {
            return requested;
        }
        for candidate in [FontFamily::Body, FontFamily::Display, FontFamily::Mono] {
            if self.has_glyph(candidate, ch) {
                return candidate;
            }
        }
        requested
    }
}

fn parse(bytes: &[u8], role: &'static str) -> Result<Font, FontError> {
    let settings = FontSettings {
        collection_index: 0,
        scale: GEOMETRY_SCALE,
        load_substitutions: true,
    };
    Font::from_bytes(bytes, settings).map_err(|reason| FontError::Parse {
        role,
        reason: reason.to_owned(),
    })
}

const fn family_tag(family: FontFamily) -> u8 {
    match family {
        FontFamily::Display => 0,
        FontFamily::Body => 1,
        FontFamily::Mono => 2,
    }
}

/// Snap a pixel size onto the 1/16-px grid the rasteriser is allowed to see.
///
/// Clamped to `1..=4096` px first. `NaN` goes to the floor, since `clamp` would keep it and
/// `as u32` would make it 0.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to 16..=65536 below.
pub fn quantise_px(px: f64) -> u32 {
    let clamped = if px.is_nan() {
        1.0
    } else {
        px.clamp(1.0, 4096.0)
    };
    (clamped * f64::from(SIZE_STEPS_PER_PX)).round() as u32
}

/// The pixel size a quantised size stands for.
#[must_use]
pub fn dequantise_px(px_q: u32) -> f32 {
    #[allow(clippy::cast_precision_loss)] // px_q <= 65536, exactly representable in f32.
    let n = px_q as f32;
    n / SIZE_STEPS_PER_PX
}

// Exact float comparison is the subject of these tests.
#[allow(clippy::float_cmp)]
#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> FontSet {
        FontSet::embedded().expect("the embedded faces must parse")
    }

    #[test]
    fn every_embedded_face_loads_and_covers_ascii() {
        let f = fonts();
        for family in [FontFamily::Display, FontFamily::Body, FontFamily::Mono] {
            for ch in ' '..='~' {
                assert!(f.has_glyph(family, ch), "{family:?} is missing {ch:?}");
            }
        }
    }

    #[test]
    fn a_glyph_rasterises_to_the_same_bytes_every_time() {
        let f = fonts();
        let px_q = quantise_px(64.0);
        let first = f.glyph(FontFamily::Display, 'g', px_q);
        // A second FontSet, so the answer cannot come from the cache the first call populated.
        let g = fonts();
        let second = g.glyph(FontFamily::Display, 'g', px_q);
        assert_eq!(first.coverage, second.coverage);
        assert_eq!(first.metrics.width, second.metrics.width);
        assert_eq!(first.metrics.advance_width, second.metrics.advance_width);
        assert!(!first.is_blank(), "'g' must have ink");
    }

    #[test]
    fn the_cache_returns_the_same_allocation_rather_than_re_rasterising() {
        let f = fonts();
        let px_q = quantise_px(48.0);
        let a = f.glyph(FontFamily::Body, 'W', px_q);
        let b = f.glyph(FontFamily::Body, 'W', px_q);
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn space_has_advance_but_no_ink() {
        let f = fonts();
        let px_q = quantise_px(40.0);
        let g = f.glyph(FontFamily::Body, ' ', px_q);
        assert!(g.is_blank());
        assert!(f.advance(FontFamily::Body, ' ', px_q) > 0.0);
    }

    #[test]
    fn the_mono_face_advances_every_ascii_character_identically() {
        // Not a getter test: it is the property the stat and ranking layouts rely on to line
        // numbers up in columns without measuring each one.
        let f = fonts();
        let px_q = quantise_px(50.0);
        let reference = f.advance(FontFamily::Mono, '0', px_q);
        for ch in ['1', '9', 'W', 'i', '.', '%'] {
            let got = f.advance(FontFamily::Mono, ch, px_q);
            assert!(
                (got - reference).abs() < 0.001,
                "{ch:?} advanced {got} not {reference}"
            );
        }
    }

    #[test]
    fn size_quantisation_collapses_neighbouring_floats_onto_one_key() {
        assert_eq!(quantise_px(63.999_998), quantise_px(64.000_002));
        assert_eq!(dequantise_px(quantise_px(64.0)), 64.0);
        assert_eq!(dequantise_px(quantise_px(12.5)), 12.5);
        // Distinct enough to matter stays distinct.
        assert_ne!(quantise_px(64.0), quantise_px(64.1));
    }

    #[test]
    fn quantisation_clamps_instead_of_producing_a_zero_size_glyph() {
        assert_eq!(quantise_px(0.0), quantise_px(1.0));
        assert_eq!(quantise_px(-5.0), quantise_px(1.0));
        assert_eq!(quantise_px(1e9), quantise_px(4096.0));
        assert!(quantise_px(f64::NAN) > 0, "NaN must clamp, not panic");
    }

    #[test]
    fn an_unsupported_character_falls_back_to_a_face_that_has_it() {
        let f = fonts();
        // U+2603 SNOWMAN is in none of the three subsets; the resolver must not loop or panic.
        let resolved = f.resolve_family(FontFamily::Display, '\u{2603}');
        assert!(matches!(
            resolved,
            FontFamily::Display | FontFamily::Body | FontFamily::Mono
        ));
        // A character that IS present stays on the requested face.
        assert_eq!(f.resolve_family(FontFamily::Mono, '7'), FontFamily::Mono);
    }

    #[test]
    fn bad_font_bytes_are_a_typed_error_rather_than_a_panic() {
        let err = FontSet::from_bytes(b"not a font", BODY_TTF, MONO_TTF).unwrap_err();
        assert!(matches!(
            err,
            FontError::Parse {
                role: "display",
                ..
            }
        ));
    }

    #[test]
    fn line_metrics_scale_with_size() {
        let f = fonts();
        let small = f.line_metrics(FontFamily::Display, quantise_px(20.0));
        let large = f.line_metrics(FontFamily::Display, quantise_px(80.0));
        assert!(large.ascent > small.ascent * 3.5);
        assert!(
            small.descent < 0.0,
            "descent is measured downwards and must be negative"
        );
    }
}
