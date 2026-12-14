//! `statvideo`: one number, animated.
//!
//! The number carries [`HOOK_BOX_ID`], so A/B variants test the figure. It counts up from zero
//! ([`ENTER_COUNT`]) when its slide holds long enough to watch the count and then read the
//! figure, and pops in ([`ENTER_STAT`]) when it does not. It is set in mono ([`Theme::number`]) so
//! neither the count nor the pop makes it wobble. Number to label size is more than three to one.
//! Figure and label keep to the top band, off the product a stat video is usually laid over, and
//! the takeaway lands on an accent plate: it is the line the video exists to say.

use looptake_core::deck::{Deck, Enter, Media, Rect};

use super::{
    CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_BODY, ENTER_COUNT, ENTER_STAT, HOOK_BOX_ID,
    Options, SECOND_BEAT_MS, SOURCE_BOX_ID, Theme, boxed, call_to_action, cta_rect, optional,
    read_ms_all, required, stack,
};
use crate::count::Number;

/// Longest a number may be, in characters.
///
/// Fits `$1,284,000` and `312%`; refuses a sentence.
pub const MAX_NUMBER_CHARS: usize = 12;

/// The id of the supporting label.
pub const LABEL_BOX_ID: &str = "label";

/// Most plates a takeaway is split into. More sentences than this stay on one plate.
const MAX_TAKEAWAY_PARTS: usize = 3;

/// The top band the takeaway's plates share, as a fraction of the content rectangle.
const TAKEAWAY_BAND: f64 = 0.34;

/// A takeaway's sentences: split where `.`, `!` or `?` is followed by a capital, so `3 p.m. crash`
/// stays whole. One part when there are more than [`MAX_TAKEAWAY_PARTS`].
fn sentences(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        current.push(word);
        let ends = word.ends_with(['.', '!', '?']);
        let next_capital = words
            .get(index + 1)
            .and_then(|next| next.chars().next())
            .is_some_and(char::is_uppercase);
        if ends && next_capital {
            parts.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        parts.push(current.join(" "));
    }
    if parts.len() > MAX_TAKEAWAY_PARTS {
        return vec![text.to_owned()];
    }
    parts
}

/// Where the figure sits: one line of [`super::SIZE_MEGA`] mono tall, so two lines never fit.
///
/// A taller rect lets auto-fit keep the full size and break a long figure (`1,284,000`) across
/// two lines; at one line tall it shrinks the figure to fit the width instead.
fn number_rect() -> Rect {
    stack(0.0, 0.185)
}

/// How long the landed figure must stay on screen after a count, so it is read and not only
/// watched. A slide shorter than the count plus this pops the number in instead.
pub const COUNT_HOLD_MS: u32 = 800;

/// The number's entrance on a slide that lasts `slide_ms`.
fn number_enter(number: &str, slide_ms: u32) -> Enter {
    let chars: Vec<char> = number.chars().collect();
    if Number::find(&chars).is_some() && slide_ms >= ENTER_COUNT.dur_ms + COUNT_HOLD_MS {
        ENTER_COUNT
    } else {
        ENTER_STAT
    }
}

/// The copy a stat video is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The figure itself, already formatted: `312%`, `$1.2M`, `4.8/5`.
    pub number: String,
    /// What the figure measures, in a phrase.
    pub label: String,
    /// Where the figure came from, set quietly under the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// A closing line, given its own frame after the number has landed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeaway: Option<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A stat video from a figure and its label.
    #[must_use]
    pub fn new(number: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            label: label.into(),
            source: None,
            takeaway: None,
            cta: None,
        }
    }

    /// Credit where the figure came from.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Close on a line that says what the figure means.
    #[must_use]
    pub fn with_takeaway(mut self, takeaway: impl Into<String>) -> Self {
        self.takeaway = Some(takeaway.into());
        self
    }
}

/// Compose a stat video.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank number or label, and [`ComposeError::TooMany`] on
/// `number` for a figure longer than [`MAX_NUMBER_CHARS`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let number = required("number", &input.number)?;
    let chars = number.chars().count();
    if chars > MAX_NUMBER_CHARS {
        return Err(ComposeError::TooMany {
            field: "number",
            max: MAX_NUMBER_CHARS,
            found: chars,
        });
    }
    let label = required("label", &input.label)?;
    let source = optional(input.source.as_ref());
    let takeaway = optional(input.takeaway.as_ref());

    let mut boxes = vec![
        boxed(
            HOOK_BOX_ID,
            &number,
            number_rect(),
            theme.number(),
            ENTER_STAT,
        ),
        boxed(
            LABEL_BOX_ID,
            &label,
            stack(0.21, 0.13),
            theme.body(),
            ENTER_BODY.at(SECOND_BEAT_MS),
        ),
    ];
    if let Some(source) = source {
        // Under the label rather than at the foot of the frame: the foot is where burned-in
        // captions run, and they would cover it.
        boxes.push(boxed(
            SOURCE_BOX_ID,
            source,
            stack(0.35, 0.06),
            theme.footnote(),
            ENTER_BODY.at(SECOND_BEAT_MS),
        ));
    }

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms_all([number.as_str(), label.as_str()]),
        Media::None,
        boxes,
        // Only ever a dissolve into a takeaway; `finish` rewrites the last slide's transition to
        // a cut, so a single-slide stat video is unaffected by what is passed here.
        DISSOLVE,
    );

    if let Some(takeaway) = takeaway {
        // One plate per sentence, each its own beat: "No sugar." then "No 3 p.m. crash." lands
        // twice, on two words, where one plate would land once.
        let parts = sentences(&takeaway);
        #[allow(clippy::cast_precision_loss)] // At most MAX_TAKEAWAY_PARTS.
        let band = TAKEAWAY_BAND / parts.len() as f64;
        let boxes = parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                let id = if index == 0 {
                    "takeaway".to_owned()
                } else {
                    format!("takeaway-{index}")
                };
                #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
                let (y, at) = (band * index as f64, SECOND_BEAT_MS * index as u32);
                boxed(
                    id,
                    part,
                    stack(y, band * 0.92),
                    theme.accented(theme.hook()),
                    ENTER_STAT.at(at),
                )
            })
            .collect();
        builder.push(
            read_ms_all([takeaway.as_str()]).saturating_add(SECOND_BEAT_MS),
            Media::None,
            boxes,
            CUT,
        );
    }

    builder.end_on(cta, theme, cta_rect());
    let mut deck = builder.finish(theme, options)?;
    // Decided on the finished deck: `finish` stretches a lone slide to the shortest publishable
    // length, and that is the hold the count gets.
    if let Some(slide) = deck.slides.first_mut() {
        let slide_ms = slide.duration_ms();
        if let Some(figure) = slide.boxes.iter_mut().find(|b| b.id == HOOK_BOX_ID) {
            figure.enter = number_enter(&figure.text, slide_ms);
        }
    }
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::{EnterKind, FontFamily};

    fn input() -> Input {
        Input::new("312%", "more reach in ninety days")
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn the_number_is_the_hook_because_that_is_what_ab_testing_replaces() {
        // Variant generation replaces the box called `hook`; here that is the figure.
        let deck = compose_default(&input());
        let hook = &deck.slides[0].boxes[0];
        assert_eq!(hook.id, HOOK_BOX_ID);
        assert_eq!(hook.text, "312%");
    }

    #[test]
    fn the_number_is_mono_and_nothing_else_counts_or_pops() {
        // In a proportional face the digits have different widths, so a number scaling up from
        // 86% wobbles horizontally as the glyph advances change with the size, and a count
        // shifts as each digit changes.
        let deck = compose_default(
            &input()
                .with_source("Our own logs")
                .with_takeaway("So post."),
        );
        let hook = &deck.slides[0].boxes[0];
        assert_eq!(hook.style.font, FontFamily::Mono);
        let accent = crate::color::to_hex(Theme::looptake().accent);
        for slide in &deck.slides {
            for text_box in &slide.boxes {
                if text_box.id != HOOK_BOX_ID {
                    assert_ne!(text_box.enter.kind, EnterKind::Count, "{}", text_box.id);
                }
                if text_box.enter.kind == EnterKind::Pop {
                    // An overshoot means "look here", so only the accent element pops.
                    let style = &text_box.style;
                    assert!(
                        style.color == accent || style.background.as_deref() == Some(&accent),
                        "{}",
                        text_box.id
                    );
                }
            }
        }
    }

    #[test]
    fn the_number_counts_up_when_its_slide_holds_long_enough_and_pops_when_not() {
        // A lone number slide is stretched to the shortest publishable deck: room to count.
        let alone = compose_default(&input());
        assert_eq!(alone.slides[0].boxes[0].enter, ENTER_COUNT);

        // Followed by a takeaway, a two-word number slide lasts its 1.4 s minimum: a count would
        // land with no time left to read the figure.
        let short = compose_default(&Input::new("312%", "more reach").with_takeaway("So post."));
        assert!(short.slides[0].duration_ms() < ENTER_COUNT.dur_ms + COUNT_HOLD_MS);
        assert_eq!(short.slides[0].boxes[0].enter, ENTER_STAT);

        // Long enough copy holds the slide for the count and the read.
        let held = compose_default(
            &Input::new(
                "$1,284,000",
                "in revenue from posts that took ten minutes each",
            )
            .with_takeaway("So post."),
        );
        assert!(held.slides[0].duration_ms() >= ENTER_COUNT.dur_ms + COUNT_HOLD_MS);
        assert_eq!(held.slides[0].boxes[0].enter, ENTER_COUNT);

        // A figure with no digits has nothing to count.
        let words = compose_default(&Input::new("Half", "of every budget"));
        assert_eq!(words.slides[0].boxes[0].enter, ENTER_STAT);
    }

    #[test]
    fn the_label_is_a_caption_rather_than_a_second_headline() {
        // At anything closer than three to one the eye has two things to read instead of a
        // number and then an explanation of it.
        let deck = compose_default(&input());
        let hook = &deck.slides[0].boxes[0];
        let label = &deck.slides[0].boxes[1];
        assert_eq!(label.id, LABEL_BOX_ID);
        assert!(
            hook.style.size_pt / label.style.size_pt >= 3.0,
            "{} against {}",
            hook.style.size_pt,
            label.style.size_pt
        );
        assert!(
            hook.rect.y + hook.rect.h <= label.rect.y,
            "the label sits under the number"
        );
    }

    #[test]
    fn a_figure_is_set_on_one_line_at_any_accepted_length() {
        // Broken across two lines, `1,284,000` reads as two numbers.
        let fonts = crate::fonts::FontSet::embedded().expect("fonts");
        let theme = Theme::looptake();
        for figure in [
            "312%",
            "10x",
            "4.8/5",
            "$1.2M",
            "1,284,000",
            "$1,284,000",
            "+123,456,789",
        ] {
            let deck = compose_default(&Input::new(figure, "label"));
            let figure_box = &deck.slides[0].boxes[0];
            let rect = crate::text::PxRect::from_deck(figure_box.rect, 1080, 1920);
            let laid = crate::text::layout(&fonts, figure, &theme.number(), rect, 1.0);
            assert_eq!(laid.lines.len(), 1, "{figure} wrapped");
            assert!(!laid.overflows, "{figure} overflows");
        }
        // And a short figure is not shrunk by the tighter rect.
        let short = compose_default(&Input::new("312%", "label"));
        let rect = crate::text::PxRect::from_deck(short.slides[0].boxes[0].rect, 1080, 1920);
        let laid = crate::text::layout(&fonts, "312%", &theme.number(), rect, 1.0);
        assert_eq!(
            laid.px_q,
            crate::fonts::quantise_px(super::super::SIZE_MEGA),
            "312% keeps the full size"
        );
    }

    #[test]
    fn the_source_clears_the_caption_band() {
        let deck = compose_default(&input().with_source("Our own logs, 90 days"));
        let source = &deck.slides[0].boxes[2];
        let band = crate::raster::CAPTION_BAND_HEIGHT / 2.0;
        assert!(
            source.rect.y + source.rect.h <= looptake_core::Captions::default().position - band,
            "{:?} runs into the captions",
            source.rect
        );
        let label = &deck.slides[0].boxes[1];
        assert!(label.rect.y + label.rect.h <= source.rect.y);
    }

    #[test]
    fn a_figure_that_is_really_a_sentence_is_refused() {
        // It would be set at SIZE_MEGA, wrap to three lines, and auto-fit down to something
        // smaller than its own caption — inverting the hierarchy the format is built on.
        let long = Input::new("three hundred and twelve percent", "more reach");
        assert_eq!(
            compose(&long, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooMany {
                field: "number",
                max: MAX_NUMBER_CHARS,
                found: 32
            })
        );
        // And the values it must keep accepting.
        for number in ["312%", "$1,284,000", "4.8/5", "10x"] {
            compose(
                &Input::new(number, "label"),
                &Theme::looptake(),
                &Options::default(),
            )
            .unwrap_or_else(|err| panic!("{number} must compose: {err}"));
        }
    }

    #[test]
    fn a_source_and_a_takeaway_are_optional_and_change_the_shape_when_present() {
        let bare = compose_default(&input());
        assert_eq!(bare.slides.len(), 1, "one number, one frame");
        assert_eq!(bare.slides[0].boxes.len(), 2);

        let full = compose_default(
            &input()
                .with_source("Source: 1,200 accounts")
                .with_takeaway("Consistency compounds"),
        );
        assert_eq!(full.slides.len(), 2);
        assert_eq!(full.slides[0].boxes.len(), 3);
        assert_eq!(full.slides[1].boxes[0].text, "Consistency compounds");
        assert_eq!(full.slides[0].transition, DISSOLVE);
        assert_eq!(full.slides[1].transition, CUT);
    }

    #[test]
    fn a_single_frame_stat_video_is_still_long_enough_to_publish() {
        // Under five seconds the platforms' own watch-time metric treats a complete view as a
        // bounce, and a stat video is naturally the shortest thing this layer composes.
        let deck = compose_default(&input());
        assert!(
            deck.duration_ms >= super::super::MIN_DECK_MS,
            "{} ms",
            deck.duration_ms
        );
        assert!(deck.slides[0].duration_ms() <= super::super::MAX_SLIDE_MS);
        assert_eq!(
            deck.slides[0].transition, CUT,
            "the only slide leads nowhere, whatever was passed to push"
        );
    }

    #[test]
    fn a_blank_number_or_label_is_refused() {
        assert_eq!(
            compose(
                &Input::new("  ", "label"),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::MissingCopy { field: "number" })
        );
        assert_eq!(
            compose(
                &Input::new("312%", ""),
                &Theme::looptake(),
                &Options::default()
            ),
            Err(ComposeError::MissingCopy { field: "label" })
        );
    }

    #[test]
    fn a_takeaway_of_two_sentences_lands_as_two_beats() {
        let deck = compose_default(&input().with_takeaway("No sugar. No 3 p.m. crash."));
        let plates = &deck.slides[1].boxes;
        let texts: Vec<&str> = plates.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["No sugar.", "No 3 p.m. crash."]);
        assert_eq!(plates[0].enter.at_ms, 0);
        assert!(plates[1].enter.at_ms > 0);
        assert!(plates[0].rect.y + plates[0].rect.h <= plates[1].rect.y);
        assert_eq!(
            sentences("One thing. Two. Three. Four."),
            vec!["One thing. Two. Three. Four."]
        );
    }

    #[test]
    fn a_blank_source_is_dropped_rather_than_drawn_as_an_empty_line() {
        let deck = compose_default(&input().with_source("   "));
        assert_eq!(deck.slides[0].boxes.len(), 2);
    }
}
