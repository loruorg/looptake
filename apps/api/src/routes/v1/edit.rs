//! `POST /videos/{id}/edit`: re-render a finished video from edited scenes. No model call.
//!
//! B-roll follows the voice: left out, the edit asks for as many cutaways as the original did. The
//! full count is held; the worker places the original's clips again where their sentence is still
//! spoken, and those come back with the rest of the unused hold (see the worker's `broll` job).

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_agent::edit::{MAX_SCENE_CHARS, MAX_SCENES};
use looptake_db::creations::{KIND_CLIP, KIND_EDIT, NewCreation};
use serde_json::{Value, json};

use crate::envelope::accepted;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::v1::videos;
use crate::state::AppState;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub output_index: Option<usize>,
    pub scenes: Option<Vec<Scene>>,
    /// Absent keeps the original voice; `null` drops it.
    #[serde(default, deserialize_with = "present")]
    pub voice: Option<Option<String>>,
    pub music: Option<bool>,
    /// Absent keeps the original's count.
    pub broll: Option<u8>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct Scene {
    pub text: Option<String>,
}

#[allow(
    clippy::option_option,
    reason = "absent and null mean different things"
)]
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Id(id): Id<uuid::Uuid>,
    headers: HeaderMap,
    Body(body): Body<Edit>,
) -> Result<Response, ApiError> {
    let fingerprint = json!({ "id": id, "body": body });
    let receipt = match claim(
        &state,
        &auth,
        &headers,
        "POST /videos/{id}/edit",
        &fingerprint,
    )
    .await?
    {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, id, body).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

/// Trimmed scene texts, or why they are refused.
fn scenes(raw: Option<Vec<Scene>>) -> Result<Vec<String>, ApiError> {
    let raw = raw.ok_or(ApiError::Invalid("`scenes` is required."))?;
    if raw.is_empty() || raw.len() > MAX_SCENES {
        return Err(ApiError::Invalid("`scenes` must have 1 to 12 items."));
    }
    raw.into_iter()
        .map(|scene| {
            let text = scene.text.as_deref().map_or_default(str::trim).to_owned();
            if text.is_empty() || text.chars().count() > MAX_SCENE_CHARS {
                return Err(ApiError::Invalid(
                    "Each scene's `text` must be 1 to 200 characters.",
                ));
            }
            Ok(text)
        })
        .collect()
}

async fn start(
    state: &AppState,
    auth: &Auth,
    id: uuid::Uuid,
    body: Edit,
) -> Result<Value, ApiError> {
    let scenes = scenes(body.scenes)?;
    // `None` keeps the original's voice.
    let voice = match body.voice {
        Some(raw) => Some(videos::voice(raw.as_deref())?),
        None => None,
    };
    let music = body.music.unwrap_or(true);
    let index = body.output_index.unwrap_or(0);
    // The range is checked before the original is read, as the other fields are; the voice once
    // the original's is known.
    let asked = body
        .broll
        .map(|raw| videos::broll(Some(raw), true))
        .transpose()
        .map_err(ApiError::Invalid)?;

    let original = state.store.creation(auth.team, id).await?;
    // A key pinned to another workspace does not see it.
    auth.resolve_workspace(Some(original.workspace_id))?;
    if original.kind == KIND_CLIP {
        return Err(ApiError::Invalid(
            "Clips cannot be edited by scene. Edit a video from POST /videos.",
        ));
    }
    if original.status != "ready" {
        return Err(ApiError::Conflict(
            "This video is not ready yet. Edit it once its status is `ready`.",
        ));
    }
    let content_id = original
        .outputs
        .get(index)
        .and_then(|output| output.get("contentId"))
        .filter(|value| value.is_string())
        .cloned()
        .ok_or(ApiError::Invalid(
            "`outputIndex` is not one of this video's outputs.",
        ))?;

    let voice = voice.unwrap_or_else(|| original.voice.clone());
    let broll = match asked {
        Some(wanted) => videos::broll(Some(wanted), voice.is_some()).map_err(ApiError::Invalid)?,
        // A kept count without a voice has nothing to play under: the cutaways go with the voice.
        None if voice.is_some() => original.broll(),
        None => 0,
    };

    let creation = NewCreation {
        format: original.format.clone(),
        language: original.language.clone(),
        voice,
        kind: KIND_EDIT.to_owned(),
        source: Some(json!({
            "creationId": original.id,
            "outputIndex": index,
            "contentId": content_id,
            "scenes": scenes,
            "music": music,
        })),
        ..NewCreation::prompt(
            uuid::Uuid::nil(),
            original.workspace_id,
            original.prompt.clone(),
            original.length_s,
            1,
        )
    }
    .with_broll(broll);
    videos::launch_with(state, auth, Some(original.workspace_id), creation, music).await
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;
    use serde_json::{Value, json};

    /// What a creation in a reply reserved, in micro-USD.
    fn reserved(harness: &crate::testing::Harness, data: &serde_json::Value) -> i64 {
        let id: uuid::Uuid = data["id"].as_str().expect("an id").parse().expect("a uuid");
        harness
            .store
            .with_creation(id, |row| row.reserved_micros)
            .expect("the row")
    }

    /// A ready prompt video with one output.
    async fn ready_video(harness: &Harness, voice: Option<&str>, broll: u8) -> String {
        let mut body = json!({
            "workspaceId": harness.bare_workspace,
            "prompt": "Three mistakes new runners make",
            "format": "listicle",
            "broll": broll,
        });
        if let Some(voice) = voice {
            body["voice"] = json!(voice);
        }
        let response = harness.post("/api/v1/videos", body).await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let id = response.data()["id"].as_str().expect("id").to_owned();
        harness
            .store
            .with_creation(id.parse().expect("uuid"), |row| {
                "ready".clone_into(&mut row.status);
                row.outputs = json!([{
                    "contentId": harness.content,
                    "hook": "Three mistakes new runners make",
                    "lines": [],
                }]);
            })
            .expect("the row");
        id
    }

    fn scenes(count: usize) -> Value {
        Value::Array(
            (0..count)
                .map(|i| json!({ "text": format!("Scene {i}") }))
                .collect(),
        )
    }

    #[tokio::test]
    async fn an_edit_queues_a_new_creation() {
        let harness = Harness::new().await;
        let id = ready_video(&harness, Some("nova"), 0).await;
        let response = harness
            .post(
                &format!("/api/v1/videos/{id}/edit"),
                json!({ "scenes": scenes(3), "music": false }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let data = response.data();
        assert_eq!(data["kind"], "edit");
        assert_ne!(data["id"].as_str(), Some(id.as_str()));
        assert_eq!(data["stage"], "visuals");
        assert_eq!(data["voice"], "nova", "the original voice is kept");
        assert_eq!(data["source"]["creationId"], json!(id));
        assert_eq!(data["source"]["scenes"][2], "Scene 2");
        assert_eq!(data["source"]["music"], false);
        // A still and a 30 s voice (two 15 s blocks); no music.
        assert_eq!(reserved(&harness, &data), 73_920 + 2 * 38_334);
        let jobs = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::VIDEO_CREATE)
            .count();
        assert_eq!(jobs, 2);

        let dropped = harness
            .post(
                &format!("/api/v1/videos/{id}/edit"),
                json!({ "scenes": scenes(1), "voice": null }),
            )
            .await;
        assert_eq!(dropped.status, 202, "{:?}", dropped.body());
        assert_eq!(dropped.data()["voice"], Value::Null);
        assert_eq!(reserved(&harness, &dropped.data()), 73_920 + 76_667);
    }

    #[tokio::test]
    async fn an_edit_keeps_adds_or_removes_broll_and_holds_it() {
        let harness = Harness::new().await;
        let cutaway = looptake_core::UsageKind::Broll.cost(1);
        // A still, music and a 30 s voice.
        let base = 73_920 + 76_667 + 2 * 38_334;
        let id = ready_video(&harness, Some("nova"), 2).await;
        let edit = |body: Value| {
            let harness = &harness;
            let path = format!("/api/v1/videos/{id}/edit");
            async move { harness.post(&path, body).await }
        };

        let kept = edit(json!({ "scenes": scenes(3) })).await;
        assert_eq!(kept.status, 202, "{:?}", kept.body());
        assert_eq!(
            kept.data()["source"]["broll"],
            2,
            "left out, the original's count"
        );
        assert_eq!(reserved(&harness, &kept.data()), base + 2 * cutaway);

        let fewer = edit(json!({ "scenes": scenes(3), "broll": 1 })).await;
        assert_eq!(fewer.status, 202, "{:?}", fewer.body());
        assert_eq!(fewer.data()["source"]["broll"], 1);
        assert_eq!(reserved(&harness, &fewer.data()), base + cutaway);

        let removed = edit(json!({ "scenes": scenes(3), "broll": 0 })).await;
        assert_eq!(removed.status, 202, "{:?}", removed.body());
        assert_eq!(removed.data()["source"]["broll"], Value::Null);
        assert_eq!(reserved(&harness, &removed.data()), base);

        // The generations rate limit allows ten requests in this test, refusals included.
        for (body, message) in [
            (
                json!({ "scenes": scenes(3), "broll": 3 }),
                "`broll` must be 0, 1 or 2.",
            ),
            (
                json!({ "scenes": scenes(3), "broll": 1, "voice": null }),
                "`broll` needs a `voice`: each cutaway plays under a spoken sentence.",
            ),
        ] {
            let refused = edit(body).await;
            assert_eq!(refused.status, 400, "{:?}", refused.body());
            assert_eq!(refused.message(), message);
        }

        let silent = edit(json!({ "scenes": scenes(3), "voice": null })).await;
        assert_eq!(silent.status, 202, "{:?}", silent.body());
        assert_eq!(
            silent.data()["source"]["broll"],
            Value::Null,
            "a kept count goes with the voice"
        );

        let plain = ready_video(&harness, Some("nova"), 0).await;
        let added = harness
            .post(
                &format!("/api/v1/videos/{plain}/edit"),
                json!({ "scenes": scenes(3), "broll": 1 }),
            )
            .await;
        assert_eq!(added.status, 202, "{:?}", added.body());
        assert_eq!(added.data()["source"]["broll"], 1);
        assert_eq!(reserved(&harness, &added.data()), base + cutaway);
    }

    #[tokio::test]
    async fn bad_scenes_are_refused() {
        let harness = Harness::new().await;
        let id = ready_video(&harness, None, 0).await;
        for (body, needle) in [
            (json!({}), "`scenes` is required"),
            (json!({ "scenes": [] }), "1 to 12 items"),
            (json!({ "scenes": scenes(13) }), "1 to 12 items"),
            (json!({ "scenes": [{ "text": "  " }] }), "1 to 200"),
            (json!({ "scenes": [{}] }), "1 to 200"),
            (
                json!({ "scenes": [{ "text": "x".repeat(201) }] }),
                "1 to 200",
            ),
            (
                json!({ "scenes": scenes(2), "outputIndex": 1 }),
                "`outputIndex`",
            ),
            (json!({ "scenes": scenes(2), "voice": "a b" }), "`voice`"),
        ] {
            let response = harness
                .post(&format!("/api/v1/videos/{id}/edit"), body)
                .await;
            assert_eq!(response.status, 400, "{:?}", response.body());
            assert!(
                response.message().contains(needle),
                "{}",
                response.message()
            );
        }
        let ok = harness
            .post(
                &format!("/api/v1/videos/{id}/edit"),
                json!({ "scenes": [{ "text": "x".repeat(200) }] }),
            )
            .await;
        assert_eq!(ok.status, 202, "{:?}", ok.body());
    }

    #[tokio::test]
    async fn only_your_own_ready_video_can_be_edited() {
        let harness = Harness::new().await;
        let body = json!({ "scenes": scenes(2) });

        let missing = harness
            .post(
                &format!("/api/v1/videos/{}/edit", uuid::Uuid::nil()),
                body.clone(),
            )
            .await;
        assert_eq!(missing.status, 404);

        let id = ready_video(&harness, None, 0).await;
        harness
            .store
            .with_creation(id.parse().expect("uuid"), |row| {
                "running".clone_into(&mut row.status);
            });
        let running = harness
            .post(&format!("/api/v1/videos/{id}/edit"), body.clone())
            .await;
        assert_eq!(running.status, 409, "{:?}", running.body());

        harness
            .store
            .with_creation(id.parse().expect("uuid"), |row| {
                "ready".clone_into(&mut row.status);
            });
        let pinned = harness
            .mint_key_pinned_to(&[looptake_core::Scope::GenerationsWrite], harness.workspace);
        let elsewhere = harness
            .post_as(&pinned, &format!("/api/v1/videos/{id}/edit"), body.clone())
            .await;
        assert_eq!(elsewhere.status, 404, "{:?}", elsewhere.body());

        harness
            .store
            .give_creation_to(id.parse().expect("uuid"), harness.other_team);
        let foreign = harness
            .post(&format!("/api/v1/videos/{id}/edit"), body)
            .await;
        assert_eq!(foreign.status, 404, "{:?}", foreign.body());
    }
}
