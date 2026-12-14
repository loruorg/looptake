//! The router's rules, one test each, against fake adapters.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use looptake_core::{
    Capability, ChatRequest, ChatTask, ConnectionId, ConnectionRecord, ConnectionScope,
    ConnectionSource, ModelRole, ProviderConfig, ProviderKind, RouteRecord, TeamId,
};
use uuid::Uuid;

use super::*;
use crate::chat::ChatProvider;
use crate::error::ProviderError;
use crate::lab::{LabProvider, LabRequest};
use crate::speech::{SpeechProvider, SpeechRequest};
use crate::video::{VideoJobSpec, VideoProvider};

const SEEDANCE: &str = "bytedance/seedance-2.0-mini";

fn id(n: u128) -> ConnectionId {
    ConnectionId::from_uuid(Uuid::from_u128(n))
}

fn team(n: u128) -> TeamId {
    TeamId::from_uuid(Uuid::from_u128(1_000 + n))
}

fn record(n: u128, kind: ProviderKind, position: i32) -> ConnectionRecord {
    ConnectionRecord {
        id: id(n),
        scope: ConnectionScope::Instance,
        kind,
        label: format!("{kind} {n}"),
        base_url: None,
        secret_sealed: None,
        key_hint: None,
        settings: serde_json::json!({}),
        enabled: true,
        position,
        source: ConnectionSource::Settings,
    }
}

struct Setup {
    router: Arc<Router>,
    adapters: BTreeMap<ConnectionId, Arc<FakeAdapter>>,
}

impl Setup {
    /// A router over `config`, each connection on a fake: the one given for it, else a fake that
    /// serves everything its kind can.
    fn new(config: &ProviderConfig, given: Vec<(u128, FakeAdapter)>) -> Self {
        let mut given: BTreeMap<ConnectionId, FakeAdapter> = given
            .into_iter()
            .map(|(n, adapter)| (id(n), adapter))
            .collect();
        let factory = Arc::new(FakeFactory::new());
        let mut adapters = BTreeMap::new();
        for connection in &config.connections {
            let adapter = Arc::new(
                given
                    .remove(&connection.id)
                    .unwrap_or_else(|| FakeAdapter::new(connection.kind)),
            );
            factory.insert(connection.id, Arc::clone(&adapter));
            adapters.insert(connection.id, adapter);
        }
        let router = Arc::new(Router::new(factory as Arc<dyn AdapterFactory>));
        router.load(config);
        Self { router, adapters }
    }

    fn gateway(&self, team: Option<TeamId>) -> Gateway {
        Gateway::new(Arc::clone(&self.router), team)
    }

    fn calls(&self, n: u128) -> Vec<String> {
        self.adapters[&id(n)].calls()
    }
}

fn video(model: &str) -> LabRequest {
    LabRequest {
        model: model.to_owned(),
        prompt: "a fox".to_owned(),
        ..LabRequest::default()
    }
}

#[test]
fn routes_run_team_first_then_by_position_and_an_admin_priority_wins() {
    let mut own = record(3, ProviderKind::Fal, 9);
    own.scope = ConnectionScope::Team(team(1));
    let config = ProviderConfig {
        connections: vec![
            record(1, ProviderKind::OpenRouter, 0),
            record(2, ProviderKind::Fal, 1),
            own,
        ],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(&config, Vec::new());
    let order = |team| -> Vec<ConnectionId> {
        setup
            .router
            .routes(SEEDANCE, team)
            .iter()
            .map(|route| route.connection.id)
            .collect()
    };
    assert_eq!(order(None), [id(1), id(2)]);
    assert_eq!(order(Some(team(1))), [id(3), id(1), id(2)]);
    assert_eq!(
        order(Some(team(2))),
        [id(1), id(2)],
        "another team's key is not ours"
    );

    let reordered = ProviderConfig {
        routes: vec![RouteRecord {
            model_id: SEEDANCE.to_owned(),
            connection_id: id(2),
            priority: -1,
            upstream: Some("bytedance/seedance-2.0/mini".to_owned()),
            enabled: true,
        }],
        ..config.clone()
    };
    setup.router.load(&reordered);
    let routes = setup.router.routes(SEEDANCE, None);
    assert_eq!(routes[0].connection.id, id(2));
    assert_eq!(routes[0].upstream, "bytedance/seedance-2.0/mini");

    let off = ProviderConfig {
        routes: vec![RouteRecord {
            model_id: SEEDANCE.to_owned(),
            connection_id: id(1),
            priority: 0,
            upstream: None,
            enabled: false,
        }],
        ..config
    };
    setup.router.load(&off);
    assert_eq!(order(None), [id(2)], "a route turned off is skipped");
}

#[test]
fn a_model_the_provider_no_longer_lists_is_not_offered() {
    let config = ProviderConfig {
        connections: vec![record(1, ProviderKind::OpenRouter, 0)],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(&config, Vec::new());
    assert!(setup.router.available("kwaivgi/kling-v3.0-std", None));
    let mut live = LiveModels::default();
    live.insert(Capability::Video, [SEEDANCE.to_owned()]);
    setup.router.set_live(id(1), live);
    assert!(!setup.router.available("kwaivgi/kling-v3.0-std", None));
    assert!(setup.router.available(SEEDANCE, None));
    assert!(
        setup.router.available("openai/gpt-image-2", None),
        "the image list is unknown"
    );
}

#[tokio::test]
async fn a_failure_another_provider_can_fix_falls_over_and_the_job_stays_with_its_owner() {
    let config = ProviderConfig {
        connections: vec![
            record(1, ProviderKind::OpenRouter, 0),
            record(2, ProviderKind::Fal, 1),
        ],
        ..ProviderConfig::default()
    };
    let first = FakeAdapter::new(ProviderKind::OpenRouter);
    first.fail_next(ProviderError::Unavailable {
        provider: "openrouter",
        status: 503,
        message: "down".to_owned(),
    });
    let setup = Setup::new(
        &config,
        vec![(1, first), (2, FakeAdapter::new(ProviderKind::Fal))],
    );
    let gateway = setup.gateway(None);
    let job = gateway
        .submit_video(&video(SEEDANCE))
        .await
        .expect("ran on fal");
    assert_eq!(
        JobHandle::parse(job.as_str()),
        JobHandle::on(id(2), "job-1"),
        "the job names the connection that took it"
    );
    let state = gateway.poll_video(&job).await.expect("polled on fal");
    assert_eq!(state.outputs, 1);
    assert!(
        setup
            .calls(2)
            .iter()
            .any(|call| call.contains("poll:job-1"))
    );
    assert!(!setup.calls(1).iter().any(|call| call.contains("poll")));
}

#[tokio::test]
async fn a_refusal_or_a_timeout_never_falls_over() {
    for error in [
        ProviderError::ContentRefused {
            provider: "openrouter",
            reason: "no".to_owned(),
        },
        ProviderError::Timeout {
            provider: "openrouter",
            timeout: Duration::from_secs(1),
        },
        ProviderError::Rejected {
            provider: "openrouter",
            status: 422,
            code: None,
            message: "bad input".to_owned(),
        },
    ] {
        let config = ProviderConfig {
            connections: vec![
                record(1, ProviderKind::OpenRouter, 0),
                record(2, ProviderKind::Fal, 1),
            ],
            ..ProviderConfig::default()
        };
        let first = FakeAdapter::new(ProviderKind::OpenRouter);
        first.fail_next(error.clone());
        let setup = Setup::new(
            &config,
            vec![(1, first), (2, FakeAdapter::new(ProviderKind::Fal))],
        );
        let got = setup
            .gateway(None)
            .submit_video(&video(SEEDANCE))
            .await
            .expect_err("stops at the first provider");
        assert_eq!(got, error);
        assert!(setup.calls(2).is_empty(), "never paid twice: {error:?}");
    }
}

#[tokio::test]
async fn a_job_on_a_team_key_is_marked_so_it_is_not_billed_to_the_plan() {
    let mut own = record(3, ProviderKind::Fal, 0);
    own.scope = ConnectionScope::Team(team(1));
    let config = ProviderConfig {
        connections: vec![record(1, ProviderKind::OpenRouter, 0), own],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(&config, Vec::new());
    let mut images = video("google/gemini-3.1-flash-image");
    images.count = Some(1);
    let theirs = setup
        .gateway(Some(team(1)))
        .generate_images(&images)
        .await
        .expect("images");
    assert!(theirs.team_owned);
    let ours = setup
        .gateway(Some(team(2)))
        .generate_images(&images)
        .await
        .expect("images");
    assert!(!ours.team_owned);

    let job = setup
        .gateway(Some(team(1)))
        .submit_video(&video(SEEDANCE))
        .await
        .expect("job");
    let state = setup
        .gateway(Some(team(1)))
        .poll_video(&job)
        .await
        .expect("poll");
    assert!(state.team_owned);
}

#[tokio::test]
async fn a_model_with_no_route_is_a_terminal_configuration_error() {
    let setup = Setup::new(&ProviderConfig::default(), Vec::new());
    let error = setup
        .gateway(None)
        .submit_video(&video(SEEDANCE))
        .await
        .expect_err("nothing serves it");
    assert_eq!(error, NO_ROUTE);
    assert!(error.releases_usage());
    let unknown = setup
        .gateway(None)
        .submit_video(&video("someone/else"))
        .await
        .expect_err("not in the catalog");
    assert!(matches!(unknown, ProviderError::Config(_)));
}

#[tokio::test]
async fn chat_runs_on_the_connection_that_serves_the_role_model() {
    let config = ProviderConfig {
        connections: vec![
            record(1, ProviderKind::Anthropic, 0),
            record(2, ProviderKind::OpenRouter, 1),
        ],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(
        &config,
        vec![(
            1,
            FakeAdapter::new(ProviderKind::Anthropic).serving(&["anthropic/claude-sonnet-5.5"]),
        )],
    );
    let gateway = setup.gateway(None);
    let request = ChatRequest::new(ChatTask::ScriptWriting).with_user("go");
    let reply = gateway.complete(&request).await.expect("chat");
    assert_eq!(reply.model, "anthropic/claude-sonnet-5.5");
    assert!(setup.calls(1).iter().any(|call| call.contains("chat:")));

    let fast = ChatRequest::new(ChatTask::AngleMining).with_user("go");
    gateway.complete(&fast).await.expect("chat");
    assert!(
        setup
            .calls(2)
            .iter()
            .any(|call| call.contains("claude-haiku-5.5")),
        "the fast model is not on the first connection, so it runs on the second"
    );
}

#[test]
fn a_role_uses_the_admin_choice_then_the_preferred_model_then_any_served_model() {
    let config = ProviderConfig {
        connections: vec![record(1, ProviderKind::Fal, 0)],
        defaults: vec![(ModelRole::Video, "google/veo-3.1".to_owned())],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(
        &config,
        vec![(
            1,
            FakeAdapter::new(ProviderKind::Fal).serving(&[
                "google/veo-3.1",
                "alibaba/wan-3.0",
                "hexgrad/kokoro-82m",
            ]),
        )],
    );
    assert_eq!(
        setup.router.model_for(ModelRole::Video, None).as_deref(),
        Some("google/veo-3.1")
    );
    assert_eq!(
        setup
            .router
            .model_for(ModelRole::MotionClone, None)
            .as_deref(),
        Some("alibaba/wan-3.0"),
        "the first preferred model with a route"
    );
    assert_eq!(
        setup.router.model_for(ModelRole::Speech, None).as_deref(),
        Some("hexgrad/kokoro-82m")
    );
    assert_eq!(setup.router.model_for(ModelRole::Image, None), None);
    assert_eq!(
        setup.router.model_for(ModelRole::Chat, None),
        None,
        "fal has no chat"
    );
}

#[tokio::test]
async fn a_studio_clip_runs_on_the_video_role_and_its_output_is_fetched_through_the_owner() {
    let config = ProviderConfig {
        connections: vec![record(1, ProviderKind::OpenRouter, 0)],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(&config, Vec::new());
    let gateway = setup.gateway(None);
    let job = gateway
        .submit(&VideoJobSpec::TextToClip {
            prompt: "a fox".to_owned(),
            ratio: looptake_core::Ratio::R9x16,
            duration_s: 15,
        })
        .await
        .expect("submitted");
    let state = gateway.poll(&job).await.expect("polled");
    let url = state.video_url().expect("a clip").to_owned();
    let bytes = gateway.fetch_output(&url).await.expect("fetched");
    assert!(bytes.is_some(), "the output needs our key");
    assert!(setup.calls(1).iter().any(|call| call.contains(&format!(
        "submit:{}",
        looptake_core::catalog::DEFAULT_VIDEO_MODEL
    ))));
    let stitch = gateway
        .submit(&VideoJobSpec::Stitch {
            clips: vec!["a".to_owned(), "b".to_owned()],
            ratio: looptake_core::Ratio::R9x16,
            duration_s: 10,
        })
        .await
        .expect_err("the worker joins clips");
    assert!(matches!(stitch, ProviderError::Unsupported { .. }));
}

#[tokio::test]
async fn a_voice_over_has_word_timings() {
    let config = ProviderConfig {
        connections: vec![record(1, ProviderKind::OpenRouter, 0)],
        ..ProviderConfig::default()
    };
    let setup = Setup::new(&config, Vec::new());
    let model = setup
        .router
        .model_for(ModelRole::Speech, None)
        .expect("a speech model");
    let output = setup
        .gateway(None)
        .synthesize(&SpeechRequest::new(
            model,
            "sarah",
            "en-US",
            "Stop scrolling now.",
        ))
        .await
        .expect("spoken");
    assert_eq!(output.words.len(), 3);
    output.validate().expect("renderable timings");
}
