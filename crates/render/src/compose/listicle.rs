//! `listicle`: a numbered countdown.
//!
//! Each item frame opens on its position as a giant accent numeral, with the total beside it
//! (`1 / 3`): the total gives viewers a reason to stay. The item itself lands a beat later, on the
//! word that says it once a voice-over is anchored. Items show one at a time with no recap, in
//! the same layout.

use looptake_core::deck::{Align, Deck, FontFamily, Media, TextStyle};

use super::{
    ABOVE_CAPTIONS, CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, ENTER_STAT,
    HOOK_BOX_ID, Options, SECOND_BEAT_MS, SIZE_HOOK, SIZE_ITEM, SIZE_NUMERAL, Theme, boxed,
    call_to_action, cta_rect, inset_rect, list, read_ms, required, stack,
};

/// Fewest items that read as a countdown.
///
/// Two is a comparison (`splitscreen`).
pub const MIN_ITEMS: usize = 3;

/// Most items, leaving room for the hook inside [`super::MAX_SLIDES`].
pub const MAX_ITEMS: usize = 6;

/// Height of the numeral's band, as a fraction of the content rectangle: one line of
/// [`SIZE_NUMERAL`].
const NUMERAL_H: f64 = 0.3;

/// Where the total sits: right of a one-digit numeral, on its lower half, so `1 / 3` reads as one
/// figure with the position dominant.
const TOTAL_X: f64 = 0.24;

/// Where the item starts: under the numeral, and three lines of [`SIZE_HOOK`] tall, so a short
/// item and a long one both sit close under it.
const ITEM_TOP: f64 = 0.3;

/// The copy a listicle is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim, which should name the number.
    pub hook: String,
    /// The items, in the order they are counted.
    pub items: Vec<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A listicle from a hook and its items.
    #[must_use]
    pub fn new(hook: impl Into<String>, items: impl IntoIterator<Item = String>) -> Self {
        Self {
            hook: hook.into(),
            items: items.into_iter().collect(),
            cta: None,
        }
    }
}

/// Compose a listicle.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook, and [`ComposeError::TooFew`] /
/// [`ComposeError::TooMany`] outside [`MIN_ITEMS`]..=[`MAX_ITEMS`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let items = list("items", &input.items, MIN_ITEMS, MAX_ITEMS)?;

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms(&hook),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.0, ABOVE_CAPTIONS),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    // The position is the frame's accent and its largest type. Display, not mono: one digit has
    // no width to keep steady, and the display face's numerals are the heavier.
    let numeral = TextStyle {
        font: FontFamily::Display,
        size_pt: SIZE_NUMERAL,
        weight: 800,
        line_height: 1.0,
        align: Align::Left,
        color: crate::color::to_hex(theme.accent),
        ..theme.hook()
    };
    let total_style = TextStyle {
        size_pt: SIZE_ITEM,
        align: Align::Left,
        ..theme.dimmed(theme.label())
    };
    let item_style = TextStyle {
        size_pt: SIZE_HOOK,
        align: Align::Left,
        ..theme.hook()
    };

    let total = items.len();
    for (index, item) in items.iter().enumerate() {
        builder.push(
            read_ms(item).saturating_add(SECOND_BEAT_MS),
            Media::None,
            vec![
                boxed(
                    format!("badge-{index}"),
                    format!("{}", index + 1),
                    inset_rect(0.0, 0.0, TOTAL_X, NUMERAL_H),
                    numeral.clone(),
                    ENTER_STAT,
                ),
                boxed(
                    format!("total-{index}"),
                    format!("/ {total}"),
                    inset_rect(TOTAL_X, NUMERAL_H * 0.48, 0.4, NUMERAL_H * 0.4),
                    total_style.clone(),
                    ENTER_STAT,
                ),
                boxed(
                    format!("item-{index}"),
                    item,
                    stack(ITEM_TOP, 0.33),
                    item_style.clone(),
                    ENTER_ITEM.at(SECOND_BEAT_MS),
                ),
            ],
            CUT,
        );
    }

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input::new(
            "Five hooks that still work in 2026",
            [
                "The mistake everyone makes".to_owned(),
                "What nobody tells beginners".to_owned(),
                "The one metric that matters".to_owned(),
                "Why your last launch flopped".to_owned(),
                "Steal this in ten seconds".to_owned(),
            ],
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn every_item_frame_says_how_many_are_left() {
        // The denominator is the retention mechanism. Without it a countdown is a list of
        // unrelated cards, and the viewer has no reason to stay for the fourth.
        let deck = compose_default(&input());
        let badges: Vec<String> = deck.slides[1..]
            .iter()
            .map(|s| format!("{} {}", s.boxes[0].text, s.boxes[1].text))
            .collect();
        assert_eq!(badges, vec!["1 / 5", "2 / 5", "3 / 5", "4 / 5", "5 / 5"]);
    }

    #[test]
    fn each_item_gets_the_frame_to_itself() {
        // Stacking five alternatives shrinks each to a size nobody reads on a phone. Unlike
        // `walloftext`, whose lines are one argument, these are alternatives.
        let deck = compose_default(&input());
        for slide in &deck.slides[1..] {
            assert_eq!(
                slide.boxes.len(),
                3,
                "a numeral, its total and one item, nothing else"
            );
        }
        let shown: Vec<&str> = deck.slides[1..]
            .iter()
            .map(|s| s.boxes[2].text.as_str())
            .collect();
        assert_eq!(shown[0], "The mistake everyone makes");
        assert_eq!(shown[4], "Steal this in ten seconds");
    }

    #[test]
    fn the_layout_is_identical_on_every_item_frame() {
        // A countdown whose layout moves between items reads as five different videos.
        let deck = compose_default(&input());
        let first = &deck.slides[1];
        for slide in &deck.slides[2..] {
            assert_eq!(
                slide.boxes[0].rect, first.boxes[0].rect,
                "the badge must not move"
            );
            assert_eq!(
                slide.boxes[2].rect, first.boxes[2].rect,
                "the item must not move"
            );
            assert_eq!(slide.boxes[0].style, first.boxes[0].style);
        }
    }

    #[test]
    fn the_numeral_is_the_only_accent_and_the_largest_type_on_its_frame() {
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        for slide in &deck.slides[1..] {
            let numeral = &slide.boxes[0];
            assert_eq!(numeral.style.color, accent);
            assert!(numeral.style.background.is_none(), "ink, not a plate");
            for other in &slide.boxes[1..] {
                assert_ne!(other.style.color, accent, "{}", other.id);
                assert!(numeral.style.size_pt > other.style.size_pt);
            }
        }
    }

    #[test]
    fn the_item_lands_a_beat_after_its_numeral() {
        // The numeral is on the frame from its first moment, so the frame never waits empty for
        // the item; anchoring to a voice-over moves the item onto the word that says it.
        let deck = compose_default(&input());
        for slide in &deck.slides[1..] {
            assert_eq!(slide.boxes[0].enter.at_ms, 0);
            assert_eq!(slide.boxes[2].enter.at_ms, SECOND_BEAT_MS);
        }
    }

    #[test]
    fn a_two_item_listicle_is_refused_because_it_is_a_comparison() {
        let two = Input::new("hook", ["a".to_owned(), "b".to_owned()]);
        assert_eq!(
            compose(&two, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooFew {
                field: "items",
                min: MIN_ITEMS,
                found: 2
            })
        );
        let seven: Vec<String> = (0..7).map(|i| format!("item {i}")).collect();
        assert_eq!(
            compose(
                &Input::new("hook", seven),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::TooMany {
                field: "items",
                max: MAX_ITEMS,
                found: 7
            })
        );
    }

    #[test]
    fn the_badge_and_the_item_never_overlap_at_any_item_count() {
        for count in MIN_ITEMS..=MAX_ITEMS {
            let items: Vec<String> = (0..count).map(|i| format!("item {i}")).collect();
            let deck = compose_default(&Input::new("hook", items));
            for slide in &deck.slides[1..] {
                let badge = slide.boxes[0].rect;
                let item = slide.boxes[2].rect;
                assert!(
                    badge.y + badge.h <= item.y,
                    "count {count}: badge {badge:?} runs into item {item:?}"
                );
            }
        }
    }
}
