//! `scenes`: one frame per scene, the hook first. For scene lists that no format's layout fits.

use looptake_core::deck::{Deck, Media};

use super::{
    BODY_BOX_ID, CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, HOOK_BOX_ID,
    MAX_DECK_MS, Options, Theme, boxed, call_to_action, cta_rect, list, read_ms, required, stack,
};

/// Most scenes after the hook.
pub const MAX_SCENES: usize = 11;

/// The copy a scene list is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The first frame.
    pub hook: String,
    /// One frame each, in order.
    pub scenes: Vec<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    #[must_use]
    pub fn new(hook: impl Into<String>, scenes: impl IntoIterator<Item = String>) -> Self {
        Self {
            hook: hook.into(),
            scenes: scenes.into_iter().collect(),
            cta: None,
        }
    }
}

/// Compose a scene list.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook, [`ComposeError::TooMany`] past [`MAX_SCENES`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let scenes = list("scenes", &input.scenes, 0, MAX_SCENES)?;
    // Every frame shares the deck's longest allowed length, less what the end beat holds.
    let end_ms = cta.as_deref().map_or(0, read_ms);
    let cap = (MAX_DECK_MS - end_ms) / u32::try_from(scenes.len() + 1).unwrap_or(u32::MAX);

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms(&hook).min(cap),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.10, 0.58),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );
    for (i, scene) in scenes.iter().enumerate() {
        builder.push(
            read_ms(scene).min(cap),
            Media::None,
            vec![boxed(
                format!("{BODY_BOX_ID}-{i}"),
                scene,
                stack(0.14, 0.62),
                theme.title(),
                ENTER_ITEM,
            )],
            CUT,
        );
    }
    builder.end_on(cta, theme, cta_rect());
    // The hook, every scene and the end beat.
    builder.finish_up_to(theme, options, MAX_SCENES + 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Format;

    #[test]
    fn twelve_long_scenes_fit_one_deck() {
        let long = "word ".repeat(40);
        let input = Input::new(long.clone(), vec![long; MAX_SCENES]);
        let deck = compose(
            &input,
            &Theme::looptake(),
            &Options::for_format(Format::WallOfText),
        )
        .expect("compose");
        assert_eq!(deck.slides.len(), 12);
        assert!(deck.duration_ms <= MAX_DECK_MS);
        assert_eq!(deck.slides[0].boxes[0].id, HOOK_BOX_ID);
    }

    #[test]
    fn a_hook_alone_composes() {
        let deck = compose(
            &Input::new("Only the hook", Vec::new()),
            &Theme::looptake(),
            &Options::for_format(Format::WallOfText),
        )
        .expect("compose");
        assert_eq!(deck.slides.len(), 1);
    }
}
