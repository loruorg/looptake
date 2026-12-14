//! Text to speech, with the word timings that drive karaoke captions.
//!
//! A provider must return timings; forced alignment over audio would not be deterministic across
//! machines. [`SpeechOutput::validate`] requires them to be monotonic, non-overlapping and inside
//! the clip. Grouping words into caption lines is a layout decision left to
//! `looptake_render::CaptionScript`.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use looptake_core::UsageKind;
use looptake_core::speech::{TimingError, WordTiming, validate_timings};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::error::{ProviderError, ProviderResult};

/// The short name this integration is logged under.
const PROVIDER: &str = "speech";

/// The longest voice-over we will ask for, in characters: about ten minutes of speech, matching
/// [`looptake_core::MAX_DECK_DURATION_MS`]. Longer is refused before it is billed.
pub const MAX_SCRIPT_CHARS: usize = 10_000;

/// A synthesised voice-over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechOutput {
    /// Where the audio is. Re-hosted before it lands in a deck.
    pub audio_url: String,
    /// The clip length.
    pub duration_ms: u32,
    /// Every word, in order.
    pub words: Vec<WordTiming>,
    /// The voice that spoke.
    pub voice_id: String,
    /// The model that synthesised.
    pub model: String,
}

impl SpeechOutput {
    /// What this voice-over uses, in micro-USD: fifteen-second units from [`UsageKind::TtsPer15s`],
    /// rounded up (16.2 s is two units).
    #[must_use]
    pub fn usage_micros(&self) -> i64 {
        UsageKind::TtsPer15s.cost(self.billable_units())
    }

    /// How many fifteen-second units this clip is billed as.
    #[must_use]
    pub const fn billable_units(&self) -> u32 {
        UsageKind::tts_units_for_seconds(self.duration_ms.div_ceil(1_000))
    }

    /// Check the timings are usable by the renderer.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Malformed`] describing the first violation. Terminal: a retry gives the
    /// same timings, and a clip whose captions cannot be drawn must not be charged.
    pub fn validate(&self) -> ProviderResult<()> {
        let malformed = |detail: String| ProviderError::Malformed {
            provider: PROVIDER,
            detail,
        };

        if self.audio_url.trim().is_empty() {
            return Err(malformed("the response has no audio url".to_owned()));
        }
        if self.duration_ms == 0 {
            return Err(malformed("the clip has zero duration".to_owned()));
        }
        if self.words.is_empty() {
            // No timings means no karaoke captions; do not silently degrade to block captions.
            return Err(malformed("the response carried no word timings".to_owned()));
        }

        // The per-word rules are `looptake_core`'s, the same ones the renderer applies, so this
        // cannot accept timings the renderer would reject.
        validate_timings(&self.words, Some(self.duration_ms))
            .map_err(|error| malformed(self.describe(&error)))
    }

    /// Name the offending word alongside the rule it broke; a timing fault is nearly always a word
    /// the synthesiser split or elided.
    fn describe(&self, error: &TimingError) -> String {
        let index = match error {
            TimingError::EmptyWord { index }
            | TimingError::OutOfOrder { index, .. }
            | TimingError::NegativeDuration { index, .. }
            | TimingError::PastEnd { index, .. } => *index,
        };
        match self.words.get(index) {
            Some(word) => format!("{error} (`{}`)", word.text),
            None => error.to_string(),
        }
    }
}

/// A voice the provider offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    /// The id passed back in a [`SpeechRequest`].
    pub id: String,
    /// The display name.
    pub name: String,
    /// BCP-47 language tag the voice is native to.
    pub language: String,
    /// Free-form descriptors: `"warm"`, `"narration"`, `"male"`.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A request to speak.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechRequest {
    /// The model id.
    pub model: String,
    /// The voice id.
    pub voice_id: String,
    /// BCP-47 language tag. Sent even when the voice implies one: it selects the accent.
    pub language: String,
    /// What to say.
    pub text: String,
    /// Speaking rate multiplier, `0.5`–`2.0`.
    pub speed: f32,
}

impl SpeechRequest {
    /// A request at normal speed.
    #[must_use]
    pub fn new(
        model: impl Into<String>,
        voice_id: impl Into<String>,
        language: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            model: model.into(),
            voice_id: voice_id.into(),
            language: language.into(),
            text: text.into(),
            speed: 1.0,
        }
    }

    /// Change the speaking rate.
    #[must_use]
    pub const fn with_speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// Check the request before it uses anything.
    pub fn validate(&self) -> ProviderResult<()> {
        if self.model.trim().is_empty() {
            return Err(ProviderError::Config("speech request has no model"));
        }
        if self.voice_id.trim().is_empty() {
            return Err(ProviderError::Config("speech request has no voice"));
        }
        if self.language.trim().is_empty() {
            return Err(ProviderError::Config("speech request has no language"));
        }
        if self.text.trim().is_empty() {
            return Err(ProviderError::Config("speech request has no text"));
        }
        if self.text.chars().count() > MAX_SCRIPT_CHARS {
            return Err(ProviderError::Config(
                "speech request is longer than a deck can be",
            ));
        }
        if !(0.5..=2.0).contains(&self.speed) {
            return Err(ProviderError::Config(
                "speech speed must be within 0.5..=2.0",
            ));
        }
        Ok(())
    }
}

/// Speech synthesis with word-level timings.
#[async_trait]
pub trait SpeechProvider: fmt::Debug + Send + Sync {
    /// The provider's short name.
    fn name(&self) -> &'static str;

    /// Speak.
    async fn synthesize(&self, request: &SpeechRequest) -> ProviderResult<SpeechOutput>;

    /// The voices on offer, for the influencer editor's voice picker.
    async fn voices(&self) -> ProviderResult<Vec<Voice>>;
}

// ---------------------------------------------------------------------------------------------
// The deterministic fake.
// ---------------------------------------------------------------------------------------------

/// Milliseconds a fake word occupies, before its per-character share.
const FAKE_WORD_BASE_MS: u32 = 140;
/// Milliseconds per character of a fake word.
const FAKE_WORD_CHAR_MS: u32 = 45;
/// Silence between fake words.
const FAKE_WORD_GAP_MS: u32 = 55;

/// An in-memory [`SpeechProvider`] whose timings are a pure function of the text, deterministic to
/// the millisecond so rendered-frame hash tests are possible.
#[derive(Debug, Default)]
pub struct FakeSpeechProvider {
    state: Mutex<FakeSpeechState>,
}

#[derive(Debug, Default)]
struct FakeSpeechState {
    failures: VecDeque<ProviderError>,
    requests: Vec<SpeechRequest>,
}

impl FakeSpeechProvider {
    /// An empty fake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Make the next call fail.
    pub fn push_error(&self, error: ProviderError) {
        self.lock().failures.push_back(error);
    }

    /// Everything this fake was asked to say.
    #[must_use]
    pub fn requests(&self) -> Vec<SpeechRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeSpeechState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl SpeechProvider for FakeSpeechProvider {
    fn name(&self) -> &'static str {
        "fake-speech"
    }

    async fn synthesize(&self, request: &SpeechRequest) -> ProviderResult<SpeechOutput> {
        request.validate()?;
        {
            let mut state = self.lock();
            state.requests.push(request.clone());
            if let Some(error) = state.failures.pop_front() {
                return Err(error);
            }
        }

        let mut cursor = 0_u32;
        let mut words = Vec::new();
        for token in request.text.split_whitespace() {
            let chars = u32::try_from(token.chars().count()).unwrap_or(u32::MAX);
            let span = FAKE_WORD_BASE_MS.saturating_add(chars.saturating_mul(FAKE_WORD_CHAR_MS));
            words.push(WordTiming::new(token, cursor, cursor + span));
            cursor = cursor + span + FAKE_WORD_GAP_MS;
        }

        let mut hasher = Sha256::new();
        hasher.update(request.voice_id.as_bytes());
        hasher.update(request.text.as_bytes());
        let digest = crate::image::hex_prefix(&hasher.finalize(), 8);

        let output = SpeechOutput {
            audio_url: format!("https://fake.looptake.test/speech/{digest}.mp3"),
            // Drop the trailing gap and add a short tail, so the clip ends after the last word.
            duration_ms: cursor.saturating_sub(FAKE_WORD_GAP_MS).saturating_add(120),
            words,
            voice_id: request.voice_id.clone(),
            model: request.model.clone(),
        };
        // The fake holds itself to the contract it fakes.
        output.validate()?;
        Ok(output)
    }

    /// A small catalogue shaped like the real one: two languages and both gender tags, because the
    /// influencer preview matches voices by gender tag and language prefix.
    async fn voices(&self) -> ProviderResult<Vec<Voice>> {
        Ok(vec![
            Voice {
                id: "voice_calm_en".to_owned(),
                name: "Calm (English)".to_owned(),
                language: "en-US".to_owned(),
                tags: vec![
                    "warm".to_owned(),
                    "narration".to_owned(),
                    "female".to_owned(),
                ],
            },
            Voice {
                id: "voice_steady_en".to_owned(),
                name: "Steady (English)".to_owned(),
                language: "en-GB".to_owned(),
                tags: vec!["measured".to_owned(), "male".to_owned()],
            },
            Voice {
                id: "voice_bright_es".to_owned(),
                name: "Bright (Spanish)".to_owned(),
                language: "es-ES".to_owned(),
                tags: vec!["energetic".to_owned(), "female".to_owned()],
            },
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(words: Vec<WordTiming>, duration_ms: u32) -> SpeechOutput {
        SpeechOutput {
            audio_url: "https://cdn/a.mp3".to_owned(),
            duration_ms,
            words,
            voice_id: "v".to_owned(),
            model: "m".to_owned(),
        }
    }

    #[test]
    fn overlapping_timings_are_a_contract_violation() {
        // An overlap makes two words active on one frame; a zero-length word divides by zero.
        let overlap = output(
            vec![WordTiming::new("a", 0, 500), WordTiming::new("b", 400, 900)],
            1_000,
        );
        assert!(overlap.validate().is_err());

        let zero = output(vec![WordTiming::new("a", 100, 100)], 1_000);
        assert!(zero.validate().is_err());

        let past_end = output(vec![WordTiming::new("a", 0, 1_500)], 1_000);
        assert!(past_end.validate().is_err());

        let good = output(
            vec![WordTiming::new("a", 0, 400), WordTiming::new("b", 400, 900)],
            1_000,
        );
        assert!(
            good.validate().is_ok(),
            "touching but not overlapping is fine"
        );
    }

    #[test]
    fn billing_rounds_seconds_and_units_up() {
        // 16.2 seconds is two units; truncation would give a unit away on nearly every generation.
        assert_eq!(
            output(vec![WordTiming::new("a", 0, 10)], 16_200).billable_units(),
            2
        );
        assert_eq!(
            output(vec![WordTiming::new("a", 0, 10)], 15_000).billable_units(),
            1
        );
        assert_eq!(
            output(vec![WordTiming::new("a", 0, 10)], 15_001).billable_units(),
            2
        );
        assert_eq!(
            output(vec![WordTiming::new("a", 0, 10)], 45_000).usage_micros(),
            115_002
        );
    }

    #[tokio::test]
    async fn the_fake_produces_valid_deterministic_timings() {
        let fake = FakeSpeechProvider::new();
        let request = SpeechRequest::new("tts-1", "v", "en-US", "Marketing that ships.");
        let first = fake.synthesize(&request).await.expect("ok");
        let second = fake.synthesize(&request).await.expect("ok");

        assert_eq!(
            first, second,
            "a frame-hash test depends on this being identical"
        );
        assert!(first.validate().is_ok());
        assert_eq!(first.words.len(), 3);
        assert!(
            first.duration_ms > first.words[2].end_ms,
            "the clip outlasts its last word"
        );
        assert_eq!(fake.requests().len(), 2);
    }

    #[test]
    fn a_request_is_validated_before_it_costs_usage() {
        assert!(SpeechRequest::new("m", "v", "en", "").validate().is_err());
        assert!(SpeechRequest::new("m", "", "en", "hi").validate().is_err());
        assert!(
            SpeechRequest::new("m", "v", "en", "hi")
                .with_speed(3.0)
                .validate()
                .is_err()
        );
        assert!(
            SpeechRequest::new("m", "v", "en", "x".repeat(MAX_SCRIPT_CHARS + 1))
                .validate()
                .is_err()
        );
    }
}
