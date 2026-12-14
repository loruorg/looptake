//! `--wait`: turn a 202 into a finished job.
//!
//! Polling backs off to spare the rate limit, gives up at a deadline with exit 9 so a hung job
//! cannot hold a CI runner, and refuses to poll a resource scheduled past the deadline.

use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use looptake_core::Clock;
use serde_json::Value;

use crate::exit::CliError;
use crate::http::{ApiClient, ApiRequest, Sleeper, encode_path_segment};
use crate::output::Output;

/// Terminal for a post: the statuses a post can reach and never leave.
///
/// `cancelled` is terminal: it never becomes anything else. Strings rather than parsed states,
/// so an unrecognised status cannot make a wait hang until the deadline.
pub const TERMINAL_POST_STATUSES: [&str; 4] = ["posted", "partial", "failed", "cancelled"];

/// A post in one of these did not publish everywhere it was asked to.
pub const FAILED_POST_STATUSES: [&str; 2] = ["failed", "cancelled"];

/// A render either has media or it does not.
pub const TERMINAL_RENDER_STATUSES: [&str; 2] = ["ready", "failed"];

/// An influencer video, same two.
pub const TERMINAL_VIDEO_STATUSES: [&str; 2] = ["ready", "failed"];

/// An automation leaves `generating` for one of these. `draft` is included for a run that never
/// started.
pub const TERMINAL_AUTOMATION_STATUSES: [&str; 5] =
    ["review", "launched", "cancelled", "completed", "draft"];

/// Caps the growth so a long render is polled every 15 s rather than every 4 minutes.
pub const MAX_POLL_INTERVAL_MS: u64 = 15_000;

/// Seconds `--wait` may spend before giving up with exit 9.
pub const DEFAULT_WAIT_TIMEOUT_S: f64 = 600.0;

/// Seconds between the first two polls.
pub const DEFAULT_POLL_INTERVAL_S: f64 = 2.0;

/// ×1.6, as integer arithmetic.
///
/// Integer math so the schedule in `--verbose` output and tests is identical on every machine.
#[must_use]
pub const fn next_delay(previous: u64) -> u64 {
    let grown = previous.saturating_mul(8) / 5;
    if grown > MAX_POLL_INTERVAL_MS {
        MAX_POLL_INTERVAL_MS
    } else {
        grown
    }
}

/// The shape of thing being waited on. Each needs its own `terminal` rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    /// `GET /posts/{id}` until it publishes, fails or is cancelled.
    Post,
    /// `GET /content/{id}` until the render is ready or failed.
    Content,
    /// `GET /videos/{id}` until the influencer video is ready or failed.
    Video,
    /// `GET /automations/{id}` until generation leaves `generating`.
    Automation,
    /// `GET /workspaces/{id}` until the brand context's timestamp moves.
    Brand,
    /// `GET /content/{id}/download`, re-sent through the 409 that starts the render.
    ///
    /// The endpoint answers 409 while it renders and 200 when done, so the call is the poll.
    Download,
    /// `GET /videos/bulk/{batchId}` until every row is ready or failed.
    Bulk,
    /// `GET /lab/runs/{id}` until every item has succeeded or failed.
    LabRun,
    /// `GET /lab/chains/{id}` until the plan has succeeded or failed.
    LabChain,
    /// `GET /elements/{id}` until a job has written its next version.
    Element,
    /// `GET /productions/{id}` until no stage runs: it waits for approval, failed or is done.
    Production,
}

fn text<'a>(data: &'a Value, key: &str) -> Option<&'a str> {
    data.get(key).and_then(Value::as_str)
}

impl WaitKind {
    /// What to call this in a progress line.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Content | Self::Download => "render",
            Self::Video => "video",
            Self::Automation => "automation",
            Self::Brand => "brand analysis",
            Self::Bulk => "batch",
            Self::LabRun => "run",
            Self::LabChain => "plan",
            Self::Element => "element",
            Self::Production => "production",
        }
    }

    /// The follow-up request, built from the first response.
    ///
    /// Not `statusUrl` verbatim: that URL is absolute production, and a CLI pointed at
    /// staging via `LOOPTAKE_API_BASE` must stay there.
    pub fn poll_path(self, data: &Value) -> Result<String, CliError> {
        let (prefix, id) = match self {
            Self::Post => ("/posts", text(data, "id")),
            Self::Content => (
                "/content",
                text(data, "contentId").or_else(|| text(data, "id")),
            ),
            Self::Video => ("/videos", text(data, "id")),
            Self::Bulk => ("/videos/bulk", text(data, "batchId")),
            // A run, or an answer that carries one: an element's sheet or voice preview.
            Self::LabRun => (
                "/lab/runs",
                text(data, "id").or_else(|| data.get("run").and_then(|run| text(run, "id"))),
            ),
            Self::Element => (
                "/elements",
                data.get("element")
                    .and_then(|element| text(element, "id"))
                    .or_else(|| text(data, "id")),
            ),
            Self::LabChain => ("/lab/chains", text(data, "id")),
            Self::Production => ("/productions", text(data, "id")),
            Self::Automation => ("/automations", text(data, "id")),
            Self::Brand => (
                "/workspaces",
                text(data, "workspaceId").or_else(|| text(data, "id")),
            ),
            Self::Download => {
                return Err(CliError::failure(
                    "a download waits by re-sending its own request, not by polling another one",
                ));
            }
        };
        let id = id.ok_or_else(|| {
            // Otherwise the CLI would poll `/posts/undefined` until the deadline and hide a
            // malformed response behind a timeout.
            CliError::failure(format!(
                "the response carried no id to poll for this {}",
                self.noun()
            ))
            .with_hint("Re-run without --wait to see what came back.")
        })?;
        Ok(format!("{prefix}/{}", encode_path_segment(id)))
    }

    /// Whether the job has stopped moving.
    #[must_use]
    pub fn terminal(self, data: &Value, started_at: DateTime<Utc>) -> bool {
        match self {
            Self::Post => {
                let status = text(data, "status").unwrap_or_default();
                TERMINAL_POST_STATUSES.contains(&status)
                    // A post whose media failed to render will never publish, so the render
                    // status is terminal for the post as well.
                    || text(data, "renderStatus") == Some("failed")
            }
            Self::Content | Self::Download => {
                TERMINAL_RENDER_STATUSES.contains(&text(data, "renderStatus").unwrap_or_default())
            }
            Self::Video => {
                TERMINAL_VIDEO_STATUSES.contains(&text(data, "status").unwrap_or_default())
            }
            Self::Automation => {
                TERMINAL_AUTOMATION_STATUSES.contains(&text(data, "status").unwrap_or_default())
            }
            Self::Bulk => data.get("done").and_then(Value::as_bool) == Some(true),
            Self::LabRun | Self::LabChain => {
                matches!(text(data, "status"), Some("succeeded" | "failed"))
            }
            // The API makes version 1; the job that reads the page writes version 2.
            Self::Element => data
                .get("currentVersion")
                .and_then(Value::as_u64)
                .is_some_and(|version| version > 1),
            Self::Production => text(data, "status").is_some_and(|status| status != "running"),
            // No status field: done when the timestamp moves past the request time.
            Self::Brand => data
                .get("brandContext")
                .and_then(|context| context.get("refreshedAt"))
                .and_then(Value::as_str)
                .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
                .is_some_and(|at| at.with_timezone(&Utc) > started_at),
        }
    }

    /// Whether the terminal state is a failure, which is exit 1 rather than exit 0.
    #[must_use]
    pub fn failed(self, data: &Value) -> bool {
        match self {
            Self::Post => {
                FAILED_POST_STATUSES.contains(&text(data, "status").unwrap_or_default())
                    || text(data, "renderStatus") == Some("failed")
            }
            Self::Content | Self::Download => text(data, "renderStatus") == Some("failed"),
            Self::Video | Self::LabRun | Self::LabChain | Self::Production => {
                text(data, "status") == Some("failed")
            }
            Self::Automation => text(data, "status") == Some("cancelled"),
            Self::Bulk => {
                let total = data.get("total").and_then(Value::as_u64).unwrap_or(0);
                total > 0 && data.get("failed").and_then(Value::as_u64) == Some(total)
            }
            // A failed brand analysis comes back as an error envelope, not a failure flag.
            Self::Brand | Self::Element => false,
        }
    }

    /// One line of "where it is now".
    #[must_use]
    pub fn progress(self, data: &Value) -> String {
        match self {
            Self::Post => {
                let status = text(data, "status").unwrap_or("unknown");
                match text(data, "renderStatus") {
                    Some(render) => format!("status {status}, render {render}"),
                    None => format!("status {status}"),
                }
            }
            Self::Content | Self::Download => {
                format!("render {}", text(data, "renderStatus").unwrap_or("unknown"))
            }
            Self::Video | Self::Automation | Self::LabRun | Self::LabChain | Self::Production => {
                format!("status {}", text(data, "status").unwrap_or("unknown"))
            }
            Self::Bulk => format!(
                "{}/{} ready, {}%",
                data.get("ready").and_then(Value::as_u64).unwrap_or(0),
                data.get("total").and_then(Value::as_u64).unwrap_or(0),
                data.get("progress").and_then(Value::as_u64).unwrap_or(0)
            ),
            Self::Element => format!(
                "version {}",
                data.get("currentVersion")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
            ),
            Self::Brand => format!(
                "brand context refreshed {}",
                data.get("brandContext")
                    .and_then(|context| context.get("refreshedAt"))
                    .and_then(Value::as_str)
                    .unwrap_or("never")
            ),
        }
    }

    /// When this resource is due to do anything at all, if it is scheduled.
    #[must_use]
    pub fn scheduled_at(self, data: &Value) -> Option<&str> {
        match self {
            Self::Post => text(data, "scheduledTime"),
            _ => None,
        }
    }
}

/// Would waiting for this resource block past the deadline anyway?
///
/// A reason to refuse, or `None` when polling makes sense. Runs before the first poll.
#[must_use]
pub fn refusal_reason(
    kind: WaitKind,
    data: &Value,
    deadline: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<String> {
    let scheduled = kind.scheduled_at(data)?;
    let at = DateTime::parse_from_rfc3339(scheduled)
        .ok()?
        .with_timezone(&Utc);
    if at <= now || at <= deadline {
        return None;
    }
    let hours = (at - now).num_hours();
    let when = if hours >= 48 {
        format!("{} days", (at - now).num_days())
    } else {
        format!("{hours} hours")
    };
    Some(format!(
        "scheduled {when} from now ({scheduled}), which is past the --timeout budget"
    ))
}

/// The loop that turns a 202 into a finished resource.
#[derive(Clone)]
pub struct Poller {
    sleeper: Arc<dyn Sleeper>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Poller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Poller").finish_non_exhaustive()
    }
}

/// How long a wait may run and how fast it may ask.
#[derive(Debug, Clone, Copy)]
pub struct WaitBudget {
    /// The instant the wait gives up at.
    pub deadline: DateTime<Utc>,
    /// The first gap between polls. It grows from here.
    pub interval_ms: u64,
}

impl Poller {
    pub fn new(sleeper: Arc<dyn Sleeper>, clock: Arc<dyn Clock>) -> Self {
        Self { sleeper, clock }
    }

    /// Poll until terminal, or give up with exit 9.
    ///
    /// Sleeps before the first poll: the caller has just read the resource.
    pub async fn run(
        &self,
        kind: WaitKind,
        path: &str,
        budget: WaitBudget,
        started_at: DateTime<Utc>,
        client: &ApiClient,
        output: &Output,
        verbose: bool,
    ) -> Result<Value, CliError> {
        let mut delay = budget.interval_ms.max(50);
        let mut polls: u32 = 0;
        let mut seen_anything = false;

        loop {
            let remaining = (budget.deadline - self.clock.now()).num_milliseconds();
            if remaining <= 0 {
                let mut error = CliError::timeout(format!(
                    "gave up waiting after {polls} poll{}",
                    if polls == 1 { "" } else { "s" }
                ));
                if seen_anything {
                    error = error.with_hint(
                        "The job is still running. Re-run the read command to check on it.",
                    );
                }
                return Err(error);
            }

            self.sleeper
                .sleep_ms(delay.min(remaining.unsigned_abs()))
                .await;
            polls += 1;

            let envelope = client
                .call(&ApiRequest::get(path), output, verbose)
                .await?
                .envelope;
            seen_anything = true;
            let data = envelope.get("data").cloned().unwrap_or(Value::Null);
            if kind.terminal(&data, started_at) {
                return Ok(envelope);
            }
            output.note(&format!("still working: {}", kind.progress(&data)));
            delay = next_delay(delay);
        }
    }

    /// The deadline for a wait that starts now.
    #[must_use]
    pub fn budget(&self, timeout_s: f64, interval_s: f64) -> WaitBudget {
        WaitBudget {
            deadline: self.clock.now() + TimeDelta::milliseconds(seconds_to_ms(timeout_s)),
            interval_ms: seconds_to_ms(interval_s).unsigned_abs(),
        }
    }

    /// This invocation's idea of now.
    #[must_use]
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// Wait, through the same sleeper the poll loop uses, so a test sees one schedule.
    pub async fn sleep_ms(&self, millis: u64) {
        self.sleeper.sleep_ms(millis).await;
    }
}

/// Seconds from the command line to milliseconds, saturating rather than wrapping.
///
/// `--timeout 1e300` is a typo; wrapping would give a past deadline and exit at once.
fn seconds_to_ms(seconds: f64) -> i64 {
    const MAX_MS: f64 = 365.0 * 24.0 * 60.0 * 60.0 * 1000.0;
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "clamped to a year, which is far inside the i64 range"
    )]
    {
        (seconds * 1000.0).min(MAX_MS) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::{FakeTransport, RecordingSleeper, Reply};
    use crate::output::Buffer;
    use chrono::TimeZone as _;
    use looptake_core::FixedClock;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 8, 12, 12, 0, 0)
            .single()
            .expect("a real instant")
    }

    #[test]
    fn a_post_is_terminal_on_the_five_documented_states() {
        for status in TERMINAL_POST_STATUSES {
            assert!(
                WaitKind::Post.terminal(&json!({"status": status}), now()),
                "{status}"
            );
        }
        assert!(!WaitKind::Post.terminal(&json!({"status": "scheduled"}), now()));
        // A post whose render failed will never publish, whatever its own status says.
        assert!(WaitKind::Post.terminal(
            &json!({"status": "scheduled", "renderStatus": "failed"}),
            now()
        ));
        assert!(WaitKind::Post.failed(&json!({"status": "scheduled", "renderStatus": "failed"})));
        assert!(!WaitKind::Post.failed(&json!({"status": "partial"})));
    }

    #[test]
    fn a_brand_analysis_finishes_when_the_timestamp_moves_past_the_request() {
        let started = now();
        let stale = json!({"brandContext": {"refreshedAt": "2026-08-12T11:59:00Z"}});
        let fresh = json!({"brandContext": {"refreshedAt": "2026-08-12T12:00:01Z"}});
        assert!(!WaitKind::Brand.terminal(&stale, started));
        assert!(WaitKind::Brand.terminal(&fresh, started));
        assert!(!WaitKind::Brand.terminal(&json!({}), started));
    }

    #[test]
    fn a_post_scheduled_past_the_deadline_is_refused_rather_than_polled() {
        let deadline = now() + TimeDelta::seconds(600);
        let next_month = json!({"id": "post_1", "scheduledTime": "2026-09-12T12:00:00Z"});
        let reason = refusal_reason(WaitKind::Post, &next_month, deadline, now())
            .expect("a month away is past any --timeout worth having");
        assert!(reason.contains("31 days"), "{reason}");

        // Inside the budget there is nothing to refuse.
        let soon = json!({"id": "post_1", "scheduledTime": "2026-08-12T12:05:00Z"});
        assert_eq!(refusal_reason(WaitKind::Post, &soon, deadline, now()), None);
        // Neither is a post with no time at all.
        assert_eq!(
            refusal_reason(WaitKind::Post, &json!({"id": "post_1"}), deadline, now()),
            None
        );
    }

    #[test]
    fn the_poll_interval_grows_and_then_stops_growing() {
        assert_eq!(next_delay(2000), 3200);
        assert_eq!(next_delay(3200), 5120);
        assert_eq!(next_delay(10_000), 15_000);
        assert_eq!(next_delay(15_000), MAX_POLL_INTERVAL_MS);
    }

    #[test]
    fn a_poll_path_is_built_from_the_response_and_not_from_status_url() {
        // statusUrl is absolute and points at production; a CLI aimed at staging must stay there.
        let data = json!({"id": "post_1", "statusUrl": "https://looptake.com/api/v1/posts/post_1"});
        assert_eq!(
            WaitKind::Post.poll_path(&data).expect("a path"),
            "/posts/post_1"
        );
        assert_eq!(
            WaitKind::Content
                .poll_path(&json!({"contentId": "cnt_1"}))
                .expect("a path"),
            "/content/cnt_1"
        );
        assert_eq!(
            WaitKind::Brand
                .poll_path(&json!({"workspaceId": "ws_1"}))
                .expect("a path"),
            "/workspaces/ws_1"
        );
        assert!(WaitKind::Post.poll_path(&json!({})).is_err());
    }

    struct Harness {
        poller: Poller,
        client: ApiClient,
        output: Output,
        stdout: Arc<Buffer>,
        stderr: Arc<Buffer>,
        sleeper: Arc<RecordingSleeper>,
        transport: Arc<FakeTransport>,
        clock: Arc<FixedClock>,
    }

    fn harness(replies: Vec<Reply>) -> Harness {
        let clock = Arc::new(FixedClock::new(now()));
        let transport = Arc::new(FakeTransport::new(replies));
        let sleeper = Arc::new(RecordingSleeper::new(clock.clone()));
        let stdout = Arc::new(Buffer::default());
        let stderr = Arc::new(Buffer::default());
        let output = Output::new(
            stdout.clone(),
            stderr.clone(),
            false,
            false,
            Some(false),
            true,
        );
        let client = ApiClient::new(
            transport.clone(),
            sleeper.clone(),
            clock.clone(),
            "https://api.test/api/v1",
            Some("lt_test_key".to_owned()),
            "looptake-cli/test",
        );
        Harness {
            poller: Poller::new(sleeper.clone(), clock.clone()),
            client,
            output,
            stdout,
            stderr,
            sleeper,
            transport,
            clock,
        }
    }

    #[tokio::test]
    async fn the_loop_backs_off_and_returns_the_terminal_envelope() {
        let h = harness(vec![
            Reply::ok(
                json!({"success": true, "data": {"id": "cnt_1", "renderStatus": "rendering"}}),
            ),
            Reply::ok(
                json!({"success": true, "data": {"id": "cnt_1", "renderStatus": "rendering"}}),
            ),
            Reply::ok(
                json!({"success": true, "data": {"id": "cnt_1", "renderStatus": "ready", "media": []}}),
            ),
        ]);
        let budget = h.poller.budget(600.0, 2.0);
        let envelope = h
            .poller
            .run(
                WaitKind::Content,
                "/content/cnt_1",
                budget,
                now(),
                &h.client,
                &h.output,
                false,
            )
            .await
            .expect("reaches ready");
        assert_eq!(envelope["data"]["renderStatus"], json!("ready"));
        assert_eq!(h.sleeper.waits(), vec![2000, 3200, 5120]);
        assert_eq!(h.transport.count(), 3);
        // Progress goes to stderr; the caller's stdout stays clean for the envelope.
        assert!(
            h.stderr
                .contents()
                .contains("still working: render rendering")
        );
        assert_eq!(h.stdout.contents(), "");
    }

    #[tokio::test]
    async fn the_loop_gives_up_at_the_deadline_and_says_the_job_is_still_running() {
        let h = harness(vec![Reply::ok(
            json!({"success": true, "data": {"id": "cnt_1", "renderStatus": "rendering"}}),
        )]);
        // Ten seconds of budget against a job that never finishes; the recording sleeper moves
        // the clock, so this runs instantly.
        let budget = h.poller.budget(10.0, 2.0);
        let err = h
            .poller
            .run(
                WaitKind::Content,
                "/content/cnt_1",
                budget,
                now(),
                &h.client,
                &h.output,
                false,
            )
            .await
            .expect_err("times out");
        assert_eq!(err.exit, crate::exit::Exit::Timeout);
        assert!(
            err.message.contains("gave up waiting after"),
            "{}",
            err.message
        );
        assert!(
            err.hint
                .as_deref()
                .unwrap_or_default()
                .contains("still running"),
            "{err:?}"
        );
        // The final sleep is clamped to what is left of the budget rather than overshooting it.
        assert_eq!(h.sleeper.total_ms(), 10_000);
        assert!(h.clock.now() >= budget.deadline);
    }

    #[tokio::test]
    async fn a_failure_envelope_during_a_poll_stops_the_wait() {
        // Waiting through a 404 would turn "that id does not exist" into a ten minute silence.
        let h = harness(vec![Reply::status(
            404,
            json!({"success": false, "error": {"type": "not_found", "message": "no such content"}}),
        )]);
        let budget = h.poller.budget(600.0, 2.0);
        let err = h
            .poller
            .run(
                WaitKind::Content,
                "/content/cnt_1",
                budget,
                now(),
                &h.client,
                &h.output,
                false,
            )
            .await
            .expect_err("stops");
        assert_eq!(err.exit, crate::exit::Exit::NotFound);
        assert_eq!(h.transport.count(), 1);
    }
}
