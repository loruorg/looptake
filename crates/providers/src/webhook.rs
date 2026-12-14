//! Delivering a signed event to a URL the customer chose.
//!
//! An SSRF surface whose response body the customer can read back, so [`UrlGuard`] runs on every
//! send and the connection is pinned to the vetted addresses. Not [`HttpTransport`](crate::HttpTransport):
//! retries live in the job queue, and any HTTP status is `Ok` for the caller to judge.
//! Signature: `Looptake-Signature: t=<unix>,v1=<hex hmac-sha-256 of "<t>.<body>">`.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;

use crate::error::{ProviderError, ProviderResult};
use crate::site::{Resolver, SystemResolver, UrlGuard};

/// The header carrying the timestamp and the MAC.
pub const SIGNATURE_HEADER: &str = "Looptake-Signature";
/// The header carrying the event name, so a receiver can route without parsing the body.
pub const EVENT_HEADER: &str = "Looptake-Event";
/// The header carrying the delivery id, the idempotency key a receiver deduplicates on
/// (delivery is at-least-once).
pub const DELIVERY_HEADER: &str = "Looptake-Delivery";

/// How old a timestamp a receiver should still accept. Published for the receiver's check; not
/// enforced here.
pub const SIGNATURE_TOLERANCE: Duration = Duration::from_mins(5);

/// Per-attempt deadline for a customer's endpoint. Short because the worker holds a job lease
/// while it waits.
pub const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);

/// How much of an endpoint's response we keep (2 KiB).
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024;

/// One delivery, ready to send. `body` is the exact signed bytes; re-serialising could reorder
/// keys and break the signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookDelivery {
    /// Where it goes.
    pub url: String,
    /// The exact bytes that were signed and that will be sent.
    pub body: String,
    /// Every header to set, including the signature.
    pub headers: BTreeMap<&'static str, String>,
}

/// What an endpoint answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookResponse {
    /// The status code, whatever it was. A 500 is a response, not an error.
    pub status: u16,
    /// The first [`MAX_RESPONSE_BYTES`] of the body, lossily decoded.
    pub body: String,
}

impl WebhookResponse {
    /// Whether the endpoint accepted the event: any 2xx. Redirects are not followed, so a 3xx
    /// means the event went nowhere.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        self.status >= 200 && self.status < 300
    }
}

/// The `Looptake-Signature` header value for one delivery: `t=<unix>,v1=<hex>`, MAC over
/// `<t>.<body>`. The timestamp is signed, so a captured delivery cannot be replayed with a new `t`.
#[must_use]
pub fn signature(secret: &str, timestamp_s: i64, body: &str) -> String {
    format!("t={timestamp_s},v1={}", mac_hex(secret, timestamp_s, body))
}

/// The hex MAC alone, for a receiver-side comparison in a test.
#[must_use]
pub fn mac_hex(secret: &str, timestamp_s: i64, body: &str) -> String {
    // HMAC accepts any key length, so this branch is unreachable; no `expect`, because a panic
    // would kill a worker holding a job lease.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(timestamp_s.to_string().as_bytes());
    mac.update(b".");
    mac.update(body.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            use fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Where a signed event is posted. A trait so tests can script a customer's server.
#[async_trait]
pub trait WebhookSender: Send + Sync + fmt::Debug {
    /// Post one delivery.
    ///
    /// # Errors
    ///
    /// [`ProviderError`] only when there was no response: refused connection, timeout, or a URL
    /// the guard refused. Any returned status is `Ok`.
    async fn deliver(&self, delivery: &WebhookDelivery) -> ProviderResult<WebhookResponse>;
}

/// The shipping sender: one guarded, pinned, deadlined, redirect-free POST.
#[derive(Clone)]
pub struct HttpWebhookSender {
    client: reqwest::Client,
    guard: UrlGuard,
    resolver: Arc<dyn Resolver>,
    timeout: Duration,
}

impl fmt::Debug for HttpWebhookSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpWebhookSender")
            .field("policy", &self.guard.policy())
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl HttpWebhookSender {
    /// A sender over `client`, refusing anything that is not a public address.
    #[must_use]
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            guard: UrlGuard::public(),
            resolver: Arc::new(SystemResolver),
            timeout: DELIVERY_TIMEOUT,
        }
    }

    /// Replace the resolver the guard consults, so a test can check the connection uses the
    /// vetted address.
    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<dyn Resolver>) -> Self {
        self.resolver = resolver;
        self
    }

    /// A sender over its own client: no redirects, and a connect timeout well inside the
    /// per-attempt deadline.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the TLS backend will not build a client.
    pub fn with_default_client() -> ProviderResult<Self> {
        let client = crate::http::default_client_builder()
            .timeout(DELIVERY_TIMEOUT)
            .build()
            .map_err(|_| ProviderError::Config("the webhook HTTP client could not be built"))?;
        Ok(Self::new(client))
    }

    /// A sender that also permits loopback, for tests against a local server.
    #[must_use]
    pub fn for_tests(client: reqwest::Client) -> Self {
        Self {
            client,
            guard: UrlGuard::for_tests(),
            resolver: Arc::new(SystemResolver),
            timeout: DELIVERY_TIMEOUT,
        }
    }

    /// Override the per-attempt deadline.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The deadline in force.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.timeout
    }

    /// A client that can only connect to `addresses`, so DNS rebinding cannot swap in a private
    /// address after [`UrlGuard::resolve_via`] vetted it. Built per delivery, since addresses are
    /// re-checked every attempt. An IP literal keeps the injected client (no name, no race).
    fn pinned_client(
        &self,
        url: &url::Url,
        addresses: &[std::net::SocketAddr],
    ) -> ProviderResult<reqwest::Client> {
        let Some(url::Host::Domain(host)) = url.host() else {
            return Ok(self.client.clone());
        };
        crate::http::default_client_builder()
            .timeout(self.timeout)
            .resolve_to_addrs(host, addresses)
            .build()
            .map_err(|_| ProviderError::Config("the pinned webhook HTTP client could not be built"))
    }
}

/// Read at most [`MAX_RESPONSE_BYTES`] of an endpoint's answer, streamed and cut before
/// buffering. Over the cap is not an error: the delivery happened, the excess is dropped.
async fn read_capped(response: reqwest::Response) -> String {
    use futures::StreamExt as _;

    let mut buffer: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while buffer.len() < MAX_RESPONSE_BYTES {
        let Some(Ok(chunk)) = stream.next().await else {
            // Body ended or connection broke: whatever arrived is the answer.
            break;
        };
        let take = chunk.len().min(MAX_RESPONSE_BYTES - buffer.len());
        buffer.extend_from_slice(&chunk[..take]);
    }
    // Dropping the stream here closes the connection without draining the rest.
    String::from_utf8_lossy(&buffer).into_owned()
}

#[async_trait]
impl WebhookSender for HttpWebhookSender {
    async fn deliver(&self, delivery: &WebhookDelivery) -> ProviderResult<WebhookResponse> {
        // Shape, then DNS, then connect, re-resolved on every attempt: a name can turn internal.
        let url = self.guard.parse(&delivery.url)?;
        let addresses = self.guard.resolve_via(&url, self.resolver.as_ref()).await?;
        let client = self.pinned_client(&url, &addresses)?;

        let mut request = client
            .post(url.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(delivery.body.clone());
        for (name, value) in &delivery.headers {
            request = request.header(*name, value);
        }

        // The deadline covers the body read too, so a trickling endpoint cannot hold the lease.
        let work = async {
            let response = request.send().await.map_err(|error| {
                if error.is_timeout() {
                    ProviderError::Timeout {
                        provider: PROVIDER,
                        timeout: self.timeout,
                    }
                } else {
                    ProviderError::Transport {
                        provider: PROVIDER,
                        message: error.to_string(),
                    }
                }
            })?;
            let status = response.status().as_u16();
            Ok::<_, ProviderError>(WebhookResponse {
                status,
                body: read_capped(response).await,
            })
        };

        match tokio::time::timeout(self.timeout, work).await {
            Ok(result) => result,
            Err(_) => Err(ProviderError::Timeout {
                provider: PROVIDER,
                timeout: self.timeout,
            }),
        }
    }
}

/// The attribution string on a delivery failure.
const PROVIDER: &str = "webhook";

/// A sender that answers from a script and records what it was asked to send.
#[derive(Debug, Default)]
pub struct FakeWebhookSender {
    inner: std::sync::Mutex<FakeState>,
}

#[derive(Debug, Default)]
struct FakeState {
    sent: Vec<WebhookDelivery>,
    /// Answers, taken from the front. An empty queue answers 200.
    scripted: std::collections::VecDeque<ProviderResult<WebhookResponse>>,
}

impl FakeWebhookSender {
    /// A sender that accepts everything with a 200.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue the next answer.
    pub fn push_response(&self, status: u16, body: &str) {
        self.lock().scripted.push_back(Ok(WebhookResponse {
            status,
            body: body.to_owned(),
        }));
    }

    /// Queue a transport failure: no response at all.
    pub fn push_error(&self, error: ProviderError) {
        self.lock().scripted.push_back(Err(error));
    }

    /// Everything sent, in order.
    #[must_use]
    pub fn sent(&self) -> Vec<WebhookDelivery> {
        self.lock().sent.clone()
    }

    /// The most recent delivery.
    #[must_use]
    pub fn last(&self) -> Option<WebhookDelivery> {
        self.lock().sent.last().cloned()
    }

    /// How many deliveries were attempted.
    #[must_use]
    pub fn count(&self) -> usize {
        self.lock().sent.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl WebhookSender for FakeWebhookSender {
    async fn deliver(&self, delivery: &WebhookDelivery) -> ProviderResult<WebhookResponse> {
        // The guard runs in the fake too, as far as it can without DNS: shape always, and the
        // address whenever the host is a literal.
        let url = UrlGuard::public().parse(&delivery.url)?;
        if let Some(url::Host::Ipv4(v4)) = url.host()
            && !UrlGuard::public().permits(std::net::IpAddr::V4(v4))
        {
            return Err(ProviderError::Blocked {
                url: delivery.url.clone(),
                reason: crate::error::BlockReason::PrivateAddress,
            });
        }
        if let Some(url::Host::Ipv6(v6)) = url.host()
            && !UrlGuard::public().permits(std::net::IpAddr::V6(v6))
        {
            return Err(ProviderError::Blocked {
                url: delivery.url.clone(),
                reason: crate::error::BlockReason::PrivateAddress,
            });
        }

        let mut state = self.lock();
        state.sent.push(delivery.clone());
        state.scripted.pop_front().unwrap_or(Ok(WebhookResponse {
            status: 200,
            body: String::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivery(url: &str, body: &str) -> WebhookDelivery {
        let mut headers = BTreeMap::new();
        headers.insert(
            SIGNATURE_HEADER,
            signature("whsec_test", 1_772_000_000, body),
        );
        headers.insert(EVENT_HEADER, "post.published".to_owned());
        headers.insert(
            DELIVERY_HEADER,
            "0192f5a7-c114-4d2e-9b3a-5f6011223344".to_owned(),
        );
        WebhookDelivery {
            url: url.to_owned(),
            body: body.to_owned(),
            headers,
        }
    }

    #[test]
    fn the_timestamp_is_inside_the_signed_message() {
        // The MAC covers `t`, so the two signatures below must differ.
        let body = r#"{"event":"post.published"}"#;
        let first = mac_hex("whsec_k", 1_772_000_000, body);
        let second = mac_hex("whsec_k", 1_772_000_060, body);
        assert_ne!(first, second, "moving `t` must invalidate the MAC");

        let header = signature("whsec_k", 1_772_000_000, body);
        assert_eq!(header, format!("t=1772000000,v1={first}"));
        assert!(header.starts_with("t="));
        assert!(header.contains(",v1="));
    }

    #[test]
    fn a_different_secret_or_body_produces_a_different_mac() {
        let body = r#"{"a":1}"#;
        let base = mac_hex("whsec_one", 42, body);
        assert_ne!(base, mac_hex("whsec_two", 42, body));
        assert_ne!(base, mac_hex("whsec_one", 42, r#"{"a":2}"#));
        assert_eq!(base.len(), 64, "sha-256, hex: {base}");
        assert!(base.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn the_recipe_a_customer_follows_reproduces_the_header() {
        // The verification recipe from `/developers/docs/webhooks`. Change both together.
        let body = r#"{"event":"usage.threshold","data":{"threshold":80}}"#;
        let header = signature("whsec_abc", 1_772_003_600, body);

        let mut timestamp = None;
        let mut received = None;
        for part in header.split(',') {
            match part.split_once('=') {
                Some(("t", value)) => timestamp = value.parse::<i64>().ok(),
                Some(("v1", value)) => received = Some(value.to_owned()),
                _ => {}
            }
        }
        let timestamp = timestamp.expect("a t");
        assert_eq!(
            received.as_deref(),
            Some(mac_hex("whsec_abc", timestamp, body).as_str())
        );
    }

    #[tokio::test]
    async fn the_fake_refuses_an_address_the_guard_would() {
        // The fake must run the guard, or delivery tests pass against 127.0.0.1.
        let sender = FakeWebhookSender::new();
        let blocked = sender
            .deliver(&delivery("https://127.0.0.1/hook", "{}"))
            .await;
        assert!(
            matches!(blocked, Err(ProviderError::Blocked { .. })),
            "{blocked:?}"
        );
        assert_eq!(
            sender.count(),
            0,
            "a blocked delivery was still recorded as sent"
        );
    }

    #[tokio::test]
    async fn the_fake_answers_from_its_script_and_then_with_a_200() {
        let sender = FakeWebhookSender::new();
        sender.push_response(503, "upstream down");
        sender.push_error(ProviderError::Timeout {
            provider: "webhook",
            timeout: DELIVERY_TIMEOUT,
        });

        let first = sender
            .deliver(&delivery("https://northwind.example/h", "{}"))
            .await
            .expect("a response");
        assert_eq!(first.status, 503);
        assert!(!first.is_accepted());

        assert!(
            sender
                .deliver(&delivery("https://northwind.example/h", "{}"))
                .await
                .is_err()
        );

        let third = sender
            .deliver(&delivery("https://northwind.example/h", "{}"))
            .await
            .expect("a response");
        assert!(third.is_accepted());
        assert_eq!(sender.count(), 3);
    }

    #[tokio::test]
    async fn every_delivery_carries_the_three_headers_and_a_json_body() {
        let sender = FakeWebhookSender::new();
        let body = r#"{"event":"post.published"}"#;
        sender
            .deliver(&delivery("https://northwind.example/h", body))
            .await
            .expect("sent");
        let sent = sender.last().expect("a delivery");
        assert_eq!(sent.body, body, "the bytes sent must be the bytes signed");
        for header in [SIGNATURE_HEADER, EVENT_HEADER, DELIVERY_HEADER] {
            assert!(sent.headers.contains_key(header), "{header} is missing");
        }
    }

    #[tokio::test]
    async fn a_delivery_connects_only_to_the_address_the_guard_vetted() {
        // Pinning defeats DNS rebinding. `pinned.invalid` (RFC 6761) never resolves in real DNS,
        // and the guard's resolver maps it to the mock server, so the delivery can only succeed
        // if the connection uses the vetted addresses: there is no second lookup.
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/hook"))
            .respond_with(ResponseTemplate::new(202).set_body_string("queued"))
            .expect(1)
            .mount(&server)
            .await;
        let port = server.address().port();

        let sender = HttpWebhookSender::for_tests(
            crate::http::default_client_builder()
                .build()
                .expect("a client"),
        )
        .with_resolver(Arc::new(crate::site::FakeResolver::loopback(&[
            "pinned.invalid",
        ])));

        let response = sender
            .deliver(&delivery(
                &format!("http://pinned.invalid:{port}/hook"),
                "{}",
            ))
            .await
            .expect("the pinned address answered");
        assert_eq!(response.status, 202);
        assert_eq!(response.body, "queued");
    }

    #[tokio::test]
    async fn a_hostname_resolving_into_our_network_is_refused_before_any_connection() {
        // Pinning is worthless without vetting: a host resolving to the metadata service is
        // refused outright.
        let sender = HttpWebhookSender::new(
            crate::http::default_client_builder()
                .build()
                .expect("a client"),
        )
        .with_resolver(Arc::new(crate::site::FakeResolver::new().with_host(
            "hook.northwind.example",
            [std::net::IpAddr::from([169, 254, 169, 254])],
        )));

        let error = sender
            .deliver(&delivery("https://hook.northwind.example/h", "{}"))
            .await
            .expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: crate::error::BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn an_endpoint_that_answers_with_a_huge_body_is_cut_off_rather_than_buffered() {
        // The server declares 4 MB, sends 8 KiB, then stalls past the deadline. Reading to the cap
        // returns at once; buffering the whole body would time out.
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut scratch = [0_u8; 4096];
            let _ = socket.read(&mut scratch);
            let _ = socket.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4194304\r\n\r\n",
            );
            let _ = socket.write_all(&[b'x'; 8192]);
            let _ = socket.flush();
            // Past the sender's deadline, and then the socket closes with the body unfinished.
            std::thread::sleep(Duration::from_secs(2));
        });

        let sender = HttpWebhookSender::for_tests(
            crate::http::default_client_builder()
                .build()
                .expect("a client"),
        )
        .with_resolver(Arc::new(crate::site::FakeResolver::loopback(&[
            "pinned.invalid",
        ])))
        .with_timeout(Duration::from_millis(400));

        let response = sender
            .deliver(&delivery(
                &format!("http://pinned.invalid:{port}/hook"),
                "{}",
            ))
            .await
            .expect("the answer arrived; only the rest of the body did not");
        assert_eq!(response.status, 200);
        assert_eq!(
            response.body.len(),
            MAX_RESPONSE_BYTES,
            "the recorded body is still the cap"
        );
    }

    #[test]
    fn the_timeout_is_short_enough_that_one_slow_endpoint_cannot_hold_a_lease() {
        // The job lease is 60 s by default; the per-attempt deadline must stay well inside it.
        assert_eq!(DELIVERY_TIMEOUT, Duration::from_secs(10));
        assert!(DELIVERY_TIMEOUT < Duration::from_mins(1));
    }
}
