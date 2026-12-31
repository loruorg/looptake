//! `production.advance`: move a production on.
//!
//! Each look first settles the production's takes and starts the waiting ones, under its lock
//! ([`crate::production::move_takes`]). Then it does the work of the stage that is queued or
//! running: the Director writes the script; the cast, storyboard, shots and sound stages queue
//! their takes and finish once every take settled; the edit is assembled from the chosen takes;
//! the render draws the timeline; the review checks the render. A stage's gate then marks it done
//! and queues the next, or leaves it waiting for approval.
//!
//! The Director's calls (the script, the storyboard plan, the look at the frames) count on the
//! team's plan at their receipt. With nothing left, a stage that must write fails and says so.
//!
//! Long work (a model call, a render) runs without the lock and is saved against the revision it
//! read; a person who changed the production meanwhile wins, and the work is dropped when its
//! stage moved on. While a stage is active, each look queues one more, a little later each time.

use std::time::Duration;

use looptake_agent::director::{ScriptPrompt, ShotPrompt, plan_shots, write_script};
use looptake_core::TeamId;
use looptake_core::chain::StepState;
use looptake_core::production::cast::CastMember;
use looptake_core::production::stage::StageState;
use looptake_core::production::take::Purpose;
use looptake_core::production::{Production, Stage, Status};
use looptake_db::jobs::{Job, NewJob};
use looptake_providers::Metered;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, record_language_model, team, used_up};

mod render;
mod review;

use render::render;
use review::review;

/// What a `production.advance` job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionPayload {
    pub production_id: Uuid,
    /// Looks since the stage last moved.
    #[serde(default)]
    pub ticks: u32,
}

/// What a stage says when the Director has no credits left to write with.
const OUT_OF_CREDITS: &str =
    "This month's credits are used up. Upgrade or wait for the reset, then run this stage again.";

/// The first wait before the next look, in seconds; each look adds one, up to [`MAX_TICK_SECS`].
pub const TICK_SECS: u64 = 4;

/// The longest wait between two looks, in seconds.
pub const MAX_TICK_SECS: u64 = 30;

/// How long the wait after the `ticks`-th look lasts.
#[must_use]
pub fn tick_wait(ticks: u32) -> chrono::TimeDelta {
    let seconds = (TICK_SECS + u64::from(ticks)).min(MAX_TICK_SECS);
    chrono::TimeDelta::seconds(i64::try_from(seconds).unwrap_or(30))
}

/// The job that looks at a production, as the API and this job queue it.
#[must_use]
pub fn look(
    production: &Production,
    ticks: u32,
    at: Option<chrono::DateTime<chrono::Utc>>,
    id: Uuid,
    key: &str,
) -> NewJob {
    NewJob {
        id: looptake_core::JobId::from_uuid(id),
        workspace_id: Some(production.workspace_id),
        kind: crate::jobs::JobKind::ProductionAdvance.as_str().to_owned(),
        payload: json!({ "productionId": production.id, "ticks": ticks }),
        run_at: at,
        priority: None,
        max_attempts: None,
        dedupe_key: Some(format!(
            "production.advance:{}:{key}:r{}:{ticks}",
            production.id, production.revision
        )),
    }
}

fn active(production: &Production) -> Option<(Stage, Status)> {
    production
        .stages
        .active()
        .map(|state| (state.stage, state.status))
}

/// Look at one production and move it on.
///
/// # Errors
///
/// [`WorkerError`]: a production this team does not have is missing; a store failure and a model
/// failure with attempts left are retried by the runtime.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<Value> {
    let team = team(job)?;
    let input: ProductionPayload = payload(job)?;
    let mint = || context.uuid();
    let id = input.production_id;
    let mut production = context
        .productions
        .advance_takes(team, id, context.now(), &mint)
        .await?;
    let before = active(&production);
    if let Some(state) = production.stages.active().cloned() {
        production = work(context, job, team, production, &state).await?;
        if production
            .takes
            .iter()
            .any(|take| take.state == StepState::Waiting)
        {
            production = context
                .productions
                .advance_takes(team, id, context.now(), &mint)
                .await?;
        }
    }
    let after = active(&production);
    let open = production
        .takes
        .iter()
        .any(looptake_core::production::take::Take::is_open);
    let mut result = json!({
        "productionId": id,
        "status": production.status().as_str(),
        "stage": after.map(|(stage, _)| stage.as_str()),
    });
    if after.is_some() || open {
        let moved = before != after;
        let ticks = if moved {
            0
        } else {
            input.ticks.saturating_add(1)
        };
        let at = if moved {
            context.now()
        } else {
            context.now() + tick_wait(input.ticks)
        };
        let next = look(&production, ticks, Some(at), context.uuid(), "tick");
        context.queue.enqueue(Some(team), &next).await?;
        result["nextLookAt"] = json!(at.to_rfc3339());
    }
    Ok(result)
}

/// Read the production, apply `change` and save it; from a fresh read again when another writer
/// saved first. `change` answers `false` when the production moved on and there is nothing to
/// write.
async fn update(
    context: &WorkerContext,
    team: TeamId,
    id: Uuid,
    change: impl Fn(&mut Production) -> bool,
) -> WorkerResult<Production> {
    for _ in 0..5 {
        let mut production = context.productions.production(team, id).await?;
        if !change(&mut production) {
            return Ok(production);
        }
        if let Some(saved) = context
            .productions
            .save_production(team, &production)
            .await?
        {
            return Ok(saved);
        }
    }
    Err(WorkerError::deferred(
        "the production kept changing under this look",
        Duration::from_secs(5),
    ))
}

/// Whether `stage` is still the run this look started.
fn still(production: &Production, stage: Stage, status: Status, runs: u32) -> bool {
    let state = production.stages.get(stage);
    state.status == status && state.runs == runs
}

/// Write a failure on the run of a stage this look started; nothing when the stage moved on.
async fn fail(
    context: &WorkerContext,
    team: TeamId,
    id: Uuid,
    run: (Stage, Status, u32),
    message: &str,
) -> WorkerResult<Production> {
    let (stage, status, runs) = run;
    update(context, team, id, |production| {
        if !still(production, stage, status, runs) {
            return false;
        }
        production.stages.fail(stage, message);
        true
    })
    .await
}

/// A failure of the stage's work: retried while the job has attempts and the error is passing,
/// else written on the stage.
async fn give_up_or_retry(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    id: Uuid,
    stage: Stage,
    runs: u32,
    error: WorkerError,
) -> WorkerResult<Production> {
    if error.is_retriable() && job.attempts < job.max_attempts {
        return Err(error);
    }
    tracing::warn!(production = %id, stage = stage.as_str(), %error, "a production stage failed");
    let run = (stage, Status::Running, runs);
    fail(context, team, id, run, &error.to_string()).await
}

/// Mark a queued stage running. The production as it stands after, and the stage's run count;
/// `None` when the stage is no longer queued.
async fn begin(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
    stage: Stage,
) -> WorkerResult<(Production, Option<u32>)> {
    let state = production.stages.get(stage);
    if state.status == Status::Running {
        return Ok((production.clone(), Some(state.runs)));
    }
    let saved = update(context, team, production.id, |production| {
        production.stages.begin(stage).is_ok()
    })
    .await?;
    let state = saved.stages.get(stage);
    let runs = (state.status == Status::Running).then_some(state.runs);
    Ok((saved, runs))
}

async fn work(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    production: Production,
    state: &StageState,
) -> WorkerResult<Production> {
    match state.stage {
        Stage::Script => script(context, job, team, &production, state).await,
        Stage::Cast | Stage::Storyboard | Stage::Shots | Stage::Sound => {
            paid(context, job, team, &production, state).await
        }
        Stage::Edit => edit(context, team, &production).await,
        Stage::Render => render(context, job, team, &production).await,
        Stage::Review => review(context, team, &production).await,
        // Never active in the worker: the brief is done at creation and the API publishes.
        Stage::Brief | Stage::Publish => Ok(production),
    }
}

/// The cast as the library has it now, then the members the Director added that are not in the
/// library yet.
async fn cast_of(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
) -> WorkerResult<Vec<CastMember>> {
    let mut ids = production.cast_ids.clone();
    ids.extend(production.cast.iter().map(|member| member.element));
    ids.dedup();
    let library = context
        .productions
        .elements(team, production.workspace_id, &ids)
        .await?;
    let mut cast = library;
    for member in &production.cast {
        if !cast.iter().any(|known| known.element == member.element) {
            cast.push(member.clone());
        }
    }
    Ok(cast)
}

async fn script(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    production: &Production,
    state: &StageState,
) -> WorkerResult<Production> {
    let (mut production, Some(runs)) = begin(context, team, production, Stage::Script).await?
    else {
        return context.productions.production(team, production.id).await;
    };
    if used_up(context, team).await? {
        let run = (Stage::Script, Status::Running, runs);
        return fail(context, team, production.id, run, OUT_OF_CREDITS).await;
    }
    let workspace = production.workspace_id;
    // A video to remake is read once, the first time the script is written.
    if let (Some(url), None) = (&production.brief.reference_url, &production.brief.reference) {
        let read = match context.sources.resolve(url).await {
            Ok(meta) => {
                let meter = Metered::new(context.chat.as_ref());
                let read = looptake_agent::director::reference::read_reference(&meter, &meta).await;
                record_language_model(context, team, workspace, "production.reference", &meter)
                    .await;
                read.map_err(WorkerError::from)
            }
            Err(error) => Err(error.into()),
        };
        match read {
            // Saved at once: a script that fails after it does not pay for a second read.
            Ok(read) => {
                production = update(context, team, production.id, |production| {
                    if !still(production, Stage::Script, Status::Running, runs) {
                        return false;
                    }
                    production.brief.reference = Some(read.clone());
                    true
                })
                .await?;
                if !still(&production, Stage::Script, Status::Running, runs) {
                    return Ok(production);
                }
            }
            Err(error) => {
                return give_up_or_retry(
                    context,
                    job,
                    team,
                    production.id,
                    Stage::Script,
                    runs,
                    error,
                )
                .await;
            }
        }
    }
    let cast = cast_of(context, team, &production).await?;
    let bible = match production.series_id {
        Some(series) => context.productions.bible(team, series).await?,
        None => None,
    };
    let mint = || context.uuid();
    let prompt = ScriptPrompt {
        production: &production,
        cast: &cast,
        bible: bible.as_ref(),
        notes: state.notes.as_deref(),
    };
    let meter = Metered::new(context.chat.as_ref());
    let drafted = write_script(&meter, &prompt, &mint).await;
    record_language_model(context, team, workspace, "production.script", &meter).await;
    match drafted {
        Ok(drafted) => {
            update(context, team, production.id, |production| {
                if !still(production, Stage::Script, Status::Running, runs) {
                    return false;
                }
                production.cast.clone_from(&cast);
                production.cast.extend(drafted.new_cast.iter().cloned());
                production.script = Some(drafted.script.clone());
                let _ = production.stages.finish(Stage::Script);
                true
            })
            .await
        }
        Err(error) => {
            give_up_or_retry(
                context,
                job,
                team,
                production.id,
                Stage::Script,
                runs,
                error.into(),
            )
            .await
        }
    }
}

/// What each paid stage makes.
const fn purposes(stage: Stage) -> &'static [Purpose] {
    match stage {
        Stage::Cast => &[Purpose::Sheet],
        Stage::Storyboard => &[Purpose::Frame],
        Stage::Shots => &[Purpose::Video],
        Stage::Sound => &[Purpose::Voice, Purpose::Music],
        _ => &[],
    }
}

/// Whether the storyboard must be planned again: there is none, it no longer fits the script,
/// or the run came with notes.
fn needs_plan(production: &Production, state: &StageState) -> bool {
    state.notes.is_some()
        || match (&production.storyboard, &production.script) {
            (Some(board), Some(script)) => board.check(script).is_err(),
            _ => true,
        }
}

async fn paid(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    production: &Production,
    state: &StageState,
) -> WorkerResult<Production> {
    let stage = state.stage;
    let mint = || context.uuid();
    if state.status == Status::Queued {
        let board = if stage == Stage::Storyboard && needs_plan(production, state) {
            let run = (stage, Status::Queued, state.runs);
            if used_up(context, team).await? {
                return fail(context, team, production.id, run, OUT_OF_CREDITS).await;
            }
            let prompt = ShotPrompt {
                production,
                notes: state.notes.as_deref(),
            };
            let meter = Metered::new(context.chat.as_ref());
            let planned = plan_shots(&meter, &prompt, &mint).await;
            let workspace = production.workspace_id;
            record_language_model(context, team, workspace, "production.storyboard", &meter).await;
            match planned {
                Ok(board) => Some(board),
                Err(error) => {
                    let error = WorkerError::from(error);
                    if error.is_retriable() && job.attempts < job.max_attempts {
                        return Err(error);
                    }
                    return fail(context, team, production.id, run, &error.to_string()).await;
                }
            }
        } else {
            None
        };
        let cast = if stage == Stage::Cast {
            Some(cast_of(context, team, production).await?)
        } else {
            None
        };
        return update(context, team, production.id, |production| {
            if production.stages.get(stage).status != Status::Queued {
                return false;
            }
            if let Some(board) = &board {
                production.storyboard = Some(board.clone());
            }
            if let Some(cast) = &cast {
                production.cast.clone_from(cast);
            }
            if stage == Stage::Sound && production.sound.is_none() {
                production.sound = Some(production.default_sound());
            }
            production.prune_takes();
            for purpose in purposes(stage) {
                if let Err(error) = production.queue(*purpose, &mint) {
                    production.stages.fail(stage, error.to_string());
                    return true;
                }
            }
            let _ = production.stages.begin(stage);
            true
        })
        .await;
    }
    let runs = state.runs;
    if purposes(stage)
        .iter()
        .any(|purpose| !production.progress(*purpose).settled())
    {
        return Ok(production.clone());
    }
    let saved = update(context, team, production.id, |production| {
        if !still(production, stage, Status::Running, runs) {
            return false;
        }
        let mut failed = Vec::new();
        for purpose in purposes(stage) {
            production.choose(*purpose);
            // A missing sheet leaves its member drawn from words, and a missing track leaves the
            // cut without music: neither stops the production.
            if matches!(purpose, Purpose::Frame | Purpose::Video | Purpose::Voice) {
                failed.extend(production.progress(*purpose).failed);
            }
        }
        if let Some((number, error)) = failed.first() {
            let owner = match stage {
                Stage::Sound => "Line",
                _ => "Shot",
            };
            production
                .stages
                .fail(stage, format!("{owner} {number}: {error}"));
        } else {
            let _ = production.stages.finish(stage);
        }
        true
    })
    .await?;
    if stage == Stage::Cast {
        // Members the Director added go to the library once they have a picture.
        let library = context
            .productions
            .elements(team, saved.workspace_id, &saved.cast_ids)
            .await?;
        let new: Vec<CastMember> = saved
            .cast
            .iter()
            .filter(|member| member.image_url.is_some() && member.sheet.is_some())
            .filter(|member| !library.iter().any(|known| known.element == member.element))
            .cloned()
            .collect();
        if !new.is_empty() {
            context
                .productions
                .add_elements(team, saved.workspace_id, &new)
                .await?;
        }
    }
    Ok(saved)
}

async fn edit(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
) -> WorkerResult<Production> {
    update(context, team, production.id, |production| {
        if !production.stages.get(Stage::Edit).status.is_active() {
            return false;
        }
        let _ = production.stages.begin(Stage::Edit);
        match production.assemble() {
            Ok(timeline) => {
                production.timeline = Some(timeline);
                let _ = production.stages.finish(Stage::Edit);
            }
            Err(error) => production.stages.fail(Stage::Edit, error.to_string()),
        }
        true
    })
    .await
}

#[cfg(test)]
mod tests;
