//! Sign-up to first post: URL to brand context, suggestions, scheduled post, rendered video, and
//! publish to two accounts with a link back for each. Every step is the real handler or consumer.
//!
//! Guards the seams: the `brand.analyze` job queued at sign-up has a consumer; the post id rides on
//! the `content.render` payload so the publish is queued; the publisher reads the media URL in the
//! shape the render wrote.

use looptake_e2e::{World, all_settled, first_generation, post_id};

/// The brand draft the model returns, as raw JSON — the wire shape, not the Rust struct, so a
/// drift between the two is a failure here rather than a silent mismatch in production.
fn brand_draft() -> serde_json::Value {
    serde_json::json!({
        "identity": "Inventory forecasting for independent retailers",
        "audience": "Owner-operators running one to five shops",
        "tone": "Direct, numerate, no jargon",
        "valueProps": [
            {
                "text": "Reorders before the shelf empties",
                "source": "Northwind reorders before the shelf empties, so you stop losing the sale you already won."
            },
            {
                "text": "Cuts dead stock by a third",
                "source": "Owner-operators running one to five shops use Northwind to cut dead stock by a third."
            }
        ],
        "contentAngles": [
            {
                "title": "The cost of one stockout",
                "premise": "One stockout costs more than a year of forecasting",
                "proof": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
                "proofSource": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
                "audiencePain": "Shelves empty before the reorder lands"
            }
        ],
        "keywords": ["inventory forecasting"],
        "competitors": ["Inventory Planner"],
        "palette": { "bg": "#0a0a0c", "fg": "#f4f1ea", "accent": "#0b3d2e" }
    })
}

#[tokio::test]
async fn a_customer_signs_up_and_their_first_post_reaches_two_platforms() {
    let world = World::new();
    world
        .chat
        .push_json(looptake_core::ChatTask::BrandExtraction, brand_draft());

    // ── the account ───────────────────────────────────────────────────────
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &[
                "workspaces:read",
                "workspaces:write",
                "generations:read",
                "generations:write",
                "posts:read",
                "posts:write",
                "accounts:read",
            ],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;

    // ── the website becomes a brand context ───────────────────────────────
    // Sign-up queued this because the customer gave a website.
    let analyzed = world.run_kind(looptake_worker::JobKind::Brand, 4).await;
    assert_eq!(analyzed.len(), 1, "sign-up must queue exactly one crawl");
    assert_eq!(all_settled(&analyzed), Ok(()), "the crawl failed");

    let read_back = world
        .get(&key, &format!("/api/v1/workspaces/{workspace}"))
        .await;
    assert_eq!(read_back.status, 200, "{}", read_back.body());
    let brand = read_back.data()["brandContext"].clone();
    assert!(
        brand["identity"]
            .as_str()
            .is_some_and(|value| !value.is_empty()),
        "the API must serve the context the worker derived: {}",
        read_back.body()
    );
    assert!(
        brand["valueProps"]
            .as_array()
            .is_some_and(|list| !list.is_empty()),
        "a context with no value propositions generates ten identical videos"
    );

    // ── suggestions ───────────────────────────────────────────────────────
    let suggested = world
        .post(
            &key,
            "/api/v1/generations",
            serde_json::json!({ "count": 2, "format": "walloftext" }),
        )
        .await;
    assert_eq!(suggested.status, 201, "{}", suggested.body());
    assert_eq!(suggested.data().as_array().map(Vec::len), Some(2));
    let suggestion = first_generation(&suggested);

    // ── two connected accounts ────────────────────────────────────────────
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    let youtube = world.connect_account(workspace, "youtube", "Northwind");
    let accounts = world.get(&key, "/api/v1/accounts").await;
    assert_eq!(accounts.data().as_array().map(Vec::len), Some(2));

    // ── the post ──────────────────────────────────────────────────────────
    let due = "2026-09-01T15:00:00Z";
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "suggestionId": suggestion,
                "selectedAccounts": { "vicevox": [tiktok, youtube] },
                "schedule": "scheduled",
                "scheduledTime": due,
                "timezone": "Europe/Lisbon",
                "caption": "The maths nobody runs before they run out.",
                // Sent through `ViceVox` to the YouTube account.
                "declarations": { "madeForKids": false },
            }),
        )
        .await;
    // 202 and not 201: the suggestion's deck has to be rendered before anything can publish.
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);

    // ── the render ────────────────────────────────────────────────────────
    let rendered = world.run_kind(looptake_worker::JobKind::Render, 4).await;
    assert_eq!(
        rendered.len(),
        1,
        "the post must have queued exactly one render"
    );
    assert_eq!(all_settled(&rendered), Ok(()));
    assert_eq!(
        world.objects.len(),
        2,
        "a render writes the video and its poster frame"
    );

    let polled = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(polled.data()["renderStatus"], serde_json::json!("ready"));
    assert_eq!(
        polled.data()["status"],
        serde_json::json!("scheduled"),
        "a rendered post is still waiting for its hour"
    );

    // ── the publish ───────────────────────────────────────────────────────
    // Nothing publishes before the post's instant: an early post cannot be unsent.
    assert!(
        world
            .run_kind(looptake_worker::JobKind::Publish, 4)
            .await
            .is_empty(),
        "a scheduled post must not publish before its time"
    );
    world.advance(
        chrono::DateTime::parse_from_rfc3339(due)
            .map(|at| at.with_timezone(&chrono::Utc))
            .expect("the due instant")
            - world.now(),
    );

    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(published.len(), 1);
    assert_eq!(all_settled(&published), Ok(()));

    // ── what the customer sees ────────────────────────────────────────────
    let detail = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        detail.data()["status"],
        serde_json::json!("posted"),
        "{}",
        detail.body()
    );

    let targets = detail.data()["targets"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(targets.len(), 2, "one row per selected account");
    for target in &targets {
        assert_eq!(target["status"], serde_json::json!("posted"));
        let url = target["postUrl"].as_str().unwrap_or_default();
        assert!(
            url.starts_with("https://"),
            "every target needs a permalink the customer can open: {target}"
        );
        assert!(
            target["platformPostId"]
                .as_str()
                .is_some_and(|id| !id.is_empty()),
            "ViceVox's own id has to reach the row or nothing can be polled: {target}"
        );
    }

    // One call per account, and exactly one.
    assert_eq!(world.publishes_to(tiktok).len(), 1);
    assert_eq!(world.publishes_to(youtube).len(), 1);
    assert_eq!(world.publisher.publish_count(), 2);
    assert!(
        world.dead_letters().is_empty(),
        "{:?}",
        world.dead_letters()
    );
}

/// The kinds `apps/api` queues that no worker consumer handles yet.
///
/// Must stay empty: an unhandled kind is buried as "unknown job kind" and refunded, so the feature
/// silently never happens.
const WITHOUT_A_CONSUMER: [&str; 0] = [];

#[tokio::test]
async fn every_job_the_api_queues_is_a_job_the_worker_can_run() {
    // Every kind `apps/api::jobs::ALL` produces must parse in `JobKind::parse`.
    for kind in looptake_api::jobs::ALL {
        let handled = looptake_worker::JobKind::parse(kind).is_some();
        let known_gap = WITHOUT_A_CONSUMER.contains(kind);
        assert!(
            handled || known_gap,
            "`apps/api` queues `{kind}` and no worker consumer handles it"
        );
        assert!(
            !(handled && known_gap),
            "`{kind}` has a consumer now; take it out of `WITHOUT_A_CONSUMER`"
        );
    }
}

#[tokio::test]
async fn an_unreadable_site_fails_the_analysis_without_charging_or_retrying() {
    // A client-rendered page looks empty on every attempt, so it fails fast instead of backing off.
    let world = World::new();
    world
        .chat
        .push_json(looptake_core::ChatTask::BrandExtraction, brand_draft());
    let account = world.sign_up("nobody@elsewhere.example").await;
    let key = world
        .mint_key(&account.session, &["workspaces:write"])
        .await;

    // The sign-up crawl first: `brand.analyze` is deduplicated per workspace, so a second one queued
    // while it is pending would collapse into it.
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Brand, 2).await),
        Ok(())
    );
    let calls_before = world.chat.call_count();

    let accepted = world
        .post(
            &key,
            "/api/v1/brand/analyze",
            serde_json::json!({ "url": "https://elsewhere.example/" }),
        )
        .await;
    assert_eq!(accepted.status, 202, "{}", accepted.body());

    let reports = world.run_kind(looptake_worker::JobKind::Brand, 4).await;
    assert_eq!(reports.len(), 1);
    assert!(
        matches!(
            reports[0].outcome,
            looptake_worker::JobOutcome::Buried { .. }
        ),
        "an unreadable site must be buried rather than retried: {reports:?}"
    );
    assert_eq!(
        world.chat.call_count(),
        calls_before,
        "a model was paid for a page that 404s"
    );
}
