//! Elements: the workspace's cast and world, saved once and called in any prompt with `@handle`.
//!
//! An element is a character, location, prop, product, outfit, voice or style. Its content (name,
//! the description a prompt receives, persona, images, voice) lives in numbered versions: an edit
//! writes a new version, and a production pins the version it was shot with. [`mention`] turns
//! `@mina in @kitchen` into prompt text and the reference images to attach; [`builder`] turns the
//! cast builder's menus into a description; [`starter`] holds the built-in cast.

pub mod builder;
pub mod mention;
pub mod starter;

use std::fmt;

use crate::catalog::{Catalog, ModelKind};

/// The most characters in a name.
pub const MAX_NAME: usize = 80;
/// The most characters in a description: the text a prompt receives.
pub const MAX_DESCRIPTION: usize = 2_000;
/// The most characters in a persona.
pub const MAX_PERSONA: usize = 2_000;
/// The most tags.
pub const MAX_TAGS: usize = 12;
/// The most characters in one tag.
pub const MAX_TAG: usize = 32;
/// The most images one version holds: a sheet, its views, expressions and source photos.
pub const MAX_IMAGES: usize = 24;
/// The most characters in an image label.
pub const MAX_IMAGE_LABEL: usize = 40;
/// The most colours a style holds.
pub const MAX_PALETTE: usize = 8;
/// The shortest handle.
pub const MIN_HANDLE: usize = 2;
/// The longest handle.
pub const MAX_HANDLE: usize = 32;
/// The most characters in a version note.
pub const MAX_NOTE: usize = 280;

/// Why an element is refused. Each message names the field and the fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementError {
    Handle,
    Kind,
    Name,
    Description,
    Persona,
    Tags,
    TooManyImages,
    View,
    ImageLabel,
    Palette,
    PaletteKind,
    VoiceShape,
    StockVoice,
    CloneVoice,
    VoiceFields,
    Note,
}

impl ElementError {
    /// The message, for an API error body.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Handle => {
                "`handle` must be 2 to 32 characters: a letter first, then letters, digits or `_`."
            }
            Self::Kind => {
                "`kind` must be character, location, prop, product, outfit, voice or style."
            }
            Self::Name => "`name` is required and at most 80 characters.",
            Self::Description => "`description` is at most 2,000 characters.",
            Self::Persona => "`persona` is at most 2,000 characters.",
            Self::Tags => "`tags` holds at most 12 tags of at most 32 characters each.",
            Self::TooManyImages => "`images` holds at most 24 images.",
            Self::View => {
                "`images[].view` must be sheet, front, three_quarter, side, back, face, \
                 expression, wide, detail, photo or mood."
            }
            Self::ImageLabel => "`images[].label` is at most 40 characters.",
            Self::Palette => "`palette` must be at most 8 hex colours such as `#1a1a2e`.",
            Self::PaletteKind => "Only a style takes `palette`.",
            Self::VoiceShape => "A voice element takes `voice` and no `images`.",
            Self::StockVoice => {
                "`voice.model` must be a speech model from GET /models?kind=speech, and \
                 `voice.voice` one of its `voices`."
            }
            Self::CloneVoice => {
                "`voice.model` must be a speech model that clones a voice from a recording: GET \
                 /models?kind=speech lists `voiceCloning`."
            }
            Self::VoiceFields => {
                "`voice` takes `model` and `voice` (a stock voice), or `sampleUrl` (a recording)."
            }
            Self::Note => "`note` is at most 280 characters.",
        }
    }
}

impl fmt::Display for ElementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ElementError {}

/// Wire spellings for the enums below, written once.
macro_rules! wire_enum {
    ($(#[$doc:meta])* $name:ident, $error:expr, { $($(#[$vdoc:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant),+
        }

        impl $name {
            /// Every value, in wire order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The wire spelling.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            /// Parse a wire spelling.
            ///
            /// # Errors
            ///
            /// The type's [`ElementError`].
            pub fn parse(value: &str) -> Result<Self, ElementError> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|known| known.as_str() == value)
                    .ok_or($error)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = ElementError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value)
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
                Self::parse(&raw).map_err(serde::de::Error::custom)
            }
        }
    };
}

wire_enum!(
    /// What an element is.
    ElementKind, ElementError::Kind, {
        /// A person, creature, mascot or robot.
        Character => "character",
        /// A place.
        Location => "location",
        /// A thing someone holds or uses.
        Prop => "prop",
        /// A product to sell: its shape, label and materials must not change.
        Product => "product",
        /// Clothes a character wears.
        Outfit => "outfit",
        /// A voice: a stock voice of a speech model, or a recording to clone.
        Voice => "voice",
        /// A look: a mood board and a palette.
        Style => "style",
    }
);

impl ElementKind {
    /// The word a prompt uses for it.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        self.as_str()
    }

    /// Whether the element is a picture of something. A voice is not.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        !matches!(self, Self::Voice)
    }

    /// Whether an image of a real person's face can be in it, so consent applies.
    #[must_use]
    pub const fn can_be_a_likeness(self) -> bool {
        matches!(self, Self::Character | Self::Voice)
    }
}

wire_enum!(
    /// What one image of an element shows.
    View, ElementError::View, {
        /// The whole model sheet: every view on one image.
        Sheet => "sheet",
        /// Full body or object from the front.
        Front => "front",
        /// Turned about 45 degrees.
        ThreeQuarter => "three_quarter",
        /// In profile.
        Side => "side",
        /// From behind.
        Back => "back",
        /// A face close-up.
        Face => "face",
        /// A face showing one expression.
        Expression => "expression",
        /// A location, wide.
        Wide => "wide",
        /// A close-up of a detail: a label, a texture.
        Detail => "detail",
        /// A source photo, as uploaded.
        Photo => "photo",
        /// A mood board or style frame.
        Mood => "mood",
    }
);

/// A handle: how a prompt names an element, unique in its workspace. Lowercase.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(String);

impl Handle {
    /// Parse a handle, with or without its `@`. Case is folded.
    ///
    /// # Errors
    ///
    /// [`ElementError::Handle`].
    pub fn parse(raw: &str) -> Result<Self, ElementError> {
        let raw = raw.trim();
        let raw = raw.strip_prefix('@').unwrap_or(raw).to_ascii_lowercase();
        if is_handle(&raw) {
            Ok(Self(raw))
        } else {
            Err(ElementError::Handle)
        }
    }

    /// A handle made from a name: `Mina Park` is `mina_park`, `Café 9` is `caf_9`. Never fails: a
    /// name with no usable letters gives `element`.
    #[must_use]
    pub fn suggest(name: &str) -> Self {
        let mut out = String::new();
        for c in name.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
            } else if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
        }
        let out = out.trim_end_matches('_');
        let start = out
            .find(|c: char| c.is_ascii_lowercase())
            .unwrap_or(out.len());
        let mut out: String = out[start..].chars().take(MAX_HANDLE).collect();
        while out.ends_with('_') {
            out.pop();
        }
        if out.len() < MIN_HANDLE {
            return Self("element".to_owned());
        }
        Self(out)
    }

    /// The same handle with a number after it, for a second element of the same name:
    /// `mina` and 2 is `mina_2`. Shortened to fit.
    #[must_use]
    pub fn numbered(&self, n: u32) -> Self {
        let suffix = format!("_{n}");
        let keep = MAX_HANDLE.saturating_sub(suffix.len());
        let stem: String = self.0.chars().take(keep).collect();
        Self(format!("{}{suffix}", stem.trim_end_matches('_')))
    }

    /// The handle, without its `@`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `raw` (lowercase, no `@`) is a handle.
pub(crate) fn is_handle(raw: &str) -> bool {
    let mut chars = raw.chars();
    (MIN_HANDLE..=MAX_HANDLE).contains(&raw.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// One image of an element.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementImage {
    pub url: String,
    pub view: View,
    /// What it shows when the view alone does not say: `smiling`, `rain coat`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The voice an element speaks with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum ElementVoice {
    /// A stock voice a speech model lists.
    #[serde(rename_all = "camelCase")]
    Stock { model: String, voice: String },
    /// A recording, cloned at speech time by a model that clones. With no model, the run names one.
    #[serde(rename_all = "camelCase")]
    Clone {
        sample_url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
}

impl ElementVoice {
    /// Check the voice against the catalog: a stock voice its model lists, or a model that clones.
    ///
    /// # Errors
    ///
    /// [`ElementError::StockVoice`] or [`ElementError::CloneVoice`].
    pub fn check(&self) -> Result<(), ElementError> {
        let catalog = Catalog::get();
        match self {
            Self::Stock { model, voice } => catalog
                .model(model)
                .filter(|model| model.kind == ModelKind::Speech && model.has_voice(voice))
                .map(|_| ())
                .ok_or(ElementError::StockVoice),
            Self::Clone { model: None, .. } => Ok(()),
            Self::Clone {
                model: Some(model), ..
            } => catalog
                .model(model)
                .filter(|model| model.kind == ModelKind::Speech && model.voice_cloning)
                .map(|_| ())
                .ok_or(ElementError::CloneVoice),
        }
    }

    /// The speech model this voice names, if it names one.
    #[must_use]
    pub fn model(&self) -> Option<&str> {
        match self {
            Self::Stock { model, .. }
            | Self::Clone {
                model: Some(model), ..
            } => Some(model),
            Self::Clone { model: None, .. } => None,
        }
    }
}

/// The speech models that clone a voice from a recording: a catalog capability, never a list.
pub fn cloning_models() -> impl Iterator<Item = &'static crate::catalog::CatalogModel> {
    Catalog::get()
        .of_kind(ModelKind::Speech)
        .filter(|model| model.voice_cloning)
}

/// What one version of an element says. Edits write a new one.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementBody {
    pub name: String,
    /// The text a prompt receives where the element is mentioned.
    #[serde(default)]
    pub description: String,
    /// How a character talks and behaves: tone, habits, running jokes. Script writers read it.
    #[serde(default)]
    pub persona: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub images: Vec<ElementImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<ElementVoice>,
    /// Hex colours, for a style.
    #[serde(default)]
    pub palette: Vec<String>,
}

impl ElementBody {
    /// Trim and check every field for an element of `kind`. URLs are checked by the caller, which
    /// owns the URL rules.
    ///
    /// # Errors
    ///
    /// The first [`ElementError`] found.
    pub fn normalised(mut self, kind: ElementKind) -> Result<Self, ElementError> {
        self.name = one_line(&self.name);
        if self.name.is_empty() || self.name.chars().count() > MAX_NAME {
            return Err(ElementError::Name);
        }
        self.description = self.description.trim().to_owned();
        if self.description.chars().count() > MAX_DESCRIPTION {
            return Err(ElementError::Description);
        }
        self.persona = self.persona.trim().to_owned();
        if self.persona.chars().count() > MAX_PERSONA {
            return Err(ElementError::Persona);
        }
        let mut tags: Vec<String> = Vec::new();
        for tag in &self.tags {
            let tag = one_line(tag).to_lowercase();
            if tag.chars().count() > MAX_TAG {
                return Err(ElementError::Tags);
            }
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        if tags.len() > MAX_TAGS {
            return Err(ElementError::Tags);
        }
        self.tags = tags;
        if self.images.len() > MAX_IMAGES {
            return Err(ElementError::TooManyImages);
        }
        for image in &mut self.images {
            image.url = image.url.trim().to_owned();
            image.label = image
                .label
                .as_deref()
                .map(one_line)
                .filter(|label| !label.is_empty());
            if image
                .label
                .as_deref()
                .is_some_and(|label| label.chars().count() > MAX_IMAGE_LABEL)
            {
                return Err(ElementError::ImageLabel);
            }
        }
        if !self.palette.is_empty() && kind != ElementKind::Style {
            return Err(ElementError::PaletteKind);
        }
        if self.palette.len() > MAX_PALETTE {
            return Err(ElementError::Palette);
        }
        for colour in &mut self.palette {
            *colour = colour.trim().to_ascii_lowercase();
            if !crate::is_hex_color(colour) {
                return Err(ElementError::Palette);
            }
        }
        if kind == ElementKind::Voice && (self.voice.is_none() || !self.images.is_empty()) {
            return Err(ElementError::VoiceShape);
        }
        if let Some(voice) = &self.voice {
            voice.check()?;
        }
        Ok(self)
    }

    /// The first image of `view`, if it has one.
    #[must_use]
    pub fn image(&self, view: View) -> Option<&ElementImage> {
        self.images.iter().find(|image| image.view == view)
    }

    /// The image a card shows: the front view, the sheet, a wide shot, else the first.
    #[must_use]
    pub fn cover(&self) -> Option<&ElementImage> {
        [View::Front, View::Sheet, View::Wide, View::Face, View::Mood]
            .into_iter()
            .find_map(|view| self.image(view))
            .or_else(|| self.images.first())
    }
}

/// Collapse whitespace to single spaces and trim.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_folded_and_checked() {
        assert_eq!(Handle::parse("@Mina").map(|h| h.0), Ok("mina".to_owned()));
        assert_eq!(
            Handle::parse("kitchen_2").map(|h| h.0),
            Ok("kitchen_2".to_owned())
        );
        for bad in ["m", "2mina", "mi-na", "mina park", "", "@", &"a".repeat(33)] {
            assert_eq!(Handle::parse(bad), Err(ElementError::Handle), "{bad}");
        }
    }

    #[test]
    fn a_handle_is_suggested_from_any_name() {
        assert_eq!(Handle::suggest("Mina Park").as_str(), "mina_park");
        assert_eq!(Handle::suggest("  The Kitchen! ").as_str(), "the_kitchen");
        assert_eq!(Handle::suggest("9 Lives Cat").as_str(), "lives_cat");
        assert_eq!(Handle::suggest("日本").as_str(), "element");
        assert_eq!(Handle::suggest(&"x".repeat(50)).as_str().len(), MAX_HANDLE);
        assert_eq!(Handle::suggest("mina").numbered(2).as_str(), "mina_2");
        let long = Handle::suggest(&"y".repeat(40)).numbered(12);
        assert_eq!(long.as_str().len(), MAX_HANDLE);
        assert!(long.as_str().ends_with("_12"));
    }

    #[test]
    fn every_wire_spelling_round_trips() {
        for kind in ElementKind::ALL {
            assert_eq!(ElementKind::parse(kind.as_str()), Ok(*kind));
        }
        for view in View::ALL {
            assert_eq!(View::parse(view.as_str()), Ok(*view));
            let json = serde_json::to_string(view).expect("view");
            assert_eq!(serde_json::from_str::<View>(&json).expect("back"), *view);
        }
        assert_eq!(ElementKind::parse("set"), Err(ElementError::Kind));
    }

    #[test]
    fn a_body_is_trimmed_and_checked_for_its_kind() {
        let body = ElementBody {
            name: "  Mina \n Park ".to_owned(),
            tags: vec!["Hero".to_owned(), "hero".to_owned(), " ".to_owned()],
            ..ElementBody::default()
        }
        .normalised(ElementKind::Character)
        .expect("valid");
        assert_eq!(body.name, "Mina Park");
        assert_eq!(body.tags, ["hero"]);

        let palette = ElementBody {
            name: "Noir".to_owned(),
            palette: vec!["#FFFFFF".to_owned()],
            ..ElementBody::default()
        };
        assert_eq!(
            palette.clone().normalised(ElementKind::Prop),
            Err(ElementError::PaletteKind)
        );
        assert_eq!(
            palette.normalised(ElementKind::Style).map(|b| b.palette),
            Ok(vec!["#ffffff".to_owned()])
        );
        let voice = ElementBody {
            name: "Narrator".to_owned(),
            ..ElementBody::default()
        };
        assert_eq!(
            voice.normalised(ElementKind::Voice),
            Err(ElementError::VoiceShape)
        );
    }

    #[test]
    fn a_voice_is_checked_against_the_catalog() {
        let speech = Catalog::get()
            .of_kind(ModelKind::Speech)
            .find(|model| model.default_voice().is_some())
            .expect("a speech model with voices");
        let stock = ElementVoice::Stock {
            model: speech.id.clone(),
            voice: speech.default_voice().expect("voice").to_owned(),
        };
        assert_eq!(stock.check(), Ok(()));
        let wrong = ElementVoice::Stock {
            model: speech.id.clone(),
            voice: "no-such-voice".to_owned(),
        };
        assert_eq!(wrong.check(), Err(ElementError::StockVoice));
        let clone = ElementVoice::Clone {
            sample_url: "https://cdn.example.com/v.mp3".to_owned(),
            model: Some(speech.id.clone()),
        };
        assert_eq!(
            clone.check().is_ok(),
            speech.voice_cloning,
            "cloning is a catalog capability"
        );
        if let Some(cloner) = cloning_models().next() {
            let clone = ElementVoice::Clone {
                sample_url: "https://cdn.example.com/v.mp3".to_owned(),
                model: Some(cloner.id.clone()),
            };
            assert_eq!(clone.check(), Ok(()));
        }
        let json = serde_json::to_value(&stock).expect("json");
        assert_eq!(json["source"], "stock");
    }

    #[test]
    fn the_cover_prefers_a_front_view() {
        let body = ElementBody {
            name: "Mina".to_owned(),
            images: vec![
                ElementImage {
                    url: "https://cdn.example.com/sheet.png".to_owned(),
                    view: View::Sheet,
                    label: None,
                },
                ElementImage {
                    url: "https://cdn.example.com/front.png".to_owned(),
                    view: View::Front,
                    label: None,
                },
            ],
            ..ElementBody::default()
        };
        assert_eq!(body.cover().map(|i| i.view), Some(View::Front));
    }
}
