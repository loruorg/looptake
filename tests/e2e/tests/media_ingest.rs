//! A customer's own `videoUrl`, all the way to `ViceVox`.
//!
//! The publisher uploads bytes from our bucket and cannot follow a link, so the URL must be fetched
//! into the bucket first. Runs request, guarded fetch, bucket write, measurement, `ViceVox` checks
//! and upload, and asserts `ViceVox` receives our copy and nothing on the row points at the
//! customer's server.

use looptake_e2e::{World, all_settled, post_id};

/// A signed-up tenant with a `ViceVox` account connected and a key that can post.
async fn tenant(world: &World) -> (String, looptake_core::AccountId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            // `content:write` because reading a content piece is reading a draft, and the scope
            // set treats the studio's own output as one surface.
            &["posts:write", "posts:read", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let account = world.connect_account(workspace, "tiktok", "@northwind");
    (key, account)
}

#[tokio::test]
async fn a_customer_supplied_video_is_fetched_stored_and_uploaded_to_vicevox() {
    let world = World::new();
    let (key, account) = tenant(&world).await;
    world.seed_video("https://cdn.northwind.example/final.mp4", 42, 1080, 1920);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.northwind.example/final.mp4",
                "selectedAccounts": { "vicevox": [account] },
                "caption": "One stockout costs more than a year of forecasting",
            }),
        )
        .await;
    // 202 and a `statusUrl`: the bytes are not ours until fetched.
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(created.data()["renderStatus"], serde_json::json!("pending"));
    let post = post_id(&created);

    // Nothing is queued for the publisher yet. A publish here would find a post whose video is
    // still on the customer's own server.
    assert!(
        !world
            .bridge
            .queued()
            .iter()
            .any(|job| job.kind == "post.publish"),
        "a publish was queued before the media was ours"
    );

    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(ingested.len(), 1, "one fetch, not one per target");
    assert_eq!(all_settled(&ingested), Ok(()), "{ingested:?}");

    // The object is in our bucket, under the durable class, and the row points at it.
    assert_eq!(world.objects.len(), 1);
    assert!(
        world
            .objects
            .paths()
            .iter()
            .all(|path| path.starts_with("media/")),
        "a customer's own upload must not land where the expiry sweep runs: {:?}",
        world.objects.paths()
    );

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["renderStatus"], serde_json::json!("ready"));

    // The row points at our object rather than at the customer's server, which is what makes the
    // post survive their URL expiring between now and its scheduled time.
    let content_id = read.data()["contentId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let content = world
        .get(&key, &format!("/api/v1/content/{content_id}"))
        .await;
    let stored_url = content.data()["media"][0]["url"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        !stored_url.contains("cdn.northwind.example"),
        "the post still publishes from the customer's own URL: {stored_url}"
    );
    assert_eq!(
        content.data()["media"][0]["durationMs"],
        serde_json::json!(42_000),
        "the length was measured from the file, not declared: {}",
        content.body()
    );

    // The publisher reads the bytes from the bucket, so a successful publish proves they are
    // there.
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()), "{published:?}");
    assert_eq!(world.publisher.publish_count(), 1);

    let polled = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(polled.data()["status"], serde_json::json!("posted"));
    assert!(
        world.dead_letters().is_empty(),
        "{:?}",
        world.dead_letters()
    );
}

#[tokio::test]
async fn a_video_too_long_for_vicevox_fails_the_post_before_anything_is_published() {
    // Length is a property of the file, so it is checked at ingest, before `ViceVox`. Twenty
    // minutes is past its fifteen.
    let world = World::new();
    let (key, account) = tenant(&world).await;
    world.seed_video(
        "https://cdn.northwind.example/webinar.mp4",
        20 * 60,
        1080,
        1920,
    );

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.northwind.example/webinar.mp4",
                "selectedAccounts": { "vicevox": [account] },
                "caption": "Twenty minutes of it",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;

    // The post reaches a terminal state a poller can stop on, rather than sitting at `pending`
    // forever behind a job that will never succeed.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["renderStatus"],
        serde_json::json!("failed"),
        "{}",
        read.body()
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a video ViceVox would refuse was sent to it anyway"
    );
}

#[tokio::test]
async fn a_link_that_answers_with_a_login_page_is_refused_rather_than_published() {
    // An expired signed URL returns `200` with an HTML page. The ingest sniffs the leading bytes
    // and refuses it with an actionable reason.
    let world = World::new();
    let (key, account) = tenant(&world).await;
    world.remote_media.insert(
        "https://cdn.northwind.example/expired.mp4",
        b"<!DOCTYPE html><html><body>Sign in to continue</body></html>".to_vec(),
    );

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.northwind.example/expired.mp4",
                "selectedAccounts": { "vicevox": [account] },
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["renderStatus"], serde_json::json!("failed"));
    assert_eq!(world.objects.len(), 0, "an HTML page reached the bucket");
    assert_eq!(world.publisher.publish_count(), 0);
}
