//! `lt_test_` keys: minted, authenticated, and unable to reach a platform.
//!
//! The product docs, `packages/skill/SKILL.md` and the MCP guidance tell agents to rehearse with a
//! test key, so a test key that publishes would publish to a real audience. Asserted as
//! `publish_count() == 0` on the platform fake through the full chain: mint, create, render,
//! publish over HTTP and the real jobs.

use looptake_e2e::{World, all_settled, post_id};

/// The prefix the reference, the skill and the MCP guidance all name.
const TEST_PREFIX: &str = "lt_test_";

#[tokio::test]
async fn a_test_key_can_be_minted_and_says_so() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;

    let key = world
        .mint_key_in(&account.session, &["posts:write", "posts:read"], "test")
        .await;
    assert!(
        key.starts_with(TEST_PREFIX),
        "the published prefix is the contract: {key}"
    );

    // And the listing says which environment each key is in, or a customer cannot tell two keys
    // apart by anything except remembering.
    let listed = world
        .get_session(&account.session, "/api/session/api-keys")
        .await;
    assert_eq!(listed.status, 200, "{}", listed.body());
    let keys = listed.data()["keys"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        keys.iter()
            .any(|row| row["environment"] == serde_json::json!("test")),
        "{}",
        listed.body()
    );
}

#[tokio::test]
async fn an_unknown_environment_is_refused_rather_than_defaulted() {
    // Defaulting an unrecognised word to `live` would be a caller who asked for a sandbox, was
    // silently given a live key, and found out from their audience.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;

    let refused = world
        .post_session(
            &account.session,
            "/api/session/api-keys",
            serde_json::json!({
                "password": World::PASSWORD,
                "name": "sandbox",
                "scopes": ["posts:write"],
                "environment": "sandbox"
            }),
        )
        .await;
    assert_eq!(refused.status, 400, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("invalid_input"));
}

#[tokio::test]
async fn a_post_scheduled_with_a_test_key_never_reaches_the_platform() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let workspace = world.default_workspace(&account.session).await;
    let key = world
        .mint_key_in(&account.session, &["posts:write", "posts:read"], "test")
        .await;

    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.example.com/rehearsal.mp4", 9, 1080, 1920);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.example.com/rehearsal.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "schedule": "asap",
                "caption": "A rehearsal that must not reach anybody.",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    // Everything up to the send runs as for a live key; only the platform call is replaced. The
    // fetch must carry the sandbox flag to the publish it queues.
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(
        published.len(),
        1,
        "the post must queue exactly one publish"
    );
    assert_eq!(all_settled(&published), Ok(()), "{published:?}");

    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a test key reached TikTok — this is the failure the whole feature exists to prevent"
    );

    // The post is terminal rather than stuck, so a rehearsal ends somewhere a caller can read.
    let polled = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(polled.status, 200, "{}", polled.body());
    assert_eq!(polled.data()["status"], serde_json::json!("posted"));

    let targets = polled.data()["targets"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(targets.len(), 1, "{}", polled.body());
    assert!(
        targets[0]["platformPostId"]
            .as_str()
            .is_some_and(|id| id.starts_with("sandbox_")),
        "a rehearsal must not be mistakable for a real post: {}",
        polled.body()
    );
    assert!(
        world.dead_letters().is_empty(),
        "{:?}",
        world.dead_letters()
    );
}

#[tokio::test]
async fn the_same_post_from_a_live_key_does_reach_the_platform() {
    // The other half of the rule, and the one that is easy to break while adding the first: a
    // sandbox that swallowed every post would be a total outage that no test noticed.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let workspace = world.default_workspace(&account.session).await;
    let key = world
        .mint_key_in(&account.session, &["posts:write", "posts:read"], "live")
        .await;

    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.example.com/real.mp4", 9, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.example.com/real.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "schedule": "asap",
                "caption": "This one is real.",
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
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 4).await),
        Ok(())
    );
    assert_eq!(world.publisher.publish_count(), 1);
}

#[tokio::test]
async fn a_posts_tiktok_switches_reach_the_platform() {
    // Not a test-key case: `tiktokOptions` from `POST /posts` must reach the platform client as
    // `Interaction`, so duets off means duets off. This file already drives the full chain.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let workspace = world.default_workspace(&account.session).await;
    let key = world
        .mint_key_in(&account.session, &["posts:write", "posts:read"], "live")
        .await;

    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.example.com/v.mp4", 9, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.example.com/v.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "schedule": "asap",
                "caption": "No duets on this one.",
                // The permissive spelling, which has to mean the same thing as `disableDuet: true`.
                "tiktokOptions": { "allowDuet": false, "disableStitch": true },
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
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 4).await),
        Ok(())
    );

    let sent = world.publisher.publishes();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].interaction.disable_duet,
        "{:?}",
        sent[0].interaction
    );
    assert!(
        sent[0].interaction.disable_stitch,
        "{:?}",
        sent[0].interaction
    );
    // Unsaid is not "no". A default of `true` would turn comments off on every post that never
    // mentioned them.
    assert!(
        !sent[0].interaction.disable_comment,
        "{:?}",
        sent[0].interaction
    );
}
