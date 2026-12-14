//! The storyboard stage: shots per scene, with their camera moves, lengths, cast, lines, prompts
//! and models.
//!
//! The model writes what each shot shows. Continuity is added here, the same way every time: each
//! frame prompt ends with the scene's place and the look of every cast member in frame, and each
//! video prompt ends with its camera move's text from the presets library.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use looptake_core::ChatTask;
use looptake_core::catalog::{Catalog, ModelKind};
use looptake_core::production::Production;
use looptake_core::production::cast::CastMember;
use looptake_core::production::storyboard::{MAX_PROMPT_CHARS, MAX_SHOTS, Shot, Storyboard};
use looptake_providers::ChatProvider;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{clipped, complete, roster};
use crate::brief::library;
use crate::error::AgentError;
use crate::prompt::{Prompt, integer, list, object, text};

/// The most video models the Director chooses between.
const MAX_VIDEO_MODELS: usize = 4;

/// What the shot prompt reads.
#[derive(Debug, Clone, Copy)]
pub struct ShotPrompt<'a> {
    pub production: &'a Production,
    /// What the person asked to change.
    pub notes: Option<&'a str>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireBoard {
    shots: Vec<WireShot>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireShot {
    scene: i64,
    description: String,
    camera: String,
    seconds: i64,
    cast: Vec<String>,
    lines: Vec<i64>,
    frame_prompt: String,
    video_prompt: String,
    video_model: String,
}

/// The video models a shot may use: the production's own first, then featured models that start
/// from a frame, cheapest first.
#[must_use]
pub fn video_models(production: &Production) -> Vec<&'static str> {
    let default = production.settings.models.video.as_str();
    let mut models: Vec<&'static looptake_core::CatalogModel> = Catalog::get()
        .of_kind(ModelKind::Video)
        .filter(|model| model.featured && model.accepts("first_frame") && model.id != default)
        .collect();
    models.sort_by(|a, b| {
        let price = |model: &looptake_core::CatalogModel| model.rate(model.default_tier(), false);
        price(a).total_cmp(&price(b)).then_with(|| a.id.cmp(&b.id))
    });
    Catalog::get()
        .model(default)
        .map(|model| model.id.as_str())
        .into_iter()
        .chain(models.into_iter().map(|model| model.id.as_str()))
        .take(MAX_VIDEO_MODELS)
        .collect()
}

impl Prompt for ShotPrompt<'_> {
    type Output = WireBoard;
    const TASK: ChatTask = ChatTask::LabPlanning;
    const SCHEMA_NAME: &'static str = "production_storyboard_v1";

    fn schema(&self) -> Value {
        let (low, high) = self
            .production
            .template()
            .map_or((1, 15), |t| (t.shot_seconds.min, t.shot_seconds.max));
        let moves: Vec<&str> = std::iter::once("")
            .chain(library().moves.iter().map(|camera| camera.id.as_str()))
            .collect();
        let shot = object(vec![
            ("scene", integer("The scene's number.", 1, 24)),
            ("description", text("What we see, in one sentence.")),
            ("camera", json!({"type": "string", "enum": moves})),
            (
                "seconds",
                integer("How long it lasts.", i64::from(low), i64::from(high)),
            ),
            (
                "cast",
                list("Cast names in frame.", text("A cast name."), 0, 6),
            ),
            (
                "lines",
                list(
                    "Line numbers said over it.",
                    integer("A line number.", 1, 400),
                    0,
                    12,
                ),
            ),
            (
                "framePrompt",
                text("The first frame, as one still picture."),
            ),
            ("videoPrompt", text("What moves, from that frame.")),
            (
                "videoModel",
                json!({"type": "string", "enum": video_models(self.production)}),
            ),
        ]);
        object(vec![(
            "shots",
            list("The shots, in order.", shot, 1, MAX_SHOTS),
        )])
    }

    fn system(&self) -> String {
        include_str!("shots.md").to_owned()
    }

    fn user(&self) -> String {
        let production = self.production;
        let mut out = String::new();
        if let Ok(template) = production.template() {
            let _ = writeln!(
                out,
                "FORM: {}. {}\nSHOT LENGTH: {} to {} seconds",
                template.name,
                template.direction,
                template.shot_seconds.min,
                template.shot_seconds.max
            );
        }
        let _ = writeln!(
            out,
            "TARGET LENGTH: {} seconds\nFRAME: {}",
            production.settings.seconds,
            production.settings.aspect.as_str()
        );
        if let Some(look) = &production.settings.look {
            let _ = writeln!(out, "LOOK: {look}");
        }
        out.push_str("\nCAST:\n");
        out.push_str(&roster(&production.cast));
        if let Some(script) = &production.script {
            out.push_str("\nSCRIPT:\n");
            let mut number = 0;
            for (index, scene) in script.scenes.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "Scene {}. {} {}",
                    index + 1,
                    scene.heading,
                    scene.summary
                );
                for beat in &scene.beats {
                    let _ = writeln!(out, "  - {beat}");
                }
                for line in &scene.lines {
                    number += 1;
                    let speaker = line
                        .speaker
                        .and_then(|id| {
                            looptake_core::production::cast::member(&production.cast, id)
                        })
                        .map_or(super::script::NARRATOR, |member| member.name.as_str());
                    let _ = writeln!(out, "  L{number} {speaker}: {}", line.text);
                }
            }
        }
        out.push_str("\nCAMERA MOVES:\n");
        for camera in &library().moves {
            let _ = writeln!(out, "{}: {}", camera.id, camera.summary);
        }
        out.push_str("\nVIDEO MODELS (the first is the default):\n");
        for id in video_models(production) {
            if let Some(model) = Catalog::get().model(id) {
                let _ = writeln!(
                    out,
                    "{id}: {}, about ${:.2} a second",
                    model.best_for.as_deref().unwrap_or(&model.name),
                    model.rate(model.default_tier(), false)
                );
            }
        }
        if let Some(notes) = self.notes {
            if let Some(board) = &production.storyboard {
                out.push_str("\nPREVIOUS SHOTS:\n");
                for (index, shot) in board.shots.iter().enumerate() {
                    let _ = writeln!(
                        out,
                        "{}. {} ({} s)",
                        index + 1,
                        shot.description,
                        shot.seconds
                    );
                }
            }
            let _ = writeln!(out, "\nNOTES:\n{}", clipped(notes, 2_000));
        }
        out
    }
}

fn clean(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl WireBoard {
    /// The storyboard with fresh ids, its continuity text added, every line on one shot, and
    /// every value inside its bounds.
    #[must_use]
    pub fn into_storyboard(self, production: &Production, mint: &dyn Fn() -> Uuid) -> Storyboard {
        let Some(script) = &production.script else {
            return Storyboard::default();
        };
        let (low, high) = production
            .template()
            .map_or((1, 15), |t| (t.shot_seconds.min, t.shot_seconds.max));
        let line_ids: Vec<Uuid> = script.lines().map(|(_, line)| line.id).collect();
        let offered = video_models(production);
        let mut used = BTreeSet::new();
        let mut shots: Vec<Shot> = Vec::new();
        for wire in self.shots.into_iter().take(MAX_SHOTS) {
            let Some(scene) = usize::try_from(wire.scene - 1)
                .ok()
                .and_then(|index| script.scenes.get(index))
            else {
                continue;
            };
            let in_frame: Vec<&CastMember> = wire
                .cast
                .iter()
                .filter_map(|name| {
                    production
                        .cast
                        .iter()
                        .find(|member| member.name.eq_ignore_ascii_case(name.trim()))
                })
                .collect();
            let lines: Vec<Uuid> = wire
                .lines
                .iter()
                .filter_map(|number| {
                    usize::try_from(number - 1)
                        .ok()
                        .and_then(|i| line_ids.get(i))
                })
                .filter(|id| scene.lines.iter().any(|line| line.id == **id))
                .filter(|id| used.insert(**id))
                .copied()
                .collect();
            let mut frame = clean(&wire.frame_prompt);
            let _ = write!(frame, "\nSetting: {}", scene.heading);
            for member in &in_frame {
                if !member.description.is_empty() {
                    let _ = write!(frame, "\n{}: {}", member.name, member.description);
                }
            }
            let move_id = Some(wire.camera.trim())
                .filter(|id| library().camera_move(id).is_some())
                .map(str::to_owned)
                .or_else(|| production.settings.camera.clone());
            let mut video = clean(&wire.video_prompt);
            if let Some(found) = move_id.as_deref().and_then(|id| library().camera_move(id)) {
                let _ = write!(video, "\nCamera: {}", found.prompt);
            }
            let description = clean(&wire.description);
            if description.is_empty() || frame.trim().is_empty() || video.trim().is_empty() {
                continue;
            }
            shots.push(Shot {
                id: mint(),
                scene: scene.id,
                description: description.chars().take(MAX_PROMPT_CHARS).collect(),
                camera: move_id,
                seconds: u32::try_from(wire.seconds)
                    .unwrap_or(low)
                    .clamp(low.max(1), high.min(15)),
                cast: in_frame.iter().map(|member| member.element).collect(),
                lines,
                frame_prompt: frame.chars().take(MAX_PROMPT_CHARS).collect(),
                video_prompt: video.chars().take(MAX_PROMPT_CHARS).collect(),
                image_model: production.settings.models.image.clone(),
                video_model: offered
                    .iter()
                    .find(|id| **id == wire.video_model.trim())
                    .map_or_else(
                        || production.settings.models.video.clone(),
                        |id| (*id).to_owned(),
                    ),
                frame: None,
                take: None,
            });
        }
        // A line no shot took plays over the last shot of its scene.
        for (scene, line) in script.lines() {
            if used.contains(&line.id) {
                continue;
            }
            if let Some(shot) = shots.iter_mut().rev().find(|shot| shot.scene == scene.id) {
                shot.lines.push(line.id);
            }
        }
        Storyboard { shots }
    }
}

/// Plan the shots.
///
/// # Errors
///
/// [`AgentError::Provider`] from the model, and [`AgentError::Schema`] when the reply does not
/// make a storyboard that checks.
pub async fn plan_shots(
    chat: &dyn ChatProvider,
    prompt: &ShotPrompt<'_>,
    mint: &dyn Fn() -> Uuid,
) -> Result<Storyboard, AgentError> {
    let script = prompt
        .production
        .script
        .as_ref()
        .ok_or(AgentError::Schema {
            task: ChatTask::LabPlanning.as_str(),
            detail: "there is no script to break into shots".to_owned(),
        })?;
    let wire = complete(chat, prompt, 12_000).await?;
    let board = wire.into_storyboard(prompt.production, mint);
    board.check(script).map_err(|error| AgentError::Schema {
        task: ChatTask::LabPlanning.as_str(),
        detail: error.to_string(),
    })?;
    Ok(board)
}
