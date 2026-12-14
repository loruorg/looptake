//! `splitscreen`: the problem on one half of the frame and its answer on the other.
//!
//! Split top and bottom: two columns in 9:16 are too narrow. The first pane shows alone for a
//! beat, then the answer arrives (three slides). Only the second pane is on the accent.

use looptake_core::deck::{Align, Deck, Media, Rect, TextStyle};

use super::{
    CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, ENTER_NONE, HOOK_BOX_ID,
    Options, Theme, boxed, call_to_action, cta_rect, inset_rect, read_ms, read_ms_all, required,
    stack,
};

/// The id of the pane that states the problem.
pub const BEFORE_BOX_ID: &str = "before";

/// The id of the pane that answers it.
pub const AFTER_BOX_ID: &str = "after";

/// Top pane, in content-rectangle fractions.
const TOP_PANE: (f64, f64) = (0.04, 0.42);

/// Bottom pane. The gap between the two is the split.
const BOTTOM_PANE: (f64, f64) = (0.54, 0.42);

/// The copy a split screen is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim, naming the comparison.
    pub hook: String,
    /// The pane that states the problem.
    pub left: String,
    /// The pane that answers it.
    pub right: String,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A split screen from a hook and its two panes.
    #[must_use]
    pub fn new(hook: impl Into<String>, left: impl Into<String>, right: impl Into<String>) -> Self {
        Self {
            hook: hook.into(),
            left: left.into(),
            right: right.into(),
            cta: None,
        }
    }
}

/// A pane rect from its `(y, h)` pair.
fn pane(bounds: (f64, f64)) -> Rect {
    inset_rect(0.0, bounds.0, 1.0, bounds.1)
}

/// Compose a split screen.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook or either blank pane.
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let left = required("left", &input.left)?;
    let right = required("right", &input.right)?;

    let centred = TextStyle {
        align: Align::Center,
        ..theme.item()
    };
    let problem = theme.plated(centred.clone());
    let problem_past = theme.plated(theme.dimmed(centred.clone()));
    let answer = theme.accented(centred);

    let mut builder = DeckBuilder::new();

    builder.push(
        read_ms(&hook),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.12, 0.54),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    // The problem, alone, in the half of the frame it will keep.
    builder.push(
        read_ms(&left),
        Media::None,
        vec![boxed(
            BEFORE_BOX_ID,
            &left,
            pane(TOP_PANE),
            problem,
            ENTER_ITEM,
        )],
        CUT,
    );

    // The answer under it. The first pane does not re-enter: it is already on screen.
    builder.push(
        read_ms_all([left.as_str(), right.as_str()]),
        Media::None,
        vec![
            boxed(
                BEFORE_BOX_ID,
                &left,
                pane(TOP_PANE),
                problem_past,
                ENTER_NONE,
            ),
            boxed(AFTER_BOX_ID, &right, pane(BOTTOM_PANE), answer, ENTER_ITEM),
        ],
        CUT,
    );

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input::new(
            "Before and after, same team",
            "Twelve hours a week on content",
            "Twelve minutes a week on content",
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn the_answer_arrives_after_the_problem_has_been_held_alone() {
        // The second pane must arrive after the first.
        let deck = compose_default(&input());
        assert_eq!(deck.slides.len(), 3);
        assert_eq!(deck.slides[1].boxes.len(), 1, "the problem is held alone");
        assert_eq!(deck.slides[1].boxes[0].id, BEFORE_BOX_ID);
        assert_eq!(deck.slides[2].boxes.len(), 2, "then the answer joins it");
        assert_eq!(deck.slides[2].boxes[1].id, AFTER_BOX_ID);
    }

    #[test]
    fn the_problem_pane_does_not_move_or_re_enter_when_the_answer_lands() {
        let deck = compose_default(&input());
        assert_eq!(deck.slides[2].boxes[0].rect, deck.slides[1].boxes[0].rect);
        assert_eq!(deck.slides[1].boxes[0].enter, ENTER_ITEM);
        assert_eq!(
            deck.slides[2].boxes[0].enter, ENTER_NONE,
            "it is already on screen"
        );
        assert_eq!(deck.slides[2].boxes[1].enter, ENTER_ITEM);
    }

    #[test]
    fn the_split_is_horizontal_and_the_panes_are_full_width() {
        // Two columns in a 9:16 frame are about 400 px wide at 1080, which the auto-fit would
        // shrink to a size nobody reads on a phone.
        let deck = compose_default(&input());
        let before = deck.slides[2].boxes[0].rect;
        let after = deck.slides[2].boxes[1].rect;
        assert!(
            (before.x - after.x).abs() < 1e-9,
            "the panes share a left edge"
        );
        assert!((before.w - after.w).abs() < 1e-9, "and a width");
        assert!(
            before.w > 0.5,
            "each pane must have the full readable width"
        );
        assert!(
            before.y + before.h <= after.y,
            "top pane above bottom pane, with a gap"
        );
    }

    #[test]
    fn only_the_answer_carries_the_accent() {
        // A viewer scanning at thumb speed reads colour before words, and the colour has to say
        // which half is being argued for.
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        let comparison = &deck.slides[2];
        assert_ne!(
            comparison.boxes[0].style.background.as_deref(),
            Some(accent.as_str())
        );
        assert_eq!(
            comparison.boxes[1].style.background.as_deref(),
            Some(accent.as_str())
        );
        assert_eq!(
            comparison.boxes[1].style.color,
            crate::color::to_hex(theme.on_accent)
        );
    }

    #[test]
    fn both_panes_are_plated_so_neither_reads_as_the_background() {
        let deck = compose_default(&input());
        for text_box in &deck.slides[2].boxes {
            assert!(
                text_box.style.background.is_some(),
                "`{}` has no plate",
                text_box.id
            );
            assert!(text_box.style.radius_px > 0.0);
        }
    }

    #[test]
    fn a_missing_pane_is_refused_rather_than_composed_as_a_half_comparison() {
        for (field, broken) in [
            ("hook", Input::new("", "a", "b")),
            ("left", Input::new("hook", "   ", "b")),
            ("right", Input::new("hook", "a", "")),
        ] {
            assert_eq!(
                compose(&broken, &Theme::looptake(), &Options::default()),
                Err(ComposeError::MissingCopy { field })
            );
        }
    }

    #[test]
    fn the_comparison_is_held_long_enough_to_read_both_panes() {
        // The last slide has twice as much on it as the one before, so a hold sized for one pane
        // would cut the answer off mid-sentence.
        let deck = compose_default(&input());
        assert!(deck.slides[2].duration_ms() >= deck.slides[1].duration_ms());
    }
}
