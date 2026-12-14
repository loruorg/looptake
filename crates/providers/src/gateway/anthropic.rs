//! Anthropic's Messages API: chat only.

use async_trait::async_trait;
use looptake_core::ProviderKind;
use looptake_core::catalog::CatalogModel;

use super::adapter::Adapter;
use crate::chat::{AnthropicChat, ChatBackend};
use crate::error::ProviderResult;
use crate::http::HttpTransport;
use crate::secret::ApiKey;

/// The Anthropic adapter.
#[derive(Debug)]
pub struct AnthropicAdapter {
    chat: AnthropicChat,
    transport: HttpTransport,
    base_url: String,
    key: ApiKey,
}

impl AnthropicAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        Self {
            chat: AnthropicChat::new(transport.clone(), key.clone()).with_base_url(base_url),
            transport,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
        }
    }
}

/// `anthropic/claude-sonnet-5.5` -> `claude-sonnet-5-5`: the catalog's chat ids name the vendor and
/// use dots; Anthropic's own ids do neither.
#[must_use]
pub fn anthropic_model(model: &str) -> Option<String> {
    model
        .strip_prefix("anthropic/")
        .filter(|bare| !bare.is_empty())
        .map(|bare| bare.replace('.', "-"))
}

#[async_trait]
impl Adapter for AnthropicAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    fn upstream(&self, _model: &CatalogModel) -> Option<String> {
        None
    }

    fn chat_upstream(&self, model: &str) -> Option<String> {
        anthropic_model(model)
    }

    async fn check(&self) -> ProviderResult<()> {
        let url = format!("{}/v1/models?limit=1", self.base_url);
        self.transport
            .send(ProviderKind::Anthropic.as_str(), |client| {
                client
                    .get(&url)
                    .header("x-api-key", self.key.expose())
                    .header("anthropic-version", crate::chat::ANTHROPIC_VERSION)
            })
            .await
            .map(|_| ())
    }

    fn chat(&self) -> Option<&dyn ChatBackend> {
        Some(&self.chat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_chat_id_becomes_anthropics_own() {
        assert_eq!(
            anthropic_model("anthropic/claude-sonnet-5.5").as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(
            anthropic_model("anthropic/claude-opus-5").as_deref(),
            Some("claude-opus-5")
        );
        assert_eq!(anthropic_model("openai/gpt-5.5"), None);
        assert_eq!(anthropic_model("anthropic/"), None);
    }
}
