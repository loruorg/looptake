//! A workspace's brand kit: the look every render in that workspace gets.
//!
//! Stored per workspace and applied to a deck just before it renders, so it reaches every deck
//! whoever wrote it. [`BrandKit::apply`] only writes deck fields, which keeps the result
//! content-addressed like any other deck.

use serde::{Deserialize, Serialize};

use crate::deck::{
    CaptionStyle, Deck, Enter, Exit, FontFamily, MAX_DECK_DURATION_MS, Media, Overlay, Rect, Slide,
    TextBox, TextStyle, Transition, is_hex_color,
};

/// How long the outro card holds.
pub const OUTRO_MS: u32 = 2_000;

/// The longest outro or watermark text.
pub const MAX_KIT_TEXT: usize = 80;

/// The longest voice id.
pub const MAX_VOICE_ID: usize = 120;

/// Where captions sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptionPlacement {
    Top,
    Middle,
    #[default]
    Bottom,
}

impl CaptionPlacement {
    pub const ALL: [Self; 3] = [Self::Top, Self::Middle, Self::Bottom];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Middle => "middle",
            Self::Bottom => "bottom",
        }
    }

    /// The caption baseline, normalised. Bottom matches the deck default.
    #[must_use]
    pub const fn position(self) -> f64 {
        match self {
            Self::Top => 0.2,
            Self::Middle => 0.5,
            Self::Bottom => 0.78,
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == value)
    }
}

/// Caption look.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionKit {
    pub preset: CaptionStyle,
    pub fill: Option<String>,
    pub stroke: Option<String>,
    pub highlight: Option<String>,
    pub placement: CaptionPlacement,
}

/// The end card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutroKit {
    pub text: String,
    /// Show the kit logo on the card.
    pub logo: bool,
}

/// A workspace brand kit, with its logo already resolved to a media source.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandKit {
    /// The logo as a deck media source (PNG).
    pub logo: Option<String>,
    pub primary_color: Option<String>,
    pub secondary_color: Option<String>,
    pub text_color: Option<String>,
    pub font: FontFamily,
    pub captions: CaptionKit,
    /// The voice for speech in this workspace.
    pub voice_id: Option<String>,
    pub outro: Option<OutroKit>,
    pub watermark: bool,
    /// Drawn as the watermark when there is no logo.
    pub watermark_text: String,
}

/// Why a kit cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrandKitError {
    #[error("`{field}` must be a hex colour like #ff0066")]
    Colour { field: &'static str },
    #[error("`{field}` is too long")]
    TooLong { field: &'static str },
    #[error("`outro.text` is required for an outro")]
    EmptyOutro,
}

impl BrandKit {
    /// Check what a customer can set.
    pub fn validate(&self) -> Result<(), BrandKitError> {
        for (field, value) in [
            ("primaryColor", &self.primary_color),
            ("secondaryColor", &self.secondary_color),
            ("textColor", &self.text_color),
            ("captions.fill", &self.captions.fill),
            ("captions.stroke", &self.captions.stroke),
            ("captions.highlight", &self.captions.highlight),
        ] {
            if let Some(value) = value
                && !is_hex_color(value)
            {
                return Err(BrandKitError::Colour { field });
            }
        }
        if let Some(outro) = &self.outro {
            if outro.text.trim().is_empty() {
                return Err(BrandKitError::EmptyOutro);
            }
            if outro.text.chars().count() > MAX_KIT_TEXT {
                return Err(BrandKitError::TooLong {
                    field: "outro.text",
                });
            }
        }
        if self.watermark_text.chars().count() > MAX_KIT_TEXT {
            return Err(BrandKitError::TooLong {
                field: "watermarkText",
            });
        }
        if self
            .voice_id
            .as_ref()
            .is_some_and(|voice| voice.chars().count() > MAX_VOICE_ID)
        {
            return Err(BrandKitError::TooLong { field: "voiceId" });
        }
        Ok(())
    }

    /// Write the kit into `deck`: caption look, watermark, outro card.
    ///
    /// The outro is skipped when it would push the deck past [`MAX_DECK_DURATION_MS`].
    pub fn apply(&self, deck: &mut Deck) {
        let captions = &mut deck.captions;
        captions.style = self.captions.preset;
        captions.position = self.captions.placement.position();
        captions.fill.clone_from(&self.captions.fill);
        captions.stroke.clone_from(&self.captions.stroke);
        captions.highlight.clone_from(&self.captions.highlight);
        captions.font = Some(self.font);

        if self.watermark {
            deck.watermark.enabled = true;
            deck.watermark.logo.clone_from(&self.logo);
            let text = self.watermark_text.trim();
            if !text.is_empty() {
                text.clone_into(&mut deck.watermark.text);
            }
        }

        if let Some(outro) = &self.outro {
            self.append_outro(deck, outro);
        }
    }

    fn append_outro(&self, deck: &mut Deck, outro: &OutroKit) {
        let start = deck.duration_ms;
        let Some(end) = start
            .checked_add(OUTRO_MS)
            .filter(|end| *end <= MAX_DECK_DURATION_MS)
        else {
            return;
        };
        let text = outro.text.trim();
        let logo = self.logo.as_ref().filter(|_| outro.logo);
        let mut boxes = Vec::new();
        if !text.is_empty() {
            boxes.push(TextBox {
                id: "outro".to_owned(),
                text: text.to_owned(),
                rect: Rect {
                    x: 0.08,
                    y: if logo.is_some() { 0.56 } else { 0.4 },
                    w: 0.84,
                    h: 0.2,
                },
                style: TextStyle {
                    font: self.font,
                    size_pt: 60.0,
                    color: self
                        .text_color
                        .clone()
                        .unwrap_or_else(|| "#ffffff".to_owned()),
                    stroke: None,
                    stroke_width: 0.0,
                    background: self.primary_color.clone(),
                    pad_px: if self.primary_color.is_some() {
                        28.0
                    } else {
                        0.0
                    },
                    radius_px: 24.0,
                    ..TextStyle::default()
                },
                enter: Enter::default(),
                exit: Exit::default(),
            });
        }
        deck.slides.push(Slide {
            start_ms: start,
            end_ms: end,
            media: Media::None,
            boxes,
            transition: Transition::default(),
        });
        if let Some(src) = logo {
            deck.overlays.push(Overlay {
                src: src.clone(),
                rect: Rect {
                    x: 0.25,
                    y: 0.28,
                    w: 0.5,
                    h: 0.24,
                },
                start_ms: start,
                end_ms: end,
            });
        }
        deck.duration_ms = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::Ratio;

    fn kit() -> BrandKit {
        BrandKit {
            logo: Some("https://cdn.test/logo.png".to_owned()),
            primary_color: Some("#ff0066".to_owned()),
            secondary_color: Some("#222222".to_owned()),
            text_color: Some("#ffffff".to_owned()),
            font: FontFamily::Body,
            captions: CaptionKit {
                preset: CaptionStyle::Block,
                fill: Some("#ffee00".to_owned()),
                stroke: Some("#000000".to_owned()),
                highlight: Some("#00ccff".to_owned()),
                placement: CaptionPlacement::Top,
            },
            voice_id: Some("voice-1".to_owned()),
            outro: Some(OutroKit {
                text: "Follow @acme".to_owned(),
                logo: true,
            }),
            watermark: true,
            watermark_text: "acme".to_owned(),
        }
    }

    #[test]
    fn applying_a_kit_yields_a_valid_deck_with_the_outro_at_the_end() {
        let mut deck = Deck::new(Ratio::R9x16, 6_000, 30);
        kit().apply(&mut deck);
        deck.validate().expect("valid");
        assert_eq!(deck.duration_ms, 6_000 + OUTRO_MS);
        assert_eq!(deck.slides.len(), 2);
        assert!((deck.captions.position - CaptionPlacement::Top.position()).abs() < f64::EPSILON);
        assert_eq!(deck.captions.highlight.as_deref(), Some("#00ccff"));
        assert_eq!(
            deck.watermark.logo.as_deref(),
            Some("https://cdn.test/logo.png")
        );
        assert_eq!(deck.overlays.len(), 1);
    }

    #[test]
    fn an_empty_kit_changes_nothing_but_the_caption_font() {
        let mut deck = Deck::new(Ratio::R9x16, 6_000, 30);
        let before = deck.clone();
        BrandKit::default().apply(&mut deck);
        assert_eq!(deck.slides, before.slides);
        assert_eq!(deck.watermark, before.watermark);
        assert!((deck.captions.position - before.captions.position).abs() < f64::EPSILON);
    }

    #[test]
    fn the_outro_is_skipped_rather_than_overrunning_the_cap() {
        let mut deck = Deck::new(Ratio::R9x16, MAX_DECK_DURATION_MS, 30);
        kit().apply(&mut deck);
        assert_eq!(deck.duration_ms, MAX_DECK_DURATION_MS);
        assert!(deck.overlays.is_empty());
        deck.validate().expect("valid");
    }

    #[test]
    fn bad_colours_are_refused() {
        let mut bad = kit();
        bad.captions.fill = Some("red".to_owned());
        assert_eq!(
            bad.validate(),
            Err(BrandKitError::Colour {
                field: "captions.fill"
            })
        );
        assert!(kit().validate().is_ok());
    }

    #[test]
    fn an_unset_deck_field_keeps_the_old_hash() {
        // New optional fields must not change the hash of decks that do not use them.
        let deck = Deck::new(Ratio::R9x16, 6_000, 30);
        let json = serde_json::to_value(&deck).expect("json");
        assert!(json.get("overlays").is_none());
        assert!(json["captions"].get("fill").is_none());
        assert!(json["watermark"].get("logo").is_none());
    }
}
