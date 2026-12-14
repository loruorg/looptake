//! A short plan on cheap live models: the real planner writes it, a real video model makes the
//! clip, `ffmpeg` reframes it, and the post step schedules a post on the fake `ViceVox`. The rest of
//! the product is in memory; our bucket's files reach the next step through the fake fetcher, as
//! the CDN would serve them.
//!
//! Ignored: it spends real money (a few cents). Run it with an `OpenRouter` key:
//! `LOOPTAKE_OPENROUTER_API_KEY=… cargo test -p looptake-e2e --test lab_chains_live -- --ignored
//! --nocapture`.

use std::sync::Arc;
use std::time::Duration;

use chrono::TimeDelta;
use looptake_e2e::World;
use serde_json::{Value, json};

/// How long the live models get before the test gives up.
const PATIENCE: Duration = Duration::from_mins(8);

/// Hand every finished take in our bucket to the fake fetcher, as the CDN would serve it.
fn serve_outputs(world: &World) {
    for item in world.store.lab_item_rows() {
        for output in item.outputs.as_array().into_iter().flatten() {
            let Some(url) = output["url"].as_str() else {
                continue;
            };
            if let Ok(parsed) = url::Url::parse(url)
                && let Ok(bytes) = world.objects.resolve_presigned(&parsed)
            {
                world.remote_media.insert(url, bytes.to_vec());
            }
        }
    }
}

#[tokio::test]
#[ignore = "spends real money: the planner and a video model on OpenRouter"]
async fn a_short_plan_runs_on_cheap_live_models() {
    let http = looptake_providers::default_client_builder()
        .build()
        .expect("an HTTP client");
    let transport =
        looptake_providers::HttpTransport::new(http, Arc::new(looptake_core::OsEntropy));
    let builder = looptake_providers::Builder::new(
        transport,
        looptake_providers::Sealer::new(&[9_u8; looptake_providers::APP_KEY_BYTES]),
    );
    let environment = looptake_providers::gateway::environment_connection(
        &builder,
        &looptake_core::OsEntropy,
        |name| std::env::var(name).ok(),
    )
    .expect("sealed")
    .expect("LOOPTAKE_OPENROUTER_API_KEY is set");
    let router = Arc::new(looptake_providers::Router::new(Arc::new(builder)));
    router.load(&looptake_core::ProviderConfig {
        connections: vec![environment],
        ..looptake_core::ProviderConfig::default()
    });
    let gateway = Arc::new(looptake_providers::Gateway::new(router, None));
    let chat: Arc<dyn looptake_providers::ChatProvider> = Arc::clone(&gateway) as _;
    let lab: Arc<dyn looptake_providers::LabProvider> = gateway;

    let mut world = World::new();
    world.state.chat = chat;
    world.app = looptake_api::routes::router(world.state.clone());
    world.context.lab_models = lab;
    world.context.sleeper = Arc::new(looptake_worker::TokioSleeper);
    let scratch = std::env::temp_dir().join(format!("lt-chain-live-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch dir");
    world.context.clipper = Arc::new(looptake_render::FfmpegClipTool::new("ffmpeg", &scratch));

    let account = world.sign_up("owner@bottles.example").await;
    let key = world
        .mint_key(
            &account.session,
            &[
                "generations:write",
                "generations:read",
                "posts:write",
                "posts:read",
            ],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    world.connect_account(workspace, "tiktok", "@bottles");

    // The Brief, live, streamed as the Lab asks for it: the planner has 150 seconds.
    let request = axum::http::Request::builder()
        .method("POST")
        .uri("/api/v1/lab/brief")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("accept", "application/x-ndjson")
        .body(axum::body::Body::from(
            json!({ "messages": [{ "role": "user", "content":
                "Plan this in one plan card: a 2 to 3 second draft video of an orange water bottle \
                 sweating on a park bench, 480p, on Grok Imagine Video 1.5 Lite (x-ai/grok-imagine-video-1.5-lite); then reframe it to \
                 9:16, cropped; then post it to my TikTok account tomorrow at 18:00 UTC. Keep the \
                 whole plan under $0.20."
            }] })
            .to_string(),
        ))
        .expect("a request");
    let response = tower::ServiceExt::oneshot(world.app.clone(), request)
        .await
        .expect("an answer");
    assert_eq!(response.status(), 200);
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .expect("the stream")
        .to_bytes();
    let lines: Vec<Value> = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    for line in lines.iter().filter(|line| line["type"] == "step") {
        println!("step: {}", line["label"]);
    }
    let answer = lines.last().cloned().unwrap_or_default();
    assert_eq!(answer["type"], "done", "{answer}");
    println!("reply: {}", answer["reply"]);
    println!("tools: {}", answer["toolCalls"]);
    let card = answer["actions"]
        .as_array()
        .and_then(|cards| cards.iter().find(|card| card["type"] == "plan"))
        .cloned()
        .unwrap_or_else(|| panic!("no plan card: {answer}"));
    println!(
        "plan: {}",
        serde_json::to_string_pretty(&card).unwrap_or_default()
    );
    assert!(
        card["estimateUsd"].as_f64().is_some_and(|usd| usd <= 0.2),
        "{card}"
    );

    // Run it, as the plan card's button does.
    let steps: Vec<Value> = card["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(|step| json!({ "tool": step["tool"], "from": step["from"], "settings": step["settings"] }))
        .collect();
    let started = world
        .post(
            &key,
            "/api/v1/lab/chains",
            json!({ "title": card["title"], "sources": card["sources"], "steps": steps }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    let id = started.data()["id"].as_str().expect("an id").to_owned();

    let deadline = tokio::time::Instant::now() + PATIENCE;
    let chain = loop {
        world.drain(40).await;
        serve_outputs(&world);
        let chain = world
            .get(&key, &format!("/api/v1/lab/chains/{id}"))
            .await
            .data();
        if chain["status"] != "running" || tokio::time::Instant::now() > deadline {
            break chain;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
        world.advance(TimeDelta::seconds(31));
    };
    println!(
        "chain: {}",
        serde_json::to_string_pretty(&chain).unwrap_or_default()
    );
    let _ = std::fs::remove_dir_all(&scratch);
    assert_eq!(chain["status"], "succeeded", "{chain}");
    assert!(chain["postId"].is_string());
    for item in world.store.lab_item_rows() {
        println!(
            "{} {}: receipt ${:?}, billed {:?} of {} held",
            item.model, item.status, item.provider_usd, item.cost_micros, item.reserved_micros
        );
    }
    assert_eq!(
        world.publisher.publishes().len(),
        0,
        "nothing reached ViceVox"
    );
}
