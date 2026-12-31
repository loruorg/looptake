//! `/productions`: multi-scene videos from an idea to a posted render. See
//! `looptake_core::production` for the stages and their rules.
//!
//! The API reads and changes a production; the worker's `production.advance` job does the stage
//! work and starts the takes. A change that queues a stage or a take writes the job in the same
//! transaction. A content edit (PATCH) names the revision it read and is refused with 409 when
//! the production changed since; a stage action re-reads and tries again instead.

mod actions;
pub mod view;

use std::collections::BTreeMap;

use axum::extract::{FromRequestParts, State};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use axum::response::Response;
use looptake_core::production::script::Script;
use looptake_core::production::storyboard::Storyboard;
use looptake_core::production::{
    Aspect, Brief, Gate, NewProduction, Production, ProductionError, ProductionStatus, Stage,
    template,
};
use looptake_core::{JobId, WorkspaceId};
use looptake_db::DbError;
use looptake_db::productions::{ListFilter, REVISION_CONFLICT};
use serde_json::{Value, json};
use uuid::Uuid;

pub use actions::{approve, cancel, export, pick, publish, retake, run, timeline, update_timeline};

use self::view::{production_view, summary_view};
use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Query, Scoped, require_verified_owner};
use crate::idempotency::{Claim, claim};
use crate::routes::common;
use crate::state::AppState;

/// The longest look, in characters.
pub const MAX_LOOK_CHARS: usize = 1_000;

/// The longest link to a video to remake.
const MAX_URL_CHARS: usize = 2_048;

/// A path naming a production and one more segment: a stage or a take.
#[derive(Debug, Clone)]
pub struct Pair(pub Uuid, pub String);

impl FromRequestParts<AppState> for Pair {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let axum::extract::Path((id, second)) =
            axum::extract::Path::<(String, String)>::from_request_parts(parts, state)
                .await
                .map_err(|_| ApiError::Invalid("The path is missing an id."))?;
        let id = id
            .parse()
            .map_err(|_| ApiError::Invalid("The id in the path is not a valid id."))?;
        Ok(Self(id, second))
    }
}

/// Read a production, change it, and save it with a look when the change queued work. Tried
/// again from a fresh read when the worker saved first.
pub(crate) async fn change(
    state: &AppState,
    auth: &Auth,
    id: Uuid,
    apply: impl Fn(&mut Production) -> Result<bool, ApiError>,
) -> Result<Production, ApiError> {
    for _ in 0..4 {
        let mut production = state.store.production(auth.team, id).await?;
        auth.may_reach(production.workspace_id)?;
        let look = apply(&mut production)?;
        let job = look.then(|| {
            crate::jobs::production_advance(JobId::generate(state.entropy.as_ref()), &production)
        });
        match state
            .store
            .save_production(auth.team, &production, job)
            .await
        {
            Ok(saved) => return Ok(saved),
            Err(DbError::Conflict { constraint }) if constraint == REVISION_CONFLICT => {}
            Err(other) => return Err(other.into()),
        }
    }
    Err(ApiError::Conflict(
        "The production kept changing while this was saved. Try again.",
    ))
}

/// `GET /productions/templates`.
pub async fn templates(
    _auth: Scoped<crate::extract::GenerationsRead>,
) -> Result<Response, ApiError> {
    Ok(ok(template::all()))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub workspace_id: Option<WorkspaceId>,
    pub series_id: Option<Uuid>,
    pub status: Option<String>,
    pub limit: Option<u32>,
}

/// `GET /productions`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    let status = query
        .status
        .as_deref()
        .map(str::parse::<ProductionStatus>)
        .transpose()
        .map_err(|_| {
            ApiError::Invalid("`status` is idle, running, approval, failed, done or published.")
        })?;
    let rows = state
        .store
        .productions(
            auth.team,
            workspace.id,
            ListFilter {
                series: query.series_id,
                status,
                limit: query.limit.unwrap_or(50),
            },
        )
        .await?;
    Ok(ok(rows.iter().map(summary_view).collect::<Vec<_>>()))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateBody {
    pub title: Option<String>,
    pub template: Option<String>,
    pub idea: Option<String>,
    pub script: Option<String>,
    pub reference_url: Option<String>,
    pub aspect: Option<String>,
    pub seconds: Option<u32>,
    pub language: Option<String>,
    pub look: Option<String>,
    pub camera: Option<String>,
    pub draft: Option<bool>,
    pub cast: Option<Vec<Uuid>>,
    pub series_id: Option<Uuid>,
    pub gates: Option<BTreeMap<String, String>>,
    pub start: Option<bool>,
    pub workspace_id: Option<WorkspaceId>,
}

fn gates_of(given: Option<&BTreeMap<String, String>>) -> Result<Vec<(Stage, Gate)>, ApiError> {
    const REFUSAL: &str = "`gates` maps a stage (script, cast, storyboard, shots, sound, edit, \
                           render, review) to auto or approve.";
    let mut gates = Vec::new();
    for (stage, gate) in given.into_iter().flatten() {
        let stage: Stage = stage.parse().map_err(|_| ApiError::Invalid(REFUSAL))?;
        let gate = match gate.as_str() {
            "auto" => Gate::Auto,
            "approve" => Gate::Approve,
            _ => return Err(ApiError::Invalid(REFUSAL)),
        };
        gates.push((stage, gate));
    }
    Ok(gates)
}

fn look_of(look: Option<&str>) -> Result<Option<String>, ApiError> {
    let look = look.map(str::trim).filter(|look| !look.is_empty());
    if look.is_some_and(|look| look.chars().count() > MAX_LOOK_CHARS) {
        return Err(ApiError::Invalid("`look` is longer than 1,000 characters."));
    }
    Ok(look.map(str::to_owned))
}

fn camera_of(camera: Option<&str>) -> Result<Option<String>, ApiError> {
    let camera = camera.map(str::trim).filter(|camera| !camera.is_empty());
    if let Some(id) = camera
        && looptake_agent::brief::library().camera_move(id).is_none()
    {
        return Err(ApiError::Invalid(
            "`camera` is not a camera move of the presets library.",
        ));
    }
    Ok(camera.map(str::to_owned))
}

fn language_of(language: Option<&str>) -> Result<String, ApiError> {
    let language = language.map_or("en", str::trim);
    let fits = (2..=12).contains(&language.len())
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    if fits {
        Ok(language.to_owned())
    } else {
        Err(ApiError::Invalid(
            "`language` is a BCP 47 tag, such as en or pt-BR.",
        ))
    }
}

/// `POST /productions`.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    let receipt = match claim(&state, &auth, &headers, "POST /productions", &raw).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, raw).await;
    match (&outcome, receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => {
            receipt
                .settle(&state, &auth, 201, &crate::idempotency::enveloped(value))
                .await;
        }
        _ => {}
    }
    Ok(created(outcome?))
}

/// Refuse work that the Director writes unless the team may spend and has credits left.
async fn may_write(state: &AppState, auth: &Auth) -> Result<(), ApiError> {
    require_verified_owner(state, auth.team).await?;
    common::require_usage(state, auth.team).await
}

async fn start(state: &AppState, auth: &Auth, raw: Value) -> Result<Value, ApiError> {
    let body: CreateBody = serde_json::from_value(raw).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "This body names a field POST /productions does not have."
        } else {
            "The request body is not valid JSON for POST /productions."
        })
    })?;
    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let template = body
        .template
        .as_deref()
        .and_then(template::get)
        .ok_or(ProductionError::Template)?;
    let aspect = body
        .aspect
        .as_deref()
        .map(str::parse::<Aspect>)
        .transpose()?;
    let reference_url = body
        .reference_url
        .as_deref()
        .map(|raw| {
            if raw.len() > MAX_URL_CHARS {
                return Err(ApiError::Invalid("`referenceUrl` is too long."));
            }
            common::web_url(raw, "referenceUrl")
        })
        .transpose()?;
    let cast = body.cast.clone().unwrap_or_default();
    if !cast.is_empty() {
        let found = state.store.elements(auth.team, workspace.id, &cast).await?;
        if found.len() != cast.len() {
            return Err(ApiError::Invalid(
                "`cast` names an Element this workspace does not have. GET /elements lists them.",
            ));
        }
    }
    let (series_id, episode) = match body.series_id {
        Some(id) => {
            let series = state.store.series(auth.team, id).await?;
            if series.workspace_id != workspace.id {
                return Err(ApiError::NotFound);
            }
            (
                Some(id),
                Some(state.store.next_episode(auth.team, id).await?),
            )
        }
        None => (None, None),
    };
    let mut production = Production::new(
        NewProduction {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: workspace.id,
            series_id,
            episode,
            title: body.title.clone().unwrap_or_default(),
            template,
            brief: Brief {
                idea: body.idea.clone().unwrap_or_default().trim().to_owned(),
                script: body
                    .script
                    .clone()
                    .map(|script| script.trim().to_owned())
                    .filter(|script| !script.is_empty()),
                reference_url,
                reference: None,
            },
            aspect,
            seconds: body.seconds,
            language: language_of(body.language.as_deref())?,
            look: look_of(body.look.as_deref())?,
            camera: camera_of(body.camera.as_deref())?,
            draft: body.draft.unwrap_or(false),
            cast,
            gates: gates_of(body.gates.as_ref())?,
        },
        state.clock.now(),
    )?;
    let look = body.start.unwrap_or(true);
    if look {
        may_write(state, auth).await?;
        production
            .stages
            .run(Stage::Script, None)
            .map_err(ProductionError::from)?;
    }
    let job = look.then(|| {
        crate::jobs::production_advance(JobId::generate(state.entropy.as_ref()), &production)
    });
    let saved = state
        .store
        .create_production(auth.team, production, job)
        .await?;
    tracing::info!(production = %saved.id, template = %saved.template, "production made");
    Ok(production_view(&saved))
}

/// `GET /productions/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    Ok(ok(production_view(&production)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchBody {
    pub revision: Option<i64>,
    pub title: Option<String>,
    pub gates: Option<BTreeMap<String, String>>,
    pub captions: Option<bool>,
    pub music: Option<bool>,
    pub draft: Option<bool>,
    pub look: Option<String>,
    pub camera: Option<String>,
    pub script: Option<Script>,
    pub storyboard: Option<Storyboard>,
}

/// Apply a PATCH. Script and storyboard edits wait for the stage that is running.
fn patch(production: &mut Production, body: &PatchBody) -> Result<(), ApiError> {
    use looptake_core::production::StageError;
    if let Some(title) = &body.title {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > looptake_core::production::MAX_TITLE_CHARS {
            return Err(ProductionError::Title.into());
        }
        title.clone_into(&mut production.title);
    }
    for (stage, gate) in gates_of(body.gates.as_ref())? {
        production.stages.set_gate(stage, gate);
    }
    let settings = &mut production.settings;
    let mut stale_from: Option<Stage> = None;
    let mut stale = |stage: Stage| {
        stale_from = Some(stale_from.map_or(stage, |known| known.min(stage)));
    };
    if let Some(captions) = body.captions
        && captions != settings.captions
    {
        settings.captions = captions;
        stale(Stage::Edit);
    }
    if let Some(music) = body.music
        && music != settings.music
    {
        settings.music = music;
        stale(Stage::Sound);
    }
    if let Some(draft) = body.draft
        && draft != settings.draft
    {
        settings.draft = draft;
        stale(Stage::Storyboard);
    }
    if body.look.is_some() {
        let look = look_of(body.look.as_deref())?;
        if look != settings.look {
            settings.look = look;
            stale(Stage::Storyboard);
        }
    }
    if body.camera.is_some() {
        settings.camera = camera_of(body.camera.as_deref())?;
    }
    if (body.script.is_some() || body.storyboard.is_some()) && production.stages.active().is_some()
    {
        return Err(ProductionError::Stage(StageError::Busy).into());
    }
    if let Some(script) = &body.script {
        script
            .check(&production.cast)
            .map_err(ProductionError::from)?;
        production.script = Some(script.clone());
        stale(Stage::Cast);
    }
    if let Some(board) = &body.storyboard {
        let script = production
            .script
            .as_ref()
            .ok_or(ProductionError::Missing("script"))?;
        board.check(script).map_err(ProductionError::from)?;
        let old = production.storyboard.take().unwrap_or_default();
        let mut board = board.clone();
        // The chosen takes are the production's to pick, not the caller's to name.
        for shot in &mut board.shots {
            let before = old.shot(shot.id);
            shot.frame = before.and_then(|known| known.frame);
            shot.take = before.and_then(|known| known.take);
        }
        production.storyboard = Some(board);
        stale(Stage::Storyboard);
    }
    if let Some(stage) = stale_from {
        production.stages.mark_stale_from(stage);
    }
    Ok(())
}

/// `PATCH /productions/{id}`: edit the settings, the script or the storyboard. Later stages go
/// stale; nothing runs until a stage is run.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<PatchBody>,
) -> Result<Response, ApiError> {
    let revision = body.revision.ok_or(ApiError::Invalid(
        "`revision` is required: the revision of the production you edited.",
    ))?;
    let mut production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    if production.revision != revision {
        return Err(ApiError::Conflict(
            "The production changed since you read it. Load it again.",
        ));
    }
    patch(&mut production, &body)?;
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

/// `DELETE /productions/{id}`. Its takes stay in the Lab's history.
pub async fn remove(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let production = state.store.production(auth.team, id).await?;
    auth.may_reach(production.workspace_id)?;
    if production.stages.active().is_some() {
        return Err(ApiError::Conflict(
            "A stage is running. Cancel it before you delete the production.",
        ));
    }
    let deleted = state.store.delete_production(auth.team, id).await?;
    if !deleted {
        return Err(ApiError::NotFound);
    }
    Ok(ok(json!({ "id": id, "deleted": true })))
}

#[cfg(test)]
mod tests {
    use looptake_core::production::{Production, Stage};
    use serde_json::{Value, json};
    use uuid::Uuid;

    use crate::store::{ElementStore as _, ProductionStore as _};
    use crate::testing::Harness;

    fn body() -> Value {
        json!({
            "title": "The note in the dryer",
            "template": "micro-drama",
            "idea": "A nurse finds a note in a dryer at 3 a.m.",
            "seconds": 60,
            "look": "Fluorescent night light, green tint.",
            "camera": "handheld-drift",
        })
    }

    fn looks(harness: &Harness) -> Vec<Value> {
        harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::PRODUCTION_ADVANCE)
            .map(|(_, job)| job.payload)
            .collect()
    }

    async fn made(harness: &Harness) -> Production {
        let reply = harness.post("/api/v1/productions", body()).await;
        assert_eq!(reply.status, 201, "{:?}", reply.body());
        let id: Uuid = reply.data()["id"]
            .as_str()
            .expect("id")
            .parse()
            .expect("uuid");
        harness
            .store
            .production(harness.team, id)
            .await
            .expect("stored")
    }

    /// Let the worker's part happen: move `stage` from queued to waiting for approval.
    async fn worker_finishes(harness: &Harness, production: &Production, stage: Stage) {
        let mut moved = harness
            .store
            .production(harness.team, production.id)
            .await
            .expect("stored");
        moved.stages.begin(stage).expect("begins");
        moved.stages.finish(stage).expect("finishes");
        harness
            .store
            .save_production(harness.team, &moved, None)
            .await
            .expect("saved");
    }

    #[tokio::test]
    async fn the_templates_are_listed_with_their_defaults() {
        let harness = Harness::new().await;
        let reply = harness.get("/api/v1/productions/templates").await;
        assert_eq!(reply.status, 200);
        let templates = reply.data();
        assert_eq!(templates.as_array().map(Vec::len), Some(10));
        assert_eq!(templates[1]["id"], "micro-drama");
        assert_eq!(templates[1]["gates"]["script"], "approve");
    }

    #[tokio::test]
    async fn a_new_production_queues_its_script_and_one_look() {
        let harness = Harness::new().await;
        let reply = harness.post("/api/v1/productions", body()).await;
        assert_eq!(reply.status, 201, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["status"], "running");
        assert_eq!(data["stages"][0]["status"], "done");
        assert_eq!(data["stages"][1]["stage"], "script");
        assert_eq!(data["stages"][1]["status"], "queued");
        assert_eq!(data["stages"][1]["gate"], "approve");
        assert_eq!(data["settings"]["aspect"], "9:16");
        assert_eq!(data["settings"]["camera"], "handheld-drift");
        assert!(
            data["stages"][4]["estimateUsd"]
                .as_f64()
                .unwrap_or_default()
                > 0.0
        );
        assert!(data["estimateUsd"].as_f64().unwrap_or_default() > 0.0);
        assert_eq!(looks(&harness), vec![json!({ "productionId": data["id"] })]);

        let listed = harness.get("/api/v1/productions").await;
        assert_eq!(listed.status, 200);
        assert_eq!(listed.data()[0]["id"], data["id"]);
        assert_eq!(listed.data()[0]["stages"][1]["status"], "queued");
    }

    #[tokio::test]
    async fn the_director_writes_only_with_credits_left() {
        let harness = Harness::new().await;
        let production = made(&harness).await;
        worker_finishes(&harness, &production, Stage::Script).await;
        harness.drain().await;
        let refused = harness.post("/api/v1/productions", body()).await;
        assert_eq!(refused.status, 402);
        assert_eq!(refused.error_type().as_deref(), Some("usage_limit_reached"));
        let path = format!("/api/v1/productions/{}/stages", production.id);
        for (stage, notes) in [
            ("script", json!({})),
            ("storyboard", json!({ "notes": "Fewer shots." })),
        ] {
            let again = harness.post(&format!("{path}/{stage}/run"), notes).await;
            assert_eq!(again.status, 402, "{stage}");
        }
        assert_eq!(looks(&harness).len(), 1, "only the first one is queued");

        let mut idle = body();
        idle["start"] = json!(false);
        let kept = harness.post("/api/v1/productions", idle).await;
        assert_eq!(kept.status, 201, "nothing is written yet");
    }

    #[tokio::test]
    async fn an_unverified_owner_starts_no_script() {
        let harness = Harness::new().await;
        harness.store.unverify_email(harness.user);
        let refused = harness.post("/api/v1/productions", body()).await;
        assert_eq!(refused.status, 403);
        assert_eq!(refused.error_type().as_deref(), Some("email_unverified"));
        assert!(looks(&harness).is_empty());
    }

    #[tokio::test]
    async fn a_bad_body_is_refused_with_its_reason() {
        let harness = Harness::new().await;
        for (change, reason) in [
            (
                json!({ "template": "opera" }),
                "`template` is not a production template. GET /productions/templates lists them.",
            ),
            (
                json!({ "aspect": "2:1" }),
                "`aspect` is 9:16, 16:9, 1:1 or 4:5.",
            ),
            (json!({ "seconds": 4 }), "`seconds` is 5 to 600."),
            (
                json!({ "camera": "drone-show" }),
                "`camera` is not a camera move of the presets library.",
            ),
            (
                json!({ "cast": [Uuid::nil()] }),
                "`cast` names an Element this workspace does not have. GET /elements lists them.",
            ),
            (
                json!({ "gates": { "shots": "maybe" } }),
                "`gates` maps a stage (script, cast, storyboard, shots, sound, edit, render, review) to auto or approve.",
            ),
        ] {
            let mut sent = body();
            for (key, value) in change.as_object().expect("object") {
                sent[key] = value.clone();
            }
            let reply = harness.post("/api/v1/productions", sent).await;
            assert_eq!(reply.status, 400, "{change}");
            assert_eq!(reply.message(), reason);
        }
    }

    #[tokio::test]
    async fn a_stage_waits_for_approval_and_approving_queues_the_next() {
        let harness = Harness::new().await;
        let production = made(&harness).await;
        let busy = harness
            .post(
                &format!("/api/v1/productions/{}/stages/script/run", production.id),
                json!({}),
            )
            .await;
        assert_eq!(busy.status, 409);
        assert_eq!(
            busy.message(),
            "Another stage is running. Wait for it, or cancel it."
        );

        worker_finishes(&harness, &production, Stage::Script).await;
        let fetched = harness
            .get(&format!("/api/v1/productions/{}", production.id))
            .await;
        assert_eq!(fetched.data()["status"], "approval");
        let approved = harness
            .post_empty(&format!(
                "/api/v1/productions/{}/stages/script/approve",
                production.id
            ))
            .await;
        assert_eq!(approved.status, 202, "{:?}", approved.body());
        assert_eq!(approved.data()["stages"][1]["status"], "done");
        assert_eq!(approved.data()["stages"][2]["status"], "queued");
        assert_eq!(looks(&harness).len(), 2);

        let again = harness
            .post_empty(&format!(
                "/api/v1/productions/{}/stages/script/approve",
                production.id
            ))
            .await;
        assert_eq!(again.status, 409);
    }

    #[tokio::test]
    async fn cancel_fails_the_running_stage_and_a_revision_runs_it_again_with_notes() {
        let harness = Harness::new().await;
        let production = made(&harness).await;
        let cancelled = harness
            .post_empty(&format!("/api/v1/productions/{}/cancel", production.id))
            .await;
        assert_eq!(cancelled.status, 200);
        assert_eq!(cancelled.data()["status"], "failed");
        assert_eq!(cancelled.data()["stages"][1]["error"], "Cancelled.");
        let revised = harness
            .post(
                &format!("/api/v1/productions/{}/stages/script/run", production.id),
                json!({ "notes": "Make the ending sadder." }),
            )
            .await;
        assert_eq!(revised.status, 202);
        assert_eq!(revised.data()["stages"][1]["status"], "queued");
        assert_eq!(
            revised.data()["stages"][1]["notes"],
            "Make the ending sadder."
        );
        let early = harness
            .post(
                &format!("/api/v1/productions/{}/stages/shots/run", production.id),
                json!({}),
            )
            .await;
        assert_eq!(early.status, 409);
    }

    #[tokio::test]
    async fn a_patch_names_the_revision_it_read() {
        let harness = Harness::new().await;
        let production = made(&harness).await;
        worker_finishes(&harness, &production, Stage::Script).await;
        let path = format!("/api/v1/productions/{}", production.id);
        let stale = harness
            .patch(
                &path,
                json!({ "revision": production.revision, "title": "New" }),
            )
            .await;
        assert_eq!(stale.status, 409);
        let current = harness.get(&path).await.data()["revision"].clone();
        let renamed = harness
            .patch(
                &path,
                json!({ "revision": current, "title": "The second note", "captions": false }),
            )
            .await;
        assert_eq!(renamed.status, 200, "{:?}", renamed.body());
        assert_eq!(renamed.data()["title"], "The second note");
        assert_eq!(renamed.data()["settings"]["captions"], false);
        let script = json!({
            "logline": "A note.",
            "scenes": [{ "id": Uuid::from_u128(1), "heading": "Night.", "summary": "",
                "lines": [{ "id": Uuid::from_u128(2), "speaker": Uuid::from_u128(3), "text": "Hi." }] }],
        });
        let bad = harness
            .patch(
                &path,
                json!({ "revision": renamed.data()["revision"], "script": script }),
            )
            .await;
        assert_eq!(bad.status, 400);
        assert_eq!(
            bad.message(),
            "Scene 1, line 1 names a speaker who is not in the cast."
        );
    }

    #[tokio::test]
    async fn the_timeline_export_and_publish_need_their_stages_first() {
        let harness = Harness::new().await;
        let production = made(&harness).await;
        let id = production.id;
        let timeline = harness
            .get(&format!("/api/v1/productions/{id}/timeline"))
            .await;
        assert_eq!(timeline.status, 400);
        assert_eq!(timeline.message(), "There is no edit yet.");
        let export = harness
            .get(&format!("/api/v1/productions/{id}/export"))
            .await;
        assert_eq!(export.message(), "There is no render yet.");
        let publish = harness
            .post(
                &format!("/api/v1/productions/{id}/publish"),
                json!({ "accounts": [harness.tiktok_account], "caption": "New episode." }),
            )
            .await;
        assert_eq!(publish.status, 400);
        let retake = harness
            .post(
                &format!("/api/v1/productions/{id}/takes"),
                json!({ "owner": Uuid::nil(), "purpose": "frame" }),
            )
            .await;
        assert_eq!(retake.status, 400);
        assert_eq!(retake.message(), "No shot, line or take has that id.");
    }

    #[tokio::test]
    async fn an_episode_gets_the_next_number_and_its_series_lists_it() {
        let harness = Harness::new().await;
        let series = harness
            .post(
                "/api/v1/series",
                json!({ "title": "Dryer Wars", "bible": {
                    "premise": "Two rival laundromats on one street.",
                    "runningJokes": ["The sock that is never found."],
                }}),
            )
            .await;
        assert_eq!(series.status, 201, "{:?}", series.body());
        let series_id = series.data()["id"].clone();
        for number in [1, 2] {
            let mut sent = body();
            sent["seriesId"] = series_id.clone();
            sent["template"] = json!("series-episode");
            let reply = harness.post("/api/v1/productions", sent).await;
            assert_eq!(reply.status, 201, "{:?}", reply.body());
            assert_eq!(reply.data()["episode"], number);
        }
        let fetched = harness
            .get(&format!(
                "/api/v1/series/{}",
                series_id.as_str().expect("id")
            ))
            .await;
        assert_eq!(fetched.status, 200);
        assert_eq!(
            fetched.data()["productions"].as_array().map(Vec::len),
            Some(2)
        );
        assert_eq!(
            fetched.data()["bible"]["runningJokes"],
            json!(["The sock that is never found."])
        );
        let empty = harness
            .post(
                "/api/v1/series",
                json!({ "title": "x", "bible": { "premise": " " } }),
            )
            .await;
        assert_eq!(empty.status, 400);
        // The cast library is read by id.
        assert!(
            harness
                .store
                .list_elements(
                    harness.team,
                    harness.workspace,
                    looptake_db::elements::ElementQuery::default()
                )
                .await
                .is_ok()
        );
    }
}
