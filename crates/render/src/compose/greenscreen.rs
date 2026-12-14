//! `greenscreen`: a presenter keyed onto a backdrop, with the argument set over them.
//!
//! Text stays in the top third so it never covers the presenter, and every box is plated since
//! the footage behind is unknown. [`Input::clip`] is optional (footage is often chosen later); a
//! blank clip is refused. The clip sits on each slide, not the background, so it keeps the deck's
//! clock: the same clip on consecutive slides plays on across their edges.

use looptake_core::deck::{Deck, Fit, Media};

use super::{
    BODY_BOX_ID, CUT, ComposeError, DeckBuilder, ENTER_HOOK, ENTER_ITEM, HOOK_BOX_ID, Options,
    Theme, boxed, call_to_action, inset_rect, list, read_ms, required,
};

/// Fewest supporting lines after the hook.
pub const MIN_LINES: usize = 1;

/// Most supporting lines. Four beats plus the hook is about twenty seconds of presenter, which is
/// where retention on a talking-to-camera clip falls off a cliff.
pub const MAX_LINES: usize = 4;

/// Top of the text band, as a fraction of the content rectangle.
const BAND_TOP: f64 = 0.0;

/// Height of the hook's band. Taller than a line's, because a hook wraps to two or three lines and
/// this is the one box allowed to.
const HOOK_BAND: f64 = 0.34;

/// Height of a supporting line's band.
const LINE_BAND: f64 = 0.26;

/// The copy and the clip a green-screen piece is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim.
    pub hook: String,
    /// The beats the presenter works through.
    pub lines: Vec<String>,
    /// The presenter clip, keyed and cover-fitted to the frame, once one has been chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A green-screen piece from a hook and its beats, with no footage attached yet.
    #[must_use]
    pub fn new(hook: impl Into<String>, lines: impl IntoIterator<Item = String>) -> Self {
        Self {
            hook: hook.into(),
            lines: lines.into_iter().collect(),
            clip: None,
            cta: None,
        }
    }

    /// Put the presenter behind it.
    #[must_use]
    pub fn with_clip(mut self, clip: impl Into<String>) -> Self {
        self.clip = Some(clip.into());
        self
    }
}

/// Compose a green-screen piece.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook or a present-but-blank clip, and
/// [`ComposeError::TooFew`] /
/// [`ComposeError::TooMany`] outside [`MIN_LINES`]..=[`MAX_LINES`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    // Refuse a blank clip here, so the error names the field the caller set.
    let clip = match input.clip.as_deref() {
        Some(clip) => Some(required("clip", clip)?),
        None => None,
    };
    let hook = required("hook", &input.hook)?;
    let lines = list("lines", &input.lines, MIN_LINES, MAX_LINES)?;

    let presenter = || {
        clip.clone().map_or(Media::None, |src| Media::Clip {
            src,
            fit: Fit::Cover,
            trim_ms: 0,
            scrim: 0,
        })
    };
    let mut builder = DeckBuilder::new();

    builder.push(
        read_ms(&hook),
        presenter(),
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            inset_rect(0.0, BAND_TOP, 1.0, HOOK_BAND),
            theme.plated(theme.hook()),
            ENTER_HOOK,
        )],
        // A dissolve between two shots of the same presenter reads as a jump cut that was
        // softened; a cut reads as a deliberate beat. The presenter is continuous either way.
        CUT,
    );

    let line_style = theme.plated(theme.item());
    for (index, line) in lines.iter().enumerate() {
        builder.push(
            read_ms(line),
            presenter(),
            vec![boxed(
                format!("{BODY_BOX_ID}-{index}"),
                line,
                inset_rect(0.0, BAND_TOP, 1.0, LINE_BAND),
                line_style.clone(),
                ENTER_ITEM,
            )],
            CUT,
        );
    }

    // In the line band, not above the captions: the middle of the frame is the presenter.
    builder.end_on(cta, theme, inset_rect(0.0, BAND_TOP, 1.0, LINE_BAND));
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input::new(
            "Your competitors post daily. You post monthly.",
            [
                "They are not better".to_owned(),
                "They are just consistent".to_owned(),
            ],
        )
        .with_clip("https://cdn.example/presenter.mp4")
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn no_box_ever_covers_the_presenters_face() {
        // The middle and bottom of the frame is where a person stands when they film themselves
        // at arm's length. Text there covers the only asset this format has.
        let deck = compose_default(&input());
        for (index, slide) in deck.slides.iter().enumerate() {
            for text_box in &slide.boxes {
                let bottom = text_box.rect.y + text_box.rect.h;
                assert!(
                    bottom <= 0.5,
                    "slide {index} `{}` reaches {bottom} — into the presenter",
                    text_box.id
                );
            }
        }
    }

    #[test]
    fn every_box_is_plated_because_the_clip_behind_it_is_unknown() {
        // A stroke is invisible against anything close to its own value and a shadow only
        // survives a flat field. Over an arbitrary clip, only a plate works.
        let deck = compose_default(&input());
        for slide in &deck.slides {
            for text_box in &slide.boxes {
                assert!(
                    text_box.style.background.is_some(),
                    "`{}` has no plate over an unknown clip",
                    text_box.id
                );
                assert!(
                    text_box.style.pad_px > 0.0,
                    "a plate with no padding is a tight box"
                );
                assert!(text_box.style.radius_px > 0.0);
            }
        }
    }

    #[test]
    fn the_presenter_clip_runs_under_every_slide() {
        // On the background instead, the clip would loop on its own clock and the presenter's
        // mouth would drift away from the words by the length of every slide boundary.
        let deck = compose_default(&input());
        assert_eq!(deck.slides.len(), 3);
        for slide in &deck.slides {
            assert_eq!(
                slide.media,
                Media::Clip {
                    src: "https://cdn.example/presenter.mp4".to_owned(),
                    fit: Fit::Cover,
                    trim_ms: 0,
                    scrim: 0,
                }
            );
        }
    }

    #[test]
    fn a_blank_clip_is_refused_here_rather_than_by_deck_validation() {
        // `Deck::validate` would also catch it, at the end of `compose`, naming `slide.media.src`
        // — a field the caller never set — instead of the one they left empty.
        let bad = input().with_clip("   ");
        assert_eq!(
            compose(&bad, &Theme::looptake(), &Options::default()),
            Err(ComposeError::MissingCopy { field: "clip" })
        );
    }

    #[test]
    fn a_piece_with_no_footage_yet_composes_the_same_plates() {
        // The suggestion is written before anybody picks the presenter clip. Refusing here would
        // mean a third of every generated batch has no deck to review.
        let mut pending = input();
        pending.clip = None;
        let deck = compose_default(&pending);
        assert!(deck.slides.iter().all(|slide| slide.media == Media::None));
        assert_eq!(
            deck.slides.len(),
            3,
            "the same three plates as with footage"
        );
        deck.validate()
            .expect("a deck awaiting its clip is still a valid deck");
    }

    #[test]
    fn the_beat_count_is_bounded_at_both_ends() {
        let none = Input::new("hook", []);
        assert_eq!(
            compose(&none, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooFew {
                field: "lines",
                min: MIN_LINES,
                found: 0
            })
        );
        let five: Vec<String> = (0..5).map(|i| format!("beat {i}")).collect();
        assert_eq!(
            compose(
                &Input::new("hook", five),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::TooMany {
                field: "lines",
                max: MAX_LINES,
                found: 5
            })
        );
    }

    #[test]
    fn the_hook_gets_more_room_than_a_beat_does() {
        // A hook wraps to two or three lines and is the one box in this format allowed to.
        let deck = compose_default(&input());
        assert!(deck.slides[0].boxes[0].rect.h > deck.slides[1].boxes[0].rect.h);
        assert!(deck.slides[0].boxes[0].style.size_pt > deck.slides[1].boxes[0].style.size_pt);
    }
}
