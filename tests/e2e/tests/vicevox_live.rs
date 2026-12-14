//! Manual private test. Supply on stdin, one per line: the test key, the private test accounts as
//! `platform:handle` pairs separated by commas, the MP4 path and a unique caption.
//! Delete the social post and `ViceVox` media after the test.

use std::sync::Arc;

use looptake_e2e::{World, all_settled, post_id};
use looptake_providers::ApiKey;
use looptake_providers::social::vicevox::ViceVox;
use looptake_worker::{JobKind, TokioSleeper};
use serde_json::json;

#[tokio::test]
#[ignore = "requires a ViceVox test account and a private test video"]
async fn publish_a_private_test_video() {
    fn input() -> String {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("test input");
        line.trim().to_owned()
    }

    let key = ApiKey::new(input()).expect("ViceVox test key");
    // Only these accounts may receive the post, so a wrong key cannot reach a real audience.
    let allowed: Vec<(String, String)> = input()
        .split(',')
        .filter_map(|pair| pair.trim().split_once(':'))
        .map(|(platform, handle)| {
            (
                platform.to_owned(),
                handle.trim_start_matches('@').to_owned(),
            )
        })
        .collect();
    assert!(!allowed.is_empty(), "no test accounts given");
    let bytes = std::fs::read(input()).expect("short MP4");
    let caption = input();
    assert!(caption.starts_with("Looptake private test "));
    let client = ViceVox::new(Arc::new(looptake_core::SystemClock)).expect("ViceVox client");
    let discovered = client.accounts(&key).await.expect("list test accounts");
    let test_accounts: Vec<_> = discovered
        .iter()
        .filter(|account| {
            let handle = account
                .handle
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches('@');
            allowed
                .iter()
                .any(|(platform, wanted)| *platform == account.platform && wanted == handle)
        })
        .collect();
    let selected = test_accounts
        .iter()
        .find(|account| account.platform == "tiktok")
        .or_else(|| test_accounts.first())
        .expect("an active private test account");
    assert_eq!(
        test_accounts
            .iter()
            .filter(|account| account.platform == selected.platform)
            .count(),
        1
    );
    println!(
        "test_account={} workspace={} platform={}",
        selected.id, selected.workspace_id, selected.platform
    );

    let mut world = World::new();
    // The ids are seeded, and the post's `Idempotency-Key` holds its target id: skip a random
    // number of draws so a second run within a day is a new post, not a replay of the first.
    let skip = uuid::Uuid::new_v4().as_u128() % 100_000;
    for _ in 0..skip {
        let _ = looptake_core::uuid_v4(world.entropy.as_ref());
    }
    world.context.publisher = Arc::new(client);
    world.context.sleeper = Arc::new(TokioSleeper);
    let owner = world.sign_up("vicevox-test@example.test").await;
    let connected = world
        .post_session(
            &owner.session,
            "/api/session/accounts/vicevox",
            json!({
                "apiKey": key.expose(), "accountIds": [selected.id]
            }),
        )
        .await;
    assert_eq!(connected.status, 200, "connect refused");
    let account = &connected.data()[0];
    assert_eq!(account["vicevoxPlatform"], selected.platform);
    let account_id = account["id"].as_str().expect("account id").to_owned();
    let looptake_key = world
        .mint_key(&owner.session, &["posts:write", "posts:read"])
        .await;
    let url = "https://cdn.looptake.test/vicevox-private.mp4";
    world.remote_media.insert(url, bytes);
    let time = world.now() + chrono::TimeDelta::minutes(5);
    let created = world
        .post(
            &looptake_key,
            "/api/v1/posts",
            json!({
                "videoUrl": url,
                "selectedAccounts": { "vicevox": [account_id] },
                "caption": caption,
                "schedule": "scheduled",
                "scheduledTime": time.to_rfc3339(),
                "perPlatform": { "vicevox": { "visibility": "private" } }
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = post_id(&created);
    let path = format!("/api/v1/posts/{post}");
    assert_eq!(
        all_settled(&world.run_kind(JobKind::MediaIngest, 1).await),
        Ok(())
    );
    assert!(world.run_kind(JobKind::Publish, 1).await.is_empty());
    world.advance(chrono::TimeDelta::minutes(5));
    let publish = world.run_kind(JobKind::Publish, 1).await;
    assert_eq!(publish.len(), 1);
    println!("publish={publish:?}");
    for _ in 0..6 {
        let detail = world.get(&looptake_key, &path).await;
        let data = detail.data();
        if data["status"] == "posted" {
            let target = &data["targets"][0];
            println!(
                "posted_id={} url={}",
                target["platformPostId"], target["postUrl"]
            );
            let url = target["postUrl"].as_str().expect("post URL");
            let credentials =
                looptake_providers::AccountCredentials::new(key.clone(), selected.id.to_string())
                    .expect("credentials");
            let reader = ViceVox::new(Arc::new(looptake_core::SystemClock)).expect("client");
            match looptake_providers::SocialPlatform::fetch_insights(&reader, &credentials, url)
                .await
            {
                Ok(insights) => println!(
                    "metrics views={:?} likes={:?} comments={:?} shares={:?}",
                    insights.views, insights.likes, insights.comments, insights.shares
                ),
                Err(error) => println!("metrics error={error}"),
            }
            return;
        }
        assert!(data["status"] == "publishing", "{}", detail.body());
        world.advance(chrono::TimeDelta::minutes(5));
        world.run_kind(JobKind::Publish, 1).await;
    }
    panic!("the private test action did not finish");
}
