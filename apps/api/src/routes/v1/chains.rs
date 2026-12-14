//! `POST /lab/chains` and `GET /lab/chains/{id}`: a Lab plan the customer ran.
//!
//! A plan has at most [`MAX_STEPS`] steps, and a step may take the outputs of earlier ones, named
//! by number in `from`. [`check`] reads each step as `POST /lab/runs` would, with the inputs from
//! earlier steps still to come, prices it and works out its run, so the worker only fills in the
//! inputs. The Brief checks its plan cards with the same function. A post step is checked as
//! `POST /posts` checks a scheduled post, and the worker makes it once its video is ready.
//!
//! Nothing is held here. The worker's `lab.chain` job starts each step when its inputs are ready,
//! and the step holds 1.5 times its quote then, as a run does. The plan must be affordable now:
//! the balance has to cover every step's hold.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::chain::{
    MAX_INPUTS, MAX_STEPS, Output, PostTarget, PostTemplate, RunTemplate, Slot, Step, StepState,
    Work,
};
use looptake_core::{AccountId, LabKind, Scope};
use looptake_db::lab_chains::{LabChain, NewLabChain};
use looptake_db::workspaces::Workspace;
use serde_json::{Value, json};
use uuid::Uuid;

use super::lab::{
    CreateRun, MAX_QUEUED_ITEMS, QUEUE_RETRY_AFTER_SECS, items_of, random_seed, reserve_for,
    script_seconds, settle_receipt, spec_of,
};
use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid, Scoped};
use crate::idempotency::{Claim, claim};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest plan title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;

/// The most sources a plan cites.
pub const MAX_SOURCES: usize = 6;

/// The longest source label, in characters.
const MAX_SOURCE_LABEL_CHARS: usize = 160;

/// The most accounts a post step publishes to.
pub const MAX_POST_ACCOUNTS: usize = 10;

/// The host of the stand-in URL a step is checked with before its input exists. `.invalid`
/// resolves nowhere, so a stand-in that reached a fetch fails at once.
const STAND_IN_HOST: &str = "plan.looptake.invalid";

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanBody {
    pub title: Option<String>,
    pub sources: Option<Vec<SourceBody>>,
    pub steps: Option<Vec<StepBody>>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
}

/// One step as the caller sends it: the tool, the steps it takes from, and its settings.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepBody {
    pub tool: Option<String>,
    pub from: Option<Vec<usize>>,
    pub settings: Option<Value>,
}

/// What a plan cites: a trend, or one of the team's posts.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceBody {
    pub kind: Option<String>,
    pub id: Option<String>,
    pub label: Option<String>,
}

/// A post step's settings.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostSettings {
    accounts: Option<Vec<AccountId>>,
    at: Option<String>,
    timezone: Option<String>,
    caption: Option<String>,
    hashtags: Option<Vec<String>>,
    made_for_kids: Option<bool>,
}

/// One checked step: what the worker runs, the settings to send back on Run, and its model.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub step: Step,
    pub settings: Value,
    pub model: Option<String>,
}

fn at_step(number: usize, reason: ApiError) -> ApiError {
    ApiError::InvalidStep {
        step: number,
        reason: Box::new(reason),
    }
}

/// USD to six places. An empty sum is `-0.0`; adding zero writes it as `0`.
pub(crate) fn round_usd(usd: f64) -> f64 {
    (usd * 1_000_000.0).round() / 1_000_000.0 + 0.0
}

fn stand_in(number: usize) -> String {
    format!("https://{STAND_IN_HOST}/step-{number}")
}

/// Check every step of a plan, in order, as Run would.
///
/// # Errors
///
/// [`ApiError::InvalidStep`] naming the first step that is wrong, and why.
pub async fn check(
    state: &AppState,
    auth: &Auth,
    workspace: &Workspace,
    steps: &[StepBody],
) -> Result<Vec<Checked>, ApiError> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(ApiError::Invalid("A plan has one to eight steps."));
    }
    let mut checked: Vec<Checked> = Vec::with_capacity(steps.len());
    for (index, body) in steps.iter().enumerate() {
        let number = index + 1;
        let step = check_step(state, auth, workspace, &checked, number, body)
            .await
            .map_err(|reason| match reason {
                ApiError::InvalidStep { .. } => reason,
                other => at_step(number, other),
            })?;
        checked.push(step);
    }
    if checked
        .iter()
        .filter(|step| matches!(step.step.work, Work::Post(_)))
        .count()
        > 1
    {
        return Err(ApiError::Invalid("A plan has at most one post step."));
    }
    Ok(checked)
}

/// A step's tool, the earlier steps it names, their outputs and its settings, checked.
struct Read<'a> {
    tool: &'a str,
    from: Vec<usize>,
    inputs: Vec<&'a Checked>,
    outputs: Vec<Output>,
    settings: Value,
}

fn read_step<'a>(
    earlier: &'a [Checked],
    number: usize,
    body: &'a StepBody,
) -> Result<Read<'a>, ApiError> {
    let tool = body.tool.as_deref().map_or_default(str::trim);
    let from = body.from.clone().unwrap_or_default();
    let mut seen = Vec::with_capacity(from.len());
    for &input in &from {
        if input == 0 || input >= number || seen.contains(&input) {
            return Err(ApiError::Invalid(
                "`from` names earlier steps by number, each once.",
            ));
        }
        seen.push(input);
    }
    if from.len() > MAX_INPUTS {
        return Err(ApiError::Invalid("`from` names too many steps."));
    }
    let inputs: Vec<&Checked> = from.iter().map(|&input| &earlier[input - 1]).collect();
    let outputs: Vec<Output> = inputs.iter().map(|input| input.step.output).collect();
    let settings = match body.settings.clone() {
        None | Some(Value::Null) => json!({}),
        Some(object @ Value::Object(_)) => object,
        Some(_) => return Err(ApiError::Invalid("`settings` must be an object.")),
    };
    Ok(Read {
        tool,
        from,
        inputs,
        outputs,
        settings,
    })
}

async fn check_step(
    state: &AppState,
    auth: &Auth,
    workspace: &Workspace,
    earlier: &[Checked],
    number: usize,
    body: &StepBody,
) -> Result<Checked, ApiError> {
    let read = read_step(earlier, number, body)?;
    if read.tool == "post" {
        let slots = looptake_core::chain::post_slots(&read.outputs)
            .map_err(|error| ApiError::Invalid(error.message()))?;
        return check_post(state, auth, workspace, read.from, slots, read.settings).await;
    }
    check_run_step(state, read)
}

fn check_run_step(state: &AppState, read: Read<'_>) -> Result<Checked, ApiError> {
    let kind: LabKind = read.tool.parse().map_err(|_| {
        ApiError::Invalid("`tool` must be a Lab kind, such as video or caption, or post.")
    })?;
    let slots = looptake_core::chain::slots_for(kind, &read.outputs)
        .map_err(|error| ApiError::Invalid(error.message()))?;
    check_run(state, kind, read.from, slots, &read.inputs, read.settings)
}

/// Check and price steps that are all Lab runs, as Run would. A run step reads no workspace, so
/// this needs none: the API prices a preset with it before anyone runs it.
///
/// # Errors
///
/// [`ApiError::InvalidStep`] naming the first step that is wrong, and why.
pub fn check_runs(state: &AppState, steps: &[StepBody]) -> Result<Vec<Checked>, ApiError> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(ApiError::Invalid("A plan has one to eight steps."));
    }
    let mut checked: Vec<Checked> = Vec::with_capacity(steps.len());
    for (index, body) in steps.iter().enumerate() {
        let number = index + 1;
        let step = read_step(&checked, number, body)
            .and_then(|read| check_run_step(state, read))
            .map_err(|reason| at_step(number, reason))?;
        checked.push(step);
    }
    Ok(checked)
}

/// Planned seconds of what fills the step's sources: a join's clips added up.
fn source_seconds(slots: &[Slot], inputs: &[&Checked]) -> Option<u32> {
    let mut clips: Option<u32> = None;
    for (slot, input) in slots.iter().zip(inputs) {
        match slot {
            Slot::SourceVideo | Slot::SourceAudio | Slot::Recording => return input.step.seconds,
            Slot::Clip => {
                clips = Some(clips.unwrap_or(0).saturating_add(input.step.seconds?));
            }
            _ => {}
        }
    }
    clips
}

fn check_run(
    state: &AppState,
    kind: LabKind,
    from: Vec<usize>,
    slots: Vec<Slot>,
    inputs: &[&Checked],
    settings: Value,
) -> Result<Checked, ApiError> {
    let mut body = settings.clone();
    if let Some(object) = body.as_object_mut() {
        object.remove("workspaceId");
        object.insert("kind".to_owned(), json!(kind.as_str()));
    }
    let mut clips = Vec::new();
    for (slot, &input) in slots.iter().zip(&from) {
        let url = json!(stand_in(input));
        match slot {
            Slot::SourceVideo => body["sourceVideoUrl"] = url,
            Slot::SourceImage => body["sourceImageUrl"] = url,
            Slot::SourceAudio => body["sourceAudioUrl"] = url,
            Slot::FirstFrame => body["firstFrame"] = url,
            Slot::Reference => match body["references"].as_array_mut() {
                Some(references) => references.push(url),
                None => body["references"] = Value::Array(vec![url]),
            },
            Slot::Recording | Slot::Track => body["audioUrl"] = url,
            Slot::Clip => clips.push(url),
            Slot::Post => {}
        }
    }
    if !clips.is_empty() {
        body["clips"] = Value::Array(clips);
    }
    let measured = source_seconds(&slots, inputs);
    if let Some(seconds) = measured {
        body["seconds"] = json!(seconds);
    }
    let create: CreateRun = serde_json::from_value(body).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "`settings` names a field `POST /lab/runs` does not take."
        } else {
            "`settings` is not a valid `POST /lab/runs` body."
        })
    })?;
    let (mut spec, models) = spec_of(&create)?;
    if spec.kind == LabKind::Faceswap {
        // `spec_of` refused it without `consent: true`; the run keeps when it was given.
        spec.tools.consent_at = Some(view::stamp(state.clock.now()));
    }
    let made = items_of(&spec, &models);
    let [slot] = made.as_slice() else {
        return Err(ApiError::Invalid(
            "A plan step makes one take: name one model, and one language for a dub.",
        ));
    };
    let seed = spec
        .seed
        .unwrap_or_else(|| random_seed(state.entropy.as_ref()));
    let mut params = spec.params();
    params["seed"] = json!(seed);
    let model = looptake_core::Catalog::get().model(&slot.model);
    let output = match kind {
        LabKind::Image | LabKind::Cutout | LabKind::Relight | LabKind::Expand => Output::Image,
        LabKind::Speech | LabKind::Music => Output::Audio,
        LabKind::Sound
            if spec
                .tools
                .edit
                .as_ref()
                .is_some_and(looptake_core::clip_tools::ClipEdit::makes_audio) =>
        {
            Output::Audio
        }
        LabKind::Dub if spec.source_video_url.is_none() => Output::Audio,
        _ => Output::Video,
    };
    let seconds = match kind {
        LabKind::Image | LabKind::Cutout | LabKind::Relight | LabKind::Expand => None,
        LabKind::Speech => Some(script_seconds(&spec.prompt)),
        LabKind::Video | LabKind::Music => model.and_then(|model| spec.seconds_for(model)),
        LabKind::Trim => match &spec.tools.edit {
            Some(looptake_core::clip_tools::ClipEdit::Trim { start_ms, end_ms }) => {
                Some(end_ms.saturating_sub(*start_ms).div_ceil(1_000).max(1))
            }
            _ => measured,
        },
        LabKind::Speed => match &spec.tools.edit {
            Some(looptake_core::clip_tools::ClipEdit::Speed { factor }) => {
                measured.map(|seconds| looptake_core::clip_tools::sped_seconds(seconds, *factor))
            }
            _ => measured,
        },
        _ => measured.or(spec.seconds),
    };
    let title = run_title(kind, &spec, model);
    let template = RunTemplate {
        kind,
        prompt: spec.prompt.clone(),
        draft: spec.draft,
        params,
        model: slot.model.clone(),
        tier: slot.tier.clone(),
        seed: if slot.seeded {
            i64::try_from(seed).ok()
        } else {
            None
        },
        item_params: slot.params.clone(),
        quote_micros: looptake_core::micros_for_usd(slot.usd),
        reserved_micros: reserve_for(slot.usd),
    };
    let mut settings = settings;
    if let Some(object) = settings.as_object_mut() {
        object.remove("kind");
        object.remove("workspaceId");
    }
    Ok(Checked {
        step: Step {
            title,
            from,
            slots,
            output,
            seconds,
            estimate_usd: round_usd(slot.usd),
            work: Work::Run(template),
            state: StepState::Waiting,
            run_id: None,
            item_id: None,
            post_id: None,
            result: None,
            error: None,
        },
        settings,
        model: (!kind.is_clip_tool()).then(|| slot.model.clone()),
    })
}

/// A step's title in plain words: what it makes, and on which model.
fn run_title(
    kind: LabKind,
    spec: &super::lab::RunSpec,
    model: Option<&looptake_core::catalog::CatalogModel>,
) -> String {
    let name = model.map_or("the model", |model| model.name.as_str());
    let ratio = spec
        .aspect_ratio
        .as_deref()
        .map_or_default(|ratio| format!(", {ratio}"));
    let seconds = spec
        .seconds
        .map_or_default(|seconds| format!(", {seconds} s"));
    match kind {
        LabKind::Video => format!("Video on {name}{seconds}{ratio}"),
        LabKind::Image => format!("Picture on {name}{ratio}"),
        LabKind::Speech => format!("Voice-over on {name}"),
        LabKind::Music => format!("Music on {name}{seconds}"),
        LabKind::Caption => "Captions".to_owned(),
        LabKind::Upscale => format!("Upscale on {name}"),
        LabKind::Dub => match spec.sound.languages.first() {
            Some(language) => format!("Dub into {language} on {name}"),
            None => format!("Dub on {name}"),
        },
        LabKind::Lipsync => format!("Lip-sync on {name}"),
        LabKind::Cutout => "Cut out the background".to_owned(),
        LabKind::Relight => "Relight the picture".to_owned(),
        LabKind::Expand => format!("Expand the picture{ratio}"),
        _ => spec.tools.edit.as_ref().map_or_else(
            || kind.as_str().to_owned(),
            |edit| edit.describe().trim_end_matches('.').to_owned(),
        ),
    }
}

/// A `ViceVox` network as a person reads it: `TikTok` for `tiktok`, the id itself for the rest.
fn network_name(network: &str) -> &str {
    match network.parse::<looptake_core::Platform>() {
        Ok(platform) if looptake_core::Platform::NETWORKS.contains(&platform) => {
            platform.human_name()
        }
        _ => network,
    }
}

async fn check_post(
    state: &AppState,
    auth: &Auth,
    workspace: &Workspace,
    from: Vec<usize>,
    slots: Vec<Slot>,
    settings: Value,
) -> Result<Checked, ApiError> {
    auth.require(Scope::PostsWrite)?;
    let given: PostSettings = serde_json::from_value(settings).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "A post step's `settings` takes accounts, at, timezone, caption, hashtags and \
             madeForKids."
        } else {
            "A post step's `settings` is not valid."
        })
    })?;
    let ids = given.accounts.clone().unwrap_or_default();
    if ids.is_empty() || ids.len() > MAX_POST_ACCOUNTS {
        return Err(ApiError::Invalid(
            "A post step names one to ten connected accounts in `accounts`.",
        ));
    }
    let accounts = state.store.accounts_by_id(auth.team, &ids).await?;
    let mut selected: std::collections::BTreeMap<String, Vec<AccountId>> =
        std::collections::BTreeMap::new();
    let mut targets = Vec::with_capacity(ids.len());
    for id in &ids {
        let account = accounts
            .iter()
            .find(|account| account.id == *id && account.workspace_id == workspace.id)
            .filter(|account| account.is_publishable())
            .ok_or(ApiError::Invalid(
                "`accounts` names an account this workspace has not connected.",
            ))?;
        if targets
            .iter()
            .any(|(target, _): &(PostTarget, String)| target.account_id == account.id)
        {
            continue;
        }
        selected
            .entry(common::VICEVOX.to_owned())
            .or_default()
            .push(account.id);
        targets.push((
            PostTarget {
                account_id: account.id,
                platform: looptake_core::Platform::ViceVox,
                handle: account.handle.clone(),
                vicevox_platform: Some(account.vicevox_platform.clone()),
            },
            network_name(&account.vicevox_platform).to_owned(),
        ));
    }
    let hashtags: Vec<String> = given
        .hashtags
        .clone()
        .unwrap_or_default()
        .iter()
        .map(|tag| {
            tag.trim()
                .trim_start_matches('#')
                .replace(char::is_whitespace, "")
        })
        .filter(|tag| !tag.is_empty())
        .map(|tag| format!("#{tag}"))
        .collect();
    let caption = given.caption.as_deref().map_or_default(str::trim);
    if caption.is_empty() {
        return Err(ApiError::Invalid("A post step needs a `caption`."));
    }
    let timezone = given
        .timezone
        .clone()
        .unwrap_or_else(|| workspace.timezone.clone());
    // The same checks `POST /posts` runs on a scheduled post with a video URL.
    let raw = json!({
        "videoUrl": stand_in(from.first().copied().unwrap_or(1)),
        "selectedAccounts": selected,
        "schedule": "scheduled",
        "scheduledTime": given.at.clone().unwrap_or_default(),
        "timezone": timezone,
        "caption": caption,
        "hashtags": hashtags,
        "declarations": { "madeForKids": given.made_for_kids },
        "workspaceId": workspace.id,
    });
    let create: super::posts::Create = super::posts::read_create(
        raw,
        "A post step's `settings` is not valid.",
        "A post step's `settings` is not valid.",
    )?;
    if given.at.is_none() {
        return Err(ApiError::Invalid(
            "A post step needs `at`: when to publish, as an ISO 8601 instant.",
        ));
    }
    let (_, at, _) = super::posts::resolve_schedule(state, &create)?;
    let at = at.ok_or(ApiError::Invalid("A post step needs `at`."))?;
    let timezone = common::timezone(&timezone)?.name().to_owned();
    if caption.chars().count() > super::posts::MAX_CAPTION {
        return Err(ApiError::Invalid("`caption` is too long."));
    }
    let resolved = super::posts::resolve_targets(state, auth, workspace.id, &create).await?;
    super::posts::validate_caption_for_targets(caption, &hashtags, &resolved)?;
    let declarations = create.declarations.unwrap_or_default();

    let title = format!(
        "Post to {}",
        targets
            .iter()
            .map(|(target, network)| format!("{} on {network}", target.handle))
            .collect::<Vec<_>>()
            .join(" and ")
    );
    let targets: Vec<PostTarget> = targets.into_iter().map(|(target, _)| target).collect();
    let settings = json!({
        "accounts": ids,
        "at": view::stamp(at),
        "timezone": timezone,
        "caption": caption,
        "hashtags": hashtags,
        "madeForKids": given.made_for_kids,
    });
    Ok(Checked {
        step: Step {
            title,
            from,
            slots,
            output: Output::Post,
            seconds: None,
            estimate_usd: 0.0,
            work: Work::Post(PostTemplate {
                targets,
                at,
                timezone,
                caption: caption.to_owned(),
                hashtags,
                declarations,
                approval: common::initial_approval(workspace, auth).is_some(),
                sandbox: !auth.reaches_platforms(),
            }),
            state: StepState::Waiting,
            run_id: None,
            item_id: None,
            post_id: None,
            result: None,
            error: None,
        },
        settings,
        model: None,
    })
}

/// A post step's post, as both views show it.
fn post_view(post: &PostTemplate) -> Value {
    json!({
        "accounts": post.targets.iter().map(|target| json!({
            "id": target.account_id,
            "platform": target.platform.as_str(),
            "vicevoxPlatform": target.vicevox_platform,
            "handle": target.handle,
        })).collect::<Vec<_>>(),
        "at": view::stamp(post.at),
        "timezone": post.timezone,
        "caption": post.caption,
        "hashtags": post.hashtags,
        "approval": post.approval,
    })
}

/// The fields a step shows before and after Run.
fn step_fields(number: usize, step: &Step) -> Value {
    let (model, post) = match &step.work {
        Work::Run(run) => (
            (!run.kind.is_clip_tool()).then(|| run.model.clone()),
            Value::Null,
        ),
        Work::Post(post) => (None, post_view(post)),
    };
    json!({
        "number": number,
        "tool": step.tool(),
        "title": step.title,
        "from": step.from,
        "output": step.output.as_str(),
        "model": model,
        "seconds": step.seconds,
        "estimateUsd": step.estimate_usd,
        "post": post,
    })
}

/// The total of the steps' quotes, in USD.
fn total_usd<'a>(steps: impl Iterator<Item = &'a Step>) -> f64 {
    round_usd(steps.map(|step| step.estimate_usd).sum())
}

/// A plan as the Brief proposes it: a card the customer runs with `POST /lab/chains`.
#[must_use]
pub fn plan_card(title: &str, sources: &[Value], checked: &[Checked]) -> Value {
    let steps: Vec<Value> = checked
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let mut fields = step_fields(index + 1, &step.step);
            fields["settings"] = step.settings.clone();
            fields
        })
        .collect();
    json!({
        "type": "plan",
        "title": title,
        "sources": sources,
        "steps": steps,
        "estimateUsd": total_usd(checked.iter().map(|step| &step.step)),
        "maxSteps": MAX_STEPS,
    })
}

/// A plan the customer ran, and where each step is.
#[must_use]
pub fn chain_view(chain: &LabChain) -> Value {
    let steps: Vec<Value> = chain
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let mut fields = step_fields(index + 1, step);
            fields["status"] = json!(step.state.as_str());
            fields["runId"] = json!(step.run_id);
            fields["itemId"] = json!(step.item_id);
            fields["postId"] = json!(step.post_id);
            fields["result"] = step.result.as_ref().map_or(Value::Null, |result| {
                json!({
                    "url": result.url,
                    "kind": result.kind.as_str(),
                    "seconds": result.seconds,
                })
            });
            fields["error"] = json!(step.error);
            fields
        })
        .collect();
    json!({
        "id": chain.id,
        "workspaceId": chain.workspace_id,
        "title": chain.title,
        "status": chain.status.as_str(),
        "failedStep": chain.failed_step,
        "error": chain.error,
        "estimateUsd": total_usd(chain.steps.iter()),
        "sources": chain.sources,
        "steps": steps,
        "postId": chain.post_id,
        "maxSteps": MAX_STEPS,
        "createdAt": view::stamp(chain.created_at),
        "updatedAt": view::stamp(chain.updated_at),
        "finishedAt": chain.finished_at.map(view::stamp),
    })
}

fn clipped(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(most).collect()
}

/// The sources a plan cites, kept to the known kinds and bounded.
#[must_use]
pub fn sources_of(given: &[SourceBody]) -> Vec<Value> {
    given
        .iter()
        .filter_map(|source| {
            let kind = source.kind.as_deref().map(str::trim)?;
            let id = source
                .id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())?;
            let label = clipped(
                source.label.as_deref().unwrap_or_default(),
                MAX_SOURCE_LABEL_CHARS,
            );
            matches!(kind, "trend" | "post")
                .then(|| json!({ "kind": kind, "id": clipped(id, 64), "label": label }))
        })
        .take(MAX_SOURCES)
        .collect()
}

/// `POST /lab/chains`: run a plan. Checks every step again, then queues the plan's first job.
pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    let receipt = match claim(&state, &auth, &headers, "POST /lab/chains", &raw).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, raw).await;
    settle_receipt(&state, &auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

async fn start(state: &AppState, auth: &Auth, raw: Value) -> Result<Value, ApiError> {
    let body: PlanBody = serde_json::from_value(raw).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "This body names a field this endpoint does not have."
        } else {
            "The request body is not valid JSON for this endpoint."
        })
    })?;
    let steps = body
        .steps
        .as_deref()
        .ok_or(ApiError::Invalid("`steps` is required."))?;
    run_plan(
        state,
        auth,
        Plan {
            title: body.title.as_deref().unwrap_or_default(),
            sources: sources_of(body.sources.as_deref().unwrap_or_default()),
            steps,
            workspace_id: body.workspace_id,
        },
    )
    .await
}

/// A plan to run: what `POST /lab/chains` reads, and what a preset run builds.
#[derive(Debug)]
pub struct Plan<'a> {
    pub title: &'a str,
    /// Already kept to the known kinds: see [`sources_of`].
    pub sources: Vec<Value>,
    pub steps: &'a [StepBody],
    pub workspace_id: Option<looptake_core::WorkspaceId>,
}

/// Check a plan again, then store it and queue its first job. The chain view.
///
/// # Errors
///
/// A wrong step, a workspace that takes no work, the rate limit, the balance or a full queue.
pub async fn run_plan(state: &AppState, auth: &Auth, plan: Plan<'_>) -> Result<Value, ApiError> {
    let title = clipped(plan.title, MAX_TITLE_CHARS);
    if title.is_empty() {
        return Err(ApiError::Invalid("`title` is required."));
    }
    let workspace = common::workspace(state, auth, plan.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let checked = check(state, auth, &workspace, plan.steps).await?;

    // Clip tools run on our servers: each one counts against the same window as a run.
    for step in &checked {
        if let Work::Run(run) = &step.step.work
            && run.kind.is_clip_tool()
        {
            let decision = state.limiter.check(
                crate::ratelimit::Group::ClipTools,
                &format!("team:{}", auth.team),
            );
            if !decision.allowed {
                return Err(ApiError::RateLimited {
                    retry_after_secs: decision.retry_after.unwrap_or(1),
                });
            }
        }
    }
    let holds: i64 = checked
        .iter()
        .filter_map(|step| match &step.step.work {
            Work::Run(run) => Some(run.reserved_micros),
            Work::Post(_) => None,
        })
        .sum();
    let (_, terms) = common::terms(state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    if !reading.meter.fits(holds) {
        return Err(ApiError::over_budget(reading.period.end));
    }
    let active = state.store.active_lab_items(auth.team).await?;
    if crate::store::within_queue_limit(active, 1, MAX_QUEUED_ITEMS).is_err() {
        return Err(ApiError::RateLimited {
            retry_after_secs: QUEUE_RETRY_AFTER_SECS,
        });
    }

    let id = looptake_core::uuid_v4(state.entropy.as_ref());
    let chain = state
        .store
        .start_lab_chain(
            auth.team,
            NewLabChain {
                id,
                workspace_id: workspace.id,
                title,
                sources: Value::Array(plan.sources),
                steps: checked.into_iter().map(|step| step.step).collect(),
            },
            crate::jobs::lab_chain(
                looptake_core::JobId::generate(state.entropy.as_ref()),
                workspace.id,
                id,
            ),
        )
        .await?;
    tracing::info!(chain = %chain.id, steps = chain.steps.len(), "lab plan started");
    Ok(chain_view(&chain))
}

/// `GET /lab/chains/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let chain = state.store.lab_chain(auth.team, id).await?;
    auth.may_reach(chain.workspace_id)?;
    Ok(ok(chain_view(&chain)))
}

#[cfg(test)]
mod tests {
    use looptake_core::Scope;
    use serde_json::{Value, json};

    use crate::testing::Harness;

    const VIDEO_MODEL: &str = "bytedance/seedance-2.5";

    fn video() -> Value {
        json!({
            "tool": "video",
            "from": [],
            "settings": {
                "prompt": "An orange bottle sweats on a hot bench at a desert bus stop.",
                "models": [VIDEO_MODEL],
                "seconds": 5,
                "aspectRatio": "16:9",
                "draft": true,
            },
        })
    }

    fn tomorrow(harness: &Harness) -> String {
        crate::routes::view::stamp(harness.state.clock.now() + chrono::TimeDelta::days(1))
    }

    fn plan(harness: &Harness) -> Value {
        json!({
            "title": "Bottle ad, captioned and posted",
            "sources": [{ "kind": "trend", "id": "t1", "label": "Trend on TikTok: a piano loop" }],
            "steps": [
                video(),
                { "tool": "caption", "from": [1], "settings": {} },
                { "tool": "reframe", "from": [2], "settings": { "aspectRatio": "9:16", "fit": "crop" } },
                {
                    "tool": "post",
                    "from": [3],
                    "settings": {
                        "accounts": [harness.tiktok_account],
                        "at": tomorrow(harness),
                        "caption": "Cold water at a hot bus stop.",
                        "hashtags": ["water", "#summer"],
                    },
                },
            ],
        })
    }

    fn chain_jobs(harness: &Harness) -> Vec<Value> {
        harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::LAB_CHAIN)
            .map(|(_, job)| job.payload)
            .collect()
    }

    #[tokio::test]
    async fn a_plan_runs_as_one_queued_job_and_holds_nothing_until_a_step_starts() {
        let harness = Harness::new().await;
        let before = harness.store.usage_book(harness.team).used;
        let posts = harness.store.team_posts(harness.team).len();
        let reply = harness.post("/api/v1/lab/chains", plan(&harness)).await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["status"], "running");
        assert_eq!(data["maxSteps"], 8);
        let steps = data["steps"].as_array().expect("steps");
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0]["tool"], "video");
        assert_eq!(steps[0]["model"], VIDEO_MODEL);
        assert_eq!(steps[0]["seconds"], 5);
        assert_eq!(steps[1]["from"], json!([1]));
        assert_eq!(steps[1]["title"], "Captions");
        assert_eq!(steps[2]["title"], "Reframe to 9:16, cropped");
        assert_eq!(steps[2]["estimateUsd"], 0.0);
        assert_eq!(steps[3]["output"], "post");
        assert_eq!(steps[3]["post"]["hashtags"], json!(["#water", "#summer"]));
        assert_eq!(steps[3]["post"]["approval"], false);
        assert!(steps.iter().all(|step| step["status"] == "waiting"));
        let total: f64 = steps
            .iter()
            .filter_map(|step| step["estimateUsd"].as_f64())
            .sum();
        assert!(total > 0.0);
        assert!((data["estimateUsd"].as_f64().unwrap_or_default() - total).abs() < 1e-6);
        assert_eq!(data["sources"][0]["label"], "Trend on TikTok: a piano loop");

        // One job moves the plan on; no run, no hold and no post exist yet.
        let id = data["id"].as_str().expect("id");
        assert_eq!(chain_jobs(&harness), vec![json!({ "labChainId": id })]);
        assert!(harness.store.lab_item_rows().is_empty());
        assert_eq!(harness.store.usage_book(harness.team).used, before);
        assert_eq!(harness.store.team_posts(harness.team).len(), posts);

        let fetched = harness.get(&format!("/api/v1/lab/chains/{id}")).await;
        assert_eq!(fetched.status, 200);
        assert_eq!(fetched.data()["steps"], data["steps"]);
    }

    #[tokio::test]
    async fn a_wrong_step_is_named_and_nothing_starts() {
        let harness = Harness::new().await;
        let cases = [
            (
                json!([{ "tool": "caption", "from": [2], "settings": {} }]),
                "Step 1: `from` names earlier steps by number, each once.",
            ),
            (
                json!([{ "tool": "caption", "from": [], "settings": {} }]),
                "Step 1: `sourceVideoUrl` (the clip to caption) is required for a caption run.",
            ),
            (
                json!([video(), { "tool": "join", "from": [1], "settings": {} }]),
                "Step 2: A join takes 2 to 10 earlier videos and at most one earlier track.",
            ),
            (
                json!([video(), { "tool": "remix", "from": [1], "settings": {} }]),
                "Step 2: `mode` (motion or swap) is required for a remix.",
            ),
            (
                json!([{ "tool": "video", "from": [], "settings": { "prompt": "A bottle.", "models": [VIDEO_MODEL, "bytedance/seedance-2.0"], "seconds": 5 } }]),
                "Step 1: A plan step makes one take: name one model, and one language for a dub.",
            ),
            (
                json!([video(), { "tool": "caption", "from": [1], "settings": { "kindOfMagic": true } }]),
                "Step 2: `settings` names a field `POST /lab/runs` does not take.",
            ),
            (json!(vec![video(); 9]), "A plan has one to eight steps."),
        ];
        for (steps, message) in cases {
            let reply = harness
                .post(
                    "/api/v1/lab/chains",
                    json!({ "title": "Wrong", "steps": steps }),
                )
                .await;
            assert_eq!(reply.status, 400, "{message}: {:?}", reply.body());
            assert_eq!(reply.message(), message);
        }
        assert!(chain_jobs(&harness).is_empty());
    }

    #[tokio::test]
    async fn a_plan_the_balance_cannot_hold_is_refused() {
        let harness = Harness::new().await;
        harness.drain().await;
        let reply = harness.post("/api/v1/lab/chains", plan(&harness)).await;
        assert_eq!(reply.status, 402, "{:?}", reply.body());
        assert!(chain_jobs(&harness).is_empty());
    }

    #[tokio::test]
    async fn a_post_step_is_checked_as_a_scheduled_post_would_be() {
        let harness = Harness::new().await;
        let post = |settings: Value| {
            json!({
                "title": "Post it",
                "steps": [video(), { "tool": "post", "from": [1], "settings": settings }],
            })
        };
        let past = crate::routes::view::stamp(harness.state.clock.now());
        let reply = harness
            .post(
                "/api/v1/lab/chains",
                post(json!({ "accounts": [harness.tiktok_account], "at": past, "caption": "Hi." })),
            )
            .await;
        assert_eq!(reply.status, 400);
        assert_eq!(
            reply.message(),
            "Step 2: `scheduledTime` must be in the future."
        );
        let reply = harness
            .post(
                "/api/v1/lab/chains",
                post(json!({ "accounts": [harness.other_account], "at": tomorrow(&harness), "caption": "Hi." })),
            )
            .await;
        assert_eq!(
            reply.message(),
            "Step 2: `accounts` names an account this workspace has not connected."
        );

        // A key that may not post cannot run a plan that posts.
        let key = harness.mint_key(&[Scope::GenerationsWrite, Scope::GenerationsRead]);
        let reply = harness
            .post_as(&key, "/api/v1/lab/chains", plan(&harness))
            .await;
        assert_eq!(reply.status, 403, "{:?}", reply.body());

        // In a workspace that asks for approval, the post waits for a reviewer.
        harness
            .state
            .store
            .set_workspace_approval(harness.team, harness.workspace, true)
            .await
            .expect("approval on");
        let reply = harness.post("/api/v1/lab/chains", plan(&harness)).await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        assert_eq!(reply.data()["steps"][3]["post"]["approval"], true);
    }

    #[tokio::test]
    async fn another_team_cannot_read_a_plan() {
        let harness = Harness::new().await;
        let reply = harness.post("/api/v1/lab/chains", plan(&harness)).await;
        let id = reply.data()["id"].as_str().expect("id").to_owned();
        let missing = harness
            .get(&format!("/api/v1/lab/chains/{}", uuid::Uuid::nil()))
            .await;
        assert_eq!(missing.status, 404);
        let other = harness
            .store
            .lab_chain_rows()
            .into_iter()
            .find(|row| row.id.to_string() == id)
            .expect("stored");
        assert!(
            crate::store::LabStore::lab_chain(harness.store.as_ref(), harness.other_team, other.id)
                .await
                .is_err()
        );
    }
}
