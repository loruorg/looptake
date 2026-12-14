//! `fadein`: one image resolving out of the dark under the claim.
//!
//! The dark is its own first slide and the [`REVEAL`] dissolve (900 ms) brings the image in; an
//! `enter` could only fade a box, not the image. The claim is on the dark from frame 0 (the
//! thumbnail, and what a muted autoplay shows first) and holds still in the same place through
//! the reveal. It keeps to the top band, off the middle of the image. The last slide holds for the
//! claim's reading time plus the dissolve.

use looptake_core::deck::{Deck, Fit, Media, Motion};

use super::{
    CUT, ComposeError, DeckBuilder, ENTER_BODY, ENTER_HOOK, ENTER_NONE, HOOK_BOX_ID, MIN_SLIDE_MS,
    Options, REVEAL, SOURCE_BOX_ID, Theme, boxed, call_to_action, cta_rect, optional, read_ms,
    required, stack,
};

/// How long the frame stays dark before the reveal begins.
///
/// [`MIN_SLIDE_MS`] exactly: long enough to read the claim alone, short enough that the image is
/// already resolving before the first swipe-away.
pub const DARK_MS: u32 = MIN_SLIDE_MS;

/// The copy and the image a reveal is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The claim that lands with the image.
    pub hook: String,
    /// The image that resolves. Optional: with no image the format is a type-only reveal, which
    /// is a legitimate treatment for a claim that needs no illustration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A source credit or product name, set quietly under the claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A reveal from its claim.
    #[must_use]
    pub fn new(hook: impl Into<String>) -> Self {
        Self {
            hook: hook.into(),
            image: None,
            credit: None,
            cta: None,
        }
    }

    /// Resolve this image out of the dark.
    #[must_use]
    pub fn with_image(mut self, src: impl Into<String>) -> Self {
        self.image = Some(src.into());
        self
    }

    /// Set a credit under the claim.
    #[must_use]
    pub fn with_credit(mut self, credit: impl Into<String>) -> Self {
        self.credit = Some(credit.into());
        self
    }
}

/// Compose a reveal.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook.
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let image = optional(input.image.as_ref());
    let credit = optional(input.credit.as_ref());

    // Pushed in, so the image keeps resolving after the dissolve rather than freezing.
    let media = image.map_or(Media::None, |src| Media::Image {
        src,
        fit: Fit::Cover,
        motion: Motion::PushIn,
    });
    // Plate the claim over an image only.
    let hook_style = if matches!(media, Media::None) {
        theme.hook()
    } else {
        theme.plated(theme.hook())
    };

    let mut builder = DeckBuilder::new();
    let claim_rect = stack(0.0, 0.36);

    // The dark: no media, and the claim already readable on it.
    builder.push(
        DARK_MS,
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            claim_rect,
            hook_style.clone(),
            ENTER_HOOK,
        )],
        REVEAL,
    );

    // The same claim in the same place, already there: only the image moves. Under the hook id
    // too, so a variant that replaces the hook replaces both.
    let mut boxes = vec![boxed(
        HOOK_BOX_ID,
        &hook,
        claim_rect,
        hook_style,
        ENTER_NONE,
    )];
    if let Some(credit) = credit {
        // Under the claim rather than at the foot of the frame: the foot is where burned-in
        // captions run, and they would cover it.
        boxes.push(boxed(
            SOURCE_BOX_ID,
            credit,
            stack(0.38, 0.06),
            theme.footnote(),
            ENTER_BODY,
        ));
    }

    builder.push(
        read_ms(&hook).saturating_add(REVEAL.dur_ms),
        media,
        boxes,
        CUT,
    );

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    #[test]
    fn the_claim_is_on_the_dark_from_frame_0_and_holds_still_through_the_reveal() {
        // Modelling the reveal as an entrance animation cannot work: an `enter` fades a box, so
        // the image would snap in at full opacity underneath the fading text.
        let deck = compose_default(&Input::new("The tool your team keeps asking for"));
        assert_eq!(deck.slides.len(), 2);
        assert_eq!(deck.slides[0].media, Media::None);
        assert_eq!(deck.slides[0].duration_ms(), DARK_MS);
        let on_dark = &deck.slides[0].boxes[0];
        assert_eq!(on_dark.id, HOOK_BOX_ID);
        assert_eq!(on_dark.enter, ENTER_HOOK, "readable on frame 0");
        let held = &deck.slides[1].boxes[0];
        assert_eq!((held.rect, &held.text), (on_dark.rect, &on_dark.text));
        assert_eq!(held.enter, ENTER_NONE, "it does not enter a second time");
    }

    #[test]
    fn the_reveal_is_the_longest_dissolve_in_the_system() {
        // The transition is the composition here; a 240 ms dissolve would read as a mistimed cut.
        let deck = compose_default(&Input::new("A claim"));
        assert_eq!(deck.slides[0].transition, REVEAL);
        assert_eq!(
            REVEAL.dur_ms.max(super::super::DISSOLVE.dur_ms),
            REVEAL.dur_ms,
            "the reveal must be the longer of the two"
        );
        assert_eq!(
            deck.slides[1].transition, CUT,
            "the last slide leads nowhere"
        );
    }

    #[test]
    fn the_claim_is_held_for_its_reading_time_on_top_of_the_dissolve() {
        // For the first 900 ms the claim is not yet fully there. Cutting the instant it becomes
        // legible means it was never actually read.
        let hook = "The tool your marketing team keeps asking for every single quarter";
        let deck = compose_default(&Input::new(hook));
        let held = deck.slides[1].duration_ms();
        assert!(
            held >= read_ms(hook) + REVEAL.dur_ms || held == super::super::MAX_SLIDE_MS,
            "held {held} ms against {} ms of reading",
            read_ms(hook)
        );
    }

    #[test]
    fn an_image_gets_a_plate_and_bare_ground_does_not() {
        // A plate over the ground draws a box around text that has nothing behind it to be
        // separated from; no plate over an unknown image is text nobody can read.
        let plain = compose_default(&Input::new("A claim"));
        assert!(plain.slides[1].boxes[0].style.background.is_none());
        assert_eq!(plain.slides[1].media, Media::None);

        let with_image = compose_default(&Input::new("A claim").with_image("https://cdn/x.png"));
        assert!(with_image.slides[1].boxes[0].style.background.is_some());
        assert_eq!(
            with_image.slides[1].media,
            Media::Image {
                src: "https://cdn/x.png".to_owned(),
                fit: Fit::Cover,
                motion: Motion::PushIn,
            },
            "the image pushes in, so the frame never holds a frozen still"
        );
    }

    #[test]
    fn a_credit_is_optional_and_never_competes_with_the_claim() {
        let none = compose_default(&Input::new("A claim"));
        assert_eq!(none.slides[1].boxes.len(), 1);

        let credited = compose_default(&Input::new("A claim").with_credit("Source: our own logs"));
        assert_eq!(credited.slides[1].boxes.len(), 2);
        let hook = &credited.slides[1].boxes[0];
        let credit = &credited.slides[1].boxes[1];
        assert!(
            credit.style.size_pt < hook.style.size_pt,
            "a credit is the quietest type"
        );
        assert!(
            hook.rect.y + hook.rect.h <= credit.rect.y,
            "and it sits below the claim"
        );
        let band = crate::raster::CAPTION_BAND_HEIGHT / 2.0;
        assert!(
            credit.rect.y + credit.rect.h <= looptake_core::Captions::default().position - band,
            "and above the captions, which would cover it"
        );
    }

    #[test]
    fn a_blank_image_is_dropped_rather_than_composed_into_an_invalid_deck() {
        // `Media::Image` with an empty `src` is what `Deck::validate` rejects, at the end of
        // `compose`, naming a field the caller thought they had set.
        let deck = compose_default(&Input::new("A claim").with_image("   "));
        assert_eq!(deck.slides[1].media, Media::None);
        deck.validate().expect("still valid");
    }

    #[test]
    fn a_blank_claim_is_refused() {
        assert_eq!(
            compose(&Input::new("  "), &Theme::looptake(), &Options::default()),
            Err(ComposeError::MissingCopy { field: "hook" })
        );
    }
}
