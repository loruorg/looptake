//! The look at the render: a vision model reads one frame of each shot, and the cast's reference
//! pictures, and names broken bodies and faces, garbled text, and cast members who look different
//! from their reference or from one shot to the next.

use std::fmt::Write as _;

use looptake_core::ChatTask;
use looptake_core::production::Production;
use looptake_core::production::qa::{Check, CheckKind};
use looptake_providers::ChatProvider;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::AgentError;
use crate::prompt::{Prompt, integer, list, object, text};

/// The most frames one look reads. The schema's `frame` bound says the same.
pub const MAX_FRAMES: usize = 24;

/// What the review prompt reads: one frame per shot, in order, and the shot it is from.
#[derive(Debug, Clone, Copy)]
pub struct ReviewPrompt<'a> {
    pub production: &'a Production,
    pub frames: &'a [(Uuid, String)],
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct WireReview {
    issues: Vec<WireIssue>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct WireIssue {
    frame: i64,
    kind: String,
    detail: String,
}

impl ReviewPrompt<'_> {
    /// The cast members with a reference picture, in the order their pictures are attached.
    fn references(&self) -> Vec<(&str, &str)> {
        self.production
            .cast
            .iter()
            .filter_map(|member| Some((member.name.as_str(), member.image_url.as_deref()?)))
            .collect()
    }
}

impl Prompt for ReviewPrompt<'_> {
    type Output = WireReview;
    const TASK: ChatTask = ChatTask::SafetyReview;
    const SCHEMA_NAME: &'static str = "production_review_v1";

    fn schema(&self) -> Value {
        let issue = object(vec![
            ("frame", integer("The frame's number.", 1, 24)),
            (
                "kind",
                json!({"type": "string", "enum": ["anatomy", "text", "drift"]}),
            ),
            ("detail", text("What is wrong, in one short sentence.")),
        ]);
        object(vec![(
            "issues",
            list(
                "Every problem found. Empty when there is none.",
                issue,
                0,
                40,
            ),
        )])
    }

    fn system(&self) -> String {
        "You check frames of an AI-made video before it is posted. Name only clear problems a \
         viewer would notice:\n- anatomy: extra or missing fingers, melted faces, broken limbs, \
         bodies that merge.\n- text: letters that are garbled or not words, where text appears.\n\
         - drift: a cast member who looks clearly different from their reference picture or from \
         another frame (face, hair, clothes, build).\nSay nothing about taste, framing or \
         style. When nothing is wrong, return no issues."
            .to_owned()
    }

    fn user(&self) -> String {
        let mut out = format!(
            "The first {} pictures are frames 1 to {}, one per shot, in order.\n",
            self.frames.len(),
            self.frames.len()
        );
        let references = self.references();
        if !references.is_empty() {
            out.push_str("Then the cast's reference pictures, in this order:\n");
            for (name, _) in &references {
                let _ = writeln!(out, "- {name}");
            }
        }
        out
    }
}

/// Look at the frames. One check per kind: passed, or failed once per frame with a problem.
///
/// # Errors
///
/// [`AgentError`] from the model.
pub async fn look(
    chat: &dyn ChatProvider,
    prompt: &ReviewPrompt<'_>,
) -> Result<Vec<Check>, AgentError> {
    let frames: Vec<&(Uuid, String)> = prompt.frames.iter().take(MAX_FRAMES).collect();
    if frames.is_empty() {
        return Ok(Vec::new());
    }
    let mut request = prompt.request();
    for (_, url) in &frames {
        request = request.with_image(url.clone());
    }
    for (_, url) in prompt.references() {
        request = request.with_image(url);
    }
    request.max_output_tokens = request.max_output_tokens.max(2_000);
    let reply = chat.complete_json(&request).await?;
    let wire: WireReview = crate::prompt::parse_reply::<ReviewPrompt<'_>>(&reply.value)?;
    let mut checks = Vec::new();
    for (kind, name, clean) in [
        (CheckKind::Anatomy, "anatomy", "No broken bodies or faces."),
        (CheckKind::Text, "text", "No garbled text."),
        (
            CheckKind::Drift,
            "drift",
            "The cast looks the same in every shot.",
        ),
    ] {
        let found: Vec<&WireIssue> = wire
            .issues
            .iter()
            .filter(|issue| issue.kind == name)
            .collect();
        if found.is_empty() {
            checks.push(Check {
                kind,
                passed: true,
                detail: clean.to_owned(),
                shot: None,
                at_ms: None,
            });
        }
        for issue in found {
            let shot = usize::try_from(issue.frame - 1)
                .ok()
                .and_then(|index| frames.get(index))
                .map(|(shot, _)| *shot);
            checks.push(Check {
                kind,
                passed: false,
                detail: issue
                    .detail
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(200)
                    .collect(),
                shot,
                at_ms: None,
            });
        }
    }
    Ok(checks)
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use looptake_core::WorkspaceId;
    use looptake_core::production::{Brief, NewProduction, template};
    use looptake_providers::FakeChatProvider;
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn a_problem_in_a_frame_fails_its_kind_and_names_the_shot() {
        let production = Production::new(
            NewProduction {
                id: Uuid::from_u128(1),
                workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(2)),
                series_id: None,
                episode: None,
                title: "A note".to_owned(),
                template: template::get("micro-drama").expect("template"),
                brief: Brief {
                    idea: "A note.".to_owned(),
                    ..Brief::default()
                },
                aspect: None,
                seconds: None,
                language: "en".to_owned(),
                look: None,
                camera: None,
                draft: true,
                cast: Vec::new(),
                gates: Vec::new(),
            },
            DateTime::<Utc>::UNIX_EPOCH,
        )
        .expect("production");
        let frames = vec![
            (Uuid::from_u128(10), "https://cdn/1.jpg".to_owned()),
            (Uuid::from_u128(11), "https://cdn/2.jpg".to_owned()),
        ];
        let chat = FakeChatProvider::new();
        chat.push_json(
            ChatTask::SafetyReview,
            json!({ "issues": [{ "frame": 2, "kind": "anatomy", "detail": "Six fingers." }] }),
        );
        let checks = look(
            &chat,
            &ReviewPrompt {
                production: &production,
                frames: &frames,
            },
        )
        .await
        .expect("a look");
        let anatomy: Vec<&Check> = checks
            .iter()
            .filter(|check| check.kind == CheckKind::Anatomy)
            .collect();
        assert_eq!(anatomy.len(), 1);
        assert!(!anatomy[0].passed);
        assert_eq!(anatomy[0].shot, Some(Uuid::from_u128(11)));
        assert!(
            checks
                .iter()
                .filter(|check| check.kind != CheckKind::Anatomy)
                .all(|check| check.passed)
        );
        let none = look(
            &chat,
            &ReviewPrompt {
                production: &production,
                frames: &[],
            },
        )
        .await
        .expect("nothing to look at");
        assert!(none.is_empty());
    }
}
