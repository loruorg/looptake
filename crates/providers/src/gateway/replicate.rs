//! Replicate: predictions on public models.
//!
//! `POST /models/{owner}/{name}/predictions` with the model's `input`; `GET /predictions/{id}`
//! says `starting`, `processing`, `succeeded`, `failed`, `canceled` or `aborted`; the output is
//! a file URL or a list of them, live for an hour. `POST /predictions/{id}/cancel` stops one.
//! Images and audio ask the API to wait (`Prefer: wait`). Replicate reports no money, so the
//! charge is the route's list price for what was made.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::CatalogModel;
use serde_json::{Value, json};

use super::adapter::{Adapter, Target};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{
    LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind, refusal_reason,
};
use crate::lab_audio::{LabAudio, MusicCall, SpeechCall};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::Replicate;

/// How long a still or a track may take before the call gives up.
const WAIT_DEADLINE: Duration = Duration::from_mins(5);

/// Catalog ids and Replicate's models.
const MODELS: [(&str, &str); 24] = [
    ("bytedance/seedance-2.0", "bytedance/seedance-2.0"),
    ("bytedance/seedance-2.0-fast", "bytedance/seedance-2.0-fast"),
    ("bytedance/seedance-2.0-mini", "bytedance/seedance-2.0-mini"),
    ("bytedance/seedance-2.5", "bytedance/seedance-2.5"),
    ("google/veo-3.1", "google/veo-3.1"),
    ("google/veo-3.1-fast", "google/veo-3.1-fast"),
    ("kwaivgi/kling-v3.0-std", "kwaivgi/kling-v3-video"),
    ("kwaivgi/kling-v3.0-pro", "kwaivgi/kling-v3-video"),
    ("kwaivgi/kling-video-o1", "kwaivgi/kling-o1"),
    ("alibaba/wan-2.7", "wan-video/wan-2.7-t2v"),
    ("alibaba/wan-2.6", "wan-video/wan-2.6-t2v"),
    ("minimax/hailuo-2.3", "minimax/hailuo-2.3"),
    ("x-ai/grok-imagine-video", "xai/grok-imagine-video"),
    ("runway/gen-4.5", "runwayml/gen-4.5"),
    ("heygen/avatar-iv", "heygen/avatar-iv"),
    ("google/gemini-3.1-flash-image", "google/nano-banana-2"),
    ("google/gemini-3-pro-image", "google/nano-banana-pro"),
    (
        "black-forest-labs/flux.2-pro",
        "black-forest-labs/flux-2-pro",
    ),
    (
        "black-forest-labs/flux.2-max",
        "black-forest-labs/flux-2-max",
    ),
    ("bytedance-seed/seedream-4.5", "bytedance/seedream-4.5"),
    ("openai/gpt-image-2", "openai/gpt-image-2"),
    ("elevenlabs/eleven-v3", "elevenlabs/v3"),
    ("google/lyria-3-clip-preview", "google/lyria-3"),
    ("google/lyria-3-pro-preview", "google/lyria-3-pro"),
];

/// The Replicate adapter.
pub struct ReplicateAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: ApiKey,
}

impl fmt::Debug for ReplicateAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplicateAdapter")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

fn malformed(detail: impl Into<String>) -> ProviderError {
    ProviderError::Malformed {
        provider: KIND.as_str(),
        detail: detail.into(),
    }
}

/// The model for this input shape: Wan has one model for text and one for a first frame.
fn model_for(upstream: &str, request: &LabRequest) -> String {
    match upstream.strip_suffix("-t2v") {
        Some(base) if request.first_frame.is_some() => format!("{base}-i2v"),
        _ => upstream.to_owned(),
    }
}

/// The input Replicate's video and image models read.
fn input(model: &CatalogModel, request: &LabRequest) -> Value {
    let mut body = json!({ "prompt": request.prompt });
    if let Some(seconds) = request.seconds {
        body["duration"] = Value::from(seconds);
    }
    if let Some(ratio) = &request.aspect_ratio {
        body["aspect_ratio"] = Value::from(ratio.as_str());
    }
    let tier = request
        .tier
        .as_deref()
        .unwrap_or_else(|| model.default_tier());
    if !model.resolutions.is_empty() {
        body["resolution"] = Value::from(tier);
    }
    if model.id.starts_with("kwaivgi/kling-v3.0") {
        body["mode"] = Value::from(if model.id.ends_with("-pro") {
            "pro"
        } else {
            "standard"
        });
    }
    if let Some(seed) = request.seed {
        body["seed"] = Value::from(seed);
    }
    if let Some(url) = &request.first_frame {
        body["image"] = Value::from(url.as_str());
    }
    if let Some(url) = &request.last_frame {
        body["last_frame_image"] = Value::from(url.as_str());
    }
    let pictures: Vec<&str> = request
        .references
        .iter()
        .filter(|reference| reference.kind == ReferenceKind::Image)
        .map(|reference| reference.url.as_str())
        .collect();
    if !pictures.is_empty() {
        body["image_input"] = json!(pictures);
        body["reference_images"] = json!(pictures);
    }
    if let Some(count) = request.count.filter(|count| *count > 1) {
        body["num_outputs"] = Value::from(count);
    }
    body
}

/// Every file URL a prediction's output holds.
fn outputs(value: &Value) -> Vec<String> {
    match value.get("output") {
        Some(Value::String(url)) => vec![url.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        Some(Value::Object(map)) => map
            .values()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .filter(|url| url.starts_with("http"))
            .collect(),
        _ => Vec::new(),
    }
}

impl ReplicateAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        Self {
            media: transport
                .clone()
                .with_max_response_bytes(crate::media::MAX_MEDIA_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
        }
    }

    async fn predict(&self, model: &str, input: &Value, wait: bool) -> ProviderResult<Value> {
        let url = format!("{}/models/{model}/predictions", self.base_url);
        let body = json!({ "input": input });
        self.media
            .send_json(KIND.as_str(), |client| {
                let request = client.post(&url).bearer_auth(self.key.expose()).json(&body);
                if wait {
                    request.header("prefer", "wait=60")
                } else {
                    request
                }
            })
            .await
    }

    async fn prediction(&self, id: &str) -> ProviderResult<Value> {
        let url = format!("{}/predictions/{id}", self.base_url);
        self.transport
            .send_json(KIND.as_str(), |client| {
                client.get(&url).bearer_auth(self.key.expose())
            })
            .await
    }

    async fn file(&self, url: &str) -> ProviderResult<Bytes> {
        let url = url.to_owned();
        Ok(self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?
            .body)
    }

    /// Run a prediction to its end: the API waits up to a minute, then this polls.
    async fn finished(&self, model: &str, input: &Value) -> ProviderResult<Vec<String>> {
        let mut value = self.predict(model, input, true).await?;
        let started = tokio::time::Instant::now();
        loop {
            match value
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
            {
                "succeeded" => return Ok(outputs(&value)),
                "failed" | "canceled" | "aborted" => {
                    let message = value
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("the prediction failed")
                        .to_owned();
                    return Err(ProviderError::ContentRefused {
                        provider: KIND.as_str(),
                        reason: refusal_reason(&message).map_or(message, str::to_owned),
                    });
                }
                _ => {}
            }
            if started.elapsed() > WAIT_DEADLINE {
                return Err(ProviderError::Timeout {
                    provider: KIND.as_str(),
                    timeout: WAIT_DEADLINE,
                });
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| malformed("a prediction has no id"))?
                .to_owned();
            value = self.prediction(&id).await?;
        }
    }
}

#[async_trait]
impl Adapter for ReplicateAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        MODELS
            .iter()
            .find(|(id, _)| *id == model.id)
            .map(|(_, upstream)| (*upstream).to_owned())
    }

    async fn check(&self) -> ProviderResult<()> {
        let url = format!("{}/account", self.base_url);
        self.transport
            .send(KIND.as_str(), |client| {
                client.get(&url).bearer_auth(self.key.expose())
            })
            .await
            .map(|_| ())
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let urls = self
            .finished(
                &model_for(target.upstream, request),
                &input(target.model, request),
            )
            .await?;
        let mut images = Vec::with_capacity(urls.len());
        for url in &urls {
            images.push(LabImage {
                bytes: self.file(url).await?,
                media_type: None,
            });
        }
        if images.is_empty() {
            return Err(ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: "the model returned no image for this prompt".to_owned(),
            });
        }
        let tier = request
            .tier
            .as_deref()
            .unwrap_or_else(|| target.model.default_tier());
        let count = u32::try_from(images.len()).unwrap_or(u32::MAX);
        Ok(LabImages {
            images,
            cost_usd: Some(target.model.rate(tier, false) * f64::from(count)),
            team_owned: false,
        })
    }

    /// The job is `<prediction id>|<list price>`: Replicate reports no cost.
    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        let value = self
            .predict(
                &model_for(target.upstream, request),
                &input(target.model, request),
                false,
            )
            .await?;
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| malformed("the prediction was accepted without an id"))?;
        let tier = request
            .tier
            .as_deref()
            .unwrap_or_else(|| target.model.default_tier());
        let audio = target.model.audio && request.audio.unwrap_or(true);
        let seconds = request
            .seconds
            .or_else(|| target.model.durations.first().copied())
            .unwrap_or(5);
        Ok(format!(
            "{id}|{}",
            target.model.rate(tier, audio) * f64::from(seconds)
        ))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let (id, price) = job.split_once('|').unwrap_or((job, ""));
        let value = self.prediction(id).await?;
        let state = |status, outputs, cost_usd, error| LabJobState {
            status,
            outputs,
            cost_usd,
            error,
            team_owned: false,
        };
        let status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(match status {
            "starting" => state(LabJobStatus::Queued, 0, None, None),
            "processing" => state(LabJobStatus::Running, 0, None, None),
            "succeeded" => {
                let count = outputs(&value).len();
                if count == 0 {
                    return Err(malformed("a finished prediction has no output"));
                }
                state(LabJobStatus::Succeeded, count, price.parse().ok(), None)
            }
            "failed" | "canceled" | "aborted" => {
                let message = value
                    .get("error")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("the prediction was {status}"), str::to_owned);
                state(
                    LabJobStatus::Failed,
                    0,
                    None,
                    Some(refusal_reason(&message).map_or(message, str::to_owned)),
                )
            }
            other => return Err(malformed(format!("unknown prediction status `{other}`"))),
        })
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let (id, _) = job.split_once('|').unwrap_or((job, ""));
        let value = self.prediction(id).await?;
        let url =
            outputs(&value)
                .into_iter()
                .nth(index)
                .ok_or_else(|| ProviderError::NotFound {
                    provider: KIND.as_str(),
                    resource: format!("output {index}"),
                })?;
        self.file(&url).await
    }

    async fn cancel_video(&self, job: &str) -> ProviderResult<()> {
        let (id, _) = job.split_once('|').unwrap_or((job, ""));
        let url = format!("{}/predictions/{id}/cancel", self.base_url);
        self.transport
            .send(KIND.as_str(), |client| {
                client.post(&url).bearer_auth(self.key.expose())
            })
            .await
            .map(|_| ())
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() || call.sample.is_some() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices or a cloned voice",
            });
        }
        let mut body = json!({ "prompt": call.text, "text": call.text });
        if let Some(voice) = &call.voice {
            body["voice"] = Value::from(voice.as_str());
        }
        let url = self
            .finished(target.upstream, &body)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| malformed("the speech prediction has no audio"))?;
        let characters = u32::try_from(call.text.chars().count()).unwrap_or(u32::MAX);
        Ok(LabAudio {
            bytes: self.file(&url).await?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: Some(target.model.rate("*", false) * f64::from(characters) / 1_000.0),
            words: Vec::new(),
            team_owned: false,
        })
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        let url = self
            .finished(target.upstream, &json!({ "prompt": call.prompt }))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| malformed("the music prediction has no audio"))?;
        Ok(LabAudio {
            bytes: self.file(&url).await?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: Some(target.model.rate("*", false)),
            words: Vec::new(),
            team_owned: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::lab::{FAKE_MP4, FAKE_PNG};

    fn adapter(server: &MockServer) -> ReplicateAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(10));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        ReplicateAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("r8-test").expect("key"),
        )
    }

    #[test]
    fn a_first_frame_picks_wans_image_model() {
        let frame = LabRequest {
            first_frame: Some("https://cdn/a.png".to_owned()),
            ..LabRequest::default()
        };
        assert_eq!(
            model_for("wan-video/wan-2.7-t2v", &frame),
            "wan-video/wan-2.7-i2v"
        );
        assert_eq!(
            model_for("wan-video/wan-2.7-t2v", &LabRequest::default()),
            "wan-video/wan-2.7-t2v"
        );
    }

    #[tokio::test]
    async fn a_video_prediction_is_polled_fetched_and_priced_at_list() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/models/kwaivgi/kling-v3-video/predictions"))
            .and(header("authorization", "Bearer r8-test"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["input"]["mode"], "standard");
                ResponseTemplate::new(201)
                    .set_body_json(json!({ "id": "p1", "status": "starting" }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/predictions/p1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "p1", "status": "succeeded", "output": format!("{base}/out.mp4")
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/out.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/predictions/p1/cancel"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        let replicate = adapter(&server);
        let kling = Catalog::get()
            .model("kwaivgi/kling-v3.0-std")
            .expect("listed");
        let upstream = replicate.upstream(kling).expect("served");
        let job = replicate
            .submit_video(
                Target {
                    model: kling,
                    upstream: &upstream,
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    seconds: Some(5),
                    audio: Some(false),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("submitted");
        let state = replicate.poll_video(&job).await.expect("polled");
        assert_eq!(state.status, LabJobStatus::Succeeded);
        assert!((state.cost_usd.expect("list price") - 5.0 * 0.084).abs() < 1e-9);
        assert_eq!(
            &replicate.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
        replicate.cancel_video(&job).await.expect("cancelled");
    }

    #[tokio::test]
    async fn an_image_waits_and_a_failed_prediction_is_a_refusal() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/models/google/nano-banana-2/predictions"))
            .and(header("prefer", "wait=60"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "id": "p2", "status": "succeeded", "output": [format!("{base}/a.png")]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/a.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_PNG.to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/models/openai/gpt-image-2/predictions"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "id": "p3", "status": "failed", "error": "flagged as sensitive"
            })))
            .mount(&server)
            .await;
        let replicate = adapter(&server);
        let banana = Catalog::get()
            .model("google/gemini-3.1-flash-image")
            .expect("listed");
        let images = replicate
            .images(
                Target {
                    model: banana,
                    upstream: "google/nano-banana-2",
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("an image");
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        let gpt = Catalog::get().model("openai/gpt-image-2").expect("listed");
        let error = replicate
            .images(
                Target {
                    model: gpt,
                    upstream: "openai/gpt-image-2",
                    template: None,
                },
                &LabRequest::default(),
            )
            .await
            .expect_err("failed");
        assert!(matches!(error, ProviderError::ContentRefused { .. }));
    }
}
