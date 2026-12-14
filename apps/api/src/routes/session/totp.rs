//! TOTP enrolment and the sign-in challenge.
//!
//! HMAC-SHA-1, 6 digits, 30 seconds, ±1 window. The arithmetic is in [`crate::crypto`]; this module
//! is the state machine `TotpEnrol.tsx` walks: `status` → `enrol` → `verify` → recovery codes, with
//! `challenge` for a sign-in when a factor is already enrolled. `enrol` returns the secret once; at
//! rest it is sealed with its purpose bound in as associated data.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::routes::session::auth::{issue_session, with_cookie};
use crate::state::{AppState, TOTP_ISSUER};
use crate::{cookie, crypto};

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Code {
    pub code: Option<String>,
}

/// What [`enrol`] asks for: the account password, and nothing else.
///
/// Adding a factor changes which credentials open the account, so it asks for the credential a
/// session cookie is not.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enrol {
    pub password: Option<String>,
}

/// What [`disable`] asks for: the account password, and nothing else.
///
/// No `code` field: a caller must not satisfy this endpoint with the factor it removes.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disable {
    pub password: Option<String>,
}

/// `GET /totp` — where enrolment stands.
///
/// `unenrolled`, `enrolled`, or `challenge` when a sign-in waits on a code. `challenge` is inferred
/// from a session with no team, the state [`super::auth::sign_in`] leaves for a user with a factor.
pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (user, session_team) = resolve_person(&state, &headers).await?;

    let label = if user.has_totp() {
        if session_team.is_none() {
            "challenge"
        } else {
            "enrolled"
        }
    } else {
        "unenrolled"
    };

    // Counted from the stored codes themselves.
    let remaining = state.store.recovery_codes_remaining(user.id).await?;

    Ok(ok(serde_json::json!({
        "status": label,
        "enrolledAt": user.totp_confirmed_at.map(crate::routes::view::stamp),
        "recoveryCodesRemaining": remaining,
    })))
}

/// `POST /totp/enrol` — mint a secret and return it once.
///
/// Requires the account password, so a stolen session cannot fit its own authenticator and lock the
/// owner out at the challenge. Refuses with a conflict while a confirmed factor stands: the caller
/// must [`disable`] it first.
pub async fn enrol(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Enrol>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    // Password first: a caller who proved nothing learns nothing else, and every guess costs a full
    // Argon2 verification.
    if !crypto::verify_password(
        body.password.as_deref().unwrap_or_default(),
        &user.password_hash,
    ) {
        return Err(ApiError::Unauthorized);
    }

    let secret = crypto::mint_totp_secret(state.entropy.as_ref());
    let sealed = state
        .sealer
        .seal(
            &secret,
            crypto::SealPurpose::TotpSecret,
            state.entropy.as_ref(),
        )
        .map_err(|_| ApiError::Internal)?;
    // The refusal comes from the writing statement itself, so two racing requests cannot both pass
    // a separate check. Here `false` means a confirmed enrolment (`crate::extract` refuses closed
    // accounts).
    if !state.store.start_totp(user_id, &sealed).await? {
        return Err(ApiError::Conflict(
            "This account already has a second factor. Turn the current one off before enrolling \
             a new authenticator.",
        ));
    }

    Ok(ok(serde_json::json!({
        "secret": secret,
        "otpauthUri": crypto::otpauth_uri(TOTP_ISSUER, &user.email, &secret),
    })))
}

/// `POST /totp/verify` — confirm enrolment and hand back the recovery codes.
pub async fn verify(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Code>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let secret = open_secret(&state, &user)?;
    if !crypto::verify_totp(
        &secret,
        body.code.as_deref().unwrap_or_default(),
        state.clock.now(),
    ) {
        // The same failure as a wrong password. A distinct "that code is wrong, try the next one"
        // is a confirmation that everything else about the request was right.
        return Err(ApiError::Unauthorized);
    }

    let codes = crypto::mint_recovery_codes(state.entropy.as_ref());
    // Stored hashed, like session tokens and API keys. The plaintext exists only in this response.
    let hashed: Vec<(uuid::Uuid, String)> = codes
        .iter()
        .map(|code| {
            (
                looptake_core::uuid_v4(state.entropy.as_ref()),
                crypto::hex(&crypto::digest(code)),
            )
        })
        .collect();
    state
        .store
        .confirm_totp(user_id, state.clock.now(), &hashed)
        .await?;

    Ok(ok(serde_json::json!({
        "enrolled": true,
        // Shown once, and this is the only time they exist in a response.
        "recoveryCodes": codes,
    })))
}

/// `POST /totp/challenge` — finish a sign-in that is waiting on a code.
///
/// The pending session has no team; a correct code re-issues it with one. `code` takes an
/// authenticator code or a recovery code, with one refusal for both. Spending a recovery code keeps
/// the enrolment (a code does not prove who holds it) and sends the browser to the second-factor
/// screen, so the customer replaces the authenticator.
pub async fn challenge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Body(body): Body<Code>,
) -> Result<Response, ApiError> {
    let (user, _) = resolve_person(&state, &headers).await?;
    if !user.has_totp() {
        return Err(ApiError::Unauthorized);
    }

    let offered = body.code.as_deref().unwrap_or_default().trim();
    // A secret that will not open (rotated seal key, corrupt row) means "no authenticator match",
    // not an error: the recovery arm must not depend on the secret it replaces.
    let matched_authenticator = open_secret(&state, &user)
        .is_ok_and(|secret| crypto::verify_totp(&secret, offered, state.clock.now()));
    let mut spent_recovery_code = false;
    if !matched_authenticator {
        // Maybe a recovery code. The statement that finds it also spends it, so a racing second use
        // is refused. Compared as a hash, lowercased because people type it from a screenshot.
        let redeemed = state
            .store
            .redeem_recovery_code(
                user.id,
                &crypto::hex(&crypto::digest(&offered.to_lowercase())),
                state.clock.now(),
            )
            .await?;
        if !redeemed {
            return Err(ApiError::Unauthorized);
        }
        spent_recovery_code = true;
        // Logged because it is the one sign-in an account owner may need to ask about later, and
        // the spent row alone does not say when the session was issued.
        tracing::info!(
            user = %user.id,
            "sign-in completed with a recovery code rather than the authenticator"
        );
    }

    // A fresh session rather than an update: a token observed before the second factor must not
    // work after it.
    let team = user.last_team_id;
    let (name, token) = issue_session(&state, &headers, user.id, team).await?;
    let mut response = with_cookie(
        &state,
        name,
        &token,
        ok(serde_json::json!({ "next": next_after(spent_recovery_code) })),
    );

    // The pending session is revoked so the half-authenticated token cannot be replayed.
    if let Some(raw) = cookie::read_from(&headers, name)
        && let Some(pending) = state
            .store
            .find_session(&crypto::digest(&raw), state.clock.now())
            .await?
    {
        state
            .store
            .revoke_session(pending.id, state.clock.now())
            .await?;
    }

    response.headers_mut().append(
        "x-looptake-totp",
        axum::http::HeaderValue::from_static("verified"),
    );
    Ok(response)
}

/// `POST /totp/disable` — take the second factor off, on purpose.
///
/// The way out for a customer who lost the authenticator and signed in with a recovery code. Asks
/// for the password only: a TOTP code would lock that customer out, a recovery code would let one
/// leaked code strip the factor silently, and a cookie alone would let a stolen session disarm 2FA.
/// In the credential rate-limit group. Revokes no session: no session becomes a worse credential.
pub async fn disable(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Disable>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    // The same answer a wrong password gets at sign-in.
    if !crypto::verify_password(
        body.password.as_deref().unwrap_or_default(),
        &user.password_hash,
    ) {
        return Err(ApiError::Unauthorized);
    }

    // Read from the row: `IdentityStore::disable_totp` returns `true` even for an account that
    // never enrolled.
    if !user.has_totp() {
        return Err(ApiError::Conflict(
            "There is no second factor on this account.",
        ));
    }

    // Counted before the codes are dropped; the response states the number.
    let discarded = state.store.recovery_codes_remaining(user_id).await?;
    state.store.disable_totp(user_id).await?;

    // The only record of this change: `users` keeps no history of the factor or the codes.
    tracing::info!(
        user = %user.id,
        discarded,
        "the second factor was removed with the account password"
    );

    Ok(ok(serde_json::json!({
        "enrolled": false,
        // Named for what happened to them, not for what is left.
        "recoveryCodesDiscarded": discarded,
    })))
}

/// The user behind the cookie, and the team their session carries.
///
/// Deliberately **not** [`SessionAuth`]: a session waiting on a second factor has no team, and
/// `SessionAuth` refuses it. These two endpoints are the ones that have to see it.
async fn resolve_person(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(looptake_db::users::User, Option<looptake_core::TeamId>), ApiError> {
    let name = cookie::session_cookie_name(
        state.config.cookie_domain.as_ref(),
        state.config.secure_cookies,
    );
    let raw = cookie::read_from(headers, name).ok_or(ApiError::Unauthorized)?;
    let session = state
        .store
        .find_session(&crypto::digest(&raw), state.clock.now())
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(session.user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    // The same check as [`crate::extract::resolve_session`], needed because these endpoints bypass
    // `SessionAuth`; without it a deleted account could complete a challenge.
    if !user.is_active() {
        return Err(ApiError::Unauthorized);
    }
    Ok((user, session.team_id))
}

/// Where the browser goes once the challenge is passed.
///
/// A relative path, read on the same origin (`connect-src 'self'`). A sign-in that spent a recovery
/// code goes to the second-factor screen with `?recovered=1`, so the customer replaces the
/// authenticator.
const fn next_after(spent_recovery_code: bool) -> &'static str {
    if spent_recovery_code {
        "/app/security/totp?recovered=1"
    } else {
        "/app"
    }
}

/// Open the sealed secret, or refuse.
fn open_secret(state: &AppState, user: &looptake_db::users::User) -> Result<String, ApiError> {
    let sealed = user
        .totp_secret_encrypted
        .as_deref()
        .ok_or(ApiError::Conflict(
            "Start an enrolment before verifying a code.",
        ))?;
    state
        .sealer
        .open(sealed, crypto::SealPurpose::TotpSecret)
        // A secret that will not open is a key rotation or a corrupt row, and either way the
        // caller can do nothing with the distinction.
        .map_err(|_| ApiError::Internal)
}

#[cfg(test)]
mod tests {
    // The store trait, for the one test that has to put a row into a state no handler will produce:
    // an enrolment whose sealed secret does not open.
    use crate::store::IdentityStore as _;
    use crate::testing::Harness;

    #[tokio::test]
    async fn enrolment_walks_status_enrol_verify() {
        let harness = Harness::new().await;

        let before = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(before.status, 200);
        assert_eq!(before.data()["status"], serde_json::json!("unenrolled"));

        let started = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(started.status, 200, "{}", started.body());
        let secret = started.data()["secret"]
            .as_str()
            .expect("a secret")
            .to_owned();
        assert!(
            started.data()["otpauthUri"]
                .as_str()
                .is_some_and(|uri| uri.starts_with("otpauth://totp/Looptake:"))
        );

        // A wrong code is the same failure as a wrong password.
        let wrong = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": "000000" }),
            )
            .await;
        assert_eq!(wrong.status, 401);

        let code = harness.totp_code(&secret);
        let verified = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": code }),
            )
            .await;
        assert_eq!(verified.status, 200);
        assert_eq!(
            verified.data()["recoveryCodes"]
                .as_array()
                .expect("codes")
                .len(),
            10
        );

        let after = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(after.data()["status"], serde_json::json!("enrolled"));
        // Counted from the codes that exist.
        assert_eq!(
            after.data()["recoveryCodesRemaining"],
            serde_json::json!(10)
        );
    }

    #[tokio::test]
    async fn a_recovery_code_signs_in_when_the_authenticator_is_gone() {
        // The recovery codes `verify` returns must redeem at `challenge`.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");

        // Typed off a screenshot, so the case it is typed in is not the question being asked.
        let done = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0].to_uppercase() }),
            )
            .await;
        assert_eq!(done.status, 200);

        let full = harness.session_token_from(&done).expect("a cookie");
        assert_eq!(
            harness.get_as_session(&full, "/api/v1/me").await.status,
            200,
            "the session a recovery code issues is a real one"
        );

        // Spent. The whole value of a recovery code is that it works once, so the second use is
        // the same refusal as a code that was never issued.
        let signed_in_again = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending_again = harness
            .session_token_from(&signed_in_again)
            .expect("a cookie");
        let replayed = harness
            .post_as_session(
                &pending_again,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(replayed.status, 401);

        // And the count follows the codes, because it is them.
        let status = harness
            .get_as_session(&full, "/api/session/totp")
            .await
            .data()["recoveryCodesRemaining"]
            .clone();
        assert_eq!(status, serde_json::json!(1));

        // The other one still works, so spending one is not spending the set.
        let second = harness
            .post_as_session(
                &pending_again,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[1] }),
            )
            .await;
        assert_eq!(second.status, 200);
    }

    #[tokio::test]
    async fn a_recovery_code_ends_on_the_screen_that_replaces_the_authenticator() {
        // A recovery-code sign-in goes to the security screen, an authenticator sign-in to the
        // dashboard. Asserted together, so a change to one arm is caught.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");
        let recovered = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(recovered.status, 200);
        assert_eq!(
            recovered.data()["next"],
            serde_json::json!("/app/security/totp?recovered=1")
        );

        // The authenticator arm is unchanged: nothing is spent, nothing needs replacing, and a
        // detour through the security screen on every sign-in would be a nag rather than a fix.
        let signed_in_again = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending_again = harness
            .session_token_from(&signed_in_again)
            .expect("a cookie");
        let with_authenticator = harness
            .post_as_session(
                &pending_again,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": harness.totp_code(&harness.totp_secret()) }),
            )
            .await;
        assert_eq!(with_authenticator.status, 200);
        assert_eq!(with_authenticator.data()["next"], serde_json::json!("/app"));

        // And the factor is still on: redeeming a recovery code must not strip the second factor.
        let full = harness.session_token_from(&recovered).expect("a cookie");
        let status = harness.get_as_session(&full, "/api/session/totp").await;
        assert_eq!(status.data()["status"], serde_json::json!("enrolled"));
    }

    #[tokio::test]
    async fn a_sealed_secret_that_will_not_open_still_takes_a_recovery_code() {
        // The recovery arm must work when the sealed secret does not open (rotated seal key,
        // corrupt row). Both arms are asserted.
        let harness = Harness::new().await;
        // What a rotated key leaves in the column: bytes no sealer opens. Written before
        // confirmation, because `start_totp` refuses an account with a confirmed factor.
        harness
            .store
            .start_totp(harness.user, b"not a sealed secret")
            .await
            .expect("the store answered");
        let hashed: Vec<(uuid::Uuid, String)> = Harness::RECOVERY_CODES
            .iter()
            .enumerate()
            .map(|(index, code)| {
                (
                    uuid::Uuid::from_u128(0x_9ec0_de00 + index as u128),
                    crate::crypto::hex(&crate::crypto::digest(code)),
                )
            })
            .collect();
        harness
            .store
            .confirm_totp(harness.user, harness.state.clock.now(), &hashed)
            .await
            .expect("confirmed");

        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");

        // A wrong code is still 401 rather than 500: an unopenable secret must not become an
        // oracle for whether the rest of the request was right.
        let refused = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": "zzzzz-zzzzz" }),
            )
            .await;
        assert_eq!(refused.status, 401, "{:?}", refused.body());

        let recovered = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(recovered.status, 200, "{:?}", recovered.body());
        assert_eq!(
            recovered.data()["next"],
            serde_json::json!("/app/security/totp?recovered=1"),
            "the arm that lands on the screen that replaces the authenticator"
        );
    }

    #[tokio::test]
    async fn a_recovery_code_is_not_a_password_for_every_account() {
        // The statement is scoped to the user as well as to the hash. One that matched on the hash
        // alone would make every recovery code a ten-character password for whichever account
        // happened to hold it.
        let harness = Harness::new().await;
        harness.enrol_totp().await;
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");

        let refused = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": "zzzzz-zzzzz" }),
            )
            .await;
        assert_eq!(refused.status, 401);
        // Nothing was spent by the attempt.
        let done = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(done.status, 200);
    }

    #[tokio::test]
    async fn verifying_before_enrolling_is_a_conflict() {
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": "123456" }),
            )
            .await;
        assert_eq!(response.status, 409);
    }

    #[tokio::test]
    async fn a_sign_in_with_a_factor_returns_a_session_that_can_do_nothing_else() {
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(signed_in.status, 200);
        assert_eq!(signed_in.data()["totpRequired"], serde_json::json!(true));

        let pending = harness.session_token_from(&signed_in).expect("a cookie");
        // The pending session carries no team, so everything except the challenge refuses it.
        assert_eq!(
            harness.get_as_session(&pending, "/api/v1/me").await.status,
            401
        );

        let status = harness.get_as_session(&pending, "/api/session/totp").await;
        assert_eq!(status.data()["status"], serde_json::json!("challenge"));

        let code = harness.totp_code(&harness.totp_secret());
        let done = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": code }),
            )
            .await;
        assert_eq!(done.status, 200);

        // A fresh token, and the old one no longer works.
        let full = harness.session_token_from(&done).expect("a cookie");
        assert_eq!(
            harness.get_as_session(&full, "/api/v1/me").await.status,
            200
        );
        assert_eq!(
            harness.get_as_session(&pending, "/api/v1/me").await.status,
            401
        );
    }

    #[tokio::test]
    async fn a_wrong_challenge_code_is_the_same_failure_as_a_wrong_password() {
        let harness = Harness::new().await;
        harness.enrol_totp().await;
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");

        let refused = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": "000000" }),
            )
            .await;
        assert_eq!(refused.status, 401);
        assert_eq!(refused.error_type().as_deref(), Some("unauthorized"));
    }

    /// The deliverable: a factor can now be removed, and its codes go with it.
    #[tokio::test]
    async fn the_password_takes_the_factor_off_and_the_recovery_codes_with_it() {
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let off = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/disable",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(off.status, 200, "{:?}", off.data());
        assert_eq!(off.data()["enrolled"], serde_json::json!(false));
        // Both of the harness's codes were unspent, so both were destroyed.
        assert_eq!(
            off.data()["recoveryCodesDiscarded"],
            serde_json::json!(2),
            "{:?}",
            off.data()
        );

        let after = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(after.data()["status"], serde_json::json!("unenrolled"));
        assert_eq!(after.data()["recoveryCodesRemaining"], serde_json::json!(0));

        // A zero count could also be a renamed field, so the codes are offered to the door they
        // were minted for. With no enrolment, a sign-in does not reach `challenge`.
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(signed_in.status, 200);
        assert_ne!(
            signed_in.data()["totpRequired"],
            serde_json::json!(true),
            "a factor that was removed is still being demanded at sign-in: {:?}",
            signed_in.data()
        );
        let token = harness.session_token_from(&signed_in).expect("a cookie");
        let replay = harness
            .post_as_session(
                &token,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(
            replay.status,
            401,
            "a recovery code from a removed enrolment still opened a door: {:?}",
            replay.data()
        );
    }

    /// The guard. A stolen cookie may act as the person; it must not be able to disarm them.
    #[tokio::test]
    async fn a_session_without_the_password_removes_nothing() {
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        // Three ways of not knowing it: absent, empty, and wrong. All one answer, because they are
        // one fact.
        for body in [
            serde_json::json!({}),
            serde_json::json!({ "password": "" }),
            serde_json::json!({ "password": "not the password" }),
        ] {
            let refused = harness
                .post_as_session(&harness.session, "/api/session/totp/disable", body.clone())
                .await;
            assert_eq!(refused.status, 401, "{body} was accepted");
            assert_eq!(refused.error_type().as_deref(), Some("unauthorized"));
        }

        // Still armed, and still holding every code. The status assertion alone would pass against
        // a handler that cleared the codes before checking the password.
        let after = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(after.data()["status"], serde_json::json!("enrolled"));
        assert_eq!(after.data()["recoveryCodesRemaining"], serde_json::json!(2));
    }

    /// A recovery code is not a password, and this endpoint is where that has to hold.
    #[tokio::test]
    async fn a_recovery_code_is_not_accepted_in_place_of_the_password() {
        // A recovery code proves the authenticator is gone, not who holds the code, so it must not
        // disable the factor.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let refused = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/disable",
                serde_json::json!({ "password": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(refused.status, 401, "{:?}", refused.data());

        let after = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(after.data()["status"], serde_json::json!("enrolled"));
        // And the attempt did not *spend* it either. A handler that reached for
        // `redeem_recovery_code` to decide would burn a code on every wrong guess, so the account
        // that was guessed at would quietly run out of its way back in.
        assert_eq!(after.data()["recoveryCodesRemaining"], serde_json::json!(2));
    }

    /// The route reads the row, because the store cannot answer this.
    #[tokio::test]
    async fn removing_a_factor_that_is_not_there_is_refused() {
        // `IdentityStore::disable_totp` returns `true` for any existing account, so the route must
        // check enrolment itself. The password is correct on purpose.
        let harness = Harness::new().await;

        let refused = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/disable",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(refused.status, 409, "{:?}", refused.data());
        assert_eq!(refused.error_type().as_deref(), Some("conflict"));
    }

    /// The bucket the route is in, gated rather than asserted in a comment.
    #[tokio::test]
    async fn the_credential_limiter_covers_the_disable_route() {
        // This endpoint shares sign-in's per-address allowance; the default bucket would allow 600
        // password guesses a window against the factor. The allowance is spent on `/recover`, the
        // cheapest route in the group, and the refusal is asserted here, which only holds if the
        // two are one bucket.
        let harness = Harness::new().await;
        harness.enrol_totp().await;
        let address = "203.0.113.41";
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
                "/api/session/totp/disable",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("rate_limited"));

        // And the factor is still on. A limiter that refused after the handler had run would be a
        // 429 that had already disabled the thing it was protecting.
        let after = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(after.data()["status"], serde_json::json!("enrolled"));
    }

    #[tokio::test]
    async fn a_cookie_alone_cannot_take_the_second_factor_off_through_enrolment() {
        // A cookie-only request must not replace a confirmed factor. Three refusals, because the
        // guard has two independent halves: the password check and the confirmed-factor refusal.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        // 1. No password at all: the credential check, which the route did not have.
        let bare = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({}),
            )
            .await;
        assert_eq!(bare.status, 401, "{}", bare.body());

        // 2. A wrong one, which is the same answer, so the route is not an oracle for anything
        //    else about the account.
        let wrong = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": "not the password" }),
            )
            .await;
        assert_eq!(wrong.status, 401, "{}", wrong.body());

        // 3. The right password, and it is *still* refused: knowing the password is not a reason
        //    to be allowed to silently replace somebody's authenticator. The remedy is the door
        //    that says what it did — `/totp/disable` — and the refusal names it.
        let owner = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(owner.status, 409, "{}", owner.body());
        assert_eq!(owner.error_type().as_deref(), Some("conflict"));

        // The factor survived all three.
        let status = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(status.data()["status"], serde_json::json!("enrolled"));

        // And it survived where it counts: a sign-in still demands the code.
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(
            signed_in.data()["totpRequired"],
            serde_json::json!(true),
            "the second factor came off: {}",
            signed_in.body()
        );
    }

    #[tokio::test]
    async fn an_unconfirmed_enrolment_cannot_answer_a_challenge() {
        // `challenge` must refuse an account with no confirmed enrolment before it looks at a code.
        // No route produces this state (a pending session over an unconfirmed enrolment), so it is
        // built through the store. Without the guard, the code below would mint a full session.
        let harness = Harness::new().await;
        let secret = harness.totp_secret();
        let sealed = harness
            .state
            .sealer
            .seal(
                &secret,
                crate::crypto::SealPurpose::TotpSecret,
                harness.state.entropy.as_ref(),
            )
            .expect("sealed");
        assert!(
            harness
                .store
                .start_totp(harness.user, &sealed)
                .await
                .expect("the store answered"),
            "the fixture owner should have no factor yet"
        );

        // A pending session: authenticated, no team. `sign_in` only ever mints one of these for an
        // account whose factor is confirmed, which is why this is put in directly.
        let token = "a-pending-token-for-an-unconfirmed-enrolment";
        let now = harness.state.clock.now();
        harness.store.put_session(
            looptake_db::sessions::Session {
                id: uuid::Uuid::from_u128(0x_c0ffee),
                user_id: harness.user,
                team_id: None,
                user_agent: None,
                ip_address: None,
                expires_at: now + chrono::Duration::days(30),
                revoked_at: None,
                last_seen_at: now,
                created_at: now,
            },
            crate::crypto::digest(token),
        );

        let answered = harness
            .post_as_session(
                token,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": harness.totp_code(&secret) }),
            )
            .await;
        assert_eq!(
            answered.status,
            401,
            "a code from an unconfirmed enrolment completed a sign-in: {}",
            answered.body()
        );
    }

    #[tokio::test]
    async fn a_first_enrolment_takes_the_password_and_writes_nothing_without_it() {
        // Enrolling on an unenrolled account also needs the password: otherwise a stolen cookie
        // could enrol its own authenticator and lock the owner out.
        let harness = Harness::new().await;

        let refused = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": "not the password" }),
            )
            .await;
        assert_eq!(refused.status, 401, "{}", refused.body());

        // Nothing was written. A secret stored by a refused request would be one `verify` away
        // from being live, and `verify` takes no password.
        let status = harness
            .get_as_session(&harness.session, "/api/session/totp")
            .await;
        assert_eq!(status.data()["status"], serde_json::json!("unenrolled"));
        let verified = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": "000000" }),
            )
            .await;
        assert_eq!(
            verified.status,
            409,
            "a refused enrolment left a secret behind: {}",
            verified.body()
        );

        // With the password it works, so this is a credential check and not a wall.
        let started = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(started.status, 200, "{}", started.body());
    }

    #[tokio::test]
    async fn an_abandoned_enrolment_can_still_be_started_again() {
        // Scan the code, lose the tab, start over: an unconfirmed secret must stay replaceable.
        let harness = Harness::new().await;
        let first = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(first.status, 200, "{}", first.body());
        let abandoned = first.data()["secret"]
            .as_str()
            .expect("a secret")
            .to_owned();

        let second = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(second.status, 200, "{}", second.body());
        let secret = second.data()["secret"]
            .as_str()
            .expect("a secret")
            .to_owned();
        assert_ne!(secret, abandoned, "the second enrolment reused the secret");

        // And it is the second secret that confirms, so the restart really replaced the first.
        let verified = harness
            .post_as_session(
                &harness.session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": harness.totp_code(&secret) }),
            )
            .await;
        assert_eq!(verified.status, 200, "{}", verified.body());
    }

    #[tokio::test]
    async fn the_credential_limiter_covers_the_enrol_route() {
        // `/totp/enrol` shares sign-in's per-address allowance; `Group::Default` would allow 600
        // password guesses a window from one address.
        let harness = Harness::new().await;
        let address = "203.0.113.57";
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
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("rate_limited"));
    }

    /// The double answers what the statement answers, including where that is inconvenient.
    #[tokio::test]
    async fn the_start_of_an_enrolment_refuses_the_row_the_statement_refuses() {
        // No route test can see this. `start_totp` must answer `false` over a confirmed factor, as
        // the Postgres statement does, and must not be stricter: an unconfirmed secret stays
        // replaceable.
        use crate::store::IdentityStore as _;
        let harness = Harness::new().await;

        assert!(
            harness
                .store
                .start_totp(harness.user, b"a first secret")
                .await
                .expect("the store answered"),
            "an account with no enrolment refused one"
        );
        assert!(
            harness
                .store
                .start_totp(harness.user, b"a replacement for an abandoned one")
                .await
                .expect("the store answered"),
            "an unconfirmed secret could not be replaced"
        );

        harness
            .store
            .confirm_totp(
                harness.user,
                harness.state.clock.now(),
                &[(uuid::Uuid::from_u128(0x_c0de), "a-hash".to_owned())],
            )
            .await
            .expect("confirmed");

        assert!(
            !harness
                .store
                .start_totp(harness.user, b"the intruder's secret")
                .await
                .expect("the store answered"),
            "a confirmed factor was replaced by an enrolment"
        );
        // And nothing was written. The bool is the guard, but a double that answered `false` and
        // wrote anyway would hand `verify` a secret the route believes it refused.
        let user = harness
            .store
            .find_user(harness.user)
            .await
            .expect("the store answered")
            .expect("the harness owner");
        assert_eq!(
            user.totp_secret_encrypted.as_deref(),
            Some(&b"a replacement for an abandoned one"[..]),
            "the refused enrolment overwrote the secret anyway"
        );
        assert!(user.has_totp(), "the refused enrolment cleared the factor");
    }

    /// The double answers what the statement answers, including where that is inconvenient.
    #[tokio::test]
    async fn the_disable_matches_one_account_and_answers_for_a_row_that_never_enrolled() {
        // Two properties of `IdentityStore::disable_totp` that no route test can reach. Scope: it
        // clears only this user's codes. Return value: like Postgres (`where id = $1`), it answers
        // `true` for an account that never enrolled. A double that disagrees with Postgres in
        // either direction is a defect.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        let member = harness
            .store
            .find_user_by_email(&harness.member_email)
            .await
            .expect("the store answered")
            .expect("the harness seeds a member");
        // The member enrols too, with codes of their own.
        harness
            .store
            .start_totp(member.id, b"sealed-enough-for-a-double")
            .await
            .expect("started");
        harness
            .store
            .confirm_totp(
                member.id,
                harness.state.clock.now(),
                &[(uuid::Uuid::from_u128(0x_11), "a-hash".to_owned())],
            )
            .await
            .expect("confirmed");

        assert!(
            harness
                .store
                .disable_totp(harness.user)
                .await
                .expect("the store answered")
        );
        assert_eq!(
            harness
                .store
                .recovery_codes_remaining(harness.user)
                .await
                .expect("counted"),
            0
        );
        assert_eq!(
            harness
                .store
                .recovery_codes_remaining(member.id)
                .await
                .expect("counted"),
            1,
            "disabling one account's factor took another account's recovery codes"
        );

        // Now unenrolled, and the statement still matches the row. `false` is reserved for *no such
        // user*, which is what the route's own `has_totp()` check exists to compensate for.
        assert!(
            harness
                .store
                .disable_totp(harness.user)
                .await
                .expect("the store answered"),
            "the double refuses a row the statement would have matched"
        );
    }

    /// The lockout, closed end to end.
    #[tokio::test]
    async fn a_lost_authenticator_is_recovered_replaced_and_the_account_keeps_its_factor() {
        // A customer who lost the authenticator gets in with a recovery code, removes the dead
        // factor, and enrols a new one.
        let harness = Harness::new().await;
        harness.enrol_totp().await;

        // 1. Sign in with the password. The factor is demanded and the session is useless.
        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        let pending = harness.session_token_from(&signed_in).expect("a cookie");
        assert_eq!(
            harness.get_as_session(&pending, "/api/v1/me").await.status,
            401,
            "a session waiting on a second factor was already good for something"
        );

        // 2. In with a recovery code, and it lands on this screen rather than the dashboard.
        let recovered = harness
            .post_as_session(
                &pending,
                "/api/session/totp/challenge",
                serde_json::json!({ "code": Harness::RECOVERY_CODES[0] }),
            )
            .await;
        assert_eq!(recovered.status, 200);
        assert_eq!(
            recovered.data()["next"],
            serde_json::json!("/app/security/totp?recovered=1"),
            "the recovery arm did not land on the screen that replaces the authenticator"
        );
        let session = harness.session_token_from(&recovered).expect("a cookie");

        // 3. Take the dead factor off with the password, which a lost phone does not take with it.
        let off = harness
            .post_as_session(
                &session,
                "/api/session/totp/disable",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(off.status, 200, "{:?}", off.data());
        // One code was spent getting in, so one was left to discard.
        assert_eq!(off.data()["recoveryCodesDiscarded"], serde_json::json!(1));

        // 4. Enrol the new device, so the account ends protected, not just reachable.
        let started = harness
            .post_as_session(
                &session,
                "/api/session/totp/enrol",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(started.status, 200, "{:?}", started.data());
        let secret = started.data()["secret"]
            .as_str()
            .expect("a secret")
            .to_owned();
        let verified = harness
            .post_as_session(
                &session,
                "/api/session/totp/verify",
                serde_json::json!({ "code": harness.totp_code(&secret) }),
            )
            .await;
        assert_eq!(verified.status, 200, "{:?}", verified.data());

        let end = harness.get_as_session(&session, "/api/session/totp").await;
        assert_eq!(end.data()["status"], serde_json::json!("enrolled"));
        // A fresh ten; the codes from the removed enrolment are gone.
        assert_eq!(end.data()["recoveryCodesRemaining"], serde_json::json!(10));
    }
}
