//! A Studio render a customer paid for is a file this product can hand back.
//!
//! `apps/api` owns `GET /content/{id}/download`, which needs a `ready` row with an object key;
//! `apps/worker` writes that row. Only together can the test reach the 200 branch, which requires
//! the consumer to store the file rather than keep the provider's URL.

use looptake_e2e::{World, content_id};

/// A studio render: seconds of the default video model, as the meter counts it in credits.
fn studio_cost() -> i64 {
    looptake_core::charge_micros(looptake_core::UsageKind::StudioRender.cost(1))
}

#[tokio::test]
async fn a_paid_studio_render_can_be_downloaded_from_our_own_bucket() {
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
    assert_eq!(
        world.used(account.team),
        studio_cost(),
        "the render is held before it runs"
    );
    let content = content_id(&started);

    // ── before the render, the published contract's own 409 ───────────────
    let early = world
        .get(&key, &format!("/api/v1/content/{content}/download"))
        .await;
    assert_eq!(early.status, 409, "{}", early.body());

    let studio = world.run_kind(looptake_worker::JobKind::Studio, 4).await;
    assert_eq!(studio.len(), 1, "{studio:?}");
    assert!(
        matches!(studio[0].outcome, looptake_worker::JobOutcome::Succeeded),
        "the render has to finish before a download can mean anything: {studio:?}"
    );

    // ── the 200 branch ────────────────────────────────────────────────────
    let download = world
        .get(&key, &format!("/api/v1/content/{content}/download"))
        .await;
    assert_eq!(
        download.status,
        200,
        "the flagship surface still cannot hand a customer their file: {}",
        download.body()
    );

    let data = download.data();
    let url = data["url"].as_str().unwrap_or_default();
    assert!(url.starts_with("http"), "a signed URL, not {url:?}");
    assert!(
        !url.contains("fake.looptake.test"),
        "the download is the provider's own URL with our name on it: {url}"
    );
    assert!(
        data["expiresAt"].is_string(),
        "a short-lived URL has to say when it stops working: {data}"
    );
    assert_eq!(data["contentType"], serde_json::json!("video/mp4"));
    assert!(
        data["bytes"].as_u64().is_some_and(|bytes| bytes > 0),
        "the object behind the URL is empty: {data}"
    );

    // ── and the piece itself no longer points at a vendor ─────────────────
    let piece = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(piece.status, 200, "{}", piece.body());
    let media = piece.data()["media"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!media.is_empty(), "{}", piece.body());
    for asset in &media {
        let url = asset["url"].as_str().unwrap_or_default();
        assert!(
            !url.contains("fake.looptake.test"),
            "a row that outlives the URL on it is a 404 with our name on it: {url}"
        );
    }
}

/// The same endpoint, the same customer, and a render that never produced a file.
///
/// A failed render must not answer the retry 409: it used nothing and nothing is running.
#[tokio::test]
async fn a_failed_studio_render_says_so_rather_than_asking_the_customer_to_keep_polling() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &["content:write"]).await;
    world
        .video
        .push_submit_error(looptake_providers::ProviderError::ContentRefused {
            provider: "video",
            reason: "the reference image was rejected".to_owned(),
        });

    let started = world
        .post(
            &key,
            "/api/v1/content/talking-head",
            serde_json::json!({ "script": "Three numbers decide your reorder point." }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    let content = content_id(&started);

    world.run_kind(looptake_worker::JobKind::Studio, 4).await;
    world.run_kind(looptake_worker::JobKind::Release, 4).await;

    let download = world
        .get(&key, &format!("/api/v1/content/{content}/download"))
        .await;
    assert_eq!(download.status, 409, "{}", download.body());
    assert!(
        download.body().to_string().contains("used nothing"),
        "the message has to name the outcome the customer can act on: {}",
        download.body()
    );
}
