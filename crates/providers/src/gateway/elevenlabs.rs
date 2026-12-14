//! ElevenLabs: speech with each character's time, cloned voices, music and Scribe transcription.
//!
//! Speech is `POST /v1/text-to-speech/{voice}/with-timestamps`: base64 audio and the start and
//! end of every character, grouped here into words. A cloned voice is added once with
//! `POST /v1/voices/add` and kept by the sample's digest. Transcription is
//! `POST /v1/speech-to-text` with word times; music `POST /v1/music`. The charge is metered: the
//! `character-cost` header times the route's rate per 1,000 characters.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::{CatalogModel, ModelKind};
use looptake_core::speech::WordTiming;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::adapter::{Adapter, Target};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab_audio::{
    LabAudio, LabTranscript, MusicCall, SpeechCall, TranscribeCall, VoiceSample, parse_words,
    segments_from_words,
};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::ElevenLabs;

/// The premade voices by the names the catalog lists them under.
const VOICES: [(&str, &str); 21] = [
    ("adam", "pNInz6obpgDQGcFmaJgB"),
    ("alice", "Xb7hH8MSUJpSbSDYk0k2"),
    ("aria", "9BWtsMINqrJLrRacOk9x"),
    ("bill", "pqHfZKP75CvOlQylNhV4"),
    ("brian", "nPczCjzI2devNBz1zQrb"),
    ("callum", "N2lVS1w4EtoT3dr4eOWO"),
    ("charlie", "IKne3meq5aSn9XLyUdCD"),
    ("charlotte", "XB0fDUnXU5powFXDhCwa"),
    ("chris", "iP95p4xoKVk53GoZ742B"),
    ("daniel", "onwK4e9ZLuTAKqWW03F9"),
    ("eric", "cjVigY5qzO86Huf0OWal"),
    ("george", "JBFqnCBsd6RMkjVDRZzb"),
    ("jessica", "cgSgspJ2msm6clMCkdW9"),
    ("laura", "FGY2WhTYpPnrIDTdsKH5"),
    ("liam", "TX3LPaxmHKxFdv7VOQHJ"),
    ("lily", "pFZP5JQG7iQjIQuC4Bku"),
    ("matilda", "XrExE9yKIg1WjnnlVkGX"),
    ("river", "SAz9YHcvj6GT2YYXdXww"),
    ("roger", "CwhRBWXzGAHq8TQ4Fs17"),
    ("sarah", "EXAVITQu4vr4xnSDxMaL"),
    ("will", "bIHbv24MWmeRgasZH58o"),
];

/// The ElevenLabs adapter.
pub struct ElevenLabsAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: ApiKey,
    /// Cloned voices by the SHA-256 of their sample, so a sample is added once.
    clones: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for ElevenLabsAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElevenLabsAdapter")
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

/// `elevenlabs/eleven-flash-v2.5` -> `eleven_flash_v2_5`; `elevenlabs/scribe-v2` -> `scribe_v2`.
/// Turbo v2.5 is retired and runs as Flash v2.5.
#[must_use]
pub fn elevenlabs_model(id: &str) -> Option<String> {
    let bare = id.strip_prefix("elevenlabs/")?;
    let bare = if bare == "eleven-turbo-v2.5" {
        "eleven-flash-v2.5"
    } else {
        bare
    };
    Some(bare.replace(['-', '.'], "_"))
}

/// Characters and their times grouped into words at whitespace.
fn words_of(alignment: &Value) -> Vec<WordTiming> {
    let list = |key: &str| {
        alignment
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let characters = list("characters");
    let starts = list("character_start_times_seconds");
    let ends = list("character_end_times_seconds");
    let mut words = Vec::new();
    let mut text = String::new();
    let (mut start, mut end) = (0.0_f64, 0.0_f64);
    for (index, character) in characters.iter().enumerate() {
        let character = character.as_str().unwrap_or_default();
        if character.trim().is_empty() {
            if !text.is_empty() {
                words.push(json!({ "text": text, "start": start, "end": end }));
                text = String::new();
            }
            continue;
        }
        if text.is_empty() {
            start = starts.get(index).and_then(Value::as_f64).unwrap_or(end);
        }
        end = ends.get(index).and_then(Value::as_f64).unwrap_or(start);
        text.push_str(character);
    }
    if !text.is_empty() {
        words.push(json!({ "text": text, "start": start, "end": end }));
    }
    parse_words(&json!({ "words": words }), None)
}

impl ElevenLabsAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        Self {
            media: transport
                .clone()
                .with_max_response_bytes(crate::openrouter::MEDIA_RESPONSE_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
            clones: Mutex::new(BTreeMap::new()),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    /// The voice to speak in: a clone of the sample, a premade voice by name, or a voice id.
    async fn voice(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<String> {
        if let Some(sample) = &call.sample {
            return self.clone_voice(sample).await;
        }
        let name = call
            .voice
            .clone()
            .or_else(|| target.model.default_voice().map(str::to_owned))
            .ok_or(ProviderError::Config("a speech call needs a voice"))?;
        Ok(VOICES
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(&name))
            .map_or(name, |(_, id)| (*id).to_owned()))
    }

    async fn clone_voice(&self, sample: &VoiceSample) -> ProviderResult<String> {
        let digest = super::adapter::hex(&Sha256::digest(&sample.bytes));
        if let Some(id) = self
            .clones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&digest)
        {
            return Ok(id.clone());
        }
        let url = self.url("/v1/voices/add");
        let name = format!("looptake-{}", &digest[..12]);
        let value: Value = self
            .media
            .send_json(KIND.as_str(), |client| {
                let part = reqwest::multipart::Part::bytes(sample.bytes.to_vec())
                    .file_name("sample")
                    .mime_str(sample.content_type)
                    .unwrap_or_else(|_| reqwest::multipart::Part::bytes(sample.bytes.to_vec()));
                client
                    .post(&url)
                    .header("xi-api-key", self.key.expose())
                    .multipart(
                        reqwest::multipart::Form::new()
                            .text("name", name.clone())
                            .part("files", part),
                    )
            })
            .await?;
        let id = value
            .get("voice_id")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("a cloned voice came back without an id"))?
            .to_owned();
        self.clones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(digest, id.clone());
        Ok(id)
    }
}

#[async_trait]
impl Adapter for ElevenLabsAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        matches!(model.kind, ModelKind::Speech | ModelKind::Transcription)
            .then(|| elevenlabs_model(&model.id))
            .flatten()
    }

    async fn check(&self) -> ProviderResult<()> {
        let url = self.url("/v1/user");
        self.transport
            .send(KIND.as_str(), |client| {
                client.get(&url).header("xi-api-key", self.key.expose())
            })
            .await
            .map(|_| ())
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices in one call",
            });
        }
        let voice = self.voice(target, call).await?;
        let url = self.url(&format!(
            "/v1/text-to-speech/{voice}/with-timestamps?output_format=mp3_44100_128"
        ));
        let mut body = json!({ "text": call.text, "model_id": target.upstream });
        if let Some(language) = &call.language {
            body["language_code"] =
                Value::from(language.split(['-', '_']).next().unwrap_or(language));
        }
        let response = self
            .media
            .send(KIND.as_str(), |client| {
                client
                    .post(&url)
                    .header("xi-api-key", self.key.expose())
                    .json(&body)
            })
            .await?;
        let characters: Option<f64> = response
            .header("character-cost")
            .and_then(|cost| cost.trim().parse().ok());
        let value: Value = response.json(KIND.as_str())?;
        let audio = value
            .get("audio_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("the speech answer has no audio"))?;
        let bytes = STANDARD
            .decode(audio.trim())
            .map_err(|error| malformed(format!("the audio was not base64: {error}")))?;
        let words = value.get("alignment").map_or_else(Vec::new, words_of);
        let rate = target.model.rate(target.model.default_tier(), false);
        Ok(LabAudio {
            bytes: Bytes::from(bytes),
            pcm_rate: None,
            generation_id: None,
            cost_usd: characters.map(|count| count / 1_000.0 * rate),
            words: if call.words { words } else { Vec::new() },
            team_owned: false,
        })
    }

    async fn transcribe(
        &self,
        target: Target<'_>,
        call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        let url = self.url("/v1/speech-to-text");
        let audio = call.audio.clone();
        let file_name = format!("audio.{}", call.format);
        let model = target.upstream.to_owned();
        let language = call.language.clone();
        let value: Value = self
            .media
            .send_json(KIND.as_str(), |client| {
                let mut form = reqwest::multipart::Form::new()
                    .part(
                        "file",
                        reqwest::multipart::Part::bytes(audio.to_vec())
                            .file_name(file_name.clone()),
                    )
                    .text("model_id", model.clone())
                    .text("timestamps_granularity", "word");
                if let Some(language) = &language {
                    form = form.text(
                        "language_code",
                        language
                            .split(['-', '_'])
                            .next()
                            .unwrap_or(language)
                            .to_owned(),
                    );
                }
                client
                    .post(&url)
                    .header("xi-api-key", self.key.expose())
                    .multipart(form)
            })
            .await?;
        let words: Vec<Value> = value
            .get("words")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|word| {
                word.get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|kind| kind == "word")
            })
            .cloned()
            .collect();
        let words = parse_words(&json!({ "words": words }), None);
        let segments = segments_from_words(&words);
        if segments.is_empty() {
            return Err(ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: "no speech was heard in the source".to_owned(),
            });
        }
        let minutes = f64::from(segments.last().map_or(0, |segment| segment.end_ms)) / 60_000.0;
        Ok(LabTranscript {
            text: value
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned(),
            language: value
                .get("language_code")
                .and_then(Value::as_str)
                .map(str::to_owned),
            duration_ms: segments.last().map(|segment| segment.end_ms),
            segments,
            words: if call.words { words } else { Vec::new() },
            cost_usd: Some(minutes * target.model.rate(target.model.default_tier(), false)),
            team_owned: false,
        })
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        let url = self.url("/v1/music");
        let body = json!({ "prompt": call.prompt, "model_id": target.upstream, "force_instrumental": true });
        let response = self
            .media
            .send(KIND.as_str(), |client| {
                client
                    .post(&url)
                    .header("xi-api-key", self.key.expose())
                    .json(&body)
            })
            .await?;
        if response.body.is_empty() {
            return Err(malformed("the music answer was empty"));
        }
        Ok(LabAudio {
            bytes: response.body,
            pcm_rate: None,
            generation_id: None,
            cost_usd: Some(target.model.rate(target.model.default_tier(), false)),
            words: Vec::new(),
            team_owned: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::lab::FAKE_MP3;

    fn adapter(server: &MockServer) -> ElevenLabsAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(6));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        ElevenLabsAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("xi-test").expect("key"),
        )
    }

    #[test]
    fn catalog_ids_become_elevenlabs_model_ids() {
        assert_eq!(
            elevenlabs_model("elevenlabs/eleven-v3").as_deref(),
            Some("eleven_v3")
        );
        assert_eq!(
            elevenlabs_model("elevenlabs/eleven-flash-v2.5").as_deref(),
            Some("eleven_flash_v2_5")
        );
        assert_eq!(
            elevenlabs_model("elevenlabs/eleven-turbo-v2.5").as_deref(),
            Some("eleven_flash_v2_5")
        );
        assert_eq!(
            elevenlabs_model("elevenlabs/scribe-v2").as_deref(),
            Some("scribe_v2")
        );
        assert_eq!(elevenlabs_model("openai/whisper-1"), None);
    }

    #[tokio::test]
    async fn speech_groups_character_times_into_words_and_meters_the_characters() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(
                "/v1/text-to-speech/EXAVITQu4vr4xnSDxMaL/with-timestamps",
            ))
            .and(header("xi-api-key", "xi-test"))
            .and(body_partial_json(
                json!({ "model_id": "eleven_v4", "text": "Hi you" }),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("character-cost", "6")
                    .set_body_json(json!({
                        "audio_base64": STANDARD.encode(FAKE_MP3),
                        "alignment": {
                            "characters": ["H", "i", " ", "y", "o", "u"],
                            "character_start_times_seconds": [0.0, 0.1, 0.2, 0.3, 0.4, 0.5],
                            "character_end_times_seconds": [0.1, 0.2, 0.3, 0.4, 0.5, 0.6]
                        }
                    })),
            )
            .mount(&server)
            .await;
        let eleven = adapter(&server);
        let model = Catalog::get()
            .model("elevenlabs/eleven-v4")
            .expect("listed");
        let upstream = eleven.upstream(model).expect("served");
        let audio = eleven
            .speak(
                Target {
                    model,
                    upstream: &upstream,
                    template: None,
                },
                &SpeechCall {
                    model: model.id.clone(),
                    text: "Hi you".to_owned(),
                    voice: Some("sarah".to_owned()),
                    words: true,
                    ..SpeechCall::default()
                },
            )
            .await
            .expect("spoken");
        assert_eq!(&audio.bytes[..], FAKE_MP3);
        assert_eq!(audio.words.len(), 2);
        assert_eq!((audio.words[1].start_ms, audio.words[1].end_ms), (300, 600));
        assert!((audio.cost_usd.expect("metered") - 6.0 / 1_000.0 * 0.08).abs() < 1e-12);
    }

    #[tokio::test]
    async fn a_transcript_comes_from_word_times_and_a_refused_key_falls_over() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/speech-to-text"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "language_code": "en",
                "text": "Hello there.",
                "words": [
                    { "text": "Hello", "start": 0.1, "end": 0.5, "type": "word" },
                    { "text": " ", "start": 0.5, "end": 0.6, "type": "spacing" },
                    { "text": "there.", "start": 0.6, "end": 1.0, "type": "word" }
                ]
            })))
            .mount(&server)
            .await;
        let eleven = adapter(&server);
        let model = Catalog::get()
            .model("elevenlabs/scribe-v2")
            .expect("listed");
        let transcript = eleven
            .transcribe(
                Target {
                    model,
                    upstream: "scribe_v2",
                    template: None,
                },
                &TranscribeCall {
                    model: model.id.clone(),
                    audio: Bytes::from_static(FAKE_MP3),
                    format: "mp3",
                    language: None,
                    words: true,
                },
            )
            .await
            .expect("heard");
        assert_eq!(transcript.segments.len(), 1);
        assert_eq!(transcript.segments[0].text, "Hello there.");
        assert_eq!(transcript.words.len(), 2);

        let refused = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/user"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&refused)
            .await;
        let error = adapter(&refused).check().await.expect_err("refused");
        assert!(super::super::fails_over(&error));
    }
}
