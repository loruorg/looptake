//! Colour parsing and the integer compositing every glyph pixel goes through.
//!
//! Glyph coverage from `fontdue` is composited here in integers (exact [`div255`]) so results do
//! not vary by machine. Blending is in sRGB, not linear light, to match browsers and design tools.

/// A straight (non-premultiplied) 8-bit sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 opaque.
    pub a: u8,
}

impl Rgba {
    /// Fully transparent.
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    /// Opaque black.
    pub const BLACK: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    /// Opaque white.
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };

    /// Build from components.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Whether this colour would draw nothing.
    #[must_use]
    pub const fn is_invisible(self) -> bool {
        self.a == 0
    }

    /// The `tiny-skia` equivalent, for the paths that do go through its rasteriser.
    #[must_use]
    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }

    /// Relative luminance, 0..=255, by the Rec. 709 coefficients scaled to integers.
    ///
    /// Coefficients `(2126, 7152, 722)/10000` in `u32`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // The sum is bounded by 255 * 10000 / 10000.
    pub const fn luminance(self) -> u8 {
        let sum = 2126 * self.r as u32 + 7152 * self.g as u32 + 722 * self.b as u32;
        (sum / 10_000) as u8
    }
}

/// Parse one of the four hex forms `looptake_core::deck::is_hex_color` accepts.
///
///
/// `None` on anything else, never a fallback: decks are validated before they get here.
#[must_use]
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let digits = s.strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |i: usize| -> Option<u8> {
        digits
            .as_bytes()
            .get(i)
            .and_then(|b| char::from(*b).to_digit(16))
            .map(|d| {
                #[allow(clippy::cast_possible_truncation)] // A hex digit is 0..=15.
                {
                    d as u8
                }
            })
    };
    let pair = |i: usize| -> Option<u8> { Some(nib(i)? << 4 | nib(i + 1)?) };
    let dup = |i: usize| -> Option<u8> {
        let d = nib(i)?;
        Some(d << 4 | d)
    };

    match digits.len() {
        3 => Some(Rgba::new(dup(0)?, dup(1)?, dup(2)?, 255)),
        4 => Some(Rgba::new(dup(0)?, dup(1)?, dup(2)?, dup(3)?)),
        6 => Some(Rgba::new(pair(0)?, pair(2)?, pair(4)?, 255)),
        8 => Some(Rgba::new(pair(0)?, pair(2)?, pair(4)?, pair(6)?)),
        _ => None,
    }
}

/// Render a colour back to the `#rrggbb` / `#rrggbbaa` form a deck stores.
#[must_use]
pub fn to_hex(c: Rgba) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
    }
}

/// Divide by 255 with correct rounding, in integers.
///
/// Truncating would darken anti-aliased edges over several composites. Uses
/// `(v + 128 + ((v + 128) >> 8)) >> 8`, exact for `v` in `0..=255*255`.
#[must_use]
pub const fn div255(v: u32) -> u32 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

/// Source-over one premultiplied colour onto one premultiplied destination pixel.
///
/// `dst` is premultiplied `[r, g, b, a]`, `tiny_skia::Pixmap`'s layout.
#[allow(clippy::cast_possible_truncation)] // Every term below is bounded by 255 by construction.
pub fn src_over(dst: &mut [u8], src: [u8; 4]) {
    let inv = 255 - u32::from(src[3]);
    for i in 0..4 {
        let d = u32::from(dst[i]);
        dst[i] = (u32::from(src[i]) + div255(d * inv)) as u8;
    }
}

/// Premultiply a straight colour by a coverage value.
///
/// Coverage and alpha multiply: a 50%-alpha shadow under a 50% edge lands at 25%.
#[must_use]
#[allow(clippy::cast_possible_truncation)] // Products are divided back down by 255 first.
pub fn premultiply(color: Rgba, coverage: u8) -> [u8; 4] {
    let a = div255(u32::from(color.a) * u32::from(coverage));
    [
        div255(u32::from(color.r) * a) as u8,
        div255(u32::from(color.g) * a) as u8,
        div255(u32::from(color.b) * a) as u8,
        a as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hex_form_the_deck_validator_accepts_parses_here() {
        assert_eq!(parse_hex("#fff"), Some(Rgba::new(255, 255, 255, 255)));
        assert_eq!(parse_hex("#0a0a0c"), Some(Rgba::new(10, 10, 12, 255)));
        assert_eq!(parse_hex("#00000099"), Some(Rgba::new(0, 0, 0, 0x99)));
        assert_eq!(parse_hex("#f008"), Some(Rgba::new(255, 0, 0, 0x88)));
    }

    #[test]
    fn anything_else_is_none_rather_than_a_substituted_colour() {
        for bad in ["fff", "#ff", "#fffff", "#gggggg", "", "#", "rgb(1,2,3)"] {
            assert_eq!(parse_hex(bad), None, "{bad:?} must not parse");
        }
    }

    #[test]
    fn hex_round_trips_through_both_forms() {
        for s in ["#0a0a0c", "#5b5bff", "#00e5a0cc"] {
            let parsed = parse_hex(s).expect("valid");
            assert_eq!(to_hex(parsed), s);
        }
        // The short forms expand, so they round-trip to the long form rather than to themselves.
        assert_eq!(to_hex(parse_hex("#fff").expect("valid")), "#ffffff");
    }

    #[test]
    fn div255_rounds_rather_than_truncating() {
        for v in 0..=255u32 * 255 {
            let exact = (f64::from(v) / 255.0).round();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let exact = exact as u32;
            assert_eq!(div255(v), exact, "div255({v})");
        }
    }

    #[test]
    fn compositing_opaque_over_anything_replaces_it() {
        let mut dst = [10u8, 20, 30, 255];
        src_over(&mut dst, premultiply(Rgba::WHITE, 255));
        assert_eq!(dst, [255, 255, 255, 255]);
    }

    #[test]
    fn compositing_zero_coverage_changes_nothing() {
        let mut dst = [10u8, 20, 30, 40];
        let before = dst;
        src_over(&mut dst, premultiply(Rgba::WHITE, 0));
        assert_eq!(dst, before);
    }

    #[test]
    fn half_coverage_of_white_over_black_lands_at_half() {
        let mut dst = [0u8, 0, 0, 255];
        src_over(&mut dst, premultiply(Rgba::WHITE, 128));
        assert_eq!(
            dst,
            [128, 128, 128, 255],
            "a 128/255 edge must stay at 128, not drift"
        );
    }

    #[test]
    fn coverage_and_colour_alpha_multiply() {
        // A 50%-alpha shadow at a 50%-covered glyph edge is 25% ink, not 50%.
        let half_alpha = Rgba::new(0, 0, 0, 128);
        let px = premultiply(half_alpha, 128);
        assert_eq!(px[3], 64);
    }

    #[test]
    fn a_premultiplied_pixel_never_exceeds_its_own_alpha() {
        // Violating this produces colours brighter than white after the next composite, which
        // tiny-skia reads as a corrupt pixmap.
        for a in 0..=255u8 {
            for c in [0u8, 1, 127, 128, 254, 255] {
                let px = premultiply(Rgba::new(c, c, c, a), 255);
                assert!(px[0] <= px[3], "c={c} a={a} gave {px:?}");
            }
        }
    }

    #[test]
    fn luminance_orders_the_brand_palette_the_way_the_eye_does() {
        let bg = parse_hex("#0a0a0c").expect("valid");
        let accent = parse_hex("#5b5bff").expect("valid");
        let fg = parse_hex("#f4f4f6").expect("valid");
        assert!(bg.luminance() < accent.luminance());
        assert!(accent.luminance() < fg.luminance());
        assert_eq!(Rgba::WHITE.luminance(), 255);
    }
}
