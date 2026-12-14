use super::*;
use bytes::Bytes;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ACCOUNT: &str = "0199d509-98af-7a36-9728-f5ec6871cc2a";
const WORKSPACE: &str = "0199d509-98af-7a36-9728-f5ec6871cc2b";
const MEDIA: &str = "0199d509-98af-7a36-9728-f5ec6871cc2c";
const ACTION: &str = "0199d509-98af-7a36-9728-f5ec6871cc2d";
const POST: &str = "https://www.tiktok.com/@test/video/123";

fn account_fixture() -> Value {
    json!({
        "id": ACCOUNT, "workspace_id": WORKSPACE, "platform": "tiktok", "handle": "test",
        "display_name": "Test account", "label": null, "status": "active",
        "actions": ["post", "read_post"],
    })
}

async fn client(server: &MockServer) -> ViceVox {
    let account = format!("/v1/accounts/{ACCOUNT}");
    Mock::given(method("GET"))
        .and(path(account))
        .respond_with(ResponseTemplate::new(200).set_body_json(account_fixture()))
        .mount(server)
        .await;
    ViceVox {
        base: server.uri(),
        ..ViceVox::new(Arc::new(looptake_core::SystemClock)).expect("client")
    }
}

#[tokio::test]
async fn discovers_accounts_with_a_publish_grant() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    Mock::given(method("GET")).and(path("/v1/me"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"workspace_grants": [
            {"workspace_id": WORKSPACE, "permissions": ["content_read", "content_write", "content_publish"]},
            {"workspace_id": ACCOUNT, "permissions": ["content_read"]},
        ]}))).mount(&server).await;
    let mut unsupported_account = account_fixture();
    unsupported_account["platform"] = json!("slack");
    Mock::given(method("GET"))
        .and(path(format!("/v1/workspaces/{WORKSPACE}/accounts")))
        .and(query_param("status", "active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "accounts": [account_fixture(), unsupported_account],
            "next_cursor": null
        })))
        .expect(1)
        .mount(&server)
        .await;
    let accounts = client
        .accounts(&ApiKey::new("test-key").expect("key"))
        .await
        .expect("accounts");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].platform, "tiktok");
}

fn credentials() -> AccountCredentials {
    AccountCredentials::new(ApiKey::new("test-key").expect("key"), ACCOUNT).expect("credentials")
}

fn video_request() -> PublishRequest {
    let mut request = PublishRequest::new(
        "tiktok",
        UploadSource {
            data: Bytes::from_static(b"test video"),
            mime: "video/mp4".to_owned(),
        },
        "A caption",
    )
    .with_privacy(Visibility::Private);
    request.idempotency_key = Some("looptake-test".to_owned());
    request
}

fn queued() -> ResponseTemplate {
    ResponseTemplate::new(202).set_body_json(json!({
        "id": ACTION, "status": "queued", "result": null, "error": null,
    }))
}

#[tokio::test]
async fn stages_the_upload_then_posts_and_reads_the_result() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    let media_path = format!("/v1/workspaces/{WORKSPACE}/media");
    Mock::given(method("POST"))
        .and(path(&media_path))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "outcome": "upload_required",
            "asset": {"id": MEDIA, "status": "uploading"},
            "upload_url": format!("{}/video", server.uri()),
            "required_headers": {"content-type": "video/mp4"},
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/video"))
        .and(header("content-type", "video/mp4"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{media_path}/{MEDIA}/finalize")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": MEDIA, "status": "ready"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/v1/accounts/{ACCOUNT}/actions")))
        .and(header("idempotency-key", "looptake-test"))
        .and(body_json(json!({
            "type": "post", "text": "A caption", "media": [MEDIA],
            "visibility": "private", "allow_duplicate": true,
        })))
        .respond_with(queued())
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/v1/actions/{ACTION}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": ACTION, "status": "succeeded", "error": null,
            "result": {"type": "created", "url": POST, "id": "123"},
        })))
        .expect(1)
        .mount(&server)
        .await;

    let staged = client
        .stage(&credentials(), video_request())
        .await
        .expect("staged");
    assert_eq!(
        staged.staged,
        Some(StagedMedia {
            id: MEDIA.to_owned(),
            platform: "tiktok".to_owned()
        })
    );
    // The post sends no second upload: the mocks above each expect one call.
    let started = client
        .publish(&credentials(), &staged)
        .await
        .expect("queued");
    assert_eq!(started.state, PublishState::Pending);
    assert_eq!(started.handle.as_str(), ACTION);

    let finished = client
        .poll_publish_status(&credentials(), &started.handle)
        .await
        .expect("result");
    assert_eq!(finished.state, PublishState::Published);
    assert_eq!(finished.permalink.as_deref(), Some(POST));
    assert_eq!(finished.remote_id.as_deref(), Some("123"));
}

#[tokio::test]
async fn an_archived_copy_of_the_video_is_restored() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    let media_path = format!("/v1/workspaces/{WORKSPACE}/media");
    let version = "2026-11-29T10:00:00.123456Z";
    Mock::given(method("POST"))
        .and(path(&media_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "outcome": "already_present",
            "asset": {"id": MEDIA, "status": "archived", "updated_at": version},
            "duplicate": {"matched_on": "checksum_sha256", "archived": true},
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{media_path}/{MEDIA}/restore")))
        .and(query_param("expected_updated_at", version))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": MEDIA, "status": "ready"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let staged = client
        .stage(&credentials(), video_request())
        .await
        .expect("staged");
    assert_eq!(staged.staged.map(|media| media.id), Some(MEDIA.to_owned()));
}

#[tokio::test]
async fn a_refusal_carries_the_reason_from_vicevox() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    Mock::given(method("POST"))
        .and(path(format!("/v1/accounts/{ACCOUNT}/actions")))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "type": "https://vicevox.com/problems/invalid-input", "title": "Invalid input",
            "status": 422, "code": "invalid_input",
            "detail": "TikTok does not schedule a private post.",
        })))
        .expect(1)
        .mount(&server)
        .await;
    let mut request = video_request();
    request.staged = Some(StagedMedia {
        id: MEDIA.to_owned(),
        platform: "tiktok".to_owned(),
    });
    let error = client
        .publish(&credentials(), &request)
        .await
        .expect_err("refused");
    assert!(
        matches!(
            &error,
            ProviderError::Rejected { status: 422, code: Some(code), message, .. }
                if code == "invalid_input" && message == "TikTok does not schedule a private post."
        ),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_failed_post_request_is_sent_again_with_the_same_key() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    let actions = format!("/v1/accounts/{ACCOUNT}/actions");
    // The first try is lost, the second meets the key while it is still in use.
    Mock::given(method("POST"))
        .and(path(&actions))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(&actions))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "status": 409, "code": "conflict", "detail": "The key is in use.",
        })))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(&actions))
        .and(header("idempotency-key", "looptake-test"))
        .respond_with(queued())
        .with_priority(3)
        .expect(1)
        .mount(&server)
        .await;
    let mut request = video_request();
    request.staged = Some(StagedMedia {
        id: MEDIA.to_owned(),
        platform: "tiktok".to_owned(),
    });
    let started = client
        .publish(&credentials(), &request)
        .await
        .expect("queued on the third try");
    assert_eq!(started.handle.as_str(), ACTION);
}

#[tokio::test]
async fn metrics_come_from_one_read_of_the_post() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    let actions = format!("/v1/accounts/{ACCOUNT}/actions");
    Mock::given(method("POST"))
        .and(path(&actions))
        .and(body_json(json!({
            "type": "read_post", "target": POST, "replies": 0, "wait": 90, "max_age": 3600,
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": ACTION, "status": "succeeded", "error": null,
            "result": {"type": "post", "replies": [], "item": {
                "url": POST, "views": "1.2K", "counts": {"views": 1200, "likes": 3, "replies": 0, "reposts": null},
            }},
        })))
        .expect(1)
        .mount(&server)
        .await;
    let counts = client
        .fetch_insights(&credentials(), POST)
        .await
        .expect("metrics");
    assert_eq!(counts.views, Some(1200));
    assert_eq!(counts.likes, Some(3));
    assert_eq!(counts.comments, Some(0));
    assert_eq!(counts.shares, None);
    assert_eq!(counts.saves, None);
}

#[tokio::test]
async fn a_read_that_runs_past_the_wait_is_a_timeout() {
    let server = MockServer::start().await;
    let client = client(&server).await;
    Mock::given(method("POST"))
        .and(path(format!("/v1/accounts/{ACCOUNT}/actions")))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({
            "id": ACTION, "status": "running", "result": null, "error": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let error = client
        .fetch_insights(&credentials(), POST)
        .await
        .expect_err("still running");
    assert!(error.is_retriable(), "{error:?}");
}

#[test]
fn reports_an_action_failure_with_its_id() {
    let action: Action = serde_json::from_value(json!({
        "id": ACTION, "status": "failed", "result": null,
        "error": {"code": "signed_out", "message": "Sign in again."},
    }))
    .expect("action");
    let receipt = action.receipt();
    assert_eq!(receipt.state, PublishState::Failed);
    assert_eq!(
        receipt.error,
        Some(format!(
            "ViceVox action {ACTION}: signed_out. Sign in again."
        ))
    );
}

#[test]
fn each_network_gets_only_the_fields_it_takes() {
    let request = PublishRequest::new("tiktok", UploadSource::pending(), "A caption")
        .with_title("t".repeat(150))
        .with_cover_timestamp_ms(1_500)
        .with_interaction(super::super::Interaction {
            disable_comment: true,
            disable_duet: true,
            disable_stitch: false,
        })
        .with_declarations(looptake_core::Declarations {
            made_for_kids: Some(false),
            branded_content: Some(true),
            brand_organic: Some(false),
            ai_generated: Some(true),
            contains_synthetic_media: Some(false),
        });
    let body = |network: &str| post_body(network, &request, MEDIA).expect("body");

    let tiktok = body("tiktok");
    assert_eq!(tiktok["title"], Value::Null);
    assert_eq!(tiktok["cover_at"], json!(1.5));
    assert_eq!(tiktok["allow_comments"], json!(false));
    assert_eq!(tiktok["allow_reuse"], json!(false));
    assert_eq!(tiktok["paid_partnership"], json!(true));
    assert_eq!(tiktok["own_brand"], json!(false));
    assert_eq!(tiktok["ai_generated"], json!(true));
    assert_eq!(tiktok["made_for_kids"], Value::Null);

    let youtube = body("youtube");
    // A written title goes whole; the API refuses one over YouTube's limit before this.
    assert_eq!(youtube["title"], json!("t".repeat(150)));
    assert_eq!(youtube["made_for_kids"], json!(false));
    assert_eq!(youtube["ai_generated"], json!(false), "YouTube's AI label");
    for absent in [
        "cover_at",
        "allow_comments",
        "allow_reuse",
        "paid_partnership",
        "own_brand",
    ] {
        assert_eq!(youtube[absent], Value::Null, "{absent}");
    }

    assert_eq!(body("reddit")["title"], json!("t".repeat(150)));
    let x = body("x");
    for absent in [
        "title",
        "cover_at",
        "ai_generated",
        "made_for_kids",
        "allow_comments",
    ] {
        assert_eq!(x[absent], Value::Null, "{absent}");
    }
    for (network, field, sent) in [
        ("pinterest", Field::Title, true),
        ("instagram", Field::Title, false),
        ("instagram", Field::Cover, true),
        ("instagram", Field::Interaction, false),
        ("youtube", Field::AiGenerated, false),
        ("youtube", Field::SyntheticMedia, true),
    ] {
        assert_eq!(sends(network, field), sent, "{network} {field:?}");
    }
}
