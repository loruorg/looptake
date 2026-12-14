//! How a production, its takes and a series read on the wire. A take shows its provider price
//! in USD.

use looptake_core::chain::StepState;
use looptake_core::production::take::Take;
use looptake_core::production::{Production, Stage};
use looptake_db::productions::Series;
use serde_json::{Value, json};

use crate::routes::view;

/// What a stage still to run will cost, for the paid ones.
fn stage_views(production: &Production) -> Vec<Value> {
    production
        .stages
        .all()
        .iter()
        .map(|state| {
            json!({
                "stage": state.stage.as_str(),
                "status": state.status.as_str(),
                "gate": state.gate,
                "notes": state.notes,
                "error": state.error,
                "runs": state.runs,
                "estimateUsd": production.estimate_usd(state.stage),
            })
        })
        .collect()
}

fn state_of(state: StepState) -> &'static str {
    state.as_str()
}

/// One take.
#[must_use]
pub fn take_view(take: &Take) -> Value {
    json!({
        "id": take.id,
        "purpose": take.purpose.as_str(),
        "owner": take.owner,
        "model": take.run.model,
        "prompt": take.run.prompt,
        "estimateUsd": take.estimate_usd,
        "status": state_of(take.state),
        "runId": take.run_id,
        "itemId": take.item_id,
        "url": take.url(),
        "seconds": take.seconds(),
        "error": take.error,
    })
}

/// What the stages still to run will cost.
fn remaining_usd(production: &Production) -> f64 {
    let usd: f64 = Stage::ALL
        .into_iter()
        .filter(|stage| stage.is_paid())
        .filter(|stage| {
            !matches!(
                production.stages.get(*stage).status,
                looptake_core::production::Status::Done
                    | looptake_core::production::Status::Approval
            )
        })
        .map(|stage| production.estimate_usd(stage))
        .sum();
    (usd * 1_000_000.0).round() / 1_000_000.0 + 0.0
}

/// A production in full.
#[must_use]
pub fn production_view(production: &Production) -> Value {
    let mut value = serde_json::to_value(production).unwrap_or(Value::Null);
    value["status"] = json!(production.status().as_str());
    value["stages"] = Value::Array(stage_views(production));
    value["takes"] = Value::Array(production.takes.iter().map(take_view).collect());
    value["estimateUsd"] = json!(remaining_usd(production));
    value["createdAt"] = json!(view::stamp(production.created_at));
    value["updatedAt"] = json!(view::stamp(production.updated_at));
    value
}

/// A production in a list.
#[must_use]
pub fn summary_view(production: &Production) -> Value {
    let poster = production
        .output
        .as_ref()
        .and_then(|output| output.poster_url.clone())
        .or_else(|| {
            production
                .storyboard
                .as_ref()?
                .shots
                .iter()
                .find_map(|shot| production.take(shot.frame?)?.url().map(str::to_owned))
        });
    json!({
        "id": production.id,
        "workspaceId": production.workspace_id,
        "title": production.title,
        "template": production.template,
        "status": production.status().as_str(),
        "seriesId": production.series_id,
        "episode": production.episode,
        "aspect": production.settings.aspect.as_str(),
        "stages": production.stages.all().iter().map(|state| json!({
            "stage": state.stage.as_str(),
            "status": state.status.as_str(),
        })).collect::<Vec<_>>(),
        "posterUrl": poster,
        "videoUrl": production.output.as_ref().map(|output| output.video_url.clone()),
        "estimateUsd": remaining_usd(production),
        "revision": production.revision,
        "createdAt": view::stamp(production.created_at),
        "updatedAt": view::stamp(production.updated_at),
    })
}

/// A series, with its episodes when they were read.
#[must_use]
pub fn series_view(series: &Series, episodes: Option<&[Production]>) -> Value {
    let mut value = json!({
        "id": series.id,
        "workspaceId": series.workspace_id,
        "title": series.title,
        "bible": series.bible,
        "createdAt": view::stamp(series.created_at),
        "updatedAt": view::stamp(series.updated_at),
    });
    if let Some(episodes) = episodes {
        value["productions"] = Value::Array(episodes.iter().map(summary_view).collect());
    }
    value
}
