//! `POST /remix`: the structure of a viral video, rewritten on your topic.
//!
//! The link is checked here; the worker reads its metadata and structure, then runs the
//! `POST /videos` pipeline. The source's media is never downloaded.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_agent::VideoLength;
use looptake_agent::remix::remix_prompt;
use looptake_providers::SourcePlatform;
use serde_json::{Value, json};

use crate::envelope::accepted;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Paid};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common;
use crate::routes::v1::videos;
use crate::state::AppState;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remix {
    pub url: Option<String>,
    pub topic: Option<String>,
    pub length: Option<String>,
    pub format: Option<String>,
    pub language: Option<String>,
    pub voice: Option<String>,
    pub count: Option<usize>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
    pub broll: Option<u8>,
}

pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<Remix>,
) -> Result<Response, ApiError> {
    let fingerprint = serde_json::to_value(&body).unwrap_or(Value::Null);
    let receipt = match claim(&state, &auth, &headers, "POST /remix", &fingerprint).await? {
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

async fn start(state: &AppState, auth: &Auth, body: Remix) -> Result<Value, ApiError> {
    let raw = body
        .url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or(ApiError::Invalid("`url` is required."))?;
    let url = common::web_url(raw, "url")?;
    let platform =
        url::Url::parse(&url).map_or(SourcePlatform::Web, |u| SourcePlatform::detect(&u));
    let topic = body
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    if topic.is_some_and(|t| t.chars().count() > looptake_agent::MAX_PROMPT_CHARS) {
        return Err(ApiError::Invalid(
            "`topic` must be 600 characters or fewer.",
        ));
    }
    let length = match body.length.as_deref() {
        None => VideoLength::S30,
        Some(raw) => {
            VideoLength::parse(raw).ok_or(ApiError::Invalid("`length` must be 15s, 30s or 60s."))?
        }
    };
    let count = body.count.unwrap_or(1);
    if !(1..=looptake_agent::MAX_VIDEOS).contains(&count) {
        return Err(ApiError::Invalid("`count` must be between 1 and 4."));
    }
    let format = videos::prompt_format(body.format.as_deref())?;
    let language = common::language(body.language.as_deref())?.unwrap_or_else(|| "en".to_owned());
    let voice = videos::voice(body.voice.as_deref())?;
    let broll = videos::broll(body.broll, voice.is_some()).map_err(ApiError::Invalid)?;

    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    let identity = if topic.is_none() {
        state
            .store
            .brand_context(auth.team, workspace.id)
            .await?
            .map(|stored| stored.context.identity)
    } else {
        None
    };
    let prompt = remix_prompt(topic, identity.as_deref()).ok_or(ApiError::Invalid(
        "`topic` is required when the workspace has no brand. Add a topic, or analyze a website first.",
    ))?;

    let creation = looptake_db::creations::NewCreation {
        format: format.map(|format| format.as_str().to_owned()),
        language,
        voice,
        kind: looptake_db::creations::KIND_REMIX.to_owned(),
        source: Some(json!({ "url": url, "platform": platform, "topic": topic })),
        ..looptake_db::creations::NewCreation::prompt(
            uuid::Uuid::nil(),
            workspace.id,
            prompt,
            i32::try_from(length.seconds()).unwrap_or(30),
            i32::try_from(count).unwrap_or(1),
        )
    }
    .with_broll(broll);
    videos::launch(state, auth, Some(workspace.id), creation).await
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;
    use serde_json::json;

    #[tokio::test]
    async fn a_link_and_a_topic_queue_a_remix() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/remix",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "url": "https://www.tiktok.com/@runcoach/video/7300000000000000000",
                    "topic": "Meal prep for night-shift nurses",
                    "format": "walloftext",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let data = response.data();
        assert_eq!(data["kind"], "remix");
        assert_eq!(data["prompt"], "Meal prep for night-shift nurses");
        assert_eq!(data["source"]["platform"], "tiktok");
        let jobs: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::VIDEO_CREATE)
            .collect();
        assert_eq!(jobs.len(), 1);
    }

    #[tokio::test]
    async fn no_topic_and_no_brand_is_refused() {
        let harness = Harness::new().await;
        for (body, needle) in [
            (
                json!({"workspaceId": harness.bare_workspace}),
                "`url` is required",
            ),
            (
                json!({"workspaceId": harness.bare_workspace, "url": "ftp://x.com/a"}),
                "`url`",
            ),
            (
                json!({"workspaceId": harness.bare_workspace, "url": "https://youtu.be/a"}),
                "`topic` is required",
            ),
        ] {
            let response = harness.post("/api/v1/remix", body).await;
            assert_eq!(response.status, 400, "{:?}", response.body());
            let message = response.body()["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            assert!(message.contains(needle), "{message}");
        }
    }
}
