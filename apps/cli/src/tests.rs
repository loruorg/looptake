//! End-to-end tests: real argv, a scripted transport, and the two streams captured apart.
//!
//! They drive [`crate::app::run`], because callers depend on the exit code and on what lands on
//! stdout versus stderr.

use std::sync::Arc;

use chrono::TimeZone as _;
use looptake_core::FixedClock;
use serde_json::{Value, json};

use crate::app::{Context, run};
use crate::config::MapEnv;
use crate::exit::Exit;
use crate::http::testing::{FakeTransport, RecordingSleeper, Reply};
use crate::output::Buffer;
use crate::values::testing::FakeInput;

const KEY: &str = "lt_test_cli000000000000000000000000";
const BASE: &str = "https://api.test/api/v1";

struct Harness {
    ctx: Context,
    stdout: Arc<Buffer>,
    stderr: Arc<Buffer>,
    transport: Arc<FakeTransport>,
    sleeper: Arc<RecordingSleeper>,
}

fn at_noon() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc
        .with_ymd_and_hms(2026, 8, 12, 12, 0, 0)
        .single()
        .expect("a real instant")
}

fn harness(replies: Vec<Reply>) -> Harness {
    harness_with(
        replies,
        &[("LOOPTAKE_API_KEY", KEY), ("LOOPTAKE_API_BASE", BASE)],
        FakeInput::default(),
    )
}

fn harness_with(replies: Vec<Reply>, env: &[(&str, &str)], input: FakeInput) -> Harness {
    let clock = Arc::new(FixedClock::new(at_noon()));
    let transport = Arc::new(FakeTransport::new(replies));
    let sleeper = Arc::new(RecordingSleeper::new(clock.clone()));
    let stdout = Arc::new(Buffer::default());
    let stderr = Arc::new(Buffer::default());
    Harness {
        ctx: Context {
            transport: transport.clone(),
            sleeper: sleeper.clone(),
            clock,
            // `XDG_CONFIG_HOME` points nowhere on purpose: never read the developer's own stored
            // key, or a test passes on a laptop and fails in CI.
            env: Arc::new(MapEnv::new(env)),
            input: Arc::new(input),
            stdout: stdout.clone(),
            stderr: stderr.clone(),
        },
        stdout,
        stderr,
        transport,
        sleeper,
    }
}

impl Harness {
    async fn run(&self, argv: &[&str]) -> Exit {
        run(
            argv.iter().map(|token| (*token).to_owned()).collect(),
            &self.ctx,
        )
        .await
    }

    fn out(&self) -> String {
        self.stdout.contents()
    }

    fn err(&self) -> String {
        self.stderr.contents()
    }

    /// stdout, parsed. Fails the test if anything else is on stdout.
    fn envelope(&self) -> Value {
        let raw = self.out();
        serde_json::from_str(&raw)
            .unwrap_or_else(|err| panic!("stdout must be exactly one JSON value ({err}): {raw:?}"))
    }

    fn sent(&self) -> Vec<crate::http::WireRequest> {
        self.transport.requests()
    }

    fn header(&self, index: usize, name: &str) -> Option<String> {
        self.sent().get(index).and_then(|request| {
            request
                .headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        })
    }
}

fn ok(data: &Value) -> Reply {
    Reply::ok(json!({"success": true, "data": data}))
}

fn fail(status: u16, kind: &str) -> Reply {
    Reply::status(
        status,
        json!({"success": false, "error": {"type": kind, "message": "nope"}}),
    )
}

// ─────────────────────────── the two-stream contract ───────────────────────────

#[tokio::test]
async fn json_prints_the_envelope_and_nothing_else_on_stdout() {
    let h = harness(vec![ok(
        &json!({"team": {"name": "Northwind"}, "usage": {"balance": {"used": 275, "total": 2200, "left": 1925}}}),
    )]);
    let exit = h.run(&["whoami", "--json", "--verbose"]).await;

    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.envelope()["data"]["team"]["name"], json!("Northwind"));
    // --verbose chatter exists, and it is all on stderr.
    assert!(
        h.err().contains("GET https://api.test/api/v1/me"),
        "{}",
        h.err()
    );
}

#[tokio::test]
async fn a_failure_prints_the_error_envelope_on_stdout_and_maps_to_an_exit_code() {
    for (status, kind, expected) in [
        (401, "unauthorized", Exit::Auth),
        (403, "forbidden_scope", Exit::Auth),
        (404, "not_found", Exit::NotFound),
        (409, "conflict", Exit::Conflict),
        (402, "usage_limit_reached", Exit::UsageLimit),
        (400, "invalid_input", Exit::Usage),
        (500, "internal_error", Exit::Failure),
    ] {
        let h = harness(vec![fail(status, kind)]);
        let exit = h
            .run(&["posts", "get", "post_1", "--json", "--retries", "0"])
            .await;
        assert_eq!(exit, expected, "{kind}");
        let envelope = h.envelope();
        assert_eq!(envelope["success"], json!(false));
        assert_eq!(envelope["error"]["type"], json!(kind));
    }
}

#[tokio::test]
async fn the_human_table_goes_to_stdout_and_pagination_is_reported() {
    let h = harness(vec![Reply::ok(json!({
        "success": true,
        "data": [
            {"id": "post_1", "status": "scheduled", "caption": "one"},
            {"id": "post_2", "status": "posted", "caption": "two"},
        ],
        "pagination": {"total": 2, "page": 1, "limit": 20, "pages": 1},
    }))]);
    let exit = h.run(&["posts", "list", "--limit", "20"]).await;

    assert_eq!(exit, Exit::Ok);
    let out = h.out();
    assert!(out.contains("post_1"), "{out}");
    assert!(out.contains("page 1/1, 2 total"), "{out}");
    assert_eq!(
        h.sent().first().expect("one request").url,
        "https://api.test/api/v1/posts?limit=20"
    );
}

// ─────────────────────────── idempotency ───────────────────────────

#[tokio::test]
async fn a_paid_post_carries_a_derived_idempotency_key_that_is_stable() {
    let argv = &[
        "content",
        "character-swap",
        "--video-url",
        "https://cdn.example/aisle.mp4",
        "--character",
        "https://cdn.example/mara.jpg",
        "--json",
    ];

    let first = harness(vec![Reply::status(
        202,
        json!({"success": true, "data": {"contentId": "cnt_1", "renderStatus": "pending"}}),
    )]);
    assert_eq!(first.run(argv).await, Exit::Ok);
    let key = first.header(0, "Idempotency-Key").expect("a key");
    assert!(key.starts_with("ob-cli-"), "{key}");

    // Same command, another run: the same key, because nothing ambient goes into it.
    let second = harness(vec![Reply::status(
        202,
        json!({"success": true, "data": {"contentId": "cnt_1"}}),
    )]);
    assert_eq!(second.run(argv).await, Exit::Ok);
    assert_eq!(second.header(0, "Idempotency-Key"), Some(key.clone()));

    // A different argument is a different thing to create.
    let third = harness(vec![Reply::status(
        202,
        json!({"success": true, "data": {}}),
    )]);
    let mut changed = argv.to_vec();
    changed[3] = "https://cdn.example/other.mp4";
    assert_eq!(third.run(&changed).await, Exit::Ok);
    assert_ne!(third.header(0, "Idempotency-Key"), Some(key));
}

#[tokio::test]
async fn an_explicit_idempotency_key_wins_and_a_read_carries_none() {
    let h = harness(vec![Reply::status(
        202,
        json!({"success": true, "data": {}}),
    )]);
    h.run(&[
        "content",
        "ranking",
        "--prompt",
        "five mistakes",
        "--idempotency-key",
        "mine-2026-08",
    ])
    .await;
    assert_eq!(
        h.header(0, "Idempotency-Key").as_deref(),
        Some("mine-2026-08")
    );

    let read = harness(vec![ok(&json!({"id": "post_1", "status": "posted"}))]);
    read.run(&["posts", "get", "post_1"]).await;
    assert_eq!(read.header(0, "Idempotency-Key"), None);
}

// ─────────────────────────── waiting ───────────────────────────

#[tokio::test]
async fn wait_polls_a_202_to_a_terminal_state_and_keeps_stdout_clean() {
    let h = harness(vec![
        Reply::status(
            202,
            json!({"success": true, "data": {"contentId": "cnt_1", "renderStatus": "pending"}}),
        ),
        ok(&json!({"id": "cnt_1", "renderStatus": "rendering"})),
        ok(
            &json!({"id": "cnt_1", "renderStatus": "ready", "media": [{"url": "https://cdn/x.mp4"}]}),
        ),
    ]);
    let exit = h
        .run(&[
            "content",
            "talking-head",
            "--script",
            "Three numbers.",
            "--wait",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.envelope()["data"]["renderStatus"], json!("ready"));
    assert_eq!(h.sent().len(), 3);
    assert_eq!(h.sent()[1].url, "https://api.test/api/v1/content/cnt_1");
    assert!(h.err().contains("waiting for the render"), "{}", h.err());
    // The poll schedule backs off rather than hammering the rate limit.
    assert_eq!(h.sleeper.waits(), vec![2000, 3200]);
}

#[tokio::test]
async fn wait_exits_one_when_the_job_finishes_in_a_failed_state() {
    let h = harness(vec![
        Reply::status(
            202,
            json!({"success": true, "data": {"contentId": "cnt_1", "renderStatus": "pending"}}),
        ),
        ok(&json!({"id": "cnt_1", "renderStatus": "failed"})),
    ]);
    let exit = h
        .run(&[
            "content",
            "listicle",
            "--prompt",
            "five things",
            "--wait",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Failure);
    // The envelope is still the final resource: a caller that exits 1 still gets told why.
    assert_eq!(h.envelope()["data"]["renderStatus"], json!("failed"));
    assert!(
        h.err().contains("finished in a failed state"),
        "{}",
        h.err()
    );
}

#[tokio::test]
async fn wait_gives_up_with_exit_eight_and_says_the_job_is_still_running() {
    let h = harness(vec![
        Reply::status(
            202,
            json!({"success": true, "data": {"contentId": "cnt_1", "renderStatus": "pending"}}),
        ),
        ok(&json!({"id": "cnt_1", "renderStatus": "rendering"})),
    ]);
    let exit = h
        .run(&[
            "content",
            "ask-me-anything",
            "--prompt",
            "why",
            "--wait",
            "--timeout",
            "10",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Timeout);
    assert_eq!(h.envelope()["error"]["type"], json!("internal_error"));
    assert!(h.err().contains("still running"), "{}", h.err());
}

#[tokio::test]
async fn wait_refuses_to_block_on_a_post_scheduled_next_month() {
    let h = harness(vec![Reply::status(
        201,
        json!({"success": true, "data": {
            "id": "post_1",
            "status": "scheduled",
            "scheduledTime": "2026-09-12T12:00:00Z",
        }}),
    )]);
    let exit = h
        .run(&[
            "posts",
            "create",
            "--suggestion-id",
            "gen_1",
            "--vicevox",
            "acc_1",
            "--wait",
            "--json",
        ])
        .await;

    // Refusing is not a failure: the post was created exactly as asked.
    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.sent().len(), 1, "nothing may be polled");
    assert!(h.err().contains("not waiting"), "{}", h.err());
    assert_eq!(h.envelope()["data"]["id"], json!("post_1"));
}

#[tokio::test]
async fn content_download_waits_by_polling_through_the_409_that_starts_the_render() {
    let h = harness(vec![
        fail(409, "conflict"),
        fail(409, "conflict"),
        ok(&json!({"contentId": "cnt_1", "url": "https://cdn/x.mp4"})),
    ]);
    let exit = h
        .run(&["content", "download", "cnt_1", "--wait", "--json"])
        .await;

    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.envelope()["data"]["url"], json!("https://cdn/x.mp4"));
    assert_eq!(h.sent().len(), 3);
    assert!(h.err().contains("render in progress"), "{}", h.err());

    // Without --wait, a 409 is what it says it is.
    let plain = harness(vec![fail(409, "conflict")]);
    assert_eq!(
        plain.run(&["content", "download", "cnt_1", "--json"]).await,
        Exit::Conflict
    );
}

#[tokio::test]
async fn a_post_that_is_already_terminal_is_not_polled_at_all() {
    let h = harness(vec![ok(&json!({"id": "post_1", "status": "posted"}))]);
    let exit = h.run(&["posts", "get", "post_1", "--wait", "--json"]).await;
    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.sent().len(), 1);
    assert_eq!(h.sleeper.waits(), Vec::<u64>::new());
}

// ─────────────────────────── local refusals ───────────────────────────

#[tokio::test]
async fn required_parameters_are_enforced_locally_before_a_request_is_spent() {
    let h = harness(vec![ok(&json!({}))]);
    let exit = h
        .run(&["posts", "create", "--vicevox", "acc_1", "--json"])
        .await;

    assert_eq!(exit, Exit::Usage);
    assert_eq!(h.sent().len(), 0, "a local refusal must cost no round trip");
    assert_eq!(h.envelope()["error"]["type"], json!("invalid_input"));
}

#[tokio::test]
async fn an_unknown_command_is_a_usage_error_and_help_is_not() {
    let h = harness(vec![ok(&json!({}))]);
    assert_eq!(h.run(&["nonsense"]).await, Exit::Usage);

    let help = harness(vec![ok(&json!({}))]);
    assert_eq!(help.run(&["--help"]).await, Exit::Ok);
    assert!(help.out().contains("Exit codes:"), "{}", help.out());

    // A bare group name is a question, not a mistake.
    let group = harness(vec![ok(&json!({}))]);
    assert_eq!(group.run(&["posts"]).await, Exit::Ok);
    assert!(group.out().contains("create"), "{}", group.out());

    let unknown_sub = harness(vec![ok(&json!({}))]);
    assert_eq!(unknown_sub.run(&["posts", "nonsense"]).await, Exit::Usage);
}

#[tokio::test]
async fn a_usage_error_under_json_still_leaves_stdout_parseable() {
    let h = harness(vec![ok(&json!({}))]);
    let exit = h.run(&["generate", "--count", "99", "--json"]).await;
    assert_eq!(exit, Exit::Usage);
    assert_eq!(h.envelope()["error"]["type"], json!("invalid_input"));
    assert_eq!(h.sent().len(), 0);
}

#[tokio::test]
async fn no_key_anywhere_is_exit_three_and_sends_nothing() {
    let h = harness_with(
        vec![ok(&json!({}))],
        &[
            ("LOOPTAKE_API_BASE", BASE),
            ("XDG_CONFIG_HOME", "/nonexistent"),
        ],
        FakeInput::default(),
    );
    let exit = h.run(&["whoami", "--json"]).await;
    assert_eq!(exit, Exit::Auth);
    assert_eq!(h.sent().len(), 0);
    assert_eq!(h.envelope()["error"]["type"], json!("unauthorized"));
}

// ─────────────────────────── flags that change the request ───────────────────────────

#[tokio::test]
async fn dry_run_sends_nothing_and_shows_the_derived_key() {
    let h = harness(vec![ok(&json!({}))]);
    let exit = h
        .run(&[
            "influencers",
            "render",
            "inf_1",
            "--script",
            "Three numbers decide your reorder point.",
            "--duration",
            "12",
            "--dry-run",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Ok);
    assert_eq!(h.sent().len(), 0);
    let data = h.envelope()["data"].clone();
    assert_eq!(data["dryRun"], json!(true));
    assert_eq!(data["method"], json!("POST"));
    assert_eq!(
        data["url"],
        json!("https://api.test/api/v1/influencers/inf_1/videos")
    );
    assert_eq!(data["body"]["duration"], json!(12));
    assert!(
        data["headers"]["Idempotency-Key"]
            .as_str()
            .unwrap_or_default()
            .starts_with("ob-cli-"),
        "{data}"
    );
    // The key is shown redacted. A dry run is the command people paste into an issue.
    let authorization = data["headers"]["Authorization"]
        .as_str()
        .unwrap_or_default();
    assert!(authorization.contains('…'), "{authorization}");
    assert!(!authorization.contains(KEY), "{authorization}");
}

#[tokio::test]
async fn a_no_flag_turns_a_boolean_off() {
    let h = harness(vec![Reply::status(
        202,
        json!({"success": true, "data": {}}),
    )]);
    h.run(&[
        "content",
        "grid-video",
        "--prompt",
        "four ways",
        "--no-mention-business",
    ])
    .await;
    let body: Value = serde_json::from_str(
        h.sent()
            .first()
            .expect("one request")
            .body
            .as_deref()
            .unwrap_or("null"),
    )
    .expect("a JSON body");
    assert_eq!(body["mentionBusiness"], json!(false));
    assert_eq!(body["prompt"], json!("four ways"));
}

#[tokio::test]
async fn broll_reaches_bulk_and_edit_and_a_count_over_two_sends_nothing() {
    let accepted = || Reply::status(202, json!({"success": true, "data": {}}));
    let h = harness(vec![accepted(), accepted()]);
    let edited = h
        .run(&[
            "edit",
            "3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10",
            "--scene",
            "Hook",
            "--broll",
            "0",
        ])
        .await;
    assert_eq!(edited, Exit::Ok, "{}", h.err());
    let bulk = h
        .run(&[
            "bulk",
            "--rows",
            r#"[{"prompt":"x","voice":"nova"}]"#,
            "--broll",
            "2",
        ])
        .await;
    assert_eq!(bulk, Exit::Ok, "{}", h.err());
    let bodies: Vec<Value> = h
        .sent()
        .iter()
        .map(|request| {
            serde_json::from_str(request.body.as_deref().unwrap_or("null")).expect("a JSON body")
        })
        .collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["broll"], json!(0), "0 removes, so it is sent");
    assert_eq!(bodies[1]["broll"], json!(2));

    let refused = harness(vec![accepted()]);
    let exit = refused
        .run(&["bulk", "--rows", r#"[{"prompt":"x"}]"#, "--broll", "3"])
        .await;
    assert_eq!(exit, Exit::Usage);
    assert!(refused.sent().is_empty());
}

#[tokio::test]
async fn a_deck_arrives_from_stdin_and_the_platform_flags_become_selected_accounts() {
    let h = harness_with(
        vec![Reply::status(
            202,
            json!({"success": true, "data": {"id": "post_1", "status": "draft"}}),
        )],
        &[("LOOPTAKE_API_KEY", KEY), ("LOOPTAKE_API_BASE", BASE)],
        FakeInput::with_stdin(r#"{"version":1,"ratio":"9:16"}"#),
    );
    let exit = h
        .run(&[
            "posts",
            "create",
            "--deck",
            "@-",
            "--format",
            "walloftext",
            "--vicevox",
            "acc_1",
            "--vicevox",
            "acc_2",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Ok);
    let body: Value = serde_json::from_str(
        h.sent()
            .first()
            .expect("one request")
            .body
            .as_deref()
            .unwrap_or("null"),
    )
    .expect("a JSON body");
    assert_eq!(body["deck"]["ratio"], json!("9:16"));
    assert_eq!(
        body["selectedAccounts"],
        json!({"vicevox": ["acc_1", "acc_2"]})
    );
}

#[tokio::test]
async fn a_whole_file_is_read_off_disk_and_reaches_the_wire_byte_for_byte() {
    // `--csv @plan.csv`: `TextSource` must read the file, not send the literal `@plan.csv`.
    //
    // Byte for byte: CRLF records, a doubled quote and a bare LF inside a quoted caption must
    // survive, as a trim or re-encode would change what the endpoint reads.
    const FILE: &str =
        "caption,videoUrl\r\nHe said \"\"go\"\", then left,https://cdn.test/a.mp4\r\n";
    let h = harness_with(
        vec![ok(&json!({
            "validateOnly": true,
            "rows": 1,
            "imported": 0,
            "schedule": "draft",
            "timezone": "Europe/Lisbon",
            "posts": [{ "line": 2, "scheduledTime": null }]
        }))],
        &[("LOOPTAKE_API_KEY", KEY), ("LOOPTAKE_API_BASE", BASE)],
        FakeInput::with_file("plan.csv", FILE),
    );
    let exit = h
        .run(&[
            "posts",
            "import",
            "--csv",
            "@plan.csv",
            "--vicevox",
            "acc_1",
            "--timezone",
            "Europe/Lisbon",
            "--validate-only",
            "--json",
        ])
        .await;

    assert_eq!(exit, Exit::Ok);
    let sent = h.sent();
    let request = sent.first().expect("one request");
    assert_eq!(request.url, "https://api.test/api/v1/posts/import");
    let body: Value =
        serde_json::from_str(request.body.as_deref().unwrap_or("null")).expect("a JSON body");
    assert_eq!(
        body["csv"],
        json!(FILE),
        "the file was not sent as it is on disk"
    );
    assert_eq!(body["selectedAccounts"], json!({"vicevox": ["acc_1"]}));
    assert_eq!(body["validateOnly"], json!(true));
    // `schedule` is absent rather than sent as `draft`: documented defaults are shown, never sent.
    assert_eq!(body["schedule"], Value::Null);
}

#[tokio::test]
async fn an_import_without_a_file_fails_before_a_request_rather_than_sending_the_flag_text() {
    // A missing file must stop the command, not become the file. Nothing may reach the wire.
    let h = harness_with(
        vec![ok(&json!({}))],
        &[("LOOPTAKE_API_KEY", KEY), ("LOOPTAKE_API_BASE", BASE)],
        FakeInput::default(),
    );
    let exit = h
        .run(&[
            "posts",
            "import",
            "--csv",
            "@missing.csv",
            "--vicevox",
            "acc_1",
            "--json",
        ])
        .await;

    assert_ne!(exit, Exit::Ok);
    assert_eq!(
        h.sent().len(),
        0,
        "a request went out with no file behind it"
    );
}

#[tokio::test]
async fn the_environment_beats_the_config_file_so_ci_needs_no_login() {
    // The config file holds a different key; the environment wins, so a runner can export one
    // key for a whole job.
    let dir = std::env::temp_dir().join(format!("looptake-cli-e2e-{}", std::process::id()));
    let looptake = dir.join("looptake");
    std::fs::create_dir_all(&looptake).expect("temp dir");
    std::fs::write(
        looptake.join("config.json"),
        json!({"version": 1, "apiKey": "lt_live_stored00000000000000000000"}).to_string(),
    )
    .expect("write config");

    let h = harness_with(
        vec![ok(&json!({"team": {"name": "Northwind"}}))],
        &[
            ("LOOPTAKE_API_KEY", KEY),
            ("LOOPTAKE_API_BASE", BASE),
            ("XDG_CONFIG_HOME", &dir.display().to_string()),
        ],
        FakeInput::default(),
    );
    assert_eq!(h.run(&["whoami", "--json"]).await, Exit::Ok);
    assert_eq!(
        h.header(0, "Authorization").as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );

    std::fs::remove_dir_all(&dir).expect("clean up");
}

#[tokio::test]
async fn the_stored_base_url_is_used_when_the_environment_names_none() {
    let dir = std::env::temp_dir().join(format!("looptake-cli-base-{}", std::process::id()));
    let looptake = dir.join("looptake");
    std::fs::create_dir_all(&looptake).expect("temp dir");
    std::fs::write(
        looptake.join("config.json"),
        json!({"version": 1, "apiKey": KEY, "apiBase": "https://stored.test/api/v1"}).to_string(),
    )
    .expect("write config");

    let h = harness_with(
        vec![ok(&json!({}))],
        &[("XDG_CONFIG_HOME", &dir.display().to_string())],
        FakeInput::default(),
    );
    assert_eq!(h.run(&["whoami", "--json"]).await, Exit::Ok);
    assert_eq!(
        h.sent().first().expect("one request").url,
        "https://stored.test/api/v1/me"
    );

    std::fs::remove_dir_all(&dir).expect("clean up");
}

#[tokio::test]
async fn a_429_is_honoured_and_then_reported_as_seven() {
    let h = harness(vec![Reply::Response(
        429,
        json!({"success": false, "error": {"type": "rate_limited", "message": "slow down"}}),
        vec![("retry-after", "5")],
    )]);
    let exit = h.run(&["generate", "--count", "3", "--json"]).await;

    assert_eq!(exit, Exit::RateLimited);
    // Two retries after the server's own number, not a guess, and then it stops.
    assert_eq!(h.sleeper.waits(), vec![5000, 5000]);
    assert_eq!(h.sent().len(), 3);
    assert_eq!(h.envelope()["error"]["type"], json!("rate_limited"));
}

#[tokio::test]
async fn version_is_answered_without_a_request() {
    for argv in [vec!["version", "--json"], vec!["--version", "--json"]] {
        let h = harness(vec![ok(&json!({}))]);
        assert_eq!(h.run(&argv).await, Exit::Ok);
        assert_eq!(h.envelope()["data"]["version"], json!(crate::app::VERSION));
        assert_eq!(h.sent().len(), 0);
    }
}

// ─────────────────────────────── auth ───────────────────────────────

/// A config directory inside a temporary path, so `auth login` never touches the developer's own
/// `~/.config/looptake/config.json`.
///
/// Named per test, so parallel tests do not race on one file.
fn scratch_home(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("looptake-cli-test-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[tokio::test]
async fn auth_login_verifies_the_key_before_storing_it() {
    // Never store a dead key: the next command would fail with no hint why.
    let home = scratch_home("login-verifies");
    let h = harness_with(
        vec![ok(&json!({"teamId": "t1", "plan": "creator"}))],
        &[
            ("XDG_CONFIG_HOME", &home.display().to_string()),
            ("LOOPTAKE_API_BASE", BASE),
        ],
        FakeInput::default(),
    );

    let exit = h.run(&["auth", "login", "--key", KEY, "--json"]).await;
    assert_eq!(exit, Exit::Ok, "{}", h.err());
    assert_eq!(h.sent().len(), 1, "the key has to be checked against /me");
    assert!(h.sent()[0].url.ends_with("/me"), "{}", h.sent()[0].url);

    let envelope = h.envelope();
    assert_eq!(envelope["data"]["stored"], json!(true));
    // The stored key is redacted in the answer. `--json` output lands in CI logs.
    let printed = envelope["data"]["apiKey"].as_str().unwrap_or_default();
    assert!(
        printed.contains('…'),
        "the key was printed in full: {printed}"
    );

    // And it is really on disk, where the next invocation reads it from.
    let stored: Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("looptake/config.json")).expect("the config file"),
    )
    .expect("valid JSON");
    assert_eq!(stored["apiKey"], json!(KEY));
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn auth_login_refuses_a_key_the_api_rejects() {
    // The whole point of the check. A 401 here has to leave the file untouched.
    let home = scratch_home("login-refuses");
    let h = harness_with(
        vec![fail(401, "unauthorized")],
        &[
            ("XDG_CONFIG_HOME", &home.display().to_string()),
            ("LOOPTAKE_API_BASE", BASE),
        ],
        FakeInput::default(),
    );

    let exit = h.run(&["auth", "login", "--key", KEY, "--json"]).await;
    assert_eq!(exit, Exit::Auth);
    assert!(
        !home.join("looptake/config.json").exists(),
        "a rejected key was written to disk anyway"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn auth_login_reads_a_piped_key_and_never_prompts() {
    // No prompt: this binary cannot turn off echo, so it reads only non-echoing sources.
    let home = scratch_home("login-piped");
    let h = harness_with(
        vec![ok(&json!({"teamId": "t1"}))],
        &[
            ("XDG_CONFIG_HOME", &home.display().to_string()),
            ("LOOPTAKE_API_BASE", BASE),
        ],
        FakeInput::with_stdin(&format!("{KEY}\n")),
    );

    assert_eq!(
        h.run(&["auth", "login", "--json"]).await,
        Exit::Ok,
        "{}",
        h.err()
    );
    let stored: Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("looptake/config.json")).expect("the config file"),
    )
    .expect("valid JSON");
    assert_eq!(stored["apiKey"], json!(KEY));
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn auth_logout_removes_the_key_and_says_when_the_environment_still_wins() {
    // An exported `LOOPTAKE_API_KEY` still wins after logout, so say so.
    let home = scratch_home("logout");
    std::fs::create_dir_all(home.join("looptake")).expect("the config directory");
    std::fs::write(
        home.join("looptake/config.json"),
        json!({"apiKey": KEY, "apiBase": BASE}).to_string(),
    )
    .expect("a stored key");

    let h = harness_with(
        Vec::new(),
        &[
            ("XDG_CONFIG_HOME", &home.display().to_string()),
            ("LOOPTAKE_API_KEY", KEY),
        ],
        FakeInput::default(),
    );

    assert_eq!(
        h.run(&["auth", "logout", "--json"]).await,
        Exit::Ok,
        "{}",
        h.err()
    );
    assert!(h.sent().is_empty(), "logout is not an API call");
    assert_eq!(h.envelope()["data"]["removed"], json!(true));
    assert!(
        h.err().contains("LOOPTAKE_API_KEY"),
        "the shell still wins and nothing said so: {}",
        h.err()
    );

    let stored: Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("looptake/config.json")).expect("the config file"),
    )
    .expect("valid JSON");
    assert_eq!(stored.get("apiKey"), None, "the key survived logout");
    assert_eq!(
        stored["apiBase"],
        json!(BASE),
        "logout ate the rest of the file"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn auth_whoami_is_the_same_call_as_whoami() {
    // The alias must reach the same endpoint as the namespace the docs advertise.
    let h = harness(vec![
        ok(&json!({"teamId": "t1"})),
        ok(&json!({"teamId": "t1"})),
    ]);
    assert_eq!(
        h.run(&["auth", "whoami", "--json"]).await,
        Exit::Ok,
        "{}",
        h.err()
    );
    assert_eq!(h.run(&["whoami", "--json"]).await, Exit::Ok, "{}", h.err());
    let sent = h.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].url, sent[1].url);
    assert_eq!(sent[0].method, sent[1].method);
}
