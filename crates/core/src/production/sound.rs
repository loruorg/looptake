//! Sound: a voice take per line, the music bed, and sound effect cues on shots.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The voice the narrator speaks in when the cast names none: the key in [`Sound::voices`].
pub const NARRATOR: &str = "narrator";

/// The most sound effect cues.
pub const MAX_SFX: usize = 60;

/// What the production sounds like.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    /// The speech model every line is said on.
    pub voice_model: String,
    /// The voice of each speaker: an Element id, or [`NARRATOR`], to a voice of the model.
    #[serde(default)]
    pub voices: BTreeMap<String, String>,
    /// The chosen voice take of each line.
    #[serde(default)]
    pub lines: BTreeMap<Uuid, Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<Music>,
    #[serde(default)]
    pub sfx: Vec<SfxCue>,
}

/// The music bed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Music {
    pub model: String,
    pub prompt: String,
    /// The chosen track take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Uuid>,
}

/// One sound effect from the house kit, on a shot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SfxCue {
    pub shot: Uuid,
    /// A cue of the renderer's kit, such as `whoosh`.
    pub cue: String,
    /// From the start of the shot.
    #[serde(default)]
    pub offset_ms: u32,
}

impl Sound {
    /// The voice a speaker speaks in: theirs, else the narrator's.
    #[must_use]
    pub fn voice_of(&self, speaker: Option<Uuid>) -> Option<&str> {
        speaker
            .and_then(|id| self.voices.get(&id.to_string()))
            .or_else(|| self.voices.get(NARRATOR))
            .map(String::as_str)
    }
}
