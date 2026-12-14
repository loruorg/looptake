//! Any server with the OpenAI API: OpenAI, xAI, Ollama, vLLM, LM Studio, or a local speech server
//! (Kokoro or Piper behind `/v1/audio/speech`).
//!
//! Chat runs the models the settings list (`chatModels`) and the catalog's chat ids of one vendor
//! (`vendor: "openai"` serves `openai/gpt-5.5` as `gpt-5.5`). Speech and transcription run the
//! catalog models the settings map to the server's own names. Nothing here reports a cost: a
//! local server is free, and a hosted one is priced by the route.

use std::fmt;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::{CatalogModel, ModelKind};
use serde_json::{Value, json};

use super::adapter::{Adapter, Target};
use super::settings::OpenAiCompatibleSettings;
use crate::chat::ChatBackend;
use crate::completions::{CompletionsChat, Dialect, JsonPost};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{LabImage, LabImages, LabRequest};
use crate::lab_audio::{
    LabAudio, LabTranscript, SpeechCall, TranscribeCall, parse_transcript, speech_audio,
};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::OpenAiCompatible;

/// The HTTP side: base URL and an optional key.
#[derive(Clone)]
pub struct OpenAiClient {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: Option<ApiKey>,
}

impl fmt::Debug for OpenAiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiClient")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl OpenAiClient {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: Option<ApiKey>) -> Self {
        Self {
            media: transport
                .clone()
                .with_max_response_bytes(crate::openrouter::MEDIA_RESPONSE_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
        }
    }

    fn authed(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(key) => builder.bearer_auth(key.expose()),
            None => builder,
        }
    }

    async fn get_json(&self, path: &str) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.transport
            .send_json(KIND.as_str(), |client| self.authed(client.get(&url)))
            .await
    }

    async fn post_media(
        &self,
        path: &str,
        body: &Value,
    ) -> ProviderResult<crate::http::HttpResponse> {
        let url = format!("{}{path}", self.base_url);
        self.media
            .send(KIND.as_str(), |client| {
                self.authed(client.post(&url)).json(body)
            })
            .await
    }

    async fn post_form(
        &self,
        path: &str,
        form: impl Fn() -> reqwest::multipart::Form,
    ) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.media
            .send_json(KIND.as_str(), |client| {
                self.authed(client.post(&url)).multipart(form())
            })
            .await
    }
}

#[async_trait]
impl JsonPost for OpenAiClient {
    async fn post_json(&self, path: &str, body: &Value) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.media
            .send_json(KIND.as_str(), |client| {
                self.authed(client.post(&url)).json(body)
            })
            .await
    }
}

/// The adapter.
#[derive(Debug)]
pub struct OpenAiCompatibleAdapter {
    client: OpenAiClient,
    chat: CompletionsChat<OpenAiClient>,
    settings: OpenAiCompatibleSettings,
}

impl OpenAiCompatibleAdapter {
    #[must_use]
    pub fn new(client: OpenAiClient, settings: OpenAiCompatibleSettings) -> Self {
        let dialect = if client.base_url.contains("api.openai.com") {
            Dialect::OpenAi
        } else {
            Dialect::Plain
        };
        Self {
            chat: CompletionsChat::new(client.clone(), dialect),
            client,
            settings,
        }
    }

    fn mapped(&self, model: &CatalogModel) -> Option<&String> {
        match model.kind {
            ModelKind::Speech => self.settings.speech_models.get(&model.id),
            ModelKind::Transcription => self.settings.transcription_models.get(&model.id),
            _ => None,
        }
    }
}

#[async_trait]
impl Adapter for OpenAiCompatibleAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        self.mapped(model).cloned()
    }

    fn chat_upstream(&self, model: &str) -> Option<String> {
        if self
            .settings
            .chat_models
            .iter()
            .any(|listed| listed == model)
        {
            return Some(model.to_owned());
        }
        let vendor = self.settings.vendor.as_deref()?;
        model
            .strip_prefix(vendor)
            .and_then(|rest| rest.strip_prefix('/'))
            .filter(|bare| !bare.is_empty())
            .map(str::to_owned)
    }

    fn chat_models(&self) -> Vec<String> {
        self.settings.chat_models.clone()
    }

    /// `GET /models`: every server with this API answers it, with or without a key.
    async fn check(&self) -> ProviderResult<()> {
        self.client.get_json("/models").await.map(|_| ())
    }

    fn chat(&self) -> Option<&dyn ChatBackend> {
        (!self.settings.chat_models.is_empty() || self.settings.vendor.is_some())
            .then_some(&self.chat as &dyn ChatBackend)
    }

    /// `POST /images/generations` with base64 out, one image a call.
    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let mut images = Vec::new();
        for _ in 0..request.count.unwrap_or(1).max(1) {
            let value = self
                .client
                .post_json(
                    "/images/generations",
                    &json!({
                        "model": target.upstream,
                        "prompt": request.prompt,
                        "n": 1,
                        "response_format": "b64_json",
                    }),
                )
                .await?;
            for item in value
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
                    let bytes = STANDARD.decode(encoded.trim()).map_err(|error| {
                        ProviderError::Malformed {
                            provider: KIND.as_str(),
                            detail: format!("an image was not base64: {error}"),
                        }
                    })?;
                    images.push(LabImage {
                        bytes: Bytes::from(bytes),
                        media_type: None,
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
        Ok(LabImages {
            images,
            cost_usd: None,
            team_owned: false,
        })
    }

    /// `POST /audio/speech`. A server with no word timings gets them spread by the caller.
    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() || call.sample.is_some() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices or a cloned voice",
            });
        }
        let voice = call
            .voice
            .clone()
            .or_else(|| target.model.default_voice().map(str::to_owned))
            .unwrap_or_else(|| "default".to_owned());
        let response = self
            .client
            .post_media(
                "/audio/speech",
                &json!({
                    "model": target.upstream,
                    "input": call.text,
                    "voice": voice,
                    "response_format": "mp3",
                }),
            )
            .await?;
        speech_audio(
            response.body.clone(),
            response.header("content-type"),
            None,
            "mp3",
        )
    }

    /// `POST /audio/transcriptions`, multipart, `verbose_json` with segment times.
    async fn transcribe(
        &self,
        target: Target<'_>,
        call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        let audio = call.audio.clone();
        let file_name = format!("audio.{}", call.format);
        let mime = if call.format == "wav" {
            "audio/wav"
        } else {
            "audio/mpeg"
        };
        let model = target.upstream.to_owned();
        let language = call.language.clone();
        let words = call.words;
        let value = self
            .client
            .post_form("/audio/transcriptions", || {
                let part = reqwest::multipart::Part::bytes(audio.to_vec())
                    .file_name(file_name.clone())
                    .mime_str(mime)
                    .unwrap_or_else(|_| reqwest::multipart::Part::bytes(audio.to_vec()));
                let mut form = reqwest::multipart::Form::new()
                    .part("file", part)
                    .text("model", model.clone())
                    .text("response_format", "verbose_json")
                    .text("timestamp_granularities[]", "segment");
                if words {
                    form = form.text("timestamp_granularities[]", "word");
                }
                if let Some(language) = &language {
                    let primary = language.split(['-', '_']).next().unwrap_or(language);
                    form = form.text("language", primary.to_owned());
                }
                form
            })
            .await?;
        parse_transcript(&value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use looptake_core::{ChatRequest, ChatTask};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::lab::FAKE_MP3;

    fn adapter(server: &MockServer, settings: OpenAiCompatibleSettings) -> OpenAiCompatibleAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(2));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        OpenAiCompatibleAdapter::new(OpenAiClient::new(transport, &server.uri(), None), settings)
    }

    fn local() -> OpenAiCompatibleSettings {
        OpenAiCompatibleSettings {
            chat_models: vec!["llama3.1:8b".to_owned()],
            speech_models: [("hexgrad/kokoro-82m".to_owned(), "kokoro".to_owned())]
                .into_iter()
                .collect(),
            ..OpenAiCompatibleSettings::default()
        }
    }

    #[tokio::test]
    async fn a_local_chat_model_answers_without_a_key() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(
                json!({ "model": "llama3.1:8b", "max_tokens": 1024 }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "model": "llama3.1:8b",
                "choices": [{ "finish_reason": "stop", "message": { "content": "Hi." } }],
                "usage": { "prompt_tokens": 3, "completion_tokens": 2 }
            })))
            .mount(&server)
            .await;
        let lab = adapter(&server, local());
        assert_eq!(
            lab.chat_upstream("llama3.1:8b").as_deref(),
            Some("llama3.1:8b")
        );
        assert_eq!(lab.chat_upstream("openai/gpt-5.5"), None);
        let request = ChatRequest::new(ChatTask::CaptionBatch)
            .with_user("hi")
            .with_max_output_tokens(1024);
        let reply = lab
            .chat()
            .expect("a chat")
            .complete("llama3.1:8b", &request)
            .await
            .expect("an answer");
        assert_eq!(reply.text, "Hi.");
        let received = server.received_requests().await.unwrap_or_default();
        assert!(received[0].headers.get("authorization").is_none());
    }

    #[tokio::test]
    async fn a_vendor_serves_its_catalog_chat_ids_by_their_own_names() {
        let server = MockServer::start().await;
        let lab = adapter(
            &server,
            OpenAiCompatibleSettings {
                vendor: Some("openai".to_owned()),
                ..OpenAiCompatibleSettings::default()
            },
        );
        assert_eq!(
            lab.chat_upstream("openai/gpt-5.5").as_deref(),
            Some("gpt-5.5")
        );
        assert_eq!(lab.chat_upstream("anthropic/claude-sonnet-5.5"), None);
    }

    #[tokio::test]
    async fn a_local_speech_server_speaks_a_mapped_catalog_model() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/audio/speech"))
            .and(body_partial_json(
                json!({ "model": "kokoro", "voice": "af_heart" }),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "audio/mpeg")
                    .set_body_bytes(FAKE_MP3.to_vec()),
            )
            .mount(&server)
            .await;
        let lab = adapter(&server, local());
        let kokoro = Catalog::get().model("hexgrad/kokoro-82m").expect("listed");
        assert_eq!(lab.upstream(kokoro).as_deref(), Some("kokoro"));
        let eleven = Catalog::get()
            .model("elevenlabs/eleven-v4")
            .expect("listed");
        assert_eq!(lab.upstream(eleven), None, "not mapped, not served");
        let audio = lab
            .speak(
                Target {
                    model: kokoro,
                    upstream: "kokoro",
                    template: None,
                },
                &SpeechCall {
                    model: kokoro.id.clone(),
                    text: "Hello.".to_owned(),
                    voice: Some("af_heart".to_owned()),
                    ..SpeechCall::default()
                },
            )
            .await
            .expect("spoken");
        assert_eq!(&audio.bytes[..], FAKE_MP3);
        assert_eq!(audio.pcm_rate, None);
    }

    #[tokio::test]
    async fn the_check_lists_models_and_a_refused_key_is_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(header("authorization", "Bearer sk-bad"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(2));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        let lab = OpenAiCompatibleAdapter::new(
            OpenAiClient::new(
                transport,
                &server.uri(),
                Some(ApiKey::new("sk-bad").expect("key")),
            ),
            local(),
        );
        let error = lab.check().await.expect_err("refused");
        assert!(matches!(error, ProviderError::Unauthorized { .. }));
        assert!(super::super::fails_over(&error));
    }
}
