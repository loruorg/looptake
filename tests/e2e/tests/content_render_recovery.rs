//! A deck render the queue buried by itself, and the post waiting behind it.
//!
//! Unlike `lost_render_recovery.rs` (Studio), a deck render has a post waiting. `sweep_renders`
//! rebuilds the job from the content row, which does not name its posts, so the recovered render
//! cannot update `posts.render_status`. This checks the post still publishes to TikTok across the
//! API, the SQL reclaimer and the worker sweep.

use std::time::Duration;

use looptake_core::{Format, Palette};
use looptake_e2e::World;
use looptake_worker::{JobKind, JobOutcome, JobQueue as _};

/// `DEFAULT_MAX_ATTEMPTS`. The reclaimer buries a lease on the expiry after the last attempt.
const ATTEMPTS: usize = 5;

/// A four-second deck: cheap to render four times, and over the 3-second platform minimum that
/// `PublishingConstraints` enforces.
fn short_deck() -> looptake_core::Deck {
    let mut deck = looptake_agent::compose(
        Format::WallOfText,
        &Palette::default(),
        "One stockout costs more than a year of forecasting",
        &[
            looptake_agent::Line::new("The cost", "One stockout costs more than the fix."),
            looptake_agent::Line::new("The fix", "Three numbers, one reorder point."),
        ],
        None,
        None,
    )
    .unwrap_or_else(|error| panic!("the composer produces a valid deck: {error}"));
    deck.slides.truncate(1);
    if let Some(slide) = deck.slides.first_mut() {
        slide.start_ms = 0;
        slide.end_ms = 4_000;
    }
    deck.duration_ms = 4_000;
    deck.validate()
        .unwrap_or_else(|error| panic!("the trimmed deck is still a valid one: {error}"));
    deck
}

/// Queue one hand-run sweep, the way `ReconcilePayload::reschedule` documents.
async fn sweep(world: &World, account: &looptake_e2e::Account, seed: u128) {
    let workspace = world.default_workspace(&account.session).await;
    world
        .bridge
        .enqueue(
            Some(account.team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(seed)),
                workspace_id: Some(workspace),
                kind: JobKind::Reconcile.as_str().to_owned(),
                payload: serde_json::json!({ "reschedule": false }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the sweep is queued: {error}"));
    let reports = world.run_kind(JobKind::Reconcile, 2).await;
    assert!(
        reports
            .iter()
            .any(|report| matches!(report.outcome, JobOutcome::Succeeded)),
        "the sweep did not run: {reports:?}"
    );
}

/// The result the last reconciliation recorded.
fn last_sweep_result(world: &World) -> serde_json::Value {
    let mut sweeps: Vec<looptake_db::jobs::Job> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Reconcile.as_str() && job.result.is_some())
        .collect();
    sweeps.sort_by_key(|job| job.finished_at);
    sweeps
        .last()
        .and_then(|job| job.result.clone())
        .unwrap_or_else(|| panic!("a finished sweep"))
}

#[tokio::test]
async fn a_post_whose_deck_render_was_buried_is_recovered_and_still_publishes() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:read", "posts:write", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "deck": short_deck(),
                "format": "walloftext",
                "selectedAccounts": { "vicevox": [tiktok] },
                "schedule": "scheduled",
                "scheduledTime": "2026-08-12T15:00:00Z",
                "timezone": "Europe/Lisbon",
                "caption": "The maths nobody runs before they run out.",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = created.id();
    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    let content = detail.data()["contentId"]
        .as_str()
        .unwrap_or_else(|| panic!("the post must name its content row: {}", detail.body()))
        .to_owned();

    // ── lose the render, the way the queue loses one ──────────────────────
    // On the fifth reclaim the job is buried inside SQL: no settle, no refund, nothing queued.
    let only_render = [JobKind::Render.as_str().to_owned()];
    for _ in 0..ATTEMPTS {
        let claimed = world
            .bridge
            .claim(
                "worker-that-dies",
                Duration::from_mins(1),
                Some(&only_render),
            )
            .await
            .expect("the queue answers");
        assert!(claimed.is_some(), "the render should still be claimable");
        world.advance(chrono::TimeDelta::minutes(5));
        world
            .bridge
            .reclaim_expired(10)
            .await
            .expect("the reclaimer runs");
    }
    assert!(
        world
            .bridge
            .claim("any-worker", Duration::from_mins(1), Some(&only_render))
            .await
            .expect("the queue answers")
            .is_none(),
        "the render was not buried, so this test is not about the state it claims"
    );

    // ── the customer, stuck: a post in the calendar with no video ─────────
    world.advance(chrono::TimeDelta::hours(6));
    let stuck = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(
        stuck.data()["renderStatus"],
        serde_json::json!("pending"),
        "{}",
        stuck.body()
    );
    assert_eq!(
        world.publisher.publishes().len(),
        0,
        "nothing should have published yet"
    );

    // ── the first sweep puts the render back ──────────────────────────────
    sweep(&world, &account, 0x5eed).await;
    let first = last_sweep_result(&world);
    assert_eq!(
        first["renders"]["requeued"],
        serde_json::json!(1),
        "the render sweep did not recover the row: {first}"
    );
    assert_eq!(
        first["waitingOnMedia"],
        serde_json::json!(1),
        "the post is due and its media does not exist yet, which is exactly `waitingOnMedia`: \
         {first}"
    );

    let live: Vec<_> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Render.as_str() && job.status.holds_dedupe_key())
        .collect();
    assert_eq!(live.len(), 1, "exactly one render, and no more: {live:?}");
    assert_eq!(
        live[0].payload["postId"],
        serde_json::Value::Null,
        "the recovered payload cannot carry the post — the content row does not name it — and \
         this assertion is the premise of everything below"
    );

    // ── the render finishes, and touches no post ──────────────────────────
    let rendered = world.run_kind(JobKind::Render, 4).await;
    assert_eq!(looptake_e2e::all_settled(&rendered), Ok(()), "{rendered:?}");
    let ready = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(
        ready.data()["renderStatus"],
        serde_json::json!("ready"),
        "the video was not recovered: {}",
        ready.body()
    );
    let waiting = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        waiting.data()["renderStatus"],
        serde_json::json!("pending"),
        "the recovered render carried no post, so the mirror on `posts` is still stale — which is \
         the state this whole file is about: {}",
        waiting.body()
    );

    // ── the second sweep notices, and the post goes out ───────────────────
    sweep(&world, &account, 0x5eee).await;
    let second = last_sweep_result(&world);
    assert_eq!(
        second["renderStatusMirrored"],
        serde_json::json!(1),
        "the sweep read the mirror instead of the content row, so this post waits for ever with a \
         finished video in the bucket: {second}"
    );
    assert_eq!(
        second["requeued"],
        serde_json::json!(1),
        "the publish was not re-queued: {second}"
    );

    let published = world.run_kind(JobKind::Publish, 4).await;
    assert_eq!(
        looptake_e2e::all_settled(&published),
        Ok(()),
        "{published:?}"
    );
    assert_eq!(
        world.publisher.publishes().len(),
        1,
        "the customer's post never reached the platform"
    );

    let done = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        done.data()["status"],
        serde_json::json!("posted"),
        "{}",
        done.body()
    );
    assert_eq!(
        done.data()["renderStatus"],
        serde_json::json!("ready"),
        "the mirror was fixed on the row, not only in the sweep's own head: {}",
        done.body()
    );
}

#[tokio::test]
async fn a_sweep_that_runs_twice_publishes_once() {
    // A second sweep must not queue a second publisher: `post.publish:<id>` is unique over live
    // jobs, and `posts::set_status` is a compare-and-set behind it.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:read", "posts:write", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "deck": short_deck(),
                "format": "walloftext",
                "selectedAccounts": { "vicevox": [tiktok] },
                "schedule": "scheduled",
                "scheduledTime": "2026-08-12T15:00:00Z",
                "timezone": "Europe/Lisbon",
                "caption": "Once, please.",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = created.id();

    // Bury the render, recover it, and let it finish with no post attached.
    let only_render = [JobKind::Render.as_str().to_owned()];
    for _ in 0..ATTEMPTS {
        world
            .bridge
            .claim(
                "worker-that-dies",
                Duration::from_mins(1),
                Some(&only_render),
            )
            .await
            .expect("the queue answers");
        world.advance(chrono::TimeDelta::minutes(5));
        world
            .bridge
            .reclaim_expired(10)
            .await
            .expect("the reclaimer runs");
    }
    world.advance(chrono::TimeDelta::hours(6));
    sweep(&world, &account, 0x5ee1).await;
    let rendered = world.run_kind(JobKind::Render, 4).await;
    assert_eq!(looptake_e2e::all_settled(&rendered), Ok(()), "{rendered:?}");

    // Two sweeps back to back, then everything the queue holds.
    sweep(&world, &account, 0x5ee2).await;
    sweep(&world, &account, 0x5ee3).await;
    let live: Vec<_> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Publish.as_str() && job.status.holds_dedupe_key())
        .collect();
    assert_eq!(live.len(), 1, "two live publishers for one post: {live:?}");

    let published = world.run_kind(JobKind::Publish, 6).await;
    assert_eq!(
        looptake_e2e::all_settled(&published),
        Ok(()),
        "{published:?}"
    );
    assert_eq!(
        world.publisher.publishes().len(),
        1,
        "the post reached the platform more than once"
    );
    let done = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        done.data()["status"],
        serde_json::json!("posted"),
        "{}",
        done.body()
    );
}
