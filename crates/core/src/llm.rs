//! The vocabulary of a model call: what is being asked, who is speaking, and the shape of the
//! answer.
//!
//! Shared by `crates/agent` (what to ask) and `crates/providers` (which model answers). Model ids
//! are configuration and live in `looptake_providers::ModelCatalog`, keyed by [`ChatTask`].
//! Temperature is part of the task, so its default comes from [`ChatTask::temperature`]; the
//! adapter decides whether it reaches the wire.

use serde_json::Value;

/// What one model call is *for*.
///
/// The unit of routing, cost accounting and fakes. One variant per prompt that actually exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatTask {
    /// Read a crawled site and derive a brand context.
    ///
    /// The expensive model, always: everything the workspace produces is downstream of it.
    BrandExtraction,
    /// Propose content angles beyond the ones extraction already found.
    AngleMining,
    /// Write a batch of captions for suggestions.
    ///
    /// The volume path; a human reviews the output before anything is published.
    CaptionBatch,
    /// Write a studio script to a beat structure.
    ScriptWriting,
    /// Rewrite one hook several ways.
    HookVariants,
    /// Check a generated post against the brand's own rules before it can be scheduled.
    ///
    /// The expensive model: this is the last gate before publishing under a customer's name.
    SafetyReview,
    /// One step of the Lab's Brief planner: tool calls, or the answer.
    ///
    /// The fast model: a plan takes several steps, and the customer waits for all of them. The
    /// concepts it plans are written by [`Self::ScriptWriting`].
    LabPlanning,
    /// Pick the narration sentences a video's B-roll cutaways sit on, and write their prompts.
    BrollPlanning,
}

impl ChatTask {
    /// Every task, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::BrandExtraction,
        Self::AngleMining,
        Self::CaptionBatch,
        Self::ScriptWriting,
        Self::HookVariants,
        Self::SafetyReview,
        Self::LabPlanning,
        Self::BrollPlanning,
    ];

    /// The wire string, used in logs, metrics labels, configuration keys and error messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BrandExtraction => "brand_extraction",
            Self::AngleMining => "angle_mining",
            Self::CaptionBatch => "caption_batch",
            Self::ScriptWriting => "script_writing",
            Self::HookVariants => "hook_variants",
            Self::SafetyReview => "safety_review",
            Self::LabPlanning => "lab_planning",
            Self::BrollPlanning => "broll_planning",
        }
    }

    /// A ceiling on the reply, in tokens.
    ///
    /// Caps runaway cost. Sized generously to the largest legitimate reply, because a truncated
    /// structured reply is a terminal failure.
    #[must_use]
    pub const fn max_output_tokens(self) -> u32 {
        match self {
            Self::BrandExtraction | Self::LabPlanning => 4_000,
            Self::AngleMining | Self::CaptionBatch => 3_000,
            Self::ScriptWriting | Self::SafetyReview => 2_000,
            Self::HookVariants | Self::BrollPlanning => 800,
        }
    }

    /// How much the reply is allowed to vary between two identical calls.
    ///
    /// Per task: zero for the safety review so it is auditable, one for hook variants so they
    /// differ. Sent only to models that accept it (`looptake_providers::chat::model_accepts_sampling`).
    #[must_use]
    pub const fn temperature(self) -> f32 {
        match self {
            Self::SafetyReview => 0.0,
            Self::BrandExtraction => 0.2,
            Self::LabPlanning | Self::BrollPlanning => 0.4,
            Self::ScriptWriting => 0.7,
            Self::AngleMining => 0.8,
            Self::CaptionBatch => 0.9,
            Self::HookVariants => 1.0,
        }
    }

    /// Whether a mistake on this task is expensive enough to want the better model.
    ///
    /// The default `looptake_providers::ModelCatalog` uses this, so a missing config key cannot
    /// demote these tasks to the cheap model.
    #[must_use]
    pub const fn wants_quality_model(self) -> bool {
        matches!(self, Self::BrandExtraction | Self::SafetyReview)
    }
}

impl std::fmt::Display for ChatTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the tasks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known chat task")]
pub struct UnknownChatTask(pub String);

impl std::str::FromStr for ChatTask {
    type Err = UnknownChatTask;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|task| task.as_str() == s)
            .ok_or_else(|| UnknownChatTask(s.chars().take(64).collect()))
    }
}

/// Who is speaking in a turn.
///
/// No system role: the system prompt is a separate field ([`ChatRequest::system`]) so the prompt
/// cache breakpoint can sit on it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    /// Us, or a tool result we are handing back.
    User,
    /// The model.
    Assistant,
}

impl ChatRole {
    /// Every role.
    pub const ALL: [Self; 2] = [Self::User, Self::Assistant];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

impl std::fmt::Display for ChatRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One turn.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatMessage {
    /// Who said it.
    pub role: ChatRole,
    /// What they said.
    pub content: String,
    /// Image URLs shown with a user turn, for a vision model. Empty for text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

impl ChatMessage {
    /// A turn from us: the material to work on, or a tool result handed back.
    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            images: Vec::new(),
        }
    }

    /// A turn from the model, replayed so it can see what it got wrong on a retry.
    #[must_use]
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            images: Vec::new(),
        }
    }
}

/// The shape the reply has to arrive in.
///
/// Carried on the request so an adapter can use native structured output; `looptake_providers`
/// sends it as a forced tool call.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ChatSchema {
    /// What the schema is registered under with providers that require a name.
    ///
    /// Versioned by convention (`brand_context_v1`): providers cache schemas by name, so a changed
    /// schema needs a new name.
    pub name: String,
    /// What the shape is *for*. The model reads this, so it is prompt text. Optional, as
    /// [`ChatRequest::system`] often says it already.
    pub description: Option<String>,
    /// A JSON Schema object.
    pub schema: Value,
}

impl ChatSchema {
    /// A schema under a name.
    #[must_use]
    pub fn new(name: impl Into<String>, schema: Value) -> Self {
        Self {
            name: name.into(),
            description: None,
            schema,
        }
    }

    /// Attach the sentence the model reads before filling it in.
    #[must_use]
    pub fn described(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Everything a provider needs to run one turn.
///
/// The stable prefix (`system`) and volatile suffix (`messages`) are separate so one prompt cache
/// breakpoint can cover the system prompt.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    /// Which prompt is asking. Routing, model choice and cost accounting all key off this.
    pub task: ChatTask,
    /// The stable prefix: who the brand is, what the rules are, what the format is.
    pub system: Option<String>,
    /// The turns, in order. A conversation opens with a user turn.
    pub messages: Vec<ChatMessage>,
    /// The shape the reply must satisfy, when the caller wants structured output.
    pub schema: Option<ChatSchema>,
    /// Ceiling on the reply, defaulted from [`ChatTask::max_output_tokens`].
    pub max_output_tokens: u32,
    /// Sampling temperature, defaulted from [`ChatTask::temperature`]. Sent only to models that
    /// still accept one.
    pub temperature: Option<f32>,
}

impl ChatRequest {
    /// An empty request for `task`, with the task's own ceiling and sampling setting.
    #[must_use]
    pub fn new(task: ChatTask) -> Self {
        Self {
            task,
            system: None,
            messages: Vec::new(),
            schema: None,
            max_output_tokens: task.max_output_tokens(),
            temperature: Some(task.temperature()),
        }
    }

    /// Set the stable prefix.
    #[must_use]
    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    /// Append a turn from us.
    #[must_use]
    pub fn with_user(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::user(content));
        self
    }

    /// Show an image with the last user turn, for a vision model. A request with no user turn
    /// gets one.
    #[must_use]
    pub fn with_image(mut self, url: impl Into<String>) -> Self {
        if let Some(message) = self
            .messages
            .iter_mut()
            .rev()
            .find(|message| message.role == ChatRole::User)
        {
            message.images.push(url.into());
        } else {
            let mut message = ChatMessage::user("");
            message.images.push(url.into());
            self.messages.push(message);
        }
        self
    }

    /// Append a turn from the model.
    #[must_use]
    pub fn with_assistant(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::assistant(content));
        self
    }

    /// Ask for structured output.
    #[must_use]
    pub fn with_schema(mut self, schema: ChatSchema) -> Self {
        self.schema = Some(schema);
        self
    }

    /// Override the reply ceiling.
    #[must_use]
    pub const fn with_max_output_tokens(mut self, max_output_tokens: u32) -> Self {
        self.max_output_tokens = max_output_tokens;
        self
    }

    /// Override the sampling temperature.
    #[must_use]
    pub const fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Check the request before it costs anything.
    ///
    /// # Errors
    ///
    /// [`ChatRequestError`] when the request could not succeed as written, so caller bugs do not
    /// look like a provider `400`.
    pub fn validate(&self) -> Result<(), ChatRequestError> {
        if self.max_output_tokens == 0 {
            return Err(ChatRequestError::NoOutputBudget);
        }
        if self.messages.is_empty() {
            return Err(ChatRequestError::NoMessages);
        }
        if self
            .messages
            .iter()
            .any(|message| message.content.trim().is_empty())
        {
            return Err(ChatRequestError::EmptyMessage);
        }
        if self.messages.first().map(|message| message.role) != Some(ChatRole::User) {
            return Err(ChatRequestError::MustOpenWithUser);
        }
        Ok(())
    }
}

/// Why a request could not be sent.
///
/// Every variant is a caller bug. Messages never interpolate the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChatRequestError {
    /// No turns at all.
    #[error("chat request has no messages")]
    NoMessages,
    /// A turn whose content is blank, which every provider rejects as an empty content block.
    #[error("chat request has an empty message")]
    EmptyMessage,
    /// The first turn is not ours.
    #[error("a conversation must open with a user turn")]
    MustOpenWithUser,
    /// A ceiling of zero tokens, which cannot produce an answer.
    #[error("chat request allows zero output tokens")]
    NoOutputBudget,
}

impl ChatRequestError {
    /// The message as a `&'static str`, for error types that hold one.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NoMessages => "chat request has no messages",
            Self::EmptyMessage => "chat request has an empty message",
            Self::MustOpenWithUser => "a conversation must open with a user turn",
            Self::NoOutputBudget => "chat request allows zero output tokens",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_wire_strings_are_unique_and_round_trip() {
        // Used as metrics labels, log fields and `ModelCatalog` keys.
        let mut seen = std::collections::BTreeSet::new();
        for task in ChatTask::ALL {
            assert!(
                seen.insert(task.as_str()),
                "{task} duplicates a wire string"
            );
            assert_eq!(task.as_str().parse::<ChatTask>(), Ok(task));
            assert_eq!(task.to_string(), task.as_str());
        }
        assert_eq!(seen.len(), 8);
    }

    #[test]
    fn every_task_has_room_to_answer() {
        // A truncated structured reply is terminal, so every ceiling must fit the largest reply.
        for task in ChatTask::ALL {
            assert!(
                task.max_output_tokens() >= 800,
                "{task} has no room to answer"
            );
        }
        assert!(
            ChatTask::BrandExtraction.max_output_tokens()
                > ChatTask::HookVariants.max_output_tokens(),
            "a whole brand context needs more room than three rewritten hooks"
        );
    }

    #[test]
    fn the_two_gates_ask_for_the_better_model_and_nothing_else_does() {
        // Everything else is high-volume and human-reviewed before it ships.
        let quality: Vec<ChatTask> = ChatTask::ALL
            .into_iter()
            .filter(|t| t.wants_quality_model())
            .collect();
        assert_eq!(
            quality,
            vec![ChatTask::BrandExtraction, ChatTask::SafetyReview]
        );
    }

    #[test]
    fn the_gate_is_deterministic_and_the_rewriter_is_not() {
        // The review must be repeatable; hook variants must differ.
        assert!(ChatTask::SafetyReview.temperature() < f32::EPSILON);
        assert!(ChatTask::HookVariants.temperature() >= 1.0);
        for task in ChatTask::ALL {
            let t = task.temperature();
            assert!((0.0..=1.0).contains(&t), "{task} samples at {t}");
        }
    }

    #[test]
    fn a_request_carries_its_tasks_budget_without_the_caller_restating_it() {
        // Defaults come from the task, not the call site.
        let request = ChatRequest::new(ChatTask::HookVariants).with_user("rewrite");
        assert_eq!(
            request.max_output_tokens,
            ChatTask::HookVariants.max_output_tokens()
        );
        assert_eq!(
            request.temperature,
            Some(ChatTask::HookVariants.temperature())
        );
    }

    #[test]
    fn an_unknown_task_is_not_echoed_whole() {
        // The value may come from config or a job payload; logs must stay bounded.
        let huge = "x".repeat(500);
        assert_eq!(
            huge.parse::<ChatTask>().expect_err("must reject").0.len(),
            64
        );
    }

    #[test]
    fn there_is_no_system_role() {
        // The system prompt is a separate field so it can carry the cache breakpoint.
        assert_eq!(ChatRole::ALL.len(), 2);
        assert_eq!(
            serde_json::to_string(&ChatRole::User).expect("json"),
            "\"user\""
        );
        assert_eq!(ChatRole::Assistant.to_string(), "assistant");
    }

    #[test]
    fn a_request_is_checked_before_it_costs_anything() {
        // Each of these would otherwise be a provider `400` that looks transient and is retried.
        let base = ChatRequest::new(ChatTask::CaptionBatch);
        assert_eq!(base.validate(), Err(ChatRequestError::NoMessages));
        assert_eq!(
            base.clone().with_user("   ").validate(),
            Err(ChatRequestError::EmptyMessage)
        );
        assert_eq!(
            base.clone().with_assistant("prefill").validate(),
            Err(ChatRequestError::MustOpenWithUser)
        );
        assert_eq!(
            base.clone()
                .with_user("go")
                .with_max_output_tokens(0)
                .validate(),
            Err(ChatRequestError::NoOutputBudget)
        );
        assert_eq!(base.with_system("rules").with_user("go").validate(), Ok(()));
    }

    #[test]
    fn the_system_prompt_is_not_a_message() {
        // Stable and volatile halves are separate fields, for the prompt cache.
        let request = ChatRequest::new(ChatTask::BrandExtraction)
            .with_system("brand")
            .with_user("read this");
        assert_eq!(request.messages.len(), 1);
        assert_eq!(request.messages[0].role, ChatRole::User);
        assert_eq!(request.system.as_deref(), Some("brand"));
    }

    #[test]
    fn a_schema_is_named_so_a_provider_cache_cannot_serve_the_previous_shape() {
        let schema = ChatSchema::new("brand_context_v1", serde_json::json!({"type": "object"}))
            .described("Return the brand context");
        let request = ChatRequest::new(ChatTask::BrandExtraction).with_schema(schema);
        let carried = request.schema.expect("schema");
        assert_eq!(carried.name, "brand_context_v1");
        assert_eq!(
            carried.description.as_deref(),
            Some("Return the brand context")
        );
    }
}
