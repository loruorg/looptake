//! The Lab: every catalog model at the provider's price plus the markup.
//!
//! `GET /models` is the catalog and needs no credential: the provider's list prices, with
//! the provider's prices, which are what a job uses of a plan. A run is one prompt across one to six models of one kind; each
//! model is an item, quoted from the catalog with the markup, held at 1.5 times the quote before
//! the work and settled by the worker at the provider's receipt plus the markup. A dub is one
//! item per target language on its one speech model. Voice change and dubbing chain several
//! models, so their quote is an estimate from the source length and the bill is the sum of the
//! receipts plus the markup. A caption run transcribes and burns a clip, or burns lines its
//! caller edited for nothing; a remix or face swap is quoted for the clip it reads and the clip
//! it makes. A lip-sync or re-sync is quoted for the speech it animates, and a script's speech
//! first. Items past the team's parallel-job limit wait as `queued`; the worker starts them in
//! order.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use std::collections::BTreeMap;

use looptake_core::catalog::{
    Catalog, CatalogModel, DEFAULT_TRANSCRIBE_MODEL, ModelKind, QuoteInput,
};
use looptake_core::clip_tools::{
    CLIP_TOOL_MODEL, ClipEdit, ClipEditError, Fit, Frame, Grade, MAX_CLIP_TOOL_SECONDS, SoundEdit,
};
use looptake_core::image_tools::Light;
use looptake_core::lab::{
    DEFAULT_SPEECH_MODEL, FACESWAP_CONSENT, MAX_CAPTION_SECONDS, MAX_REMIX_SECONDS, RESYNC_PROMPT,
    RemixMode, SPEECH_CHARS_PER_SECOND,
};
use looptake_core::subtitles::{SubtitleLook, SubtitleSize, SubtitleStyle, WireLine};
use looptake_core::{CaptionPlacement, LabKind, UsageKind, WorkspaceId};
use looptake_db::lab::{
    ITEM_REF_KIND, ItemStatus, LabItem, LabRun, NewLabItem, NewLabRun, PURPOSE_FINISH, PURPOSE_RUN,
    RunWithItems,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid, Query, Scoped};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::{LAB_QUEUE_METRIC, LabItemReservation, LabReservation, Reservation};

/// The most models one run compares.
pub const MAX_MODELS: usize = 6;

/// The longest prompt a run takes, in characters. The Lab renders Director fields, a look and
/// camera moves into it, so it runs long.
pub const MAX_PROMPT_CHARS: usize = 8_000;

/// Room a remix or face swap keeps in its prompt for its own instruction.
const MAX_TOOL_PROMPT_CHARS: usize = 500;

/// The most items a team may have queued or running at once. Past the parallel-job limit items
/// wait their turn; this only bounds how long the line gets.
pub const MAX_QUEUED_ITEMS: u32 = 100;

/// How long a caller with a full queue is told to wait before trying again, in seconds.
pub const QUEUE_RETRY_AFTER_SECS: u64 = 30;

/// The longest source clip an edit or upscale run is quoted for, in seconds.
pub const MAX_SOURCE_SECONDS: u32 = 120;

/// Words per second a talking photo speaks, for quoting a script with no stated length.
const AVATAR_WORDS_PER_SECOND: usize = 2;

/// The hold on every item, as a multiple of its quote.
pub const HOLD_FACTOR: f64 = 1.5;

// ── the catalog ─────────────────────────────────────────────────────────────

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFilter {
    pub kind: Option<String>,
    pub tag: Option<String>,
    /// `true`: only the models a configured provider serves now.
    pub available: Option<bool>,
}

/// `GET /models`: the catalog and the models an admin added, filtered. Public: prices are
/// published. Rates are the provider's; a team pays them times `1 + markup`, as
/// `POST /models/quote` answers. `available` says whether a provider this instance has set up
/// serves the model now; the app offers only those.
pub async fn models(
    State(state): State<AppState>,
    Query(filter): Query<ModelFilter>,
) -> Result<Response, ApiError> {
    let kind = filter
        .kind
        .as_deref()
        .map(|raw| {
            raw.parse::<ModelKind>().map_err(|_| {
                ApiError::Invalid(
                    "`kind` must be video, edit, avatar, upscale, image, speech, transcription or \
                     music.",
                )
            })
        })
        .transpose()?;
    let catalog = Catalog::get();
    let custom = state.router.custom_models();
    let models: Vec<Value> = catalog
        .models
        .iter()
        .chain(custom.iter().map(AsRef::as_ref))
        .filter(|model| kind.is_none_or(|kind| model.kind == kind))
        .filter(|model| filter.tag.as_deref().is_none_or(|tag| model.has_tag(tag)))
        .filter_map(|model| {
            let available = state.router.available(&model.id, None);
            if filter.available == Some(true) && !available {
                return None;
            }
            let mut entry = serde_json::to_value(model).ok()?;
            entry["available"] = Value::Bool(available);
            Some(entry)
        })
        .collect();
    Ok(ok(json!({
        "source": catalog.source,
        "syncedAt": catalog.synced_at,
        "models": models,
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuoteBody {
    pub model: Option<String>,
    pub tier: Option<String>,
    pub seconds: Option<u32>,
    pub audio: Option<bool>,
    pub count: Option<u32>,
    pub characters: Option<u32>,
    pub images: Option<u32>,
}

/// The most characters a speech quote is asked for.
pub const MAX_QUOTE_CHARACTERS: u32 = 100_000;

/// `POST /models/quote`: what one job would take of the team's period (and in which lane), or,
/// with billing off, what it costs at the provider.
pub async fn quote(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Body(body): Body<QuoteBody>,
) -> Result<Response, ApiError> {
    let model = catalog_model(body.model.as_deref())?;
    let tier = match body.tier.as_deref() {
        Some(tier) if !model.has_tier(tier) => {
            return Err(ApiError::Invalid("`tier` is not one this model offers."));
        }
        Some(tier) => tier.to_owned(),
        None => model.default_tier().to_owned(),
    };
    if body
        .characters
        .is_some_and(|characters| !(1..=MAX_QUOTE_CHARACTERS).contains(&characters))
    {
        return Err(ApiError::Invalid("`characters` must be from 1 to 100000."));
    }
    let input = QuoteInput {
        tier: Some(tier.clone()),
        seconds: body.seconds,
        audio: body.audio,
        count: body.count,
        characters: body.characters,
        images: body.images,
    };
    let micros = looptake_core::quote_micros(model, &input);
    let (allowance, terms) = common::terms(&state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    let lane = allowance.lane(
        &looptake_core::UsageJob {
            model: &model.id,
            tier: &tier,
            seconds: body.seconds,
            count: body.count.unwrap_or(1),
        },
        false,
    );
    Ok(ok(json!({
        "model": model.id,
        "tier": tier,
        // Whether the provider bills by token or by the second of speech: the receipt decides.
        "priceIsEstimate": model.price.estimate,
        "usage": reading.meter.estimate(micros, lane),
    })))
}

/// What a run holds for a quote of `micros`: half as much again, for every model, as
/// `estimateRun` in `apps/web/src/lib/director.ts` shows it. Token billing and minimum billing on
/// short clips can both put the receipt above the list price; the item settles at the receipt and
/// the rest goes back.
#[must_use]
pub fn reserve_for(usd: f64) -> i64 {
    looptake_core::hold_for(looptake_core::micros_for_usd(usd))
}

fn catalog_model(id: Option<&str>) -> Result<&'static CatalogModel, ApiError> {
    let id = id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or(ApiError::Invalid("`model` is required."))?;
    Catalog::get().model(id).ok_or(ApiError::Invalid(
        "`model` is not in the catalog. GET /models lists every model.",
    ))
}

// ── runs ────────────────────────────────────────────────────────────────────

/// One line of a multi-speaker speech run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Turn {
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateRun {
    pub kind: Option<String>,
    pub prompt: Option<String>,
    pub models: Option<Vec<String>>,
    pub draft: Option<bool>,
    pub tier: Option<String>,
    pub seconds: Option<u32>,
    pub aspect_ratio: Option<String>,
    pub audio: Option<bool>,
    pub count: Option<u32>,
    /// Any JSON number, so a seed out of range hears why rather than "not valid JSON".
    pub seed: Option<serde_json::Number>,
    pub references: Option<Vec<String>>,
    pub first_frame: Option<String>,
    pub last_frame: Option<String>,
    pub source_video_url: Option<String>,
    pub source_audio_url: Option<String>,
    pub source_language: Option<String>,
    pub voice: Option<String>,
    pub voices: Option<BTreeMap<String, String>>,
    pub instructions: Option<String>,
    pub voice_url: Option<String>,
    pub turns: Option<Vec<Turn>>,
    pub languages: Option<Vec<String>>,
    pub clone_voice: Option<bool>,
    pub subtitles: Option<bool>,
    pub style: Option<String>,
    pub bpm: Option<u32>,
    pub key: Option<String>,
    pub audio_url: Option<String>,
    pub mode: Option<String>,
    pub captions: Option<CaptionsBody>,
    pub lines: Option<Vec<WireLine>>,
    pub consent: Option<bool>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub fit: Option<String>,
    pub position: Option<f64>,
    pub speed: Option<f64>,
    pub preset: Option<String>,
    pub clips: Option<Vec<String>>,
    pub on_beat: Option<bool>,
    pub source_image_url: Option<String>,
    pub script: Option<String>,
    pub speech_model: Option<String>,
    pub audio_seconds: Option<u32>,
    pub frame_seconds: Option<f64>,
    pub resync_lips: Option<bool>,
    pub workspace_id: Option<WorkspaceId>,
}

/// A caption run's look, each part optional: the style's own colours, at the bottom, medium.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionsBody {
    pub style: Option<String>,
    pub position: Option<String>,
    pub size: Option<String>,
    pub color: Option<String>,
    pub accent: Option<String>,
}

/// The largest seed every seeded model takes: a signed 32-bit integer. Seedream refuses more.
pub const MAX_SEED: u64 = 2_147_483_647;

/// The longest recording or clip a voice change or a dub works on, in seconds.
pub const MAX_AUDIO_SOURCE_SECONDS: u32 = 300;

/// The longest recording a portrait or a clip is lip-synced to, in seconds, and the longest clip
/// a re-sync or a dub that re-syncs lips works on.
pub const MAX_LIPSYNC_SECONDS: u32 = 120;

/// The longest script a lip-sync or re-sync speaks first, in characters: about
/// [`MAX_LIPSYNC_SECONDS`] of speech.
pub const MAX_SCRIPT_CHARS: usize = (MAX_LIPSYNC_SECONDS * SPEECH_CHARS_PER_SECOND) as usize;

/// The most turns a multi-speaker run takes, and the fewest.
pub const MAX_TURNS: usize = 40;
const MIN_TURNS: usize = 2;
/// The longest turn, in characters.
const MAX_TURN_CHARS: usize = 2_000;
/// The longest speaker name.
const MAX_SPEAKER_CHARS: usize = 40;
/// The longest delivery instruction, in characters.
pub const MAX_INSTRUCTIONS_CHARS: usize = 500;
/// The most languages one dub makes.
pub const MAX_LANGUAGES: usize = 6;
const MAX_STYLE_CHARS: usize = 200;
const MAX_KEY_CHARS: usize = 20;
/// Tempos a music run takes.
pub const BPM_RANGE: std::ops::RangeInclusive<u32> = 40..=240;

/// What a lip-sync run asks of the portrait when the caller asks nothing.
pub const LIPSYNC_PROMPT: &str = "Talk to the camera with small, natural nods.";

/// A random seed in `0..=MAX_SEED`.
#[must_use]
pub fn random_seed(entropy: &dyn looptake_core::Entropy) -> u64 {
    let mut bytes = [0_u8; 4];
    entropy.fill(&mut bytes);
    u64::from(u32::from_le_bytes(bytes)) & MAX_SEED
}

/// A seed the caller set, or 400 when it is not a whole number in `0..=MAX_SEED`.
fn seed_of(seed: Option<&serde_json::Number>) -> Result<Option<u64>, ApiError> {
    seed.map(|seed| {
        seed.as_u64()
            .filter(|seed| *seed <= MAX_SEED)
            .ok_or(ApiError::Invalid(
                "`seed` must be a whole number from 0 to 2147483647.",
            ))
    })
    .transpose()
}

/// What a run asks every model for, checked against the catalog. Stored as the run's `params`.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSpec {
    pub kind: LabKind,
    pub prompt: String,
    pub draft: bool,
    /// The tier asked for. `None` uses each model's draft or default tier.
    pub tier: Option<String>,
    pub seconds: Option<u32>,
    pub aspect_ratio: Option<String>,
    pub audio: Option<bool>,
    pub count: Option<u32>,
    pub seed: Option<u64>,
    pub references: Vec<String>,
    pub first_frame: Option<String>,
    pub last_frame: Option<String>,
    pub source_video_url: Option<String>,
    /// The picture an image tool works on.
    pub source_image_url: Option<String>,
    /// The sound a run asks for: see [`AudioSpec`].
    pub sound: AudioSpec,
    /// What a caption, remix, face swap or clip or image tool asks for: see [`ToolSpec`].
    pub tools: ToolSpec,
}

/// What a speech, voice change, music, dub or lip-sync run asks beyond the common fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioSpec {
    pub source_audio_url: Option<String>,
    pub source_language: Option<String>,
    pub voice: Option<String>,
    pub voices: BTreeMap<String, String>,
    pub instructions: Option<String>,
    pub voice_url: Option<String>,
    pub turns: Vec<Turn>,
    pub languages: Vec<String>,
    pub clone_voice: Option<bool>,
    pub subtitles: bool,
    pub style: Option<String>,
    pub bpm: Option<u32>,
    pub key: Option<String>,
    pub audio_url: Option<String>,
    /// Words a speech model says first, for a lip-sync or re-sync, in place of `audio_url`.
    pub script: Option<String>,
    /// The speech model that says `script`: the caller's, else [`DEFAULT_SPEECH_MODEL`]. `None`
    /// without a script.
    pub speech_model: Option<String>,
    /// A re-sync recording's length, in seconds.
    pub audio_seconds: Option<u32>,
    /// The time of the frame a re-sync animates, in milliseconds from the start. `None`: the
    /// worker picks one.
    pub frame_ms: Option<u32>,
    /// A dub re-syncs the speaker's lips to each language.
    pub resync_lips: bool,
}

/// What a caption, remix, face swap or clip or image tool run asks beyond the common fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolSpec {
    /// What a clip tool does to its clip.
    pub edit: Option<ClipEdit>,
    /// A relight's light preset.
    pub light: Option<Light>,
    /// How a remix remakes its clip.
    pub mode: Option<RemixMode>,
    /// How a caption run's captions look.
    pub look: Option<SubtitleLook>,
    /// A caption run's edited lines. Empty transcribes the clip.
    pub lines: Vec<WireLine>,
    /// When a face swap's caller agreed to [`FACESWAP_CONSENT`], RFC 3339.
    pub consent_at: Option<String>,
}

impl RunSpec {
    /// The run's stored `params`: everything a finish repeats, and the sound fields a run set.
    #[must_use]
    pub fn params(&self) -> Value {
        let mut params = json!({
            "tier": self.tier,
            "seconds": self.seconds,
            "aspectRatio": self.aspect_ratio,
            "audio": self.audio,
            "count": self.count,
            "seed": self.seed,
            "references": self.references,
            "firstFrame": self.first_frame,
            "lastFrame": self.last_frame,
            "sourceVideoUrl": self.source_video_url,
        });
        let sound = &self.sound;
        let mut set = |key: &str, value: Value| {
            if !value.is_null() {
                params[key] = value;
            }
        };
        set("sourceAudioUrl", json!(sound.source_audio_url));
        set("sourceLanguage", json!(sound.source_language));
        set("voice", json!(sound.voice));
        if !sound.voices.is_empty() {
            set("voices", json!(sound.voices));
        }
        set("instructions", json!(sound.instructions));
        set("voiceUrl", json!(sound.voice_url));
        if !sound.turns.is_empty() {
            set("turns", json!(sound.turns));
        }
        if !sound.languages.is_empty() {
            set("languages", json!(sound.languages));
        }
        set("cloneVoice", json!(sound.clone_voice));
        if sound.subtitles {
            set("subtitles", Value::Bool(true));
        }
        set("style", json!(sound.style));
        set("bpm", json!(sound.bpm));
        set("key", json!(sound.key));
        set("audioUrl", json!(sound.audio_url));
        set("sourceImageUrl", json!(self.source_image_url));
        let tools = &self.tools;
        set("edit", json!(tools.edit));
        set("preset", json!(tools.light));
        set("mode", json!(tools.mode));
        set("captions", json!(tools.look));
        if !tools.lines.is_empty() {
            set("lines", json!(tools.lines));
        }
        if let Some(at) = &tools.consent_at {
            set(
                "consent",
                json!({ "text": FACESWAP_CONSENT, "acceptedAt": at }),
            );
        }
        set("script", json!(sound.script));
        set("speechModel", json!(sound.speech_model));
        set("audioSeconds", json!(sound.audio_seconds));
        set(
            "frameSeconds",
            json!(sound.frame_ms.map(|ms| f64::from(ms) / 1_000.0)),
        );
        if sound.resync_lips {
            set("resyncLips", Value::Bool(true));
        }
        params
    }

    /// Read a stored run back into a spec.
    #[must_use]
    pub fn from_run(run: &LabRun) -> Self {
        let text = |key: &str| run.params[key].as_str().map(str::to_owned);
        let number = |key: &str| {
            run.params[key]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
        };
        let strings = |key: &str| -> Vec<String> {
            run.params[key].as_array().map_or_default(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
        };
        Self {
            kind: run.kind,
            prompt: run.prompt.clone(),
            draft: run.draft,
            tier: text("tier"),
            seconds: number("seconds"),
            aspect_ratio: text("aspectRatio"),
            audio: run.params["audio"].as_bool(),
            count: number("count"),
            seed: run.params["seed"].as_u64().filter(|seed| *seed <= MAX_SEED),
            references: strings("references"),
            first_frame: text("firstFrame"),
            last_frame: text("lastFrame"),
            source_video_url: text("sourceVideoUrl"),
            source_image_url: text("sourceImageUrl"),
            sound: AudioSpec {
                source_audio_url: text("sourceAudioUrl"),
                source_language: text("sourceLanguage"),
                voice: text("voice"),
                voices: serde_json::from_value(run.params["voices"].clone()).unwrap_or_default(),
                instructions: text("instructions"),
                voice_url: text("voiceUrl"),
                turns: serde_json::from_value(run.params["turns"].clone()).unwrap_or_default(),
                languages: strings("languages"),
                clone_voice: run.params["cloneVoice"].as_bool(),
                subtitles: run.params["subtitles"].as_bool().unwrap_or(false),
                style: text("style"),
                bpm: number("bpm"),
                key: text("key"),
                audio_url: text("audioUrl"),
                script: text("script"),
                speech_model: text("speechModel"),
                audio_seconds: number("audioSeconds"),
                frame_ms: run.params["frameSeconds"].as_f64().map(seconds_to_ms),
                resync_lips: run.params["resyncLips"].as_bool().unwrap_or(false),
            },
            tools: ToolSpec {
                edit: serde_json::from_value(run.params["edit"].clone()).ok(),
                light: text("preset").as_deref().and_then(Light::parse),
                mode: text("mode").as_deref().and_then(RemixMode::parse),
                look: serde_json::from_value(run.params["captions"].clone()).ok(),
                lines: serde_json::from_value(run.params["lines"].clone()).unwrap_or_default(),
                consent_at: run.params["consent"]["acceptedAt"]
                    .as_str()
                    .map(str::to_owned),
            },
        }
    }

    /// The tier `model` runs at for this spec, by the rule `tierFor` in
    /// `apps/web/src/lib/director.ts` uses: the draft tier under Draft, else the asked tier when the
    /// model prices exactly that, else the model's default.
    #[must_use]
    pub fn tier_for(&self, model: &CatalogModel) -> String {
        let priced = |tier: &str| model.price.rates.get(tier).is_some();
        if self.draft
            && let Some(draft) = model.draft.as_deref()
            && priced(draft)
        {
            return draft.to_owned();
        }
        match &self.tier {
            Some(tier) if priced(tier) => tier.clone(),
            _ => model.default_tier().to_owned(),
        }
    }

    /// Pictures the run sends to each model, which the quote counts: its references and frames.
    /// A lip-sync sends only its portrait and an image tool only the picture it edits. Mirrors
    /// `inputPictures` in `apps/web/src/lib/director.ts`.
    #[must_use]
    pub fn input_pictures(&self) -> u32 {
        let one = |url: &Option<String>| u32::from(url.is_some());
        match self.kind {
            LabKind::Lipsync => one(&self.first_frame),
            // The frame the worker takes from the clip.
            LabKind::Resync => 1,
            kind if kind.is_image_tool() => one(&self.source_image_url),
            _ => u32::try_from(self.references.len())
                .unwrap_or(u32::MAX)
                .saturating_add(one(&self.first_frame))
                .saturating_add(one(&self.last_frame)),
        }
    }

    /// Whether `model` generates sound in this run: where it can, unless the run turned it off.
    #[must_use]
    pub fn audio_for(&self, model: &CatalogModel) -> bool {
        model.audio && self.audio != Some(false)
    }

    /// Seconds `model` is quoted for.
    #[must_use]
    pub fn seconds_for(&self, model: &CatalogModel) -> Option<u32> {
        match model.kind {
            ModelKind::Avatar if self.kind == LabKind::Avatar => {
                Some(self.seconds.unwrap_or_else(|| script_seconds(&self.prompt)))
            }
            ModelKind::Image => None,
            _ => self.seconds,
        }
    }

    /// Characters a speech run says: the text or every turn, and the delivery instructions,
    /// which some models read out and bill too.
    #[must_use]
    pub fn characters(&self) -> u32 {
        let count = |text: &str| u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
        let instructions = self.sound.instructions.as_deref().map_or(0, count);
        let spoken = if self.sound.turns.is_empty() {
            count(&self.prompt)
        } else {
            self.sound
                .turns
                .iter()
                .map(|turn| {
                    count(&turn.text).saturating_add(turn.instructions.as_deref().map_or(0, count))
                })
                .fold(0_u32, u32::saturating_add)
        };
        spoken.saturating_add(instructions)
    }

    /// The catalog quote for one item of `model`, in USD, at the provider's price. Voice change and
    /// dubbing are estimates from the source length; see [`looptake_core::lab`].
    #[must_use]
    pub fn quote_usd_for(&self, model: &CatalogModel) -> f64 {
        let source = self.seconds.unwrap_or(1);
        match self.kind {
            LabKind::Speech => looptake_core::provider_usd(
                model,
                &QuoteInput {
                    characters: Some(self.characters()),
                    ..QuoteInput::default()
                },
            ),
            LabKind::Voice => looptake_core::lab::voice_change_usd(model, source),
            LabKind::Dub => {
                let lips = if self.sound.resync_lips {
                    looptake_core::lab::resync_dub_usd(source)
                } else {
                    0.0
                };
                looptake_core::lab::dub_usd(model, source) + lips
            }
            LabKind::Lipsync | LabKind::Resync => looptake_core::lab::lips_usd(
                model,
                &self.tier_for(model),
                self.spoken_seconds(),
                self.script_speech(),
            ),
            // Burning edited lines calls no model, and nor does a clip tool.
            LabKind::Caption if !self.tools.lines.is_empty() => 0.0,
            kind if kind.is_clip_tool() => 0.0,
            LabKind::Caption => looptake_core::lab::caption_usd(model, source),
            LabKind::Remix | LabKind::Faceswap => {
                looptake_core::lab::remix_usd(model, &self.tier_for(model), source)
            }
            LabKind::Music => looptake_core::provider_usd(
                model,
                &QuoteInput {
                    count: Some(1),
                    ..QuoteInput::default()
                },
            ),
            _ => {
                let input = QuoteInput {
                    tier: Some(self.tier_for(model)),
                    seconds: self.seconds_for(model),
                    audio: Some(self.audio_for(model)),
                    count: (model.kind == ModelKind::Image).then(|| self.count.unwrap_or(1).max(1)),
                    characters: None,
                    images: Some(self.input_pictures()),
                };
                looptake_core::provider_usd(model, &input)
            }
        }
    }

    /// Seconds of speech a lip-sync or re-sync animates: a script's, as long as it takes to say;
    /// else a re-sync recording's `audioSeconds`, or a lip-sync recording's `seconds`.
    #[must_use]
    pub fn spoken_seconds(&self) -> u32 {
        if let Some((_, characters)) = self.script_speech() {
            return looptake_core::lab::spoken_seconds(characters);
        }
        match self.kind {
            LabKind::Resync => self.sound.audio_seconds,
            _ => self.seconds,
        }
        .unwrap_or(1)
    }

    /// The speech model a lip-sync or re-sync script is said with, and the script's characters.
    /// `None` without a script.
    #[must_use]
    pub fn script_speech(&self) -> Option<(&'static CatalogModel, u32)> {
        let script = self.sound.script.as_deref()?;
        let model = Catalog::get().model(self.sound.speech_model.as_deref()?)?;
        Some((
            model,
            u32::try_from(script.chars().count()).unwrap_or(u32::MAX),
        ))
    }

    /// The stock voice `model` speaks in: its own pick from `voices`, else the run's `voice`
    /// where the model lists it, else the model's first. `None` when the run clones a voice.
    #[must_use]
    pub fn voice_for(&self, model: &CatalogModel) -> Option<String> {
        if self.clones(model) {
            return None;
        }
        self.sound
            .voices
            .get(&model.id)
            .cloned()
            .or_else(|| {
                self.sound
                    .voice
                    .clone()
                    .filter(|voice| model.has_voice(voice))
            })
            .or_else(|| model.default_voice().map(str::to_owned))
    }

    /// Whether `model` speaks in a cloned voice: the caller's recording, or for a dub the
    /// original speaker's (by default, where the model clones and no stock voice was chosen).
    #[must_use]
    pub fn clones(&self, model: &CatalogModel) -> bool {
        match self.kind {
            LabKind::Speech | LabKind::Voice => self.sound.voice_url.is_some(),
            LabKind::Dub => self
                .sound
                .clone_voice
                .unwrap_or(model.voice_cloning && self.sound.voice.is_none()),
            _ => false,
        }
    }

    /// The items a run makes: one per model, or for a dub one per language on its one model.
    /// Each carries what it asks beyond the run.
    #[must_use]
    pub fn slots<'a>(&self, models: &[&'a CatalogModel]) -> Vec<(&'a CatalogModel, Value)> {
        let sound_of = |model: &CatalogModel| -> serde_json::Map<String, Value> {
            let mut params = serde_json::Map::new();
            if !matches!(self.kind, LabKind::Speech | LabKind::Voice | LabKind::Dub) {
                return params;
            }
            if self.clones(model) {
                params.insert("clone".to_owned(), Value::Bool(true));
            } else if let Some(voice) = self.voice_for(model) {
                params.insert("voice".to_owned(), Value::from(voice));
            }
            params
        };
        if self.kind == LabKind::Dub {
            let Some(model) = models.first() else {
                return Vec::new();
            };
            return self
                .sound
                .languages
                .iter()
                .map(|language| {
                    let mut params = sound_of(model);
                    params.insert("language".to_owned(), Value::from(language.as_str()));
                    (*model, Value::Object(params))
                })
                .collect();
        }
        models
            .iter()
            .map(|model| (*model, Value::Object(sound_of(model))))
            .collect()
    }
}

/// Seconds a script takes to say, at least one.
pub(crate) fn script_seconds(script: &str) -> u32 {
    let words = script.split_whitespace().count();
    u32::try_from(words.div_ceil(AVATAR_WORDS_PER_SECOND).max(1)).unwrap_or(u32::MAX)
}

/// Check one model against the spec.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming the first field the model cannot honour.
pub fn check_model(spec: &RunSpec, model: &CatalogModel) -> Result<(), ApiError> {
    if !spec.kind.takes(model) {
        return Err(ApiError::Invalid(match spec.kind {
            LabKind::Lipsync | LabKind::Resync => {
                "Every model in `models` must lip-sync: GET /models?tag=lipsync lists them."
            }
            LabKind::Caption => {
                "`models` must name a transcriber that times each word: \
                 GET /models?kind=transcription&tag=timestamps lists them."
            }
            LabKind::Remix => {
                "Every model in `models` must remix: GET /models?tag=remix lists them."
            }
            LabKind::Faceswap => {
                "Every model in `models` must swap faces: GET /models?tag=faceswap lists them."
            }
            LabKind::Cutout | LabKind::Relight | LabKind::Expand => {
                "Every model in `models` must be an image model that takes a reference: \
                 GET /models?kind=image lists them with `maxReferences`."
            }
            _ => "Every model in `models` must be of the run's `kind`.",
        }));
    }
    check_tool(spec, model)?;
    if matches!(spec.kind, LabKind::Video | LabKind::Music)
        && let Some(seconds) = spec.seconds
        && !model.durations.is_empty()
        && !model.durations.contains(&seconds)
    {
        return Err(ApiError::Invalid(
            "`seconds` is not a length every model in `models` can make. GET /models lists \
             each model's durations.",
        ));
    }
    if let Some(ratio) = &spec.aspect_ratio
        && !model.aspect_ratios.is_empty()
        && !model.aspect_ratios.contains(ratio)
    {
        return Err(ApiError::Invalid(
            "`aspectRatio` is not offered by every model in `models`.",
        ));
    }
    if let Some(count) = spec.count
        && count > model.max_images.unwrap_or(1)
    {
        return Err(ApiError::Invalid(
            "`count` is more images than a model in `models` makes at once.",
        ));
    }
    // Recordings and clips ride along (a talking photo's voice); images count against the limit.
    let images = spec
        .references
        .iter()
        .filter(|url| {
            looptake_providers::ReferenceKind::of_url(url)
                == looptake_providers::ReferenceKind::Image
        })
        .count();
    if !spec.references.is_empty()
        && (!model.accepts("reference") || images > model.max_references as usize)
    {
        return Err(ApiError::Invalid(
            "`references` holds more references than a model in `models` takes.",
        ));
    }
    // Only a seed the caller chose is refused; a generated one is left out for such a model.
    if spec.seed.is_some() && !model.takes_param("seed") {
        return Err(ApiError::Invalid(
            "`seed` is not accepted by every model in `models`. Leave it out and those models run \
             without one.",
        ));
    }
    // A lip-sync portrait goes to the model as a reference, not as a frame.
    if spec.kind != LabKind::Lipsync {
        if spec.first_frame.is_some() && !model.accepts("first_frame") {
            return Err(ApiError::Invalid(
                "`firstFrame` is not accepted by every model in `models`.",
            ));
        }
        if spec.last_frame.is_some() && !model.accepts("last_frame") {
            return Err(ApiError::Invalid(
                "`lastFrame` is not accepted by every model in `models`.",
            ));
        }
    }
    check_voice(spec, model)
}

/// The clip tools' checks: a length the model makes, and for a remix the models its mode takes.
fn check_tool(spec: &RunSpec, model: &CatalogModel) -> Result<(), ApiError> {
    if !matches!(spec.kind, LabKind::Remix | LabKind::Faceswap) {
        return Ok(());
    }
    if let Some(seconds) = spec.seconds
        && looptake_core::lab::remix_seconds(model, seconds).is_none()
    {
        return Err(ApiError::Invalid(
            "`seconds` is longer than a model in `models` makes. GET /models lists each model's \
             durations.",
        ));
    }
    if model.kind == ModelKind::Video {
        return Ok(());
    }
    match spec.tools.mode {
        Some(RemixMode::Motion) => Err(ApiError::Invalid(
            "A motion remix needs video models: GET /models?kind=video&tag=remix lists them.",
        )),
        Some(RemixMode::Swap) if !spec.references.is_empty() => Err(ApiError::Invalid(
            "A swap with a picture in `references` needs video models: \
             GET /models?kind=video&tag=remix lists them.",
        )),
        _ => Ok(()),
    }
}

/// The speech checks: cloning, turns and the chosen voices.
fn check_voice(spec: &RunSpec, model: &CatalogModel) -> Result<(), ApiError> {
    let sound = &spec.sound;
    if sound.voice_url.is_some() && !model.voice_cloning {
        return Err(ApiError::Invalid(
            "`voiceUrl` needs models that clone a voice: GET /models?kind=speech&tag=cloning \
             lists them.",
        ));
    }
    if spec.kind == LabKind::Dub && spec.clones(model) && !model.voice_cloning {
        return Err(ApiError::Invalid(
            "`cloneVoice` needs a model that clones a voice: GET /models?kind=speech&tag=cloning \
             lists them.",
        ));
    }
    if !sound.turns.is_empty() && !model.multi_speaker {
        return Err(ApiError::Invalid(
            "`turns` needs models that voice several speakers in one request: \
             GET /models?kind=speech&tag=multi-speaker lists them.",
        ));
    }
    // A speaker gets one of the model's stock voices; a model with none needs one on each turn.
    if model.voices.as_deref().is_none_or(<[String]>::is_empty)
        && sound.turns.iter().any(|turn| turn.voice.is_none())
    {
        return Err(ApiError::Invalid(
            "`turns` on a model that lists no stock voices needs a `voice` on every turn: a voice \
             id that model's provider knows.",
        ));
    }
    if let Some(voice) = sound.voices.get(&model.id)
        && !model.has_voice(voice)
    {
        return Err(ApiError::Invalid(
            "`voices` names a voice its model does not list. GET /models lists each model's \
             voices.",
        ));
    }
    Ok(())
}

/// A body field, whether the caller set it, and the run kinds that use it.
struct Used {
    present: bool,
    kinds: &'static [LabKind],
    refusal: &'static str,
}

/// Refuse a field the run's kind does not use, so a caller hears it was ignored.
fn refuse_unused(kind: LabKind, body: &CreateRun) -> Result<(), ApiError> {
    use LabKind::{
        Avatar, Caption, Cutout, Dub, Edit, Expand, Faceswap, Grade, Image, Join, Lipsync, Music,
        Reframe, Relight, Remix, Resync, Sound, Speech, Speed, Trim, Upscale, Video, Voice,
    };
    let used = [
        Used {
            present: body.draft.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar],
            refusal: "`draft` is not used by this run's `kind`.",
        },
        Used {
            present: body.audio.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar],
            refusal: "`audio` is not used by this run's `kind`.",
        },
        Used {
            present: body.references.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar, Remix, Faceswap],
            refusal: "`references` is not used by this run's `kind`.",
        },
        Used {
            present: body.last_frame.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar],
            refusal: "`lastFrame` is not used by this run's `kind`.",
        },
        Used {
            present: body.first_frame.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar, Lipsync],
            refusal: "`firstFrame` is not used by this run's `kind`.",
        },
        Used {
            present: body.tier.is_some(),
            kinds: &[
                Image, Video, Edit, Upscale, Avatar, Lipsync, Remix, Faceswap, Cutout, Relight,
                Expand, Resync,
            ],
            refusal: "`tier` is not used by this run's `kind`.",
        },
        Used {
            present: body.aspect_ratio.is_some(),
            kinds: &[
                Image, Video, Edit, Upscale, Avatar, Lipsync, Reframe, Expand,
            ],
            refusal: "`aspectRatio` is not used by this run's `kind`.",
        },
        Used {
            present: body.seconds.is_some(),
            kinds: &[
                Image, Video, Edit, Upscale, Avatar, Voice, Music, Dub, Lipsync, Caption, Remix,
                Faceswap, Trim, Reframe, Sound, Speed, Grade, Join, Resync,
            ],
            refusal: "`seconds` is not used by this run's `kind`.",
        },
        Used {
            present: body.seed.is_some(),
            kinds: &[Image, Video, Edit, Upscale, Avatar, Music],
            refusal: "`seed` is not used by this run's `kind`.",
        },
        Used {
            present: body.source_video_url.is_some(),
            kinds: &[
                Edit, Upscale, Voice, Dub, Caption, Remix, Faceswap, Trim, Reframe, Sound, Speed,
                Grade, Resync,
            ],
            refusal: "`sourceVideoUrl` is not used by this run's `kind`.",
        },
        Used {
            present: body.source_audio_url.is_some(),
            kinds: &[Voice, Dub],
            refusal: "`sourceAudioUrl` is not used by this run's `kind`.",
        },
        Used {
            present: body.source_language.is_some(),
            kinds: &[Voice, Dub, Caption],
            refusal: "`sourceLanguage` is not used by this run's `kind`.",
        },
        Used {
            present: body.voice.is_some(),
            kinds: &[Speech, Voice, Dub, Lipsync, Resync],
            refusal: "`voice` is not used by this run's `kind`.",
        },
        Used {
            present: body.voices.is_some(),
            kinds: &[Speech, Voice],
            refusal: "`voices` is not used by this run's `kind`.",
        },
        Used {
            present: body.instructions.is_some(),
            kinds: &[Speech, Voice],
            refusal: "`instructions` is not used by this run's `kind`.",
        },
        Used {
            present: body.voice_url.is_some(),
            kinds: &[Speech, Voice],
            refusal: "`voiceUrl` is not used by this run's `kind`.",
        },
        Used {
            present: body.turns.is_some(),
            kinds: &[Speech],
            refusal: "`turns` is not used by this run's `kind`.",
        },
        Used {
            present: body.languages.is_some(),
            kinds: &[Dub],
            refusal: "`languages` is not used by this run's `kind`.",
        },
        Used {
            present: body.clone_voice.is_some(),
            kinds: &[Dub],
            refusal: "`cloneVoice` is not used by this run's `kind`.",
        },
        Used {
            present: body.subtitles.is_some(),
            kinds: &[Dub],
            refusal: "`subtitles` is not used by this run's `kind`.",
        },
        Used {
            present: body.style.is_some(),
            kinds: &[Music],
            refusal: "`style` is not used by this run's `kind`.",
        },
        Used {
            present: body.bpm.is_some(),
            kinds: &[Music],
            refusal: "`bpm` is not used by this run's `kind`.",
        },
        Used {
            present: body.key.is_some(),
            kinds: &[Music],
            refusal: "`key` is not used by this run's `kind`.",
        },
        Used {
            present: body.audio_url.is_some(),
            kinds: &[Lipsync, Join, Resync],
            refusal: "`audioUrl` is not used by this run's `kind`.",
        },
        Used {
            present: body.script.is_some(),
            kinds: &[Lipsync, Resync],
            refusal: "`script` is not used by this run's `kind`.",
        },
        Used {
            present: body.speech_model.is_some(),
            kinds: &[Lipsync, Resync],
            refusal: "`speechModel` is not used by this run's `kind`.",
        },
        Used {
            present: body.audio_seconds.is_some(),
            kinds: &[Resync],
            refusal: "`audioSeconds` is not used by this run's `kind`.",
        },
        Used {
            present: body.frame_seconds.is_some(),
            kinds: &[Resync],
            refusal: "`frameSeconds` is not used by this run's `kind`.",
        },
        Used {
            present: body.resync_lips.is_some(),
            kinds: &[Dub],
            refusal: "`resyncLips` is not used by this run's `kind`.",
        },
        Used {
            present: body.count.is_some(),
            kinds: &[Image],
            refusal: "`count` is for images, not video.",
        },
        Used {
            present: body.mode.is_some(),
            kinds: &[Remix, Sound],
            refusal: "`mode` is not used by this run's `kind`.",
        },
        Used {
            present: body.captions.is_some(),
            kinds: &[Caption],
            refusal: "`captions` is not used by this run's `kind`.",
        },
        Used {
            present: body.lines.is_some(),
            kinds: &[Caption],
            refusal: "`lines` is not used by this run's `kind`.",
        },
        Used {
            present: body.consent.is_some(),
            kinds: &[Faceswap],
            refusal: "`consent` is not used by this run's `kind`.",
        },
        Used {
            present: body.start.is_some() || body.end.is_some(),
            kinds: &[Trim],
            refusal: "`start` and `end` are used by a trim only.",
        },
        Used {
            present: body.fit.is_some(),
            kinds: &[Reframe],
            refusal: "`fit` is used by a reframe only.",
        },
        Used {
            present: body.position.is_some(),
            kinds: &[Reframe],
            refusal: "`position` is used by a reframe only.",
        },
        Used {
            present: body.speed.is_some(),
            kinds: &[Speed],
            refusal: "`speed` is used by a speed run only.",
        },
        Used {
            present: body.preset.is_some(),
            kinds: &[Grade, Relight],
            refusal: "`preset` is used by a grade or a relight only.",
        },
        Used {
            present: body.clips.is_some(),
            kinds: &[Join],
            refusal: "`clips` is used by a join only.",
        },
        Used {
            present: body.on_beat.is_some(),
            kinds: &[Join],
            refusal: "`onBeat` is used by a join only.",
        },
        Used {
            present: body.source_image_url.is_some(),
            kinds: &[Cutout, Relight, Expand],
            refusal: "`sourceImageUrl` is used by a cutout, a relight or an expand only.",
        },
        Used {
            present: body.prompt.is_some() && kind == Caption,
            kinds: &[],
            refusal: "`prompt` is not used by a caption run: send `lines` to change the words.",
        },
        Used {
            present: body.prompt.is_some(),
            kinds: &[
                Image, Video, Edit, Upscale, Avatar, Speech, Voice, Music, Dub, Lipsync, Remix,
                Faceswap, Relight, Expand, Resync,
            ],
            refusal: "`prompt` is not used by this run's `kind`.",
        },
    ];
    used.iter()
        .find(|field| field.present && !field.kinds.contains(&kind))
        .map_or(Ok(()), |field| Err(ApiError::Invalid(field.refusal)))
}

/// Text the caller set, trimmed, `None` when blank, and 400 past `max` characters.
fn short_text(
    value: Option<&str>,
    max: usize,
    too_long: &'static str,
) -> Result<Option<String>, ApiError> {
    let Some(text) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > max {
        return Err(ApiError::Invalid(too_long));
    }
    Ok(Some(text.to_owned()))
}

/// A language tag from `Language::ALL`, as the catalog of languages spells it.
fn language_of(tag: &str, refusal: &'static str) -> Result<String, ApiError> {
    looptake_core::Language::parse(tag.trim())
        .map(|language| language.tag.to_owned())
        .ok_or(ApiError::Invalid(refusal))
}

/// The multi-speaker turns, checked.
fn turns_of(turns: Option<&[Turn]>) -> Result<Vec<Turn>, ApiError> {
    let Some(turns) = turns else {
        return Ok(Vec::new());
    };
    if !(MIN_TURNS..=MAX_TURNS).contains(&turns.len()) {
        return Err(ApiError::Invalid("`turns` takes 2 to 40 turns."));
    }
    turns
        .iter()
        .map(|turn| {
            let text = turn.text.trim();
            if text.is_empty() || text.chars().count() > MAX_TURN_CHARS {
                return Err(ApiError::Invalid(
                    "Each turn needs `text`, at most 2,000 characters.",
                ));
            }
            let speaker = turn.speaker.trim();
            if speaker.chars().count() > MAX_SPEAKER_CHARS {
                return Err(ApiError::Invalid(
                    "A turn's `speaker` is at most 40 characters.",
                ));
            }
            Ok(Turn {
                speaker: speaker.to_owned(),
                text: text.to_owned(),
                voice: turn
                    .voice
                    .as_deref()
                    .map(str::trim)
                    .filter(|voice| !voice.is_empty())
                    .map(str::to_owned),
                instructions: short_text(
                    turn.instructions.as_deref(),
                    MAX_INSTRUCTIONS_CHARS,
                    "A turn's `instructions` is at most 500 characters.",
                )?,
            })
        })
        .collect()
}

/// The prompt a run of turns stores when the caller sent none: `Speaker: text` lines.
fn turns_prompt(turns: &[Turn]) -> String {
    turns
        .iter()
        .map(|turn| {
            if turn.speaker.is_empty() {
                turn.text.clone()
            } else {
                format!("{}: {}", turn.speaker, turn.text)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The sound fields of a body, checked for its kind.
fn sound_of(kind: LabKind, body: &CreateRun) -> Result<AudioSpec, ApiError> {
    let url = |value: &Option<String>, field: &'static str| {
        value
            .as_deref()
            .map(|raw| common::web_url(raw, field))
            .transpose()
    };
    let voices = body
        .voices
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|(model, voice)| (model.trim().to_owned(), voice.trim().to_owned()))
        .collect::<BTreeMap<_, _>>();
    let voice = body
        .voice
        .as_deref()
        .map(str::trim)
        .filter(|voice| !voice.is_empty())
        .map(str::to_owned);
    let voice_url = url(&body.voice_url, "voiceUrl")?;
    if voice_url.is_some() && (voice.is_some() || !voices.is_empty()) {
        return Err(ApiError::Invalid(
            "Send `voiceUrl` or a stock voice, not both.",
        ));
    }
    let mut languages = Vec::new();
    for tag in body.languages.as_deref().unwrap_or_default() {
        let tag = language_of(
            tag,
            "`languages` holds a tag Looptake does not speak. The docs list every language.",
        )?;
        if languages.contains(&tag) {
            return Err(ApiError::Invalid("`languages` names a language twice."));
        }
        languages.push(tag);
    }
    if kind == LabKind::Dub && !(1..=MAX_LANGUAGES).contains(&languages.len()) {
        return Err(ApiError::Invalid(
            "`languages` must name one to six target languages for a dub.",
        ));
    }
    if let Some(bpm) = body.bpm
        && !BPM_RANGE.contains(&bpm)
    {
        return Err(ApiError::Invalid("`bpm` must be from 40 to 240."));
    }
    Ok(AudioSpec {
        source_audio_url: url(&body.source_audio_url, "sourceAudioUrl")?,
        source_language: body
            .source_language
            .as_deref()
            .map(|tag| {
                language_of(
                    tag,
                    "`sourceLanguage` is not a language Looptake speaks. The docs list every \
                     language.",
                )
            })
            .transpose()?,
        voice,
        voices,
        instructions: short_text(
            body.instructions.as_deref(),
            MAX_INSTRUCTIONS_CHARS,
            "`instructions` is at most 500 characters.",
        )?,
        voice_url,
        turns: turns_of(body.turns.as_deref())?,
        languages,
        clone_voice: body.clone_voice,
        subtitles: body.subtitles.unwrap_or(false),
        style: short_text(
            body.style.as_deref(),
            MAX_STYLE_CHARS,
            "`style` is at most 200 characters.",
        )?,
        bpm: body.bpm,
        key: short_text(
            body.key.as_deref(),
            MAX_KEY_CHARS,
            "`key` is at most 20 characters.",
        )?,
        audio_url: url(&body.audio_url, "audioUrl")?,
        ..AudioSpec::default()
    })
}

/// Seconds as whole milliseconds: a time inside a clip of at most two minutes.
fn seconds_to_ms(seconds: f64) -> u32 {
    // Checked finite and from 0 to 120 by the API; a stored value out of range clamps.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1_000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32;
    ms
}

/// The lip-sync fields of a body, checked for its kind and added to its sound: one source of
/// speech, a script's speech model and voice, and a re-sync's frame.
fn lips_of(kind: LabKind, body: &CreateRun, mut sound: AudioSpec) -> Result<AudioSpec, ApiError> {
    sound.resync_lips = body.resync_lips.unwrap_or(false);
    if !matches!(kind, LabKind::Lipsync | LabKind::Resync) {
        return Ok(sound);
    }
    sound.script = short_text(
        body.script.as_deref(),
        MAX_SCRIPT_CHARS,
        "`script` is at most 1,800 characters: about two minutes of speech.",
    )?;
    match (&sound.audio_url, &sound.script) {
        (Some(_), Some(_)) => {
            return Err(ApiError::Invalid("Send `audioUrl` or `script`, not both."));
        }
        (None, None) => {
            return Err(ApiError::Invalid(
                "Send the speech: `audioUrl` (a recording) or `script` (words to speak first).",
            ));
        }
        _ => {}
    }
    if sound.script.is_none() {
        if body.speech_model.is_some() || sound.voice.is_some() {
            return Err(ApiError::Invalid(
                "`speechModel` and `voice` say who speaks `script`: send `script` too.",
            ));
        }
    } else {
        let id = body
            .speech_model
            .as_deref()
            .map_or(DEFAULT_SPEECH_MODEL, str::trim);
        let speech = Catalog::get()
            .model(id)
            .filter(|model| model.kind == ModelKind::Speech)
            .ok_or(ApiError::Invalid(
                "`speechModel` must be a speech model: GET /models?kind=speech lists them.",
            ))?;
        match (&sound.voice, speech.voices.as_deref().unwrap_or_default()) {
            (Some(voice), listed) if !listed.is_empty() && !speech.has_voice(voice) => {
                return Err(ApiError::Invalid(
                    "`voice` is not a voice `speechModel` lists. GET /models lists each model's \
                     voices.",
                ));
            }
            (None, []) => {
                return Err(ApiError::Invalid(
                    "`speechModel` lists no stock voices: send a `voice` its provider knows.",
                ));
            }
            _ => {}
        }
        sound.speech_model = Some(speech.id.clone());
    }
    if kind == LabKind::Resync {
        match (&sound.audio_url, body.audio_seconds) {
            (Some(_), seconds)
                if !seconds.is_some_and(|s| (1..=MAX_LIPSYNC_SECONDS).contains(&s)) =>
            {
                return Err(ApiError::Invalid(
                    "`audioSeconds` (the recording's length, 1 to 120) is required with \
                     `audioUrl`: a re-sync is priced per second of it.",
                ));
            }
            (None, Some(_)) => {
                return Err(ApiError::Invalid(
                    "`audioSeconds` is the recording's length; a script's comes from its words.",
                ));
            }
            _ => {}
        }
        sound.audio_seconds = body.audio_seconds;
        if let Some(at) = body.frame_seconds {
            let clip = f64::from(body.seconds.unwrap_or(0));
            if !(at.is_finite() && at >= 0.0 && at < clip) {
                return Err(ApiError::Invalid(
                    "`frameSeconds` must be a time inside the clip: from 0 to below `seconds`.",
                ));
            }
            sound.frame_ms = Some(seconds_to_ms(at));
        }
    }
    Ok(sound)
}

/// What a caption run sends when the caller names no transcriber.
pub const CAPTION_PROMPT: &str = "Caption the clip.";

/// What a cutout run stores. Each model is sent its own instruction: see
/// [`looptake_core::image_tools::cutout_prompt`].
pub const CUTOUT_PROMPT: &str = "Remove the background.";

/// The look a caption run burns in: the caller's parts over the style's own colours.
fn look_of(captions: Option<&CaptionsBody>) -> Result<SubtitleLook, ApiError> {
    let Some(captions) = captions else {
        return Ok(SubtitleLook::default());
    };
    let style = match captions.style.as_deref() {
        Some(style) => SubtitleStyle::parse(style.trim()).ok_or(ApiError::Invalid(
            "`captions.style` must be highlight, pop, bounce, typewriter, outline, box, glass, \
             gradient, neon or minimal.",
        ))?,
        None => SubtitleStyle::default(),
    };
    let mut look = SubtitleLook::of(style);
    if let Some(position) = captions.position.as_deref() {
        look.position = CaptionPlacement::parse(position.trim()).ok_or(ApiError::Invalid(
            "`captions.position` must be bottom, middle or top.",
        ))?;
    }
    if let Some(size) = captions.size.as_deref() {
        look.size = SubtitleSize::parse(size.trim())
            .ok_or(ApiError::Invalid("`captions.size` must be s, m or l."))?;
    }
    for (given, slot) in [
        (captions.color.as_deref(), &mut look.color),
        (captions.accent.as_deref(), &mut look.accent),
    ] {
        if let Some(given) = given.map(str::trim) {
            if !looptake_core::subtitles::is_hex_colour(given) {
                return Err(ApiError::Invalid(
                    "`captions.color` and `captions.accent` are colours like #ffd400.",
                ));
            }
            *slot = given.to_ascii_lowercase();
        }
    }
    Ok(look)
}

/// The clip tools' fields of a body, checked for its kind.
fn tools_of(kind: LabKind, body: &CreateRun) -> Result<ToolSpec, ApiError> {
    let pictures = body.references.as_deref().unwrap_or_default();
    if matches!(kind, LabKind::Remix | LabKind::Faceswap)
        && pictures.iter().any(|url| {
            looptake_providers::ReferenceKind::of_url(url)
                != looptake_providers::ReferenceKind::Image
        })
    {
        return Err(ApiError::Invalid(
            "`references` takes pictures for a remix or a face swap.",
        ));
    }
    let mut tools = ToolSpec::default();
    match kind {
        LabKind::Remix => {
            let mode = body
                .mode
                .as_deref()
                .ok_or(ApiError::Invalid(
                    "`mode` (motion or swap) is required for a remix.",
                ))
                .and_then(|mode| {
                    RemixMode::parse(mode.trim())
                        .ok_or(ApiError::Invalid("`mode` must be motion or swap."))
                })?;
            match mode {
                RemixMode::Motion if pictures.len() != 1 => {
                    return Err(ApiError::Invalid(
                        "A motion remix takes one picture in `references`: the character.",
                    ));
                }
                RemixMode::Swap if pictures.len() > 1 => {
                    return Err(ApiError::Invalid(
                        "A swap takes at most one picture in `references`: the thing to put in.",
                    ));
                }
                _ => {}
            }
            tools.mode = Some(mode);
        }
        LabKind::Faceswap => {
            if pictures.len() != 1 {
                return Err(ApiError::Invalid(
                    "A face swap takes one picture in `references`: the face.",
                ));
            }
            if body.consent != Some(true) {
                return Err(ApiError::Invalid(
                    "A face swap needs `consent: true`: I have the right to use this face. I will \
                     not use it to impersonate or mislead anyone.",
                ));
            }
        }
        LabKind::Caption => {
            tools.look = Some(look_of(body.captions.as_ref())?);
            if let Some(lines) = body.lines.as_deref() {
                tools.lines = looptake_core::subtitles::lines_of(
                    lines,
                    MAX_CAPTION_SECONDS.saturating_mul(1_000),
                )
                .map_err(|error| ApiError::Invalid(line_refusal(error)))?
                .iter()
                .map(looptake_core::subtitles::SubtitleLine::wire)
                .collect();
            }
        }
        LabKind::Relight => {
            tools.light = body
                .preset
                .as_deref()
                .map(|preset| {
                    Light::parse(preset.trim()).ok_or(ApiError::Invalid(
                        "`preset` must be golden-hour, softbox, neon, overcast or candle.",
                    ))
                })
                .transpose()?;
        }
        kind if kind.is_clip_tool() => tools.edit = Some(edit_of(kind, body)?),
        _ => {}
    }
    Ok(tools)
}

/// A clip edit refusal as the API says it.
const fn edit_refusal(error: ClipEditError) -> &'static str {
    match error {
        ClipEditError::Cut => {
            "`start` and `end` are seconds within the clip, with `end` after `start`."
        }
        ClipEditError::ShortCut => "A trim keeps at least half a second.",
        ClipEditError::Position => "`position` is from 0 (the left edge) to 1 (the right).",
        ClipEditError::Speed => "`speed` is from 0.5 to 2.",
        ClipEditError::Clips => "`clips` takes 2 to 10 clip URLs, in the order they play.",
        ClipEditError::BeatTrack => "`onBeat` cuts to the beat of a track: send `audioUrl` too.",
    }
}

/// A clip tool's edit, from the fields its kind uses.
fn edit_of(kind: LabKind, body: &CreateRun) -> Result<ClipEdit, ApiError> {
    let refused = |error| ApiError::Invalid(edit_refusal(error));
    match kind {
        LabKind::Trim => {
            let (Some(start), Some(end)) = (body.start, body.end) else {
                return Err(ApiError::Invalid(
                    "`start` and `end` (seconds) are required for a trim.",
                ));
            };
            looptake_core::clip_tools::trim(
                start,
                end,
                body.seconds.unwrap_or(MAX_CLIP_TOOL_SECONDS),
            )
            .map_err(refused)
        }
        LabKind::Reframe => {
            let frame = body
                .aspect_ratio
                .as_deref()
                .and_then(|ratio| Frame::parse(ratio.trim()))
                .ok_or(ApiError::Invalid(
                    "`aspectRatio` (9:16, 1:1, 4:5 or 16:9) is required for a reframe.",
                ))?;
            let fit = match body.fit.as_deref().map(str::trim) {
                None | Some("crop") => {
                    looptake_core::clip_tools::crop(body.position.unwrap_or(0.5))
                        .map_err(refused)?
                }
                Some("pad") if body.position.is_some() => {
                    return Err(ApiError::Invalid(
                        "`position` places a crop: leave it out with `fit: pad`.",
                    ));
                }
                Some("pad") => Fit::Pad,
                Some(_) => return Err(ApiError::Invalid("`fit` must be crop or pad.")),
            };
            Ok(ClipEdit::Reframe { frame, fit })
        }
        LabKind::Sound => {
            let edit = body
                .mode
                .as_deref()
                .ok_or(ApiError::Invalid(
                    "`mode` (extract or remove) is required for a sound run.",
                ))
                .and_then(|mode| {
                    SoundEdit::parse(mode.trim())
                        .ok_or(ApiError::Invalid("`mode` must be extract or remove."))
                })?;
            Ok(ClipEdit::Sound { edit })
        }
        LabKind::Speed => body
            .speed
            .ok_or(ApiError::Invalid(
                "`speed` (0.5 to 2) is required for a speed run.",
            ))
            .and_then(|factor| looptake_core::clip_tools::speed(factor).map_err(refused)),
        LabKind::Grade => {
            let grade = body
                .preset
                .as_deref()
                .and_then(|preset| Grade::parse(preset.trim()))
                .ok_or(ApiError::Invalid(
                    "`preset` (warm, cool, mono, noir, faded, contrast, vivid, vhs or film) is \
                     required for a grade.",
                ))?;
            Ok(ClipEdit::Grade { grade })
        }
        LabKind::Join => {
            let clips = body
                .clips
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|raw| common::web_url(raw, "clips"))
                .collect::<Result<Vec<_>, _>>()?;
            let track = body
                .audio_url
                .as_deref()
                .map(|raw| common::web_url(raw, "audioUrl"))
                .transpose()?;
            looptake_core::clip_tools::join(clips, track, body.on_beat.unwrap_or(false))
                .map_err(refused)
        }
        _ => Err(ApiError::Invalid("This run's `kind` is not a clip tool.")),
    }
}

/// A line refusal as the API says it.
const fn line_refusal(error: looptake_core::subtitles::LineError) -> &'static str {
    use looptake_core::subtitles::LineError;
    match error {
        LineError::Count => "`lines` takes 1 to 600 lines.",
        LineError::Text => "Each line needs `text`, at most 200 characters.",
        LineError::Words => "A line has at most 60 `words`, each with text.",
        LineError::Time => {
            "Line times are seconds from 0 to 300, with each `end` after its `start`."
        }
        LineError::Order => {
            "`lines` must be in order, each starting at or after the end of the one before."
        }
    }
}

/// The prompt a run stores: the caller's, or for the kinds that need none, a short default. A
/// remix or face swap stores what the model is sent: its instruction and the caller's words.
fn prompt_of(
    kind: LabKind,
    body: &CreateRun,
    sound: &AudioSpec,
    tools: &ToolSpec,
) -> Result<String, ApiError> {
    let given = body
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty());
    if given.is_some_and(|given| given.chars().count() > MAX_PROMPT_CHARS - MAX_TOOL_PROMPT_CHARS)
        && matches!(
            kind,
            LabKind::Remix | LabKind::Faceswap | LabKind::Relight | LabKind::Expand
        )
    {
        return Err(ApiError::Invalid(
            "`prompt` is longer than 7,500 characters.",
        ));
    }
    let prompt = match (given, kind) {
        (_, LabKind::Caption) => CAPTION_PROMPT.to_owned(),
        (_, kind) if kind.is_clip_tool() => tools
            .edit
            .as_ref()
            .map_or_else(String::new, ClipEdit::describe),
        (_, LabKind::Cutout) => CUTOUT_PROMPT.to_owned(),
        (words, LabKind::Relight) => looptake_core::image_tools::relight_prompt(tools.light, words)
            .ok_or(ApiError::Invalid(
                "A relight needs `preset` (golden-hour, softbox, neon, overcast or candle) or \
                 `prompt`: the light to put on the picture.",
            ))?,
        (words, LabKind::Expand) => looptake_core::image_tools::expand_prompt(
            body.aspect_ratio.as_deref().unwrap_or_default().trim(),
            words,
        ),
        (None, LabKind::Remix) if tools.mode == Some(RemixMode::Swap) => {
            return Err(ApiError::Invalid(
                "`prompt` is required for a swap: say what to put in the clip.",
            ));
        }
        (words, LabKind::Remix) => looptake_core::lab::remix_prompt(
            tools.mode.unwrap_or(RemixMode::Motion),
            words,
            !body.references.as_deref().unwrap_or_default().is_empty(),
        ),
        (words, LabKind::Faceswap) => looptake_core::lab::faceswap_prompt(words),
        (Some(prompt), _) => prompt.to_owned(),
        (None, LabKind::Speech) if !sound.turns.is_empty() => turns_prompt(&sound.turns),
        (None, LabKind::Voice) => "Change the voice.".to_owned(),
        (None, LabKind::Dub) => format!("Dub into {}.", sound.languages.join(", ")),
        (None, LabKind::Lipsync) => LIPSYNC_PROMPT.to_owned(),
        (None, LabKind::Resync) => RESYNC_PROMPT.to_owned(),
        (None, _) => return Err(ApiError::Invalid("`prompt` is required.")),
    };
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(ApiError::Invalid(
            "`prompt` is longer than 8,000 characters.",
        ));
    }
    Ok(prompt)
}

/// The length checks of the kinds quoted per second of a source or a recording.
fn check_seconds(kind: LabKind, body: &CreateRun, sound: &AudioSpec) -> Result<(), ApiError> {
    let within = |max: u32| {
        body.seconds
            .is_some_and(|seconds| (1..=max).contains(&seconds))
    };
    match kind {
        LabKind::Edit | LabKind::Upscale => {
            if body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceVideoUrl` is required for an edit or an upscale.",
                ));
            }
            if !within(MAX_SOURCE_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the source clip's length, 1 to 120) is required for an edit or an \
                     upscale: they are priced per second of the source.",
                ));
            }
        }
        LabKind::Voice | LabKind::Dub => {
            if body.source_video_url.is_some() == sound.source_audio_url.is_some() {
                return Err(ApiError::Invalid(
                    "Send one source: `sourceAudioUrl` for a recording or `sourceVideoUrl` for a \
                     clip.",
                ));
            }
            if !within(MAX_AUDIO_SOURCE_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the source's length, 1 to 300) is required for a voice change or \
                     a dub: they are quoted per second of the source.",
                ));
            }
            if sound.subtitles && body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`subtitles` needs a clip: send `sourceVideoUrl`.",
                ));
            }
            if body.resync_lips == Some(true) {
                if body.source_video_url.is_none() {
                    return Err(ApiError::Invalid(
                        "`resyncLips` needs a clip of one person talking: send `sourceVideoUrl`.",
                    ));
                }
                if !within(MAX_LIPSYNC_SECONDS) {
                    return Err(ApiError::Invalid(
                        "`resyncLips` works on a clip of at most 120 seconds.",
                    ));
                }
            }
        }
        LabKind::Lipsync => {
            if body.first_frame.is_none() {
                return Err(ApiError::Invalid(
                    "A lip-sync needs `firstFrame` (the portrait) and `audioUrl` (the recording) \
                     or `script` (words to speak first).",
                ));
            }
            // A script's length is the time it takes to say; `seconds` may come with it.
            if (body.script.is_none() || body.seconds.is_some()) && !within(MAX_LIPSYNC_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the recording's length, 1 to 120) is required for a lip-sync: it \
                     is priced per second.",
                ));
            }
        }
        LabKind::Resync => {
            if body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceVideoUrl` (the clip to re-sync) is required for a re-sync.",
                ));
            }
            if !within(MAX_LIPSYNC_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the clip's length, 1 to 120) is required for a re-sync.",
                ));
            }
        }
        LabKind::Caption => {
            if body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceVideoUrl` (the clip to caption) is required for a caption run.",
                ));
            }
            if !within(MAX_CAPTION_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the clip's length, 1 to 300) is required for a caption run: it is \
                     quoted per second of the clip.",
                ));
            }
        }
        LabKind::Remix | LabKind::Faceswap => {
            if body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceVideoUrl` (the clip to remake) is required for a remix or a face swap.",
                ));
            }
            if !within(MAX_REMIX_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the clip's length, 1 to 30) is required for a remix or a face \
                     swap: they are quoted for the clip they read and the clip they make.",
                ));
            }
        }
        LabKind::Join => {
            if !within(MAX_CLIP_TOOL_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the clips' length together, 1 to 300) is required for a join.",
                ));
            }
        }
        kind if kind.is_clip_tool() => {
            if body.source_video_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceVideoUrl` (the clip to work on) is required for a clip tool.",
                ));
            }
            if !within(MAX_CLIP_TOOL_SECONDS) {
                return Err(ApiError::Invalid(
                    "`seconds` (the clip's length, 1 to 300) is required for a clip tool.",
                ));
            }
        }
        kind if kind.is_image_tool() => {
            if body.source_image_url.is_none() {
                return Err(ApiError::Invalid(
                    "`sourceImageUrl` (the picture) is required for a cutout, a relight or an \
                     expand.",
                ));
            }
            if kind == LabKind::Expand && body.aspect_ratio.is_none() {
                return Err(ApiError::Invalid(
                    "`aspectRatio` (the new frame, such as 16:9) is required for an expand.",
                ));
            }
        }
        LabKind::Image if body.seconds.is_some() => {
            return Err(ApiError::Invalid("`seconds` is for video, not images."));
        }
        _ => {}
    }
    Ok(())
}

/// Read and check a `POST /lab/runs` body.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming the field.
pub fn spec_of(body: &CreateRun) -> Result<(RunSpec, Vec<&'static CatalogModel>), ApiError> {
    let kind: LabKind = body
        .kind
        .as_deref()
        .ok_or(ApiError::Invalid("`kind` is required."))?
        .parse()
        .map_err(|_| {
            ApiError::Invalid(
                "`kind` must be image, video, edit, upscale, avatar, speech, voice, music, dub, \
                 lipsync, caption, remix, faceswap, trim, reframe, sound, speed, grade, join, \
                 cutout, relight, expand or resync.",
            )
        })?;
    refuse_unused(kind, body)?;
    let sound = sound_of(kind, body)?;
    let tools = tools_of(kind, body)?;
    let prompt = prompt_of(kind, body, &sound, &tools)?;
    let named = body.models.as_deref().unwrap_or_default();
    if kind.is_clip_tool() && body.models.is_some() {
        return Err(ApiError::Invalid(
            "`models` is not used by a clip tool: it runs no model.",
        ));
    }
    let default = match kind {
        LabKind::Caption => Some(DEFAULT_TRANSCRIBE_MODEL),
        LabKind::Cutout => {
            looptake_core::image_tools::cutout_model().map(|model| model.id.as_str())
        }
        LabKind::Relight | LabKind::Expand => Some(looptake_core::image_tools::IMAGE_EDIT_MODEL),
        LabKind::Resync => Some(looptake_core::catalog::DEFAULT_AVATAR_MODEL),
        _ => None,
    };
    let ids: Vec<String> = match default {
        Some(default) if named.is_empty() => vec![default.to_owned()],
        _ => named.to_vec(),
    };
    if !kind.is_clip_tool() && (ids.is_empty() || ids.len() > MAX_MODELS) {
        return Err(ApiError::Invalid("`models` must name one to six models."));
    }
    if kind == LabKind::Dub && ids.len() != 1 {
        return Err(ApiError::Invalid(
            "A dub takes one speech model in `models`: each language is an item.",
        ));
    }
    if kind == LabKind::Caption && ids.len() != 1 {
        return Err(ApiError::Invalid(
            "A caption run takes one transcriber in `models`.",
        ));
    }
    if kind == LabKind::Resync && ids.len() != 1 {
        return Err(ApiError::Invalid(
            "A re-sync takes one lip-sync model in `models`.",
        ));
    }
    let mut models: Vec<&'static CatalogModel> = Vec::with_capacity(ids.len());
    for id in &ids {
        let model = catalog_model(Some(id))?;
        if models.iter().any(|seen| seen.id == model.id) {
            return Err(ApiError::Invalid("`models` names a model twice."));
        }
        models.push(model);
    }
    if sound.voices.keys().any(|id| !ids.contains(id)) {
        return Err(ApiError::Invalid(
            "`voices` names a model that is not in `models`.",
        ));
    }
    // A lip-sync's voice is its speech model's, checked with the script.
    if let Some(voice) = &sound.voice
        && !matches!(kind, LabKind::Lipsync | LabKind::Resync)
        && !models.iter().any(|model| model.has_voice(voice))
    {
        return Err(ApiError::Invalid(
            "`voice` is not a voice any model in `models` lists. GET /models lists each model's \
             voices.",
        ));
    }

    let references = body
        .references
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|raw| common::web_url(raw, "references"))
        .collect::<Result<Vec<_>, _>>()?;
    let url = |value: &Option<String>, field: &'static str| {
        value
            .as_deref()
            .map(|raw| common::web_url(raw, field))
            .transpose()
    };
    let source_video_url = url(&body.source_video_url, "sourceVideoUrl")?;
    let source_image_url = url(&body.source_image_url, "sourceImageUrl")?;
    check_seconds(kind, body, &sound)?;
    let sound = lips_of(kind, body, sound)?;
    if body.count == Some(0) {
        return Err(ApiError::Invalid("`count` must be at least 1."));
    }
    let spec = RunSpec {
        kind,
        prompt,
        draft: body.draft.unwrap_or(false),
        tier: body.tier.clone().filter(|tier| !tier.trim().is_empty()),
        seconds: body.seconds,
        aspect_ratio: body.aspect_ratio.clone(),
        audio: body.audio,
        count: body.count,
        seed: seed_of(body.seed.as_ref())?,
        references,
        first_frame: url(&body.first_frame, "firstFrame")?,
        last_frame: url(&body.last_frame, "lastFrame")?,
        source_video_url,
        source_image_url,
        sound,
        tools,
    };
    for model in &models {
        check_model(&spec, model)?;
    }
    Ok((spec, models))
}

/// `POST /lab/runs`.
pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    let receipt = match claim(&state, &auth, &headers, "POST /lab/runs", &raw).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = async {
        let body: CreateRun = serde_json::from_value(raw.clone()).map_err(|error| {
            ApiError::Invalid(if error.to_string().contains("unknown field") {
                "This body names a field this endpoint does not have."
            } else {
                "The request body is not valid JSON for this endpoint."
            })
        })?;
        let (mut spec, models) = spec_of(&body)?;
        if spec.kind.is_clip_tool() {
            let decision = state.limiter.check(
                crate::ratelimit::Group::ClipTools,
                &format!("team:{}", auth.team),
            );
            if !decision.allowed {
                return Err(ApiError::RateLimited {
                    retry_after_secs: decision.retry_after.unwrap_or(1),
                });
            }
        }
        if spec.kind == LabKind::Faceswap {
            spec.tools.consent_at = Some(view::stamp(state.clock.now()));
        }
        let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
        common::accepts_new_work(&workspace)?;
        super::elements::apply_mentions(&state, auth.team, workspace.id, &mut spec, &models)
            .await?;
        start(
            &state,
            &auth,
            workspace.id,
            &spec,
            &models,
            PURPOSE_RUN,
            None,
        )
        .await
        .map(|run| run_view(&run))
    }
    .await;
    settle_receipt(&state, &auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

/// Settle or release an idempotency receipt with the handler's outcome.
pub(crate) async fn settle_receipt(
    state: &AppState,
    auth: &Auth,
    receipt: Option<crate::idempotency::Receipt>,
    outcome: &Result<Value, ApiError>,
) {
    match (outcome, receipt) {
        (Err(_), Some(receipt)) => receipt.release(state, auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(state, auth, 202, &enveloped(value)).await,
        _ => {}
    }
}

/// Reserve and queue one item per model (per language, for a dub). Shared by runs, finishes and
/// reference sheets.
///
/// Every item is created `queued`, whatever the team's parallel-job limit: the worker starts them
/// in order as slots free up.
///
/// # Errors
///
/// 402 when the balance does not cover every item's reservation, 429 (with `Retry-After`) when
/// the team already has [`MAX_QUEUED_ITEMS`] in flight, and the store's own failures.
pub async fn start(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    spec: &RunSpec,
    models: &[&CatalogModel],
    purpose: &'static str,
    source_item: Option<Uuid>,
) -> Result<RunWithItems, ApiError> {
    let slots = items_of(spec, models);
    // A pre-check, so a full queue hears 429 before anything is written; the store repeats it
    // under the team's row lock.
    let active = state.store.active_lab_items(auth.team).await?;
    if crate::store::within_queue_limit(active, slots.len(), MAX_QUEUED_ITEMS).is_err() {
        return Err(queue_full());
    }

    let run_id = looptake_core::uuid_v4(state.entropy.as_ref());
    // One seed for the run, kept on it and on each item whose model takes a seed, so a finish
    // repeats it. An item whose model takes none keeps no seed: none shaped its output.
    let seed = spec
        .seed
        .unwrap_or_else(|| random_seed(state.entropy.as_ref()));
    let mut params = spec.params();
    params["seed"] = json!(seed);
    let (allowance, terms) = common::terms(state, auth.team).await?;
    let items = slots
        .into_iter()
        .map(|slot| {
            let id = looptake_core::uuid_v4(state.entropy.as_ref());
            let quote = looptake_core::micros_for_usd(slot.usd);
            let reserved = looptake_core::hold_for(quote);
            let lane = allowance.lane(
                &looptake_core::UsageJob {
                    model: &slot.model,
                    tier: &slot.tier,
                    seconds: slot.seconds,
                    count: slot.count,
                },
                false,
            );
            LabItemReservation {
                item: NewLabItem {
                    id,
                    run_id,
                    model: slot.model,
                    tier: slot.tier,
                    seed: if slot.seeded {
                        i64::try_from(seed).ok()
                    } else {
                        None
                    },
                    quote_micros: quote,
                    reserved_micros: reserved,
                    lane,
                    params: slot.params,
                },
                reservation: Reservation {
                    entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
                    kind: UsageKind::Lab,
                    lane,
                    micros: reserved,
                    ref_id: id,
                    ref_kind: ITEM_REF_KIND,
                    terms,
                },
                job: crate::jobs::lab_item_in_lane(
                    looptake_core::JobId::generate(state.entropy.as_ref()),
                    workspace,
                    id,
                    lane,
                    allowance.features().priority_queue,
                ),
            }
        })
        .collect::<Vec<_>>();

    let reservation = LabReservation {
        run: NewLabRun {
            id: run_id,
            workspace_id: workspace,
            kind: spec.kind,
            prompt: spec.prompt.clone(),
            draft: spec.draft,
            purpose,
            source_item_id: source_item,
            params,
        },
        items,
        queue_limit: MAX_QUEUED_ITEMS,
    };
    let run = match state.store.start_lab_run(auth.team, reservation).await {
        Ok(run) => run,
        Err(looptake_db::DbError::QuotaExhausted {
            metric: LAB_QUEUE_METRIC,
        }) => return Err(queue_full()),
        Err(other) => return Err(other.into()),
    };
    common::notify_usage(state, auth.team, workspace).await;
    Ok(run)
}

/// One item a run makes, before it has an id.
pub(crate) struct Slot {
    pub(crate) model: String,
    pub(crate) tier: String,
    /// Whether the model takes the run's seed.
    pub(crate) seeded: bool,
    /// The quote, at the provider's price.
    pub(crate) usd: f64,
    pub(crate) params: Value,
    /// The settings the lane is decided on: seconds of video and outputs asked for.
    pub(crate) seconds: Option<u32>,
    pub(crate) count: u32,
}

/// The items a run makes: one per model (per language, for a dub), or for a clip tool one item
/// that runs no model and is quoted at nothing.
pub(crate) fn items_of(spec: &RunSpec, models: &[&CatalogModel]) -> Vec<Slot> {
    if spec.kind.is_clip_tool() {
        return vec![Slot {
            model: CLIP_TOOL_MODEL.to_owned(),
            tier: looptake_core::catalog::ANY_TIER.to_owned(),
            seeded: false,
            usd: 0.0,
            params: json!({}),
            seconds: None,
            count: 1,
        }];
    }
    spec.slots(models)
        .into_iter()
        .map(|(model, params)| Slot {
            model: model.id.clone(),
            tier: spec.tier_for(model),
            seeded: model.takes_param("seed"),
            usd: spec.quote_usd_for(model),
            params,
            seconds: spec.seconds_for(model),
            count: if model.kind == ModelKind::Image {
                spec.count.unwrap_or(1).max(1)
            } else {
                1
            },
        })
        .collect()
}

fn queue_full() -> ApiError {
    ApiError::RateLimited {
        retry_after_secs: QUEUE_RETRY_AFTER_SECS,
    }
}

/// `GET /lab/runs/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let run = state.store.lab_run(auth.team, id).await?;
    auth.may_reach(run.run.workspace_id)?;
    Ok(ok(run_view(&run)))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishBody {
    pub tier: Option<String>,
    pub upscale: Option<bool>,
}

/// `POST /lab/items/{id}/finish`: a draft re-run at its final tier with the same prompt, seed
/// and references, or the clip sent to the upscale model. A new run with one item.
pub async fn finish(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Id(id): Id<Uuid>,
    Body(body): Body<FinishBody>,
) -> Result<Response, ApiError> {
    let fingerprint = json!({ "item": id, "tier": body.tier, "upscale": body.upscale });
    let receipt = match claim(
        &state,
        &auth,
        &headers,
        "POST /lab/items/*/finish",
        &fingerprint,
    )
    .await?
    {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = finish_inner(&state, &auth, id, &body).await;
    settle_receipt(&state, &auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

async fn finish_inner(
    state: &AppState,
    auth: &Auth,
    id: Uuid,
    body: &FinishBody,
) -> Result<Value, ApiError> {
    let (run, item) = state.store.lab_item(auth.team, id).await?;
    auth.may_reach(run.workspace_id)?;
    if item.status != ItemStatus::Succeeded {
        return Err(ApiError::Conflict(
            "Only a succeeded item can be finished. Wait for it, or run it again.",
        ));
    }
    let workspace = state.store.workspace(auth.team, run.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let (spec, model) = finish_spec(&run, &item, body)?;
    let finished = start(
        state,
        auth,
        run.workspace_id,
        &spec,
        &[model],
        PURPOSE_FINISH,
        Some(item.id),
    )
    .await?;
    Ok(run_view(&finished))
}

/// The run a finish starts: the same prompt, seed and references at the final tier, or the
/// item's clip at the upscale model.
///
/// # Errors
///
/// [`ApiError::Invalid`] for a tier the model does not offer or an image sent to upscale, and
/// [`ApiError::Conflict`] for an item already at the tier asked for.
pub fn finish_spec(
    run: &LabRun,
    item: &LabItem,
    body: &FinishBody,
) -> Result<(RunSpec, &'static CatalogModel), ApiError> {
    if !matches!(
        run.kind,
        LabKind::Image | LabKind::Video | LabKind::Edit | LabKind::Upscale | LabKind::Avatar
    ) {
        return Err(ApiError::Conflict(
            "Only image and video takes can be finished.",
        ));
    }
    let mut spec = RunSpec::from_run(run);
    spec.draft = false;
    spec.seed = item
        .seed
        .and_then(|seed| u64::try_from(seed).ok())
        .filter(|seed| *seed <= MAX_SEED)
        .or(spec.seed);
    if body.upscale == Some(true) {
        if run.kind == LabKind::Image {
            return Err(ApiError::Invalid("Only a clip can be upscaled."));
        }
        let source = item
            .outputs
            .as_array()
            .and_then(|outputs| outputs.iter().find(|output| output["kind"] == "video"))
            .and_then(|output| output["url"].as_str())
            .ok_or(ApiError::Conflict("This item has no clip to upscale."))?;
        let model = Catalog::get()
            .of_kind(ModelKind::Upscale)
            .next()
            .ok_or(ApiError::Unavailable("No upscale model is available."))?;
        let seconds = item.outputs.as_array().and_then(|outputs| {
            outputs
                .iter()
                .find_map(|output| output["seconds"].as_u64())
                .and_then(|seconds| u32::try_from(seconds).ok())
        });
        spec = RunSpec {
            kind: LabKind::Upscale,
            prompt: run.prompt.clone(),
            draft: false,
            tier: body.tier.clone(),
            seconds: seconds.or(spec.seconds).or(Some(
                model
                    .durations
                    .first()
                    .copied()
                    .unwrap_or(looptake_core::catalog::DEFAULT_QUOTE_SECONDS),
            )),
            aspect_ratio: None,
            audio: None,
            count: None,
            seed: None,
            references: Vec::new(),
            first_frame: None,
            last_frame: None,
            source_video_url: Some(source.to_owned()),
            source_image_url: None,
            sound: AudioSpec::default(),
            tools: ToolSpec::default(),
        };
        if let Some(tier) = &spec.tier
            && !model.has_tier(tier)
        {
            return Err(ApiError::Invalid("`tier` is not one this model offers."));
        }
        return Ok((spec, model));
    }
    let model = Catalog::get().model(&item.model).ok_or(ApiError::Conflict(
        "This item's model is no longer in the catalog.",
    ))?;
    let tier = body
        .tier
        .clone()
        .unwrap_or_else(|| model.final_tier().to_owned());
    if model.price.rates.get(&tier).is_none() {
        return Err(ApiError::Invalid("`tier` is not one this model offers."));
    }
    if tier == item.tier {
        return Err(ApiError::Conflict(
            "This item already ran at that tier. Name a higher `tier`, or send `upscale: true`.",
        ));
    }
    spec.tier = Some(tier);
    Ok((spec, model))
}

// ── the Advisor and the Director ────────────────────────────────────────────

/// The longest idea or shot the writing helpers take, in characters.
const MAX_IDEA_CHARS: usize = looptake_agent::lab::MAX_IDEA_CHARS;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdviseBody {
    pub prompt: Option<String>,
    pub kind: Option<String>,
    pub seconds: Option<u32>,
    pub tier: Option<String>,
    pub references: Option<u32>,
    pub audio: Option<bool>,
    pub budget_usd: Option<f64>,
}

/// `POST /lab/advise`: ranked picks for a shot. Hard constraints are applied in code; the model
/// only ranks and explains, and a failed model call ranks by tags and price instead. Billed at the
/// model's receipt plus the markup; a fallback that called no model is free.
pub async fn advise(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Body(body): Body<AdviseBody>,
) -> Result<Response, ApiError> {
    let prompt = common::required_text(
        body.prompt.as_deref(),
        MAX_IDEA_CHARS,
        "`prompt` is required.",
        "`prompt` is longer than 2,000 characters.",
    )?;
    let kind = body
        .kind
        .as_deref()
        .unwrap_or("video")
        .parse::<ModelKind>()
        .map_err(|_| ApiError::Invalid("`kind` must be video, image, edit, upscale or avatar."))?;
    if body
        .budget_usd
        .is_some_and(|budget| !budget.is_finite() || budget < 0.0)
    {
        return Err(ApiError::Invalid("`budgetUsd` must be a positive amount."));
    }
    let input = looptake_agent::lab::AdviseInput {
        prompt,
        kind: Some(kind),
        seconds: body.seconds,
        tier: body.tier.filter(|tier| !tier.trim().is_empty()),
        references: body.references.unwrap_or(0),
        audio: body.audio,
        budget_usd: body.budget_usd,
    };
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let advice = looptake_agent::lab::advise(&meter, &input).await;
    common::record_language_model(
        &state,
        auth.team,
        "lab.advise",
        meter.spent_usd(),
        meter.calls(),
    )
    .await;
    Ok(ok(json!(advice)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CastBody {
    pub label: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComposeBody {
    pub idea: Option<String>,
    pub kind: Option<String>,
    pub look: Option<String>,
    pub moves: Option<Vec<String>>,
    /// Camera moves and Director controls by id: their text goes after `look` and `moves`.
    pub director: Option<looptake_agent::presets::DirectorChoices>,
    pub cast: Option<Vec<CastBody>>,
    pub seconds: Option<u32>,
    pub workspace_id: Option<WorkspaceId>,
    /// With `notes`: the prompt of the take to do again.
    pub prompt: Option<String>,
    /// With `prompt`: what to change in the take.
    pub notes: Option<String>,
}

/// The longest notes on a take, in characters.
pub const MAX_NOTES_CHARS: usize = 1_000;

/// What the writer reads as the idea of a revision sent without one.
const REVISION_IDEA: &str = "The idea of the current prompt.";

/// `POST /lab/compose`: "Write it for me". Director fields from a one-line idea, the prompt they
/// render to with the look and camera moves, and the Twist meter. Billed at the model's receipt
/// plus the markup.
pub async fn compose(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Body(body): Body<ComposeBody>,
) -> Result<Response, ApiError> {
    let revision = match (body.prompt.as_deref(), body.notes.as_deref()) {
        (None, None) => None,
        (prompt, notes) => Some(looptake_agent::lab::Revision {
            prompt: common::required_text(
                prompt,
                MAX_PROMPT_CHARS,
                "`prompt` is required with `notes`: the prompt of the take to do again.",
                "`prompt` is longer than 8,000 characters.",
            )?,
            notes: common::required_text(
                notes,
                MAX_NOTES_CHARS,
                "`notes` is required with `prompt`: what to change in the take.",
                "`notes` is longer than 1,000 characters.",
            )?,
        }),
    };
    let idea = match (body.idea.as_deref(), &revision) {
        (None, Some(_)) => REVISION_IDEA.to_owned(),
        (idea, _) => common::required_text(
            idea,
            MAX_IDEA_CHARS,
            "`idea` is required.",
            "`idea` is longer than 2,000 characters.",
        )?,
    };
    let kind = match body.kind.as_deref().unwrap_or("video") {
        "video" => ModelKind::Video,
        "image" => ModelKind::Image,
        _ => return Err(ApiError::Invalid("`kind` must be video or image.")),
    };
    let mut moves = body.moves.unwrap_or_default();
    if moves.len() > 10 || body.cast.as_ref().is_some_and(|cast| cast.len() > 6) {
        return Err(ApiError::Invalid(
            "`moves` takes at most 10 and `cast` at most 6.",
        ));
    }
    let directed = match &body.director {
        Some(choices) => {
            looptake_agent::presets::check_choices(choices)
                .map_err(|error| ApiError::Invalid(error.message()))?;
            looptake_agent::presets::direct(choices)
        }
        None => looptake_agent::presets::Directed::default(),
    };
    moves.extend(directed.camera);
    let look = [body.look.unwrap_or_default(), directed.look]
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let cast = body
        .cast
        .unwrap_or_default()
        .into_iter()
        .map(|entry| looptake_agent::lab::CastRef {
            label: entry
                .label
                .unwrap_or_default()
                .trim()
                .chars()
                .take(40)
                .collect(),
            description: entry
                .description
                .unwrap_or_default()
                .chars()
                .take(MAX_IDEA_CHARS)
                .collect(),
        })
        .collect::<Vec<_>>();
    let mut cast = cast;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    for element in super::elements::cast_of(
        &state,
        auth.team,
        workspace.id,
        &idea,
        &std::collections::BTreeMap::new(),
    )
    .await?
    {
        // Labelled with the mention, so the prompt the Director writes resolves again on run.
        cast.push(looptake_agent::lab::CastRef {
            label: format!("@{}", element.handle),
            description: [
                element.body.description.as_str(),
                element.body.persona.as_str(),
            ]
            .iter()
            .filter(|part| !part.trim().is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_IDEA_CHARS)
            .collect(),
        });
    }
    let input = looptake_agent::lab::ComposeInput {
        idea,
        revision,
        kind,
        look: Some(look).filter(|look| !look.is_empty()),
        moves,
        cast,
        seconds: body.seconds,
    };
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let composed = looptake_agent::lab::compose(&meter, &input).await;
    common::record_language_model(
        &state,
        auth.team,
        "lab.compose",
        meter.spent_usd(),
        meter.calls(),
    )
    .await;
    let composed = composed.map_err(|error| {
        tracing::warn!(%error, "the director's model call failed");
        ApiError::Unavailable("The writer did not answer. Try again in a moment.")
    })?;
    Ok(ok(json!(composed)))
}

// ── views ───────────────────────────────────────────────────────────────────

/// A run's status, from its items: still working while any item is, else succeeded if any item
/// succeeded.
#[must_use]
pub fn run_status(items: &[LabItem]) -> &'static str {
    if items.iter().any(|item| item.status == ItemStatus::Running) {
        "running"
    } else if items.iter().any(|item| item.status == ItemStatus::Queued) {
        "queued"
    } else if items
        .iter()
        .any(|item| item.status == ItemStatus::Succeeded)
    {
        "succeeded"
    } else {
        "failed"
    }
}

/// One run, as every Lab endpoint answers it.
#[must_use]
pub fn run_view(row: &RunWithItems) -> Value {
    let run = &row.run;
    json!({
        "id": run.id,
        "workspaceId": run.workspace_id,
        "kind": run.kind.as_str(),
        "prompt": run.prompt,
        "draft": run.draft,
        "purpose": run.purpose,
        "sourceItemId": run.source_item_id,
        "status": run_status(&row.items),
        "aspectRatio": run.params["aspectRatio"],
        "seconds": run.params["seconds"],
        "params": run.params,
        "items": row.items.iter().map(item_view).collect::<Vec<_>>(),
        "createdAt": view::stamp(run.created_at),
    })
}

/// One item.
#[must_use]
pub fn item_view(item: &LabItem) -> Value {
    json!({
        "id": item.id,
        "model": item.model,
        "tier": item.tier,
        "status": item.status.as_str(),
        "lane": item.lane.as_str(),
        "providerUsd": item.provider_usd,
        "seed": item.seed,
        "params": item.params,
        "outputs": item.outputs,
        "transcript": item.transcript,
        "liked": item.liked,
        "downloadedAt": item.downloaded_at.map(view::stamp),
        "error": item.error,
        "createdAt": view::stamp(item.created_at),
        "startedAt": item.started_at.map(view::stamp),
        "finishedAt": item.finished_at.map(view::stamp),
    })
}

#[cfg(test)]
mod tests {
    use crate::store::LabStore as _;
    use crate::testing::Harness;
    use serde_json::json;

    fn seedance(models: &[&str]) -> serde_json::Value {
        json!({
            "kind": "video",
            "prompt": "A fox skateboards through a night market, handheld drift.",
            "models": models,
            "draft": true,
            "seconds": 4,
            "aspectRatio": "9:16",
        })
    }

    #[tokio::test]
    async fn the_catalog_is_public_and_filters_by_kind_and_tag() {
        let harness = Harness::new().await;
        let all = harness
            .request_from_ip("10.1.0.1", "GET", "/api/v1/models")
            .await;
        assert_eq!(all.status, 200, "no credential needed");
        assert_eq!(all.data()["models"].as_array().map(Vec::len), Some(154));

        let images = harness
            .request_from_ip("10.1.0.2", "GET", "/api/v1/models?kind=image&tag=vector")
            .await;
        assert_eq!(images.status, 200);
        let models = images.data()["models"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(!models.is_empty());
        assert!(models.iter().all(|m| m["kind"] == "image"));
        assert!(models.iter().all(|m| {
            m["tags"]
                .as_array()
                .is_some_and(|t| t.contains(&json!("vector")))
        }));
        let bad = harness
            .request_from_ip("10.1.0.3", "GET", "/api/v1/models?kind=audio")
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn a_quote_is_a_share_of_the_month_and_never_an_amount_in_the_cloud() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "bytedance/seedance-2.5", "tier": "480p", "seconds": 4 }),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let usage = &reply.data()["usage"];
        assert_eq!(usage["lane"], "metered");
        // $0.4112 of Ultra's $50: 0.8%.
        assert_eq!(usage["percentOfBudget"], json!(0.8));
        assert_eq!(usage["moreLikeThis"], json!(121));
        assert!(usage["costUsd"].is_null());
        assert_eq!(reply.data()["priceIsEstimate"], json!(false));

        // An unlimited model at its default settings runs relaxed and takes nothing.
        let relaxed = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "black-forest-labs/flux-3-image-klein", "tier": "1K" }),
            )
            .await;
        assert_eq!(relaxed.data()["usage"]["lane"], "relaxed");
        assert_eq!(relaxed.data()["usage"]["percentOfBudget"], json!(0.0));

        let unknown = harness
            .post("/api/v1/models/quote", json!({ "model": "nobody/nothing" }))
            .await;
        assert_eq!(unknown.status, 400);
    }

    #[tokio::test]
    async fn with_billing_off_a_quote_is_the_provider_cost() {
        let harness = Harness::new().await.with_billing_off();
        let reply = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "bytedance/seedance-2.5", "tier": "480p", "seconds": 4 }),
            )
            .await;
        let usage = &reply.data()["usage"];
        assert_eq!(usage["costUsd"], json!(0.4112));
        assert!(usage["percentOfBudget"].is_null());
    }

    #[tokio::test]
    async fn an_edit_is_quoted_and_held_for_every_picture_it_sends() {
        let harness = Harness::new().await;
        let quoted = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "openai/gpt-image-2", "tier": "medium", "images": 2 }),
            )
            .await;
        assert_eq!(quoted.status, 200, "{:?}", quoted.body());
        // $0.03168 for the picture made and $0.0538 for each picture sent: $0.13928 of $50.
        assert_eq!(quoted.data()["usage"]["percentOfBudget"], json!(0.2));

        let photo = "https://cdn.example.com/cup.png";
        let run = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "image", "prompt": "The cup on a beach.", "models": ["openai/gpt-image-2"],
                    "tier": "medium", "references": [photo, "https://cdn.example.com/sand.png"]
                }),
            )
            .await;
        assert_eq!(run.status, 202, "{:?}", run.body());
        let gpt = catalog("openai/gpt-image-2");
        let usd = looptake_core::provider_usd(
            gpt,
            &looptake_core::QuoteInput {
                tier: Some("medium".to_owned()),
                count: Some(1),
                images: Some(2),
                ..looptake_core::QuoteInput::default()
            },
        );
        let (credits, hold) = micros_and_hold(usd);
        assert_eq!(credits, 139_280);
        assert_eq!(quote_of(&harness, &run.data()["items"][0]), credits);
        assert_eq!(held_of(&harness, &run.data()["items"][0]), hold);

        // An image tool sends its one picture.
        let cutout = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "cutout", "sourceImageUrl": photo, "models": ["openai/gpt-image-2"] }),
            )
            .await;
        assert_eq!(cutout.status, 202, "{:?}", cutout.body());
        let one = looptake_core::provider_usd(
            gpt,
            &looptake_core::QuoteInput {
                count: Some(1),
                images: Some(1),
                ..looptake_core::QuoteInput::default()
            },
        );
        assert_eq!(
            quote_of(&harness, &cutout.data()["items"][0]),
            micros_and_hold(one).0
        );
    }

    #[tokio::test]
    async fn a_compare_run_reserves_every_item_and_queues_one_job_each() {
        let harness = Harness::new().await;
        let before = harness.store.usage_book(harness.team).used;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                seedance(&["bytedance/seedance-2.5", "bytedance/seedance-2.0-fast"]),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["status"], "queued");
        let items = data["items"].as_array().cloned().unwrap_or_default();
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0]["tier"], "480p",
            "a draft runs at the cheapest tier"
        );
        // $0.4112, and 0.040352 x 4 = 0.161408.
        assert_eq!(quote_of(&harness, &items[0]), 411_200);
        assert_eq!(quote_of(&harness, &items[1]), 161_408);
        // Held at 1.5 times.
        assert_eq!(held_of(&harness, &items[0]), 616_800);
        assert_eq!(held_of(&harness, &items[1]), 242_112);
        assert_eq!(
            harness.store.usage_book(harness.team).used,
            before + 616_800 + 242_112
        );
        let jobs = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::LAB_ITEM)
            .count();
        assert_eq!(jobs, 2);

        let id = data["id"].as_str().expect("an id").to_owned();
        let fetched = harness.get(&format!("/api/v1/lab/runs/{id}")).await;
        assert_eq!(fetched.status, 200);
        assert_eq!(fetched.data()["items"][0]["status"], "queued");
        assert_eq!(fetched.data()["params"]["aspectRatio"], "9:16");
        let listed = harness.get("/api/v1/lab/runs").await;
        assert_eq!(listed.status, 200);
        assert_eq!(listed.body()["pagination"]["total"], json!(1));
    }

    #[tokio::test]
    async fn one_tier_for_a_compare_resolves_per_model() {
        // `720p` exists on Seedance 2.5 and not on Hailuo 3, which falls back to its default.
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "video",
                    "prompt": "A fox skateboards through a night market.",
                    "models": ["bytedance/seedance-2.5", "minimax/hailuo-3"],
                    "tier": "720p",
                    "seconds": 6,
                    "audio": true,
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let items = reply.data()["items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(items[0]["tier"], "720p");
        assert_eq!(items[1]["tier"], "2K");
    }

    #[tokio::test]
    async fn a_talking_photo_takes_its_portrait_and_its_voice_as_references() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "avatar",
                    "prompt": "Three numbers decide your reorder point.",
                    "models": ["heygen/avatar-iv"],
                    "seconds": 6,
                    "references": [
                        "https://cdn.example.com/mara.png",
                        "https://cdn.example.com/voice.mp3"
                    ],
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        // 0.05 a second at 720p, for 6 seconds.
        assert_eq!(quote_of(&harness, &reply.data()["items"][0]), 300_000);
    }

    #[tokio::test]
    async fn a_seed_is_refused_only_when_asked_of_a_model_that_cannot_take_it() {
        let harness = Harness::new().await;
        let mut asked = seedance(&["bytedance/seedance-2.5", "kwaivgi/kling-v3.0-std"]);
        asked["seconds"] = json!(5);
        let unseeded = harness.post("/api/v1/lab/runs", asked.clone()).await;
        assert_eq!(unseeded.status, 202, "no seed asked: {:?}", unseeded.body());
        // The run keeps its random seed; only the item whose model takes one carries it.
        let data = unseeded.data();
        let seeds: std::collections::BTreeMap<_, _> = data["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| (item["model"].as_str().expect("model"), item["seed"].clone()))
            .collect();
        assert_eq!(seeds["bytedance/seedance-2.5"], data["params"]["seed"]);
        assert_eq!(seeds["kwaivgi/kling-v3.0-std"], json!(null));
        asked["seed"] = json!(7);
        let refused = harness.post("/api/v1/lab/runs", asked).await;
        assert_eq!(refused.status, 400, "Kling takes no seed");
        assert!(refused.message().contains("seed"), "{}", refused.message());
        let mut seeded = seedance(&["bytedance/seedance-2.5"]);
        seeded["seed"] = json!(7);
        assert_eq!(harness.post("/api/v1/lab/runs", seeded).await.status, 202);
    }

    #[tokio::test]
    async fn a_short_balance_is_a_402_that_writes_nothing() {
        let harness = Harness::new().await;
        harness.drain().await;
        let rows = harness.store.usage_rows().len();
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                seedance(&["bytedance/seedance-2.5", "bytedance/seedance-2.0"]),
            )
            .await;
        assert_eq!(reply.status, 402, "{:?}", reply.body());
        assert_eq!(reply.error_type().as_deref(), Some("usage_limit_reached"));
        assert_eq!(harness.store.usage_rows().len(), rows);
        assert!(harness.store.lab_item_rows().is_empty());
    }

    /// The items of a run, oldest first, as the worker would try them.
    fn item_ids(reply: &crate::testing::Reply) -> Vec<uuid::Uuid> {
        reply.data()["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|item| item["id"].as_str().expect("an id").parse().expect("a uuid"))
            .collect()
    }

    /// The run's item ids in the order the worker starts them: by creation, then by id.
    fn ids_in_creation_order(harness: &Harness, reply: &crate::testing::Reply) -> Vec<uuid::Uuid> {
        let rows = harness.store.lab_item_rows();
        let mut ids = item_ids(reply);
        ids.sort_by_key(|id| {
            rows.iter()
                .find(|row| row.id == *id)
                .map(|row| (row.created_at, row.id))
        });
        ids
    }

    #[tokio::test]
    async fn past_the_parallel_limit_items_queue_and_start_as_slots_free() {
        let harness = Harness::new().await;
        // Four metered models: Seedance 2.0 Mini is unlimited on Ultra and would run relaxed.
        let models = [
            "bytedance/seedance-2.5",
            "bytedance/seedance-2.0",
            "bytedance/seedance-2.0-fast",
            "bytedance/seedance-1-5-pro",
        ];
        let reply = harness.post("/api/v1/lab/runs", seedance(&models)).await;
        assert_eq!(
            reply.status,
            202,
            "past the parallel limit is a queue, not a 429: {:?}",
            reply.body()
        );
        assert!(
            reply.data()["items"]
                .as_array()
                .is_some_and(|items| items.iter().all(|item| item["status"] == "queued"))
        );

        // The worker's claim, in creation order, at the tier the billing screen reports.
        let billing = harness
            .get_as_session(&harness.session, "/api/session/billing")
            .await
            .data();
        assert_eq!(billing["parallelJobs"], 8, "Ultra runs eight: {billing:?}");
        // Three slots, so the fourth of four waits.
        let limit = looptake_db::lab::Slots {
            parallel: Some(3),
            seats: 1,
        };
        let ids = ids_in_creation_order(&harness, &reply);
        for id in &ids[..3] {
            let claim = harness
                .store
                .claim_lab_item(harness.team, *id, limit)
                .await
                .expect("claim");
            assert!(
                matches!(claim, looptake_db::lab::ItemClaim::Started(_)),
                "{claim:?}"
            );
        }
        assert_eq!(
            harness
                .store
                .claim_lab_item(harness.team, ids[3], limit)
                .await
                .expect("claim"),
            looptake_db::lab::ItemClaim::Waiting,
            "the fourth waits for a slot"
        );
        harness
            .store
            .settle_lab_item(ids[0], looptake_db::lab::ItemStatus::Succeeded);
        let fourth = harness
            .store
            .claim_lab_item(harness.team, ids[3], limit)
            .await
            .expect("claim");
        assert!(
            matches!(fourth, looptake_db::lab::ItemClaim::Started(_)),
            "a finished item frees its slot: {fourth:?}"
        );
    }

    #[tokio::test]
    async fn the_plan_sets_the_parallel_jobs_and_seats_multiply_them() {
        async fn jobs(harness: &Harness) -> serde_json::Value {
            harness
                .get_as_session(&harness.session, "/api/session/billing")
                .await
                .data()["parallelJobs"]
                .clone()
        }
        let harness = Harness::new().await;
        assert_eq!(jobs(&harness).await, 8, "Ultra");
        let now = looptake_core::Clock::now(harness.clock.as_ref());
        harness.store.put_subscription(
            harness.team,
            looptake_core::Subscription {
                plan: looptake_core::PlanId::Team,
                interval: looptake_core::Interval::Monthly,
                seats: 4,
                status: looptake_core::SubscriptionStatus::Active,
                source: looptake_core::Source::Grant,
                started_at: now,
                period_start: now,
                period_end: now + chrono::TimeDelta::days(30),
                budget_override: None,
                parallel_jobs_override: None,
            },
        );
        assert_eq!(jobs(&harness).await, 12, "Team: three a seat");
        let off = Harness::new().await.with_billing_off();
        assert!(jobs(&off).await.is_null(), "no limit with billing off");
    }

    #[tokio::test]
    async fn a_full_queue_is_the_one_429_and_says_when_to_come_back() {
        // Billing off, so only the queue can refuse.
        let harness = Harness::new().await.with_billing_off();
        let six = [
            "bytedance/seedance-2.5",
            "bytedance/seedance-2.0",
            "bytedance/seedance-2.0-fast",
            "bytedance/seedance-2.0-mini",
            "bytedance/seedance-1-5-pro",
            "google/veo-3.1-fast",
        ];
        // Sixteen runs of six fill 96 of the 100 places.
        for run in 0..16 {
            let reply = harness.post("/api/v1/lab/runs", seedance(&six)).await;
            assert_eq!(reply.status, 202, "run {run}: {:?}", reply.body());
        }
        let rows = harness.store.usage_rows().len();
        let refused = harness.post("/api/v1/lab/runs", seedance(&six)).await;
        assert_eq!(refused.status, 429, "{:?}", refused.body());
        assert_eq!(refused.header("retry-after").as_deref(), Some("30"));
        assert_eq!(
            harness.store.usage_rows().len(),
            rows,
            "nothing was charged"
        );
        let four = harness.post("/api/v1/lab/runs", seedance(&six[..4])).await;
        assert_eq!(four.status, 202, "exactly 100 fit");
    }

    #[tokio::test]
    async fn a_model_that_cannot_meet_the_run_is_refused_before_any_charge() {
        let harness = Harness::new().await;
        let rows = harness.store.usage_rows().len();
        for body in [
            // An image model in a video run.
            seedance(&["bytedance/seedance-2.5", "openai/gpt-image-2"]),
            // Veo makes 4, 6 or 8 seconds, not 5.
            json!({ "kind": "video", "prompt": "p", "models": ["google/veo-3.1"], "seconds": 5 }),
            // Seven models.
            seedance(&[
                "bytedance/seedance-2.5",
                "bytedance/seedance-2.0",
                "bytedance/seedance-2.0-fast",
                "bytedance/seedance-2.0-mini",
                "google/veo-3.1",
                "google/veo-3.1-fast",
                "google/veo-3.1-lite",
            ]),
            // An edit with no source length.
            json!({
                "kind": "edit", "prompt": "make it claymation",
                "models": ["black-forest-labs/flux-video-edit"],
                "sourceVideoUrl": "https://cdn.example.com/clip.mp4",
            }),
            json!({ "kind": "video", "prompt": "p", "models": ["bytedance/seedance-2.5"], "nope": 1 }),
        ] {
            let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(reply.status, 400, "{body}: {:?}", reply.body());
        }
        assert_eq!(harness.store.usage_rows().len(), rows);
    }

    #[tokio::test]
    async fn a_retried_run_replays_rather_than_charging_twice() {
        let harness = Harness::new().await;
        let body = seedance(&["bytedance/seedance-2.5"]);
        let first = harness
            .post_with_key("/api/v1/lab/runs", body.clone(), "lab-key-1")
            .await;
        assert_eq!(first.status, 202);
        let rows = harness.store.usage_rows().len();
        let again = harness
            .post_with_key("/api/v1/lab/runs", body, "lab-key-1")
            .await;
        assert_eq!(again.status, 202);
        assert_eq!(again.data()["id"], first.data()["id"]);
        assert_eq!(harness.store.usage_rows().len(), rows);
    }

    #[tokio::test]
    async fn a_seed_must_fit_a_signed_32_bit_integer() {
        let harness = Harness::new().await;
        for wrong in [
            json!(2_147_483_648_u64),
            json!(3_000_000_000_u64),
            json!(-1),
            json!(1.5),
        ] {
            let mut body = seedance(&["bytedance/seedance-2.5"]);
            body["seed"] = wrong.clone();
            let refused = harness.post("/api/v1/lab/runs", body).await;
            assert_eq!(refused.status, 400, "{wrong}");
            assert_eq!(
                refused.message(),
                "`seed` must be a whole number from 0 to 2147483647."
            );
        }
        let mut body = seedance(&["bytedance/seedance-2.5"]);
        body["seed"] = json!(super::MAX_SEED);
        let kept = harness.post("/api/v1/lab/runs", body).await;
        assert_eq!(kept.status, 202, "{:?}", kept.body());
        assert_eq!(kept.data()["items"][0]["seed"], json!(2_147_483_647));
        assert_eq!(kept.data()["params"]["seed"], json!(2_147_483_647));
    }

    #[test]
    fn a_generated_seed_is_never_above_the_cap() {
        let entropy = looptake_core::SeededEntropy::for_tests(11);
        let seeds: Vec<u64> = (0..2_000).map(|_| super::random_seed(&entropy)).collect();
        assert!(seeds.iter().all(|seed| *seed <= super::MAX_SEED));
        // The top bit is masked off, not the range halved again.
        assert!(seeds.iter().any(|seed| *seed > super::MAX_SEED / 2));
    }

    #[tokio::test]
    async fn finish_re_runs_a_draft_at_the_final_tier_with_the_same_seed() {
        let harness = Harness::new().await;
        let draft = harness
            .post("/api/v1/lab/runs", seedance(&["bytedance/seedance-2.5"]))
            .await;
        let item = draft.data()["items"][0].clone();
        let id = item["id"].as_str().expect("id").to_owned();
        // A generated seed is in range and kept on the run as well as on the item.
        assert!(
            item["seed"]
                .as_u64()
                .is_some_and(|seed| seed <= super::MAX_SEED),
            "{item}"
        );
        assert_eq!(draft.data()["params"]["seed"], item["seed"]);
        let early = harness
            .post(&format!("/api/v1/lab/items/{id}/finish"), json!({}))
            .await;
        assert_eq!(early.status, 409, "a queued draft cannot be finished");

        let item_id: uuid::Uuid = id.parse().expect("uuid");
        harness.store.with_lab_item(item_id, |row| {
            row.status = looptake_db::lab::ItemStatus::Succeeded;
            row.outputs =
                json!([{ "url": "https://cdn.looptake.com/a.mp4", "kind": "video", "seconds": 4 }]);
        });
        let finished = harness
            .post(&format!("/api/v1/lab/items/{id}/finish"), json!({}))
            .await;
        assert_eq!(finished.status, 202, "{:?}", finished.body());
        let data = finished.data();
        assert_eq!(data["purpose"], "finish");
        assert_eq!(data["sourceItemId"], json!(id));
        assert_eq!(data["items"][0]["tier"], "720p");
        assert_eq!(data["items"][0]["seed"], item["seed"]);
        assert_eq!(data["params"]["seed"], item["seed"]);
        // 0.23112 x 4.
        assert_eq!(quote_of(&harness, &data["items"][0]), 924_480);

        // An item seeded before the cap holds a seed no model takes: the run's seed stands in.
        harness.store.with_lab_item(item_id, |row| {
            row.seed = Some(3_000_000_000);
        });
        let legacy = harness
            .post(&format!("/api/v1/lab/items/{id}/finish"), json!({}))
            .await;
        assert_eq!(legacy.status, 202, "{:?}", legacy.body());
        assert_eq!(legacy.data()["items"][0]["seed"], item["seed"]);

        let upscale = harness
            .post(
                &format!("/api/v1/lab/items/{id}/finish"),
                json!({ "upscale": true }),
            )
            .await;
        assert_eq!(upscale.status, 202, "{:?}", upscale.body());
        assert_eq!(upscale.data()["kind"], "upscale");
        assert_eq!(
            upscale.data()["items"][0]["model"],
            "black-forest-labs/flux-video-upscale"
        );
        assert_eq!(
            upscale.data()["params"]["sourceVideoUrl"],
            "https://cdn.looptake.com/a.mp4"
        );
        let run = harness
            .store
            .lab_run(
                harness.team,
                upscale.data()["id"]
                    .as_str()
                    .expect("id")
                    .parse()
                    .expect("uuid"),
            )
            .await
            .expect("stored");
        assert_eq!(run.items.len(), 1);
    }

    #[tokio::test]
    async fn the_advisor_ranks_by_tags_when_the_model_is_silent() {
        // The harness model has nothing scripted, so the call fails and the fallback answers.
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/advise",
                json!({
                    "prompt": "Phone footage of a raccoon at a café counter, talking.",
                    "kind": "video", "seconds": 8, "references": 1, "audio": true,
                    "budgetUsd": 1.0,
                }),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["rankedBy"], "tags");
        assert!(!data["picks"].as_array().is_some_and(Vec::is_empty));
        assert!(
            data["budgetPick"]["usd"]
                .as_f64()
                .is_some_and(|usd| usd <= 1.0)
        );
        assert!(
            data["excluded"]
                .as_array()
                .is_some_and(|list| list.iter().any(|e| e["model"] == "alibaba/wan-2.6"))
        );
    }

    #[tokio::test]
    async fn compose_writes_fields_a_prompt_and_a_twist() {
        let chat = std::sync::Arc::new(looptake_providers::FakeChatProvider::new());
        chat.push_json(
            looptake_core::ChatTask::ScriptWriting,
            json!({
                "shot": "35mm, eye level", "subject": "a raccoon pulling an espresso",
                "place": "a tiled café", "light": "sodium light through the window",
                "surface": "wet fur, chrome", "mood": "tired pride",
                "twist": {"level": 2, "why": "A raccoon at work, unimpressed.", "raise": "Make it his last shift."}
            }),
        );
        let harness = Harness::new().await.with_chat(chat);
        let reply = harness
            .post(
                "/api/v1/lab/compose",
                json!({ "idea": "A raccoon barista", "kind": "image", "look": "Grainy night photo." }),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["twist"]["level"], 2);
        assert_eq!(data["twist"]["label"], "Out of place, with attitude");
        assert_eq!(data["fields"]["subject"], "a raccoon pulling an espresso");
        let prompt = data["prompt"].as_str().unwrap_or_default();
        assert!(prompt.starts_with("Shot: 35mm, eye level."), "{prompt}");
        assert!(prompt.ends_with("Look: Grainy night photo."), "{prompt}");

        let silent = Harness::new().await;
        let refused = silent
            .post(
                "/api/v1/lab/compose",
                json!({ "idea": "x", "kind": "video" }),
            )
            .await;
        assert_eq!(refused.status, 503);
    }

    #[tokio::test]
    async fn compose_revises_a_take_from_its_prompt_and_notes() {
        let chat = std::sync::Arc::new(looptake_providers::FakeChatProvider::new());
        chat.push_json(
            looptake_core::ChatTask::ScriptWriting,
            json!({
                "goal": "Make the viewer laugh.",
                "cast": [], "set": "A closing café at 1am.",
                "beats": [{"at": "0-8s", "action": "He looks into the lens and sighs."}],
                "look": "", "camera": "Close-up at eye level.",
                "sound": {"dialogue": "\"Last one.\" (quiet)", "sfx": "", "music": ""},
                "continuity": "",
                "twist": {"level": 2, "why": "A raccoon at work.", "raise": "Make it his last shift."}
            }),
        );
        let harness = Harness::new().await.with_chat(chat.clone());
        let take = "Goal: A raccoon closes the café.\nBeats:\n- 0-8s: He wipes the counter.";
        let reply = harness
            .post(
                "/api/v1/lab/compose",
                json!({ "prompt": take, "notes": "Open on his face. He talks to the camera." }),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let prompt = reply.data()["prompt"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(prompt.contains("He looks into the lens"), "{prompt}");
        let asked = chat.calls().pop().expect("the writer");
        let user = &asked.messages.last().expect("the request").content;
        assert!(
            user.contains(take) && user.contains("NOTES ON ITS TAKE: Open on his face."),
            "{user}"
        );

        for body in [
            json!({ "prompt": take }),
            json!({ "notes": "Faster." }),
            json!({ "prompt": take, "notes": "x".repeat(super::MAX_NOTES_CHARS + 1) }),
        ] {
            let refused = harness.post("/api/v1/lab/compose", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}");
        }
    }

    #[tokio::test]
    async fn compose_is_recorded_at_its_receipt_and_refused_on_a_used_up_month() {
        let reply = || {
            json!({
                "shot": "35mm", "subject": "a raccoon", "place": "a café", "light": "sodium",
                "surface": "fur", "mood": "pride",
                "twist": {"level": 1, "why": "Out of place.", "raise": "Give him a feeling."}
            })
        };
        let chat = std::sync::Arc::new(looptake_providers::FakeChatProvider::new());
        chat.push_json(looptake_core::ChatTask::ScriptWriting, reply());
        let harness = Harness::new().await.with_chat(chat);
        let before = harness.store.usage_book(harness.team).used;
        let body = json!({ "idea": "A raccoon barista", "kind": "image" });
        assert_eq!(
            harness
                .post("/api/v1/lab/compose", body.clone())
                .await
                .status,
            200
        );
        // One call with a $0.002 receipt.
        assert_eq!(
            harness.store.language_model_records(harness.team),
            vec![("lab.compose".to_owned(), 2_000)]
        );
        assert_eq!(harness.store.usage_book(harness.team).used, before + 2_000);

        // A used-up month refuses before the call.
        harness.drain().await;
        let refused = harness.post("/api/v1/lab/compose", body).await;
        assert_eq!(refused.status, 402, "{}", refused.text());
        assert_eq!(refused.error_type().as_deref(), Some("usage_limit_reached"));
    }

    #[tokio::test]
    async fn every_language_model_feature_is_a_402_on_an_empty_balance() {
        let chat = std::sync::Arc::new(looptake_providers::FakeChatProvider::new());
        let harness = Harness::new().await.with_chat(chat.clone());
        harness.drain().await;
        for (path, body) in [
            (
                "/api/v1/lab/compose",
                json!({ "idea": "x", "kind": "video" }),
            ),
            (
                "/api/v1/lab/advise",
                json!({ "prompt": "x", "kind": "video" }),
            ),
            (
                "/api/v1/looks/from-image",
                json!({ "imageUrl": "https://cdn.example.com/a.jpg" }),
            ),
            (
                "/api/v1/lab/brief",
                json!({ "messages": [{ "role": "user", "content": "an ad" }] }),
            ),
            (
                "/api/v1/generations",
                json!({ "count": 1, "format": "walloftext" }),
            ),
            (
                "/api/v1/brand/analyze",
                json!({ "url": "https://northwind.example" }),
            ),
        ] {
            let reply = harness.post(path, body).await;
            assert_eq!(reply.status, 402, "{path}: {:?}", reply.body());
            assert_eq!(
                reply.error_type().as_deref(),
                Some("usage_limit_reached"),
                "{path}"
            );
            assert!(
                reply.message().contains("unlimited model"),
                "{path}: {}",
                reply.message()
            );
        }
        assert_eq!(chat.call_count(), 0, "no model was asked");
        assert!(
            harness
                .store
                .language_model_records(harness.team)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_look_read_from_an_image_is_saved() {
        let chat = std::sync::Arc::new(looptake_providers::FakeChatProvider::new());
        chat.push_json(
            looptake_core::ChatTask::ScriptWriting,
            json!({
                "name": "Sodium night", "summary": "Orange street light on wet asphalt.",
                "camera": "an old phone", "lens": "wide", "stock": "noisy shadows",
                "grade": "orange cast", "light": "sodium lamps",
                "palette": ["#FF8A00", "#1a1a2e", "#333333"]
            }),
        );
        let harness = Harness::new()
            .await
            .with_chat(std::sync::Arc::clone(&chat) as _);
        let reply = harness
            .post(
                "/api/v1/looks/from-image",
                json!({ "imageUrl": "https://cdn.example.com/night.jpg" }),
            )
            .await;
        assert_eq!(reply.status, 201, "{:?}", reply.body());
        assert_eq!(reply.data()["name"], "Sodium night");
        assert_eq!(reply.data()["palette"][0], "#ff8a00");
        let call = chat
            .call_for(looptake_core::ChatTask::ScriptWriting)
            .expect("a call");
        assert_eq!(call.schema.as_deref(), Some("lab_look_v1"));
        let listed = harness.get("/api/v1/looks").await;
        assert_eq!(listed.data().as_array().map(Vec::len), Some(1));
    }

    /// Micro-USD for a provider USD figure, and the 1.5 times hold.
    fn micros_and_hold(usd: f64) -> (i64, i64) {
        let quote = looptake_core::micros_for_usd(usd);
        (quote, looptake_core::hold_for(quote))
    }

    /// The stored row of an item in a reply.
    fn item_row(harness: &Harness, item: &serde_json::Value) -> looptake_db::lab::LabItem {
        let id: uuid::Uuid = item["id"]
            .as_str()
            .expect("an item id")
            .parse()
            .expect("a uuid");
        harness
            .store
            .lab_item_rows()
            .into_iter()
            .find(|row| row.id == id)
            .expect("the item")
    }

    /// What an item in a reply was quoted, in micro-USD.
    fn quote_of(harness: &Harness, item: &serde_json::Value) -> i64 {
        item_row(harness, item).quote_micros
    }

    /// What an item in a reply holds, in micro-USD.
    fn held_of(harness: &Harness, item: &serde_json::Value) -> i64 {
        item_row(harness, item).reserved_micros
    }

    fn catalog(id: &str) -> &'static looptake_core::CatalogModel {
        looptake_core::Catalog::get()
            .model(id)
            .expect("in the catalog")
    }

    #[tokio::test]
    async fn a_speech_compare_is_quoted_per_character_with_a_voice_per_model() {
        let harness = Harness::new().await;
        let text = "Ship it. ".repeat(50);
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "speech",
                    "prompt": text,
                    "models": ["elevenlabs/eleven-v4", "hexgrad/kokoro-82m"],
                    "voices": { "elevenlabs/eleven-v4": "sarah" },
                    "voice": "af_heart",
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let items = reply.data()["items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        // 449 characters: $0.08 and $0.004 per 1,000.
        let (eleven, eleven_hold) = micros_and_hold(0.08 * 0.449);
        assert_eq!((eleven, eleven_hold), (35_920, 53_880));
        assert_eq!(quote_of(&harness, &items[0]), eleven);
        assert_eq!(held_of(&harness, &items[0]), eleven_hold);
        assert_eq!(items[0]["tier"], "*");
        assert_eq!(items[0]["params"], json!({ "voice": "sarah" }));
        assert_eq!(quote_of(&harness, &items[1]), 1_796);
        assert_eq!(
            items[1]["params"],
            json!({ "voice": "af_heart" }),
            "the run's voice, where the model lists it"
        );
        assert_eq!(reply.data()["kind"], "speech");
        assert_eq!(reply.data()["params"]["voice"], "af_heart");
        assert!(
            reply.data()["params"].get("turns").is_none(),
            "a field the run did not set is not stored"
        );

        let quote = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "hexgrad/kokoro-82m", "characters": 2_500 }),
            )
            .await;
        assert_eq!(quote.status, 200, "{:?}", quote.body());
        // $0.004 per 1,000 characters: $0.01 of the month.
        assert_eq!(quote.data()["usage"]["lane"], "metered");
        assert!(
            quote.data()["usage"]["moreLikeThis"]
                .as_i64()
                .is_some_and(|n| n > 1_000)
        );
        let too_many = harness
            .post(
                "/api/v1/models/quote",
                json!({ "model": "hexgrad/kokoro-82m", "characters": 200_000 }),
            )
            .await;
        assert_eq!(too_many.status, 400);
    }

    #[tokio::test]
    async fn a_speech_run_refuses_what_its_models_cannot_do_before_any_charge() {
        let harness = Harness::new().await;
        let rows = harness.store.usage_rows().len();
        let speech = |extra: serde_json::Value| {
            let mut body = json!({
                "kind": "speech",
                "prompt": "Ship faster.",
                "models": ["elevenlabs/eleven-v4"],
            });
            for (key, value) in extra.as_object().cloned().unwrap_or_default() {
                body[key] = value;
            }
            body
        };
        let two_turns = json!([
            { "speaker": "A", "text": "Hi." },
            { "speaker": "B", "text": "Hello." }
        ]);
        for (body, why) in [
            (
                speech(json!({ "voiceUrl": "https://cdn.example.com/me.wav" })),
                "voiceUrl",
            ),
            (speech(json!({ "turns": two_turns })), "turns"),
            (
                speech(json!({ "voices": { "elevenlabs/eleven-v4": "Kore" } })),
                "voices",
            ),
            (
                speech(json!({ "voices": { "hexgrad/kokoro-82m": "af_heart" } })),
                "voices",
            ),
            (speech(json!({ "voice": "Kore" })), "voice"),
            (
                speech(json!({
                    "models": ["heygen/heygen-voice-1"],
                    "voiceUrl": "https://cdn.example.com/me.wav",
                    "voice": "nadine",
                })),
                "voiceUrl",
            ),
            (speech(json!({ "seconds": 8 })), "seconds"),
            (speech(json!({ "aspectRatio": "9:16" })), "aspectRatio"),
            (speech(json!({ "bpm": 90 })), "bpm"),
            (
                speech(json!({
                    "models": ["google/gemini-3.8-flash-tts"],
                    "turns": [{ "speaker": "A", "text": "Alone." }],
                })),
                "turns",
            ),
            (
                speech(json!({ "models": ["fish-audio/s2.1-pro"], "turns": two_turns })),
                "a `voice` on every turn",
            ),
            (speech(json!({ "models": ["openai/whisper-1"] })), "kind"),
            (
                json!({ "kind": "speech", "models": ["elevenlabs/eleven-v4"] }),
                "prompt",
            ),
        ] {
            let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(reply.status, 400, "{body}: {:?}", reply.body());
            assert!(reply.message().contains(why), "{why}: {}", reply.message());
        }
        assert_eq!(
            harness.store.usage_rows().len(),
            rows,
            "nothing was charged"
        );
    }

    #[tokio::test]
    async fn turns_without_a_prompt_store_the_dialogue_and_clone_where_asked() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "speech",
                    "models": ["google/gemini-3.8-flash-tts", "fish-audio/s2.1-pro"],
                    "instructions": "warm",
                    "turns": [
                        { "speaker": "Mara", "text": "How's it going?", "voice": "Kore" },
                        { "speaker": "Theo", "text": "Not bad.", "voice": "Puck", "instructions": "tired" }
                    ],
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        assert_eq!(
            reply.data()["prompt"],
            "Mara: How's it going?\nTheo: Not bad."
        );
        assert_eq!(reply.data()["params"]["turns"][1]["instructions"], "tired");
        // 15 + 8 spoken, 5 of turn direction, 4 of run direction.
        let fish = catalog("fish-audio/s2.1-pro");
        let (credits, _) = micros_and_hold(fish.from_usd() * 32.0 / 1_000.0);
        assert_eq!(quote_of(&harness, &reply.data()["items"][1]), credits);
        assert_eq!(
            reply.data()["items"][1]["params"],
            json!({}),
            "Fish lists no stock voice"
        );

        let cloned = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "speech",
                    "prompt": "Welcome aboard.",
                    "models": ["heygen/heygen-voice-1", "fish-audio/s2.1-pro"],
                    "voiceUrl": "https://cdn.example.com/me.wav",
                }),
            )
            .await;
        assert_eq!(cloned.status, 202, "{:?}", cloned.body());
        for item in cloned.data()["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            assert_eq!(item["params"], json!({ "clone": true }));
        }
    }

    #[tokio::test]
    async fn a_voice_change_is_quoted_from_the_source_length() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "voice",
                    "models": ["hexgrad/kokoro-82m", "heygen/heygen-voice-1"],
                    "sourceAudioUrl": "https://cdn.example.com/take.mp3",
                    "seconds": 30,
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["prompt"], "Change the voice.");
        assert_eq!(
            data["params"]["sourceAudioUrl"],
            "https://cdn.example.com/take.mp3"
        );
        let kokoro = catalog("hexgrad/kokoro-82m");
        let (credits, hold) = micros_and_hold(looptake_core::lab::voice_change_usd(kokoro, 30));
        assert_eq!(quote_of(&harness, &data["items"][0]), credits);
        assert_eq!(held_of(&harness, &data["items"][0]), hold);
        assert_eq!(
            data["items"][0]["params"]["voice"],
            json!(kokoro.default_voice())
        );
        assert_eq!(data["items"][1]["params"]["voice"], "nadine");

        for body in [
            // Both sources.
            json!({
                "kind": "voice", "models": ["hexgrad/kokoro-82m"], "seconds": 30,
                "sourceAudioUrl": "https://cdn.example.com/a.mp3",
                "sourceVideoUrl": "https://cdn.example.com/a.mp4",
            }),
            // No length.
            json!({
                "kind": "voice", "models": ["hexgrad/kokoro-82m"],
                "sourceAudioUrl": "https://cdn.example.com/a.mp3",
            }),
            // Too long.
            json!({
                "kind": "voice", "models": ["hexgrad/kokoro-82m"], "seconds": 301,
                "sourceAudioUrl": "https://cdn.example.com/a.mp3",
            }),
        ] {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
        }
    }

    #[tokio::test]
    async fn a_dub_is_one_item_per_language_on_one_model() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "dub",
                    "models": ["heygen/heygen-voice-1"],
                    "languages": ["es-ES", "de"],
                    "sourceVideoUrl": "https://cdn.example.com/talk.mp4",
                    "seconds": 60,
                    "subtitles": true,
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["prompt"], "Dub into es-ES, de.");
        let items = data["items"].as_array().cloned().unwrap_or_default();
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0]["params"],
            json!({ "clone": true, "language": "es-ES" })
        );
        assert_eq!(items[1]["params"]["language"], "de");
        let heygen = catalog("heygen/heygen-voice-1");
        let (credits, hold) = micros_and_hold(looptake_core::lab::dub_usd(heygen, 60));
        assert_eq!(quote_of(&harness, &items[0]), credits);
        assert_eq!(held_of(&harness, &items[1]), hold);
        assert_eq!(data["params"]["subtitles"], true);
        assert_eq!(data["params"]["languages"], json!(["es-ES", "de"]));

        let stock = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "dub",
                    "models": ["elevenlabs/eleven-v4"],
                    "languages": ["fr-FR"],
                    "voice": "george",
                    "sourceAudioUrl": "https://cdn.example.com/talk.mp3",
                    "seconds": 20,
                }),
            )
            .await;
        assert_eq!(stock.status, 202, "{:?}", stock.body());
        assert_eq!(
            stock.data()["items"][0]["params"],
            json!({ "voice": "george", "language": "fr-FR" })
        );

        let dub = |extra: serde_json::Value| {
            let mut body = json!({
                "kind": "dub",
                "models": ["heygen/heygen-voice-1"],
                "languages": ["es-ES"],
                "sourceVideoUrl": "https://cdn.example.com/talk.mp4",
                "seconds": 60,
            });
            for (key, value) in extra.as_object().cloned().unwrap_or_default() {
                body[key] = value;
            }
            body
        };
        let rows = harness.store.usage_rows().len();
        for (body, why) in [
            (
                dub(json!({ "models": ["heygen/heygen-voice-1", "fish-audio/s2.1-pro"] })),
                "one speech model",
            ),
            (dub(json!({ "languages": [] })), "languages"),
            (dub(json!({ "languages": ["xx-YY"] })), "languages"),
            (dub(json!({ "languages": ["de", "de"] })), "twice"),
            (
                dub(json!({ "languages": ["de", "fr-FR", "it", "ja", "ko", "nl", "pl"] })),
                "languages",
            ),
            (
                dub(json!({ "models": ["hexgrad/kokoro-82m"], "cloneVoice": true })),
                "cloneVoice",
            ),
            (
                dub(json!({
                    "sourceVideoUrl": null,
                    "sourceAudioUrl": "https://cdn.example.com/a.mp3",
                    "subtitles": true,
                })),
                "subtitles",
            ),
            (dub(json!({ "instructions": "slow" })), "instructions"),
        ] {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
            assert!(
                refused.message().contains(why),
                "{why}: {}",
                refused.message()
            );
        }
        assert_eq!(harness.store.usage_rows().len(), rows);
    }

    #[tokio::test]
    async fn music_runs_with_style_tempo_and_key_and_never_reads_as_free() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "music",
                    "prompt": "A bright morning theme for a coffee shop.",
                    "models": ["google/lyria-3-clip-preview", "google/lyria-3-pro-preview"],
                    "style": "lo-fi hip hop, warm Rhodes",
                    "bpm": 92,
                    "key": "A minor",
                    "seed": 7,
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(quote_of(&harness, &data["items"][0]), 40_000);
        assert_eq!(held_of(&harness, &data["items"][0]), 60_000);
        assert_eq!(quote_of(&harness, &data["items"][1]), 80_000);
        assert_eq!(data["params"]["bpm"], 92);
        assert_eq!(data["params"]["key"], "A minor");
        for body in [
            json!({ "kind": "music", "prompt": "p", "models": ["google/lyria-3-clip-preview"], "bpm": 300 }),
            // The clip model makes 30 seconds only.
            json!({ "kind": "music", "prompt": "p", "models": ["google/lyria-3-clip-preview"], "seconds": 20 }),
            json!({ "kind": "music", "prompt": "p", "models": ["hexgrad/kokoro-82m"] }),
        ] {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
        }
    }

    #[tokio::test]
    async fn a_lipsync_takes_a_portrait_and_a_recording_on_a_lipsync_model() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "lipsync",
                    "models": ["heygen/avatar-iv"],
                    "firstFrame": "https://cdn.example.com/mara.png",
                    "audioUrl": "https://cdn.example.com/line.mp3",
                    "seconds": 6,
                    "aspectRatio": "9:16",
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["prompt"], super::LIPSYNC_PROMPT);
        // $0.05 a second at 720p, for 6 seconds, held at 1.5 times.
        assert_eq!(quote_of(&harness, &data["items"][0]), 300_000);
        assert_eq!(held_of(&harness, &data["items"][0]), 450_000);
        assert_eq!(
            data["params"]["audioUrl"],
            "https://cdn.example.com/line.mp3"
        );
        for body in [
            json!({
                "kind": "lipsync", "models": ["bytedance/seedance-2.0-mini"], "seconds": 6,
                "firstFrame": "https://cdn.example.com/mara.png",
                "audioUrl": "https://cdn.example.com/line.mp3",
            }),
            json!({
                "kind": "lipsync", "models": ["heygen/avatar-iv"], "seconds": 6,
                "firstFrame": "https://cdn.example.com/mara.png",
            }),
            json!({
                "kind": "lipsync", "models": ["heygen/avatar-iv"],
                "firstFrame": "https://cdn.example.com/mara.png",
                "audioUrl": "https://cdn.example.com/line.mp3",
            }),
        ] {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
        }
    }

    #[tokio::test]
    async fn an_audio_take_is_not_finished_and_video_fields_stay_video_only() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "speech", "prompt": "Hi.", "models": ["hexgrad/kokoro-82m"] }),
            )
            .await;
        let id: uuid::Uuid = reply.data()["items"][0]["id"]
            .as_str()
            .expect("id")
            .parse()
            .expect("uuid");
        harness.store.with_lab_item(id, |row| {
            row.status = looptake_db::lab::ItemStatus::Succeeded;
            row.outputs = json!([{ "url": "https://cdn.looptake.com/a.mp3", "kind": "audio" }]);
        });
        let refused = harness
            .post(&format!("/api/v1/lab/items/{id}/finish"), json!({}))
            .await;
        assert_eq!(refused.status, 409, "{:?}", refused.body());

        let mut video = seedance(&["bytedance/seedance-2.5"]);
        video["voice"] = json!("george");
        let refused = harness.post("/api/v1/lab/runs", video).await;
        assert_eq!(refused.status, 400);
        assert!(
            refused.message().contains("`voice`"),
            "{}",
            refused.message()
        );
    }

    #[tokio::test]
    async fn another_teams_run_is_not_found() {
        let harness = Harness::new().await;
        let missing = harness
            .get(&format!("/api/v1/lab/runs/{}", uuid::Uuid::new_v4()))
            .await;
        assert_eq!(missing.status, 404);
    }

    const CLIP: &str = "https://cdn.example.com/take.mp4";

    async fn refused_all(harness: &Harness, bodies: &[serde_json::Value]) {
        for body in bodies {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
        }
    }

    #[tokio::test]
    async fn a_caption_run_transcribes_by_default_and_burns_edited_lines_for_nothing() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "caption",
                    "sourceVideoUrl": CLIP,
                    "seconds": 30,
                    "sourceLanguage": "en",
                    "captions": {
                        "style": "neon", "position": "top", "size": "l",
                        "color": "#FFFFFF", "accent": "#2ee6ff"
                    },
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["prompt"], super::CAPTION_PROMPT);
        let whisper = catalog(looptake_core::catalog::DEFAULT_TRANSCRIBE_MODEL);
        assert_eq!(
            data["items"][0]["model"], whisper.id,
            "the default transcriber"
        );
        let (credits, hold) = micros_and_hold(looptake_core::lab::caption_usd(whisper, 30));
        assert_eq!(quote_of(&harness, &data["items"][0]), credits);
        assert_eq!(held_of(&harness, &data["items"][0]), hold);
        assert!(data["items"][0]["transcript"].is_null());
        assert_eq!(
            data["params"]["captions"],
            json!({
                "style": "neon", "position": "top", "size": "l",
                "color": "#ffffff", "accent": "#2ee6ff"
            })
        );

        let edited = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "caption",
                    "models": [whisper.id],
                    "sourceVideoUrl": CLIP,
                    "seconds": 30,
                    "lines": [
                        { "start": 0.2, "end": 1.2, "text": " Hello  there. ",
                          "words": [{ "text": "Hello", "start": 0.2, "end": 0.6 }] },
                        { "start": 1.5, "end": 3.8, "text": "This is a test." }
                    ],
                }),
            )
            .await;
        assert_eq!(edited.status, 202, "{:?}", edited.body());
        let data = edited.data();
        assert_eq!(
            quote_of(&harness, &data["items"][0]),
            0,
            "no model is called"
        );
        assert_eq!(held_of(&harness, &data["items"][0]), 0);
        assert_eq!(data["params"]["lines"][0]["text"], "Hello there.");
        assert_eq!(data["params"]["lines"][1]["end"], 3.8);
        assert_eq!(data["params"]["captions"]["style"], "highlight");

        let caption = |extra: serde_json::Value| {
            let mut body = json!({ "kind": "caption", "sourceVideoUrl": CLIP, "seconds": 30 });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        };
        refused_all(
            &harness,
            &[
                caption(json!({ "prompt": "Caption it." })),
                caption(json!({ "seconds": 301 })),
                json!({ "kind": "caption", "seconds": 30 }),
                caption(json!({ "captions": { "style": "karaoke" } })),
                caption(json!({ "captions": { "size": "large" } })),
                caption(json!({ "captions": { "accent": "red" } })),
                caption(json!({ "captions": { "font": "serif" } })),
                caption(json!({ "lines": [] })),
                caption(json!({ "lines": [
                    { "start": 0, "end": 2, "text": "a" },
                    { "start": 1, "end": 3, "text": "b" }
                ] })),
                caption(json!({ "lines": [{ "start": 2, "end": 1, "text": "a" }] })),
                caption(json!({ "models": ["openai/gpt-4o-transcribe"] })),
                caption(json!({ "models": [whisper.id, "openai/whisper-1"] })),
                caption(json!({ "mode": "motion" })),
            ],
        )
        .await;
    }

    #[tokio::test]
    async fn a_remix_is_quoted_for_the_clip_it_reads_and_the_clip_it_makes() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "remix",
                    "mode": "motion",
                    "models": ["alibaba/wan-3.0", "bytedance/seedance-2.0-mini"],
                    "sourceVideoUrl": CLIP,
                    "references": ["https://cdn.example.com/fox.png"],
                    "seconds": 6,
                    "tier": "480p",
                    "prompt": "Keep the tail up.",
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["params"]["mode"], "motion");
        let prompt = data["prompt"].as_str().expect("a prompt");
        assert!(
            prompt.starts_with(looptake_core::lab::MOTION_PROMPT),
            "{prompt}"
        );
        assert!(prompt.ends_with("\nKeep the tail up."));
        for (index, id) in ["alibaba/wan-3.0", "bytedance/seedance-2.0-mini"]
            .into_iter()
            .enumerate()
        {
            let (credits, hold) =
                micros_and_hold(looptake_core::lab::remix_usd(catalog(id), "480p", 6));
            assert_eq!(data["items"][index]["model"], id);
            assert_eq!(quote_of(&harness, &data["items"][index]), credits);
            assert_eq!(held_of(&harness, &data["items"][index]), hold);
        }
        // Six seconds read and six made, at $0.05 a second, plus 20%.
        assert!(quote_of(&harness, &data["items"][0]) > 0);

        let swap = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "remix",
                    "mode": "swap",
                    "models": ["black-forest-labs/flux-video-edit"],
                    "sourceVideoUrl": CLIP,
                    "seconds": 5,
                    "prompt": "Make the car red.",
                }),
            )
            .await;
        assert_eq!(swap.status, 202, "{:?}", swap.body());
        let data = swap.data();
        assert!(quote_of(&harness, &data["items"][0]) > 0, "the source only");
        assert!(
            data["prompt"]
                .as_str()
                .is_some_and(|prompt| prompt.starts_with("Make the car red. Keep everything"))
        );

        let remix = |extra: serde_json::Value| {
            let mut body = json!({
                "kind": "remix", "mode": "motion", "models": ["alibaba/wan-3.0"],
                "sourceVideoUrl": CLIP, "seconds": 6,
                "references": ["https://cdn.example.com/fox.png"],
            });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        };
        refused_all(
            &harness,
            &[
                remix(json!({ "mode": "restyle" })),
                remix(json!({ "references": [] })),
                remix(json!({ "references": ["https://cdn.example.com/a.png", "https://cdn.example.com/b.png"] })),
                remix(json!({ "references": ["https://cdn.example.com/a.mp4"] })),
                remix(json!({ "models": ["black-forest-labs/flux-video-edit"] })),
                remix(json!({ "models": ["bytedance/seedance-2.5"] })),
                remix(json!({ "seconds": 31 })),
                remix(json!({ "seconds": 16, "models": ["bytedance/seedance-2.0-mini"] })),
                remix(json!({ "mode": "swap" })),
                remix(json!({
                    "mode": "swap", "prompt": "Swap the cup.",
                    "models": ["black-forest-labs/flux-video-edit"]
                })),
                remix(json!({ "consent": true })),
                remix(json!({ "captions": {} })),
                json!({
                    "kind": "remix", "models": ["alibaba/wan-3.0"], "sourceVideoUrl": CLIP,
                    "seconds": 6, "references": ["https://cdn.example.com/fox.png"]
                }),
            ],
        )
        .await;
    }

    #[tokio::test]
    async fn a_face_swap_keeps_the_callers_consent_and_takes_one_face() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "faceswap",
                    "models": ["alibaba/wan-3.0"],
                    "sourceVideoUrl": CLIP,
                    "references": ["https://cdn.example.com/face.jpg"],
                    "seconds": 8,
                    "tier": "480p",
                    "consent": true,
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(
            data["params"]["consent"]["text"],
            looptake_core::lab::FACESWAP_CONSENT
        );
        assert!(data["params"]["consent"]["acceptedAt"].is_string());
        assert_eq!(data["prompt"], looptake_core::lab::FACESWAP_PROMPT);
        assert!(quote_of(&harness, &data["items"][0]) > 0);

        let swap = |extra: serde_json::Value| {
            let mut body = json!({
                "kind": "faceswap", "models": ["alibaba/wan-3.0"], "sourceVideoUrl": CLIP,
                "seconds": 8, "references": ["https://cdn.example.com/face.jpg"], "consent": true,
            });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        };
        let mut unconsented = swap(json!({}));
        unconsented
            .as_object_mut()
            .expect("an object")
            .remove("consent");
        refused_all(
            &harness,
            &[
                unconsented,
                swap(json!({ "consent": false })),
                swap(json!({ "references": [] })),
                swap(json!({ "models": ["bytedance/seedance-2.0-mini"] })),
                swap(json!({ "mode": "motion" })),
            ],
        )
        .await;
    }

    /// `body` with `extra`'s fields set, or removed where `extra` sets null.
    fn with(mut body: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
        let serde_json::Value::Object(extra) = extra else {
            return body;
        };
        for (key, value) in extra {
            if value.is_null() {
                body.as_object_mut().map(|fields| fields.remove(&key));
            } else {
                body[key] = value;
            }
        }
        body
    }

    async fn refused_with(harness: &Harness, cases: &[(serde_json::Value, &str)]) {
        let rows = harness.store.usage_rows().len();
        for (body, why) in cases {
            let refused = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {:?}", refused.body());
            assert!(
                refused.message().contains(why),
                "{why}: {}",
                refused.message()
            );
        }
        assert_eq!(harness.store.usage_rows().len(), rows, "nothing was held");
    }

    #[tokio::test]
    async fn a_resync_animates_a_frame_of_the_clip_to_a_script_or_a_recording() {
        use looptake_core::lab::{DEFAULT_SPEECH_MODEL, lips_usd, spoken_seconds};
        let harness = Harness::new().await;
        let script = "Three drops a night. My skin has never felt this calm.";
        let reply = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "resync",
                    "sourceVideoUrl": CLIP,
                    "seconds": 8,
                    "script": format!("  {script} "),
                    "voice": "sarah",
                }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["prompt"], super::RESYNC_PROMPT);
        let item = &data["items"][0];
        assert_eq!(
            item["model"], "heygen/avatar-iv",
            "the default lip-sync model"
        );
        assert_eq!(item["tier"], "720p");
        assert_eq!(data["params"]["script"], script);
        assert_eq!(data["params"]["speechModel"], DEFAULT_SPEECH_MODEL);
        assert_eq!(data["params"]["voice"], "sarah");
        assert!(
            data["params"].get("frameSeconds").is_none(),
            "the worker picks"
        );
        let characters = u32::try_from(script.chars().count()).expect("short");
        let (credits, hold) = micros_and_hold(lips_usd(
            catalog("heygen/avatar-iv"),
            "720p",
            spoken_seconds(characters),
            Some((catalog(DEFAULT_SPEECH_MODEL), characters)),
        ));
        assert_eq!(quote_of(&harness, item), credits);
        assert_eq!(held_of(&harness, item), hold);

        let recording = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "resync",
                    "models": ["heygen/avatar-iv"],
                    "sourceVideoUrl": CLIP,
                    "seconds": 8,
                    "audioUrl": "https://cdn.example.com/line.mp3",
                    "audioSeconds": 6,
                    "frameSeconds": 2.5004,
                    "prompt": "Smile at the end.",
                }),
            )
            .await;
        assert_eq!(recording.status, 202, "{:?}", recording.body());
        let data = recording.data();
        assert_eq!(data["prompt"], "Smile at the end.");
        assert_eq!(data["params"]["frameSeconds"], json!(2.5));
        assert_eq!(data["params"]["audioSeconds"], 6);
        // Six seconds at $0.05, held at 1.5 times: the frame costs nothing.
        assert_eq!(quote_of(&harness, &data["items"][0]), 300_000);
        assert_eq!(held_of(&harness, &data["items"][0]), 450_000);

        let base = json!({
            "kind": "resync",
            "sourceVideoUrl": CLIP,
            "seconds": 8,
            "audioUrl": "https://cdn.example.com/line.mp3",
            "audioSeconds": 6,
        });
        refused_with(
            &harness,
            &[
                (with(base.clone(), json!({ "sourceVideoUrl": null })), "sourceVideoUrl"),
                (with(base.clone(), json!({ "seconds": 121 })), "1 to 120"),
                (with(base.clone(), json!({ "script": "Hi." })), "not both"),
                (
                    with(base.clone(), json!({ "audioUrl": null, "audioSeconds": null })),
                    "Send the speech",
                ),
                (with(base.clone(), json!({ "audioSeconds": null })), "audioSeconds"),
                (
                    with(base.clone(), json!({ "audioUrl": null, "script": "Hi." })),
                    "a script's comes from its words",
                ),
                (with(base.clone(), json!({ "frameSeconds": 8 })), "inside the clip"),
                (with(base.clone(), json!({ "frameSeconds": -0.5 })), "inside the clip"),
                (
                    with(base.clone(), json!({ "models": ["heygen/avatar-iv", "heygen/avatar-iv"] })),
                    "one lip-sync model",
                ),
                (
                    with(base.clone(), json!({ "models": ["bytedance/seedance-2.0-mini"] })),
                    "must lip-sync",
                ),
                (with(base.clone(), json!({ "aspectRatio": "9:16" })), "aspectRatio"),
                (with(base.clone(), json!({ "firstFrame": CLIP })), "firstFrame"),
                (with(base.clone(), json!({ "voice": "sarah" })), "send `script` too"),
                (
                    with(base.clone(), json!({ "audioUrl": null, "audioSeconds": null, "script": "Hi.", "voice": "nobody" })),
                    "not a voice",
                ),
                (
                    with(base.clone(), json!({ "audioUrl": null, "audioSeconds": null, "script": "Hi.", "speechModel": "heygen/avatar-iv" })),
                    "speech model",
                ),
                (
                    with(base.clone(), json!({ "audioUrl": null, "audioSeconds": null, "script": "a".repeat(1_801) })),
                    "1,800 characters",
                ),
                (with(base.clone(), json!({ "resyncLips": true })), "resyncLips"),
            ],
        )
        .await;
    }

    #[tokio::test]
    async fn a_lipsync_speaks_a_script_first_in_the_voice_asked() {
        use looptake_core::lab::{lips_usd, spoken_seconds};
        let harness = Harness::new().await;
        let script = "Meet the bottle that keeps coffee hot for twelve hours.";
        let body = json!({
            "kind": "lipsync",
            "models": ["heygen/avatar-iv"],
            "firstFrame": "https://cdn.example.com/mara.png",
            "script": script,
            "speechModel": "heygen/heygen-voice-1",
            "voice": "tabitha",
            "aspectRatio": "9:16",
        });
        let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["params"]["speechModel"], "heygen/heygen-voice-1");
        assert_eq!(data["params"]["voice"], "tabitha");
        let characters = u32::try_from(script.chars().count()).expect("short");
        let (credits, _) = micros_and_hold(lips_usd(
            catalog("heygen/avatar-iv"),
            "720p",
            spoken_seconds(characters),
            Some((catalog("heygen/heygen-voice-1"), characters)),
        ));
        assert_eq!(quote_of(&harness, &data["items"][0]), credits);

        // `seconds` may come with a script: the script's own length is what is quoted.
        let timed = harness
            .post(
                "/api/v1/lab/runs",
                with(body.clone(), json!({ "seconds": 4 })),
            )
            .await;
        assert_eq!(timed.status, 202, "{:?}", timed.body());
        assert_eq!(quote_of(&harness, &timed.data()["items"][0]), credits);

        refused_with(
            &harness,
            &[
                (with(body.clone(), json!({ "seconds": 121 })), "1 to 120"),
                (
                    with(
                        body.clone(),
                        json!({ "audioUrl": "https://cdn.example.com/line.mp3", "seconds": 6 }),
                    ),
                    "not both",
                ),
                (
                    with(body.clone(), json!({ "voice": "george" })),
                    "not a voice",
                ),
                (
                    with(body.clone(), json!({ "frameSeconds": 1 })),
                    "frameSeconds",
                ),
                (
                    with(body.clone(), json!({ "audioSeconds": 3 })),
                    "audioSeconds",
                ),
            ],
        )
        .await;
    }

    #[tokio::test]
    async fn a_dub_that_resyncs_lips_adds_the_lip_sync_to_each_language() {
        let harness = Harness::new().await;
        let body = json!({
            "kind": "dub",
            "models": ["heygen/heygen-voice-1"],
            "languages": ["es-ES", "de"],
            "sourceVideoUrl": CLIP,
            "seconds": 8,
            "resyncLips": true,
        });
        let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["params"]["resyncLips"], true);
        let (credits, hold) = micros_and_hold(
            looptake_core::lab::dub_usd(catalog("heygen/heygen-voice-1"), 8)
                + looptake_core::lab::resync_dub_usd(8),
        );
        for item in data["items"].as_array().cloned().unwrap_or_default() {
            assert_eq!(quote_of(&harness, &item), credits);
            assert_eq!(held_of(&harness, &item), hold);
        }
        let plain = harness
            .post(
                "/api/v1/lab/runs",
                with(body.clone(), json!({ "resyncLips": null })),
            )
            .await;
        assert!(
            quote_of(&harness, &plain.data()["items"][0]) < credits,
            "the lips cost more"
        );
        refused_with(
            &harness,
            &[
                (
                    with(body.clone(), json!({ "sourceVideoUrl": null, "sourceAudioUrl": "https://cdn.example.com/a.mp3" })),
                    "needs a clip",
                ),
                (with(body.clone(), json!({ "seconds": 121 })), "at most 120 seconds"),
                (with(body.clone(), json!({ "script": "Hola." })), "script"),
            ],
        )
        .await;
    }

    #[tokio::test]
    async fn clip_tools_run_no_model_and_cost_nothing_even_on_an_empty_balance() {
        let harness = Harness::new().await;
        harness.drain().await;
        let bodies = [
            (
                json!({ "kind": "trim", "sourceVideoUrl": CLIP, "seconds": 30, "start": 1.25, "end": 4 }),
                "Trim from 1.25 s to 4 s.",
            ),
            (
                json!({ "kind": "reframe", "sourceVideoUrl": CLIP, "seconds": 30, "aspectRatio": "4:5", "position": 0.2 }),
                "Reframe to 4:5, cropped.",
            ),
            (
                json!({ "kind": "sound", "sourceVideoUrl": CLIP, "seconds": 30, "mode": "extract" }),
                "Extract the sound.",
            ),
            (
                json!({ "kind": "speed", "sourceVideoUrl": CLIP, "seconds": 30, "speed": 1.5 }),
                "Play at 1.5x.",
            ),
            (
                json!({ "kind": "grade", "sourceVideoUrl": CLIP, "seconds": 30, "preset": "vhs" }),
                "Colour look: vhs.",
            ),
            (
                json!({
                    "kind": "join", "seconds": 60,
                    "clips": [CLIP, "https://cdn.example.com/two.mp4"],
                    "audioUrl": "https://cdn.example.com/song.mp3"
                }),
                "Join 2 clips over a track.",
            ),
            (
                json!({
                    "kind": "join", "seconds": 60, "onBeat": true,
                    "clips": [CLIP, "https://cdn.example.com/two.mp4"],
                    "audioUrl": "https://cdn.example.com/song.mp3"
                }),
                "Join 2 clips cut to the beat of a track.",
            ),
            (
                json!({ "kind": "grade", "sourceVideoUrl": CLIP, "seconds": 30, "preset": "film" }),
                "Colour look: film.",
            ),
        ];
        for (body, prompt) in bodies {
            let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(reply.status, 202, "{body}: {:?}", reply.body());
            let data = reply.data();
            assert_eq!(data["prompt"], prompt);
            assert_eq!(held_of(&harness, &data["items"][0]), 0);
            let items = data["items"].as_array().expect("items");
            assert_eq!(items.len(), 1);
            assert_eq!(
                items[0]["model"],
                looptake_core::clip_tools::CLIP_TOOL_MODEL
            );
            assert_eq!(quote_of(&harness, &items[0]), 0, "no model is called");
            assert!(items[0]["seed"].is_null());
            assert_eq!(data["params"]["edit"]["tool"], body["kind"]);
        }
        let runs = harness.store.lab_item_rows();
        assert_eq!(runs.len(), 8);
        let reframe = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "reframe", "sourceVideoUrl": CLIP, "seconds": 30, "aspectRatio": "9:16", "fit": "pad" }),
            )
            .await;
        assert_eq!(
            reframe.data()["params"]["edit"],
            json!({ "tool": "reframe", "frame": "9:16", "fit": "pad" })
        );
        let join = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "join", "seconds": 9, "clips": [CLIP, CLIP, CLIP] }),
            )
            .await;
        assert_eq!(
            join.data()["params"]["edit"]["clips"]
                .as_array()
                .map(Vec::len),
            Some(3)
        );
        assert!(join.data()["params"]["edit"]["track"].is_null());
    }

    #[tokio::test]
    async fn clip_tools_refuse_what_they_cannot_do() {
        let harness = Harness::new().await;
        let clip = |kind: &str, extra: serde_json::Value| {
            let mut body = json!({ "kind": kind, "sourceVideoUrl": CLIP, "seconds": 30 });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        };
        refused_all(
            &harness,
            &[
                clip("trim", json!({ "start": 1 })),
                clip("trim", json!({ "start": 4, "end": 2 })),
                clip("trim", json!({ "start": 1, "end": 31 })),
                clip("trim", json!({ "start": 1, "end": 1.2 })),
                clip(
                    "trim",
                    json!({ "start": 1, "end": 3, "models": ["openai/gpt-image-2"] }),
                ),
                clip("trim", json!({ "start": 1, "end": 3, "prompt": "Cut it." })),
                clip("trim", json!({ "start": 1, "end": 3, "seconds": 301 })),
                json!({ "kind": "trim", "seconds": 30, "start": 1, "end": 3 }),
                clip("reframe", json!({})),
                clip("reframe", json!({ "aspectRatio": "4:3" })),
                clip(
                    "reframe",
                    json!({ "aspectRatio": "9:16", "fit": "stretch" }),
                ),
                clip(
                    "reframe",
                    json!({ "aspectRatio": "9:16", "fit": "pad", "position": 0.3 }),
                ),
                clip("reframe", json!({ "aspectRatio": "9:16", "position": 1.5 })),
                clip("sound", json!({})),
                clip("sound", json!({ "mode": "motion" })),
                clip("speed", json!({ "speed": 3 })),
                clip("speed", json!({ "speed": 0.25 })),
                clip("speed", json!({})),
                clip("grade", json!({ "preset": "sepia" })),
                clip("grade", json!({ "preset": "warm", "start": 1 })),
                clip("join", json!({ "clips": [CLIP, CLIP] })),
                json!({ "kind": "join", "seconds": 30, "clips": [CLIP] }),
                json!({ "kind": "join", "clips": [CLIP, CLIP] }),
                json!({ "kind": "join", "seconds": 30, "clips": [CLIP, "not a link"] }),
                json!({ "kind": "join", "seconds": 30, "clips": [CLIP, CLIP], "onBeat": true }),
                clip("trim", json!({ "start": 1, "end": 3, "onBeat": true })),
                clip("caption", json!({ "speed": 2 })),
            ],
        )
        .await;
        assert!(harness.store.lab_item_rows().is_empty());
    }

    #[tokio::test]
    async fn clip_tools_are_rate_limited_per_team_and_say_when_to_return() {
        let harness = Harness::new().await;
        let body =
            json!({ "kind": "sound", "sourceVideoUrl": CLIP, "seconds": 10, "mode": "remove" });
        for index in 0..crate::ratelimit::Group::ClipTools.limit() {
            let reply = harness.post("/api/v1/lab/runs", body.clone()).await;
            assert_eq!(reply.status, 202, "run {index}: {:?}", reply.body());
        }
        let refused = harness.post("/api/v1/lab/runs", body).await;
        assert_eq!(refused.status, 429, "{:?}", refused.body());
        assert!(refused.header("retry-after").is_some());
        // A paid run is not held by the clip tools' window.
        let paid = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "cutout", "sourceImageUrl": "https://cdn.example.com/cup.png" }),
            )
            .await;
        assert_eq!(paid.status, 202, "{:?}", paid.body());
    }

    #[tokio::test]
    async fn image_tools_run_on_a_default_model_at_its_image_price() {
        let harness = Harness::new().await;
        let photo = "https://cdn.example.com/cup.png";
        let cutout = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "cutout", "sourceImageUrl": photo }),
            )
            .await;
        assert_eq!(cutout.status, 202, "{:?}", cutout.body());
        let data = cutout.data();
        let picked = looptake_core::image_tools::cutout_model().expect("a model");
        assert_eq!(picked.id, looptake_core::image_tools::IMAGE_EDIT_MODEL);
        assert_eq!(data["items"][0]["model"], picked.id);
        assert_eq!(data["prompt"], super::CUTOUT_PROMPT);
        assert_eq!(data["params"]["sourceImageUrl"], photo);
        let usd = looptake_core::provider_usd(
            picked,
            &looptake_core::QuoteInput {
                count: Some(1),
                ..looptake_core::QuoteInput::default()
            },
        );
        let (credits, hold) = micros_and_hold(usd);
        assert_eq!(quote_of(&harness, &data["items"][0]), credits);
        assert_eq!(held_of(&harness, &data["items"][0]), hold);

        let relight = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "relight", "sourceImageUrl": photo, "preset": "golden-hour", "prompt": "Warmer skin." }),
            )
            .await;
        assert_eq!(relight.status, 202, "{:?}", relight.body());
        let data = relight.data();
        assert_eq!(
            data["items"][0]["model"],
            looptake_core::image_tools::IMAGE_EDIT_MODEL
        );
        assert_eq!(data["params"]["preset"], "golden-hour");
        let prompt = data["prompt"].as_str().expect("a prompt");
        assert!(
            prompt.contains("golden-hour sunlight") && prompt.contains("Warmer skin."),
            "{prompt}"
        );

        let expand = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "expand", "sourceImageUrl": photo, "aspectRatio": "16:9",
                    "models": [looptake_core::image_tools::IMAGE_EDIT_MODEL, "bytedance-seed/seedream-5-0-flash"],
                    "tier": "2K"
                }),
            )
            .await;
        assert_eq!(expand.status, 202, "{:?}", expand.body());
        let data = expand.data();
        assert_eq!(data["items"].as_array().map(Vec::len), Some(2), "a compare");
        assert!(
            data["prompt"]
                .as_str()
                .is_some_and(|prompt| prompt.contains("16:9 frame"))
        );

        let image = |kind: &str, extra: serde_json::Value| {
            let mut body = json!({ "kind": kind, "sourceImageUrl": photo });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        };
        refused_all(
            &harness,
            &[
                json!({ "kind": "cutout" }),
                image("cutout", json!({ "prompt": "Cut it out." })),
                image("cutout", json!({ "seconds": 4 })),
                image(
                    "cutout",
                    json!({ "models": ["recraft/recraft-v4.1-flash"] }),
                ),
                image("cutout", json!({ "models": ["bytedance/seedance-2.5"] })),
                image("cutout", json!({ "sourceVideoUrl": CLIP })),
                image("relight", json!({})),
                image("relight", json!({ "preset": "disco" })),
                image("expand", json!({})),
                image(
                    "expand",
                    json!({ "aspectRatio": "16:9", "models": ["openai/gpt-5-image-mini"] }),
                ),
                image("expand", json!({ "aspectRatio": "16:9", "preset": "neon" })),
            ],
        )
        .await;
    }
}
