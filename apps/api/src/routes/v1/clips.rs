//! `POST /clips`: a long video in, the best self-contained moments out as 9:16 shorts.
//!
//! Charged per started minute of source. The handler reserves for the asset's known length, or
//! for up to [`RESERVE_MINUTES`] when the length is not known yet; the worker measures the source
//! and gives back what it did not use.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_agent::VideoLength;
use looptake_agent::clips::MAX_CLIPS;
use looptake_core::UsageKind;
use serde_json::{Value, json};

use crate::envelope::accepted;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Paid};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common;
use crate::routes::v1::videos;
use crate::state::AppState;

/// What is reserved when the source's length is not known yet.
pub const RESERVE_MINUTES: u32 = 60;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clips {
    pub asset_id: Option<looptake_core::AssetId>,
    pub media_url: Option<String>,
    pub count: Option<usize>,
    pub length: Option<String>,
    pub language: Option<String>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
}

pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<Clips>,
) -> Result<Response, ApiError> {
    let fingerprint = serde_json::to_value(&body).unwrap_or(Value::Null);
    let receipt = match claim(&state, &auth, &headers, "POST /clips", &fingerprint).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, body).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

/// Minutes to reserve: the known length, or as much of [`RESERVE_MINUTES`] as is left of the
/// period (`None`: no budget, with billing off).
#[must_use]
pub fn reserve_minutes(known_ms: Option<i32>, left: Option<i64>) -> u32 {
    if let Some(ms) = known_ms
        .and_then(|ms| u32::try_from(ms).ok())
        .filter(|ms| *ms > 0)
    {
        return ms.div_ceil(60_000);
    }
    let Some(left) = left else {
        return RESERVE_MINUTES;
    };
    let per = UsageKind::ClipMinute.unit_micros().max(1);
    u32::try_from((left / per).clamp(1, i64::from(RESERVE_MINUTES))).unwrap_or(1)
}

async fn start(state: &AppState, auth: &Auth, body: Clips) -> Result<Value, ApiError> {
    let count = body.count.unwrap_or(3);
    if !(1..=MAX_CLIPS).contains(&count) {
        return Err(ApiError::Invalid("`count` must be between 1 and 10."));
    }
    let length = match body.length.as_deref() {
        None => VideoLength::S60,
        Some(raw) => {
            VideoLength::parse(raw).ok_or(ApiError::Invalid("`length` must be 15s, 30s or 60s."))?
        }
    };
    let language = common::language(body.language.as_deref())?.unwrap_or_else(|| "en".to_owned());
    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    common::accepts_new_work(&workspace)?;

    let media_url = body
        .media_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty());
    let (url, name, known_ms, asset_id) = match (body.asset_id, media_url) {
        (Some(_), Some(_)) => {
            return Err(ApiError::Invalid("Send `assetId` or `mediaUrl`, not both."));
        }
        (None, None) => return Err(ApiError::Invalid("`assetId` or `mediaUrl` is required.")),
        (Some(id), None) => {
            let asset = state.store.asset(auth.team, id).await?;
            if asset.workspace_id != workspace.id {
                return Err(ApiError::NotFound);
            }
            if asset.kind != looptake_db::AssetKind::Video {
                return Err(ApiError::Invalid("`assetId` must be a video asset."));
            }
            (asset.url, asset.name, asset.duration_ms, Some(id))
        }
        (None, Some(raw)) => {
            let url = common::web_url(raw, "mediaUrl")?;
            let name = url::Url::parse(&url)
                .ok()
                .and_then(|u| u.path_segments()?.next_back().map(ToOwned::to_owned))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "your video".to_owned());
            (url, name, None, None)
        }
    };

    let (_, terms) = common::terms(state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    let minutes = reserve_minutes(known_ms, reading.meter.left());
    let micros = UsageKind::ClipMinute.cost(minutes);

    let prompt: String = format!("Clips from {name}").chars().take(600).collect();
    let creation = looptake_db::creations::NewCreation {
        language,
        kind: looptake_db::creations::KIND_CLIP.to_owned(),
        source: Some(json!({
            "assetId": asset_id,
            "mediaUrl": url,
            "name": name,
            "durationMs": known_ms,
            "reservedMinutes": minutes,
        })),
        ..looptake_db::creations::NewCreation::prompt(
            uuid::Uuid::nil(),
            workspace.id,
            prompt,
            i32::try_from(length.seconds()).unwrap_or(60),
            i32::try_from(count).unwrap_or(3),
        )
    };
    videos::reserve_and_start(state, auth, creation, micros, UsageKind::ClipMinute).await
}

#[cfg(test)]
mod tests {
    use super::reserve_minutes;
    use crate::testing::Harness;
    use serde_json::json;

    #[test]
    fn the_reservation_follows_the_known_length_or_what_is_left() {
        assert_eq!(reserve_minutes(Some(61_000), Some(0)), 2);
        // 38,334 micro-USD a minute.
        assert_eq!(reserve_minutes(None, Some(5_000_000)), 60);
        assert_eq!(reserve_minutes(None, Some(400_000)), 10);
        assert_eq!(reserve_minutes(None, Some(0)), 1);
        assert_eq!(
            reserve_minutes(None, None),
            60,
            "billing off reserves the ceiling"
        );
    }

    #[tokio::test]
    async fn a_media_url_queues_a_clip_run() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/clips",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "mediaUrl": "https://cdn.example.com/podcast-ep-12.mp4",
                    "count": 5,
                    "length": "30s",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let data = response.data();
        assert_eq!(data["kind"], "clip");
        assert_eq!(data["count"], 5);
        assert_eq!(data["stage"], "ingest");
        assert_eq!(data["stages"][0], "ingest");
        assert_eq!(data["prompt"], "Clips from podcast-ep-12.mp4");
        assert!(
            harness
                .store
                .usage_rows()
                .last()
                .is_some_and(|row| row.micros >= 38_334)
        );
    }

    #[tokio::test]
    async fn bad_input_is_refused() {
        let harness = Harness::new().await;
        for (body, needle) in [
            (json!({}), "is required"),
            (
                json!({"mediaUrl": "https://a.com/x.mp4", "assetId": "0b8e7d64-4a0b-4d84-9a52-2b52a7b3c001"}),
                "not both",
            ),
            (
                json!({"mediaUrl": "https://a.com/x.mp4", "count": 11}),
                "`count`",
            ),
            (
                json!({"mediaUrl": "https://a.com/x.mp4", "length": "90s"}),
                "`length`",
            ),
            (json!({"mediaUrl": "file:///etc/passwd"}), "URL"),
        ] {
            let response = harness.post("/api/v1/clips", body).await;
            assert_eq!(response.status, 400, "{:?}", response.body());
            let message = response.body()["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            assert!(message.contains(needle), "{message}");
        }
    }
}
