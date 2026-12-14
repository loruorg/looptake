//! The Lab's image tools: a background removed, a picture relit, and a picture extended to a new
//! frame. Each sends the source picture to an image model that takes references, with a fixed
//! instruction, and is quoted and billed like any image item.
//!
//! A cutout asks a model that takes `background` for a transparent one. Any other model is asked
//! for the subject on flat [`KEY_COLOUR`], which the worker keys out to transparency.

use crate::catalog::{Catalog, CatalogModel, ModelKind};

/// The colour a cutout model without a transparent background puts behind the subject, as hex.
/// `looptake_render::cutout` keys out the same colour.
pub const KEY_COLOUR: &str = "#00FF00";

/// The model a relight or an expand runs on when the caller names none.
pub const IMAGE_EDIT_MODEL: &str = "google/gemini-nano-banana-2.1";

/// What a cutout asks of a model that makes a transparent background.
pub const CUTOUT_PROMPT: &str = "Remove the background from image 1. Keep the main subject \
     exactly as it is, with clean edges, on a fully transparent background. Add no shadow, floor \
     or frame.";

/// What a cutout asks of any other model: the subject on flat key colour.
pub const CUTOUT_KEY_PROMPT: &str = "Put the main subject of image 1 on a flat, solid, pure green \
     (#00FF00) background that fills the whole frame. Keep the subject exactly as it is, with \
     clean edges. No shadow, gradient or floor, and no green on the subject.";

/// What a relight keeps, after the light it asks for.
const RELIGHT_KEEP: &str = "Keep everything else in image 1 the same: the subject, the face, the \
     pose, the clothes, the framing and the background. Change only the light, the shadows and \
     the colour of the light.";

/// A light a relight puts on a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Light {
    GoldenHour,
    Softbox,
    Neon,
    Overcast,
    Candle,
}

impl Light {
    pub const ALL: [Self; 5] = [
        Self::GoldenHour,
        Self::Softbox,
        Self::Neon,
        Self::Overcast,
        Self::Candle,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoldenHour => "golden-hour",
            Self::Softbox => "softbox",
            Self::Neon => "neon",
            Self::Overcast => "overcast",
            Self::Candle => "candle",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|light| light.as_str() == value)
    }

    /// The light, as the prompt describes it.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::GoldenHour => {
                "warm, low golden-hour sunlight from one side, with long soft shadows and a warm \
                 glow on the skin"
            }
            Self::Softbox => {
                "clean studio light from a large softbox in front and to one side, with soft, even \
                 shadows and a neutral white balance"
            }
            Self::Neon => {
                "coloured neon light, magenta from one side and cyan from the other, with dark \
                 surroundings"
            }
            Self::Overcast => {
                "soft, flat overcast daylight with no hard shadows and a cool, even tone"
            }
            Self::Candle => {
                "warm, dim candlelight from low in front, with deep shadows and an orange glow"
            }
        }
    }
}

/// The words a caller added, trimmed, or `None` when blank.
fn words_of(words: Option<&str>) -> Option<&str> {
    words.map(str::trim).filter(|words| !words.is_empty())
}

/// The prompt a cutout sends to `model`.
#[must_use]
pub fn cutout_prompt(model: &CatalogModel) -> &'static str {
    if makes_transparent(model) {
        CUTOUT_PROMPT
    } else {
        CUTOUT_KEY_PROMPT
    }
}

/// The prompt a relight sends: the light, from a preset, the caller's words or both, then what
/// stays. `None` when it names no light at all.
#[must_use]
pub fn relight_prompt(light: Option<Light>, words: Option<&str>) -> Option<String> {
    let words = words_of(words);
    let asked = match (light, words) {
        (Some(light), Some(words)) => format!("Relight image 1 with {}. {words}", light.describe()),
        (Some(light), None) => format!("Relight image 1 with {}.", light.describe()),
        (None, Some(words)) => format!("Relight image 1: {words}"),
        (None, None) => return None,
    };
    Some(format!("{asked}\n{RELIGHT_KEEP}"))
}

/// The prompt an expand sends: the new frame, what stays, then the caller's words about what
/// fills it.
#[must_use]
pub fn expand_prompt(ratio: &str, words: Option<&str>) -> String {
    let prompt = format!(
        "Extend image 1 outward to fill a {ratio} frame. Keep the whole original picture as it \
         is, uncropped, and continue the scene around it with the same light, perspective, \
         style and detail, with no seam and no border."
    );
    match words_of(words) {
        Some(words) => format!("{prompt}\nIn the new area: {words}"),
        None => prompt,
    }
}

/// Whether `model` can make a transparent background.
#[must_use]
pub fn makes_transparent(model: &CatalogModel) -> bool {
    model.takes_param("background")
}

/// Whether `model` can run an image tool: an image model that takes a picture as a reference.
#[must_use]
pub fn edits_pictures(model: &CatalogModel) -> bool {
    model.kind == ModelKind::Image && model.accepts("reference") && model.max_references > 0
}

/// The model a cutout runs on when the caller names none: the relight model, keyed on green. It
/// keeps the subject as it is; the models that make a transparent background redraw it.
#[must_use]
pub fn cutout_model() -> Option<&'static CatalogModel> {
    Catalog::get().model(IMAGE_EDIT_MODEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    #[test]
    fn the_cutout_default_keys_on_the_relight_model() {
        let picked = cutout_model().expect("one");
        assert_eq!(picked.id, IMAGE_EDIT_MODEL);
        assert!(edits_pictures(picked) && !makes_transparent(picked));
        assert_eq!(cutout_prompt(picked), CUTOUT_KEY_PROMPT);
        let transparent = Catalog::get()
            .models
            .iter()
            .find(|model| edits_pictures(model) && makes_transparent(model))
            .expect("a model with a transparent background");
        assert_eq!(cutout_prompt(transparent), CUTOUT_PROMPT);
        assert!(
            !edits_pictures(model("recraft/recraft-v4.1-flash")),
            "takes no reference"
        );
    }

    #[test]
    fn a_relight_names_its_light_and_keeps_the_rest() {
        for light in Light::ALL {
            assert_eq!(Light::parse(light.as_str()), Some(light));
            assert_eq!(
                serde_json::to_string(&light).expect("serialise"),
                format!("\"{}\"", light.as_str())
            );
        }
        assert!(relight_prompt(None, Some("  ")).is_none());
        let neon = relight_prompt(Some(Light::Neon), None).expect("a light");
        assert!(neon.starts_with("Relight image 1 with coloured neon light"));
        assert!(neon.ends_with(RELIGHT_KEEP));
        let both =
            relight_prompt(Some(Light::Candle), Some("Brighter on the face.")).expect("both");
        assert!(both.contains("orange glow. Brighter on the face.\n"));
        let typed = relight_prompt(None, Some("a red rim light")).expect("words");
        assert!(typed.starts_with("Relight image 1: a red rim light\n"));
    }

    #[test]
    fn an_expand_names_the_frame_and_what_fills_it() {
        let plain = expand_prompt("16:9", None);
        assert!(plain.starts_with("Extend image 1 outward to fill a 16:9 frame."));
        assert!(!plain.contains("new area"));
        assert!(expand_prompt("9:16", Some("More sky.")).ends_with("\nIn the new area: More sky."));
    }
}
