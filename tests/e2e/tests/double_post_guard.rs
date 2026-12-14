//! The one failure that cannot be undone: a duplicate post, which no platform API can recall.
//!
//! `apps/worker` proves `jobs::publish` does not double-post against its own store. This checks
//! the guard holds when rows come from `apps/api`: target state, rendered status, and the queue's
//! dedupe key. Counts come from `FakePlatform`, which counts calls, not rows.

use looptake_e2e::{World, all_settled, post_id};

/// Sign up, connect a TikTok account, and schedule an `asap` post from media the caller already
/// has.
///
/// Media, not a deck, so the post is `201` with nothing to render.
async fn ready_to_publish(world: &World) -> (String, looptake_core::PostId, looptake_core::TeamId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    // A customer URL is ingested into our storage first (202, `media.ingest`, then publish), so
    // the bytes are seeded.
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
    (key, post_id(&created), account.team)
}

#[tokio::test]
async fn running_the_publish_job_twice_reaches_the_platform_exactly_once() {
    // The most important assertion in this crate. The second run is what a reclaimed lease, a
    // duplicated queue message and an impatient operator all look like from inside the worker.
    let world = World::new();
    let (key, post, team) = ready_to_publish(&world).await;

    let first = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(first.len(), 1, "the API must queue exactly one publish");
    assert_eq!(all_settled(&first), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    // Re-queue the identical job, exactly as a reclaim would, and run it again.
    requeue_publish(&world, team, post).await;
    let second = world
        .run_kind(looptake_worker::JobKind::Publish, 2)
        .await
        .into_iter()
        .next()
        .expect("the re-queued job");

    assert_eq!(
        world.publisher.publish_count(),
        1,
        "THE POST WENT OUT TWICE — {second:?}"
    );
    // A reclaimed job finding its work done is a success, not a dead letter.
    assert!(
        matches!(second.outcome, looptake_worker::JobOutcome::Skipped { .. }),
        "{second:?}"
    );

    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(detail.data()["status"], serde_json::json!("posted"));
    assert_eq!(
        detail.data()["targets"].as_array().map(Vec::len),
        Some(1),
        "one target, one publish, one row"
    );
}

#[tokio::test]
async fn two_workers_racing_one_job_produce_one_publish() {
    // Both workers hold the job and reach `claim_target`. The compare-and-set lives in the store,
    // so a queue-duplicated job cannot get past it.
    let world = World::new();
    let (key, post, _team) = ready_to_publish(&world).await;

    let job = world
        .bridge
        .queued()
        .into_iter()
        .find(|job| job.kind == "post.publish")
        .expect("the API queued a publish");

    let first = looptake_worker::jobs::publish::run(&world.context, &job).await;
    let second = looptake_worker::jobs::publish::run(&world.context, &job).await;

    assert!(first.is_ok(), "{first:?}");
    assert_eq!(
        world.publisher.publish_count(),
        1,
        "two workers on one job published twice: second = {second:?}"
    );
    assert!(
        second.is_err_and(|error| error.completes_job()),
        "the loser must complete rather than retry, or it re-enters this race"
    );

    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        detail.data()["targets"][0]["status"],
        serde_json::json!("posted")
    );
}

#[tokio::test]
async fn a_target_stranded_mid_publish_is_quarantined_rather_than_re_sent() {
    // `publishing` with no handle: the `POST` may have left. Re-publishing risks a duplicate, so the
    // worker stops, and the customer must be able to read that through the API.
    let world = World::new();
    let (key, post, _team) = ready_to_publish(&world).await;

    // Exactly what a worker killed between the compare-and-set and the platform's answer leaves.
    for target in world.store.target_rows(post) {
        world.store.with_target(target.id, |row| {
            row.status = looptake_core::PostStatus::Publishing;
            row.platform_post_id = None;
        });
    }

    let reports = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&reports), Ok(()));
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a stranded target was re-sent"
    );

    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        detail.data()["targets"][0]["status"],
        serde_json::json!("failed")
    );
    let error = detail.data()["targets"][0]["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        error.contains("may or may not") && error.contains("re-post"),
        "the customer has to be told what is unknown and what to do: {error:?}"
    );
}

#[tokio::test]
async fn a_refusal_the_platform_pronounced_is_never_dressed_up_as_a_quarantine() {
    // A platform refusal (caption, token, video) created no post, and the row must say so in the
    // platform's words, not with the "may or may not have reached" quarantine message.
    let world = World::new();
    let (key, post, _team) = ready_to_publish(&world).await;

    // Refused by the call itself, not a later poll: must not leave the target `publishing`.
    world
        .publisher
        .push_error(looptake_providers::ProviderError::ContentRefused {
            provider: "vicevox",
            reason: "this audio is not licensed for your region".to_owned(),
        });

    let reports = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&reports), Ok(()));

    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        detail.data()["targets"][0]["status"],
        serde_json::json!("failed"),
        "a refused target is finished, not in flight: {}",
        detail.body()
    );
    let error = detail.data()["targets"][0]["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        error.contains("not licensed"),
        "the platform's own reason is the only thing the customer can act on: {error:?}"
    );
    assert!(
        !error.contains("may or may not"),
        "a refusal is known; quarantining it sends somebody to post the video by hand: {error:?}"
    );
    assert_eq!(
        detail.data()["status"],
        serde_json::json!("failed"),
        "the post must not sit in `publishing` for ever"
    );
}

#[tokio::test]
async fn the_queue_refuses_to_hold_two_live_publish_jobs_for_one_post() {
    // `post.publish` is deduped on the post id, so a second enqueue while the first is live
    // collapses into it.
    let world = World::new();
    let (_key, post, team) = ready_to_publish(&world).await;

    let queued = || {
        world
            .bridge
            .queued()
            .into_iter()
            .filter(|job| job.kind == "post.publish" && job.status.holds_dedupe_key())
            .count()
    };
    assert_eq!(queued(), 1);

    // A second publish for the same post, as a render job retried after its own enqueue succeeded
    // would produce.
    requeue_publish(&world, team, post).await;
    assert_eq!(queued(), 1, "two live publishers for one post");
}

#[tokio::test]
async fn a_settled_target_cannot_acquire_a_platform_handle() {
    // The bridge's `PostStore::record_handle` must guard on `status = 'publishing'` as
    // `looptake_db::posts::RECORD_TARGET_HANDLE` does: a handle on a finished row makes the next
    // reclaim answer `Resume` and poll a finished publish.
    use looptake_worker::ports::{PostStore as _, TargetClaim};

    let world = World::new();
    let (_key, post, team) = ready_to_publish(&world).await;
    let plan = world.bridge.publish_plan(team, post).await.expect("a plan");
    let target = plan.targets[0].id;

    // `scheduled`: nothing may be written.
    world
        .bridge
        .record_handle(
            team,
            post,
            target,
            &looptake_providers::PublishHandle::new("tt_early"),
        )
        .await
        .expect_err("a target nobody claimed must not acquire a handle");

    assert_eq!(
        world
            .bridge
            // The words this attempt would send, off the plan it read — `CLAIM_TARGET` compares
            // them, so a claim that handed over anything else would be refused as stale.
            .claim_target(team, post, target, plan.sending_text(&plan.targets[0]))
            .await
            .expect("claim"),
        TargetClaim::Claimed
    );
    world
        .bridge
        .record_handle(
            team,
            post,
            target,
            &looptake_providers::PublishHandle::new("tt_1"),
        )
        .await
        .expect("a claimed target takes its handle");

    world
        .bridge
        .settle_target(
            team,
            post,
            target,
            &looptake_worker::ports::PublishOutcome::failed("the platform said no".to_owned()),
        )
        .await
        .expect("settle");
    world
        .bridge
        .record_handle(
            team,
            post,
            target,
            &looptake_providers::PublishHandle::new("tt_2"),
        )
        .await
        .expect_err("a settled target must not acquire a handle");

    assert_eq!(
        world
            .bridge
            .publish_plan(team, post)
            .await
            .expect("a plan")
            .targets[0]
            .platform_post_id
            .as_deref(),
        Some("tt_1"),
        "the settled row's handle was overwritten"
    );
}

/// Queue another `post.publish` for `post`, the way the render hand-off does.
async fn requeue_publish(world: &World, team: looptake_core::TeamId, post: looptake_core::PostId) {
    world
        .context
        .queue
        .enqueue(
            Some(team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(world.context.uuid()),
                workspace_id: None,
                kind: "post.publish".to_owned(),
                payload: serde_json::json!({ "postId": post }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: Some(format!("post.publish:{post}")),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the queue must accept this job: {error}"));
}
