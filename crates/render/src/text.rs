//! Text layout and glyph rasterisation: `&str` + [`TextStyle`] + rect → [`TextLayout`] (pure) →
//! [`TextTile`] (RGBA patch drawn at an integer offset).
//!
//! Deterministic: advances sum in fixed point, baselines and pen positions are whole pixels, and
//! line breaking uses a frozen [`grapheme`] table. [`layout`] auto-fits to the largest
//! quarter-point size that fits, down to [`MIN_AUTO_FIT_PT`], then flags [`TextLayout::overflows`].

use looptake_core::deck::{Align, FontFamily, TextStyle, TextTransform};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::color::{Rgba, parse_hex, premultiply, src_over};
use crate::fonts::{FontSet, dequantise_px, quantise_px};

/// Sub-pixel units per pixel in the fixed-point advance accumulator.
///
/// 64 (the `FreeType` convention) keeps `advance * 64` exact in `i64`.
const FX: i64 = 64;

/// The smallest type size auto-fit will shrink to, in points at the reference resolution.
///
/// About a phone's UI label size at 1080 wide; smaller is not legible.
pub const MIN_AUTO_FIT_PT: f64 = 14.0;

/// Auto-fit searches on a quarter-point grid.
///
/// About eight layout passes for a 64pt box.
const AUTO_FIT_STEPS_PER_PT: f64 = 4.0;

/// An axis-aligned rectangle in whole device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PxRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

impl PxRect {
    /// Build from a deck's normalised rect at a given frame size.
    ///
    /// Rounds once, here, from the `f64` coordinates.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Frame dimensions are bounded by 4096.
    pub fn from_deck(rect: looptake_core::deck::Rect, width: u32, height: u32) -> Self {
        let (x, y, w, h) = rect.to_pixels(width, height);
        Self {
            x: x as i32,
            y: y as i32,
            w: w as i32,
            h: h as i32,
        }
    }

    /// Right edge, exclusive.
    #[must_use]
    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    /// Bottom edge, exclusive.
    #[must_use]
    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    /// The smallest rect containing both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.w <= 0 || self.h <= 0 {
            return other;
        }
        if other.w <= 0 || other.h <= 0 {
            return self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: self.right().max(other.right()) - x,
            h: self.bottom().max(other.bottom()) - y,
        }
    }

    /// Grow on every side by `n` pixels.
    #[must_use]
    pub const fn inflate(self, n: i32) -> Self {
        Self {
            x: self.x - n,
            y: self.y - n,
            w: self.w + 2 * n,
            h: self.h + 2 * n,
        }
    }
}

/// One glyph, positioned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaidGlyph {
    /// The character. Ligature substitution is not applied — see the module header.
    pub ch: char,
    /// Which face actually carries it, after fallback.
    pub family: FontFamily,
    /// Pen origin, snapped to a whole pixel.
    pub x_px: i32,
}

/// One line of laid-out text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaidLine {
    /// The line's text, after the case transform and line breaking.
    pub text: String,
    /// Measured advance width, excluding any trailing space.
    pub width_px: i32,
    /// Left edge after alignment.
    pub x_px: i32,
    /// Baseline, snapped to a whole pixel.
    pub baseline_px: i32,
    /// Positioned glyphs, in reading order.
    pub glyphs: Vec<LaidGlyph>,
}

/// A complete text layout, ready to rasterise or to measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLayout {
    /// The quantised size the layout settled on. See [`crate::fonts::quantise_px`].
    pub px_q: u32,
    /// The face the style asked for, before per-character fallback.
    pub family: FontFamily,
    /// Baseline-to-baseline distance in whole pixels.
    pub line_step_px: i32,
    /// Ascent above the baseline, in whole pixels.
    pub ascent_px: i32,
    /// Descent below the baseline, in whole pixels (positive).
    pub descent_px: i32,
    /// The laid-out lines.
    pub lines: Vec<LaidLine>,
    /// The tight box around the text: first ascender top to last descender bottom.
    pub block: PxRect,
    /// True when even [`MIN_AUTO_FIT_PT`] did not fit the rect.
    pub overflows: bool,
}

impl TextLayout {
    /// Whether there is anything to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.glyphs.is_empty())
    }

    /// Total glyph count, which is what the typewriter reveal counts against.
    #[must_use]
    pub fn glyph_count(&self) -> usize {
        self.lines.iter().map(|l| l.glyphs.len()).sum()
    }
}

/// Lay text out inside a pixel rect at the largest size that fits.
///
/// `scale` is the frame's short edge over [`REFERENCE_SHORT_EDGE`] (0.5 for a half-size preview).
/// Every pixel measure in the style is multiplied by it.
#[must_use]
pub fn layout(
    fonts: &FontSet,
    text: &str,
    style: &TextStyle,
    rect: PxRect,
    scale: f64,
) -> TextLayout {
    let transformed = apply_transform(text, style.transform);
    let requested_px = style.size_pt * scale;
    let floor_px = (MIN_AUTO_FIT_PT * scale).min(requested_px);

    let lo = size_step(floor_px, style.line_height);
    let hi = size_step(requested_px, style.line_height);

    // Binary search on the integer quarter-point grid; layout size is monotonic in type size.
    let mut best: Option<TextLayout> = None;
    let (mut low, mut high) = (lo, hi);
    while low <= high {
        let mid = low + (high - low) / 2;
        let candidate = layout_at(fonts, &transformed, style, rect, step_to_px(mid, scale));
        if fits(&candidate, rect) {
            best = Some(candidate);
            low = mid + 1;
        } else {
            if mid == lo {
                break;
            }
            high = mid - 1;
        }
    }

    best.unwrap_or_else(|| {
        // Nothing fit, not even the floor. Lay out at the floor and say so; the compositor will
        // draw it and the caller can log the overflow against the generation that produced it.
        let mut fallback = layout_at(fonts, &transformed, style, rect, step_to_px(lo, scale));
        fallback.overflows = true;
        fallback
    })
}

fn fits(layout: &TextLayout, rect: PxRect) -> bool {
    layout.block.h <= rect.h && layout.lines.iter().all(|l| l.width_px <= rect.w)
}

/// Quantise a pixel size onto the auto-fit search grid.
///
/// The grid is in points, so a preview picks the same relative size as the full render.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Bounded by 4096 * 4.
fn size_step(px: f64, _line_height: f64) -> u32 {
    (px.max(1.0) * AUTO_FIT_STEPS_PER_PT).round() as u32
}

fn step_to_px(step: u32, _scale: f64) -> f64 {
    f64::from(step) / AUTO_FIT_STEPS_PER_PT
}

fn apply_transform(text: &str, transform: TextTransform) -> String {
    match transform {
        TextTransform::None => text.to_owned(),
        // Unicode-aware, so "straße" becomes "STRASSE" and not "STRAßE". The Rust tables are
        // frozen per toolchain, which is a build input like any other.
        TextTransform::Upper => text.to_uppercase(),
    }
}

fn layout_at(fonts: &FontSet, text: &str, style: &TextStyle, rect: PxRect, px: f64) -> TextLayout {
    let px_q = quantise_px(px);
    let family = style.font;
    let metrics = fonts.line_metrics(family, px_q);

    let size_px = f64::from(dequantise_px(px_q));
    let line_step_px =
        round_i32(size_px * style.line_height.clamp(MIN_LINE_HEIGHT, MAX_LINE_HEIGHT));
    let ascent_px = round_i32(f64::from(metrics.ascent));
    let descent_px = round_i32(f64::from(-metrics.descent));

    let max_w_fx = i64::from(rect.w.max(1)) * FX;
    let broken = break_lines(fonts, family, px_q, text, max_w_fx);

    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // Line count is small.
    let n = broken.len().max(1) as i32;
    let block_h = (n - 1) * line_step_px + ascent_px + descent_px;
    let block_top = rect.y + (rect.h - block_h) / 2;

    let mut lines = Vec::with_capacity(broken.len());
    let mut block_left = i32::MAX;
    let mut block_right = i32::MIN;
    for (i, line_text) in broken.into_iter().enumerate() {
        let (width_fx, positions) = measure(fonts, family, px_q, &line_text);
        let width_px = fx_to_px(width_fx);
        let x_px = match style.align {
            Align::Left => rect.x,
            Align::Center => rect.x + (rect.w - width_px) / 2,
            Align::Right => rect.right() - width_px,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let baseline_px = block_top + ascent_px + (i as i32) * line_step_px;

        let glyphs = positions
            .into_iter()
            .map(|(ch, pen_fx, resolved)| LaidGlyph {
                ch,
                family: resolved,
                x_px: x_px + fx_to_px(pen_fx),
            })
            .collect();

        block_left = block_left.min(x_px);
        block_right = block_right.max(x_px + width_px);
        lines.push(LaidLine {
            text: line_text,
            width_px,
            x_px,
            baseline_px,
            glyphs,
        });
    }

    if block_left > block_right {
        block_left = rect.x;
        block_right = rect.x;
    }

    TextLayout {
        px_q,
        family,
        line_step_px,
        ascent_px,
        descent_px,
        lines,
        block: PxRect {
            x: block_left,
            y: block_top,
            w: block_right - block_left,
            h: block_h,
        },
        overflows: false,
    }
}

/// Measure one line, returning its width and every glyph's pen offset, both in fixed point.
///
/// Kerning is per pair; `fontdue` does not shape.
fn measure(
    fonts: &FontSet,
    family: FontFamily,
    px_q: u32,
    text: &str,
) -> (i64, Vec<(char, i64, FontFamily)>) {
    let mut pen: i64 = 0;
    let mut previous: Option<(char, FontFamily)> = None;
    let mut out = Vec::new();
    for ch in text.chars() {
        let resolved = fonts.resolve_family(family, ch);
        if let Some((prev, prev_family)) = previous
            && prev_family == resolved
        {
            pen += to_fx(f64::from(fonts.kern(resolved, prev, ch, px_q)));
        }
        out.push((ch, pen, resolved));
        pen += to_fx(f64::from(fonts.advance(resolved, ch, px_q)));
        previous = Some((ch, resolved));
    }
    // Trailing whitespace does not count, or a centred line would sit off centre.
    let trailing = text
        .chars()
        .rev()
        .take_while(|c| c.is_whitespace())
        .map(|c| {
            to_fx(f64::from(fonts.advance(
                fonts.resolve_family(family, c),
                c,
                px_q,
            )))
        })
        .sum::<i64>();
    (pen - trailing, out)
}

/// Greedy line breaking on grapheme-safe boundaries.
///
/// Greedy, so adding a word never re-flows the lines above it.
fn break_lines(
    fonts: &FontSet,
    family: FontFamily,
    px_q: u32,
    text: &str,
    max_w_fx: i64,
) -> Vec<String> {
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        break_paragraph(fonts, family, px_q, paragraph, max_w_fx, &mut out);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn break_paragraph(
    fonts: &FontSet,
    family: FontFamily,
    px_q: u32,
    paragraph: &str,
    max_w_fx: i64,
    out: &mut Vec<String>,
) {
    let mut current = String::new();
    let mut current_fx: i64 = 0;
    let mut last: Option<char> = None;
    let mut emitted = false;

    for (gap, word) in split_words(paragraph) {
        if word.is_empty() {
            continue;
        }
        let (gap_fx, gap_last) = run_width(fonts, family, px_q, gap, last);
        let (word_fx, word_last) = run_width(fonts, family, px_q, word, gap_last.or(last));

        if current.is_empty() {
            // A fresh line drops the leading whitespace: an indent that survived a wrap would
            // read as a stray space at the start of the second line of every caption.
            if word_fx <= max_w_fx {
                current.push_str(word);
                current_fx = word_fx;
                last = word_last;
            } else {
                hard_break(
                    fonts,
                    family,
                    px_q,
                    word,
                    max_w_fx,
                    out,
                    &mut current,
                    &mut current_fx,
                );
                last = current.chars().last();
                emitted = true;
            }
        } else if current_fx + gap_fx + word_fx <= max_w_fx {
            current.push_str(gap);
            current.push_str(word);
            current_fx += gap_fx + word_fx;
            last = word_last;
        } else {
            out.push(std::mem::take(&mut current));
            emitted = true;
            current_fx = 0;
            if word_fx <= max_w_fx {
                current.push_str(word);
                current_fx = word_fx;
                last = word_last;
            } else {
                hard_break(
                    fonts,
                    family,
                    px_q,
                    word,
                    max_w_fx,
                    out,
                    &mut current,
                    &mut current_fx,
                );
                last = current.chars().last();
            }
        }
    }

    if !current.is_empty() || !emitted {
        out.push(current);
    }
}

/// Split a single over-long word across lines at cluster boundaries.
///
/// Splits only at [`grapheme::clusters`] boundaries. At least one cluster per line, so it ends.
fn hard_break(
    fonts: &FontSet,
    family: FontFamily,
    px_q: u32,
    word: &str,
    max_w_fx: i64,
    out: &mut Vec<String>,
    current: &mut String,
    current_fx: &mut i64,
) {
    let mut chunk = String::new();
    let mut chunk_fx: i64 = 0;
    let mut last: Option<char> = None;
    for cluster in grapheme::clusters(word) {
        let (cluster_fx, cluster_last) = run_width(fonts, family, px_q, cluster, last);
        if !chunk.is_empty() && chunk_fx + cluster_fx > max_w_fx {
            out.push(std::mem::take(&mut chunk));
            chunk_fx = 0;
            last = None;
        }
        let (cluster_fx, cluster_last) = if last.is_none() {
            run_width(fonts, family, px_q, cluster, None)
        } else {
            (cluster_fx, cluster_last)
        };
        chunk.push_str(cluster);
        chunk_fx += cluster_fx;
        last = cluster_last;
    }
    *current = chunk;
    *current_fx = chunk_fx;
}

/// Width of a run of text when appended after `previous`, plus the run's last character.
fn run_width(
    fonts: &FontSet,
    family: FontFamily,
    px_q: u32,
    run: &str,
    previous: Option<char>,
) -> (i64, Option<char>) {
    let mut width: i64 = 0;
    let mut prev = previous;
    for ch in run.chars() {
        let resolved = fonts.resolve_family(family, ch);
        if let Some(p) = prev
            && fonts.resolve_family(family, p) == resolved
        {
            width += to_fx(f64::from(fonts.kern(resolved, p, ch, px_q)));
        }
        width += to_fx(f64::from(fonts.advance(resolved, ch, px_q)));
        prev = Some(ch);
    }
    (width, prev)
}

/// Split a paragraph into `(whitespace_before, word)` pairs.
fn split_words(paragraph: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let bytes = paragraph;
    let mut idx = 0;
    while idx < bytes.len() {
        let gap_start = idx;
        while idx < bytes.len() && bytes[idx..].starts_with(char::is_whitespace) {
            idx += next_char_len(bytes, idx);
        }
        let gap = &bytes[gap_start..idx];
        let word_start = idx;
        while idx < bytes.len() && !bytes[idx..].starts_with(char::is_whitespace) {
            idx += next_char_len(bytes, idx);
        }
        out.push((gap, &bytes[word_start..idx]));
    }
    out
}

fn next_char_len(s: &str, idx: usize) -> usize {
    s[idx..].chars().next().map_or(1, char::len_utf8)
}

#[allow(clippy::cast_possible_truncation)] // Advances are at most a few thousand pixels.
fn to_fx(px: f64) -> i64 {
    (px * 64.0).round() as i64
}

#[allow(clippy::cast_possible_truncation)] // Fixed-point pen positions stay inside i32.
fn fx_to_px(fx: i64) -> i32 {
    let rounded = if fx >= 0 {
        (fx + FX / 2) / FX
    } else {
        -((-fx + FX / 2) / FX)
    };
    rounded as i32
}

#[allow(clippy::cast_possible_truncation)] // Callers pass pixel magnitudes.
fn round_i32(v: f64) -> i32 {
    v.round() as i32
}

/// A rasterised patch of text, plus where it belongs in the frame.
pub struct TextTile {
    /// Left edge in frame coordinates.
    pub x_px: i32,
    /// Top edge in frame coordinates.
    pub y_px: i32,
    /// Premultiplied RGBA, ready for `Pixmap::draw_pixmap`.
    pub pixmap: Pixmap,
}

impl std::fmt::Debug for TextTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextTile")
            .field("x_px", &self.x_px)
            .field("y_px", &self.y_px)
            .field("width", &self.pixmap.width())
            .field("height", &self.pixmap.height())
            .finish()
    }
}

/// Full reveal, in the units [`render_tile`] takes.
pub const REVEAL_FULL: u16 = 1024;

/// The widest stroke this renderer will actually draw, in device pixels of *radius*.
///
/// `Deck::validate` checks only that `strokeWidth` is finite, and dilation cost is quartic in the
/// radius, so a huge value would stall the worker. Clamped, not refused: the render is paid for.
pub const MAX_STROKE_RADIUS_PX: f64 = 12.0;

/// The tallest line box, as a multiple of the type size.
///
/// `Deck::validate` checks only finite and positive; a huge value overflows (a panic, since
/// overflow checks are on in release) or allocates a giant tile. Clamped, not refused.
pub const MAX_LINE_HEIGHT: f64 = 8.0;

/// The shortest line box, as a multiple of the type size.
///
/// Below half the type size lines overlap. `Deck::validate` refuses `<= 0`; this refuses the rest.
pub const MIN_LINE_HEIGHT: f64 = 0.5;

/// The largest tile this crate will allocate, per side, in device pixels.
///
/// Bounds memory for decks with huge text blocks, since `tiny-skia` aborts rather than fail on an
/// impossible allocation. Far above any real tile (at most 1920 + 2 * [`MAX_TILE_GROW_PX`]).
pub const MAX_TILE_PX: i32 = 4096;

/// The most a tile may be inflated past its text and plate, in device pixels.
///
/// Inflation is stroke radius + 3 sigma of blur + shadow offset, all unvalidated deck values.
/// 256 px is more than the tallest type this product sets.
pub const MAX_TILE_GROW_PX: i32 = 256;

/// Rasterise a layout into a tile.
///
/// `reveal` is in 1024ths (typewriter enter): the first `count * reveal / 1024` glyphs are drawn.
/// Returns `None` when there is nothing to draw.
#[must_use]
pub fn render_tile(
    fonts: &FontSet,
    layout: &TextLayout,
    style: &TextStyle,
    scale: f64,
    reveal: u16,
) -> Option<TextTile> {
    let plate = parse_hex(style.background.as_deref().unwrap_or("")).filter(|c| !c.is_invisible());
    let fill = parse_hex(&style.color).unwrap_or(Rgba::WHITE);
    let stroke = parse_hex(style.stroke.as_deref().unwrap_or("")).filter(|c| !c.is_invisible());
    let shadow = style.shadow.as_ref().and_then(|s| {
        parse_hex(&s.color)
            .filter(|c| !c.is_invisible())
            .map(|color| (s, color))
    });

    let pad = (style.pad_px * scale).max(0.0);
    let radius = (style.radius_px * scale).max(0.0);
    // Clamped, not trusted: see `MAX_STROKE_RADIUS_PX` for what an unclamped value costs.
    let stroke_radius = if stroke.is_some() {
        ((style.stroke_width * scale).max(0.0) / 2.0).min(MAX_STROKE_RADIUS_PX)
    } else {
        0.0
    };
    let (shadow_dx, shadow_dy, shadow_sigma) = shadow.as_ref().map_or((0.0, 0.0, 0.0), |(s, _)| {
        (s.dx * scale, s.dy * scale, (s.blur * scale).max(0.0) / 2.0)
    });

    let revealed = reveal_count(layout, reveal);
    if revealed == 0 && plate.is_none() {
        return None;
    }

    let ink = ink_bounds(fonts, layout, revealed);
    let plate_rect = plate.map(|_| inflate_f(layout.block, pad));
    let mut bounds = match (ink, plate_rect) {
        (Some(i), Some(p)) => i.union(p),
        (Some(i), None) => i,
        (None, Some(p)) => p,
        (None, None) => return None,
    };

    // Clamped for the same reason and against the same inputs: every term here is an unvalidated
    // `f64` off the deck, and the sum goes straight into a `Pixmap::new`. See `MAX_TILE_GROW_PX`.
    let grow = (ceil_i32(stroke_radius)
        .saturating_add(ceil_i32(
            shadow_sigma * 3.0 + shadow_dx.abs().max(shadow_dy.abs()),
        ))
        .saturating_add(2))
    .min(MAX_TILE_GROW_PX);
    bounds = bounds.inflate(grow);
    if bounds.w <= 0 || bounds.h <= 0 {
        return None;
    }
    // Cap the tile itself: the clamps above bound only the inflation, not the text block. See
    // `MAX_TILE_PX`.
    bounds.w = bounds.w.min(MAX_TILE_PX);
    bounds.h = bounds.h.min(MAX_TILE_PX);

    #[allow(clippy::cast_sign_loss)] // Both dimensions are positive by the check above.
    let (tw, th) = (bounds.w as u32, bounds.h as u32);
    let mut pixmap = Pixmap::new(tw, th)?;

    if let (Some(color), Some(rect)) = (plate, plate_rect) {
        draw_plate(&mut pixmap, rect, bounds, radius, color);
    }

    let mut mask = Mask8::new(bounds.w, bounds.h);
    let mut drawn = 0usize;
    for line in &layout.lines {
        for glyph in &line.glyphs {
            if drawn >= revealed {
                break;
            }
            drawn += 1;
            let bitmap = fonts.glyph(glyph.family, glyph.ch, layout.px_q);
            if bitmap.is_blank() {
                continue;
            }
            let gx = glyph.x_px + bitmap.metrics.xmin - bounds.x;
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let gy =
                line.baseline_px - bitmap.metrics.ymin - bitmap.metrics.height as i32 - bounds.y;
            mask.blit_max(
                gx,
                gy,
                bitmap.metrics.width,
                bitmap.metrics.height,
                &bitmap.coverage,
            );
        }
    }

    if let Some((_, color)) = shadow {
        let blurred = mask.blur(shadow_sigma);
        blurred.composite(
            &mut pixmap,
            round_i32(shadow_dx),
            round_i32(shadow_dy),
            color,
        );
    }
    if let Some(color) = stroke
        && stroke_radius > 0.0
    {
        mask.dilate(stroke_radius)
            .composite(&mut pixmap, 0, 0, color);
    }
    mask.composite(&mut pixmap, 0, 0, fill);

    Some(TextTile {
        x_px: bounds.x,
        y_px: bounds.y,
        pixmap,
    })
}

fn reveal_count(layout: &TextLayout, reveal: u16) -> usize {
    let total = layout.glyph_count();
    if reveal >= REVEAL_FULL {
        return total;
    }
    total * usize::from(reveal) / usize::from(REVEAL_FULL)
}

fn ink_bounds(fonts: &FontSet, layout: &TextLayout, limit: usize) -> Option<PxRect> {
    let mut acc: Option<PxRect> = None;
    let mut seen = 0usize;
    for line in &layout.lines {
        for glyph in &line.glyphs {
            if seen >= limit {
                break;
            }
            seen += 1;
            let bitmap = fonts.glyph(glyph.family, glyph.ch, layout.px_q);
            if bitmap.is_blank() {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let rect = PxRect {
                x: glyph.x_px + bitmap.metrics.xmin,
                y: line.baseline_px - bitmap.metrics.ymin - bitmap.metrics.height as i32,
                w: bitmap.metrics.width as i32,
                h: bitmap.metrics.height as i32,
            };
            acc = Some(acc.map_or(rect, |a| a.union(rect)));
        }
    }
    acc
}

fn inflate_f(rect: PxRect, by: f64) -> PxRect {
    rect.inflate(ceil_i32(by))
}

#[allow(clippy::cast_possible_truncation)] // Callers pass small pixel magnitudes.
fn ceil_i32(v: f64) -> i32 {
    if v.is_finite() {
        v.ceil().clamp(0.0, 4096.0) as i32
    } else {
        0
    }
}

/// Draw the rounded plate behind the text.
///
/// The plate wraps the measured block, not the box's rect.
fn draw_plate(pixmap: &mut Pixmap, rect: PxRect, origin: PxRect, radius: f64, color: Rgba) {
    #[allow(clippy::cast_precision_loss)] // Pixel magnitudes, well inside f32's exact range.
    let (x, y, w, h) = (
        (rect.x - origin.x) as f32,
        (rect.y - origin.y) as f32,
        rect.w as f32,
        rect.h as f32,
    );
    #[allow(clippy::cast_possible_truncation)]
    let r = (radius as f32).min(w / 2.0).min(h / 2.0).max(0.0);

    let mut pb = PathBuilder::new();
    if r <= 0.0 {
        pb.push_rect(match tiny_skia::Rect::from_xywh(x, y, w, h) {
            Some(rect) => rect,
            None => return,
        });
    } else {
        // A quarter-circle as one cubic with the standard 0.5523 handle ratio.
        let k = r * 0.552_284_8;
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
        pb.line_to(x, y + r);
        pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        pb.close();
    }
    let Some(path) = pb.finish() else { return };

    let mut paint = Paint::default();
    paint.set_color(color.to_skia());
    paint.anti_alias = true;
    // See `crate::raster` for why the high-quality pipeline is forced everywhere.
    paint.force_hq_pipeline = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

/// An 8-bit coverage buffer. Everything glyph-shaped happens in one of these.
#[derive(Debug, Clone)]
struct Mask8 {
    w: usize,
    h: usize,
    a: Vec<u8>,
}

impl Mask8 {
    fn new(w: i32, h: i32) -> Self {
        #[allow(clippy::cast_sign_loss)] // Callers check for positive dimensions first.
        let (w, h) = (w.max(0) as usize, h.max(0) as usize);
        Self {
            w,
            h,
            a: vec![0; w * h],
        }
    }

    /// Union a glyph bitmap in, taking the maximum rather than adding.
    ///
    /// `max`, not sum, so overlapping anti-aliased edges do not darken.
    fn blit_max(&mut self, x: i32, y: i32, gw: usize, gh: usize, src: &[u8]) {
        if gw == 0 || gh == 0 || src.len() < gw * gh {
            return;
        }
        for row in 0..gh {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let dy = y + row as i32;
            if dy < 0 || dy.unsigned_abs() as usize >= self.h {
                continue;
            }
            #[allow(clippy::cast_sign_loss)]
            let dy = dy as usize;
            for col in 0..gw {
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                let dx = x + col as i32;
                if dx < 0 || dx.unsigned_abs() as usize >= self.w {
                    continue;
                }
                #[allow(clippy::cast_sign_loss)]
                let dx = dx as usize;
                let v = src[row * gw + col];
                let slot = &mut self.a[dy * self.w + dx];
                *slot = (*slot).max(v);
            }
        }
    }

    /// Paint this coverage onto a pixmap in one colour, offset by `(dx, dy)`.
    fn composite(&self, pixmap: &mut Pixmap, dx: i32, dy: i32, color: Rgba) {
        if color.is_invisible() {
            return;
        }
        let pw = pixmap.width() as usize;
        let ph = pixmap.height() as usize;
        let data = pixmap.data_mut();
        for y in 0..self.h {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let ty = y as i32 + dy;
            if ty < 0 || ty.unsigned_abs() as usize >= ph {
                continue;
            }
            #[allow(clippy::cast_sign_loss)]
            let ty = ty as usize;
            for x in 0..self.w {
                let cov = self.a[y * self.w + x];
                if cov == 0 {
                    continue;
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                let tx = x as i32 + dx;
                if tx < 0 || tx.unsigned_abs() as usize >= pw {
                    continue;
                }
                #[allow(clippy::cast_sign_loss)]
                let tx = tx as usize;
                let idx = (ty * pw + tx) * 4;
                src_over(&mut data[idx..idx + 4], premultiply(color, cov));
            }
        }
    }

    /// Grow the covered region by `radius` pixels, with an anti-aliased edge.
    ///
    /// Draws a text stroke: dilated coverage painted under the fill shows the outer half of a
    /// centred stroke. Disc weight is `clamp(radius + 0.5 - distance, 0, 1)`.
    fn dilate(&self, radius: f64) -> Self {
        let r = ceil_i32(radius);
        if r <= 0 {
            return self.clone();
        }
        let mut out = Self {
            w: self.w,
            h: self.h,
            a: vec![0; self.w * self.h],
        };
        #[allow(clippy::cast_sign_loss)]
        let r_usize = r as usize;
        for y in 0..self.h {
            for x in 0..self.w {
                let mut best = 0u8;
                for oy in y.saturating_sub(r_usize)..=(y + r_usize).min(self.h.saturating_sub(1)) {
                    for ox in
                        x.saturating_sub(r_usize)..=(x + r_usize).min(self.w.saturating_sub(1))
                    {
                        let cov = self.a[oy * self.w + ox];
                        if cov == 0 {
                            continue;
                        }
                        #[allow(clippy::cast_precision_loss)]
                        let dist = {
                            let dx = (ox as f64) - (x as f64);
                            let dy = (oy as f64) - (y as f64);
                            (dx * dx + dy * dy).sqrt()
                        };
                        let weight = (radius + 0.5 - dist).clamp(0.0, 1.0);
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let scaled = (f64::from(cov) * weight).round() as u8;
                        best = best.max(scaled);
                    }
                }
                out.a[y * self.w + x] = best;
            }
        }
        out
    }

    /// Approximate a Gaussian blur with three box passes.
    ///
    /// Within 3% of a Gaussian, integer-only, and needs no `exp`.
    fn blur(&self, sigma: f64) -> Self {
        if sigma <= 0.0 || self.w == 0 || self.h == 0 {
            return self.clone();
        }
        let sizes = box_sizes(sigma);
        let mut current = self.clone();
        for size in sizes {
            let r = size / 2;
            if r == 0 {
                continue;
            }
            current = current.box_pass_h(r).box_pass_v(r);
        }
        current
    }

    fn box_pass_h(&self, r: usize) -> Self {
        let mut out = Self {
            w: self.w,
            h: self.h,
            a: vec![0; self.w * self.h],
        };
        let window = u32::try_from(2 * r + 1).unwrap_or(u32::MAX);
        for y in 0..self.h {
            let row = &self.a[y * self.w..(y + 1) * self.w];
            let mut sum: u32 = 0;
            for &cov in row.iter().take(r.min(self.w.saturating_sub(1)) + 1) {
                sum += u32::from(cov);
            }
            // Edges clamp, so the leading window counts the first pixel r+1 times.
            sum += u32::from(row[0]) * u32::try_from(r).unwrap_or(0);
            for x in 0..self.w {
                #[allow(clippy::cast_possible_truncation)]
                {
                    out.a[y * self.w + x] = ((sum + window / 2) / window) as u8;
                }
                let add = row[(x + r + 1).min(self.w - 1)];
                let sub = row[x.saturating_sub(r)];
                sum = sum + u32::from(add) - u32::from(sub);
            }
        }
        out
    }

    fn box_pass_v(&self, r: usize) -> Self {
        let mut out = Self {
            w: self.w,
            h: self.h,
            a: vec![0; self.w * self.h],
        };
        let window = u32::try_from(2 * r + 1).unwrap_or(u32::MAX);
        for x in 0..self.w {
            let mut sum: u32 = 0;
            for i in 0..=r.min(self.h.saturating_sub(1)) {
                sum += u32::from(self.a[i * self.w + x]);
            }
            sum += u32::from(self.a[x]) * u32::try_from(r).unwrap_or(0);
            for y in 0..self.h {
                #[allow(clippy::cast_possible_truncation)]
                {
                    out.a[y * self.w + x] = ((sum + window / 2) / window) as u8;
                }
                let add = self.a[(y + r + 1).min(self.h - 1) * self.w + x];
                let sub = self.a[y.saturating_sub(r) * self.w + x];
                sum = sum + u32::from(add) - u32::from(sub);
            }
        }
        out
    }
}

/// Box sizes whose three-pass composition approximates a Gaussian of the given sigma.
///
/// Kutskir's derivation.
fn box_sizes(sigma: f64) -> [usize; 3] {
    let n = 3.0f64;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor();
    // Force an odd box width. `wl` is integral, so exact comparison is correct.
    #[allow(clippy::float_cmp)]
    let even = (wl / 2.0).floor() * 2.0 == wl;
    if even {
        wl -= 1.0;
    }
    wl = wl.max(1.0);
    let wu = wl + 2.0;
    let m = ((12.0 * sigma * sigma - n * wl * wl - 4.0 * n * wl - 3.0 * n) / (-4.0 * wl - 4.0))
        .round()
        .clamp(0.0, n);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pick = |i: f64| -> usize { if i < m { wl as usize } else { wu as usize } };
    [pick(0.0), pick(1.0), pick(2.0)]
}

/// Grapheme cluster boundaries, from a table frozen into this crate.
///
/// Frozen so a Unicode table update cannot change line breaks for a cached deck. Implements
/// UAX #29 GB3, GB6-GB9a, GB11-GB13 and emoji modifiers. The `Extend` table covers the scripts
/// in use; an unlisted mark becomes its own cluster (never a panic or a split inside UTF-8).
pub mod grapheme {
    /// Ranges treated as `Extend`, `SpacingMark` or `ZWJ`. Sorted; searched by bisection.
    const EXTEND: &[(u32, u32)] = &[
        (0x0300, 0x036F),
        (0x0483, 0x0489),
        (0x0591, 0x05BD),
        (0x05BF, 0x05BF),
        (0x05C1, 0x05C2),
        (0x05C4, 0x05C5),
        (0x05C7, 0x05C7),
        (0x0610, 0x061A),
        (0x064B, 0x065F),
        (0x0670, 0x0670),
        (0x06D6, 0x06DC),
        (0x06DF, 0x06E4),
        (0x06E7, 0x06E8),
        (0x06EA, 0x06ED),
        (0x0711, 0x0711),
        (0x0730, 0x074A),
        (0x07A6, 0x07B0),
        (0x07EB, 0x07F3),
        (0x0816, 0x0819),
        (0x081B, 0x0823),
        (0x0825, 0x0827),
        (0x0829, 0x082D),
        (0x0859, 0x085B),
        (0x08E3, 0x0903),
        (0x093A, 0x093C),
        (0x093E, 0x094F),
        (0x0951, 0x0957),
        (0x0962, 0x0963),
        (0x0981, 0x0983),
        (0x09BC, 0x09BC),
        (0x09BE, 0x09C4),
        (0x09C7, 0x09C8),
        (0x09CB, 0x09CD),
        (0x09D7, 0x09D7),
        (0x09E2, 0x09E3),
        (0x0A01, 0x0A03),
        (0x0A3C, 0x0A3C),
        (0x0A3E, 0x0A42),
        (0x0A47, 0x0A48),
        (0x0A4B, 0x0A4D),
        (0x0A51, 0x0A51),
        (0x0A70, 0x0A71),
        (0x0A75, 0x0A75),
        (0x0A81, 0x0A83),
        (0x0ABC, 0x0ABC),
        (0x0ABE, 0x0AC5),
        (0x0AC7, 0x0AC9),
        (0x0ACB, 0x0ACD),
        (0x0AE2, 0x0AE3),
        (0x0B01, 0x0B03),
        (0x0B3C, 0x0B3C),
        (0x0B3E, 0x0B44),
        (0x0B47, 0x0B48),
        (0x0B4B, 0x0B4D),
        (0x0B56, 0x0B57),
        (0x0B62, 0x0B63),
        (0x0B82, 0x0B82),
        (0x0BBE, 0x0BC2),
        (0x0BC6, 0x0BC8),
        (0x0BCA, 0x0BCD),
        (0x0BD7, 0x0BD7),
        (0x0C00, 0x0C03),
        (0x0C3E, 0x0C44),
        (0x0C46, 0x0C48),
        (0x0C4A, 0x0C4D),
        (0x0C55, 0x0C56),
        (0x0C62, 0x0C63),
        (0x0C81, 0x0C83),
        (0x0CBC, 0x0CBC),
        (0x0CBE, 0x0CC4),
        (0x0CC6, 0x0CC8),
        (0x0CCA, 0x0CCD),
        (0x0CD5, 0x0CD6),
        (0x0CE2, 0x0CE3),
        (0x0D01, 0x0D03),
        (0x0D3E, 0x0D44),
        (0x0D46, 0x0D48),
        (0x0D4A, 0x0D4D),
        (0x0D57, 0x0D57),
        (0x0D62, 0x0D63),
        (0x0D82, 0x0D83),
        (0x0DCA, 0x0DCA),
        (0x0DCF, 0x0DD4),
        (0x0DD6, 0x0DD6),
        (0x0DD8, 0x0DDF),
        (0x0DF2, 0x0DF3),
        (0x0E31, 0x0E31),
        (0x0E34, 0x0E3A),
        (0x0E47, 0x0E4E),
        (0x0EB1, 0x0EB1),
        (0x0EB4, 0x0EBC),
        (0x0EC8, 0x0ECD),
        (0x0F18, 0x0F19),
        (0x0F35, 0x0F35),
        (0x0F37, 0x0F37),
        (0x0F39, 0x0F39),
        (0x0F3E, 0x0F3F),
        (0x0F71, 0x0F84),
        (0x0F86, 0x0F87),
        (0x0F8D, 0x0F97),
        (0x0F99, 0x0FBC),
        (0x0FC6, 0x0FC6),
        (0x102B, 0x103E),
        (0x1056, 0x1059),
        (0x105E, 0x1060),
        (0x1062, 0x1064),
        (0x1067, 0x106D),
        (0x1071, 0x1074),
        (0x1082, 0x108D),
        (0x108F, 0x108F),
        (0x109A, 0x109D),
        (0x135D, 0x135F),
        (0x1712, 0x1714),
        (0x1732, 0x1734),
        (0x1752, 0x1753),
        (0x1772, 0x1773),
        (0x17B4, 0x17D3),
        (0x17DD, 0x17DD),
        (0x180B, 0x180D),
        (0x1885, 0x1886),
        (0x18A9, 0x18A9),
        (0x1920, 0x193B),
        (0x1A17, 0x1A1B),
        (0x1A55, 0x1A5E),
        (0x1A60, 0x1A7C),
        (0x1A7F, 0x1A7F),
        (0x1AB0, 0x1AFF),
        (0x1B00, 0x1B04),
        (0x1B34, 0x1B44),
        (0x1B6B, 0x1B73),
        (0x1B80, 0x1B82),
        (0x1BA1, 0x1BAD),
        (0x1BE6, 0x1BF3),
        (0x1C24, 0x1C37),
        (0x1CD0, 0x1CD2),
        (0x1CD4, 0x1CE8),
        (0x1CED, 0x1CED),
        (0x1CF2, 0x1CF4),
        (0x1CF8, 0x1CF9),
        (0x1DC0, 0x1DFF),
        (0x200C, 0x200D),
        (0x20D0, 0x20F0),
        (0x2CEF, 0x2CF1),
        (0x2D7F, 0x2D7F),
        (0x2DE0, 0x2DFF),
        (0x302A, 0x302F),
        (0x3099, 0x309A),
        (0xA66F, 0xA672),
        (0xA674, 0xA67D),
        (0xA69E, 0xA69F),
        (0xA6F0, 0xA6F1),
        (0xA802, 0xA802),
        (0xA806, 0xA806),
        (0xA80B, 0xA80B),
        (0xA823, 0xA827),
        (0xA880, 0xA881),
        (0xA8B4, 0xA8C5),
        (0xA8E0, 0xA8F1),
        (0xA926, 0xA92D),
        (0xA947, 0xA953),
        (0xA980, 0xA983),
        (0xA9B3, 0xA9C0),
        (0xA9E5, 0xA9E5),
        (0xAA29, 0xAA36),
        (0xAA43, 0xAA43),
        (0xAA4C, 0xAA4D),
        (0xAA7B, 0xAA7D),
        (0xAAB0, 0xAAB4),
        (0xAAB7, 0xAAB8),
        (0xAABE, 0xAABF),
        (0xAAC1, 0xAAC1),
        (0xAAEB, 0xAAEF),
        (0xAAF5, 0xAAF6),
        (0xABE3, 0xABEA),
        (0xABEC, 0xABED),
        (0xFB1E, 0xFB1E),
        (0xFE00, 0xFE0F),
        (0xFE20, 0xFE2F),
        (0x101FD, 0x101FD),
        (0x102E0, 0x102E0),
        (0x10376, 0x1037A),
        (0x10A01, 0x10A0F),
        (0x10A38, 0x10A3F),
        (0x11000, 0x11002),
        (0x11038, 0x11046),
        (0x1107F, 0x11082),
        (0x110B0, 0x110BA),
        (0x11100, 0x11102),
        (0x11127, 0x11134),
        (0x11173, 0x11173),
        (0x11180, 0x11182),
        (0x111B3, 0x111C0),
        (0x1122C, 0x11237),
        (0x112DF, 0x112EA),
        (0x11300, 0x11303),
        (0x1133C, 0x1133C),
        (0x1133E, 0x11344),
        (0x11347, 0x11348),
        (0x1134B, 0x1134D),
        (0x11357, 0x11357),
        (0x11362, 0x11363),
        (0x11366, 0x1136C),
        (0x11370, 0x11374),
        (0x114B0, 0x114C3),
        (0x115AF, 0x115C0),
        (0x11630, 0x11640),
        (0x116AB, 0x116B7),
        (0x1171D, 0x1172B),
        (0x11C2F, 0x11C3F),
        (0x16AF0, 0x16AF4),
        (0x16B30, 0x16B36),
        (0x1BC9D, 0x1BC9E),
        (0x1D165, 0x1D169),
        (0x1D16D, 0x1D172),
        (0x1D17B, 0x1D182),
        (0x1D185, 0x1D18B),
        (0x1D1AA, 0x1D1AD),
        (0x1D242, 0x1D244),
        (0x1DA00, 0x1DA36),
        (0x1E8D0, 0x1E8D6),
        (0x1F3FB, 0x1F3FF),
        (0xE0020, 0xE007F),
        (0xE0100, 0xE01EF),
    ];

    /// Zero-width joiner. Nothing breaks on either side of it.
    const ZWJ: char = '\u{200D}';

    /// Whether `c` attaches to the cluster before it.
    #[must_use]
    pub fn is_extend(c: char) -> bool {
        let cp = c as u32;
        EXTEND
            .binary_search_by(|&(lo, hi)| {
                if cp < lo {
                    std::cmp::Ordering::Greater
                } else if cp > hi {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }

    fn is_regional_indicator(c: char) -> bool {
        ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
    }

    /// Hangul jamo class: 0 none, 1 leading, 2 vowel, 3 trailing, 4 LV syllable, 5 LVT syllable.
    fn hangul_class(c: char) -> u8 {
        let cp = c as u32;
        match cp {
            0x1100..=0x115F => 1,
            0x1160..=0x11A7 => 2,
            0x11A8..=0x11FF => 3,
            0xAC00..=0xD7A3 => {
                if (cp - 0xAC00).is_multiple_of(28) {
                    4
                } else {
                    5
                }
            }
            _ => 0,
        }
    }

    fn joins(previous: char, next: char) -> bool {
        if previous == '\r' && next == '\n' {
            return true;
        }
        if previous == ZWJ || next == ZWJ {
            return true;
        }
        if is_extend(next) {
            return true;
        }
        if is_regional_indicator(previous) && is_regional_indicator(next) {
            return true;
        }
        matches!(
            (hangul_class(previous), hangul_class(next)),
            (1, 1 | 2 | 4 | 5) | (2 | 4, 2 | 3) | (3 | 5, 3)
        )
    }

    /// Iterate the grapheme clusters of `s`.
    ///
    /// Never yields an empty slice and never splits inside a `char`, so the concatenation of the
    /// results is always exactly `s`.
    pub fn clusters(s: &str) -> impl Iterator<Item = &str> {
        Clusters { rest: s }
    }

    struct Clusters<'a> {
        rest: &'a str,
    }

    impl<'a> Iterator for Clusters<'a> {
        type Item = &'a str;

        fn next(&mut self) -> Option<&'a str> {
            if self.rest.is_empty() {
                return None;
            }
            let mut previous: Option<char> = None;
            let mut ri_run = 0usize;
            let mut end = 0usize;
            for (idx, ch) in self.rest.char_indices() {
                match previous {
                    None => {}
                    Some(p) => {
                        // A run of regional indicators pairs off two at a time; a third starts a
                        // new flag rather than joining the first two.
                        if is_regional_indicator(p)
                            && is_regional_indicator(ch)
                            && ri_run.is_multiple_of(2)
                        {
                            break;
                        }
                        if !joins(p, ch) {
                            break;
                        }
                    }
                }
                if is_regional_indicator(ch) {
                    ri_run += 1;
                } else {
                    ri_run = 0;
                }
                previous = Some(ch);
                end = idx + ch.len_utf8();
            }
            let (head, tail) = self.rest.split_at(end.max(1).min(self.rest.len()));
            self.rest = tail;
            Some(head)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::Shadow;

    fn fonts() -> FontSet {
        FontSet::embedded().expect("embedded faces parse")
    }

    fn style() -> TextStyle {
        TextStyle {
            size_pt: 64.0,
            ..TextStyle::default()
        }
    }

    fn rect() -> PxRect {
        PxRect {
            x: 86,
            y: 230,
            w: 908,
            h: 576,
        }
    }

    #[test]
    fn a_line_height_off_the_deck_cannot_overflow_the_geometry() {
        // `lineHeight` is only checked finite and positive; `1e8` must not overflow the line step
        // (overflow checks are on in release).
        let f = fonts();
        for line_height in [1e8, 1e7, 1e300, f64::MAX] {
            let style = TextStyle {
                line_height,
                ..style()
            };
            // Long enough to wrap: a single line never multiplies by the line step.
            let l = layout(
                &f,
                "The one thing nobody tells you about shipping every single day for a year",
                &style,
                rect(),
                1.0,
            );
            assert!(
                f64::from(l.line_step_px) <= MAX_LINE_HEIGHT * 4096.0,
                "lineHeight {line_height} produced a line step of {}",
                l.line_step_px
            );
            // The block is still a block: bounded, and not an inverted or wrapped-around rect.
            assert!(l.block.h >= 0, "lineHeight {line_height}: {:?}", l.block);
        }

        // The clamp is a ceiling, not a constant: an in-range line height still moves the geometry.
        let tight = layout(
            &f,
            "one two three four five six seven",
            &TextStyle {
                line_height: 1.0,
                ..style()
            },
            rect(),
            1.0,
        );
        let loose = layout(
            &f,
            "one two three four five six seven",
            &TextStyle {
                line_height: 2.0,
                ..style()
            },
            rect(),
            1.0,
        );
        assert!(
            loose.line_step_px > tight.line_step_px,
            "{} vs {}",
            loose.line_step_px,
            tight.line_step_px
        );
    }

    #[test]
    fn a_short_hook_keeps_its_requested_size() {
        let f = fonts();
        let l = layout(&f, "Ship it", &style(), rect(), 1.0);
        assert_eq!(l.px_q, quantise_px(64.0));
        assert_eq!(l.lines.len(), 1);
        assert!(!l.overflows);
    }

    #[test]
    fn a_long_hook_is_shrunk_until_it_fits_rather_than_overflowing() {
        let f = fonts();
        let long = "The one thing nobody tells you about shipping a product to a real audience \
                    every single day for a year, and what it costs when you stop";
        // A hook rect the compose layer would actually produce: two thirds of the width, a
        // quarter of the height. At 64pt this text is six lines and about 400px tall.
        let tight = PxRect {
            x: 86,
            y: 230,
            w: 908,
            h: 260,
        };
        let l = layout(&f, long, &style(), tight, 1.0);
        assert!(
            l.px_q < quantise_px(64.0),
            "auto-fit must have shrunk the type"
        );
        assert!(
            l.block.h <= tight.h,
            "block {} exceeds rect {}",
            l.block.h,
            tight.h
        );
        for line in &l.lines {
            assert!(
                line.width_px <= tight.w,
                "line {:?} is {}px wide",
                line.text,
                line.width_px
            );
        }
        assert!(!l.overflows);
    }

    #[test]
    fn text_that_cannot_fit_at_the_floor_is_flagged_not_silently_clipped() {
        let f = fonts();
        let tiny = PxRect {
            x: 0,
            y: 0,
            w: 120,
            h: 40,
        };
        let l = layout(&f, &"word ".repeat(60), &style(), tiny, 1.0);
        assert!(
            l.overflows,
            "the caller has to be able to see this happened"
        );
        assert!(!l.lines.is_empty());
    }

    #[test]
    fn line_breaking_never_exceeds_the_rect_width() {
        let f = fonts();
        let s = TextStyle {
            size_pt: 40.0,
            ..style()
        };
        let l = layout(
            &f,
            "Marketing that ships while you build, every day, on autopilot",
            &s,
            rect(),
            1.0,
        );
        assert!(l.lines.len() > 1);
        for line in &l.lines {
            assert!(line.width_px <= rect().w);
            assert!(
                !line.text.starts_with(' '),
                "a wrapped line must not inherit the space"
            );
        }
    }

    #[test]
    fn explicit_newlines_start_new_lines_even_when_the_text_would_fit() {
        let f = fonts();
        let l = layout(&f, "one\ntwo\nthree", &style(), rect(), 1.0);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.lines[1].text, "two");
    }

    #[test]
    fn baselines_are_whole_pixels_and_evenly_spaced() {
        let f = fonts();
        let l = layout(&f, "one\ntwo\nthree", &style(), rect(), 1.0);
        let steps: Vec<i32> = l
            .lines
            .windows(2)
            .map(|w| w[1].baseline_px - w[0].baseline_px)
            .collect();
        assert!(steps.iter().all(|s| *s == l.line_step_px));
        assert!(l.line_step_px > 0);
    }

    #[test]
    fn alignment_moves_lines_within_the_rect_without_changing_their_width() {
        let f = fonts();
        let text = "hook";
        let left = layout(
            &f,
            text,
            &TextStyle {
                align: Align::Left,
                ..style()
            },
            rect(),
            1.0,
        );
        let centre = layout(
            &f,
            text,
            &TextStyle {
                align: Align::Center,
                ..style()
            },
            rect(),
            1.0,
        );
        let right = layout(
            &f,
            text,
            &TextStyle {
                align: Align::Right,
                ..style()
            },
            rect(),
            1.0,
        );
        assert_eq!(left.lines[0].width_px, right.lines[0].width_px);
        assert_eq!(left.lines[0].x_px, rect().x);
        assert_eq!(
            right.lines[0].x_px + right.lines[0].width_px,
            rect().right()
        );
        assert!(centre.lines[0].x_px > left.lines[0].x_px);
        assert!(centre.lines[0].x_px < right.lines[0].x_px);
    }

    #[test]
    fn the_upper_transform_is_unicode_aware() {
        let f = fonts();
        let s = TextStyle {
            transform: TextTransform::Upper,
            ..style()
        };
        let l = layout(&f, "straße", &s, rect(), 1.0);
        assert_eq!(l.lines[0].text, "STRASSE");
    }

    #[test]
    fn an_unbreakable_word_is_split_at_cluster_boundaries_instead_of_overflowing() {
        let f = fonts();
        let narrow = PxRect {
            x: 0,
            y: 0,
            w: 200,
            h: 800,
        };
        let s = TextStyle {
            size_pt: 48.0,
            ..style()
        };
        let l = layout(
            &f,
            "https://looptake.com/developers/reference",
            &s,
            narrow,
            1.0,
        );
        assert!(l.lines.len() > 1);
        let rejoined: String = l.lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(rejoined, "https://looptake.com/developers/reference");
    }

    #[test]
    fn layout_is_identical_across_two_independent_font_sets() {
        let text = "Add your website. Looptake turns it into a daily content engine.";
        let a = layout(&fonts(), text, &style(), rect(), 1.0);
        let b = layout(&fonts(), text, &style(), rect(), 1.0);
        assert_eq!(a, b);
    }

    #[test]
    fn a_preview_scale_produces_proportional_geometry() {
        let f = fonts();
        let full = layout(&f, "Ship it", &style(), rect(), 1.0);
        let half_rect = PxRect {
            x: 43,
            y: 115,
            w: 454,
            h: 288,
        };
        let half = layout(&f, "Ship it", &style(), half_rect, 0.5);
        assert_eq!(half.px_q, quantise_px(32.0));
        assert!(
            half.block.w * 2 <= full.block.w + 8,
            "half-scale block must be about half as wide"
        );
    }

    #[test]
    fn a_tile_is_produced_and_covers_the_ink() {
        let f = fonts();
        let l = layout(&f, "HOOK", &style(), rect(), 1.0);
        let tile = render_tile(&f, &l, &style(), 1.0, REVEAL_FULL).expect("ink means a tile");
        assert!(tile.pixmap.width() > 0 && tile.pixmap.height() > 0);
        let opaque = tile
            .pixmap
            .pixels()
            .iter()
            .filter(|p| p.alpha() > 200)
            .count();
        assert!(
            opaque > 100,
            "only {opaque} solid pixels, the glyphs did not draw"
        );
    }

    #[test]
    fn the_same_layout_rasterises_to_the_same_bytes_twice() {
        let l = layout(&fonts(), "Determinism", &style(), rect(), 1.0);
        let a = render_tile(&fonts(), &l, &style(), 1.0, REVEAL_FULL).expect("tile");
        let b = render_tile(&fonts(), &l, &style(), 1.0, REVEAL_FULL).expect("tile");
        assert_eq!(a.x_px, b.x_px);
        assert_eq!(a.y_px, b.y_px);
        assert_eq!(a.pixmap.data(), b.pixmap.data());
    }

    #[test]
    fn a_stroke_wider_than_the_cap_stops_growing_the_tile() {
        // Dilation is quartic in the stroke radius, so a huge `strokeWidth` must saturate.
        // Asserted on tile size, not time: two widths above the cap give the same tile.
        let f = fonts();
        let at = |width: f64| {
            let s = TextStyle {
                stroke: Some("#000000".into()),
                stroke_width: width,
                ..style()
            };
            let l = layout(&f, "O", &s, rect(), 1.0);
            let tile = render_tile(&f, &l, &s, 1.0, REVEAL_FULL).expect("tile");
            (tile.pixmap.width(), tile.pixmap.height())
        };

        let at_cap = at(MAX_STROKE_RADIUS_PX * 2.0);
        assert_eq!(
            at(40.0),
            at_cap,
            "a stroke past the cap still grew the tile"
        );
        // Below the cap the stroke is honoured exactly as before, so this is a ceiling and not a
        // flat rate.
        assert!(
            at(8.0).0 < at_cap.0,
            "the clamp swallowed a stroke it should have drawn: {:?} vs {at_cap:?}",
            at(8.0)
        );
    }

    #[test]
    fn text_the_deck_never_bounded_does_not_ask_for_an_enormous_pixmap() {
        // The raw-deck path does not cap text length, so the tile itself must be capped. 130 KB of
        // text is about what it takes to pass `MAX_TILE_PX` once auto-fit gives up.
        let f = fonts();
        let s = style();
        let long = "shipping every single day for a year ".repeat(3_500);
        let l = layout(&f, &long, &s, rect(), 1.0);
        assert!(
            l.block.h > MAX_TILE_PX,
            "the fixture must overflow the cap to be measuring it: {}",
            l.block.h
        );

        let tile = render_tile(&f, &l, &s, 1.0, REVEAL_FULL).expect("tile");
        assert!(
            tile.pixmap.width() <= MAX_TILE_PX.unsigned_abs()
                && tile.pixmap.height() <= MAX_TILE_PX.unsigned_abs(),
            "an unbounded block asked for a {}x{} pixmap",
            tile.pixmap.width(),
            tile.pixmap.height()
        );

        // The cap is a ceiling: ordinary copy still gets a tile the size of its text.
        let small = layout(&f, "Ship it", &s, rect(), 1.0);
        let small_tile = render_tile(&f, &small, &s, 1.0, REVEAL_FULL).expect("tile");
        assert!(
            small_tile.pixmap.height() < 400,
            "{}",
            small_tile.pixmap.height()
        );
    }

    #[test]
    fn a_stroke_and_a_shadow_from_a_hostile_deck_do_not_ask_for_an_enormous_pixmap() {
        // Huge blur, stroke and shadow values must not size the pixmap. Unclamped, this would
        // allocate hundreds of gigabytes, so only clamped values are compared.
        let f = fonts();
        let s = TextStyle {
            stroke: Some("#000000".into()),
            stroke_width: 4_096.0,
            shadow: Some(Shadow {
                dx: 0.0,
                dy: 0.0,
                blur: 100_000.0,
                color: "#000000cc".into(),
            }),
            ..style()
        };
        let l = layout(&f, "O", &s, rect(), 1.0);
        let tile = render_tile(&f, &l, &s, 1.0, REVEAL_FULL).expect("tile");
        #[allow(clippy::cast_sign_loss)]
        let margin = (MAX_TILE_GROW_PX as u32) * 2;
        assert!(
            tile.pixmap.width() <= rect().w.unsigned_abs() + margin
                && tile.pixmap.height() <= rect().h.unsigned_abs() + margin,
            "a hostile deck inflated the tile to {}x{}",
            tile.pixmap.width(),
            tile.pixmap.height()
        );
    }

    #[test]
    fn a_runnable_control_for_the_tile_growth_cap() {
        // Values chosen so both directions terminate: a blur of 300 is 450 px of growth uncapped
        // and 256 capped, and `Mask8::blur` is linear in area either way.
        let f = fonts();
        let at = |blur: f64| {
            let s = TextStyle {
                shadow: Some(Shadow {
                    dx: 0.0,
                    dy: 0.0,
                    blur,
                    color: "#000000cc".into(),
                }),
                ..style()
            };
            let l = layout(&f, "O", &s, rect(), 1.0);
            render_tile(&f, &l, &s, 1.0, REVEAL_FULL)
                .expect("tile")
                .pixmap
                .width()
        };
        assert_eq!(at(300.0), at(600.0), "growth past the cap was not clamped");
        assert!(
            at(20.0) < at(300.0),
            "the cap is a ceiling, not a flat rate"
        );
    }

    #[test]
    fn a_stroke_grows_the_tile_and_adds_ink_outside_the_glyphs() {
        let f = fonts();
        let plain = TextStyle {
            stroke: None,
            stroke_width: 0.0,
            ..style()
        };
        let stroked = TextStyle {
            stroke: Some("#000000".into()),
            stroke_width: 8.0,
            ..style()
        };
        let l = layout(&f, "O", &plain, rect(), 1.0);
        let a = render_tile(&f, &l, &plain, 1.0, REVEAL_FULL).expect("tile");
        let b = render_tile(&f, &l, &stroked, 1.0, REVEAL_FULL).expect("tile");
        let ink_a = a.pixmap.pixels().iter().filter(|p| p.alpha() > 0).count();
        let ink_b = b.pixmap.pixels().iter().filter(|p| p.alpha() > 0).count();
        assert!(
            ink_b > ink_a,
            "the stroke must add covered pixels ({ink_b} vs {ink_a})"
        );
    }

    #[test]
    fn a_plate_wraps_the_measured_text_and_not_the_rect() {
        let f = fonts();
        let s = TextStyle {
            background: Some("#000000cc".into()),
            pad_px: 20.0,
            radius_px: 14.0,
            ..style()
        };
        let l = layout(&f, "hi", &s, rect(), 1.0);
        let tile = render_tile(&f, &l, &s, 1.0, REVEAL_FULL).expect("tile");
        // The plate is the block plus padding, which for a two-character word is far narrower
        // than the 908px rect it was laid out in.
        assert!(
            i32::try_from(tile.pixmap.width()).unwrap_or(i32::MAX) < rect().w,
            "the plate spanned the whole rect"
        );
    }

    #[test]
    fn a_shadow_darkens_pixels_the_glyph_itself_does_not_cover() {
        let f = fonts();
        let s = TextStyle {
            stroke: None,
            stroke_width: 0.0,
            shadow: Some(Shadow {
                dx: 0.0,
                dy: 10.0,
                blur: 24.0,
                color: "#000000cc".into(),
            }),
            ..style()
        };
        let l = layout(&f, "S", &s, rect(), 1.0);
        let with = render_tile(&f, &l, &s, 1.0, REVEAL_FULL).expect("tile");
        let without_style = TextStyle {
            shadow: None,
            ..s.clone()
        };
        let without = render_tile(&f, &l, &without_style, 1.0, REVEAL_FULL).expect("tile");
        let ink_with = with
            .pixmap
            .pixels()
            .iter()
            .filter(|p| p.alpha() > 0)
            .count();
        let ink_without = without
            .pixmap
            .pixels()
            .iter()
            .filter(|p| p.alpha() > 0)
            .count();
        assert!(
            ink_with > ink_without * 2,
            "the blurred shadow should cover much more area"
        );
    }

    #[test]
    fn a_partial_reveal_draws_a_prefix_of_the_glyphs() {
        let f = fonts();
        let l = layout(&f, "TYPEWRITER", &style(), rect(), 1.0);
        let full = render_tile(&f, &l, &style(), 1.0, REVEAL_FULL).expect("tile");
        let half = render_tile(&f, &l, &style(), 1.0, REVEAL_FULL / 2).expect("tile");
        assert!(half.pixmap.width() < full.pixmap.width());
        assert!(
            render_tile(&f, &l, &style(), 1.0, 0).is_none(),
            "nothing revealed, nothing drawn"
        );
    }

    #[test]
    fn empty_text_produces_no_tile() {
        let f = fonts();
        let l = layout(&fonts(), "", &style(), rect(), 1.0);
        assert!(render_tile(&f, &l, &style(), 1.0, REVEAL_FULL).is_none());
    }

    #[test]
    fn clusters_reassemble_into_the_original_string() {
        for s in [
            "",
            "abc",
            "e\u{0301}cole",
            "\u{1F1E9}\u{1F1EA}",
            "a\r\nb",
            "\u{1F468}\u{200D}\u{1F469}",
        ] {
            let joined: String = grapheme::clusters(s).collect();
            assert_eq!(joined, s, "{s:?} did not round-trip");
        }
    }

    #[test]
    fn a_combining_accent_never_starts_a_cluster() {
        let v: Vec<&str> = grapheme::clusters("e\u{0301}x").collect();
        assert_eq!(v, vec!["e\u{0301}", "x"]);
    }

    #[test]
    fn a_flag_is_one_cluster_and_three_indicators_are_two() {
        let two: Vec<&str> = grapheme::clusters("\u{1F1E9}\u{1F1EA}").collect();
        assert_eq!(two.len(), 1);
        let three: Vec<&str> = grapheme::clusters("\u{1F1E9}\u{1F1EA}\u{1F1EB}").collect();
        assert_eq!(three.len(), 2);
    }

    #[test]
    fn a_zero_width_joiner_sequence_stays_intact() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let v: Vec<&str> = grapheme::clusters(family).collect();
        assert_eq!(v.len(), 1, "a ZWJ sequence must not be split across lines");
    }

    #[test]
    fn crlf_is_one_cluster() {
        let v: Vec<&str> = grapheme::clusters("a\r\nb").collect();
        assert_eq!(v, vec!["a", "\r\n", "b"]);
    }

    #[test]
    fn box_sizes_grow_with_sigma_and_stay_odd() {
        for sigma in [0.5, 1.0, 4.0, 12.0] {
            let sizes = box_sizes(sigma);
            assert!(sizes.iter().all(|s| s % 2 == 1), "{sigma}: {sizes:?}");
        }
        assert!(box_sizes(12.0)[0] > box_sizes(1.0)[0]);
    }
}
