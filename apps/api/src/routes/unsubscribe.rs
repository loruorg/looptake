//! `/api/mail/unsubscribe?t=`: the link in a mail about usage.
//!
//! Only a `POST` turns the mail off: mail clients send it for their unsubscribe button (RFC 8058).
//! A `GET` opens the switches in the app, because link scanners open every link in a mail.

use axum::extract::{Query, State};
use axum::response::{IntoResponse as _, Redirect, Response};
use base64::Engine as _;
use looptake_core::{TeamId, UserId};
use looptake_db::notifications::Event;
use looptake_providers::SealPurpose;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, serde::Deserialize)]
pub struct Link {
    #[serde(default)]
    pub t: String,
}

/// `GET`: the member's switches.
pub async fn open(State(state): State<AppState>) -> Response {
    Redirect::to(&crate::mail::link(&state, "/app/settings/notifications")).into_response()
}

/// `POST`: turn the mail that the link names off for its member.
pub async fn unsubscribe(
    State(state): State<AppState>,
    Query(link): Query<Link>,
) -> Result<Response, ApiError> {
    let (team, user, event) =
        read(&state, &link.t).ok_or(ApiError::Invalid("The link is not valid."))?;
    let current = state.store.notification_preferences(team, user).await?;
    state
        .store
        .save_notification_preferences(team, user, current.without(event))
        .await?;
    Ok(ok(serde_json::json!({ "unsubscribed": true })))
}

fn read(state: &AppState, token: &str) -> Option<(TeamId, UserId, Event)> {
    let sealed = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token)
        .ok()?;
    let text = state.sealer.open(&sealed, SealPurpose::Unsubscribe).ok()?;
    let mut parts = text.split(' ');
    Some((
        TeamId::from_uuid(parts.next()?.parse().ok()?),
        UserId::from_uuid(parts.next()?.parse().ok()?),
        Event::parse(parts.next()?)?,
    ))
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use looptake_db::notifications::Preferences;
    use looptake_providers::SealPurpose;
    use serde_json::json;

    use crate::store::CollabStore as _;
    use crate::testing::Harness;

    fn token(harness: &Harness, text: &str) -> String {
        let sealed = harness
            .state
            .sealer
            .seal(
                text,
                SealPurpose::Unsubscribe,
                harness.state.entropy.as_ref(),
            )
            .expect("sealed");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sealed)
    }

    #[tokio::test]
    async fn only_a_post_with_a_valid_link_turns_that_one_mail_off() {
        let harness = Harness::new().await;
        let user = harness.user;
        let good = token(&harness, &format!("{} {user} usage_high", harness.team));
        let path = format!("/api/mail/unsubscribe?t={good}");

        let opened = harness.get_with_cookies(&path, &[]).await;
        assert_eq!(opened.status, 303);
        let read = || harness.store.notification_preferences(harness.team, user);
        assert_eq!(read().await.expect("read"), Preferences::default());

        for bad in ["", "x", &good[..good.len() - 4]] {
            let reply = harness
                .post_anonymous(&format!("/api/mail/unsubscribe?t={bad}"), json!({}))
                .await;
            assert_eq!(reply.status, 400, "{bad}");
        }
        let reply = harness.post_anonymous(&path, json!({})).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let after = read().await.expect("read");
        assert!(!after.usage_high && after.first_video && after.post_failed);
    }
}
