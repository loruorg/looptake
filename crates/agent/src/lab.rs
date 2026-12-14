//! The Lab's writing helpers: the Model Advisor, Director's "Write it for me" with the Twist
//! meter, and a look read from an image.
//!
//! The Advisor applies every hard constraint (kind, duration, resolution, reference count, sound)
//! in code before the model sees a list, so the model only ranks and explains models that can do
//! the job. When the model call fails, a deterministic ranking by tags and price answers instead.

use std::fmt::Write as _;

use looptake_core::ChatTask;
use looptake_core::catalog::{Catalog, CatalogModel, ModelKind, QuoteInput, provider_usd};
use looptake_providers::ChatProvider;
use serde_json::{Value, json};

use crate::error::AgentError;
use crate::prompt::{Prompt, integer, list, object, parse_reply, text};

/// Picks the Advisor returns at most.
pub const MAX_PICKS: usize = 5;

/// The longest idea or shot description the helpers take, in characters.
pub const MAX_IDEA_CHARS: usize = 2_000;

// ── the Advisor ─────────────────────────────────────────────────────────────

/// What the shot needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AdviseInput {
    /// The shot, in the customer's words.
    pub prompt: String,
    pub kind: Option<ModelKind>,
    pub seconds: Option<u32>,
    /// A resolution or quality the shot needs.
    pub tier: Option<String>,
    /// How many references the shot attaches.
    pub references: u32,
    /// `Some(true)` when the shot needs sound.
    pub audio: Option<bool>,
    pub budget_usd: Option<f64>,
}

/// One ranked model.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub model: String,
    /// 0 to 100.
    pub fit: u8,
    pub reason: String,
    pub usd: f64,
}

/// A model that cannot do the job, and why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Excluded {
    pub model: String,
    pub reason: String,
}

/// What the Advisor answers.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    pub picks: Vec<Pick>,
    /// The cheapest model that can do the job, inside the budget when there is one.
    pub budget_pick: Option<Pick>,
    pub excluded: Vec<Excluded>,
    /// `model` when the model ranked the picks, `tags` when the deterministic ranking did.
    pub ranked_by: &'static str,
}

/// Every model of the asked kind, split into those that meet the hard constraints and those that
/// do not, with the reason.
#[must_use]
pub fn screen(input: &AdviseInput) -> (Vec<&'static CatalogModel>, Vec<Excluded>) {
    let kind = input.kind.unwrap_or(ModelKind::Video);
    let mut eligible = Vec::new();
    let mut excluded = Vec::new();
    for model in Catalog::get().of_kind(kind) {
        match refusal(input, model) {
            None => eligible.push(model),
            Some(reason) => excluded.push(Excluded {
                model: model.id.clone(),
                reason,
            }),
        }
    }
    (eligible, excluded)
}

/// Why `model` cannot do the job, or `None` when it can.
fn refusal(input: &AdviseInput, model: &CatalogModel) -> Option<String> {
    if let Some(seconds) = input.seconds
        && !model.durations.is_empty()
        && !model.durations.contains(&seconds)
    {
        return Some(format!(
            "Makes {}, not {seconds} s.",
            durations(&model.durations)
        ));
    }
    if let Some(tier) = input.tier.as_deref()
        && model.price.rates.get(tier).is_none()
        && model
            .price
            .rates
            .get(looptake_core::catalog::ANY_TIER)
            .is_none()
    {
        let offered: Vec<&str> = model.price.rates.tiers().collect();
        return Some(format!("No {tier}; offers {}.", offered.join(", ")));
    }
    if input.references > 0
        && (!model.accepts("reference") || input.references > model.max_references)
    {
        return Some(
            if model.max_references == 0 || !model.accepts("reference") {
                "Takes no references.".to_owned()
            } else {
                format!(
                    "Takes {} reference{}, not {}.",
                    model.max_references,
                    if model.max_references == 1 { "" } else { "s" },
                    input.references
                )
            },
        );
    }
    if input.audio == Some(true) && !model.audio {
        return Some("Makes no sound.".to_owned());
    }
    None
}

/// `4, 6 or 8 s`, `2 to 30 s`, `6 s only`.
fn durations(list: &[u32]) -> String {
    let mut sorted = list.to_vec();
    sorted.sort_unstable();
    let (Some(first), Some(last)) = (sorted.first().copied(), sorted.last().copied()) else {
        return "any length".to_owned();
    };
    if sorted.len() == 1 {
        return format!("{first} s only");
    }
    let consecutive = sorted.windows(2).all(|pair| pair[1] == pair[0] + 1);
    if consecutive && sorted.len() > 2 {
        return format!("{first} to {last} s");
    }
    let head: Vec<String> = sorted[..sorted.len() - 1]
        .iter()
        .map(u32::to_string)
        .collect();
    format!("{} or {last} s", head.join(", "))
}

/// The price of the job on `model`: the asked tier where the model has it, else its default.
#[must_use]
pub fn quote(input: &AdviseInput, model: &CatalogModel) -> f64 {
    let tier = input
        .tier
        .as_deref()
        .filter(|tier| model.price.rates.get(tier).is_some())
        .unwrap_or_else(|| model.default_tier());
    provider_usd(
        model,
        &QuoteInput {
            tier: Some(tier.to_owned()),
            seconds: input.seconds,
            audio: Some(model.audio && input.audio != Some(false)),
            count: None,
            characters: None,
            images: Some(input.references),
        },
    )
}

/// The model's ranking, as it answers it.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct WireAdvice {
    pub picks: Vec<WirePick>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct WirePick {
    pub model: String,
    pub fit: i64,
    pub reason: String,
}

/// Rank the eligible models for a shot.
#[derive(Debug, Clone)]
pub struct AdvisePrompt<'a> {
    pub input: &'a AdviseInput,
    pub eligible: &'a [&'static CatalogModel],
}

impl Prompt for AdvisePrompt<'_> {
    type Output = WireAdvice;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "lab_advice_v1";

    fn schema(&self) -> Value {
        let ids: Vec<&str> = self
            .eligible
            .iter()
            .map(|model| model.id.as_str())
            .collect();
        let most = MAX_PICKS.min(ids.len()).max(1);
        object(vec![(
            "picks",
            list(
                "The best models for this shot, best first.",
                object(vec![
                    (
                        "model",
                        json!({"type": "string", "enum": ids, "description": "A listed model id."}),
                    ),
                    (
                        "fit",
                        integer("How well the model suits this shot, 0 to 100.", 0, 100),
                    ),
                    (
                        "reason",
                        text("Why it suits this shot, in one plain sentence of at most 20 words."),
                    ),
                ]),
                1,
                most,
            ),
        )])
    }

    fn system(&self) -> String {
        "You pick AI image and video models for a shot. Every model listed can technically do the \
         job; rank the ones that will do it best.\n\nRULES\n- Choose only from the listed ids. \
         Never name a model that is not listed.\n- Fit is 0 to 100: how well the model's strengths \
         match what the shot needs (realism, motion, faces, text, sound, length, style).\n- Weigh \
         price only between models of similar fit.\n- The reason is one plain sentence about \
         this shot, with no sales words.\n- Return the best few, best first."
            .to_owned()
    }

    fn user(&self) -> String {
        let input = self.input;
        let mut out = format!("SHOT: {}\n", input.prompt.trim());
        let kind = input.kind.unwrap_or(ModelKind::Video);
        let _ = writeln!(out, "KIND: {kind}");
        if let Some(seconds) = input.seconds {
            let _ = writeln!(out, "SECONDS: {seconds}");
        }
        if let Some(tier) = &input.tier {
            let _ = writeln!(out, "TIER: {tier}");
        }
        if input.references > 0 {
            let _ = writeln!(out, "REFERENCES: {}", input.references);
        }
        if let Some(audio) = input.audio {
            let _ = writeln!(out, "SOUND: {}", if audio { "needed" } else { "off" });
        }
        if let Some(budget) = input.budget_usd {
            let _ = writeln!(out, "BUDGET: ${budget:.2} per job");
        }
        out.push_str("\nMODELS\n");
        for model in self.eligible {
            let usd = quote(input, model);
            let _ = writeln!(
                out,
                "- {} | {} by {} | {} | {} | ${usd:.4} for this job",
                model.id,
                model.name,
                model.lab,
                model.tags.join(", "),
                model.best_for.as_deref().unwrap_or("general use"),
            );
        }
        out
    }
}

/// Words in a shot that point at a tag, beyond the tag's own name.
const TAG_HINTS: &[(&str, &[&str])] = &[
    (
        "audio",
        &["sound", "dialogue", "talk", "says", "voice", "music", "sfx"],
    ),
    (
        "realism",
        &[
            "real",
            "realistic",
            "photo",
            "footage",
            "documentary",
            "phone",
        ],
    ),
    ("long", &["long", "minute", "story"]),
    ("4k", &["4k", "sharp", "detail", "cinema"]),
    (
        "image-to-video",
        &["photo", "picture", "frame", "still", "animate"],
    ),
    ("budget", &["cheap", "draft", "test", "quick"]),
    (
        "text",
        &["text", "sign", "logo", "poster", "label", "typography"],
    ),
    ("vector", &["vector", "logo", "icon", "svg", "flat"]),
    ("portrait", &["face", "portrait", "selfie", "person"]),
];

/// The tags of `model` the shot asks for, by name or by hint word.
fn matched_tags<'m>(prompt: &str, model: &'m CatalogModel) -> Vec<&'m str> {
    let words: Vec<String> = prompt
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    model
        .tags
        .iter()
        .filter(|tag| {
            words.iter().any(|word| word == *tag)
                || TAG_HINTS
                    .iter()
                    .find(|(name, _)| name == tag)
                    .is_some_and(|(_, hints)| {
                        hints.iter().any(|hint| words.iter().any(|w| w == hint))
                    })
        })
        .map(String::as_str)
        .collect()
}

/// The ranking when the model is not available: tags the shot asks for, then featured models,
/// then price. Deterministic, so the same shot always gets the same picks.
#[must_use]
pub fn fallback_ranking(input: &AdviseInput, eligible: &[&'static CatalogModel]) -> Vec<Pick> {
    let mut scored: Vec<(i64, f64, &CatalogModel, Vec<&str>)> = eligible
        .iter()
        .map(|model| {
            let tags = matched_tags(&input.prompt, model);
            let usd = quote(input, model);
            let tag_points = i64::try_from(tags.len()).unwrap_or(0) * 12;
            let score = 55 + tag_points + if model.featured { 10 } else { 0 };
            (score, usd, *model, tags)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.id.cmp(&b.2.id))
    });
    scored
        .into_iter()
        .take(MAX_PICKS)
        .map(|(score, usd, model, tags)| {
            let reason = if tags.is_empty() {
                model.best_for.as_deref().map_or_else(
                    || format!("{} at ${usd:.2} for this job.", model.name),
                    |best| format!("{best}."),
                )
            } else {
                format!("Matches what the shot needs: {}.", tags.join(", "))
            };
            Pick {
                model: model.id.clone(),
                fit: u8::try_from(score.clamp(0, 100)).unwrap_or(100),
                reason,
                usd: round_usd(usd),
            }
        })
        .collect()
}

fn round_usd(usd: f64) -> f64 {
    (usd * 1_000_000.0).round() / 1_000_000.0
}

/// The model's picks, kept only where they name an eligible model, once each.
#[must_use]
pub fn picks_from(
    input: &AdviseInput,
    eligible: &[&'static CatalogModel],
    wire: WireAdvice,
) -> Vec<Pick> {
    let mut out: Vec<Pick> = Vec::new();
    for pick in wire.picks {
        let Some(model) = eligible.iter().find(|model| model.id == pick.model) else {
            continue;
        };
        if out.iter().any(|seen| seen.model == model.id) {
            continue;
        }
        let usd = quote(input, model);
        let reason = pick.reason.split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(Pick {
            model: model.id.clone(),
            fit: u8::try_from(pick.fit.clamp(0, 100)).unwrap_or(0),
            reason,
            usd: round_usd(usd),
        });
        if out.len() == MAX_PICKS {
            break;
        }
    }
    out
}

/// The cheapest eligible model, inside the budget when there is one.
fn budget_pick(
    input: &AdviseInput,
    eligible: &[&'static CatalogModel],
    ranked: &[Pick],
) -> Option<Pick> {
    let mut priced: Vec<(f64, &CatalogModel)> = eligible
        .iter()
        .map(|model| (quote(input, model), *model))
        .filter(|(usd, _)| input.budget_usd.is_none_or(|budget| *usd <= budget))
        .collect();
    priced.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let (usd, model) = priced.first().copied()?;
    let known = ranked.iter().find(|pick| pick.model == model.id);
    Some(Pick {
        model: model.id.clone(),
        fit: known.map_or(50, |pick| pick.fit),
        reason: known.map_or_else(
            || format!("The lowest price for this job: ${usd:.2}."),
            |pick| pick.reason.clone(),
        ),
        usd: round_usd(usd),
    })
}

/// Rank the models that can do the job by tags and price, with no model call. The Brief's planner
/// uses this: it is a model already, and a second one per shot would double the wait.
#[must_use]
pub fn advise_offline(input: &AdviseInput) -> Advice {
    let (eligible, excluded) = screen(input);
    let picks = fallback_ranking(input, &eligible);
    let budget = budget_pick(input, &eligible, &picks);
    Advice {
        picks,
        budget_pick: budget,
        excluded,
        ranked_by: "tags",
    }
}

/// Rank the models that can do the job. Never fails: a failed model call falls back to
/// [`fallback_ranking`].
pub async fn advise(chat: &dyn ChatProvider, input: &AdviseInput) -> Advice {
    let (eligible, excluded) = screen(input);
    if eligible.is_empty() {
        return Advice {
            picks: Vec::new(),
            budget_pick: None,
            excluded,
            ranked_by: "tags",
        };
    }
    let prompt = AdvisePrompt {
        input,
        eligible: &eligible,
    };
    let asked = match chat.complete_json(&prompt.request()).await {
        Ok(reply) => parse_reply::<AdvisePrompt<'_>>(&reply.value)
            .map(|wire| picks_from(input, &eligible, wire)),
        Err(error) => Err(AgentError::from(error)),
    };
    let (picks, ranked_by) = match asked {
        Ok(picks) if !picks.is_empty() => (picks, "model"),
        Ok(_) => (fallback_ranking(input, &eligible), "tags"),
        Err(error) => {
            tracing::warn!(%error, "the advisor's model call failed; ranking by tags and price");
            (fallback_ranking(input, &eligible), "tags")
        }
    };
    let budget = budget_pick(input, &eligible, &picks);
    Advice {
        picks,
        budget_pick: budget,
        excluded,
        ranked_by,
    }
}

// ── the Director ────────────────────────────────────────────────────────────

/// The Twist meter's levels, as `TWIST_LEVELS` in `apps/web/src/data/director.ts` names them.
pub const TWIST_LABELS: [&str; 4] = [
    "Expected",
    "Out of place",
    "Out of place, with attitude",
    "Out of place, with feeling",
];

/// A cast member the customer attached, by label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastRef {
    pub label: String,
    pub description: String,
}

/// A take to do again: the prompt it was made with, and what to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub prompt: String,
    pub notes: String,
}

/// What "Write it for me" is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeInput {
    pub idea: String,
    /// Revise a take rather than write from the idea alone.
    pub revision: Option<Revision>,
    /// `Video` or `Image`: the two Director forms.
    pub kind: ModelKind,
    /// The chosen look's prompt text. Added after the fields, never rewritten.
    pub look: Option<String>,
    /// The chosen camera moves' prompt texts.
    pub moves: Vec<String>,
    pub cast: Vec<CastRef>,
    pub seconds: Option<u32>,
}

/// How surprising the idea is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Twist {
    pub level: u8,
    pub label: &'static str,
    pub why: String,
    pub raise: String,
}

/// What compose answers: the fields, the prompt they render to, and the Twist meter.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Composed {
    pub fields: Value,
    pub prompt: String,
    pub twist: Twist,
}

/// Expand an idea into Director fields.
#[derive(Debug, Clone)]
pub struct ComposePrompt<'a> {
    pub input: &'a ComposeInput,
}

fn twist_schema() -> Value {
    object(vec![
        (
            "level",
            integer(
                "0 Expected, 1 Out of place, 2 Out of place with attitude, 3 Out of place with \
                 feeling.",
                0,
                3,
            ),
        ),
        (
            "why",
            text("Why the idea sits at that level, in one sentence."),
        ),
        (
            "raise",
            text(
                "One concrete change that would raise it a level. At level 3, one that sharpens it.",
            ),
        ),
    ])
}

impl Prompt for ComposePrompt<'_> {
    type Output = Value;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "lab_director_v1";

    fn schema(&self) -> Value {
        if self.input.kind == ModelKind::Image {
            return object(vec![
                ("shot", text("Lens, framing and camera angle.")),
                ("subject", text("The subject and what it is doing.")),
                ("place", text("Where it is.")),
                (
                    "light",
                    text("The light: source, direction, colour, time of day."),
                ),
                (
                    "surface",
                    text("Texture details: skin, fabric, material, wear."),
                ),
                ("mood", text("The feeling the image leaves.")),
                ("twist", twist_schema()),
            ]);
        }
        let labels: Vec<&str> = self
            .input
            .cast
            .iter()
            .map(|cast| cast.label.as_str())
            .chain(std::iter::once(""))
            .collect();
        object(vec![
            (
                "goal",
                text("What the clip must make the viewer feel or do, in one line."),
            ),
            (
                "cast",
                list(
                    "Everyone on screen.",
                    object(vec![
                        (
                            "label",
                            json!({"type": "string", "enum": labels,
                                   "description": "The attached reference this is, or empty."}),
                        ),
                        ("role", text("Who they are in the clip.")),
                        (
                            "description",
                            text("How they look: age, build, clothes, hair."),
                        ),
                        ("voice", text("How they sound, or empty if silent.")),
                    ]),
                    0,
                    6,
                ),
            ),
            ("set", text("The location, its props and the time of day.")),
            (
                "beats",
                list(
                    "What happens, in order, with timecodes such as 0-2s.",
                    object(vec![
                        ("at", text("The timecode, e.g. 0-2s.")),
                        ("action", text("What happens in that span.")),
                    ]),
                    1,
                    8,
                ),
            ),
            (
                "look",
                text("Style notes: film stock, grade, texture. Not the chosen look."),
            ),
            (
                "camera",
                text("Framing and lens. Not the chosen camera moves."),
            ),
            (
                "sound",
                object(vec![
                    ("dialogue", text("Each line in quotes, with its delivery.")),
                    ("sfx", text("Each effect with the surface that makes it.")),
                    (
                        "music",
                        text("Genre, tempo in BPM and key, or empty for none."),
                    ),
                ]),
            ),
            (
                "continuity",
                text("Who is where, left and right, and accents that must hold across cuts."),
            ),
            ("twist", twist_schema()),
        ])
    }

    fn system(&self) -> String {
        let form = if self.input.kind == ModelKind::Image {
            "an image prompt: shot, subject and action, place, light, surface and mood"
        } else {
            "a video prompt: goal, cast, set, timecoded beats, look, camera, sound (dialogue with \
             delivery, effects with the surface hit, music with BPM and key) and continuity"
        };
        format!(
            "You are a film director writing {form} from a one-line idea. The fields are \
             rendered into the prompt an AI model receives, so every field is concrete and \
             visible.\n\nRULES\n- Keep the idea. Add detail; never change what it is about.\n- \
             Write plain physical description a camera can see and a microphone can hear. No \
             adjectives without a noun to hang on.\n- Beats fit the length given and are \
             timecoded from 0s.\n- An attached cast member keeps its label and its description; \
             add role and voice.\n- Leave the chosen look and camera moves out of the look and \
             camera fields: they are added after.\n- Score the idea on the Twist meter: 0 \
             Expected (the subject where it belongs), 1 Out of place, 2 Out of place with \
             attitude (styling or gesture), 3 Out of place with feeling (an emotion the viewer \
             did not expect). Give one way to raise it.\n- When a current prompt and notes on \
             its take are given, write that prompt again as fields: make every change the notes \
             ask for, and keep everything they do not mention. The current prompt may end with \
             the chosen look and camera moves; leave those out too."
        )
    }

    fn user(&self) -> String {
        let input = self.input;
        let mut out = format!("IDEA: {}\n", input.idea.trim());
        if let Some(revision) = &input.revision {
            let _ = writeln!(
                out,
                "CURRENT PROMPT:\n{}\nNOTES ON ITS TAKE: {}",
                revision.prompt.trim(),
                revision.notes.trim()
            );
        }
        if let Some(seconds) = input.seconds {
            let _ = writeln!(out, "LENGTH: {seconds} s");
        }
        if !input.cast.is_empty() {
            out.push_str("CAST ATTACHED\n");
            for cast in &input.cast {
                let _ = writeln!(out, "- {}: {}", cast.label, cast.description.trim());
            }
        }
        if let Some(look) = &input.look {
            let _ = writeln!(
                out,
                "CHOSEN LOOK (added after, do not repeat): {}",
                look.trim()
            );
        }
        if !input.moves.is_empty() {
            let _ = writeln!(
                out,
                "CHOSEN CAMERA MOVES (added after, do not repeat): {}",
                input.moves.join(" | ")
            );
        }
        out
    }
}

/// One line: whitespace collapsed.
pub(crate) fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A sentence: one line, a capital first, a full stop last when it has no end mark.
pub(crate) fn sentence(text: &str) -> String {
    let flat = line(text);
    let mut chars = flat.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let capped: String = first.to_uppercase().chain(chars).collect();
    let ends = capped
        .trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')', ']'])
        .ends_with(['.', '!', '?', '\u{2026}']);
    if ends { capped } else { format!("{capped}.") }
}

pub(crate) fn sentences(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| sentence(part))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn section(out: &mut Vec<String>, name: &str, body: &str) {
    if !body.is_empty() {
        out.push(format!("{name}: {body}"));
    }
}

fn list_section(out: &mut Vec<String>, name: &str, items: &[String]) {
    let kept: Vec<&String> = items.iter().filter(|item| !item.is_empty()).collect();
    if !kept.is_empty() {
        let mut block = format!("{name}:");
        for item in kept {
            let _ = write!(block, "\n- {item}");
        }
        out.push(block);
    }
}

fn field<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// `A`, `B`, ... `Z`, `AA`: the label the Lab gives the reference attached at `index`.
#[must_use]
pub fn cast_label(index: usize) -> String {
    let mut n = index;
    let mut label = String::new();
    loop {
        let letter = char::from(b'A' + u8::try_from(n % 26).unwrap_or(0));
        label.insert(0, letter);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    label
}

/// The Director fields rendered into prompt text, in the order and wording `renderPrompt` in
/// `apps/web/src/lib/director.ts` uses, so the server and the Lab write the same prompt.
#[must_use]
pub fn render_prompt(
    kind: ModelKind,
    fields: &Value,
    look: Option<&str>,
    moves: &[String],
) -> String {
    let mut out = Vec::new();
    let look = look.unwrap_or_default();
    if kind == ModelKind::Image {
        section(&mut out, "Shot", &sentence(field(fields, "shot")));
        section(
            &mut out,
            "Subject & action",
            &sentence(field(fields, "subject")),
        );
        section(&mut out, "Place", &sentence(field(fields, "place")));
        section(&mut out, "Light", &sentence(field(fields, "light")));
        section(&mut out, "Surface", &sentence(field(fields, "surface")));
        section(&mut out, "Mood", &sentence(field(fields, "mood")));
        section(&mut out, "Look", &sentence(look));
        return out.join("\n");
    }
    section(&mut out, "Goal", &sentence(field(fields, "goal")));
    let cast: Vec<String> = fields["cast"].as_array().map_or_default(|cast| {
        cast.iter()
            .enumerate()
            .map(|(index, entry)| {
                let role = line(field(entry, "role"));
                let voice = line(field(entry, "voice"));
                let voice = if voice.is_empty() {
                    String::new()
                } else {
                    format!("Voice: {voice}")
                };
                let body = sentences(&[field(entry, "description"), &voice]);
                if role.is_empty() && body.is_empty() {
                    return String::new();
                }
                let label = Some(field(entry, "label"))
                    .filter(|label| !label.is_empty())
                    .map_or_else(|| cast_label(index), str::to_owned);
                let head = if role.is_empty() {
                    label
                } else {
                    format!("{label}, {role}")
                };
                if body.is_empty() {
                    head
                } else {
                    format!("{head}: {body}")
                }
            })
            .collect()
    });
    list_section(&mut out, "Cast", &cast);
    section(&mut out, "Set", &sentence(field(fields, "set")));
    let beats: Vec<String> = fields["beats"].as_array().map_or_default(|beats| {
        beats
            .iter()
            .map(|beat| {
                let at = line(field(beat, "at"));
                let action = sentence(field(beat, "action"));
                match (at.is_empty(), action.is_empty()) {
                    (_, true) => String::new(),
                    (true, false) => action,
                    (false, false) => format!("{at}: {action}"),
                }
            })
            .collect()
    });
    list_section(&mut out, "Beats", &beats);
    section(&mut out, "Look", &sentences(&[field(fields, "look"), look]));
    let mut camera: Vec<&str> = vec![field(fields, "camera")];
    camera.extend(moves.iter().map(String::as_str));
    section(&mut out, "Camera", &sentences(&camera));
    let sound = &fields["sound"];
    let sound: Vec<String> = [
        ("Dialogue", field(sound, "dialogue")),
        ("SFX", field(sound, "sfx")),
        ("Music", field(sound, "music")),
    ]
    .iter()
    .map(|(name, body)| {
        if line(body).is_empty() {
            String::new()
        } else {
            format!("{name}: {}", sentence(body))
        }
    })
    .collect();
    list_section(&mut out, "Sound", &sound);
    section(
        &mut out,
        "Continuity",
        &sentence(field(fields, "continuity")),
    );
    out.join("\n")
}

/// Write the fields for an idea and score its twist.
///
/// # Errors
///
/// [`AgentError`] from the model call: compose has no fallback, because the fields are the
/// model's writing.
pub async fn compose(
    chat: &dyn ChatProvider,
    input: &ComposeInput,
) -> Result<Composed, AgentError> {
    let reply = chat
        .complete_json(&ComposePrompt { input }.request())
        .await?;
    composed_from(input, &reply.value)
}

/// Read the model's fields: the twist split off, its label filled from the level.
///
/// # Errors
///
/// [`AgentError::Schema`] for a reply that is not an object.
pub fn composed_from(input: &ComposeInput, value: &Value) -> Result<Composed, AgentError> {
    let Some(object) = value.as_object() else {
        return Err(AgentError::Schema {
            task: ChatTask::ScriptWriting.as_str(),
            detail: "the director reply was not an object".to_owned(),
        });
    };
    let mut fields = object.clone();
    let twist = fields.remove("twist").unwrap_or(Value::Null);
    let level = twist["level"]
        .as_i64()
        .and_then(|level| u8::try_from(level.clamp(0, 3)).ok())
        .unwrap_or(0);
    let fields = Value::Object(fields);
    if render_prompt(input.kind, &fields, None, &[]).is_empty() {
        return Err(AgentError::Schema {
            task: ChatTask::ScriptWriting.as_str(),
            detail: "the director wrote no fields".to_owned(),
        });
    }
    let prompt = render_prompt(input.kind, &fields, input.look.as_deref(), &input.moves);
    Ok(Composed {
        fields,
        prompt,
        twist: Twist {
            level,
            label: TWIST_LABELS[usize::from(level)],
            why: line(field(&twist, "why")),
            raise: line(field(&twist, "raise")),
        },
    })
}

// ── Looks ───────────────────────────────────────────────────────────────────

/// A look written from a reference image, before it is saved.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LookDraft {
    pub name: String,
    pub summary: String,
    pub prompt: String,
    pub palette: Vec<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct WireLook {
    pub name: String,
    pub summary: String,
    pub camera: String,
    pub lens: String,
    pub stock: String,
    pub grade: String,
    pub light: String,
    pub palette: Vec<String>,
}

/// Read a look out of an image.
#[derive(Debug, Clone)]
pub struct LookPrompt<'a> {
    pub image_url: &'a str,
}

impl Prompt for LookPrompt<'_> {
    type Output = WireLook;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "lab_look_v1";

    fn schema(&self) -> Value {
        object(vec![
            ("name", text("A two to four word name for the look.")),
            ("summary", text("One line a person reads to recognise it.")),
            ("camera", text("The camera or device it looks shot on.")),
            ("lens", text("Focal length, aperture feel, distortion.")),
            (
                "stock",
                text("Film stock or sensor character: grain, halation, noise."),
            ),
            (
                "grade",
                text("The colour grade: contrast, saturation, colour cast."),
            ),
            (
                "light",
                text("The light: source, direction, hardness, colour."),
            ),
            (
                "palette",
                list(
                    "The dominant colours, as hex codes like #1a1a2e.",
                    json!({"type": "string", "pattern": "^#[0-9a-fA-F]{6}$"}),
                    3,
                    5,
                ),
            ),
        ])
    }

    fn system(&self) -> String {
        "You describe the visual style of an image so it can be applied to other shots. Describe \
         only the style: camera, lens, film stock, grade, light and colour. Never the subject, \
         the place or what happens. Plain physical terms a cinematographer uses; no sales words."
            .to_owned()
    }

    fn user(&self) -> String {
        "Describe the look of this image.".to_owned()
    }
}

/// The look's prompt text, from its parts.
#[must_use]
pub fn look_prompt(wire: &WireLook) -> String {
    sentences(&[
        &format!("Shot on {}", line(&wire.camera)),
        &line(&wire.lens),
        &line(&wire.stock),
        &line(&wire.grade),
        &line(&wire.light),
    ])
}

/// Keep the parts of the model's look that are well formed.
#[must_use]
pub fn look_from(wire: &WireLook) -> LookDraft {
    let palette: Vec<String> = wire
        .palette
        .iter()
        .map(|colour| colour.trim().to_ascii_lowercase())
        .filter(|colour| looptake_core::is_hex_color(colour))
        .take(5)
        .collect();
    LookDraft {
        name: line(&wire.name).chars().take(80).collect(),
        summary: line(&wire.summary).chars().take(280).collect(),
        prompt: look_prompt(wire).chars().take(2_000).collect(),
        palette,
    }
}

/// Write a look from an image.
///
/// # Errors
///
/// [`AgentError`] from the model call, or [`AgentError::Invalid`] when the reply holds no usable
/// look.
pub async fn look_from_image(
    chat: &dyn ChatProvider,
    image_url: &str,
) -> Result<LookDraft, AgentError> {
    let request = LookPrompt { image_url }.request().with_image(image_url);
    let reply = chat.complete_json(&request).await?;
    let wire = parse_reply::<LookPrompt<'_>>(&reply.value)?;
    let draft = look_from(&wire);
    if draft.name.is_empty() || draft.prompt.is_empty() {
        return Err(AgentError::Invalid("the look came back empty"));
    }
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::transcript;
    use looptake_providers::FakeChatProvider;

    fn shot() -> AdviseInput {
        AdviseInput {
            prompt: "Found-footage phone clip: a raccoon behind a café counter, talking to camera."
                .to_owned(),
            kind: Some(ModelKind::Video),
            seconds: Some(8),
            tier: Some("720p".to_owned()),
            references: 1,
            audio: Some(true),
            budget_usd: Some(1.0),
        }
    }

    #[test]
    fn hard_constraints_exclude_in_code_with_the_reason() {
        let (eligible, excluded) = screen(&shot());
        assert!(!eligible.is_empty());
        for model in &eligible {
            assert!(
                model.durations.is_empty() || model.durations.contains(&8),
                "{}",
                model.id
            );
            assert!(model.audio, "{} makes no sound", model.id);
            assert!(model.max_references >= 1, "{}", model.id);
        }
        let wan = excluded
            .iter()
            .find(|e| e.model == "alibaba/wan-2.6")
            .expect("wan 2.6 makes 5 or 10 s");
        assert_eq!(wan.reason, "Makes 5 or 10 s, not 8 s.");
        let quiet = excluded
            .iter()
            .find(|e| e.model == "minimax/hailuo-3-max")
            .expect("hailuo 3 max is silent");
        assert!(
            quiet.reason == "Makes no sound." || quiet.reason.starts_with("No 720p"),
            "{}",
            quiet.reason
        );
        assert_eq!(
            eligible.len() + excluded.len(),
            Catalog::get().of_kind(ModelKind::Video).count(),
            "every video model is either eligible or excluded"
        );
    }

    #[test]
    fn the_advise_prompt_is_what_it_says_it_is() {
        let input = shot();
        let (eligible, _) = screen(&input);
        let rendered = transcript(
            &AdvisePrompt {
                input: &input,
                eligible: &eligible,
            }
            .request(),
        );
        insta::assert_snapshot!("advise_prompt", rendered);
    }

    #[tokio::test]
    async fn the_model_ranks_only_eligible_models_once_each() {
        let input = shot();
        let (eligible, _) = screen(&input);
        let chat = FakeChatProvider::new();
        chat.push_json(
            ChatTask::ScriptWriting,
            json!({"picks": [
                {"model": eligible[0].id, "fit": 140, "reason": "  Strong   faces. "},
                {"model": "someone/else", "fit": 90, "reason": "Not listed."},
                {"model": eligible[0].id, "fit": 80, "reason": "Twice."},
            ]}),
        );
        let advice = advise(&chat, &input).await;
        assert_eq!(advice.ranked_by, "model");
        assert_eq!(advice.picks.len(), 1);
        assert_eq!(advice.picks[0].fit, 100, "clamped");
        assert_eq!(advice.picks[0].reason, "Strong faces.");
        assert!(advice.picks[0].usd > 0.0);
        let budget = advice.budget_pick.expect("a budget pick");
        assert!(budget.usd <= 1.0);
    }

    #[tokio::test]
    async fn a_failed_model_call_falls_back_to_tags_and_price() {
        let input = shot();
        let chat = FakeChatProvider::new();
        chat.push_json_error(
            ChatTask::ScriptWriting,
            looptake_providers::ProviderError::Unavailable {
                provider: "fake",
                status: 503,
                message: "down".to_owned(),
            },
        );
        let first = advise(&chat, &input).await;
        assert_eq!(first.ranked_by, "tags");
        assert!(!first.picks.is_empty());
        assert!(first.picks.len() <= MAX_PICKS);
        let (eligible, _) = screen(&input);
        assert_eq!(
            fallback_ranking(&input, &eligible),
            first.picks,
            "deterministic: the same shot ranks the same"
        );
        assert!(
            first.picks[0].reason.contains("audio") || first.picks[0].reason.contains("realism"),
            "{}",
            first.picks[0].reason
        );
    }

    #[tokio::test]
    async fn nothing_eligible_answers_with_the_exclusions_and_no_call() {
        let mut input = shot();
        input.seconds = Some(31);
        let chat = FakeChatProvider::new();
        let advice = advise(&chat, &input).await;
        assert!(advice.picks.is_empty());
        assert!(advice.budget_pick.is_none());
        assert!(!advice.excluded.is_empty());
        assert!(chat.call_for(ChatTask::ScriptWriting).is_none());
    }

    fn idea(kind: ModelKind) -> ComposeInput {
        ComposeInput {
            revision: None,
            idea: "A raccoon runs the late shift at a café".to_owned(),
            kind,
            look: Some("Shot on a phone at night, sodium light.".to_owned()),
            moves: vec!["The camera drifts as if handheld.".to_owned()],
            cast: vec![CastRef {
                label: "A".to_owned(),
                description: "A raccoon in a tiny green apron".to_owned(),
            }],
            seconds: Some(8),
        }
    }

    #[test]
    fn the_compose_prompts_are_what_they_say_they_are() {
        let video = idea(ModelKind::Video);
        insta::assert_snapshot!(
            "compose_video_prompt",
            transcript(&ComposePrompt { input: &video }.request())
        );
        let image = idea(ModelKind::Image);
        insta::assert_snapshot!(
            "compose_image_prompt",
            transcript(&ComposePrompt { input: &image }.request())
        );
        let revised = ComposeInput {
            revision: Some(Revision {
                prompt: "Goal: A raccoon closes the café.\nBeats:\n- 0-8s: He wipes the counter."
                    .to_owned(),
                notes: "Open on his face, not the counter. He should talk to the camera."
                    .to_owned(),
            }),
            ..idea(ModelKind::Video)
        };
        let user = ComposePrompt { input: &revised }.user();
        assert!(
            user.contains("CURRENT PROMPT:\nGoal: A raccoon closes the café.")
                && user.contains("NOTES ON ITS TAKE: Open on his face"),
            "{user}"
        );
    }

    #[test]
    fn composed_fields_render_the_prompt_the_lab_renders() {
        let reply = json!({
            "goal": "make the viewer laugh, then feel for him",
            "cast": [{"label": "A", "role": "barista", "description": "a raccoon in a tiny green apron",
                      "voice": "dry, tired"}],
            "set": "a closing café at 1am, chairs on tables",
            "beats": [{"at": "0-2s", "action": "he wipes the counter"},
                      {"at": "2-8s", "action": "he looks at the camera and sighs"}],
            "look": "",
            "camera": "eye level, 28mm",
            "sound": {"dialogue": "\"Last one, I promise.\" (quiet)", "sfx": "cloth on steel", "music": ""},
            "continuity": "he stays left of the till",
            "twist": {"level": 9, "why": "A raccoon at work, with a feeling.", "raise": "Make it his last shift."}
        });
        let composed = composed_from(&idea(ModelKind::Video), &reply).expect("composed");
        assert_eq!(composed.twist.level, 3, "clamped");
        assert_eq!(composed.twist.label, "Out of place, with feeling");
        assert!(
            composed.fields.get("twist").is_none(),
            "the twist is split off"
        );
        insta::assert_snapshot!("composed_video_render", composed.prompt);
        assert!(
            composed_from(&idea(ModelKind::Video), &json!({"twist": {"level": 1}})).is_err(),
            "a reply with no fields is a failure, not an empty prompt"
        );
    }

    #[test]
    fn the_look_prompt_is_what_it_says_it_is() {
        let request = LookPrompt {
            image_url: "https://cdn.looptake.com/ref/night.jpg",
        }
        .request()
        .with_image("https://cdn.looptake.com/ref/night.jpg");
        insta::assert_snapshot!("look_prompt", transcript(&request));
    }

    #[test]
    fn a_look_keeps_only_hex_colours() {
        let wire = WireLook {
            name: "Sodium night".to_owned(),
            summary: "Orange street light on wet asphalt.".to_owned(),
            camera: "an old phone".to_owned(),
            lens: "wide, slight barrel distortion".to_owned(),
            stock: "heavy noise in the shadows".to_owned(),
            grade: "crushed blacks, orange cast".to_owned(),
            light: "sodium lamps from above".to_owned(),
            palette: vec![
                "#FF8A00".to_owned(),
                "orange".to_owned(),
                "#1a1a2e".to_owned(),
            ],
        };
        let draft = look_from(&wire);
        assert_eq!(draft.palette, ["#ff8a00", "#1a1a2e"]);
        assert_eq!(
            draft.prompt,
            "Shot on an old phone. Wide, slight barrel distortion. Heavy noise in the shadows. \
             Crushed blacks, orange cast. Sodium lamps from above."
        );
    }

    #[test]
    fn cast_labels_run_a_to_z_then_aa() {
        assert_eq!(cast_label(0), "A");
        assert_eq!(cast_label(25), "Z");
        assert_eq!(cast_label(26), "AA");
    }

    #[test]
    fn the_twist_labels_mirror_the_site() {
        let site = include_str!("../../../apps/web/src/data/director.ts");
        for (level, label) in TWIST_LABELS.iter().enumerate() {
            assert!(
                site.contains(&format!("level: {level}, label: '{label}'"))
                    || site.contains(&format!("level: {level},\n    label: '{label}'")),
                "level {level} is not `{label}` on the site"
            );
        }
    }
}
