//! A scheduled post whose target account is disconnected first.
//!
//! Drives `/privacy`'s promise: posts to a revoked account fail, name the account to reconnect,
//! are not retried silently, and no `ViceVox` key is kept after disconnect. With the key nulled,
//! the post must still become `failed` with a target error and `post.failed`. Paired with a
//! `ViceVox` refusal of a present key, which must end the same way and mark the account expired.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt as _;
use looptake_e2e::{World, all_settled, post_id};
use tower::ServiceExt as _;

const SCOPES: [&str; 5] = [
    "posts:write",
    "posts:read",
    "content:write",
    "workspaces:read",
    "accounts:read",
];

/// A request carrying a session cookie, which the fixture has no helper for beyond GET/POST/PATCH.
async fn session_delete(world: &World, session: &str, path: &str) -> (u16, serde_json::Value) {
    let request = Request::builder()
        .method("DELETE")
        .uri(path)
        .header("cookie", format!("{}={session}", world.session_cookie()))
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap_or_else(|error| panic!("a well-formed request: {error}"));
    let response = world
        .app
        .clone()
        .oneshot(request)
        .await
        .unwrap_or_else(|error| panic!("the router answers: {error}"));
    let status = response.status().as_u16();
    let bytes = response
        .into_body()
        .collect()
        .await
        .unwrap_or_else(|error| panic!("a readable body: {error}"))
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

/// Sign up, connect a TikTok `ViceVox` account, schedule one post against it, and settle the media.
async fn a_post_scheduled_against_tiktok(
    world: &World,
) -> (
    String,
    String,
    looptake_core::AccountId,
    looptake_core::PostId,
) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &SCOPES).await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "One stockout costs more than a year of forecasting",
                "schedule": "scheduled",
                "scheduledTime": "2026-08-12T15:00:00Z",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    let post = post_id(&created);
    (account.session, key, tiktok, post)
}

#[tokio::test]
async fn a_post_scheduled_through_an_account_the_customer_disconnected_fails_and_says_why() {
    let world = World::new();
    let (session, key, tiktok, post) = a_post_scheduled_against_tiktok(&world).await;

    // Clause 3, and the precondition for the rest: the account is revoked.
    let (status, body) =
        session_delete(&world, &session, &format!("/api/session/accounts/{tiktok}")).await;
    assert_eq!(status, 200, "{body}");
    let listed = world.get(&key, "/api/v1/accounts").await;
    assert_eq!(
        listed.data()[0]["status"],
        serde_json::json!("revoked"),
        "the disconnect is the premise of this test; without it nothing below is about anything"
    );

    // The slot arrives and the queue is drained.
    world.advance(chrono::Duration::hours(7));
    let _ = world.drain(12).await;

    // "We do not retry silently."
    assert_eq!(
        world.publisher.publishes().len(),
        0,
        "a disconnected account was published to"
    );

    // "Scheduled posts to that account fail."
    let shown = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(shown.status, 200, "{}", shown.body());
    assert_eq!(
        shown.data()["status"],
        serde_json::json!("failed"),
        "the post is not terminal, so a polling client never stops: {}",
        shown.body()
    );

    // "We tell you which account needs reconnecting." The target names the account; the error is
    // the half that says what to do about it.
    let target = &shown.data()["targets"][0];
    assert_eq!(target["status"], serde_json::json!("failed"), "{target}");
    assert_eq!(target["accountId"], serde_json::json!(tiktok.to_string()));
    assert_eq!(target["platform"], serde_json::json!("vicevox"));
    let error = target["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("Reconnect the account"),
        "the customer is not told what to do: {error:?}"
    );
    assert!(
        !error.contains("configuration"),
        "the customer disconnected this on purpose; the operator's sentence must not reach \
         them: {error:?}"
    );

    // Repair sweeps change nothing: the post is settled, not stuck in `publishing`.
    for _ in 0..7 {
        world.advance(chrono::Duration::days(1));
        let _ = world.drain(30).await;
    }
    let later = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(later.data()["status"], serde_json::json!("failed"));
    assert_eq!(world.publisher.publishes().len(), 0);
}

#[tokio::test]
async fn the_same_post_whose_key_vicevox_refuses_settles_the_same_way() {
    // The contrast case: a present token `ViceVox` refuses. Both must end `failed` with a message,
    // as the privacy text promises.
    let world = World::new();
    let (_session, key, tiktok, post) = a_post_scheduled_against_tiktok(&world).await;
    world
        .publisher
        .push_error(looptake_providers::ProviderError::Unauthorized {
            provider: "vicevox",
        });

    world.advance(chrono::Duration::hours(7));
    let _ = world.drain(12).await;

    let shown = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        shown.data()["status"],
        serde_json::json!("failed"),
        "{}",
        shown.body()
    );
    let target = &shown.data()["targets"][0];
    assert_eq!(target["status"], serde_json::json!("failed"));
    assert_eq!(target["accountId"], serde_json::json!(tiktok.to_string()));
    assert!(
        target["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "a refused key must leave a reason on the row: {target}"
    );

    // The token is the team's, so the team's connection asks for a reconnect and the account
    // itself stays connected. Nothing posts until the team connects ViceVox again.
    let status = world.get(&key, "/api/v1/vicevox").await;
    assert_eq!(status.status, 200, "{}", status.body());
    assert_eq!(
        status.data()["connection"]["status"],
        serde_json::json!("needsReconnect"),
        "{}",
        status.body()
    );
    assert_eq!(
        status.data()["connection"]["message"],
        serde_json::json!(looptake_providers::REFUSED)
    );
}
