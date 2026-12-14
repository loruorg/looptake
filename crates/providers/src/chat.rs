//! Text generation, against the Anthropic Messages API. The request shape is `looptake_core`'s
//! [`ChatRequest`](looptake_core::ChatRequest); this module owns the transport.
//!
//! Structured output forces a tool whose `input_schema` is the request's schema. One
//! `cache_control` breakpoint on the last system block caches tools and system prompt together, so
//! nothing volatile may enter `system`. [`model_accepts_sampling`] drops `temperature` where a 400.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use async_trait::async_trait;
use looptake_core::{ChatMessage, ChatRequest, ChatSchema, ChatTask, ModelRole};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::secret::ApiKey;

/// The Anthropic API root.
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";

/// The API version header value. Pinned, because it is the whole compatibility contract.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// The short name this integration is logged under.
const PROVIDER: &str = "anthropic";

/// Whether a model still accepts `temperature` / `top_p` / `top_k`. A deny-list, so a new model id
/// defaults to not sending parameters the 5-generation models reject with a `400`.
#[must_use]
pub fn model_accepts_sampling(model: &str) -> bool {
    const REMOVED_PREFIXES: [&str; 5] = [
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-fable-5",
        "claude-opus-4-7",
        "claude-opus-4-8",
    ];
    !REMOVED_PREFIXES
        .iter()
        .any(|prefix| model.starts_with(prefix))
}

/// Run [`ChatRequest::validate`] and report a broken invariant as a configuration error.
fn validate(request: &ChatRequest) -> ProviderResult<()> {
    request
        .validate()
        .map_err(|err| ProviderError::Config(err.reason()))
}

/// What a request cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct TokenUsage {
    /// Tokens processed at full price.
    #[serde(default)]
    pub input_tokens: u32,
    /// Tokens generated.
    #[serde(default)]
    pub output_tokens: u32,
    /// Tokens served from the prompt cache, at roughly a tenth of the input price.
    #[serde(default)]
    pub cache_read_input_tokens: u32,
    /// Tokens written to the prompt cache, at roughly 1.25× the input price.
    #[serde(default)]
    pub cache_creation_input_tokens: u32,
    /// The provider's receipt for the call, in USD. Zero when the provider states none.
    #[serde(default)]
    pub cost_usd: f64,
}

impl TokenUsage {
    /// Every input token, cached or not. `input_tokens` alone is the uncached remainder.
    #[must_use]
    pub const fn total_input(self) -> u32 {
        self.input_tokens
            .saturating_add(self.cache_read_input_tokens)
            .saturating_add(self.cache_creation_input_tokens)
    }

    /// Whether the prompt cache was read. A permanent zero means caching silently stopped working.
    #[must_use]
    pub const fn cache_was_read(self) -> bool {
        self.cache_read_input_tokens > 0
    }
}

/// A text answer.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatCompletion {
    /// Every text block, concatenated.
    pub text: String,
    /// The model that actually answered.
    pub model: String,
    /// Why generation ended.
    pub stop_reason: Option<String>,
    /// What it cost.
    pub usage: TokenUsage,
}

/// A schema-shaped answer.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonCompletion {
    /// The tool input, already validated against the schema by the provider.
    pub value: Value,
    /// The model that answered.
    pub model: String,
    /// What it cost.
    pub usage: TokenUsage,
}

/// Text generation. The only model port in the workspace; `crates/agent` builds a
/// [`looptake_core::ChatRequest`] and calls this.
#[async_trait]
pub trait ChatProvider: fmt::Debug + Send + Sync {
    /// The provider's short name, for logs and error attribution.
    fn name(&self) -> &'static str;

    /// Generate prose.
    ///
    /// # Errors
    ///
    /// [`ProviderError`]. No retries beyond [`HttpTransport`]'s policy: the caller owns the
    /// refund decision.
    async fn complete(&self, request: &ChatRequest) -> ProviderResult<ChatCompletion>;

    /// Generate a value matching the request's [`ChatSchema`].
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the request carries no schema, otherwise as
    /// [`Self::complete`].
    async fn complete_json(&self, request: &ChatRequest) -> ProviderResult<JsonCompletion>;
}

/// One provider's chat API, called with the provider's own model id. The router picks the
/// connection and the model for a [`ChatTask`] and calls this; nothing else does.
#[async_trait]
pub trait ChatBackend: fmt::Debug + Send + Sync {
    /// Generate prose with `model`.
    async fn complete(&self, model: &str, request: &ChatRequest) -> ProviderResult<ChatCompletion>;

    /// Generate a value matching the request's [`ChatSchema`] with `model`.
    async fn complete_json(
        &self,
        model: &str,
        request: &ChatRequest,
    ) -> ProviderResult<JsonCompletion>;
}

/// The schema a JSON call must carry. A runtime check, so there is only one request type.
fn required_schema(request: &ChatRequest) -> ProviderResult<&ChatSchema> {
    request.schema.as_ref().ok_or(ProviderError::Config(
        "a structured-output request needs a schema",
    ))
}

/// Nano-dollars in one US dollar, so receipts add up in an integer.
const NANOS_PER_USD: f64 = 1_000_000_000.0;

/// A chat provider that adds up the receipts of every call made through it.
///
/// Language-model features are billed at their receipt plus the markup: the caller wraps its
/// provider in a meter, runs the feature, and charges what [`Self::spent_usd`] says. A failed call
/// adds nothing.
#[derive(Debug)]
pub struct Metered<'a> {
    inner: &'a dyn ChatProvider,
    spent_nanos: AtomicU64,
    calls: AtomicU32,
}

impl<'a> Metered<'a> {
    /// Meter `inner`.
    #[must_use]
    pub fn new(inner: &'a dyn ChatProvider) -> Self {
        Self {
            inner,
            spent_nanos: AtomicU64::new(0),
            calls: AtomicU32::new(0),
        }
    }

    /// Every receipt so far, in USD.
    #[must_use]
    pub fn spent_usd(&self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "nano-dollars stay far below 2^52 for any real spend"
        )]
        let nanos = self.spent_nanos.load(Ordering::Relaxed) as f64;
        nanos / NANOS_PER_USD
    }

    /// Calls that answered.
    #[must_use]
    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::Relaxed)
    }

    fn add(&self, usage: TokenUsage) {
        let nanos = if usage.cost_usd.is_finite() && usage.cost_usd > 0.0 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "positive and finite, checked above; `as` saturates"
            )]
            let nanos = (usage.cost_usd * NANOS_PER_USD).ceil() as u64;
            nanos
        } else {
            0
        };
        self.spent_nanos.fetch_add(nanos, Ordering::Relaxed);
        self.calls.fetch_add(1, Ordering::Relaxed);
    }
}

#[async_trait]
impl ChatProvider for Metered<'_> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    async fn complete(&self, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        let reply = self.inner.complete(request).await?;
        self.add(reply.usage);
        Ok(reply)
    }

    async fn complete_json(&self, request: &ChatRequest) -> ProviderResult<JsonCompletion> {
        let reply = self.inner.complete_json(request).await?;
        self.add(reply.usage);
        Ok(reply)
    }
}

// ---------------------------------------------------------------------------------------------
// The real implementation.
// ---------------------------------------------------------------------------------------------

/// The Anthropic Messages API.
pub struct AnthropicChat {
    transport: HttpTransport,
    base_url: String,
    api_key: ApiKey,
}

impl fmt::Debug for AnthropicChat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnthropicChat")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl AnthropicChat {
    /// A client against the real API.
    #[must_use]
    pub fn new(transport: HttpTransport, api_key: ApiKey) -> Self {
        Self {
            transport,
            base_url: ANTHROPIC_BASE_URL.to_owned(),
            api_key,
        }
    }

    /// A client against another origin — a test double, or a gateway.
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        let base = base_url.into();
        base.trim_end_matches('/').clone_into(&mut self.base_url);
        self
    }

    /// Build the wire body. Separated from the call so its shape is testable without a server.
    fn body(request: &ChatRequest, model: &str, schema: Option<&ChatSchema>) -> Value {
        let mut body = serde_json::json!({
            "model": model,
            "max_tokens": request.max_output_tokens,
            "messages": request.messages.iter().map(|message| {
                let mut content = vec![serde_json::json!({"type": "text", "text": message.content})];
                content.extend(message.images.iter().map(|url| serde_json::json!({
                    "type": "image",
                    "source": {"type": "url", "url": url},
                })));
                serde_json::json!({"role": message.role.as_str(), "content": content})
            }).collect::<Vec<_>>(),
        });

        if let Some(system) = &request.system {
            // The single cache breakpoint. Render order is tools → system → messages, so this
            // caches the tool schema and the brand context together.
            body["system"] = Value::Array(vec![serde_json::json!({
                "type": "text",
                "text": system,
                "cache_control": {"type": "ephemeral"},
            })]);
        }

        if let Some(temperature) = request.temperature
            && model_accepts_sampling(model)
        {
            body["temperature"] = serde_json::json!(temperature);
        }

        if let Some(schema) = schema {
            let mut tool = serde_json::json!({
                "name": schema.name,
                "input_schema": schema.schema,
            });
            if let Some(description) = &schema.description {
                tool["description"] = Value::from(description.as_str());
            }
            body["tools"] = Value::Array(vec![tool]);
            // Forced, not `auto`: otherwise the model may answer in prose and the parse fails.
            body["tool_choice"] = serde_json::json!({"type": "tool", "name": schema.name});
        }

        body
    }

    /// Issue the call and decode the envelope.
    async fn call(
        &self,
        model: &str,
        request: &ChatRequest,
        schema: Option<&ChatSchema>,
    ) -> ProviderResult<Reply> {
        validate(request)?;
        let body = Self::body(request, model, schema);
        let url = format!("{}/v1/messages", self.base_url);

        let response: Reply = self
            .transport
            .send_json(PROVIDER, |client| {
                client
                    .post(&url)
                    .header("x-api-key", self.api_key.expose())
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .json(&body)
            })
            .await?;

        if response.stop_reason.as_deref() == Some("refusal") {
            // A refusal is a successful HTTP call with no usable content: terminal, the usage goes back.
            return Err(ProviderError::ContentRefused {
                provider: PROVIDER,
                reason: "the model declined to generate this content".to_owned(),
            });
        }
        Ok(response)
    }
}

#[async_trait]
impl ChatBackend for AnthropicChat {
    async fn complete(&self, model: &str, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        let reply = self.call(model, request, None).await?;
        let text = reply.text();
        if text.trim().is_empty() {
            return Err(ProviderError::Malformed {
                provider: PROVIDER,
                detail: "the response contained no text block".to_owned(),
            });
        }
        Ok(ChatCompletion {
            text,
            model: reply.model,
            stop_reason: reply.stop_reason,
            usage: reply.usage,
        })
    }

    async fn complete_json(
        &self,
        model: &str,
        request: &ChatRequest,
    ) -> ProviderResult<JsonCompletion> {
        let schema = required_schema(request)?;
        let reply = self.call(model, request, Some(schema)).await?;

        let Some(input) = reply.tool_input(&schema.name) else {
            // Separate the two causes: a prompt problem versus a `max_tokens` budget problem.
            let detail = if reply.stop_reason.as_deref() == Some("max_tokens") {
                format!(
                    "the `{}` tool call was truncated by max_tokens ({}); raise it",
                    schema.name, request.max_output_tokens
                )
            } else {
                format!("the response contained no `{}` tool call", schema.name)
            };
            return Err(ProviderError::Malformed {
                provider: PROVIDER,
                detail,
            });
        };

        Ok(JsonCompletion {
            value: input,
            model: reply.model,
            usage: reply.usage,
        })
    }
}

/// The Messages API response envelope.
#[derive(Debug, Deserialize)]
struct Reply {
    #[serde(default)]
    model: String,
    #[serde(default)]
    content: Vec<ReplyBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: TokenUsage,
}

impl Reply {
    fn text(&self) -> String {
        let mut out = String::new();
        for block in &self.content {
            if let ReplyBlock::Text { text } = block {
                out.push_str(text);
            }
        }
        out
    }

    fn tool_input(&self, name: &str) -> Option<Value> {
        self.content.iter().find_map(|block| match block {
            ReplyBlock::ToolUse { name: found, input } if found == name => Some(input.clone()),
            _ => None,
        })
    }
}

/// A content block. `Other` absorbs block types we do not consume — thinking blocks, server tool
/// results — so a model that starts emitting one does not turn every response into a parse error.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ReplyBlock {
    Text {
        text: String,
    },
    ToolUse {
        name: String,
        input: Value,
    },
    #[serde(other)]
    Other,
}

// ---------------------------------------------------------------------------------------------
// The deterministic fake.
// ---------------------------------------------------------------------------------------------

/// What a fake was asked for, so a test can assert on the prompt rather than on the answer.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedChat {
    /// Which prompt asked.
    pub task: ChatTask,
    /// The model the catalog resolved for it, which no call site named.
    pub model: String,
    /// The system prompt.
    pub system: Option<String>,
    /// The turns.
    pub messages: Vec<ChatMessage>,
    /// The output ceiling.
    pub max_output_tokens: u32,
    /// The sampling temperature the task asked for.
    pub temperature: Option<f32>,
    /// The schema name, when this was a structured-output call.
    pub schema: Option<String>,
}

/// An in-memory [`ChatProvider`] with no network and no randomness. Replies are queued per
/// [`ChatTask`], so a step that calls the wrong prompt cannot consume another step's reply. It
/// still runs [`ChatRequest::validate`], as the real provider does.
#[derive(Debug, Default)]
pub struct FakeChatProvider {
    state: Mutex<FakeState>,
}

#[derive(Debug, Default)]
struct FakeState {
    text: BTreeMap<ChatTask, VecDeque<ProviderResult<String>>>,
    json: BTreeMap<ChatTask, VecDeque<ProviderResult<Value>>>,
    calls: Vec<RecordedChat>,
}

impl FakeChatProvider {
    /// An empty fake. It names each call's model as the router would with no admin choice.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn model(task: ChatTask) -> String {
        ModelRole::for_task(task)
            .preferred()
            .first()
            .map_or_else(String::new, |model| (*model).to_owned())
    }

    /// Queue the next prose answer for `task`.
    pub fn push_text(&self, task: ChatTask, text: impl Into<String>) {
        self.lock()
            .text
            .entry(task)
            .or_default()
            .push_back(Ok(text.into()));
    }

    /// Queue the next JSON answer for `task`.
    pub fn push_json(&self, task: ChatTask, value: Value) {
        self.lock()
            .json
            .entry(task)
            .or_default()
            .push_back(Ok(value));
    }

    /// Queue the next JSON answer from a serialisable fixture.
    pub fn push_json_from<T: Serialize>(&self, task: ChatTask, value: &T) {
        let encoded = serde_json::to_value(value).unwrap_or_else(
            |err| serde_json::json!({"_fixtureSerialisationFailed": err.to_string()}),
        );
        self.push_json(task, encoded);
    }

    /// Queue a failure for the next prose call — the only way to test the refund path.
    pub fn push_text_error(&self, task: ChatTask, error: ProviderError) {
        self.lock()
            .text
            .entry(task)
            .or_default()
            .push_back(Err(error));
    }

    /// Queue a failure for the next JSON call.
    pub fn push_json_error(&self, task: ChatTask, error: ProviderError) {
        self.lock()
            .json
            .entry(task)
            .or_default()
            .push_back(Err(error));
    }

    /// Everything that was asked, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<RecordedChat> {
        self.lock().calls.clone()
    }

    /// How many calls were made.
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.lock().calls.len()
    }

    /// The most recent call.
    #[must_use]
    pub fn last_call(&self) -> Option<RecordedChat> {
        self.lock().calls.last().cloned()
    }

    /// The first call made for `task`, which is what the snapshot tests render.
    #[must_use]
    pub fn call_for(&self, task: ChatTask) -> Option<RecordedChat> {
        self.lock()
            .calls
            .iter()
            .find(|call| call.task == task)
            .cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        // Poison recovery: the critical section cannot panic, so poisoning only means an unrelated
        // assertion failed.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn record(&self, request: &ChatRequest) {
        let recorded = RecordedChat {
            task: request.task,
            model: Self::model(request.task),
            system: request.system.clone(),
            messages: request.messages.clone(),
            max_output_tokens: request.max_output_tokens,
            temperature: request.temperature,
            schema: request.schema.as_ref().map(|schema| schema.name.clone()),
        };
        self.lock().calls.push(recorded);
    }
}

/// The receipt every fake call reports.
pub const FAKE_CALL_USD: f64 = 0.002;

#[async_trait]
impl ChatProvider for FakeChatProvider {
    fn name(&self) -> &'static str {
        "fake-chat"
    }

    async fn complete(&self, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        validate(request)?;
        self.record(request);
        let scripted = self
            .lock()
            .text
            .get_mut(&request.task)
            .and_then(VecDeque::pop_front);
        let text = match scripted {
            Some(result) => result?,
            None => format!(
                "[{}] {}",
                request.task,
                request
                    .messages
                    .last()
                    .map_or_default(|m| m.content.as_str())
            ),
        };
        Ok(ChatCompletion {
            text,
            model: Self::model(request.task),
            stop_reason: Some("end_turn".to_owned()),
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 20,
                cost_usd: FAKE_CALL_USD,
                ..TokenUsage::default()
            },
        })
    }

    async fn complete_json(&self, request: &ChatRequest) -> ProviderResult<JsonCompletion> {
        validate(request)?;
        let schema = required_schema(request)?;
        self.record(request);
        let scripted = self
            .lock()
            .json
            .get_mut(&request.task)
            .and_then(VecDeque::pop_front);
        let value = match scripted {
            Some(result) => result?,
            // Not `{}`: an empty object deserialises into a struct of `Option`s and passes
            // silently. This shape fails loudly and says what to do.
            None => serde_json::json!({
                "_fake": schema.name,
                "_hint": "queue a reply with FakeChatProvider::push_json",
            }),
        };
        Ok(JsonCompletion {
            value,
            model: Self::model(request.task),
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 20,
                cost_usd: FAKE_CALL_USD,
                ..TokenUsage::default()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json_schema, header, method, path};

    /// The workhorse model on the Anthropic API.
    const MODEL_GENERATION: &str = "claude-sonnet-5";
    /// The model where a mistake is expensive.
    const MODEL_QUALITY: &str = "claude-opus-5";
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    fn client(server: &MockServer) -> AnthropicChat {
        let entropy: std::sync::Arc<dyn looptake_core::Entropy> =
            std::sync::Arc::new(looptake_core::SeededEntropy::for_tests(3));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client builds")
            .with_retry(crate::http::RetryPolicy::for_tests());
        AnthropicChat::new(transport, ApiKey::new("sk-test").expect("key"))
            .with_base_url(server.uri())
    }

    fn request(task: ChatTask) -> ChatRequest {
        ChatRequest::new(task)
            .with_system("be brief")
            .with_user("hook")
    }

    fn json_request(task: ChatTask, schema_name: &str) -> ChatRequest {
        request(task).with_schema(ChatSchema::new(
            schema_name,
            serde_json::json!({"type": "object", "properties": {"angles": {"type": "array"}}}),
        ))
    }

    fn message_body(model: &str, blocks: Value, stop: &str) -> Value {
        let mut body = serde_json::json!({
            "id": "msg_01",
            "type": "message",
            "role": "assistant",
            "model": model,
            "stop_reason": stop,
            "usage": {
                "input_tokens": 12,
                "output_tokens": 34,
                "cache_read_input_tokens": 900,
                "cache_creation_input_tokens": 0
            }
        });
        body["content"] = blocks;
        body
    }

    #[test]
    fn the_current_models_do_not_receive_a_temperature() {
        // Sending `temperature` to claude-sonnet-5 is a 400, not a no-op.
        assert!(!model_accepts_sampling(MODEL_GENERATION));
        assert!(!model_accepts_sampling(MODEL_QUALITY));
        assert!(model_accepts_sampling("claude-haiku-4-5"));
    }

    #[test]
    fn temperature_is_dropped_for_a_model_that_rejects_it() {
        let modern = request(ChatTask::CaptionBatch);
        assert!(
            AnthropicChat::body(&modern, MODEL_GENERATION, None)
                .get("temperature")
                .is_none()
        );

        let body = AnthropicChat::body(&modern, "claude-haiku-4-5", None);
        assert_eq!(
            body["temperature"],
            serde_json::json!(ChatTask::CaptionBatch.temperature())
        );
    }

    #[test]
    fn the_cache_breakpoint_sits_on_the_system_block() {
        // Render order is tools → system → messages, so this one marker caches the tool schema
        // and the brand context together.
        let body = AnthropicChat::body(&request(ChatTask::CaptionBatch), MODEL_GENERATION, None);
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");

        let no_system = ChatRequest::new(ChatTask::CaptionBatch).with_user("go");
        assert!(
            AnthropicChat::body(&no_system, MODEL_GENERATION, None)
                .get("system")
                .is_none()
        );
    }

    #[test]
    fn a_request_is_validated_before_it_costs_anything() {
        // A broken invariant is a configuration error, not a provider 400.
        let error = validate(&ChatRequest::new(ChatTask::CaptionBatch)).expect_err("no messages");
        assert!(matches!(error, ProviderError::Config(_)), "{error:?}");
        assert!(error.to_string().contains("no messages"), "{error}");
    }

    #[tokio::test]
    async fn a_meter_adds_up_the_receipts_of_the_calls_that_answered() {
        let fake = FakeChatProvider::new();
        fake.push_text_error(ChatTask::CaptionBatch, ProviderError::Config("down"));
        let meter = Metered::new(&fake);
        assert_eq!((meter.calls(), meter.spent_usd()), (0, 0.0));

        meter
            .complete(&request(ChatTask::CaptionBatch))
            .await
            .expect_err("the scripted failure");
        assert_eq!(meter.calls(), 0, "a failed call adds nothing");

        meter
            .complete(&request(ChatTask::CaptionBatch))
            .await
            .expect("text");
        meter
            .complete(&request(ChatTask::HookVariants))
            .await
            .expect("text");
        assert_eq!(meter.calls(), 2);
        assert!((meter.spent_usd() - 2.0 * FAKE_CALL_USD).abs() < 1e-12);
        assert_eq!(meter.name(), fake.name());
    }

    #[tokio::test]
    async fn a_json_call_without_a_schema_is_a_configuration_error_not_a_paid_call() {
        let fake = FakeChatProvider::new();
        let error = fake
            .complete_json(&request(ChatTask::CaptionBatch))
            .await
            .expect_err("no schema to force");
        assert!(matches!(error, ProviderError::Config(_)), "{error:?}");
        assert_eq!(fake.call_count(), 0);
    }

    #[tokio::test]
    async fn a_text_completion_round_trips() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .and(header("x-api-key", "sk-test"))
            .and(header("anthropic-version", ANTHROPIC_VERSION))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_GENERATION,
                serde_json::json!([{"type": "text", "text": "The one thing nobody tells you"}]),
                "end_turn",
            )))
            .mount(&server)
            .await;

        let reply = client(&server)
            .complete(MODEL_GENERATION, &request(ChatTask::HookVariants))
            .await
            .expect("succeeds");

        assert_eq!(reply.text, "The one thing nobody tells you");
        assert_eq!(
            reply.usage.total_input(),
            912,
            "cached tokens count toward the real input"
        );
        assert!(
            reply.usage.cache_was_read(),
            "the cache read must be visible for alerting"
        );
    }

    #[tokio::test]
    async fn a_json_completion_forces_the_tool_and_returns_its_input() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .and(body_json_schema::<Value>)
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json body");
                // The tool is forced, not `auto`.
                assert_eq!(body["tool_choice"]["type"], "tool");
                assert_eq!(body["tool_choice"]["name"], "emit_angles");
                assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
                assert_eq!(
                    body["model"], MODEL_QUALITY,
                    "brand work routes to the better model"
                );
                ResponseTemplate::new(200).set_body_json(message_body(
                    MODEL_QUALITY,
                    serde_json::json!([{
                        "type": "tool_use",
                        "id": "toolu_1",
                        "name": "emit_angles",
                        "input": {"angles": ["speed", "price"]}
                    }]),
                    "tool_use",
                ))
            })
            .mount(&server)
            .await;

        let reply = client(&server)
            .complete_json(
                MODEL_QUALITY,
                &json_request(ChatTask::BrandExtraction, "emit_angles"),
            )
            .await
            .expect("succeeds");

        assert_eq!(reply.value["angles"][0], "speed");
    }

    #[tokio::test]
    async fn a_missing_tool_call_is_terminal_and_refunds() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_QUALITY,
                serde_json::json!([{"type": "text", "text": "Sure! Here is the JSON:"}]),
                "end_turn",
            )))
            .mount(&server)
            .await;

        let error = client(&server)
            .complete_json(
                MODEL_QUALITY,
                &json_request(ChatTask::BrandExtraction, "emit"),
            )
            .await
            .expect_err("prose is not a tool call");

        assert!(
            error.releases_usage(),
            "the customer paid for nothing usable"
        );
        assert!(error.to_string().contains("emit"), "{error}");
    }

    #[tokio::test]
    async fn a_truncated_tool_call_says_so_instead_of_blaming_the_prompt() {
        // "No tool call" has two causes with opposite fixes: the prompt, or `max_tokens`.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_QUALITY,
                serde_json::json!([]),
                "max_tokens",
            )))
            .mount(&server)
            .await;

        let request = json_request(ChatTask::BrandExtraction, "emit").with_max_output_tokens(16);
        let error = client(&server)
            .complete_json(MODEL_QUALITY, &request)
            .await
            .expect_err("truncated");
        assert!(error.to_string().contains("max_tokens"), "{error}");
    }

    #[tokio::test]
    async fn a_refusal_is_terminal_rather_than_retried_forever() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_QUALITY,
                serde_json::json!([]),
                "refusal",
            )))
            .mount(&server)
            .await;

        let error = client(&server)
            .complete(MODEL_GENERATION, &request(ChatTask::SafetyReview))
            .await
            .expect_err("refused");
        assert!(
            matches!(error, ProviderError::ContentRefused { .. }),
            "{error:?}"
        );
        assert!(
            !error.is_retriable(),
            "a classifier refuses identically every time"
        );
        assert!(error.releases_usage());
    }

    #[tokio::test]
    async fn an_overloaded_api_is_retried() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(529).set_body_json(serde_json::json!({
                "type": "error", "error": {"type": "overloaded_error", "message": "overloaded"}
            })))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_GENERATION,
                serde_json::json!([{"type": "text", "text": "ok"}]),
                "end_turn",
            )))
            .mount(&server)
            .await;

        let reply = client(&server)
            .complete(MODEL_GENERATION, &request(ChatTask::CaptionBatch))
            .await
            .expect("the retry covers a 529");
        assert_eq!(reply.text, "ok");
    }

    #[tokio::test]
    async fn unknown_content_blocks_do_not_break_parsing() {
        // An unknown block type (e.g. thinking) must not become a parse error.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message_body(
                MODEL_QUALITY,
                serde_json::json!([
                    {"type": "thinking", "thinking": "", "signature": "x"},
                    {"type": "text", "text": "answer"}
                ]),
                "end_turn",
            )))
            .mount(&server)
            .await;

        let reply = client(&server)
            .complete(MODEL_GENERATION, &request(ChatTask::BrandExtraction))
            .await
            .expect("succeeds");
        assert_eq!(reply.text, "answer");
    }

    #[tokio::test]
    async fn the_fake_records_prompts_and_replays_scripts_per_task() {
        let fake = FakeChatProvider::new();
        fake.push_text(ChatTask::HookVariants, "first");
        fake.push_json(ChatTask::CaptionBatch, serde_json::json!({"score": 88}));

        assert_eq!(
            fake.complete(&request(ChatTask::HookVariants))
                .await
                .expect("ok")
                .text,
            "first"
        );
        let json = fake
            .complete_json(&json_request(ChatTask::CaptionBatch, "score"))
            .await
            .expect("ok");
        assert_eq!(json.value["score"], 88);

        let calls = fake.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].system.as_deref(), Some("be brief"));
        assert_eq!(calls[0].model, "anthropic/claude-sonnet-5.5");
        assert_eq!(calls[1].schema.as_deref(), Some("score"));
        assert_eq!(
            fake.call_for(ChatTask::CaptionBatch)
                .expect("recorded")
                .task,
            ChatTask::CaptionBatch
        );
    }

    #[tokio::test]
    async fn one_scripted_task_cannot_answer_another() {
        // A step that called the wrong prompt must not consume another step's reply.
        let fake = FakeChatProvider::new();
        fake.push_text(ChatTask::BrandExtraction, "brand");
        let answered = fake
            .complete(&request(ChatTask::CaptionBatch))
            .await
            .expect("ok");
        assert!(
            answered.text.starts_with("[caption_batch]"),
            "{}",
            answered.text
        );
        assert_eq!(
            fake.complete(&request(ChatTask::BrandExtraction))
                .await
                .expect("ok")
                .text,
            "brand"
        );
    }

    #[tokio::test]
    async fn the_fake_refuses_requests_the_real_provider_would_refuse() {
        // The fake must reject what production rejects.
        let fake = FakeChatProvider::new();
        assert!(
            fake.complete(&ChatRequest::new(ChatTask::CaptionBatch))
                .await
                .is_err()
        );
        assert_eq!(fake.call_count(), 0);
    }

    #[tokio::test]
    async fn the_fake_can_fail_so_the_refund_path_is_testable() {
        let fake = FakeChatProvider::new();
        fake.push_text_error(
            ChatTask::CaptionBatch,
            ProviderError::ContentRefused {
                provider: "fake-chat",
                reason: "policy".to_owned(),
            },
        );
        let error = fake
            .complete(&request(ChatTask::CaptionBatch))
            .await
            .expect_err("scripted failure");
        assert!(error.releases_usage());
    }
}
