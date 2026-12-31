//! Password reset and email verification by link.
//!
//! A reset request always answers 202, so the form says nothing about which addresses have
//! accounts. A reset token works once, for 30 minutes, and signs every session out. On an address
//! that was never confirmed it also withdraws the keys and the connected apps ([`withdraw_access`]).

use axum::extract::State;
use axum::response::Response;
use chrono::Duration;
use looptake_core::UserId;
use looptake_providers::email::templates;

use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::state::AppState;

/// How long a reset link works.
pub const RESET_MINUTES: i64 = 30;

/// How long a verification link works.
pub const VERIFY_DAYS: i64 = 7;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetRequest {
    pub email: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetConfirm {
    pub token: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConfirm {
    pub token: Option<String>,
}

/// `POST /password-reset` — always 202.
pub async fn request(
    State(state): State<AppState>,
    Body(body): Body<ResetRequest>,
) -> Result<Response, ApiError> {
    let email = body
        .email
        .as_deref()
        .map(|value| value.trim().to_lowercase())
        .filter(|value| looptake_providers::looks_like_address(value) && value.len() <= 254)
        .ok_or(ApiError::Invalid("Enter a valid email address."))?;

    if let Some(user) = state.store.find_user_by_email(&email).await? {
        let (token, digest) = crate::mail::mint_token(&state);
        let expires = state.clock.now() + Duration::minutes(RESET_MINUTES);
        if state
            .store
            .set_reset_token(user.id, &digest, expires)
            .await?
        {
            let url = crate::mail::link(&state, &format!("/app/reset?token={token}"));
            crate::mail::send(&state, &templates::password_reset(&user.email, &url)).await;
        }
    }
    Ok(accepted(serde_json::json!({
        "sent": true,
        "message": "If that address has an account, a reset link is on its way.",
    })))
}

/// `POST /password-reset/confirm`.
pub async fn confirm(
    State(state): State<AppState>,
    Body(body): Body<ResetConfirm>,
) -> Result<Response, ApiError> {
    let token = body.token.unwrap_or_default();
    let password = body.password.unwrap_or_default();
    super::auth::check_password(&password)?;
    let hash = crate::crypto::hash_password(&password, state.entropy.as_ref())
        .map_err(|_| ApiError::Internal)?;
    let user = state
        .store
        .reset_password(
            &crate::crypto::digest(token.trim()),
            &hash,
            state.clock.now(),
        )
        .await?
        .ok_or(ApiError::Invalid(
            "This reset link is used or expired. Ask for a new one.",
        ))?;
    let confirmed = state
        .store
        .find_user(user)
        .await?
        .is_some_and(|row| row.email_verified_at.is_some());
    if !confirmed {
        withdraw_access(&state, user).await?;
    }
    Ok(ok(
        serde_json::json!({ "reset": true, "userId": user, "next": "/app/sign-in" }),
    ))
}

/// Revoke every API key and connected app of `user`, in each of their teams.
///
/// Anyone can sign up with an address that is not theirs, and a key outlives a password change. The
/// reset link reached the person who holds the address, so what was made before it is not theirs.
async fn withdraw_access(state: &AppState, user: UserId) -> Result<(), ApiError> {
    let now = state.clock.now();
    for member in state.store.memberships(user).await? {
        let team = member.team_id;
        for key in state.store.list_api_keys(team).await? {
            if key.created_by == Some(user) && key.revoked_at.is_none() {
                state.store.revoke_api_key(team, key.id, now).await?;
            }
        }
        for app in state.store.oauth_apps(team, user, now).await? {
            state
                .store
                .revoke_oauth_app(team, user, app.client, now)
                .await?;
        }
    }
    Ok(())
}

/// Queue a verification email for `user`. Best effort.
pub(crate) async fn send_verification(state: &AppState, user: &looptake_db::users::User) {
    if user.email_verified_at.is_some() {
        return;
    }
    let (token, digest) = crate::mail::mint_token(state);
    let expires = state.clock.now() + Duration::days(VERIFY_DAYS);
    match state
        .store
        .set_verify_token(user.id, &digest, expires)
        .await
    {
        Ok(true) => {
            let url = crate::mail::link(state, &format!("/app/verify?token={token}"));
            crate::mail::send(state, &templates::verify_email(&user.email, &url)).await;
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "could not store a verification token"),
    }
}

/// `POST /verify-email` — spend a verification link.
pub async fn verify(
    State(state): State<AppState>,
    Body(body): Body<VerifyConfirm>,
) -> Result<Response, ApiError> {
    let token = body.token.unwrap_or_default();
    state
        .store
        .verify_email(&crate::crypto::digest(token.trim()), state.clock.now())
        .await?
        .ok_or(ApiError::Invalid(
            "This link is used or expired. Send a new one from the app.",
        ))?;
    Ok(ok(serde_json::json!({ "verified": true })))
}

/// `POST /verify-email/resend`.
pub async fn resend(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    let user = state
        .store
        .find_user(auth.user.ok_or(ApiError::Unauthorized)?)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if user.email_verified_at.is_some() {
        return Ok(ok(serde_json::json!({ "verified": true })));
    }
    send_verification(&state, &user).await;
    Ok(accepted(serde_json::json!({ "sent": true })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    fn reset_token(harness: &Harness) -> String {
        let jobs = harness.store.queued_jobs();
        let (_, job) = jobs
            .iter()
            .rev()
            .find(|(_, job)| job.kind == "email.send")
            .expect("a reset email");
        let text = job.payload["text"].as_str().expect("text");
        let start = text.find("reset?token=").expect("a link") + "reset?token=".len();
        text[start..]
            .split_whitespace()
            .next()
            .expect("token")
            .to_owned()
    }

    fn emails(harness: &Harness) -> usize {
        harness
            .store
            .queued_jobs()
            .iter()
            .filter(|(_, job)| job.kind == "email.send")
            .count()
    }

    #[tokio::test]
    async fn a_reset_works_once_and_signs_every_session_out() {
        let harness = Harness::new().await;
        let before = emails(&harness);
        let unknown = harness
            .post_anonymous(
                "/api/session/password-reset",
                serde_json::json!({ "email": "nobody@example.com" }),
            )
            .await;
        assert_eq!(unknown.status, 202);
        assert_eq!(emails(&harness), before, "no mail for an unknown address");

        let known = harness
            .post_anonymous(
                "/api/session/password-reset",
                serde_json::json!({ "email": harness.email.clone() }),
            )
            .await;
        assert_eq!(known.status, 202);
        assert_eq!(known.body(), unknown.body(), "the answer must not differ");
        let token = reset_token(&harness);

        let confirm =
            serde_json::json!({ "token": token, "password": "a brand new long password" });
        let done = harness
            .post_anonymous("/api/session/password-reset/confirm", confirm.clone())
            .await;
        assert_eq!(done.status, 200, "{}", done.body());

        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/session/team")
                .await
                .status,
            401
        );
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": "a brand new long password" }),
            )
            .await;
        assert_eq!(signed_in.status, 200);

        let replay = harness
            .post_anonymous("/api/session/password-reset/confirm", confirm)
            .await;
        assert_eq!(replay.status, 400);
    }

    /// A key of the signed-in person, minted with their password.
    async fn mint(harness: &Harness, session: &str, password: &str) -> String {
        let made = harness
            .post_as_session(
                session,
                "/api/session/api-keys",
                serde_json::json!({ "password": password, "name": "Agent", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(made.status, 201, "{}", made.body());
        made.data()["key"].as_str().expect("a key").to_owned()
    }

    async fn reset(harness: &Harness, email: &str) {
        harness
            .post_anonymous(
                "/api/session/password-reset",
                serde_json::json!({ "email": email }),
            )
            .await;
        let done = harness
            .post_anonymous(
                "/api/session/password-reset/confirm",
                serde_json::json!({ "token": reset_token(harness), "password": "a brand new long password" }),
            )
            .await;
        assert_eq!(done.status, 200, "{}", done.body());
    }

    #[tokio::test]
    async fn a_reset_of_an_unconfirmed_address_withdraws_its_keys() {
        // Somebody signs up with an address that is not theirs and keeps a key. The person who
        // holds the address takes the account back with a reset.
        let harness = Harness::new().await;
        let password = "correct horse battery staple";
        let signed_up = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": "victim@example.com", "password": password }),
            )
            .await;
        let session = harness.session_token_from(&signed_up).expect("a session");
        let key = mint(&harness, &session, password).await;
        assert_eq!(harness.get_as(&key, "/api/v1/me").await.status, 200);

        reset(&harness, "victim@example.com").await;
        assert_eq!(harness.get_as(&key, "/api/v1/me").await.status, 401);
    }

    #[tokio::test]
    async fn a_reset_of_a_confirmed_address_keeps_its_keys() {
        let harness = Harness::new().await;
        let key = mint(&harness, &harness.session, &harness.password).await;
        reset(&harness, &harness.email).await;
        assert_eq!(harness.get_as(&key, "/api/v1/me").await.status, 200);
    }

    #[tokio::test]
    async fn a_reset_link_expires_after_thirty_minutes() {
        let harness = Harness::new().await;
        harness
            .post_anonymous(
                "/api/session/password-reset",
                serde_json::json!({ "email": harness.email.clone() }),
            )
            .await;
        let token = reset_token(&harness);
        harness
            .clock
            .advance(chrono::TimeDelta::minutes(super::RESET_MINUTES + 1));
        let late = harness
            .post_anonymous(
                "/api/session/password-reset/confirm",
                serde_json::json!({ "token": token, "password": "a brand new long password" }),
            )
            .await;
        assert_eq!(late.status, 400);
    }

    #[tokio::test]
    async fn sign_up_sends_a_verification_link_that_verifies() {
        let harness = Harness::new().await;
        let signed_up = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": "fresh@example.com", "password": "correct horse battery staple" }),
            )
            .await;
        let session = harness.session_token_from(&signed_up).expect("a session");
        let account = harness
            .get_as_session(&session, "/api/session/account")
            .await;
        assert_eq!(account.data()["emailVerified"], serde_json::json!(false));

        let jobs = harness.store.queued_jobs();
        let (_, job) = jobs
            .iter()
            .rev()
            .find(|(_, job)| job.kind == "email.send")
            .expect("mail");
        let text = job.payload["text"].as_str().expect("text");
        let start = text.find("verify?token=").expect("link") + "verify?token=".len();
        let token = text[start..].split_whitespace().next().expect("token");

        let verified = harness
            .post_anonymous(
                "/api/session/verify-email",
                serde_json::json!({ "token": token }),
            )
            .await;
        assert_eq!(verified.status, 200, "{}", verified.body());
        let account = harness
            .get_as_session(&session, "/api/session/account")
            .await;
        assert_eq!(account.data()["emailVerified"], serde_json::json!(true));
    }
}
