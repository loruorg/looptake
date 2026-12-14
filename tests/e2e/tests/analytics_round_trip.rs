//! A published post's numbers come back from `ViceVox` and reach the API.
//!
//! Needs a real publish, `ViceVox` numbers, and the API reading what the worker wrote. A metric
//! `ViceVox` does not report (saves, and shares on some networks) is `None` and must not be written
//! as `0`.

use looptake_core::AccountId;
use looptake_e2e::{World, all_settled, post_id};

/// What [`published`] made.
struct Published {
    key: String,
    post: looptake_core::PostId,
    team: looptake_core::TeamId,
    tiktok: AccountId,
    instagram: AccountId,
}

/// A post published to a TikTok and an Instagram `ViceVox` account, with the worker's own publish
/// behind it. Two targets suffice for a per-target merge rule.
async fn published(world: &World) -> Published {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "analytics:read"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    let instagram = world.connect_account(workspace, "instagram", "@northwind");

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok, instagram] },
                "caption": "The maths nobody runs before they run out.",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    // The fetch first: it is the job that queues the publish, so a scenario that ran only the
    // publisher would find nothing on the queue.
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    let reports = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&reports), Ok(()));
    Published {
        key,
        post,
        team: account.team,
        tiktok,
        instagram,
    }
}

/// What the poller asks `ViceVox` about for one account's target: the post URL the publish
/// recorded on the row.
fn post_url(world: &World, post: looptake_core::PostId, account: AccountId) -> String {
    world
        .store
        .target_rows(post)
        .into_iter()
        .find(|row| row.account_id == account)
        .and_then(|row| row.post_url)
        .unwrap_or_else(|| panic!("the target of {account} must carry a post URL"))
}

#[tokio::test]
async fn the_poller_writes_the_numbers_back_onto_the_post() {
    let world = World::new();
    let Published {
        key,
        post,
        team,
        tiktok,
        instagram,
    } = published(&world).await;

    // Before the sweep the API answers zeroes, because nobody has asked `ViceVox` anything.
    let cold = world.get(&key, "/api/v1/analytics/posts").await;
    assert_eq!(cold.status, 200, "{}", cold.body());
    assert_eq!(
        cold.data().as_array().map(Vec::len),
        Some(2),
        "one row per published target: {}",
        cold.body()
    );
    assert!(
        cold.data()
            .as_array()
            .into_iter()
            .flatten()
            .all(|row| row["views"] == serde_json::json!(0)),
        "nothing has been fetched yet: {}",
        cold.body()
    );

    // What `ViceVox` reports for each account. The URLs are the ones the publisher recorded on the
    // rows, so these are answers to the questions the poller will actually ask.
    for (account, views, likes) in [(tiktok, 4_820, 311), (instagram, 1_140, 62)] {
        let on_tiktok = account == tiktok;
        world.publisher.set_insights(
            post_url(&world, post, account),
            looptake_providers::Insights {
                views: Some(views),
                likes: Some(likes),
                comments: Some(24),
                // Absent for the second account. `None` is `ViceVox` saying "not measured", which
                // is not the same statement as zero.
                shares: on_tiktok.then_some(61),
                saves: on_tiktok.then_some(88),
                fetched_at: world.now(),
            },
        );
    }

    // The poller is a job per team, because forced row-level security means there is no query that
    // enumerates every tenant's stale posts. Queued here exactly as the scheduler would.
    queue_poll(&world, team).await;
    let swept = world.run_kind(looptake_worker::JobKind::Analytics, 2).await;
    assert_eq!(swept.len(), 1);
    assert_eq!(all_settled(&swept), Ok(()));

    // ── what the customer sees ────────────────────────────────────────────
    let warm = world.get(&key, "/api/v1/analytics/posts?sort=views").await;
    let rows = warm.data().as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 2);

    // Sorted by views, so the TikTok account's row is first. `platform` is the account's network.
    assert_eq!(rows[0]["platform"], serde_json::json!("tiktok"), "{rows:?}");
    assert_eq!(
        rows[1]["platform"],
        serde_json::json!("instagram"),
        "{rows:?}"
    );
    assert_eq!(rows[0]["views"], serde_json::json!(4_820));
    assert_eq!(rows[0]["likes"], serde_json::json!(311));
    assert_eq!(rows[0]["comments"], serde_json::json!(24));
    assert_eq!(rows[0]["shares"], serde_json::json!(61));
    assert_eq!(rows[1]["views"], serde_json::json!(1_140));

    // And the same numbers reach the post's own detail, which is a different read path over the
    // same columns — a dashboard whose two screens disagree is the first thing anybody notices.
    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    let total: i64 = detail.data()["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|target| target["analytics"]["views"].as_i64())
        .sum();
    assert_eq!(total, 4_820 + 1_140);

    // The overview window is half-open and ends at now; a minute's gap keeps the post inside it
    // under a frozen clock.
    world.advance(chrono::TimeDelta::minutes(1));
    let overview = world.get(&key, "/api/v1/analytics/overview").await;
    assert_eq!(overview.status, 200, "{}", overview.body());
    assert_eq!(
        overview.data()["totals"]["views"],
        serde_json::json!(4_820 + 1_140),
        "the overview must be the sum of its parts: {}",
        overview.body()
    );
}

#[tokio::test]
async fn a_metric_vicevox_does_not_report_keeps_the_last_number_anybody_observed() {
    // Writing zero for an unmeasured metric makes it indistinguishable from a real zero, and the
    // customer reads the flat line as a broken integration.
    let world = World::new();
    let Published {
        key,
        post,
        team,
        instagram,
        ..
    } = published(&world).await;
    let url = post_url(&world, post, instagram);

    // A first sweep with every metric reported.
    world.publisher.set_insights(
        &url,
        looptake_providers::Insights {
            views: Some(100),
            likes: Some(10),
            comments: Some(1),
            shares: Some(7),
            saves: Some(3),
            fetched_at: world.now(),
        },
    );
    queue_poll(&world, team).await;
    world.run_kind(looptake_worker::JobKind::Analytics, 2).await;

    // A second sweep where `ViceVox` stops reporting two of them.
    world.advance(chrono::TimeDelta::hours(7));
    world.publisher.set_insights(
        &url,
        looptake_providers::Insights {
            views: Some(900),
            likes: Some(80),
            comments: Some(4),
            shares: None,
            saves: None,
            fetched_at: world.now(),
        },
    );
    queue_poll(&world, team).await;
    world.run_kind(looptake_worker::JobKind::Analytics, 2).await;

    // The network filter picks the Instagram account's row out of the two.
    let rows = world
        .get(&key, "/api/v1/analytics/posts?platform=instagram")
        .await;
    assert_eq!(
        rows.data().as_array().map(Vec::len),
        Some(1),
        "{}",
        rows.body()
    );
    let row = rows.data()[0].clone();
    assert_eq!(row["views"], serde_json::json!(900));
    assert_eq!(
        row["shares"],
        serde_json::json!(7),
        "an unreported metric must not become zero: {row}"
    );
    assert_eq!(row["saves"], serde_json::json!(3));
}

/// Queue one team's analytics sweep, as the recurring schedule does.
async fn queue_poll(world: &World, team: looptake_core::TeamId) {
    world
        .context
        .queue
        .enqueue(
            Some(team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(world.context.uuid()),
                workspace_id: None,
                kind: "analytics.poll".to_owned(),
                payload: serde_json::json!({ "reschedule": false }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the queue must accept this job: {error}"));
}
