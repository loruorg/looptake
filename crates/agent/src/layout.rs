//! Which composition a suggestion's copy becomes.
//!
//! No geometry, type sizes, timing or colours: those belong to [`looptake_render::compose`]. This
//! module maps a [`Format`] and the model's copy onto a composition and its slots. A [`Line`] has a
//! label and a sentence because layouts need one, the other, or both. Person-on-camera formats
//! compose as [`greenscreen`](looptake_render::compose::greenscreen), with the clip attached later.

use looptake_core::deck::Deck;
use looptake_core::{Format, Palette};
use looptake_render::compose::{
    Composition, Options, Theme, askmeanything, fadein, greenscreen, grid2x2, listicle, ranking,
    slideshow, splitscreen, statvideo, walloftext,
};

use crate::error::AgentError;

/// The tier badges a ranking is dealt, best first. The model's line order is the ranking. Long
/// enough for [`ranking::MAX_ROWS`]; each fits
/// [`ranking::MAX_TIER_CHARS`](looptake_render::compose::ranking::MAX_TIER_CHARS).
pub const TIERS: [&str; 6] = ["S", "A", "B", "C", "D", "F"];

/// One supporting beat of a suggestion: a short label (two to four words) and a sentence. A grid
/// shows labels, a wall shows sentences, a slideshow shows both.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// Two to four words. The card title, the pane label, the tier entry.
    pub label: String,
    /// One sentence. The wall line, the card body, the presenter's beat.
    pub text: String,
}

impl Line {
    /// A beat from its two halves.
    #[must_use]
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            text: text.into(),
        }
    }
}

/// How many [`Line`]s a format's composition can use, as `(min, max)`. The batch prompt's schema
/// is built from this.
#[must_use]
pub const fn lines_wanted(format: Format) -> (usize, usize) {
    match format {
        Format::WallOfText => (walloftext::MIN_LINES, walloftext::MAX_LINES),
        Format::Slideshow => (slideshow::MIN_CARDS, slideshow::MAX_CARDS),
        Format::Listicle => (listicle::MIN_ITEMS, listicle::MAX_ITEMS),
        Format::Ranking => (ranking::MIN_ROWS, ranking::MAX_ROWS),
        // Two panes and four panes, exactly. A fifth is copy that is written and never shown.
        Format::SplitScreen => (2, 2),
        Format::Grid2x2 => (4, 4),
        // The question is the hook and the answer is the one beat.
        Format::AskMeAnything => (1, 1),
        // The number and what it counts, plus an optional takeaway under it.
        Format::StatVideo => (1, 2),
        // A reveal is one claim landing with one image. A supporting line would be read before the
        // image arrives, which spends the reveal.
        Format::FadeIn => (0, 0),
        // Everything with a presenter in it, including the eight Studio formats.
        _ => (greenscreen::MIN_LINES, greenscreen::MAX_LINES),
    }
}

/// The line count a batch mixing these formats can ask one schema for: the largest minimum and
/// the smallest maximum. When those cross, the minimum wins and formats that cannot use it refuse
/// at composition time rather than truncate.
#[must_use]
pub fn lines_wanted_across(formats: impl IntoIterator<Item = Format>) -> (usize, usize) {
    let mut min = 0_usize;
    let mut max = usize::MAX;
    for format in formats {
        let (lo, hi) = lines_wanted(format);
        min = min.max(lo);
        max = max.min(hi);
    }
    if max == usize::MAX {
        max = min;
    }
    (min, max.max(min))
}

/// What this format does with a beat's two halves, in one line, for the prompt. Must agree with
/// [`composition_for`].
#[must_use]
pub const fn copy_note(format: Format) -> &'static str {
    match format {
        Format::WallOfText => {
            "each beat's `text` is one line of the wall, and the `label` is not shown"
        }
        Format::Slideshow => {
            "each beat is a card: the `label` is its title and the `text` is the sentence under it"
        }
        Format::Listicle => "each beat's `text` is one item of the countdown",
        Format::Ranking => {
            "beats are ranked best first — the tier badge is dealt from that order, so write them \
             in the order you mean"
        }
        Format::SplitScreen => {
            "the first beat is the left half of the frame and the second is the right"
        }
        Format::Grid2x2 => {
            "each beat's `label` is one of the four panes, and the `text` is not shown"
        }
        Format::AskMeAnything => {
            "the hook is the question and the first beat's `text` is the answer"
        }
        Format::StatVideo => {
            "the first beat's `label` is the figure itself — `312%`, `4 minutes` — and its `text` \
             says what the figure counts"
        }
        Format::FadeIn => "this format shows the hook alone and takes no beats",
        _ => "each beat's `text` is one thing the presenter says while it is on screen",
    }
}

/// The theme a brand's palette composes with.
///
/// # Errors
///
/// [`AgentError::Compose`] when a palette colour is not a hex value the renderer can parse. Never
/// substituted with a default, so a video never ships in colours the customer did not choose.
pub fn theme_for(palette: &Palette) -> Result<Theme, AgentError> {
    Ok(Theme::from_palette(palette)?)
}

/// The frame, the rate and the caption setting for a format. Captions are burned in only where
/// somebody is speaking.
#[must_use]
pub fn options_for(format: Format) -> Options {
    let options = Options::for_format(format);
    if speaks(format) {
        options
    } else {
        options.without_captions()
    }
}

/// Whether this format's picture has a person delivering the words.
const fn speaks(format: Format) -> bool {
    !matches!(
        format,
        Format::WallOfText
            | Format::Slideshow
            | Format::Listicle
            | Format::Ranking
            | Format::SplitScreen
            | Format::Grid2x2
            | Format::FadeIn
            | Format::AskMeAnything
            | Format::StatVideo
    )
}

/// Build the composition for `format` from the copy a model wrote.
///
/// Infallible: bad copy is refused by [`Composition::compose`], which names the field. `cta` is
/// the call to action the piece closes on, in every format alike. `media` is the clip or still
/// behind the piece, when one has been chosen.
#[must_use]
pub fn composition_for(
    format: Format,
    hook: &str,
    lines: &[Line],
    cta: Option<&str>,
    media: Option<&str>,
) -> Composition {
    let texts = || {
        lines
            .iter()
            .map(|line| line.text.clone())
            .collect::<Vec<_>>()
    };
    let labels = || {
        lines
            .iter()
            .map(|line| line.label.clone())
            .collect::<Vec<_>>()
    };
    let nth_text = |index: usize| lines.get(index).map_or_default(|line| line.text.clone());

    let composition = match format {
        Format::WallOfText => Composition::WallOfText(walloftext::Input::new(hook, texts())),
        Format::Slideshow => Composition::Slideshow(slideshow::Input::new(
            hook,
            lines
                .iter()
                .map(|line| slideshow::Card::new(&line.label, &line.text)),
        )),
        Format::Listicle => Composition::Listicle(listicle::Input::new(hook, texts())),
        Format::Ranking => Composition::Ranking(ranking::Input::new(
            hook,
            lines.iter().enumerate().map(|(index, line)| {
                ranking::Row::new(TIERS.get(index).copied().unwrap_or("F"), &line.text)
            }),
        )),
        Format::SplitScreen => {
            Composition::SplitScreen(splitscreen::Input::new(hook, nth_text(0), nth_text(1)))
        }
        Format::Grid2x2 => Composition::Grid2x2(grid2x2::Input::new(hook, labels())),
        Format::AskMeAnything => {
            Composition::AskMeAnything(askmeanything::Input::new(hook, nth_text(0)))
        }
        Format::StatVideo => {
            // The first beat's label is the number (`312%`, `4 minutes`) and its sentence is what
            // it counts; `suggest::assemble` checks both against the brand's evidence.
            let mut input = statvideo::Input::new(
                lines.first().map_or_default(|line| line.label.clone()),
                nth_text(0),
            );
            if lines.len() > 1 {
                input = input.with_takeaway(nth_text(1));
            }
            Composition::StatVideo(input)
        }
        Format::FadeIn => {
            let mut input = fadein::Input::new(hook);
            if let Some(src) = media {
                input = input.with_image(src);
            }
            Composition::FadeIn(input)
        }
        // Green screen and the eight formats whose picture a provider generates: the same plated
        // lower-third treatment, with the footage attached when it exists.
        _ => {
            let mut input = greenscreen::Input::new(hook, texts());
            if let Some(src) = media {
                input = input.with_clip(src);
            }
            Composition::GreenScreen(input)
        }
    };
    match cta {
        Some(cta) => composition.with_cta(cta),
        None => composition,
    }
}

/// Compose the deck for one suggestion, and prove it is renderable before returning it.
///
/// Decks are only built through [`looptake_render::compose`], which validates, so an invalid deck
/// never reaches the database.
///
/// # Errors
///
/// [`AgentError::Compose`] for copy the layout cannot use, for an unparseable palette, or for a
/// deck that fails its own validation (a composer bug).
pub fn compose(
    format: Format,
    palette: &Palette,
    hook: &str,
    lines: &[Line],
    cta: Option<&str>,
    media: Option<&str>,
) -> Result<Deck, AgentError> {
    let theme = theme_for(palette)?;
    let deck =
        composition_for(format, hook, lines, cta, media).compose(&theme, &options_for(format))?;
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_render::compose::{CTA_BOX_ID, HOOK_BOX_ID};

    fn lines(count: usize) -> Vec<Line> {
        (0..count)
            .map(|index| {
                Line::new(
                    format!("Reason {}", index + 1),
                    format!(
                        "Supporting sentence number {} that says something.",
                        index + 1
                    ),
                )
            })
            .collect()
    }

    fn deck_for(format: Format) -> Deck {
        let (_, max) = lines_wanted(format);
        compose(
            format,
            &Palette::looptake(),
            "Stop rewriting your homepage into captions",
            &lines(max),
            None,
            None,
        )
        .unwrap_or_else(|err| panic!("{format} failed to compose: {err}"))
    }

    #[test]
    fn every_one_of_the_eighteen_formats_composes_a_deck_the_renderer_accepts() {
        // A suggestion is only ever constructed through this, so an invalid deck cannot reach the
        // database and fail hours later in a worker after a customer approved it.
        for format in Format::ALL {
            let deck = deck_for(format);
            deck.validate()
                .unwrap_or_else(|err| panic!("{format} composed an invalid deck: {err}"));
            assert_eq!(deck.ratio, format.default_ratio(), "{format}");
            assert!(!deck.slides.is_empty(), "{format}");
        }
    }

    #[test]
    fn every_format_keeps_a_box_for_variant_generation_to_replace() {
        // A/B variant generation replaces the box called `hook`. A format with none produces
        // variants identical to the original.
        for format in Format::ALL {
            let hooks = deck_for(format)
                .slides
                .iter()
                .flat_map(|slide| &slide.boxes)
                .filter(|text_box| text_box.id == HOOK_BOX_ID)
                .count();
            assert!(hooks >= 1, "{format} has no hook box");
        }
    }

    #[test]
    fn the_line_count_a_format_asks_for_is_the_count_its_layout_can_show() {
        // The prompt's schema is built from this. A mismatch is a batch that composes nothing.
        for format in Format::ALL {
            let (min, max) = lines_wanted(format);
            assert!(min <= max, "{format}: {min}..{max}");
            for count in [min, max] {
                let result = compose(
                    format,
                    &Palette::looptake(),
                    "A hook that carries the whole idea",
                    &lines(count),
                    None,
                    None,
                );
                assert!(result.is_ok(), "{format} refused {count} lines: {result:?}");
            }
        }
    }

    #[test]
    fn a_batch_of_the_default_turbo_mix_shares_one_line_window() {
        // What the batch schema declares: the tightest window all three can use.
        let (min, max) = lines_wanted_across(Format::TURBO);
        assert_eq!((min, max), (2, 4));
        assert!(
            lines_wanted_across([]) == (0, 0),
            "an empty batch asks for nothing"
        );
    }

    #[test]
    fn a_studio_format_composes_the_text_that_gets_burned_over_its_provider_video() {
        // Not an empty deck waiting for media: the plated hook and beats are the piece's copy, and
        // the clip drops in behind them when it exists.
        let composition = composition_for(
            Format::TalkingHead,
            "The mistake in your onboarding",
            &lines(2),
            None,
            None,
        );
        assert!(matches!(composition, Composition::GreenScreen(_)));

        let with_clip = composition_for(
            Format::Ugc,
            "The mistake in your onboarding",
            &lines(2),
            None,
            Some("https://cdn.looptake.com/presenter.mp4"),
        );
        let deck = with_clip
            .compose(&Theme::looptake(), &options_for(Format::Ugc))
            .expect("compose");
        assert!(
            deck.slides
                .iter()
                .all(|slide| matches!(slide.media, looptake_core::deck::Media::Clip { .. })),
            "the presenter has to run under every slide"
        );
    }

    #[test]
    fn a_ranking_is_dealt_its_tiers_in_the_order_the_model_wrote_them() {
        // Asking a model to name its own tiers produces `S`, `S+` and `A++`, and a tier list
        // nobody can read.
        let deck = deck_for(Format::Ranking);
        let badges: Vec<&str> = deck
            .slides
            .iter()
            .flat_map(|slide| &slide.boxes)
            .filter(|text_box| text_box.id.starts_with("tier-"))
            .map(|text_box| text_box.text.as_str())
            .collect();
        assert_eq!(badges.first().copied(), Some("S"), "{badges:?}");
        assert!(badges.len() >= ranking::MIN_ROWS);
    }

    #[test]
    fn a_slideshow_card_gets_both_halves_of_its_line() {
        // A card with one half is a title floating in the top third of an empty frame, or a
        // paragraph with no entry point that is skipped at thumb speed.
        let deck = deck_for(Format::Slideshow);
        let texts: Vec<&str> = deck
            .slides
            .iter()
            .flat_map(|s| &s.boxes)
            .map(|b| b.text.as_str())
            .collect();
        assert!(texts.contains(&"Reason 1"), "{texts:?}");
        assert!(
            texts
                .iter()
                .any(|text| text.starts_with("Supporting sentence number 1")),
            "{texts:?}"
        );
    }

    #[test]
    fn a_stat_video_takes_its_number_from_the_label_and_its_meaning_from_the_sentence() {
        let deck = compose(
            Format::StatVideo,
            &Palette::looptake(),
            "The number nobody expects",
            &[
                Line::new("312%", "more reach in ninety days"),
                Line::new("So what", "Post daily."),
            ],
            None,
            None,
        )
        .expect("compose");
        let texts: Vec<&str> = deck
            .slides
            .iter()
            .flat_map(|s| &s.boxes)
            .map(|b| b.text.as_str())
            .collect();
        assert!(texts.contains(&"312%"), "{texts:?}");
        assert!(texts.contains(&"more reach in ninety days"), "{texts:?}");
    }

    #[test]
    fn every_format_tells_the_model_what_its_beats_become() {
        // The prompt and the mapping must agree, or paid-for copy is refused.
        for format in Format::ALL {
            let note = copy_note(format);
            assert!(note.len() > 20, "{format}: {note}");
            assert!(
                !note.ends_with('.'),
                "{format}: the note is a clause, not a sentence"
            );
        }
        assert!(copy_note(Format::StatVideo).contains("figure"));
        assert!(copy_note(Format::FadeIn).contains("no beats"));
    }

    #[test]
    fn captions_are_burned_in_only_where_somebody_is_speaking() {
        // Over a wall of text they are a second copy of the text already on screen, in another
        // typeface, at the bottom of the frame.
        assert!(!options_for(Format::WallOfText).captions.enabled);
        assert!(!options_for(Format::Slideshow).captions.enabled);
        assert!(!options_for(Format::StatVideo).captions.enabled);
        assert!(options_for(Format::GreenScreen).captions.enabled);
        assert!(options_for(Format::TalkingHead).captions.enabled);
    }

    #[test]
    fn the_brand_palette_reaches_the_deck() {
        // A composed deck in the house colours when the customer has their own is the most visible
        // possible failure of brand analysis.
        let palette = Palette {
            bg: "#101820".to_owned(),
            fg: "#f7f7f7".to_owned(),
            accent: "#ff5470".to_owned(),
        };
        let deck = compose(
            Format::WallOfText,
            &palette,
            "Ship it before it is ready",
            &lines(2),
            None,
            None,
        )
        .expect("compose");
        let rendered = serde_json::to_string(&deck.background).expect("json");
        assert!(rendered.contains("#101820"), "{rendered}");
    }

    #[test]
    fn a_palette_colour_the_renderer_cannot_parse_is_refused_rather_than_substituted() {
        let palette = Palette {
            bg: "var(--ground)".to_owned(),
            ..Palette::looptake()
        };
        let error = compose(
            Format::WallOfText,
            &palette,
            "A hook",
            &lines(2),
            None,
            None,
        )
        .expect_err("must refuse");
        assert!(matches!(error, AgentError::Compose(_)), "{error:?}");
    }

    #[test]
    fn copy_the_layout_cannot_use_names_the_field_rather_than_being_padded_out() {
        // Silently dropping the fifth item of a four-pane grid publishes a video that skips a
        // point; silently inventing one publishes a claim nobody wrote.
        let error = compose(
            Format::Grid2x2,
            &Palette::looptake(),
            "Four ways",
            &lines(3),
            None,
            None,
        )
        .expect_err("three panes is not a grid");
        assert!(error.to_string().contains("panes"), "{error}");

        let blank = compose(
            Format::WallOfText,
            &Palette::looptake(),
            "   ",
            &lines(2),
            None,
            None,
        )
        .expect_err("a deck needs a hook");
        assert!(blank.to_string().contains("hook"), "{blank}");
    }

    #[test]
    fn the_same_copy_composes_the_same_deck_every_time() {
        // The deck hash is the render cache key. Two workers composing the same suggestion must
        // agree, or one customer's video is served under another's content id.
        let first = deck_for(Format::Slideshow);
        let second = deck_for(Format::Slideshow);
        assert_eq!(first.content_hash(), second.content_hash());
        assert_eq!(first, second);
    }

    #[test]
    fn every_format_closes_on_the_call_to_action_the_model_wrote_and_only_then() {
        // The voice says the action last, so the end card must be there to show it; a card the
        // model wrote no action for would burn in words nobody chose.
        let cta = "Follow for part two";
        for format in Format::ALL {
            assert!(
                !boxes_called(&deck_for(format), CTA_BOX_ID),
                "{format} burned in a call to action nobody wrote"
            );
            let (_, max) = lines_wanted(format);
            let deck = compose(
                format,
                &Palette::looptake(),
                "Stop rewriting your homepage into captions",
                &lines(max),
                Some(cta),
                None,
            )
            .unwrap_or_else(|err| panic!("{format}: {err}"));
            let last = deck.slides.last().expect("slides");
            assert_eq!(
                last.boxes.len(),
                1,
                "{format}: the action has its beat alone"
            );
            assert_eq!(last.boxes[0].id, CTA_BOX_ID, "{format}");
            assert_eq!(last.boxes[0].text, "Follow for\npart two", "{format}");
        }
    }

    fn boxes_called(deck: &Deck, id: &str) -> bool {
        deck.slides
            .iter()
            .flat_map(|slide| &slide.boxes)
            .any(|text_box| text_box.id == id)
    }
}
