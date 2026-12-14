//! A scriptable adapter, for router tests and for an instance's tests that need a provider.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::catalog::CatalogModel;
use looptake_core::{Capability, ChatRequest, ProviderKind};

use super::adapter::{Adapter, Target};
use crate::chat::{ChatBackend, ChatCompletion, JsonCompletion, TokenUsage};
use crate::error::{ProviderError, ProviderResult};
use crate::lab::{
    FAKE_MP3, FAKE_MP4, FAKE_PNG, FakeLab, LabImage, LabImages, LabJobState, LabJobStatus,
    LabRequest,
};
use crate::lab_audio::{LabAudio, LabTranscript, MusicCall, SpeechCall, TranscribeCall};

/// An adapter that answers from memory. Each call is recorded as `"<call>:<upstream>"`.
#[derive(Debug)]
pub struct FakeAdapter {
    kind: ProviderKind,
    /// The catalog ids it serves. `None`: every model its kind can run.
    serves: Option<Vec<String>>,
    state: Mutex<FakeState>,
}

#[derive(Debug, Default)]
struct FakeState {
    calls: Vec<String>,
    errors: VecDeque<ProviderError>,
    jobs: u32,
}

impl FakeAdapter {
    #[must_use]
    pub fn new(kind: ProviderKind) -> Self {
        Self {
            kind,
            serves: None,
            state: Mutex::new(FakeState::default()),
        }
    }

    /// Serve only these catalog ids.
    #[must_use]
    pub fn serving(mut self, ids: &[&str]) -> Self {
        self.serves = Some(ids.iter().map(|id| (*id).to_owned()).collect());
        self
    }

    /// The next call fails with `error`.
    pub fn fail_next(&self, error: ProviderError) {
        self.lock().errors.push_back(error);
    }

    /// Every call, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.lock().calls.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, call: &str, upstream: &str) -> ProviderResult<()> {
        let mut state = self.lock();
        state.calls.push(format!("{call}:{upstream}"));
        state.errors.pop_front().map_or(Ok(()), Err)
    }
}

#[async_trait]
impl Adapter for FakeAdapter {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        let listed = self
            .serves
            .as_ref()
            .is_none_or(|ids| ids.contains(&model.id));
        (listed && self.kind.serves(Capability::of(model.kind))).then(|| model.id.clone())
    }

    fn chat_upstream(&self, model: &str) -> Option<String> {
        let listed = self
            .serves
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|id| id == model));
        (listed && self.kind.serves(Capability::Chat)).then(|| model.to_owned())
    }

    async fn check(&self) -> ProviderResult<()> {
        self.record("check", "")
    }

    fn chat(&self) -> Option<&dyn ChatBackend> {
        self.kind
            .serves(Capability::Chat)
            .then_some(self as &dyn ChatBackend)
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        self.record("images", target.upstream)?;
        let count = request.count.unwrap_or(1).max(1) as usize;
        Ok(LabImages {
            images: vec![
                LabImage {
                    bytes: Bytes::from_static(FAKE_PNG),
                    media_type: Some("image/png".to_owned()),
                };
                count
            ],
            cost_usd: Some(0.01),
            team_owned: false,
        })
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        _request: &LabRequest,
    ) -> ProviderResult<String> {
        self.record("submit", target.upstream)?;
        let mut state = self.lock();
        state.jobs += 1;
        Ok(format!("job-{}", state.jobs))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        self.record("poll", job)?;
        Ok(LabJobState {
            status: LabJobStatus::Succeeded,
            outputs: 1,
            cost_usd: Some(0.5),
            error: None,
            team_owned: false,
        })
    }

    async fn download_video(&self, job: &str, _index: usize) -> ProviderResult<Bytes> {
        self.record("download", job)?;
        Ok(Bytes::from_static(FAKE_MP4))
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        self.record("speak", target.upstream)?;
        Ok(LabAudio {
            bytes: Bytes::from_static(FAKE_MP3),
            pcm_rate: None,
            generation_id: Some("gen-1".to_owned()),
            cost_usd: None,
            words: if call.words {
                crate::openrouter::estimate_word_timings(&call.text, 1_000)
            } else {
                Vec::new()
            },
            team_owned: false,
        })
    }

    async fn transcribe(
        &self,
        target: Target<'_>,
        _call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        self.record("transcribe", target.upstream)?;
        Ok(FakeLab::default_transcript(Some(0.001)))
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        _call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        self.record("music", target.upstream)?;
        Ok(LabAudio {
            bytes: Bytes::from_static(FAKE_MP3),
            pcm_rate: None,
            generation_id: None,
            cost_usd: Some(0.04),
            words: Vec::new(),
            team_owned: false,
        })
    }

    async fn generation_cost(&self, id: &str) -> ProviderResult<Option<f64>> {
        self.record("cost", id)?;
        Ok(Some(0.02))
    }
}

#[async_trait]
impl ChatBackend for FakeAdapter {
    async fn complete(&self, model: &str, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        self.record("chat", model)?;
        Ok(ChatCompletion {
            text: format!("[{}] {model}", request.task),
            model: model.to_owned(),
            stop_reason: Some("stop".to_owned()),
            usage: TokenUsage::default(),
        })
    }

    async fn complete_json(
        &self,
        model: &str,
        _request: &ChatRequest,
    ) -> ProviderResult<JsonCompletion> {
        self.record("chat_json", model)?;
        Ok(JsonCompletion {
            value: serde_json::json!({ "lines": [{ "id": 0, "text": "hola" }] }),
            model: model.to_owned(),
            usage: TokenUsage::default(),
        })
    }
}

/// Builds a [`FakeAdapter`] of the record's kind for every connection.
#[derive(Debug, Default)]
pub struct FakeFactory {
    adapters:
        Mutex<std::collections::BTreeMap<looptake_core::ConnectionId, std::sync::Arc<FakeAdapter>>>,
}

impl FakeFactory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Use `adapter` for connection `id`.
    pub fn insert(&self, id: looptake_core::ConnectionId, adapter: std::sync::Arc<FakeAdapter>) {
        self.adapters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, adapter);
    }
}

impl super::build::AdapterFactory for FakeFactory {
    fn adapter(
        &self,
        record: &looptake_core::ConnectionRecord,
    ) -> Result<std::sync::Arc<dyn Adapter>, String> {
        let mut adapters = self.adapters.lock().unwrap_or_else(PoisonError::into_inner);
        let adapter = adapters
            .entry(record.id)
            .or_insert_with(|| std::sync::Arc::new(FakeAdapter::new(record.kind)));
        Ok(std::sync::Arc::clone(adapter) as std::sync::Arc<dyn Adapter>)
    }
}
