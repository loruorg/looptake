//! Request ids and structured tracing, with the credentials taken out.
//!
//! No credential reaches a log line: `Authorization`, `X-API-Key`, `Cookie` and `Set-Cookie` are
//! marked sensitive, and [`redact`] covers values we format ourselves. Every response carries
//! `X-Request-Id`: the client's when valid, otherwise one minted from [`looptake_core::Entropy`].

use std::sync::Arc;

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use looptake_core::Entropy;

/// The header carrying the id, in and out.
pub const REQUEST_ID: &str = "x-request-id";

/// Bytes of entropy in a minted id. Sixteen is a UUID's worth without the formatting.
const REQUEST_ID_BYTES: usize = 16;

/// The headers that must never be printed. Used on both surfaces.
#[must_use]
pub fn sensitive_headers() -> Vec<HeaderName> {
    vec![
        axum::http::header::AUTHORIZATION,
        axum::http::header::COOKIE,
        axum::http::header::SET_COOKIE,
        HeaderName::from_static("x-api-key"),
        HeaderName::from_static("idempotency-key"),
    ]
}

/// A credential, reduced to something safe to put in a log line.
///
/// An API key becomes its prefix and public id (`lt_live_4c9a12de…`). Everything else becomes a
/// fixed marker, because a truncated session token is still a head start.
#[must_use]
pub fn redact(value: &str) -> String {
    let visible = crate::crypto::LIVE_PREFIX.len() + crate::crypto::PUBLIC_ID_LEN;
    if value.starts_with("lt_live_") || value.starts_with("lt_test_") {
        if value.len() > visible {
            return format!("{}…", &value[..visible]);
        }
        return "…".to_owned();
    }
    if value.is_empty() {
        return String::new();
    }
    "[redacted]".to_owned()
}

/// Give every request an id, and echo it on the response.
pub async fn request_id(
    axum::extract::State(entropy): axum::extract::State<Arc<dyn Entropy>>,
    mut request: Request,
    next: Next,
) -> Response {
    let existing = request
        .headers()
        .get(REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        // Echo a client id only if it is short and printable: it goes into a log line.
        .filter(|value| value.len() <= 100 && value.chars().all(|c| c.is_ascii_graphic()))
        .map(str::to_owned);

    let id = existing.unwrap_or_else(|| entropy.token(REQUEST_ID_BYTES));
    if let Ok(value) = HeaderValue::from_str(&id) {
        request.headers_mut().insert(REQUEST_ID, value.clone());
        let mut response = next.run(request).await;
        response.headers_mut().insert(REQUEST_ID, value);
        return response;
    }
    next.run(request).await
}

/// `json` for a log aggregator; anything else gives the human format.
pub const ENV_LOG_FORMAT: &str = "LOOPTAKE_LOG_FORMAT";

/// Install the subscriber for the whole process (API, worker or both), filtered by `RUST_LOG`.
/// Called once, by `looptake-server`.
pub fn init() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,looptake_worker=debug,sqlx=warn"));
    let json = std::env::var(ENV_LOG_FORMAT).is_ok_and(|value| value.eq_ignore_ascii_case("json"));
    if json {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .with_current_span(false)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_reduced_to_its_public_half() {
        let key = "lt_live_4c9a12deSECRETSECRETSECRETSECRET";
        let redacted = redact(key);
        assert_eq!(redacted, "lt_live_4c9a12de…");
        assert!(!redacted.contains("SECRET"));
    }

    #[test]
    fn anything_that_is_not_a_key_becomes_a_marker() {
        // A truncated session token is still a head start. There is no safe prefix of one.
        assert_eq!(redact("a-session-token-value"), "[redacted]");
        assert_eq!(redact(""), "");
        // A key-shaped value too short to have a public id gives away nothing at all.
        assert_eq!(redact("lt_live_"), "…");
    }

    #[test]
    fn every_credential_header_is_marked_sensitive() {
        let names: Vec<String> = sensitive_headers()
            .iter()
            .map(|name| name.as_str().to_owned())
            .collect();
        for expected in [
            "authorization",
            "cookie",
            "set-cookie",
            "x-api-key",
            "idempotency-key",
        ] {
            assert!(
                names.contains(&expected.to_owned()),
                "{expected} is not marked"
            );
        }
    }
}
