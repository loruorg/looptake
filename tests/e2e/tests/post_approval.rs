//! A post nobody approved, driven through the real router and the real worker.
//!
//! The column the API writes must be the column the worker reads, or a refused post publishes.
//! Each half tests its own store; only both together show the seam. Counts come from
//! `FakePlatform`, which counts calls, so zero means the video never left.

use looptake_e2e::{World, all_settled, post_id};

/// Sign up, turn the workspace switch on, and schedule one post from media the caller already has.
///
/// Media, not a deck, so no render can fail mid-test.
async fn one_gated_post(world: &World) -> (String, String, looptake_core::PostId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    let switched = world
        .patch_session(
            &account.session,
            "/api/session/workspaces/approval",
            serde_json::json!({ "required": true, "workspaceId": workspace }),
        )
        .await;
    assert_eq!(switched.status, 200, "{}", switched.body());

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "One stockout costs more than a year of forecasting",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    (account.session, key, post_id(&created))
}

#[tokio::test]
async fn the_publisher_refuses_a_post_the_api_marked_pending() {
    // The seam. The API wrote `approval_status = 'pending'`; the worker read it through
    // `publish_plan` and stopped before the platform client was constructed.
    let world = World::new();
    let (_, key, post) = one_gated_post(&world).await;

    let publishes = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(publishes.len(), 1, "the API must still queue the publish");
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a post nobody approved reached TikTok"
    );

    // The post is untouched: `queued` (it is `asap`), not cancelled or failed, and the reason is on
    // the approval block. Not `draft`: since `0047` that means unfinished, not awaiting review.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.status, 200, "{}", read.body());
    assert_eq!(read.data()["status"], serde_json::json!("queued"));
    assert_eq!(
        read.data()["approval"]["status"],
        serde_json::json!("pending")
    );
}

#[tokio::test]
async fn approving_it_afterwards_publishes_it() {
    // The publisher completed rather than retried, so approval must re-queue the work. Only this
    // test runs that round trip through both processes.
    let world = World::new();
    let (session, key, post) = one_gated_post(&world).await;

    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(refused.len(), 1);
    assert_eq!(world.publisher.publish_count(), 0);

    let approved = world
        .post_session(
            &session,
            &format!("/api/v1/posts/{post}/approve"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(approved.status, 200, "{}", approved.body());
    assert_eq!(
        approved.data()["approval"]["status"],
        serde_json::json!("approved")
    );

    let published = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(
        published.len(),
        1,
        "approving left nothing for the worker to do"
    );
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
}

#[tokio::test]
async fn a_rejected_post_stays_off_the_platform_however_often_the_queue_runs() {
    // A refusal is not a retriable failure. Re-queueing the publish — which is what a reclaim, a
    // duplicated message and an impatient operator all look like — must not turn it into a send.
    let world = World::new();
    let (session, _, post) = one_gated_post(&world).await;

    let rejected = world
        .post_session(
            &session,
            &format!("/api/v1/posts/{post}/reject"),
            serde_json::json!({ "reason": "Not this week." }),
        )
        .await;
    assert_eq!(rejected.status, 200, "{}", rejected.body());

    for _ in 0..3 {
        world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    }
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a post a reviewer refused reached TikTok"
    );
}
