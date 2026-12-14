//! The HTTP client: one call path, and the retry policy the API documents.
//!
//! A non-2xx becomes a [`CliError`] carrying the server's exact envelope; the exit code follows
//! from `error.type`, not the status line. The socket ([`Transport`]) and waiting ([`Sleeper`])
//! are injected so retry timing is testable without real time.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use looptake_core::{ApiErrorType, Clock};
use serde_json::Value;

use crate::exit::{CliError, exit_for};
use crate::output::Output;
use crate::spec::Method;

/// How long a single request may take before it is abandoned. Not the `--wait` budget.
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 60_000;

/// Attempts after the first, for requests that are safe to repeat.
pub const DEFAULT_RETRIES: u32 = 2;

/// A `Retry-After` longer than this is reported rather than slept through.
///
/// The rate-limit window is 300 seconds; a longer wait is a billing-period quota.
pub const MAX_RETRY_AFTER_MS: u64 = 300_000;

/// Response headers, lowercased.
///
/// A `BTreeMap` so `--verbose` and `--dry-run` output has a stable order.
pub type Headers = BTreeMap<String, String>;

/// One request, fully addressed: the transport does not know about bases, keys or retries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u64,
}

/// What came back, unparsed. The body stays a `String` because a proxy can answer HTML; the
/// envelope reader decides if that is a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireResponse {
    pub status: u16,
    pub headers: Headers,
    pub body: String,
}

impl WireResponse {
    /// Read a header, case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// The socket failed before any status arrived: DNS, TLS, connection reset, timeout.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransportFailure(pub String);

/// Something that can perform an HTTP request.
#[async_trait::async_trait]
pub trait Transport: Send + Sync + fmt::Debug {
    async fn send(&self, request: &WireRequest) -> Result<WireResponse, TransportFailure>;
}

/// Something that can wait. Injected so the retry and poll loops are testable in real time.
#[async_trait::async_trait]
pub trait Sleeper: Send + Sync + fmt::Debug {
    async fn sleep_ms(&self, millis: u64);
}

/// The real one.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

#[async_trait::async_trait]
impl Sleeper for TokioSleeper {
    async fn sleep_ms(&self, millis: u64) {
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }
}

/// The real transport.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    /// Build one, or explain why the platform's TLS stack refused.
    pub fn new() -> Result<Self, CliError> {
        let client = reqwest::Client::builder()
            .build()
            .map_err(|err| CliError::failure(format!("cannot start the HTTP client: {err}")))?;
        Ok(Self { client })
    }
}

#[async_trait::async_trait]
impl Transport for ReqwestTransport {
    async fn send(&self, request: &WireRequest) -> Result<WireResponse, TransportFailure> {
        let method = reqwest::Method::from_bytes(request.method.as_str().as_bytes())
            .map_err(|err| TransportFailure(err.to_string()))?;
        let mut builder = self
            .client
            .request(method, &request.url)
            .timeout(Duration::from_millis(request.timeout_ms));
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }

        let response = builder
            .send()
            .await
            .map_err(|err| TransportFailure(err.to_string()))?;
        let status = response.status().as_u16();
        let mut headers = Headers::new();
        for (name, value) in response.headers() {
            if let Ok(text) = value.to_str() {
                headers.insert(name.as_str().to_ascii_lowercase(), text.to_owned());
            }
        }
        // Read bytes, not `text()`: `text()` strips a leading byte-order mark, which a CSV export
        // carries so Excel reads it as UTF-8.
        let bytes = response
            .bytes()
            .await
            .map_err(|err| TransportFailure(err.to_string()))?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        Ok(WireResponse {
            status,
            headers,
            body,
        })
    }
}

/// What the rate-limit headers said on the last response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimitInfo {
    pub limit: Option<u64>,
    pub remaining: Option<u64>,
    pub reset: Option<u64>,
    /// `Retry-After`, already resolved to milliseconds from now.
    pub retry_after_ms: Option<u64>,
}

/// Seconds, or an HTTP date.
///
/// `None` when absent or unreadable, so the caller falls back to backoff instead of guessing.
#[must_use]
pub fn retry_after_ms(raw: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Option<u64> {
    // A year. A broken `Retry-After: 1e300` must not cause an overflow.
    const MAX_MS: f64 = 365.0 * 24.0 * 60.0 * 60.0 * 1000.0;
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.chars().all(|c| c.is_ascii_digit() || c == '.')
        && raw.chars().any(|c| c.is_ascii_digit())
    {
        let seconds: f64 = raw.parse().ok()?;
        if !seconds.is_finite() || seconds < 0.0 {
            return None;
        }
        // `round` rather than a cast: 0.5 s must not become 0 ms.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to a positive, finite value far below the u64 range"
        )]
        return Some((seconds * 1000.0).round().min(MAX_MS) as u64);
    }
    // An HTTP date (RFC 2822); RFC 3339 is accepted too, as some proxies write it.
    let at = chrono::DateTime::parse_from_rfc2822(raw)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(raw))
        .ok()?;
    let delta = at.with_timezone(&chrono::Utc) - now;
    Some(delta.num_milliseconds().max(0).unsigned_abs())
}

fn read_number(headers: &Headers, name: &str) -> Option<u64> {
    headers.get(name)?.trim().parse().ok()
}

/// Pull the four throttle headers out of a response.
#[must_use]
pub fn rate_limit_info(headers: &Headers, now: chrono::DateTime<chrono::Utc>) -> RateLimitInfo {
    RateLimitInfo {
        limit: read_number(headers, "x-ratelimit-limit"),
        remaining: read_number(headers, "x-ratelimit-remaining"),
        reset: read_number(headers, "x-ratelimit-reset"),
        retry_after_ms: retry_after_ms(headers.get("retry-after").map(String::as_str), now),
    }
}

/// 1 s, 2 s, 4 s, capped at 8 s. Only ever used when the server did not say how long to wait.
#[must_use]
pub const fn backoff_ms(attempt: u32) -> u64 {
    let shift = if attempt > 4 {
        3
    } else {
        attempt.saturating_sub(1)
    };
    1000_u64 << shift
}

/// A call to make: relative path, already-substituted ids, and the decisions the dispatcher made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRequest {
    pub method: Method,
    /// Relative to the API base, e.g. `/posts/post_1`.
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<Value>,
    pub idempotency_key: Option<String>,
}

impl ApiRequest {
    /// A read with no query, which is what every poll is.
    #[must_use]
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: Method::Get,
            path: path.into(),
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        }
    }
}

/// A successful call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSuccess {
    pub status: u16,
    pub envelope: Value,
    /// The response body exactly as it arrived.
    ///
    /// Needed because one endpoint answers a file, for which `read_envelope` gives `None` and the
    /// envelope is only the synthetic `{"success": true}`.
    pub body: String,
    pub rate_limit: RateLimitInfo,
}

/// Everything one invocation shares: the base, the key, and the retry budget.
#[derive(Clone)]
pub struct ApiClient {
    transport: Arc<dyn Transport>,
    sleeper: Arc<dyn Sleeper>,
    clock: Arc<dyn Clock>,
    api_base: String,
    api_key: Option<String>,
    user_agent: String,
    timeout_ms: u64,
    retries: u32,
    max_retry_after_ms: u64,
}

/// Written by hand because [`Clock`] is not `Debug`, and so the key is never printed.
impl fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiClient")
            .field("api_base", &self.api_base)
            .field("has_key", &self.api_key.is_some())
            .field("timeout_ms", &self.timeout_ms)
            .field("retries", &self.retries)
            .finish_non_exhaustive()
    }
}

impl ApiClient {
    pub fn new(
        transport: Arc<dyn Transport>,
        sleeper: Arc<dyn Sleeper>,
        clock: Arc<dyn Clock>,
        api_base: impl Into<String>,
        api_key: Option<String>,
        user_agent: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            sleeper,
            clock,
            api_base: api_base.into(),
            api_key,
            user_agent: user_agent.into(),
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
            retries: DEFAULT_RETRIES,
            max_retry_after_ms: MAX_RETRY_AFTER_MS,
        }
    }

    /// `--request-timeout`, in milliseconds.
    #[must_use]
    pub const fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    /// `--retries`.
    #[must_use]
    pub const fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    /// The API base this client is pointed at, for `--dry-run` and error text.
    #[must_use]
    pub fn api_base(&self) -> &str {
        &self.api_base
    }

    /// Build the absolute URL for a call.
    pub fn url_for(&self, request: &ApiRequest) -> Result<String, CliError> {
        let mut url = reqwest::Url::parse(&format!("{}{}", self.api_base, request.path))
            .map_err(|err| {
                CliError::usage(format!("{} is not a usable API base: {err}", self.api_base))
                    .with_hint("Set --base or LOOPTAKE_API_BASE to something like https://looptake.com/api/v1.")
            })?;
        if !request.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in &request.query {
                pairs.append_pair(name, value);
            }
        }
        Ok(url.to_string())
    }

    /// The headers a call carries, in a fixed order so `--dry-run` output is diffable.
    #[must_use]
    pub fn headers_for(&self, request: &ApiRequest, key: &str) -> Vec<(String, String)> {
        // Both header forms are documented; proxies already know to redact Authorization.
        let mut headers = vec![
            ("Authorization".to_owned(), format!("Bearer {key}")),
            ("Accept".to_owned(), "application/json".to_owned()),
            ("User-Agent".to_owned(), self.user_agent.clone()),
        ];
        if request.body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        if let Some(idempotency_key) = &request.idempotency_key {
            headers.push(("Idempotency-Key".to_owned(), idempotency_key.clone()));
        }
        headers
    }

    fn require_key(&self) -> Result<&str, CliError> {
        self.api_key.as_deref().ok_or_else(|| {
            CliError::auth("no API key").with_hint(
                "Set LOOPTAKE_API_KEY, pass --key, or run `looptake login` with the npm CLI.",
            )
        })
    }

    /// Perform one API call, with retries.
    pub async fn call(
        &self,
        request: &ApiRequest,
        output: &Output,
        verbose: bool,
    ) -> Result<ApiSuccess, CliError> {
        let key = self.require_key()?;
        let url = self.url_for(request)?;
        let headers = self.headers_for(request, key);
        let body = match &request.body {
            Some(value) => Some(serde_json::to_string(value).map_err(|err| {
                CliError::failure(format!("cannot encode the request body: {err}"))
            })?),
            None => None,
        };
        let repeatable = request
            .method
            .is_repeatable(request.idempotency_key.is_some());

        let wire = WireRequest {
            method: request.method,
            url: url.clone(),
            headers,
            body,
            timeout_ms: self.timeout_ms,
        };

        let mut attempt: u32 = 0;
        loop {
            attempt += 1;
            if verbose {
                let suffix = if attempt > 1 {
                    format!(" (attempt {attempt})")
                } else {
                    String::new()
                };
                output.note(&format!("{} {url}{suffix}", request.method));
            }

            let response = match self.transport.send(&wire).await {
                Ok(response) => response,
                Err(failure) => {
                    // A transport failure has no envelope, so it can only be retried or reported.
                    if repeatable && attempt <= self.retries {
                        let delay = backoff_ms(attempt);
                        output.note(&format!("retrying after {delay}ms (network)"));
                        self.sleeper.sleep_ms(delay).await;
                        continue;
                    }
                    return Err(CliError::failure(format!("request failed: {failure}"))
                        .with_hint(format!("{} {url}", request.method)));
                }
            };

            let now = self.clock.now();
            let rate_limit = rate_limit_info(&response.headers, now);
            let envelope = read_envelope(&response.body);
            if verbose {
                let budget = match (rate_limit.remaining, rate_limit.limit) {
                    (Some(remaining), Some(limit)) => format!(" ratelimit {remaining}/{limit}"),
                    _ => String::new(),
                };
                output.note(&format!("← {}{budget}", response.status));
            }

            if response.status == 429 {
                // Respect the server's number; guessing makes clients retry at the same wrong time.
                let wait = rate_limit
                    .retry_after_ms
                    .unwrap_or_else(|| backoff_ms(attempt));
                if wait <= self.max_retry_after_ms && attempt <= self.retries {
                    output.note(&format!("retrying after {wait}ms (rate_limited)"));
                    self.sleeper.sleep_ms(wait).await;
                    continue;
                }
            }

            if response.status >= 500 && repeatable && attempt <= self.retries {
                let delay = backoff_ms(attempt);
                output.note(&format!("retrying after {delay}ms (server)"));
                self.sleeper.sleep_ms(delay).await;
                continue;
            }

            let succeeded = (200..300).contains(&response.status)
                && envelope
                    .as_ref()
                    .and_then(|value| value.get("success"))
                    .is_none_or(|success| success != &Value::Bool(false));
            if !succeeded {
                return Err(error_from_envelope(
                    response.status,
                    envelope,
                    rate_limit,
                    request.method,
                    &url,
                ));
            }

            return Ok(ApiSuccess {
                status: response.status,
                // A 200 with an empty body is legal; the stand-in envelope keeps stdout one JSON
                // value.
                envelope: envelope.unwrap_or_else(|| serde_json::json!({"success": true})),
                body: response.body,
                rate_limit,
            });
        }
    }
}

fn read_envelope(body: &str) -> Option<Value> {
    if body.trim().is_empty() {
        return None;
    }
    serde_json::from_str(body).ok()
}

/// The envelope decides the error.
///
/// The status is consulted only when there is no envelope (a proxy error page, non-JSON body).
#[must_use]
pub fn error_from_envelope(
    status: u16,
    envelope: Option<Value>,
    rate_limit: RateLimitInfo,
    method: Method,
    url: &str,
) -> CliError {
    let declared = envelope
        .as_ref()
        .and_then(|value| value.get("error"))
        .and_then(|error| error.get("type"))
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<ApiErrorType>().ok());
    let kind = declared.unwrap_or_else(|| type_for_status(status));

    let message = envelope
        .as_ref()
        .and_then(|value| value.get("error"))
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .map_or_else(
            || format!("{method} {url} failed with HTTP {status}"),
            ToOwned::to_owned,
        );

    let mut error = CliError::new(kind, message)
        .with_exit(exit_for(kind))
        .with_response(status, envelope);
    if let Some(hint) = hint_for(kind, rate_limit) {
        error = error.with_hint(hint);
    }
    error
}

/// Fallback taxonomy for responses that never reached the API (a proxy 502, a captive portal).
/// Not consulted when the envelope has a type.
const fn type_for_status(status: u16) -> ApiErrorType {
    match status {
        400 => ApiErrorType::InvalidInput,
        401 => ApiErrorType::Unauthorized,
        402 => ApiErrorType::UsageLimitReached,
        403 => ApiErrorType::ForbiddenScope,
        404 => ApiErrorType::NotFound,
        409 => ApiErrorType::Conflict,
        429 => ApiErrorType::RateLimited,
        _ => ApiErrorType::InternalError,
    }
}

fn hint_for(kind: ApiErrorType, rate_limit: RateLimitInfo) -> Option<String> {
    match kind {
        ApiErrorType::RateLimited | ApiErrorType::QuotaExceeded => rate_limit
            .retry_after_ms
            .map(|ms| format!("Retry-After: {}s", ms.div_ceil(1000))),
        ApiErrorType::Unauthorized => {
            Some("Check LOOPTAKE_API_KEY, or run `looptake login`.".to_owned())
        }
        ApiErrorType::ForbiddenScope => Some(
            "Issue a key carrying the scope named above. Scopes cannot be added to an existing key."
                .to_owned(),
        ),
        ApiErrorType::UsageLimitReached => Some(
            "Nothing was reserved. Run it on an unlimited model, use your own provider keys, \
             upgrade, or wait for the reset."
                .to_owned(),
        ),
        ApiErrorType::EmailUnverified => Some(
            "The team owner opens the link in the verification email, or sends a new one from \
             the app."
                .to_owned(),
        ),
        _ => None,
    }
}

/// Percent-encode one path segment.
///
/// A stray `/` or `?` in an id from a shell variable would otherwise address a different route.
#[must_use]
pub fn encode_path_segment(raw: &str) -> String {
    const HEX: [char; 16] = [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
    ];
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            other => {
                out.push('%');
                out.push(HEX[usize::from(other >> 4)]);
                out.push(HEX[usize::from(other & 0x0f)]);
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod testing {
    //! A transport a test can script, and a sleeper that records instead of waiting.

    use std::sync::Mutex;

    use super::{Headers, Sleeper, Transport, TransportFailure, WireRequest, WireResponse};

    /// What the fake transport answers with, in order.
    #[derive(Debug, Clone)]
    pub(crate) enum Reply {
        /// A status, a JSON body and any headers the test wants read back.
        Response(u16, serde_json::Value, Vec<(&'static str, &'static str)>),
        /// A status and a body that is not JSON, byte for byte (for the endpoint that answers a
        /// file).
        Raw(u16, &'static str, Vec<(&'static str, &'static str)>),
        /// The socket failed before a status arrived.
        Failure(&'static str),
    }

    impl Reply {
        pub(crate) fn ok(body: serde_json::Value) -> Self {
            Self::Response(200, body, Vec::new())
        }

        pub(crate) fn status(status: u16, body: serde_json::Value) -> Self {
            Self::Response(status, body, Vec::new())
        }
    }

    /// Answers a scripted queue and records everything it was asked to send.
    ///
    /// The last reply repeats, so poll tests need not predict the call count.
    #[derive(Debug)]
    pub(crate) struct FakeTransport {
        replies: Mutex<Vec<Reply>>,
        pub(crate) sent: Mutex<Vec<WireRequest>>,
    }

    impl FakeTransport {
        pub(crate) fn new(replies: Vec<Reply>) -> Self {
            Self {
                replies: Mutex::new(replies),
                sent: Mutex::new(Vec::new()),
            }
        }

        pub(crate) fn requests(&self) -> Vec<WireRequest> {
            self.sent.lock().expect("not poisoned").clone()
        }

        pub(crate) fn count(&self) -> usize {
            self.sent.lock().expect("not poisoned").len()
        }
    }

    #[async_trait::async_trait]
    impl Transport for FakeTransport {
        async fn send(&self, request: &WireRequest) -> Result<WireResponse, TransportFailure> {
            self.sent
                .lock()
                .expect("not poisoned")
                .push(request.clone());
            let mut replies = self.replies.lock().expect("not poisoned");
            let reply = if replies.len() > 1 {
                replies.remove(0)
            } else {
                replies.first().cloned().unwrap_or(Reply::Response(
                    404,
                    serde_json::json!({"success": false, "error": {"type": "not_found", "message": "the fake transport ran out of replies"}}),
                    Vec::new(),
                ))
            };
            match reply {
                Reply::Response(status, body, headers) => Ok(WireResponse {
                    status,
                    headers: headers
                        .into_iter()
                        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
                        .collect::<Headers>(),
                    body: body.to_string(),
                }),
                Reply::Raw(status, body, headers) => Ok(WireResponse {
                    status,
                    headers: headers
                        .into_iter()
                        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
                        .collect::<Headers>(),
                    body: body.to_owned(),
                }),
                Reply::Failure(message) => Err(TransportFailure(message.to_owned())),
            }
        }
    }

    /// Records what it was asked to wait for and advances the clock by that much.
    #[derive(Debug)]
    pub(crate) struct RecordingSleeper {
        pub(crate) slept: Mutex<Vec<u64>>,
        clock: std::sync::Arc<looptake_core::FixedClock>,
    }

    impl RecordingSleeper {
        pub(crate) fn new(clock: std::sync::Arc<looptake_core::FixedClock>) -> Self {
            Self {
                slept: Mutex::new(Vec::new()),
                clock,
            }
        }

        pub(crate) fn waits(&self) -> Vec<u64> {
            self.slept.lock().expect("not poisoned").clone()
        }

        pub(crate) fn total_ms(&self) -> u64 {
            self.waits().iter().sum()
        }
    }

    #[async_trait::async_trait]
    impl Sleeper for RecordingSleeper {
        async fn sleep_ms(&self, millis: u64) {
            self.slept.lock().expect("not poisoned").push(millis);
            // Advance the clock so a poll loop can reach its deadline instead of looping forever.
            self.clock.advance(chrono::TimeDelta::milliseconds(
                i64::try_from(millis).unwrap_or(i64::MAX),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{FakeTransport, RecordingSleeper, Reply};
    use super::*;
    use crate::output::Buffer;
    use chrono::TimeZone as _;
    use looptake_core::FixedClock;
    use serde_json::json;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc
            .with_ymd_and_hms(2026, 8, 12, 12, 0, 0)
            .single()
            .expect("a real instant")
    }

    struct Harness {
        client: ApiClient,
        transport: Arc<FakeTransport>,
        sleeper: Arc<RecordingSleeper>,
        output: Output,
        stderr: Arc<Buffer>,
    }

    fn harness(replies: Vec<Reply>) -> Harness {
        let clock = Arc::new(FixedClock::new(now()));
        let transport = Arc::new(FakeTransport::new(replies));
        let sleeper = Arc::new(RecordingSleeper::new(clock.clone()));
        let stdout = Arc::new(Buffer::default());
        let stderr = Arc::new(Buffer::default());
        let output = Output::new(stdout, stderr.clone(), false, false, Some(false), true);
        let client = ApiClient::new(
            transport.clone(),
            sleeper.clone(),
            clock,
            "https://api.test/api/v1",
            Some("lt_test_key".to_owned()),
            "looptake-cli/test",
        );
        Harness {
            client,
            transport,
            sleeper,
            output,
            stderr,
        }
    }

    #[tokio::test]
    async fn a_body_that_is_not_an_envelope_survives_the_client_intact() {
        // The endpoint that answers a file. `read_envelope` gives `None` for a CSV, so the raw
        // body must be kept or the CLI would print nothing.
        //
        // The byte-order mark is deliberate: it is the byte a decoder is most likely to eat.
        // The transport half is covered by the npm CLI's loopback test; this covers the rest.
        const FILE: &str = "\u{feff}\"postId\",\"views\"\r\n\"973821cf\",\"4820\"\r\n";
        let harness = harness(vec![Reply::Raw(
            200,
            FILE,
            vec![("content-type", "text/csv; charset=utf-8")],
        )]);
        let success = harness
            .client
            .call(
                &ApiRequest::get("/analytics/export"),
                &harness.output,
                false,
            )
            .await
            .expect("a 200");

        assert_eq!(success.body, FILE, "the file did not survive the client");
        assert!(success.body.starts_with('\u{feff}'), "the mark was eaten");
        // The envelope is the empty stand-in, which is why the raw copy is needed.
        assert_eq!(success.envelope, json!({"success": true}));
    }

    #[test]
    fn retry_after_is_read_as_seconds_or_as_a_date() {
        assert_eq!(retry_after_ms(Some("30"), now()), Some(30_000));
        assert_eq!(retry_after_ms(Some("0.5"), now()), Some(500));
        assert_eq!(retry_after_ms(Some("  12 "), now()), Some(12_000));
        assert_eq!(retry_after_ms(None, now()), None);
        assert_eq!(retry_after_ms(Some(""), now()), None);
        assert_eq!(retry_after_ms(Some("soon"), now()), None);

        let later = now() + chrono::TimeDelta::seconds(45);
        let http_date = later.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        assert_eq!(retry_after_ms(Some(&http_date), now()), Some(45_000));

        // A date in the past is zero, not a negative sleep.
        let past = (now() - chrono::TimeDelta::seconds(10))
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();
        assert_eq!(retry_after_ms(Some(&past), now()), Some(0));
    }

    #[test]
    fn backoff_is_one_two_four_then_capped() {
        assert_eq!(backoff_ms(1), 1000);
        assert_eq!(backoff_ms(2), 2000);
        assert_eq!(backoff_ms(3), 4000);
        assert_eq!(backoff_ms(4), 8000);
        assert_eq!(backoff_ms(9), 8000);
    }

    #[tokio::test]
    async fn a_429_is_retried_after_retry_after_rather_than_after_a_guess() {
        let h = harness(vec![
            Reply::Response(
                429,
                json!({"success": false, "error": {"type": "rate_limited", "message": "slow down"}}),
                vec![("retry-after", "30")],
            ),
            Reply::ok(json!({"success": true, "data": {"id": "post_1"}})),
        ]);
        let result = h
            .client
            .call(&ApiRequest::get("/posts/post_1"), &h.output, false)
            .await
            .expect("the retry succeeds");
        assert_eq!(result.status, 200);
        // 30s from the header, not the 1s the backoff would have guessed.
        assert_eq!(h.sleeper.waits(), vec![30_000]);
        assert_eq!(h.transport.count(), 2);
    }

    #[tokio::test]
    async fn a_429_that_outlives_the_retries_is_reported_with_the_rate_limited_type() {
        let h = harness(vec![Reply::Response(
            429,
            json!({"success": false, "error": {"type": "rate_limited", "message": "slow down"}}),
            vec![("retry-after", "2")],
        )]);
        let err = h
            .client
            .call(&ApiRequest::get("/posts"), &h.output, false)
            .await
            .expect_err("stays rate limited");
        assert_eq!(err.kind, ApiErrorType::RateLimited);
        assert_eq!(err.exit, crate::exit::Exit::RateLimited);
        assert_eq!(err.hint.as_deref(), Some("Retry-After: 2s"));
        // Two retries, then it gives up rather than looping.
        assert_eq!(h.transport.count(), 3);
    }

    #[tokio::test]
    async fn a_retry_after_beyond_the_window_is_reported_instead_of_slept_through() {
        // 20 minutes is a monthly quota resetting, not a bucket refilling.
        let h = harness(vec![Reply::Response(
            429,
            json!({"success": false, "error": {"type": "quota_exceeded", "message": "plan limit"}}),
            vec![("retry-after", "1200")],
        )]);
        let err = h
            .client
            .call(&ApiRequest::get("/posts"), &h.output, false)
            .await
            .expect_err("gives up");
        // 7, not 8: a scheduled job must not loop on a plan quota. The long `Retry-After` is what
        // tells the two 429s apart.
        assert_eq!(err.exit, crate::exit::Exit::Quota);
        assert_eq!(h.sleeper.waits(), Vec::<u64>::new());
        assert_eq!(h.transport.count(), 1);
    }

    #[tokio::test]
    async fn a_post_without_an_idempotency_key_is_never_retried() {
        // A blind retry of an unkeyed POST could publish twice.
        let h = harness(vec![Reply::Failure("connection reset")]);
        let request = ApiRequest {
            method: Method::Post,
            path: "/posts".to_owned(),
            query: Vec::new(),
            body: Some(json!({"caption": "hi"})),
            idempotency_key: None,
        };
        let err = h
            .client
            .call(&request, &h.output, false)
            .await
            .expect_err("no retry, no success");
        assert!(err.message.contains("connection reset"), "{}", err.message);
        assert_eq!(h.transport.count(), 1);
    }

    #[tokio::test]
    async fn a_keyed_post_is_retried_because_the_api_replays_it() {
        let h = harness(vec![
            Reply::Failure("connection reset"),
            Reply::Response(
                201,
                json!({"success": true, "data": {"id": "post_1"}}),
                vec![],
            ),
        ]);
        let request = ApiRequest {
            method: Method::Post,
            path: "/posts".to_owned(),
            query: Vec::new(),
            body: Some(json!({"caption": "hi"})),
            idempotency_key: Some("ob-cli-abc".to_owned()),
        };
        let result = h
            .client
            .call(&request, &h.output, false)
            .await
            .expect("replayed");
        assert_eq!(result.status, 201);
        assert_eq!(h.sleeper.waits(), vec![1000]);
    }

    #[tokio::test]
    async fn a_500_is_retried_for_a_read_and_then_reported() {
        let h = harness(vec![Reply::status(
            500,
            json!({"success": false, "error": {"type": "internal_error", "message": "boom"}}),
        )]);
        let err = h
            .client
            .call(&ApiRequest::get("/posts"), &h.output, false)
            .await
            .expect_err("stays broken");
        assert_eq!(err.exit, crate::exit::Exit::Failure);
        assert_eq!(h.transport.count(), 3);
        assert_eq!(h.sleeper.waits(), vec![1000, 2000]);
    }

    #[tokio::test]
    async fn the_envelope_decides_the_error_and_not_the_status() {
        // A gateway that answers 200 with a failure envelope must not be read as success.
        let h = harness(vec![Reply::status(
            200,
            json!({"success": false, "error": {"type": "conflict", "message": "already published"}}),
        )]);
        let err = h
            .client
            .call(&ApiRequest::get("/posts/post_1"), &h.output, false)
            .await
            .expect_err("a failure envelope is a failure");
        assert_eq!(err.kind, ApiErrorType::Conflict);
        assert_eq!(err.exit, crate::exit::Exit::Conflict);
    }

    #[tokio::test]
    async fn a_body_that_is_not_json_falls_back_to_the_status() {
        let h = harness(vec![Reply::Response(
            502,
            json!("<html>bad gateway"),
            vec![],
        )]);
        let err = h
            .client
            .call(&ApiRequest::get("/posts"), &h.output, false)
            .await
            .expect_err("502");
        assert_eq!(err.kind, ApiErrorType::InternalError);
        assert!(err.message.contains("HTTP 502"), "{}", err.message);
    }

    #[tokio::test]
    async fn a_missing_key_fails_before_anything_is_sent() {
        let clock = Arc::new(FixedClock::new(now()));
        let transport = Arc::new(FakeTransport::new(vec![Reply::ok(
            json!({"success": true}),
        )]));
        let client = ApiClient::new(
            transport.clone(),
            Arc::new(RecordingSleeper::new(clock.clone())),
            clock,
            "https://api.test/api/v1",
            None,
            "looptake-cli/test",
        );
        let stdout = Arc::new(Buffer::default());
        let output = Output::new(
            stdout,
            Arc::new(Buffer::default()),
            false,
            false,
            Some(false),
            true,
        );
        let err = client
            .call(&ApiRequest::get("/me"), &output, false)
            .await
            .expect_err("no key");
        assert_eq!(err.exit, crate::exit::Exit::Auth);
        assert_eq!(transport.count(), 0, "nothing may leave without a key");
    }

    #[tokio::test]
    async fn the_request_carries_the_key_the_agent_and_the_idempotency_header() {
        let h = harness(vec![Reply::ok(json!({"success": true, "data": {}}))]);
        let request = ApiRequest {
            method: Method::Post,
            path: "/posts".to_owned(),
            query: vec![("workspaceId".to_owned(), "ws_1".to_owned())],
            body: Some(json!({"caption": "hi"})),
            idempotency_key: Some("ob-cli-abc".to_owned()),
        };
        h.client
            .call(&request, &h.output, true)
            .await
            .expect("sent");
        let sent = h.transport.requests();
        let wire = sent.first().expect("one request");
        assert_eq!(wire.url, "https://api.test/api/v1/posts?workspaceId=ws_1");
        assert!(
            wire.headers
                .contains(&("Authorization".to_owned(), "Bearer lt_test_key".to_owned()))
        );
        assert!(
            wire.headers
                .contains(&("Idempotency-Key".to_owned(), "ob-cli-abc".to_owned()))
        );
        assert!(
            wire.headers
                .contains(&("Content-Type".to_owned(), "application/json".to_owned()))
        );
        assert_eq!(wire.body.as_deref(), Some("{\"caption\":\"hi\"}"));
        // --verbose logs go to stderr, never to stdout.
        assert!(
            h.stderr
                .contents()
                .contains("POST https://api.test/api/v1/posts")
        );
    }

    #[test]
    fn a_path_segment_that_could_change_the_route_is_encoded() {
        assert_eq!(encode_path_segment("post_9d21c7"), "post_9d21c7");
        assert_eq!(encode_path_segment("../me"), "..%2Fme");
        assert_eq!(encode_path_segment("a b"), "a%20b");
    }
}
