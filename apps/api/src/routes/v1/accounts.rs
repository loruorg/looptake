//! `GET /accounts`: the connected `ViceVox` accounts, and whether each can still publish.
//!
//! The ids returned here are the ids `selectedAccounts` takes on a post or an automation.

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Query, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub owner_type: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AccountsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let owner = filter
        .owner_type
        .as_deref()
        .map(|raw| {
            raw.parse::<looptake_db::OwnerType>()
                .map_err(|_| ApiError::Invalid("`ownerType` must be brand or influencer."))
        })
        .transpose()?;

    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let rows = state
        .store
        // No status filter: a caller needs to see an expired account before a scheduled run fails on it.
        .accounts(auth.team, workspace.id, None)
        .await?;

    Ok(ok(rows
        .iter()
        .filter(|row| owner.is_none_or(|wanted| row.owner_type == wanted))
        .map(view::account)
        .collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn the_list_carries_the_ids_a_post_needs() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/accounts").await;
        assert_eq!(response.status, 200);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], serde_json::json!(harness.tiktok_account));
        assert_eq!(rows[0]["platform"], serde_json::json!("vicevox"));
        assert_eq!(rows[0]["vicevoxPlatform"], serde_json::json!("tiktok"));
        assert_eq!(rows[0]["status"], serde_json::json!("connected"));
        assert_eq!(rows[0]["lastError"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn an_expired_account_says_why() {
        let harness = Harness::new().await;
        assert!(harness.store.set_account_status(
            harness.tiktok_account,
            looptake_core::AccountStatus::Connected,
            looptake_core::AccountStatus::Expired,
            Some("ViceVox: the API key was refused"),
        ));
        let rows = harness.get("/api/v1/accounts").await.data();
        let row = rows
            .as_array()
            .expect("an array")
            .iter()
            .find(|row| row["id"] == serde_json::json!(harness.tiktok_account))
            .cloned()
            .expect("the expired account is listed");
        assert_eq!(row["status"], serde_json::json!("expired"));
        assert_eq!(
            row["lastError"],
            serde_json::json!("ViceVox: the API key was refused")
        );
    }

    #[tokio::test]
    async fn a_workspace_in_another_team_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!(
                "/api/v1/accounts?workspaceId={}",
                harness.other_workspace
            ))
            .await;
        assert_eq!(response.status, 404);
    }
}
