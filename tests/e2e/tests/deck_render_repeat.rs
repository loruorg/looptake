//! Rendering one deck twice, and rendering two decks that are nearly the same.
//!
//! `crates/db/src/content.rs::find_by_hash` (the render cache) is unwired: the hash omits render
//! scale and media bytes, and sharing objects would break "no two content rows name one object".
//! This drives those questions through `POST /posts` with a customer deck and `NullEncoder`'s stored
//! manifest. Not asserted: that a repeat is cheaper (Turbo renders are free either way).

use looptake_core::{Format, Palette};
use looptake_e2e::World;

/// A deck with `hook` on its first frame. One argument, so "nearly identical" is one word apart.
///
/// Trimmed to the hook slide plus one second, since length is not under test. `validate` runs on
/// the trimmed deck.
fn deck_saying(hook: &str) -> looptake_core::Deck {
    let mut deck = looptake_agent::compose(
        Format::WallOfText,
        &Palette::default(),
        hook,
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
        slide.end_ms = 1_000;
    }
    deck.duration_ms = 1_000;
    deck.validate()
        .unwrap_or_else(|error| panic!("the trimmed deck is still a valid one: {error}"));
    deck
}

/// Sign up, connect one account, and mint a key that can post and read content.
async fn poster(world: &World) -> (looptake_e2e::Account, String, looptake_core::AccountId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:read", "posts:write", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    (account, key, tiktok)
}

/// Post a deck, run its render, and hand back the content id.
async fn render_deck_post(
    world: &World,
    key: &str,
    account: &looptake_core::AccountId,
    deck: &looptake_core::Deck,
    at: &str,
) -> String {
    let created = world
        .post(
            key,
            "/api/v1/posts",
            serde_json::json!({
                "deck": deck,
                "format": "walloftext",
                "selectedAccounts": { "vicevox": [account] },
                "schedule": "scheduled",
                "scheduledTime": at,
                "timezone": "Europe/Lisbon",
                "caption": "The maths nobody runs before they run out.",
            }),
        )
        .await;
    assert_eq!(
        created.status,
        202,
        "a deck has to be rendered, so this is a 202: {}",
        created.body()
    );
    let post = created.id();

    let reports = world.run_kind(looptake_worker::JobKind::Render, 4).await;
    assert_eq!(
        looptake_e2e::all_settled(&reports),
        Ok(()),
        "the render failed, so nothing below is about a rendered deck"
    );

    let detail = world.get(key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(detail.status, 200, "{}", detail.body());
    detail.data()["contentId"]
        .as_str()
        .unwrap_or_else(|| panic!("the post must name its content row: {}", detail.body()))
        .to_owned()
}

/// The manifest the encoder actually stored, read back through the URL the customer is served.
async fn stored_manifest(world: &World, key: &str, content: &str) -> serde_json::Value {
    let row = world.get(key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(row.status, 200, "{}", row.body());
    let url = row.data()["media"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["kind"] == serde_json::json!("video"))
                .and_then(|item| item["url"].as_str())
        })
        .unwrap_or_else(|| panic!("a rendered row must carry its video: {}", row.body()))
        .to_owned();
    let parsed = url::Url::parse(&url).unwrap_or_else(|error| panic!("a URL we minted: {error}"));
    let bytes = world
        .objects
        .resolve_presigned(&parsed)
        .unwrap_or_else(|error| panic!("the object the customer is pointed at: {error}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("the stored manifest: {error}"))
}

#[tokio::test]
async fn the_same_deck_rendered_twice_is_free_both_times_and_holds_two_objects() {
    let world = World::new();
    let (account, key, tiktok) = poster(&world).await;
    let before = world.used(account.team);
    let deck = deck_saying("One stockout costs more than a year of forecasting");

    let first = render_deck_post(&world, &key, &tiktok, &deck, "2026-09-01T15:00:00Z").await;
    let after_first = world.used(account.team);
    let second = render_deck_post(&world, &key, &tiktok, &deck, "2026-09-02T15:00:00Z").await;

    // ── the money question ────────────────────────────────────────────────
    assert_eq!(
        (after_first, world.used(account.team)),
        (before, before),
        "a Turbo render uses nothing, so a repeat render cannot count twice"
    );
    // ── the cache-key question ────────────────────────────────────────────
    let one = stored_manifest(&world, &key, &first).await;
    let two = stored_manifest(&world, &key, &second).await;
    assert_eq!(
        one["contentHash"], two["contentHash"],
        "two identical decks must hash the same, or `Deck::content_hash` is not a content hash"
    );
    assert_eq!(
        one["framesSha256"], two["framesSha256"],
        "`crates/render` promises byte-identical frames for one deck; without that the cache key \
         is meaningless even when it matches"
    );

    // ── and they are still two objects ────────────────────────────────────
    // Same hash and filename, different entity prefix: no two content rows name one object.
    let paths = world.objects.paths();
    let videos: Vec<&String> = paths
        .iter()
        .filter(|path| path.contains("render") || path.contains("Render"))
        .collect();
    assert!(
        videos.len() >= 2,
        "one object for two content rows means a sweep keyed on either takes the other's file: \
         {paths:?}"
    );
    assert!(
        videos[0] != videos[1],
        "two content rows landed on one key: {paths:?}"
    );
}

#[tokio::test]
async fn two_decks_a_word_apart_do_not_share_a_cache_key() {
    // One word of copy must move the hash, or a wired cache would serve the wrong video.
    let world = World::new();
    let (_account, key, tiktok) = poster(&world).await;

    let original = deck_saying("One stockout costs more than a year of forecasting");
    let edited = deck_saying("One stockout costs more than a year of forecasts");
    assert_ne!(
        original, edited,
        "the two decks must actually differ or this test proves nothing"
    );

    let first = render_deck_post(&world, &key, &tiktok, &original, "2026-09-01T15:00:00Z").await;
    let second = render_deck_post(&world, &key, &tiktok, &edited, "2026-09-02T15:00:00Z").await;

    let one = stored_manifest(&world, &key, &first).await;
    let two = stored_manifest(&world, &key, &second).await;
    assert_ne!(
        one["contentHash"], two["contentHash"],
        "one word of copy left the cache key unmoved: a wired cache would serve this customer the \
         other deck's video"
    );
    assert_ne!(
        one["framesSha256"], two["framesSha256"],
        "the two decks rendered to identical frames, so the copy never reached the frame"
    );
}
