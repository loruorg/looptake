//! `/content/{id}` and `/content/{id}/download`: poll a render, then fetch the file.
//!
//! Both carry `content:write`, as `api-spec.ts` publishes: one studio scope covers starting a
//! render, watching it and taking the file.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{ContentId, RenderStatus};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Id, Scoped};
use crate::routes::view;
use crate::state::AppState;

/// How long a download URL stays good: long enough for a slow connection, short enough to expire
/// before a pasted link is clicked.
const DOWNLOAD_TTL_SECONDS: u64 = 900;

/// `GET /content/{id}`: the endpoint every studio job is polled on.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::ContentWrite>,
    Id(id): Id<ContentId>,
) -> Result<Response, ApiError> {
    let content = state.store.content(auth.team, id).await?;
    Ok(ok(view::content(&content)))
}

/// `GET /content/{id}/download`: a short-lived signed URL, or a 409 that starts the render.
///
/// Only a `pending` row is started by a download, so the caller retries instead of waiting. A
/// `rendering` row already has a worker and gets its own message.
pub async fn download(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::ContentWrite>,
    Id(id): Id<ContentId>,
) -> Result<Response, ApiError> {
    let content = state.store.content(auth.team, id).await?;

    let Some(key) = content
        .storage_key
        .as_deref()
        .filter(|_| content.render_status == RenderStatus::Ready)
    else {
        // A `ready` row with no stored object is our defect, not a state to poll out of. Answer 500,
        // not the 409 below, which would claim a render had started.
        if content.render_status == RenderStatus::Ready {
            tracing::error!(
                content = %content.id,
                "a ready piece has no stored object; nothing can sign a download for it"
            );
            return Err(ApiError::Internal);
        }
        // A render that failed is not restarted by a download: what it held was already released
        // and a silent retry would spend them again.
        if content.render_status == RenderStatus::Failed {
            return Err(ApiError::Conflict(
                "That render failed. Start a new one; this one used nothing.",
            ));
        }
        if content.render_status == RenderStatus::Rendering {
            // Already claimed by a worker. Starting a second render would charge for it.
            return Err(ApiError::Conflict(
                "The media is still rendering. Retry in a few seconds.",
            ));
        }
        if content.render_status == RenderStatus::Pending {
            let job = crate::jobs::content_render(
                looptake_core::JobId::generate(state.entropy.as_ref()),
                content.workspace_id,
                content.id,
                // A download is not a publish. Nothing is waiting on this render but the caller's
                // own poll.
                None,
                None,
                // No post behind it, so nothing reaches a platform and no TikTok switches apply.
                false,
                None,
            );
            let job = crate::jobs::with_limits(job);
            state.store.enqueue(auth.team, job).await?;
        }
        return Err(ApiError::Conflict(
            "The media is not rendered yet. The render has been started; retry in a few seconds.",
        ));
    };

    let parsed = looptake_storage::StorageKey::parse(key).map_err(|error| {
        // A stored key that no longer parses is a deploy problem, not the caller's request.
        tracing::error!(error = %error, content = %content.id, "unparseable storage key");
        ApiError::Internal
    })?;
    let ttl = looptake_storage::Ttl::new(std::time::Duration::from_secs(DOWNLOAD_TTL_SECONDS));
    let signed = state.storage.presigned_get(&parsed, ttl).await?;
    // Size and type come from the object, not the row: the row records what was asked for.
    let meta = state.storage.head(&parsed).await?;

    Ok(ok(serde_json::json!({
        "url": signed.url().as_str(),
        "expiresAt": view::stamp(signed.expires_at()),
        "bytes": meta.size,
        "contentType": meta.content_type,
    })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn polling_a_ready_piece_shows_its_media() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/content/{}", harness.content))
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert_eq!(data["renderStatus"], serde_json::json!("ready"));
        assert_eq!(
            data["media"][0]["url"],
            serde_json::json!("https://cdn.looptake.test/final.mp4")
        );
    }

    /// The success path of a download, for a row with a stored object.
    #[tokio::test]
    async fn a_stored_piece_answers_with_a_signed_url_the_customer_can_fetch() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/content/{}/download", harness.content))
            .await;
        assert_eq!(response.status, 200, "{}", response.body());

        let data = response.data();
        let url = data["url"].as_str().unwrap_or_default();
        assert!(url.starts_with("http"), "a signed URL, not {url:?}");
        assert!(
            data["expiresAt"].is_string(),
            "a short-lived URL says when it stops working: {data}"
        );
        // From the object, not from the row: the row records what the renderer was asked for.
        assert_eq!(data["contentType"], serde_json::json!("video/mp4"));
        assert!(
            data["bytes"].as_u64().is_some_and(|bytes| bytes > 0),
            "{data}"
        );
    }

    /// A `ready` row with no object of ours is our defect, and it must not read as progress.
    ///
    /// The client treats a 409 as progress, so a 409 here would make it poll forever.
    #[tokio::test]
    async fn a_ready_piece_with_no_stored_object_is_our_bug_rather_than_a_retry() {
        let harness = Harness::new().await;
        harness
            .store
            .with_content(harness.content, |row| row.storage_key = None)
            .expect("the seeded content row");

        let response = harness
            .get(&format!("/api/v1/content/{}/download", harness.content))
            .await;
        assert_eq!(
            response.status,
            500,
            "a state no poll can leave must not be published as one to poll out of: {}",
            response.body()
        );
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .all(|(_, job)| job.kind != crate::jobs::CONTENT_RENDER),
            "nothing is re-rendered: the customer already paid for this one"
        );
    }

    /// A piece a worker already holds is not started a second time.
    #[tokio::test]
    async fn downloading_a_rendering_piece_says_so_without_starting_a_second_render() {
        let harness = Harness::new().await;
        harness
            .store
            .with_content(harness.content, |row| {
                row.storage_key = None;
                row.render_status = looptake_core::RenderStatus::Rendering;
            })
            .expect("the seeded content row");

        let response = harness
            .get(&format!("/api/v1/content/{}/download", harness.content))
            .await;
        assert_eq!(response.status, 409);
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .all(|(_, job)| job.kind != crate::jobs::CONTENT_RENDER),
            "a second render would charge the customer for work already running"
        );
    }

    #[tokio::test]
    async fn downloading_an_unrendered_piece_starts_it_and_answers_409() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!(
                "/api/v1/content/{}/download",
                harness.pending_content
            ))
            .await;
        assert_eq!(response.status, 409);
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::CONTENT_RENDER),
            "the 409 is only honest if it actually started the render"
        );
    }

    #[tokio::test]
    async fn another_teams_content_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/content/{}", harness.other_content))
            .await;
        assert_eq!(response.status, 404);
    }
}
