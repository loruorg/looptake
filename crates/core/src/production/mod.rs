//! Productions: one multi-scene video, from an idea to a posted render.
//!
//! A production moves through the ten [`stage::Stage`]s. The Director (the agent) writes the
//! script and the storyboard; paid stages start [`take::Take`]s, Lab runs priced from the catalog
//! and billed like any run; the edit is a [`edit::Timeline`] built from the chosen takes; the
//! render is checked by the quality gate ([`qa`]). A production may be an episode of a series,
//! whose [`series::Bible`] the Director reads.
//!
//! Everything here is pure: the worker and the API load a [`Production`], change it with these
//! functions, and save it.

pub mod assemble;
pub mod cast;
pub mod edit;
pub mod plan;
pub mod qa;
pub mod script;
pub mod series;
pub mod sound;
pub mod stage;
pub mod storyboard;
pub mod take;
pub mod template;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::WorkspaceId;

pub use stage::{Gate, ProductionStatus, Stage, StageError, Stages, Status};

/// The longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;

/// The longest idea, in characters.
pub const MAX_IDEA_CHARS: usize = 4_000;

/// The longest script a brief carries, in characters.
pub const MAX_SCRIPT_CHARS: usize = 40_000;

/// The shortest and longest production, in seconds.
pub const SECONDS: std::ops::RangeInclusive<u32> = 5..=600;

/// The frame shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aspect {
    #[default]
    #[serde(rename = "9:16")]
    R9x16,
    #[serde(rename = "16:9")]
    R16x9,
    #[serde(rename = "1:1")]
    R1x1,
    #[serde(rename = "4:5")]
    R4x5,
}

impl Aspect {
    pub const ALL: [Self; 4] = [Self::R9x16, Self::R16x9, Self::R1x1, Self::R4x5];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::R9x16 => "9:16",
            Self::R16x9 => "16:9",
            Self::R1x1 => "1:1",
            Self::R4x5 => "4:5",
        }
    }
}

impl std::str::FromStr for Aspect {
    type Err = ProductionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|aspect| aspect.as_str() == value)
            .ok_or(ProductionError::Aspect)
    }
}

/// What the production starts from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    /// The idea, in the customer's words.
    pub idea: String,
    /// A script to shoot as it is, from a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// A video to remake: its link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_url: Option<String>,
    /// What the Director read from the reference video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<ReferenceRead>,
}

/// A reference video, read: what it says and how it is cut.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceRead {
    pub transcript: String,
    /// Each shot's length, in order.
    #[serde(default)]
    pub shot_ms: Vec<u32>,
    /// The first line or picture, and why it holds.
    #[serde(default)]
    pub hook: String,
    #[serde(default)]
    pub pacing: String,
}

/// How the production is made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub aspect: Aspect,
    /// The length to aim for.
    pub seconds: u32,
    /// The language of the dialogue and voice-over, as a BCP 47 tag.
    pub language: String,
    /// Look text added to every picture and video prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// The camera move used when a shot names none, by preset id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    pub captions: bool,
    pub music: bool,
    /// Draft tiers: cheaper takes for a first pass.
    pub draft: bool,
    pub models: template::Models,
}

/// The rendered files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub video_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_url: Option<String>,
    pub duration_ms: u32,
    /// The render's cache key: the same timeline renders the same file.
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub srt_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vtt_url: Option<String>,
    /// Each audio track on its own: `voice`, `music`, `sfx`.
    #[serde(default)]
    pub stems: Vec<Stem>,
}

/// One audio stem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stem {
    pub track: String,
    pub url: String,
}

/// Why a production cannot be made or changed as asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProductionError {
    #[error("The title is empty or longer than 120 characters.")]
    Title,
    #[error(
        "The idea is empty or longer than 4,000 characters, or the script is longer than 40,000."
    )]
    Idea,
    #[error("`template` is not a production template. GET /productions/templates lists them.")]
    Template,
    #[error("`aspect` is 9:16, 16:9, 1:1 or 4:5.")]
    Aspect,
    #[error("`seconds` is 5 to 600.")]
    Seconds,
    #[error("A production has at most 12 cast members.")]
    Cast,
    #[error(transparent)]
    Stage(#[from] StageError),
    #[error(transparent)]
    Script(#[from] script::ScriptError),
    #[error(transparent)]
    Storyboard(#[from] storyboard::StoryboardError),
    #[error(transparent)]
    Timeline(#[from] edit::TimelineError),
    #[error(transparent)]
    Take(#[from] take::TakeError),
    #[error("There is no {0} yet.")]
    Missing(&'static str),
    #[error("No shot, line or take has that id.")]
    UnknownId,
    #[error("That take has not succeeded, so it cannot be picked.")]
    NotReady,
    #[error("Shot {0} has no take to cut.")]
    NoTake(usize),
}

/// What a new production is made from, already read from the request.
#[derive(Debug, Clone, PartialEq)]
pub struct NewProduction {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub series_id: Option<Uuid>,
    pub episode: Option<u32>,
    pub title: String,
    pub template: &'static template::Template,
    pub brief: Brief,
    pub aspect: Option<Aspect>,
    pub seconds: Option<u32>,
    pub language: String,
    pub look: Option<String>,
    pub camera: Option<String>,
    pub draft: bool,
    /// Element ids to cast.
    pub cast: Vec<Uuid>,
    /// Gates that differ from the template's.
    pub gates: Vec<(Stage, Gate)>,
}

/// One production.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Production {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    #[serde(default)]
    pub series_id: Option<Uuid>,
    #[serde(default)]
    pub episode: Option<u32>,
    pub title: String,
    /// The template id.
    pub template: String,
    pub brief: Brief,
    pub settings: Settings,
    pub stages: Stages,
    /// The Element ids asked for.
    #[serde(default)]
    pub cast_ids: Vec<Uuid>,
    /// The cast as the cast stage read it.
    #[serde(default)]
    pub cast: Vec<cast::CastMember>,
    #[serde(default)]
    pub script: Option<script::Script>,
    #[serde(default)]
    pub storyboard: Option<storyboard::Storyboard>,
    #[serde(default)]
    pub sound: Option<sound::Sound>,
    #[serde(default)]
    pub timeline: Option<edit::Timeline>,
    #[serde(default)]
    pub output: Option<Output>,
    #[serde(default)]
    pub review: Option<qa::Report>,
    #[serde(default)]
    pub post_id: Option<Uuid>,
    #[serde(default)]
    pub takes: Vec<take::Take>,
    /// Bumped by every save, so two writers cannot overwrite each other.
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Production {
    /// A new production at `now`: the brief done, every other stage waiting, nothing queued.
    ///
    /// # Errors
    ///
    /// [`ProductionError`] for a title, idea, length or cast out of bounds.
    pub fn new(new: NewProduction, now: DateTime<Utc>) -> Result<Self, ProductionError> {
        let title = new.title.trim().to_owned();
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            return Err(ProductionError::Title);
        }
        let idea_len = new.brief.idea.trim().chars().count();
        let script_len = new.brief.script.as_deref().map_or(0, |s| s.chars().count());
        if (idea_len == 0 && script_len == 0)
            || idea_len > MAX_IDEA_CHARS
            || script_len > MAX_SCRIPT_CHARS
        {
            return Err(ProductionError::Idea);
        }
        let template = new.template;
        let seconds = new.seconds.unwrap_or(template.seconds.default);
        if !SECONDS.contains(&seconds) {
            return Err(ProductionError::Seconds);
        }
        if new.cast.len() > cast::MAX_CAST {
            return Err(ProductionError::Cast);
        }
        let mut stages = Stages::new(|stage| template.gate(stage));
        for (stage, gate) in new.gates {
            stages.set_gate(stage, gate);
        }
        Ok(Self {
            id: new.id,
            workspace_id: new.workspace_id,
            series_id: new.series_id,
            episode: new.episode,
            title,
            template: template.id.clone(),
            brief: new.brief,
            settings: Settings {
                aspect: new.aspect.unwrap_or(template.aspect),
                seconds,
                language: new.language,
                look: new.look.filter(|look| !look.trim().is_empty()),
                camera: new.camera.filter(|camera| !camera.trim().is_empty()),
                captions: template.captions.enabled,
                music: template.music.enabled,
                draft: new.draft,
                models: template.models.clone(),
            },
            stages,
            cast_ids: new.cast,
            cast: Vec::new(),
            script: None,
            storyboard: None,
            sound: None,
            timeline: None,
            output: None,
            review: None,
            post_id: None,
            takes: Vec::new(),
            revision: 0,
            created_at: now,
            updated_at: now,
        })
    }

    /// The template it was made from.
    ///
    /// # Errors
    ///
    /// [`ProductionError::Template`] when that template is no longer shipped.
    pub fn template(&self) -> Result<&'static template::Template, ProductionError> {
        template::get(&self.template).ok_or(ProductionError::Template)
    }

    /// Where the production is.
    #[must_use]
    pub fn status(&self) -> ProductionStatus {
        self.stages.status()
    }

    /// One take by id.
    #[must_use]
    pub fn take(&self, id: Uuid) -> Option<&take::Take> {
        self.takes.iter().find(|take| take.id == id)
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub(crate) fn production() -> Production {
        let template = template::get("micro-drama").expect("template");
        Production::new(
            NewProduction {
                id: Uuid::from_u128(0x501),
                workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(0x77)),
                series_id: None,
                episode: None,
                title: "The note in the dryer".to_owned(),
                template,
                brief: Brief {
                    idea: "A nurse finds a note in a dryer at 3 a.m.".to_owned(),
                    ..Brief::default()
                },
                aspect: None,
                seconds: Some(30),
                language: "en".to_owned(),
                look: Some("Fluorescent night light, green tint.".to_owned()),
                camera: None,
                draft: true,
                cast: vec![Uuid::from_u128(9)],
                gates: vec![(Stage::Storyboard, Gate::Auto)],
            },
            DateTime::<Utc>::UNIX_EPOCH,
        )
        .expect("a production")
    }
}
