//! `OpenRouter`: every capability behind one key, and the catalog's own naming.
//!
//! Images answer `POST /images` with base64 bytes. Video, edit, upscale and avatar models use the
//! async `POST /videos`: submit, poll, then download with our key. Speech is `POST /audio/speech`
//! (with word timings when asked), transcription `POST /audio/transcriptions`, music a streamed
//! chat completion. Every answer carries the receipt (`usage.cost`), or a generation id to read it
//! by. The model lists (`/videos/models` and the others) say what is served now.

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::catalog::CatalogModel;
use looptake_core::{Capability, ProviderKind};
use serde_json::{Value, json};

use super::adapter::{Adapter, LiveModels, Target};
use crate::chat::ChatBackend;
use crate::completions::{Dialect, OpenRouterChat};
use crate::error::{ProviderError, ProviderResult};
use crate::lab::{
    LabImages, LabJobState, LabRequest, image_body, parse_images, parse_job, remap, video_body,
};
use crate::lab_audio::{
    LabAudio, LabTranscript, MusicCall, SpeechCall, TranscribeCall, generation_cost, music_body,
    parse_audio_stream, parse_transcript, speech_audio, speech_body, timed_speech, transcribe_body,
};
use crate::openrouter::OpenRouter;
use crate::trends::{OpenRouterTrends, TrendReading};

const KIND: ProviderKind = ProviderKind::OpenRouter;

/// The lists that say what `OpenRouter` serves now, by capability.
const MODEL_LISTS: [(Capability, &str); 4] = [
    (Capability::Video, "/videos/models"),
    (Capability::Image, "/images/models"),
    (Capability::Speech, "/audio/speech/models"),
    (Capability::Transcription, "/audio/transcriptions/models"),
];

/// The `OpenRouter` adapter.
#[derive(Debug, Clone)]
pub struct OpenRouterAdapter {
    client: OpenRouter,
    chat: OpenRouterChat,
}

impl OpenRouterAdapter {
    #[must_use]
    pub fn new(client: OpenRouter) -> Self {
        Self {
            chat: OpenRouterChat::new(client.clone(), Dialect::OpenRouter),
            client,
        }
    }
}

/// The model field set to the route's upstream id.
fn aimed(mut body: Value, target: Target<'_>) -> Value {
    body["model"] = Value::from(target.upstream);
    body
}

#[async_trait]
impl Adapter for OpenRouterAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    /// The catalog is written in `OpenRouter`'s ids, so every catalog model is one here. The live
    /// lists drop the ones it no longer serves.
    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        Some(model.id.clone())
    }

    fn chat_upstream(&self, model: &str) -> Option<String> {
        model.contains('/').then(|| model.to_owned())
    }

    async fn check(&self) -> ProviderResult<()> {
        self.client.get_json("/key").await.map(|_| ())
    }

    async fn live_models(&self) -> ProviderResult<LiveModels> {
        let mut live = LiveModels::default();
        for (capability, path) in MODEL_LISTS {
            match self.client.get_json(path).await {
                Ok(value) => live.insert(capability, model_ids(&value)),
                Err(error) => {
                    tracing::warn!(%error, path, "an OpenRouter model list could not be read");
                }
            }
        }
        Ok(live)
    }

    fn chat(&self) -> Option<&dyn ChatBackend> {
        Some(&self.chat)
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let body = aimed(image_body(target.model, request)?, target);
        let value = self
            .client
            .post_json("/images", &body, true)
            .await
            .map_err(remap)?;
        parse_images(&value)
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        let body = aimed(video_body(target.model, request)?, target);
        let value = self
            .client
            .post_json("/videos", &body, false)
            .await
            .map_err(remap)?;
        value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| ProviderError::Malformed {
                provider: KIND.as_str(),
                detail: "the job was accepted without an id".to_owned(),
            })
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let value = self
            .client
            .get_json(&format!("/videos/{job}"))
            .await
            .map_err(remap)?;
        parse_job(&value)
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        self.client
            .get_content(&format!("/videos/{job}/content?index={index}"))
            .await
            .map_err(remap)
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        let mut body = aimed(speech_body(target.model, call)?, target);
        if call.words {
            // The answer is then JSON: base64 audio with each word's time. Raw PCM where the
            // model makes it, so the voice-over's length is exact.
            body["timestamp_granularities"] = json!(["word"]);
            if target
                .model
                .formats
                .as_deref()
                .is_some_and(|formats| formats.iter().any(|format| format == "pcm"))
            {
                body["response_format"] = Value::from("pcm");
            }
        }
        let asked = body["response_format"].as_str().unwrap_or("mp3").to_owned();
        let response = self
            .client
            .post_media("/audio/speech", &body)
            .await
            .map_err(remap)?;
        let generation = response.header("x-generation-id");
        if call.words {
            let value: Value = response.json(KIND.as_str())?;
            return timed_speech(&value, generation);
        }
        speech_audio(
            response.body.clone(),
            response.header("content-type"),
            generation,
            &asked,
        )
    }

    async fn transcribe(
        &self,
        target: Target<'_>,
        call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        let body = aimed(transcribe_body(target.model, call)?, target);
        let value = self
            .client
            .post_json("/audio/transcriptions", &body, true)
            .await
            .map_err(remap)?;
        parse_transcript(&value)
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        let body = aimed(music_body(target.model, call)?, target);
        let stream = self
            .client
            .post_raw("/chat/completions", &body)
            .await
            .map_err(remap)?;
        parse_audio_stream(&stream)
    }

    async fn generation_cost(&self, id: &str) -> ProviderResult<Option<f64>> {
        let path = format!(
            "/generation?id={}",
            url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>()
        );
        match self.client.get_json(&path).await {
            Ok(value) => Ok(generation_cost(&value)),
            // Not recorded yet.
            Err(ProviderError::NotFound { .. }) => Ok(None),
            Err(error) => Err(remap(error)),
        }
    }

    /// `:online` turns on `OpenRouter`'s web search for the model.
    async fn web_search(&self, model: &str, platform: &str) -> ProviderResult<Vec<TrendReading>> {
        let model = if model.ends_with(":online") {
            model.to_owned()
        } else {
            format!("{model}:online")
        };
        OpenRouterTrends::new(self.client.clone(), model)
            .observe(platform)
            .await
    }
}

/// The `id` of every entry in a model list's `data`.
fn model_ids(value: &Value) -> Vec<String> {
    value
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|model| model.get("id").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::lab::{FAKE_MP3, FAKE_MP4, FAKE_PNG, LabJobStatus, refusal_reason};
    use crate::secret::ApiKey;

    fn adapter(server: &MockServer) -> OpenRouterAdapter {
        adapter_with(server, crate::http::RetryPolicy::for_tests())
    }

    fn adapter_with(server: &MockServer, retry: crate::http::RetryPolicy) -> OpenRouterAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(5));
        let transport = crate::http::HttpTransport::with_default_client(entropy)
            .expect("client builds")
            .with_retry(retry);
        OpenRouterAdapter::new(
            OpenRouter::new(transport, ApiKey::new("or-test").expect("key"))
                .with_base_url(server.uri()),
        )
    }

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    fn target(model: &CatalogModel) -> Target<'_> {
        Target {
            model,
            upstream: &model.id,
            template: None,
        }
    }

    fn request(model: &str) -> LabRequest {
        LabRequest {
            model: model.to_owned(),
            prompt: "a fox on a skateboard".to_owned(),
            ..LabRequest::default()
        }
    }

    #[tokio::test]
    async fn an_image_call_decodes_the_bytes_and_reads_the_receipt() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/images"))
            .and(header("authorization", "Bearer or-test"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["model"], "openai/gpt-image-2.5-flare");
                assert_eq!(body["quality"], "medium");
                ResponseTemplate::new(200).set_body_json(json!({
                    "created": 1,
                    "data": [{ "b64_json": STANDARD.encode(FAKE_PNG), "media_type": "image/png" }],
                    "usage": { "cost": 0.0126 }
                }))
            })
            .mount(&server)
            .await;
        let flare = model("openai/gpt-image-2.5-flare");
        let mut asked = request(&flare.id);
        asked.tier = Some("medium".to_owned());
        let images = adapter(&server)
            .images(target(flare), &asked)
            .await
            .expect("images");
        assert_eq!(images.images.len(), 1);
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        assert_eq!(images.cost_usd, Some(0.0126));
    }

    #[tokio::test]
    async fn the_documented_failure_statuses_map_onto_the_taxonomy() {
        for (status, retriable, falls_over) in [
            (400, false, false),
            (401, false, true),
            (402, true, true),
            (403, false, true),
            (404, false, true),
            (413, false, false),
            (429, true, true),
            (500, true, true),
            (502, true, true),
            (503, true, true),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/images"))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                    "error": { "code": status, "message": "no" }
                })))
                .mount(&server)
                .await;
            // One attempt, so the status itself is what is classified.
            let recraft = model("recraft/recraft-v4");
            let error = adapter_with(&server, crate::http::RetryPolicy::never())
                .images(target(recraft), &request(&recraft.id))
                .await
                .expect_err("an error status");
            assert_eq!(error.is_retriable(), retriable, "{status}: {error:?}");
            assert_eq!(
                super::super::fails_over(&error),
                falls_over,
                "{status}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_refused_input_reads_as_a_content_refusal_the_customer_can_act_on() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/videos"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "error": {
                    "code": 400,
                    "message": "HTTP 400: {\"error\":{\"code\":\"InputImageSensitiveContentDetected.PrivacyInformation\",\"message\":\"The request failed because the input image 'content[2]' may contain real person.\"}}"
                }
            })))
            .mount(&server)
            .await;
        let mini = model("bytedance/seedance-2.0-mini");
        let error = adapter_with(&server, crate::http::RetryPolicy::never())
            .submit_video(target(mini), &request(&mini.id))
            .await
            .expect_err("refused");
        let ProviderError::ContentRefused { reason, .. } = &error else {
            panic!("{error:?}");
        };
        assert!(
            reason.contains("real person") && reason.contains("Wan 3.0"),
            "{reason}"
        );
        assert!(!error.is_retriable());
        assert!(
            !super::super::fails_over(&error),
            "the input fails everywhere"
        );
        assert_eq!(refusal_reason("the prompt was too long"), None);
    }

    #[tokio::test]
    async fn a_video_job_submits_polls_and_downloads_with_our_key() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/videos"))
            .and(body_partial_json(
                json!({ "model": "bytedance/seedance-2.5" }),
            ))
            .respond_with(ResponseTemplate::new(202).set_body_json(json!({
                "id": "gen-vid-1", "polling_url": "/api/v1/videos/gen-vid-1", "status": "pending"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/videos/gen-vid-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "gen-vid-1", "status": "completed",
                "unsigned_urls": ["https://openrouter.ai/api/v1/videos/gen-vid-1/content?index=0"],
                "usage": { "cost": 0.4112 }
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/videos/gen-vid-1/content"))
            .and(query_param("index", "0"))
            .and(header("authorization", "Bearer or-test"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;

        let lab = adapter(&server);
        let seedance = model("bytedance/seedance-2.5");
        let job = lab
            .submit_video(target(seedance), &request(&seedance.id))
            .await
            .expect("submitted");
        assert_eq!(job, "gen-vid-1");
        let state = lab.poll_video(&job).await.expect("polled");
        assert_eq!(state.status, LabJobStatus::Succeeded);
        assert_eq!(state.cost_usd, Some(0.4112));
        let bytes = lab.download_video(&job, 0).await.expect("downloaded");
        assert_eq!(&bytes[..], FAKE_MP4);
    }

    #[tokio::test]
    async fn speech_with_words_reads_the_timed_answer() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/audio/speech"))
            .and(body_partial_json(json!({
                "model": "elevenlabs/eleven-v4",
                "timestamp_granularities": ["word"],
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-generation-id", "gen-tts-1")
                    .set_body_json(json!({
                        "audio": STANDARD.encode(FAKE_MP3),
                        "media_type": "audio/mpeg",
                        "words": [
                            { "text": "Hello", "start": 0.0, "end": 0.42 },
                            { "text": "there.", "start": 0.42, "end": 0.9 },
                        ],
                    })),
            )
            .mount(&server)
            .await;
        let eleven = model("elevenlabs/eleven-v4");
        let audio = adapter(&server)
            .speak(
                target(eleven),
                &SpeechCall {
                    model: eleven.id.clone(),
                    text: "Hello there.".to_owned(),
                    voice: Some("sarah".to_owned()),
                    words: true,
                    ..SpeechCall::default()
                },
            )
            .await
            .expect("spoken");
        assert_eq!(&audio.bytes[..], FAKE_MP3);
        assert_eq!(audio.pcm_rate, None);
        assert_eq!(audio.generation_id.as_deref(), Some("gen-tts-1"));
        assert_eq!(audio.words.len(), 2);
        assert_eq!(audio.words[1].start_ms, 420);
        assert_eq!(audio.words[1].end_ms, 900);
    }

    #[tokio::test]
    async fn the_model_lists_say_what_is_served_now() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/videos/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{ "id": "bytedance/seedance-2.0" }, { "id": "google/veo-3.1" }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/images/models"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let live = adapter_with(&server, crate::http::RetryPolicy::never())
            .live_models()
            .await
            .expect("lists");
        assert!(live.serves(Capability::Video, "bytedance/seedance-2.0"));
        assert!(
            !live.serves(Capability::Video, "kwaivgi/kling-v3.0-std"),
            "Kling is gone from the video list"
        );
        assert!(
            live.serves(Capability::Image, "openai/gpt-image-2"),
            "an unreadable list is unknown, not empty"
        );
    }

    #[tokio::test]
    async fn the_check_reads_the_key() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/key"))
            .and(header("authorization", "Bearer or-test"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": {} })))
            .mount(&server)
            .await;
        adapter(&server).check().await.expect("the key works");
    }
}
