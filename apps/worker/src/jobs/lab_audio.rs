//! The Lab's sound items: speech, voice change, music and dubbing.
//!
//! Speech and music are one call each. Voice change and dubbing chain calls: the source is
//! transcribed, a dub's lines are translated by the chat model, and each line is spoken again (in
//! a stock voice, the caller's recording, or for a dub the original speaker's voice cloned from a
//! slice of the source), fitted to the time the original took and laid on one track. A clip gets
//! the track as its new sound; a dub that re-syncs lips gets a clip re-animated to it instead (see
//! [`super::lab_lips`]). The item is billed at the sum of the receipts plus the markup. A
//! speech answer carries no cost, so its receipt is looked up by generation id; a call whose
//! receipt never shows stands in at the provider's catalog price.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use looptake_core::catalog::{CatalogModel, DEFAULT_TRANSCRIBE_MODEL, QuoteInput, provider_usd};
use looptake_core::lab::{LabKind, SPEECH_CHARS_PER_SECOND, transcribe_usd, translate_usd};
use looptake_core::speech::WordTiming;
use looptake_core::{ChatTask, Language, ModelRole, TeamId};
use looptake_db::lab::{LabItem, LabRun};
use looptake_providers::{
    AudioType, LabAudio, MediaType, MusicCall, SpeechCall, SpeechTurn, TranscribeCall,
    TranscriptSegment, TranslateCall, TranslateLine, VoiceSample,
};
use looptake_render::ClipError;
use looptake_render::dub::{self, BED_DB, MAX_TEMPO};
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::lab_item::Produced;
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// How many times a speech call's receipt is looked up before its quote stands in.
pub const RECEIPT_TRIES: u64 = 5;

/// Lines closer than this are spoken in one call, so a sentence split by the transcriber keeps
/// its flow.
pub const JOIN_GAP_MS: u32 = 300;

/// The longest line made by joining, in milliseconds.
pub const MAX_LINE_MS: u32 = 12_000;

/// The longest slice of a source a voice is cloned from.
pub const MAX_SAMPLE_MS: u32 = 20_000;

/// A gap inside a cloning slice longer than this ends it: silence makes a poor sample.
const SAMPLE_GAP_MS: u32 = 1_000;

/// How much longer than its quote a source may run, in milliseconds, before the item is refused.
pub const SOURCE_SLACK_MS: u32 = 2_000;

/// Keeps two jobs' scratch directories apart when ids repeat (seeded test entropy).
static SCRATCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A scratch directory removed when dropped.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub(super) async fn new(context: &WorkerContext) -> WorkerResult<Self> {
        let n = SCRATCH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "looptake-lab-{}-{}-{n}",
            context.uuid(),
            std::process::id()
        ));
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| WorkerError::payload(format!("lab scratch dir: {e}")))?;
        Ok(Self(dir))
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[allow(clippy::needless_pass_by_value)]
pub(super) fn clip_error(error: ClipError) -> WorkerError {
    WorkerError::payload(format!("audio: {error}"))
}

pub(super) async fn write(path: &Path, bytes: &[u8]) -> WorkerResult<()> {
    tokio::fs::write(path, bytes)
        .await
        .map_err(|e| WorkerError::payload(format!("lab file: {e}")))
}

pub(super) async fn read(path: &Path) -> WorkerResult<Bytes> {
    tokio::fs::read(path)
        .await
        .map(Bytes::from)
        .map_err(|e| WorkerError::payload(format!("lab file: {e}")))
}

/// One call's share of the bill: the receipt the answer carried, else the generation id to look
/// it up by, and the catalog quote that stands in when no receipt shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Charge {
    pub(super) receipt: Option<f64>,
    pub(super) generation: Option<String>,
    pub(super) estimate: f64,
}

impl Charge {
    pub(super) fn of_audio(audio: &LabAudio, estimate: f64) -> Self {
        Self {
            receipt: audio.cost_usd,
            generation: audio.generation_id.clone(),
            estimate,
        }
    }
}

/// A generation's cost, looked up until the provider has recorded it.
async fn look_up(context: &WorkerContext, id: &str) -> Option<f64> {
    for attempt in 1..=RECEIPT_TRIES {
        match context.lab_models.generation_cost(id).await {
            Ok(Some(cost)) => return Some(cost),
            Err(error) if !error.is_retriable() => return None,
            Ok(None) | Err(_) => {}
        }
        if attempt < RECEIPT_TRIES {
            context.sleeper.sleep(Duration::from_secs(attempt)).await;
        }
    }
    None
}

/// The item's bill in USD: every receipt, with a quote standing in for one that never showed.
pub(super) async fn total(context: &WorkerContext, charges: &[Charge]) -> f64 {
    let mut usd = 0.0;
    for charge in charges {
        let found = match (charge.receipt, charge.generation.as_deref()) {
            (Some(receipt), _) => Some(receipt),
            (None, Some(id)) => look_up(context, id).await,
            (None, None) => None,
        };
        if found.is_none() {
            tracing::warn!(
                generation = charge.generation.as_deref(),
                estimate_usd = charge.estimate,
                "no receipt for a lab sound call; billed at its quote"
            );
        }
        usd += found.unwrap_or(charge.estimate);
    }
    usd
}

/// What `text` costs to say with `model`, at the provider's catalog price: a stand-in receipt,
/// so the markup is added once, at settlement.
pub(super) fn speech_quote(model: &CatalogModel, text: &str) -> f64 {
    provider_usd(
        model,
        &QuoteInput {
            characters: Some(u32::try_from(text.chars().count()).unwrap_or(u32::MAX)),
            ..QuoteInput::default()
        },
    )
}

/// Put an MP3 in our bucket and describe it: `{url, kind: "audio", seconds}`.
pub(super) async fn store_audio(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    mp3: Bytes,
    duration_ms: u32,
) -> WorkerResult<Value> {
    if AudioType::sniff(&mp3) != Some(AudioType::Mp3) {
        return Err(WorkerError::payload("the audio output is not an MP3"));
    }
    let digest = Sha256::digest(&mp3);
    let filename = format!("{}.mp3", super::hex(&digest));
    let key = StorageKey::new(
        team,
        run.workspace_id,
        ObjectKind::Render,
        item.id,
        &filename,
    )?;
    let options = PutOptions::for_key(&key).with_content_type(AudioType::Mp3.content_type())?;
    context.objects.put(&key, mp3, &options).await?;
    let url = super::render::reachable_url(context, &key).await?;
    Ok(json!({
        "url": url,
        "kind": "audio",
        "seconds": duration_ms.div_ceil(1_000).max(1),
    }))
}

/// A model's answer as an MP3 and its length: decoded to read the length, and re-encoded unless
/// it already is an MP3.
pub(super) async fn to_mp3(
    context: &WorkerContext,
    scratch: &Scratch,
    stem: &str,
    audio: &LabAudio,
) -> WorkerResult<(Bytes, u32)> {
    let found = if audio.pcm_rate.is_some() {
        None
    } else {
        AudioType::sniff(&audio.bytes)
    };
    let raw = scratch.path(&format!(
        "{stem}.{}",
        found.map_or("pcm", AudioType::extension)
    ));
    write(&raw, &audio.bytes).await?;
    let wav = scratch.path(&format!("{stem}.wav"));
    let duration_ms = context
        .clipper
        .decode_audio(&raw, audio.pcm_rate, &wav)
        .await
        .map_err(clip_error)?;
    if found == Some(AudioType::Mp3) {
        return Ok((audio.bytes.clone(), duration_ms));
    }
    let mp3 = scratch.path(&format!("{stem}.mp3"));
    context
        .clipper
        .encode_mp3(&wav, &mp3)
        .await
        .map_err(clip_error)?;
    Ok((read(&mp3).await?, duration_ms))
}

pub(super) fn text(run: &LabRun, key: &str) -> Option<String> {
    run.params[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Make one sound item.
pub(super) async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    match run.kind {
        LabKind::Speech => speech(context, team, run, item, model).await,
        LabKind::Music => music(context, team, run, item, model).await,
        LabKind::Voice | LabKind::Dub => respeak(context, team, run, item, model).await,
        other => Err(WorkerError::payload(format!(
            "a {other} item is not a sound item"
        ))),
    }
}

/// The turns of a multi-speaker run, each with a voice: the turn's own when the model lists it (or
/// lists none, so the voice is the provider's own id), else one per speaker from the model's
/// voices, in order of first appearance.
#[must_use]
pub fn turns_for(model: &CatalogModel, turns: &Value) -> Vec<SpeechTurn> {
    let voices = model.voices.as_deref().unwrap_or_default();
    let mut cast: Vec<(String, Option<String>)> = Vec::new();
    let mut next = voices.iter();
    turns
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|turn| {
            let text = turn["text"].as_str()?.trim();
            if text.is_empty() {
                return None;
            }
            let speaker = turn["speaker"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned();
            let asked = turn["voice"]
                .as_str()
                .filter(|voice| voices.is_empty() || model.has_voice(voice))
                .map(str::to_owned);
            let known = cast.iter().find(|(name, _)| *name == speaker);
            let voice = match (asked, known) {
                (Some(asked), Some(_)) => Some(asked),
                (None, Some((_, voice))) => voice.clone(),
                (asked, None) => {
                    let voice = asked.or_else(|| {
                        next.by_ref()
                            .find(|voice| {
                                !cast.iter().any(|(_, taken)| taken.as_ref() == Some(*voice))
                            })
                            .cloned()
                    });
                    cast.push((speaker, voice.clone()));
                    voice
                }
            };
            Some(SpeechTurn {
                text: text.to_owned(),
                voice,
                instructions: turn["instructions"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_owned),
            })
        })
        .collect()
}

/// A recording the caller sent to clone, as a mono WAV of at most [`MAX_SAMPLE_MS`].
async fn sample_from(
    context: &WorkerContext,
    scratch: &Scratch,
    url: &str,
) -> WorkerResult<VoiceSample> {
    let fetched = context.remote_media.fetch_sound(url).await?;
    let ext = fetched.audio.map_or("mp4", AudioType::extension).to_owned();
    let input = scratch.path(&format!("voice.{ext}"));
    write(&input, &fetched.bytes).await?;
    drop(fetched);
    let sample = scratch.path("voice-sample.wav");
    context
        .clipper
        .slice_audio(&input, 0, MAX_SAMPLE_MS, &sample)
        .await
        .map_err(clip_error)?;
    Ok(VoiceSample {
        bytes: read(&sample).await?,
        content_type: AudioType::Wav.content_type(),
        transcript: None,
    })
}

async fn speech(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let scratch = Scratch::new(context).await?;
    let sample = match text(run, "voiceUrl") {
        Some(url) if item.params["clone"] == true => {
            Some(sample_from(context, &scratch, &url).await?)
        }
        _ => None,
    };
    let turns = turns_for(model, &run.params["turns"]);
    let call = SpeechCall {
        model: model.id.clone(),
        text: run.prompt.clone(),
        voice: item.params["voice"].as_str().map(str::to_owned),
        instructions: text(run, "instructions"),
        turns,
        sample,
        language: None,
        words: false,
    };
    let audio = context.lab_models.speak(&call).await?;
    let said: String = if call.turns.is_empty() {
        call.text.clone()
    } else {
        call.turns.iter().map(|turn| turn.text.as_str()).collect()
    };
    let charge = Charge::of_audio(&audio, speech_quote(model, &said));
    let (mp3, duration_ms) = to_mp3(context, &scratch, "speech", &audio).await?;
    let output = store_audio(context, team, run, item, mp3, duration_ms).await?;
    Ok(Produced {
        outputs: vec![output],
        cost_usd: Some(total(context, &[charge]).await),
        transcript: None,
        team_owned: audio.team_owned,
    })
}

/// The text a music model is sent: the idea, then the style, tempo, key and length asked.
#[must_use]
pub fn music_prompt(run: &LabRun) -> String {
    let mut prompt = run.prompt.trim().to_owned();
    let mut add = |line: String| {
        prompt.push('\n');
        prompt.push_str(&line);
    };
    if let Some(style) = text(run, "style") {
        add(format!("Style: {style}."));
    }
    if let Some(bpm) = run.params["bpm"].as_u64() {
        add(format!("Tempo: {bpm} BPM."));
    }
    if let Some(key) = text(run, "key") {
        add(format!("Key: {key}."));
    }
    if let Some(seconds) = run.params["seconds"].as_u64() {
        add(format!("Length: {seconds} seconds."));
    }
    prompt
}

async fn music(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let scratch = Scratch::new(context).await?;
    let audio = context
        .lab_models
        .compose_music(&MusicCall {
            model: model.id.clone(),
            prompt: music_prompt(run),
            seed: item.seed.and_then(|seed| u64::try_from(seed).ok()),
        })
        .await?;
    // The provider's price: it stands in for a receipt, and settlement adds the markup.
    let estimate = provider_usd(
        model,
        &QuoteInput {
            count: Some(1),
            ..QuoteInput::default()
        },
    );
    let charge = Charge::of_audio(&audio, estimate);
    let (mp3, duration_ms) = to_mp3(context, &scratch, "music", &audio).await?;
    let output = store_audio(context, team, run, item, mp3, duration_ms).await?;
    Ok(Produced {
        outputs: vec![output],
        cost_usd: Some(total(context, &[charge]).await),
        transcript: None,
        team_owned: audio.team_owned,
    })
}

/// One line of speech to say again: where the original said it, and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
}

/// The transcript's segments as the lines to speak: segments closer than [`JOIN_GAP_MS`] are
/// joined while the line stays under [`MAX_LINE_MS`], so fewer calls say whole sentences.
#[must_use]
pub fn lines_of(segments: &[TranscriptSegment]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() || segment.end_ms <= segment.start_ms {
            continue;
        }
        if let Some(last) = lines.last_mut()
            && segment.start_ms.saturating_sub(last.end_ms) < JOIN_GAP_MS
            && segment.end_ms.saturating_sub(last.start_ms) <= MAX_LINE_MS
        {
            last.end_ms = last.end_ms.max(segment.end_ms);
            last.text.push(' ');
            last.text.push_str(text);
            continue;
        }
        lines.push(Line {
            start_ms: segment.start_ms,
            end_ms: segment.end_ms,
            text: text.to_owned(),
        });
    }
    lines
}

/// The stretch of the source a dub clones the speaker's voice from: the longest run of segments
/// with no gap over a second, at most [`MAX_SAMPLE_MS`], and what was said in it.
#[must_use]
pub fn clone_window(segments: &[TranscriptSegment]) -> Option<Line> {
    let mut best: Option<Line> = None;
    for (first, start) in segments.iter().enumerate() {
        let mut end_ms = start.end_ms;
        let mut said = vec![start.text.trim()];
        for (previous, segment) in segments[first..].iter().zip(&segments[first + 1..]) {
            if segment.start_ms.saturating_sub(previous.end_ms) > SAMPLE_GAP_MS
                || segment.end_ms.saturating_sub(start.start_ms) > MAX_SAMPLE_MS
            {
                break;
            }
            end_ms = segment.end_ms;
            said.push(segment.text.trim());
        }
        let end_ms = end_ms.min(start.start_ms.saturating_add(MAX_SAMPLE_MS));
        let span = end_ms.saturating_sub(start.start_ms);
        if best
            .as_ref()
            .is_none_or(|line| span > line.end_ms - line.start_ms)
        {
            best = Some(Line {
                start_ms: start.start_ms,
                end_ms,
                text: said.join(" "),
            });
        }
    }
    best.filter(|line| line.end_ms > line.start_ms)
}

/// The most characters a translated line may take: what can be said in the original's time at
/// [`MAX_TEMPO`].
#[must_use]
pub fn max_chars(line: &Line) -> u32 {
    let span = f64::from(line.end_ms.saturating_sub(line.start_ms));
    let chars = (span * f64::from(SPEECH_CHARS_PER_SECOND) * MAX_TEMPO / 1_000.0).ceil();
    // Non-negative and far below `u32::MAX` for any line under an hour.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let chars = chars as u32;
    chars.max(8)
}

/// Timed words for a line said from `start_ms` for `span_ms`, each word's share of the span
/// in proportion to its length.
#[must_use]
pub fn words_over(text: &str, start_ms: u32, span_ms: u32) -> Vec<WordTiming> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let total: usize = words.iter().map(|word| word.chars().count()).sum();
    if total == 0 {
        return Vec::new();
    }
    let total = u64::try_from(total).unwrap_or(u64::MAX);
    let mut seen = 0_u64;
    let at = |chars: u64| {
        let offset = u64::from(span_ms) * chars / total;
        start_ms.saturating_add(u32::try_from(offset).unwrap_or(span_ms))
    };
    words
        .into_iter()
        .map(|word| {
            let begin = at(seen);
            seen += u64::try_from(word.chars().count()).unwrap_or(0);
            WordTiming::new(word, begin, at(seen).max(begin + 1))
        })
        .collect()
}

/// A voice change or a dub item. See the module docs.
#[allow(clippy::too_many_lines)]
async fn respeak(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let dub = run.kind == LabKind::Dub;
    let lips = dub && run.params["resyncLips"] == true;
    if lips && item.provider_job_id.is_some() {
        // The dub was made and its lips submitted: finish those without paying for it again.
        return super::lab_lips::finish_dub(context, team, run, item).await;
    }
    let quoted = u32::try_from(run.params["seconds"].as_u64().unwrap_or(1)).unwrap_or(u32::MAX);
    let scratch = Scratch::new(context).await?;
    let url = text(run, "sourceVideoUrl")
        .or_else(|| text(run, "sourceAudioUrl"))
        .ok_or_else(|| WorkerError::payload("this run has no source"))?;

    // The source, and its sound as a small MP3 to transcribe.
    let fetched = context.remote_media.fetch_sound(&url).await?;
    let is_clip = fetched.is_video();
    let shape = is_clip.then(|| crate::probe::probe(&fetched.bytes));
    let ext = match fetched.audio {
        Some(audio) => audio.extension(),
        None => MediaType::sniff(&fetched.bytes).map_or("mp4", MediaType::extension),
    };
    let source = scratch.path(&format!("source.{ext}"));
    write(&source, &fetched.bytes).await?;
    drop(fetched);
    let heard = scratch.path("heard.mp3");
    let duration_ms = context
        .clipper
        .extract_audio(&source, &heard)
        .await
        .map_err(clip_error)?;
    if duration_ms > quoted.saturating_mul(1_000).saturating_add(SOURCE_SLACK_MS) {
        return Err(WorkerError::payload(format!(
            "the source is {} seconds long and this run was quoted for {quoted}; run it again \
             with `seconds` set to the source's length",
            duration_ms.div_ceil(1_000)
        )));
    }

    let source_language = text(run, "sourceLanguage");
    let transcript = context
        .lab_models
        .transcribe(&TranscribeCall {
            model: DEFAULT_TRANSCRIBE_MODEL.to_owned(),
            audio: read(&heard).await?,
            format: "mp3",
            language: source_language.clone(),
            words: false,
        })
        .await?;
    let mut charges = vec![Charge {
        receipt: transcript.cost_usd,
        generation: None,
        estimate: transcribe_usd(quoted),
    }];
    let lines = lines_of(&transcript.segments);
    if lines.is_empty() {
        return Err(WorkerError::payload("no speech was heard in the source"));
    }

    // A dub says the lines in the item's language.
    let language = item.params["language"].as_str().map(str::to_owned);
    let said: Vec<String> = match (dub, language.as_deref()) {
        (true, Some(tag)) => {
            let target = Language::parse(tag)
                .map_or_else(|| tag.to_owned(), |found| format!("{} ({tag})", found.name));
            let translation = context
                .lab_models
                .translate(&TranslateCall {
                    model: context
                        .models
                        .model_for(ModelRole::for_task(ChatTask::LabPlanning))
                        .unwrap_or_default(),
                    language: target,
                    source_language: source_language
                        .clone()
                        .or_else(|| transcript.language.clone()),
                    lines: lines
                        .iter()
                        .map(|line| TranslateLine {
                            text: line.text.clone(),
                            max_chars: max_chars(line),
                        })
                        .collect(),
                })
                .await?;
            charges.push(Charge {
                receipt: translation.cost_usd,
                generation: None,
                estimate: translate_usd(quoted),
            });
            translation.lines
        }
        (true, None) => return Err(WorkerError::payload("a dub item has no language")),
        (false, _) => lines.iter().map(|line| line.text.clone()).collect(),
    };

    // The voice: a stock one, the caller's recording, or the speaker's own.
    let sample = if item.params["clone"] == true {
        if dub {
            let window = clone_window(&transcript.segments)
                .ok_or_else(|| WorkerError::payload("no clean speech to clone a voice from"))?;
            let slice = scratch.path("speaker.wav");
            context
                .clipper
                .slice_audio(&source, window.start_ms, window.end_ms, &slice)
                .await
                .map_err(clip_error)?;
            Some(VoiceSample {
                bytes: read(&slice).await?,
                content_type: AudioType::Wav.content_type(),
                transcript: Some(window.text),
            })
        } else {
            let url = text(run, "voiceUrl")
                .ok_or_else(|| WorkerError::payload("a cloned voice needs `voiceUrl`"))?;
            Some(sample_from(context, &scratch, &url).await?)
        }
    } else {
        None
    };
    let voice = item.params["voice"].as_str().map(str::to_owned);
    let instructions = if dub { None } else { text(run, "instructions") };
    let speaks_in = if dub {
        language.clone()
    } else {
        source_language
    };

    // Each line spoken, fitted to its slot, and placed at its start.
    let mut pieces: Vec<(PathBuf, u32)> = Vec::with_capacity(lines.len());
    let mut words: Vec<WordTiming> = Vec::new();
    for (index, (line, say)) in lines.iter().zip(&said).enumerate() {
        if say.trim().is_empty() {
            continue;
        }
        let audio = context
            .lab_models
            .speak(&SpeechCall {
                model: model.id.clone(),
                text: say.clone(),
                voice: voice.clone(),
                instructions: instructions.clone(),
                turns: Vec::new(),
                sample: sample.clone(),
                language: speaks_in.clone(),
                words: false,
            })
            .await?;
        charges.push(Charge::of_audio(&audio, speech_quote(model, say)));
        let raw = scratch.path(&format!("line-{index}.raw"));
        write(&raw, &audio.bytes).await?;
        let decoded = scratch.path(&format!("line-{index}.wav"));
        let spoken_ms = context
            .clipper
            .decode_audio(&raw, audio.pcm_rate, &decoded)
            .await
            .map_err(clip_error)?;
        let room = lines
            .get(index + 1)
            .map_or(duration_ms, |next| next.start_ms)
            .saturating_sub(line.start_ms);
        let plan = dub::fit(spoken_ms, line.end_ms - line.start_ms, room);
        let fitted = scratch.path(&format!("line-{index}-fit.wav"));
        context
            .clipper
            .fit_audio(&decoded, plan, &fitted)
            .await
            .map_err(clip_error)?;
        pieces.push((fitted, line.start_ms));
        words.extend(words_over(say, line.start_ms, plan.out_ms));
    }

    // One track: a dub keeps the original underneath, a voice change replaces it.
    let track = scratch.path("track.wav");
    let bed = dub.then_some((source.as_path(), BED_DB));
    context
        .clipper
        .lay_track(&pieces, duration_ms, bed, &track)
        .await
        .map_err(clip_error)?;
    let mp3 = scratch.path("track.mp3");
    context
        .clipper
        .encode_mp3(&track, &mp3)
        .await
        .map_err(clip_error)?;
    let audio = store_audio(context, team, run, item, read(&mp3).await?, duration_ms).await?;

    let mut cost_usd = total(context, &charges).await;
    let mut outputs = Vec::with_capacity(2);
    if is_clip {
        let subtitles = if dub && run.params["subtitles"] == true {
            let shape = shape.unwrap_or_default();
            let ass = dub::subtitles_ass(
                &dub::cues_from_words(words),
                shape.width.unwrap_or(looptake_render::clip::CLIP_WIDTH),
                shape.height.unwrap_or(looptake_render::clip::CLIP_HEIGHT),
            );
            match ass {
                Some(ass) => {
                    let path = scratch.path("subtitles.ass");
                    write(&path, ass.as_bytes()).await?;
                    Some(path)
                }
                None => None,
            }
        } else {
            None
        };
        if lips {
            // The lips follow the new voice alone; the full track goes back on after.
            let voice = scratch.path("voice.wav");
            context
                .clipper
                .lay_track(&pieces, duration_ms, None, &voice)
                .await
                .map_err(clip_error)?;
            let dubbed = super::lab_lips::Dubbed {
                source: &source,
                voice: &voice,
                track: &mp3,
                audio: &audio,
                subtitles: subtitles.as_deref(),
                steps_usd: cost_usd,
            };
            let (clip, usd) =
                super::lab_lips::resync_dub(context, team, run, item, &scratch, dubbed).await?;
            outputs.push(clip);
            cost_usd = usd;
        } else {
            let clip = scratch.path("clip.mp4");
            context
                .clipper
                .replace_audio(&source, &track, subtitles.as_deref(), &clip)
                .await
                .map_err(clip_error)?;
            outputs.push(
                super::lab_item::store(
                    context,
                    team,
                    run.workspace_id,
                    item.id,
                    read(&clip).await?,
                    true,
                )
                .await?,
            );
        }
    }
    outputs.push(audio);
    Ok(Produced {
        outputs,
        cost_usd: Some(cost_usd),
        transcript: None,
        team_owned: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::jobs::lab_item::run as run_item;
    use crate::ports::LabJob;
    use looptake_core::catalog::Catalog;
    use looptake_db::lab::{ItemStatus, NewLabItem, NewLabRun};
    use looptake_providers::lab::FAKE_MP4;
    use looptake_providers::{FAKE_MP3, ReferenceKind};
    use uuid::Uuid;

    const CLIP: &str = "https://cdn.looptake.com/in/clip.mp4";
    const RECORDING: &str = "https://cdn.looptake.com/in/voice.mp3";

    /// One run of `kind` with one item on `model`, queued; 100 micro-USD quoted, 150 held.
    fn seed(h: &Harness, kind: LabKind, model: &str, params: Value, item_params: Value) -> Uuid {
        let run = NewLabRun {
            id: Uuid::from_u128(700),
            workspace_id: workspace(),
            kind,
            prompt: "Ship it on Friday.".to_owned(),
            draft: false,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params,
        }
        .row(h.now());
        let item = LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(701),
                run_id: run.id,
                model: model.to_owned(),
                tier: "*".to_owned(),
                seed: Some(9),
                quote_micros: 100,
                reserved_micros: 150,
                lane: looptake_core::Lane::Metered,
                params: item_params,
            },
            h.now(),
        );
        let id = item.id;
        h.store.seed_lab_item(team(), LabJob { run, item });
        id
    }

    fn lab_job(id: Uuid) -> looptake_db::jobs::Job {
        job(
            JobKind::LabItem,
            Some(team()),
            json!({ "labItemId": id, "release": { "kind": "lab_item", "refId": id } }),
        )
    }

    #[tokio::test]
    async fn speech_is_one_call_stored_as_an_mp3_and_billed_at_its_looked_up_receipt() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.004));
        let id = seed(
            &h,
            LabKind::Speech,
            "hexgrad/kokoro-82m",
            json!({ "instructions": "warm" }),
            json!({ "voice": "af_heart" }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("spoken");
        assert_eq!(result["costMicros"], 4_000);
        let calls = h.lab.speech_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].text, "Ship it on Friday.");
        assert_eq!(calls[0].voice.as_deref(), Some("af_heart"));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Succeeded);
        assert_eq!(row.outputs[0]["kind"], "audio");
        assert_eq!(row.outputs[0]["seconds"], 150);
        assert!(
            row.outputs[0]["url"]
                .as_str()
                .is_some_and(|url| url.contains(".mp3"))
        );
        assert_eq!(h.clipper.steps(), ["decode"], "an MP3 is stored as it came");
    }

    #[tokio::test]
    async fn pcm_speech_is_encoded_and_a_clone_sends_the_recording() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.002));
        h.remote_media.insert(RECORDING, FAKE_MP3);
        let id = seed(
            &h,
            LabKind::Speech,
            "heygen/heygen-voice-1",
            json!({ "voiceUrl": RECORDING }),
            json!({ "clone": true }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("spoken");
        let calls = h.lab.speech_calls();
        assert!(calls[0].voice.is_none());
        let sample = calls[0].sample.as_ref().expect("the recording");
        assert_eq!(sample.content_type, "audio/wav");
        assert_eq!(h.remote_media.fetched(), [RECORDING]);
        assert_eq!(
            h.clipper.steps(),
            ["slice 0-20000", "decode pcm", "mp3"],
            "PCM is read raw, then encoded"
        );
    }

    #[tokio::test]
    async fn a_missing_receipt_bills_the_quote_of_what_was_said() {
        let h = Harness::new();
        h.lab.set_cost(None);
        let id = seed(
            &h,
            LabKind::Speech,
            "elevenlabs/eleven-v4",
            json!({}),
            json!({ "voice": "george" }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("spoken");
        // 18 characters at $0.08 per 1,000.
        assert_eq!(result["costMicros"], 1_440);
        assert_eq!(
            h.sleeper.wait_count(),
            usize::try_from(RECEIPT_TRIES - 1).expect("small"),
            "looked up between every try"
        );
    }

    #[tokio::test]
    async fn music_asks_for_the_style_tempo_and_key_and_keeps_the_streamed_receipt() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.04));
        let id = seed(
            &h,
            LabKind::Music,
            "google/lyria-3-clip-preview",
            json!({ "style": "lo-fi, warm Rhodes", "bpm": 84, "key": "A minor", "seconds": 30 }),
            json!({}),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("composed");
        assert_eq!(result["costMicros"], 40_000);
        let call = &h.lab.music_calls()[0];
        assert_eq!(
            call.prompt,
            "Ship it on Friday.\nStyle: lo-fi, warm Rhodes.\nTempo: 84 BPM.\nKey: A minor.\nLength: 30 seconds."
        );
        assert_eq!(call.seed, Some(9));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "audio");
    }

    #[tokio::test]
    async fn a_voice_change_of_a_clip_replaces_its_sound_and_bills_every_receipt() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        h.remote_media.insert(CLIP, FAKE_MP4);
        let id = seed(
            &h,
            LabKind::Voice,
            "hexgrad/kokoro-82m",
            json!({ "sourceVideoUrl": CLIP, "seconds": 150, "instructions": "calm" }),
            json!({ "voice": "am_adam" }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("changed");
        // The transcript and two lines, plus the markup.
        assert_eq!(result["costMicros"], 30_000);
        let heard = &h.lab.transcriptions()[0];
        assert_eq!(heard.model, DEFAULT_TRANSCRIBE_MODEL);
        assert_eq!(heard.format, "mp3");
        let spoken: Vec<String> = h.lab.speech_calls().into_iter().map(|c| c.text).collect();
        assert_eq!(spoken, ["Hello there.", "This is a test."]);
        assert!(
            h.lab.translations().is_empty(),
            "a voice change keeps the words"
        );
        let steps = h.clipper.steps();
        assert_eq!(steps.iter().filter(|s| s.starts_with("fit ")).count(), 2);
        assert!(
            steps.contains(&"lay 2".to_owned()),
            "no original underneath: {steps:?}"
        );
        assert_eq!(steps.last().map(String::as_str), Some("mux"));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "video");
        assert_eq!(row.outputs[1]["kind"], "audio");
    }

    #[tokio::test]
    async fn a_dub_translates_clones_the_speaker_mixes_the_original_under_and_burns_subtitles() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        h.remote_media.insert(CLIP, FAKE_MP4);
        let id = seed(
            &h,
            LabKind::Dub,
            "fish-audio/s2.1-pro",
            json!({ "sourceVideoUrl": CLIP, "seconds": 150, "subtitles": true, "languages": ["es-ES"] }),
            json!({ "language": "es-ES", "clone": true }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("dubbed");
        // The transcript, the translation and two lines, plus the markup.
        assert_eq!(result["costMicros"], 40_000);
        let translation = &h.lab.translations()[0];
        assert_eq!(translation.language, "Spanish (Spain) (es-ES)");
        assert_eq!(translation.lines.len(), 2);
        assert_eq!(translation.lines[0].max_chars, 19);
        let calls = h.lab.speech_calls();
        assert_eq!(calls[0].text, "[Spanish (Spain) (es-ES)] Hello there.");
        assert_eq!(calls[0].language.as_deref(), Some("es-ES"));
        let sample = calls[1].sample.as_ref().expect("the speaker's voice");
        assert_eq!(
            sample.transcript.as_deref(),
            Some("Hello there. This is a test.")
        );
        let steps = h.clipper.steps();
        assert_eq!(steps[0], "slice 200-3800", "{steps:?}");
        assert!(steps.contains(&"lay 2 over the original".to_owned()));
        assert_eq!(steps.last().map(String::as_str), Some("mux+subtitles"));
    }

    #[tokio::test]
    async fn a_dub_of_a_recording_is_one_mp3() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        h.remote_media.insert(RECORDING, FAKE_MP3);
        let id = seed(
            &h,
            LabKind::Dub,
            "hexgrad/kokoro-82m",
            json!({ "sourceAudioUrl": RECORDING, "seconds": 150, "languages": ["fr-FR"] }),
            json!({ "language": "fr-FR", "voice": "ff_siwis" }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("dubbed");
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs.as_array().map(Vec::len), Some(1));
        assert_eq!(row.outputs[0]["kind"], "audio");
        assert!(
            h.lab
                .speech_calls()
                .iter()
                .all(|call| call.sample.is_none())
        );
        assert!(!h.clipper.steps().iter().any(|step| step.starts_with("mux")));
    }

    #[tokio::test]
    async fn a_source_longer_than_its_quote_fails_before_any_model_is_paid() {
        let h = Harness::new();
        h.remote_media.insert(RECORDING, FAKE_MP3);
        let id = seed(
            &h,
            LabKind::Voice,
            "hexgrad/kokoro-82m",
            json!({ "sourceAudioUrl": RECORDING, "seconds": 60 }),
            json!({ "voice": "am_adam" }),
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("too long");
        assert!(!error.is_retriable());
        assert!(error.to_string().contains("150 seconds"), "{error}");
        assert!(h.lab.transcriptions().is_empty());
        assert_eq!(
            h.store.lab_item_row(id).map(|row| row.status),
            Some(ItemStatus::Failed)
        );
    }

    #[tokio::test]
    async fn a_lipsync_sends_the_portrait_and_the_recording_as_references() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.3));
        let id = seed(
            &h,
            LabKind::Lipsync,
            "heygen/avatar-iv",
            json!({
                "firstFrame": "https://cdn.looptake.com/in/face.png",
                "audioUrl": RECORDING,
                "aspectRatio": "9:16",
                "seconds": 6
            }),
            json!({}),
        );
        run_item(&h.context, &lab_job(id)).await.expect("synced");
        let sent = &h.lab.requests()[0];
        assert!(
            sent.first_frame.is_none(),
            "a lip-sync model takes no frames"
        );
        assert_eq!(sent.seconds, None, "the recording sets the length");
        let kinds: Vec<ReferenceKind> = sent.references.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [ReferenceKind::Image, ReferenceKind::Audio]);
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "video");
    }

    fn segment(start_ms: u32, end_ms: u32, text: &str) -> TranscriptSegment {
        TranscriptSegment {
            start_ms,
            end_ms,
            text: text.to_owned(),
        }
    }

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    #[test]
    fn close_segments_join_into_lines_and_far_ones_stay_apart() {
        let lines = lines_of(&[
            segment(0, 1_000, "Hello"),
            segment(1_100, 2_000, " there."),
            segment(3_000, 4_000, "Next."),
            segment(4_000, 4_000, "empty"),
            segment(4_100, 16_500, "A long one."),
        ]);
        assert_eq!(
            lines,
            [
                Line {
                    start_ms: 0,
                    end_ms: 2_000,
                    text: "Hello there.".to_owned()
                },
                Line {
                    start_ms: 3_000,
                    end_ms: 4_000,
                    text: "Next.".to_owned()
                },
                Line {
                    start_ms: 4_100,
                    end_ms: 16_500,
                    text: "A long one.".to_owned()
                },
            ],
            "the last would make a line over twelve seconds"
        );
    }

    #[test]
    fn the_clone_slice_is_the_longest_unbroken_speech() {
        let window = clone_window(&[
            segment(0, 2_000, "Short."),
            segment(5_000, 9_000, "Then a"),
            segment(9_500, 14_000, "longer stretch."),
            segment(16_000, 17_000, "Apart."),
        ])
        .expect("a window");
        assert_eq!((window.start_ms, window.end_ms), (5_000, 14_000));
        assert_eq!(window.text, "Then a longer stretch.");
        let capped = clone_window(&[segment(0, 45_000, "One long take.")]).expect("a window");
        assert_eq!(capped.end_ms, MAX_SAMPLE_MS);
        assert!(clone_window(&[]).is_none());
    }

    #[test]
    fn a_translation_may_take_what_fits_at_the_fastest_tempo() {
        let line = Line {
            start_ms: 1_000,
            end_ms: 3_000,
            text: "x".to_owned(),
        };
        // Two seconds at 15 characters a second, sped up to 1.25.
        assert_eq!(max_chars(&line), 38);
        let tiny = Line {
            start_ms: 0,
            end_ms: 100,
            text: "x".to_owned(),
        };
        assert_eq!(max_chars(&tiny), 8);
    }

    #[test]
    fn words_share_their_lines_time_by_length() {
        let words = words_over("Hola a todos", 1_000, 1_000);
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].start_ms, 1_000);
        assert_eq!(words[1].start_ms, 1_400, "four of ten characters in");
        assert_eq!(words[2].end_ms, 2_000);
        assert!(words_over("  ", 0, 1_000).is_empty());
    }

    #[test]
    fn each_speaker_keeps_one_voice() {
        let gemini = model("google/gemini-3.8-flash-tts");
        let voices = gemini.voices.clone().expect("voices");
        let turns = turns_for(
            gemini,
            &json!([
                { "speaker": "Ana", "text": "Hi." },
                { "speaker": "Ben", "text": "Hey.", "instructions": "tired" },
                { "speaker": "Ana", "text": "Ready?" },
                { "speaker": "Cy", "text": "Me too.", "voice": "not-a-voice" },
                { "speaker": "Ben", "text": "  " }
            ]),
        );
        assert_eq!(turns.len(), 4, "a blank turn is dropped");
        assert_eq!(turns[0].voice.as_deref(), Some(voices[0].as_str()));
        assert_eq!(turns[1].voice.as_deref(), Some(voices[1].as_str()));
        assert_eq!(turns[2].voice, turns[0].voice);
        assert_eq!(turns[3].voice.as_deref(), Some(voices[2].as_str()));
        assert_eq!(turns[1].instructions.as_deref(), Some("tired"));
        let chosen = turns_for(
            gemini,
            &json!([{ "speaker": "Ana", "text": "Hi.", "voice": voices[4] }]),
        );
        assert_eq!(chosen[0].voice.as_deref(), Some(voices[4].as_str()));
    }
}
