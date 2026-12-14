//! Presets: `GET /camera-moves`, `GET /apps`, `GET /effects`, `GET /apps/{id}` and
//! `POST /apps/{id}/runs`.
//!
//! The camera moves and the Director's controls are prompt text for any video model. An app or an
//! effect is a small plan of Lab steps ([`looptake_agent::presets`]): a run fills the steps from
//! the inputs, picks each step's model from the models a provider here serves, and runs them as one
//! Lab chain through [`super::chains::run_plan`], so holds, retries, failures and refunds are a
//! chain's. A preset whose step no served model can take is hidden from the lists, and its runs
//! are refused, until a provider serves one.

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_agent::presets::{
    self, InputError, InputKind, PAGE_SLOTS, PlanError, PlannedStep, Preset, PresetKind, RunOptions,
};
use looptake_core::catalog::{Catalog, CatalogModel};
use looptake_core::{TeamId, WorkspaceId};
use serde_json::{Map, Value, json};

use super::chains::{Plan, StepBody, check_runs, round_usd, run_plan};
use super::lab::settle_receipt;
use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Paid};
use crate::idempotency::{Claim, claim};
use crate::state::AppState;

/// The clip length a preset that takes a clip is priced at in the lists.
const LISTED_CLIP_SECONDS: u32 = 5;

/// Where a stand-in input points while a preset is priced. `.invalid` resolves nowhere.
const STAND_IN: &str = "https://plan.looptake.invalid";

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListQuery {
    /// Also list the presets this instance cannot run, with why.
    all: Option<bool>,
}

/// `GET /camera-moves`: the camera moves and the Director's other controls.
pub async fn camera_moves() -> Result<Response, ApiError> {
    let presets = presets::presets();
    Ok(ok(json!({
        "maxMoves": presets.max_moves,
        "moves": looptake_agent::brief::library().moves,
        "controls": presets.controls,
    })))
}

/// `GET /apps`.
pub async fn list_apps(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    Ok(ok(listing(
        &state,
        PresetKind::App,
        query.all == Some(true),
    )))
}

/// `GET /effects`.
pub async fn list_effects(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    Ok(ok(listing(
        &state,
        PresetKind::Effect,
        query.all == Some(true),
    )))
}

/// `GET /apps/{id}`: an app or an effect, with why it is hidden when it is.
pub async fn fetch(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let preset = presets::presets().preset(&id).ok_or(ApiError::NotFound)?;
    let served = served(&state, None);
    let served: Vec<&CatalogModel> = served.iter().map(AsRef::as_ref).collect();
    Ok(ok(view(&state, preset, &served)))
}

/// The catalog models, and the models a provider added, that this instance serves for `team`
/// (`None`: its own providers, for everyone).
fn served(state: &AppState, team: Option<TeamId>) -> Vec<std::sync::Arc<CatalogModel>> {
    Catalog::get()
        .models
        .iter()
        .cloned()
        .map(std::sync::Arc::new)
        .chain(state.router.custom_models())
        .filter(|model| state.router.available(&model.id, team))
        .collect()
}

fn listing(state: &AppState, kind: PresetKind, all: bool) -> Value {
    let served = served(state, None);
    let served: Vec<&CatalogModel> = served.iter().map(AsRef::as_ref).collect();
    Value::Array(
        presets::presets()
            .of_kind(kind)
            .map(|preset| view(state, preset, &served))
            .filter(|entry| all || entry["available"] == json!(true))
            .collect(),
    )
}

/// A value for each input that a check accepts: a stand-in URL of the right kind, the
/// placeholder, the first option.
fn stand_in_inputs(preset: &Preset) -> Map<String, Value> {
    preset
        .inputs
        .iter()
        .map(|input| {
            let value = match input.kind {
                InputKind::Video => format!("{STAND_IN}/{}.mp4", input.key),
                InputKind::Audio => format!("{STAND_IN}/{}.mp3", input.key),
                kind if kind.is_media() => format!("{STAND_IN}/{}.png", input.key),
                InputKind::Url => format!("{STAND_IN}/product"),
                InputKind::Choice => input
                    .options
                    .first()
                    .map_or_default(|option| option.value.clone()),
                _ => input
                    .placeholder
                    .clone()
                    .unwrap_or_else(|| input.label.clone()),
            };
            (input.key.clone(), json!(value))
        })
        .collect()
}

/// Steps as `POST /lab/chains` takes them.
fn bodies(steps: Vec<PlannedStep>) -> Vec<StepBody> {
    steps
        .into_iter()
        .map(|step| StepBody {
            tool: Some(step.tool.as_str().to_owned()),
            from: Some(step.from),
            settings: Some(step.settings),
        })
        .collect()
}

/// One preset as the lists show it: what it asks for, whether this instance runs it, its steps
/// with their models and the price of a run at its defaults.
fn view(state: &AppState, preset: &'static Preset, served: &[&CatalogModel]) -> Value {
    let picked = presets::models_for(preset, served);
    let checked = picked.as_ref().ok().and_then(|_| {
        let mut inputs = presets::read_inputs(preset, &stand_in_inputs(preset)).ok()?;
        if preset.prepare.is_some() {
            for slot in PAGE_SLOTS {
                inputs.set(slot, Some(format!("{STAND_IN}/{slot}.png")));
            }
        }
        let options = RunOptions {
            seconds: Some(LISTED_CLIP_SECONDS),
            consent: true,
            draft: false,
        };
        let planned = presets::plan(preset, &inputs, options, served).ok()?;
        check_runs(state, &bodies(planned)).ok()
    });
    let steps: Vec<Value> = match (&checked, &picked) {
        (Some(checked), _) => checked
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                json!({
                    "number": index + 1,
                    "tool": entry.step.tool(),
                    "title": entry.step.title,
                    "from": entry.step.from,
                    "model": entry.model,
                })
            })
            .collect(),
        (None, picked) => preset
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let model = picked
                    .as_ref()
                    .ok()
                    .and_then(|models| models.get(index).copied().flatten())
                    .map(|model| model.id.clone());
                json!({
                    "number": index + 1,
                    "tool": step.tool.as_str(),
                    "title": step.tool.as_str(),
                    "from": step.from,
                    "model": model,
                })
            })
            .collect(),
    };
    json!({
        "id": preset.id,
        "kind": preset.kind,
        "name": preset.name,
        "summary": preset.summary,
        "category": preset.category,
        "output": preset.output,
        "inputs": preset.inputs,
        "trending": preset.trending,
        "tags": preset.tags,
        "slug": preset.slug,
        "preview": preset.preview,
        "available": picked.is_ok(),
        "needs": picked.err(),
        "steps": steps,
        "estimateUsd": checked.map(|checked| {
            round_usd(checked.iter().map(|entry| entry.step.estimate_usd).sum())
        }),
    })
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunBody {
    inputs: Option<Map<String, Value>>,
    /// The length of the clip input, in seconds.
    seconds: Option<u32>,
    consent: Option<bool>,
    draft: Option<bool>,
    workspace_id: Option<WorkspaceId>,
}

/// `POST /apps/{id}/runs`: run an app or an effect as one Lab chain.
pub async fn run(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    // The path names the preset, so the replay check reads it with the body.
    let keyed = json!({ "preset": id, "body": raw });
    let receipt = match claim(&state, &auth, &headers, "POST /apps/{id}/runs", &keyed).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, &id, raw).await;
    settle_receipt(&state, &auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

fn input_error(error: InputError) -> ApiError {
    match error.key() {
        Some(input) => ApiError::InvalidInput {
            input,
            reason: error.reason(),
        },
        None => ApiError::Invalid(error.reason()),
    }
}

async fn start(state: &AppState, auth: &Auth, id: &str, raw: Value) -> Result<Value, ApiError> {
    let preset = presets::presets().preset(id).ok_or(ApiError::NotFound)?;
    let body: RunBody = serde_json::from_value(raw).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "This body names a field this endpoint does not have."
        } else {
            "The request body is not valid JSON for this endpoint."
        })
    })?;
    if body.seconds == Some(0) {
        return Err(ApiError::Invalid(
            "`seconds` is the clip's length: at least 1.",
        ));
    }
    let mut inputs =
        presets::read_inputs(preset, &body.inputs.unwrap_or_default()).map_err(input_error)?;
    if preset.prepare.is_some() {
        let url = preset
            .inputs
            .iter()
            .find(|input| input.kind == InputKind::Url)
            .and_then(|input| inputs.get(&input.key))
            .ok_or(ApiError::Invalid(
                "This app reads a product page: send its `url`.",
            ))?
            .to_owned();
        let page = state.pages.read(&url).await?;
        inputs.set("pageTitle", Some(page.title));
        inputs.set("pageSummary", Some(page.summary));
        inputs.set("pageImage", page.image);
    }
    let options = RunOptions {
        seconds: body.seconds,
        consent: body.consent == Some(true),
        draft: body.draft == Some(true),
    };
    let served = served(state, Some(auth.team));
    let served: Vec<&CatalogModel> = served.iter().map(AsRef::as_ref).collect();
    let planned =
        presets::plan(preset, &inputs, options, &served).map_err(|error| match error {
            PlanError::Input(error) => input_error(error),
            PlanError::Unavailable(_) => ApiError::Conflict(
                "This preset needs a model this instance does not serve. GET /apps/{id} says \
                 which.",
            ),
        })?;
    let steps = bodies(planned);
    run_plan(
        state,
        auth,
        Plan {
            title: &preset.name,
            sources: vec![json!({
                "kind": match preset.kind {
                    PresetKind::App => "app",
                    PresetKind::Effect => "effect",
                },
                "id": preset.id,
                "label": preset.name,
            })],
            steps: &steps,
            workspace_id: body.workspace_id,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::store::AdminStore as _;
    use crate::testing::Harness;

    /// A harness whose instance serves the catalog through OpenRouter.
    async fn serving() -> Harness {
        let harness = Harness::new().await;
        assert!(
            harness
                .store
                .set_platform_admin(harness.user, true)
                .await
                .expect("grant")
        );
        let added = harness
            .post_as_session(
                &harness.session,
                "/api/v1/providers",
                json!({ "scope": "instance", "kind": "openrouter", "key": "sk-or-1" }),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body());
        harness
    }

    const PHOTO: &str = "https://cdn.example.com/me.jpg";
    const CLIP: &str = "https://cdn.example.com/clip.mp4";

    async fn run(harness: &Harness, id: &str, body: Value) -> crate::testing::Reply {
        harness.post(&format!("/api/v1/apps/{id}/runs"), body).await
    }

    fn step(data: &Value, number: usize) -> &Value {
        &data["steps"][number - 1]
    }

    #[tokio::test]
    async fn the_camera_moves_and_controls_are_public() {
        let harness = serving().await;
        let reply = harness
            .request_from_ip("10.1.0.1", "GET", "/api/v1/camera-moves")
            .await;
        assert_eq!(reply.status, 200);
        let data = reply.data();
        assert!(
            data["moves"]
                .as_array()
                .is_some_and(|moves| moves.len() >= 50)
        );
        assert_eq!(data["maxMoves"], 3);
        let keys: Vec<&str> = data["controls"]
            .as_array()
            .expect("controls")
            .iter()
            .filter_map(|control| control["key"].as_str())
            .collect();
        assert!(keys.contains(&"lens") && keys.contains(&"grade") && keys.contains(&"ramp"));
    }

    #[tokio::test]
    async fn a_preset_no_model_here_can_run_is_hidden_with_the_reason() {
        let harness = serving().await;
        let listed = harness.get("/api/v1/apps").await.data();
        let ids: Vec<&str> = listed
            .as_array()
            .expect("apps")
            .iter()
            .filter_map(|app| app["id"].as_str())
            .collect();
        assert!(ids.contains(&"headshot"));
        assert!(!ids.contains(&"character-in-your-footage"));

        let all = harness.get("/api/v1/apps?all=true").await.data();
        let hidden = all
            .as_array()
            .expect("apps")
            .iter()
            .find(|app| app["id"] == "character-in-your-footage")
            .expect("listed with all");
        assert_eq!(hidden["available"], false);
        assert!(
            hidden["needs"]
                .as_str()
                .is_some_and(|needs| needs.contains("reference clip"))
        );
        assert_eq!(hidden["estimateUsd"], Value::Null);

        let reply = run(
            &harness,
            "character-in-your-footage",
            json!({ "inputs": { "clip": CLIP, "character": PHOTO }, "seconds": 8 }),
        )
        .await;
        assert_eq!(reply.status, 409, "{:?}", reply.body());
    }

    #[tokio::test]
    async fn every_preset_this_catalog_serves_checks_and_prices_at_its_defaults() {
        let harness = serving().await;
        let served = super::served(&harness.state, None);
        let served: Vec<&super::CatalogModel> = served.iter().map(AsRef::as_ref).collect();
        let mut wrong = Vec::new();
        for preset in &super::presets::presets().runnable {
            if super::presets::models_for(preset, &served).is_err() {
                continue;
            }
            let mut inputs = super::presets::read_inputs(preset, &super::stand_in_inputs(preset))
                .expect("stand-in inputs read");
            for slot in super::PAGE_SLOTS {
                inputs.set(slot, Some(format!("{}/{slot}.png", super::STAND_IN)));
            }
            let options = super::RunOptions {
                seconds: Some(5),
                consent: true,
                draft: false,
            };
            let planned = super::presets::plan(preset, &inputs, options, &served).expect("planned");
            if let Err(error) = super::check_runs(&harness.state, &super::bodies(planned)) {
                wrong.push(format!("{}: {}", preset.id, error.render().message));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[tokio::test]
    async fn a_preset_lists_its_steps_models_and_price() {
        let harness = serving().await;
        let app = harness.get("/api/v1/apps/headshot").await.data();
        assert_eq!(app["kind"], "app");
        assert_eq!(app["available"], true);
        assert_eq!(app["steps"][0]["tool"], "image");
        assert_eq!(app["steps"][0]["model"], "google/gemini-3-pro-image");
        assert!(app["estimateUsd"].as_f64().is_some_and(|usd| usd > 0.0));
        let effects = harness.get("/api/v1/effects").await.data();
        assert!(
            effects
                .as_array()
                .is_some_and(|effects| effects.len() >= 40)
        );
        assert!(
            effects
                .as_array()
                .expect("effects")
                .iter()
                .all(|effect| effect["kind"] == "effect")
        );
        let missing = harness.get("/api/v1/apps/no-such-app").await;
        assert_eq!(missing.status, 404);
    }

    #[tokio::test]
    async fn an_app_runs_as_one_chain_with_its_inputs_filled() {
        let harness = serving().await;
        let reply = run(
            &harness,
            "headshot",
            json!({ "inputs": { "photo": PHOTO, "backdrop": "a warm beige backdrop" } }),
        )
        .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["title"], "Headshot");
        assert_eq!(
            data["sources"][0],
            json!({ "kind": "app", "id": "headshot", "label": "Headshot" })
        );
        assert_eq!(step(&data, 1)["tool"], "image");
        let chain = harness
            .store
            .lab_chain_rows()
            .into_iter()
            .next()
            .expect("stored");
        let looptake_core::chain::Work::Run(template) = &chain.steps[0].work else {
            panic!("a run step");
        };
        assert!(template.prompt.contains("a warm beige backdrop"));
        assert_eq!(template.params["references"], json!([PHOTO]));
    }

    #[tokio::test]
    async fn wrong_inputs_are_named() {
        let harness = serving().await;
        let cases = [
            (json!({ "inputs": {} }), "`inputs.photo` is required."),
            (
                json!({ "inputs": { "photo": "http://x.test/a.jpg" } }),
                "`inputs.photo` must be an https URL.",
            ),
            (
                json!({ "inputs": { "photo": PHOTO, "backdrop": "the moon" } }),
                "`inputs.backdrop` must be one of the preset's options.",
            ),
            (
                json!({ "inputs": { "photo": PHOTO, "colour": "red" } }),
                "`inputs` names an input this preset does not have.",
            ),
        ];
        for (body, message) in cases {
            let reply = run(&harness, "headshot", body).await;
            assert_eq!(reply.status, 400, "{message}");
            assert_eq!(reply.message(), message);
        }
        assert_eq!(run(&harness, "no-such-app", json!({})).await.status, 404);
    }

    #[tokio::test]
    async fn a_clip_app_needs_the_clip_length_and_a_face_swap_consent() {
        let harness = serving().await;
        let inputs = json!({ "clip": CLIP, "face": PHOTO });
        let reply = run(&harness, "face-swap", json!({ "inputs": inputs })).await;
        assert_eq!(reply.status, 400);
        assert!(reply.message().contains("`seconds`"));
        let reply = run(
            &harness,
            "face-swap",
            json!({ "inputs": inputs, "seconds": 6 }),
        )
        .await;
        assert_eq!(reply.status, 400);
        assert!(reply.message().contains("consent"));
        let reply = run(
            &harness,
            "face-swap",
            json!({ "inputs": inputs, "seconds": 6, "consent": true }),
        )
        .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(step(&data, 1)["tool"], "faceswap");
        assert_eq!(step(&data, 1)["seconds"], 6);
    }

    #[tokio::test]
    async fn an_effect_runs_as_a_one_step_app_from_its_photo() {
        let harness = serving().await;
        let reply = run(
            &harness,
            "melt",
            json!({ "inputs": { "photo": PHOTO }, "draft": true }),
        )
        .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(data["sources"][0]["kind"], "effect");
        assert_eq!(data["steps"].as_array().map(Vec::len), Some(1));
        let chain = harness
            .store
            .lab_chain_rows()
            .into_iter()
            .next()
            .expect("stored");
        let looptake_core::chain::Work::Run(template) = &chain.steps[0].work else {
            panic!("a run step");
        };
        assert_eq!(template.params["firstFrame"], PHOTO);
        // An empty optional text takes its placeholder.
        assert!(template.prompt.contains("the person"));
        assert!(template.draft);
    }

    #[tokio::test]
    async fn later_steps_take_earlier_outputs_and_the_director_text() {
        let harness = serving().await;
        let reply = run(
            &harness,
            "bullet-time-scene",
            json!({ "inputs": { "photo": PHOTO } }),
        )
        .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let data = reply.data();
        assert_eq!(step(&data, 2)["from"], json!([1]));
        let chain = harness
            .store
            .lab_chain_rows()
            .into_iter()
            .next()
            .expect("stored");
        let looptake_core::chain::Work::Run(template) = &chain.steps[1].work else {
            panic!("a run step");
        };
        assert!(
            template.prompt.contains("\nCamera: Bullet time:"),
            "{}",
            template.prompt
        );

        let card = run(
            &harness,
            "musical-card",
            json!({ "inputs": { "photo": PHOTO, "name": "Maya", "facts": "loves bread" } }),
        )
        .await;
        assert_eq!(card.status, 202, "{:?}", card.body());
        let tools: Vec<Value> = card.data()["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .map(|step| step["tool"].clone())
            .collect();
        assert_eq!(
            tools,
            vec![
                json!("music"),
                json!("image"),
                json!("video"),
                json!("video"),
                json!("join")
            ]
        );
    }

    #[tokio::test]
    async fn a_link_app_reads_the_page_first() {
        let harness = serving().await;
        let reply = run(
            &harness,
            "click-to-ad",
            json!({ "inputs": { "url": "https://shop.example/p/bottle" } }),
        )
        .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let chain = harness
            .store
            .lab_chain_rows()
            .into_iter()
            .next()
            .expect("stored");
        let looptake_core::chain::Work::Run(template) = &chain.steps[0].work else {
            panic!("a run step");
        };
        assert!(template.prompt.contains("Trail bottle, 750 ml"));
        assert_eq!(
            template.params["references"],
            json!(["https://shop.example/bottle.jpg"])
        );
    }
}
