//! The answers to a request that no route takes: an address that does not exist (`404`) and a
//! method that an address does not take (`405`).
//!
//! Programs and AI agents write addresses from memory, so each answer names the closest endpoints
//! and the list of all of them. Both keep the published envelope and its `not_found` type. The
//! message has no part of the request, as everywhere in this API.
//!
//! [`only_known_names`] does the same for a query parameter or a body field that the endpoint does
//! not have. A program that sends `top_k` would get an answer to another question if the API ignored
//! it.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::LazyLock;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest as _, MatchedPath, Request};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use looptake_core::ApiErrorType;

use crate::error::{ApiError, ErrorBody, ErrorDetail};
use crate::routes::mcp::{Endpoint, REGISTRY};

/// Every endpoint, as Markdown.
pub const REFERENCE: &str = "https://looptake.com/developers/reference.md";

/// How many endpoints an answer names.
const MAX_NAMED: usize = 4;

/// Path and method of each endpoint, sorted, so equal matches keep one order.
static ENDPOINTS: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    REGISTRY
        .endpoints
        .iter()
        .map(|endpoint| (format!("/api/v1{}", endpoint.path), endpoint.method.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
});

fn is_id(part: &str) -> bool {
    part.starts_with('{') || part.parse::<uuid::Uuid>().is_ok()
}

/// The words of an address, in one form for a word and its plural. An id says nothing.
fn words(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|part| !is_id(part))
        .flat_map(|part| part.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty() && !matches!(*word, "api" | "v1" | "v2"))
        .map(|word| {
            let word = word.to_ascii_lowercase();
            match word.strip_suffix('s') {
                Some(one) if word.len() > 3 => one.to_owned(),
                _ => word,
            }
        })
        .collect()
}

/// True for the same word, or one with a letter changed, added or missing.
fn alike(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().min(b.len()) < 4 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let rest = |word: &[u8], skip: usize| word.get(same + skip..).unwrap_or_default().to_vec();
    rest(a, 1) == rest(b, 1) || rest(a, 0) == rest(b, 1) || rest(a, 1) == rest(b, 0)
}

/// The endpoints that share the most words with `path`. Of those, the ones with the fewest other
/// words and the same number of ids.
fn closest(path: &str) -> Vec<String> {
    let asked = words(path);
    let ids = |path: &str| path.split('/').filter(|part| is_id(part)).count();
    let asked_ids = ids(path);
    let mut near: Vec<_> = ENDPOINTS
        .iter()
        .filter_map(|(address, method)| {
            let has = words(address);
            let shared = asked
                .iter()
                .filter(|word| has.iter().any(|known| alike(known, word)))
                .count();
            let distance = (
                std::cmp::Reverse(shared),
                has.len().saturating_sub(shared),
                ids(address).abs_diff(asked_ids),
            );
            (shared > 0).then(|| (distance, format!("{method} {address}")))
        })
        .collect();
    near.sort();
    let best = near.first().map(|(distance, _)| *distance);
    near.into_iter()
        .filter(|(distance, _)| Some(*distance) == best)
        .take(MAX_NAMED)
        .map(|(_, endpoint)| endpoint)
        .collect()
}

/// The tools whose name shares the most words with `name`.
pub(crate) fn closest_tools(name: &str) -> Vec<&'static str> {
    let asked = words(name);
    let score = |tool: &str| {
        let has = words(tool);
        asked
            .iter()
            .filter(|word| *word != "looptake" && has.iter().any(|known| alike(known, word)))
            .count()
    };
    let mut near: Vec<(usize, &str)> = REGISTRY
        .tools
        .iter()
        .map(|tool| (score(&tool.name), tool.name.as_str()))
        .filter(|(shared, _)| *shared > 0)
        .collect();
    near.sort_by_key(|(shared, _)| std::cmp::Reverse(*shared));
    near.into_iter()
        .take(MAX_NAMED)
        .map(|(_, tool)| tool)
        .collect()
}

/// The registry's row for a matched route. A dispatched tool call has no `/api/v1` before the path.
fn published(method: &str, matched: &str) -> Option<&'static Endpoint> {
    let path = matched.strip_prefix("/api/v1").unwrap_or(matched);
    REGISTRY
        .endpoints
        .iter()
        .find(|endpoint| endpoint.method == method && endpoint.path == path)
}

/// Whether the request comes from our own app, which signs in with a cookie.
fn from_the_app(headers: &HeaderMap) -> bool {
    !headers.contains_key(header::AUTHORIZATION)
        && !headers.contains_key("x-api-key")
        && headers.contains_key(header::COOKIE)
}

/// Refuse a query parameter or a body field that the published endpoint does not have. Our own app
/// is not checked: it also sends names that are not published.
pub async fn only_known_names(request: Request, next: Next) -> Response {
    let endpoint = request
        .extensions()
        .get::<MatchedPath>()
        .filter(|_| !from_the_app(request.headers()))
        .and_then(|matched| published(request.method().as_str(), matched.as_str()));
    let Some(endpoint) = endpoint else {
        return next.run(request).await;
    };
    if let Some(query) = request.uri().query() {
        let mut names = url::form_urlencoded::parse(query.as_bytes()).map(|(name, _)| name);
        if !names.all(|name| endpoint.query.iter().any(|param| *param == name)) {
            return ApiError::Takes(format!(
                "The query has a parameter this endpoint does not have. {}",
                takes(&endpoint.query, "query parameters")
            ))
            .into_response();
        }
    }

    let (parts, body) = request.into_parts();
    let whole = Request::from_parts(parts.clone(), body);
    let bytes = match Bytes::from_request(whole, &()).await {
        Ok(bytes) => bytes,
        Err(rejection) => return crate::extract::body_read_refusal(&rejection).into_response(),
    };
    // Anything but an object goes on to the handler, which says what is wrong with it.
    let sent = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes);
    let names = body_names(endpoint);
    let known = |name: &String| names.contains(name);
    if sent.is_ok_and(|fields| !fields.keys().all(known)) {
        return ApiError::Takes(format!(
            "This body names a field this endpoint does not have. Unknown fields are refused rather \
             than ignored. {}",
            takes(&names, "body fields")
        ))
        .into_response();
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// The fields that the endpoint takes. The preview of a post takes the body of the post itself, so
/// that a caller sends the same one twice.
fn body_names(endpoint: &Endpoint) -> Cow<'_, [String]> {
    if endpoint.path != "/posts/preview" {
        return Cow::Borrowed(&endpoint.body);
    }
    let post = published("POST", "/posts").map_or(&[][..], |post| &post.body);
    let more = endpoint.body.iter().filter(|name| !post.contains(name));
    Cow::Owned(post.iter().chain(more).cloned().collect())
}

/// "It takes `a`, `b`."
fn takes(names: &[String], what: &str) -> String {
    if names.is_empty() {
        return format!("It takes no {what}.");
    }
    let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    format!("It takes {}.", names.join(", "))
}

fn refusal(status: StatusCode, message: String) -> Response {
    let body = ErrorBody {
        success: false,
        error: ErrorDetail {
            kind: ApiErrorType::NotFound,
            message,
        },
    };
    (status, Json(body)).into_response()
}

/// `404` for an address that no route has.
pub async fn no_route(uri: Uri) -> Response {
    let near = closest(uri.path());
    let instead = if near.is_empty() {
        String::new()
    } else {
        format!(" The closest: {}.", near.join(", "))
    };
    refusal(
        StatusCode::NOT_FOUND,
        format!("There is no endpoint at this address.{instead} All endpoints: {REFERENCE}"),
    )
}

/// `405` for an address that takes other methods. The router adds `Allow`.
pub async fn no_method() -> Response {
    refusal(
        StatusCode::METHOD_NOT_ALLOWED,
        format!(
            "This address does not take this method. The `Allow` header of this answer names the \
             methods it takes. All endpoints: {REFERENCE}"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    #[test]
    fn a_wrong_address_finds_the_one_it_means() {
        assert_eq!(
            closest("/api/v1/postz"),
            ["GET /api/v1/posts", "POST /api/v1/posts"]
        );
        assert_eq!(
            closest("/v2/calendars"),
            ["GET /api/v1/calendar"],
            "another version and a plural"
        );
        assert_eq!(
            closest("/api/v1/production/3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8/exports"),
            ["GET /api/v1/productions/{id}/export"],
            "an id is no word"
        );
        assert!(closest("/wp-login.php").is_empty());
        assert!(closest("/api/v1").is_empty());
        assert!(closest("/api/v1/content/none").len() <= MAX_NAMED);
    }

    #[tokio::test]
    async fn the_answers_say_what_to_call_and_repeat_nothing() {
        let harness = Harness::new().await;
        for path in ["/api/v1/postz", "/api/postz"] {
            let reply = harness.get_raw(path).await;
            assert_eq!(reply.status, 404);
            assert_eq!(reply.error_type().as_deref(), Some("not_found"));
            let body = reply.body().to_string();
            assert!(body.contains("GET /api/v1/posts"), "{body}");
            assert!(body.contains(REFERENCE), "{body}");
            assert!(!body.contains("postz"), "{body}");
        }

        let reply = harness.request("PUT", "/api/v1/me", None).await;
        assert_eq!(reply.status, 405);
        assert_eq!(reply.error_type().as_deref(), Some("not_found"));
        assert!(
            reply
                .header("allow")
                .is_some_and(|allow| allow.contains("GET")),
            "{:?}",
            reply.header("allow")
        );
    }

    #[tokio::test]
    async fn a_name_the_endpoint_does_not_have_is_refused() {
        let harness = Harness::new().await;
        let refused = harness.get("/api/v1/posts?limit=5&top_k=5").await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("invalid_input"));
        let message = refused.body()["error"]["message"].to_string();
        assert!(message.contains("`limit`"), "{message}");
        assert!(!message.contains("top_k"), "{message}");
        assert_eq!(harness.get("/api/v1/posts?limit=5").await.status, 200);

        let none = harness.get("/api/v1/me?verbose=1").await;
        assert_eq!(none.status, 400);
        assert!(
            none.body()["error"]["message"]
                .to_string()
                .contains("no query parameters")
        );

        let body = serde_json::json!({ "prompt": "x", "promt": "y" });
        let refused = harness.post("/api/v1/videos", body).await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        let message = refused.body()["error"]["message"].to_string();
        assert!(
            message.contains("`prompt`") && !message.contains("promt"),
            "{message}"
        );

        // The public lists take no key, and are checked too.
        let open = harness.get_raw("/api/v1/models?type=video").await;
        assert_eq!(open.status, 400, "{}", open.body());
        assert_eq!(
            harness.get_raw("/api/v1/models?kind=video").await.status,
            200
        );

        // The browser app sends a cookie and no key.
        let app = harness
            .get_as_session(&harness.session, "/api/v1/posts?limit=5&top_k=5")
            .await;
        assert_eq!(app.status, 200, "{}", app.body());
    }

    #[test]
    fn a_wrong_tool_name_finds_the_ones_it_means() {
        assert_eq!(closest_tools("get_post")[0], "looptake_get_post");
        assert!(closest_tools("looptake_make_production").contains(&"looptake_create_production"));
        assert!(closest_tools("looptake").is_empty());
    }

    /// The browser app asks first which methods a route takes. The 405 answer must not take its place.
    #[tokio::test]
    async fn a_preflight_request_is_still_answered() {
        let harness = Harness::new().await;
        let origin = harness
            .state
            .config
            .allowed_origins
            .first()
            .cloned()
            .expect("an origin");
        let reply = harness
            .request_with(
                "OPTIONS",
                "/api/v1/posts",
                None,
                &[
                    ("origin", origin.clone()),
                    ("access-control-request-method", "POST".to_owned()),
                ],
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.body());
        assert_eq!(reply.header("access-control-allow-origin"), Some(origin));
    }
}
