//! A human stopping a post after its publish job has read its plan, through the real router and
//! worker. The plan is read early; the guard is `looptake_db::posts::CLAIM_TARGET`, which must
//! refuse an edit, a rejection, an archive or a pause landing between the plan read and the claim.
//!
//! Each scenario reads the plan via `world.bridge.publish_plan`, presses the button through the
//! real route, then claims with the plan's `sending_text()`. A working guard answers `Held`.

use looptake_e2e::{World, all_settled, post_id};
use looptake_worker::ports::{HoldReason, PostStore as _, TargetClaim};

/// Sign up, connect a TikTok account, and schedule one post from existing media (no render) for
/// `at`.
/// `gated` turns on the workspace's approval switch first, because it is read at creation time.
async fn one_scheduled_post(
    world: &World,
    at: chrono::DateTime<chrono::Utc>,
    gated: bool,
) -> (
    looptake_core::TeamId,
    String,
    String,
    looptake_core::WorkspaceId,
    looptake_core::PostId,
) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            // No `posts:approve`: an approval has to name the person who made it, so the route
            // refuses the scope on a key and every decision below goes through the session.
            &["posts:write", "posts:read", "workspaces:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    if gated {
        let switched = world
            .patch_session(
                &account.session,
                "/api/session/workspaces/approval",
                serde_json::json!({ "required": true, "workspaceId": workspace }),
            )
            .await;
        assert_eq!(switched.status, 200, "{}", switched.body());
    }

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "One stockout costs more than a year of forecasting",
                "hashtags": ["#retail"],
                "schedule": "scheduled",
                "scheduledTime": at.to_rfc3339(),
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(all_settled(&ingested), Ok(()));

    (
        account.team,
        account.session,
        key,
        workspace,
        post_id(&created),
    )
}

#[tokio::test]
async fn an_edit_that_re_opens_an_approval_holds_the_send_rather_than_deferring_it() {
    // The approval half. A reject cannot reach it (`approved` is not an open state, so reject
    // answers 409). The one edge out of `approved` is `REOPEN_APPROVAL`, called by reschedule and
    // edit; a move always sets a future instant and is reported as moved, but an edit leaves the
    // post due now with an approval given to the old words. The approval clause refuses outright,
    // where `Stale` would defer and spend an attempt.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, session, key, _workspace, post) = one_scheduled_post(&world, soon, true).await;

    // Approved, so the post is genuinely publishable at the instant the plan is read. A scenario
    // that started from `pending` would be re-testing `refuse_unapproved`, which was never the gap.
    let approved = world
        .post_session(
            &session,
            &format!("/api/v1/posts/{post}/approve"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(approved.status, 200, "{}", approved.body());

    world.advance(chrono::TimeDelta::days(2));

    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    assert_eq!(
        plan.hold(),
        None,
        "the plan this attempt is holding must be one that may publish, or the scenario proves \
         nothing about the window"
    );

    // The edit lands inside the window. Allowed, and correctly so: no target has started.
    let edited = world
        .patch(
            &key,
            &format!("/api/v1/posts/{post}"),
            serde_json::json!({ "caption": "One stockout costs more than two years of forecasting" }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());
    assert_eq!(
        edited.data()["approval"]["status"],
        serde_json::json!("pending"),
        "the edit has to have re-opened the decision, or this scenario is about the words alone"
    );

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
        TargetClaim::Held {
            reason: HoldReason::AwaitingApproval
        },
        "a post whose approval was re-opened under the attempt was claimed for publication"
    );
    assert_eq!(
        world.publisher.publish_count(),
        0,
        "nothing may have left the process"
    );

    // And the job names the true reason, which `TargetClaim::Held` carries, rather than "this post
    // was cancelled or moved".
    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&refused), Ok(()));
    assert!(
        refused.iter().any(|report| matches!(
            &report.outcome,
            looptake_worker::JobOutcome::Skipped { reason }
                if reason == HoldReason::AwaitingApproval.message()
        )),
        "the refusal has to name the approval it is waiting on: {refused:?}"
    );
    assert_eq!(world.publisher.publish_count(), 0);

    // Approving the new words publishes them, which is what makes the hold a hold.
    let again = world
        .post_session(
            &session,
            &format!("/api/v1/posts/{post}/approve"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(again.status, 200, "{}", again.body());
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 4).await),
        Ok(())
    );
    assert_eq!(world.publisher.publish_count(), 1);
    assert!(
        world
            .publisher
            .last_publish()
            .expect("a recorded publish")
            .body_text
            .contains("two years"),
        "the platform must have been sent the words the reviewer actually agreed to"
    );
}

#[tokio::test]
async fn an_archive_landing_inside_the_claim_window_stops_the_send_and_says_why() {
    // The operator's half: an archive must stop the send at the claim, not only at the plan read.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, _session, key, workspace, post) = one_scheduled_post(&world, soon, false).await;

    world.advance(chrono::TimeDelta::days(2));

    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    assert_eq!(plan.hold(), None);

    let archived = world
        .post(
            &key,
            &format!("/api/v1/workspaces/{workspace}/archive"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(archived.status, 200, "{}", archived.body());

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
        TargetClaim::Held {
            reason: HoldReason::WorkspaceArchived
        },
        "an archived brand's post was claimed for publication"
    );
    assert_eq!(world.publisher.publish_count(), 0);

    let refused = world.run_kind(looptake_worker::JobKind::Publish, 2).await;
    assert_eq!(all_settled(&refused), Ok(()));
    assert!(
        refused.iter().any(|report| matches!(
            &report.outcome,
            looptake_worker::JobOutcome::Skipped { reason }
                if reason == HoldReason::WorkspaceArchived.message()
        )),
        "the refusal has to name the archive: {refused:?}"
    );
}

#[tokio::test]
async fn an_archived_brand_holds_its_posts_and_restoring_it_publishes_them() {
    // The other direction: a refusal must not silently drop the post. A skip completes the job and
    // releases the dedupe key, so the reconcile sweep can queue a fresh publisher once the archive
    // is lifted. Every link of that chain is asserted here.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, _session, key, workspace, post) = one_scheduled_post(&world, soon, false).await;

    world.advance(chrono::TimeDelta::days(2));
    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");
    let archived = world
        .post(
            &key,
            &format!("/api/v1/workspaces/{workspace}/archive"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(archived.status, 200, "{}", archived.body());
    assert_eq!(
        world
            .bridge
            .claim_target(
                team,
                post,
                plan.targets[0].id,
                plan.sending_text(&plan.targets[0])
            )
            .await
            .expect("the claim"),
        TargetClaim::Held {
            reason: HoldReason::WorkspaceArchived
        }
    );
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 2).await),
        Ok(())
    );
    assert_eq!(world.publisher.publish_count(), 0);

    // The post is where it was: still scheduled, still in the calendar, nothing cancelled.
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["status"],
        serde_json::json!("scheduled"),
        "{}",
        read.body()
    );

    // The operator changes their mind, and the post goes out.
    let restored = world
        .post(
            &key,
            &format!("/api/v1/workspaces/{workspace}/restore"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(restored.status, 200, "{}", restored.body());
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Reconcile, 2).await),
        Ok(())
    );
    let published = world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(all_settled(&published), Ok(()));
    assert_eq!(
        world.publisher.publish_count(),
        1,
        "a restored brand has to be able to publish the post its archive held"
    );
}

#[tokio::test]
async fn a_claim_for_a_post_that_is_not_there_is_refused_rather_than_granted() {
    // A target whose post row is absent must not be claimed, as `CLAIM_TARGET`'s
    // `exists (select 1 from posts ...)` refuses it. Unreachable in production
    // (`on delete cascade`), but it keeps the doubles fail-closed. Asserted as "not claimed",
    // because the bridge answers `Missing` and `MemoryStore` answers `Withdrawn`.
    let world = World::new();
    let soon = world.now() + chrono::TimeDelta::days(1);
    let (team, _session, _key, _workspace, post) = one_scheduled_post(&world, soon, false).await;

    world.advance(chrono::TimeDelta::days(2));
    let plan = world
        .bridge
        .publish_plan(team, post)
        .await
        .expect("the publish plan");

    // A post id nothing has ever written, claimed against a real target row.
    let absent = looptake_core::PostId::generate(world.entropy.as_ref());
    let claim = world
        .bridge
        .claim_target(
            team,
            absent,
            plan.targets[0].id,
            plan.sending_text(&plan.targets[0]),
        )
        .await;
    assert!(
        !matches!(claim, Ok(TargetClaim::Claimed)),
        "the double claims a target whose post is gone, where the statement refuses it: {claim:?}"
    );
    assert_eq!(world.publisher.publish_count(), 0);
}
