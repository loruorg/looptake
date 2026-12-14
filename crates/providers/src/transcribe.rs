//! Speech to text with timestamps, for clipping. The gateway runs it on the transcription model.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::{ProviderError, ProviderResult};

/// Audio to transcribe.
#[derive(Debug, Clone)]
pub struct TranscribeRequest {
    pub audio: Vec<u8>,
    /// `mp3` or `wav`.
    pub format: String,
    /// A hint. `None` lets the model detect it.
    pub language: Option<String>,
    /// Length of the audio, used to clamp what comes back.
    pub duration_ms: u32,
}

/// One timed stretch of speech.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
}

/// A whole transcript.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub segments: Vec<TranscriptSegment>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub model: String,
}

#[async_trait]
pub trait Transcriber: Send + Sync + fmt::Debug {
    /// # Errors
    ///
    /// The provider's, or [`ProviderError::Malformed`] when no usable segment came back.
    async fn transcribe(&self, request: &TranscribeRequest) -> ProviderResult<Transcript>;
}

/// Scripted answers, for tests.
#[derive(Debug, Default)]
pub struct FakeTranscriber {
    answers: Mutex<VecDeque<ProviderResult<Transcript>>>,
    calls: Mutex<Vec<TranscribeRequest>>,
}

impl FakeTranscriber {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, answer: ProviderResult<Transcript>) {
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(answer);
    }

    #[must_use]
    pub fn calls(&self) -> Vec<TranscribeRequest> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl Transcriber for FakeTranscriber {
    async fn transcribe(&self, request: &TranscribeRequest) -> ProviderResult<Transcript> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request.clone());
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Err(ProviderError::Config("no transcript was scripted")))
    }
}
