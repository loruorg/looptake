//! The nightly re-read of a customer's site, driven from the sign-up that starts it.
//!
//! Proves the loop: sign-up leaves a recurrence, the sweep finds a workspace older than
//! `BRAND_CONTEXT_MAX_AGE_DAYS`, its crawl dedupes with `POST /brand/analyze`, and an unchanged
//! refresh still moves `refreshed_at` so the workspace leaves the stale set (or it would be crawled
//! every sweep). `updated_at` is not asserted: a trigger moves it on every update and nothing reads it.

use looptake_core::ChatTask;
use looptake_e2e::World;
use looptake_worker::{JobKind, JobOutcome};

/// What the model says about the site, every time it is asked. Identical on purpose: the whole
/// subject is a crawl that found nothing had changed.
fn draft() -> serde_json::Value {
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

/// The stored context as the customer reads it, through the endpoint that serves it.
async fn context(
    world: &World,
    key: &str,
    workspace: looptake_core::WorkspaceId,
) -> serde_json::Value {
    let reply = world
        .get(key, &format!("/api/v1/workspaces/{workspace}"))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.body());
    reply.data()["brandContext"].clone()
}

/// What the last brand refresh recorded about its own sweep.
fn last_refresh_result(world: &World) -> serde_json::Value {
    let mut sweeps: Vec<looptake_db::jobs::Job> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::BrandRefresh.as_str() && job.result.is_some())
        .collect();
    sweeps.sort_by_key(|job| job.finished_at);
    sweeps
        .last()
        .and_then(|job| job.result.clone())
        .unwrap_or_else(|| panic!("a finished sweep"))
}

/// Every crawl this team currently has queued and live.
fn live_crawls(world: &World) -> Vec<looptake_db::jobs::Job> {
    world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Brand.as_str() && job.status.holds_dedupe_key())
        .collect()
}

#[tokio::test]
async fn a_context_left_to_go_stale_is_re_read_and_stops_being_stale() {
    let world = World::new();
    world.chat.push_json(ChatTask::BrandExtraction, draft());

    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &["workspaces:read"]).await;
    let workspace = world.default_workspace(&account.session).await;

    // ── the first crawl, which the sign-up queued ─────────────────────────
    let first = world.run_kind(JobKind::Brand, 4).await;
    assert_eq!(looptake_e2e::all_settled(&first), Ok(()), "{first:?}");
    let before = context(&world, &key, workspace).await;
    assert!(
        before["identity"].as_str().is_some_and(|v| !v.is_empty()),
        "the crawl must have written a context: {before}"
    );
    let first_read = before["refreshedAt"].clone();
    assert!(first_read.is_string(), "{before}");

    // The recurrence the first crawl bootstrapped. Without it nothing ever looks at this site
    // again, which is the defect `brand_refresh` was written for.
    assert_eq!(
        world
            .bridge
            .queued()
            .into_iter()
            .filter(|job| job.kind == JobKind::BrandRefresh.as_str())
            .count(),
        1,
        "the first crawl must leave a refresh behind it"
    );

    // ── a month passes ────────────────────────────────────────────────────
    world.advance(chrono::TimeDelta::days(
        looptake_core::brand::BRAND_CONTEXT_MAX_AGE_DAYS + 1,
    ));
    world.chat.push_json(ChatTask::BrandExtraction, draft());

    let swept = world.run_kind(JobKind::BrandRefresh, 4).await;
    assert!(
        swept
            .iter()
            .any(|r| matches!(r.outcome, JobOutcome::Succeeded)),
        "the sweep did not run: {swept:?}"
    );
    let queued = live_crawls(&world);
    assert_eq!(
        queued.len(),
        1,
        "a stale context must be re-read exactly once: {queued:?}"
    );
    assert_eq!(
        queued[0].dedupe_key.as_deref(),
        Some(format!("brand.analyze:{workspace}").as_str()),
        "the sweep must use `POST /brand/analyze`'s own key, or a customer asking for a \
         re-analysis gets a second crawl of the same site"
    );

    // ── the re-read, which finds nothing changed ──────────────────────────
    let recrawl = world.run_kind(JobKind::Brand, 4).await;
    assert_eq!(looptake_e2e::all_settled(&recrawl), Ok(()), "{recrawl:?}");

    // `rewritten: false` means `mark_refreshed` was the statement that ran.
    let mut crawls: Vec<looptake_db::jobs::Job> = world
        .bridge
        .queued()
        .into_iter()
        .filter(|job| job.kind == JobKind::Brand.as_str() && job.result.is_some())
        .collect();
    // By when they finished rather than by the order the queue happens to hand them back: the
    // whole assertion is about the *second* crawl, and picking the wrong one reads as this defect.
    crawls.sort_by_key(|job| job.finished_at);
    assert_eq!(crawls.len(), 2, "two crawls should have run: {crawls:?}");
    let second = crawls
        .last()
        .and_then(|job| job.result.clone())
        .unwrap_or_else(|| panic!("the re-crawl must have recorded a result"));
    assert_eq!(
        second["rewritten"],
        serde_json::json!(false),
        "an identical crawl was recorded as a rewrite, so every nightly re-read looks like the \
         customer edited their brand: {second}"
    );

    let after = context(&world, &key, workspace).await;
    assert_ne!(
        after["refreshedAt"], first_read,
        "the date did not move, so this workspace is stale for ever and every sweep pays for \
         another crawl of a site that has not changed"
    );
    for field in [
        "identity",
        "audience",
        "tone",
        "valueProps",
        "contentAngles",
        "keywords",
        "competitors",
        "palette",
    ] {
        assert_eq!(
            after[field], before[field],
            "a crawl that found nothing changed rewrote `{field}`"
        );
    }

    // ── and the sweep now finds nothing ───────────────────────────────────
    // The context is a day old, so `stale` must not return it and no crawl is queued.
    world.advance(chrono::TimeDelta::days(1));
    let quiet = world.run_kind(JobKind::BrandRefresh, 4).await;
    assert!(
        quiet
            .iter()
            .any(|r| matches!(r.outcome, JobOutcome::Succeeded)),
        "the sweep must still be recurring: {quiet:?}"
    );
    assert!(
        live_crawls(&world).is_empty(),
        "a freshly refreshed context was queued for another crawl: {:?}",
        live_crawls(&world)
    );
    assert_eq!(
        world.chat.call_count(),
        2,
        "one model call per crawl and no more; a third means the sweep re-read a site it had \
         just read"
    );
}

#[tokio::test]
async fn a_customers_own_re_analysis_and_the_sweep_do_not_crawl_the_site_twice() {
    // `POST /brand/analyze` and the sweep share a dedupe key, so they make one crawl.
    let world = World::new();
    world.chat.push_json(ChatTask::BrandExtraction, draft());
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["workspaces:read", "workspaces:write"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let settled = world.run_kind(JobKind::Brand, 4).await;
    assert_eq!(looptake_e2e::all_settled(&settled), Ok(()), "{settled:?}");

    world.advance(chrono::TimeDelta::days(
        looptake_core::brand::BRAND_CONTEXT_MAX_AGE_DAYS + 1,
    ));

    // The customer asks first.
    let asked = world
        .post(
            &key,
            "/api/v1/brand/analyze",
            serde_json::json!({ "workspaceId": workspace }),
        )
        .await;
    assert!(
        asked.status == 202 || asked.status == 201,
        "{}",
        asked.body()
    );
    assert_eq!(live_crawls(&world).len(), 1, "{:?}", live_crawls(&world));

    // Then the sweep runs, finds the same stale row, and must add nothing.
    let swept = world.run_kind(JobKind::BrandRefresh, 4).await;
    assert!(
        swept
            .iter()
            .any(|r| matches!(r.outcome, JobOutcome::Succeeded)),
        "{swept:?}"
    );
    // Assert what the sweep saw first, or an empty `stale` read would pass as a working dedupe.
    let result = last_refresh_result(&world);
    assert_eq!(
        result["stale"],
        serde_json::json!(1),
        "the sweep did not find the stale context this test is about: {result}"
    );
    assert_eq!(
        live_crawls(&world).len(),
        1,
        "the sweep queued a second crawl of a site somebody is already crawling: {:?}",
        live_crawls(&world)
    );
}
