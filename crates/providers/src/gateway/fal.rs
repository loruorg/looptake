//! fal: many labs' video, image and audio models behind one key.
//!
//! Video runs on the queue: `POST queue.fal.run/{endpoint}` returns the request's status, result
//! and cancel URLs; the status says `IN_QUEUE`, `IN_PROGRESS` or `COMPLETED`; the result holds the
//! files. Images and audio run on `fal.run/{endpoint}`, which answers when the result is ready.
//! A model has one endpoint per input shape (`text-to-video`, `image-to-video`...): the route's
//! upstream is the model's base, and [`Shape`] picks the suffix. The charge is the result's
//! `X-Fal-Billable-Units` times the endpoint's unit price from fal's pricing API.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::{CatalogModel, ModelKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::adapter::{Adapter, LiveModels, Target};
use crate::error::{ProviderError, ProviderResult};
use crate::http::{HttpResponse, HttpTransport};
use crate::lab::{
    LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind, refusal_reason,
};
use crate::lab_audio::{LabAudio, LabTranscript, MusicCall, SpeechCall, TranscribeCall};
use crate::secret::ApiKey;
use crate::transcribe::TranscriptSegment;

const KIND: ProviderKind = ProviderKind::Fal;

/// The queue's address, as `ProviderKind::default_base_url` names it.
pub const FAL_QUEUE_URL: &str = "https://queue.fal.run";
/// Where a call that waits for its result goes.
const FAL_RUN_URL: &str = "https://fal.run";
/// fal's platform API: pricing.
const FAL_API_URL: &str = "https://api.fal.ai/v1";

/// How a model's endpoints are named for each input shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `{base}/text-to-video`, `/image-to-video`, `/reference-to-video`.
    Video,
    /// Veo: `{base}` for text, `/image-to-video`, `/first-last-frame-to-video`,
    /// `/reference-to-video`; length written as `"8s"`.
    Veo,
    /// `{base}` for text, `{base}/edit` with pictures.
    Image,
    /// Seedream: `{base}/text-to-image`, `{base}/edit`.
    Seedream,
    /// One endpoint for everything.
    Single,
}

/// The catalog models fal serves, by catalog id: their base endpoint and its naming.
const MODELS: [(&str, &str, Shape); 32] = [
    (
        "bytedance/seedance-2.0",
        "bytedance/seedance-2.0",
        Shape::Video,
    ),
    (
        "bytedance/seedance-2.0-fast",
        "bytedance/seedance-2.0/fast",
        Shape::Video,
    ),
    (
        "bytedance/seedance-2.0-mini",
        "bytedance/seedance-2.0/mini",
        Shape::Video,
    ),
    (
        "bytedance/seedance-2.5",
        "bytedance/seedance-2.5",
        Shape::Video,
    ),
    ("google/veo-3.1", "fal-ai/veo3.1", Shape::Veo),
    ("google/veo-3.1-fast", "fal-ai/veo3.1/fast", Shape::Veo),
    ("google/veo-3.1-lite", "fal-ai/veo3.1/lite", Shape::Veo),
    (
        "kwaivgi/kling-v3.0-std",
        "fal-ai/kling-video/v3/standard",
        Shape::Video,
    ),
    (
        "kwaivgi/kling-v3.0-pro",
        "fal-ai/kling-video/v3/pro",
        Shape::Video,
    ),
    (
        "kwaivgi/kling-video-o1",
        "fal-ai/kling-video/o1",
        Shape::Video,
    ),
    ("alibaba/wan-3.0", "alibaba/wan-3.0", Shape::Video),
    (
        "alibaba/wan-3.0-prime",
        "alibaba/wan-3.0-prime",
        Shape::Video,
    ),
    ("alibaba/wan-2.7", "fal-ai/wan/v2.7", Shape::Video),
    ("alibaba/wan-2.6", "wan/v2.6", Shape::Video),
    (
        "minimax/hailuo-2.3",
        "fal-ai/minimax/hailuo-2.3",
        Shape::Video,
    ),
    ("minimax/hailuo-3", "minimax/h3", Shape::Video),
    ("minimax/hailuo-3-max", "minimax/h3-max", Shape::Video),
    (
        "x-ai/grok-imagine-video",
        "xai/grok-imagine-video",
        Shape::Video,
    ),
    (
        "x-ai/grok-imagine-video-1.5",
        "xai/grok-imagine-video/v1.5",
        Shape::Video,
    ),
    (
        "heygen/avatar-iv",
        "fal-ai/heygen/avatar4/image-to-video",
        Shape::Single,
    ),
    (
        "google/gemini-3.1-flash-image",
        "fal-ai/nano-banana-2",
        Shape::Image,
    ),
    (
        "google/gemini-3-pro-image",
        "fal-ai/nano-banana-pro",
        Shape::Image,
    ),
    (
        "black-forest-labs/flux.2-pro",
        "fal-ai/flux-2-pro",
        Shape::Image,
    ),
    (
        "black-forest-labs/flux.2-max",
        "fal-ai/flux-2-max",
        Shape::Image,
    ),
    (
        "bytedance-seed/seedream-4.5",
        "fal-ai/bytedance/seedream/v4.5",
        Shape::Seedream,
    ),
    ("openai/gpt-image-2", "openai/gpt-image-2", Shape::Image),
    (
        "elevenlabs/eleven-v3",
        "fal-ai/elevenlabs/tts/eleven-v3",
        Shape::Single,
    ),
    (
        "elevenlabs/eleven-v4",
        "elevenlabs/tts/eleven-v4",
        Shape::Single,
    ),
    (
        "openai/whisper-large-v3-turbo",
        "fal-ai/whisper",
        Shape::Single,
    ),
    (
        "elevenlabs/scribe-v2",
        "fal-ai/elevenlabs/speech-to-text/scribe-v2",
        Shape::Single,
    ),
    (
        "google/lyria-3-clip-preview",
        "fal-ai/lyria3",
        Shape::Single,
    ),
    (
        "google/lyria-3-pro-preview",
        "fal-ai/lyria3/pro",
        Shape::Single,
    ),
];

fn shape_of(model: &CatalogModel) -> Shape {
    MODELS
        .iter()
        .find(|(id, _, _)| *id == model.id)
        .map_or(Shape::Single, |(_, _, shape)| *shape)
}

/// The endpoint for this input shape.
fn endpoint(base: &str, shape: Shape, request: &LabRequest) -> String {
    let pictures = request
        .references
        .iter()
        .any(|reference| reference.kind == ReferenceKind::Image);
    let frame = request.first_frame.is_some();
    let references = !request.references.is_empty();
    let suffix = match shape {
        Shape::Veo if frame && request.last_frame.is_some() => Some("first-last-frame-to-video"),
        Shape::Video | Shape::Veo if frame => Some("image-to-video"),
        Shape::Video | Shape::Veo if references => Some("reference-to-video"),
        Shape::Video => Some("text-to-video"),
        Shape::Image | Shape::Seedream if pictures => Some("edit"),
        Shape::Seedream => Some("text-to-image"),
        Shape::Single | Shape::Veo | Shape::Image => None,
    };
    match suffix {
        Some(suffix) => format!("{base}/{suffix}"),
        None => base.to_owned(),
    }
}

/// The input fal's endpoints read, from a Lab request.
fn input(model: &CatalogModel, shape: Shape, request: &LabRequest) -> Value {
    let mut body = json!({ "prompt": request.prompt });
    if let Some(ratio) = &request.aspect_ratio {
        body["aspect_ratio"] = Value::from(ratio.as_str());
    }
    let tier = request
        .tier
        .as_deref()
        .unwrap_or_else(|| model.default_tier());
    if !model.resolutions.is_empty() && tier != looptake_core::catalog::ANY_TIER {
        body["resolution"] = Value::from(tier);
    }
    if let Some(seconds) = request.seconds {
        body["duration"] = if shape == Shape::Veo {
            Value::from(format!("{seconds}s"))
        } else {
            Value::from(seconds.to_string())
        };
    }
    if matches!(model.kind, ModelKind::Video) {
        body["generate_audio"] = Value::Bool(model.audio && request.audio.unwrap_or(true));
    }
    if let Some(seed) = request.seed {
        body["seed"] = Value::from(seed);
    }
    if let Some(count) = request.count.filter(|count| *count > 1) {
        body["num_images"] = Value::from(count);
    }
    if let Some(url) = &request.first_frame {
        body["image_url"] = Value::from(url.as_str());
    }
    if let Some(url) = &request.last_frame {
        body["end_image_url"] = Value::from(url.as_str());
    }
    let pictures: Vec<&str> = request
        .references
        .iter()
        .filter(|reference| reference.kind == ReferenceKind::Image)
        .map(|reference| reference.url.as_str())
        .collect();
    if !pictures.is_empty() {
        body["image_urls"] = json!(pictures);
        body["reference_image_urls"] = json!(pictures);
        if model.kind == ModelKind::Avatar {
            body["image_url"] = Value::from(pictures[0]);
        }
    }
    if let Some(video) = request
        .references
        .iter()
        .find(|reference| reference.kind == ReferenceKind::Video)
    {
        body["video_url"] = Value::from(video.url.as_str());
    }
    if let Some(audio) = request
        .references
        .iter()
        .find(|reference| reference.kind == ReferenceKind::Audio)
    {
        body["audio_url"] = Value::from(audio.url.as_str());
    }
    if request.transparent {
        body["background"] = Value::from("transparent");
        body["output_format"] = Value::from("png");
    }
    body
}

/// A queued request: where its status, result and cancel live.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Queued {
    /// The endpoint, for the price.
    endpoint: String,
    status_url: String,
    response_url: String,
    #[serde(default)]
    cancel_url: Option<String>,
}

/// The fal adapter.
pub struct FalAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    queue_url: String,
    run_url: String,
    api_url: String,
    key: ApiKey,
    /// USD per billable unit, by endpoint, once read.
    prices: Mutex<BTreeMap<String, Option<f64>>>,
}

impl fmt::Debug for FalAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FalAdapter")
            .field("queue_url", &self.queue_url)
            .finish_non_exhaustive()
    }
}

impl FalAdapter {
    /// An adapter on `base_url`. On fal's own queue URL, calls that wait go to `fal.run`; on any
    /// other base (a proxy, a test server) every call goes to that base.
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        let base = base_url.trim_end_matches('/').to_owned();
        let (run_url, api_url) = if base == FAL_QUEUE_URL {
            (FAL_RUN_URL.to_owned(), FAL_API_URL.to_owned())
        } else {
            (base.clone(), base.clone())
        };
        Self {
            media: transport
                .clone()
                .with_max_response_bytes(crate::media::MAX_MEDIA_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            queue_url: base,
            run_url,
            api_url,
            key,
            prices: Mutex::new(BTreeMap::new()),
        }
    }

    fn authed(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder.header("authorization", format!("Key {}", self.key.expose()))
    }

    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
    ) -> ProviderResult<HttpResponse> {
        let transport = if method == reqwest::Method::GET {
            &self.transport
        } else {
            &self.media
        };
        transport
            .send(KIND.as_str(), |client| {
                let request = self.authed(client.request(method.clone(), url));
                match body {
                    Some(body) => request.json(body),
                    None => request,
                }
            })
            .await
            .map_err(refused)
    }

    async fn json(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
    ) -> ProviderResult<(Value, HttpResponse)> {
        let response = self.send(method, url, body).await?;
        let value: Value = response.json(KIND.as_str())?;
        Ok((value, response))
    }

    /// Run `endpoint` and wait for its result.
    async fn run(&self, endpoint: &str, body: &Value) -> ProviderResult<(Value, Option<f64>)> {
        let url = format!("{}/{endpoint}", self.run_url);
        let (value, response) = self.json(reqwest::Method::POST, &url, Some(body)).await?;
        let cost = self.cost(endpoint, &response).await;
        Ok((value, cost))
    }

    /// The charge for a finished request: billable units times the endpoint's unit price.
    async fn cost(&self, endpoint: &str, response: &HttpResponse) -> Option<f64> {
        let units: f64 = response
            .header("x-fal-billable-units")?
            .trim()
            .parse()
            .ok()?;
        let price = self.unit_price(endpoint).await?;
        Some(units * price)
    }

    async fn unit_price(&self, endpoint: &str) -> Option<f64> {
        if let Some(known) = self
            .prices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(endpoint)
        {
            return *known;
        }
        let url = format!(
            "{}/models/pricing?endpoint_id={}",
            self.api_url,
            url::form_urlencoded::byte_serialize(endpoint.as_bytes()).collect::<String>()
        );
        let price = match self.json(reqwest::Method::GET, &url, None).await {
            Ok((value, _)) => value
                .get("prices")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|entry| {
                    entry
                        .get("currency")
                        .and_then(Value::as_str)
                        .is_none_or(|c| c == "USD")
                })
                .and_then(|entry| entry.get("unit_price").and_then(Value::as_f64)),
            Err(error) => {
                tracing::warn!(%error, endpoint, "fal's price for an endpoint could not be read");
                return None;
            }
        };
        self.prices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(endpoint.to_owned(), price);
        price
    }

    fn queued(job: &str) -> ProviderResult<Queued> {
        serde_json::from_str(job).map_err(|_| malformed("a stored fal request does not parse"))
    }

    async fn result(&self, queued: &Queued) -> ProviderResult<(Value, Option<f64>)> {
        let (value, response) = self
            .json(reqwest::Method::GET, &queued.response_url, None)
            .await?;
        let cost = self.cost(&queued.endpoint, &response).await;
        Ok((value, cost))
    }

    async fn file(&self, url: &str) -> ProviderResult<Bytes> {
        // Results live on fal's public CDN; the key is not sent there.
        let url = url.to_owned();
        Ok(self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?
            .body)
    }
}

fn malformed(detail: impl Into<String>) -> ProviderError {
    ProviderError::Malformed {
        provider: KIND.as_str(),
        detail: detail.into(),
    }
}

/// fal answers a refused input with `422` and `detail[].type`. A content rule is a refusal the
/// customer can act on; any other 422 is the input's fault, which fails everywhere.
fn refused(error: ProviderError) -> ProviderError {
    match error {
        ProviderError::Rejected {
            status: 422,
            ref message,
            ..
        } if message.contains("content_policy") || refusal_reason(message).is_some() => {
            ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: refusal_reason(message)
                    .unwrap_or("the model refused this input under its content rules")
                    .to_owned(),
            }
        }
        other => other,
    }
}

/// Every file URL in a result, in order: videos, images or audio.
fn files(value: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for key in ["video", "image", "audio", "audio_file"] {
        if let Some(url) = value
            .get(key)
            .and_then(|file| file.get("url"))
            .and_then(Value::as_str)
        {
            found.push(url.to_owned());
        }
    }
    for key in ["videos", "images"] {
        for file in value
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(url) = file.get("url").and_then(Value::as_str) {
                found.push(url.to_owned());
            }
        }
    }
    if let Some(url) = value.get("audio_url").and_then(Value::as_str) {
        found.push(url.to_owned());
    }
    found
}

#[async_trait]
impl Adapter for FalAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        MODELS
            .iter()
            .find(|(id, _, _)| *id == model.id)
            .map(|(_, base, _)| (*base).to_owned())
    }

    /// The pricing API with one known endpoint: it checks the key and costs nothing.
    async fn check(&self) -> ProviderResult<()> {
        let url = format!(
            "{}/models/pricing?endpoint_id=fal-ai%2Fflux%2Fschnell",
            self.api_url
        );
        self.send(reqwest::Method::GET, &url, None)
            .await
            .map(|_| ())
    }

    async fn live_models(&self) -> ProviderResult<LiveModels> {
        Ok(LiveModels::default())
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let shape = shape_of(target.model);
        let endpoint = endpoint(target.upstream, shape, request);
        let (value, cost) = self
            .run(&endpoint, &input(target.model, shape, request))
            .await?;
        let urls = files(&value);
        if urls.is_empty() {
            return Err(ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: "the model returned no image for this prompt".to_owned(),
            });
        }
        let mut images = Vec::with_capacity(urls.len());
        for url in urls {
            images.push(LabImage {
                bytes: self.file(&url).await?,
                media_type: None,
            });
        }
        Ok(LabImages {
            images,
            cost_usd: cost,
            team_owned: false,
        })
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        let shape = shape_of(target.model);
        let endpoint = endpoint(target.upstream, shape, request);
        let url = format!("{}/{endpoint}", self.queue_url);
        let (value, _) = self
            .json(
                reqwest::Method::POST,
                &url,
                Some(&input(target.model, shape, request)),
            )
            .await?;
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let queued = Queued {
            endpoint,
            status_url: text("status_url")
                .ok_or_else(|| malformed("the request was queued without a status URL"))?,
            response_url: text("response_url")
                .ok_or_else(|| malformed("the request was queued without a result URL"))?,
            cancel_url: text("cancel_url"),
        };
        serde_json::to_string(&queued).map_err(|error| malformed(error.to_string()))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let queued = Self::queued(job)?;
        let (status, _) = self
            .json(reqwest::Method::GET, &queued.status_url, None)
            .await?;
        let running = |status| LabJobState {
            status,
            outputs: 0,
            cost_usd: None,
            error: None,
            team_owned: false,
        };
        match status
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "IN_QUEUE" => Ok(running(LabJobStatus::Queued)),
            "IN_PROGRESS" => Ok(running(LabJobStatus::Running)),
            "COMPLETED" => match self.result(&queued).await {
                Ok((value, cost)) => {
                    let outputs = files(&value).len();
                    if outputs == 0 {
                        return Err(malformed("a finished request listed no files"));
                    }
                    Ok(LabJobState {
                        status: LabJobStatus::Succeeded,
                        outputs,
                        cost_usd: cost,
                        error: None,
                        team_owned: false,
                    })
                }
                // A failed request answers its result with the reason.
                Err(ProviderError::ContentRefused { reason, .. }) => Ok(LabJobState {
                    status: LabJobStatus::Failed,
                    outputs: 0,
                    cost_usd: None,
                    error: Some(reason),
                    team_owned: false,
                }),
                Err(ProviderError::Rejected { message, .. }) => Ok(LabJobState {
                    status: LabJobStatus::Failed,
                    outputs: 0,
                    cost_usd: None,
                    error: Some(refusal_reason(&message).map_or(message, str::to_owned)),
                    team_owned: false,
                }),
                Err(other) => Err(other),
            },
            other => Err(malformed(format!("unknown request status `{other}`"))),
        }
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let queued = Self::queued(job)?;
        let (value, _) = self.result(&queued).await?;
        let url = files(&value)
            .into_iter()
            .nth(index)
            .ok_or_else(|| ProviderError::NotFound {
                provider: KIND.as_str(),
                resource: format!("output {index}"),
            })?;
        self.file(&url).await
    }

    async fn cancel_video(&self, job: &str) -> ProviderResult<()> {
        let queued = Self::queued(job)?;
        if let Some(url) = &queued.cancel_url {
            self.send(reqwest::Method::PUT, url, None).await?;
        }
        Ok(())
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() || call.sample.is_some() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices or a cloned voice",
            });
        }
        let mut body = json!({ "text": call.text, "timestamps": call.words });
        if let Some(voice) = &call.voice {
            body["voice"] = Value::from(voice.as_str());
        }
        let (value, cost) = self.run(target.upstream, &body).await?;
        let url = files(&value)
            .into_iter()
            .next()
            .ok_or_else(|| malformed("the speech result has no audio"))?;
        let words = value.get("timestamps").map_or_else(Vec::new, |timings| {
            crate::lab_audio::parse_words(&json!({ "words": timings }), None)
        });
        Ok(LabAudio {
            bytes: self.file(&url).await?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: cost,
            words,
            team_owned: false,
        })
    }

    async fn transcribe(
        &self,
        target: Target<'_>,
        call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        use base64::Engine as _;
        let mime = if call.format == "wav" {
            "audio/wav"
        } else {
            "audio/mpeg"
        };
        let data = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&call.audio)
        );
        let mut body = json!({
            "audio_url": data,
            "chunk_level": if call.words { "word" } else { "segment" },
            "timestamps_granularity": if call.words { "word" } else { "segment" },
        });
        if let Some(language) = &call.language {
            body["language"] = Value::from(language.split(['-', '_']).next().unwrap_or(language));
        }
        let (value, cost) = self.run(target.upstream, &body).await?;
        transcript(&value, cost)
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        let mut body = json!({ "prompt": call.prompt });
        if let Some(seed) = call.seed {
            body["seed"] = Value::from(seed);
        }
        let (value, cost) = self.run(target.upstream, &body).await?;
        let url = files(&value)
            .into_iter()
            .next()
            .ok_or_else(|| malformed("the music result has no audio"))?;
        Ok(LabAudio {
            bytes: self.file(&url).await?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: cost,
            words: Vec::new(),
            team_owned: false,
        })
    }
}

/// A whisper (`chunks[].timestamp`) or Scribe (`words[]`) result as a timed transcript.
fn transcript(value: &Value, cost: Option<f64>) -> ProviderResult<LabTranscript> {
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let ms = |seconds: Option<&Value>| {
        seconds
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(|s| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a non-negative finite count of seconds, clamped"
                )]
                let ms = (s * 1_000.0).round().min(f64::from(u32::MAX)) as u32;
                ms
            })
    };
    let mut segments: Vec<TranscriptSegment> = value
        .get("chunks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|chunk| {
            let stamp = chunk.get("timestamp")?.as_array()?;
            let start_ms = ms(stamp.first())?;
            let end_ms = ms(stamp.get(1))?;
            let text = chunk.get("text")?.as_str()?.trim().to_owned();
            (end_ms > start_ms && !text.is_empty()).then_some(TranscriptSegment {
                start_ms,
                end_ms,
                text,
            })
        })
        .collect();
    let words = crate::lab_audio::parse_words(value, None);
    if segments.is_empty() && !words.is_empty() {
        segments = crate::lab_audio::segments_from_words(&words);
    }
    if segments.is_empty() {
        return Err(ProviderError::ContentRefused {
            provider: KIND.as_str(),
            reason: "no speech was heard in the source".to_owned(),
        });
    }
    Ok(LabTranscript {
        duration_ms: segments.last().map(|segment| segment.end_ms),
        language: value
            .get("language_code")
            .or_else(|| value.get("language"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        text,
        segments,
        words,
        cost_usd: cost,
        team_owned: false,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::lab::{FAKE_MP4, FAKE_PNG, LabReference};

    fn adapter(server: &MockServer) -> FalAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(4));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        FalAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("fal-test").expect("key"),
        )
    }

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("listed")
    }

    fn target<'a>(model: &'a CatalogModel, adapter: &FalAdapter) -> (Target<'a>, String) {
        let upstream = adapter.upstream(model).expect("served");
        (
            Target {
                model,
                upstream: "",
                template: None,
            },
            upstream,
        )
    }

    async fn price(server: &MockServer, endpoint: &str, unit_price: f64) {
        Mock::given(method("GET"))
            .and(path("/models/pricing"))
            .and(query_param("endpoint_id", endpoint))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "prices": [{ "endpoint_id": endpoint, "unit_price": unit_price, "unit": "second", "currency": "USD" }]
            })))
            .mount(server)
            .await;
    }

    #[test]
    fn the_input_shape_picks_the_endpoint() {
        let mut request = LabRequest::default();
        assert_eq!(
            endpoint("bytedance/seedance-2.0", Shape::Video, &request),
            "bytedance/seedance-2.0/text-to-video"
        );
        request.first_frame = Some("https://cdn/a.png".to_owned());
        assert_eq!(
            endpoint("fal-ai/veo3.1", Shape::Veo, &request),
            "fal-ai/veo3.1/image-to-video"
        );
        request.last_frame = Some("https://cdn/b.png".to_owned());
        assert_eq!(
            endpoint("fal-ai/veo3.1", Shape::Veo, &request),
            "fal-ai/veo3.1/first-last-frame-to-video"
        );
        let edit = LabRequest {
            references: vec![LabReference::image("https://cdn/a.png")],
            ..LabRequest::default()
        };
        assert_eq!(
            endpoint("fal-ai/nano-banana-2", Shape::Image, &edit),
            "fal-ai/nano-banana-2/edit"
        );
        assert_eq!(
            endpoint("fal-ai/nano-banana-2", Shape::Image, &LabRequest::default()),
            "fal-ai/nano-banana-2"
        );
        let veo = model("google/veo-3.1");
        let body = input(
            veo,
            Shape::Veo,
            &LabRequest {
                seconds: Some(8),
                ..LabRequest::default()
            },
        );
        assert_eq!(body["duration"], "8s");
    }

    #[tokio::test]
    async fn a_video_is_queued_polled_fetched_and_priced_from_billable_units() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/fal-ai/kling-video/v3/standard/text-to-video"))
            .and(header("authorization", "Key fal-test"))
            .and(body_partial_json(
                json!({ "prompt": "a fox", "duration": "5" }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "request_id": "req-1",
                "status_url": format!("{base}/fal-ai/kling-video/requests/req-1/status"),
                "response_url": format!("{base}/fal-ai/kling-video/requests/req-1"),
                "cancel_url": format!("{base}/fal-ai/kling-video/requests/req-1/cancel"),
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/fal-ai/kling-video/requests/req-1/status"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "status": "COMPLETED" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/fal-ai/kling-video/requests/req-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-fal-billable-units", "5")
                    .set_body_json(json!({ "video": { "url": format!("{base}/files/clip.mp4") } })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/files/clip.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/fal-ai/kling-video/requests/req-1/cancel"))
            .respond_with(ResponseTemplate::new(202))
            .mount(&server)
            .await;
        price(
            &server,
            "fal-ai/kling-video/v3/standard/text-to-video",
            0.084,
        )
        .await;

        let fal = adapter(&server);
        let kling = model("kwaivgi/kling-v3.0-std");
        let (mut target, upstream) = target(kling, &fal);
        target.upstream = &upstream;
        let request = LabRequest {
            model: kling.id.clone(),
            prompt: "a fox".to_owned(),
            seconds: Some(5),
            ..LabRequest::default()
        };
        let job = fal.submit_video(target, &request).await.expect("queued");
        let state = fal.poll_video(&job).await.expect("polled");
        assert_eq!(state.status, LabJobStatus::Succeeded);
        assert_eq!(state.outputs, 1);
        assert!((state.cost_usd.expect("a receipt") - 0.42).abs() < 1e-9);
        assert_eq!(
            &fal.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
        fal.cancel_video(&job).await.expect("cancelled");
    }

    #[tokio::test]
    async fn a_waiting_request_polls_as_running_and_a_refusal_fails_the_job() {
        let server = MockServer::start().await;
        let base = server.uri();
        let queued = serde_json::to_string(&Queued {
            endpoint: "fal-ai/veo3.1".to_owned(),
            status_url: format!("{base}/req/status"),
            response_url: format!("{base}/req"),
            cancel_url: None,
        })
        .expect("json");
        Mock::given(method("GET"))
            .and(path("/req/status"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "status": "IN_PROGRESS" })),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let fal = adapter(&server);
        assert_eq!(
            fal.poll_video(&queued).await.expect("polled").status,
            LabJobStatus::Running
        );

        Mock::given(method("GET"))
            .and(path("/req/status"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "status": "COMPLETED" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/req"))
            .respond_with(ResponseTemplate::new(422).set_body_json(json!({
                "detail": [{ "type": "content_policy_violation", "msg": "The input may contain real person." }]
            })))
            .mount(&server)
            .await;
        let failed = fal.poll_video(&queued).await.expect("a terminal state");
        assert_eq!(failed.status, LabJobStatus::Failed);
        assert!(
            failed
                .error
                .as_deref()
                .is_some_and(|reason| reason.contains("real person")),
            "{failed:?}"
        );
    }

    #[tokio::test]
    async fn an_image_waits_for_its_result_and_a_bad_key_falls_over() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/fal-ai/nano-banana-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "images": [{ "url": format!("{base}/files/a.png") }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/files/a.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_PNG.to_vec()))
            .mount(&server)
            .await;
        let fal = adapter(&server);
        let banana = model("google/gemini-3.1-flash-image");
        let (mut target, upstream) = target(banana, &fal);
        target.upstream = &upstream;
        let images = fal
            .images(
                target,
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("an image");
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        assert_eq!(images.cost_usd, None, "no billable units, no receipt");

        let refused_key = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&refused_key)
            .await;
        let error = adapter(&refused_key)
            .images(target, &LabRequest::default())
            .await
            .expect_err("refused");
        assert!(super::super::fails_over(&error));
    }

    #[test]
    fn a_whisper_result_becomes_timed_segments() {
        let parsed = transcript(
            &json!({ "text": "Hi there. Bye.", "chunks": [
                { "timestamp": [0.0, 1.2], "text": "Hi there." },
                { "timestamp": [1.5, 2.0], "text": "Bye." }
            ] }),
            Some(0.001),
        )
        .expect("segments");
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[1].start_ms, 1_500);
        assert!(transcript(&json!({ "text": "" }), None).is_err());
    }
}
