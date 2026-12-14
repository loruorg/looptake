//! Production templates, as data: each sets a production's defaults (gates, length, shot
//! lengths, models, captions, music, transitions and the Director's guidance). No template has a
//! code path of its own; `templates.json` is the whole list.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::Aspect;
use super::edit::{CaptionTrack, TransitionKind};
use super::stage::{Gate, Stage};

/// The templates, as shipped.
pub const TEMPLATES_JSON: &str = include_str!("templates.json");

/// A range with a default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub min: u32,
    pub max: u32,
    #[serde(default)]
    pub default: u32,
}

/// The model of each take kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    pub image: String,
    pub video: String,
    pub speech: String,
    pub music: String,
}

/// The music bed's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicDefaults {
    pub enabled: bool,
    pub gain_db: f64,
    pub duck_db: f64,
}

/// The transitions between shots in a scene, and between scenes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transitions {
    pub shot: TransitionKind,
    pub scene: TransitionKind,
}

/// One template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub aspect: Aspect,
    /// The production's length, in seconds.
    pub seconds: Span,
    /// Stages that wait for approval. Every other stage is `auto`.
    pub gates: BTreeMap<Stage, Gate>,
    /// A shot's length, in seconds.
    pub shot_seconds: Span,
    pub models: Models,
    pub captions: CaptionTrack,
    pub music: MusicDefaults,
    pub transitions: Transitions,
    /// A title card over the first shot.
    pub title_card: bool,
    /// The story is told by a narrator rather than in dialogue.
    pub voice_over: bool,
    /// Shots are cut on the music's beat.
    pub beat_cut: bool,
    /// What the Director is told about the form.
    pub direction: String,
}

impl Template {
    /// The gate of a stage.
    #[must_use]
    pub fn gate(&self, stage: Stage) -> Gate {
        self.gates.get(&stage).copied().unwrap_or_default()
    }
}

/// Every template, in the order a picker shows them.
#[must_use]
pub fn all() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(|| serde_json::from_str(TEMPLATES_JSON).unwrap_or_default())
}

/// One template by id.
#[must_use]
pub fn get(id: &str) -> Option<&'static Template> {
    all().iter().find(|template| template.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ModelKind};

    #[test]
    fn every_template_reads_and_names_models_of_the_right_kind() {
        let parsed: Vec<Template> = serde_json::from_str(TEMPLATES_JSON).expect("templates parse");
        assert_eq!(parsed.len(), 10);
        assert_eq!(all().len(), 10);
        for template in all() {
            for (id, kind) in [
                (&template.models.image, ModelKind::Image),
                (&template.models.video, ModelKind::Video),
                (&template.models.speech, ModelKind::Speech),
                (&template.models.music, ModelKind::Music),
            ] {
                let model = Catalog::get()
                    .model(id)
                    .unwrap_or_else(|| panic!("{}: {id} is not in the catalog", template.id));
                assert_eq!(model.kind, kind, "{}: {id}", template.id);
            }
            assert!(template.seconds.min <= template.seconds.default);
            assert!(template.seconds.default <= template.seconds.max);
            assert!(template.shot_seconds.min >= 1 && template.shot_seconds.max <= 15);
            assert_eq!(
                template.gate(Stage::Script),
                Gate::Approve,
                "{}",
                template.id
            );
            assert_eq!(template.gate(Stage::Storyboard), Gate::Approve);
            assert_eq!(template.gate(Stage::Shots), Gate::Auto);
        }
        assert_eq!(get("micro-drama").map(|t| t.aspect), Some(Aspect::R9x16));
    }
}
