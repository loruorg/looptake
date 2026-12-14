//! `slideshow`: a stack of cards that carries a story from hook to last frame.
//!
//! Each card is a big title plus one line of body, with a mono accent numeral above the title
//! showing progress. Everything sits in the top band of the frame, because a slideshow is the
//! format most often laid over a product still, and the product is in the middle of it. Cards are
//! left-aligned; the hook, alone on its frame, is centred. The body lands a beat after the title.

use looptake_core::deck::{Align, Deck, Media, TextStyle};

use super::{
    CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_BODY, ENTER_HOOK, ENTER_ITEM, HOOK_BOX_ID,
    Options, SECOND_BEAT_MS, SIZE_HOOK, SIZE_LABEL, Theme, boxed, call_to_action, cta_rect,
    inset_rect, read_ms_all, required, stack,
};

/// The top band every slideshow frame keeps to, as a fraction of the content rectangle: the hook
/// in three lines, or a title in two and its body line under it.
const BAND: f64 = 0.42;

/// Fewest cards worth calling a slideshow.
///
/// Two cards plus a hook is the shortest sequence that reads as a pattern.
pub const MIN_CARDS: usize = 2;

/// Most cards this layout emits, leaving room for the hook inside [`super::MAX_SLIDES`].
pub const MAX_CARDS: usize = 6;

/// One card: a title and the line that earns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    /// The entry point, three to five words.
    pub title: String,
    /// What the title means, one sentence.
    pub body: String,
}

impl Card {
    /// A card from its two halves.
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
        }
    }
}

/// The copy a slideshow is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim.
    pub hook: String,
    /// The cards, in order.
    pub cards: Vec<Card>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A slideshow from a hook and its cards.
    #[must_use]
    pub fn new(hook: impl Into<String>, cards: impl IntoIterator<Item = Card>) -> Self {
        Self {
            hook: hook.into(),
            cards: cards.into_iter().collect(),
            cta: None,
        }
    }
}

/// Left-align a style without disturbing anything else about it.
fn ranged_left(style: TextStyle) -> TextStyle {
    TextStyle {
        align: Align::Left,
        ..style
    }
}

/// Compose a slideshow.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook or a card missing either half, and
/// [`ComposeError::TooFew`] / [`ComposeError::TooMany`] outside [`MIN_CARDS`]..=[`MAX_CARDS`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    if input.cards.len() < MIN_CARDS {
        return Err(ComposeError::TooFew {
            field: "cards",
            min: MIN_CARDS,
            found: input.cards.len(),
        });
    }
    if input.cards.len() > MAX_CARDS {
        return Err(ComposeError::TooMany {
            field: "cards",
            max: MAX_CARDS,
            found: input.cards.len(),
        });
    }

    // Both halves are required rather than optional: a card that lost its body to a blank string
    // would silently become a title floating in the top third of an otherwise empty frame.
    let cards: Vec<(String, String)> = input
        .cards
        .iter()
        .map(|card| {
            Ok((
                required("cards[].title", &card.title)?,
                required("cards[].body", &card.body)?,
            ))
        })
        .collect::<Result<_, ComposeError>>()?;

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms_all([hook.as_str()]),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.0, BAND * 0.67),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    // The title is the card's key word, so it is set at hook size.
    let title_style = ranged_left(TextStyle {
        size_pt: SIZE_HOOK,
        line_height: 1.04,
        ..theme.hook()
    });
    let body_style = ranged_left(theme.body());
    // A small accent pill: the one accent on the card, and the only thing on it that says how
    // far through the viewer is.
    let number_style = TextStyle {
        align: Align::Left,
        size_pt: SIZE_LABEL,
        pad_px: 14.0,
        radius_px: 12.0,
        ..theme.accented(theme.label())
    };

    let total = cards.len();
    for (index, (title, body)) in cards.iter().enumerate() {
        // `01 / 03` rather than a bare `1`: the denominator is the part that answers "how much
        // longer", and a viewer who knows there are three cards watches all three.
        let marker = format!("{:02} / {:02}", index + 1, total);
        builder.push(
            read_ms_all([title.as_str(), body.as_str()]),
            Media::None,
            vec![
                boxed(
                    format!("num-{index}"),
                    marker,
                    inset_rect(0.0, 0.0, 0.5, 0.05),
                    number_style.clone(),
                    ENTER_BODY,
                ),
                boxed(
                    format!("title-{index}"),
                    title,
                    stack(0.05, BAND * 0.55),
                    title_style.clone(),
                    ENTER_ITEM,
                ),
                boxed(
                    format!("body-{index}"),
                    body,
                    stack(0.06 + BAND * 0.55, BAND * 0.33),
                    body_style.clone(),
                    ENTER_BODY.at(SECOND_BEAT_MS),
                ),
            ],
            // Cards cut. A dissolve between two of them makes them read as one continuing
            // thought, which is the opposite of a list.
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
            "Three ways your website is already content",
            [
                Card::new("Your changelog", "Every shipped feature is a post"),
                Card::new("Your docs", "Every how-to is a tutorial nobody watched"),
                Card::new("Your pricing", "Every objection is a hook"),
            ],
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn every_card_carries_a_number_that_says_how_much_is_left() {
        // "How far through am I" is the question that decides whether someone stays for card
        // four. A bare index answers half of it; the denominator answers the half that matters.
        let deck = compose_default(&input());
        let markers: Vec<&str> = deck.slides[1..]
            .iter()
            .map(|s| s.boxes[0].text.as_str())
            .collect();
        assert_eq!(markers, vec!["01 / 03", "02 / 03", "03 / 03"]);
    }

    #[test]
    fn a_card_is_a_title_and_a_body_that_share_a_spine() {
        // Centring both produces two ragged shapes whose centres line up and whose edges do not,
        // which is the visual signature of a template.
        let deck = compose_default(&input());
        let card = &deck.slides[1];
        assert_eq!(card.boxes.len(), 3, "number, title, body");
        let title = &card.boxes[1];
        let body = &card.boxes[2];
        assert_eq!(title.style.align, Align::Left);
        assert_eq!(body.style.align, Align::Left);
        assert!(
            (title.rect.x - body.rect.x).abs() < 1e-9,
            "the spine must be shared"
        );
        assert!(
            title.rect.y + title.rect.h <= body.rect.y,
            "title and body must not overlap"
        );
        assert!(
            title.style.size_pt > body.style.size_pt,
            "the title is the entry point"
        );
    }

    #[test]
    fn the_accent_colour_is_spent_on_exactly_one_element_per_card() {
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        for slide in &deck.slides[1..] {
            let accented = slide
                .boxes
                .iter()
                .filter(|b| {
                    b.style.color == accent || b.style.background.as_deref() == Some(&accent)
                })
                .count();
            assert_eq!(accented, 1, "one accent element per card");
        }
    }

    #[test]
    fn cards_cut_rather_than_dissolve_into_each_other() {
        // A dissolve between two cards makes them read as one continuing thought, which is the
        // opposite of a list.
        let deck = compose_default(&input());
        assert_eq!(deck.slides[0].transition, DISSOLVE, "the hook dissolves in");
        for card in &deck.slides[1..] {
            assert_eq!(card.transition, CUT);
        }
    }

    #[test]
    fn a_card_missing_either_half_is_refused_rather_than_half_drawn() {
        // A blank body would look like a rendering bug.
        let missing_body = Input::new("hook", [Card::new("a", "b"), Card::new("title", "  ")]);
        assert_eq!(
            compose(&missing_body, &Theme::looptake(), &Options::default()),
            Err(ComposeError::MissingCopy {
                field: "cards[].body"
            })
        );
        let missing_title = Input::new("hook", [Card::new("a", "b"), Card::new("", "body")]);
        assert_eq!(
            compose(&missing_title, &Theme::looptake(), &Options::default()),
            Err(ComposeError::MissingCopy {
                field: "cards[].title"
            })
        );
    }

    #[test]
    fn the_card_count_is_bounded_at_both_ends() {
        let one = Input::new("hook", [Card::new("a", "b")]);
        assert_eq!(
            compose(&one, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooFew {
                field: "cards",
                min: MIN_CARDS,
                found: 1
            })
        );
        let seven = Input::new(
            "hook",
            (0..7).map(|i| Card::new(format!("t{i}"), format!("b{i}"))),
        );
        assert_eq!(
            compose(&seven, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooMany {
                field: "cards",
                max: MAX_CARDS,
                found: 7
            })
        );
    }

    #[test]
    fn a_longer_card_is_held_longer_than_a_short_one() {
        // Timing comes from the words, matching the voice-over rate.
        let short = Input::new("hook", [Card::new("A", "B"), Card::new("C", "D")]);
        let long = Input::new(
            "hook",
            [
                Card::new("A", "B"),
                Card::new(
                    "A much longer title than the other",
                    "And a body that genuinely takes a while to read all the way to its end",
                ),
            ],
        );
        let short_deck = compose_default(&short);
        let long_deck = compose_default(&long);
        assert!(
            long_deck.slides[2].duration_ms() > short_deck.slides[2].duration_ms(),
            "reading time must scale with the words"
        );
    }
}
