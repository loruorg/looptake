//! The storyboard: the shots of each scene, with the prompts and models that make them.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::script::Script;

/// The most shots a production has.
pub const MAX_SHOTS: usize = 60;

/// The shortest and longest shot, in seconds.
pub const SHOT_SECONDS: std::ops::RangeInclusive<u32> = 1..=15;

/// The longest description or prompt, in characters.
pub const MAX_PROMPT_CHARS: usize = 2_000;

/// The shots, in the order they play.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storyboard {
    pub shots: Vec<Shot>,
}

/// One shot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    pub id: Uuid,
    /// The scene it belongs to.
    pub scene: Uuid,
    /// What we see, in a sentence.
    pub description: String,
    /// A camera move id from the presets library, such as `push-in`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// Planned length.
    pub seconds: u32,
    /// The Elements in frame. Their reference pictures go with every take.
    #[serde(default)]
    pub cast: Vec<Uuid>,
    /// The lines said over it, in order.
    #[serde(default)]
    pub lines: Vec<Uuid>,
    /// The first frame's prompt.
    pub frame_prompt: String,
    /// The video's prompt: the motion from the first frame.
    pub video_prompt: String,
    pub image_model: String,
    pub video_model: String,
    /// The chosen first frame take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Uuid>,
    /// The chosen video take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Uuid>,
}

/// Why a storyboard cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoryboardError {
    #[error("A storyboard has 1 to 60 shots.")]
    Shots,
    #[error("Shot {0} is in a scene the script does not have.")]
    Scene(usize),
    #[error("Shot {0} is shorter than 1 or longer than 15 seconds.")]
    Seconds(usize),
    #[error(
        "Shot {0} needs a description, a frame prompt and a video prompt, each under 2,000 characters."
    )]
    Prompt(usize),
    #[error("Shot {0} names a line the script does not have.")]
    Line(usize),
    #[error("Two shots have the same id.")]
    Duplicate,
}

impl Storyboard {
    /// Check the shots against their limits and the script.
    ///
    /// # Errors
    ///
    /// [`StoryboardError`] naming the first shot that is wrong.
    pub fn check(&self, script: &Script) -> Result<(), StoryboardError> {
        if self.shots.is_empty() || self.shots.len() > MAX_SHOTS {
            return Err(StoryboardError::Shots);
        }
        let mut ids = std::collections::BTreeSet::new();
        for (index, shot) in self.shots.iter().enumerate() {
            let number = index + 1;
            if !ids.insert(shot.id) {
                return Err(StoryboardError::Duplicate);
            }
            if !script.scenes.iter().any(|scene| scene.id == shot.scene) {
                return Err(StoryboardError::Scene(number));
            }
            if !SHOT_SECONDS.contains(&shot.seconds) {
                return Err(StoryboardError::Seconds(number));
            }
            let texts = [&shot.description, &shot.frame_prompt, &shot.video_prompt];
            if texts
                .iter()
                .any(|text| text.trim().is_empty() || text.chars().count() > MAX_PROMPT_CHARS)
            {
                return Err(StoryboardError::Prompt(number));
            }
            if shot.lines.iter().any(|line| script.line(*line).is_none()) {
                return Err(StoryboardError::Line(number));
            }
        }
        Ok(())
    }

    /// One shot by id.
    #[must_use]
    pub fn shot(&self, id: Uuid) -> Option<&Shot> {
        self.shots.iter().find(|shot| shot.id == id)
    }

    pub(crate) fn shot_mut(&mut self, id: Uuid) -> Option<&mut Shot> {
        self.shots.iter_mut().find(|shot| shot.id == id)
    }

    /// Planned seconds, all shots.
    #[must_use]
    pub fn seconds(&self) -> u32 {
        self.shots.iter().map(|shot| shot.seconds).sum()
    }
}
