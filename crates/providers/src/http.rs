//! The one place an HTTP request is made. [`HttpTransport`] adds what a bare `reqwest` call lacks:
//!
//! 1. **A deadline**, so a hung provider cannot hold a worker's job lease forever.
//! 2. **Bounded retry on retriable statuses only**, with equal jitter (`delay/2 + random(delay/2)`)
//!    from an injected [`Entropy`], so the schedule is testable and keeps a floor.
//! 3. **A cap on buffered bytes**, because response bodies are attacker-influenced.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::StreamExt as _;
use looptake_core::Entropy;
use reqwest::header::{HeaderMap, HeaderValue};
use serde::de::DeserializeOwned;

use crate::error::{ProviderError, ProviderResult};

/// The User-Agent every outbound call identifies itself with. Attributable, with a contact URL,
/// because WAFs block the default `reqwest` agent first.
pub const USER_AGENT: &str = concat!(
    "LooptakeBot/",
    env!("CARGO_PKG_VERSION"),
    " (+https://looptake.com/bot; marketing that ships while you build)"
);

/// The default per-call deadline. Generous, because image and speech calls are genuinely slow.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_mins(1);

/// The default ceiling on a buffered response body.
pub const DEFAULT_MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

/// How many bytes of an unexpected body we are willing to quote back in an error.
const ERROR_SNIPPET_BYTES: usize = 512;

/// How a failed call is retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total calls, including the first. `1` disables retrying.
    pub max_attempts: u32,
    /// The delay before the second attempt; doubles from there.
    pub base_delay: Duration,
    /// The ceiling on any single wait, including a provider's own `Retry-After`.
    pub max_delay: Duration,
}

impl RetryPolicy {
    /// The production policy: four calls over roughly five seconds of waiting. Longer waits belong
    /// to the job scheduler, which can release the lease.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            max_attempts: 4,
            base_delay: Duration::from_millis(400),
            max_delay: Duration::from_secs(8),
        }
    }

    /// No retrying, for calls that are not idempotent (e.g. publishing: a timed-out post may have
    /// succeeded). Those retry at the job level behind an idempotency key.
    #[must_use]
    pub const fn never() -> Self {
        Self {
            max_attempts: 1,
            base_delay: Duration::from_millis(0),
            max_delay: Duration::from_millis(0),
        }
    }

    /// A policy with millisecond waits, for tests.
    #[must_use]
    pub const fn for_tests() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(4),
        }
    }

    /// The wait before attempt `attempt` (1-based; `attempt` 2 is the first retry). Equal jitter:
    /// `delay/2 + random(0, delay/2)`, deterministic for a given entropy source.
    #[must_use]
    pub fn delay_before(&self, attempt: u32, entropy: &dyn Entropy) -> Duration {
        let base = millis(self.base_delay);
        let ceiling = millis(self.max_delay);
        // `attempt` 2 is the first retry and gets `base`; the shift is clamped so it cannot wrap.
        let shift = attempt.saturating_sub(2).min(20);
        let raw = base.saturating_mul(1_u64 << shift);
        let capped = raw.min(ceiling);

        let half = capped / 2;
        Duration::from_millis(half + scale(half, fraction(entropy)))
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::standard()
    }
}

/// Whole milliseconds of a duration, saturating rather than truncating into a wrapped `u64`.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// A uniform fraction in `0..=u16::MAX`, drawn from injected entropy.
fn fraction(entropy: &dyn Entropy) -> u16 {
    let mut buf = [0_u8; 2];
    entropy.fill(&mut buf);
    u16::from_le_bytes(buf)
}

/// `value * numerator / u16::MAX`, in integer arithmetic, so no `NaN` can reach a `Duration`.
fn scale(value: u64, numerator: u16) -> u64 {
    let product = u128::from(value) * u128::from(numerator) / u128::from(u16::MAX);
    u64::try_from(product).unwrap_or(u64::MAX)
}

/// A buffered HTTP response, already checked for status and size.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    /// The HTTP status.
    pub status: u16,
    /// The response headers, such as `Location` and `Retry-After`.
    pub headers: HeaderMap,
    /// The body, capped at the transport's limit.
    pub body: Bytes,
}

impl HttpResponse {
    /// A header as a string, when it is one.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }

    /// The body as UTF-8, lossily. Only for error messages and diagnostics.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Parse the body as JSON.
    pub fn json<T: DeserializeOwned>(&self, provider: &'static str) -> ProviderResult<T> {
        serde_json::from_slice(&self.body).map_err(|error| ProviderError::Malformed {
            provider,
            detail: format!("{error}; body began: {}", snippet(&self.body)),
        })
    }
}

/// The shared HTTP client, with the deadline, the retry budget and the size cap attached.
#[derive(Clone)]
pub struct HttpTransport {
    client: reqwest::Client,
    retry: RetryPolicy,
    timeout: Duration,
    max_response_bytes: u64,
    entropy: Arc<dyn Entropy>,
}

impl fmt::Debug for HttpTransport {
    /// Hand-written: `Arc<dyn Entropy>` has no `Debug`, and headers may hold an API key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpTransport")
            .field("retry", &self.retry)
            .field("timeout", &self.timeout)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish_non_exhaustive()
    }
}

impl HttpTransport {
    /// Wrap an already-built client, e.g. one with DNS pinned to vetted addresses.
    #[must_use]
    pub fn new(client: reqwest::Client, entropy: Arc<dyn Entropy>) -> Self {
        Self {
            client,
            retry: RetryPolicy::standard(),
            timeout: DEFAULT_TIMEOUT,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            entropy,
        }
    }

    /// A transport with a default client: real user agent, no ambient proxy, redirects **off**.
    /// Following redirects in `reqwest` would skip the address guard; callers that need them
    /// follow by hand and re-check each hop.
    pub fn with_default_client(entropy: Arc<dyn Entropy>) -> ProviderResult<Self> {
        let client = default_client_builder()
            .build()
            .map_err(|_| ProviderError::Config("could not build the HTTP client"))?;
        Ok(Self::new(client, entropy))
    }

    /// Replace the retry policy.
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Replace the per-call deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Replace the response size cap.
    #[must_use]
    pub fn with_max_response_bytes(mut self, max_response_bytes: u64) -> Self {
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// The retry policy in force.
    #[must_use]
    pub const fn retry(&self) -> RetryPolicy {
        self.retry
    }

    /// The entropy source, for callers that need a nonce alongside a request.
    #[must_use]
    pub fn entropy(&self) -> &Arc<dyn Entropy> {
        &self.entropy
    }

    /// Send a request, retrying the retriable failures. `build` makes a fresh request per
    /// attempt, because a consumed builder cannot be reliably cloned (streaming bodies).
    pub async fn send<F>(&self, provider: &'static str, build: F) -> ProviderResult<HttpResponse>
    where
        F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    {
        let mut attempt = 1;
        loop {
            let outcome = self.attempt(provider, &build).await;
            let error = match outcome {
                Ok(response) => return Ok(response),
                Err(error) => error,
            };

            if !error.is_retriable() || attempt >= self.retry.max_attempts {
                // A single attempt is a plain failure, not `Exhausted`.
                return Err(if attempt > 1 {
                    error.exhausted(provider, attempt)
                } else {
                    error
                });
            }

            let wait = match error.retry_after() {
                // A provider's hint wins over our schedule, but clamped: a huge `Retry-After`
                // would hold the job lease (past the cap we fail and let the scheduler re-queue),
                // and `Retry-After: 0` would spend the whole budget in a tight loop. A hint may
                // shorten our backoff, not delete it.
                Some(hint) => {
                    // `min` before `clamp`: the fields are public, and `base_delay > max_delay`
                    // would panic in `Duration::clamp`.
                    let floor = self.retry.base_delay.min(self.retry.max_delay);
                    hint.clamp(floor, self.retry.max_delay)
                }
                None => self.retry.delay_before(attempt + 1, &*self.entropy),
            };
            tracing::debug!(
                provider,
                attempt,
                wait_ms = wait.as_millis(),
                error = %error,
                "retrying provider call"
            );
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    /// Send a request and parse a JSON body.
    pub async fn send_json<T, F>(&self, provider: &'static str, build: F) -> ProviderResult<T>
    where
        T: DeserializeOwned,
        F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    {
        self.send(provider, build).await?.json(provider)
    }

    /// One call, with the deadline covering the body read as well as the headers, so a trickling
    /// provider cannot hang it.
    async fn attempt<F>(&self, provider: &'static str, build: &F) -> ProviderResult<HttpResponse>
    where
        F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    {
        let response = self.fetch(provider, build).await?;
        if response.status < 400 {
            return Ok(response);
        }
        Err(classify(provider, &response))
    }

    /// One call and its body, whatever the status.
    async fn fetch<F>(&self, provider: &'static str, build: &F) -> ProviderResult<HttpResponse>
    where
        F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    {
        let request = build(&self.client);
        let work = async {
            let response = request
                .send()
                .await
                .map_err(|error| transport_error(provider, &error))?;
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let body = self.read_capped(provider, response).await?;
            Ok::<_, ProviderError>(HttpResponse {
                status,
                headers,
                body,
            })
        };

        match tokio::time::timeout(self.timeout, work).await {
            Ok(result) => result,
            Err(_) => Err(ProviderError::Timeout {
                provider,
                timeout: self.timeout,
            }),
        }
    }

    /// Read a body, refusing to buffer past the cap. Streamed, because `Content-Length` is a
    /// claim, not a promise.
    async fn read_capped(
        &self,
        provider: &'static str,
        response: reqwest::Response,
    ) -> ProviderResult<Bytes> {
        if let Some(length) = response.content_length()
            && length > self.max_response_bytes
        {
            return Err(ProviderError::TooLarge {
                provider,
                limit: self.max_response_bytes,
            });
        }

        let mut buffer = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| transport_error(provider, &error))?;
            if u64::try_from(buffer.len() + chunk.len()).unwrap_or(u64::MAX)
                > self.max_response_bytes
            {
                return Err(ProviderError::TooLarge {
                    provider,
                    limit: self.max_response_bytes,
                });
            }
            buffer.extend_from_slice(&chunk);
        }
        Ok(Bytes::from(buffer))
    }
}

/// The `ClientBuilder` every transport in this crate starts from: no redirects, a real user
/// agent, and a connect timeout well under the call deadline.
pub fn default_client_builder() -> reqwest::ClientBuilder {
    let mut headers = HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        HeaderValue::from_static("application/json"),
    );
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(4)
        .default_headers(headers)
}

/// Turn a `reqwest` failure into ours, preserving the retriable/terminal split.
fn transport_error(provider: &'static str, error: &reqwest::Error) -> ProviderError {
    if error.is_timeout() {
        // `reqwest`'s timeout can fire before ours; report it as a retriable timeout.
        return ProviderError::Timeout {
            provider,
            timeout: DEFAULT_TIMEOUT,
        };
    }
    ProviderError::Transport {
        provider,
        message: redact(&error.to_string()),
    }
}

/// Map an HTTP status onto the taxonomy. Only `408`, `429` and `5xx` are retriable.
fn classify(provider: &'static str, response: &HttpResponse) -> ProviderError {
    let body = response.text();
    let (code, message) = extract_error_fields(&body);
    let message = if message.is_empty() {
        snippet(&response.body)
    } else {
        message
    };

    match response.status {
        401 | 403 => ProviderError::Unauthorized { provider },
        404 => ProviderError::NotFound {
            provider,
            resource: message,
        },
        408 => ProviderError::Timeout {
            provider,
            timeout: DEFAULT_TIMEOUT,
        },
        429 => ProviderError::RateLimited {
            provider,
            retry_after: response.header("retry-after").and_then(parse_retry_after),
            message,
        },
        status if status >= 500 => ProviderError::Unavailable {
            provider,
            status,
            message,
        },
        status => ProviderError::Rejected {
            provider,
            status,
            code,
            message,
        },
    }
}

/// Pull `code`/`message` out of the two error envelopes providers use: `{"error": {...}}` and a
/// flat `{"code":…,"message":…}`.
fn extract_error_fields(body: &str) -> (Option<String>, String) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return (None, String::new());
    };
    let scope = value.get("error").unwrap_or(&value);
    let code = scope
        .get("type")
        .or_else(|| scope.get("code"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });
    let message = scope
        .get("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(ERROR_SNIPPET_BYTES)
        .collect();
    (code, message)
}

/// `Retry-After` in seconds. The HTTP-date form is ignored; our own backoff applies instead.
fn parse_retry_after(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// The first few hundred bytes of a body, for an error message.
fn snippet(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let mut out: String = text.chars().take(ERROR_SNIPPET_BYTES).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    redact(&out)
}

/// Strip anything that looks like a bearer credential out of a message we are about to log.
/// `reqwest` errors can include the full URL, and OAuth endpoints put secrets in query strings.
fn redact(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    for part in message.split_inclusive(['&', ' ']) {
        let lower = part.to_ascii_lowercase();
        if lower.contains("access_token=")
            || lower.contains("client_secret=")
            || lower.contains("refresh_token=")
            || lower.contains("code_verifier=")
        {
            out.push_str("[redacted] ");
        } else {
            out.push_str(part);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::SeededEntropy;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn transport(retry: RetryPolicy) -> HttpTransport {
        let entropy: Arc<dyn Entropy> = Arc::new(SeededEntropy::for_tests(7));
        HttpTransport::with_default_client(entropy)
            .expect("client builds")
            .with_retry(retry)
            .with_timeout(Duration::from_secs(5))
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        // The jitter comes from a seeded source, so the exact schedule is assertable.
        let entropy = SeededEntropy::for_tests(1);
        let policy = RetryPolicy {
            max_attempts: 6,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(800),
        };
        let waits: Vec<u64> = (2..=6)
            .map(|n| millis(policy.delay_before(n, &entropy)))
            .collect();

        // Equal jitter: every wait sits in [half, full] of its uncapped schedule.
        for (index, wait) in waits.iter().enumerate() {
            let scheduled = (100_u64 << index).min(800);
            assert!(
                *wait >= scheduled / 2 && *wait <= scheduled,
                "attempt {}: {wait}ms outside [{}, {scheduled}]",
                index + 2,
                scheduled / 2
            );
        }
        assert!(
            waits.last().copied().unwrap_or_default() <= 800,
            "cap must hold: {waits:?}"
        );
    }

    #[test]
    fn backoff_never_returns_zero_for_a_nonzero_policy() {
        // Equal jitter keeps a floor; full jitter could pick ~0.
        let entropy = SeededEntropy::for_tests(99);
        let policy = RetryPolicy::standard();
        for attempt in 2..8 {
            assert!(
                policy.delay_before(attempt, &entropy) >= Duration::from_millis(200),
                "attempt {attempt} waited less than half the base delay"
            );
        }
    }

    #[tokio::test]
    async fn a_500_is_retried_and_then_succeeds() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/flaky"))
            .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/flaky"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true})))
            .mount(&server)
            .await;

        let url = format!("{}/flaky", server.uri());
        let transport = transport(RetryPolicy::for_tests());
        let response = transport
            .send("test", |client| client.get(&url))
            .await
            .expect("succeeds");
        assert_eq!(response.status, 200);
    }

    #[tokio::test]
    async fn a_400_is_not_retried() {
        // A refused body is refused identically the second time, so it is not retried.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/reject"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": {"type": "invalid_request_error", "message": "prompt is empty"}
            })))
            .expect(1)
            .mount(&server)
            .await;

        let url = format!("{}/reject", server.uri());
        let transport = transport(RetryPolicy::for_tests());
        let error = transport
            .send("test", |client| {
                client.post(&url).json(&serde_json::json!({}))
            })
            .await
            .expect_err("must fail");

        assert!(!error.is_retriable());
        assert!(
            error.releases_usage(),
            "a rejected request must release the usage"
        );
        match error {
            ProviderError::Rejected {
                status,
                code,
                message,
                ..
            } => {
                assert_eq!(status, 400);
                assert_eq!(code.as_deref(), Some("invalid_request_error"));
                assert_eq!(message, "prompt is empty");
            }
            other => panic!("expected Rejected, got {other:?}"),
        }
        // `expect(1)` on the mock asserts no retry; it is verified when the server drops.
        drop(server);
    }

    #[tokio::test]
    async fn exhausting_the_budget_produces_a_terminal_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/down"))
            .respond_with(ResponseTemplate::new(503))
            .expect(3)
            .mount(&server)
            .await;

        let url = format!("{}/down", server.uri());
        let transport = transport(RetryPolicy::for_tests());
        let error = transport
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");

        match error {
            ProviderError::Exhausted {
                attempts, ref last, ..
            } => {
                assert_eq!(attempts, 3, "max_attempts calls, no more");
                assert!(last.is_retriable(), "the cause was retriable");
            }
            other => panic!("expected Exhausted, got {other:?}"),
        }
        assert!(error.releases_usage(), "a spent retry budget must refund");
        drop(server);
    }

    #[tokio::test]
    async fn a_429_honours_retry_after_within_the_cap() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/slow"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "1")
                    .set_body_json(serde_json::json!({"error": {"message": "too fast"}})),
            )
            .mount(&server)
            .await;

        let url = format!("{}/slow", server.uri());
        // max_delay of 4ms caps the server's 1s hint, so a hostile `Retry-After` cannot hold a lease.
        let transport = transport(RetryPolicy::for_tests());
        let started = std::time::Instant::now();
        let error = transport
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the hint must be capped"
        );
        assert!(matches!(error, ProviderError::Exhausted { .. }));
    }

    #[tokio::test]
    async fn a_zero_retry_after_does_not_delete_the_backoff() {
        // `Retry-After: 0` must not drive the whole retry budget through with no pause.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/nowait"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "0")
                    .set_body_json(serde_json::json!({"error": {"message": "slow down"}})),
            )
            .mount(&server)
            .await;

        let url = format!("{}/nowait", server.uri());
        // 4 attempts, so three waits, each floored at the 20ms base delay: at least 60ms.
        let transport = transport(RetryPolicy {
            max_attempts: 4,
            base_delay: Duration::from_millis(20),
            max_delay: Duration::from_millis(80),
        });
        let started = std::time::Instant::now();
        let error = transport
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(60),
            "a zero hint deleted the backoff: {elapsed:?}"
        );
        // Still bounded by the cap.
        assert!(
            elapsed < Duration::from_secs(1),
            "the floor must not exceed the ceiling: {elapsed:?}"
        );
        assert!(matches!(error, ProviderError::Exhausted { .. }));
        drop(server);
    }

    #[tokio::test]
    async fn a_401_from_a_provider_is_terminal_and_says_nothing_about_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/private"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "error": {"message": "token sk-live-abc123 expired"}
            })))
            .mount(&server)
            .await;

        let url = format!("{}/private", server.uri());
        let error = transport(RetryPolicy::for_tests())
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");

        assert!(!error.is_retriable());
        assert!(
            !error.to_string().contains("sk-live"),
            "must not echo the credential"
        );
    }

    #[tokio::test]
    async fn a_body_over_the_cap_is_refused_rather_than_buffered() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/huge"))
            .respond_with(ResponseTemplate::new(200).set_body_string("x".repeat(5_000)))
            .mount(&server)
            .await;

        let url = format!("{}/huge", server.uri());
        let error = transport(RetryPolicy::never())
            .with_max_response_bytes(1_024)
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");

        assert!(
            matches!(error, ProviderError::TooLarge { limit: 1_024, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_slow_provider_hits_the_deadline_and_the_call_returns() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/hang"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(400))
                    .set_body_string("late"),
            )
            .mount(&server)
            .await;

        let url = format!("{}/hang", server.uri());
        let error = transport(RetryPolicy::never())
            .with_timeout(Duration::from_millis(50))
            .send("test", |client| client.get(&url))
            .await
            .expect_err("fails");

        assert!(matches!(error, ProviderError::Timeout { .. }), "{error:?}");
        assert!(error.is_retriable(), "a deadline is worth another attempt");
    }

    #[tokio::test]
    async fn redirects_are_not_followed_by_the_client() {
        // Followed redirects would skip the address check; every legitimate redirect in this
        // crate is followed by hand.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/redirect"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "http://169.254.169.254/"),
            )
            .mount(&server)
            .await;

        let url = format!("{}/redirect", server.uri());
        let response = transport(RetryPolicy::never())
            .send("test", |client| client.get(&url))
            .await
            .expect("a 302 is not an error");
        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some("http://169.254.169.254/"));
    }

    #[tokio::test]
    async fn json_parsing_failure_is_terminal_and_quotes_the_body() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/html"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>maintenance</html>"))
            .mount(&server)
            .await;

        let url = format!("{}/html", server.uri());
        let error: ProviderError = transport(RetryPolicy::never())
            .send_json::<serde_json::Value, _>("test", |client| client.get(&url))
            .await
            .expect_err("fails");

        match error {
            ProviderError::Malformed { ref detail, .. } => {
                assert!(detail.contains("maintenance"), "{detail}");
            }
            other => panic!("expected Malformed, got {other:?}"),
        }
        assert!(error.releases_usage());
    }

    #[test]
    fn secrets_are_stripped_from_logged_messages() {
        let message = "error sending request for url (https://x/token?client_secret=abc&code=1)";
        let redacted = redact(message);
        assert!(!redacted.contains("abc"), "{redacted}");
        assert!(
            redacted.contains("code=1"),
            "non-secret parameters survive: {redacted}"
        );
    }

    #[test]
    fn the_user_agent_is_attributable() {
        // WAFs block a default `reqwest/…` agent first.
        assert!(USER_AGENT.starts_with("LooptakeBot/"));
        assert!(USER_AGENT.contains("https://looptake.com/bot"));
    }
}
