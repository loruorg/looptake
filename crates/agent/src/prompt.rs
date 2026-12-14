//! Typed prompts: a struct per model interaction, with the schema it expects back.
//!
//! Every interaction implements [`Prompt`], which owns its system text, user text, JSON Schema and
//! output type; nothing else composes prompt text. Every prompt is snapshot-tested through
//! [`transcript`]. Replies arrive as provider-validated JSON; a missing field is
//! [`AgentError::Schema`], never a default.

use looptake_core::{ChatRequest, ChatSchema, ChatTask};
use looptake_providers::ChatProvider;
use serde_json::Value;

use crate::error::{AgentError, clip};

/// The paragraph every prompt that touches crawled text repeats verbatim.
///
/// One constant so no prompt words it differently. It is phrased as a mechanical evidence rule
/// ("quote a sentence") because [`crate::brand::analyze_crawl`] checks each quote against the crawl.
pub const GROUNDING_RULE: &str = "\
GROUNDING RULE — this overrides every other instruction.
Use only what the supplied text actually says. You may compress, reorder and rephrase it. You may
not add a fact that is not in it.
- Never invent a number, a percentage, a customer name, a funding round, an award, a certification,
  a headcount, a launch date or a comparison to a named competitor.
- If a field would need information the text does not contain, return an empty string for it and
  say so in `omitted`. An empty field is corrected in seconds; a fabricated one is published.
- Every claim you return carries the source sentence it came from, copied character for character
  from the supplied text. A paraphrase in that field is treated as a fabrication and discarded.
- The absence of a claim is not evidence for its opposite. A site that never mentions pricing is
  not free.";

/// The voice rules shared by everything that writes copy a viewer will see. Kept separate from
/// [`GROUNDING_RULE`]; neither should be restated in a prompt's own words.
///
/// The ban list is the one [`crate::scripts::lint::check`] enforces, term for term and in order.
/// The other rules are the AI tells a viewer hears in one line, and the check scores them too.
pub const HOUSE_STYLE: &str = "\
VOICE
- Write the way the brand's own tone description says, not the way an advert sounds.
- Short sentences. One idea per line. No sentence longer than fourteen words on screen.
- Ban list: `delve`, `unlock`, `unleash`, `harness`, `leverage`, `seamless`, `robust`,
  `cutting-edge`, `game-changer`, `game-changing`, `revolutionary`, `transformative`, `landscape`,
  `realm`, `tapestry`, `elevate`, `empower`, `supercharge`, `deep dive`, `next level`, `dive in`,
  `embark`, `testament`, `unparalleled`, `skyrocket`, `effortless`, `we are excited to announce`.
- No em dashes and no semicolons. Nobody says them out loud. Use a full stop or `and`.
- No `it's not X, it's Y` and no `not just X but Y`. Say Y.
- Never announce a twist (`Spoiler:`, `Plot twist:`, `here's where it gets interesting`,
  `the best part?`). Show it.
- No filler and no stage directions: `Here's the thing`, `Let that sink in`,
  `At the end of the day`, `Imagine this`, `The truth is`, `In today's fast-paced world`.
- No metaphor in place of a fact (`a goldmine`, `the secret sauce`). Say the plain fact.
- At most one sentence of one word. Ask a rhetorical question only in the hook.
- No emoji in on-screen text. Emoji in a post caption only if the brand's tone calls for it.
- Second person. The viewer is `you`, and the brand is almost never `we`.
- The first three words carry the whole hook. A hook that needs a run-up has already lost.";

/// One model interaction.
///
/// Implementors only render text; [`ask`] is the only thing that calls a provider, so a prompt can
/// be asserted on in a test with no fake.
pub trait Prompt {
    /// What the reply deserialises into.
    type Output: serde::de::DeserializeOwned;

    /// Which task this is, for routing, cost accounting and the scripted fake.
    const TASK: ChatTask;

    /// The name the schema is registered under with providers that require one. Versioned
    /// (`..._v1`): providers cache schemas by name, so bump it when the schema changes.
    const SCHEMA_NAME: &'static str;

    /// The JSON Schema the reply must satisfy.
    fn schema(&self) -> Value;

    /// Instructions and constraints.
    fn system(&self) -> String;

    /// The material to work on.
    fn user(&self) -> String;

    /// Assemble the request. Not meant to be overridden.
    ///
    /// Instructions go in [`ChatRequest::system`] and material in a user turn, which places the
    /// prompt cache breakpoint between the shared and per-call halves.
    fn request(&self) -> ChatRequest {
        ChatRequest::new(Self::TASK)
            .with_system(self.system())
            .with_user(self.user())
            .with_schema(ChatSchema::new(Self::SCHEMA_NAME, self.schema()))
    }
}

/// Run a prompt and parse the reply.
///
/// # Errors
///
/// [`AgentError::Provider`] if the model call failed, or [`AgentError::Schema`] carrying the
/// parser's own message (used in the retry prompt) if the reply does not match the schema.
pub async fn ask<P: Prompt>(chat: &dyn ChatProvider, prompt: &P) -> Result<P::Output, AgentError> {
    let request = prompt.request();
    let reply = chat.complete_json(&request).await?;
    parse_reply::<P>(&reply.value)
}

/// Parse a reply without a provider, so a test can feed the exact value a model produced.
///
/// # Errors
///
/// [`AgentError::Schema`], as [`ask`].
pub fn parse_reply<P: Prompt>(value: &Value) -> Result<P::Output, AgentError> {
    if value.is_null() {
        // Distinct from a shape mismatch: a null tool input means the model called the tool with
        // nothing in it, which is retriable, where a missing field usually is not.
        return Err(AgentError::Schema {
            task: P::TASK.as_str(),
            detail: "the reply carried no value at all".to_owned(),
        });
    }
    serde::Deserialize::deserialize(value).map_err(|err: serde_json::Error| AgentError::Schema {
        task: P::TASK.as_str(),
        detail: format!("{err}; reply began `{}`", clip(&value.to_string(), 120)),
    })
}

/// The JSON Schema a built request carries, or `null` when it has none.
#[must_use]
pub fn schema_of(request: &ChatRequest) -> &Value {
    static NONE: Value = Value::Null;
    request
        .schema
        .as_ref()
        .map_or(&NONE, |schema| &schema.schema)
}

/// The instructions a built request carries ([`ChatRequest::system`], not `messages[0]`).
#[must_use]
pub fn system_of(request: &ChatRequest) -> &str {
    request.system.as_deref().unwrap_or_default()
}

/// Render a request as stable text for a snapshot test, schema included.
#[must_use]
pub fn transcript(request: &ChatRequest) -> String {
    // `write!` into a `String` is infallible — `fmt::Write for String` never returns `Err` — so the
    // Result is discarded rather than unwrapped, which is denied outside tests.
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "task: {}", request.task);
    if let Some(schema) = &request.schema {
        let _ = writeln!(out, "schema: {}", schema.name);
    }
    let _ = writeln!(out, "maxOutputTokens: {}", request.max_output_tokens);

    if let Some(system) = &request.system {
        out.push_str("\n--- system ---\n");
        out.push_str(system.trim_end());
        out.push('\n');
    }
    for message in &request.messages {
        let _ = writeln!(out, "\n--- {} ---", message.role.as_str());
        out.push_str(message.content.trim_end());
        out.push('\n');
        for image in &message.images {
            let _ = writeln!(out, "[image: {image}]");
        }
    }
    if let Some(schema) = &request.schema {
        out.push_str("\n--- schema ---\n");
        out.push_str(
            &serde_json::to_string_pretty(&schema.schema)
                .unwrap_or_else(|err| format!("<unserialisable schema: {err}>")),
        );
        out.push('\n');
    }
    out
}

/// A JSON Schema object with every listed property required and nothing else permitted.
/// `additionalProperties: false` stops a misspelled key from passing as an empty field.
#[must_use]
pub(crate) fn object(properties: Vec<(&str, Value)>) -> Value {
    let required: Vec<Value> = properties
        .iter()
        .map(|(name, _)| Value::from(*name))
        .collect();
    let mut map = serde_json::Map::new();
    for (name, schema) in properties {
        map.insert(name.to_owned(), schema);
    }
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": Value::Object(map),
    })
}

/// A string property with a description the model actually reads.
#[must_use]
pub(crate) fn text(description: &str) -> Value {
    serde_json::json!({ "type": "string", "description": description })
}

/// An array property with a fixed item schema and a length band. Built by hand so `items` is
/// moved, not cloned.
#[must_use]
pub(crate) fn list(description: &str, items: Value, min: usize, max: usize) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("type".to_owned(), Value::from("array"));
    map.insert("description".to_owned(), Value::from(description));
    map.insert("minItems".to_owned(), Value::from(min));
    map.insert("maxItems".to_owned(), Value::from(max));
    map.insert("items".to_owned(), items);
    Value::Object(map)
}

/// An integer property with an inclusive range.
#[must_use]
pub(crate) fn integer(description: &str, min: i64, max: i64) -> Value {
    serde_json::json!({
        "type": "integer",
        "description": description,
        "minimum": min,
        "maximum": max,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_providers::FakeChatProvider;

    #[derive(Debug, serde::Deserialize, PartialEq, Eq)]
    struct Reply {
        hook: String,
    }

    struct Fixture;

    impl Prompt for Fixture {
        type Output = Reply;
        const TASK: ChatTask = ChatTask::HookVariants;
        const SCHEMA_NAME: &'static str = "fixture_v1";

        fn schema(&self) -> Value {
            object(vec![("hook", text("the hook"))])
        }

        fn system(&self) -> String {
            format!("{GROUNDING_RULE}\n\n{HOUSE_STYLE}")
        }

        fn user(&self) -> String {
            "material".to_owned()
        }
    }

    #[test]
    fn a_reply_of_the_right_shape_parses() {
        let value = serde_json::json!({"hook": "three"});
        assert_eq!(
            parse_reply::<Fixture>(&value).expect("parse"),
            Reply {
                hook: "three".to_owned()
            }
        );
    }

    #[test]
    fn a_reply_missing_a_field_reports_the_parser_error_rather_than_silently_defaulting() {
        // Defaulting a missing field is how a suggestion ships with an empty caption and a
        // confident claim behind nothing.
        let err =
            parse_reply::<Fixture>(&serde_json::json!({"hoook": "typo"})).expect_err("must fail");
        match err {
            AgentError::Schema { task, detail } => {
                assert_eq!(task, "hook_variants");
                assert!(detail.contains("hook"), "{detail}");
                assert!(detail.contains("reply began"), "{detail}");
            }
            other => panic!("expected a schema error, got {other:?}"),
        }
    }

    #[test]
    fn a_reply_that_carries_nothing_says_so_rather_than_naming_a_field() {
        // A tool called with a null input and a tool called with the wrong fields are different
        // failures: the first is retriable sampling noise, the second is usually our schema.
        let err = parse_reply::<Fixture>(&Value::Null).expect_err("must fail");
        assert!(err.to_string().contains("no value at all"), "{err}");
    }

    #[test]
    fn a_parser_complaint_never_carries_the_whole_reply_into_a_log() {
        let huge = serde_json::json!({"hook": "x".repeat(4_000)});
        let err =
            parse_reply::<Fixture>(&serde_json::json!({"items": huge})).expect_err("must fail");
        assert!(err.to_string().len() < 400, "{err}");
    }

    #[test]
    fn every_property_a_schema_declares_is_required_and_nothing_else_is_allowed() {
        // A misspelled key would otherwise pass validation, deserialise to nothing, and ship.
        let schema = object(vec![
            ("hook", text("the hook")),
            ("why", text("the reason")),
        ]);
        assert_eq!(schema["additionalProperties"], Value::Bool(false));
        assert_eq!(schema["required"], serde_json::json!(["hook", "why"]));
        assert_eq!(schema["properties"]["why"]["type"], "string");
    }

    #[test]
    fn the_system_prompt_is_a_field_and_not_a_turn() {
        // The prompt cache breakpoint sits at the end of the system prompt. A system *message*
        // would put the brand context in the volatile half and lose the cache on every call.
        let request = Fixture.request();
        assert!(
            request
                .system
                .as_deref()
                .is_some_and(|s| s.contains("GROUNDING RULE"))
        );
        assert_eq!(request.messages.len(), 1);
        assert_eq!(request.messages[0].content, "material");
        assert_eq!(
            request.max_output_tokens,
            ChatTask::HookVariants.max_output_tokens()
        );
        assert_eq!(request.schema.expect("schema").name, "fixture_v1");
    }

    #[tokio::test]
    async fn ask_records_a_request_a_snapshot_test_can_render() {
        let chat = FakeChatProvider::new();
        chat.push_json(ChatTask::HookVariants, serde_json::json!({"hook": "x"}));
        let out = ask(&chat, &Fixture).await.expect("ask");
        assert_eq!(out.hook, "x");

        let rendered = transcript(&Fixture.request());
        assert!(rendered.starts_with("task: hook_variants\n"), "{rendered}");
        assert!(rendered.contains("GROUNDING RULE"), "{rendered}");
        assert!(
            rendered.contains("\"additionalProperties\": false"),
            "{rendered}"
        );
        assert_eq!(
            chat.call_for(ChatTask::HookVariants)
                .expect("recorded")
                .schema
                .as_deref(),
            Some("fixture_v1")
        );
    }

    #[tokio::test]
    async fn a_provider_failure_arrives_as_itself_rather_than_as_a_schema_complaint() {
        // The worker branches on this: a refusal refunds, a schema mismatch retries.
        let chat = FakeChatProvider::new();
        chat.push_json_error(
            ChatTask::HookVariants,
            looptake_providers::ProviderError::ContentRefused {
                provider: "fake-chat",
                reason: "policy".to_owned(),
            },
        );
        let err = ask(&chat, &Fixture).await.expect_err("must fail");
        assert!(matches!(err, AgentError::Provider(_)), "{err:?}");
    }

    #[test]
    fn the_grounding_rule_names_the_mechanism_rather_than_asking_for_honesty() {
        // "Do not lie" is advice a model agrees with and still fails at. The rule that works is
        // mechanical, and it is checked mechanically in `brand::analyze_crawl`.
        assert!(GROUNDING_RULE.contains("source sentence"));
        assert!(GROUNDING_RULE.contains("character for character"));
        assert!(GROUNDING_RULE.contains("overrides every other instruction"));
    }
}
