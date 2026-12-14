//! A stored connection to a live adapter: open the key, check the settings, pick the code.

use std::sync::Arc;

use looptake_core::providers::KeyRule;
use looptake_core::{ConnectionRecord, Entropy, ProviderKind};

use super::adapter::Adapter;
use super::anthropic::AnthropicAdapter;
use super::cloud::CloudAdapter;
use super::comfyui::ComfyUiAdapter;
use super::elevenlabs::ElevenLabsAdapter;
use super::fal::FalAdapter;
use super::gemini::GeminiAdapter;
use super::modelark::ModelArkAdapter;
use super::openai_compatible::{OpenAiClient, OpenAiCompatibleAdapter};
use super::openrouter::OpenRouterAdapter;
use super::replicate::ReplicateAdapter;
use super::settings::check_settings;
use crate::error::ProviderResult;
use crate::http::HttpTransport;
use crate::openrouter::OpenRouter;
use crate::seal::{SealPurpose, Sealer};
use crate::secret::ApiKey;

/// Turns a stored connection into a live adapter.
pub trait AdapterFactory: Send + Sync + std::fmt::Debug {
    /// The adapter for `record`, or why there is none, in words for the admin. Never holds the
    /// key.
    ///
    /// # Errors
    ///
    /// The reason.
    fn adapter(&self, record: &ConnectionRecord) -> Result<Arc<dyn Adapter>, String>;
}

/// Builds the real adapters. Holds the shared transport and the key that opens stored provider
/// keys.
#[derive(Debug, Clone)]
pub struct Builder {
    transport: HttpTransport,
    sealer: Sealer,
}

impl Builder {
    #[must_use]
    pub const fn new(transport: HttpTransport, sealer: Sealer) -> Self {
        Self { transport, sealer }
    }

    /// Seal a connection's key for storage, bound to the connection's id.
    ///
    /// # Errors
    ///
    /// [`crate::ProviderError::Config`] when sealing fails, which a well-formed key never does.
    pub fn seal(
        &self,
        record: &ConnectionRecord,
        key: &str,
        entropy: &dyn Entropy,
    ) -> ProviderResult<Vec<u8>> {
        self.sealer.seal_for(
            key,
            SealPurpose::ProviderSecret,
            record.id.as_uuid().as_bytes(),
            entropy,
        )
    }
}

impl AdapterFactory for Builder {
    fn adapter(&self, record: &ConnectionRecord) -> Result<Arc<dyn Adapter>, String> {
        let key = match &record.secret_sealed {
            Some(sealed) => {
                let opened = self
                    .sealer
                    .open_for(
                        sealed,
                        SealPurpose::ProviderSecret,
                        record.id.as_uuid().as_bytes(),
                    )
                    .map_err(|_| {
                        "the stored key does not open with this instance's LOOPTAKE_APP_KEY_V1"
                            .to_owned()
                    })?;
                Some(ApiKey::new(opened).map_err(|error| error.to_string())?)
            }
            None => None,
        };
        if record.kind.key_rule() == KeyRule::Required && key.is_none() {
            return Err(format!("{} needs an API key", record.kind.label()));
        }
        let base_url = record
            .base_url
            .as_deref()
            .or_else(|| record.kind.default_base_url())
            .ok_or_else(|| format!("{} needs a base URL", record.kind.label()))?;
        build(
            record.kind,
            &self.transport,
            base_url,
            key,
            &record.settings,
        )
    }
}

/// The adapter for one kind.
fn build(
    kind: ProviderKind,
    transport: &HttpTransport,
    base_url: &str,
    key: Option<ApiKey>,
    settings: &serde_json::Value,
) -> Result<Arc<dyn Adapter>, String> {
    check_settings(kind, settings).map_err(str::to_owned)?;
    let required = || {
        key.clone()
            .ok_or_else(|| format!("{} needs an API key", kind.label()))
    };
    Ok(match kind {
        ProviderKind::OpenRouter => Arc::new(OpenRouterAdapter::new(
            OpenRouter::new(transport.clone(), required()?).with_base_url(base_url),
        )),
        ProviderKind::Anthropic => Arc::new(AnthropicAdapter::new(
            transport.clone(),
            base_url,
            required()?,
        )),
        ProviderKind::OpenAiCompatible => Arc::new(OpenAiCompatibleAdapter::new(
            OpenAiClient::new(transport.clone(), base_url, key),
            serde_json::from_value(settings.clone()).map_err(|error| error.to_string())?,
        )),
        ProviderKind::Fal => Arc::new(FalAdapter::new(transport.clone(), base_url, required()?)),
        ProviderKind::ComfyUi => Arc::new(ComfyUiAdapter::new(transport.clone(), base_url, key)),
        ProviderKind::ElevenLabs => Arc::new(ElevenLabsAdapter::new(
            transport.clone(),
            base_url,
            required()?,
        )),
        ProviderKind::ModelArk => Arc::new(ModelArkAdapter::new(
            transport.clone(),
            base_url,
            required()?,
        )),
        ProviderKind::Gemini => {
            Arc::new(GeminiAdapter::new(transport.clone(), base_url, required()?))
        }
        ProviderKind::Replicate => Arc::new(ReplicateAdapter::new(
            transport.clone(),
            base_url,
            required()?,
        )),
        ProviderKind::LooptakeCloud => {
            Arc::new(CloudAdapter::new(transport.clone(), base_url, required()?))
        }
    })
}
