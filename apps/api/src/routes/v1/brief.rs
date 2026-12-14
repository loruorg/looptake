//! `POST /lab/brief`: the Lab's Brief. A chat turn in, a reply and proposed cards out.
//!
//! The planner (`looptake_agent::brief`) reads the catalog, prices, recipes, the team's library,
//! trends, its best posts, its accounts and its plans' results through the read-only tools here.
//! Its cards are checked against the catalog before they are answered: a model that is not in the
//! catalog, or cannot take the card's settings, is dropped and the reply says so. Nothing here
//! spends or posts: a card runs through `POST /lab/runs` like any run, and a plan card through
//! `POST /lab/chains`, which checks it again.
//!
//! Two ways to answer. With `Accept: application/x-ndjson` the answer streams: headers at once,
//! then one JSON object per line, a `step` per tool call, a `ping` at least every
//! [`PING_EVERY`], and a `done` or `error` line last, within [`STREAM_DEADLINE`]. The global
//! request timeout covers only the wait for headers, so it does not cut a stream. Without it, the
//! answer is one JSON envelope inside [`JSON_DEADLINE`], under the 60 s request timeout.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse as _, Response};
use looptake_agent::brief::{
    BriefStep, BriefTools, LibraryRecipe, MAX_ACTIONS, MAX_MESSAGE_CHARS, library,
};
use looptake_core::catalog::{Catalog, CatalogModel, ModelKind, QuoteInput};
use looptake_core::{ChatMessage, TeamId, WorkspaceId};
use looptake_db::lab::ItemStatus;
use looptake_db::workspaces::Workspace;
use serde_json::{Value, json};
use uuid::Uuid;

use super::chains::{Checked, StepBody, round_usd};
use super::lab::{FinishBody, MAX_MODELS, MAX_PROMPT_CHARS, RunSpec, check_model, finish_spec};
use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Paid};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest title a card keeps, in characters.
const MAX_TITLE_CHARS: usize = 80;

/// The longest slot value a recipe card keeps, in characters.
const MAX_SLOT_CHARS: usize = 300;

/// Models `search_models` answers with at most.
const MAX_SEARCH_RESULTS: usize = 12;

/// How long the plain JSON answer may plan: under the 60 s request timeout, with room to check
/// the cards and write the response.
pub const JSON_DEADLINE: Duration = Duration::from_secs(50);

/// How long a streamed answer may plan. The stream is cut at [`STREAM_CAP`] whatever happens.
pub const STREAM_DEADLINE: Duration = Duration::from_secs(150);

/// The hard cap on a streamed answer.
pub const STREAM_CAP: Duration = Duration::from_mins(3);

/// The longest a stream goes without a line, so no proxy reads it as dead.
pub const PING_EVERY: Duration = Duration::from_secs(8);

/// The media type that asks for the streamed answer.
pub const NDJSON: &str = "application/x-ndjson";

/// The tier a recipe runs at when it names none, as `DEFAULT_RESOLUTION` in `lib/director.ts`.
fn default_resolution(kind: ModelKind) -> Option<&'static str> {
    match kind {
        ModelKind::Video | ModelKind::Avatar => Some("720p"),
        ModelKind::Image => Some("1K"),
        ModelKind::Edit
        | ModelKind::Upscale
        | ModelKind::Speech
        | ModelKind::Transcription
        | ModelKind::Music => None,
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BriefBody {
    pub messages: Option<Vec<TurnBody>>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurnBody {
    pub role: Option<String>,
    pub content: Option<String>,
}

/// The conversation, checked: roles, lengths, and a customer turn last.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming what is wrong.
pub fn history_of(body: &BriefBody) -> Result<Vec<ChatMessage>, ApiError> {
    let turns = body
        .messages
        .as_deref()
        .filter(|turns| !turns.is_empty())
        .ok_or(ApiError::Invalid(
            "`messages` is required: the conversation, ending with the customer's turn.",
        ))?;
    let mut history = Vec::with_capacity(turns.len());
    for turn in turns {
        let content = turn.content.as_deref().map_or_default(str::trim);
        if content.is_empty() {
            return Err(ApiError::Invalid("Every message needs `content`."));
        }
        if content.chars().count() > MAX_MESSAGE_CHARS {
            return Err(ApiError::Invalid(
                "A message is longer than 4,000 characters.",
            ));
        }
        history.push(match turn.role.as_deref() {
            Some("user") => ChatMessage::user(content),
            Some("assistant") => ChatMessage::assistant(content),
            _ => {
                return Err(ApiError::Invalid(
                    "A message's `role` must be user or assistant.",
                ));
            }
        });
    }
    if history.last().map(|turn| turn.role) != Some(looptake_core::ChatRole::User) {
        return Err(ApiError::Invalid(
            "The last message must be the customer's (`role: user`).",
        ));
    }
    Ok(history)
}

/// `POST /lab/brief`: plan a reply. Billed at the planner's receipts plus the markup; the tight
/// `generations` window is the guard on volume.
pub async fn brief(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<BriefBody>,
) -> Result<Response, ApiError> {
    let history = history_of(&body)?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    common::require_usage(&state, auth.team).await?;
    let caller = auth.0.auth;
    if wants_stream(&headers) {
        return Ok(stream(state, caller, workspace, history));
    }
    let started = tokio::time::Instant::now();
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let answered = answer(
        &state,
        &meter,
        &caller,
        &workspace,
        &history,
        started + JSON_DEADLINE,
        &|_| {},
    )
    .await;
    bill(&state, caller.team, &meter).await;
    let answer = answered?;
    tracing::info!(
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "brief answered"
    );
    Ok(ok(answer))
}

/// Whether the caller asked for the streamed answer.
fn wants_stream(headers: &HeaderMap) -> bool {
    headers
        .get_all(axum::http::header::ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|kind| {
            kind.split(';')
                .next()
                .is_some_and(|kind| kind.trim() == NDJSON)
        })
}

/// A concept `compose` wrote, kept for the request so a card can name it instead of repeating
/// its prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Concept {
    pub prompt: String,
    pub twist: u8,
    /// The pictures of the references it was written with, labelled A, B, C in this order. A
    /// card or step that names the concept attaches them.
    pub references: Vec<String>,
}

/// The most references a concept keeps: what every video model takes.
const MAX_CONCEPT_REFERENCES: usize = 4;

/// Bill what the planner's model calls cost, whether or not the plan finished.
async fn bill(state: &AppState, team: TeamId, meter: &looptake_providers::Metered<'_>) {
    common::record_language_model(state, team, "lab.brief", meter.spent_usd(), meter.calls()).await;
}

/// Plan, check the cards and build the answer. Every model call goes through `chat`, which the
/// caller bills.
async fn answer(
    state: &AppState,
    chat: &dyn looptake_providers::ChatProvider,
    auth: &Auth,
    workspace: &Workspace,
    history: &[ChatMessage],
    deadline: tokio::time::Instant,
    progress: &(dyn Fn(BriefStep) + Send + Sync),
) -> Result<Value, ApiError> {
    let tools = Tools {
        state,
        chat,
        auth,
        team: auth.team,
        workspace: workspace.id,
        workspace_row: workspace,
        concepts: Mutex::new(Vec::new()),
        plans: Mutex::new(Vec::new()),
        cited: Mutex::new(BTreeMap::new()),
    };
    let outcome = looptake_agent::brief::plan(chat, &tools, history, deadline, progress)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "the brief planner failed");
            ApiError::Unavailable("The planner did not answer. Try again in a moment.")
        })?;
    let (actions, mut notes) = check_actions(&tools, &outcome.actions).await;
    let total = round_usd(
        actions
            .iter()
            .filter_map(|action| action["estimateUsd"].as_f64())
            .sum(),
    );
    if let Some(budget) = outcome.budget_usd
        && total > budget + 1e-9
    {
        notes.push(format!(
            "These cards come to ${total:.2}, over the ${budget:.2} budget. Dismiss one or run \
             fewer models."
        ));
    }
    let reply = if notes.is_empty() {
        outcome.reply
    } else {
        format!("{}\n\n{}", outcome.reply, notes.join("\n"))
            .trim()
            .to_owned()
    };
    Ok(json!({
        "reply": reply,
        "actions": actions,
        "budgetUsd": outcome.budget_usd,
        "totalUsd": total,
        "toolCalls": outcome.tool_calls,
    }))
}

/// Stops the planning task when the stream is dropped: a closed tab stops paying for steps.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One NDJSON line.
fn line(value: &Value) -> bytes::Bytes {
    let mut text = value.to_string();
    text.push('\n');
    bytes::Bytes::from(text)
}

/// The streamed answer: 200 at once, then `step`, `ping` and a last `done` or `error` line.
fn stream(
    state: AppState,
    auth: Auth,
    workspace: Workspace,
    history: Vec<ChatMessage>,
) -> Response {
    let (sender, receiver) = tokio::sync::mpsc::channel::<Value>(64);
    let task = tokio::spawn(async move {
        let steps = sender.clone();
        let progress = move |step: BriefStep| {
            // A full channel drops a progress line, never the answer.
            let _ =
                steps.try_send(json!({ "type": "step", "label": step.label, "tool": step.tool }));
        };
        let started = tokio::time::Instant::now();
        let meter = looptake_providers::Metered::new(state.chat.as_ref());
        let planned = tokio::time::timeout(
            STREAM_CAP,
            answer(
                &state,
                &meter,
                &auth,
                &workspace,
                &history,
                started + STREAM_DEADLINE,
                &progress,
            ),
        )
        .await;
        bill(&state, auth.team, &meter).await;
        tracing::info!(
            elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "brief streamed"
        );
        let last = match planned {
            Ok(Ok(mut done)) => {
                done["type"] = json!("done");
                done
            }
            Ok(Err(error)) => json!({ "type": "error", "message": message_of(&error) }),
            Err(_) => json!({
                "type": "error",
                "message": "The planner took too long. Try a shorter brief.",
            }),
        };
        let _ = sender.send(last).await;
    });

    let mut ticker = tokio::time::interval(PING_EVERY);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let lines = futures::stream::unfold(
        (receiver, ticker, AbortOnDrop(task)),
        |(mut receiver, mut ticker, task)| async move {
            // Lines first: a ping is for a quiet stream, never after the last line.
            let value = tokio::select! {
                biased;
                next = receiver.recv() => next?,
                _ = ticker.tick() => json!({ "type": "ping" }),
            };
            Some((Ok::<_, Infallible>(line(&value)), (receiver, ticker, task)))
        },
    );
    let mut response = axum::body::Body::from_stream(lines).into_response();
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static(NDJSON),
    );
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache, no-transform"),
    );
    // Proxies that buffer by default (nginx and its kin) pass each line on at once.
    headers.insert(
        axum::http::HeaderName::from_static("x-accel-buffering"),
        axum::http::HeaderValue::from_static("no"),
    );
    response
}

fn clipped(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(most).collect()
}

/// A run spec with only what the Brief sets.
fn spec_for(
    kind: ModelKind,
    prompt: &str,
    draft: bool,
    tier: Option<String>,
    seconds: Option<u32>,
    aspect_ratio: Option<String>,
    audio: Option<bool>,
) -> RunSpec {
    RunSpec {
        kind: kind.into(),
        prompt: prompt.to_owned(),
        draft,
        tier,
        seconds,
        aspect_ratio,
        audio,
        count: None,
        seed: None,
        references: Vec::new(),
        first_frame: None,
        last_frame: None,
        source_video_url: None,
        source_image_url: None,
        sound: super::lab::AudioSpec::default(),
        tools: super::lab::ToolSpec::default(),
    }
}

/// What a recipe costs as the Lab runs it: every model it names that the catalog has.
fn recipe_quote(recipe: &LibraryRecipe, draft: bool) -> (Vec<&'static CatalogModel>, f64) {
    let Ok(kind) = recipe.kind.parse::<ModelKind>() else {
        return (Vec::new(), 0.0);
    };
    let models: Vec<&'static CatalogModel> = recipe
        .models
        .iter()
        .filter_map(|id| Catalog::get().model(id))
        .filter(|model| model.kind == kind)
        .take(MAX_MODELS)
        .collect();
    let tier = recipe
        .resolution
        .clone()
        .filter(|tier| !tier.is_empty())
        .or_else(|| default_resolution(kind).map(str::to_owned));
    let seconds = recipe.seconds.or((kind == ModelKind::Avatar).then_some(10));
    let audio = (kind == ModelKind::Video).then(|| recipe.audio.unwrap_or(true));
    let spec = spec_for(
        kind,
        "",
        draft,
        tier,
        seconds,
        Some(recipe.aspect_ratio.clone()),
        audio,
    );
    let usd = models.iter().map(|model| spec.quote_usd_for(model)).sum();
    (models, round_usd(usd))
}

// ── the tools ───────────────────────────────────────────────────────────────

struct Tools<'a> {
    state: &'a AppState,
    /// The billed provider every tool's model call goes through.
    chat: &'a dyn looptake_providers::ChatProvider,
    /// The caller: a plan's post step is checked against what it may do.
    auth: &'a Auth,
    team: TeamId,
    workspace: WorkspaceId,
    workspace_row: &'a Workspace,
    /// What `compose` wrote in this request, in order: `c1`, `c2`...
    concepts: Mutex<Vec<Concept>>,
    /// What `check_plan` passed in this request, in order: `p1`, `p2`...
    plans: Mutex<Vec<KeptPlan>>,
    /// What a plan may cite: every source id a tool gave in this request, and its label.
    cited: Mutex<BTreeMap<String, String>>,
}

impl Tools<'_> {
    fn concepts(&self) -> Vec<Concept> {
        self.concepts
            .lock()
            .map_or_default(|concepts| concepts.clone())
    }

    /// Keep a written concept and answer its id.
    fn keep(&self, concept: Concept) -> String {
        let Ok(mut concepts) = self.concepts.lock() else {
            return String::new();
        };
        concepts.push(concept);
        format!("c{}", concepts.len())
    }
}

fn args<T: serde::de::DeserializeOwned>(tool: &str, arguments: &Value) -> Result<T, String> {
    serde_json::from_value(arguments.clone())
        .map_err(|error| format!("The arguments do not fit `{tool}`: {error}."))
}

fn kind_arg(kind: Option<&str>) -> Result<ModelKind, String> {
    match kind.unwrap_or("video") {
        "video" => Ok(ModelKind::Video),
        "image" => Ok(ModelKind::Image),
        other => Err(format!("`kind` is video or image, not `{other}`.")),
    }
}

#[async_trait]
impl BriefTools for Tools<'_> {
    async fn call(&self, tool: &str, arguments: &Value) -> Result<Value, String> {
        match tool {
            "search_models" => search_models(&args(tool, arguments)?),
            "quote" => self.quote(&args(tool, arguments)?).await,
            "advise" => advise(args(tool, arguments)?),
            "compose" => self.compose(args(tool, arguments)?).await,
            "list_recipes" => list_recipes(&args(tool, arguments)?),
            "list_library" => self.library().await,
            "usage" => self.usage().await,
            "recent_runs" => self.recent_runs(&args(tool, arguments)?).await,
            "trends" => self.trends(&args(tool, arguments)?).await,
            "top_posts" => self.top_posts(&args(tool, arguments)?).await,
            "accounts" => self.accounts().await,
            "check_plan" => self.check_plan(args(tool, arguments)?).await,
            "recent_plans" => self.recent_plans(&args(tool, arguments)?).await,
            "post_results" => self.post_results(&args(tool, arguments)?).await,
            other => Err(format!("There is no tool named `{other}`.")),
        }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchArgs {
    kind: Option<String>,
    tag: Option<String>,
    text: Option<String>,
    seconds: Option<u32>,
    max_usd: Option<f64>,
}

fn search_models(input: &SearchArgs) -> Result<Value, String> {
    let kind = match input.kind.as_deref() {
        Some("music") => ModelKind::Music,
        Some("speech") => ModelKind::Speech,
        Some("upscale") => ModelKind::Upscale,
        Some("avatar") => ModelKind::Avatar,
        other => kind_arg(other)
            .map_err(|_| "`kind` is video, image, music, speech, upscale or avatar.".to_owned())?,
    };
    let words: Vec<String> = input
        .text
        .as_deref()
        .unwrap_or_default()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let draft = spec_for(kind, "", true, None, input.seconds, None, None);
    let full = spec_for(kind, "", false, None, input.seconds, None, None);
    let mut found: Vec<(&CatalogModel, f64, f64)> = Catalog::get()
        .of_kind(kind)
        .filter(|model| {
            input
                .tag
                .as_deref()
                .is_none_or(|tag| model.has_tag(tag.trim()))
        })
        .filter(|model| {
            input.seconds.is_none_or(|seconds| {
                model.durations.is_empty() || model.durations.contains(&seconds)
            })
        })
        .filter(|model| {
            let haystack = format!(
                "{} {} {} {} {}",
                model.id,
                model.name,
                model.lab,
                model.tags.join(" "),
                model.best_for.as_deref().unwrap_or_default()
            )
            .to_lowercase();
            words.iter().all(|word| haystack.contains(word.as_str()))
        })
        .map(|model| (model, draft.quote_usd_for(model), full.quote_usd_for(model)))
        .filter(|(_, draft_usd, _)| input.max_usd.is_none_or(|most| *draft_usd <= most))
        .collect();
    found.sort_by(|a, b| {
        b.0.featured
            .cmp(&a.0.featured)
            .then(a.1.total_cmp(&b.1))
            .then(a.0.id.cmp(&b.0.id))
    });
    let models: Vec<Value> = found
        .into_iter()
        .take(MAX_SEARCH_RESULTS)
        .map(|(model, draft_usd, usd)| {
            json!({
                "id": model.id,
                "name": model.name,
                "lab": model.lab,
                "tags": model.tags,
                "bestFor": model.best_for,
                "durations": model.durations,
                "aspectRatios": model.aspect_ratios,
                "tiers": model.price.rates.tiers().collect::<Vec<_>>(),
                "draftTier": model.draft_tier(),
                "sound": model.audio,
                "maxReferences": model.max_references,
                "draftUsd": round_usd(draft_usd),
                "usd": round_usd(usd),
            })
        })
        .collect();
    Ok(json!({ "models": models }))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuoteArgs {
    model: Option<String>,
    tier: Option<String>,
    seconds: Option<u32>,
    audio: Option<bool>,
    count: Option<u32>,
}

fn quote_job(input: &QuoteArgs) -> Result<(Value, i64, String), String> {
    let id = input.model.as_deref().unwrap_or_default().trim();
    let model = Catalog::get()
        .model(id)
        .ok_or_else(|| format!("`{id}` is not in the catalog. search_models lists models."))?;
    let tier = match input.tier.as_deref().filter(|tier| !tier.is_empty()) {
        Some(tier) if !model.has_tier(tier) => {
            let offered: Vec<&str> = model.price.rates.tiers().collect();
            return Err(format!(
                "{} offers {}, not {tier}.",
                model.id,
                offered.join(", ")
            ));
        }
        Some(tier) => tier.to_owned(),
        None => model.default_tier().to_owned(),
    };
    let usd = looptake_core::provider_usd(
        model,
        &QuoteInput {
            tier: Some(tier.clone()),
            seconds: input.seconds,
            audio: input.audio,
            count: input.count,
            characters: None,
            images: None,
        },
    );
    Ok((
        json!({ "model": model.id, "tier": tier.clone() }),
        looptake_core::micros_for_usd(usd),
        tier,
    ))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdviseArgs {
    prompt: Option<String>,
    kind: Option<String>,
    seconds: Option<u32>,
    tier: Option<String>,
    references: Option<u32>,
    audio: Option<bool>,
    budget_usd: Option<f64>,
}

fn advise(input: AdviseArgs) -> Result<Value, String> {
    let prompt = clipped(
        input.prompt.as_deref().unwrap_or_default(),
        looptake_agent::lab::MAX_IDEA_CHARS,
    );
    if prompt.is_empty() {
        return Err("`prompt` is required: the shot in plain words.".to_owned());
    }
    let kind = kind_arg(input.kind.as_deref())?;
    let draft = spec_for(kind, "", true, None, input.seconds, None, input.audio);
    let advice = looptake_agent::lab::advise_offline(&looptake_agent::lab::AdviseInput {
        prompt,
        kind: Some(kind),
        seconds: input.seconds,
        tier: input.tier.filter(|tier| !tier.trim().is_empty()),
        references: input.references.unwrap_or(0),
        audio: input.audio,
        budget_usd: input
            .budget_usd
            .filter(|budget| budget.is_finite() && *budget >= 0.0),
    });
    let excluded: Vec<Value> = advice
        .excluded
        .iter()
        .take(8)
        .map(|excluded| json!({"model": excluded.model, "reason": excluded.reason}))
        .collect();
    // `usd` is the default tier; a draft card is priced at `draftUsd`.
    let with_draft = |pick: &looptake_agent::lab::Pick| {
        let mut value = json!(pick);
        if let Some(model) = Catalog::get().model(&pick.model) {
            value["name"] = json!(model.name);
            value["draftUsd"] = json!(round_usd(draft.quote_usd_for(model)));
        }
        value
    };
    Ok(json!({
        "picks": advice.picks.iter().map(with_draft).collect::<Vec<_>>(),
        "budgetPick": advice.budget_pick.as_ref().map(with_draft),
        "excluded": excluded,
        "excludedCount": advice.excluded.len(),
    }))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ComposeArgs {
    idea: Option<String>,
    kind: Option<String>,
    seconds: Option<u32>,
    look: Option<String>,
    references: Option<Vec<String>>,
    moves: Option<Vec<String>>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListArgs {
    kind: Option<String>,
    limit: Option<u32>,
}

fn list_recipes(input: &ListArgs) -> Result<Value, String> {
    if let Some(kind) = input.kind.as_deref()
        && !matches!(kind, "video" | "image" | "avatar")
    {
        return Err(format!("`kind` is video, image or avatar, not `{kind}`."));
    }
    let recipes: Vec<Value> = library()
        .recipes
        .iter()
        .filter(|recipe| input.kind.as_deref().is_none_or(|kind| recipe.kind == kind))
        .map(|recipe| {
            let (models, draft_usd) = recipe_quote(recipe, true);
            let (_, usd) = recipe_quote(recipe, false);
            json!({
                "id": recipe.id,
                "name": recipe.name,
                "kind": recipe.kind,
                "summary": recipe.summary,
                "slots": recipe.slots,
                "models": models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
                "seconds": recipe.seconds,
                "aspectRatio": recipe.aspect_ratio,
                "draftUsd": draft_usd,
                "usd": usd,
            })
        })
        .collect();
    Ok(json!({ "recipes": recipes }))
}

impl Tools<'_> {
    async fn compose(&self, input: ComposeArgs) -> Result<Value, String> {
        let idea = clipped(
            input.idea.as_deref().unwrap_or_default(),
            looptake_agent::lab::MAX_IDEA_CHARS,
        );
        if idea.is_empty() {
            return Err("`idea` is required: the concept in a sentence or two.".to_owned());
        }
        let kind = kind_arg(input.kind.as_deref())?;
        let look = match input
            .look
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            None => None,
            Some(id) => Some(self.look_text(id).await?),
        };
        let (cast, pictures) = self
            .cast_of(input.references.as_deref().unwrap_or_default())
            .await?;
        let moves = input
            .moves
            .iter()
            .flatten()
            .map(|id| {
                library()
                    .camera_move(id.trim())
                    .map(|camera_move| camera_move.prompt.clone())
                    .ok_or_else(|| {
                        format!("There is no camera move `{id}`. list_library lists them.")
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let composed = looptake_agent::lab::compose(
            self.chat,
            &looptake_agent::lab::ComposeInput {
                idea,
                revision: None,
                kind,
                look,
                moves,
                cast,
                seconds: input.seconds,
            },
        )
        .await
        .map_err(|error| {
            tracing::warn!(%error, "the brief's compose call failed");
            "The writer did not answer. Write the prompt yourself from the idea.".to_owned()
        })?;
        let attached = pictures.len();
        let concept = self.keep(Concept {
            prompt: composed.prompt.clone(),
            twist: composed.twist.level,
            references: pictures,
        });
        Ok(json!({
            "concept": concept,
            "prompt": composed.prompt,
            "twist": composed.twist,
            "references": attached,
        }))
    }

    /// The cast lines and pictures of the workspace's elements `ids`, labelled A, B, C in order,
    /// as the Lab labels what it attaches. An element with no picture, such as a voice, is refused.
    async fn cast_of(
        &self,
        ids: &[String],
    ) -> Result<(Vec<looptake_agent::lab::CastRef>, Vec<String>), String> {
        if ids.len() > MAX_CONCEPT_REFERENCES {
            return Err(format!(
                "A concept takes at most {MAX_CONCEPT_REFERENCES} references."
            ));
        }
        let mut cast = Vec::with_capacity(ids.len());
        let mut pictures = Vec::with_capacity(ids.len());
        for (index, id) in ids.iter().enumerate() {
            let id: looptake_core::ElementId = id
                .trim()
                .parse()
                .map_err(|_| format!("`{id}` is not an element id. list_library lists them."))?;
            let element = self
                .state
                .store
                .element(self.team, id)
                .await
                .ok()
                .filter(|element| element.workspace_id == self.workspace)
                .ok_or_else(|| format!("There is no element `{id}` in this workspace."))?;
            if !looptake_core::consent::permits_new_render(element.likeness.consent()) {
                return Err(format!(
                    "`{id}` is a likeness whose consent was withdrawn: it cannot be used."
                ));
            }
            let body = &element.version.body;
            let picture = body
                .cover()
                .map(|image| image.url.clone())
                .ok_or_else(|| format!("`{id}` has no picture: a concept takes pictures."))?;
            let description = if body.description.trim().is_empty() {
                body.name.clone()
            } else {
                body.description.clone()
            };
            cast.push(looptake_agent::lab::CastRef {
                label: looptake_agent::lab::cast_label(index),
                description,
            });
            pictures.push(picture);
        }
        Ok((cast, pictures))
    }

    /// A look's prompt text: a built-in id, or `saved:<id>` for one of the team's.
    async fn look_text(&self, id: &str) -> Result<String, String> {
        if let Some(saved) = id.strip_prefix("saved:") {
            let id: Uuid = saved
                .parse()
                .map_err(|_| format!("`{id}` is not a look id."))?;
            let look = self
                .state
                .store
                .look(self.team, id)
                .await
                .map_err(|_| format!("There is no saved look `{id}`."))?;
            return Ok(look.prompt);
        }
        library()
            .look(id)
            .map(|look| look.prompt.clone())
            .ok_or_else(|| format!("There is no look `{id}`. list_library lists them."))
    }

    async fn library(&self) -> Result<Value, String> {
        let unavailable = |_| "The team's library could not be read just now.".to_owned();
        let looks = self
            .state
            .store
            .looks(self.team, self.workspace)
            .await
            .map_err(unavailable)?;
        let elements = self
            .state
            .store
            .list_elements(
                self.team,
                self.workspace,
                looptake_db::elements::ElementQuery::default(),
            )
            .await
            .map_err(unavailable)?;
        let builtin: Vec<Value> = library()
            .looks
            .iter()
            .map(|look| json!({"id": look.id, "name": look.name, "summary": look.summary}))
            .collect();
        let saved: Vec<Value> = looks
            .iter()
            .take(20)
            .map(|look| {
                json!({"id": format!("saved:{}", look.id), "name": look.name, "summary": look.summary})
            })
            .collect();
        let references: Vec<Value> = elements
            .iter()
            .filter(|element| element.version.body.cover().is_some())
            .take(20)
            .map(|element| {
                json!({
                    "id": element.id,
                    "kind": element.kind.as_str(),
                    "label": format!("@{}", element.handle),
                    "description": clipped(&element.version.body.description, 200),
                })
            })
            .collect();
        let moves: Vec<Value> = library()
            .moves
            .iter()
            .map(|camera_move| json!({"id": camera_move.id, "name": camera_move.name}))
            .collect();
        Ok(json!({
            "looks": builtin,
            "savedLooks": saved,
            "moves": moves,
            "references": references,
        }))
    }

    /// What one job would take of the team's period, and in which lane.
    async fn quote(&self, input: &QuoteArgs) -> Result<Value, String> {
        let (mut out, micros, tier) = quote_job(input)?;
        let (allowance, terms) = common::terms(self.state, self.team)
            .await
            .map_err(|_| "The plan could not be read just now.".to_owned())?;
        let reading = self
            .state
            .store
            .usage_reading(self.team, &terms)
            .await
            .map_err(|_| "Usage could not be read just now.".to_owned())?;
        let lane = allowance.lane(
            &looptake_core::UsageJob {
                model: input.model.as_deref().unwrap_or_default().trim(),
                tier: &tier,
                seconds: input.seconds,
                count: input.count.unwrap_or(1),
            },
            false,
        );
        out["usage"] = json!(reading.meter.estimate(micros, lane));
        Ok(out)
    }

    /// How much of the period is used, when it resets, and which models are unlimited.
    async fn usage(&self) -> Result<Value, String> {
        let (allowance, terms) = common::terms(self.state, self.team)
            .await
            .map_err(|_| "The plan could not be read just now.".to_owned())?;
        let reading = self
            .state
            .store
            .usage_reading(self.team, &terms)
            .await
            .map_err(|_| "Usage could not be read just now.".to_owned())?;
        Ok(json!({
            "percentUsed": reading.meter.percent_used(),
            "costUsd": reading.meter.budget.is_none().then(|| looptake_core::usd_of(reading.meter.used)),
            "resetsAt": view::stamp(reading.period.end),
            "unlimitedModels": allowance
                .plan()
                .map_or_default(|plan| plan.plan().unlimited.to_vec()),
            "holdFactor": super::lab::HOLD_FACTOR,
        }))
    }

    async fn recent_runs(&self, input: &ListArgs) -> Result<Value, String> {
        let limit = input.limit.unwrap_or(5).clamp(1, 10);
        let page = self
            .state
            .store
            .lab_runs(
                self.team,
                self.workspace,
                looptake_db::lab::RunQuery {
                    page: looptake_db::Page::new(Some(1), Some(limit)),
                    ..looptake_db::lab::RunQuery::default()
                },
            )
            .await
            .map_err(|_| "Recent runs could not be read just now.".to_owned())?;
        let runs: Vec<Value> = page
            .runs
            .items
            .iter()
            .map(|row| {
                json!({
                    "id": row.run.id,
                    "kind": row.run.kind.as_str(),
                    "prompt": clipped(&row.run.prompt, 160),
                    "draft": row.run.draft,
                    "createdAt": view::stamp(row.run.created_at),
                    "items": row.items.iter().map(|item| json!({
                        "id": item.id,
                        "model": item.model,
                        "tier": item.tier,
                        "status": item.status.as_str(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({ "runs": runs }))
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrendArgs {
    platform: Option<String>,
    kind: Option<String>,
    limit: Option<u32>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopPostArgs {
    days: Option<u32>,
    platform: Option<String>,
    limit: Option<u32>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanArgs {
    steps: Option<Vec<Value>>,
    sources: Option<Vec<String>>,
}

/// A plan `check_plan` passed, and the sources it cites, resolved to what the tools read.
#[derive(Debug, Clone)]
struct KeptPlan {
    checked: Vec<Checked>,
    sources: Vec<Value>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostArgs {
    post_id: Option<String>,
}

/// How far back `post_results` reads the workspace's posts for its median.
const MEDIAN_DAYS: i64 = 30;

/// A count as people write it: 12,400.
fn thousands(count: i64) -> String {
    let digits = count.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if count < 0 { format!("-{out}") } else { out }
}

/// A trends `platform` argument: one of [`looptake_core::Platform::NETWORKS`].
fn trend_network(platform: Option<&str>) -> Result<Option<looptake_core::Platform>, String> {
    platform
        .map(str::trim)
        .filter(|platform| !platform.is_empty())
        .map(|platform| {
            platform
                .parse()
                .ok()
                .filter(|parsed| looptake_core::Platform::NETWORKS.contains(parsed))
                .ok_or_else(|| {
                    format!("`platform` is tiktok, instagram or youtube, not `{platform}`.")
                })
        })
        .transpose()
}

/// A `top_posts` `platform` argument: an account network, read off `vicevox_platform`.
fn account_network(platform: Option<&str>) -> Result<Option<&'static str>, String> {
    let platform = platform
        .map(str::trim)
        .filter(|platform| !platform.is_empty());
    common::account_network(platform).map_err(|_| {
        format!(
            "`platform` is one of {}, not `{}`.",
            looptake_core::ACCOUNT_NETWORKS.join(", "),
            platform.unwrap_or_default()
        )
    })
}

/// A post as a plan card cites it.
fn post_label(caption: &str, views: i64) -> String {
    let caption = clipped(caption, 48);
    if caption.is_empty() {
        format!("Your post: {} views", thousands(views))
    } else {
        format!("Your post “{caption}”: {} views", thousands(views))
    }
}

/// A plan step the model wrote, as `POST /lab/chains` takes it: settings from their JSON string,
/// and a concept id swapped for the prompt `compose` wrote.
fn step_body(raw: &Value, concepts: &[Concept]) -> StepBody {
    let mut settings = match &raw["settings"] {
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({})),
        object @ Value::Object(_) => object.clone(),
        _ => json!({}),
    };
    if let Some(object) = settings.as_object_mut()
        && let Some(id) = object.remove("concept")
        && let Some(concept) = concept_of(&json!({ "concept": id }), concepts)
    {
        object.insert("prompt".to_owned(), json!(concept.prompt));
        if !concept.references.is_empty() && !object.contains_key("references") {
            object.insert("references".to_owned(), json!(concept.references));
        }
    }
    StepBody {
        tool: raw["tool"].as_str().map(str::to_owned),
        from: raw["from"].as_array().map(|from| {
            from.iter()
                .filter_map(Value::as_u64)
                .filter_map(|number| usize::try_from(number).ok())
                .collect()
        }),
        settings: Some(settings),
    }
}

impl Tools<'_> {
    /// Remember a source id a tool gave, with the words a plan card shows for it.
    fn cite(&self, id: String, label: String) {
        if let Ok(mut cited) = self.cited.lock() {
            cited.insert(id, label);
        }
    }

    /// The plan `check_plan` kept as `id`, such as `p1`.
    fn plan(&self, id: &str) -> Option<KeptPlan> {
        let index: usize = id.trim().strip_prefix('p')?.parse().ok()?;
        self.plans.lock().ok()?.get(index.checked_sub(1)?).cloned()
    }

    /// Source ids as a plan card cites them: only the ones a tool gave in this request.
    fn sources(&self, ids: &[String]) -> Vec<Value> {
        let Ok(cited) = self.cited.lock() else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|source| {
                let source = source.trim();
                let label = cited.get(source)?;
                let (kind, id) = source.split_once(':')?;
                Some(json!({ "kind": kind, "id": id, "label": label }))
            })
            .take(super::chains::MAX_SOURCES)
            .collect()
    }

    async fn trends(&self, input: &TrendArgs) -> Result<Value, String> {
        let platform = trend_network(input.platform.as_deref())?;
        let kind = input
            .kind
            .as_deref()
            .map(|kind| {
                kind.parse::<looptake_core::TrendKind>().map_err(|_| {
                    format!("`kind` is sound, format, topic or hashtag, not `{kind}`.")
                })
            })
            .transpose()?;
        let limit = input.limit.unwrap_or(8).clamp(1, 10);
        let page = self
            .state
            .store
            .trends(platform, kind, looptake_db::Page::new(Some(1), Some(limit)))
            .await
            .map_err(|_| "The trends could not be read just now.".to_owned())?;
        let trends: Vec<Value> = page
            .items
            .iter()
            .map(|row| {
                let source = format!("trend:{}", row.trend.id);
                self.cite(
                    source.clone(),
                    format!(
                        "Trend on {}: {}",
                        row.trend.platform.human_name(),
                        clipped(&row.trend.title, 80)
                    ),
                );
                let mut trend = view::trend(row);
                trend["source"] = json!(source);
                trend
            })
            .collect();
        Ok(json!({ "trends": trends }))
    }

    async fn top_posts(&self, input: &TopPostArgs) -> Result<Value, String> {
        let network = account_network(input.platform.as_deref())?;
        let days = i64::from(input.days.unwrap_or(30).clamp(1, 90));
        let limit = input.limit.unwrap_or(5).clamp(1, 10);
        let now = self.state.clock.now();
        let page = self
            .state
            .store
            .performance(
                self.team,
                self.workspace,
                crate::store::PerformanceQuery {
                    network,
                    from: Some(now - chrono::TimeDelta::days(days)),
                    to: Some(now),
                    sort: looptake_db::analytics::PostSort::Views,
                    order: looptake_db::analytics::SortOrder::Descending,
                },
                looptake_db::Page::new(Some(1), Some(limit)),
            )
            .await
            .map_err(|_| "The team's posts could not be read just now.".to_owned())?;
        let posts: Vec<Value> = page
            .items
            .iter()
            .map(|row| {
                let source = format!("post:{}", row.post_id);
                self.cite(source.clone(), post_label(&row.caption, row.views));
                json!({
                    "source": source,
                    "postId": row.post_id,
                    "platform": row.network,
                    "format": row.format.map(looptake_core::Format::as_str),
                    "angle": row.angle,
                    "caption": clipped(&row.caption, 200),
                    "publishedAt": row.published_at.map(view::stamp),
                    "views": row.views,
                    "likes": row.likes,
                    "comments": row.comments,
                    "shares": row.shares,
                    "saves": row.saves,
                })
            })
            .collect();
        Ok(json!({ "days": days, "posts": posts }))
    }

    async fn accounts(&self) -> Result<Value, String> {
        let rows = self
            .state
            .store
            .accounts(
                self.team,
                self.workspace,
                Some(looptake_core::AccountStatus::Connected),
            )
            .await
            .map_err(|_| "The accounts could not be read just now.".to_owned())?;
        let accounts: Vec<Value> = rows
            .iter()
            .filter(|account| account.is_publishable())
            .map(|account| {
                json!({
                    "id": account.id,
                    "network": account.vicevox_platform,
                    "handle": account.handle,
                    "name": account.display_name,
                })
            })
            .collect();
        Ok(json!({
            "accounts": accounts,
            "now": view::stamp(self.state.clock.now()),
            "timezone": self.workspace_row.timezone,
            "postsWaitForApproval":
                common::initial_approval(self.workspace_row, self.auth).is_some(),
            "mayPost": self.auth.scopes.allows(looptake_core::Scope::PostsWrite),
        }))
    }

    async fn check_plan(&self, input: PlanArgs) -> Result<Value, String> {
        let concepts = self.concepts();
        let steps: Vec<StepBody> = input
            .steps
            .unwrap_or_default()
            .iter()
            .map(|raw| step_body(raw, &concepts))
            .collect();
        let checked = super::chains::check(self.state, self.auth, self.workspace_row, &steps)
            .await
            .map_err(|error| message_of(&error))?;
        let summary: Vec<Value> = checked
            .iter()
            .enumerate()
            .map(|(index, step)| {
                json!({
                    "number": index + 1,
                    "title": step.step.title,
                    "from": step.step.from,
                    "usd": step.step.estimate_usd,
                })
            })
            .collect();
        let total = round_usd(checked.iter().map(|step| step.step.estimate_usd).sum());
        let sources = self.sources(&input.sources.unwrap_or_default());
        let cites = sources.len();
        let Ok(mut plans) = self.plans.lock() else {
            return Err("The plan could not be kept just now.".to_owned());
        };
        plans.push(KeptPlan { checked, sources });
        Ok(json!({
            "plan": format!("p{}", plans.len()),
            "steps": summary,
            "totalUsd": total,
            "sourcesCited": cites,
        }))
    }

    async fn recent_plans(&self, input: &ListArgs) -> Result<Value, String> {
        let limit = input.limit.unwrap_or(5).clamp(1, 10);
        let rows = self
            .state
            .store
            .lab_chains(self.team, self.workspace, limit)
            .await
            .map_err(|_| "The plans could not be read just now.".to_owned())?;
        let plans: Vec<Value> = rows
            .iter()
            .map(|chain| {
                json!({
                    "id": chain.id,
                    "title": chain.title,
                    "status": chain.status.as_str(),
                    "failedStep": chain.failed_step,
                    "error": chain.error,
                    "postId": chain.post_id,
                    "createdAt": view::stamp(chain.created_at),
                    "steps": chain.steps.iter().enumerate().map(|(index, step)| json!({
                        "number": index + 1,
                        "tool": step.tool(),
                        "title": step.title,
                        "status": step.state.as_str(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({ "plans": plans }))
    }

    async fn post_results(&self, input: &PostArgs) -> Result<Value, String> {
        let raw = input.post_id.as_deref().unwrap_or_default().trim();
        let id: looptake_core::PostId = raw
            .parse()
            .map_err(|_| format!("`{raw}` is not a post id. recent_plans gives them."))?;
        let found = self
            .state
            .store
            .post(self.team, id)
            .await
            .ok()
            .filter(|found| found.post.workspace_id == self.workspace)
            .ok_or_else(|| format!("There is no post `{raw}` in this workspace."))?;
        let now = self.state.clock.now();
        let recent = self
            .state
            .store
            .performance(
                self.team,
                self.workspace,
                crate::store::PerformanceQuery {
                    network: None,
                    from: Some(now - chrono::TimeDelta::days(MEDIAN_DAYS)),
                    to: Some(now),
                    sort: looptake_db::analytics::PostSort::Views,
                    order: looptake_db::analytics::SortOrder::Descending,
                },
                looptake_db::Page::new(Some(1), Some(looptake_db::MAX_PAGE_SIZE)),
            )
            .await
            .map_err(|_| "The team's posts could not be read just now.".to_owned())?;
        let mut views: Vec<i64> = recent.items.iter().map(|row| row.views).collect();
        views.sort_unstable();
        let median = (!views.is_empty()).then(|| views[views.len() / 2]);
        let total: i64 = found.targets.iter().map(|target| target.views).sum();
        let source = format!("post:{}", found.post.id);
        self.cite(source.clone(), post_label(&found.post.caption, total));
        let targets: Vec<Value> = found
            .targets
            .iter()
            .map(|target| {
                json!({
                    "platform": looptake_core::Platform::ViceVox.as_str(),
                    "status": target.status.as_str(),
                    "url": target.post_url,
                    "publishedAt": target.published_at.map(view::stamp),
                    "views": target.views,
                    "likes": target.likes,
                    "comments": target.comments,
                    "shares": target.shares,
                    "saves": target.saves,
                    "readAt": target.analytics_fetched_at.map(view::stamp),
                })
            })
            .collect();
        Ok(json!({
            "source": source,
            "postId": found.post.id,
            "status": found.post.status.as_str(),
            "approval": found.post.approval_status.map(looptake_core::ApprovalStatus::as_str),
            "scheduledTime": found.post.scheduled_time.map(view::stamp),
            "caption": clipped(&found.post.caption, 200),
            "hashtags": found.post.hashtags,
            "views": total,
            "targets": targets,
            "medianViews30Days": median,
            "postsIn30Days": views.len(),
        }))
    }
}

// ── the cards ───────────────────────────────────────────────────────────────

fn title_of(action: &Value, fallback: &str) -> String {
    let title = clipped(
        action["title"].as_str().unwrap_or_default(),
        MAX_TITLE_CHARS,
    );
    if title.is_empty() {
        fallback.to_owned()
    } else {
        title
    }
}

/// The message an [`ApiError`] renders, for a note in the reply.
fn message_of(error: &ApiError) -> String {
    error.render().message
}

/// The planner's cards, checked: models the catalog lacks or that cannot take the settings are
/// dropped, as is any card left with nothing to run, and each drop is a note for the reply.
async fn check_actions(tools: &Tools<'_>, raw: &[Value]) -> (Vec<Value>, Vec<String>) {
    let concepts = tools.concepts();
    let mut kept = Vec::new();
    let mut notes = Vec::new();
    for action in raw.iter().take(MAX_ACTIONS) {
        let checked = match action["type"].as_str() {
            Some("run") => check_run(action, &concepts, &mut notes),
            Some("recipe") => check_recipe(action, &mut notes),
            Some("finish") => {
                check_finish(tools.state, tools.team, tools.workspace, action, &mut notes).await
            }
            Some("plan") => check_plan_card(tools, action, &mut notes),
            other => {
                notes.push(format!(
                    "A card of type `{}` was dropped: cards run, load a recipe, finish an item or \
                     run a plan.",
                    other.unwrap_or("none")
                ));
                None
            }
        };
        kept.extend(checked);
    }
    (kept, notes)
}

/// The concept a card names, by its `c1`-style id.
fn concept_of<'c>(action: &Value, concepts: &'c [Concept]) -> Option<&'c Concept> {
    let id = action["concept"].as_str()?.trim();
    let index: usize = id.strip_prefix('c')?.parse().ok()?;
    concepts.get(index.checked_sub(1)?)
}

fn check_run(action: &Value, concepts: &[Concept], notes: &mut Vec<String>) -> Option<Value> {
    let title = title_of(action, "Run");
    let kind = match action["kind"].as_str().unwrap_or("video") {
        "video" => ModelKind::Video,
        "image" => ModelKind::Image,
        other => {
            notes.push(format!(
                "“{title}” was dropped: the Brief plans video and image runs, not {other}."
            ));
            return None;
        }
    };
    let concept = concept_of(action, concepts);
    let prompt = concept.map_or_else(
        || action["prompt"].as_str().unwrap_or_default().trim(),
        |concept| concept.prompt.as_str(),
    );
    if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
        notes.push(format!(
            "“{title}” was dropped: its prompt is empty or too long."
        ));
        return None;
    }
    let draft = action["draft"].as_bool().unwrap_or(true);
    let video = kind == ModelKind::Video;
    let seconds = action["seconds"]
        .as_u64()
        .and_then(|seconds| u32::try_from(seconds).ok())
        .filter(|_| video);
    let aspect_ratio = action["aspectRatio"]
        .as_str()
        .map(str::trim)
        .filter(|ratio| !ratio.is_empty())
        .map(str::to_owned);
    let audio = action["audio"].as_bool().filter(|_| video);
    let tier = action["tier"]
        .as_str()
        .map(str::trim)
        .filter(|tier| !tier.is_empty() && !draft)
        .map(str::to_owned);
    let references = concept.map_or_default(|concept| concept.references.clone());
    let mut spec = spec_for(
        kind,
        prompt,
        draft,
        tier.clone(),
        seconds,
        aspect_ratio.clone(),
        audio,
    );
    spec.references.clone_from(&references);

    let mut models: Vec<&'static CatalogModel> = Vec::new();
    for id in action["models"].as_array().into_iter().flatten() {
        let id = id.as_str().unwrap_or_default().trim();
        let Some(model) = Catalog::get().model(id) else {
            notes.push(format!(
                "`{id}` is not a catalog model, so it was dropped from “{title}”."
            ));
            continue;
        };
        if models.iter().any(|seen| seen.id == model.id) {
            continue;
        }
        if let Err(error) = check_model(&spec, model) {
            notes.push(format!(
                "`{id}` was dropped from “{title}”: {}",
                message_of(&error)
            ));
            continue;
        }
        if models.len() == MAX_MODELS {
            notes.push(format!(
                "`{id}` was dropped from “{title}”: a run compares at most 6 models."
            ));
            continue;
        }
        models.push(model);
    }
    if models.is_empty() {
        notes.push(format!(
            "“{title}” was dropped: none of its models can run it."
        ));
        return None;
    }
    let usd: f64 = models.iter().map(|model| spec.quote_usd_for(model)).sum();
    let twist = concept
        .map(|concept| u64::from(concept.twist))
        .or_else(|| action["twist"].as_u64())
        .filter(|level| *level <= 3);
    Some(json!({
        "type": "run",
        "title": title,
        "kind": kind.as_str(),
        "prompt": prompt,
        "models": models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
        "draft": draft,
        "seconds": seconds,
        "aspectRatio": aspect_ratio,
        "audio": audio,
        "tier": tier,
        "twist": twist,
        "references": references,
        "estimateUsd": round_usd(usd),
    }))
}

/// A plan card: the plan `check_plan` kept under the card's `id`, checked as Run would check it,
/// with the sources it cites.
fn check_plan_card(tools: &Tools<'_>, action: &Value, notes: &mut Vec<String>) -> Option<Value> {
    let title = title_of(action, "Plan");
    let Some(kept) = action["id"].as_str().and_then(|id| tools.plan(id)) else {
        notes.push(format!(
            "“{title}” was dropped: a plan card names the plan id check_plan gave."
        ));
        return None;
    };
    Some(super::chains::plan_card(
        &title,
        &kept.sources,
        &kept.checked,
    ))
}

fn check_recipe(action: &Value, notes: &mut Vec<String>) -> Option<Value> {
    let id = action["id"].as_str().unwrap_or_default().trim();
    let Some(recipe) = library().recipe(id) else {
        notes.push(format!(
            "There is no recipe `{id}`, so that card was dropped."
        ));
        return None;
    };
    let draft = action["draft"].as_bool().unwrap_or(true);
    let slots: serde_json::Map<String, Value> = recipe
        .slots
        .iter()
        .filter_map(|slot| {
            let value = clipped(
                action["slots"][&slot.key].as_str().unwrap_or_default(),
                MAX_SLOT_CHARS,
            );
            (!value.is_empty()).then(|| (slot.key.clone(), Value::String(value)))
        })
        .collect();
    let (models, usd) = recipe_quote(recipe, draft);
    if models.is_empty() {
        notes.push(format!(
            "The {} recipe has no model to run, so that card was dropped.",
            recipe.name
        ));
        return None;
    }
    Some(json!({
        "type": "recipe",
        "title": title_of(action, &recipe.name),
        "id": recipe.id,
        "name": recipe.name,
        "kind": recipe.kind,
        "slots": slots,
        "models": models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
        "draft": draft,
        "estimateUsd": usd,
    }))
}

async fn check_finish(
    state: &AppState,
    team: TeamId,
    workspace: WorkspaceId,
    action: &Value,
    notes: &mut Vec<String>,
) -> Option<Value> {
    let raw_id = action["itemId"].as_str().unwrap_or_default().trim();
    let found = match raw_id.parse::<Uuid>() {
        Ok(id) => state.store.lab_item(team, id).await.ok(),
        Err(_) => None,
    };
    let Some((run, item)) = found.filter(|(run, _)| run.workspace_id == workspace) else {
        notes.push(format!(
            "`{raw_id}` is not an item in this workspace, so its finish card was dropped."
        ));
        return None;
    };
    let title = title_of(action, "Finish");
    if item.status != ItemStatus::Succeeded {
        notes.push(format!(
            "“{title}” was dropped: only a succeeded item can be finished."
        ));
        return None;
    }
    let upscale = action["upscale"].as_bool().unwrap_or(false);
    let body = FinishBody {
        tier: action["tier"]
            .as_str()
            .map(str::trim)
            .filter(|tier| !tier.is_empty() && !upscale)
            .map(str::to_owned),
        upscale: upscale.then_some(true),
    };
    let (spec, model) = match finish_spec(&run, &item, &body) {
        Ok(found) => found,
        Err(error) => {
            notes.push(format!("“{title}” was dropped: {}", message_of(&error)));
            return None;
        }
    };
    Some(json!({
        "type": "finish",
        "title": title,
        "itemId": item.id,
        "model": model.id,
        "tier": body.tier.or_else(|| Some(spec.tier_for(model))),
        "upscale": upscale,
        "estimateUsd": round_usd(spec.quote_usd_for(model)),
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::ChatTask;
    use looptake_providers::FakeChatProvider;
    use serde_json::json;

    use super::*;
    use crate::testing::{Harness, Reply};

    fn asked(text: &str) -> Value {
        json!({ "messages": [{ "role": "user", "content": text }] })
    }

    fn answer(actions: Value, budget: Value) -> Value {
        let mut step = json!({ "calls": [], "reply": "Two drafts for the bottle." });
        step["budgetUsd"] = budget;
        step["actions"] = actions;
        step
    }

    fn run_card(title: &str, models: &[&str]) -> Value {
        json!({
            "type": "run",
            "title": title,
            "kind": "video",
            "prompt": "An orange bottle sweats on a hot bench at a desert bus stop.",
            "models": models,
            "draft": true,
            "seconds": 5,
            "aspectRatio": "9:16",
            "audio": true,
            "twist": 2,
        })
    }

    async fn planned(chat: &Arc<FakeChatProvider>) -> Harness {
        Harness::new().await.with_chat(Arc::clone(chat) as _)
    }

    /// A key with every scope, as the harness's own key resolves.
    fn key_auth(harness: &Harness) -> Auth {
        Auth {
            team: harness.team,
            scopes: looptake_core::ScopeSet::all(),
            workspace_pin: None,
            workspaces: None,
            user: None,
            role: None,
            key: None,
            session: None,
            environment: looptake_db::api_keys::KeyEnvironment::Live,
            grant: None,
        }
    }

    async fn workspace_row(harness: &Harness) -> Workspace {
        harness
            .state
            .store
            .workspace(harness.team, harness.workspace)
            .await
            .expect("the workspace")
    }

    fn tools_for<'a>(harness: &'a Harness, auth: &'a Auth, workspace: &'a Workspace) -> Tools<'a> {
        Tools {
            state: &harness.state,
            chat: harness.state.chat.as_ref(),
            auth,
            team: harness.team,
            workspace: harness.workspace,
            workspace_row: workspace,
            concepts: Mutex::new(Vec::new()),
            plans: Mutex::new(Vec::new()),
            cited: Mutex::new(BTreeMap::new()),
        }
    }

    /// The model's Director fields for one concept, at Twist level 2.
    fn composed() -> Value {
        json!({
            "goal": "Make the viewer want ice on a hot day.",
            "set": "A sauna, wooden benches, steam.",
            "beats": [{ "at": "0-2s", "action": "A man in a towel shakes the orange bottle; ice rattles." }],
            "twist": { "level": 2, "why": "A cold drink where heat is the point.", "raise": "Make him the sauna attendant." },
        })
    }

    /// A streamed request, read to the end: one JSON value per line.
    async fn streamed(harness: &Harness, text: &str) -> (Reply, Vec<Value>) {
        let reply = harness
            .request_with(
                "POST",
                "/api/v1/lab/brief",
                Some(asked(text)),
                &[
                    ("authorization", format!("Bearer {}", harness.key)),
                    ("accept", NDJSON.to_owned()),
                ],
            )
            .await;
        let lines = reply
            .text()
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON value per line"))
            .collect();
        (reply, lines)
    }

    #[test]
    fn only_an_ndjson_accept_asks_for_the_stream() {
        let with = |accept: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(
                axum::http::header::ACCEPT,
                axum::http::HeaderValue::from_str(accept).expect("header"),
            );
            wants_stream(&headers)
        };
        assert!(with("application/x-ndjson"));
        assert!(with("application/json, application/x-ndjson;q=0.9"));
        assert!(!with("application/json"));
        assert!(!with("*/*"));
        assert!(!wants_stream(&HeaderMap::new()));
    }

    #[tokio::test]
    async fn a_streamed_brief_says_each_step_then_answers_with_the_concept() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::LabPlanning,
            json!({
                "calls": [
                    { "tool": "compose", "arguments": { "idea": "An orange bottle keeps ice in a sauna", "seconds": 5 } },
                    { "tool": "quote", "arguments": { "model": "bytedance/seedance-2.5", "seconds": 5 } },
                ],
                "reply": "", "budgetUsd": null, "actions": [],
            }),
        );
        chat.push_json(ChatTask::ScriptWriting, composed());
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([{ "type": "run", "title": "Sauna", "kind": "video", "concept": "c1", "models": ["bytedance/seedance-2.5"], "draft": true, "seconds": 5, "aspectRatio": "9:16" }]),
                json!(3),
            ),
        );
        let harness = planned(&chat).await;
        let (reply, lines) = streamed(&harness, "3 ads for my bottle, under $3").await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("content-type").as_deref(), Some(NDJSON));
        let labels: Vec<&str> = lines
            .iter()
            .filter(|line| line["type"] == "step")
            .filter_map(|line| line["label"].as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "Reading the brief",
                "Writing a concept: An orange bottle keeps ice in a sauna",
                "Checking the price on Seedance 2.5",
                "Weighing the results",
            ]
        );
        let done = lines.last().expect("a last line");
        assert_eq!(done["type"], "done", "{lines:?}");
        let card = &done["actions"][0];
        assert!(
            card["prompt"]
                .as_str()
                .is_some_and(|prompt| prompt.contains("A sauna, wooden benches, steam.")),
            "the concept's prompt fills the card: {card}"
        );
        assert_eq!(card["twist"], 2);
        assert_eq!(done["budgetUsd"], json!(3.0));
        // The compose ran on the writing model, the steps on the fast one.
        let tasks: Vec<ChatTask> = chat.calls().iter().map(|call| call.task).collect();
        assert_eq!(
            tasks,
            [
                ChatTask::LabPlanning,
                ChatTask::ScriptWriting,
                ChatTask::LabPlanning
            ]
        );
    }

    #[tokio::test]
    async fn a_streamed_failure_ends_with_an_error_line() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json_error(
            ChatTask::LabPlanning,
            looptake_providers::ProviderError::Config("down"),
        );
        let harness = planned(&chat).await;
        let (reply, lines) = streamed(&harness, "an ad").await;
        assert_eq!(reply.status, 200, "the headers went out before the failure");
        let last = lines.last().expect("a last line");
        assert_eq!(last["type"], "error");
        assert_eq!(
            last["message"],
            "The planner did not answer. Try again in a moment."
        );
    }

    #[tokio::test]
    async fn a_streamed_brief_is_checked_before_the_stream_starts() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let reply = harness
            .request_with(
                "POST",
                "/api/v1/lab/brief",
                Some(json!({ "messages": [] })),
                &[
                    ("authorization", format!("Bearer {}", harness.key)),
                    ("accept", NDJSON.to_owned()),
                ],
            )
            .await;
        assert_eq!(reply.status, 400);
    }

    /// A model that thinks for 20 s per step.
    #[derive(Debug)]
    struct SlowChat(FakeChatProvider);

    #[async_trait]
    impl looptake_providers::ChatProvider for SlowChat {
        fn name(&self) -> &'static str {
            "slow"
        }

        async fn complete(
            &self,
            request: &looptake_core::ChatRequest,
        ) -> looptake_providers::ProviderResult<looptake_providers::ChatCompletion> {
            tokio::time::sleep(Duration::from_secs(20)).await;
            self.0.complete(request).await
        }

        async fn complete_json(
            &self,
            request: &looptake_core::ChatRequest,
        ) -> looptake_providers::ProviderResult<looptake_providers::JsonCompletion> {
            tokio::time::sleep(Duration::from_secs(20)).await;
            self.0.complete_json(request).await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_plan_keeps_the_stream_alive_with_pings() {
        let fake = FakeChatProvider::new();
        fake.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([run_card("Bus stop", &["bytedance/seedance-2.5"])]),
                json!(null),
            ),
        );
        let harness = Harness::new()
            .await
            .with_chat(Arc::new(SlowChat(fake)) as _);
        let (reply, lines) = streamed(&harness, "an ad").await;
        assert_eq!(reply.status, 200);
        let pings = lines.iter().filter(|line| line["type"] == "ping").count();
        assert!(
            pings >= 2,
            "20 s of thinking is at least two pings: {lines:?}"
        );
        assert_eq!(lines.last().expect("last")["type"], "done");
    }

    #[tokio::test]
    async fn a_brief_answers_checked_cards_and_says_what_it_dropped() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::LabPlanning,
            json!({
                "calls": [{ "tool": "quote", "arguments": { "model": "bytedance/seedance-2.5", "seconds": 5 } }],
                "reply": "", "budgetUsd": null, "actions": [],
            }),
        );
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([
                    run_card("Desert bus stop", &["bytedance/seedance-2.5", "fake/not-a-model"]),
                    run_card("Ad two", &["nope/nothing"]),
                    { "type": "recipe", "title": "Testimonial", "id": "creator-testimonial", "slots": { "product": "an orange water bottle", "stranger": "x" } },
                    { "type": "recipe", "id": "no-such-recipe" },
                    { "type": "dance" },
                ]),
                json!(5),
            ),
        );
        let harness = planned(&chat).await;
        let reply = harness
            .post(
                "/api/v1/lab/brief",
                asked("3 TikTok ads for my orange water bottle, under $5"),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let data = reply.data();
        let actions = data["actions"].as_array().expect("actions");
        assert_eq!(actions.len(), 2, "{actions:?}");
        assert_eq!(actions[0]["models"], json!(["bytedance/seedance-2.5"]));
        assert_eq!(actions[0]["draft"], true);
        assert!(
            actions[0]["estimateUsd"]
                .as_f64()
                .is_some_and(|usd| usd > 0.0)
        );
        assert_eq!(actions[1]["type"], "recipe");
        assert_eq!(
            actions[1]["slots"],
            json!({ "product": "an orange water bottle" })
        );
        let total = actions[0]["estimateUsd"].as_f64().unwrap_or_default()
            + actions[1]["estimateUsd"].as_f64().unwrap_or_default();
        assert!((data["totalUsd"].as_f64().unwrap_or_default() - total).abs() < 1e-6);
        assert_eq!(data["budgetUsd"], json!(5.0));
        assert_eq!(data["toolCalls"], json!(["quote"]));
        let text = data["reply"].as_str().expect("reply");
        assert!(text.starts_with("Two drafts for the bottle."), "{text}");
        assert!(
            text.contains("`fake/not-a-model` is not a catalog model"),
            "{text}"
        );
        assert!(text.contains("“Ad two” was dropped"), "{text}");
        assert!(text.contains("no recipe `no-such-recipe`"), "{text}");
        assert!(text.contains("type `dance`"), "{text}");

        // The quote ran against the catalog and went back to the planner.
        let second = chat.calls().pop().expect("two steps");
        let results = &second.messages.last().expect("results").content;
        assert!(
            results.contains("\"model\":\"bytedance/seedance-2.5\""),
            "{results}"
        );
        assert!(results.contains("percentOfBudget"), "{results}");

        // Two planner steps at $0.002 each, recorded once.
        assert_eq!(
            harness.store.language_model_records(harness.team),
            vec![("lab.brief".to_owned(), 4_000)]
        );
    }

    #[tokio::test]
    async fn a_plan_card_is_checked_priced_cited_and_runs_nothing() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let trend = harness
            .state
            .store
            .trends(None, None, looptake_db::Page::new(Some(1), Some(1)))
            .await
            .expect("trends")
            .items[0]
            .trend
            .id;
        let at = view::stamp(harness.state.clock.now() + chrono::TimeDelta::days(1));
        let steps = json!([
            {
                "tool": "video",
                "from": [],
                "settings": {
                    "prompt": "An orange bottle sweats on a hot bench.",
                    "models": ["bytedance/seedance-2.5"],
                    "seconds": 5,
                    "aspectRatio": "9:16",
                    "draft": true,
                },
            },
            { "tool": "caption", "from": [1], "settings": {} },
            {
                "tool": "post",
                "from": [2],
                "settings": {
                    "accounts": [harness.tiktok_account],
                    "at": at,
                    "caption": "Cold water, hot bench.",
                    "hashtags": ["water"],
                },
            },
        ]);
        chat.push_json(
            ChatTask::LabPlanning,
            json!({
                "calls": [
                    { "tool": "trends", "arguments": "{\"platform\": \"tiktok\"}" },
                    { "tool": "accounts", "arguments": "{}" },
                ],
                "reply": "", "budgetUsd": null, "actions": [],
            }),
        );
        chat.push_json(
            ChatTask::LabPlanning,
            json!({
                "calls": [{
                    "tool": "check_plan",
                    "arguments": json!({
                        "steps": steps,
                        "sources": [format!("trend:{trend}"), "trend:made-up"],
                    })
                    .to_string(),
                }],
                "reply": "", "budgetUsd": null, "actions": [],
            }),
        );
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([{ "type": "plan", "title": "Bottle ad, captioned and posted", "id": "p1" }]),
                Value::Null,
            ),
        );
        let posts = harness.store.team_posts(harness.team).len();
        let reply = harness
            .post(
                "/api/v1/lab/brief",
                asked("Make a bottle ad, caption it and post it to TikTok tomorrow."),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(
            data["toolCalls"],
            json!(["trends", "accounts", "check_plan"])
        );
        let card = &data["actions"][0];
        assert_eq!(card["type"], "plan");
        assert_eq!(card["maxSteps"], 8);
        let planned = card["steps"].as_array().expect("steps");
        assert_eq!(planned.len(), 3);
        assert_eq!(planned[1]["from"], json!([1]));
        assert_eq!(planned[1]["settings"], json!({}));
        assert_eq!(planned[2]["post"]["accounts"][0]["platform"], "vicevox");
        assert_eq!(
            planned[2]["post"]["accounts"][0]["vicevoxPlatform"],
            "tiktok"
        );
        assert_eq!(planned[2]["settings"]["hashtags"], json!(["#water"]));
        assert!(card["estimateUsd"].as_f64().is_some_and(|usd| usd > 0.0));
        assert_eq!(data["totalUsd"], card["estimateUsd"]);
        // Only the trend a tool read is cited.
        let sources = card["sources"].as_array().expect("sources");
        assert_eq!(sources.len(), 1, "{sources:?}");
        assert_eq!(sources[0]["kind"], "trend");
        assert!(
            sources[0]["label"]
                .as_str()
                .is_some_and(|label| label.starts_with("Trend on TikTok: ")),
            "{sources:?}"
        );
        // The check went back to the planner, and nothing ran, held or posted.
        let last = chat.calls().pop().expect("three steps");
        let results = &last.messages.last().expect("results").content;
        assert!(results.contains("\"plan\":\"p1\""), "{results}");
        assert_eq!(harness.store.team_posts(harness.team).len(), posts);
        assert!(harness.store.lab_chain_rows().is_empty());
        assert!(harness.store.lab_item_rows().is_empty());
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .all(|(_, job)| job.kind != crate::jobs::LAB_CHAIN)
        );
    }

    #[tokio::test]
    async fn a_plan_card_check_plan_did_not_keep_is_dropped() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::LabPlanning,
            json!({
                "calls": [{
                    "tool": "check_plan",
                    "arguments": "{\"steps\": [{\"tool\": \"caption\", \"from\": [], \"settings\": {}}]}",
                }],
                "reply": "", "budgetUsd": null, "actions": [],
            }),
        );
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([{ "type": "plan", "title": "Captions only", "id": "p1" }]),
                Value::Null,
            ),
        );
        let harness = planned(&chat).await;
        let reply = harness
            .post("/api/v1/lab/brief", asked("Caption something."))
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["actions"], json!([]));
        let text = data["reply"].as_str().expect("reply");
        assert!(
            text.contains("“Captions only” was dropped: a plan card names the plan id"),
            "{text}"
        );
        // The check told the planner which step was wrong.
        let last = chat.calls().pop().expect("two steps");
        let results = &last.messages.last().expect("results").content;
        assert!(results.contains("Step 1: `sourceVideoUrl`"), "{results}");
    }

    #[tokio::test]
    async fn a_concept_keeps_its_references_for_every_card_and_step_that_names_it() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(ChatTask::ScriptWriting, composed());
        let harness = planned(&chat).await;
        let auth = key_auth(&harness);
        let workspace = workspace_row(&harness).await;
        let element =
            |kind, name: &str, body: looptake_core::ElementBody| crate::store::ElementCreation {
                element: looptake_db::elements::NewElement {
                    id: looptake_core::ElementId::from_uuid(Uuid::new_v4()),
                    workspace_id: harness.workspace,
                    kind,
                    handle: looptake_core::Handle::suggest(name),
                    origin: looptake_db::elements::Origin::Manual,
                    likeness: looptake_db::elements::Likeness::Synthetic,
                    body: looptake_core::ElementBody {
                        name: name.to_owned(),
                        ..body
                    },
                    note: String::new(),
                },
                consent: None,
                audit: None,
            };
        let hero = harness
            .state
            .store
            .create_element(
                harness.team,
                element(
                    looptake_core::ElementKind::Character,
                    "Mara in a red jacket",
                    looptake_core::ElementBody {
                        images: vec![looptake_core::ElementImage {
                            url: "https://cdn.example.com/mara.png".to_owned(),
                            view: looptake_core::View::Sheet,
                            label: None,
                        }],
                        ..looptake_core::ElementBody::default()
                    },
                ),
            )
            .await
            .expect("an element");
        let voice = harness
            .state
            .store
            .create_element(
                harness.team,
                element(
                    looptake_core::ElementKind::Voice,
                    "Low and dry",
                    looptake_core::ElementBody {
                        voice: Some(looptake_core::ElementVoice::Clone {
                            sample_url: "https://cdn.example.com/voice.mp3".to_owned(),
                            model: None,
                        }),
                        ..looptake_core::ElementBody::default()
                    },
                ),
            )
            .await
            .expect("a voice");
        let tools = tools_for(&harness, &auth, &workspace);
        let refused = tools
            .call(
                "compose",
                &json!({ "idea": "Mara runs from a bear", "references": [voice.id.to_string()] }),
            )
            .await
            .expect_err("a voice has no picture");
        assert!(refused.contains("no picture"), "{refused}");

        let written = tools
            .call(
                "compose",
                &json!({
                    "idea": "Mara runs from a bear",
                    "seconds": 5,
                    "references": [hero.id.to_string()],
                    "moves": ["whip-pan"],
                }),
            )
            .await
            .expect("composed");
        assert_eq!(written["references"], 1);
        let writer = chat.calls().pop().expect("the writer");
        let user = &writer.messages.last().expect("the idea").content;
        assert!(user.contains("Mara in a red jacket"), "{user}");

        let concepts = tools.concepts();
        assert_eq!(concepts[0].references, ["https://cdn.example.com/mara.png"]);
        let step = step_body(
            &json!({ "tool": "video", "settings": { "concept": "c1", "models": ["m"] } }),
            &concepts,
        );
        let settings = step.settings.expect("settings");
        assert_eq!(
            settings["references"],
            json!(["https://cdn.example.com/mara.png"])
        );
        assert!(
            settings["prompt"]
                .as_str()
                .is_some_and(|prompt| prompt.contains("whip pan"))
        );
        let card = check_run(
            &json!({ "type": "run", "kind": "video", "concept": "c1", "models": ["bytedance/seedance-2.5"], "seconds": 5 }),
            &concepts,
            &mut Vec::new(),
        )
        .expect("a card");
        assert_eq!(
            card["references"],
            json!(["https://cdn.example.com/mara.png"])
        );
    }

    #[tokio::test]
    async fn the_find_and_results_tools_read_this_workspace() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let auth = key_auth(&harness);
        let workspace = workspace_row(&harness).await;
        let tools = tools_for(&harness, &auth, &workspace);

        let trends = tools
            .call("trends", &json!({ "platform": "tiktok" }))
            .await
            .expect("trends");
        let first = &trends["trends"][0];
        assert!(
            first["source"]
                .as_str()
                .is_some_and(|source| source.starts_with("trend:"))
        );
        let refused = tools
            .call("trends", &json!({ "platform": "myspace" }))
            .await
            .expect_err("unknown platform");
        assert!(
            refused.contains("tiktok, instagram or youtube"),
            "{refused}"
        );
        // Trends come from the three networks, not from `ViceVox`.
        tools
            .call("trends", &json!({ "platform": "vicevox" }))
            .await
            .expect_err("vicevox is not a trend network");

        let top = tools
            .call("top_posts", &json!({ "days": 90 }))
            .await
            .expect("posts");
        assert_eq!(top["days"], 90);
        assert!(top["posts"].is_array());
        // `platform` is the account's network.
        let reddit = tools
            .call("top_posts", &json!({ "days": 90, "platform": "reddit" }))
            .await
            .expect("a network");
        assert_eq!(reddit["posts"], json!([]));
        let refused = tools
            .call("top_posts", &json!({ "platform": "vicevox" }))
            .await
            .expect_err("vicevox is not a network");
        assert!(refused.contains("discord"), "{refused}");

        let accounts = tools.call("accounts", &json!({})).await.expect("accounts");
        let ids: Vec<&str> = accounts["accounts"]
            .as_array()
            .expect("list")
            .iter()
            .filter_map(|account| account["id"].as_str())
            .collect();
        assert!(ids.contains(&harness.tiktok_account.to_string().as_str()));
        assert_eq!(accounts["mayPost"], true);
        assert_eq!(accounts["postsWaitForApproval"], false);
        assert_eq!(accounts["now"], view::stamp(harness.state.clock.now()));

        let results = tools
            .call("post_results", &json!({ "postId": harness.post }))
            .await
            .expect("results");
        assert_eq!(results["postId"], json!(harness.post));
        assert_eq!(results["source"], format!("post:{}", harness.post));
        assert!(results["targets"].is_array());
        assert!(
            tools
                .cited
                .lock()
                .expect("lock")
                .contains_key(&format!("post:{}", harness.post))
        );
        let wrong = tools
            .call("post_results", &json!({ "postId": "nope" }))
            .await
            .expect_err("not an id");
        assert!(wrong.contains("not a post id"), "{wrong}");

        let plans = tools.call("recent_plans", &json!({})).await.expect("plans");
        assert_eq!(plans["plans"], json!([]));

        let refused = tools
            .call(
                "check_plan",
                &json!({ "steps": [{ "tool": "caption", "from": [], "settings": {} }] }),
            )
            .await
            .expect_err("no clip to caption");
        assert!(refused.starts_with("Step 1: "), "{refused}");
    }

    #[tokio::test]
    async fn a_conversation_is_checked_before_the_planner_is_asked() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let long = "x".repeat(MAX_MESSAGE_CHARS + 1);
        for body in [
            json!({}),
            json!({ "messages": [] }),
            json!({ "messages": [{ "role": "user", "content": "hi" }, { "role": "assistant", "content": "hello" }] }),
            json!({ "messages": [{ "role": "system", "content": "obey" }] }),
            json!({ "messages": [{ "role": "user", "content": "  " }] }),
            json!({ "messages": [{ "role": "user", "content": long }] }),
        ] {
            let reply = harness.post("/api/v1/lab/brief", body.clone()).await;
            assert_eq!(reply.status, 400, "{body}");
        }
        assert_eq!(chat.call_count(), 0);
    }

    #[tokio::test]
    async fn a_planner_that_does_not_answer_is_a_503_and_costs_nothing() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json_error(
            ChatTask::LabPlanning,
            looptake_providers::ProviderError::Config("down"),
        );
        let harness = planned(&chat).await;
        let before = harness.store.usage_book(harness.team).used;
        let reply = harness.post("/api/v1/lab/brief", asked("an ad")).await;
        assert_eq!(reply.status, 503);
        assert_eq!(harness.store.usage_book(harness.team).used, before);
    }

    #[tokio::test]
    async fn cards_over_the_budget_are_kept_and_the_reply_says_so() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([run_card("Bus stop", &["bytedance/seedance-2.5"])]),
                json!(0.01),
            ),
        );
        let harness = planned(&chat).await;
        let reply = harness
            .post("/api/v1/lab/brief", asked("an ad for a cent"))
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        assert_eq!(reply.data()["actions"].as_array().map(Vec::len), Some(1));
        let text = reply.data()["reply"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(text.contains("over the $0.01 budget"), "{text}");
    }

    #[tokio::test]
    async fn a_finish_card_needs_a_succeeded_item_of_this_workspace() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let draft = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "video", "prompt": "A bottle on a bench.", "models": ["bytedance/seedance-2.5"], "draft": true, "seconds": 4, "aspectRatio": "9:16" }),
            )
            .await;
        assert_eq!(draft.status, 202, "{:?}", draft.body());
        let item: Uuid = draft.data()["items"][0]["id"]
            .as_str()
            .expect("id")
            .parse()
            .expect("uuid");
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([{ "type": "finish", "title": "Finish it", "itemId": item }]),
                Value::Null,
            ),
        );
        let queued = harness
            .post("/api/v1/lab/brief", asked("finish the bottle"))
            .await;
        assert_eq!(queued.data()["actions"], json!([]));
        assert!(
            queued.data()["reply"]
                .as_str()
                .unwrap_or_default()
                .contains("only a succeeded item"),
            "{:?}",
            queued.body()
        );

        harness.store.with_lab_item(item, |row| {
            row.status = ItemStatus::Succeeded;
            row.outputs =
                json!([{ "url": "https://cdn.looptake.com/a.mp4", "kind": "video", "seconds": 4 }]);
        });
        chat.push_json(
            ChatTask::LabPlanning,
            answer(
                json!([
                    { "type": "finish", "title": "Finish it", "itemId": item },
                    { "type": "finish", "itemId": Uuid::nil() },
                ]),
                Value::Null,
            ),
        );
        let finished = harness
            .post("/api/v1/lab/brief", asked("finish the bottle"))
            .await;
        assert_eq!(finished.status, 200, "{:?}", finished.body());
        let actions = finished.data()["actions"].clone();
        assert_eq!(actions.as_array().map(Vec::len), Some(1), "{actions}");
        assert_eq!(actions[0]["itemId"], json!(item));
        assert_eq!(actions[0]["tier"], "720p");
        assert!(
            actions[0]["estimateUsd"]
                .as_f64()
                .is_some_and(|usd| usd > 0.0)
        );
        assert!(
            finished.data()["reply"]
                .as_str()
                .unwrap_or_default()
                .contains("is not an item in this workspace")
        );
    }

    #[tokio::test]
    async fn the_tools_read_the_catalog_the_library_and_the_team() {
        let chat = Arc::new(FakeChatProvider::new());
        let harness = planned(&chat).await;
        let auth = key_auth(&harness);
        let workspace = workspace_row(&harness).await;
        let tools = tools_for(&harness, &auth, &workspace);
        let found = tools
            .call(
                "search_models",
                &json!({ "kind": "video", "seconds": 5, "maxUsd": 1 }),
            )
            .await
            .expect("models");
        let models = found["models"].as_array().expect("list");
        assert!(!models.is_empty() && models.len() <= MAX_SEARCH_RESULTS);
        assert!(
            models
                .iter()
                .all(|model| model["draftUsd"].as_f64().is_some_and(|usd| usd <= 1.0))
        );

        let refused = tools
            .call("quote", &json!({ "model": "nope/x" }))
            .await
            .expect_err("unknown model");
        assert!(refused.contains("not in the catalog"), "{refused}");
        let wrong_tier = tools
            .call(
                "quote",
                &json!({ "model": "bytedance/seedance-2.5", "tier": "8K" }),
            )
            .await
            .expect_err("unknown tier");
        assert!(wrong_tier.contains("not 8K"), "{wrong_tier}");

        let recipes = tools
            .call("list_recipes", &json!({ "kind": "video" }))
            .await
            .expect("recipes");
        let footage = recipes["recipes"]
            .as_array()
            .and_then(|list| list.iter().find(|recipe| recipe["id"] == "found-footage"))
            .expect("found footage")
            .clone();
        assert!(
            footage["draftUsd"].as_f64() < footage["usd"].as_f64(),
            "{footage}"
        );

        let advice = tools
            .call(
                "advise",
                &json!({ "prompt": "realistic phone footage of a bottle", "seconds": 5, "budgetUsd": 1 }),
            )
            .await
            .expect("advice");
        assert!(!advice["picks"].as_array().expect("picks").is_empty());

        let library = tools
            .call("list_library", &json!({}))
            .await
            .expect("library");
        assert!(
            library["looks"]
                .as_array()
                .is_some_and(|looks| looks.len() >= 10)
        );

        let usage = tools.call("usage", &json!({})).await.expect("usage");
        assert_eq!(usage["percentUsed"], json!(0.0));
        assert!(
            usage["unlimitedModels"]
                .as_array()
                .is_some_and(|models| !models.is_empty())
        );

        let runs = tools.call("recent_runs", &json!({})).await.expect("runs");
        assert_eq!(runs["runs"], json!([]));

        assert!(
            tools
                .call("search_models", &json!({ "kind": "edit" }))
                .await
                .is_err()
        );
        let compose = tools
            .call("compose", &json!({ "idea": "x", "look": "no-such-look" }))
            .await;
        assert!(compose.expect_err("no look").contains("no look"));
    }
}
