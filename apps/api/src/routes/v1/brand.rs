//! `POST /brand/analyze` and `DELETE /brand`: the brand context every generation is written from.
//!
//! Analysis is a 202 and a job, never a synchronous crawl. The worker does the fetch, behind
//! `looptake_providers::site::UrlGuard`, which refuses private address ranges.

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;

use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Body, Query, Scoped};
use crate::routes::common;
use crate::state::AppState;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Analyze {
    pub url: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

pub async fn analyze(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Body(body): Body<Analyze>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;

    // Default to the workspace's own URL. With neither, the request fails now, not in the job.
    let url = match body.url.as_deref().filter(|value| !value.trim().is_empty()) {
        Some(value) => common::web_url(value, "url")?,
        None => workspace.website_url.clone().ok_or(ApiError::Invalid(
            "This workspace has no websiteUrl, so `url` is required.",
        ))?,
    };

    // The analysis is a language model, billed at its receipt: nothing to pay with is a 402 now,
    // not a skipped job later.
    common::require_usage(&state, auth.team).await?;
    let job = crate::jobs::brand_analyze(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        workspace.id,
        &url,
    );
    state.store.enqueue(auth.team, job).await?;

    Ok(accepted(serde_json::json!({
        "workspaceId": workspace.id,
        "status": "analyzing",
        "statusUrl": state.api_url(&format!("/workspaces/{}", workspace.id)),
    })))
}

/// `DELETE /brand`: throw the workspace's derived context away.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clear {
    pub workspace_id: Option<WorkspaceId>,
}

/// Drop a workspace's brand context so the next analysis starts from nothing.
///
/// A re-analysis cannot always replace a wrong context: a failed crawl writes nothing. Nothing is
/// queued; the nightly refresh skips a workspace with no row.
pub async fn clear(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Query(query): Query<Clear>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    if !state
        .store
        .delete_brand_context(auth.team, workspace.id)
        .await?
    {
        // Deleting twice is a 404, as `DELETE /assets/{id}` is.
        return Err(ApiError::NotFound);
    }
    Ok(ok(serde_json::json!({
        "workspaceId": workspace.id,
        "deleted": true,
    })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn an_analysis_is_accepted_and_queued() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/brand/analyze",
                serde_json::json!({ "url": "https://northwind.example" }),
            )
            .await;
        assert_eq!(response.status, 202);

        let data = response.data();
        assert_eq!(data["status"], serde_json::json!("analyzing"));
        assert!(
            data["statusUrl"]
                .as_str()
                .is_some_and(|url| url.contains("/api/v1/workspaces/")),
            "the 202 has to say where to poll"
        );
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::BRAND_ANALYZE)
        );
    }

    #[tokio::test]
    async fn the_workspaces_own_url_is_the_default() {
        let harness = Harness::new().await;
        let response = harness
            .post("/api/v1/brand/analyze", serde_json::json!({}))
            .await;
        assert_eq!(response.status, 202);

        let queued = harness.store.queued_jobs();
        let job = queued
            .iter()
            .rev()
            .find(|(_, job)| job.kind == crate::jobs::BRAND_ANALYZE)
            .expect("a job");
        assert_eq!(
            job.1.payload["url"],
            serde_json::json!("https://northwind.example")
        );
    }

    #[tokio::test]
    async fn clearing_removes_the_context_so_the_next_analysis_starts_from_nothing() {
        // A first crawl of the wrong site must not be permanent.
        let harness = Harness::new().await;
        let workspace = harness.workspace;
        let before = harness
            .get(&format!("/api/v1/workspaces/{workspace}"))
            .await;
        assert!(
            before.data()["brandContext"].is_object(),
            "the harness must start with a context or this test proves nothing"
        );

        let cleared = harness.delete("/api/v1/brand").await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        assert_eq!(cleared.data()["deleted"], serde_json::json!(true));
        assert_eq!(
            cleared.data()["workspaceId"],
            serde_json::json!(workspace),
            "the answer has to name the workspace it cleared, because the request need not"
        );

        let after = harness
            .get(&format!("/api/v1/workspaces/{workspace}"))
            .await;
        assert_eq!(
            after.data()["brandContext"],
            serde_json::json!(null),
            "the context survived the delete"
        );
    }

    #[tokio::test]
    async fn clearing_twice_is_a_404() {
        // The context is already gone, so a 200 would be wrong.
        let harness = Harness::new().await;
        assert_eq!(harness.delete("/api/v1/brand").await.status, 200);
        let again = harness.delete("/api/v1/brand").await;
        assert_eq!(again.status, 404, "{}", again.body());
    }

    #[tokio::test]
    async fn clearing_leaves_a_named_workspace_alone() {
        // `workspaceId` must be read: otherwise the default brand would be cleared instead.
        let harness = Harness::new().await;
        let bare = harness.bare_workspace;
        let cleared = harness
            .delete(&format!("/api/v1/brand?workspaceId={bare}"))
            .await;
        // The second workspace has no context, so there is nothing to remove.
        assert_eq!(cleared.status, 404, "{}", cleared.body());

        let default = harness
            .get(&format!("/api/v1/workspaces/{}", harness.workspace))
            .await;
        assert!(
            default.data()["brandContext"].is_object(),
            "a delete aimed at another workspace took the default workspace's context"
        );
    }

    #[tokio::test]
    async fn clearing_needs_the_write_scope() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::WorkspacesRead]);
        let response = harness.delete_as(&reader, "/api/v1/brand").await;
        assert_eq!(response.status, 403);
        assert_eq!(response.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn analysing_needs_the_write_scope() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::WorkspacesRead]);
        let response = harness
            .post_as(&reader, "/api/v1/brand/analyze", serde_json::json!({}))
            .await;
        assert_eq!(response.status, 403);
        assert_eq!(response.error_type().as_deref(), Some("forbidden_scope"));
    }
}
