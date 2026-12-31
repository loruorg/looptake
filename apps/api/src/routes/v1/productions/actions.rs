//! What a person or an agent does to a production: run, approve or cancel a stage, re-take or
//! pick a take, edit the timeline, export and publish.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::production::edit::Timeline;
use looptake_core::production::take::Purpose;
use looptake_core::production::{ProductionError, Stage, StageError};
use looptake_db::DbError;
use looptake_db::productions::REVISION_CONFLICT;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::lab::settle_receipt;
use super::view::production_view;
use super::{Pair, change, may_write};
use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid, Scoped};
use crate::idempotency::{Claim, claim};
use crate::state::AppState;

/// The longest revision note, in characters.
const MAX_NOTES_CHARS: usize = 2_000;

/// Do work that starts takes once per `Idempotency-Key`: a retry with the same key and body gets
/// the stored answer. `scope` is what the key is checked against: the production, the stage and
/// the body.
async fn once(
    state: &AppState,
    auth: &Auth,
    headers: &HeaderMap,
    endpoint: &'static str,
    scope: &Value,
    work: impl std::future::Future<Output = Result<Value, ApiError>>,
) -> Result<Response, ApiError> {
    let receipt = match claim(state, auth, headers, endpoint, scope).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = work.await;
    settle_receipt(state, auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

/// A body read as `T`, its fields checked.
fn read<T: serde::de::DeserializeOwned>(raw: Value) -> Result<T, ApiError> {
    let raw = if raw.is_null() { json!({}) } else { raw };
    serde_json::from_value(raw).map_err(|error| crate::extract::body_refusal(&error))
}

fn stage_of(name: &str) -> Result<Stage, ApiError> {
    name.parse().map_err(|_| {
        ApiError::Invalid(
            "The stage is script, cast, storyboard, shots, sound, edit, render or review.",
        )
    })
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunBody {
    notes: Option<String>,
}

/// `POST /productions/{id}/stages/{stage}/run`: run a stage, or run it again with notes. Later
/// stages that ran go stale.
pub async fn run(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Pair(id, stage): Pair,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    let scope = json!({ "production": id, "stage": stage, "body": raw });
    once(
        &state,
        &auth,
        &headers,
        "POST /productions/{id}/stages/{stage}/run",
        &scope,
        async {
            let body: RunBody = read(raw.clone())?;
            run_stage(&state, &auth, id, &stage, body).await
        },
    )
    .await
}

async fn run_stage(
    state: &AppState,
    auth: &Auth,
    id: Uuid,
    stage: &str,
    body: RunBody,
) -> Result<Value, ApiError> {
    let stage = stage_of(stage)?;
    if stage == Stage::Publish {
        return Err(ApiError::Invalid(
            "Publish with POST /productions/{id}/publish.",
        ));
    }
    let notes = body.notes;
    if notes
        .as_deref()
        .is_some_and(|notes| notes.chars().count() > MAX_NOTES_CHARS)
    {
        return Err(ApiError::Invalid(
            "`notes` is longer than 2,000 characters.",
        ));
    }
    // The script is always written. The storyboard is planned again when it comes with notes.
    if stage == Stage::Script || (stage == Stage::Storyboard && notes.is_some()) {
        may_write(state, auth).await?;
    }
    let saved = change(state, auth, id, |production| {
        production
            .stages
            .run(stage, notes.clone())
            .map_err(ProductionError::from)?;
        Ok(true)
    })
    .await?;
    Ok(production_view(&saved))
}

/// `POST /productions/{id}/stages/{stage}/approve`: approve a stage that waits; the next is
/// queued.
pub async fn approve(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Pair(id, stage): Pair,
) -> Result<Response, ApiError> {
    let scope = json!({ "production": id, "stage": stage });
    once(
        &state,
        &auth,
        &headers,
        "POST /productions/{id}/stages/{stage}/approve",
        &scope,
        async {
            let stage = stage_of(&stage)?;
            let saved = change(&state, &auth, id, |production| {
                let next = production
                    .stages
                    .approve(stage)
                    .map_err(ProductionError::from)?;
                Ok(next.is_some())
            })
            .await?;
            Ok(production_view(&saved))
        },
    )
    .await
}

/// `POST /productions/{id}/cancel`: the queued or running stage fails with "Cancelled.". Takes
/// already running finish on their own; a failed take is not billed.
pub async fn cancel(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let saved = change(&state, &auth, id, |production| {
        production.stages.cancel().map_err(ProductionError::from)?;
        for take in &mut production.takes {
            if take.state == looptake_core::chain::StepState::Waiting {
                take.state = looptake_core::chain::StepState::Skipped;
            }
        }
        Ok(false)
    })
    .await?;
    Ok(ok(production_view(&saved)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RetakeBody {
    owner: Option<Uuid>,
    purpose: Option<String>,
    prompt: Option<String>,
}

/// `POST /productions/{id}/takes`: one more take of a shot's frame or video, a line, the music,
/// or a new cast member's sheet.
pub async fn retake(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Id(id): Id<Uuid>,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    let scope = json!({ "production": id, "body": raw });
    once(
        &state,
        &auth,
        &headers,
        "POST /productions/{id}/takes",
        &scope,
        async {
            let body: RetakeBody = read(raw.clone())?;
            make_again(&state, &auth, id, body).await
        },
    )
    .await
}

async fn make_again(
    state: &AppState,
    auth: &Auth,
    id: Uuid,
    body: RetakeBody,
) -> Result<Value, ApiError> {
    let owner = body.owner.ok_or(ApiError::Invalid(
        "`owner` is required: the shot, line, cast member or production the take is for.",
    ))?;
    let purpose = match body.purpose.as_deref() {
        Some("sheet") => Purpose::Sheet,
        Some("frame") => Purpose::Frame,
        Some("video") => Purpose::Video,
        Some("voice") => Purpose::Voice,
        Some("music") => Purpose::Music,
        _ => {
            return Err(ApiError::Invalid(
                "`purpose` is sheet, frame, video, voice or music.",
            ));
        }
    };
    if body.prompt.as_deref().is_some_and(|prompt| {
        prompt.chars().count() > looptake_core::production::storyboard::MAX_PROMPT_CHARS
    }) {
        return Err(ApiError::Invalid(
            "`prompt` is longer than 2,000 characters.",
        ));
    }
    let entropy = std::sync::Arc::clone(&state.entropy);
    let mint = move || looptake_core::uuid_v4(entropy.as_ref());
    let saved = change(state, auth, id, |production| {
        production.retake(owner, purpose, body.prompt.clone(), &mint)?;
        Ok(true)
    })
    .await?;
    Ok(production_view(&saved))
}

/// `POST /productions/{id}/takes/{takeId}/pick`: choose a take that succeeded.
pub async fn pick(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Pair(id, take): Pair,
) -> Result<Response, ApiError> {
    let take: Uuid = take
        .parse()
        .map_err(|_| ApiError::Invalid("The take id in the path is not a valid id."))?;
    let saved = change(&state, &auth, id, |production| {
        production.pick(take)?;
        Ok(false)
    })
    .await?;
    Ok(ok(production_view(&saved)))
}

/// `GET /productions/{id}/timeline`: the edit, its length and the captions' words.
pub async fn timeline(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    let timeline = production
        .timeline
        .as_ref()
        .ok_or(ProductionError::Missing("edit"))?;
    Ok(ok(json!({
        "revision": production.revision,
        "timeline": timeline,
        "durationMs": timeline.duration_ms(),
        "words": timeline.words().iter().map(|word| json!({
            "text": word.text,
            "startMs": word.start_ms,
            "endMs": word.end_ms,
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimelineBody {
    pub revision: Option<i64>,
    pub timeline: Option<Timeline>,
}

/// `PATCH /productions/{id}/timeline`: replace the edit. The render and review go stale.
pub async fn update_timeline(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<TimelineBody>,
) -> Result<Response, ApiError> {
    let revision = body.revision.ok_or(ApiError::Invalid(
        "`revision` is required: the revision of the production you edited.",
    ))?;
    let timeline = body
        .timeline
        .ok_or(ApiError::Invalid("`timeline` is required."))?;
    timeline.check().map_err(ProductionError::from)?;
    let mut production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    if production.revision != revision {
        return Err(ApiError::Conflict(
            "The production changed since you read it. Load it again.",
        ));
    }
    if production.stages.get(Stage::Edit).status.is_active()
        || production.stages.get(Stage::Render).status.is_active()
    {
        return Err(ProductionError::Stage(StageError::Busy).into());
    }
    production.timeline = Some(timeline);
    production.stages.mark_stale_from(Stage::Render);
    let saved = match state
        .store
        .save_production(auth.team, &production, None)
        .await
    {
        Ok(saved) => saved,
        Err(DbError::Conflict { constraint }) if constraint == REVISION_CONFLICT => {
            return Err(ApiError::Conflict(
                "The production changed since you read it. Load it again.",
            ));
        }
        Err(other) => return Err(other.into()),
    };
    Ok(ok(production_view(&saved)))
}

/// `GET /productions/{id}/export`: the files of the last render, and the production as JSON.
pub async fn export(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    let output = production
        .output
        .as_ref()
        .ok_or(ProductionError::Missing("render"))?;
    Ok(ok(json!({
        "videoUrl": output.video_url,
        "posterUrl": output.poster_url,
        "srtUrl": output.srt_url,
        "vttUrl": output.vtt_url,
        "stems": output.stems,
        "durationMs": output.duration_ms,
        "contentHash": output.content_hash,
        "project": production_view(&production),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublishBody {
    pub accounts: Option<Vec<looptake_core::AccountId>>,
    pub at: Option<String>,
    pub timezone: Option<String>,
    pub caption: Option<String>,
    pub hashtags: Option<Vec<String>>,
    pub made_for_kids: Option<bool>,
}

/// `POST /productions/{id}/publish`: post the render through `ViceVox`, as `POST /posts` posts a
/// `videoUrl`: at `at`, or now. The post waits for approval when the workspace asks for it.
pub async fn publish(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<PublishBody>,
) -> Result<Response, ApiError> {
    let production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    let output = production
        .output
        .as_ref()
        .ok_or(ProductionError::Missing("render"))?;
    let mut ready = production.clone();
    ready
        .stages
        .run(Stage::Publish, None)
        .map_err(ProductionError::from)?;
    let accounts = body.accounts.clone().unwrap_or_default();
    if accounts.is_empty() {
        return Err(ApiError::Invalid(
            "`accounts` names one or more connected accounts. GET /accounts lists them.",
        ));
    }
    let mut raw = json!({
        "videoUrl": output.video_url,
        "selectedAccounts": { crate::routes::common::VICEVOX: accounts },
        "caption": body.caption.clone().unwrap_or_default(),
        "hashtags": body.hashtags.clone().unwrap_or_default(),
        "declarations": { "madeForKids": body.made_for_kids },
        "workspaceId": production.workspace_id,
    });
    match &body.at {
        Some(at) => {
            raw["schedule"] = json!("scheduled");
            raw["scheduledTime"] = json!(at);
            raw["timezone"] = json!(body.timezone.clone().unwrap_or_else(|| "UTC".to_owned()));
        }
        None => raw["schedule"] = json!("asap"),
    }
    let wrote = crate::idempotency::Wrote::default();
    let (_, post) = super::super::posts::create_inner(&state, &auth, raw, &wrote).await?;
    let post_id: Option<Uuid> = post["id"].as_str().and_then(|id| id.parse().ok());
    let saved = change(&state, &auth, id, |production| {
        production.post_id = post_id;
        production.stages.complete(Stage::Publish);
        Ok(false)
    })
    .await?;
    let mut view: Value = production_view(&saved);
    view["post"] = post;
    Ok(accepted(view))
}
