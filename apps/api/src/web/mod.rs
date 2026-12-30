//! What a browser opens besides the API: the web app, share pages and stored files.
//!
//! A self-hosted instance is one origin, so the API serves the built app (`apps/web/dist`) with
//! the headers its `_headers` names, sends `/` to `/app` and a signed-out visitor to sign-in, fills
//! share pages, and redirects public media to the bucket. Looptake Cloud serves the app from a Cloudflare worker
//! (`workers/web`), which proxies share pages here and keeps its own copy of the sign-in redirect
//! at the edge.

pub mod files;
pub mod share;
pub mod site;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::any;
use tower::ServiceExt as _;

use crate::error::ApiError;
use crate::ratelimit::Group;
use crate::state::AppState;
use site::Site;

/// Paths that belong to the API. An unknown one is the API's JSON 404, never the app's page.
const API_PREFIXES: &[&str] = &[
    "/api/",
    "/go/",
    "/mcp",
    "/oauth/",
    "/.well-known/oauth-",
    "/.well-known/openid-",
];

/// The `/app` screens a visitor without a session may open. Each handles its own state. Kept equal
/// to `SIGNED_OUT_APP` in `workers/web/src/index.ts`, which does the same at the edge.
const SIGNED_OUT_APP: &[&str] = &[
    "sign-in",
    "sign-up",
    "verify",
    "reset",
    "recover",
    "invite",
    "authorize",
];

#[derive(Debug, Clone)]
struct Web {
    state: AppState,
    site: Arc<Site>,
}

/// The routes for the app, share pages and public media. Merge with [`crate::routes::router`]: no
/// fallback here.
pub fn router(state: AppState, storage: looptake_storage::Storage) -> Router {
    let site = Arc::new(Site::load(
        site::SITE_DIR.into(),
        storage.browser_origins.clone(),
    ));
    let web = Web {
        state: state.clone(),
        site,
    };

    let shares = Router::new()
        .route("/s/{token}", any(share_page))
        .route("/s/{token}/", any(share_page))
        .route("/embed/{token}", any(share_page))
        .route("/embed/{token}/", any(share_page))
        .route("/oembed", any(oembed));
    let shares = crate::routes::limited(shares, &state, Group::Share)
        .layer(axum::Extension(web.clone()))
        .with_state(state);

    let stored = Router::new()
        .route("/media/{*key}", any(files::media))
        .with_state(storage.objects);

    let pages = Router::new()
        .route("/", any(page))
        .route("/{*path}", any(page))
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(web);

    shares
        .merge(stored)
        .merge(pages)
        .layer(tower_http::catch_panic::CatchPanicLayer::new())
        .layer(tower_http::trace::TraceLayer::new_for_http())
}

/// A page of the app, or the API's 404 for an API path.
async fn page(State(web): State<Web>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    if API_PREFIXES.iter().any(|prefix| path.starts_with(prefix)) {
        return crate::unknown::no_route(request.uri().clone())
            .await
            .into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return method_not_allowed();
    }
    if share::is_shell_path(&path) {
        return not_found(&web.site, request).await;
    }
    // The marketing pages are Looptake Cloud's; an instance opens on the app.
    if path == "/" {
        return redirect("/app");
    }
    let cookie = crate::cookie::session_cookie_name(
        web.state.config.cookie_domain.as_ref(),
        web.state.config.secure_cookies,
    );
    if let Some(target) = sign_in_first(cookie, request.headers(), &path, request.uri().query()) {
        return redirect(&target);
    }
    match web.site.resolve(&path) {
        Some(file) => {
            let mut response = serve(&file, request).await;
            web.site.apply(&path, response.headers_mut());
            response
        }
        None => not_found(&web.site, request).await,
    }
}

/// Every `/app` screen but the signed-out ones needs a session: without the cookie the visitor
/// goes to sign-in and comes back after. An expired cookie still passes; the app sends it on.
fn sign_in_first(
    cookie: &str,
    headers: &HeaderMap,
    path: &str,
    query: Option<&str>,
) -> Option<String> {
    let rest = path.strip_prefix("/app")?;
    if !(rest.is_empty() || rest == "/" || rest == ".html" || rest.starts_with('/')) {
        return None;
    }
    let screen = rest.trim_start_matches('/');
    let screen = screen
        .strip_suffix(".html")
        .unwrap_or(screen)
        .trim_end_matches('/');
    if SIGNED_OUT_APP.contains(&screen) {
        return None;
    }
    if crate::cookie::read_from(headers, cookie).is_some() {
        return None;
    }
    let next = match query {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    };
    if next == "/app" || next == "/app/" {
        return Some("/app/sign-in".to_owned());
    }
    let encoded: String = url::form_urlencoded::byte_serialize(next.as_bytes()).collect();
    Some(format!("/app/sign-in?next={encoded}"))
}

/// `/s/<token>` and `/embed/<token>`: the shell filled with the share.
async fn share_page(
    State(state): State<AppState>,
    axum::Extension(web): axum::Extension<Web>,
    request: Request,
) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return method_not_allowed();
    }
    let path = request.uri().path().to_owned();
    let Some((mode, token)) = share::share_path(&path) else {
        return not_found(&web.site, request).await;
    };
    let share = match crate::routes::session::share::read(&state, token).await {
        Ok(share) => share,
        Err(ApiError::NotFound) => return not_found(&web.site, request).await,
        Err(error) => {
            tracing::warn!(%error, "a share could not be read");
            return unavailable();
        }
    };
    let (shell, shell_path) = match mode {
        share::Mode::Page => ("s.html", "/s"),
        share::Mode::Embed => ("embed.html", "/embed"),
    };
    let html = match web
        .site
        .read(shell)
        .await
        .map(|shell| share::render(&shell, &share, &state.config.public_url, token, mode))
    {
        Ok(Ok(html)) => html,
        Ok(Err(error)) => {
            tracing::error!(%error, "a share page could not be filled");
            return unavailable();
        }
        Err(error) => {
            tracing::error!(%error, shell, "the share shell is missing");
            return unavailable();
        }
    };
    let mut response = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response();
    let headers = response.headers_mut();
    web.site.apply(shell_path, headers);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(share::SHARE_CACHE_CONTROL),
    );
    headers.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    response
}

/// `/oembed?url=<a share page or player>&format=json&maxwidth=&maxheight=`.
async fn oembed(
    State(state): State<AppState>,
    method: Method,
    Query(query): Query<share::OEmbedQuery>,
) -> Response {
    if !matches!(method, Method::GET | Method::HEAD) {
        return method_not_allowed();
    }
    let origin = state.config.public_url.as_str();
    let answer = async {
        let ask = query.read(origin)?;
        let share = crate::routes::session::share::read(&state, &ask.token).await?;
        Ok::<_, share::OEmbedRefusal>(share::oembed(
            &share,
            origin,
            &ask.token,
            ask.max_width,
            ask.max_height,
        ))
    }
    .await;
    let (status, cache, body) = match answer {
        Ok(oembed) => (
            StatusCode::OK,
            share::SHARE_CACHE_CONTROL,
            serde_json::to_value(oembed).unwrap_or_default(),
        ),
        Err(refusal) => (
            refusal.status(),
            "no-store",
            serde_json::json!({ "error": refusal.message() }),
        ),
    };
    (
        status,
        [
            (header::CACHE_CONTROL, cache),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        axum::Json(body),
    )
        .into_response()
}

async fn serve(file: &std::path::Path, request: Request) -> Response {
    let Ok(response) = tower_http::services::ServeFile::new(file)
        .oneshot(request)
        .await;
    response.map(Body::new)
}

/// The site's 404 page, never cached: a revoked share is gone on the next request.
async fn not_found(site: &Site, request: Request) -> Response {
    let mut response = serve(&site.not_found_page(), request).await;
    if response.status() == StatusCode::OK {
        *response.status_mut() = StatusCode::NOT_FOUND;
    }
    site.apply("/404", response.headers_mut());
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn unavailable() -> Response {
    (
        StatusCode::BAD_GATEWAY,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        share::UNAVAILABLE,
    )
        .into_response()
}

fn redirect(target: &str) -> Response {
    match HeaderValue::from_str(target) {
        Ok(location) => (
            StatusCode::FOUND,
            [
                (header::LOCATION, location),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
        )
            .into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

fn method_not_allowed() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "GET, HEAD")],
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const COOKIE: &str = crate::cookie::SESSION_COOKIE_PLAIN;

    #[test]
    fn a_signed_out_visitor_goes_to_sign_in_and_comes_back_after() {
        let none = HeaderMap::new();
        assert_eq!(
            sign_in_first(COOKIE, &none, "/app", None).as_deref(),
            Some("/app/sign-in")
        );
        assert_eq!(
            sign_in_first(COOKIE, &none, "/app/posts", Some("id=1")).as_deref(),
            Some("/app/sign-in?next=%2Fapp%2Fposts%3Fid%3D1")
        );
        for open in [
            "/app/sign-in",
            "/app/sign-up.html",
            "/app/invite/",
            "/app/authorize",
        ] {
            assert_eq!(sign_in_first(COOKIE, &none, open, None), None, "{open}");
        }
        assert_eq!(sign_in_first(COOKIE, &none, "/apple", None), None);
        assert_eq!(sign_in_first(COOKIE, &none, "/developers", None), None);

        let mut signed_in = HeaderMap::new();
        signed_in.insert(
            header::COOKIE,
            HeaderValue::from_static("looptake_session=abc"),
        );
        assert_eq!(sign_in_first(COOKIE, &signed_in, "/app/posts", None), None);
    }

    #[tokio::test]
    async fn the_site_merges_with_the_api_and_keeps_api_paths_for_the_api() {
        let harness = crate::testing::Harness::new().await;
        let storage = looptake_storage::Storage {
            objects: Arc::clone(&harness.storage) as Arc<dyn looptake_storage::ObjectStore>,
            browser_origins: Vec::new(),
        };
        let app = crate::routes::router(harness.state.clone())
            .merge(router(harness.state.clone(), storage));
        let get = |path: &str| {
            Request::builder()
                .uri(path)
                .body(Body::empty())
                .expect("request")
        };

        let home = app.clone().oneshot(get("/")).await.expect("answer");
        assert_eq!(home.status(), StatusCode::FOUND);
        assert_eq!(home.headers()[header::LOCATION], "/app");

        let api = app
            .clone()
            .oneshot(get("/api/v9/nothing"))
            .await
            .expect("answer");
        assert_eq!(api.status(), StatusCode::NOT_FOUND);
        assert!(
            api.headers()[header::CONTENT_TYPE]
                .to_str()
                .expect("type")
                .starts_with("application/json")
        );

        let health = app.clone().oneshot(get("/health")).await.expect("answer");
        assert_eq!(health.status(), StatusCode::OK);

        let private = app
            .clone()
            .oneshot(get("/media/not-a-key.mp4"))
            .await
            .expect("answer");
        assert_eq!(private.status(), StatusCode::NOT_FOUND);

        let unknown_share = app
            .oneshot(get("/s/AAAAAAAAAAAAAAAAAAAAAA"))
            .await
            .expect("answer");
        assert_eq!(unknown_share.status(), StatusCode::NOT_FOUND);
    }
}
