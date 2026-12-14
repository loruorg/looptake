//! `GET /vicevox` and `POST /vicevox/api-key`: the team's `ViceVox` connection, for a key or an
//! agent. Connecting with OAuth needs a person in a browser, so it is in the session API only.

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{AccountsRead, AccountsWrite, Body, Scoped};
use crate::state::AppState;
use crate::vicevox;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PastedKey {
    vicevox_key: String,
}

impl std::fmt::Debug for PastedKey {
    /// Hand-written so the key never reaches a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PastedKey(***)")
    }
}

pub async fn show(
    State(state): State<AppState>,
    auth: Scoped<AccountsRead>,
) -> Result<Response, ApiError> {
    Ok(ok(vicevox::status(&state, auth.team).await?))
}

pub async fn connect_api_key(
    State(state): State<AppState>,
    auth: Scoped<AccountsWrite>,
    Body(body): Body<PastedKey>,
) -> Result<Response, ApiError> {
    Ok(ok(vicevox::connect_api_key(
        &state,
        auth.team,
        auth.user,
        &body.vicevox_key,
    )
    .await?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::testing::Harness;
    use looptake_core::Scope;

    #[tokio::test]
    async fn a_key_reads_the_connection_without_its_secrets() {
        let harness = Harness::new().await;
        let reply = harness.get("/api/v1/vicevox").await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let data = reply.data();
        assert_eq!(data["connection"]["method"], "key");
        assert_eq!(data["connection"]["status"], "connected");
        assert!(!reply.text().contains("btk1_"), "{}", reply.text());
        assert!(data.get("canManage").is_none());
    }

    #[tokio::test]
    async fn connecting_with_a_key_needs_accounts_write() {
        let server = MockServer::start().await;
        let harness = Harness::new().await.with_vicevox(&server.uri());
        let pasted = format!("btk1_{}_{}", "p".repeat(11), "p".repeat(43));
        Mock::given(method("GET"))
            .and(path("/v1/me"))
            .and(header("authorization", format!("Bearer {pasted}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "workspace_grants": [],
                "scopes": ["content_read", "content_write", "content_publish"],
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/me/organizations"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"organizations": [
                    {"name": "Agency", "is_current": true},
                ]})),
            )
            .mount(&server)
            .await;

        let reader = harness.mint_key(&[Scope::AccountsRead]);
        let refused = harness
            .post_as(
                &reader,
                "/api/v1/vicevox/api-key",
                json!({ "vicevoxKey": pasted }),
            )
            .await;
        assert_eq!(refused.status, 403);

        let writer = harness.mint_key(&[Scope::AccountsWrite]);
        let reply = harness
            .post_as(
                &writer,
                "/api/v1/vicevox/api-key",
                json!({ "vicevoxKey": pasted }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(reply.data()["connection"]["organization"], "Agency");
        assert_eq!(reply.data()["connection"]["missingScopes"], json!([]));
    }
}
