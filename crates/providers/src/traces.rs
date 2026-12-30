//! Traces of the language-model calls, in mcpd: which feature asked, which model answered, the
//! tokens, the receipt, the time and the error.
//!
//! Never a prompt or an answer: they are the customer's words. Off until the operator sets a
//! project and its ingest key.

use looptake_core::ChatTask;
use mcpd_sdk::model::InputTokenDetails;
use mcpd_sdk::{Mcpd, SpanKind};

use crate::chat::TokenUsage;
use crate::error::{ProviderError, ProviderResult};

/// The mcpd project the traces go to.
pub const ENV_MCPD_PROJECT: &str = "LOOPTAKE_MCPD_PROJECT";
/// An ingest key of that project.
pub const ENV_MCPD_API_KEY: &str = "LOOPTAKE_MCPD_API_KEY";

const ENDPOINT: &str = "https://api.mcpd.sh";

/// Where language-model calls are traced. Nowhere by default.
#[derive(Clone, Default)]
pub struct Traces(Option<Mcpd>);

impl std::fmt::Debug for Traces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Traces").field(&self.0.is_some()).finish()
    }
}

impl Traces {
    /// Trace to `client`.
    #[must_use]
    pub const fn to(client: Mcpd) -> Self {
        Self(Some(client))
    }

    /// The project and the key of the environment, or no traces when neither is set.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when one is set without the other.
    pub fn from_env(service: &'static str) -> ProviderResult<Self> {
        let read = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        match (read(ENV_MCPD_PROJECT), read(ENV_MCPD_API_KEY)) {
            (None, None) => Ok(Self::default()),
            (Some(project), Some(key)) => {
                let config = mcpd_sdk::Config {
                    api_key: Some(key),
                    ..mcpd_sdk::Config::default()
                };
                Ok(Self::to(Mcpd::with_config(
                    config
                        .with_endpoint(ENDPOINT)
                        .with_project(project)
                        .with_service(service, None),
                )))
            }
            (None, Some(_)) => Err(ProviderError::Config("LOOPTAKE_MCPD_PROJECT is required")),
            (Some(_), None) => Err(ProviderError::Config("LOOPTAKE_MCPD_API_KEY is required")),
        }
    }

    /// Run one call and trace it. `read` takes the model and the usage out of the answer.
    pub async fn call<T>(
        &self,
        task: ChatTask,
        call: impl Future<Output = ProviderResult<T>>,
        read: impl FnOnce(&T) -> (&str, TokenUsage),
    ) -> ProviderResult<T> {
        let Some(client) = &self.0 else {
            return call.await;
        };
        let span = client.trace_of(format!("{task:?}"), SpanKind::ModelGeneration);
        let answer = call.await;
        match &answer {
            Ok(reply) => {
                let (model, usage) = read(reply);
                span.set_model(model, "")
                    .set_usage(tokens(usage))
                    .set_metadata(serde_json::json!({ "cost_usd": usage.cost_usd }));
            }
            Err(error) => {
                span.record_error(error);
            }
        }
        span.end();
        answer
    }
}

/// The counts in mcpd's shape, where the input count includes the cached tokens.
fn tokens(usage: TokenUsage) -> mcpd_sdk::TokenUsage {
    mcpd_sdk::TokenUsage {
        input_tokens: Some(usage.total_input().into()),
        output_tokens: Some(usage.output_tokens.into()),
        input_details: Some(InputTokenDetails {
            cache_read: Some(usage.cache_read_input_tokens.into()),
            cache_write: Some(usage.cache_creation_input_tokens.into()),
            ..InputTokenDetails::default()
        }),
        ..mcpd_sdk::TokenUsage::default()
    }
}

#[cfg(test)]
mod tests {
    use mcpd_sdk::testing::TestClient;

    use super::*;

    const USAGE: TokenUsage = TokenUsage {
        input_tokens: 900,
        output_tokens: 80,
        cache_read_input_tokens: 300,
        cache_creation_input_tokens: 0,
        cost_usd: 0.0021,
    };

    #[tokio::test]
    async fn a_call_is_traced_with_its_model_and_tokens_and_without_its_text() {
        let client = TestClient::new();
        let traces = Traces::to(client.client().clone());
        let answer = traces
            .call(
                ChatTask::ScriptWriting,
                async { Ok("A raccoon opens a cafe.".to_owned()) },
                |_| ("vendor/model", USAGE),
            )
            .await;
        assert_eq!(answer.as_deref(), Ok("A raccoon opens a cafe."));

        let span = client.span("ScriptWriting").await.expect("one call");
        let usage = span.usage.clone().expect("tokens");
        assert_eq!(usage.input_tokens, Some(1_200));
        assert_eq!(usage.output_tokens, Some(80));
        let sent = serde_json::to_string(&span).expect("a span");
        assert!(sent.contains("vendor/model"), "{sent}");
        assert!(!sent.contains("raccoon"), "{sent}");
    }

    #[tokio::test]
    async fn a_failed_call_is_traced_and_its_error_still_reaches_the_caller() {
        let client = TestClient::new();
        let traces = Traces::to(client.client().clone());
        let answer: ProviderResult<String> = traces
            .call(
                ChatTask::SafetyReview,
                async { Err(ProviderError::Config("no route")) },
                |_| ("", USAGE),
            )
            .await;
        assert_eq!(answer, Err(ProviderError::Config("no route")));
        assert!(client.span("SafetyReview").await.is_ok());
    }
}
