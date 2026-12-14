//! Public media at `/media/...` for an instance without a CDN: a short redirect to a signed bucket
//! URL, so the site's own address can stand for every public object.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use looptake_storage::{ObjectStore, StorageKey, Ttl};

/// How long a redirect may be reused. Well under the signed URL's own life.
const REDIRECT_CACHE: &str = "private, max-age=300";

/// `GET /media/{*key}`: a public object.
pub async fn media(State(objects): State<Arc<dyn ObjectStore>>, request: Request) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, HeaderValue::from_static("GET, HEAD"))],
        )
            .into_response();
    }
    let path = request.uri().path().trim_start_matches('/');
    let Some(key) = StorageKey::parse(path)
        .ok()
        .filter(|key| key.retention().is_publicly_addressable())
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let signed = match objects.presigned_get(&key, Ttl::for_get()).await {
        Ok(signed) => signed,
        Err(error) => {
            tracing::error!(%error, "a public object could not be signed");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    match HeaderValue::from_str(signed.url().as_str()) {
        Ok(location) => (
            StatusCode::FOUND,
            [
                (header::LOCATION, location),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static(REDIRECT_CACHE),
                ),
            ],
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
