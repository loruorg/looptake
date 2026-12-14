//! The Lab's sound calls: speech (`POST /audio/speech`), transcription
//! (`POST /audio/transcriptions`), music (chat completions with audio out, streamed) and the
//! translation a dub runs (a structured chat request any chat provider answers). The bodies are
//! `OpenRouter`'s wire shapes, which the catalog's `params` are written in; the parsers are pure.
//!
//! A speech answer is raw audio with no cost in it, so its receipt is read afterwards from
//! `GET /generation?id=` by the generation id in the `X-Generation-Id` header.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::catalog::{CatalogModel, ModelKind};
use looptake_core::speech::WordTiming;
use looptake_core::{ChatRequest, ChatSchema, ChatTask};
use serde_json::{Value, json};

use crate::error::{ProviderError, ProviderResult};
use crate::transcribe::TranscriptSegment;

const PROVIDER: &str = "openrouter";

/// The rate a speech model's `pcm` answer is sampled at: 16-bit mono.
pub const PCM_RATE: u32 = 24_000;

/// The schema name the translation reply is checked against.
pub const TRANSLATION_SCHEMA: &str = "lab_dub_lines_v1";

fn malformed(detail: impl Into<String>) -> ProviderError {
    ProviderError::Malformed {
        provider: PROVIDER,
        detail: detail.into(),
    }
}

/// A recording sent with a speech call for the model to clone.
#[derive(Clone, PartialEq, Eq)]
pub struct VoiceSample {
    pub bytes: Bytes,
    /// `audio/wav`, `audio/mpeg`.
    pub content_type: &'static str,
    /// What the recording says, when known. Fish Audio reads it; the others ignore it.
    pub transcript: Option<String>,
}

impl fmt::Debug for VoiceSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceSample")
            .field("bytes", &self.bytes.len())
            .field("content_type", &self.content_type)
            .field("transcript", &self.transcript)
            .finish()
    }
}

/// One turn of a multi-speaker call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechTurn {
    pub text: String,
    pub voice: Option<String>,
    pub instructions: Option<String>,
}

/// One speech call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechCall {
    pub model: String,
    /// What to say. Unused when `turns` is not empty.
    pub text: String,
    pub voice: Option<String>,
    pub instructions: Option<String>,
    pub turns: Vec<SpeechTurn>,
    /// A recording to clone. The stock voice is left out when there is one.
    pub sample: Option<VoiceSample>,
    /// The language to speak, as a BCP 47 tag. Sent to the models that take it
    /// (`heygen/heygen-voice-1`, which otherwise speaks the sample's language).
    pub language: Option<String>,
    /// Ask for each word's time: what a voice-over's captions need.
    pub words: bool,
}

/// Sound a speech or music call returned.
#[derive(Clone, PartialEq)]
pub struct LabAudio {
    pub bytes: Bytes,
    /// Raw 16-bit mono PCM at this rate, or `None` for a container (MP3, WAV) read as is.
    pub pcm_rate: Option<u32>,
    /// The provider's generation id, for the receipt when the answer carried no cost.
    pub generation_id: Option<String>,
    /// The provider's receipt, in USD, when the answer carried it.
    pub cost_usd: Option<f64>,
    /// Each word and its time, when the call asked for them and the provider gave them.
    pub words: Vec<WordTiming>,
    /// The call ran on a team's own provider key. See [`crate::LabImages::team_owned`].
    pub team_owned: bool,
}

impl fmt::Debug for LabAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LabAudio")
            .field("bytes", &self.bytes.len())
            .field("pcm_rate", &self.pcm_rate)
            .field("generation_id", &self.generation_id)
            .field("cost_usd", &self.cost_usd)
            .field("words", &self.words.len())
            .field("team_owned", &self.team_owned)
            .finish()
    }
}

/// Audio to transcribe.
#[derive(Clone, PartialEq, Eq)]
pub struct TranscribeCall {
    pub model: String,
    pub audio: Bytes,
    /// `mp3`, `wav`.
    pub format: &'static str,
    /// The spoken language, as a BCP 47 tag. `None` lets the model detect it.
    pub language: Option<String>,
    /// Ask for each word's time as well as each segment's: what a caption run needs.
    pub words: bool,
}

impl fmt::Debug for TranscribeCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranscribeCall")
            .field("model", &self.model)
            .field("audio", &self.audio.len())
            .field("format", &self.format)
            .field("language", &self.language)
            .field("words", &self.words)
            .finish()
    }
}

/// A timed transcript and its receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct LabTranscript {
    pub text: String,
    /// The language heard, as the model names it (`en`, `english`).
    pub language: Option<String>,
    pub duration_ms: Option<u32>,
    /// In order, never empty.
    pub segments: Vec<TranscriptSegment>,
    /// Each word and its time, in order, when the call asked for them and the model gave them.
    pub words: Vec<WordTiming>,
    pub cost_usd: Option<f64>,
    /// The call ran on a team's own provider key. See [`crate::LabImages::team_owned`].
    pub team_owned: bool,
}

/// A music call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicCall {
    pub model: String,
    /// The final text: the idea with its style, tempo, key and length.
    pub prompt: String,
    pub seed: Option<u64>,
}

/// One line to translate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateLine {
    pub text: String,
    /// The most characters the translation should take, so it can be said in the time the
    /// original took.
    pub max_chars: u32,
}

/// A dub's translation: every line of a transcript, in one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateCall {
    /// The chat model.
    pub model: String,
    /// The target, as `Spanish (Spain) (es-ES)`.
    pub language: String,
    /// The language heard, when known.
    pub source_language: Option<String>,
    pub lines: Vec<TranslateLine>,
}

/// The translated lines, one per line asked, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct LabTranslation {
    pub lines: Vec<String>,
    pub cost_usd: Option<f64>,
    /// The call ran on a team's own provider key. See [`crate::LabImages::team_owned`].
    pub team_owned: bool,
}

/// `es-ES` -> `es`: the ISO 639-1 code transcribers and `heygen/*` models take.
fn primary(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

/// The `POST /audio/speech` body. Only the fields in the model's catalog `params` are kept, a
/// stock voice is dropped when a sample is cloned, and a `heygen/*` model is told the language.
///
/// # Errors
///
/// [`ProviderError::Config`] for a model that is not a speech model, or a call with nothing to
/// say.
pub fn speech_body(model: &CatalogModel, call: &SpeechCall) -> ProviderResult<Value> {
    if model.kind != ModelKind::Speech {
        return Err(ProviderError::Config("a speech call needs a speech model"));
    }
    let input = if call.turns.is_empty() {
        if call.text.trim().is_empty() {
            return Err(ProviderError::Config("a speech call has nothing to say"));
        }
        Value::from(call.text.as_str())
    } else {
        Value::Array(
            call.turns
                .iter()
                .map(|turn| {
                    let mut part = json!({ "text": turn.text });
                    if let Some(voice) = &turn.voice {
                        part["voice"] = Value::from(voice.as_str());
                    }
                    if let Some(instructions) = &turn.instructions {
                        part["instructions"] = Value::from(instructions.as_str());
                    }
                    part
                })
                .collect(),
        )
    };
    let format = if model.returns_mp3() { "mp3" } else { "pcm" };
    let mut body = json!({ "model": model.id, "input": input, "response_format": format });
    if call.sample.is_none()
        && let Some(voice) = &call.voice
    {
        body["voice"] = Value::from(voice.as_str());
    }
    if let Some(instructions) = call.instructions.as_deref().filter(|text| !text.is_empty()) {
        body["instructions"] = Value::from(instructions);
    }
    if let Some(sample) = &call.sample {
        let data = format!(
            "data:{};base64,{}",
            sample.content_type,
            STANDARD.encode(&sample.bytes)
        );
        let mut references =
            vec![json!({ "type": "input_audio", "input_audio": { "data": data } })];
        if let Some(transcript) = sample.transcript.as_deref().filter(|text| !text.is_empty()) {
            references.push(json!({ "type": "text", "text": transcript }));
        }
        body["input_references"] = Value::Array(references);
    }
    crate::lab::keep_taken(model, &mut body);
    if model.id.starts_with("heygen/")
        && let Some(language) = &call.language
    {
        body["provider"] = json!({ "options": { "heygen": { "language": primary(language) } } });
    }
    Ok(body)
}

/// Read a speech answer: the bytes, how to read them, and the generation id.
///
/// # Errors
///
/// [`ProviderError::Malformed`] for an empty body.
pub fn speech_audio(
    body: Bytes,
    content_type: Option<&str>,
    generation_id: Option<&str>,
    asked: &str,
) -> ProviderResult<LabAudio> {
    if body.is_empty() {
        return Err(malformed("the speech answer was empty"));
    }
    let content_type = content_type.unwrap_or_default().to_ascii_lowercase();
    let raw =
        asked == "pcm" || content_type.starts_with("audio/pcm") || content_type.contains("l16");
    // `audio/pcm;rate=24000`, when the provider says.
    let rate = content_type
        .split(';')
        .filter_map(|part| part.trim().strip_prefix("rate="))
        .find_map(|rate| rate.parse::<u32>().ok())
        .unwrap_or(PCM_RATE);
    Ok(LabAudio {
        bytes: body,
        pcm_rate: raw.then_some(rate),
        generation_id: generation_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        cost_usd: None,
        words: Vec::new(),
        team_owned: false,
    })
}

/// Read a timed speech answer: `{audio, media_type, words}`, the audio in base64 and each word's
/// start and end in seconds.
///
/// # Errors
///
/// [`ProviderError::Malformed`] when the audio is missing or not base64.
pub fn timed_speech(value: &Value, generation_id: Option<&str>) -> ProviderResult<LabAudio> {
    let encoded = value
        .get("audio")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed("the timed speech answer has no audio"))?;
    let bytes = STANDARD
        .decode(encoded.trim())
        .map_err(|error| malformed(format!("the audio was not base64: {error}")))?;
    let media_type = value.get("media_type").and_then(Value::as_str);
    let asked = if media_type.is_some_and(|kind| kind.starts_with("audio/pcm")) {
        "pcm"
    } else {
        "mp3"
    };
    let mut audio = speech_audio(Bytes::from(bytes), media_type, generation_id, asked)?;
    audio.words = parse_words(value, None);
    Ok(audio)
}

/// A mono 16-bit WAV around raw pcm16.
#[must_use]
pub fn wav_from_pcm16(pcm: &[u8], rate: u32) -> Vec<u8> {
    let data_len = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data_len.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// The `POST /audio/transcriptions` body: base64 audio, segment timestamps, and word timestamps
/// when the call asks for them.
///
/// # Errors
///
/// [`ProviderError::Config`] for a model that is not a transcriber or returns no timestamps.
pub fn transcribe_body(model: &CatalogModel, call: &TranscribeCall) -> ProviderResult<Value> {
    if model.kind != ModelKind::Transcription || !model.takes_param("timestamp_granularities") {
        return Err(ProviderError::Config(
            "a transcription needs a transcriber that returns timestamps",
        ));
    }
    let mut body = json!({
        "model": model.id,
        "input_audio": { "data": STANDARD.encode(&call.audio), "format": call.format },
        "response_format": "verbose_json",
        "timestamp_granularities": if call.words { json!(["word", "segment"]) } else { json!(["segment"]) },
    });
    if let Some(language) = &call.language {
        body["language"] = Value::from(primary(language));
    }
    crate::lab::keep_taken(model, &mut body);
    Ok(body)
}

fn to_ms(seconds: f64) -> Option<u32> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let ms = (seconds * 1_000.0).round();
    if ms > f64::from(u32::MAX) {
        return None;
    }
    // In range after the checks.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = ms as u32;
    Some(ms)
}

/// Read a `verbose_json` transcription into ordered segments. A transcript with text but no
/// segments becomes one segment over the whole recording.
///
/// # Errors
///
/// [`ProviderError::ContentRefused`] when nothing was said, [`ProviderError::Malformed`] for a
/// body that is not the contract.
pub fn parse_transcript(value: &Value) -> ProviderResult<LabTranscript> {
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed("the transcript has no text"))?
        .trim()
        .to_owned();
    let duration_ms = value
        .get("duration")
        .or_else(|| value.pointer("/usage/seconds"))
        .and_then(Value::as_f64)
        .and_then(to_ms);
    let mut segments: Vec<TranscriptSegment> = value
        .get("segments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|segment| {
            let start_ms = to_ms(segment.get("start")?.as_f64()?)?;
            let end_ms = to_ms(segment.get("end")?.as_f64()?)?;
            let text = segment
                .get("text")?
                .as_str()?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let end_ms = duration_ms.map_or(end_ms, |limit| end_ms.min(limit));
            (!text.is_empty() && end_ms > start_ms).then_some(TranscriptSegment {
                start_ms,
                end_ms,
                text,
            })
        })
        .collect();
    segments.sort_by_key(|segment| (segment.start_ms, segment.end_ms));
    if segments.is_empty()
        && !text.is_empty()
        && let Some(end_ms) = duration_ms.filter(|ms| *ms > 0)
    {
        segments.push(TranscriptSegment {
            start_ms: 0,
            end_ms,
            text: text.clone(),
        });
    }
    if segments.is_empty() {
        return Err(ProviderError::ContentRefused {
            provider: PROVIDER,
            reason: "no speech was heard in the source".to_owned(),
        });
    }
    let words = parse_words(value, duration_ms);
    Ok(LabTranscript {
        text,
        language: value
            .get("language")
            .and_then(Value::as_str)
            .filter(|language| !language.is_empty())
            .map(str::to_owned),
        duration_ms,
        segments,
        words,
        cost_usd: value.pointer("/usage/cost").and_then(Value::as_f64),
        team_owned: false,
    })
}

/// The `words` of a `verbose_json` transcript, trimmed and in order. A word that overlaps the one
/// before starts where that one ends; a word with no length, no text or a time past the recording
/// is dropped. Bracketed sound tags (`[laughs]`) are not words a caption shows.
#[must_use]
pub fn parse_words(value: &Value, duration_ms: Option<u32>) -> Vec<WordTiming> {
    let mut words: Vec<WordTiming> = Vec::new();
    for word in value
        .get("words")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(text), Some(start), Some(end)) = (
            word.get("word")
                .or_else(|| word.get("text"))
                .and_then(Value::as_str),
            word.get("start").and_then(Value::as_f64).and_then(to_ms),
            word.get("end").and_then(Value::as_f64).and_then(to_ms),
        ) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() || (text.starts_with('[') && text.ends_with(']')) {
            continue;
        }
        let end = duration_ms.map_or(end, |limit| end.min(limit));
        let start = words.last().map_or(start, |last| start.max(last.end_ms));
        if end > start {
            words.push(WordTiming::new(text, start, end));
        }
    }
    words
}

/// Sentences from timed words, for a provider that gives words and no segments: a segment ends at
/// sentence punctuation or at a pause longer than [`SEGMENT_GAP_MS`].
#[must_use]
pub fn segments_from_words(words: &[WordTiming]) -> Vec<TranscriptSegment> {
    let mut segments: Vec<TranscriptSegment> = Vec::new();
    let mut open: Option<TranscriptSegment> = None;
    for word in words {
        if open
            .as_ref()
            .is_some_and(|current| word.start_ms.saturating_sub(current.end_ms) > SEGMENT_GAP_MS)
        {
            segments.extend(open.take());
        }
        let current = open.get_or_insert_with(|| TranscriptSegment {
            start_ms: word.start_ms,
            end_ms: word.end_ms,
            text: String::new(),
        });
        if !current.text.is_empty() {
            current.text.push(' ');
        }
        current.text.push_str(&word.text);
        current.end_ms = word.end_ms;
        if word.text.ends_with(['.', '!', '?']) {
            segments.extend(open.take());
        }
    }
    segments.extend(open);
    segments
}

/// A pause longer than this between words starts a new segment.
pub const SEGMENT_GAP_MS: u32 = 600;

/// The chat body a music model answers with a streamed track.
///
/// # Errors
///
/// [`ProviderError::Config`] for a model that is not a music model.
pub fn music_body(model: &CatalogModel, call: &MusicCall) -> ProviderResult<Value> {
    if model.kind != ModelKind::Music {
        return Err(ProviderError::Config("a music call needs a music model"));
    }
    let mut body = json!({
        "model": model.id,
        "stream": true,
        "modalities": ["audio", "text"],
        "messages": [{ "role": "user", "content": call.prompt }],
        "usage": { "include": true },
    });
    if let Some(seed) = call.seed.filter(|_| model.takes_param("seed")) {
        body["seed"] = Value::from(seed);
    }
    Ok(body)
}

/// Join the base64 audio of a streamed answer, and read its receipt and generation id.
///
/// # Errors
///
/// An error the stream carried, or [`ProviderError::Malformed`] when it carried no audio.
pub fn parse_audio_stream(body: &[u8]) -> ProviderResult<LabAudio> {
    let text = String::from_utf8_lossy(body);
    let mut chunks: Vec<String> = Vec::new();
    let mut cost = None;
    let mut id = None;
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(error) = chunk.get("error").filter(|error| !error.is_null()) {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the music model failed")
                .to_owned();
            return Err(ProviderError::ContentRefused {
                provider: PROVIDER,
                reason: message,
            });
        }
        if id.is_none() {
            id = chunk.get("id").and_then(Value::as_str).map(str::to_owned);
        }
        if let Some(found) = chunk.pointer("/usage/cost").and_then(Value::as_f64) {
            cost = Some(found);
        }
        for pointer in [
            "/choices/0/delta/audio/data",
            "/choices/0/message/audio/data",
        ] {
            if let Some(piece) = chunk.pointer(pointer).and_then(Value::as_str) {
                chunks.push(piece.to_owned());
            }
        }
    }
    if chunks.is_empty() {
        return Err(malformed("the stream carried no audio"));
    }
    // Chunks are usually encoded one by one; some upstreams split one string instead.
    let separately: Result<Vec<Vec<u8>>, _> =
        chunks.iter().map(|chunk| STANDARD.decode(chunk)).collect();
    let bytes = match separately {
        Ok(parts) => parts.concat(),
        Err(_) => STANDARD
            .decode(chunks.concat())
            .map_err(|error| malformed(format!("the audio was not base64: {error}")))?,
    };
    Ok(LabAudio {
        bytes: Bytes::from(bytes),
        pcm_rate: None,
        generation_id: id,
        cost_usd: cost,
        words: Vec::new(),
        team_owned: false,
    })
}

const TRANSLATE_SYSTEM: &str = "You translate the lines of a video's speech for a dub. Translate \
each line into the target language as a native speaker would say it, in the same tone. Keep \
names, brands and numbers. Each line has `maxChars`: the dub must be said in the time the \
original took, so keep the translation within it, shortening the wording rather than dropping \
meaning. Translate every line, one for one, by `id`. Add nothing else.";

/// The chat request that translates every line of a transcript in one call. Any chat provider
/// runs it: the router sends it to the connection that serves the translation model.
#[must_use]
pub fn translate_request(call: &TranslateCall) -> ChatRequest {
    let lines: Vec<Value> = call
        .lines
        .iter()
        .enumerate()
        .map(|(id, line)| json!({ "id": id, "text": line.text, "maxChars": line.max_chars }))
        .collect();
    let task = json!({
        "targetLanguage": call.language,
        "sourceLanguage": call.source_language,
        "lines": lines,
    });
    // About two tokens a character, with room for the JSON around them.
    let chars: u32 = call.lines.iter().map(|line| line.max_chars).sum();
    ChatRequest::new(ChatTask::LabPlanning)
        .with_system(TRANSLATE_SYSTEM)
        .with_user(task.to_string())
        .with_max_output_tokens(chars.saturating_mul(2).saturating_add(1_000))
        .with_schema(ChatSchema::new(
            TRANSLATION_SCHEMA,
            json!({
                "type": "object",
                "properties": {
                    "lines": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "integer" },
                                "text": { "type": "string" },
                            },
                            "required": ["id", "text"],
                        },
                    },
                },
                "required": ["lines"],
            }),
        ))
}

/// Read the translation: one line per line asked, by id.
///
/// # Errors
///
/// [`ProviderError::Malformed`] when the reply is not the schema or misses a line.
pub fn read_translation(reply: &Value, expected: usize) -> ProviderResult<Vec<String>> {
    let mut lines = vec![None; expected];
    for line in reply
        .get("lines")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(id), Some(text)) = (
            line.get("id").and_then(Value::as_u64),
            line.get("text").and_then(Value::as_str),
        ) else {
            continue;
        };
        if let Some(slot) = usize::try_from(id).ok().and_then(|id| lines.get_mut(id)) {
            *slot = Some(text.trim().to_owned());
        }
    }
    lines
        .into_iter()
        .collect::<Option<Vec<String>>>()
        .ok_or_else(|| malformed("the translation missed a line"))
}

/// Read `GET /generation?id=`: the generation's cost, once it has one.
#[must_use]
pub fn generation_cost(value: &Value) -> Option<f64> {
    value
        .pointer("/data/total_cost")
        .or_else(|| value.get("total_cost"))
        .and_then(Value::as_f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::catalog::Catalog;

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    fn sample() -> VoiceSample {
        VoiceSample {
            bytes: Bytes::from_static(b"RIFFxxxxWAVE"),
            content_type: "audio/wav",
            transcript: Some("Hello there.".to_owned()),
        }
    }

    #[test]
    fn a_speech_body_keeps_only_what_the_model_takes() {
        let eleven = model("elevenlabs/eleven-v4");
        let call = SpeechCall {
            model: eleven.id.clone(),
            text: "Ship it.".to_owned(),
            voice: Some("sarah".to_owned()),
            instructions: Some("warm".to_owned()),
            ..SpeechCall::default()
        };
        let body = speech_body(eleven, &call).expect("body");
        assert_eq!(body["input"], "Ship it.");
        assert_eq!(body["voice"], "sarah");
        assert_eq!(body["response_format"], "mp3");
        assert!(
            body.get("instructions").is_none(),
            "ElevenLabs reads no instructions"
        );

        let gemini = model("google/gemini-3.8-flash-tts");
        let body = speech_body(
            gemini,
            &SpeechCall {
                model: gemini.id.clone(),
                ..call.clone()
            },
        )
        .expect("body");
        assert_eq!(body["instructions"], "warm");
        assert_eq!(body["response_format"], "pcm", "Gemini answers in PCM only");
        assert!(speech_body(model("openai/whisper-1"), &call).is_err());
    }

    #[test]
    fn a_clone_sends_the_sample_inline_and_no_stock_voice() {
        let heygen = model("heygen/heygen-voice-1");
        let call = SpeechCall {
            model: heygen.id.clone(),
            text: "Hola a todos.".to_owned(),
            voice: Some("nadine".to_owned()),
            sample: Some(sample()),
            language: Some("es-ES".to_owned()),
            ..SpeechCall::default()
        };
        let body = speech_body(heygen, &call).expect("body");
        assert!(body.get("voice").is_none(), "the recording is the voice");
        assert_eq!(body["input_references"][0]["type"], "input_audio");
        assert!(
            body["input_references"][0]["input_audio"]["data"]
                .as_str()
                .is_some_and(|data| data.starts_with("data:audio/wav;base64,"))
        );
        assert_eq!(body["input_references"][1]["text"], "Hello there.");
        assert_eq!(body["provider"]["options"]["heygen"]["language"], "es");
        let fish = model("fish-audio/s2.1-pro");
        let body = speech_body(
            fish,
            &SpeechCall {
                model: fish.id.clone(),
                ..call
            },
        )
        .expect("body");
        assert!(
            body.get("provider").is_none(),
            "only HeyGen takes the language"
        );
    }

    #[test]
    fn turns_become_the_input_list() {
        let gemini = model("google/gemini-3.8-flash-tts");
        let call = SpeechCall {
            model: gemini.id.clone(),
            turns: vec![
                SpeechTurn {
                    text: "How's it going?".to_owned(),
                    voice: Some("Kore".to_owned()),
                    instructions: None,
                },
                SpeechTurn {
                    text: "Not bad.".to_owned(),
                    voice: Some("Puck".to_owned()),
                    instructions: Some("tired".to_owned()),
                },
            ],
            ..SpeechCall::default()
        };
        let body = speech_body(gemini, &call).expect("body");
        assert_eq!(body["input"][1]["voice"], "Puck");
        assert_eq!(body["input"][1]["instructions"], "tired");
    }

    #[test]
    fn a_speech_answer_says_how_to_read_it() {
        let mp3 = speech_audio(
            Bytes::from_static(b"ID3x"),
            Some("audio/mpeg"),
            Some("gen-1"),
            "mp3",
        )
        .expect("mp3");
        assert_eq!(mp3.pcm_rate, None);
        assert_eq!(mp3.generation_id.as_deref(), Some("gen-1"));
        let pcm = speech_audio(
            Bytes::from_static(b"\0\0"),
            Some("audio/pcm;rate=22050"),
            None,
            "pcm",
        )
        .expect("pcm");
        assert_eq!(pcm.pcm_rate, Some(22_050));
        assert!(speech_audio(Bytes::new(), None, None, "mp3").is_err());
    }

    #[test]
    fn a_transcription_asks_for_segments_and_reads_them_in_order() {
        let whisper = model("openai/whisper-large-v3-turbo");
        let call = TranscribeCall {
            model: whisper.id.clone(),
            audio: Bytes::from_static(b"ID3"),
            format: "mp3",
            language: Some("pt-BR".to_owned()),
            words: false,
        };
        let body = transcribe_body(whisper, &call).expect("body");
        assert_eq!(body["response_format"], "verbose_json");
        assert_eq!(body["timestamp_granularities"], json!(["segment"]));
        let worded = transcribe_body(
            whisper,
            &TranscribeCall {
                words: true,
                ..call.clone()
            },
        )
        .expect("body");
        assert_eq!(
            worded["timestamp_granularities"],
            json!(["word", "segment"])
        );
        assert_eq!(body["language"], "pt");
        assert!(
            transcribe_body(model("openai/gpt-4o-transcribe"), &call).is_err(),
            "no timestamps"
        );

        let parsed = parse_transcript(&json!({
            "text": " Hello there. This is a test.",
            "language": "en", "duration": 4.2,
            "segments": [
                { "start": 1.56, "end": 4.18, "text": " This is a test." },
                { "start": 0.27, "end": 1.23, "text": " Hello there." },
                { "start": 4.3, "end": 4.3, "text": " " }
            ],
            "usage": { "seconds": 4.2, "cost": 0.000_028 }
        }))
        .expect("parsed");
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[0].start_ms, 270);
        assert_eq!(parsed.segments[1].text, "This is a test.");
        assert_eq!(parsed.cost_usd, Some(0.000_028));
        assert_eq!(parsed.duration_ms, Some(4_200));
        assert!(parsed.words.is_empty(), "none were asked for");
        let whole = parse_transcript(&json!({ "text": "Hi.", "duration": 1.0 })).expect("one");
        assert_eq!(whole.segments[0].end_ms, 1_000);
        assert!(matches!(
            parse_transcript(&json!({ "text": "", "segments": [] })),
            Err(ProviderError::ContentRefused { .. })
        ));
    }

    #[test]
    fn a_music_stream_joins_its_audio_and_keeps_the_receipt() {
        let lyria = model("google/lyria-3-clip-preview");
        let body = music_body(
            lyria,
            &MusicCall {
                model: lyria.id.clone(),
                prompt: "lo-fi".to_owned(),
                seed: Some(7),
            },
        )
        .expect("body");
        assert_eq!(body["stream"], true);
        assert_eq!(body["seed"], 7);
        let first = STANDARD.encode(b"ID3\x04");
        let second = STANDARD.encode(b"rest");
        let stream = format!(
            "data: {{\"id\":\"gen-1\",\"choices\":[{{\"delta\":{{\"audio\":{{\"data\":\"{first}\"}}}}}}]}}\n\n\
             data: {{\"id\":\"gen-1\",\"choices\":[{{\"delta\":{{\"audio\":{{\"data\":\"{second}\"}}}}}}]}}\n\n\
             data: {{\"id\":\"gen-1\",\"choices\":[],\"usage\":{{\"cost\":0.04}}}}\n\ndata: [DONE]\n"
        );
        let audio = parse_audio_stream(stream.as_bytes()).expect("audio");
        assert_eq!(&audio.bytes[..], b"ID3\x04rest");
        assert_eq!(audio.cost_usd, Some(0.04));
        assert_eq!(audio.generation_id.as_deref(), Some("gen-1"));
        assert!(parse_audio_stream(b"data: [DONE]\n").is_err());
    }

    #[test]
    fn a_translation_comes_back_line_for_line() {
        let call = TranslateCall {
            model: "anthropic/claude-haiku-5.5".to_owned(),
            language: "Spanish (Spain) (es-ES)".to_owned(),
            source_language: Some("en".to_owned()),
            lines: vec![
                TranslateLine {
                    text: "Hello there.".to_owned(),
                    max_chars: 14,
                },
                TranslateLine {
                    text: "This is a test.".to_owned(),
                    max_chars: 40,
                },
            ],
        };
        let request = translate_request(&call);
        assert_eq!(
            request.schema.as_ref().map(|schema| schema.name.as_str()),
            Some(TRANSLATION_SCHEMA)
        );
        let task: Value = serde_json::from_str(&request.messages[0].content).expect("json");
        assert_eq!(task["lines"][1]["maxChars"], 40);
        let reply = json!({
            "lines": [{ "id": 1, "text": "Es una prueba." }, { "id": 0, "text": "Hola." }]
        });
        let translated = read_translation(&reply, 2).expect("lines");
        assert_eq!(translated, ["Hola.", "Es una prueba."]);
        assert!(read_translation(&reply, 3).is_err(), "a line is missing");
    }

    #[test]
    fn words_become_sentences_at_punctuation_and_pauses() {
        let words = [
            WordTiming::new("Hi", 0, 300),
            WordTiming::new("there.", 300, 700),
            WordTiming::new("So", 800, 1_000),
            WordTiming::new("then", 2_000, 2_300),
        ];
        let segments = segments_from_words(&words);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "Hi there.");
        assert_eq!((segments[1].start_ms, segments[1].end_ms), (800, 1_000));
        assert_eq!(segments[2].text, "then");
    }

    #[test]
    fn a_generation_lookup_reads_the_total_cost() {
        assert_eq!(
            generation_cost(&json!({ "data": { "total_cost": 7.75e-5 } })),
            Some(7.75e-5)
        );
        assert_eq!(generation_cost(&json!({ "data": {} })), None);
    }

    #[test]
    fn words_are_trimmed_ordered_and_kept_inside_the_recording() {
        let parsed = parse_transcript(&json!({
            "text": " Okay, two weeks [laughs]",
            "duration": 2.0,
            "segments": [{ "start": 0.0, "end": 2.0, "text": " Okay, two weeks" }],
            "words": [
                { "word": " Okay,", "start": 0.04, "end": 0.64 },
                { "word": " two", "start": 0.6, "end": 0.78 },
                { "word": " ", "start": 0.8, "end": 0.9 },
                { "word": "weeks", "start": 0.9, "end": 2.4 },
                { "word": "[laughs]", "start": 1.9, "end": 2.0 },
                { "word": "late", "start": 2.1, "end": 2.2 }
            ]
        }))
        .expect("parsed");
        assert_eq!(
            parsed.words,
            [
                WordTiming::new("Okay,", 40, 640),
                WordTiming::new("two", 640, 780),
                WordTiming::new("weeks", 900, 2_000),
            ]
        );
    }
}
