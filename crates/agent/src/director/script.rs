//! The script stage: scenes, beats and lines from the brief, the cast and the series bible.

use std::fmt::Write as _;

use looptake_core::ChatTask;
use looptake_core::production::Production;
use looptake_core::production::cast::{CastMember, ElementKind, MAX_CAST};
use looptake_core::production::script::{
    Line, MAX_BEATS, MAX_LINE_CHARS, MAX_LINES, MAX_SCENES, MAX_TEXT_CHARS, Scene, Script,
};
use looptake_core::production::series::Bible;
use looptake_providers::ChatProvider;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{clipped, complete, roster};
use crate::error::AgentError;
use crate::prompt::{Prompt, list, object, text};

/// The speaker name of voice-over.
pub const NARRATOR: &str = "Narrator";

/// What the script prompt reads.
#[derive(Debug, Clone, Copy)]
pub struct ScriptPrompt<'a> {
    pub production: &'a Production,
    pub cast: &'a [CastMember],
    pub bible: Option<&'a Bible>,
    /// What the person asked to change.
    pub notes: Option<&'a str>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireScript {
    logline: String,
    scenes: Vec<WireScene>,
    new_cast: Vec<WireMember>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireScene {
    heading: String,
    summary: String,
    beats: Vec<String>,
    lines: Vec<WireLine>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLine {
    speaker: String,
    text: String,
    direction: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMember {
    name: String,
    kind: String,
    description: String,
}

impl Prompt for ScriptPrompt<'_> {
    type Output = WireScript;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "production_script_v1";

    fn schema(&self) -> Value {
        let line = object(vec![
            (
                "speaker",
                text("A cast name, a name from newCast, or Narrator."),
            ),
            ("text", text("What is said.")),
            (
                "direction",
                text("How it is said, in one or two words, or empty."),
            ),
        ]);
        let scene = object(vec![
            ("heading", text("Where and when, in a few words.")),
            ("summary", text("What happens, in one sentence.")),
            (
                "beats",
                list("The moments, in order.", text("One beat."), 1, MAX_BEATS),
            ),
            ("lines", list("What is said, in order.", line, 0, MAX_LINES)),
        ]);
        let member = object(vec![
            ("name", text("A short name.")),
            (
                "kind",
                json!({"type": "string", "enum": ["character", "location", "prop", "product"]}),
            ),
            (
                "description",
                text("How it looks, so every shot draws it the same."),
            ),
        ]);
        object(vec![
            ("logline", text("What happens, in one sentence.")),
            (
                "scenes",
                list("The scenes, in order.", scene, 1, MAX_SCENES),
            ),
            (
                "newCast",
                list("People or things the cast lacks.", member, 0, 6),
            ),
        ])
    }

    fn system(&self) -> String {
        include_str!("script.md").to_owned()
    }

    fn user(&self) -> String {
        let production = self.production;
        let mut out = String::new();
        if let Ok(template) = production.template() {
            let _ = writeln!(out, "FORM: {}. {}", template.name, template.direction);
            if template.voice_over {
                out.push_str("Told by a narrator.\n");
            }
        }
        let _ = writeln!(
            out,
            "TITLE: {}\nLENGTH: about {} seconds\nLANGUAGE: {}",
            production.title, production.settings.seconds, production.settings.language
        );
        let _ = writeln!(out, "\nIDEA:\n{}", production.brief.idea.trim());
        if let Some(script) = &production.brief.script {
            let _ = writeln!(out, "\nSCRIPT TO KEEP:\n{}", clipped(script, 20_000));
        }
        if let Some(reference) = &production.brief.reference {
            let _ = writeln!(
                out,
                "\nREMAKE THIS VIDEO'S SHAPE, NOT ITS WORDS.\nHook: {}\nPacing: {}\nShots: {} \
                 cuts\nWhat it says: {}",
                reference.hook,
                reference.pacing,
                reference.shot_ms.len(),
                clipped(&reference.transcript, 3_000)
            );
        }
        out.push_str("\nCAST:\n");
        out.push_str(&roster(self.cast));
        if let Some(bible) = self.bible {
            let _ = writeln!(out, "\nSERIES BIBLE:\nPremise: {}", bible.premise);
            if !bible.tone.is_empty() {
                let _ = writeln!(out, "Tone: {}", bible.tone);
            }
            for joke in &bible.running_jokes {
                let _ = writeln!(out, "Running joke: {joke}");
            }
            for rule in &bible.rules {
                let _ = writeln!(out, "Rule: {rule}");
            }
            for episode in &bible.episodes {
                let _ = writeln!(
                    out,
                    "Episode {} ({}): {}",
                    episode.number, episode.title, episode.summary
                );
            }
        }
        if let (Some(notes), Some(previous)) = (self.notes, &production.script) {
            let _ = writeln!(
                out,
                "\nPREVIOUS SCRIPT:\n{}\nNOTES:\n{}",
                print(previous, self.cast),
                notes.trim()
            );
        } else if let Some(notes) = self.notes {
            let _ = writeln!(out, "\nNOTES:\n{}", notes.trim());
        }
        out
    }
}

/// A script as plain text, for a revision prompt.
#[must_use]
pub fn print(script: &Script, cast: &[CastMember]) -> String {
    let mut out = format!("{}\n", script.logline);
    for (index, scene) in script.scenes.iter().enumerate() {
        let _ = writeln!(out, "Scene {}. {}", index + 1, scene.heading);
        for line in &scene.lines {
            let speaker = line
                .speaker
                .and_then(|id| looptake_core::production::cast::member(cast, id))
                .map_or(NARRATOR, |member| member.name.as_str());
            let _ = writeln!(out, "  {speaker}: {}", line.text);
        }
    }
    out
}

/// A script and the cast members it asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Drafted {
    pub script: Script,
    /// People and things the cast lacked, with fresh ids. The cast stage adds them to the library.
    pub new_cast: Vec<CastMember>,
}

fn kind_of(kind: &str) -> ElementKind {
    match kind {
        "location" => ElementKind::Location,
        "prop" => ElementKind::Prop,
        "product" => ElementKind::Product,
        _ => ElementKind::Character,
    }
}

/// The prompt a new member's model sheet is drawn from: the element sheet of its kind.
fn sheet_of(kind: ElementKind, name: &str, description: &str) -> Option<String> {
    use looptake_core::element::ElementKind as Kind;
    let kind = match kind {
        ElementKind::Character => Kind::Character,
        ElementKind::Location => Kind::Location,
        ElementKind::Prop => Kind::Prop,
        ElementKind::Product => Kind::Product,
        ElementKind::Voice => Kind::Voice,
    };
    crate::elements::sheet_prompt(kind, name, description, None, 0)
}

fn bounded(value: &str, most: usize) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(most)
        .collect()
}

impl WireScript {
    /// The script with fresh ids, its speakers named by Element id. A speaker the cast and
    /// `newCast` both lack becomes a new character.
    #[must_use]
    pub fn into_drafted(self, cast: &[CastMember], mint: &dyn Fn() -> Uuid) -> Drafted {
        let mut new_cast: Vec<CastMember> = Vec::new();
        for member in self.new_cast {
            let name = bounded(&member.name, 60);
            let known = cast
                .iter()
                .chain(&new_cast)
                .any(|m| m.name.eq_ignore_ascii_case(&name));
            if name.is_empty() || known || cast.len() + new_cast.len() >= MAX_CAST {
                continue;
            }
            let kind = kind_of(&member.kind);
            let description = bounded(&member.description, 600);
            new_cast.push(CastMember {
                element: mint(),
                kind,
                sheet: sheet_of(kind, &name, &description),
                name,
                description,
                image_url: None,
                voice: None,
            });
        }
        let mut scenes = Vec::new();
        for scene in self.scenes.into_iter().take(MAX_SCENES) {
            let mut lines = Vec::new();
            for line in scene.lines.into_iter().take(MAX_LINES) {
                let said = bounded(&line.text, MAX_LINE_CHARS);
                if said.is_empty() {
                    continue;
                }
                let name = line.speaker.trim();
                let speaker = if name.is_empty() || name.eq_ignore_ascii_case(NARRATOR) {
                    None
                } else if let Some(member) = cast
                    .iter()
                    .chain(&new_cast)
                    .find(|member| member.name.eq_ignore_ascii_case(name))
                {
                    Some(member.element)
                } else if cast.len() + new_cast.len() < MAX_CAST {
                    let name = bounded(name, 60);
                    let member = CastMember {
                        element: mint(),
                        kind: ElementKind::Character,
                        sheet: sheet_of(ElementKind::Character, &name, ""),
                        name,
                        description: String::new(),
                        image_url: None,
                        voice: None,
                    };
                    let id = member.element;
                    new_cast.push(member);
                    Some(id)
                } else {
                    None
                };
                let direction = bounded(&line.direction, 60);
                lines.push(Line {
                    id: mint(),
                    speaker,
                    text: said,
                    direction: (!direction.is_empty()).then_some(direction),
                });
            }
            scenes.push(Scene {
                id: mint(),
                heading: bounded(&scene.heading, MAX_TEXT_CHARS),
                summary: bounded(&scene.summary, MAX_TEXT_CHARS),
                beats: scene
                    .beats
                    .iter()
                    .map(|beat| bounded(beat, MAX_TEXT_CHARS))
                    .filter(|beat| !beat.is_empty())
                    .take(MAX_BEATS)
                    .collect(),
                lines,
            });
        }
        scenes.retain(|scene| !scene.heading.is_empty());
        Drafted {
            script: Script {
                logline: bounded(&self.logline, MAX_TEXT_CHARS),
                scenes,
            },
            new_cast,
        }
    }
}

/// Write the script.
///
/// # Errors
///
/// [`AgentError::Provider`] from the model, and [`AgentError::Schema`] when the reply does not
/// make a script that checks.
pub async fn write_script(
    chat: &dyn ChatProvider,
    prompt: &ScriptPrompt<'_>,
    mint: &dyn Fn() -> Uuid,
) -> Result<Drafted, AgentError> {
    let wire = complete(chat, prompt, 6_000).await?;
    let drafted = wire.into_drafted(prompt.cast, mint);
    let everyone: Vec<CastMember> = prompt
        .cast
        .iter()
        .chain(&drafted.new_cast)
        .cloned()
        .collect();
    drafted
        .script
        .check(&everyone)
        .map_err(|error| AgentError::Schema {
            task: ChatTask::ScriptWriting.as_str(),
            detail: error.to_string(),
        })?;
    Ok(drafted)
}
