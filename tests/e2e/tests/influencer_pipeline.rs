//! An AI presenter, from `POST /influencers` to a talking-head video the customer can read back.
//!
//! The API produces `influencer.preview` and `influencer.video`; the worker consumes them. The
//! assertions read what the customer sees through the API after the worker runs, since a missing
//! consumer would only show as a silent refund.

use looptake_core::UsageKind;
use looptake_e2e::{World, all_settled};

/// Creating an influencer uses a preview on the avatar model, as the meter counts it in credits.
fn preview_cost() -> i64 {
    looptake_core::charge_micros(UsageKind::InfluencerPreview.cost(1))
}

/// A talking head uses the avatar model's price per second.
fn per_second() -> i64 {
    UsageKind::InfluencerVideoPerSecond.cost(1)
}

async fn presenter(world: &World, key: &str) -> String {
    let created = world
        .post(
            key,
            "/api/v1/influencers",
            serde_json::json!({
                "name": "Mara",
                "imageUrl": "https://cdn.looptake.test/mara.jpg",
                "description": "Shop owner turned operations nerd.",
                "gender": "female",
                "age": 34,
                // An invented character, so no consent release is needed (consent is tested in
                // `apps/api/src/routes/v1/consent.rs`). Unstated would be treated as a real person.
                "subject": "synthetic"
            }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    created.id()
}

#[tokio::test]
async fn creating_a_presenter_renders_the_preview_the_customer_paid_for() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["influencers:write", "influencers:read", "usage:read"],
        )
        .await;

    let id = presenter(&world, &key).await;
    assert_eq!(
        world.used(account.team),
        preview_cost(),
        "the reservation is taken before the work, so a 402 leaves nothing behind"
    );

    // Before the worker runs, the customer is told the truth: it is queued.
    let queued = world.get(&key, &format!("/api/v1/influencers/{id}")).await;
    assert_eq!(queued.data()["status"], serde_json::json!("queued"));

    let reports = world
        .run_kind(looptake_worker::JobKind::InfluencerPreview, 4)
        .await;
    assert_eq!(reports.len(), 1, "exactly one preview job: {reports:?}");
    assert_eq!(all_settled(&reports), Ok(()), "{reports:?}");

    let ready = world.get(&key, &format!("/api/v1/influencers/{id}")).await;
    assert_eq!(ready.status, 200, "{}", ready.body());
    assert_eq!(ready.data()["status"], serde_json::json!("ready"));
    assert!(
        ready.data()["previewVideoUrl"]
            .as_str()
            .is_some_and(|url| !url.is_empty()),
        "the preview the customer was charged for has to exist: {}",
        ready.body()
    );
    // `POST /influencers` writes no voice (the catalogue is the provider's), so the worker picks
    // one and later videos use it.
    assert!(
        ready.data()["voiceId"]
            .as_str()
            .is_some_and(|voice| !voice.is_empty()),
        "the preview is where a character acquires its voice: {}",
        ready.body()
    );

    // The work happened, so the usage bought something and stays counted.
    assert_eq!(world.used(account.team), preview_cost());
    assert!(
        world.dead_letters().is_empty(),
        "{:?}",
        world.dead_letters()
    );
}

#[tokio::test]
async fn a_talking_head_renders_and_is_billed_for_the_delivered_seconds() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["influencers:write", "influencers:read", "usage:read"],
        )
        .await;

    let id = presenter(&world, &key).await;
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::InfluencerPreview, 4)
                .await
        ),
        Ok(())
    );

    let started = world
        .post(
            &key,
            &format!("/api/v1/influencers/{id}/videos"),
            serde_json::json!({
                "script": "A stockout does not cost you one sale. It costs the customer.",
                "duration": 12
            }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    let video = started.id();
    assert_eq!(
        world.used(account.team),
        preview_cost() + looptake_core::charge_micros(per_second() * 12),
        "the twelve requested seconds are held before the render"
    );

    let reports = world
        .run_kind(looptake_worker::JobKind::InfluencerVideo, 4)
        .await;
    assert_eq!(reports.len(), 1, "exactly one video job: {reports:?}");
    assert_eq!(all_settled(&reports), Ok(()), "{reports:?}");

    let done = world.get(&key, &format!("/api/v1/videos/{video}")).await;
    assert_eq!(done.status, 200, "{}", done.body());
    assert_eq!(done.data()["status"], serde_json::json!("ready"));
    assert!(
        done.data()["videoUrl"]
            .as_str()
            .is_some_and(|url| !url.is_empty()),
        "{}",
        done.body()
    );

    let delivered = done.data()["durationS"].as_i64().unwrap_or_default();
    assert!(delivered > 0, "{}", done.body());
    assert_eq!(
        world.used(account.team),
        preview_cost() + looptake_core::charge_micros(per_second() * 12),
        "the ledger holds the reservation; the row records what was delivered"
    );
    assert!(
        world.dead_letters().is_empty(),
        "{:?}",
        world.dead_letters()
    );
}

#[tokio::test]
async fn a_refused_preview_releases_its_usage_and_stamps_the_row() {
    // The release names the influencer (`UsageSubject::Influencer`), so
    // `influencers::mark_preview_refunded` stamps the row.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["influencers:write", "influencers:read", "usage:read"],
        )
        .await;

    world
        .video
        .push_submit_error(looptake_providers::ProviderError::ContentRefused {
            provider: "video",
            reason: "the reference image was rejected".to_owned(),
        });

    let id = presenter(&world, &key).await;
    assert_eq!(world.used(account.team), preview_cost());

    let reports = world
        .run_kind(looptake_worker::JobKind::InfluencerPreview, 4)
        .await;
    assert_eq!(reports.len(), 1);
    assert!(
        matches!(
            reports[0].outcome,
            looptake_worker::JobOutcome::Buried { released: true }
        ),
        "a provider refusal must be buried immediately and released: {reports:?}"
    );

    let refunds = world.run_kind(looptake_worker::JobKind::Release, 4).await;
    assert_eq!(
        refunds.len(),
        1,
        "the runtime must queue exactly one release"
    );
    assert_eq!(all_settled(&refunds), Ok(()), "{refunds:?}");

    assert_eq!(
        world.used(account.team),
        0,
        "the meter has to come back to where it started"
    );

    // And the row says so — which is the half that was silently missing.
    let failed = world.get(&key, &format!("/api/v1/influencers/{id}")).await;
    assert_eq!(failed.data()["status"], serde_json::json!("failed"));
}

#[tokio::test]
async fn a_reclaimed_video_job_does_not_pay_the_provider_twice() {
    // Billed per second: the provider job id on the row makes a retry poll instead of re-submitting.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["influencers:write", "influencers:read"])
        .await;

    let id = presenter(&world, &key).await;
    world
        .run_kind(looptake_worker::JobKind::InfluencerPreview, 4)
        .await;
    let submitted_after_preview = world.video.job_count();

    world
        .post(
            &key,
            &format!("/api/v1/influencers/{id}/videos"),
            serde_json::json!({ "script": "One read, one charge.", "duration": 10 }),
        )
        .await;

    let job = world
        .bridge
        .queued()
        .into_iter()
        .find(|job| job.kind == "influencer.video")
        .expect("the API queued the render");

    looptake_worker::jobs::influencer::run_video(&world.context, &job)
        .await
        .expect("the first attempt renders");
    let after_first = world.video.job_count();
    assert_eq!(after_first, submitted_after_preview + 1);

    // The reclaim. The row is `ready`, so this is skipped outright — and the submission count is
    // the proof that nothing was sent twice on the way there.
    let second = looptake_worker::jobs::influencer::run_video(&world.context, &job)
        .await
        .expect_err("the render already finished");
    assert!(second.completes_job(), "{second:?}");
    assert_eq!(
        world.video.job_count(),
        after_first,
        "a second render was submitted to the provider"
    );
}
