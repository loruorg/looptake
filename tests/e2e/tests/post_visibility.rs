use looptake_core::Visibility;
use looptake_e2e::{World, all_settled, post_id};
use looptake_worker::JobKind;
use serde_json::json;

#[tokio::test]
async fn a_direct_post_uses_the_visibility_saved_before_its_slot() {
    let world = World::new();
    let owner = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&owner.session, &["posts:write", "posts:read"])
        .await;
    let workspace = world.default_workspace(&owner.session).await;
    let account = world.connect_account(workspace, "tiktok", "@northwind");
    let source = "https://cdn.looptake.test/private.mp4";
    world.seed_video(source, 12, 1080, 1920);
    let time = world.now() + chrono::TimeDelta::minutes(30);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            json!({
                "videoUrl": source,
                "selectedAccounts": { "vicevox": [account] },
                "schedule": "scheduled",
                "scheduledTime": time.to_rfc3339(),
                "perPlatform": { "vicevox": { "visibility": "followers" } }
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);
    let path = format!("/api/v1/posts/{post}");

    let edited = world
        .patch(
            &key,
            &path,
            json!({
                "perPlatform": { "vicevox": { "visibility": "private" } }
            }),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body());
    assert_eq!(
        edited.data()["perPlatform"]["vicevox"]["visibility"],
        "private"
    );
    assert_eq!(
        all_settled(&world.run_kind(JobKind::MediaIngest, 1).await),
        Ok(())
    );
    assert!(world.run_kind(JobKind::Publish, 1).await.is_empty());
    world.advance(chrono::TimeDelta::minutes(30));
    assert_eq!(
        all_settled(&world.run_kind(JobKind::Publish, 1).await),
        Ok(())
    );
    assert_eq!(
        world
            .publisher
            .last_publish()
            .expect("published video")
            .privacy,
        Visibility::Private
    );
}
