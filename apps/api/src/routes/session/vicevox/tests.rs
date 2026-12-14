//! The connection routes against a mock `ViceVox`: registration once per instance, the code
//! exchange, the callback's checks, the API key path, revocation and the needs-reconnect state.

use looptake_core::Clock as _;
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::testing::{FIXTURE_VICEVOX_KEY, Harness};
use crate::vicevox::PENDING_COOKIE;

const ORG: &str = "Northwind Social";

fn key(fill: char) -> String {
    format!(
        "btk1_{}_{}",
        fill.to_string().repeat(11),
        fill.to_string().repeat(43)
    )
}

async fn vicevox() -> MockServer {
    let server = MockServer::start().await;
    let issuer = server.uri();
    Mock::given(method("GET"))
        .and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": issuer,
            "authorization_endpoint": "https://vicevox.example/oauth/authorize",
            "token_endpoint": format!("{issuer}/oauth/token"),
            "registration_endpoint": format!("{issuer}/oauth/register"),
            "revocation_endpoint": format!("{issuer}/oauth/revoke"),
            "code_challenge_methods_supported": ["S256"],
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/register"))
        .and(body_string_contains(
            "https://looptake.test/api/session/vicevox/oauth/callback",
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "client_id": "btc1_instance", "client_secret": "btcs1_secret",
        })))
        // A second registration would get a 404 and fail the start.
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/me/organizations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"organizations": [
                {"name": "Elsewhere", "is_current": false},
                {"name": ORG, "is_current": true},
            ]})),
        )
        .mount(&server)
        .await;
    server
}

/// `/v1/me` for `token`, holding `scopes`.
async fn me(server: &MockServer, token: &str, scopes: &[&str]) {
    Mock::given(method("GET"))
        .and(path("/v1/me"))
        .and(header("authorization", format!("Bearer {token}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "workspace_grants": [], "scopes": scopes,
        })))
        .mount(server)
        .await;
}

async fn harness(server: &MockServer) -> Harness {
    Harness::new().await.with_vicevox(&server.uri())
}

async fn status(harness: &Harness) -> serde_json::Value {
    harness
        .get_as_session(&harness.session, "/api/session/vicevox")
        .await
        .data()
}

/// Start an authorization and answer the `state` sent and the pending cookie.
async fn start(harness: &Harness, return_to: &str) -> (String, String) {
    let reply = harness
        .post_as_session(
            &harness.session,
            "/api/session/vicevox/oauth",
            json!({ "returnTo": return_to }),
        )
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let url = url::Url::parse(reply.data()["authorizeUrl"].as_str().expect("a url")).expect("url");
    assert_eq!(url.host_str(), Some("vicevox.example"));
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], "btc1_instance");
    assert_eq!(query["scope"], "content_read content_write content_publish");
    assert_eq!(query["code_challenge_method"], "S256");
    let cookie = harness
        .cookie_from(&reply, PENDING_COOKIE)
        .expect("the pending cookie");
    (query["state"].clone(), cookie)
}

async fn callback(harness: &Harness, query: &str, cookie: Option<&str>) -> String {
    let session = harness.session_cookie();
    let mut cookies = vec![(session, harness.session.as_str())];
    if let Some(cookie) = cookie {
        cookies.push((PENDING_COOKIE, cookie));
    }
    let reply = harness
        .get_with_cookies(
            &format!("/api/session/vicevox/oauth/callback?{query}"),
            &cookies,
        )
        .await;
    assert_eq!(reply.status, 303, "{}", reply.text());
    assert!(
        reply
            .headers
            .iter()
            .any(|(name, value)| name == "set-cookie"
                && value.starts_with(&format!("{PENDING_COOKIE}=;"))),
        "the pending cookie is cleared"
    );
    reply.header("location").expect("a redirect")
}

async fn token_endpoint(server: &MockServer, access: &str, refresh: &str) {
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": access, "token_type": "Bearer", "expires_in": 3600,
            "refresh_token": refresh,
            "scope": "content_read content_write content_publish",
        })))
        .mount(server)
        .await;
}

/// Connect the harness's team with OAuth through the routes.
async fn connect_oauth(harness: &Harness, server: &MockServer) {
    let access = key('a');
    token_endpoint(server, &access, "btr1_first").await;
    me(server, &access, &[]).await;
    let (state, cookie) = start(harness, "/app/posts?view=week").await;
    let location = callback(
        harness,
        &format!(
            "code=the-code&state={state}&iss={}",
            urlencode(&server.uri())
        ),
        Some(&cookie),
    )
    .await;
    assert_eq!(
        location,
        "https://looptake.test/app/posts?view=week&vicevox=connected"
    );
}

fn urlencode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

#[tokio::test]
async fn the_seeded_team_shows_its_key_connection_and_who_may_change_it() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    let shown = status(&harness).await;
    assert_eq!(shown["connection"]["method"], "key");
    assert_eq!(shown["connection"]["status"], "connected");
    assert_eq!(shown["connection"]["organization"], "Northwind");
    assert_eq!(shown["connection"]["missingScopes"], json!([]));
    assert_eq!(shown["oauth"]["available"], true);
    assert_eq!(shown["canManage"], true);
    let member = harness
        .get_as_session(&harness.member_session(), "/api/session/vicevox")
        .await;
    assert_eq!(member.data()["canManage"], false);
    let refused = harness
        .post_as_session(
            &harness.member_session(),
            "/api/session/vicevox/oauth",
            json!({}),
        )
        .await;
    assert_eq!(refused.status, 403);
}

#[tokio::test]
async fn oauth_connects_the_team_and_registers_the_instance_once() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    connect_oauth(&harness, &server).await;

    let shown = status(&harness).await;
    assert_eq!(shown["connection"]["method"], "oauth");
    assert_eq!(shown["connection"]["status"], "connected");
    assert_eq!(shown["connection"]["organization"], ORG);
    assert_eq!(
        shown["connection"]["scopes"].as_array().map(Vec::len),
        Some(3)
    );

    // A second start reuses the registration (`up_to_n_times(1)` on `/oauth/register`).
    start(&harness, "/app/accounts").await;
}

#[tokio::test]
async fn the_callback_refuses_a_foreign_state_a_missing_cookie_and_a_denial() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    let (state, cookie) = start(&harness, "/app/accounts").await;

    let wrong = callback(&harness, "code=c&state=not-the-state", Some(&cookie)).await;
    assert!(wrong.ends_with("/app/accounts?vicevox=failed"), "{wrong}");

    let forgotten = callback(&harness, &format!("code=c&state={state}"), None).await;
    assert!(
        forgotten.ends_with("/app/accounts?vicevox=expired"),
        "{forgotten}"
    );

    let other_issuer = callback(
        &harness,
        &format!("code=c&state={state}&iss=https%3A%2F%2Fevil.example"),
        Some(&cookie),
    )
    .await;
    assert!(other_issuer.ends_with("vicevox=failed"), "{other_issuer}");

    let denied = callback(
        &harness,
        &format!("error=access_denied&state={state}"),
        Some(&cookie),
    )
    .await;
    assert!(denied.ends_with("/app/accounts?vicevox=denied"), "{denied}");

    harness
        .clock
        .set(harness.clock.now() + chrono::Duration::minutes(11));
    let late = callback(&harness, &format!("code=c&state={state}"), Some(&cookie)).await;
    assert!(late.ends_with("vicevox=expired"), "{late}");

    // Nothing replaced the seeded connection.
    assert_eq!(status(&harness).await["connection"]["method"], "key");
}

#[tokio::test]
async fn another_persons_pending_cookie_does_not_finish() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    let (state, cookie) = start(&harness, "/app/accounts").await;
    let admin = harness.admin_session();
    let reply = harness
        .get_with_cookies(
            &format!("/api/session/vicevox/oauth/callback?code=c&state={state}"),
            &[
                (harness.session_cookie(), admin.as_str()),
                (PENDING_COOKIE, cookie.as_str()),
            ],
        )
        .await;
    assert!(
        reply
            .header("location")
            .is_some_and(|location| location.ends_with("vicevox=expired")),
        "{:?}",
        reply.header("location")
    );
}

#[tokio::test]
async fn disconnecting_revokes_the_grant_and_forgets_the_connection() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    connect_oauth(&harness, &server).await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .and(body_string_contains("token=btr1_first"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let reply = harness
        .delete_as_session(&harness.session, "/api/session/vicevox")
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.data()["connection"], json!(null));
    assert_eq!(status(&harness).await["connection"], json!(null));
}

#[tokio::test]
async fn a_pasted_key_replaces_an_oauth_connection_and_revokes_it() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    connect_oauth(&harness, &server).await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let pasted = key('k');
    me(
        &server,
        &pasted,
        &["content_read", "content_write", "content_publish"],
    )
    .await;
    let reply = harness
        .post_as_session(
            &harness.session,
            "/api/session/vicevox/api-key",
            json!({ "vicevoxKey": pasted }),
        )
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.data()["connection"]["method"], "key");
    assert_eq!(reply.data()["connection"]["missingScopes"], json!([]));
}

#[tokio::test]
async fn a_key_that_cannot_post_is_refused_in_plain_words() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    let narrow = key('n');
    me(&server, &narrow, &["content_read"]).await;
    let reply = harness
        .post_as_session(
            &harness.session,
            "/api/session/vicevox/api-key",
            json!({ "vicevoxKey": narrow }),
        )
        .await;
    assert_eq!(reply.status, 400);
    assert!(
        reply.message().contains("content_publish"),
        "{}",
        reply.message()
    );

    let malformed = harness
        .post_as_session(
            &harness.session,
            "/api/session/vicevox/api-key",
            json!({ "vicevoxKey": "sk-not-vicevox" }),
        )
        .await;
    assert_eq!(malformed.status, 400);
    assert!(
        malformed.message().contains("btk1_"),
        "{}",
        malformed.message()
    );
    assert_eq!(status(&harness).await["connection"]["method"], "key");
}

#[tokio::test]
async fn the_accounts_list_marks_the_ones_this_workspace_posts_to() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    let workspace = "0199d509-98af-7a36-9728-f5ec6871cc2b";
    Mock::given(method("GET"))
        .and(path("/v1/me"))
        .and(header("authorization", format!("Bearer {FIXTURE_VICEVOX_KEY}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"workspace_grants": [
            {"workspace_id": workspace, "permissions": ["content_read", "content_write", "content_publish"]},
        ]})))
        .mount(&server)
        .await;
    let remote = harness.connect_extra_account("tiktok", "0199d509-98af-7a36-9728-f5ec6871cc2c");
    let _ = remote;
    Mock::given(method("GET"))
        .and(path(format!("/v1/workspaces/{workspace}/accounts")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"accounts": [
            {"id": "0199d509-98af-7a36-9728-f5ec6871cc2c", "workspace_id": workspace,
             "platform": "tiktok", "handle": "northwind", "display_name": null, "label": null,
             "status": "active", "actions": ["post"]},
            {"id": "0199d509-98af-7a36-9728-f5ec6871cc2d", "workspace_id": workspace,
             "platform": "youtube", "handle": "northwind-yt", "display_name": null, "label": null,
             "status": "active", "actions": ["post"]},
        ], "next_cursor": null})),
        )
        .mount(&server)
        .await;
    let reply = harness
        .get_as_session(&harness.session, "/api/session/vicevox/accounts")
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let rows = reply.data();
    assert_eq!(rows[0]["added"], true);
    assert_eq!(rows[1]["added"], false);
}

#[tokio::test]
async fn a_revoked_grant_asks_for_a_reconnect() {
    let server = vicevox().await;
    let harness = harness(&server).await;
    connect_oauth(&harness, &server).await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "The grant is revoked.",
        })))
        .expect(1)
        .mount(&server)
        .await;
    harness
        .clock
        .set(harness.clock.now() + chrono::Duration::hours(2));

    let reply = harness
        .get_as_session(&harness.session, "/api/session/vicevox/accounts")
        .await;
    assert_eq!(reply.status, 400);
    assert_eq!(reply.message(), looptake_providers::RECONNECT);

    let shown = status(&harness).await;
    assert_eq!(shown["connection"]["status"], "needsReconnect");
    assert_eq!(shown["connection"]["method"], "oauth");
    assert_eq!(
        shown["connection"]["message"],
        looptake_providers::RECONNECT
    );
}
