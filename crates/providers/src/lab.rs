//! The Lab's calls: any catalog model, billed from the provider's receipt.
//!
//! [`LabProvider`] is what the worker calls; [`crate::gateway`] implements it by routing each call
//! to a provider. This module also holds the `OpenRouter` wire shapes for images
//! (`POST /images`) and video (`POST /videos`), which the catalog's `params` are written in.
//! Provider URLs never leave the adapters: the worker stores the bytes in our bucket. Speech,
//! transcription, music and a dub's translation are in [`crate::lab_audio`].

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::catalog::{Catalog, CatalogModel, ModelKind};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{ProviderError, ProviderResult};
use crate::lab_audio::{
    LabAudio, LabTranscript, LabTranslation, MusicCall, SpeechCall, TranscribeCall, TranslateCall,
};
use crate::transcribe::TranscriptSegment;
use crate::video::ProviderJobId;

const PROVIDER: &str = "openrouter";

/// The upscale factor sent when the request names none.
pub const DEFAULT_UPSCALE_FACTOR: f64 = 2.0;

/// The upscale tier that asks the model to invent detail rather than keep the source.
const CREATIVE_TIER: &str = "creative";

/// What a reference is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    Image,
    Video,
    Audio,
}

impl ReferenceKind {
    /// What a reference URL is, from its extension: a recording, a clip, or an image.
    #[must_use]
    pub fn of_url(url: &str) -> Self {
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .to_ascii_lowercase();
        if [".mp3", ".wav", ".m4a", ".aac", ".ogg"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            Self::Audio
        } else if [".mp4", ".mov", ".webm"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            Self::Video
        } else {
            Self::Image
        }
    }

    /// The `type` the API names it by.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Image => "image_url",
            Self::Video => "video_url",
            Self::Audio => "audio_url",
        }
    }
}

/// One reference asset, by URL. URLs are ours (the CDN) or the caller's, never the provider's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabReference {
    pub kind: ReferenceKind,
    pub url: String,
}

impl LabReference {
    /// An image reference.
    #[must_use]
    pub fn image(url: impl Into<String>) -> Self {
        Self {
            kind: ReferenceKind::Image,
            url: url.into(),
        }
    }
}

/// One job for one catalog model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LabRequest {
    /// The catalog id. A model the catalog does not list is refused before any call.
    pub model: String,
    /// The final prompt text. For an avatar, the script.
    pub prompt: String,
    /// A resolution, a quality, or `*`.
    pub tier: Option<String>,
    pub seconds: Option<u32>,
    pub aspect_ratio: Option<String>,
    pub audio: Option<bool>,
    /// Images, for image models.
    pub count: Option<u32>,
    pub seed: Option<u64>,
    pub references: Vec<LabReference>,
    pub first_frame: Option<String>,
    pub last_frame: Option<String>,
    /// The clip an edit or upscale model works on.
    pub source_video_url: Option<String>,
    pub upscale_factor: Option<f64>,
    /// An image with a transparent background, as a PNG, from a model whose `params` has
    /// `background`.
    pub transparent: bool,
}

/// One generated image.
#[derive(Clone, PartialEq, Eq)]
pub struct LabImage {
    pub bytes: Bytes,
    /// What the provider says the bytes are, when it says.
    pub media_type: Option<String>,
}

impl fmt::Debug for LabImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LabImage")
            .field("bytes", &self.bytes.len())
            .field("media_type", &self.media_type)
            .finish()
    }
}

/// What an image call returned.
#[derive(Debug, Clone, PartialEq)]
pub struct LabImages {
    pub images: Vec<LabImage>,
    /// The provider's receipt, in USD.
    pub cost_usd: Option<f64>,
    /// The job ran on a team's own provider key, so the team paid the provider. See
    /// [`crate::gateway`].
    pub team_owned: bool,
}

/// Where an async job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabJobStatus {
    /// `pending`.
    Queued,
    /// `in_progress`.
    Running,
    /// `completed`.
    Succeeded,
    /// `failed`, `cancelled` or `expired`.
    Failed,
}

impl LabJobStatus {
    /// Whether polling can stop.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed)
    }
}

/// One poll's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct LabJobState {
    pub status: LabJobStatus,
    /// How many outputs the finished job holds. The URLs are the provider's and stay here.
    pub outputs: usize,
    /// The provider's receipt, in USD, once it has one.
    pub cost_usd: Option<f64>,
    /// Why it failed, safe to show the customer.
    pub error: Option<String>,
    /// The job ran on a team's own provider key. See [`LabImages::team_owned`].
    pub team_owned: bool,
}

/// Any catalog model.
#[async_trait]
pub trait LabProvider: Send + Sync + fmt::Debug {
    /// The name failures are logged under.
    fn name(&self) -> &'static str;

    /// Run an image model.
    async fn generate_images(&self, request: &LabRequest) -> ProviderResult<LabImages>;

    /// Start a video, edit, upscale or avatar job. The id must be stored before the first poll.
    async fn submit_video(&self, request: &LabRequest) -> ProviderResult<ProviderJobId>;

    /// Where a job is.
    async fn poll_video(&self, id: &ProviderJobId) -> ProviderResult<LabJobState>;

    /// The bytes of output `index` of a finished job, fetched with our key.
    async fn download_video(&self, id: &ProviderJobId, index: usize) -> ProviderResult<Bytes>;

    /// Speak with a speech model. The answer carries no cost: read it with
    /// [`Self::generation_cost`].
    async fn speak(&self, call: &SpeechCall) -> ProviderResult<LabAudio>;

    /// Transcribe a recording, with segment timestamps.
    async fn transcribe(&self, call: &TranscribeCall) -> ProviderResult<LabTranscript>;

    /// Make a music track.
    async fn compose_music(&self, call: &MusicCall) -> ProviderResult<LabAudio>;

    /// Translate a dub's lines with the chat model.
    async fn translate(&self, call: &TranslateCall) -> ProviderResult<LabTranslation>;

    /// What a generation cost, once the provider has recorded it.
    async fn generation_cost(&self, id: &str) -> ProviderResult<Option<f64>>;
}

fn malformed(detail: impl Into<String>) -> ProviderError {
    ProviderError::Malformed {
        provider: PROVIDER,
        detail: detail.into(),
    }
}

/// The catalog entry for a request, or a terminal refusal.
fn catalog_model(id: &str) -> ProviderResult<&'static CatalogModel> {
    Catalog::get()
        .model(id)
        .ok_or(ProviderError::Config("the model is not in the catalog"))
}

/// What a refusal of an input means, in words a customer can act on, for the refusals the video
/// models give in their own terms. `None` for anything else.
#[must_use]
pub fn refusal_reason(message: &str) -> Option<&'static str> {
    let message = message.to_ascii_lowercase();
    if message.contains("real person") || message.contains("privacyinformation") {
        Some(
            "the model refused a picture or clip that may show a real person. Seedance takes \
             stylized or non-human characters only; Wan 3.0 takes people",
        )
    } else if message.contains("infringement") || message.contains("copyright") {
        Some(
            "the model refused an input that looks like a known character or brand. Use an \
             original character",
        )
    } else if message.contains("sensitivecontentdetected") {
        Some("the model refused an input as sensitive content")
    } else {
        None
    }
}

/// The documented statuses, in our terms. A `402` is our own provider balance, not the customer's
/// request, so it waits and retries rather than failing the job. A refusal of an input is a
/// content refusal with a reason the customer can act on.
#[must_use]
pub fn remap(error: ProviderError) -> ProviderError {
    match error {
        ProviderError::Rejected { ref message, .. } if refusal_reason(message).is_some() => {
            ProviderError::ContentRefused {
                provider: PROVIDER,
                reason: refusal_reason(message).unwrap_or_default().to_owned(),
            }
        }
        ProviderError::Rejected {
            status: 402,
            message,
            ..
        } => ProviderError::Unavailable {
            provider: PROVIDER,
            status: 402,
            message,
        },
        ProviderError::Exhausted {
            provider,
            attempts,
            last,
        } => ProviderError::Exhausted {
            provider,
            attempts,
            last: Box::new(remap(*last)),
        },
        other => other,
    }
}

/// `{"type": "image_url", "image_url": {"url": ...}}`, and the same for video and audio.
fn reference_part(kind: ReferenceKind, url: &str) -> Value {
    let wire = kind.wire();
    let mut part = serde_json::Map::new();
    part.insert("type".to_owned(), Value::from(wire));
    part.insert(wire.to_owned(), json!({ "url": url }));
    Value::Object(part)
}

/// The `POST /images` body. The tier goes in `quality` for a model priced by quality and in
/// `resolution` otherwise, and only fields in the model's catalog `params` are sent.
///
/// # Errors
///
/// [`ProviderError::Config`] for a model that is not an image model.
pub fn image_body(model: &CatalogModel, request: &LabRequest) -> ProviderResult<Value> {
    if model.kind != ModelKind::Image {
        return Err(ProviderError::Config("an image call needs an image model"));
    }
    let mut body = json!({ "model": model.id, "prompt": request.prompt });
    let tier = request
        .tier
        .as_deref()
        .unwrap_or_else(|| model.default_tier());
    if tier != looptake_core::catalog::ANY_TIER {
        let field = if model.price.tier_param.as_deref() == Some("quality") {
            "quality"
        } else {
            "resolution"
        };
        body[field] = Value::from(tier);
    }
    if let Some(ratio) = &request.aspect_ratio {
        body["aspect_ratio"] = Value::from(ratio.as_str());
    }
    if let Some(count) = request.count.filter(|count| *count > 1) {
        body["n"] = Value::from(count);
    }
    if let Some(seed) = request.seed {
        body["seed"] = Value::from(seed);
    }
    let references: Vec<Value> = request
        .references
        .iter()
        .filter(|reference| reference.kind == ReferenceKind::Image)
        .map(|reference| reference_part(ReferenceKind::Image, &reference.url))
        .collect();
    if !references.is_empty() {
        body["input_references"] = Value::Array(references);
    }
    if request.transparent {
        body["background"] = Value::from("transparent");
        body["output_format"] = Value::from("png");
    }
    keep_taken(model, &mut body);
    Ok(body)
}

/// Drop every field the model does not take (its catalog `params`), so a seed, a resolution or a
/// sound flag never reaches a model that refuses it. `model` is not a parameter and always stays.
pub(crate) fn keep_taken(model: &CatalogModel, body: &mut Value) {
    if let Some(fields) = body.as_object_mut() {
        fields.retain(|field, _| field == "model" || model.takes_param(field));
    }
}

/// The `POST /videos` body, shaped by the model's kind.
///
/// Edit and upscale models keep the source clip's geometry and length, so they get no duration or
/// resolution, and an aspect ratio only when the catalog lists one for them.
///
/// # Errors
///
/// [`ProviderError::Config`] for an image model, or an edit or upscale with no source clip.
pub fn video_body(model: &CatalogModel, request: &LabRequest) -> ProviderResult<Value> {
    let mut body = json!({ "model": model.id, "prompt": request.prompt });
    let tier = request
        .tier
        .as_deref()
        .unwrap_or_else(|| model.default_tier());
    let mut references: Vec<Value> = Vec::new();
    match model.kind {
        ModelKind::Image | ModelKind::Speech | ModelKind::Transcription | ModelKind::Music => {
            return Err(ProviderError::Config("a video call needs a video model"));
        }
        ModelKind::Video | ModelKind::Avatar => {
            if !model.resolutions.is_empty() {
                body["resolution"] = Value::from(tier);
            }
            if model.kind == ModelKind::Video {
                let seconds = request.seconds.or_else(|| model.durations.first().copied());
                if let Some(seconds) = seconds {
                    body["duration"] = Value::from(seconds);
                }
                // Defaults to on where the model has sound; asked for explicitly either way.
                body["generate_audio"] = Value::Bool(model.audio && request.audio.unwrap_or(true));
            }
            let mut frames = Vec::new();
            for (url, frame_type) in [
                (&request.first_frame, "first_frame"),
                (&request.last_frame, "last_frame"),
            ] {
                if let Some(url) = url {
                    let mut part = reference_part(ReferenceKind::Image, url);
                    part["frame_type"] = Value::from(frame_type);
                    frames.push(part);
                }
            }
            if !frames.is_empty() {
                body["frame_images"] = Value::Array(frames);
            }
        }
        ModelKind::Edit | ModelKind::Upscale => {
            let source = request
                .source_video_url
                .as_deref()
                .ok_or(ProviderError::Config(
                    "an edit or upscale needs a source clip",
                ))?;
            references.push(reference_part(ReferenceKind::Video, source));
            if model.kind == ModelKind::Upscale {
                body["upscale_factor"] =
                    Value::from(request.upscale_factor.unwrap_or(DEFAULT_UPSCALE_FACTOR));
                body["creativity"] = Value::from(u8::from(tier == CREATIVE_TIER));
            }
        }
    }
    if let Some(ratio) = &request.aspect_ratio
        && model.aspect_ratios.iter().any(|listed| listed == ratio)
    {
        body["aspect_ratio"] = Value::from(ratio.as_str());
    }
    if let Some(seed) = request.seed {
        body["seed"] = Value::from(seed);
    }
    references.extend(
        request
            .references
            .iter()
            .map(|reference| reference_part(reference.kind, &reference.url)),
    );
    if !references.is_empty() {
        body["input_references"] = Value::Array(references);
    }
    keep_taken(model, &mut body);
    Ok(body)
}

#[derive(Debug, Deserialize)]
struct WireImages {
    #[serde(default)]
    data: Vec<WireImage>,
    #[serde(default)]
    usage: Option<WireCost>,
}

#[derive(Debug, Deserialize)]
struct WireImage {
    #[serde(default)]
    b64_json: Option<String>,
    #[serde(default)]
    media_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireCost {
    #[serde(default)]
    cost: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct WireJob {
    #[serde(default)]
    status: String,
    #[serde(default)]
    unsigned_urls: Vec<String>,
    #[serde(default)]
    usage: Option<WireCost>,
    #[serde(default)]
    error: Option<Value>,
}

/// Read an `/images` answer.
///
/// # Errors
///
/// [`ProviderError::ContentRefused`] when no image came back, [`ProviderError::Malformed`] for a
/// body that is not the contract.
pub fn parse_images(value: &Value) -> ProviderResult<LabImages> {
    let wire: WireImages =
        serde_json::from_value(value.clone()).map_err(|error| malformed(error.to_string()))?;
    let mut images = Vec::with_capacity(wire.data.len());
    for image in wire.data {
        let Some(encoded) = image.b64_json.filter(|text| !text.is_empty()) else {
            continue;
        };
        let bytes = STANDARD
            .decode(encoded.trim())
            .map_err(|error| malformed(format!("an image was not base64: {error}")))?;
        images.push(LabImage {
            bytes: Bytes::from(bytes),
            media_type: image.media_type,
        });
    }
    if images.is_empty() {
        return Err(ProviderError::ContentRefused {
            provider: PROVIDER,
            reason: "the model returned no image for this prompt".to_owned(),
        });
    }
    Ok(LabImages {
        images,
        cost_usd: wire.usage.and_then(|usage| usage.cost),
        team_owned: false,
    })
}

/// Read a `/videos/{id}` answer. Every documented status maps; anything else is malformed.
///
/// # Errors
///
/// [`ProviderError::Malformed`].
pub fn parse_job(value: &Value) -> ProviderResult<LabJobState> {
    let job: WireJob =
        serde_json::from_value(value.clone()).map_err(|error| malformed(error.to_string()))?;
    let status = match job.status.as_str() {
        "pending" | "queued" => LabJobStatus::Queued,
        "in_progress" | "processing" => LabJobStatus::Running,
        "completed" => LabJobStatus::Succeeded,
        "failed" | "cancelled" | "expired" => LabJobStatus::Failed,
        other => return Err(malformed(format!("unknown job status `{other}`"))),
    };
    let error = job.error.map(|error| match error {
        Value::String(text) => text,
        other => other
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| other.to_string(), str::to_owned),
    });
    let error = match status {
        LabJobStatus::Failed => Some(error.map_or_else(
            || format!("the job was {}", job.status),
            |error| refusal_reason(&error).map_or(error, str::to_owned),
        )),
        _ => error,
    };
    if status == LabJobStatus::Succeeded && job.unsigned_urls.is_empty() {
        return Err(malformed("a completed job listed no outputs"));
    }
    Ok(LabJobState {
        status,
        outputs: job.unsigned_urls.len(),
        cost_usd: job.usage.and_then(|usage| usage.cost),
        error,
        team_owned: false,
    })
}

/// A scriptable [`LabProvider`] for tests. Records every request.
#[derive(Debug)]
pub struct FakeLab {
    state: Mutex<FakeLabState>,
    polls_until_done: u32,
}

#[derive(Debug, Default)]
struct FakeLabState {
    requests: Vec<LabRequest>,
    image_results: VecDeque<ProviderResult<LabImages>>,
    submit_errors: VecDeque<ProviderError>,
    jobs: Vec<FakeLabJob>,
    cost_usd: Option<f64>,
    /// Set by [`FakeLab::fail_jobs`]: every job, existing and future, fails with this.
    failing: Option<String>,
    speech: Vec<SpeechCall>,
    transcriptions: Vec<TranscribeCall>,
    music: Vec<MusicCall>,
    translations: Vec<TranslateCall>,
    /// What every transcription answers. Default: [`FakeLab::default_transcript`].
    transcript: Option<LabTranscript>,
    /// The next sound call (speech, transcription, music, translation) fails with this.
    audio_errors: VecDeque<ProviderError>,
    generations: usize,
}

#[derive(Debug)]
struct FakeLabJob {
    id: String,
    polls: u32,
    fail: Option<String>,
}

/// The bytes the fake returns for a video: the start of an MP4 `ftyp` box, enough to sniff.
pub const FAKE_MP4: &[u8] = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom";

/// The bytes the fake returns for an image: a PNG signature.
pub const FAKE_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";

/// The bytes the fake returns for speech and music: an ID3 tag.
pub const FAKE_MP3: &[u8] = b"ID3\x04\x00\x00\x00\x00\x00\x00fake";

impl Default for FakeLab {
    fn default() -> Self {
        Self::new(1)
    }
}

impl FakeLab {
    /// A fake whose video jobs complete after `polls_until_done` polls.
    #[must_use]
    pub fn new(polls_until_done: u32) -> Self {
        Self {
            state: Mutex::new(FakeLabState::default()),
            polls_until_done,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeLabState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The receipt every answer reports. `None` reports no cost at all.
    pub fn set_cost(&self, usd: Option<f64>) {
        self.lock().cost_usd = usd;
    }

    /// The next image call answers this.
    pub fn push_images(&self, result: ProviderResult<LabImages>) {
        self.lock().image_results.push_back(result);
    }

    /// The next video submission fails.
    pub fn push_submit_error(&self, error: ProviderError) {
        self.lock().submit_errors.push_back(error);
    }

    /// Every job, submitted or still to come, fails with `reason`.
    pub fn fail_jobs(&self, reason: &str) {
        let mut state = self.lock();
        for job in &mut state.jobs {
            job.fail = Some(reason.to_owned());
        }
        state.failing = Some(reason.to_owned());
    }

    /// Every request made, in order.
    pub fn requests(&self) -> Vec<LabRequest> {
        self.lock().requests.clone()
    }

    /// How many video jobs were submitted.
    pub fn submitted(&self) -> usize {
        self.lock().jobs.len()
    }

    /// Every speech call, in order.
    pub fn speech_calls(&self) -> Vec<SpeechCall> {
        self.lock().speech.clone()
    }

    /// Every transcription, in order.
    pub fn transcriptions(&self) -> Vec<TranscribeCall> {
        self.lock().transcriptions.clone()
    }

    /// Every music call, in order.
    pub fn music_calls(&self) -> Vec<MusicCall> {
        self.lock().music.clone()
    }

    /// Every translation, in order.
    pub fn translations(&self) -> Vec<TranslateCall> {
        self.lock().translations.clone()
    }

    /// Every transcription answers this.
    pub fn set_transcript(&self, transcript: LabTranscript) {
        self.lock().transcript = Some(transcript);
    }

    /// The next sound call fails with `error`.
    pub fn push_audio_error(&self, error: ProviderError) {
        self.lock().audio_errors.push_back(error);
    }

    /// Two sentences over four seconds, each costing [`Self::set_cost`]'s receipt.
    #[must_use]
    pub fn default_transcript(cost_usd: Option<f64>) -> LabTranscript {
        LabTranscript {
            text: "Hello there. This is a test.".to_owned(),
            language: Some("en".to_owned()),
            duration_ms: Some(4_000),
            segments: vec![
                TranscriptSegment {
                    start_ms: 200,
                    end_ms: 1_200,
                    text: "Hello there.".to_owned(),
                },
                TranscriptSegment {
                    start_ms: 1_500,
                    end_ms: 3_800,
                    text: "This is a test.".to_owned(),
                },
            ],
            words: [
                ("Hello", 200, 600),
                ("there.", 600, 1_200),
                ("This", 1_500, 1_900),
                ("is", 1_900, 2_100),
                ("a", 2_100, 2_300),
                ("test.", 2_300, 3_800),
            ]
            .into_iter()
            .map(|(text, start, end)| looptake_core::speech::WordTiming::new(text, start, end))
            .collect(),
            cost_usd,
            team_owned: false,
        }
    }

    fn audio_error(state: &mut FakeLabState) -> ProviderResult<()> {
        state.audio_errors.pop_front().map_or(Ok(()), Err)
    }
}

#[async_trait]
impl LabProvider for FakeLab {
    fn name(&self) -> &'static str {
        "fake-lab"
    }

    async fn generate_images(&self, request: &LabRequest) -> ProviderResult<LabImages> {
        let mut state = self.lock();
        state.requests.push(request.clone());
        if let Some(result) = state.image_results.pop_front() {
            return result;
        }
        let count = request.count.unwrap_or(1).max(1) as usize;
        Ok(LabImages {
            images: vec![
                LabImage {
                    bytes: Bytes::from_static(FAKE_PNG),
                    media_type: Some("image/png".to_owned()),
                };
                count
            ],
            cost_usd: state.cost_usd,
            team_owned: false,
        })
    }

    async fn submit_video(&self, request: &LabRequest) -> ProviderResult<ProviderJobId> {
        let mut state = self.lock();
        state.requests.push(request.clone());
        if let Some(error) = state.submit_errors.pop_front() {
            return Err(error);
        }
        let fail = state.failing.clone();
        let id = format!("gen-vid-fake-{}", state.jobs.len() + 1);
        state.jobs.push(FakeLabJob {
            id: id.clone(),
            polls: 0,
            fail,
        });
        Ok(ProviderJobId::new(id))
    }

    async fn poll_video(&self, id: &ProviderJobId) -> ProviderResult<LabJobState> {
        let until = self.polls_until_done;
        let mut state = self.lock();
        let cost = state.cost_usd;
        let Some(job) = state.jobs.iter_mut().find(|job| job.id == id.as_str()) else {
            return Err(ProviderError::NotFound {
                provider: "fake-lab",
                resource: format!("job {id}"),
            });
        };
        job.polls += 1;
        if let Some(reason) = &job.fail {
            return Ok(LabJobState {
                status: LabJobStatus::Failed,
                outputs: 0,
                cost_usd: None,
                error: Some(reason.clone()),
                team_owned: false,
            });
        }
        if job.polls < until {
            return Ok(LabJobState {
                status: LabJobStatus::Running,
                outputs: 0,
                cost_usd: None,
                error: None,
                team_owned: false,
            });
        }
        Ok(LabJobState {
            status: LabJobStatus::Succeeded,
            outputs: 1,
            cost_usd: cost,
            error: None,
            team_owned: false,
        })
    }

    async fn download_video(&self, id: &ProviderJobId, index: usize) -> ProviderResult<Bytes> {
        let state = self.lock();
        if index > 0 || !state.jobs.iter().any(|job| job.id == id.as_str()) {
            return Err(ProviderError::NotFound {
                provider: "fake-lab",
                resource: format!("output {index} of {id}"),
            });
        }
        Ok(Bytes::from_static(FAKE_MP4))
    }

    /// MP3 bytes, or raw PCM for a model that answers only in PCM. No cost: it comes from
    /// [`LabProvider::generation_cost`], as it does from the real provider.
    async fn speak(&self, call: &SpeechCall) -> ProviderResult<LabAudio> {
        let model = catalog_model(&call.model)?;
        crate::lab_audio::speech_body(model, call)?;
        let mut state = self.lock();
        state.speech.push(call.clone());
        Self::audio_error(&mut state)?;
        state.generations += 1;
        let pcm = !model.returns_mp3();
        Ok(LabAudio {
            bytes: if pcm {
                Bytes::from_static(&[0; 4_800])
            } else {
                Bytes::from_static(FAKE_MP3)
            },
            pcm_rate: pcm.then_some(crate::lab_audio::PCM_RATE),
            generation_id: Some(format!("gen-tts-fake-{}", state.generations)),
            cost_usd: None,
            words: Vec::new(),
            team_owned: false,
        })
    }

    async fn transcribe(&self, call: &TranscribeCall) -> ProviderResult<LabTranscript> {
        let mut state = self.lock();
        state.transcriptions.push(call.clone());
        Self::audio_error(&mut state)?;
        Ok(state
            .transcript
            .clone()
            .unwrap_or_else(|| Self::default_transcript(state.cost_usd)))
    }

    async fn compose_music(&self, call: &MusicCall) -> ProviderResult<LabAudio> {
        let mut state = self.lock();
        state.music.push(call.clone());
        Self::audio_error(&mut state)?;
        state.generations += 1;
        Ok(LabAudio {
            bytes: Bytes::from_static(FAKE_MP3),
            pcm_rate: None,
            generation_id: Some(format!("gen-music-fake-{}", state.generations)),
            cost_usd: state.cost_usd,
            words: Vec::new(),
            team_owned: false,
        })
    }

    /// Each line, tagged with the target language.
    async fn translate(&self, call: &TranslateCall) -> ProviderResult<LabTranslation> {
        let mut state = self.lock();
        state.translations.push(call.clone());
        Self::audio_error(&mut state)?;
        Ok(LabTranslation {
            lines: call
                .lines
                .iter()
                .map(|line| format!("[{}] {}", call.language, line.text))
                .collect(),
            cost_usd: state.cost_usd,
            team_owned: false,
        })
    }

    async fn generation_cost(&self, _id: &str) -> ProviderResult<Option<f64>> {
        Ok(self.lock().cost_usd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    fn request(model: &str) -> LabRequest {
        LabRequest {
            model: model.to_owned(),
            prompt: "a fox on a skateboard".to_owned(),
            ..LabRequest::default()
        }
    }

    #[test]
    fn an_image_body_names_the_tier_by_the_field_the_model_reads() {
        let klein = model("black-forest-labs/flux-3-image-klein");
        let mut asked = request(&klein.id);
        asked.tier = Some("1K".to_owned());
        asked.count = Some(2);
        asked.seed = Some(7);
        asked.aspect_ratio = Some("9:16".to_owned());
        asked.references = vec![LabReference::image("https://cdn.looptake.com/a.png")];
        let body = image_body(klein, &asked).expect("body");
        assert_eq!(body["resolution"], "1K");
        assert!(body.get("quality").is_none());
        assert_eq!(body["n"], 2);
        assert!(body.get("seed").is_none(), "klein takes no seed");
        assert_eq!(body["aspect_ratio"], "9:16");
        assert_eq!(body["input_references"][0]["type"], "image_url");
        assert_eq!(
            body["input_references"][0]["image_url"]["url"],
            "https://cdn.looptake.com/a.png"
        );

        let gpt = model("openai/gpt-image-2");
        let mut asked = request(&gpt.id);
        asked.tier = Some("medium".to_owned());
        let body = image_body(gpt, &asked).expect("body");
        assert_eq!(body["quality"], "medium");
        assert!(body.get("resolution").is_none());
        assert!(body.get("n").is_none(), "one image needs no n");

        let recraft = model("recraft/recraft-v4");
        let body = image_body(recraft, &request(&recraft.id)).expect("body");
        assert!(body.get("resolution").is_none(), "`*` is not a resolution");
        assert!(image_body(model("google/veo-3.1"), &request("google/veo-3.1")).is_err());
    }

    #[test]
    fn a_video_body_carries_frames_references_sound_and_length() {
        let seedance = model("bytedance/seedance-2.5");
        let mut asked = request(&seedance.id);
        asked.tier = Some("480p".to_owned());
        asked.seconds = Some(4);
        asked.audio = Some(false);
        asked.aspect_ratio = Some("9:16".to_owned());
        asked.first_frame = Some("https://cdn.looptake.com/first.png".to_owned());
        asked.last_frame = Some("https://cdn.looptake.com/last.png".to_owned());
        asked.references = vec![
            LabReference::image("https://cdn.looptake.com/cast-a.png"),
            LabReference {
                kind: ReferenceKind::Audio,
                url: "https://cdn.looptake.com/voice.mp3".to_owned(),
            },
        ];
        let body = video_body(seedance, &asked).expect("body");
        assert_eq!(body["resolution"], "480p");
        assert_eq!(body["duration"], 4);
        assert_eq!(body["generate_audio"], false);
        assert_eq!(body["aspect_ratio"], "9:16");
        assert_eq!(body["frame_images"][0]["frame_type"], "first_frame");
        assert_eq!(body["frame_images"][1]["frame_type"], "last_frame");
        assert_eq!(body["input_references"][1]["type"], "audio_url");
        assert_eq!(
            body["input_references"][1]["audio_url"]["url"],
            "https://cdn.looptake.com/voice.mp3"
        );

        // Sound defaults to on where the model has it, and is off where it has none.
        let body = video_body(seedance, &request(&seedance.id)).expect("body");
        assert_eq!(body["generate_audio"], true);
        assert_eq!(body["duration"], 4, "the first listed duration");
        let quiet = model("minimax/hailuo-3-max");
        let body = video_body(quiet, &request(&quiet.id)).expect("body");
        assert!(
            body.get("generate_audio").is_none(),
            "a silent model takes no sound flag"
        );
    }

    #[test]
    fn edit_and_upscale_bodies_keep_the_source_geometry() {
        let edit = model("black-forest-labs/flux-video-edit");
        let mut asked = request(&edit.id);
        asked.aspect_ratio = Some("9:16".to_owned());
        asked.seconds = Some(6);
        asked.source_video_url = Some("https://cdn.looptake.com/clip.mp4".to_owned());
        let body = video_body(edit, &asked).expect("body");
        for field in ["aspect_ratio", "resolution", "duration", "generate_audio"] {
            assert!(
                body.get(field).is_none(),
                "{field} is refused by edit models"
            );
        }
        assert_eq!(body["input_references"][0]["type"], "video_url");
        assert_eq!(
            body["input_references"][0]["video_url"]["url"],
            "https://cdn.looptake.com/clip.mp4"
        );

        let aleph = model("runway/aleph-2");
        let mut asked = request(&aleph.id);
        asked.aspect_ratio = Some("16:9".to_owned());
        asked.source_video_url = Some("https://cdn.looptake.com/clip.mp4".to_owned());
        let body = video_body(aleph, &asked).expect("body");
        assert_eq!(body["aspect_ratio"], "16:9", "aleph lists the ratio");

        let upscale = model("black-forest-labs/flux-video-upscale");
        let mut asked = request(&upscale.id);
        asked.tier = Some("creative".to_owned());
        asked.source_video_url = Some("https://cdn.looptake.com/clip.mp4".to_owned());
        let body = video_body(upscale, &asked).expect("body");
        assert_eq!(body["upscale_factor"], 2.0);
        assert_eq!(body["creativity"], 1);
        asked.source_video_url = None;
        assert!(video_body(upscale, &asked).is_err(), "nothing to upscale");
    }

    /// A request that sets every field, so each test sees exactly what the model drops.
    fn everything(model: &str) -> LabRequest {
        LabRequest {
            model: model.to_owned(),
            prompt: "a fox on a skateboard".to_owned(),
            tier: None,
            seconds: Some(5),
            aspect_ratio: Some("16:9".to_owned()),
            audio: Some(true),
            count: Some(2),
            seed: Some(7),
            references: vec![LabReference::image("https://cdn.looptake.com/a.png")],
            first_frame: Some("https://cdn.looptake.com/first.png".to_owned()),
            last_frame: None,
            source_video_url: Some("https://cdn.looptake.com/clip.mp4".to_owned()),
            upscale_factor: None,
            transparent: false,
        }
    }

    /// A speech call that sets every field.
    fn every_speech_field(model: &str) -> SpeechCall {
        SpeechCall {
            model: model.to_owned(),
            text: "Ship it.".to_owned(),
            voice: Some("george".to_owned()),
            instructions: Some("warm".to_owned()),
            turns: Vec::new(),
            words: false,
            sample: Some(crate::lab_audio::VoiceSample {
                bytes: Bytes::from_static(b"RIFF"),
                content_type: "audio/wav",
                transcript: None,
            }),
            language: None,
        }
    }

    #[test]
    fn only_the_fields_a_model_takes_are_sent() {
        for model in &Catalog::get().models {
            let body = match model.kind {
                ModelKind::Image => image_body(model, &everything(&model.id)),
                ModelKind::Speech => {
                    crate::lab_audio::speech_body(model, &every_speech_field(&model.id))
                }
                ModelKind::Transcription if model.takes_param("timestamp_granularities") => {
                    crate::lab_audio::transcribe_body(
                        model,
                        &TranscribeCall {
                            model: model.id.clone(),
                            audio: Bytes::from_static(b"ID3"),
                            format: "mp3",
                            language: Some("en".to_owned()),
                            words: true,
                        },
                    )
                }
                // Neither is a catalog request: music is a chat call, and a transcriber
                // without timestamps is never called.
                ModelKind::Transcription | ModelKind::Music => continue,
                _ => video_body(model, &everything(&model.id)),
            }
            .expect("body");
            for field in body.as_object().expect("an object").keys() {
                assert!(
                    field == "model" || model.takes_param(field),
                    "{} was sent `{field}`, which it does not take",
                    model.id
                );
            }
        }
    }

    #[test]
    fn a_seed_reaches_only_a_model_that_takes_one() {
        let klein = model("black-forest-labs/flux-3-image-klein");
        assert!(
            image_body(klein, &everything(&klein.id))
                .expect("body")
                .get("seed")
                .is_none()
        );
        let seedream = model("bytedance-seed/seedream-4.5");
        assert_eq!(
            image_body(seedream, &everything(&seedream.id)).expect("body")["seed"],
            7
        );
        let kling = model("kwaivgi/kling-v3.0-std");
        assert!(
            video_body(kling, &everything(&kling.id))
                .expect("body")
                .get("seed")
                .is_none()
        );
        let seedance = model("bytedance/seedance-2.5");
        assert_eq!(
            video_body(seedance, &everything(&seedance.id)).expect("body")["seed"],
            7
        );
    }

    #[test]
    fn a_transparent_background_goes_only_to_a_model_that_takes_it() {
        let mini = model("openai/gpt-5-image-mini");
        let mut asked = everything(&mini.id);
        asked.transparent = true;
        let body = image_body(mini, &asked).expect("body");
        assert_eq!(body["background"], "transparent");
        assert!(body.get("output_format").is_none(), "not in its params");
        let fast = model("sourceful/riverflow-v2.5-fast");
        let mut asked = everything(&fast.id);
        asked.transparent = true;
        let body = image_body(fast, &asked).expect("body");
        assert_eq!(body["output_format"], "png");
        let nano = model("google/gemini-nano-banana-2.1");
        let mut asked = everything(&nano.id);
        asked.transparent = true;
        let body = image_body(nano, &asked).expect("body");
        assert!(body.get("background").is_none());
        assert!(
            image_body(mini, &everything(&mini.id))
                .expect("body")
                .get("background")
                .is_none()
        );
    }

    #[test]
    fn the_tier_goes_where_the_model_reads_it_or_nowhere() {
        // Quality for a model priced by quality, and never a resolution it does not take.
        let gpt = model("openai/gpt-image-2.5-flare");
        let mut asked = everything(&gpt.id);
        asked.tier = Some("medium".to_owned());
        let body = image_body(gpt, &asked).expect("body");
        assert_eq!(body["quality"], "medium");
        assert!(body.get("resolution").is_none());
        // FLUX.2 Pro takes no resolution, so its tier is not sent at all.
        let pro = model("black-forest-labs/flux.2-pro");
        let body = image_body(pro, &everything(&pro.id)).expect("body");
        assert!(body.get("resolution").is_none() && body.get("quality").is_none());
        // Resolution for a model that takes it.
        let klein = model("black-forest-labs/flux-3-image-klein");
        assert_eq!(
            image_body(klein, &everything(&klein.id)).expect("body")["resolution"],
            "768"
        );
    }

    #[test]
    fn sound_length_and_ratio_go_only_where_they_are_taken() {
        let quiet = model("minimax/hailuo-3-max");
        let body = video_body(quiet, &everything(&quiet.id)).expect("body");
        assert!(
            body.get("generate_audio").is_none(),
            "hailuo 3 max takes no sound flag"
        );
        assert_eq!(body["duration"], 5);
        let avatar = model("heygen/avatar-iv");
        let body = video_body(avatar, &everything(&avatar.id)).expect("body");
        assert!(body.get("duration").is_none() && body.get("frame_images").is_none());
        assert_eq!(body["aspect_ratio"], "16:9");
        let edit = model("black-forest-labs/flux-video-edit");
        let body = video_body(edit, &everything(&edit.id)).expect("body");
        assert!(body.get("aspect_ratio").is_none() && body.get("seed").is_none());
        assert_eq!(body["input_references"][0]["type"], "video_url");
        let aleph = model("runway/aleph-2");
        assert_eq!(
            video_body(aleph, &everything(&aleph.id)).expect("body")["seed"],
            7
        );
    }

    #[test]
    fn every_documented_job_status_maps() {
        for (wire, expected) in [
            ("pending", LabJobStatus::Queued),
            ("in_progress", LabJobStatus::Running),
            ("failed", LabJobStatus::Failed),
            ("cancelled", LabJobStatus::Failed),
            ("expired", LabJobStatus::Failed),
        ] {
            let state = parse_job(&json!({ "id": "j", "status": wire })).expect(wire);
            assert_eq!(state.status, expected, "{wire}");
            assert_eq!(
                state.error.is_some(),
                expected == LabJobStatus::Failed,
                "{wire}"
            );
        }
        let done = parse_job(&json!({
            "id": "j", "status": "completed",
            "unsigned_urls": ["https://openrouter.ai/api/v1/videos/j/content?index=0"],
            "usage": { "cost": 0.6493 }
        }))
        .expect("completed");
        assert_eq!(done.status, LabJobStatus::Succeeded);
        assert_eq!(done.outputs, 1);
        assert_eq!(done.cost_usd, Some(0.6493));
        let failed =
            parse_job(&json!({ "status": "failed", "error": "Content policy" })).expect("failed");
        assert_eq!(failed.error.as_deref(), Some("Content policy"));
        assert!(parse_job(&json!({ "status": "weird" })).is_err());
        assert!(
            parse_job(&json!({ "status": "completed" })).is_err(),
            "done with nothing to download"
        );
    }

    #[tokio::test]
    async fn the_fake_scripts_success_failure_and_receipts() {
        let fake = FakeLab::new(2);
        fake.set_cost(Some(0.25));
        let id = fake
            .submit_video(&request("bytedance/seedance-2.5"))
            .await
            .expect("submitted");
        assert_eq!(
            fake.poll_video(&id).await.expect("poll").status,
            LabJobStatus::Running
        );
        let done = fake.poll_video(&id).await.expect("poll");
        assert_eq!(done.status, LabJobStatus::Succeeded);
        assert_eq!(done.cost_usd, Some(0.25));
        assert_eq!(
            &fake.download_video(&id, 0).await.expect("bytes")[..],
            FAKE_MP4
        );

        fake.fail_jobs("refused");
        let id = fake
            .submit_video(&request("bytedance/seedance-2.5"))
            .await
            .expect("submitted");
        let failed = fake.poll_video(&id).await.expect("poll");
        assert_eq!(failed.status, LabJobStatus::Failed);
        assert_eq!(fake.submitted(), 2);
        assert_eq!(fake.requests().len(), 2);
    }
}
