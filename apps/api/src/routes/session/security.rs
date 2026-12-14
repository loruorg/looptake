//! The account's own security: changing the password, and listing and ending sessions.
//!
//! A password change requires the current password, so a stolen session cookie can act as the
//! person but cannot take over the account. It is rate-limited with sign-in
//! ([`Group::Auth`](crate::ratelimit::Group::Auth), see [`super::router`]). It revokes every
//! session, this one included, and mints a new one in the response. API keys are not revoked:
//! they belong to the team (see `super::keys`), and `AccountSecurity.tsx` says so.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;

use crate::crypto;
use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::routes::session::auth::{check_password, issue_session, with_cookie};
use crate::routes::view;
use crate::state::AppState;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordChange {
    pub current_password: Option<String>,
    pub new_password: Option<String>,
}

/// `POST /password` — rotate the password and end every session.
///
/// The current password is checked first, so a caller who cannot prove it learns nothing about
/// the new one, and each guess costs a full Argon2 verification. A wrong current password is 401;
/// an unacceptable new one is 400 (the caller is already signed in, so nothing leaks).
pub async fn change_password(
    State(state): State<AppState>,
    auth: SessionAuth,
    headers: HeaderMap,
    Body(body): Body<PasswordChange>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let current = body.current_password.unwrap_or_default();
    let next = body.new_password.unwrap_or_default();

    if !crypto::verify_password(&current, &user.password_hash) {
        // Same answer as a wrong password at sign-in.
        return Err(ApiError::Unauthorized);
    }

    // A "change" to the same password would revoke sessions and rotate nothing. Plain
    // comparison is fine: both values come from this request.
    if next == current {
        return Err(ApiError::Invalid(
            "That is the password you already have. Choose a different one.",
        ));
    }
    check_password(&next)?;

    let hash =
        crypto::hash_password(&next, state.entropy.as_ref()).map_err(|_| ApiError::Internal)?;
    let now = state.clock.now();
    // One call: the store revokes, then sets. See `IdentityStore::change_password` for the order.
    let ended = state.store.change_password(user_id, &hash, now).await?;

    // This request's session was revoked too. Mint a fresh one in the same team: a password
    // change must not move somebody between brands.
    let (name, token) = issue_session(&state, &headers, user_id, Some(auth.team)).await?;
    Ok(with_cookie(
        &state,
        name,
        &token,
        ok(serde_json::json!({
            "passwordChanged": true,
            // Includes the session this request arrived on.
            "sessionsEnded": ended,
        })),
    ))
}

/// `GET /sessions` — every session this person has, live and dead.
///
/// Dead ones are included so the screen can show "signed out" as well as "still signed in".
/// The list is capped at [`looptake_db::sessions::LIST_LIMIT`] (`truncated` says so);
/// `liveElsewhere` is an uncapped count, matching what `DELETE /sessions/others` ends.
pub async fn list_sessions(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    // Required: without it no row can be marked `current`.
    let current = auth.session.ok_or(ApiError::Unauthorized)?;
    let now = state.clock.now();
    let rows = state.store.user_sessions(user_id, current).await?;

    // Uncapped, from the store rather than from `rows`.
    let live_elsewhere = state
        .store
        .count_live_other_sessions(user_id, current, now)
        .await?;

    Ok(ok(serde_json::json!({
        "sessions": rows.iter().map(|row| serde_json::json!({
            // Not a credential: a stable key for the list and for support.
            "id": row.id,
            // From the authenticating credential, not guessed from `lastSeenAt`. The statement
            // sorts this row first, so the cap cannot drop it.
            "current": row.id == current,
            "live": row.is_live(now),
            "userAgent": row.user_agent,
            "ipAddress": row.ip_address,
            "createdAt": view::stamp(row.created_at),
            "lastSeenAt": view::stamp(row.last_seen_at),
            "expiresAt": view::stamp(row.expires_at),
            "revokedAt": row.revoked_at.map(view::stamp),
        })).collect::<Vec<_>>(),
        // Live sessions other than this one: exactly what `DELETE /sessions/others` signs out.
        // See `looptake_db::sessions::count_live_others`.
        "liveElsewhere": live_elsewhere,
        // Whether the list holds every session; the count above is uncapped.
        "truncated": rows.len() == looptake_db::sessions::LIST_LIMIT,
        "limit": looptake_db::sessions::LIST_LIMIT,
    })))
}

/// `DELETE /sessions/others` — sign out every other device, keeping the one the extractor
/// resolved.
///
/// No password check, unlike `change_password`, `account::close`, `totp::disable` and
/// `keys::create` (which replace or issue credentials). This only ends credentials, and is used in
/// a hurry; a stolen cookie can only cause a sign-out the owner can undo.
pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    // Unreachable today (`SessionAuth` refuses keys). Refuse rather than fall back to a nil id,
    // which would sign out this browser too.
    let keep = auth.session.ok_or(ApiError::Unauthorized)?;

    let revoked = state
        .store
        .revoke_other_sessions(user_id, keep, state.clock.now())
        .await?;

    Ok(ok(serde_json::json!({ "revoked": revoked })))
}

#[cfg(test)]
mod tests {
    use crate::store::IdentityStore as _;
    use crate::testing::Harness;

    /// A second session for the harness owner, as if they had signed in on another device.
    async fn sign_in_elsewhere(harness: &Harness) -> String {
        let response = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        harness
            .session_token_from(&response)
            .expect("a session cookie")
    }

    #[tokio::test]
    async fn changing_the_password_needs_the_current_one() {
        // A stolen cookie alone must not be able to set a password the owner does not know.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": "not the password",
                    "newPassword": "a whole new passphrase",
                }),
            )
            .await;
        assert_eq!(response.status, 401, "{}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("unauthorized"));

        // Nothing changed: the old password still signs in and the session is alive.
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            200
        );
        let still = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(still.status, 200);
    }

    #[tokio::test]
    async fn a_wrong_current_password_is_refused_before_the_new_one_is_judged() {
        // A wrong current password must win over a bad new one, or the refusal confirms the rest
        // of the request was well formed.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({ "currentPassword": "wrong", "newPassword": "x" }),
            )
            .await;
        assert_eq!(response.status, 401, "{}", response.body());
        assert!(
            !response.message().contains("12"),
            "the refusal leaked the new password's rule: {}",
            response.message()
        );
    }

    #[tokio::test]
    async fn changing_the_password_signs_every_other_session_out() {
        // A rotation that leaves old sessions alive has not removed the attacker.
        let harness = Harness::new().await;
        let elsewhere = sign_in_elsewhere(&harness).await;
        assert_eq!(
            harness
                .get_as_session(&elsewhere, "/api/v1/me")
                .await
                .status,
            200,
            "the second device starts out working"
        );

        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "a whole new passphrase",
                }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(
            response.data()["passwordChanged"],
            serde_json::json!(true),
            "{}",
            response.body()
        );

        // The other device is out.
        assert_eq!(
            harness
                .get_as_session(&elsewhere, "/api/v1/me")
                .await
                .status,
            401,
            "a session that existed before the change survived it"
        );
        // The requesting session is revoked too: it is the one most likely to be the attacker's.
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            401,
            "the requesting session was spared"
        );

        // The response carries a new cookie, and it works.
        let replacement = harness
            .session_token_from(&response)
            .expect("a replacement cookie");
        assert_ne!(replacement, harness.session);
        assert_eq!(
            harness
                .get_as_session(&replacement, "/api/v1/me")
                .await
                .status,
            200
        );

        // Counts every session that was live, including this one.
        assert_eq!(response.data()["sessionsEnded"], serde_json::json!(2));
    }

    #[tokio::test]
    async fn the_new_password_is_the_one_that_signs_in_afterwards() {
        // Guards against a handler that revoked sessions but never wrote the hash.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "a whole new passphrase",
                }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());

        let old = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(old.status, 401, "the old password still works");

        let new = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": "a whole new passphrase" }),
            )
            .await;
        assert_eq!(new.status, 200, "{}", new.body());
    }

    #[tokio::test]
    async fn the_new_password_obeys_the_rule_sign_up_obeys() {
        // One function enforces the floor at sign-up and at rotation.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "short",
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
        assert!(response.message().contains("12 characters"));

        // Refused before any write: the sessions are untouched.
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            200
        );
    }

    #[tokio::test]
    async fn setting_the_same_password_again_is_refused() {
        // It would revoke every session and rotate nothing.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": harness.password.clone(),
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            200,
            "a refused change still ended the sessions"
        );
    }

    #[tokio::test]
    async fn a_key_cannot_change_a_password_or_read_the_sessions() {
        // A key that could rotate the password could take over the account.
        let harness = Harness::new().await;
        for (method, path) in [
            ("POST", "/api/session/password"),
            ("GET", "/api/session/sessions"),
            ("DELETE", "/api/session/sessions/others"),
        ] {
            let response = harness.request_as_key(method, path, None).await;
            assert_eq!(response.status, 401, "{method} {path} accepted a key");
        }
    }

    #[tokio::test]
    async fn the_session_list_marks_the_one_the_reader_is_holding() {
        // The list must mark which row is the device in your hand.
        let harness = Harness::new().await;
        let elsewhere = sign_in_elsewhere(&harness).await;

        let response = harness
            .get_as_session(&harness.session, "/api/session/sessions")
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        let rows = response.data()["sessions"]
            .as_array()
            .expect("a list")
            .clone();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(
            rows.iter()
                .filter(|row| row["current"] == serde_json::json!(true))
                .count(),
            1,
            "exactly one row is this device: {rows:?}"
        );
        assert_eq!(response.data()["liveElsewhere"], serde_json::json!(1));

        // From the other device the mark moves; marking the newest row would fail this.
        let from_there = harness
            .get_as_session(&elsewhere, "/api/session/sessions")
            .await;
        let there = from_there.data()["sessions"]
            .as_array()
            .expect("a list")
            .clone();
        let mine = rows
            .iter()
            .find(|row| row["current"] == serde_json::json!(true))
            .expect("a current row")["id"]
            .clone();
        let theirs = there
            .iter()
            .find(|row| row["current"] == serde_json::json!(true))
            .expect("a current row")["id"]
            .clone();
        assert_ne!(mine, theirs, "the same row was marked from both devices");
    }

    /// `count` more live sessions for the harness owner, with ids above every v4 id in the tree.
    ///
    /// v4 ids cannot reach `u128::MAX - n`, and a `FixedClock` ties every `last_seen_at`, so these
    /// rows sort ahead of the real session. Only the "current session first" key in
    /// `SELECT_FOR_USER` keeps the real session inside the cap.
    fn seed_sessions(harness: &Harness, count: usize) {
        let now = harness.state.clock.now();
        for index in 0..count {
            harness.store.put_session(
                looptake_db::sessions::Session {
                    id: uuid::Uuid::from_u128(u128::MAX - index as u128),
                    user_id: harness.user,
                    team_id: Some(harness.team),
                    user_agent: None,
                    ip_address: None,
                    expires_at: now + chrono::Duration::days(30),
                    revoked_at: None,
                    last_seen_at: now,
                    created_at: now,
                },
                vec![u8::try_from(index % 251).unwrap_or(0); 32],
            );
        }
    }

    #[tokio::test]
    async fn the_number_beside_the_button_is_not_capped_by_the_list() {
        // `liveElsewhere` must not be capped by the list: `DELETE /sessions/others` has no cap,
        // and `AccountSecurity.tsx` shows this number in the confirmation.
        const EXTRA: usize = 30;
        let harness = Harness::new().await;

        let before = harness
            .get_as_session(&harness.session, "/api/session/sessions")
            .await;
        let base = before.data()["liveElsewhere"].as_u64().expect("a count");
        assert_eq!(before.data()["truncated"], serde_json::json!(false));

        seed_sessions(&harness, looptake_db::sessions::LIST_LIMIT + EXTRA);
        let expected = base + (looptake_db::sessions::LIST_LIMIT + EXTRA) as u64;

        let listed = harness
            .get_as_session(&harness.session, "/api/session/sessions")
            .await;
        assert_eq!(listed.status, 200, "{}", listed.body());
        assert_eq!(
            listed.data()["sessions"].as_array().expect("a list").len(),
            looptake_db::sessions::LIST_LIMIT,
            "the list is meant to stay capped"
        );
        assert_eq!(
            listed.data()["truncated"],
            serde_json::json!(true),
            "a capped list has to say so, or the screen speaks for rows it was not shown"
        );
        assert_eq!(
            listed.data()["liveElsewhere"],
            serde_json::json!(expected),
            "the count is still coming from the capped list"
        );

        // Check the count against what the button actually ends.
        let revoked = harness
            .delete_as_session(&harness.session, "/api/session/sessions/others")
            .await;
        assert_eq!(revoked.status, 200, "{}", revoked.body());
        assert_eq!(
            revoked.data()["revoked"],
            serde_json::json!(expected),
            "the label and the act disagree"
        );
    }

    #[tokio::test]
    async fn the_device_in_your_hand_survives_the_cap() {
        // With more sessions than the cap, the caller's own row must still be listed.
        let harness = Harness::new().await;
        seed_sessions(&harness, looptake_db::sessions::LIST_LIMIT + 5);

        let listed = harness
            .get_as_session(&harness.session, "/api/session/sessions")
            .await;
        let rows = listed.data()["sessions"]
            .as_array()
            .expect("a list")
            .clone();
        assert_eq!(rows.len(), looptake_db::sessions::LIST_LIMIT);
        assert_eq!(
            rows.iter()
                .filter(|row| row["current"] == serde_json::json!(true))
                .count(),
            1,
            "the reader's own session is not in the list it is reading"
        );
        // And it is first, where the statement's sort key puts it.
        assert_eq!(rows[0]["current"], serde_json::json!(true));
    }

    #[tokio::test]
    async fn the_session_list_shows_the_dead_ones_too() {
        // Revoked sessions are listed too, marked not live.
        let harness = Harness::new().await;
        let elsewhere = sign_in_elsewhere(&harness).await;
        let signed_out = harness
            .post_as_session(&elsewhere, "/api/session/sign-out", serde_json::json!({}))
            .await;
        assert_eq!(signed_out.status, 200);

        let response = harness
            .get_as_session(&harness.session, "/api/session/sessions")
            .await;
        let rows = response.data()["sessions"]
            .as_array()
            .expect("a list")
            .clone();
        assert_eq!(rows.len(), 2, "the revoked row vanished: {rows:?}");
        assert_eq!(
            rows.iter()
                .filter(|row| row["live"] == serde_json::json!(false))
                .count(),
            1,
            "{rows:?}"
        );
        assert_eq!(
            response.data()["liveElsewhere"],
            serde_json::json!(0),
            "a revoked session was counted as somewhere still signed in"
        );
    }

    #[tokio::test]
    async fn the_session_list_is_one_persons_own() {
        // `sessions` has no tenant policy; only the `user_id` scope keeps a colleague's devices
        // out of this list.
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let response = harness
            .get_as_session(&admin, "/api/session/sessions")
            .await;
        let rows = response.data()["sessions"]
            .as_array()
            .expect("a list")
            .clone();
        assert_eq!(
            rows.len(),
            1,
            "somebody else's session is in this list: {rows:?}"
        );
        assert_eq!(rows[0]["current"], serde_json::json!(true));
    }

    #[tokio::test]
    async fn signing_out_the_other_devices_keeps_this_one() {
        // The spared id is the one the extractor resolved (`id <> $2` in the statement).
        let harness = Harness::new().await;
        let first = sign_in_elsewhere(&harness).await;
        let second = sign_in_elsewhere(&harness).await;

        let response = harness
            .delete_as_session(&harness.session, "/api/session/sessions/others")
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["revoked"], serde_json::json!(2));

        for token in [&first, &second] {
            assert_eq!(
                harness.get_as_session(token, "/api/v1/me").await.status,
                401,
                "another device survived"
            );
        }
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            200,
            "the device that pressed the button was signed out"
        );

        // Idempotent: a second press ends nothing.
        let again = harness
            .delete_as_session(&harness.session, "/api/session/sessions/others")
            .await;
        assert_eq!(again.data()["revoked"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn signing_out_the_other_devices_leaves_a_colleague_alone() {
        // The same scoping check as the list, for the destructive call.
        let harness = Harness::new().await;
        let admin = harness.admin_session();

        let response = harness
            .delete_as_session(&harness.session, "/api/session/sessions/others")
            .await;
        assert_eq!(response.status, 200);
        assert_eq!(response.data()["revoked"], serde_json::json!(0));
        assert_eq!(
            harness.get_as_session(&admin, "/api/v1/me").await.status,
            200,
            "a colleague was signed out"
        );
    }

    #[tokio::test]
    async fn a_password_change_leaves_a_colleague_alone() {
        // `revoke_all_for_user` is scoped by `user_id` only; a colleague must survive.
        let harness = Harness::new().await;
        let admin = harness.admin_session();

        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "a whole new passphrase",
                }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(
            harness.get_as_session(&admin, "/api/v1/me").await.status,
            200,
            "a colleague was signed out by somebody else's password change"
        );
    }

    #[tokio::test]
    async fn a_deleted_account_cannot_have_its_password_set() {
        // `users::set_password` filters `deleted_at is null`, so the store must report not-found.
        // Tested at the store: `resolve_session` refuses a deleted account before the route.
        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        harness.store.soft_delete_user(harness.user, now);
        let outcome = harness
            .store
            .change_password(harness.user, "$argon2id$not-a-real-hash", now)
            .await;
        assert!(
            matches!(outcome, Err(looptake_db::DbError::NotFound)),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn the_credential_limiter_covers_the_password_route() {
        // The password route shares sign-in's per-address bucket. The allowance is spent on
        // `/recover`; the refusal here only holds if they are one bucket.
        let harness = Harness::new().await;
        let address = "203.0.113.31";
        for attempt in 0..crate::ratelimit::Group::Auth.limit() {
            let response = harness
                .post_from_ip(
                    address,
                    "/api/session/recover",
                    serde_json::json!({ "email": "nobody@example.com" }),
                )
                .await;
            assert_ne!(response.status, 429, "attempt {attempt} was refused early");
        }

        let refused = harness
            .post_from_ip_with(
                address,
                (
                    "cookie",
                    &format!("{}={}", harness.session_cookie(), harness.session),
                ),
                "/api/session/password",
                serde_json::json!({
                    "currentPassword": harness.password.clone(),
                    "newPassword": "a whole new passphrase",
                }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("rate_limited"));

        // The password did not change.
        let still = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(still.status, 200);
    }
}
