//! The cue map: which sound plays when, read off a deck's timeline.
//!
//! One candidate per animation hit, at the instant its motion starts:
//!
//! - a new slide (every slide after the first): whoosh;
//! - the hook entering on the first frame: impact. It cannot start before the deck, so its thud
//!   peaks within a few milliseconds of the file's start;
//! - the call to action landing ([`CTA_BOX_ID`]: the end beat's accent plate), and the brand
//!   outro ([`OUTRO_BOX_ID`]): ding. A `cta` box that does not land makes the sound it made before
//!   the end beat existed: decks composed then used the id for a source credit that fades in
//!   unplated, which a bell would oversell, and they keep rendering as they did;
//! - a box that lands (`pop`, `settle`, or an accent plate entering any way): pop;
//! - a `count` where it lands on its value (on top of what its entrance makes): pop;
//! - a delayed `rise` or `typewriter` (a staged list or tier reveal): tick.
//!
//! A box that fades in, or enters with its slide without landing, adds nothing: its slide's
//! whoosh already marks it. Then three rules thin the candidates, so the effects stay under the
//! voice and never become a rhythm of their own:
//!
//! 1. A tick under fast speech ([`DENSE_WORDS`] words starting within [`DENSE_WINDOW_MS`]) is
//!    dropped: the voice already marks that reveal, and clicks over quick speech read as
//!    clutter. The other sounds stay: the whoosh is soft and broad, the rest are short or below
//!    the voice's band, and they mark structure the voice does not.
//! 2. No two cues within [`MIN_GAP_MS`]: the more important sound ([`Sound`] order) wins, then
//!    the earlier.
//! 3. No sound on a steady beat: a cue is dropped when the two before it are the same sound and
//!    all three are evenly spaced (within [`BEAT_TOLERANCE_MS`]).

use looptake_core::deck::{Deck, EnterKind, Slide, TextBox};
use looptake_core::speech::WordTiming;

use super::Sound;
use crate::compose::{CTA_BOX_ID, HOOK_BOX_ID};

/// The id of the closing box `looptake_core::BrandKit::apply` appends: a call to action.
pub const OUTRO_BOX_ID: &str = "outro";

/// The closest two cues may be. Closer, two effects read as one muddy one.
pub const MIN_GAP_MS: u32 = 350;

/// How unevenly three cues of one sound must be spaced not to read as a beat.
///
/// About two frames: a list whose items are a frame or two apart is still a metronome.
pub const BEAT_TOLERANCE_MS: u32 = 60;

/// The longest interval heard as a pulse. Slower, repeats read as separate events.
pub const BEAT_MAX_MS: u32 = 2_000;

/// The span speech density is counted over, centred on the cue.
pub const DENSE_WINDOW_MS: u32 = 1_000;

/// Word starts within [`DENSE_WINDOW_MS`] that make speech fast: four words a second, well
/// above the two and a half a narrator averages.
pub const DENSE_WORDS: usize = 4;

/// One sound at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    /// When the sound starts, in milliseconds from the start of the deck.
    pub at_ms: u32,
    /// Which sound.
    pub sound: Sound,
}

/// The cues for a deck, in time order.
///
/// `words` is the narration's timing, empty when there is none. Pure, so the same deck and words
/// always give the same cues.
#[must_use]
pub fn cue_map(deck: &Deck, words: &[WordTiming]) -> Vec<Cue> {
    let mut hits: Vec<Cue> = Vec::new();
    for (index, slide) in deck.slides.iter().enumerate() {
        if index > 0 {
            hits.push(Cue {
                at_ms: slide.start_ms,
                sound: Sound::Whoosh,
            });
        }
        for text_box in &slide.boxes {
            hits.extend(box_hits(index == 0, slide, text_box));
        }
    }
    hits.retain(|hit| hit.at_ms < deck.duration_ms);
    hits.retain(|hit| hit.sound != Sound::Tick || !is_dense(words, hit.at_ms));

    off_the_beat(&spaced(hits))
}

/// The hits one box makes: where it enters, and where a `count` lands. See the module docs.
fn box_hits(first_slide: bool, slide: &Slide, text_box: &TextBox) -> impl Iterator<Item = Cue> {
    let length = slide.duration_ms();
    let delay = text_box.enter.at_ms;
    let kind = text_box.enter.kind;
    // A delay at or past the slide's end means the box is never drawn.
    let drawn = delay < length;
    let start = slide.start_ms + delay;
    let plated = text_box.style.background.is_some();

    let lands = match kind {
        EnterKind::Pop | EnterKind::Settle => true,
        EnterKind::Fade | EnterKind::Rise | EnterKind::Typewriter => plated,
        EnterKind::None | EnterKind::Count => false,
    };
    let enters = if text_box.id == OUTRO_BOX_ID || (lands && text_box.id == CTA_BOX_ID) {
        Some(Sound::Ding)
    } else if first_slide && start == 0 && text_box.id == HOOK_BOX_ID {
        Some(Sound::Impact)
    } else if lands {
        Some(Sound::Pop)
    } else {
        matches!(kind, EnterKind::Rise | EnterKind::Typewriter)
            .then_some(Sound::Tick)
            .filter(|_| delay > 0)
    };
    // The count is clamped to its slide as the timeline clamps it.
    let counted = (kind == EnterKind::Count).then(|| Cue {
        at_ms: start + text_box.enter.dur_ms.min(length.saturating_sub(delay)),
        sound: Sound::Pop,
    });
    let enters = enters.map(|sound| Cue {
        at_ms: start,
        sound,
    });
    [enters, counted]
        .into_iter()
        .flatten()
        .filter(move |_| drawn)
}

/// Whether speech around `at_ms` is fast. See [`DENSE_WORDS`].
fn is_dense(words: &[WordTiming], at_ms: u32) -> bool {
    let from = at_ms.saturating_sub(DENSE_WINDOW_MS / 2);
    let to = at_ms.saturating_add(DENSE_WINDOW_MS / 2);
    words
        .iter()
        .filter(|word| (from..to).contains(&word.start_ms))
        .count()
        >= DENSE_WORDS
}

/// Keep at most one cue per [`MIN_GAP_MS`]: the most important first, then the earliest.
fn spaced(mut hits: Vec<Cue>) -> Vec<Cue> {
    hits.sort_by_key(|hit| (hit.sound, hit.at_ms));
    let mut kept: Vec<Cue> = Vec::with_capacity(hits.len());
    for hit in hits {
        if kept
            .iter()
            .all(|cue| cue.at_ms.abs_diff(hit.at_ms) >= MIN_GAP_MS)
        {
            kept.push(hit);
        }
    }
    kept.sort_by_key(|cue| (cue.at_ms, cue.sound));
    kept
}

/// Drop each cue that would make a steady beat with the last two kept cues of its sound. See the
/// module docs.
fn off_the_beat(cues: &[Cue]) -> Vec<Cue> {
    let mut kept: Vec<Cue> = Vec::with_capacity(cues.len());
    for &cue in cues {
        let mut same = kept.iter().rev().filter(|k| k.sound == cue.sound);
        let beat = match (same.next(), same.next()) {
            (Some(last), Some(before)) => {
                let after = cue.at_ms - last.at_ms;
                after <= BEAT_MAX_MS
                    && (last.at_ms - before.at_ms).abs_diff(after) <= BEAT_TOLERANCE_MS
            }
            _ => false,
        };
        if !beat {
            kept.push(cue);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::{
        Enter, Exit, Ratio, Rect, Slide, TextBox, TextStyle, Transition, TransitionKind,
    };

    fn text_box(id: &str, enter: Enter) -> TextBox {
        TextBox {
            id: id.to_owned(),
            text: "text".to_owned(),
            rect: Rect {
                x: 0.1,
                y: 0.2,
                w: 0.8,
                h: 0.2,
            },
            style: TextStyle::default(),
            enter,
            exit: Exit::default(),
        }
    }

    fn slide(start_ms: u32, end_ms: u32, boxes: Vec<TextBox>) -> Slide {
        Slide {
            start_ms,
            end_ms,
            media: looptake_core::deck::Media::None,
            boxes,
            transition: Transition {
                kind: TransitionKind::Fade,
                dur_ms: 200,
            },
        }
    }

    fn deck(slides: Vec<Slide>) -> Deck {
        let mut deck = Deck::new(Ratio::R9x16, slides.last().map_or(1_000, |s| s.end_ms), 30);
        deck.slides = slides;
        deck.sfx = true;
        deck
    }

    /// A deck with one of every hit: the hook, a count, a plate, a staged list, a body line that
    /// fades in, a box past its slide's end, two hits closer than the gap, and the CTA.
    fn every_hit() -> Deck {
        let mut plate = text_box("badge", Enter::new(EnterKind::Fade, 200).at(500));
        plate.style.background = Some("#ff0066".to_owned());
        deck(vec![
            slide(
                0,
                2_000,
                vec![
                    text_box("hook", Enter::new(EnterKind::Settle, 260)),
                    text_box("line-0", Enter::new(EnterKind::Fade, 220).at(360)),
                ],
            ),
            slide(
                2_000,
                4_500,
                vec![
                    text_box("number", Enter::new(EnterKind::Count, 1_200)),
                    text_box("label", Enter::new(EnterKind::Fade, 220).at(360)),
                ],
            ),
            slide(
                4_500,
                6_000,
                vec![
                    plate,
                    // A tick 200 ms after the plate's pop: the pop is kept, the tick is not.
                    text_box("note", Enter::new(EnterKind::Rise, 220).at(700)),
                ],
            ),
            slide(
                6_000,
                9_000,
                vec![
                    text_box("title", Enter::new(EnterKind::Rise, 220)),
                    text_box("item-0", Enter::new(EnterKind::Rise, 220).at(600)),
                    text_box("item-1", Enter::new(EnterKind::Rise, 220).at(1_200)),
                    text_box("item-2", Enter::new(EnterKind::Rise, 220).at(1_800)),
                    text_box("item-3", Enter::new(EnterKind::Rise, 220).at(2_400)),
                    text_box("never", Enter::new(EnterKind::Pop, 260).at(5_000)),
                ],
            ),
            slide(
                9_000,
                11_000,
                vec![text_box(OUTRO_BOX_ID, Enter::new(EnterKind::Pop, 260))],
            ),
        ])
    }

    #[test]
    fn the_cue_map_of_a_known_deck_matches_its_snapshot() {
        insta::assert_json_snapshot!("cue_map", cue_map(&every_hit(), &[]));
    }

    #[test]
    fn every_hit_lands_on_the_motion_it_marks() {
        let cues = cue_map(&every_hit(), &[]);
        let at = |sound: Sound| -> Vec<u32> {
            cues.iter()
                .filter(|c| c.sound == sound)
                .map(|c| c.at_ms)
                .collect()
        };
        assert_eq!(at(Sound::Impact), vec![0], "the hook, from the first frame");
        assert_eq!(
            at(Sound::Ding),
            vec![9_000],
            "the CTA beats its slide's whoosh"
        );
        // The count lands at 2000 + 1200; the plate at 4500 + 500 beats the tick 200 ms later.
        assert_eq!(at(Sound::Pop), vec![3_200, 5_000]);
        assert_eq!(at(Sound::Whoosh), vec![2_000, 4_500, 6_000]);
        // A fade-in body line, a box that enters with its slide and one past it make no sound.
        assert!(
            cues.iter().all(|c| ![360, 2_360, 5_200].contains(&c.at_ms)),
            "{cues:?}"
        );
    }

    #[test]
    fn no_two_cues_are_closer_than_the_gap_and_no_sound_keeps_a_beat() {
        let cues = cue_map(&every_hit(), &[]);
        for pair in cues.windows(2) {
            assert!(pair[1].at_ms - pair[0].at_ms >= MIN_GAP_MS, "{pair:?}");
        }
        for sound in Sound::ALL {
            let times: Vec<u32> = cues
                .iter()
                .filter(|c| c.sound == sound)
                .map(|c| c.at_ms)
                .collect();
            for three in times.windows(3) {
                let (before, after) = (three[1] - three[0], three[2] - three[1]);
                assert!(
                    after > BEAT_MAX_MS || before.abs_diff(after) > BEAT_TOLERANCE_MS,
                    "{} on a steady beat: {three:?}",
                    sound.name()
                );
            }
        }
        // The list reveals at 6600, 7200, 7800 and 8400: the third would make a beat.
        let ticks: Vec<u32> = cues
            .iter()
            .filter(|c| c.sound == Sound::Tick)
            .map(|c| c.at_ms)
            .collect();
        assert_eq!(ticks, vec![6_600, 7_200, 8_400], "{cues:?}");
    }

    #[test]
    fn a_tick_under_fast_speech_is_dropped_and_the_rest_stay() {
        // Five words in the second around the first list reveal, at 6600 ms.
        let fast: Vec<WordTiming> = (0..5)
            .map(|i| WordTiming::new("word", 6_200 + i * 180, 6_350 + i * 180))
            .collect();
        let quiet = cue_map(&every_hit(), &[]);
        let spoken = cue_map(&every_hit(), &fast);
        assert!(quiet.iter().any(|c| c.at_ms == 6_600));
        assert!(spoken.iter().all(|c| c.at_ms != 6_600), "{spoken:?}");
        // Slow speech keeps the tick.
        let slow: Vec<WordTiming> = (0..3)
            .map(|i| WordTiming::new("word", 6_200 + i * 400, 6_500 + i * 400))
            .collect();
        assert!(
            cue_map(&every_hit(), &slow)
                .iter()
                .any(|c| c.at_ms == 6_600)
        );
        // Fast speech all the way through drops every tick and nothing else.
        let words: Vec<WordTiming> = (0..60)
            .map(|i| WordTiming::new("word", i * 180, i * 180 + 150))
            .collect();
        let dense = cue_map(&every_hit(), &words);
        let not_ticks = |cues: &[Cue]| -> Vec<Cue> {
            cues.iter()
                .copied()
                .filter(|c| c.sound != Sound::Tick)
                .collect()
        };
        assert!(dense.iter().all(|c| c.sound != Sound::Tick), "{dense:?}");
        assert_eq!(not_ticks(&dense), not_ticks(&quiet));
    }

    #[test]
    fn the_hook_is_an_impact_only_on_the_first_frame() {
        let mut late = every_hit();
        late.slides[0].boxes[0].enter = Enter::new(EnterKind::Settle, 260).at(400);
        let cues = cue_map(&late, &[]);
        assert!(cues.iter().all(|c| c.sound != Sound::Impact), "{cues:?}");
        assert!(cues.contains(&Cue {
            at_ms: 400,
            sound: Sound::Pop
        }));
    }

    #[test]
    fn a_brand_outro_gets_the_ding() {
        // The outro's id is the brand kit's; this holds the two to the same string.
        let mut d = every_hit();
        d.slides.pop();
        d.duration_ms = 9_000;
        if let Some(last) = d.slides.last_mut() {
            last.transition = Transition::default();
        }
        let kit = looptake_core::BrandKit {
            outro: Some(looptake_core::OutroKit {
                text: "Follow @acme".to_owned(),
                logo: false,
            }),
            ..looptake_core::BrandKit::default()
        };
        kit.apply(&mut d);
        assert!(d.validate().is_ok());
        let cues = cue_map(&d, &[]);
        assert_eq!(
            cues.last().map(|c| (c.at_ms, c.sound)),
            Some((9_000, Sound::Ding))
        );
    }

    #[test]
    fn every_composed_deck_has_sound_effects_that_follow_the_rules() {
        use crate::compose::{Options, Theme, tests::every_composition};
        for composition in every_composition() {
            let format = composition.format();
            let deck = composition
                .compose(&Theme::looptake(), &Options::for_format(format))
                .unwrap_or_else(|err| panic!("{format}: {err}"));
            assert!(deck.sfx, "{format} is composed without sound effects");
            let cues = cue_map(&deck, &[]);
            assert!(!cues.is_empty(), "{format} makes no sound");
            assert!(
                cues.windows(2)
                    .all(|pair| pair[1].at_ms - pair[0].at_ms >= MIN_GAP_MS),
                "{format}: {cues:?}"
            );
            assert!(cues.iter().all(|cue| cue.at_ms < deck.duration_ms));
        }
    }

    #[test]
    fn a_counting_hook_is_an_impact_where_it_starts_and_a_pop_where_it_lands() {
        // The stat video's number is its hook: it opens the deck and lands 1.2 s later.
        let d = deck(vec![slide(
            0,
            5_000,
            vec![text_box(HOOK_BOX_ID, Enter::new(EnterKind::Count, 1_200))],
        )]);
        assert_eq!(
            cue_map(&d, &[]),
            vec![
                Cue {
                    at_ms: 0,
                    sound: Sound::Impact
                },
                Cue {
                    at_ms: 1_200,
                    sound: Sound::Pop
                }
            ]
        );
    }

    #[test]
    fn a_stored_credit_under_the_old_id_is_not_a_call_to_action() {
        // Stat videos and reveals composed before the end beat gave their source line the id
        // `cta`. It fades in quietly, unplated, and still makes no sound.
        let d = deck(vec![slide(
            0,
            5_000,
            vec![text_box(
                CTA_BOX_ID,
                Enter::new(EnterKind::Fade, 220).at(360),
            )],
        )]);
        assert!(cue_map(&d, &[]).is_empty());
    }

    /// A composed listicle that closes on its call to action.
    fn listicle_with_cta() -> Deck {
        use crate::compose::{Composition, Options, Theme, listicle};
        Composition::Listicle(listicle::Input::new(
            "Three steps to a calmer night",
            [
                "Dim the lights at nine".to_owned(),
                "Put the phone in another room".to_owned(),
                "Read ten pages of paper".to_owned(),
            ],
        ))
        .with_cta("Follow for the night routine")
        .compose(&Theme::looptake(), &Options::default())
        .expect("compose")
    }

    #[test]
    fn the_call_to_action_dings_where_its_plate_lands() {
        let d = listicle_with_cta();
        let end = d.slides.last().expect("slides");
        assert_eq!(end.boxes[0].id, CTA_BOX_ID);
        let cues = cue_map(&d, &[]);
        let dings: Vec<u32> = cues
            .iter()
            .filter(|c| c.sound == Sound::Ding)
            .map(|c| c.at_ms)
            .collect();
        assert_eq!(
            dings,
            vec![end.start_ms],
            "the ding beats the end beat's whoosh"
        );
        assert_eq!(cues.last().map(|c| c.sound), Some(Sound::Ding), "{cues:?}");

        // Without its call to action the same piece never dings.
        let mut quiet = d.clone();
        quiet.slides.pop();
        quiet.duration_ms = quiet.slides.last().map_or(0, |s| s.end_ms);
        assert!(cue_map(&quiet, &[]).iter().all(|c| c.sound != Sound::Ding));
    }

    #[test]
    fn the_cue_map_of_a_deck_with_a_call_to_action_matches_its_snapshot() {
        insta::assert_json_snapshot!("cue_map_cta", cue_map(&listicle_with_cta(), &[]));
    }

    #[test]
    fn a_deck_with_nothing_moving_has_no_cues() {
        let still = deck(vec![slide(0, 3_000, vec![text_box("a", Enter::default())])]);
        assert!(cue_map(&still, &[]).is_empty());
    }
}
