//! The contract between the router and one provider kind.
//!
//! An adapter turns a normalized call (the Lab's request types) into its provider's calls, and
//! its answers back. It never chooses a model, a connection or a fallback: the router does. A
//! method an adapter does not override answers [`ProviderError::Unsupported`], which the router
//! treats as "try the next route".

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::catalog::CatalogModel;
use looptake_core::{Capability, ProviderKind};
use serde_json::Value;

use crate::chat::ChatBackend;
use crate::error::{ProviderError, ProviderResult};
use crate::lab::{LabImages, LabJobState, LabRequest};
use crate::lab_audio::{LabAudio, LabTranscript, MusicCall, SpeechCall, TranscribeCall};
use crate::trends::TrendReading;

/// One call's model: as the catalog describes it, and as the provider names it.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub model: &'a CatalogModel,
    /// The provider's id for the model: an endpoint, a model name, a version.
    pub upstream: &'a str,
    /// A workflow template, for a custom model on a ComfyUI connection.
    pub template: Option<&'a Value>,
}

/// The upstream ids a provider serves now, by capability. A capability with no list is unknown,
/// so its models are taken as served.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveModels(BTreeMap<Capability, BTreeSet<String>>);

impl LiveModels {
    /// Record what the provider lists for `capability`.
    pub fn insert(&mut self, capability: Capability, ids: impl IntoIterator<Item = String>) {
        self.0.insert(capability, ids.into_iter().collect());
    }

    /// Whether `upstream` may run as `capability`: listed, or the list is unknown.
    #[must_use]
    pub fn serves(&self, capability: Capability, upstream: &str) -> bool {
        self.0
            .get(&capability)
            .is_none_or(|ids| ids.contains(upstream))
    }

    /// Whether nothing is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Lowercase hex of `bytes`, for digests used as ids.
#[must_use]
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// The refusal for a capability an adapter does not have.
#[must_use]
pub const fn unsupported(kind: ProviderKind, capability: &'static str) -> ProviderError {
    ProviderError::Unsupported {
        provider: kind.as_str(),
        capability,
    }
}

/// One provider kind. See the module docs.
#[async_trait]
pub trait Adapter: Send + Sync + fmt::Debug {
    /// Which kind this is.
    fn kind(&self) -> ProviderKind;

    /// The provider's id for a catalog model, when this adapter knows the model. A route can name
    /// another id; this is the bundled default.
    fn upstream(&self, model: &CatalogModel) -> Option<String>;

    /// The provider's id for a chat model (`anthropic/claude-sonnet-5.5`), when it serves it.
    fn chat_upstream(&self, _model: &str) -> Option<String> {
        None
    }

    /// The chat models this connection offers on its own, for a default when the admin named
    /// none (a local server's models).
    fn chat_models(&self) -> Vec<String> {
        Vec::new()
    }

    /// The settings screen's "Test": one cheap authenticated call.
    async fn check(&self) -> ProviderResult<()>;

    /// What the provider serves now. Called in the background; never on a job's path.
    async fn live_models(&self) -> ProviderResult<LiveModels> {
        Ok(LiveModels::default())
    }

    /// The chat API, for a kind that has one.
    fn chat(&self) -> Option<&dyn ChatBackend> {
        None
    }

    /// Run an image model. A provider with a queue waits for the result here.
    async fn images(
        &self,
        _target: Target<'_>,
        _request: &LabRequest,
    ) -> ProviderResult<LabImages> {
        Err(unsupported(self.kind(), "images"))
    }

    /// Start a video, edit, upscale or avatar job. Returns the provider's job reference, which
    /// only this adapter reads back.
    async fn submit_video(
        &self,
        _target: Target<'_>,
        _request: &LabRequest,
    ) -> ProviderResult<String> {
        Err(unsupported(self.kind(), "video"))
    }

    /// Where a job is.
    async fn poll_video(&self, _job: &str) -> ProviderResult<LabJobState> {
        Err(unsupported(self.kind(), "video"))
    }

    /// The bytes of output `index` of a finished job.
    async fn download_video(&self, _job: &str, _index: usize) -> ProviderResult<Bytes> {
        Err(unsupported(self.kind(), "video"))
    }

    /// Stop a job, where the provider can. A provider with no cancel lets the job expire.
    async fn cancel_video(&self, _job: &str) -> ProviderResult<()> {
        Ok(())
    }

    /// Speak.
    async fn speak(&self, _target: Target<'_>, _call: &SpeechCall) -> ProviderResult<LabAudio> {
        Err(unsupported(self.kind(), "speech"))
    }

    /// Transcribe, with segment timestamps.
    async fn transcribe(
        &self,
        _target: Target<'_>,
        _call: &TranscribeCall,
    ) -> ProviderResult<LabTranscript> {
        Err(unsupported(self.kind(), "transcription"))
    }

    /// Make a music track.
    async fn compose_music(
        &self,
        _target: Target<'_>,
        _call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        Err(unsupported(self.kind(), "music"))
    }

    /// What a generation cost, for a provider that reports it after the answer.
    async fn generation_cost(&self, _id: &str) -> ProviderResult<Option<f64>> {
        Ok(None)
    }

    /// What is trending on `platform` this week, from a chat model that searches the web.
    async fn web_search(&self, _model: &str, _platform: &str) -> ProviderResult<Vec<TrendReading>> {
        Err(unsupported(self.kind(), "web search"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_capability_serves_everything_and_a_known_one_only_its_list() {
        let mut live = LiveModels::default();
        assert!(live.serves(Capability::Video, "kwaivgi/kling-v3.0-std"));
        live.insert(Capability::Video, ["bytedance/seedance-2.0".to_owned()]);
        assert!(live.serves(Capability::Video, "bytedance/seedance-2.0"));
        assert!(!live.serves(Capability::Video, "kwaivgi/kling-v3.0-std"));
        assert!(live.serves(Capability::Image, "openai/gpt-image-2"));
    }
}
