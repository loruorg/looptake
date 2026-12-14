//! A production from its brief to a posted render, through the real job runner: the API makes it
//! and queues its first look, the worker's Director writes the script and the shots (on the fake
//! model), every frame, shot, line, track and cast sheet runs as a Lab take on the fake models,
//! the edit is assembled, the renderer draws it, the review checks it, and publish posts it.

use chrono::TimeDelta;
use looptake_core::ChatTask;
use looptake_e2e::World;
use serde_json::{Value, json};

async fn drive(world: &World) {
    for _ in 0..30 {
        world.drain(60).await;
        world.advance(TimeDelta::seconds(31));
    }
}

fn script() -> Value {
    json!({
        "logline": "A nurse finds a note meant for someone else.",
        "scenes": [
            { "heading": "Night. A laundromat.", "summary": "Mira finds a note.",
              "beats": ["The dryer stops."],
              "lines": [
                { "speaker": "Mira", "text": "Whose is this?", "direction": "whispers" },
                { "speaker": "Owner", "text": "Put that back.", "direction": "" }
              ] },
            { "heading": "Night. The street.", "summary": "She runs.", "beats": ["She runs."],
              "lines": [{ "speaker": "Narrator", "text": "She never found out.", "direction": "" }] }
        ],
        "newCast": [{ "name": "Owner", "kind": "character", "description": "An old man in a grey cardigan." }]
    })
}

fn shots() -> Value {
    json!({ "shots": [
        { "scene": 1, "description": "Mira at the dryer.", "camera": "push-in", "seconds": 2,
          "cast": ["Mira"], "lines": [1], "framePrompt": "Mira at an open dryer.",
          "videoPrompt": "She pulls out a note.", "videoModel": "kwaivgi/kling-v3.0-std" },
        { "scene": 1, "description": "The owner in the door.", "camera": "", "seconds": 3,
          "cast": ["Owner"], "lines": [2], "framePrompt": "An old man in a doorway.",
          "videoPrompt": "He steps in.", "videoModel": "kwaivgi/kling-v3.0-std" },
        { "scene": 2, "description": "She runs.", "camera": "handheld-drift", "seconds": 2,
          "cast": ["Mira"], "lines": [3], "framePrompt": "A wet street at night.",
          "videoPrompt": "She runs past.", "videoModel": "kwaivgi/kling-v3.0-std" }
    ]})
}

#[tokio::test]
async fn a_production_runs_from_its_brief_to_a_posted_render() {
    let world = World::new();
    let account = world.sign_up("owner@dryer.example").await;
    let key = world
        .mint_key(
            &account.session,
            &[
                "generations:write",
                "generations:read",
                "assets:read",
                "assets:write",
                "posts:write",
                "posts:read",
            ],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@dryer");

    let mira = world
        .post(
            &key,
            "/api/v1/elements",
            json!({
                "kind": "character",
                "name": "Mira",
                "subject": "synthetic",
                "description": "A nurse in her thirties, blue scrubs, yellow scarf.",
                "images": [{ "url": "https://cdn.looptake.com/ref/mira.png", "view": "sheet" }],
            }),
        )
        .await;
    assert_eq!(mira.status, 201, "{}", mira.body());
    let mira = mira.data()["id"].clone();

    world.chat.push_json(ChatTask::ScriptWriting, script());
    world.chat.push_json(ChatTask::LabPlanning, shots());
    // Every stage goes on by itself but the edit, which waits so the test can serve the sound
    // files the fake fetcher does not know.
    let gates: serde_json::Map<String, Value> = [
        "script",
        "cast",
        "storyboard",
        "shots",
        "sound",
        "edit",
        "render",
        "review",
    ]
    .iter()
    .map(|stage| {
        let gate = if *stage == "edit" { "approve" } else { "auto" };
        ((*stage).to_owned(), json!(gate))
    })
    .collect();
    let made = world
        .post(
            &key,
            "/api/v1/productions",
            json!({
                "title": "The note in the dryer",
                "template": "micro-drama",
                "idea": "A night-shift nurse finds a note in a dryer at 3 a.m.",
                "seconds": 20,
                "draft": true,
                "cast": [mira],
                "gates": gates,
            }),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body());
    let id = made.data()["id"].as_str().expect("an id").to_owned();

    drive(&world).await;
    let waiting = world
        .get(&key, &format!("/api/v1/productions/{id}/timeline"))
        .await
        .data();
    let timeline = &waiting["timeline"];
    let sounds = timeline["voice"]
        .as_array()
        .expect("voice")
        .iter()
        .map(|clip| clip["src"].clone())
        .chain(std::iter::once(timeline["music"]["src"].clone()));
    for src in sounds {
        world.remote_media.insert(
            src.as_str().expect("a file"),
            b"ID3\x04\0\0\0\0\0\x21rest".to_vec(),
        );
    }
    let approved = world
        .post(
            &key,
            &format!("/api/v1/productions/{id}/stages/edit/approve"),
            json!({}),
        )
        .await;
    assert_eq!(approved.status, 202, "{}", approved.body());
    drive(&world).await;
    let production = world
        .get(&key, &format!("/api/v1/productions/{id}"))
        .await
        .data();
    assert_eq!(production["status"], "done", "{production}");
    let stages: Vec<&str> = production["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .map(|stage| stage["status"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        stages,
        vec![
            "done", "done", "done", "done", "done", "done", "done", "done", "done", "waiting"
        ],
        "{production}"
    );
    let takes = production["takes"].as_array().expect("takes");
    let count = |purpose: &str| {
        takes
            .iter()
            .filter(|take| take["purpose"] == purpose)
            .count()
    };
    assert_eq!(
        (
            count("sheet"),
            count("frame"),
            count("video"),
            count("voice"),
            count("music")
        ),
        (1, 3, 3, 3, 1),
        "{production}"
    );
    assert!(
        takes.iter().all(|take| take["status"] == "succeeded"),
        "{production}"
    );
    // Every take is a Lab run the customer can find in the Lab history.
    let run = world
        .get(
            &key,
            &format!(
                "/api/v1/lab/runs/{}",
                takes[0]["runId"].as_str().expect("a run")
            ),
        )
        .await;
    assert_eq!(run.status, 200);
    // The owner the Director added is in the cast library now, with his sheet as his picture.
    let elements = world.get(&key, "/api/v1/elements").await.data();
    assert!(
        elements
            .as_array()
            .expect("elements")
            .iter()
            .any(|element| element["name"] == "Owner" && element["cover"].is_string()),
        "{elements}"
    );

    let timeline = world
        .get(&key, &format!("/api/v1/productions/{id}/timeline"))
        .await
        .data();
    assert_eq!(
        timeline["timeline"]["clips"].as_array().map(Vec::len),
        Some(3)
    );
    // The fake speech model says every line in a minute, so only the first fits the cut.
    assert!(
        timeline["timeline"]["voice"]
            .as_array()
            .is_some_and(|voice| !voice.is_empty())
    );
    let export = world
        .get(&key, &format!("/api/v1/productions/{id}/export"))
        .await
        .data();
    assert!(export["videoUrl"].is_string(), "{export}");
    assert!(export["srtUrl"].is_string(), "{export}");
    let stems: Vec<&str> = export["stems"]
        .as_array()
        .expect("stems")
        .iter()
        .filter_map(|stem| stem["track"].as_str())
        .collect();
    assert_eq!(stems, vec!["voice", "music"], "{export}");
    assert_eq!(export["durationMs"], timeline["durationMs"]);

    let posted = world
        .post(
            &key,
            &format!("/api/v1/productions/{id}/publish"),
            json!({ "accounts": [tiktok], "caption": "Whose note is it?", "hashtags": ["microdrama"] }),
        )
        .await;
    assert_eq!(posted.status, 202, "{}", posted.body());
    assert_eq!(posted.data()["status"], "published");
    let post_id = posted.data()["postId"].as_str().expect("a post").to_owned();
    let post = world
        .get(&key, &format!("/api/v1/posts/{post_id}"))
        .await
        .data();
    assert_eq!(post["caption"], "Whose note is it?", "{post}");
    assert!(
        world
            .dead_letters()
            .iter()
            .all(|(kind, _)| kind != "production.advance"),
        "{:?}",
        world.dead_letters()
    );
}
