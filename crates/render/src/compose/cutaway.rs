//! Cutaways: a clip laid behind a composed deck for one stretch of its timeline.
//!
//! A cutaway sits on slide media, so the text, captions and transitions stay as composed. Its
//! window rarely lands on slide edges, so the slides it starts and ends inside are split there.
//! The pieces of a split slide keep its boxes on screen as they were: the first piece drops their
//! exits and its transition (the slide goes on), the later pieces show boxes that already entered
//! at once and keep the rest of each delay. The window's slides all show the same clip from the
//! same trim, so the renderer plays it on across their edges as one take.

use looptake_core::deck::{Deck, Enter, EnterKind, Exit, Fit, Media, Slide, Transition};

/// The darkening laid over a cutaway, in percent of the ground colour: generated footage is lit
/// for itself, not for white type over it.
pub const CUTAWAY_SCRIM: u8 = 35;

/// One clip and where it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cutaway {
    /// The clip's source.
    pub src: String,
    /// Where in the clip playback starts.
    pub trim_ms: u32,
    /// First instant shown, deck time.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
}

/// Lay `cutaway` on the deck. Returns whether it was placed: a window outside the deck, empty, or
/// one that would leave the deck invalid leaves the deck as it was.
pub fn place(deck: &mut Deck, cutaway: &Cutaway) -> bool {
    let (start, end) = (cutaway.start_ms, cutaway.end_ms.min(deck.duration_ms));
    if start >= end {
        return false;
    }
    let mut placed = deck.clone();
    split_at(&mut placed, start);
    split_at(&mut placed, end);
    let media = Media::Clip {
        src: cutaway.src.clone(),
        fit: Fit::Cover,
        trim_ms: cutaway.trim_ms,
        scrim: CUTAWAY_SCRIM,
    };
    let inside: Vec<usize> = placed
        .slides
        .iter()
        .enumerate()
        .filter(|(_, slide)| slide.start_ms >= start && slide.end_ms <= end)
        .map(|(index, _)| index)
        .collect();
    let Some(&last) = inside.last() else {
        return false;
    };
    for &index in &inside {
        let slide = &mut placed.slides[index];
        slide.media = media.clone();
        // A fade inside the cutaway would dissolve the footage into itself.
        if index != last {
            slide.transition = Transition::default();
        }
    }
    if placed.validate().is_err() {
        return false;
    }
    *deck = placed;
    true
}

/// Split the slide that `at_ms` falls inside, so a slide edge lands on it. Nothing to do on an
/// edge or outside the deck.
fn split_at(deck: &mut Deck, at_ms: u32) {
    let Some(index) = deck
        .slides
        .iter()
        .position(|slide| slide.start_ms < at_ms && at_ms < slide.end_ms)
    else {
        return;
    };
    let whole = deck.slides[index].clone();
    let offset = at_ms - whole.start_ms;
    let before = Slide {
        end_ms: at_ms,
        boxes: whole
            .boxes
            .iter()
            .cloned()
            .map(|mut text_box| {
                text_box.exit = Exit::default();
                text_box
            })
            .collect(),
        transition: Transition::default(),
        ..whole.clone()
    };
    let after = Slide {
        start_ms: at_ms,
        boxes: whole
            .boxes
            .iter()
            .cloned()
            .map(|mut text_box| {
                text_box.enter = if text_box.enter.at_ms < offset {
                    // On screen already: it carries on, not enters again.
                    Enter::new(EnterKind::None, text_box.enter.dur_ms)
                } else {
                    text_box.enter.at(text_box.enter.at_ms - offset)
                };
                text_box
            })
            .collect(),
        ..whole
    };
    deck.slides.splice(index..=index, [before, after]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::{ExitKind, Ratio, Rect, TextBox, TextStyle, TransitionKind};

    fn text_box(id: &str, at_ms: u32) -> TextBox {
        TextBox {
            id: id.to_owned(),
            text: id.to_owned(),
            rect: Rect::inset(0.1),
            style: TextStyle::default(),
            enter: Enter::new(EnterKind::Rise, 300).at(at_ms),
            exit: Exit {
                kind: ExitKind::Fade,
                dur_ms: 160,
            },
        }
    }

    /// Three slides, 0-3 s, 3-7 s and 7-10 s, the middle one with a box delayed to 2.5 s.
    fn deck() -> Deck {
        let mut deck = Deck::new(Ratio::R9x16, 10_000, 30);
        let fade = Transition {
            kind: TransitionKind::Fade,
            dur_ms: 200,
        };
        deck.slides = vec![
            Slide {
                start_ms: 0,
                end_ms: 3_000,
                media: Media::None,
                boxes: vec![text_box("hook", 0)],
                transition: fade,
            },
            Slide {
                start_ms: 3_000,
                end_ms: 7_000,
                media: Media::None,
                boxes: vec![text_box("title", 0), text_box("body", 2_500)],
                transition: fade,
            },
            Slide {
                start_ms: 7_000,
                end_ms: 10_000,
                media: Media::None,
                boxes: vec![text_box("cta", 0)],
                transition: Transition::default(),
            },
        ];
        deck.validate().expect("valid");
        deck
    }

    fn cutaway(start_ms: u32, end_ms: u32) -> Cutaway {
        Cutaway {
            src: "broll-0".to_owned(),
            trim_ms: 500,
            start_ms,
            end_ms,
        }
    }

    fn edges(deck: &Deck) -> Vec<(u32, u32, bool)> {
        deck.slides
            .iter()
            .map(|s| (s.start_ms, s.end_ms, matches!(s.media, Media::Clip { .. })))
            .collect()
    }

    #[test]
    fn a_window_inside_a_slide_splits_it_in_three_and_only_the_middle_shows_the_clip() {
        let mut deck = deck();
        assert!(place(&mut deck, &cutaway(4_000, 6_500)));
        assert_eq!(
            edges(&deck),
            vec![
                (0, 3_000, false),
                (3_000, 4_000, false),
                (4_000, 6_500, true),
                (6_500, 7_000, false),
                (7_000, 10_000, false),
            ]
        );
        assert_eq!(
            deck.slides[2].media,
            Media::Clip {
                src: "broll-0".to_owned(),
                fit: Fit::Cover,
                trim_ms: 500,
                scrim: CUTAWAY_SCRIM,
            }
        );
    }

    #[test]
    fn a_split_slide_keeps_its_boxes_on_screen_rather_than_animating_them_again() {
        let mut deck = deck();
        assert!(place(&mut deck, &cutaway(4_000, 6_500)));
        let first = &deck.slides[1];
        assert_eq!(
            first.boxes[0].exit.kind,
            ExitKind::None,
            "the slide goes on"
        );
        assert_eq!(first.transition.kind, TransitionKind::Cut);
        let middle = &deck.slides[2];
        assert_eq!(
            middle.boxes[0].enter.kind,
            EnterKind::None,
            "already on screen"
        );
        // The body was due 2.5 s into the slide: 1.5 s into the piece that starts 1 s later.
        assert_eq!(
            middle.boxes[1].enter,
            Enter::new(EnterKind::Rise, 300).at(1_500)
        );
        let last = &deck.slides[3];
        assert_eq!(last.boxes[1].enter.kind, EnterKind::None);
        assert_eq!(
            last.boxes[1].exit.kind,
            ExitKind::Fade,
            "the real end still fades"
        );
        assert_eq!(last.transition.kind, TransitionKind::Fade);
    }

    #[test]
    fn a_window_across_a_slide_edge_is_one_take_with_a_cut_inside_it() {
        let mut deck = deck();
        assert!(place(&mut deck, &cutaway(2_000, 4_500)));
        assert_eq!(
            edges(&deck),
            vec![
                (0, 2_000, false),
                (2_000, 3_000, true),
                (3_000, 4_500, true),
                (4_500, 7_000, false),
                (7_000, 10_000, false),
            ]
        );
        assert_eq!(deck.slides[1].transition.kind, TransitionKind::Cut);
        assert_eq!(
            deck.slides[1].media, deck.slides[2].media,
            "same clip, same trim"
        );
    }

    #[test]
    fn a_window_on_slide_edges_splits_nothing() {
        let mut deck = deck();
        assert!(place(&mut deck, &cutaway(3_000, 7_000)));
        assert_eq!(edges(&deck)[1], (3_000, 7_000, true));
        assert_eq!(deck.slides.len(), 3);
    }

    #[test]
    fn an_empty_or_outside_window_leaves_the_deck_alone() {
        let mut deck = deck();
        let before = deck.clone();
        assert!(!place(&mut deck, &cutaway(5_000, 5_000)));
        assert!(!place(&mut deck, &cutaway(12_000, 14_000)));
        assert_eq!(deck, before);
    }
}
