//! Takes: the Lab runs a production starts, one per frame, shot video, voice line or track.
//!
//! A take is priced here, from the catalog, into the same [`RunTemplate`] a Lab plan step holds,
//! so it runs, holds and releases usage through the Lab: the worker writes its run and item, holds
//! its share of the month and queues its `lab.item` job exactly as a plan step does.

use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::LabKind;
use crate::catalog::{Catalog, CatalogModel, ModelKind, QuoteInput, provider_usd, quote_micros};
use crate::chain::{ItemState, Output, RunTemplate, StepResult, StepState};

/// Characters a voice says per second, for a length estimate.
pub const CHARS_PER_SECOND: u32 = crate::lab::SPEECH_CHARS_PER_SECOND;

/// What a take makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    /// A cast member's reference sheet, when it has no picture.
    Sheet,
    /// A shot's first frame.
    Frame,
    /// A shot's video.
    Video,
    /// A line's voice.
    Voice,
    /// The music bed.
    Music,
}

impl Purpose {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sheet => "sheet",
            Self::Frame => "frame",
            Self::Video => "video",
            Self::Voice => "voice",
            Self::Music => "music",
        }
    }

    const fn model_kind(self) -> ModelKind {
        match self {
            Self::Sheet | Self::Frame => ModelKind::Image,
            Self::Video => ModelKind::Video,
            Self::Voice => ModelKind::Speech,
            Self::Music => ModelKind::Music,
        }
    }

    /// What its Lab item makes.
    #[must_use]
    pub const fn output(self) -> Output {
        match self {
            Self::Sheet | Self::Frame => Output::Image,
            Self::Video => Output::Video,
            Self::Voice | Self::Music => Output::Audio,
        }
    }

    const fn lab_kind(self) -> LabKind {
        match self {
            Self::Sheet | Self::Frame => LabKind::Image,
            Self::Video => LabKind::Video,
            Self::Voice => LabKind::Speech,
            Self::Music => LabKind::Music,
        }
    }
}

/// What a take asks a model for, before it is priced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeSpec {
    pub purpose: Purpose,
    pub model: String,
    /// The prompt, or the words a voice says.
    pub prompt: String,
    /// `9:16`, `16:9`, `1:1` or `4:5`. Pictures and video only.
    pub aspect: Option<String>,
    /// Video and music.
    pub seconds: Option<u32>,
    /// Reference pictures: the cast in the frame.
    pub references: Vec<String>,
    /// The picture a video starts from.
    pub first_frame: Option<String>,
    /// The picture a video ends on.
    pub last_frame: Option<String>,
    /// A voice id of the speech model.
    pub voice: Option<String>,
    /// How a voice says it.
    pub instructions: Option<String>,
    /// Draft tier: the cheapest the model has.
    pub draft: bool,
    pub seed: Option<u64>,
}

impl TakeSpec {
    /// A spec with nothing but its purpose, model and prompt.
    #[must_use]
    pub fn new(purpose: Purpose, model: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            purpose,
            model: model.into(),
            prompt: prompt.into(),
            aspect: None,
            seconds: None,
            references: Vec::new(),
            first_frame: None,
            last_frame: None,
            voice: None,
            instructions: None,
            draft: false,
            seed: None,
        }
    }
}

/// Why a take cannot be priced.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TakeError {
    #[error("`{0}` is not in the catalog.")]
    UnknownModel(String),
    #[error("`{model}` does not make {wanted}.")]
    WrongKind { model: String, wanted: &'static str },
    #[error("A take needs a prompt.")]
    NoPrompt,
}

/// The seconds a video or track model can make closest to `wanted`.
fn snap_seconds(model: &CatalogModel, wanted: u32) -> u32 {
    model
        .durations
        .iter()
        .copied()
        .min_by_key(|seconds| (seconds.abs_diff(wanted), *seconds))
        .unwrap_or(wanted)
}

/// Price a take into the run it starts, and its quote in USD (markup included).
///
/// The model must be of the take's kind. Seconds snap to a length the model makes, references
/// beyond what it takes are dropped, and frames go only to a model that takes them.
///
/// # Errors
///
/// [`TakeError`] for a model not in the catalog, of the wrong kind, or an empty prompt.
pub fn price(spec: &TakeSpec) -> Result<(RunTemplate, f64), TakeError> {
    let prompt = spec.prompt.trim();
    if prompt.is_empty() {
        return Err(TakeError::NoPrompt);
    }
    let model = Catalog::get()
        .model(&spec.model)
        .ok_or_else(|| TakeError::UnknownModel(spec.model.clone()))?;
    if model.kind != spec.purpose.model_kind() {
        return Err(TakeError::WrongKind {
            model: model.id.clone(),
            wanted: match spec.purpose {
                Purpose::Sheet | Purpose::Frame => "pictures",
                Purpose::Video => "video",
                Purpose::Voice => "speech",
                Purpose::Music => "music",
            },
        });
    }
    let tier = if spec.draft {
        model.draft_tier().to_owned()
    } else {
        model.default_tier().to_owned()
    };
    let aspect = spec
        .aspect
        .clone()
        .filter(|ratio| model.aspect_ratios.iter().any(|known| known == ratio));
    let seconds = match spec.purpose {
        Purpose::Video | Purpose::Music => spec.seconds.map(|wanted| snap_seconds(model, wanted)),
        Purpose::Sheet | Purpose::Frame | Purpose::Voice => None,
    };
    let mut references: Vec<String> = Vec::new();
    if model.accepts("reference") {
        references = spec
            .references
            .iter()
            .take(model.max_references as usize)
            .cloned()
            .collect();
    }
    let first_frame = spec
        .first_frame
        .clone()
        .filter(|_| model.accepts("first_frame"));
    let last_frame = spec
        .last_frame
        .clone()
        .filter(|_| model.accepts("last_frame"));
    let pictures = u32::try_from(
        references.len() + usize::from(first_frame.is_some()) + usize::from(last_frame.is_some()),
    )
    .unwrap_or(u32::MAX);
    let characters = u32::try_from(prompt.chars().count()).unwrap_or(u32::MAX);
    let input = QuoteInput {
        tier: Some(tier.clone()),
        seconds: match spec.purpose {
            Purpose::Voice => Some(characters.div_ceil(CHARS_PER_SECOND).max(1)),
            _ => seconds,
        },
        audio: Some(false),
        count: Some(1),
        characters: Some(characters),
        images: Some(pictures),
    };
    let usd = provider_usd(model, &input);
    let quote = quote_micros(model, &input);
    let seed = spec.seed.filter(|_| model.takes_param("seed"));
    let mut params = json!({
        "tier": tier,
        "seconds": seconds,
        "aspectRatio": aspect,
        "audio": matches!(spec.purpose, Purpose::Video).then_some(false),
        "count": 1,
        "seed": seed,
        "references": references,
        "firstFrame": first_frame,
        "lastFrame": last_frame,
        "sourceVideoUrl": null,
    });
    let mut item_params = json!({});
    if spec.purpose == Purpose::Voice {
        if let Some(instructions) = &spec.instructions {
            params["instructions"] = json!(instructions);
        }
        let voice = spec
            .voice
            .clone()
            .filter(|voice| model.has_voice(voice))
            .or_else(|| model.default_voice().map(str::to_owned));
        if let Some(voice) = voice {
            item_params["voice"] = json!(voice);
        }
    }
    let template = RunTemplate {
        kind: spec.purpose.lab_kind(),
        prompt: prompt.to_owned(),
        draft: spec.draft,
        params,
        model: model.id.clone(),
        tier,
        seed: seed.and_then(|seed| i64::try_from(seed).ok()),
        item_params,
        quote_micros: quote,
        reserved_micros: crate::hold_for(quote),
    };
    Ok((template, (usd * 1_000_000.0).round() / 1_000_000.0 + 0.0))
}

/// One take: what it runs, and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    pub id: Uuid,
    pub purpose: Purpose,
    /// The shot, line or production it is for.
    pub owner: Uuid,
    pub run: RunTemplate,
    /// Its quote in USD, markup included.
    pub estimate_usd: f64,
    #[serde(default)]
    pub state: StepState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<StepResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Take {
    /// A priced take, waiting to start.
    ///
    /// # Errors
    ///
    /// [`TakeError`], from [`price`].
    pub fn new(id: Uuid, owner: Uuid, spec: &TakeSpec) -> Result<Self, TakeError> {
        let (run, estimate_usd) = price(spec)?;
        Ok(Self {
            id,
            purpose: spec.purpose,
            owner,
            run,
            estimate_usd,
            state: StepState::Waiting,
            run_id: None,
            item_id: None,
            result: None,
            error: None,
        })
    }

    /// Waiting or running.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        matches!(self.state, StepState::Waiting | StepState::Running)
    }

    /// The made file, once it succeeded.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        (self.state == StepState::Succeeded)
            .then_some(self.result.as_ref())
            .flatten()
            .map(|result| result.url.as_str())
    }

    /// The made file's length, once it succeeded and it was measured.
    #[must_use]
    pub fn seconds(&self) -> Option<f64> {
        (self.state == StepState::Succeeded)
            .then_some(self.result.as_ref())
            .flatten()
            .and_then(|result| result.seconds)
    }
}

/// Settle every running take from its Lab item.
pub fn settle(takes: &mut [Take], item: impl Fn(Uuid) -> Option<ItemState>) {
    for take in takes.iter_mut() {
        if take.state != StepState::Running {
            continue;
        }
        let Some(state) = take.item_id.and_then(&item) else {
            continue;
        };
        match state {
            ItemState::Active => {}
            ItemState::Succeeded(outputs) => {
                if let Some(result) = crate::chain::result_of(&outputs, take.purpose.output()) {
                    take.state = StepState::Succeeded;
                    take.result = Some(result);
                } else {
                    take.state = StepState::Failed;
                    take.error = Some("It finished with no output.".to_owned());
                }
            }
            ItemState::Failed(error) => {
                take.state = StepState::Failed;
                take.error = Some(error.unwrap_or_else(|| "The model did not make it.".to_owned()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_video_take_snaps_its_length_and_keeps_the_frame_the_model_takes() {
        let mut spec = TakeSpec::new(
            Purpose::Video,
            "google/veo-3.1",
            "She opens the dryer door.",
        );
        spec.seconds = Some(5);
        spec.aspect = Some("9:16".to_owned());
        spec.first_frame = Some("https://cdn/f.png".to_owned());
        spec.references = vec!["https://cdn/mira.png".to_owned()];
        let (run, usd) = price(&spec).expect("priced");
        assert_eq!(run.kind, LabKind::Video);
        assert_eq!(run.params["seconds"], 4, "Veo makes 4, 6 or 8 seconds");
        assert_eq!(run.params["firstFrame"], "https://cdn/f.png");
        assert_eq!(run.params["audio"], false);
        assert!(usd > 0.0);
        assert!(run.reserved_micros >= run.quote_micros);
        assert_eq!(run.reserved_micros, crate::hold_for(run.quote_micros));
    }

    #[test]
    fn a_take_refuses_a_model_of_the_wrong_kind() {
        let spec = TakeSpec::new(Purpose::Frame, "google/veo-3.1", "A laundromat at night.");
        assert!(matches!(price(&spec), Err(TakeError::WrongKind { .. })));
        let spec = TakeSpec::new(Purpose::Frame, "nobody/nothing", "A laundromat.");
        assert!(matches!(price(&spec), Err(TakeError::UnknownModel(_))));
        let spec = TakeSpec::new(Purpose::Frame, "google/gemini-nano-banana-2.1", " ");
        assert_eq!(price(&spec), Err(TakeError::NoPrompt));
    }

    #[test]
    fn a_voice_take_speaks_in_a_voice_the_model_has() {
        let mut spec = TakeSpec::new(Purpose::Voice, "elevenlabs/eleven-v4", "Whose is this?");
        spec.voice = Some("no-such-voice".to_owned());
        let (run, _) = price(&spec).expect("priced");
        assert_eq!(run.kind, LabKind::Speech);
        let model = Catalog::get().model("elevenlabs/eleven-v4").expect("model");
        assert_eq!(
            run.item_params["voice"].as_str(),
            model.default_voice(),
            "an unknown voice falls back to the model's own"
        );
    }

    #[test]
    fn settle_reads_each_running_take_from_its_item() {
        let spec = TakeSpec::new(Purpose::Frame, "google/gemini-nano-banana-2.1", "A dryer.");
        let mut takes = vec![
            Take::new(Uuid::from_u128(1), Uuid::from_u128(10), &spec).expect("take"),
            Take::new(Uuid::from_u128(2), Uuid::from_u128(11), &spec).expect("take"),
        ];
        for (index, take) in takes.iter_mut().enumerate() {
            take.state = StepState::Running;
            take.item_id = Some(Uuid::from_u128(100 + index as u128));
        }
        settle(&mut takes, |id| {
            Some(if id == Uuid::from_u128(100) {
                ItemState::Succeeded(json!([{ "url": "https://cdn/a.png", "kind": "image" }]))
            } else {
                ItemState::Failed(None)
            })
        });
        assert_eq!(takes[0].url(), Some("https://cdn/a.png"));
        assert_eq!(takes[1].state, StepState::Failed);
        assert_eq!(
            takes[1].error.as_deref(),
            Some("The model did not make it.")
        );
    }
}
