//! The production job end to end on the in-memory store: every stage, the gates, a failed
//! frame and the one automatic re-shoot.

use looptake_core::ChatTask;
use looptake_core::production::cast::ElementKind;
use looptake_core::production::qa;
use looptake_core::production::{Brief, Gate, NewProduction, Output, template};
use looptake_db::lab::ItemStatus;

use super::*;
use crate::harness::{Harness, job, team, workspace};
use crate::jobs::{JobKind, dispatch};

const PRODUCTION: Uuid = Uuid::from_u128(0x900);
const MIRA: Uuid = Uuid::from_u128(0x901);

fn seed(h: &Harness, gates: Vec<(Stage, Gate)>) {
    let mut production = Production::new(
        NewProduction {
            id: PRODUCTION,
            workspace_id: workspace(),
            series_id: None,
            episode: None,
            title: "The note in the dryer".to_owned(),
            template: template::get("micro-drama").expect("template"),
            brief: Brief {
                idea: "A nurse finds a note in a dryer at 3 a.m.".to_owned(),
                ..Brief::default()
            },
            aspect: None,
            seconds: Some(20),
            language: "en".to_owned(),
            look: None,
            camera: None,
            draft: true,
            cast: vec![MIRA],
            gates,
        },
        h.now(),
    )
    .expect("a production");
    production.stages.run(Stage::Script, None).expect("queued");
    h.store.seed_production(team(), production);
    h.store.seed_element(
        team(),
        workspace(),
        CastMember {
            element: MIRA,
            kind: ElementKind::Character,
            name: "Mira".to_owned(),
            description: "A nurse in her thirties, blue scrubs, yellow scarf.".to_owned(),
            image_url: Some("https://cdn.looptake.com/mira.png".to_owned()),
            voice: None,
            sheet: None,
        },
    );
    h.chat.push_json(
        ChatTask::ScriptWriting,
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
        }),
    );
    h.chat.push_json(
        ChatTask::LabPlanning,
        json!({ "shots": [
            { "scene": 1, "description": "Mira at the dryer.", "camera": "push-in", "seconds": 4,
              "cast": ["Mira"], "lines": [1], "framePrompt": "Mira at an open dryer.",
              "videoPrompt": "She pulls out a note.", "videoModel": "kwaivgi/kling-v3.0-std" },
            { "scene": 1, "description": "The owner in the door.", "camera": "", "seconds": 3,
              "cast": ["Owner"], "lines": [2], "framePrompt": "An old man in a doorway.",
              "videoPrompt": "He steps in.", "videoModel": "kwaivgi/kling-v3.0-std" },
            { "scene": 2, "description": "She runs.", "camera": "handheld-drift", "seconds": 5,
              "cast": ["Mira"], "lines": [3], "framePrompt": "A wet street at night.",
              "videoPrompt": "She runs past.", "videoModel": "kwaivgi/kling-v3.0-std" }
        ]}),
    );
    h.remote_media
        .insert_suffix(".mp3", b"ID3\x04rest".to_vec());
}

fn look(ticks: u32) -> Job {
    job(
        JobKind::ProductionAdvance,
        Some(team()),
        json!({ "productionId": PRODUCTION, "ticks": ticks }),
    )
}

fn production(h: &Harness) -> Production {
    h.store.production_row(PRODUCTION).expect("the production")
}

/// Settle every running take's item as made.
fn make_takes(h: &Harness) {
    for take in production(h).takes {
        let Some(item) = take.item_id.filter(|_| take.state == StepState::Running) else {
            continue;
        };
        let (ext, kind, seconds) = match take.purpose {
            Purpose::Sheet | Purpose::Frame => ("png", "image", None),
            Purpose::Video => ("mp4", "video", Some(4.2)),
            Purpose::Voice => ("mp3", "audio", Some(1.5)),
            Purpose::Music => ("mp3", "audio", Some(30.0)),
        };
        h.store.with_lab_item_mut(item, |row| {
            row.status = ItemStatus::Succeeded;
            row.outputs = json!([{
                "url": format!("https://cdn.looptake.com/{item}.{ext}"),
                "kind": kind,
                "seconds": seconds,
            }]);
        });
    }
}

async fn run_until_settled(h: &Harness) {
    for tick in 0..40 {
        dispatch(&h.context, &look(tick)).await.expect("a look");
        make_takes(h);
        let made = production(h);
        if made.stages.active().is_none()
            && !made
                .takes
                .iter()
                .any(looptake_core::production::take::Take::is_open)
        {
            return;
        }
    }
    panic!("the production never settled: {:?}", production(h).stages);
}

#[tokio::test]
async fn a_production_runs_from_the_brief_to_a_reviewed_render() {
    let h = Harness::new();
    seed(
        &h,
        Stage::ALL
            .iter()
            .map(|stage| (*stage, Gate::Auto))
            .collect(),
    );
    run_until_settled(&h).await;
    let made = production(&h);
    let statuses: Vec<Status> = made.stages.all().iter().map(|state| state.status).collect();
    assert_eq!(
        statuses,
        vec![
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Done,
            Status::Waiting,
        ],
        "{:?}",
        made.stages
    );
    assert_eq!(
        made.status(),
        looptake_core::production::ProductionStatus::Done
    );
    let count = |purpose: Purpose| made.takes.iter().filter(|t| t.purpose == purpose).count();
    assert_eq!(
        count(Purpose::Sheet),
        1,
        "the owner the Director added gets a sheet"
    );
    assert_eq!(count(Purpose::Frame), 3);
    assert_eq!(count(Purpose::Video), 3);
    assert_eq!(count(Purpose::Voice), 3);
    assert_eq!(count(Purpose::Music), 1);
    // The video of shot 1 started from its chosen frame, and its frame carried Mira's sheet.
    let board = made.storyboard.as_ref().expect("a storyboard");
    let frame = made
        .take(board.shots[0].frame.expect("a frame"))
        .expect("take");
    assert_eq!(
        frame.run.params["references"],
        json!(["https://cdn.looptake.com/mira.png"])
    );
    let video = made
        .take(board.shots[0].take.expect("a video"))
        .expect("take");
    assert_eq!(video.run.params["firstFrame"], json!(frame.url()));
    // The owner's sheet became his picture, and he is in the library now.
    let owner = made
        .cast
        .iter()
        .find(|m| m.name == "Owner")
        .expect("the owner");
    assert!(owner.image_url.is_some());
    assert!(
        h.store
            .element_rows()
            .iter()
            .any(|m| m.element == owner.element)
    );
    let timeline = made.timeline.as_ref().expect("a cut");
    assert_eq!(timeline.clips.len(), 3);
    assert_eq!(timeline.voice.len(), 3);
    assert!(timeline.music.is_some());
    let output = made.output.as_ref().expect("a render");
    assert_eq!(output.duration_ms, timeline.duration_ms());
    assert!(output.srt_url.is_some());
    let review = made.review.as_ref().expect("a review");
    assert!(
        review
            .checks
            .iter()
            .any(|check| check.kind == qa::CheckKind::Variety)
    );
    // Every take ran as a Lab item.
    assert_eq!(h.store.enqueued_of("lab.item").len(), made.takes.len());
    // The script and the storyboard plan count on the team's plan, at their receipts.
    assert_eq!(
        h.store.records(),
        vec![
            (team(), "production.script".to_owned(), 2_000),
            (team(), "production.storyboard".to_owned(), 2_000),
        ]
    );
}

/// Use up the month of a team on Free.
fn use_up(h: &Harness) {
    h.store.set_used(team(), 750_000, h.now());
}

#[tokio::test]
async fn a_used_up_month_stops_the_script_before_any_model_call() {
    let h = Harness::new();
    h.store.seed_team(team(), h.now());
    use_up(&h);
    seed(&h, vec![]);
    dispatch(&h.context, &look(0)).await.expect("a look");
    let made = production(&h);
    let script = made.stages.get(Stage::Script);
    assert_eq!(script.status, Status::Failed);
    assert_eq!(script.error.as_deref(), Some(OUT_OF_CREDITS));
    assert_eq!(h.chat.call_count(), 0, "no model was asked");
    assert!(h.store.records().is_empty());
}

#[tokio::test]
async fn a_used_up_month_stops_the_storyboard_plan() {
    let h = Harness::new();
    h.store.seed_team(team(), h.now());
    seed(
        &h,
        vec![(Stage::Script, Gate::Auto), (Stage::Cast, Gate::Approve)],
    );
    run_until_settled(&h).await;
    let mut made = production(&h);
    assert_eq!(made.stages.get(Stage::Cast).status, Status::Approval);
    made.stages.approve(Stage::Cast).expect("approved");
    h.store.seed_production(team(), made);
    use_up(&h);
    dispatch(&h.context, &look(0)).await.expect("a look");
    let made = production(&h);
    let storyboard = made.stages.get(Stage::Storyboard);
    assert_eq!(storyboard.status, Status::Failed);
    assert_eq!(storyboard.error.as_deref(), Some(OUT_OF_CREDITS));
    assert!(h.chat.call_for(ChatTask::LabPlanning).is_none());
}

#[tokio::test]
async fn a_video_to_remake_is_read_and_counted_once_when_the_script_is_tried_again() {
    const URL: &str = "https://www.tiktok.com/@a/video/1";
    let h = Harness::new();
    h.sources.insert(looptake_providers::SourceMeta {
        url: URL.to_owned(),
        caption: Some("I tried this for 30 days".to_owned()),
        ..Default::default()
    });
    h.chat.push_json(
        ChatTask::ScriptWriting,
        json!({
            "hookPattern": "I tried X for N days",
            "beats": ["Challenge", "Result"],
            "pacing": "Fast",
            "format": "listicle",
            "onScreenText": "Big captions",
            "lengthS": 30,
            "whyItWorks": "Promise then payoff."
        }),
    );
    h.chat.push_json_error(
        ChatTask::ScriptWriting,
        looptake_providers::ProviderError::RateLimited {
            provider: "fake-chat",
            retry_after: None,
            message: "slow down".to_owned(),
        },
    );
    seed(&h, vec![(Stage::Script, Gate::Approve)]);
    let mut made = production(&h);
    made.brief.reference_url = Some(URL.to_owned());
    h.store.seed_production(team(), made);

    let error = dispatch(&h.context, &look(0))
        .await
        .expect_err("the model refused the script");
    assert!(error.is_retriable(), "{error:?}");
    assert!(production(&h).brief.reference.is_some(), "the read is kept");
    dispatch(&h.context, &look(0)).await.expect("a look");
    assert_eq!(
        production(&h).stages.get(Stage::Script).status,
        Status::Approval
    );
    let features: Vec<String> = h.store.records().into_iter().map(|row| row.1).collect();
    assert_eq!(features, ["production.reference", "production.script"]);
}

#[tokio::test]
async fn an_approval_gate_stops_the_production_until_a_person_approves() {
    let h = Harness::new();
    seed(&h, vec![(Stage::Script, Gate::Approve)]);
    run_until_settled(&h).await;
    let made = production(&h);
    assert_eq!(made.stages.get(Stage::Script).status, Status::Approval);
    assert_eq!(made.stages.get(Stage::Cast).status, Status::Waiting);
    assert!(
        made.takes.is_empty(),
        "nothing is spent before the script is approved"
    );
    assert!(made.script.is_some());
}

#[tokio::test]
async fn a_failed_frame_fails_the_storyboard_and_names_the_shot() {
    let h = Harness::new();
    seed(
        &h,
        Stage::ALL
            .iter()
            .map(|stage| (*stage, Gate::Auto))
            .collect(),
    );
    for tick in 0..20 {
        dispatch(&h.context, &look(tick)).await.expect("a look");
        let made = production(&h);
        for take in made
            .takes
            .iter()
            .filter(|take| take.state == StepState::Running)
        {
            let item = take.item_id.expect("an item");
            let fail = take.purpose == Purpose::Frame
                && take.owner == made.storyboard.as_ref().expect("board").shots[1].id;
            h.store.with_lab_item_mut(item, |row| {
                if fail {
                    row.status = ItemStatus::Failed;
                    row.error = Some("The model refused the prompt.".to_owned());
                } else {
                    row.status = ItemStatus::Succeeded;
                    row.outputs = json!([{ "url": format!("https://cdn.looptake.com/{item}.png"), "kind": "image" }]);
                }
            });
        }
        if production(&h).stages.get(Stage::Storyboard).status == Status::Failed {
            break;
        }
    }
    let made = production(&h);
    let storyboard = made.stages.get(Stage::Storyboard);
    assert_eq!(storyboard.status, Status::Failed);
    assert_eq!(
        storyboard.error.as_deref(),
        Some("Shot 2: The model refused the prompt.")
    );
    assert_eq!(
        made.status(),
        looptake_core::production::ProductionStatus::Failed
    );
}

/// The bytes of a render that can be read.
const MP4: &[u8] = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2mp41";

#[tokio::test]
async fn a_used_up_month_leaves_the_file_checks_of_the_review() {
    const RENDER: &str = "https://cdn.looptake.com/render.mp4";
    let h = Harness::new();
    let mut gates: Vec<(Stage, Gate)> = Stage::ALL
        .iter()
        .map(|stage| (*stage, Gate::Auto))
        .collect();
    gates.push((Stage::Edit, Gate::Approve));
    seed(&h, gates);
    run_until_settled(&h).await;
    // The render is given: the review is what this test runs.
    let mut made = production(&h);
    let timeline = made.timeline.as_ref().expect("a cut");
    made.output = Some(Output {
        video_url: RENDER.to_owned(),
        poster_url: None,
        duration_ms: timeline.duration_ms(),
        content_hash: "render".to_owned(),
        srt_url: None,
        vtt_url: None,
        stems: Vec::new(),
    });
    h.remote_media.insert(RENDER, MP4.to_vec());
    made.stages.approve(Stage::Edit).expect("approved");
    made.stages.complete(Stage::Render);
    made.stages.run(Stage::Review, None).expect("queued");
    h.store.seed_production(team(), made);
    h.store.seed_team(team(), h.now());
    use_up(&h);
    dispatch(&h.context, &look(0)).await.expect("a look");

    let made = production(&h);
    assert_eq!(made.stages.get(Stage::Review).status, Status::Done);
    assert!(!made.review.as_ref().expect("a review").checks.is_empty());
    assert!(h.chat.call_for(ChatTask::SafetyReview).is_none());
}

#[tokio::test]
async fn a_shot_the_look_finds_broken_is_made_again_once() {
    let h = Harness::new();
    let mut gates: Vec<(Stage, Gate)> = Stage::ALL
        .iter()
        .map(|stage| (*stage, Gate::Auto))
        .collect();
    gates.push((Stage::Render, Gate::Approve));
    seed(&h, gates);
    run_until_settled(&h).await;
    let mut made = production(&h);
    assert_eq!(made.stages.get(Stage::Render).status, Status::Approval);
    let render = made.output.as_ref().expect("a render").video_url.clone();
    h.remote_media.insert(&render, MP4.to_vec());
    h.chat.push_json(
        ChatTask::SafetyReview,
        json!({ "issues": [{ "frame": 1, "kind": "anatomy", "detail": "Six fingers on her hand." }] }),
    );
    made.stages.set_gate(Stage::Render, Gate::Auto);
    made.stages.approve(Stage::Render).expect("approved");
    h.store.seed_production(team(), made);
    run_until_settled(&h).await;

    // The second render has no file to read here, so only the first look asks the model.
    let counted: Vec<_> = h
        .store
        .records()
        .into_iter()
        .filter(|row| row.1 == "production.review")
        .collect();
    assert_eq!(
        counted,
        vec![(team(), "production.review".to_owned(), 2_000)]
    );
    let made = production(&h);
    let board = made.storyboard.as_ref().expect("a storyboard");
    let first = board.shots[0].id;
    let review = made.review.as_ref().expect("a review");
    assert_eq!(review.retaken, vec![first], "the shot is made again once");
    let videos: Vec<&looptake_core::production::take::Take> = made
        .takes
        .iter()
        .filter(|take| take.purpose == Purpose::Video && take.owner == first)
        .collect();
    assert_eq!(videos.len(), 2);
    assert_eq!(
        board.shots[0].take,
        Some(videos[1].id),
        "the new take is used"
    );
    assert_eq!(
        made.status(),
        looptake_core::production::ProductionStatus::Done,
        "{:?}",
        made.stages
    );
    // The second look found nothing, so nothing is made a third time.
    assert!(
        review
            .checks
            .iter()
            .all(|check| check.kind != qa::CheckKind::Anatomy || check.passed)
    );
}
