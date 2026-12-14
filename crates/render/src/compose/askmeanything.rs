//! `askmeanything`: a question on screen and a straight answer under it.
//!
//! On the answer frame the question stays, smaller and muted, so late viewers see what is being
//! answered. The `Q`/`A` markers are fixed mono symbols, not localised. Only the answer is plated
//! on the accent.

use looptake_core::deck::{Align, Deck, Media, TextStyle};

use super::{
    CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_BODY, ENTER_HOOK, ENTER_ITEM, ENTER_NONE,
    HOOK_BOX_ID, Options, SIZE_ITEM, Theme, boxed, call_to_action, cta_rect, inset_rect, read_ms,
    read_ms_all, required, stack,
};

/// The question marker.
///
/// A symbol rather than a word, so the frame reads the same whatever language the copy is in.
pub const QUESTION_MARK: &str = "Q";

/// The answer marker. See [`QUESTION_MARK`].
pub const ANSWER_MARK: &str = "A";

/// The id of the shrunk question on the answer frame.
pub const ECHO_BOX_ID: &str = "question";

/// The id of the answer.
pub const ANSWER_BOX_ID: &str = "answer";

/// The copy an AMA is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The question, in the words a buyer would actually use.
    pub question: String,
    /// The answer, straight and without a preamble.
    pub answer: String,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// An AMA from a question and its answer.
    #[must_use]
    pub fn new(question: impl Into<String>, answer: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            answer: answer.into(),
            cta: None,
        }
    }
}

/// Compose an AMA.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank question or answer.
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let question = required("question", &input.question)?;
    let answer = required("answer", &input.answer)?;

    let marker = TextStyle {
        align: Align::Left,
        ..theme.label()
    };
    let question_style = TextStyle {
        align: Align::Left,
        ..theme.hook()
    };
    let echo_style = TextStyle {
        align: Align::Left,
        size_pt: SIZE_ITEM,
        ..theme.dimmed(theme.title())
    };
    let answer_style = theme.accented(TextStyle {
        align: Align::Left,
        ..theme.title()
    });

    let mut builder = DeckBuilder::new();

    builder.push(
        read_ms(&question),
        Media::None,
        vec![
            boxed(
                "mark-q",
                QUESTION_MARK,
                inset_rect(0.0, 0.04, 0.3, 0.08),
                marker.clone(),
                ENTER_BODY,
            ),
            boxed(
                HOOK_BOX_ID,
                &question,
                stack(0.16, 0.50),
                question_style,
                ENTER_HOOK,
            ),
        ],
        // The question dissolves into the answer: they are one thought, and a cut between them
        // would read as two unrelated frames.
        DISSOLVE,
    );

    builder.push(
        read_ms_all([question.as_str(), answer.as_str()]),
        Media::None,
        vec![
            boxed(
                "mark-q",
                QUESTION_MARK,
                inset_rect(0.0, 0.02, 0.3, 0.06),
                theme.dimmed(marker.clone()),
                ENTER_NONE,
            ),
            boxed(
                ECHO_BOX_ID,
                &question,
                stack(0.10, 0.20),
                echo_style,
                ENTER_NONE,
            ),
            boxed(
                "mark-a",
                ANSWER_MARK,
                inset_rect(0.0, 0.34, 0.3, 0.06),
                marker,
                ENTER_BODY,
            ),
            boxed(
                ANSWER_BOX_ID,
                &answer,
                stack(0.42, 0.48),
                answer_style,
                ENTER_ITEM,
            ),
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
            "Does posting daily actually work?",
            "Yes, and the first three weeks are the part everybody quits during.",
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn the_question_survives_onto_the_answer_frame() {
        // A viewer who arrives two seconds late — which on these platforms is most of them —
        // would otherwise see an assertion with no idea what it is answering.
        let deck = compose_default(&input());
        assert_eq!(deck.slides.len(), 2);
        let echo = deck.slides[1]
            .boxes
            .iter()
            .find(|b| b.id == ECHO_BOX_ID)
            .expect("the question must still be on the answer frame");
        assert_eq!(echo.text, "Does posting daily actually work?");
        assert_eq!(echo.text, deck.slides[0].boxes[1].text);
    }

    #[test]
    fn the_echoed_question_is_smaller_and_quieter_than_it_was() {
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let asked = &deck.slides[0].boxes[1];
        let echo = deck.slides[1]
            .boxes
            .iter()
            .find(|b| b.id == ECHO_BOX_ID)
            .expect("echo");
        assert!(echo.style.size_pt < asked.style.size_pt);
        assert_eq!(echo.style.color, crate::color::to_hex(theme.muted));
        assert_eq!(asked.style.color, crate::color::to_hex(theme.ink));
        assert_eq!(
            echo.enter, ENTER_NONE,
            "an echo that re-animates competes with the answer"
        );
    }

    #[test]
    fn the_answer_is_the_only_accented_surface_on_either_frame() {
        // One signal colour, one thing per frame. An accent plate under the answer is what makes
        // it read as the payload rather than as more question.
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        for slide in &deck.slides {
            let plated = slide
                .boxes
                .iter()
                .filter(|b| b.style.background.as_deref() == Some(accent.as_str()))
                .count();
            assert!(plated <= 1, "{plated} accented surfaces on one frame");
        }
        let answer = deck.slides[1]
            .boxes
            .iter()
            .find(|b| b.id == ANSWER_BOX_ID)
            .expect("answer");
        assert_eq!(answer.style.background.as_deref(), Some(accent.as_str()));
        assert_eq!(answer.style.color, crate::color::to_hex(theme.on_accent));
    }

    #[test]
    fn the_q_and_a_markers_are_symbols_and_sit_above_what_they_mark() {
        let deck = compose_default(&input());
        assert_eq!(deck.slides[0].boxes[0].text, QUESTION_MARK);
        let answer_frame = &deck.slides[1];
        let marks: Vec<&str> = answer_frame
            .boxes
            .iter()
            .filter(|b| b.id.starts_with("mark-"))
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(marks, vec![QUESTION_MARK, ANSWER_MARK]);

        let mark_a = answer_frame
            .boxes
            .iter()
            .find(|b| b.id == "mark-a")
            .expect("A");
        let answer = answer_frame
            .boxes
            .iter()
            .find(|b| b.id == ANSWER_BOX_ID)
            .expect("answer");
        assert!(
            mark_a.rect.y + mark_a.rect.h <= answer.rect.y,
            "the marker sits above"
        );
        assert!(
            (mark_a.rect.x - answer.rect.x).abs() < 1e-9,
            "and shares its spine"
        );
    }

    #[test]
    fn nothing_on_the_answer_frame_overlaps_anything_else() {
        let deck = compose_default(&input());
        let mut boxes: Vec<_> = deck.slides[1].boxes.iter().map(|b| b.rect).collect();
        boxes.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
        for pair in boxes.windows(2) {
            assert!(
                pair[0].y + pair[0].h <= pair[1].y + 1e-9,
                "{:?} overlaps {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn the_question_dissolves_into_the_answer_rather_than_cutting() {
        // They are one thought. A cut between them reads as two unrelated frames.
        let deck = compose_default(&input());
        assert_eq!(deck.slides[0].transition, DISSOLVE);
        assert_eq!(deck.slides[1].transition, CUT);
    }

    #[test]
    fn a_missing_half_is_refused() {
        assert_eq!(
            compose(
                &Input::new("", "answer"),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::MissingCopy { field: "question" })
        );
        assert_eq!(
            compose(
                &Input::new("question", "   "),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::MissingCopy { field: "answer" })
        );
    }
}
