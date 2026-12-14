//! A post moved to a different time, driven through the real router and the real worker.
//!
//! `apps/api` queues `post.publish` with `run_at = scheduledTime`, so a reschedule must move both
//! the row and the job. Earlier is the dangerous direction: the publisher only defers posts not yet
//! due, and the dedupe index swallows the reconcile's enqueue, so the video would go out at the old
//! time. Counts come from `FakePlatform`, so "zero" means the video did not leave the process.

use looptake_e2e::{World, all_settled, post_id};
use looptake_worker::ports::{PostStore as _, TargetClaim};

/// Sign up, connect a TikTok account, and schedule one post from existing media (no render) for
/// `at`. A deck-based post has no publish job until its render finishes.
async fn one_scheduled_post(
    world: &World,
    at: chrono::DateTime<chrono::Utc>,
) -> (looptake_core::TeamId, String, looptake_core::PostId) {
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
                "caption": "One stockout costs more than a year of forecasting",
                "schedule": "scheduled",
                "scheduledTime": at.to_rfc3339(),
                "timezone": "Europe/Lisbon",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    // The **team**, not the session: every caller ignored the first element until the mid-flight
    // tests below needed it, and what they need is the id the worker's ports are addressed by.
    (account.team, key, post_id(&created))
}

#[tokio::test]
async fn a_post_pulled_forward_publishes_at_the_time_it_was_moved_to() {
    // THE SEAM. Moving the row without moving the job is the failure nothing downstream repairs.
    let world = World::new();
    let far = world.now() + chrono::TimeDelta::days(30);
    let (_, key, post) = one_scheduled_post(&world, far).await;

    // Nothing publishes today: the job is queued for a month away and the publisher would defer it
    // even if it were claimed.
    assert!(
        world
            .run_kind(looptake_worker::JobKind::Publish, 2)
            .await
            .is_empty(),
        "a post scheduled for next month was claimable today"
    );
    assert_eq!(world.publisher.publish_count(), 0);

    // Pull it forward to tomorrow.
    let soon = world.now() + chrono::TimeDelta::days(1);
    let moved = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/reschedule"),
            serde_json::json!({ "scheduledTime": soon.to_rfc3339() }),
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.body());
    assert_eq!(moved.data()["status"], serde_json::json!("scheduled"));

    // Two days on: past the new time and nowhere near the old one.
    world.advance(chrono::TimeDelta::days(2));
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(
        published.len(),
        1,
        "the publisher was still waiting for the instant the customer moved away from"
    );
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(
        world.publisher.publish_count(),
        1,
        "the post did not publish at the time it was moved to"
    );

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
}

#[tokio::test]
async fn a_post_pushed_back_does_not_publish_at_the_time_it_was_moved_away_from() {
    // The other direction: a post moved to next week must not go out tomorrow. Without the queue
    // write the job would burn its attempts on deferrals and be dead-lettered before the new slot.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (_, key, post) = one_scheduled_post(&world, soon).await;

    let later = world.now() + chrono::TimeDelta::days(10);
    let moved = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/reschedule"),
            serde_json::json!({ "scheduledTime": later.to_rfc3339() }),
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.body());

    // Two days on — past the original slot, well short of the new one.
    world.advance(chrono::TimeDelta::days(2));
    let reports = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a post moved to next week published at the time it was moved away from: {reports:?}"
    );

    // And it is still scheduled, not failed and not buried: the job is waiting for the new instant.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("scheduled"));

    world.advance(chrono::TimeDelta::days(9));
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(published.len(), 1, "the moved post never came back round");
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);
}

#[tokio::test]
async fn a_settled_post_cannot_be_moved() {
    // The publish job runs to completion first, so the post moved here is `posted`, not held. The
    // held case is the next test.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (_, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    let refused = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/reschedule"),
            serde_json::json!({
                "scheduledTime": (world.now() + chrono::TimeDelta::days(5)).to_rfc3339(),
            }),
        )
        .await;
    assert_eq!(refused.status, 409, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("conflict"));

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
    assert_eq!(
        world.publisher.publish_count(),
        1,
        "a settled post was published a second time"
    );
}

#[tokio::test]
async fn a_post_the_publisher_already_holds_cannot_be_moved_under_it() {
    // The guard, across the seam, while the publisher holds a claim. `RESCHEDULE`'s
    // `where status in ('draft', 'scheduled')` is not enough: the publisher's compare-and-set is on
    // `post_targets`, and `posts.status` is written only after the target loop. The claim is kept,
    // as `jobs::publish` keeps it between upload and poll.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));

    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan the worker reads");
    let claim = world
        .bridge
        .claim_target(
            team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim the publisher makes");
    assert_eq!(
        claim,
        TargetClaim::Claimed,
        "the publisher has to actually hold the target, or this test is the one above"
    );

    // The post row still says `scheduled`. That is the whole point: the guard cannot be this field.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["status"],
        serde_json::json!("scheduled"),
        "if this ever reads `publishing`, the defect this test gates has been fixed somewhere else \
         and this assertion is the one that should be re-argued"
    );

    let refused = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/reschedule"),
            serde_json::json!({
                "scheduledTime": (world.now() + chrono::TimeDelta::days(7)).to_rfc3339(),
            }),
        )
        .await;
    assert_eq!(refused.status, 409, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("conflict"));

    // And the cancel, which had the same missing guard and the worse consequence: a 200 saying
    // `cancelled` for a video the platform is already holding.
    let cancelled = world.delete(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(cancelled.status, 409, "{}", cancelled.body());
    assert_eq!(cancelled.error_type().as_deref(), Some("conflict"));

    // The post is untouched by either refusal: same instant, not cancelled. (`Z` rather than
    // `+00:00`: the API renders stamps through `view::stamp`.)
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["scheduledTime"],
        serde_json::json!(soon.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    );
    assert_eq!(read.data()["status"], serde_json::json!("scheduled"));
}

#[tokio::test]
async fn a_post_moved_after_its_job_read_the_plan_is_not_published_at_the_old_time() {
    // The worker's half of the same invariant. A reschedule can land after the publisher read
    // `posts.scheduled_time` and before any target is claimed. `CLAIM_TARGET` asks atomically with
    // the claim, and refuses with `TargetClaim::Withdrawn`.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));

    // Move the post a week out. Nothing is claimed, so this is allowed — and it is the move whose
    // consequence the old code could not see.
    let later = world.now() + chrono::TimeDelta::days(7);
    let moved = world
        .post(
            &key,
            &format!("/api/v1/posts/{post}/reschedule"),
            serde_json::json!({ "scheduledTime": later.to_rfc3339() }),
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.body());

    // Now claim, exactly as the publisher would with a plan it read before the move.
    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    let claim = world
        .bridge
        .claim_target(
            team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim");
    assert_eq!(
        claim,
        TargetClaim::Withdrawn,
        "a post moved into the future must not be claimable"
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "nothing may have left the process"
    );

    // A cancelled post is refused one step earlier: `CANCEL_POST_TARGETS` cancels the target rows
    // with the post, so `claim_target` answers `Settled { status: Cancelled }`. `Withdrawn` is for a
    // post still going out later; `Settled` is for one not going out at all.
    let world2 = World::new();
    let soon2 = world2.now() + chrono::TimeDelta::days(1);
    let (team2, key2, post2) = one_scheduled_post(&world2, soon2).await;
    world2.advance(chrono::TimeDelta::days(2));
    let gone = world2
        .delete(&key2, &format!("/api/v1/posts/{post2}"))
        .await;
    assert_eq!(gone.status, 200, "{}", gone.body());

    let plan2 = world2
        .bridge
        .publish_plan(team2, post2)
        .await
        .expect("the publish plan");
    let claim2 = world2
        .bridge
        .claim_target(
            team2,
            post2,
            plan2.targets[0].id,
            plan2.sending_text(&plan2.targets[0]),
        )
        .await
        .expect("the claim");
    assert_eq!(
        claim2,
        TargetClaim::Settled {
            status: looptake_core::PostStatus::Cancelled
        },
        "a cancelled post's target must be terminal, not claimable"
    );
    assert_eq!(world2.publisher.publish_count(), 0);
}

#[tokio::test]
async fn cancelling_a_post_cancels_its_targets_with_it() {
    // Cancelling a post cancels its target rows in the same transaction (`CANCEL_POST_TARGETS`),
    // so `GET /posts/{id}` and `derive_status` agree that nothing will be sent.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (_, key, post) = one_scheduled_post(&world, soon).await;

    let cancelled = world.delete(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body());

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("cancelled"));
    let targets = read.data()["targets"]
        .as_array()
        .expect("a post renders its targets")
        .clone();
    assert!(!targets.is_empty(), "the fixture has to have a target");
    for target in &targets {
        assert_eq!(
            target["status"],
            serde_json::json!("cancelled"),
            "a cancelled post's targets must be cancelled with it, or the row says one thing and \
             the calendar another"
        );
    }
}

#[tokio::test]
async fn a_queued_post_can_be_cancelled() {
    // The registry publishes `draft` as cancellable; `CANCEL_POST` holds the allowed state pair.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    // `asap`, which keeps the row `queued` until its render finishes. No media ingest runs here on
    // purpose: that is the state under test.
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "A draft nobody wants any more",
                "schedule": "asap",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["status"],
        serde_json::json!("queued"),
        "the fixture has to actually be un-started, or this test proves nothing"
    );

    let cancelled = world.delete(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body());
    assert_eq!(cancelled.data()["status"], serde_json::json!("cancelled"));
}
