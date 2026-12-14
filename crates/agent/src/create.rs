//! Prompt-first videos: one sentence in; a brief, scored hooks, a script and a format out.
//!
//! The brief stands in for a brand profile when the workspace has none, so the rest of the
//! pipeline ([`crate::generate`]) runs unchanged. With a profile, the brief is added to it.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use looptake_core::{BrandContext, ChatTask, ContentAngle, Format, Palette, WorkspaceId};
use looptake_providers::ChatProvider;
use serde_json::Value;

use crate::angles::{AngleOrigin, RankedAngle, fingerprint, rank_score};
use crate::error::AgentError;
use crate::hooks::HookScore;
use crate::prompt::{HOUSE_STYLE, Prompt, ask, list, object, text};
use crate::suggest::{Suggestion, SuggestionRequest, generate};

pub const MAX_PROMPT_CHARS: usize = 600;
pub const MAX_VIDEOS: usize = 4;

/// Deck formats a prompt can become. Grid is square, so it is left out of 9:16.
pub const PROMPT_FORMATS: [Format; 9] = [
    Format::WallOfText,
    Format::Slideshow,
    Format::GreenScreen,
    Format::Listicle,
    Format::Ranking,
    Format::SplitScreen,
    Format::AskMeAnything,
    Format::StatVideo,
    Format::FadeIn,
];

/// Where a synthetic brand says it came from. Never shown and never fetched.
const PROMPT_SOURCE: &str = "https://looptake.com/create";

/// Target length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VideoLength {
    #[serde(rename = "15s")]
    S15,
    #[serde(rename = "30s")]
    S30,
    #[serde(rename = "60s")]
    S60,
}

impl VideoLength {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::S15 => "15s",
            Self::S30 => "30s",
            Self::S60 => "60s",
        }
    }

    #[must_use]
    pub const fn seconds(self) -> u32 {
        match self {
            Self::S15 => 15,
            Self::S30 => 30,
            Self::S60 => 60,
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "15s" | "15" => Some(Self::S15),
            "30s" | "30" => Some(Self::S30),
            "60s" | "60" => Some(Self::S60),
            _ => None,
        }
    }

    #[must_use]
    pub const fn from_seconds(seconds: i32) -> Self {
        match seconds {
            ..=15 => Self::S15,
            16..=30 => Self::S30,
            _ => Self::S60,
        }
    }

    /// Shorter holds attention better.
    #[must_use]
    pub const fn fit(self) -> u8 {
        match self {
            Self::S15 => 100,
            Self::S30 => 90,
            Self::S60 => 75,
        }
    }
}

/// What the prompt is about, as the agent read it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptBrief {
    pub topic: String,
    pub audience: String,
    pub tone: String,
    pub angle: ContentAngle,
    pub key_points: Vec<String>,
    pub keywords: Vec<String>,
    /// The format the agent recommends.
    pub format: Format,
    pub format_reason: String,
    /// One sentence describing a background still.
    pub visual: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireBrief {
    topic: String,
    audience: String,
    tone: String,
    angle_title: String,
    premise: String,
    proof: String,
    audience_pain: String,
    key_points: Vec<String>,
    keywords: Vec<String>,
    format: String,
    format_reason: String,
    visual: String,
}

/// The brief prompt.
#[derive(Debug, Clone)]
pub struct BriefPrompt<'a> {
    pub prompt: &'a str,
    pub language: &'a str,
    pub length: VideoLength,
    pub brand: Option<&'a BrandContext>,
    /// A remix's source structure to follow.
    pub structure: Option<&'a crate::remix::VideoStructure>,
}

impl Prompt for BriefPrompt<'_> {
    type Output = WireBrief;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "video_brief_v1";

    fn schema(&self) -> Value {
        let formats: Vec<&str> = PROMPT_FORMATS.iter().map(|f| f.as_str()).collect();
        object(vec![
            ("topic", text("What the video is about, in one line.")),
            (
                "audience",
                text("Who it is for, as specific as the prompt allows."),
            ),
            ("tone", text("How it should sound, in a few words.")),
            ("angleTitle", text("The take, as a short title.")),
            ("premise", text("The claim the video makes.")),
            (
                "proof",
                text("Why a viewer should believe it, from the prompt only."),
            ),
            ("audiencePain", text("The problem the viewer has.")),
            (
                "keyPoints",
                list("Points the video can make.", text("One point."), 2, 6),
            ),
            ("keywords", list("Search terms.", text("One term."), 1, 8)),
            (
                "format",
                serde_json::json!({"type": "string", "enum": formats,
                                   "description": "The best format for this prompt."}),
            ),
            ("formatReason", text("Why that format, in one sentence.")),
            (
                "visual",
                text("One sentence describing a vertical background image. No text in it."),
            ),
        ])
    }

    fn system(&self) -> String {
        let formats: Vec<String> = PROMPT_FORMATS
            .iter()
            .map(|f| format!("- {}: {}", f.as_str(), f.blurb()))
            .collect();
        format!(
            "You plan short-form videos for TikTok, Reels and Shorts. Turn the user's one-line \
             prompt into a brief.\n\nRULES\n- Use only what the prompt and the brand say. Never \
             invent a number, a name or a result.\n- The video is {seconds} seconds, 9:16.\n- \
             Write in language `{language}`.\n\nFORMATS\n{formats}\n\n{HOUSE_STYLE}",
            seconds = self.length.seconds(),
            language = self.language,
            formats = formats.join("\n"),
        )
    }

    fn user(&self) -> String {
        let mut out = format!("PROMPT: {}\n", self.prompt.trim());
        if let Some(brand) = self.brand {
            let _ = write!(
                out,
                "\nBRAND\nIDENTITY: {}\nAUDIENCE: {}\nTONE: {}\nVALUE: {}\n",
                brand.identity,
                brand.audience,
                brand.tone,
                brand.value_props.join(" | "),
            );
        }
        if let Some(structure) = self.structure {
            out.push('\n');
            out.push_str(&crate::remix::structure_brief(structure));
            out.push_str("Write a new video on the prompt's topic with this same structure.\n");
        }
        out
    }
}

/// Every digit run in `text`.
fn digit_runs(text: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            current.push(ch);
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

/// Whether `text` holds a number that `sources` do not.
fn invents_a_number(text: &str, sources: &str) -> bool {
    let known = digit_runs(sources);
    digit_runs(text).iter().any(|run| !known.contains(run))
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl WireBrief {
    /// Into a brief. Numbers the prompt does not hold are dropped, because the brief becomes
    /// evidence for the hooks.
    #[must_use]
    pub fn into_brief(self, prompt: &str, brand: Option<&BrandContext>) -> PromptBrief {
        let mut sources = prompt.to_owned();
        if let Some(brand) = brand {
            sources.push(' ');
            sources.push_str(&brand.value_props.join(" "));
            for angle in &brand.content_angles {
                sources.push(' ');
                sources.push_str(&angle.proof);
            }
        }
        let keep = |value: String| -> Option<String> {
            let value = clean(&value);
            (!value.is_empty() && !invents_a_number(&value, &sources)).then_some(value)
        };
        let premise = keep(self.premise).unwrap_or_else(|| clean(prompt));
        let angle = ContentAngle {
            title: keep(self.angle_title).unwrap_or_else(|| clean(prompt)),
            proof: keep(self.proof).unwrap_or_else(|| premise.clone()),
            audience_pain: keep(self.audience_pain).unwrap_or_else(|| premise.clone()),
            premise,
        };
        let mut key_points: Vec<String> = self.key_points.into_iter().filter_map(keep).collect();
        if key_points.is_empty() {
            key_points.push(angle.premise.clone());
        }
        let format = self
            .format
            .parse::<Format>()
            .ok()
            .filter(|format| PROMPT_FORMATS.contains(format))
            .unwrap_or(Format::Slideshow);
        PromptBrief {
            topic: keep(self.topic).unwrap_or_else(|| clean(prompt)),
            audience: keep(self.audience)
                .unwrap_or_else(|| "People scrolling short-form video".to_owned()),
            tone: keep(self.tone).unwrap_or_else(|| "Direct and plain".to_owned()),
            angle,
            key_points,
            keywords: self.keywords.into_iter().filter_map(keep).take(8).collect(),
            format,
            format_reason: clean(&self.format_reason),
            visual: clean(&self.visual),
        }
    }
}

/// Write the brief.
///
/// # Errors
///
/// [`AgentError`] from the model call.
pub async fn write_brief(
    chat: &dyn ChatProvider,
    prompt: &BriefPrompt<'_>,
) -> Result<PromptBrief, AgentError> {
    let wire = ask(chat, prompt).await?;
    Ok(wire.into_brief(prompt.prompt, prompt.brand))
}

/// The brand context the rest of the pipeline reads. With a stored brand the brief's angle goes
/// first; without one the brief is the brand.
#[must_use]
pub fn brand_for(
    brief: &PromptBrief,
    brand: Option<&BrandContext>,
    workspace_id: WorkspaceId,
    now: DateTime<Utc>,
) -> BrandContext {
    if let Some(brand) = brand {
        let mut brand = brand.clone();
        brand.content_angles.insert(0, brief.angle.clone());
        for keyword in &brief.keywords {
            if !brand.keywords.contains(keyword) {
                brand.keywords.push(keyword.clone());
            }
        }
        return brand;
    }
    BrandContext {
        workspace_id,
        identity: brief.topic.clone(),
        audience: brief.audience.clone(),
        tone: brief.tone.clone(),
        value_props: brief.key_points.clone(),
        content_angles: vec![brief.angle.clone()],
        keywords: brief.keywords.clone(),
        competitors: Vec::new(),
        palette: Palette::default(),
        logo_url: None,
        source_url: PROMPT_SOURCE.to_owned(),
        refreshed_at: now,
    }
}

/// The brief's angle first, then the brand's own.
#[must_use]
pub fn angles_for(brief: &PromptBrief, brand: &BrandContext) -> Vec<RankedAngle> {
    let mut out = vec![RankedAngle {
        angle: brief.angle.clone(),
        origin: AngleOrigin::Mined,
        score: rank_score(&brief.angle, AngleOrigin::Mined),
        fingerprint: fingerprint(&brief.angle.title),
    }];
    for angle in brand.content_angles.iter().skip(1) {
        out.push(RankedAngle {
            angle: angle.clone(),
            origin: AngleOrigin::Brand,
            score: rank_score(angle, AngleOrigin::Brand),
            fingerprint: fingerprint(&angle.title),
        });
    }
    out
}

/// 0-100: mostly the hook, then whether the format suits the prompt, then length.
#[must_use]
pub fn viral_score(hook: &HookScore, format_fit: u8, length: VideoLength) -> u8 {
    let weighted = u32::from(hook.total.min(100)) * 70
        + u32::from(format_fit.min(100)) * 20
        + u32::from(length.fit()) * 10;
    u8::try_from((weighted + 50) / 100).unwrap_or(100)
}

/// How many hooks to write for `count` videos.
#[must_use]
pub const fn candidates_for(count: usize) -> usize {
    let wanted = count + 2;
    if wanted < 3 {
        3
    } else if wanted > 6 {
        6
    } else {
        wanted
    }
}

/// What to make.
#[derive(Debug, Clone)]
pub struct CreateRequest<'a> {
    pub prompt: &'a str,
    pub length: VideoLength,
    pub format: Option<Format>,
    pub language: &'a str,
    pub count: usize,
    pub brand: Option<&'a BrandContext>,
    pub workspace_id: WorkspaceId,
    pub now: DateTime<Utc>,
    /// A remix's source structure to follow.
    pub structure: Option<&'a crate::remix::VideoStructure>,
}

/// The agent's plan for a creation.
#[derive(Debug, Clone)]
pub struct CreatePlan {
    pub brief: PromptBrief,
    pub format: Format,
    pub palette: Palette,
    /// Every candidate, best first. The first `count` are made; the rest are alternatives.
    pub candidates: Vec<Suggestion>,
    /// One per candidate, in the same order.
    pub viral: Vec<u8>,
}

/// Brief, hooks, script and format.
///
/// # Errors
///
/// [`AgentError`] from either model call or from assembling the batch.
pub async fn plan(
    chat: &dyn ChatProvider,
    request: &CreateRequest<'_>,
) -> Result<CreatePlan, AgentError> {
    if request.prompt.trim().is_empty() || request.prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(AgentError::Invalid(
            "the prompt must be 1 to 600 characters",
        ));
    }
    if request.count == 0 || request.count > MAX_VIDEOS {
        return Err(AgentError::Invalid("count must be between 1 and 4"));
    }
    let brief = write_brief(
        chat,
        &BriefPrompt {
            prompt: request.prompt,
            language: request.language,
            length: request.length,
            brand: request.brand,
            structure: request.structure,
        },
    )
    .await?;
    let format = request
        .format
        .or_else(|| request.structure.map(|s| s.format))
        .unwrap_or(brief.format);
    let brand = brand_for(&brief, request.brand, request.workspace_id, request.now);
    let angles = angles_for(&brief, &brand);

    let mut steer = steer(request.prompt, request.language, request.length);
    if let Some(structure) = request.structure {
        steer.push_str("\n\n");
        steer.push_str(&crate::remix::structure_brief(structure));
    }
    let mut suggestion_request =
        SuggestionRequest::new(candidates_for(request.count), &brand, &angles)
            .format(format)
            .prompt(&steer);
    suggestion_request.enforce_floor = false;
    let mut candidates = generate(chat, &suggestion_request).await?;
    // Withheld last, then by hook score.
    candidates.sort_by_key(|s| (s.is_withheld(), std::cmp::Reverse(s.total_score())));

    let fit = if format == brief.format { 100 } else { 80 };
    let viral = candidates
        .iter()
        .map(|s| viral_score(&s.score, fit, request.length))
        .collect();
    Ok(CreatePlan {
        brief,
        format,
        palette: brand.palette,
        candidates,
        viral,
    })
}

/// The prompt as the suggestion batch reads it.
#[must_use]
pub fn steer(prompt: &str, language: &str, length: VideoLength) -> String {
    let mut out = format!(
        "{}\n\nThis is a {}-second video.",
        prompt.trim(),
        length.seconds()
    );
    if !language.trim().is_empty() && !language.starts_with("en") {
        let _ = write!(out, " Write every line in language `{language}`.");
    }
    out
}

/// What the voice reads: the hook, each line, then the call to action.
///
/// The call to action is said once, last, because the deck shows it on its own end beat and
/// anchoring lands that beat on these words. A line that already says it is not read twice.
#[must_use]
pub fn narration(suggestion: &Suggestion) -> String {
    let cta = suggestion.cta.as_deref().map(sentence);
    let mut parts = vec![sentence(&suggestion.caption)];
    for line in &suggestion.lines {
        let part = if line.text.trim().is_empty() {
            &line.label
        } else {
            &line.text
        };
        if part.trim().is_empty() {
            continue;
        }
        let part = sentence(part);
        if cta
            .as_ref()
            .is_none_or(|cta| !cta.eq_ignore_ascii_case(&part))
        {
            parts.push(part);
        }
    }
    parts.extend(cta);
    parts.join(" ")
}

fn sentence(text: &str) -> String {
    let text = clean(text);
    if text.ends_with(['.', '!', '?']) {
        text
    } else {
        format!("{text}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::hooks::score;
    use crate::prompt::transcript;
    use looptake_providers::FakeChatProvider;

    fn wire() -> Value {
        serde_json::json!({
            "topic": "Cold brew at home",
            "audience": "Coffee drinkers who pay too much at cafes",
            "tone": "Friendly, quick",
            "angleTitle": "Cafe cold brew at home",
            "premise": "Cold brew needs only a jar and 12 hours.",
            "proof": "It takes 12 hours and 3 ingredients, and 90% of cafes overcharge.",
            "audiencePain": "Paying cafe prices every morning",
            "keyPoints": ["Use a coarse grind.", "Steep 12 hours.", "Saves 500 dollars a year."],
            "keywords": ["cold brew", "coffee hack"],
            "format": "listicle",
            "formatReason": "Steps read well as a countdown.",
            "visual": "A glass jar of cold brew on a sunny kitchen counter"
        })
    }

    const PROMPT: &str = "Show people how to make cold brew in 12 hours with a jar";

    #[test]
    fn the_brief_drops_numbers_the_prompt_never_gave() {
        let brief: WireBrief = serde_json::from_value(wire()).expect("wire");
        let brief = brief.into_brief(PROMPT, None);
        assert_eq!(brief.format, Format::Listicle);
        assert_eq!(
            brief.angle.premise,
            "Cold brew needs only a jar and 12 hours."
        );
        // "3" and "90" are not in the prompt, so the proof falls back to the premise.
        assert_eq!(brief.angle.proof, brief.angle.premise);
        assert_eq!(
            brief.key_points,
            vec!["Use a coarse grind.", "Steep 12 hours."]
        );
    }

    #[test]
    fn an_unknown_or_square_format_falls_back_to_a_slideshow() {
        let mut value = wire();
        value["format"] = Value::from("grid2x2");
        let brief: WireBrief = serde_json::from_value(value).expect("wire");
        assert_eq!(brief.into_brief(PROMPT, None).format, Format::Slideshow);
    }

    #[test]
    fn a_prompt_alone_makes_a_valid_brand() {
        let brief: WireBrief = serde_json::from_value(wire()).expect("wire");
        let brief = brief.into_brief(PROMPT, None);
        let brand = brand_for(
            &brief,
            None,
            WorkspaceId::nil(),
            fixtures::at("2026-10-01T00:00:00Z"),
        );
        brand.validate().expect("the synthetic brand validates");
        assert_eq!(brand.identity, "Cold brew at home");
        assert_eq!(angles_for(&brief, &brand).len(), 1);

        let stored = fixtures::brand();
        let merged = brand_for(
            &brief,
            Some(&stored),
            WorkspaceId::nil(),
            stored.refreshed_at,
        );
        assert_eq!(merged.identity, stored.identity, "a stored brand is kept");
        assert_eq!(
            merged.content_angles[0], brief.angle,
            "the brief's angle leads"
        );
        assert_eq!(
            angles_for(&brief, &merged).len(),
            stored.content_angles.len() + 1
        );
    }

    #[test]
    fn the_brief_prompt_lists_the_formats_and_the_rules() {
        let prompt = BriefPrompt {
            prompt: PROMPT,
            language: "es",
            length: VideoLength::S30,
            brand: Some(&fixtures::brand()),
            structure: None,
        };
        let request = prompt.request();
        let text = transcript(&request);
        assert!(text.contains("PROMPT: Show people how to make cold brew"));
        assert!(text.contains("- listicle:"));
        assert!(!text.contains("- grid2x2:"));
        assert!(text.contains("30 seconds"));
        assert!(text.contains("language `es`"));
        assert!(text.contains("IDENTITY: Looptake"));
        assert_eq!(request.task, ChatTask::ScriptWriting);
        assert_eq!(
            request.schema.as_ref().map(|s| s.name.as_str()),
            Some("video_brief_v1")
        );
    }

    #[test]
    fn the_viral_score_is_mostly_the_hook() {
        let strong = score("Stop paying cafe prices for cold brew you can make tonight");
        let weak = score("cold brew");
        assert!(
            viral_score(&strong, 100, VideoLength::S15) > viral_score(&weak, 100, VideoLength::S15)
        );
        assert!(
            viral_score(&strong, 100, VideoLength::S15)
                > viral_score(&strong, 80, VideoLength::S60)
        );
        assert!(viral_score(&strong, 100, VideoLength::S15) <= 100);
    }

    #[test]
    fn lengths_parse_and_candidates_are_bounded() {
        assert_eq!(VideoLength::parse("30s"), Some(VideoLength::S30));
        assert_eq!(VideoLength::parse("45s"), None);
        assert_eq!(VideoLength::from_seconds(60), VideoLength::S60);
        assert_eq!(candidates_for(1), 3);
        assert_eq!(candidates_for(4), 6);
        assert!(steer(PROMPT, "de", VideoLength::S15).contains("language `de`"));
        assert!(!steer(PROMPT, "en-US", VideoLength::S15).contains("language"));
    }

    #[tokio::test]
    async fn the_plan_runs_brief_then_batch_and_ranks_by_hook() {
        let chat = FakeChatProvider::new();
        chat.push_json(ChatTask::ScriptWriting, wire());
        let items: Vec<Value> = [
            "Why does your cafe cold brew cost so much?",
            "Stop paying cafe prices for cold brew you can make tonight",
            "Nobody tells you cold brew needs only a jar",
        ]
        .iter()
        .enumerate()
        .map(|(slot, hook)| {
            serde_json::json!({
                "slot": slot,
                "hook": hook,
                "lines": [
                    {"label": "Grind", "text": "Use a coarse grind."},
                    {"label": "Steep", "text": "Steep it for 12 hours."},
                    {"label": "Strain", "text": "Strain it over ice."}
                ],
                "cta": "Save this for tonight",
                "postCaption": "Cold brew at home takes a jar and 12 hours. Save this for tonight.",
                "hashtags": ["coldbrew"],
                "why": "It promises a saving."
            })
        })
        .collect();
        chat.push_json(ChatTask::CaptionBatch, serde_json::json!({"items": items}));
        chat.push_json_from(ChatTask::SafetyReview, &crate::ModelFindings::none());

        let plan = plan(
            &chat,
            &CreateRequest {
                prompt: PROMPT,
                length: VideoLength::S30,
                format: None,
                language: "en",
                count: 1,
                brand: None,
                workspace_id: WorkspaceId::nil(),
                now: fixtures::at("2026-10-01T00:00:00Z"),
                structure: None,
            },
        )
        .await
        .expect("a plan");

        assert_eq!(plan.format, Format::Listicle, "the agent's pick");
        assert_eq!(plan.candidates.len(), 3);
        assert_eq!(plan.viral.len(), 3);
        assert!(plan.candidates[0].total_score() >= plan.candidates[2].total_score());
        assert!(plan.candidates.iter().all(|s| s.format == Format::Listicle));
        let said_aloud = narration(&plan.candidates[0]);
        assert!(
            said_aloud.ends_with("Strain it over ice. Save this for tonight."),
            "the call to action is said last: {said_aloud}"
        );
        let end_card = plan.candidates[0].deck.slides.last().expect("slides");
        assert_eq!(end_card.boxes[0].text, "Save this\nfor tonight");

        // Said once, even when the model also wrote it as the last beat.
        let mut repeated = plan.candidates[0].clone();
        repeated
            .lines
            .push(crate::Line::new("Save", "Save this for tonight."));
        assert_eq!(narration(&repeated), said_aloud);
        repeated.cta = None;
        assert!(narration(&repeated).ends_with("Strain it over ice. Save this for tonight."));
        let batch = chat.call_for(ChatTask::CaptionBatch).expect("batch call");
        let said = format!(
            "{}{}",
            batch.system.unwrap_or_default(),
            batch
                .messages
                .iter()
                .map(|m| m.content.as_str())
                .collect::<String>()
        );
        assert!(said.contains("30-second video"));
    }
}
