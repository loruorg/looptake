//! What `POST /posts/preview` shows against what `ViceVox` is actually told.
//!
//! A preview that differs from the publish is worse than none. Both go through
//! `PublishRequest::compose`; only this scenario compares a preview with a real publish field by
//! field (body, title, visibility, destination, switches, declarations, cover) for each account.
//! The declaration `match` panics on an unknown path, so new fields cannot go unchecked.

use looptake_core::AccountId;
use looptake_e2e::{World, all_settled, post_id};

const SCOPES: [&str; 4] = [
    "posts:write",
    "posts:read",
    "content:write",
    "workspaces:read",
];

/// The one body both halves of every assertion below are built from.
///
/// One body sent to both endpoints; a copied second body would test two requests.
fn body(tiktok: AccountId, youtube: AccountId) -> serde_json::Value {
    serde_json::json!({
        "videoUrl": "https://cdn.looptake.test/final.mp4",
        "selectedAccounts": { "vicevox": [tiktok, youtube] },
        "caption": "One stockout costs more than a year of forecasting\nand the rest of the caption",
        "hashtags": ["retail", "#ops"],
        // The permissive spelling, so what is compared is the publisher's conversion rather than
        // the three field names read twice.
        "tiktokOptions": { "allowDuet": false, "disableComment": true },
        // Each declaration is set to a value its neighbour is not, so crossed fields are caught.
        "declarations": {
            "madeForKids": false,
            "brandedContent": true,
            "aiGenerated": true,
            "containsSyntheticMedia": false,
        },
        "schedule": "asap",
    })
}

/// The preview's target for one account.
fn previewed(data: &serde_json::Value, account: AccountId) -> serde_json::Value {
    data["targets"]
        .as_array()
        .unwrap_or_else(|| panic!("targets in {data}"))
        .iter()
        .find(|target| target["accountId"] == serde_json::json!(account))
        .unwrap_or_else(|| panic!("a target for {account} in {data}"))
        .clone()
}

/// The one publish `ViceVox` received for `account`.
fn sent_to(world: &World, account: AccountId) -> looptake_providers::RecordedPublish {
    let sent = world.publishes_to(account);
    assert_eq!(sent.len(), 1, "{account}: {sent:?}");
    sent.into_iter()
        .next()
        .unwrap_or_else(|| panic!("{account} was never published to"))
}

#[tokio::test]
async fn what_the_preview_showed_is_what_vicevox_was_told_for_each_account() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &SCOPES).await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    let youtube = world.connect_account(workspace, "youtube", "Northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    // The look.
    let preview = world
        .post(&key, "/api/v1/posts/preview", body(tiktok, youtube))
        .await;
    assert_eq!(preview.status, 200, "{}", preview.body());
    let shown = preview.data();
    assert_eq!(
        shown["targets"].as_array().map(Vec::len),
        Some(2),
        "one preview per account: {shown}"
    );

    // The leap, from the same body.
    let created = world
        .post(&key, "/api/v1/posts", body(tiktok, youtube))
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    let _ = post_id(&created);
    let _ = world.drain(24).await;

    for (account, network) in [(tiktok, "tiktok"), (youtube, "youtube")] {
        let sent = sent_to(&world, account);
        let shown = previewed(&shown, account);
        assert_eq!(shown["vicevoxPlatform"], network, "{account}");

        // The text, which is the field a customer reads first and the one a browser-side preview
        // would have had to re-join from two request fields.
        assert_eq!(
            shown["bodyText"], sent.body_text,
            "{account}: the preview showed one caption and ViceVox received another"
        );
        // The title nobody wrote, derived from the caption, where the network takes a title.
        assert_eq!(
            shown["title"],
            serde_json::json!(sent_title(&sent, &shown)),
            "{account}: the previewed title is not the title uploaded"
        );
        assert_eq!(shown["privacy"], sent.privacy.as_str(), "{account}");
        assert_eq!(
            shown["destination"],
            serde_json::json!(sent.destination),
            "{account}"
        );
        // An upload has no frame Looptake chose.
        assert_eq!(
            shown["coverMs"],
            serde_json::json!(sent.cover_timestamp_ms),
            "{account}"
        );

        // `allowDuet: false` is `disableDuet: true`, and the customer who wrote the first spelling
        // is the one who cannot otherwise tell whether it took. Only TikTok is sent the switches.
        if network == "tiktok" {
            let switches = shown["interaction"]
                .as_object()
                .unwrap_or_else(|| panic!("{account}: the preview hid the switches: {shown}"));
            assert_eq!(switches["disableComment"], sent.interaction.disable_comment);
            assert_eq!(switches["disableDuet"], sent.interaction.disable_duet);
            assert_eq!(switches["disableStitch"], sent.interaction.disable_stitch);
            assert!(sent.interaction.disable_duet && sent.interaction.disable_comment);
        } else {
            assert!(shown["interaction"].is_null(), "{account}: {shown}");
        }

        // Each declaration the network takes against what `ViceVox` was handed: three for TikTok,
        // two for YouTube, so the loop below is not vacuous.
        let declarations = shown["declarations"]
            .as_array()
            .unwrap_or_else(|| panic!("{account}: declarations in {shown}"));
        let taken = if network == "tiktok" { 3 } else { 2 };
        assert_eq!(declarations.len(), taken, "{account}: {shown}");
        for entry in declarations {
            let field = entry["field"].as_str().expect("a field path");
            let stated = match field {
                f if f == looptake_core::Declarations::MADE_FOR_KIDS => {
                    sent.declarations.made_for_kids
                }
                f if f == looptake_core::Declarations::BRANDED_CONTENT => {
                    sent.declarations.branded_content
                }
                f if f == looptake_core::Declarations::BRAND_ORGANIC => {
                    sent.declarations.brand_organic
                }
                f if f == looptake_core::Declarations::AI_GENERATED => {
                    sent.declarations.ai_generated
                }
                f if f == looptake_core::Declarations::CONTAINS_SYNTHETIC_MEDIA => {
                    sent.declarations.contains_synthetic_media
                }
                other => {
                    panic!("{account}: the preview named `{other}`, which is not a declaration")
                }
            };
            assert_eq!(
                entry["stated"],
                serde_json::json!(stated),
                "{account}: the preview and ViceVox disagree about `{field}`"
            );
        }
    }
}

#[tokio::test]
async fn the_vicevox_words_reach_every_account_and_the_preview_says_so() {
    // `perPlatform.vicevox` (`post_targets.caption` / `.hashtags` / `.title`, resolved by
    // `looptake_core::CopyOverride`): every account gets these words instead of the post's own,
    // and the preview shows them first.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world.mint_key(&account.session, &SCOPES).await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    let youtube = world.connect_account(workspace, "youtube", "Northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    // One body sent twice, as with `body` above.
    let written = serde_json::json!({
        "videoUrl": "https://cdn.looptake.test/final.mp4",
        "selectedAccounts": { "vicevox": [tiktok, youtube] },
        // The post's own words, which is what an account publishes when nothing overrides them.
        "caption": "One stockout costs more than a year of forecasting",
        "hashtags": ["retail"],
        "perPlatform": {
            "vicevox": {
                "caption": "Your stockroom is lying to you",
                "hashtags": ["fyp", "retail"],
                // A headline: without it `derived_title` takes the caption's first line.
                "title": "The stockout maths nobody runs",
            },
        },
        "declarations": { "madeForKids": false, "brandedContent": true },
        "schedule": "asap",
    });

    let preview = world
        .post(&key, "/api/v1/posts/preview", written.clone())
        .await;
    assert_eq!(preview.status, 200, "{}", preview.body());
    let shown = preview.data();

    let created = world.post(&key, "/api/v1/posts", written).await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    let _ = post_id(&created);
    let _ = world.drain(24).await;

    for account in [tiktok, youtube] {
        let sent = sent_to(&world, account);
        // The words each account was actually handed: the override, not the post's caption.
        assert_eq!(
            sent.body_text, "Your stockroom is lying to you #fyp #retail",
            "{account} was handed something other than the words written for ViceVox"
        );
        // The written title reached ViceVox; `derived_title` would give a different string.
        assert_eq!(
            sent.title.as_deref(),
            Some("The stockout maths nobody runs"),
            "{account}: the written title lost to the derived one"
        );

        // The preview showed all of it first. Compared against the recorded publish, not literals.
        let shown = previewed(&shown, account);
        assert_eq!(
            shown["bodyText"],
            serde_json::json!(sent.body_text),
            "{account}: the preview showed one caption and ViceVox received another"
        );
        assert_eq!(
            shown["title"],
            serde_json::json!(sent_title(&sent, &shown)),
            "{account}: the previewed title is not the title uploaded"
        );
    }

    // `GET /posts/{id}` returns the words in the written shape, so they can be sent straight back;
    // an edit re-opens approval only when stored words change.
    let read = world
        .get(&key, &format!("/api/v1/posts/{}", post_id(&created)))
        .await;
    assert_eq!(
        read.data()["perPlatform"]["vicevox"]["caption"],
        serde_json::json!("Your stockroom is lying to you")
    );
    assert_eq!(
        read.data()["perPlatform"]["vicevox"]["title"],
        serde_json::json!("The stockout maths nobody runs")
    );
}

/// The title `ViceVox` sends with a recorded publish to the previewed account's network: none to a
/// network without one. The fake records the request whatever its network.
fn sent_title<'a>(
    sent: &'a looptake_providers::RecordedPublish,
    shown: &serde_json::Value,
) -> Option<&'a str> {
    use looptake_providers::social::vicevox::{Field, sends};
    let network = shown["vicevoxPlatform"].as_str().unwrap_or_default();
    sent.title
        .as_deref()
        .filter(|_| sends(network, Field::Title))
}
