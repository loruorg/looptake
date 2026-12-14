//! Editing a scheduled post through the real router, then publishing with the real worker.
//!
//! `PATCH /posts/{id}` refuses once a target has started, but a running publish holds a request
//! built from the old caption before it claims a target. Only the API and worker together show
//! the guard. A wrongly worded publish cannot be recalled, so refusing an edit is the safe side.
//! Assertions read `FakePlatform`'s `RecordedPublish::body_text`: what the audience would see.

use looptake_e2e::{World, all_settled, post_id};
use looptake_worker::ports::{PostStore as _, TargetClaim};

/// The caption every post in this file is created with, and the one nobody should ever see.
const TYPO: &str = "One stockout costs more than a yaer of forecasting";
/// What the customer replaces it with.
const FIXED: &str = "One stockout costs more than a year of forecasting";

/// Sign up, connect a TikTok account, and schedule one post from media the caller already has, for
/// `at`.
///
/// Media, not a deck, so no render can fail mid-test.
async fn one_scheduled_post(
    world: &World,
    at: chrono::DateTime<chrono::Utc>,
) -> (looptake_core::TeamId, String, looptake_core::PostId) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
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
                "caption": TYPO,
                "hashtags": ["#retail"],
                "schedule": "scheduled",
                "scheduledTime": at.to_rfc3339(),
                "timezone": "Europe/Lisbon",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    (account.team, key, post_id(&created))
}

#[tokio::test]
async fn a_typo_is_fixed_without_minting_a_new_post_and_the_platform_receives_the_correction() {
    // Fixing a typo must keep the post id (approval, links, external references) and reach the
    // platform. Two assertions, two failure modes.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (_, key, post) = one_scheduled_post(&world, soon).await;

    let edited = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "caption": FIXED, "hashtags": ["#retail", "#inventory"] }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());
    assert_eq!(
        edited.data()["id"],
        serde_json::json!(post.to_string()),
        "the edit minted a new post, which is the whole failure this endpoint exists to end"
    );

    world.advance(chrono::TimeDelta::days(2));
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    let sent = world.publisher.last_publish().expect("a recorded publish");
    assert!(
        sent.body_text.contains("year of forecasting"),
        "the platform was not sent the corrected caption: {}",
        sent.body_text
    );
    assert!(
        !sent.body_text.contains("yaer"),
        "the typo reached the platform after being corrected: {}",
        sent.body_text
    );
    assert!(
        sent.body_text.contains("#inventory"),
        "the corrected hashtags did not reach the platform: {}",
        sent.body_text
    );

    // And the post is the same post, in the same slot, with the same id it always had.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
    assert_eq!(read.data()["caption"], serde_json::json!(FIXED));
}

#[tokio::test]
async fn a_wrong_ai_declaration_is_corrected_and_the_platform_is_told_the_new_answer() {
    // Declarations are editable too: a wrong statement to a platform in the customer's name must
    // be correctable without a new id. Only the worker and fake client show what the platform
    // receives, read from the row at publish time.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    // Stated wrongly at creation: this is somebody's own filmed footage and they ticked yes.
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": FIXED,
                "schedule": "scheduled",
                "scheduledTime": soon.to_rfc3339(),
                "declarations": { "aiGenerated": true, "brandOrganic": true },
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    let corrected = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            // The whole object: the AI answer is corrected and self-promotion is withdrawn by being
            // left out, which a merge could not express.
            serde_json::json!({ "declarations": { "aiGenerated": false } }),
        )
        .await;
    assert_eq!(corrected.status, 200, "{}", corrected.body());
    assert_eq!(
        corrected.data()["id"],
        serde_json::json!(post.to_string()),
        "correcting a declaration minted a new post"
    );

    world.advance(chrono::TimeDelta::days(2));
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);

    let sent = world.publisher.last_publish().expect("a recorded publish");
    // `Some(false)`, not `None`: a dropped correction sends `Some(true)`; a dropped object sends
    // `None` (TikTok told nothing).
    assert_eq!(
        sent.declarations.ai_generated,
        Some(false),
        "the platform was told the answer the customer replaced"
    );
    assert_eq!(
        sent.declarations.brand_organic, None,
        "a key left out of the replacement was not withdrawn on the way to the platform"
    );

    // And the row is the record of it, read back through the endpoint a customer reads.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["status"], serde_json::json!("posted"));
    assert_eq!(read.data()["declarations"]["aiGenerated"], false);
    assert!(read.data()["declarations"]["brandOrganic"].is_null());
}

#[tokio::test]
async fn a_post_the_publisher_already_holds_cannot_have_its_words_changed_under_it() {
    // The guard with the claim made and kept, as `jobs::publish` holds it between upload and poll.
    // The post row still reads `scheduled`, so the guard is a `not exists` over `post_targets`.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));

    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan the worker reads");
    let claim = world
        .bridge
        .claim_target(
            team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim the publisher makes");
    assert_eq!(
        claim,
        TargetClaim::Claimed,
        "the publisher has to actually hold the target, or this test proves nothing"
    );

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["status"],
        serde_json::json!("scheduled"),
        "if this ever reads `publishing`, the guard has moved and this assertion should be re-argued"
    );

    let refused = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "caption": FIXED }),
        )
        .await;
    assert_eq!(refused.status, 409, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("conflict"));

    // The words the platform is about to be sent are the words that are stored, which is the
    // property the refusal buys.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["caption"], serde_json::json!(TYPO));
}

#[tokio::test]
async fn a_post_edited_after_its_job_read_the_plan_is_not_published_with_the_old_text() {
    // The worker's half: nothing is claimed when the edit lands, so the API answers 200 while an
    // attempt holds the old caption. `CLAIM_TARGET` checks atomically and returns
    // `TargetClaim::Stale`.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));

    // The plan a running job holds across the vault open and the media resolution.
    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    assert_eq!(plan.caption, TYPO);

    // The edit lands inside that window. Allowed, and correctly so: no target has started.
    let edited = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "caption": FIXED }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());

    let claim = world
        .bridge
        .claim_target(
            team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim");
    assert_eq!(
        claim,
        TargetClaim::Stale,
        "an attempt holding the replaced caption was allowed to publish it"
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "nothing may have left the process"
    );

    // And the post still goes out — on time, saying what the customer meant. A guard that refused
    // the claim and lost the post would be a worse failure wearing a safer name.
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);
    let sent = world.publisher.last_publish().expect("a recorded publish");
    assert!(
        sent.body_text.contains("year of forecasting"),
        "the platform was sent the caption the customer replaced: {}",
        sent.body_text
    );
}

#[tokio::test]
async fn editing_the_words_of_an_approved_post_sends_it_back_for_review_and_it_does_not_publish() {
    // An edit re-opens approval, and the post does not publish until approved again: a reviewer
    // approved specific words.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    // The workspace asks for approvals, through the session surface a person uses.
    let switched = world
        .patch_session(
            &account.session,
            "/api/session/workspaces/approval",
            serde_json::json!({ "required": true, "workspaceId": workspace }),
        )
        .await;
    assert_eq!(switched.status, 200, "{}", switched.body());

    let soon = world.now() + chrono::TimeDelta::days(1);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": TYPO,
                "schedule": "scheduled",
                "scheduledTime": soon.to_rfc3339(),
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    let approved = world
        .post_session(
            &account.session,
            &format!("/api/v1/posts/{post}/approve"),
            serde_json::json!({ "reason": "Read it twice." }),
        )
        .await;
    assert_eq!(approved.status, 200, "{}", approved.body());

    let edited = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "caption": FIXED }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());
    assert_eq!(
        edited.data()["approval"]["status"],
        serde_json::json!("pending"),
        "the words a reviewer agreed to were replaced and the decision stood"
    );

    // The slot arrives and nothing goes out, which is what `pending` has to mean.
    world.advance(chrono::TimeDelta::days(2));
    let reports = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "a rewritten post published without anybody agreeing to the new words: {reports:?}"
    );

    // Somebody agrees to the new words, and it publishes them.
    let again = world
        .post_session(
            &account.session,
            &format!("/api/v1/posts/{post}/approve"),
            serde_json::json!({ "reason": "The correction reads right." }),
        )
        .await;
    assert_eq!(again.status, 200, "{}", again.body());
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);
    assert!(
        world
            .publisher
            .last_publish()
            .expect("a recorded publish")
            .body_text
            .contains("year of forecasting")
    );
}

#[tokio::test]
async fn a_per_platform_edit_after_the_plan_was_read_is_refused_by_the_same_claim() {
    // `perPlatform.vicevox` writes `post_targets`, not `posts`, so the post-level check alone would
    // miss an override change. `CLAIM_TARGET` compares the target's columns as well.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, key, post) = one_scheduled_post(&world, soon).await;

    world.advance(chrono::TimeDelta::days(2));

    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    // The post's own caption is what this plan holds, and it is what stays true across the edit
    // below — which is precisely why the post-level half of the guard cannot see it.
    assert_eq!(plan.caption, TYPO);
    assert!(
        plan.targets[0].copy.inherits_everything(),
        "this post starts with no per-platform words, or the assertion below proves nothing"
    );

    let edited = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "perPlatform": { "vicevox": { "caption": FIXED } } }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());
    // The post's own caption is unchanged, so only the target columns can refuse the claim.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(read.data()["caption"], serde_json::json!(TYPO));

    let claim = world
        .bridge
        .claim_target(
            team,
            post,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await
        .expect("the claim");
    assert_eq!(
        claim,
        TargetClaim::Stale,
        "an attempt holding the target's replaced words was allowed to publish them"
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "nothing may have left the process"
    );

    // And the post still goes out, on time, saying what the customer wrote for `ViceVox`. A guard
    // that refused the claim and lost the post would be a worse failure wearing a safer name.
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(world.publisher.publish_count(), 1);
    let sent = world.publisher.last_publish().expect("a recorded publish");
    assert!(
        sent.body_text.contains("year of forecasting"),
        "ViceVox was sent the words the customer replaced: {}",
        sent.body_text
    );
}
