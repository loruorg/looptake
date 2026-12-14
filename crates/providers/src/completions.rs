//! Chat completions (`POST /chat/completions`) for any server with the OpenAI API: `OpenRouter`,
//! OpenAI, xAI, Ollama, vLLM, LM Studio. Structured output goes through `response_format`; the
//! reply is checked for a refusal and for JSON. [`Dialect`] holds what differs between servers.

use std::fmt;

use async_trait::async_trait;
use looptake_core::{ChatRequest, ChatSchema};
use serde::Deserialize;
use serde_json::Value;

use crate::chat::{
    ChatBackend, ChatCompletion, JsonCompletion, TokenUsage, model_accepts_sampling,
};
use crate::error::{ProviderError, ProviderResult};

/// Output ceiling for a structured (JSON) reply.
const JSON_MIN_OUTPUT_TOKENS: u32 = 8_000;

/// How a server speaks the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// `OpenRouter`: asks for the receipt (`usage.cost`) and marks the system prompt for
    /// Anthropic models' cache.
    OpenRouter,
    /// OpenAI's own API, which takes `max_completion_tokens`.
    OpenAi,
    /// Any other server: `max_tokens` and nothing more.
    Plain,
}

impl Dialect {
    /// The name failures are logged under.
    #[must_use]
    pub const fn provider(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter",
            Self::OpenAi | Self::Plain => "openai_compatible",
        }
    }
}

/// A client that posts JSON to the server and reads JSON back.
#[async_trait]
pub trait JsonPost: fmt::Debug + Send + Sync {
    /// `POST {base}{path}` with `body`.
    async fn post_json(&self, path: &str, body: &Value) -> ProviderResult<Value>;
}

#[async_trait]
impl JsonPost for crate::openrouter::OpenRouter {
    async fn post_json(&self, path: &str, body: &Value) -> ProviderResult<Value> {
        Self::post_json(self, path, body, false).await
    }
}

/// Chat completions on one server.
#[derive(Debug, Clone)]
pub struct CompletionsChat<C> {
    client: C,
    dialect: Dialect,
}

/// The `OpenRouter` chat.
pub type OpenRouterChat = CompletionsChat<crate::openrouter::OpenRouter>;

impl<C: JsonPost> CompletionsChat<C> {
    /// A chat on `client`, shaping requests for `dialect`.
    #[must_use]
    pub const fn new(client: C, dialect: Dialect) -> Self {
        Self { client, dialect }
    }

    fn malformed(&self, detail: impl Into<String>) -> ProviderError {
        ProviderError::Malformed {
            provider: self.dialect.provider(),
            detail: detail.into(),
        }
    }

    async fn call(
        &self,
        model: &str,
        request: &ChatRequest,
        schema: Option<&ChatSchema>,
    ) -> ProviderResult<ChatReply> {
        request
            .validate()
            .map_err(|err| ProviderError::Config(err.reason()))?;
        let body = request_body(self.dialect, request, model, schema);
        let value = self.client.post_json("/chat/completions", &body).await?;
        let reply: ChatReply =
            serde_json::from_value(value).map_err(|error| self.malformed(error.to_string()))?;
        let choice = reply
            .choice()
            .ok_or_else(|| self.malformed("the response had no choices"))?;
        if choice
            .message
            .refusal
            .as_deref()
            .is_some_and(|r| !r.is_empty())
            || choice.finish_reason.as_deref() == Some("content_filter")
        {
            return Err(ProviderError::ContentRefused {
                provider: self.dialect.provider(),
                reason: "the model declined to generate this content".to_owned(),
            });
        }
        Ok(reply)
    }
}

/// `anthropic/claude-sonnet-5` -> `claude-sonnet-5`.
fn bare_model(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

/// The request body.
pub(crate) fn request_body(
    dialect: Dialect,
    request: &ChatRequest,
    model: &str,
    schema: Option<&ChatSchema>,
) -> Value {
    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    if let Some(system) = &request.system {
        let mut part = serde_json::json!({"type": "text", "text": system});
        // Anthropic models cache on an explicit breakpoint; others cache automatically.
        if dialect == Dialect::OpenRouter && model.starts_with("anthropic/") {
            part["cache_control"] = serde_json::json!({"type": "ephemeral"});
        }
        messages.push(serde_json::json!({"role": "system", "content": [part]}));
    }
    for message in &request.messages {
        let content =
            if message.images.is_empty() {
                Value::String(message.content.clone())
            } else {
                let mut parts = vec![serde_json::json!({"type": "text", "text": message.content})];
                parts.extend(message.images.iter().map(
                    |url| serde_json::json!({"type": "image_url", "image_url": {"url": url}}),
                ));
                Value::Array(parts)
            };
        messages.push(serde_json::json!({
            "role": message.role.as_str(),
            "content": content,
        }));
    }

    // JSON in content runs longer than the same data as tool arguments, and a cut-off object is
    // useless, so structured replies get a higher ceiling. Unused tokens cost nothing.
    let max_tokens = if schema.is_some() {
        request.max_output_tokens.max(JSON_MIN_OUTPUT_TOKENS)
    } else {
        request.max_output_tokens
    };
    let mut body = serde_json::json!({ "model": model, "messages": messages });
    match dialect {
        Dialect::OpenRouter => {
            body["max_tokens"] = Value::from(max_tokens);
            // The receipt in `usage.cost`, which the feature is billed from.
            body["usage"] = serde_json::json!({"include": true});
        }
        Dialect::OpenAi => body["max_completion_tokens"] = Value::from(max_tokens),
        Dialect::Plain => body["max_tokens"] = Value::from(max_tokens),
    }
    if let Some(temperature) = request.temperature
        && model_accepts_sampling(bare_model(model))
    {
        body["temperature"] = serde_json::json!(temperature);
    }
    // Structured output through `response_format`: current Claude models refuse a forced
    // `tool_choice`. Non-strict, because strict mode needs every property required.
    if let Some(schema) = schema {
        let mut format = serde_json::json!({
            "name": schema.name,
            "strict": false,
            "schema": schema.schema,
        });
        if let Some(description) = &schema.description {
            format["description"] = Value::from(description.as_str());
        }
        body["response_format"] = serde_json::json!({"type": "json_schema", "json_schema": format});
    }
    body
}

#[async_trait]
impl<C: JsonPost> ChatBackend for CompletionsChat<C> {
    async fn complete(&self, model: &str, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        let reply = self.call(model, request, None).await?;
        let choice = reply
            .choice()
            .ok_or_else(|| self.malformed("the response had no choices"))?;
        let text = choice.message.text();
        if text.trim().is_empty() {
            return Err(self.malformed("the response contained no text"));
        }
        Ok(ChatCompletion {
            text,
            model: reply.model.clone(),
            stop_reason: choice.finish_reason.clone(),
            usage: reply.usage(),
        })
    }

    async fn complete_json(
        &self,
        model: &str,
        request: &ChatRequest,
    ) -> ProviderResult<JsonCompletion> {
        let schema = request.schema.as_ref().ok_or(ProviderError::Config(
            "a structured-output request needs a schema",
        ))?;
        let reply = self.call(model, request, Some(schema)).await?;
        let choice = reply
            .choice()
            .ok_or_else(|| self.malformed("the response had no choices"))?;
        // JSON in the message content; a tool call is accepted too, for servers that answer a
        // schema with one.
        let content = choice.message.text();
        let from_content = strip_fences(&content);
        let arguments = choice
            .message
            .tool_calls
            .iter()
            .find(|call| call.function.name == schema.name)
            .map(|call| call.function.arguments.as_str())
            .or_else(|| (!from_content.is_empty()).then_some(from_content));
        let Some(arguments) = arguments else {
            let detail = if choice.finish_reason.as_deref() == Some("length") {
                format!(
                    "the `{}` call was truncated by max_tokens ({}); raise it",
                    schema.name, request.max_output_tokens
                )
            } else {
                format!("the response contained no `{}` JSON", schema.name)
            };
            return Err(self.malformed(detail));
        };
        let value: Value = serde_json::from_str(arguments)
            .map_err(|error| self.malformed(format!("`{}` arguments: {error}", schema.name)))?;
        Ok(JsonCompletion {
            value,
            model: reply.model.clone(),
            usage: reply.usage(),
        })
    }
}

/// The JSON inside a reply that wrapped it in a Markdown code fence.
fn strip_fences(text: &str) -> &str {
    let trimmed = text.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let rest = rest.strip_prefix("json").unwrap_or(rest);
    rest.strip_suffix("```").unwrap_or(rest).trim()
}

#[derive(Debug, Deserialize)]
struct ChatReply {
    #[serde(default)]
    model: String,
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<WireUsage>,
}

impl ChatReply {
    fn choice(&self) -> Option<&Choice> {
        self.choices.first()
    }

    fn usage(&self) -> TokenUsage {
        let Some(usage) = &self.usage else {
            return TokenUsage::default();
        };
        let cached = usage
            .prompt_tokens_details
            .as_ref()
            .map_or(0, |details| details.cached_tokens);
        TokenUsage {
            input_tokens: usage.prompt_tokens.saturating_sub(cached),
            output_tokens: usage.completion_tokens,
            cache_read_input_tokens: cached,
            cache_creation_input_tokens: 0,
            cost_usd: usage.cost.unwrap_or(0.0),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Choice {
    #[serde(default)]
    message: Message,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Message {
    #[serde(default)]
    content: Option<Value>,
    #[serde(default)]
    refusal: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ToolCall>,
}

impl Message {
    /// `content` is a string, or an array of parts on some providers.
    fn text(&self) -> String {
        match &self.content {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect(),
            _ => String::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ToolCall {
    function: FunctionCall,
}

#[derive(Debug, Deserialize)]
struct FunctionCall {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct WireUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
    #[serde(default)]
    prompt_tokens_details: Option<PromptDetails>,
    /// The receipt, in USD. Language-model features are billed from it.
    #[serde(default)]
    cost: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct PromptDetails {
    #[serde(default)]
    cached_tokens: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::ChatTask;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::http::HttpTransport;
    use crate::openrouter::{OPENROUTER_REFERER, OPENROUTER_TITLE, OpenRouter};
    use crate::secret::ApiKey;

    fn client(server: &MockServer) -> OpenRouter {
        let entropy: std::sync::Arc<dyn looptake_core::Entropy> =
            std::sync::Arc::new(looptake_core::SeededEntropy::for_tests(5));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client builds")
            .with_retry(crate::http::RetryPolicy::for_tests());
        OpenRouter::new(transport, ApiKey::new("or-test").expect("key")).with_base_url(server.uri())
    }

    fn chat_request() -> ChatRequest {
        ChatRequest::new(ChatTask::CaptionBatch)
            .with_system("be brief")
            .with_user("hook")
    }

    #[test]
    fn the_chat_body_caches_the_system_prompt_for_anthropic_models() {
        let body = request_body(
            Dialect::OpenRouter,
            &chat_request(),
            "anthropic/claude-sonnet-5.5",
            None,
        );
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );
        assert_eq!(body["messages"][1]["content"], "hook");
        assert!(body.get("temperature").is_none(), "sonnet 5 rejects it");

        let other = request_body(Dialect::OpenRouter, &chat_request(), "openai/gpt-5.5", None);
        assert!(
            other["messages"][0]["content"][0]
                .get("cache_control")
                .is_none()
        );
        assert!(other.get("temperature").is_some());
    }

    #[test]
    fn an_image_turn_becomes_text_and_image_parts() {
        let request = chat_request().with_image("https://cdn.looptake.com/ref.jpg");
        let body = request_body(
            Dialect::OpenRouter,
            &request,
            "anthropic/claude-sonnet-5.5",
            None,
        );
        assert_eq!(body["messages"][1]["content"][0]["text"], "hook");
        assert_eq!(body["messages"][1]["content"][1]["type"], "image_url");
        assert_eq!(
            body["messages"][1]["content"][1]["image_url"]["url"],
            "https://cdn.looptake.com/ref.jpg"
        );
    }

    #[test]
    fn a_schema_becomes_a_json_schema_response_format() {
        let request = chat_request().with_schema(ChatSchema::new(
            "emit_brief",
            serde_json::json!({"type": "object"}),
        ));
        let body = request_body(
            Dialect::OpenRouter,
            &request,
            "anthropic/claude-sonnet-5.5",
            request.schema.as_ref(),
        );
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert_eq!(body["response_format"]["json_schema"]["name"], "emit_brief");
        assert!(
            body.get("tool_choice").is_none(),
            "claude refuses a forced tool choice"
        );
    }

    #[test]
    fn a_fenced_json_reply_is_unwrapped() {
        assert_eq!(strip_fences("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_fences("  {\"a\":1} "), "{\"a\":1}");
    }

    #[tokio::test]
    async fn a_json_completion_reads_the_message_content() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": "gen-2",
                "model": "anthropic/claude-sonnet-5.5",
                "choices": [{
                    "finish_reason": "stop",
                    "message": {"role": "assistant", "content": "{\"topic\":\"coffee\"}"}
                }],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5}
            })))
            .mount(&server)
            .await;
        let chat = OpenRouterChat::new(client(&server), Dialect::OpenRouter);
        let request = chat_request().with_schema(ChatSchema::new(
            "emit_brief",
            serde_json::json!({"type": "object"}),
        ));
        let reply = chat.complete_json("m", &request).await.expect("json");
        assert_eq!(reply.value["topic"], "coffee");
    }

    #[tokio::test]
    async fn a_json_completion_parses_the_function_arguments() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer or-test"))
            .and(header("x-title", OPENROUTER_TITLE))
            .and(header("http-referer", OPENROUTER_REFERER))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": "gen-1",
                "model": "anthropic/claude-sonnet-5.5",
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_1",
                            "type": "function",
                            "function": {"name": "emit_brief", "arguments": "{\"topic\":\"coffee\"}"}
                        }]
                    }
                }],
                "usage": {"prompt_tokens": 100, "completion_tokens": 20,
                          "prompt_tokens_details": {"cached_tokens": 80},
                          "cost": 0.000_42}
            })))
            .mount(&server)
            .await;

        let chat = OpenRouterChat::new(client(&server), Dialect::OpenRouter);
        let request = chat_request().with_schema(ChatSchema::new(
            "emit_brief",
            serde_json::json!({"type": "object"}),
        ));
        let reply = chat.complete_json("m", &request).await.expect("succeeds");
        assert_eq!(reply.value["topic"], "coffee");
        assert_eq!(reply.usage.input_tokens, 20);
        assert_eq!(reply.usage.cache_read_input_tokens, 80);
        assert_eq!(reply.usage.total_input(), 100);
        assert!(
            (reply.usage.cost_usd - 0.000_42).abs() < 1e-12,
            "the receipt a language-model feature is billed from"
        );
    }

    #[test]
    fn every_chat_body_asks_for_the_receipt() {
        let body = request_body(Dialect::OpenRouter, &chat_request(), "m", None);
        assert_eq!(body["usage"]["include"], true);
    }

    #[tokio::test]
    async fn a_text_completion_and_an_error_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "model": "m",
                "choices": [{"finish_reason": "stop", "message": {"content": "Stop scrolling."}}]
            })))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "error": {"code": 400, "message": "bad model"}
            })))
            .mount(&server)
            .await;

        let chat = OpenRouterChat::new(client(&server), Dialect::OpenRouter);
        let reply = chat.complete("m", &chat_request()).await.expect("text");
        assert_eq!(reply.text, "Stop scrolling.");
        let error = chat
            .complete("m", &chat_request())
            .await
            .expect_err("error body");
        assert!(
            matches!(error, ProviderError::Rejected { status: 400, .. }),
            "{error:?}"
        );
        assert!(!error.is_retriable());
    }

    #[tokio::test]
    async fn a_refusal_is_terminal() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "model": "m",
                "choices": [{"finish_reason": "stop", "message": {"content": "", "refusal": "no"}}]
            })))
            .mount(&server)
            .await;
        let chat = OpenRouterChat::new(client(&server), Dialect::OpenRouter);
        let error = chat
            .complete("m", &chat_request())
            .await
            .expect_err("refused");
        assert!(matches!(error, ProviderError::ContentRefused { .. }));
    }
}
