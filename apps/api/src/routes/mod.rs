//! The router: two surfaces, one origin, and the cross-cutting layers both wear.
//!
//! Every request gets an id (outermost), sensitive-header redaction (outside tracing), a body
//! limit, a timeout, panic catching, tracing and CORS. Rate limits are per sub-router, because a
//! group belongs to the endpoint. CORS is credentialed, so the origin list is explicit and a
//! wildcard is refused at boot ([`crate::config`]). The hosted MCP endpoint and the OAuth server
//! read no cookie, so they answer any origin without credentials, for browser-based clients.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderName, Method};
use axum::routing::get;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::sensitive_headers::SetSensitiveHeadersLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::error::ApiError;
use crate::ratelimit::Group;
use crate::state::{AppState, MAX_BODY_BYTES};

pub mod admin;
pub mod common;
pub mod crypto;
pub mod go;
pub mod mcp;
pub mod mcp_modern;
pub mod oauth;
pub mod session;
pub mod stripe;
pub mod unsubscribe;
pub mod v1;
pub mod view;

/// How long a request may run before it is cut off. Sized for `POST /generations`, which waits
/// on a model.
const REQUEST_TIMEOUT_SECONDS: u64 = 60;

/// Build the application.
pub fn router(state: AppState) -> Router {
    let cors = cors_layer(&state);

    Router::new()
        .route("/health", get(health))
        // The attribution redirect, outside `/api/v1`: short enough for a caption, and the one route
        // with no credential. See [`go`].
        .route("/go/{slug}", get(go::resolve))
        .nest("/api/v1", v1::router(&state))
        .nest("/api/session", session::router(&state))
        .route("/api/billing/webhook", axum::routing::post(stripe::webhook))
        .route(
            "/api/billing/crypto-webhook",
            axum::routing::post(crypto::webhook),
        )
        .route(
            "/api/mail/unsubscribe",
            get(unsubscribe::open).post(unsubscribe::unsubscribe),
        )
        .nest("/api/admin", admin::router(&state))
        .fallback(crate::unknown::no_route)
        // Before the CORS layer: after it, this answer would take the place of the preflight one.
        .method_not_allowed_fallback(crate::unknown::no_method)
        .layer(cors)
        .merge(
            mcp::router()
                .merge(oauth::router(&state))
                .layer(open_cors_layer()),
        )
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(REQUEST_TIMEOUT_SECONDS),
        ))
        // A handler panic becomes a 500 with no cause in the response; the cause is logged.
        .layer(CatchPanicLayer::custom(|_| panic_response()))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
        .layer(TraceLayer::new_for_http())
        .layer(SetSensitiveHeadersLayer::new(
            crate::trace::sensitive_headers(),
        ))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state.entropy),
            crate::trace::request_id,
        ))
        .with_state(state)
}

/// The readiness probe. Says nothing, so it discloses no version or database name.
async fn health() -> &'static str {
    "ok"
}

fn cors_layer(state: &AppState) -> CorsLayer {
    let origins: Vec<axum::http::HeaderValue> = state
        .config
        .allowed_origins
        .iter()
        .filter_map(|origin| origin.parse().ok())
        .collect();

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::header::ACCEPT,
            HeaderName::from_static("x-api-key"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-request-id"),
        ])
        // Exposed so a browser client can read `X-RateLimit-Remaining` and back off.
        .expose_headers([
            HeaderName::from_static("x-ratelimit-limit"),
            HeaderName::from_static("x-ratelimit-remaining"),
            HeaderName::from_static("x-ratelimit-reset"),
            HeaderName::from_static("retry-after"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("idempotent-replay"),
        ])
        .max_age(Duration::from_mins(10))
}

/// CORS for the bearer-only surfaces: any origin, no credentials, so no cookie can ride along.
fn open_cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(tower_http::cors::Any)
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::header::ACCEPT,
            HeaderName::from_static("x-api-key"),
            HeaderName::from_static("mcp-protocol-version"),
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("x-request-id"),
        ])
        .expose_headers([
            axum::http::header::WWW_AUTHENTICATE,
            HeaderName::from_static("x-ratelimit-limit"),
            HeaderName::from_static("x-ratelimit-remaining"),
            HeaderName::from_static("x-ratelimit-reset"),
            HeaderName::from_static("retry-after"),
            HeaderName::from_static("x-request-id"),
        ])
        .max_age(Duration::from_mins(10))
}

/// The response a caught panic renders as.
///
/// Built by hand because `CatchPanicLayer` wants a `Response<Full<Bytes>>`.
fn panic_response() -> http::Response<http_body_util::Full<bytes::Bytes>> {
    let body = serde_json::to_vec(&crate::error::ErrorBody {
        success: false,
        error: crate::error::ErrorDetail {
            kind: looptake_core::ApiErrorType::InternalError,
            message: looptake_core::ApiErrorType::InternalError
                .default_message()
                .to_owned(),
        },
    })
    .unwrap_or_else(|_| b"{\"success\":false}".to_vec());

    http::Response::builder()
        .status(500)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(http_body_util::Full::from(body))
        // Unreachable with these literals; an empty 200 is still better than a panic in the panic handler.
        .unwrap_or_default()
}

/// Apply a rate-limit group to a sub-router.
///
/// Per-key groups bucket on a digest of the presented credential (no store lookup), falling back
/// to the address. Per-address groups never use a credential; see [`Group::is_per_address`].
pub fn limited(router: Router<AppState>, state: &AppState, group: Group) -> Router<AppState> {
    router.layer(axum::middleware::from_fn_with_state(
        (state.clone(), group),
        enforce,
    ))
}

async fn enforce(
    State((state, group)): State<(AppState, Group)>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;

    // A call the hosted MCP endpoint dispatched counts against the bucket it resolved: an OAuth
    // token's grant, so refreshing the token does not buy an empty window.
    let key = match request.extensions().get::<crate::extract::ViaMcp>() {
        Some(via) if !group.is_per_address() => via.bucket.clone(),
        _ => bucket_key(request.headers(), &state, group),
    };
    let decision = state.limiter.check(group, &key);
    if !decision.allowed {
        let mut response = ApiError::RateLimited {
            retry_after_secs: decision.retry_after.unwrap_or(1),
        }
        .into_response();
        decision.write_headers(response.headers_mut());
        return response;
    }

    let mut response = next.run(request).await;
    decision.write_headers(response.headers_mut());
    response
}

/// Which bucket this request counts against.
///
/// A per-address group never reads a credential: on those endpoints the attacker is guessing it.
/// See [`Group::is_per_address`].
pub(crate) fn bucket_key(
    headers: &axum::http::HeaderMap,
    state: &AppState,
    group: Group,
) -> String {
    if group.is_per_address() {
        return address_key(headers);
    }

    if let Some(value) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .or_else(|| {
            headers
                .get("x-api-key")
                .and_then(|value| value.to_str().ok())
        })
    {
        return format!("k:{}", short_digest(value));
    }

    let name = crate::cookie::session_cookie_name(
        state.config.cookie_domain.as_ref(),
        state.config.secure_cookies,
    );
    if let Some(token) = crate::cookie::read_from(headers, name) {
        return format!("s:{}", short_digest(&token));
    }

    address_key(headers)
}

/// The bucket an address counts against: the address itself, which is not a secret.
fn address_key(headers: &axum::http::HeaderMap) -> String {
    format!("ip:{}", crate::extract::client_address(headers))
}

/// A short, non-reversible label for a credential: sixteen hex characters of its SHA-256.
///
/// Digested so the raw credential is not held in memory for the window.
fn short_digest(value: &str) -> String {
    use std::fmt::Write as _;

    crate::crypto::digest(value)
        .iter()
        .take(8)
        .fold(String::with_capacity(16), |mut out, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(out, "{byte:02x}");
            out
        })
}
