//! The Director: the agent that fills a production's stages.
//!
//! It writes the script from the brief, the cast and the series bible ([`script`]), and breaks the
//! script into shots with camera moves from the presets library, prompts that keep each cast
//! member and place the same from shot to shot, and a video model per shot ([`shots`]). The paid
//! stages run its prompts as Lab takes; see `looptake_core::production`.

pub mod reference;
pub mod review;
pub mod script;
pub mod shots;

use std::fmt::Write as _;

use looptake_core::production::cast::CastMember;
use looptake_providers::ChatProvider;

use crate::error::AgentError;
use crate::prompt::{Prompt, parse_reply};

pub use script::{Drafted, ScriptPrompt, write_script};
pub use shots::{ShotPrompt, plan_shots};

/// Run a prompt with room for a long reply: a script or a storyboard is longer than the task's
/// usual answer.
async fn complete<P: Prompt>(
    chat: &dyn ChatProvider,
    prompt: &P,
    max_output_tokens: u32,
) -> Result<P::Output, AgentError> {
    let mut request = prompt.request();
    request.max_output_tokens = request.max_output_tokens.max(max_output_tokens);
    let reply = chat.complete_json(&request).await?;
    parse_reply::<P>(&reply.value)
}

/// The cast as the prompts list it: one line each, with how they look.
fn roster(cast: &[CastMember]) -> String {
    if cast.is_empty() {
        return "(none yet)\n".to_owned();
    }
    let mut out = String::new();
    for member in cast {
        let _ = writeln!(
            out,
            "- {} ({}): {}",
            member.name,
            member.kind.as_str(),
            if member.description.is_empty() {
                "no description yet"
            } else {
                member.description.as_str()
            }
        );
    }
    out
}

/// At most `most` characters of `text`.
fn clipped(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use looptake_core::ChatTask;
    use looptake_core::WorkspaceId;
    use looptake_core::production::cast::ElementKind;
    use looptake_core::production::template;
    use looptake_core::production::{Brief, NewProduction, Production};
    use looptake_providers::FakeChatProvider;
    use pretty_assertions::assert_eq;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;

    fn mint() -> impl Fn() -> Uuid {
        let next = std::cell::Cell::new(0x100_u128);
        move || {
            next.set(next.get() + 1);
            Uuid::from_u128(next.get())
        }
    }

    fn mira() -> CastMember {
        CastMember {
            element: Uuid::from_u128(9),
            kind: ElementKind::Character,
            name: "Mira".to_owned(),
            description: "A nurse in her thirties, blue scrubs, yellow scarf.".to_owned(),
            image_url: Some("https://cdn/mira.png".to_owned()),
            voice: None,
            sheet: None,
        }
    }

    fn production() -> Production {
        let mut made = Production::new(
            NewProduction {
                id: Uuid::from_u128(1),
                workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(2)),
                series_id: None,
                episode: None,
                title: "The note in the dryer".to_owned(),
                template: template::get("micro-drama").expect("template"),
                brief: Brief {
                    idea: "A nurse finds a note in a dryer at 3 a.m.".to_owned(),
                    ..Brief::default()
                },
                aspect: None,
                seconds: Some(30),
                language: "en".to_owned(),
                look: None,
                camera: None,
                draft: true,
                cast: vec![Uuid::from_u128(9)],
                gates: Vec::new(),
            },
            DateTime::<Utc>::UNIX_EPOCH,
        )
        .expect("production");
        made.cast = vec![mira()];
        made
    }

    pub(crate) fn script_reply() -> serde_json::Value {
        json!({
            "logline": "A nurse finds a note meant for someone else.",
            "scenes": [
                {
                    "heading": "Night. A laundromat.",
                    "summary": "Mira finds a note in a dryer.",
                    "beats": ["The dryer stops.", "She reads the note."],
                    "lines": [
                        { "speaker": "Mira", "text": "Whose is this?", "direction": "whispers" },
                        { "speaker": "Owner", "text": "Put that back.", "direction": "" }
                    ]
                },
                {
                    "heading": "Night. The street outside.",
                    "summary": "She runs.",
                    "beats": ["She runs."],
                    "lines": [{ "speaker": "Narrator", "text": "She never found out.", "direction": "" }]
                }
            ],
            "newCast": [{ "name": "Owner", "kind": "character", "description": "An old man in a grey cardigan." }]
        })
    }

    #[tokio::test]
    async fn the_script_names_speakers_by_element_and_adds_who_the_cast_lacks() {
        let chat = FakeChatProvider::new();
        chat.push_json(ChatTask::ScriptWriting, script_reply());
        let made = production();
        let prompt = ScriptPrompt {
            production: &made,
            cast: &made.cast,
            bible: None,
            notes: None,
        };
        let drafted = write_script(&chat, &prompt, &mint())
            .await
            .expect("a script");
        assert_eq!(drafted.new_cast.len(), 1);
        assert_eq!(drafted.new_cast[0].name, "Owner");
        let lines: Vec<(Option<Uuid>, &str)> = drafted
            .script
            .lines()
            .map(|(_, line)| (line.speaker, line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            vec![
                (Some(Uuid::from_u128(9)), "Whose is this?"),
                (Some(drafted.new_cast[0].element), "Put that back."),
                (None, "She never found out."),
            ]
        );
        let user = prompt.user();
        assert!(user.contains("FORM: Micro-drama episode."));
        assert!(user.contains("- Mira (character): A nurse in her thirties"));
    }

    #[tokio::test]
    async fn shots_keep_continuity_and_put_every_line_on_a_shot() {
        let chat = FakeChatProvider::new();
        chat.push_json(ChatTask::ScriptWriting, script_reply());
        let mut made = production();
        let drafted = write_script(
            &chat,
            &ScriptPrompt {
                production: &made,
                cast: &made.cast,
                bible: None,
                notes: None,
            },
            &mint(),
        )
        .await
        .expect("a script");
        made.cast.extend(drafted.new_cast);
        made.script = Some(drafted.script);
        chat.push_json(
            ChatTask::LabPlanning,
            json!({ "shots": [
                { "scene": 1, "description": "Mira at the dryer.", "camera": "push-in", "seconds": 4,
                  "cast": ["mira"], "lines": [1], "framePrompt": "Mira at an open dryer, close-up.",
                  "videoPrompt": "She pulls out a note.", "videoModel": "kwaivgi/kling-v3.0-std" },
                { "scene": 9, "description": "Nowhere.", "camera": "", "seconds": 3, "cast": [],
                  "lines": [], "framePrompt": "x", "videoPrompt": "y", "videoModel": "x" },
                { "scene": 2, "description": "She runs out.", "camera": "no-such", "seconds": 40,
                  "cast": [], "lines": [1], "framePrompt": "A wet street at night.",
                  "videoPrompt": "She runs past.", "videoModel": "nobody/nothing" }
            ]}),
        );
        let board = plan_shots(
            &chat,
            &ShotPrompt {
                production: &made,
                notes: None,
            },
            &mint(),
        )
        .await
        .expect("a storyboard");
        assert_eq!(
            board.shots.len(),
            2,
            "the shot in a missing scene is dropped"
        );
        let first = &board.shots[0];
        assert!(first.frame_prompt.contains("Setting: Night. A laundromat."));
        assert!(first.frame_prompt.contains("Mira: A nurse in her thirties"));
        assert!(first.video_prompt.contains("Camera: a slow steady push in"));
        assert_eq!(first.cast, vec![Uuid::from_u128(9)]);
        let second = &board.shots[1];
        assert_eq!(second.seconds, 6, "clamped to the template's longest shot");
        assert_eq!(second.video_model, "kwaivgi/kling-v3.0-std");
        assert_eq!(second.camera, None);
        let script = made.script.as_ref().expect("script");
        let ids: Vec<Uuid> = script.lines().map(|(_, line)| line.id).collect();
        // Line 1 went to the first shot only; line 2 (no shot took it) joins the last shot of
        // scene 1; line 3 the last shot of scene 2.
        assert_eq!(first.lines, vec![ids[0], ids[1]]);
        assert_eq!(second.lines, vec![ids[2]]);
    }
}
