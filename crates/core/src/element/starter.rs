//! The starter cast: Looptake's own original characters, which any workspace can copy and use.
//!
//! Compiled in from `starter_cast.json`, so every instance, self-hosted or not, has them. Their
//! sheets are on the public CDN. They are invented for Looptake: no fan design, no company's logo.

use std::sync::LazyLock;

use super::{ElementBody, ElementKind, ElementVoice, Handle};

/// The file, as committed.
const STARTER_JSON: &str = include_str!("starter_cast.json");

/// One built-in element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starter {
    pub handle: Handle,
    pub kind: ElementKind,
    /// The builder style id it is drawn in.
    pub style: String,
    pub body: ElementBody,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wire {
    handle: String,
    kind: ElementKind,
    style: String,
    name: String,
    description: String,
    persona: String,
    tags: Vec<String>,
    #[serde(default)]
    images: Vec<super::ElementImage>,
    voice: Option<ElementVoice>,
}

static STARTERS: LazyLock<Vec<Starter>> = LazyLock::new(|| {
    // A test parses the committed file, so an empty list cannot ship.
    let wires: Vec<Wire> = serde_json::from_str(STARTER_JSON).unwrap_or_default();
    wires
        .into_iter()
        .filter_map(|wire| {
            let body = ElementBody {
                name: wire.name,
                description: wire.description,
                persona: wire.persona,
                tags: wire.tags,
                images: wire.images,
                voice: wire.voice,
                palette: Vec::new(),
            }
            .normalised(wire.kind)
            .ok()?;
            Some(Starter {
                handle: Handle::parse(&wire.handle).ok()?,
                kind: wire.kind,
                style: wire.style,
                body,
            })
        })
        .collect()
});

/// Every starter, in the order the Cast screen shows them.
#[must_use]
pub fn starters() -> &'static [Starter] {
    &STARTERS
}

/// The starter with this handle.
#[must_use]
pub fn starter(handle: &str) -> Option<&'static Starter> {
    starters().iter().find(|s| s.handle.as_str() == handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::View;

    #[test]
    fn every_starter_in_the_file_is_valid() {
        let wires: Vec<serde_json::Value> =
            serde_json::from_str(STARTER_JSON).expect("the starter file parses");
        assert_eq!(starters().len(), wires.len(), "a starter failed its checks");
        assert!((6..=8).contains(&starters().len()));
        let mut handles: Vec<&str> = starters().iter().map(|s| s.handle.as_str()).collect();
        handles.dedup();
        assert_eq!(handles.len(), starters().len());
    }

    #[test]
    fn every_starter_has_a_sheet_two_views_a_voice_and_a_known_style() {
        for starter in starters() {
            for view in [View::Sheet, View::Front, View::ThreeQuarter] {
                let image = starter
                    .body
                    .image(view)
                    .unwrap_or_else(|| panic!("{} has no {view}", starter.handle));
                assert!(
                    image
                        .url
                        .starts_with("https://cdn.looptake.com/media/showcase/v3/cast/"),
                    "{}",
                    image.url
                );
            }
            assert!(starter.body.voice.is_some(), "{}", starter.handle);
            assert!(
                super::super::builder::style_words(&starter.style).is_some(),
                "{}",
                starter.style
            );
        }
        assert_eq!(
            starter("loopy").map(|s| s.body.name.as_str()),
            Some("Loopy")
        );
    }
}
