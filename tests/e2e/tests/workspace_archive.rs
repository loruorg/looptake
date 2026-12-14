//! Archiving a brand and restoring it, through the real router and the real worker.
//!
//! Checks the seam (the column the API writes is the one `Bridge::publish_plan` reads) and the
//! restore: a withheld publish completed as `skipped`, so restore must re-queue missed slots for
//! the product's "restoring makes it publishable again" to be true. Counts come from
//! `FakePlatform`, which counts calls.

use looptake_e2e::{World, all_settled, post_id};

/// The scopes a customer's own key needs to run this whole scenario.
const SCOPES: [&str; 6] = [
    "posts:write",
    "posts:read",
    "content:write",
    "usage:read",
    "workspaces:read",
    "workspaces:write",
];

/// Sign up, connect TikTok, and schedule one post for 15:00 from media the caller already has.
///
/// Scheduled, not `asap`, because the case under test is a slot that passed while archived.
async fn one_scheduled_post(
    world: &World,
) -> (String, looptake_core::WorkspaceId, looptake_core::PostId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &SCOPES).await;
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
                "scheduledTime": "2026-08-12T15:00:00Z",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));
    (key, workspace, post_id(&created))
}

#[tokio::test]
async fn a_post_whose_brand_was_archived_reaches_no_platform_at_its_slot() {
    // The seam. The API wrote `archived_at`; the worker read it through `publish_plan` and stopped
    // before the platform client was constructed — and the post is exactly where it was.
    let world = World::new();
    let (key, workspace, post) = one_scheduled_post(&world).await;

    let archived = world
        .post(
            &key,
            &format!("/api/v1/workspaces/{workspace}/archive"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(archived.status, 200, "{}", archived.body());
    assert_eq!(
        archived.data()["withheldPosts"],
        serde_json::json!(1),
        "the count a human reads is the post this test is about: {}",
        archived.body()
    );

    world.advance(chrono::TimeDelta::hours(7));
    let publishes = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(publishes.len(), 1, "the slot's job still runs");
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a post from an archived brand reached TikTok"
    );

    // Withheld, not cancelled: the row keeps its status and its slot, which is the whole reason
    // `archive` writes one column.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("scheduled"));
    assert_eq!(
        read.data()["scheduledTime"],
        serde_json::json!("2026-08-12T15:00:00Z")
    );
}

#[tokio::test]
async fn restoring_publishes_the_slot_the_archive_made_the_queue_forget() {
    // The withheld publish job already completed and nothing else re-queues it
    // (`looptake_db::posts::due` is not wired), so restore must queue the missed slots itself.
    let world = World::new();
    let (key, workspace, post) = one_scheduled_post(&world).await;
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/workspaces/{workspace}/archive"),
                serde_json::json!({}),
            )
            .await
            .status,
        200
    );

    world.advance(chrono::TimeDelta::hours(7));
    world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(world.publisher.publish_count(), 0);

    let restored = world
        .post(
            &key,
            &format!("/api/v1/workspaces/{workspace}/restore"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(restored.status, 200, "{}", restored.body());
    assert!(restored.data()["archivedAt"].is_null());

    let after = world.run_kind(looptake_worker::JobKind::Publish, 3).await;
    assert_eq!(
        after.len(),
        1,
        "restoring queued no publisher, so the calendar it handed back is decoration: {after:?}"
    );
    assert_eq!(all_settled(&after), Ok(()));
    assert_eq!(
        world.publisher.publish_count(),
        1,
        "the withheld post never went out after the brand came back"
    );

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
}

#[tokio::test]
async fn a_slot_still_ahead_keeps_its_original_job_and_publishes_once() {
    // A post whose time has not come still has its job, so restore must not queue a second. The
    // in-memory queue lacks `0019`'s dedupe index, so a double would show here.
    let world = World::new();
    let (key, workspace, _post) = one_scheduled_post(&world).await;
    for call in ["archive", "restore"] {
        let reply = world
            .post(
                &key,
                &format!("/api/v1/workspaces/{workspace}/{call}"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(reply.status, 200, "{call}: {}", reply.body());
    }

    world.advance(chrono::TimeDelta::hours(7));
    let publishes = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(
        publishes.len(),
        1,
        "the restore queued a second publisher for a slot that had not arrived: {publishes:?}"
    );
    assert_eq!(world.publisher.publish_count(), 1);
}

#[tokio::test]
async fn an_archived_brand_takes_no_new_work_and_spends_nothing() {
    // Request-time refusals at the two endpoints that cost money: a Studio render and `POST /posts`
    // into an archived brand.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &SCOPES).await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/workspaces/{workspace}/archive"),
                serde_json::json!({}),
            )
            .await
            .status,
        200
    );
    // A live workspace beside it, so the archived one has to be *named* — with none, "this team has
    // no default" would refuse these calls for a different reason and the test would prove nothing.
    let replacement = world
        .post(
            &key,
            "/api/v1/workspaces",
            serde_json::json!({ "name": "Rebrand" }),
        )
        .await;
    assert_eq!(replacement.status, 201, "{}", replacement.body());
    let before = world.used(account.team);

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let post = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "Into an archived brand",
                "workspaceId": workspace,
            }),
        )
        .await;
    assert_eq!(post.status, 409, "{}", post.body());
    assert_eq!(post.error_type().as_deref(), Some("conflict"));

    let studio = world
        .post(
            &key,
            "/api/v1/content/talking-head",
            serde_json::json!({
                "script": "Three numbers decide your reorder point.",
                "duration": 12,
                "workspaceId": workspace,
            }),
        )
        .await;
    assert_eq!(studio.status, 409, "{}", studio.body());
    assert_eq!(
        world.used(account.team),
        before,
        "an archived brand used the customer's month"
    );
}

#[tokio::test]
async fn a_launch_the_archive_refused_can_be_launched_again_after_the_restore() {
    // A launch withheld while archived must be launchable again after restore, though the run is
    // already `launched`.
    let world = World::new();
    world.chat.push_json(
        looptake_core::ChatTask::BrandExtraction,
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
        }),
    );
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &[
                "automations:read",
                "automations:write",
                "posts:read",
                "workspaces:read",
                "workspaces:write",
            ],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Brand, 4).await),
        Ok(())
    );
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    let first_day = world.now().date_naive() + chrono::Days::new(1);
    let created = world
        .post(
            &key,
            "/api/v1/automations",
            serde_json::json!({
                "name": "September daily",
                "cadence": {
                    "postsPerDay": 1, "days": 3,
                    "startDate": first_day.to_string(),
                    "times": ["09:00"], "timezone": "UTC",
                },
                "selectedAccounts": { "vicevox": [tiktok] },
                "settings": { "format": "walloftext" },
            }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    let automation = created.id();

    // Three distinct hooks: the generate job refuses a batch that opens two slots the same way,
    // which is a quality gate rather than anything this file is about.
    let items: Vec<serde_json::Value> = [
        "One stockout costs more than a year of forecasting",
        "Nobody tells you why the reorder lands late",
        "Stop counting stock on a Sunday",
    ]
    .into_iter()
    .enumerate()
    .map(|(slot, hook)| {
        serde_json::json!({
            "slot": slot,
            "hook": hook,
            "lines": [
                { "label": "The cost", "text": "One stockout costs more than the fix." },
                { "label": "The fix", "text": "Three numbers, one reorder point." },
                { "label": "The result", "text": "The shelf is full when they arrive." }
            ],
            "postCaption": "The maths nobody runs before they run out. Northwind runs it daily.",
            "hashtags": ["retail"],
            "why": "It names a cost the owner has already paid and withholds the number."
        })
    })
    .collect();
    world.chat.push_json(
        looptake_core::ChatTask::CaptionBatch,
        serde_json::json!({ "items": items }),
    );
    world.chat.push_json_from(
        looptake_core::ChatTask::SafetyReview,
        &looptake_agent::ModelFindings::none(),
    );
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/automations/{automation}/generate"),
                serde_json::json!({}),
            )
            .await
            .status,
        202
    );
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::Automation, 4)
                .await
        ),
        Ok(())
    );
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/automations/{automation}/launch"),
                serde_json::json!({}),
            )
            .await
            .status,
        200
    );

    // The customer archives the brand in the window between pressing Launch and the job running.
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/workspaces/{workspace}/archive"),
                serde_json::json!({}),
            )
            .await
            .status,
        200
    );
    let refused = world.run_kind(looptake_worker::JobKind::Launch, 4).await;
    assert!(
        matches!(
            refused.first().map(|report| &report.outcome),
            Some(looptake_worker::JobOutcome::Skipped { .. })
        ),
        "the launch had to be withheld rather than fill an archived calendar: {refused:?}"
    );
    let empty = world
        .get(&key, &format!("/api/v1/automations/{automation}/posts"))
        .await;
    assert_eq!(empty.data().as_array().map(Vec::len), Some(0));

    // And now exactly what the skip reason told them to do.
    assert_eq!(
        world
            .post(
                &key,
                &format!("/api/v1/workspaces/{workspace}/restore"),
                serde_json::json!({}),
            )
            .await
            .status,
        200
    );
    let again = world
        .post(
            &key,
            &format!("/api/v1/automations/{automation}/launch"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        again.status,
        200,
        "the worker's own instruction has to be a call the API accepts: {}",
        again.body()
    );
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Launch, 4).await),
        Ok(())
    );

    let posts = world
        .get(&key, &format!("/api/v1/automations/{automation}/posts"))
        .await;
    assert_eq!(
        posts.data().as_array().map(Vec::len),
        Some(3),
        "the reviewed month has to come back, one post per cadence slot: {}",
        posts.body()
    );
}

#[tokio::test]
async fn cancelling_a_post_keeps_its_row_so_the_relaunch_guard_can_count() {
    // The relaunch branch admits a `launched` run only with no posts, the state a withheld launch
    // leaves. A month emptied by hand must not qualify; that holds because `DELETE /posts/{id}`
    // sets a status rather than deleting the row.
    let world = World::new();
    let (key, _workspace, post) = one_scheduled_post(&world).await;
    let cancelled = world.delete(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body());
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["status"],
        serde_json::json!("cancelled"),
        "a cancelled post has to stay countable or a relaunch could schedule its month twice"
    );
}
