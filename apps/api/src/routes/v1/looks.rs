//! Looks: a workspace's saved styles.
//!
//! A look is prompt text the Lab injects into every prompt it is used with. Workspace-scoped, so a
//! pinned key sees only its own workspace's. Characters, places, props and voices are elements:
//! see [`super::elements`].

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;
use looptake_db::lab::{Look, NewLook};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Paid, Query, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

/// The most colours a look's palette holds.
pub const MAX_PALETTE: usize = 8;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFilter {
    pub workspace_id: Option<WorkspaceId>,
}

// ── looks ───────────────────────────────────────────────────────────────────

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateLook {
    pub name: Option<String>,
    pub summary: Option<String>,
    pub prompt: Option<String>,
    pub palette: Option<Vec<String>>,
    pub workspace_id: Option<WorkspaceId>,
}

/// Check a palette: hex colours, at most [`MAX_PALETTE`].
///
/// # Errors
///
/// [`ApiError::Invalid`].
pub fn palette(colours: &[String]) -> Result<Vec<String>, ApiError> {
    if colours.len() > MAX_PALETTE {
        return Err(ApiError::Invalid("`palette` holds at most 8 colours."));
    }
    colours
        .iter()
        .map(|colour| {
            let colour = colour.trim();
            if looptake_core::is_hex_color(colour) {
                Ok(colour.to_ascii_lowercase())
            } else {
                Err(ApiError::Invalid(
                    "`palette` must be hex colours such as `#1a1a2e`.",
                ))
            }
        })
        .collect()
}

/// `GET /looks`.
pub async fn list_looks(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Query(filter): Query<WorkspaceFilter>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let rows = state.store.looks(auth.team, workspace.id).await?;
    Ok(ok(rows.iter().map(look_view).collect::<Vec<_>>()))
}

/// `POST /looks`.
pub async fn create_look(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Body(body): Body<CreateLook>,
) -> Result<Response, ApiError> {
    let name = common::required_text(
        body.name.as_deref(),
        80,
        "`name` is required.",
        "`name` is longer than 80 characters.",
    )?;
    let prompt = common::required_text(
        body.prompt.as_deref(),
        2_000,
        "`prompt` is required.",
        "`prompt` is longer than 2,000 characters.",
    )?;
    let summary = body.summary.unwrap_or_default().trim().to_owned();
    if summary.chars().count() > 280 {
        return Err(ApiError::Invalid(
            "`summary` is longer than 280 characters.",
        ));
    }
    let palette = palette(body.palette.as_deref().unwrap_or_default())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let row = save_look(
        &state,
        auth.team,
        NewLook {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: workspace.id,
            name,
            summary,
            prompt,
            palette,
        },
    )
    .await?;
    Ok(created(look_view(&row)))
}

/// Save a look. Shared with `POST /looks/from-image`.
pub async fn save_look(
    state: &AppState,
    team: looptake_core::TeamId,
    new: NewLook,
) -> Result<Look, ApiError> {
    Ok(state.store.create_look(team, new).await?)
}

/// `DELETE /looks/{id}`.
pub async fn delete_look(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    // Read first, so a pinned key cannot delete another workspace's look.
    let row = state.store.look(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    if !state.store.delete_look(auth.team, id).await? {
        return Err(ApiError::NotFound);
    }
    Ok(ok(json!({ "id": id, "deleted": true })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromImage {
    pub image_url: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /looks/from-image`: a vision model reads the image and writes the look (camera, lens,
/// stock, grade, light and palette), which is saved like any other. Billed at the model's receipt
/// plus the markup.
pub async fn look_from_image(
    State(state): State<AppState>,
    auth: Paid<crate::extract::AssetsWrite>,
    Body(body): Body<FromImage>,
) -> Result<Response, ApiError> {
    let image_url = common::web_url(
        body.image_url
            .as_deref()
            .ok_or(ApiError::Invalid("`imageUrl` is required."))?,
        "imageUrl",
    )?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let draft = looptake_agent::lab::look_from_image(&meter, &image_url).await;
    common::record_language_model(
        &state,
        auth.team,
        "looks.from_image",
        meter.spent_usd(),
        meter.calls(),
    )
    .await;
    let draft = draft.map_err(|error| {
        tracing::warn!(%error, "the look reader's model call failed");
        ApiError::Unavailable("The look reader did not answer. Try again in a moment.")
    })?;
    let row = save_look(
        &state,
        auth.team,
        NewLook {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: workspace.id,
            name: draft.name,
            summary: draft.summary,
            prompt: draft.prompt,
            palette: draft.palette,
        },
    )
    .await?;
    Ok(created(look_view(&row)))
}

/// One look, in the shape `apps/web/src/data/director.ts` gives the built-ins.
#[must_use]
pub fn look_view(row: &Look) -> Value {
    json!({
        "id": row.id,
        "workspaceId": row.workspace_id,
        "name": row.name,
        "summary": row.summary,
        "prompt": row.prompt,
        "palette": row.palette,
        "createdAt": view::stamp(row.created_at),
    })
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;
    use serde_json::json;

    #[tokio::test]
    async fn a_look_is_saved_listed_and_deleted() {
        let harness = Harness::new().await;
        let made = harness
            .post(
                "/api/v1/looks",
                json!({
                    "name": "Sodium night",
                    "summary": "Orange street light, wet asphalt.",
                    "prompt": "Shot on a phone at night under sodium lamps, deep orange cast.",
                    "palette": ["#FF8A00", "#1a1a2e"],
                }),
            )
            .await;
        assert_eq!(made.status, 201, "{:?}", made.body());
        assert_eq!(made.data()["palette"], json!(["#ff8a00", "#1a1a2e"]));
        let id = made.data()["id"].as_str().expect("id").to_owned();

        let listed = harness.get("/api/v1/looks").await;
        assert_eq!(listed.status, 200);
        assert_eq!(listed.data().as_array().map(Vec::len), Some(1));

        let gone = harness.delete(&format!("/api/v1/looks/{id}")).await;
        assert_eq!(gone.status, 200);
        assert_eq!(
            harness.delete(&format!("/api/v1/looks/{id}")).await.status,
            404
        );
    }

    #[tokio::test]
    async fn a_bad_palette_or_missing_prompt_is_refused() {
        let harness = Harness::new().await;
        for body in [
            json!({ "name": "x", "prompt": "y", "palette": ["orange"] }),
            json!({ "name": "x" }),
            json!({ "prompt": "y" }),
        ] {
            let reply = harness.post("/api/v1/looks", body.clone()).await;
            assert_eq!(reply.status, 400, "{body}");
        }
    }
}
