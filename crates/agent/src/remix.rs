//! Viral remix: read the structure of a video that worked, then write a new one on the user's
//! topic with the same shape. Only the source's metadata is read; none of its media is used.

use std::fmt::Write as _;

use looptake_core::{ChatTask, Format};
use looptake_providers::{ChatProvider, SourceMeta};
use serde_json::Value;

use crate::create::PROMPT_FORMATS;
use crate::error::AgentError;
use crate::prompt::{Prompt, ask, integer, list, object, text};

/// The shape of a source video, without its words.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoStructure {
    /// The hook as a reusable pattern, e.g. "I tried X for 30 days so you don't have to".
    pub hook_pattern: String,
    /// What each beat does, in order.
    pub beats: Vec<String>,
    pub pacing: String,
    /// The closest deck format.
    pub format: Format,
    pub on_screen_text: String,
    /// Seconds the source seems to run, when it can be told.
    pub length_s: Option<u32>,
    pub why_it_works: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireStructure {
    hook_pattern: String,
    beats: Vec<String>,
    pacing: String,
    format: String,
    on_screen_text: String,
    length_s: i64,
    why_it_works: String,
}

impl WireStructure {
    #[must_use]
    pub fn into_structure(self) -> VideoStructure {
        let clean = |value: &str| value.split_whitespace().collect::<Vec<_>>().join(" ");
        let beats: Vec<String> = self
            .beats
            .iter()
            .map(|beat| clean(beat))
            .filter(|beat| !beat.is_empty())
            .take(8)
            .collect();
        VideoStructure {
            hook_pattern: clean(&self.hook_pattern),
            beats,
            pacing: clean(&self.pacing),
            format: self
                .format
                .parse::<Format>()
                .ok()
                .filter(|format| PROMPT_FORMATS.contains(format))
                .unwrap_or(Format::Slideshow),
            on_screen_text: clean(&self.on_screen_text),
            length_s: u32::try_from(self.length_s)
                .ok()
                .filter(|s| (5..=180).contains(s)),
            why_it_works: clean(&self.why_it_works),
        }
    }
}

/// Read the structure out of a source's metadata.
#[derive(Debug, Clone)]
pub struct StructurePrompt<'a> {
    pub source: &'a SourceMeta,
}

impl Prompt for StructurePrompt<'_> {
    type Output = WireStructure;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "video_structure_v1";

    fn schema(&self) -> Value {
        let formats: Vec<&str> = PROMPT_FORMATS.iter().map(|f| f.as_str()).collect();
        object(vec![
            (
                "hookPattern",
                text("The hook as a fill-in pattern with the topic taken out."),
            ),
            (
                "beats",
                list(
                    "What each beat does, in order, with no topic words.",
                    text("One beat."),
                    2,
                    8,
                ),
            ),
            ("pacing", text("How fast it moves and where it cuts.")),
            (
                "format",
                serde_json::json!({"type": "string", "enum": formats,
                                   "description": "The closest format."}),
            ),
            (
                "onScreenText",
                text("How on-screen text looks and when it appears."),
            ),
            (
                "lengthS",
                integer("Best guess at its length in seconds.", 5, 180),
            ),
            (
                "whyItWorks",
                text("Why the shape holds viewers, in one sentence."),
            ),
        ])
    }

    fn system(&self) -> String {
        "You study short-form videos that went viral and describe their STRUCTURE so it can be \
         reused on a different topic.\n\nRULES\n- Describe the shape only: the hook pattern, the \
         beats, the pacing and the on-screen text style.\n- Take every topic word, name, number \
         and claim out. The structure must fit any topic.\n- You see only the title, caption and \
         author. Infer the common structure for this kind of video; do not invent details about \
         its footage.\n- Never quote the source's lines."
            .to_owned()
    }

    fn user(&self) -> String {
        let source = self.source;
        let mut out = format!(
            "PLATFORM: {}\nURL: {}\n",
            source.platform.map_or("web", |p| p.as_str()),
            source.url
        );
        for (label, value) in [
            ("TITLE", &source.title),
            ("CAPTION", &source.caption),
            ("AUTHOR", &source.author),
        ] {
            if let Some(value) = value {
                let _ = writeln!(out, "{label}: {value}");
            }
        }
        out
    }
}

/// Read a source's structure.
///
/// # Errors
///
/// [`AgentError`] from the model call.
pub async fn extract_structure(
    chat: &dyn ChatProvider,
    source: &SourceMeta,
) -> Result<VideoStructure, AgentError> {
    Ok(ask(chat, &StructurePrompt { source })
        .await?
        .into_structure())
}

/// The structure as the brief and the script batch read it.
#[must_use]
pub fn structure_brief(structure: &VideoStructure) -> String {
    let mut out = format!(
        "STRUCTURE TO COPY (shape only, never the source's words)\nHOOK PATTERN: {}\nBEATS:\n",
        structure.hook_pattern
    );
    for (index, beat) in structure.beats.iter().enumerate() {
        let _ = writeln!(out, "{}. {beat}", index + 1);
    }
    let _ = write!(
        out,
        "PACING: {}\nON-SCREEN TEXT: {}\nWHY IT WORKS: {}\n",
        structure.pacing, structure.on_screen_text, structure.why_it_works
    );
    out
}

/// The prompt a remix is filed under: the topic, or the brand when there is none.
#[must_use]
pub fn remix_prompt(topic: Option<&str>, brand_identity: Option<&str>) -> Option<String> {
    let topic = topic.map(str::trim).filter(|t| !t.is_empty());
    let pick = topic.or_else(|| brand_identity.map(str::trim).filter(|t| !t.is_empty()))?;
    Some(pick.chars().take(crate::create::MAX_PROMPT_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::transcript;
    use looptake_providers::{FakeChatProvider, SourcePlatform};

    fn source() -> SourceMeta {
        SourceMeta {
            url: "https://www.tiktok.com/@runcoach/video/1".to_owned(),
            platform: Some(SourcePlatform::TikTok),
            title: None,
            caption: Some("I ran every day for 30 days and this happened #running".to_owned()),
            author: Some("runcoach".to_owned()),
            author_url: None,
            thumbnail_url: None,
        }
    }

    fn wire_json() -> Value {
        serde_json::json!({
            "hookPattern": "I did X every day for N days and this happened",
            "beats": ["State the challenge", "  Day one struggle ", "Turning point", "Result", ""],
            "pacing": "Fast cuts every 2 seconds",
            "format": "listicle",
            "onScreenText": "Big white captions, one line at a time",
            "lengthS": 900,
            "whyItWorks": "The result is promised and withheld."
        })
    }

    #[test]
    fn the_structure_prompt_is_what_it_says_it_is() {
        let rendered = transcript(&StructurePrompt { source: &source() }.request());
        insta::assert_snapshot!("structure_prompt", rendered);
    }

    #[test]
    fn the_wire_structure_is_cleaned_and_bounded() {
        let wire: WireStructure = serde_json::from_value(wire_json()).expect("wire");
        let structure = wire.into_structure();
        assert_eq!(structure.format, Format::Listicle);
        assert_eq!(structure.beats.len(), 4, "the empty beat is dropped");
        assert_eq!(structure.beats[1], "Day one struggle");
        assert_eq!(structure.length_s, None, "900 seconds is not a short");

        let mut square = wire_json();
        square["format"] = Value::from("grid2x2");
        let wire: WireStructure = serde_json::from_value(square).expect("wire");
        assert_eq!(wire.into_structure().format, Format::Slideshow);
    }

    #[test]
    fn the_brief_lists_beats_in_order_and_remix_prompts_fall_back_to_the_brand() {
        let wire: WireStructure = serde_json::from_value(wire_json()).expect("wire");
        let brief = structure_brief(&wire.into_structure());
        assert!(brief.contains("1. State the challenge\n2. Day one struggle"));
        assert!(brief.contains("never the source's words"));
        assert_eq!(
            remix_prompt(Some(" Meal prep "), Some("Brand")).as_deref(),
            Some("Meal prep")
        );
        assert_eq!(remix_prompt(None, Some("Brand")).as_deref(), Some("Brand"));
        assert_eq!(remix_prompt(Some(" "), None), None);
    }

    #[test]
    fn the_brief_follows_the_structure() {
        let wire: WireStructure = serde_json::from_value(wire_json()).expect("wire");
        let structure = wire.into_structure();
        let prompt = crate::create::BriefPrompt {
            prompt: "Meal prep for busy nurses",
            language: "en",
            length: crate::VideoLength::S30,
            brand: None,
            structure: Some(&structure),
        };
        let said = transcript(&prompt.request());
        assert!(said.contains("PROMPT: Meal prep for busy nurses"));
        assert!(said.contains("HOOK PATTERN: I did X every day for N days"));
        assert!(said.contains("same structure"));
        assert!(!said.contains("#running"), "the source's words stay out");
    }

    #[tokio::test]
    async fn extraction_asks_with_the_schema() {
        let chat = FakeChatProvider::new();
        chat.push_json(ChatTask::ScriptWriting, wire_json());
        let structure = extract_structure(&chat, &source())
            .await
            .expect("structure");
        assert_eq!(
            structure.hook_pattern,
            "I did X every day for N days and this happened"
        );
        let call = chat.call_for(ChatTask::ScriptWriting).expect("a call");
        assert_eq!(call.schema.as_deref(), Some("video_structure_v1"));
    }
}
