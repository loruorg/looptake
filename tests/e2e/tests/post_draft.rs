//! A post saved unfinished, driven through the real router and the real worker.
//!
//! The API writes `status = 'draft'` and the worker must read the same column. A draft's ingest job
//! still hands off to a publisher, so a publisher for a held post exists in normal running; only
//! both processes together show that it refuses. Counts come from `FakePlatform` (calls, not rows).
//! Since `0047`, `draft` means held, never "about to publish".

use looptake_e2e::{World, all_settled, post_id};
use looptake_worker::ports::HoldReason;

/// Sign up, connect a TikTok account, and save one post unfinished from media the caller already
/// has.
///
/// Media, not a deck. The ingest still runs, since it is the job that hands off to a publisher.
async fn one_held_draft(world: &World) -> (String, String, looptake_core::PostId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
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
                "caption": "Half a thought about stockouts",
                "schedule": "draft",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(
        created.data()["status"],
        serde_json::json!("draft"),
        "the fixture has to actually be held, or this file proves nothing"
    );
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    (account.session, key, post_id(&created))
}

#[tokio::test]
async fn nothing_publishes_a_draft_however_often_the_queue_runs() {
    // The ingest queued a publisher anyway (the hold can be lifted later), and the worker read the
    // held status through `publish_plan` and stopped before building a client. Run twice: a
    // re-queued publish must also refuse.
    let world = World::new();
    let (_, key, post) = one_held_draft(&world).await;

    let mut named_the_hold = 0;
    for round in 0..2 {
        let reports = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
        assert_eq!(all_settled(&reports), Ok(()));
        assert_eq!(
            world.publisher.publish_count(),
            0,
            "a post nobody finished writing reached TikTok on round {round}"
        );
        // Assert the reason, not only the count: the bridge's claim would also keep the video off
        // TikTok, so only the message (`HoldReason::Held`'s, unique per hold) shows which guard
        // fired.
        named_the_hold += reports
            .iter()
            .filter(|report| {
                matches!(
                    &report.outcome,
                    looptake_worker::JobOutcome::Skipped { reason }
                        if reason == HoldReason::Held.message()
                )
            })
            .count();
    }
    assert_eq!(
        named_the_hold, 1,
        "exactly one publisher ran and it must have refused BECAUSE the post is a draft; a run \
         that refused for any other reason is a guard this test cannot see"
    );

    // And the post is untouched: still held, still in the customer's drafts, with its words. Not
    // cancelled, not failed, not silently gone.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.status, 200, "{}", read.body());
    assert_eq!(read.data()["status"], serde_json::json!("draft"));
    assert_eq!(
        read.data()["caption"],
        serde_json::json!("Half a thought about stockouts")
    );
}

#[tokio::test]
async fn publishing_it_afterwards_sends_it() {
    // Release must put the work back on the queue, since the publisher completed rather than
    // retried. Only this test runs that round trip through both processes.
    let world = World::new();
    let (_, key, post) = one_held_draft(&world).await;

    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(
        refused.len(),
        1,
        "the ingest must still hand off a publisher"
    );
    assert!(
        refused.iter().any(|report| matches!(
            &report.outcome,
            looptake_worker::JobOutcome::Skipped { reason } if reason == HoldReason::Held.message()
        )),
        "the refusal has to name the hold, or this test cannot tell the guard from the accident: \
         {refused:?}"
    );
    assert_eq!(world.publisher.publish_count(), 0);

    let released = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/publish"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(released.status, 200, "{}", released.body());
    assert_eq!(released.data()["status"], serde_json::json!("queued"));

    let published = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(
        published.len(),
        1,
        "releasing the draft left nothing for the worker to do"
    );
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
    assert_eq!(
        read.data()["targets"][0]["status"],
        serde_json::json!("posted"),
        "the target rows have to have been released too, or the claim finds nothing to move"
    );
}

#[tokio::test]
async fn a_dated_draft_is_released_to_its_own_instant_and_not_to_now() {
    // A released draft with a date publishes at that date, not immediately; only a real worker can
    // tell the two apart.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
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
                "caption": "Pencilled in for Tuesday",
                "schedule": "draft",
                "scheduledTime": "2099-09-04T09:00:00Z",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(created.data()["status"], serde_json::json!("draft"));
    let post = post_id(&created);
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );

    let released = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/publish"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(released.status, 200, "{}", released.body());
    assert_eq!(
        released.data()["status"],
        serde_json::json!("scheduled"),
        "a dated draft released to the queue would go out the moment it was finished"
    );

    // And the worker agrees: the instant is in the far future, so however often the queue runs the
    // video does not leave the process.
    world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(world.publisher.publish_count(), 0);
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("scheduled"));
}
