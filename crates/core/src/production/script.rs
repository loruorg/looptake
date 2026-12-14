//! The script: scenes, their beats, and the lines said in them.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::cast::CastMember;

/// The most scenes a script has.
pub const MAX_SCENES: usize = 24;

/// The most lines one scene has.
pub const MAX_LINES: usize = 40;

/// The most beats one scene has.
pub const MAX_BEATS: usize = 12;

/// The longest line, in characters.
pub const MAX_LINE_CHARS: usize = 400;

/// The longest heading, summary, beat or direction, in characters.
pub const MAX_TEXT_CHARS: usize = 600;

/// What the whole script is about, and its scenes in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    /// One sentence: what happens.
    pub logline: String,
    pub scenes: Vec<Scene>,
}

/// One scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub id: Uuid,
    /// Where and when: "Night. A 24-hour laundromat."
    pub heading: String,
    /// What happens in it.
    pub summary: String,
    /// The moments of the scene, in order.
    #[serde(default)]
    pub beats: Vec<String>,
    #[serde(default)]
    pub lines: Vec<Line>,
}

/// One thing said: dialogue from a cast member, or voice-over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: Uuid,
    /// The Element who says it. `None` is the narrator: voice-over.
    #[serde(default)]
    pub speaker: Option<Uuid>,
    pub text: String,
    /// How it is said: "whispers", "angry".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
}

/// Why a script cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    #[error("A script has 1 to 24 scenes.")]
    Scenes,
    #[error("Scene {0} has more than 40 lines or 12 beats.")]
    TooLong(usize),
    #[error("Scene {0} needs a heading.")]
    Heading(usize),
    #[error("Scene {scene}, line {line} is empty or longer than 400 characters.")]
    Line { scene: usize, line: usize },
    #[error("Scene {scene}, line {line} names a speaker who is not in the cast.")]
    Speaker { scene: usize, line: usize },
    #[error("Scene {0} has a text longer than 600 characters.")]
    Text(usize),
    #[error("Two scenes or lines have the same id.")]
    Duplicate,
    #[error("The logline is empty or longer than 600 characters.")]
    Logline,
}

fn bounded(text: &str, most: usize) -> bool {
    text.chars().count() <= most
}

impl Script {
    /// Check the script against its limits and the cast.
    ///
    /// # Errors
    ///
    /// [`ScriptError`] naming the first scene or line that is wrong.
    pub fn check(&self, cast: &[CastMember]) -> Result<(), ScriptError> {
        if self.logline.trim().is_empty() || !bounded(&self.logline, MAX_TEXT_CHARS) {
            return Err(ScriptError::Logline);
        }
        if self.scenes.is_empty() || self.scenes.len() > MAX_SCENES {
            return Err(ScriptError::Scenes);
        }
        let mut ids = std::collections::BTreeSet::new();
        for (index, scene) in self.scenes.iter().enumerate() {
            let number = index + 1;
            if !ids.insert(scene.id) {
                return Err(ScriptError::Duplicate);
            }
            if scene.lines.len() > MAX_LINES || scene.beats.len() > MAX_BEATS {
                return Err(ScriptError::TooLong(number));
            }
            if scene.heading.trim().is_empty() {
                return Err(ScriptError::Heading(number));
            }
            let texts = [&scene.heading, &scene.summary]
                .into_iter()
                .chain(scene.beats.iter());
            if texts.into_iter().any(|text| !bounded(text, MAX_TEXT_CHARS)) {
                return Err(ScriptError::Text(number));
            }
            for (at, line) in scene.lines.iter().enumerate() {
                let place = (number, at + 1);
                if !ids.insert(line.id) {
                    return Err(ScriptError::Duplicate);
                }
                if line.text.trim().is_empty() || !bounded(&line.text, MAX_LINE_CHARS) {
                    return Err(ScriptError::Line {
                        scene: place.0,
                        line: place.1,
                    });
                }
                if line
                    .direction
                    .as_deref()
                    .is_some_and(|text| !bounded(text, MAX_TEXT_CHARS))
                {
                    return Err(ScriptError::Text(number));
                }
                if let Some(speaker) = line.speaker
                    && !cast.iter().any(|member| member.element == speaker)
                {
                    return Err(ScriptError::Speaker {
                        scene: place.0,
                        line: place.1,
                    });
                }
            }
        }
        Ok(())
    }

    /// Every line, in order, with its scene.
    pub fn lines(&self) -> impl Iterator<Item = (&Scene, &Line)> {
        self.scenes
            .iter()
            .flat_map(|scene| scene.lines.iter().map(move |line| (scene, line)))
    }

    /// One line by id.
    #[must_use]
    pub fn line(&self, id: Uuid) -> Option<&Line> {
        self.lines()
            .map(|(_, line)| line)
            .find(|line| line.id == id)
    }

    /// Words said, for a length estimate.
    #[must_use]
    pub fn words(&self) -> usize {
        self.lines()
            .map(|(_, line)| line.text.split_whitespace().count())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::production::cast::ElementKind;

    fn member(id: u128) -> CastMember {
        CastMember {
            element: Uuid::from_u128(id),
            kind: ElementKind::Character,
            name: "Mira".to_owned(),
            description: "A night-shift nurse.".to_owned(),
            image_url: None,
            voice: None,
            sheet: None,
        }
    }

    fn script() -> Script {
        Script {
            logline: "A nurse finds a note in a dryer.".to_owned(),
            scenes: vec![Scene {
                id: Uuid::from_u128(1),
                heading: "Night. A laundromat.".to_owned(),
                summary: "Mira waits for her laundry.".to_owned(),
                beats: vec!["The dryer stops.".to_owned()],
                lines: vec![
                    Line {
                        id: Uuid::from_u128(2),
                        speaker: Some(Uuid::from_u128(9)),
                        text: "Whose is this?".to_owned(),
                        direction: None,
                    },
                    Line {
                        id: Uuid::from_u128(3),
                        speaker: None,
                        text: "She never found out.".to_owned(),
                        direction: Some("quiet".to_owned()),
                    },
                ],
            }],
        }
    }

    #[test]
    fn a_script_checks_its_speakers_against_the_cast() {
        assert_eq!(script().check(&[member(9)]), Ok(()));
        assert_eq!(
            script().check(&[member(8)]),
            Err(ScriptError::Speaker { scene: 1, line: 1 })
        );
        let mut empty = script();
        empty.scenes[0].lines[1].text = "  ".to_owned();
        assert_eq!(
            empty.check(&[member(9)]),
            Err(ScriptError::Line { scene: 1, line: 2 })
        );
        let mut twice = script();
        twice.scenes[0].lines[1].id = Uuid::from_u128(2);
        assert_eq!(twice.check(&[member(9)]), Err(ScriptError::Duplicate));
        assert_eq!(script().words(), 7);
    }
}
