//! The Google Gemini API: Nano Banana images, Veo video, Lyria music, Gemini speech and chat.
//!
//! Images, speech and music answer `POST /models/{model}:generateContent` with the media inline,
//! base64. Pictures go inline too: the API does not read an http URL. Veo is a long-running
//! operation: `:predictLongRunning`, then `GET /{operation}` until `done`, then the video file
//! with our key. Chat goes through the API's OpenAI-compatible endpoint. The API reports tokens,
//! not money, so the charge is the route's list price for what was made.

use std::fmt;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::{CatalogModel, ModelKind};
use serde_json::{Value, json};

use super::adapter::{Adapter, Target};
use super::openai_compatible::OpenAiClient;
use crate::chat::ChatBackend;
use crate::completions::{CompletionsChat, Dialect};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind};
use crate::lab_audio::{LabAudio, MusicCall, PCM_RATE, SpeechCall};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::Gemini;

/// Veo by catalog id.
const VIDEO: [(&str, &str); 3] = [
    ("google/veo-3.1", "veo-3.1-generate-001"),
    ("google/veo-3.1-fast", "veo-3.1-fast-generate-001"),
    ("google/veo-3.1-lite", "veo-3.1-lite-generate-001"),
];

/// The Gemini API adapter.
pub struct GeminiAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: ApiKey,
    chat: CompletionsChat<OpenAiClient>,
}

impl fmt::Debug for GeminiAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeminiAdapter")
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

/// Every inline file of the first candidate: its type and bytes.
fn inline(value: &Value) -> ProviderResult<Vec<(String, Vec<u8>)>> {
    if value.pointer("/promptFeedback/blockReason").is_some()
        || value
            .pointer("/candidates/0/finishReason")
            .and_then(Value::as_str)
            == Some("SAFETY")
    {
        return Err(ProviderError::ContentRefused {
            provider: KIND.as_str(),
            reason: "the model declined this prompt under its safety rules".to_owned(),
        });
    }
    let mut found = Vec::new();
    for part in value
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(data) = part.get("inlineData").or_else(|| part.get("inline_data")) else {
            continue;
        };
        let mime = data
            .get("mimeType")
            .or_else(|| data.get("mime_type"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let encoded = data.get("data").and_then(Value::as_str).unwrap_or_default();
        let bytes = STANDARD
            .decode(encoded.trim())
            .map_err(|error| malformed(format!("a file was not base64: {error}")))?;
        found.push((mime, bytes));
    }
    Ok(found)
}

/// The sample rate of raw PCM (`audio/L16;codec=pcm;rate=24000`), or `None` for a container.
fn pcm_rate(mime: &str) -> Option<u32> {
    let lower = mime.to_ascii_lowercase();
    (lower.contains("l16") || lower.contains("pcm")).then(|| {
        lower
            .split(';')
            .filter_map(|part| part.trim().strip_prefix("rate="))
            .find_map(|rate| rate.parse().ok())
            .unwrap_or(PCM_RATE)
    })
}

impl GeminiAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        let base = base_url.trim_end_matches('/').to_owned();
        Self {
            chat: CompletionsChat::new(
                OpenAiClient::new(
                    transport.clone(),
                    &format!("{base}/openai"),
                    Some(key.clone()),
                ),
                Dialect::Plain,
            ),
            media: transport
                .clone()
                .with_max_response_bytes(crate::media::MAX_MEDIA_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            base_url: base,
            key,
        }
    }

    async fn post(&self, path: &str, body: &Value) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.media
            .send_json(KIND.as_str(), |client| {
                client
                    .post(&url)
                    .header("x-goog-api-key", self.key.expose())
                    .json(body)
            })
            .await
    }

    async fn get(&self, path: &str) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.transport
            .send_json(KIND.as_str(), |client| {
                client.get(&url).header("x-goog-api-key", self.key.expose())
            })
            .await
    }

    /// A picture we were given, inline: the API does not read URLs. https only.
    async fn picture(&self, url: &str) -> ProviderResult<Value> {
        if !url.starts_with("https://") {
            return Err(ProviderError::Config(
                "a picture for Gemini must be an https URL",
            ));
        }
        let url = url.to_owned();
        let response = self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?;
        let mime = response
            .header("content-type")
            .filter(|mime| mime.starts_with("image/"))
            .unwrap_or("image/png")
            .to_owned();
        Ok(json!({ "inlineData": { "mimeType": mime, "data": STANDARD.encode(&response.body) } }))
    }

    async fn generate(&self, model: &str, body: &Value) -> ProviderResult<Vec<(String, Vec<u8>)>> {
        let value = self
            .post(&format!("/models/{model}:generateContent"), body)
            .await?;
        inline(&value)
    }
}

#[async_trait]
impl Adapter for GeminiAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        if let Some((_, veo)) = VIDEO.iter().find(|(id, _)| *id == model.id) {
            return Some((*veo).to_owned());
        }
        let bare = model.id.strip_prefix("google/")?;
        matches!(
            model.kind,
            ModelKind::Image | ModelKind::Speech | ModelKind::Music
        )
        .then(|| bare.to_owned())
    }

    fn chat_upstream(&self, model: &str) -> Option<String> {
        model
            .strip_prefix("google/")
            .filter(|bare| bare.starts_with("gemini"))
            .map(str::to_owned)
    }

    async fn check(&self) -> ProviderResult<()> {
        self.get("/models?pageSize=1").await.map(|_| ())
    }

    fn chat(&self) -> Option<&dyn ChatBackend> {
        Some(&self.chat)
    }

    /// One image a call: the API makes one per request.
    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let mut parts = vec![json!({ "text": request.prompt })];
        for reference in &request.references {
            if reference.kind == ReferenceKind::Image {
                parts.push(self.picture(&reference.url).await?);
            }
        }
        let mut image_config = json!({});
        if let Some(ratio) = &request.aspect_ratio {
            image_config["aspectRatio"] = Value::from(ratio.as_str());
        }
        let tier = request
            .tier
            .as_deref()
            .unwrap_or_else(|| target.model.default_tier());
        if tier.ends_with('K') {
            image_config["imageSize"] = Value::from(tier);
        }
        let body = json!({
            "contents": [{ "parts": parts }],
            "generationConfig": { "responseModalities": ["IMAGE"], "imageConfig": image_config },
        });
        let mut images = Vec::new();
        for _ in 0..request.count.unwrap_or(1).max(1) {
            for (mime, bytes) in self.generate(target.upstream, &body).await? {
                if mime.starts_with("image/") {
                    images.push(LabImage {
                        bytes: Bytes::from(bytes),
                        media_type: Some(mime),
                    });
                }
            }
        }
        if images.is_empty() {
            return Err(ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: "the model returned no image for this prompt".to_owned(),
            });
        }
        let count = u32::try_from(images.len()).unwrap_or(u32::MAX);
        Ok(LabImages {
            images,
            cost_usd: Some(target.model.rate(tier, false) * f64::from(count)),
            team_owned: false,
        })
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        let mut instance = json!({ "prompt": request.prompt });
        if let Some(url) = &request.first_frame {
            let picture = self.picture(url).await?;
            instance["image"] = json!({
                "bytesBase64Encoded": picture["inlineData"]["data"],
                "mimeType": picture["inlineData"]["mimeType"],
            });
        }
        let mut parameters = json!({ "sampleCount": 1 });
        if let Some(ratio) = &request.aspect_ratio {
            parameters["aspectRatio"] = Value::from(ratio.as_str());
        }
        if let Some(seconds) = request.seconds {
            parameters["durationSeconds"] = Value::from(seconds);
        }
        if let Some(tier) = &request.tier {
            parameters["resolution"] = Value::from(tier.as_str());
        }
        if let Some(seed) = request.seed {
            parameters["seed"] = Value::from(seed);
        }
        let value = self
            .post(
                &format!("/models/{}:predictLongRunning", target.upstream),
                &json!({ "instances": [instance], "parameters": parameters }),
            )
            .await?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| malformed("the job was accepted without an operation name"))?;
        let seconds = request.seconds.unwrap_or(8);
        let rate = target.model.rate(
            request
                .tier
                .as_deref()
                .unwrap_or_else(|| target.model.default_tier()),
            target.model.audio && request.audio.unwrap_or(true),
        );
        // The list price rides on the job: the API reports none.
        Ok(format!("{name}|{}", rate * f64::from(seconds)))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let (name, price) = job.split_once('|').unwrap_or((job, ""));
        let value = self.get(&format!("/{name}")).await?;
        let state = |status, outputs, cost_usd, error| LabJobState {
            status,
            outputs,
            cost_usd,
            error,
            team_owned: false,
        };
        if value.get("done").and_then(Value::as_bool) != Some(true) {
            return Ok(state(LabJobStatus::Running, 0, None, None));
        }
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the video could not be made")
                .to_owned();
            return Ok(state(LabJobStatus::Failed, 0, None, Some(message)));
        }
        let samples = value
            .pointer("/response/generateVideoResponse/generatedSamples")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if samples == 0 {
            return Ok(state(
                LabJobStatus::Failed,
                0,
                None,
                Some(
                    "the model made no video for this prompt; it may have been filtered".to_owned(),
                ),
            ));
        }
        Ok(state(
            LabJobStatus::Succeeded,
            samples,
            price.parse().ok(),
            None,
        ))
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let (name, _) = job.split_once('|').unwrap_or((job, ""));
        let value = self.get(&format!("/{name}")).await?;
        let uri = value
            .pointer(&format!(
                "/response/generateVideoResponse/generatedSamples/{index}/video/uri"
            ))
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::NotFound {
                provider: KIND.as_str(),
                resource: format!("output {index}"),
            })?
            .to_owned();
        Ok(self
            .media
            .send(KIND.as_str(), |client| {
                client.get(&uri).header("x-goog-api-key", self.key.expose())
            })
            .await?
            .body)
    }

    /// Gemini speech has no word timings: the caller spreads the words.
    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() || call.sample.is_some() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices or a cloned voice",
            });
        }
        let text = match &call.instructions {
            Some(instructions) => format!("{instructions}: {}", call.text),
            None => call.text.clone(),
        };
        let voice = call
            .voice
            .clone()
            .or_else(|| target.model.default_voice().map(str::to_owned))
            .unwrap_or_else(|| "Kore".to_owned());
        let body = json!({
            "contents": [{ "parts": [{ "text": text }] }],
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } } },
            },
        });
        let (mime, bytes) = self
            .generate(target.upstream, &body)
            .await?
            .into_iter()
            .find(|(mime, _)| mime.starts_with("audio/"))
            .ok_or_else(|| malformed("the speech answer has no audio"))?;
        let characters = u32::try_from(call.text.chars().count()).unwrap_or(u32::MAX);
        Ok(LabAudio {
            bytes: Bytes::from(bytes),
            pcm_rate: pcm_rate(&mime),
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
        let body = json!({
            "contents": [{ "parts": [{ "text": format!("{} Instrumental only, no vocals.", call.prompt) }] }],
            "generationConfig": { "responseModalities": ["AUDIO"] },
        });
        let (mime, bytes) = self
            .generate(target.upstream, &body)
            .await?
            .into_iter()
            .find(|(mime, _)| mime.starts_with("audio/"))
            .ok_or_else(|| malformed("the music answer has no audio"))?;
        Ok(LabAudio {
            bytes: Bytes::from(bytes),
            pcm_rate: pcm_rate(&mime),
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

    fn adapter(server: &MockServer) -> GeminiAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(8));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        GeminiAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("g-test").expect("key"),
        )
    }

    #[tokio::test]
    async fn an_image_comes_back_inline() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/models/gemini-3.1-flash-image:generateContent"))
            .and(header("x-goog-api-key", "g-test"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["generationConfig"]["imageConfig"]["imageSize"], "1K");
                ResponseTemplate::new(200).set_body_json(json!({
                    "candidates": [{ "content": { "parts": [
                        { "text": "here" },
                        { "inlineData": { "mimeType": "image/png", "data": STANDARD.encode(FAKE_PNG) } }
                    ] } }]
                }))
            })
            .mount(&server)
            .await;
        let gemini = adapter(&server);
        let model = Catalog::get()
            .model("google/gemini-3.1-flash-image")
            .expect("listed");
        let upstream = gemini.upstream(model).expect("served");
        let images = gemini
            .images(
                Target {
                    model,
                    upstream: &upstream,
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    tier: Some("1K".to_owned()),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("an image");
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        assert!((images.cost_usd.expect("list price") - 0.07392).abs() < 1e-12);
    }

    #[tokio::test]
    async fn a_blocked_prompt_is_a_refusal() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "promptFeedback": { "blockReason": "SAFETY" } })),
            )
            .mount(&server)
            .await;
        let model = Catalog::get()
            .model("google/gemini-3.1-flash-image")
            .expect("listed");
        let error = adapter(&server)
            .images(
                Target {
                    model,
                    upstream: "gemini-3.1-flash-image",
                    template: None,
                },
                &LabRequest::default(),
            )
            .await
            .expect_err("blocked");
        assert!(matches!(error, ProviderError::ContentRefused { .. }));
        assert!(!super::super::fails_over(&error));
    }

    #[tokio::test]
    async fn veo_runs_as_an_operation_and_the_file_is_fetched_with_our_key() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/models/veo-3.1-fast-generate-001:predictLongRunning"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "name": "models/veo/operations/op-1" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/models/veo/operations/op-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "done": true,
                "response": { "generateVideoResponse": { "generatedSamples": [{ "video": { "uri": format!("{base}/files/v.mp4") } }] } }
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/files/v.mp4"))
            .and(header("x-goog-api-key", "g-test"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        let gemini = adapter(&server);
        let veo = Catalog::get().model("google/veo-3.1-fast").expect("listed");
        let upstream = gemini.upstream(veo).expect("served");
        let job = gemini
            .submit_video(
                Target {
                    model: veo,
                    upstream: &upstream,
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    seconds: Some(8),
                    tier: Some("720p".to_owned()),
                    audio: Some(false),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("queued");
        let state = gemini.poll_video(&job).await.expect("polled");
        assert_eq!(state.status, LabJobStatus::Succeeded);
        assert!((state.cost_usd.expect("list price") - 8.0 * 0.08).abs() < 1e-9);
        assert_eq!(
            &gemini.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
    }

    #[test]
    fn raw_speech_says_its_rate() {
        assert_eq!(pcm_rate("audio/L16;codec=pcm;rate=24000"), Some(24_000));
        assert_eq!(pcm_rate("audio/mpeg"), None);
    }
}
