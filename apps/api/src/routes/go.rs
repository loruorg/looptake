//! `GET /go/{slug}`: the attribution redirect.
//!
//! No credential: knowing the slug is the only authorisation, so slugs are globally unique.
//! "No such slug" and "expired" give the same empty 404, so slugs cannot be enumerated.
//! Only a click count is kept (no IP, user agent or referrer), and it is incremented in the same
//! statement as the resolve so no click is lost.

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

/// The status a resolved link answers with.
///
/// 302, not 301: a cached permanent redirect never reaches this handler again, so clicks would
/// go uncounted.
pub const REDIRECT_STATUS: StatusCode = StatusCode::FOUND;

/// `GET /go/{slug}`.
pub async fn resolve(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    // Checked before the query: this is the one lookup that crosses tenants.
    if !looptake_db::posts::links::is_valid_slug(&slug) {
        return not_found();
    }

    let resolved = match state.store.resolve_attribution_link(&slug).await {
        Ok(Some(link)) => link,
        Ok(None) => return not_found(),
        Err(error) => {
            tracing::error!(%error, "an attribution link could not be resolved");
            // A 404, not a 500: a 500 on a link in a published caption looks worse for the customer.
            return not_found();
        }
    };

    let destination = with_utm(&resolved);
    let Ok(location) = HeaderValue::from_str(&destination) else {
        // The API validates URLs on the way in, so this cannot happen; answer 404 rather than panic.
        tracing::error!(link_id = %resolved.id, "a stored attribution target is not a header value");
        return not_found();
    };
    (REDIRECT_STATUS, [(header::LOCATION, location)]).into_response()
}

/// The destination with the link's UTM parameters appended.
///
/// The existing query string is kept, and a UTM the customer already set wins over ours.
#[must_use]
pub fn with_utm(link: &looptake_db::posts::links::ResolvedLink) -> String {
    let existing = link.target_url.split_once('?').map(|(_, query)| query);
    let has = |name: &str| {
        existing.is_some_and(|query| {
            query
                .split('&')
                .any(|pair| pair.split('=').next() == Some(name))
        })
    };

    let mut params: Vec<String> = Vec::with_capacity(3);
    for (name, value) in [
        ("utm_source", link.utm_source.as_deref()),
        ("utm_medium", link.utm_medium.as_deref()),
        ("utm_campaign", link.utm_campaign.as_deref()),
        ("utm_content", link.utm_content.as_deref()),
        ("utm_term", link.utm_term.as_deref()),
    ] {
        if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty())
            && !has(name)
        {
            params.push(format!("{name}={}", encode(value)));
        }
    }
    if params.is_empty() {
        return link.target_url.clone();
    }
    let separator = if link.target_url.contains('?') {
        '&'
    } else {
        '?'
    };
    format!("{}{separator}{}", link.target_url, params.join("&"))
}

/// Percent-encode a UTM value.
fn encode(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// The one answer this route gives to everything that is not a live link.
fn not_found() -> Response {
    // No body: the browser shows its own 404.
    StatusCode::NOT_FOUND.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(target: &str) -> looptake_db::posts::links::ResolvedLink {
        looptake_db::posts::links::ResolvedLink {
            id: uuid::Uuid::nil(),
            team_id: looptake_core::TeamId::from_uuid(uuid::Uuid::nil()),
            workspace_id: looptake_core::WorkspaceId::from_uuid(uuid::Uuid::nil()),
            post_id: None,
            target_url: target.to_owned(),
            utm_source: Some("tiktok".to_owned()),
            utm_medium: Some("social".to_owned()),
            utm_campaign: Some("looptake".to_owned()),
            utm_content: None,
            utm_term: None,
        }
    }

    #[test]
    fn the_utms_are_appended_to_a_plain_url() {
        assert_eq!(
            with_utm(&link("https://northwind.example/shop")),
            "https://northwind.example/shop?utm_source=tiktok&utm_medium=social&utm_campaign=looptake"
        );
    }

    #[test]
    fn an_existing_query_string_survives() {
        // The existing query string is kept.
        let url = with_utm(&link("https://northwind.example/shop?ref=hello"));
        assert!(
            url.starts_with("https://northwind.example/shop?ref=hello&"),
            "{url}"
        );
        assert!(url.contains("utm_source=tiktok"), "{url}");
    }

    #[test]
    fn a_utm_the_customer_already_set_wins() {
        // The customer's own UTM wins; appending ours would give two `utm_source` parameters.
        let url = with_utm(&link("https://northwind.example/?utm_source=newsletter"));
        assert_eq!(url.matches("utm_source").count(), 1, "{url}");
        assert!(url.contains("utm_source=newsletter"), "{url}");
        assert!(url.contains("utm_medium=social"), "{url}");
    }

    #[test]
    fn a_link_with_no_utms_redirects_to_the_target_unchanged() {
        let mut bare = link("https://northwind.example/");
        bare.utm_source = None;
        bare.utm_medium = None;
        bare.utm_campaign = None;
        assert_eq!(with_utm(&bare), "https://northwind.example/");
    }

    #[test]
    fn the_redirect_is_temporary_so_every_click_is_counted() {
        // A cached 301 never reaches this handler again, so clicks would go uncounted.
        assert_eq!(REDIRECT_STATUS, StatusCode::FOUND);
        assert_ne!(REDIRECT_STATUS, StatusCode::MOVED_PERMANENTLY);
    }
}
