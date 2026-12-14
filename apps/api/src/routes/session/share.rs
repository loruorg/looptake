//! `/api/session/share/{token}`: what a share page and its embed show, read with no account.
//!
//! The token is the credential, so this is in its own per-address limiter group. Links are made in
//! `/api/v1` ([`crate::routes::v1::shares`]). The answer is the title, the media, the model and,
//! when the owner chose, the prompt: no ids, no workspace, no team and no other item. Every refusal
//! is the same 404, and the answer is never cached, so a revoked link stops at once. [`read`] is
//! also what the site's share pages show ([`crate::web::share`]).

use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::Response;
use looptake_core::TeamId;
use looptake_db::lab::{ItemStatus, LabItem};
use looptake_db::shares::ShareTarget;
use serde::Serialize;
use serde_json::{Number, Value};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::Id;
use crate::routes::v1::shares::model_name;
use crate::state::AppState;

/// The media kinds a page plays. A font has no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

impl MediaKind {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }
}

/// A medium's pixels. Both or neither: a player is sized only from both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// One file a page shows: `{url, kind, width?, height?, seconds?}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShareMedium {
    /// An `http` or `https` URL.
    pub url: String,
    pub kind: MediaKind,
    #[serde(flatten)]
    pub size: Option<Size>,
    /// Positive, written as the file's record has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<Number>,
}

impl ShareMedium {
    /// A medium from a stored record, or `None` for a URL that is not on the web or a kind the
    /// page does not play. A size or a length that is not positive is left out.
    fn new(
        url: &str,
        kind: &str,
        width: Option<u64>,
        height: Option<u64>,
        seconds: Option<Number>,
    ) -> Option<Self> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return None;
        }
        let pixels =
            |value: Option<u64>| value.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
        let size = pixels(width)
            .zip(pixels(height))
            .map(|(width, height)| Size { width, height });
        Some(Self {
            url: url.to_owned(),
            kind: MediaKind::parse(kind)?,
            size,
            seconds: seconds.filter(|n| n.as_f64().is_some_and(|s| s > 0.0)),
        })
    }
}

/// The model that made a file in the Lab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShareModel {
    pub id: String,
    pub name: String,
}

/// What `GET /api/session/share/{token}` answers: all a page shows, and nothing else. `model` and
/// `prompt` are `null` when absent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PublicShare {
    pub title: String,
    /// At least one: [`PublicShare::new`] refuses none.
    media: Vec<ShareMedium>,
    pub model: Option<ShareModel>,
    /// Shown only when the owner chose. Never blank.
    pub prompt: Option<String>,
}

impl PublicShare {
    /// A share with something to show, or `None` with no media. A blank prompt is no prompt.
    pub fn new(
        title: String,
        media: Vec<ShareMedium>,
        model: Option<ShareModel>,
        prompt: Option<String>,
    ) -> Option<Self> {
        if media.is_empty() {
            return None;
        }
        let prompt = prompt
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        Some(Self {
            title,
            media,
            model,
            prompt,
        })
    }

    pub fn media(&self) -> &[ShareMedium] {
        &self.media
    }

    /// The file a player and a link preview show.
    pub fn first(&self) -> &ShareMedium {
        &self.media[0]
    }
}

/// Whether `raw` has the shape of a token: 22 base64url characters, as `0113` checks.
pub(crate) fn is_token(raw: &str) -> bool {
    raw.len() == 22
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// One medium from a Lab output, or `None` for one the page cannot show.
fn output(value: &Value) -> Option<ShareMedium> {
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    ShareMedium::new(
        value.get("url")?.as_str()?,
        value.get("kind")?.as_str()?,
        number("width"),
        number("height"),
        match value.get("seconds") {
            Some(Value::Number(seconds)) => Some(seconds.clone()),
            _ => None,
        },
    )
}

/// A take's outputs, model and prompt, or 404 when it no longer has a file.
async fn take(
    state: &AppState,
    team: TeamId,
    item: uuid::Uuid,
    show_prompt: bool,
) -> Result<(Vec<ShareMedium>, ShareModel, Option<String>), ApiError> {
    let (run, item): (_, LabItem) = state.store.lab_item(team, item).await?;
    if item.status != ItemStatus::Succeeded {
        return Err(ApiError::NotFound);
    }
    let media: Vec<ShareMedium> = item
        .outputs
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(output)
        .collect();
    if media.is_empty() {
        return Err(ApiError::NotFound);
    }
    let model = ShareModel {
        name: model_name(&item.model),
        id: item.model,
    };
    Ok((media, model, show_prompt.then_some(run.prompt)))
}

/// The share behind a token, or 404 for a token that is not a live link to a file a page shows.
pub async fn read(state: &AppState, token: &str) -> Result<PublicShare, ApiError> {
    if !is_token(token) {
        return Err(ApiError::NotFound);
    }
    // The only call outside a team scope: it decides which tenant the request is about.
    let link = state
        .store
        .resolve_share_link(token)
        .await?
        .ok_or(ApiError::NotFound)?;
    let team = link.team_id;

    let (media, model, prompt) = match link.target {
        ShareTarget::Take(item) => {
            let (media, model, prompt) = take(state, team, item, link.show_prompt).await?;
            (media, Some(model), prompt)
        }
        ShareTarget::Asset(id) => {
            let mut row = state.store.asset(team, id).await?;
            crate::routes::v1::assets::refresh_expired_urls(
                state,
                team,
                std::slice::from_mut(&mut row),
            )
            .await;
            let pixels = |value: Option<i32>| value.and_then(|n| u64::try_from(n).ok());
            let medium = ShareMedium::new(
                &row.url,
                row.kind.as_str(),
                pixels(row.width),
                pixels(row.height),
                row.duration_ms
                    .and_then(|ms| Number::from_f64(f64::from(ms) / 1_000.0)),
            )
            .ok_or(ApiError::NotFound)?;
            // A Lab output names its model, and its prompt when the owner chose to show it.
            match row.lab_item_id {
                Some(item) => {
                    let (_, model, prompt) = take(state, team, item, link.show_prompt).await?;
                    (vec![medium], Some(model), prompt)
                }
                None => (vec![medium], None, None),
            }
        }
    };
    PublicShare::new(link.title, media, model, prompt).ok_or(ApiError::NotFound)
}

/// `GET /api/session/share/{token}` — the page's content, and nothing else.
pub async fn show(
    State(state): State<AppState>,
    Id(token): Id<String>,
) -> Result<Response, ApiError> {
    let mut response = ok(read(&state, &token).await?);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_token_is_22_base64url_characters_as_the_table_checks() {
        assert!(is_token("Xq3t9LkA0bPz7wRm2YcV1g"));
        for bad in [
            "",
            "short",
            "Xq3t9LkA0bPz7wRm2YcV1gA",
            "Xq3t9LkA0bPz7wRm2YcV1$",
        ] {
            assert!(!is_token(bad), "{bad}");
        }
    }

    #[test]
    fn a_bad_medium_is_dropped_at_the_boundary() {
        assert_eq!(
            output(&json!({ "url": "javascript:alert(1)", "kind": "video" })),
            None
        );
        assert_eq!(
            output(&json!({ "url": "https://cdn.looptake.com/a.ttf", "kind": "font" })),
            None
        );
        assert_eq!(output(&json!({ "kind": "video" })), None);
        assert_eq!(
            output(&json!({
                "url": "https://cdn.looptake.com/b.mp4", "kind": "video",
                "width": 720, "height": -1, "seconds": "x", "storageKey": "private"
            })),
            Some(ShareMedium {
                url: "https://cdn.looptake.com/b.mp4".to_owned(),
                kind: MediaKind::Video,
                size: None,
                seconds: None,
            }),
            "a half size and a length that is not a number are left out"
        );
        assert_eq!(
            PublicShare::new("Fox".to_owned(), Vec::new(), None, None),
            None
        );
    }

    #[test]
    fn the_answer_keeps_its_shape_and_a_blank_prompt_is_null() {
        let take = output(&json!({
            "url": "https://cdn.looptake.com/media/fox.mp4", "kind": "video",
            "width": 720, "height": 1280, "seconds": 5
        }))
        .expect("a medium");
        let model = ShareModel {
            id: "bytedance/seedance-2.5".to_owned(),
            name: "Seedance 2.5".to_owned(),
        };
        let share = PublicShare::new("Fox".to_owned(), vec![take], Some(model), Some("  ".into()))
            .expect("a share");
        assert_eq!(
            serde_json::to_string(&share).expect("json"),
            r#"{"title":"Fox","media":[{"url":"https://cdn.looptake.com/media/fox.mp4","kind":"video","width":720,"height":1280,"seconds":5}],"model":{"id":"bytedance/seedance-2.5","name":"Seedance 2.5"},"prompt":null}"#
        );
        let upload = ShareMedium::new(
            "https://cdn.looptake.com/shop.png",
            "image",
            None,
            None,
            None,
        )
        .expect("a medium");
        let share = PublicShare::new(
            "Shop".to_owned(),
            vec![upload],
            None,
            Some(" A fox ".into()),
        )
        .expect("a share");
        assert_eq!(
            serde_json::to_value(&share).expect("json"),
            json!({
                "title": "Shop",
                "media": [{ "url": "https://cdn.looptake.com/shop.png", "kind": "image" }],
                "model": null,
                "prompt": "A fox",
            })
        );
    }
}
