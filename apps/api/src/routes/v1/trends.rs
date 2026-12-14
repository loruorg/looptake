//! `GET /trends`: the daily trend library.
//!
//! Not tenant-scoped. Uses the `generations:read` scope and its rate-limit bucket.

use axum::extract::State;
use axum::response::Response;
use looptake_core::TrendKind;

use crate::envelope::{Envelope, paged};
use crate::error::ApiError;
use crate::extract::{Query, Scoped};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub platform: Option<String>,
    pub kind: Option<String>,
    // Not flattened: `serde_urlencoded` cannot deserialise a flattened struct.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

pub async fn list(
    State(state): State<AppState>,
    _auth: Scoped<crate::extract::GenerationsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let platform = common::network(filter.platform.as_deref())?;
    let kind = filter
        .kind
        .as_deref()
        .map(|raw| {
            raw.parse::<TrendKind>()
                .map_err(|_| ApiError::Invalid("`kind` must be sound, format, topic or hashtag."))
        })
        .transpose()?;

    let page = state
        .store
        .trends(
            platform,
            kind,
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;
    Ok(Envelope::respond(
        paged(page, |row| view::trend(&row)),
        axum::http::StatusCode::OK,
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn trends_read_newest_first_and_render_their_metric_as_a_sentence() {
        let harness = Harness::new().await;
        let response = harness
            .get("/api/v1/trends?platform=tiktok&kind=sound")
            .await;
        assert_eq!(response.status, 200);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["platform"], serde_json::json!("tiktok"));
        assert_eq!(rows[0]["kind"], serde_json::json!("sound"));
        // The unit depends on the kind, so it is rendered beside the number.
        assert_eq!(
            rows[0]["metric"],
            serde_json::json!("41000 videos using it")
        );
    }

    #[tokio::test]
    async fn an_unknown_kind_is_refused() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/trends?kind=vibes").await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn the_generations_scope_is_what_reads_the_library() {
        let harness = Harness::new().await;
        let narrow = harness.mint_key(&[looptake_core::Scope::PostsRead]);
        assert_eq!(harness.get_as(&narrow, "/api/v1/trends").await.status, 403);
    }
}
