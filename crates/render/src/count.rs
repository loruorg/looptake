//! The `count` entrance: the first number in a box runs up from zero to the value it shows.
//!
//! The box is laid out once, at its final text, and each frame swaps the digits of that number in
//! place. Every glyph keeps its position in the final layout, so the line does not re-centre as
//! the number grows, and in a mono face (the stat video's number) the digits sit on one pitch.
//! Slots the value has not reached yet stay empty, and a prefix set against the number (`$`, `+`)
//! moves in to touch the first digit drawn. Prefix, suffix, decimals and separators are kept:
//! `$1.2M` counts `$0.0M`, `$0.3M`, …; `1,284,000` counts `0`, `64,200`, ….

use crate::text::TextLayout;
use crate::timeline::UNIT;

/// The most digits a number may have and still count; a longer one is drawn as is.
///
/// Keeps `value * UNIT` inside `u128`.
const MAX_DIGITS: usize = 30;

/// The first number in a run of characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Number {
    /// Index of its first character, always a digit.
    pub start: usize,
    /// One past its last character, always a digit.
    pub end: usize,
    /// Its digits read as one integer, separators dropped: `1,284,000` is 1284000, `4.8` is 48.
    pub value: u128,
    /// Index of the units digit: the last digit before a decimal mark, or else the last digit.
    ///
    /// Drawn on every frame, so a count opens on `0` or `0.0` rather than on nothing.
    pub units: usize,
}

const fn is_separator(c: char) -> bool {
    matches!(c, ',' | '.')
}

impl Number {
    /// The first number in `chars`: a run of digits, with `,` or `.` allowed between two digits.
    ///
    /// `None` when there is no digit, or more than [`MAX_DIGITS`].
    #[must_use]
    pub fn find(chars: &[char]) -> Option<Self> {
        let start = chars.iter().position(char::is_ascii_digit)?;
        let mut end = start + 1;
        while let Some(&c) = chars.get(end) {
            let joins = is_separator(c) && chars.get(end + 1).is_some_and(char::is_ascii_digit);
            if !(c.is_ascii_digit() || joins) {
                break;
            }
            end += 1;
        }
        let run = chars.get(start..end)?;
        if run.iter().filter(|c| c.is_ascii_digit()).count() > MAX_DIGITS {
            return None;
        }
        let value = run
            .iter()
            .filter_map(|c| c.to_digit(10))
            .fold(0u128, |value, digit| value * 10 + u128::from(digit));
        Some(Self {
            start,
            end,
            value,
            units: start + units_offset(run),
        })
    }

    /// What each character of the number reads at `progress_q` (1024ths of the way to its
    /// value): `Some` to draw, `None` for a slot the count has not reached.
    ///
    /// Rounded down, so the value is reached only at `UNIT`.
    #[must_use]
    pub fn read_at(&self, chars: &[char], progress_q: u16) -> Vec<Option<char>> {
        let mut remaining = self.value * u128::from(progress_q.min(UNIT)) / u128::from(UNIT);
        let mut out = vec![None; self.end.saturating_sub(self.start)];
        // Right to left, so the value's digits are right-aligned in the number's digit slots.
        for (offset, slot) in out.iter_mut().enumerate().rev() {
            let index = self.start + offset;
            let Some(&c) = chars.get(index) else {
                continue;
            };
            if c.is_ascii_digit() {
                if index < self.units && remaining == 0 {
                    continue;
                }
                #[allow(clippy::cast_possible_truncation)] // A remainder of 10 is below 10.
                let digit = (remaining % 10) as u32;
                remaining /= 10;
                *slot = char::from_digit(digit, 10);
            } else if index > self.units || remaining > 0 {
                // A decimal mark is always drawn; a group separator only with a digit before it.
                *slot = Some(c);
            }
        }
        out
    }
}

/// Offset in `run` of its units digit. `run` starts and ends with a digit.
///
/// The last separator is a decimal mark when it is not followed by exactly three digits
/// (`1.2`, `1,5`), when it differs from the separator before it (`1,284.500`), or when it is the
/// only `.` (`1.284`, read as English). Otherwise it groups thousands (`1,284`, `1.284.000`).
fn units_offset(run: &[char]) -> usize {
    let last_digit = run.len().saturating_sub(1);
    let mut separators = run
        .iter()
        .enumerate()
        .filter(|(_, c)| is_separator(**c))
        .rev();
    let Some((at, &mark)) = separators.next() else {
        return last_digit;
    };
    let previous = separators.next().map(|(_, c)| *c);
    let after = run.len() - at - 1;
    let decimal = after != 3 || previous.map_or(mark == '.', |p| p != mark);
    if decimal {
        at.saturating_sub(1)
    } else {
        last_digit
    }
}

/// `layout` with its first number counted `progress_q` (1024ths) of the way to its value.
///
/// `None` when the layout should be drawn as is: the count has landed, or there is no number.
#[must_use]
pub fn counted(layout: &TextLayout, progress_q: u16) -> Option<TextLayout> {
    if progress_q >= UNIT {
        return None;
    }
    let slots: Vec<(usize, usize)> = layout
        .lines
        .iter()
        .enumerate()
        .flat_map(|(line, laid)| (0..laid.glyphs.len()).map(move |glyph| (line, glyph)))
        .collect();
    let glyph = |slot: usize| {
        slots
            .get(slot)
            .and_then(|&(line, index)| layout.lines.get(line)?.glyphs.get(index))
    };
    let chars: Vec<char> = (0..slots.len())
        .filter_map(|slot| glyph(slot).map(|g| g.ch))
        .collect();
    let number = Number::find(&chars)?;
    let reads = number.read_at(&chars, progress_q);

    let mut out = layout.clone();
    let mut keep = vec![true; slots.len()];
    for (offset, read) in reads.iter().enumerate() {
        let slot = number.start + offset;
        let Some(&(line, index)) = slots.get(slot) else {
            continue;
        };
        match (
            read,
            out.lines
                .get_mut(line)
                .and_then(|l| l.glyphs.get_mut(index)),
        ) {
            (Some(c), Some(laid)) => laid.ch = *c,
            (None, _) => keep[slot] = false,
            (Some(_), None) => {}
        }
    }

    // Move a prefix set against the number (`$`, `+`, `x`) in to the first digit drawn. Only on
    // the number's own line: a number that wrapped keeps its prefix where it was laid.
    let first_drawn = reads.iter().position(Option::is_some).unwrap_or(0);
    let shift = match (glyph(number.start), glyph(number.start + first_drawn)) {
        (Some(from), Some(to))
            if slots.get(number.start).map(|s| s.0)
                == slots.get(number.start + first_drawn).map(|s| s.0) =>
        {
            to.x_px - from.x_px
        }
        _ => 0,
    };
    let number_line = slots.get(number.start).map(|s| s.0);
    for slot in (0..number.start).rev() {
        let Some(&(line, index)) = slots.get(slot) else {
            break;
        };
        if Some(line) != number_line || chars.get(slot).is_none_or(|c| c.is_whitespace()) {
            break;
        }
        if let Some(laid) = out
            .lines
            .get_mut(line)
            .and_then(|l| l.glyphs.get_mut(index))
        {
            laid.x_px += shift;
        }
    }

    let mut slot = 0;
    for line in &mut out.lines {
        line.glyphs.retain(|_| {
            let kept = keep.get(slot).copied().unwrap_or(true);
            slot += 1;
            kept
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::FontSet;
    use crate::text::{PxRect, layout};
    use looptake_core::deck::{Align, FontFamily, TextStyle};

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    /// The text a number reads at a progress, with `_` for an empty slot.
    fn reads(text: &str, progress_q: u16) -> String {
        let all = chars(text);
        let Some(number) = Number::find(&all) else {
            return text.to_owned();
        };
        let mut out: String = all.get(..number.start).unwrap_or_default().iter().collect();
        for read in number.read_at(&all, progress_q) {
            out.push(read.unwrap_or('_'));
        }
        out.extend(all.get(number.end..).unwrap_or_default());
        out
    }

    #[test]
    fn the_first_number_is_found_with_its_separators_and_units_digit() {
        let found =
            |text: &str| Number::find(&chars(text)).map(|n| (n.start, n.end, n.value, n.units));
        assert_eq!(found("$1.2M"), Some((1, 4, 12, 1)));
        assert_eq!(found("312%"), Some((0, 3, 312, 2)));
        assert_eq!(
            found("4.8/5"),
            Some((0, 3, 48, 0)),
            "only the first number counts"
        );
        assert_eq!(found("1,284,000"), Some((0, 9, 1_284_000, 8)));
        assert_eq!(found("10x"), Some((0, 2, 10, 1)));
        assert_eq!(
            found("1.284.000"),
            Some((0, 9, 1_284_000, 8)),
            "dots grouping"
        );
        assert_eq!(found("1,5 Mio."), Some((0, 3, 15, 0)), "a comma decimal");
        assert_eq!(found("1,284.50"), Some((0, 8, 128_450, 4)));
        assert_eq!(
            found("Grew 3."),
            Some((5, 6, 3, 5)),
            "a full stop is not a decimal mark"
        );
        assert_eq!(found("none"), None);
        assert_eq!(found(&"9".repeat(31)), None, "too long to count");
    }

    #[test]
    fn a_count_keeps_prefix_suffix_decimals_and_grouping() {
        assert_eq!(reads("$1.2M", 0), "$0.0M");
        assert_eq!(reads("$1.2M", 512), "$0.6M");
        assert_eq!(reads("312%", 0), "__0%");
        assert_eq!(reads("312%", 512), "156%");
        assert_eq!(reads("312%", 100), "_30%");
        assert_eq!(reads("4.8/5", 256), "1.2/5");
        assert_eq!(reads("1,284,000", 0), "________0");
        assert_eq!(reads("1,284,000", 50), "___62,695");
        assert_eq!(reads("1,284,000", 1023), "1,282,746");
        assert_eq!(reads("10x", 512), "_5x");
        assert_eq!(reads("10x", UNIT), "10x", "lands on the value");
    }

    fn number_layout(fonts: &FontSet, text: &str) -> TextLayout {
        let style = TextStyle {
            font: FontFamily::Mono,
            size_pt: 120.0,
            align: Align::Center,
            ..TextStyle::default()
        };
        let rect = PxRect {
            x: 0,
            y: 0,
            w: 1000,
            h: 400,
        };
        layout(fonts, text, &style, rect, 1.0)
    }

    #[test]
    fn every_glyph_stays_where_the_final_layout_put_it() {
        let fonts = FontSet::embedded().expect("fonts");
        let laid = number_layout(&fonts, "1,284,000");
        let final_x: Vec<i32> = laid.lines[0].glyphs.iter().map(|g| g.x_px).collect();
        for progress in [0, 1, 40, 300, 700, 1000, 1023] {
            let frame = counted(&laid, progress).expect("a number to count");
            let line = &frame.lines[0];
            assert_eq!(line.x_px, laid.lines[0].x_px);
            for glyph in &line.glyphs {
                assert!(final_x.contains(&glyph.x_px), "{progress}: {glyph:?} moved");
            }
            // Right-aligned in the slots: the last digit is always on the last slot.
            assert_eq!(line.glyphs.last().map(|g| g.x_px), final_x.last().copied());
        }
        assert_eq!(
            counted(&laid, UNIT),
            None,
            "the last frame is the layout itself"
        );
    }

    #[test]
    fn a_prefix_moves_in_to_touch_the_first_digit_drawn() {
        let fonts = FontSet::embedded().expect("fonts");
        let laid = number_layout(&fonts, "+312%");
        let glyphs = &laid.lines[0].glyphs;
        let frame = counted(&laid, 100).expect("a number to count");
        let drawn: String = frame.lines[0].glyphs.iter().map(|g| g.ch).collect();
        assert_eq!(drawn, "+30%");
        // `+` now sits in the slot of the `3` it no longer has, right before the `3` of `30`.
        // Within a pixel: each pen position is rounded on its own.
        assert!(frame.lines[0].glyphs[0].x_px.abs_diff(glyphs[1].x_px) <= 1);
        assert_eq!(frame.lines[0].glyphs[1].x_px, glyphs[2].x_px);
    }

    #[test]
    fn text_without_a_number_is_drawn_as_is() {
        let fonts = FontSet::embedded().expect("fonts");
        assert_eq!(counted(&number_layout(&fonts, "Half"), 0), None);
    }
}
