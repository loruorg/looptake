//! A Lab plan from Run to its post, through the real job runner: the API checks the plan and
//! queues its first `lab.chain` job, the worker starts each step on the last one's output, the
//! `lab.item` jobs run on the fake models, and the post step schedules the post.

use chrono::TimeDelta;
use looptake_e2e::World;
use serde_json::{Value, json};

const IMAGE_MODEL: &str = "black-forest-labs/flux.2-klein-4b";
const VIDEO_MODEL: &str = "bytedance/seedance-2.5";

async fn drive(world: &World) {
    for _ in 0..12 {
        world.drain(40).await;
        world.advance(TimeDelta::seconds(31));
    }
}

#[tokio::test]
async fn a_plan_animates_a_picture_and_schedules_the_post() {
    let world = World::new();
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
    let tiktok = world.connect_account(workspace, "tiktok", "@bottles");
    let at = world.now() + TimeDelta::days(1);
    let posts_before = world.get(&key, "/api/v1/posts").await.data();

    let started = world
        .post(
            &key,
            "/api/v1/lab/chains",
            json!({
                "title": "Bottle, animated and posted",
                "steps": [
                    { "tool": "image", "from": [], "settings": {
                        "prompt": "An orange bottle on a hot bench at a desert bus stop.",
                        "models": [IMAGE_MODEL],
                        "aspectRatio": "9:16",
                    } },
                    { "tool": "video", "from": [1], "settings": {
                        "prompt": "The bottle sweats in the heat; a hand lifts it.",
                        "models": [VIDEO_MODEL],
                        "seconds": 5,
                        "aspectRatio": "9:16",
                        "draft": true,
                    } },
                    { "tool": "post", "from": [2], "settings": {
                        "accounts": [tiktok],
                        "at": at.to_rfc3339(),
                        "caption": "Cold water, hot bench.",
                        "hashtags": ["water"],
                    } },
                ],
            }),
        )
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    let id = started.data()["id"].as_str().expect("an id").to_owned();
    // Run made no post: the post step waits for its video.
    assert_eq!(world.get(&key, "/api/v1/posts").await.data(), posts_before);

    drive(&world).await;
    let chain = world
        .get(&key, &format!("/api/v1/lab/chains/{id}"))
        .await
        .data();
    assert_eq!(chain["status"], "succeeded", "{chain}");
    let steps = chain["steps"].as_array().expect("steps");
    assert!(
        steps.iter().all(|step| step["status"] == "succeeded"),
        "{chain}"
    );

    // The picture the first step made is the video's first frame.
    let picture = steps[0]["result"]["url"].as_str().expect("a picture");
    let run = world
        .get(
            &key,
            &format!(
                "/api/v1/lab/runs/{}",
                steps[1]["runId"].as_str().expect("a run")
            ),
        )
        .await
        .data();
    assert_eq!(run["params"]["firstFrame"], picture, "{run}");

    // The post step made one scheduled post with the plan's words, on the TikTok `ViceVox` account.
    let post_id = chain["postId"].as_str().expect("a post");
    assert_eq!(steps[2]["postId"], chain["postId"]);
    let post = world
        .get(&key, &format!("/api/v1/posts/{post_id}"))
        .await
        .data();
    assert_eq!(post["caption"], "Cold water, hot bench.", "{post}");
    let targets: Vec<&Value> = post["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .collect();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0]["accountId"], json!(tiktok));
    assert_eq!(targets[0]["platform"], "vicevox");
    assert!(
        world
            .dead_letters()
            .iter()
            .all(|(kind, _)| kind != "lab.chain")
    );
}

#[tokio::test]
async fn a_wrong_step_is_refused_at_run_and_holds_nothing() {
    let world = World::new();
    let account = world.sign_up("owner@bottles.example").await;
    let key = world
        .mint_key(&account.session, &["generations:write", "generations:read"])
        .await;
    let before = world.used(account.team);

    // A caption on an image is refused at Run, before anything starts.
    let refused = world
        .post(
            &key,
            "/api/v1/lab/chains",
            json!({
                "title": "Wrong",
                "steps": [
                    { "tool": "image", "from": [], "settings": { "prompt": "A bottle.", "models": [IMAGE_MODEL] } },
                    { "tool": "caption", "from": [1], "settings": {} },
                ],
            }),
        )
        .await;
    assert_eq!(refused.status, 400);
    assert!(
        refused.body()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("Step 2: ")),
        "{}",
        refused.body()
    );
    assert_eq!(world.used(account.team), before);
}
