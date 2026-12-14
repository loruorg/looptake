//! `walloftext`: the whole frame given over to type, one idea at a time. The Turbo default.
//!
//! Lines stack and stay, earlier ones dimmed to [`Theme::muted`], so the final frame carries the
//! whole argument. The hook ([`SIZE_HOOK`]) has its own frame; the wall uses [`SIZE_TITLE`].

use looptake_core::deck::{Deck, Media, Rect, TextBox};

use super::{
    BODY_BOX_ID, CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, ENTER_NONE,
    HOOK_BOX_ID, Options, Theme, boxed, call_to_action, cta_rect, inset_rect, list, read_ms,
    required, stack,
};

/// Fewest lines a wall can be built from.
///
/// One line plus a hook is `fadein`.
pub const MIN_LINES: usize = 2;

/// Most lines the frame can hold and stay readable.
///
/// Six bands keep [`SIZE_TITLE`] lines readable after auto-fit.
pub const MAX_LINES: usize = 6;

/// Where the stack starts, as a fraction of the content rectangle.
const WALL_TOP: f64 = 0.0;

/// How much of the content rectangle the stack occupies: all of it above the captions.
const WALL_HEIGHT: f64 = super::ABOVE_CAPTIONS;

/// How much of its own band a line's box fills, leaving the rest as the gap between lines.
///
/// At 0.86 the gap between lines is wider than leading, so lines read as separate.
const BAND_FILL: f64 = 0.86;

/// The copy a wall of text is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim, alone on the first frame.
    pub hook: String,
    /// The lines of the wall, in the order they arrive.
    pub lines: Vec<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A wall from a hook and its lines.
    #[must_use]
    pub fn new(hook: impl Into<String>, lines: impl IntoIterator<Item = String>) -> Self {
        Self {
            hook: hook.into(),
            lines: lines.into_iter().collect(),
            cta: None,
        }
    }
}

/// The vertical band line `index` of `count` occupies.
fn line_rect(count: usize, index: usize) -> Rect {
    #[allow(clippy::cast_precision_loss)] // Both are bounded by MAX_LINES.
    let (n, i) = (count.max(1) as f64, index as f64);
    let band = WALL_HEIGHT / n;
    inset_rect(0.0, WALL_TOP + band * i, 1.0, band * BAND_FILL)
}

/// Compose a wall of text.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook, and [`ComposeError::TooFew`] /
/// [`ComposeError::TooMany`] when the line count is outside [`MIN_LINES`]..=[`MAX_LINES`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let lines = list("lines", &input.lines, MIN_LINES, MAX_LINES)?;

    let mut builder = DeckBuilder::new();

    // The hook, alone, dissolving into the wall. A cut here would read as two separate videos
    // stitched together; the dissolve says "and here is why".
    builder.push(
        read_ms(&hook),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.0, super::ABOVE_CAPTIONS),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    let live = theme.title();
    let past = theme.dimmed(live.clone());
    for revealed in 1..=lines.len() {
        let boxes: Vec<TextBox> = lines[..revealed]
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let newest = i + 1 == revealed;
                boxed(
                    format!("{BODY_BOX_ID}-{i}"),
                    line,
                    line_rect(lines.len(), i),
                    if newest { live.clone() } else { past.clone() },
                    // Only the arriving line moves. Re-animating the lines already on screen
                    // would make every slide look like a fresh layout rather than a growing one.
                    if newest { ENTER_ITEM } else { ENTER_NONE },
                )
            })
            .collect();

        let newest = lines.get(revealed - 1).map_or("", String::as_str);
        builder.push(read_ms(newest), Media::None, boxes, CUT);
    }

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::TextTransform;

    fn input() -> Input {
        Input::new(
            "Nobody tells you this about shipping daily",
            [
                "The first ten posts do nothing".to_owned(),
                "The next ninety compound".to_owned(),
                "Consistency is the whole strategy".to_owned(),
            ],
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn the_wall_keeps_every_earlier_line_on_screen() {
        // Lines accumulate, so the final frame carries the whole argument.
        let deck = compose_default(&input());
        let wall = &deck.slides[1..];
        assert_eq!(wall.len(), 3, "one slide per line after the hook");
        for (i, slide) in wall.iter().enumerate() {
            assert_eq!(
                slide.boxes.len(),
                i + 1,
                "slide {i} must show every line so far"
            );
        }
        let last = deck.slides.last().expect("a last slide");
        let texts: Vec<&str> = last.boxes.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "The first ten posts do nothing",
                "The next ninety compound",
                "Consistency is the whole strategy",
            ]
        );
    }

    #[test]
    fn only_the_arriving_line_is_at_full_ink_and_only_it_animates() {
        // Re-animating the lines already on screen makes every slide look like a fresh layout
        // rather than a growing one, and dimming nothing loses the reading order entirely.
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let last = deck.slides.last().expect("a last slide");
        let live = crate::color::to_hex(theme.ink);
        let past = crate::color::to_hex(theme.muted);

        assert_eq!(last.boxes[0].style.color, past);
        assert_eq!(last.boxes[1].style.color, past);
        assert_eq!(last.boxes[2].style.color, live);
        assert_eq!(last.boxes[0].enter, ENTER_NONE);
        assert_eq!(last.boxes[2].enter, ENTER_ITEM);
    }

    #[test]
    fn a_line_keeps_the_same_band_on_every_slide_it_appears_on() {
        // If a line moved as the stack grew, the "build" would read as a re-layout on every cut,
        // which is the single most template-looking thing a text format can do.
        let deck = compose_default(&input());
        let first_seen: Vec<_> = deck.slides[1].boxes.iter().map(|b| b.rect).collect();
        let last = deck.slides.last().expect("a last slide");
        assert_eq!(last.boxes[0].rect, first_seen[0]);
        for pair in last.boxes.windows(2) {
            assert!(
                pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y,
                "bands must not overlap: {:?} then {:?}",
                pair[0].rect,
                pair[1].rect
            );
        }
    }

    #[test]
    fn the_hook_has_the_frame_to_itself_and_is_the_largest_type() {
        let deck = compose_default(&input());
        let opener = &deck.slides[0];
        assert_eq!(opener.boxes.len(), 1);
        assert_eq!(opener.boxes[0].id, HOOK_BOX_ID);
        let wall_size = deck.slides[1].boxes[0].style.size_pt;
        assert!(opener.boxes[0].style.size_pt > wall_size);
        assert_eq!(
            opener.transition, DISSOLVE,
            "the hook dissolves into the wall"
        );
    }

    #[test]
    fn a_wall_needs_at_least_two_lines_and_refuses_more_than_six() {
        assert_eq!(
            compose(
                &Input::new("hook", ["only one".to_owned()]),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::TooFew {
                field: "lines",
                min: MIN_LINES,
                found: 1
            })
        );
        let seven: Vec<String> = (0..7).map(|i| format!("line {i}")).collect();
        assert_eq!(
            compose(
                &Input::new("hook", seven),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::TooMany {
                field: "lines",
                max: MAX_LINES,
                found: 7
            })
        );
        assert_eq!(
            compose(
                &Input::new("   ", ["a".to_owned(), "b".to_owned()]),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::MissingCopy { field: "hook" })
        );
    }

    #[test]
    fn six_lines_still_fit_inside_the_safe_area_without_overlapping() {
        // The band arithmetic is the only thing standing between "six lines" and a sixth line
        // under the caption bar, which is invisible in our preview and invisible to nobody else.
        let six: Vec<String> = (0..MAX_LINES).map(|i| format!("line number {i}")).collect();
        let deck = compose_default(&Input::new("hook", six));
        let last = deck.slides.last().expect("a last slide");
        assert_eq!(last.boxes.len(), MAX_LINES);
        for text_box in &last.boxes {
            assert!(text_box.rect.is_inside_frame(), "{:?}", text_box.rect);
            assert!(text_box.rect.y + text_box.rect.h <= super::super::CONTENT_BOTTOM + 1e-9);
        }
    }

    #[test]
    fn the_wall_never_shouts_at_the_reader() {
        // `upper` on a wall of text is the format's oldest failure mode: it reads as a warning
        // label, and at six lines it is genuinely harder to read than sentence case.
        let deck = compose_default(&input());
        for slide in &deck.slides {
            for text_box in &slide.boxes {
                assert_eq!(
                    text_box.style.transform,
                    TextTransform::None,
                    "{}",
                    text_box.id
                );
            }
        }
    }
}
