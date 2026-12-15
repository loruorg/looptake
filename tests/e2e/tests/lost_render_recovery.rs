//! A Studio render whose job the queue buried by itself, recovered with its usage released.
//!
//! `0019_job_queue.sql` buries an expired lease with no attempts left inside a SQL function, so
//! `Worker::settle` never runs, no refund is queued, and the API reports `rendering` for ever. This
//! buries the job that way, checks the customer is stuck, then runs the sweep that restores the
//! render. The bridge's `reclaim_expired` matches the SQL so this state is reachable.

use std::time::Duration;

use looptake_e2e::{World, content_id};
use looptake_worker::{JobKind, JobQueue as _};

/// A studio render: seconds of the default video model, as the meter counts it in credits.
fn studio_cost() -> i64 {
    looptake_core::charge_micros(looptake_core::UsageKind::StudioRender.cost(1))
}

/// `DEFAULT_MAX_ATTEMPTS`. A job is buried by the reclaimer on the expiry *after* its last attempt.
const ATTEMPTS: usize = 5;

#[tokio::test]
async fn a_studio_render_the_queue_buried_by_itself_is_swept_back_onto_the_queue() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &["content:write"]).await;
    world.seed_provider_outputs();

    let started = world
        .post(
            &key,
            "/api/v1/content/talking-head",
            serde_json::json!({ "script": "Three numbers decide your reorder point.", "duration": 12 }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    let content = content_id(&started);
    let spent_before = world.used(account.team);
    assert_eq!(
        spent_before,
        studio_cost(),
        "the render is held before it runs"
    );

    let queued: Vec<_> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Studio.as_str())
        .collect();
    assert_eq!(queued.len(), 1, "{queued:?}");

    // ── lose it, the way the queue loses one ──────────────────────────────
    // Claim, die, let the lease expire, reclaim, five times; the fifth reclaim buries the job with
    // no consumer involved. Filtered to this kind, since sign-up queues other jobs too.
    let only_studio = [JobKind::Studio.as_str().to_owned()];
    for _ in 0..ATTEMPTS {
        let claimed = world
            .bridge
            .claim(
                "worker-that-dies",
                Duration::from_mins(1),
                Some(&only_studio),
            )
            .await
            .expect("the queue answers");
        assert!(
            claimed.is_some(),
            "the studio job should still be claimable"
        );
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
            .claim("any-worker", Duration::from_mins(1), Some(&only_studio))
            .await
            .expect("the queue answers")
            .is_none(),
        "the job was not buried, so this test is not about the state it claims to be about"
    );

    // ── the customer, stuck ───────────────────────────────────────────────
    let stuck = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(stuck.status, 200, "{}", stuck.body());
    assert_eq!(
        stuck.data()["renderStatus"],
        serde_json::json!("pending"),
        "the row should still be unfinished; there is nothing left to finish it"
    );
    assert_eq!(
        world.used(account.team),
        spent_before,
        "no release was queued: the month is held and the video does not exist"
    );

    // ── the sweep ─────────────────────────────────────────────────────────
    // Queued by hand with `reschedule: false`; in a deployment `studio::run` bootstraps it on the
    // first attempt.
    world
        .bridge
        .enqueue(
            Some(account.team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(0x5eed)),
                workspace_id: Some(world.default_workspace(&account.session).await),
                kind: JobKind::Reconcile.as_str().to_owned(),
                payload: serde_json::json!({ "reschedule": false }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .expect("the sweep is queued");

    let sweeps = world.run_kind(JobKind::Reconcile, 2).await;
    assert_eq!(sweeps.len(), 1, "{sweeps:?}");
    assert!(
        matches!(sweeps[0].outcome, looptake_worker::JobOutcome::Succeeded),
        "{sweeps:?}"
    );

    // ── the two crates agree about the job they both build ────────────────
    // `apps/worker` cannot depend on `apps/api`, so the sweep builds the studio payload by hand.
    // This fails if `apps/api::jobs::studio_render` and `reconcile.rs::sweep_renders` diverge.
    let recovered = world
        .bridge
        .queued()
        .into_iter()
        .find(|job| job.kind == JobKind::Studio.as_str() && job.status.holds_dedupe_key())
        .expect("the sweep put the render back on the queue");

    let studio_row_id = recovered.payload["studioRenderId"]
        .as_str()
        .and_then(|value| value.parse::<uuid::Uuid>().ok())
        .expect("the recovered job names the studio row");
    let expected = looptake_api::jobs::studio_render(
        recovered.id,
        recovered.workspace_id.expect("a workspace"),
        content,
        studio_row_id,
    );
    assert_eq!(
        recovered.payload, expected.payload,
        "the sweep's studio payload has drifted from the one `apps/api` builds"
    );
    assert_eq!(
        recovered.dedupe_key, expected.dedupe_key,
        "two spellings of this key are two live studio jobs for one row, which is two charges at \
         the provider against one debit in our ledger"
    );

    // ── and the customer gets what they paid for ──────────────────────────
    let studio = world.run_kind(JobKind::Studio, 4).await;
    assert_eq!(studio.len(), 1, "{studio:?}");
    assert!(
        matches!(studio[0].outcome, looptake_worker::JobOutcome::Succeeded),
        "{studio:?}"
    );

    let download = world
        .get(&key, &format!("/api/v1/content/{content}/download"))
        .await;
    assert_eq!(
        download.status,
        200,
        "the render was recovered and the file still cannot be handed over: {}",
        download.body()
    );
}

#[tokio::test]
async fn the_sweep_does_not_race_a_render_that_is_merely_slow() {
    // A live studio job holds `studio.render:<content>`, so the sweep queues nothing. Otherwise a
    // second worker would submit a second provider job against one debit.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &["content:write"]).await;
    world.seed_provider_outputs();

    let started = world
        .post(
            &key,
            "/api/v1/content/talking-head",
            serde_json::json!({ "script": "Still rendering, thank you.", "duration": 12 }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());

    world
        .bridge
        .enqueue(
            Some(account.team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(0x5eef)),
                workspace_id: Some(world.default_workspace(&account.session).await),
                kind: JobKind::Reconcile.as_str().to_owned(),
                payload: serde_json::json!({ "reschedule": false }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .expect("the sweep is queued");
    world.run_kind(JobKind::Reconcile, 2).await;

    let live: Vec<_> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Studio.as_str() && job.status.holds_dedupe_key())
        .collect();
    assert_eq!(
        live.len(),
        1,
        "the sweep queued a second studio job for a row that already had one: {live:?}"
    );
}
