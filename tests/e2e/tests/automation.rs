//! An automation, from a draft to a cancelled run: the headline feature end to end.
//!
//! Create leaves it in `draft`, generate lands it in `review`, launch schedules it; every
//! transition is a compare-and-set on the current status. `automation.launch` is queued by
//! `apps/api` and consumed by `apps/worker`, so the UTC instants of the scheduled posts prove both
//! halves. Cancelling lives here because it needs a run that was going to publish.

use looptake_e2e::{World, all_settled};
use looptake_worker::ports::PostStore as _;

/// The captions a model returns for a batch. Raw JSON, because that is the wire shape.
fn batch(count: usize) -> serde_json::Value {
    const HOOKS: [&str; 3] = [
        "One stockout costs more than a year of forecasting",
        "Nobody tells you why the reorder lands late",
        "Stop counting stock on a Sunday",
    ];
    let items: Vec<serde_json::Value> = (0..count)
        .map(|slot| {
            serde_json::json!({
                "slot": slot,
                "hook": HOOKS[slot % HOOKS.len()],
                "lines": [
                    { "label": "The cost", "text": "One stockout costs more than the fix." },
                    { "label": "The fix", "text": "Three numbers, one reorder point." },
                    { "label": "The result", "text": "The shelf is full when they arrive." }
                ],
                "postCaption": "The maths nobody runs before they run out. Northwind runs it daily.",
                "hashtags": ["retail", "#inventory"],
                "why": "It names a cost the owner has already paid and withholds the number."
            })
        })
        .collect();
    serde_json::json!({ "items": items })
}

/// The brand draft, so the workspace has a context to generate from.
fn brand_draft() -> serde_json::Value {
    serde_json::json!({
        "identity": "Inventory forecasting for independent retailers",
        "audience": "Owner-operators running one to five shops",
        "tone": "Direct, numerate, no jargon",
        "valueProps": [{
            "text": "Reorders before the shelf empties",
            "source": "Northwind reorders before the shelf empties, so you stop losing the sale you already won."
        }],
        "contentAngles": [{
            "title": "The cost of one stockout",
            "premise": "One stockout costs more than a year of forecasting",
            "proof": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
                "proofSource": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
            "audiencePain": "Shelves empty before the reorder lands"
        }],
        "keywords": ["inventory forecasting"],
        "competitors": ["Inventory Planner"],
        "palette": { "bg": "#0a0a0c", "fg": "#f4f1ea", "accent": "#0b3d2e" }
    })
}

/// Three days of one post a day at 09:00 UTC, starting the day after the world's `now`. Three, so
/// the instants visibly march.
const DAYS: u32 = 3;

struct Run {
    key: String,
    /// The team the run belongs to, for the scenarios that read the worker's ports directly.
    team: looptake_core::TeamId,
    automation: String,
    first_day: chrono::NaiveDate,
}

/// Sign up, analyse, connect two accounts, and create a three-day automation in `draft`.
async fn draft_run(world: &World, days: u32) -> Run {
    world
        .chat
        .push_json(looptake_core::ChatTask::BrandExtraction, brand_draft());

    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &[
                "automations:read",
                "automations:write",
                "posts:read",
                "workspaces:read",
                "generations:read",
            ],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let analyzed = world.run_kind(looptake_worker::JobKind::Brand, 4).await;
    assert_eq!(
        all_settled(&analyzed),
        Ok(()),
        "the automation has nothing to generate from without a brand context"
    );

    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    let youtube = world.connect_account(workspace, "youtube", "Northwind");

    let first_day = world.now().date_naive() + chrono::Days::new(1);
    let created = world
        .post(
            &key,
            "/api/v1/automations",
            serde_json::json!({
                "name": "September daily",
                "cadence": {
                    "postsPerDay": 1,
                    "days": days,
                    "startDate": first_day.to_string(),
                    "times": ["09:00"],
                    "timezone": "UTC",
                },
                "selectedAccounts": { "vicevox": [tiktok, youtube] },
                "settings": { "format": "walloftext" },
                // Stated once on the automation and copied onto every slot.
                "declarations": { "madeForKids": false },
            }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    assert_eq!(created.data()["status"], serde_json::json!("draft"));

    Run {
        automation: created.id(),
        key,
        team: account.team,
        first_day,
    }
}

#[tokio::test]
async fn a_launched_automation_schedules_one_post_per_cadence_slot() {
    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    // And the brand-safety review of that batch. The gate runs once per batch, and a fake with
    // nothing queued for it fails the generation.
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );

    // ── generate ──────────────────────────────────────────────────────────
    let generating = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(generating.status, 202, "{}", generating.body());
    assert_eq!(generating.data()["slots"], serde_json::json!(DAYS));

    let generated = world
        .run_kind(looptake_worker::JobKind::Automation, 4)
        .await;
    assert_eq!(generated.len(), 1);
    assert_eq!(all_settled(&generated), Ok(()));

    let reviewing = world
        .get(&run.key, &format!("/api/v1/automations/{}", run.automation))
        .await;
    assert_eq!(
        reviewing.data()["status"],
        serde_json::json!("review"),
        "the customer reviews before anything publishes: {}",
        reviewing.body()
    );

    // ── launch ────────────────────────────────────────────────────────────
    let launched = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(launched.status, 200, "{}", launched.body());
    assert_eq!(launched.data()["status"], serde_json::json!("launched"));

    let scheduled = world.run_kind(looptake_worker::JobKind::Launch, 4).await;
    assert_eq!(
        scheduled.len(),
        1,
        "launch must queue exactly one scheduling job"
    );
    assert_eq!(all_settled(&scheduled), Ok(()));

    // ── the calendar ──────────────────────────────────────────────────────
    let posts = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await;
    let rows = posts.data().as_array().cloned().unwrap_or_default();
    assert_eq!(
        rows.len(),
        DAYS as usize,
        "one post per cadence slot: {}",
        posts.body()
    );

    let expected: Vec<String> = (0..DAYS)
        .map(|day| {
            let date = run.first_day + chrono::Days::new(u64::from(day));
            format!("{date}T09:00:00Z")
        })
        .collect();
    let actual: Vec<String> = rows
        .iter()
        .map(|row| row["scheduledTime"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        actual, expected,
        "the posts must land on the exact UTC instants the cadence names"
    );
    assert!(
        rows.iter()
            .all(|row| row["status"] == serde_json::json!("scheduled")),
        "{posts:?}"
    );

    // Each one fans out to both connected accounts, and each queued its own render.
    let listing = world
        .get(
            &run.key,
            &format!("/api/v1/posts?automationId={}", run.automation),
        )
        .await;
    for row in listing.data().as_array().cloned().unwrap_or_default() {
        assert_eq!(
            row["targets"].as_array().map(Vec::len),
            Some(2),
            "a post that reaches one of two selected accounts is half a launch: {row}"
        );
    }
    assert_eq!(
        world
            .bridge
            .queued()
            .iter()
            .filter(|job| job.kind == "content.render")
            .count(),
        DAYS as usize,
        "every scheduled post needs a render behind it"
    );
}

/// Hold a launched run, watch its publisher refuse, and give the calendar back a hold later.
///
/// `POST /automations/{id}/pause` writes `automations.status`; a `post.publish` job queued earlier
/// must see it. A refused publisher completes and drops its dedupe key, while one waiting for a
/// future slot keeps it, so the resume must queue the first kind and move the second. Backwards,
/// `on conflict do nothing` would publish the held month at the paused instants.
#[tokio::test]
async fn holding_a_run_stops_its_publisher_and_resuming_moves_the_whole_calendar() {
    /// Long enough that the shift is unmistakable in an instant, and not a round number of days, so
    /// an implementation that rounded the hold to whole days would show it here.
    const HOLD: chrono::TimeDelta = chrono::TimeDelta::hours(3 * 24 + 1);

    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );

    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::Automation, 4)
                .await
        ),
        Ok(())
    );
    let launched = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(launched.status, 200, "{}", launched.body());
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Launch, 4).await),
        Ok(())
    );

    // One render: a render rasterises every frame of a real deck and is the most expensive thing in
    // this suite. One post with a video gives the hold a publisher to refuse.
    assert_eq!(
        all_settled(&{
            render_first_slot_first(&world, &run).await;
            world.run_kind(looptake_worker::JobKind::Render, 1).await
        }),
        Ok(())
    );
    let publishers = |world: &World| -> Vec<looptake_db::jobs::Job> {
        world
            .bridge
            .queued()
            .into_iter()
            .filter(|job| job.kind == "post.publish" && job.status.holds_dedupe_key())
            .collect()
    };
    assert_eq!(
        publishers(&world).len(),
        1,
        "the render must have queued the publisher this hold is about to refuse"
    );
    let held_post = publishers(&world)[0].payload["postId"]
        .as_str()
        .and_then(|raw| raw.parse::<looptake_core::PostId>().ok())
        .expect("a post id on the publish payload");

    let before: Vec<String> = slot_times(&world, &run).await;

    // ── hold ──────────────────────────────────────────────────────────────
    let held = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/pause", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(held.status, 200, "{}", held.body());
    assert_eq!(held.data()["status"], serde_json::json!("paused"));
    assert_eq!(held.data()["heldPosts"], serde_json::json!(DAYS));
    // Nothing was cancelled and nothing moved on the way in: the queued publisher is exactly where
    // it was, still pointing at the slot the customer is holding.
    assert_eq!(slot_times(&world, &run).await, before);
    assert_eq!(publishers(&world).len(), 1);

    // ── the slot arrives while the run is held ────────────────────────────
    world.advance(chrono::TimeDelta::hours(25));
    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(refused.len(), 1, "the publisher must have been claimable");
    assert_eq!(all_settled(&refused), Ok(()));
    assert!(
        matches!(
            &refused[0].outcome,
            looptake_worker::JobOutcome::Skipped { reason } if reason.contains("paused")
        ),
        "the refusal has to say why, on the row an operator reads: {:?}",
        refused[0]
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a held run reached a platform"
    );
    assert!(
        publishers(&world).is_empty(),
        "the refusal must complete the job and give the dedupe key back, or the resume cannot \
         queue this post a publisher at its new instant"
    );
    // Held, not cancelled: the row is where it was, on the slot it holds.
    let listing = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await;
    assert!(
        listing
            .data()
            .as_array()
            .into_iter()
            .flatten()
            .all(|row| row["status"] == serde_json::json!("scheduled")),
        "{}",
        listing.body()
    );

    // ── give it back ──────────────────────────────────────────────────────
    world.advance(HOLD - chrono::TimeDelta::hours(25));
    let back = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/resume", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(back.status, 200, "{}", back.body());
    assert_eq!(back.data()["status"], serde_json::json!("launched"));
    assert_eq!(back.data()["resumedPosts"], serde_json::json!(DAYS));
    assert_eq!(
        back.data()["heldForSeconds"],
        serde_json::json!(HOLD.num_seconds()),
        "the shift is the hold, to the second"
    );

    // Every slot moved by the same amount, which is what keeps the cadence a cadence.
    let after = slot_times(&world, &run).await;
    let expected: Vec<String> = before
        .iter()
        .map(|raw| {
            let at: chrono::DateTime<chrono::Utc> = raw.parse().expect("an instant");
            format!("{}", (at + HOLD).format("%Y-%m-%dT%H:%M:%SZ"))
        })
        .collect();
    assert_eq!(
        after, expected,
        "a resumed calendar has to keep its spacing, not restart at the resume"
    );

    // ── exactly one publisher, at the instant the row now holds ───────────
    //
    // The post whose publisher was refused holds no key, so the resume queues one. The two whose
    // renders have not run must not be queued: their renders own that.
    let live = publishers(&world);
    assert_eq!(
        live.len(),
        1,
        "one publisher for the one post that has a video: {live:?}"
    );
    assert_eq!(
        live[0].payload["postId"],
        serde_json::json!(held_post.to_string())
    );
    let due_at = world
        .get(&run.key, &format!("/api/v1/posts/{held_post}"))
        .await;
    assert_eq!(
        live[0].run_at.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        due_at.data()["scheduledTime"].as_str().unwrap_or_default(),
        "the queue and the row disagree about when this post goes out"
    );

    // ── and it publishes, at the new time ─────────────────────────────────
    world.advance(chrono::TimeDelta::hours(25));
    let sent = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&sent), Ok(()));
    assert_eq!(
        world.publisher.publish_count(),
        2,
        "a resumed post has to actually go out, once per account: {sent:?}"
    );
}

/// A hold pressed after a publish job has read its plan, which is the hold a customer means.
///
/// The plan does not show the pause, so the guard is `looptake_db::posts::CLAIM_TARGET`'s
/// automation-hold clause, which the bridge mirrors. The window is the vault open and the media
/// resolution, seconds to minutes of network.
#[tokio::test]
async fn a_hold_pressed_after_the_plan_was_read_still_stops_the_send() {
    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );
    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::Automation, 4)
                .await
        ),
        Ok(())
    );
    let launched = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(launched.status, 200, "{}", launched.body());
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Launch, 4).await),
        Ok(())
    );
    // One render: a render rasterises every frame of a real deck and is the most expensive thing
    // in this suite. One post with a video is all a claim needs.
    assert_eq!(
        all_settled(&{
            render_first_slot_first(&world, &run).await;
            world.run_kind(looptake_worker::JobKind::Render, 1).await
        }),
        Ok(())
    );
    let queued = world
        .bridge
        .queued()
        .into_iter()
        .find(|job| job.kind == "post.publish" && job.status.holds_dedupe_key())
        .expect("the render must have queued a publisher");
    let post: looptake_core::PostId = queued.payload["postId"]
        .as_str()
        .and_then(|raw| raw.parse().ok())
        .expect("a post id on the publish payload");

    world.advance(chrono::TimeDelta::hours(25));

    // The plan a running job holds across the vault open and the media resolution. Read **before**
    // the pause, which is the whole point: `refuse_paused` can only ever see this copy.
    let plan = world
        .bridge
        .publish_plan(run.team, post)
        .await
        .expect("the publish plan");
    assert_eq!(
        plan.hold(),
        None,
        "the plan this attempt holds must be one that may publish, or the scenario proves nothing"
    );

    let held = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/pause", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(held.status, 200, "{}", held.body());

    let claim = world
        .bridge
        .claim_target(
            run.team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim");
    assert_eq!(
        claim,
        looptake_worker::ports::TargetClaim::Held {
            reason: looptake_worker::ports::HoldReason::AutomationPaused
        },
        "a held run's target was claimed, and the next line in that job is the platform call"
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a held run reached a platform"
    );

    // And the sentence an operator reads is the pause's own, not the cancel-or-move one.
    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&refused), Ok(()));
    assert!(
        refused.iter().any(|report| matches!(
            &report.outcome,
            looptake_worker::JobOutcome::Skipped { reason }
                if reason == looptake_worker::ports::HoldReason::AutomationPaused.message()
        )),
        "the refusal has to name the hold: {refused:?}"
    );
    assert_eq!(world.publisher.publish_count(), 0);
}

/// Put the render for the earliest slot first, so "one render" is always the first day's post.
async fn render_first_slot_first(world: &World, run: &Run) {
    let rows = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await
        .data()
        .as_array()
        .cloned()
        .unwrap_or_default();
    let Some(first) = rows
        .iter()
        .min_by_key(|row| row["scheduledTime"].as_str().unwrap_or_default().to_owned())
    else {
        return;
    };
    if let Some(job) = world.bridge.queued().into_iter().find(|job| {
        job.kind == looptake_worker::JobKind::Render.as_str()
            && job.status == looptake_db::JobStatus::Pending
            && job.payload["postId"] == first["id"]
    }) {
        world.bridge.prioritise(job.id);
    }
}

/// The instants an automation's posts currently hold, in listing order.
async fn slot_times(world: &World, run: &Run) -> Vec<String> {
    world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await
        .data()
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|row| row["scheduledTime"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn cancelling_a_launched_run_stops_everything_that_had_not_published() {
    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    // And the brand-safety review of that batch. The gate runs once per batch, and a fake with
    // nothing queued for it fails the generation.
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );

    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::Automation, 4)
                .await
        ),
        Ok(())
    );
    let launched = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(launched.status, 200, "{}", launched.body());
    let scheduled = world.run_kind(looptake_worker::JobKind::Launch, 4).await;
    assert_eq!(all_settled(&scheduled), Ok(()));
    assert_eq!(
        world
            .get(
                &run.key,
                &format!("/api/v1/automations/{}/posts", run.automation)
            )
            .await
            .data()
            .as_array()
            .map(Vec::len),
        Some(DAYS as usize),
        "the launch has to have scheduled something for the cancellation to stop"
    );

    // Render one of them, so at least one post has a video and a publish job waiting for its hour:
    // a cancellation then has something to stop. One, because renders are the most expensive
    // thing in this suite.
    assert_eq!(
        all_settled(&{
            render_first_slot_first(&world, &run).await;
            world.run_kind(looptake_worker::JobKind::Render, 1).await
        }),
        Ok(())
    );
    assert_eq!(
        world
            .bridge
            .queued()
            .iter()
            .filter(|job| job.kind == "post.publish")
            .count(),
        1,
        "the render must have queued the publish this test is about to stop"
    );

    // ── cancel ────────────────────────────────────────────────────────────
    let cancelled = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/cancel", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body());
    assert_eq!(cancelled.data()["status"], serde_json::json!("cancelled"));
    assert_eq!(
        cancelled.data()["cancelledPosts"],
        serde_json::json!(DAYS),
        "every unpublished post has to stop"
    );
    assert_eq!(
        cancelled.data()["keptPosts"],
        serde_json::json!(0),
        "nothing had published yet"
    );

    // ── and nothing further publishes ─────────────────────────────────────
    //
    // The publish jobs stay on the queue: cancelling does not edit the queue from a handler, where
    // two writers would race. The guard is on the row, and this proves it.
    world.advance(chrono::TimeDelta::days(i64::from(DAYS) + 1));
    let reports = world.run_kind(looptake_worker::JobKind::Publish, 8).await;

    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a cancelled automation published anyway: {reports:?}"
    );

    let posts = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await;
    for row in posts.data().as_array().cloned().unwrap_or_default() {
        assert_eq!(
            row["status"],
            serde_json::json!("cancelled"),
            "a post survived the cancellation: {row}"
        );
    }
}

#[tokio::test]
async fn a_run_whose_last_day_has_passed_stops_saying_it_is_running() {
    // `launched -> completed`, found by `looptake_db::automations::finished`. Asserted here
    // because launching through the API is what queues the sweep that later completes the run, so
    // a finished campaign stops reporting work in progress.
    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );

    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::Automation, 4)
                .await
        ),
        Ok(())
    );
    let launched = world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(launched.status, 200, "{}", launched.body());
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Launch, 4).await),
        Ok(())
    );

    // The first sweep is queued for the next slot on its daily grid, so this advance makes it
    // claimable. It finds nothing: a run still posting must not be completed.
    world.advance(chrono::TimeDelta::days(1) + chrono::TimeDelta::hours(1));
    let early = world
        .run_kind(looptake_worker::JobKind::AutomationSweep, 4)
        .await;
    assert_eq!(
        early.len(),
        1,
        "launching a run left nothing to complete it: {early:?}"
    );
    assert_eq!(all_settled(&early), Ok(()));
    assert_eq!(
        world
            .get(&run.key, &format!("/api/v1/automations/{}", run.automation))
            .await
            .data()["status"],
        serde_json::json!("launched"),
        "a run with days left was called finished"
    );

    // Past the last day, and past the twelve hours the sweep waits for that day to end in every
    // inhabited offset. The successor the first run queued is due by then.
    world.advance(chrono::TimeDelta::days(i64::from(DAYS) + 2));
    let swept = world
        .run_kind(looptake_worker::JobKind::AutomationSweep, 4)
        .await;
    assert!(
        !swept.is_empty(),
        "the sweep queued no successor, so the chain ended on generation one"
    );
    assert_eq!(all_settled(&swept), Ok(()));

    let finished = world
        .get(&run.key, &format!("/api/v1/automations/{}", run.automation))
        .await;
    assert_eq!(
        finished.data()["status"],
        serde_json::json!("completed"),
        "a run whose last day has passed still says it is running: {}",
        finished.body()
    );
    // Completed without touching its calendar: `completed` means the cadence ran out. Only
    // `POST /automations/{id}/cancel` cancels posts.
    let posts = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await;
    let rows = posts.data().as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), DAYS as usize, "{}", posts.body());
    assert!(
        rows.iter()
            .all(|row| row["status"] != serde_json::json!("cancelled")),
        "completing a run cancelled the posts it had already scheduled: {}",
        posts.body()
    );
}

#[tokio::test]
async fn launching_twice_does_not_schedule_the_month_twice() {
    // A retried launch after a timeout is the ordinary case. `Idempotency-Key` covers the HTTP
    // half; this covers the job half, where a reclaimed launch must find its work already done.
    let world = World::new();
    let run = draft_run(&world, DAYS).await;
    world
        .chat
        .push_json(looptake_core::ChatTask::CaptionBatch, batch(DAYS as usize));
    // And the brand-safety review of that batch. The gate runs once per batch, and a fake with
    // nothing queued for it fails the generation.
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );

    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/generate", run.automation),
            serde_json::json!({}),
        )
        .await;
    world
        .run_kind(looptake_worker::JobKind::Automation, 4)
        .await;
    world
        .post(
            &run.key,
            &format!("/api/v1/automations/{}/launch", run.automation),
            serde_json::json!({}),
        )
        .await;

    let job = world
        .bridge
        .queued()
        .into_iter()
        .find(|job| job.kind == "automation.launch")
        .expect("launch queued its job");

    let first = looptake_worker::jobs::launch::run(&world.context, &job)
        .await
        .expect("the first launch");
    let second = looptake_worker::jobs::launch::run(&world.context, &job)
        .await
        .expect("the reclaimed launch");

    assert_eq!(first["scheduled"], serde_json::json!(DAYS));
    assert_eq!(
        second["scheduled"],
        serde_json::json!(0),
        "the second run scheduled a second month"
    );

    let posts = world
        .get(
            &run.key,
            &format!("/api/v1/automations/{}/posts", run.automation),
        )
        .await;
    assert_eq!(posts.data().as_array().map(Vec::len), Some(DAYS as usize));
}
