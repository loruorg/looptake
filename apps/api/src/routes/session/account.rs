//! `/account`: the person holding the session, as distinct from the team.
//!
//! [`close`] redacts the `users` row (tombstoned address; password hash, name, avatar and TOTP
//! secret cleared) and drops its recovery codes. The team and its data survive. Closure is refused
//! while the person is the session team's sole owner and work is outstanding (scheduled posts,
//! running automations, usable keys, other members); [`Closure`] names what to cancel first.
//! Limits: only the session's current team is checked, and an invited owner who never accepted
//! still counts as an owner.

use axum::extract::State;
use axum::response::Response;
use looptake_db::teams::members::Role;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::routes::{common, view};
use crate::state::AppState;
use crate::{cookie, crypto};

/// The longest display name. Same bound as the team name.
const MAX_DISPLAY_NAME: usize = 80;

/// The longest avatar URL. Generous, because platform profile CDN URLs are long.
const MAX_AVATAR_URL: usize = 512;

/// A profile edit.
///
/// Per field: absent leaves it alone, `null` clears it, a string sets it. The store writes both
/// columns, so the distinction must survive to the handler.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    #[serde(default, deserialize_with = "present")]
    pub display_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub avatar_url: Option<Option<String>>,
}

/// Deserialize a field so that being present (even as `null`) is distinguishable from absent.
///
/// Plain `Option<Option<T>>` maps `null` to the outer `None`; wrapping in `Some` here, with
/// `#[serde(default)]` for absence, makes the inner `None` mean `null`.
#[allow(
    clippy::option_option,
    reason = "clippy's advice here is to use `Option<String>` or a custom enum, and both are wrong \
              for this one. `Option<String>` is the shape that loses the distinction, which is the \
              defect. A custom enum would be a third vocabulary for absent/null/set that serde \
              would need this same function to populate anyway, so it buys a name and keeps the \
              nesting. `looptake_db::workspaces::update` carries the identical shape for the \
              identical reason."
)]
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// The re-authentication a closure carries.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Close {
    pub password: Option<String>,
}

/// What stands between this person and closing their account.
///
/// One computation shared by [`show`] (to list it) and [`close`] (to refuse on it), so they agree.
#[derive(Debug, Clone, Copy, Default)]
struct Closure {
    /// Whether this person is the only owner the session's team has.
    ///
    /// The other fields are only consulted when this is `true`.
    sole_owner: bool,
    /// People who would be left in a team with nobody who can run it.
    other_members: usize,
    /// Keys that would go on acting for the team with no human behind them.
    usable_keys: usize,
    /// Posts that would publish under the brand after the person is gone.
    scheduled_posts: i64,
    /// Automations that would go on scheduling more of them.
    launched_automations: i64,
}

impl Closure {
    /// Whether the account may be closed.
    const fn allowed(self) -> bool {
        self.refusal().is_none()
    }

    /// The refusal message, or `None`.
    ///
    /// Ordered by harm (reaching an audience or spending money first), one at a time. Fixed strings
    /// because [`ApiError::Conflict`] takes `&'static str`; the counts are in `GET /account`.
    const fn refusal(self) -> Option<&'static str> {
        if !self.sole_owner {
            return None;
        }
        if self.scheduled_posts > 0 {
            return Some(
                "You are the only owner of this team and it still has scheduled posts. They would \
                 publish under your brand after your account is gone. Cancel them first.",
            );
        }
        if self.launched_automations > 0 {
            return Some(
                "You are the only owner of this team and an automation is still running. It would \
                 go on scheduling posts after your account is gone. Cancel it first.",
            );
        }
        if self.usable_keys > 0 {
            return Some(
                "You are the only owner of this team and it still has API keys. They would go on \
                 working, and using the plan, with nobody able to revoke them. Revoke them first.",
            );
        }
        if self.other_members > 0 {
            return Some(
                "You are the only owner of this team and other people are still in it. Closing \
                 your account would leave them with nobody who can run it. Make one of them an \
                 owner, or remove them first.",
            );
        }
        None
    }

    fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "soleOwner": self.sole_owner,
            "allowed": self.allowed(),
            // Every count, zeros included, so the screen can render the full list.
            "scheduledPosts": self.scheduled_posts,
            "launchedAutomations": self.launched_automations,
            "apiKeys": self.usable_keys,
            "otherMembers": self.other_members,
        })
    }
}

/// `GET /account` — who you are, and whether you can leave.
pub async fn show(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    let user = current_user(&state, &auth).await?;
    let closure = closure_state(&state, &auth).await?;
    let team = state.store.team(auth.team).await?;

    Ok(ok(serde_json::json!({
        "id": user.id,
        "email": user.email,
        "emailVerified": user.email_verified_at.is_some(),
        "displayName": user.display_name,
        "avatarUrl": user.avatar_url,
        "createdAt": view::stamp(user.created_at),
        "role": auth.role.map(Role::as_str),
        "teamName": team.name,
        "closure": closure.to_json(),
        "platformAdmin": user.is_platform_admin,
    })))
}

/// `PATCH /account` — display name and avatar.
pub async fn update(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Profile>,
) -> Result<Response, ApiError> {
    let user = current_user(&state, &auth).await?;

    // Absent leaves the stored value; `null` clears; a string replaces. The row is read first
    // because the statement writes both columns.
    let display_name = match body.display_name {
        None => user.display_name.clone(),
        Some(None) => None,
        Some(Some(raw)) => Some(common::required_text(
            Some(&raw),
            MAX_DISPLAY_NAME,
            "`displayName` cannot be blank. Send null to remove it.",
            "`displayName` is too long.",
        )?),
    };
    // A blank string is refused, not treated as `null`, as `PATCH /team` does for a team name.
    let avatar_url = match body.avatar_url {
        None => user.avatar_url.clone(),
        Some(None) => None,
        Some(Some(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ApiError::Invalid(
                    "`avatarUrl` cannot be blank. Send null to remove it.",
                ));
            }
            if trimmed.chars().count() > MAX_AVATAR_URL {
                return Err(ApiError::Invalid("`avatarUrl` is too long."));
            }
            Some(common::web_url(trimmed, "avatarUrl")?)
        }
    };

    if !state
        .store
        .set_profile(user.id, display_name.as_deref(), avatar_url.as_deref())
        .await?
    {
        // The statement filters `deleted_at is null`; `resolve_session` already refuses closed
        // accounts, so this is a not-found.
        return Err(ApiError::NotFound);
    }

    Ok(ok(serde_json::json!({
        "id": user.id,
        "displayName": display_name,
        "avatarUrl": avatar_url,
    })))
}

/// `DELETE /account` — close it.
///
/// Asks for the password again because closure is irreversible and a session cookie may be on a
/// shared device. A wrong password is [`ApiError::Invalid`], not [`ApiError::Unauthorized`]: a
/// 401 makes every client sign the person out.
pub async fn close(
    State(state): State<AppState>,
    auth: SessionAuth,
    headers: axum::http::HeaderMap,
    Body(body): Body<Close>,
) -> Result<Response, ApiError> {
    let user = current_user(&state, &auth).await?;

    let password = body.password.unwrap_or_default();
    if !crypto::verify_password(&password, &user.password_hash) {
        return Err(ApiError::Invalid(
            "That password is not right. Closing an account asks for it again because it cannot \
             be undone.",
        ));
    }

    // Decide on the current state, after the password check and before the write.
    if let Some(refusal) = closure_state(&state, &auth).await?.refusal() {
        return Err(ApiError::Conflict(refusal));
    }

    if !state
        .store
        .close_account(user.id, state.clock.now())
        .await?
    {
        // Already closed. Unreachable through a live session; answered as not-found just in case.
        return Err(ApiError::NotFound);
    }

    // Revoke this session. Other sessions are refused by `resolve_session` for a closed account.
    let name = cookie::session_cookie_name(
        state.config.cookie_domain.as_ref(),
        state.config.secure_cookies,
    );
    if let Some(raw) = cookie::read_from(&headers, name)
        && let Some(session) = state
            .store
            .find_session(&crypto::digest(&raw), state.clock.now())
            .await?
    {
        state
            .store
            .revoke_session(session.id, state.clock.now())
            .await?;
    }

    let mut response = ok(serde_json::json!({ "closed": true }));
    cookie::attach(
        &mut response,
        &cookie::clearing(
            name,
            state.config.secure_cookies,
            state.config.cookie_domain.as_deref(),
        ),
    );
    Ok(response)
}

/// The signed-in person's own row.
async fn current_user(
    state: &AppState,
    auth: &SessionAuth,
) -> Result<looptake_db::users::User, ApiError> {
    let id = auth.user.ok_or(ApiError::Unauthorized)?;
    state
        .store
        .find_user(id)
        .await?
        .ok_or(ApiError::Unauthorized)
}

/// What would be left running if this person left, in the session's team.
///
/// Returns the default (nothing counted) for anyone who is not the last owner.
async fn closure_state(state: &AppState, auth: &SessionAuth) -> Result<Closure, ApiError> {
    let sole_owner =
        auth.role == Some(Role::Owner) && state.store.owner_count(auth.team).await? <= 1;
    if !sole_owner {
        return Ok(Closure::default());
    }

    let members = state.store.members(auth.team).await?;
    let me = auth.user;
    let other_members = members
        .iter()
        .filter(|(member, _)| Some(member.user_id) != me)
        .count();

    let now = state.clock.now();
    let usable_keys = state
        .store
        .list_api_keys(auth.team)
        .await?
        .iter()
        .filter(|record| {
            record.revoked_at.is_none() && record.expires_at.is_none_or(|expiry| expiry > now)
        })
        .count();

    // Per workspace, skipping archived ones: they publish nothing and schedule nothing.
    let mut scheduled_posts = 0;
    let mut launched_automations = 0;
    for workspace in state.store.workspaces(auth.team).await? {
        if !workspace.is_active() {
            continue;
        }
        let withheld = state
            .store
            .withheld_by_archiving(auth.team, workspace.id)
            .await?;
        scheduled_posts += withheld.scheduled_posts;
        launched_automations += withheld.launched_automations;
    }

    Ok(Closure {
        sole_owner,
        other_members,
        usable_keys,
        scheduled_posts,
        launched_automations,
    })
}

#[cfg(test)]
mod tests {
    use crate::store::IdentityStore as _;
    use crate::testing::Harness;

    // ── the profile ──────────────────────────────────────────────────────────

    #[tokio::test]
    async fn a_person_can_change_the_name_they_typed_at_sign_up() {
        let harness = Harness::new().await;
        let response = harness
            .patch_as_session(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "displayName": "Ada Lovelace" }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(
            response.data()["displayName"],
            serde_json::json!("Ada Lovelace")
        );

        // Read back through the endpoint the screen reads, not the response echo.
        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert_eq!(
            shown.data()["displayName"],
            serde_json::json!("Ada Lovelace")
        );
    }

    #[tokio::test]
    async fn renaming_yourself_does_not_take_your_avatar_with_it() {
        // A PATCH that mentions one field must not clear the other.
        let harness = Harness::new().await;
        harness
            .patch_as_session(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "avatarUrl": "https://cdn.example.com/ada.png" }),
            )
            .await;

        let renamed = harness
            .patch_as_session(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "displayName": "Ada" }),
            )
            .await;
        assert_eq!(renamed.status, 200, "{}", renamed.body());
        assert_eq!(
            renamed.data()["avatarUrl"],
            serde_json::json!("https://cdn.example.com/ada.png"),
            "an unmentioned field was cleared"
        );
    }

    #[tokio::test]
    async fn null_clears_a_field_and_a_blank_string_is_refused() {
        // `null` clears; a blank string is refused.
        let harness = Harness::new().await;
        harness
            .patch_as_session(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "displayName": "Ada", "avatarUrl": "https://cdn.example.com/a.png" }),
            )
            .await;

        let cleared = harness
            .patch_as_session(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "displayName": null, "avatarUrl": null }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        assert_eq!(cleared.data()["displayName"], serde_json::json!(null));
        assert_eq!(cleared.data()["avatarUrl"], serde_json::json!(null));

        for body in [
            serde_json::json!({ "displayName": "   " }),
            serde_json::json!({ "avatarUrl": "  " }),
            serde_json::json!({ "avatarUrl": "javascript:alert(1)" }),
            serde_json::json!({ "avatarUrl": "not a url" }),
        ] {
            let refused = harness
                .patch_as_session(&harness.session, "/api/session/account", body.clone())
                .await;
            assert_eq!(refused.status, 400, "{body}: {}", refused.body());
        }
    }

    #[tokio::test]
    async fn a_key_cannot_edit_or_close_a_person() {
        // Only a session may edit or close the person, never an API key.
        let harness = Harness::new().await;
        for (method, path) in [
            ("GET", "/api/session/account"),
            ("PATCH", "/api/session/account"),
            ("DELETE", "/api/session/account"),
        ] {
            let response = harness.request_as_key(method, path, None).await;
            assert_eq!(response.status, 401, "{method} {path} accepted a key");
        }
    }

    #[tokio::test]
    async fn the_closure_shares_the_credential_bucket_and_the_screen_does_not() {
        // `DELETE /account` checks a password, so it shares the per-address credential bucket;
        // `GET /account` must not. The allowance is spent on `/recover`; harness requests without
        // a forwarded-for header all share the address `unknown`.
        let harness = Harness::new().await;
        for _ in 0..crate::ratelimit::Group::Auth.limit() {
            harness
                .post_anonymous(
                    "/api/session/recover",
                    serde_json::json!({ "email": "nobody@example.com" }),
                )
                .await;
        }

        let closed = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(closed.status, 429, "{}", closed.body());

        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert_eq!(
            shown.status,
            200,
            "the screen was throttled by the credential bucket: {}",
            shown.body()
        );
    }

    // ── closing the account ──────────────────────────────────────────────────

    #[tokio::test]
    async fn closing_an_account_redacts_the_row_rather_than_flagging_it() {
        // Asserted through the store: the response cannot show whether the columns were cleared.
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let admin_user = harness.admin_id();
        let before = harness
            .store
            .find_user(admin_user)
            .await
            .expect("a read")
            .expect("the admin");
        assert!(before.email.contains('@'));

        let response = harness
            .delete_as_session_with(
                &admin,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());

        let after = harness
            .store
            .find_user(admin_user)
            .await
            .expect("a read")
            .expect("the row survives, because the audit log points at it");
        assert!(after.deleted_at.is_some(), "the account is closed");
        assert_ne!(after.email, before.email, "the address is still on the row");
        assert!(after.email.ends_with("@deleted.invalid"), "{}", after.email);
        assert_eq!(after.password_hash, "", "the password hash survived");
        assert_eq!(after.display_name, None, "the name survived");
        assert_eq!(after.avatar_url, None, "the avatar survived");
        assert_eq!(
            after.totp_secret_encrypted, None,
            "the second factor survived"
        );
    }

    #[tokio::test]
    async fn a_closed_account_frees_the_address_it_was_holding() {
        // `users_email_key` is unique on `lower(email)` and not partial, so the address must be
        // redacted to be reusable. Asserted by signing up again: `find_user_by_email` filters
        // `deleted_at is null` and would report the address free regardless.
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let address = harness.admin_email().to_owned();

        let taken = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": address.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(
            taken.status,
            409,
            "the fixture holds the address before the closure: {}",
            taken.body()
        );

        let response = harness
            .delete_as_session_with(
                &admin,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());

        let again = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": address, "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(
            again.status,
            201,
            "the address is still taken by a closed account: {}",
            again.body()
        );
    }

    #[tokio::test]
    async fn closing_an_account_ends_every_session_it_had() {
        // This session is revoked by the route; other sessions are refused by `resolve_session`.
        // Both are asserted.
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let elsewhere = harness.admin_session();

        assert_eq!(
            harness
                .get_as_session(&elsewhere, "/api/session/account")
                .await
                .status,
            200,
            "the second session works before the closure"
        );

        assert_eq!(
            harness
                .delete_as_session_with(
                    &admin,
                    "/api/session/account",
                    serde_json::json!({ "password": harness.password.clone() }),
                )
                .await
                .status,
            200
        );

        for (label, session) in [
            ("the closing session", &admin),
            ("another device", &elsewhere),
        ] {
            let response = harness
                .get_as_session(session, "/api/session/account")
                .await;
            assert_eq!(response.status, 401, "{label} still authenticates");
        }
    }

    #[tokio::test]
    async fn the_password_is_asked_for_again_and_a_wrong_one_closes_nothing() {
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let response = harness
            .delete_as_session_with(
                &admin,
                "/api/session/account",
                serde_json::json!({ "password": "not-the-password" }),
            )
            .await;
        // 400, not 401: a 401 means the session is over.
        assert_eq!(response.status, 400, "{}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));

        let still_there = harness
            .store
            .find_user(harness.admin_id())
            .await
            .expect("a read")
            .expect("the admin");
        assert!(
            still_there.deleted_at.is_none(),
            "a wrong password closed the account"
        );
        assert!(still_there.email.contains('@'));

        // A body with no password gets the same answer.
        let empty = harness
            .delete_as_session_with(&admin, "/api/session/account", serde_json::json!({}))
            .await;
        assert_eq!(empty.status, 400, "{}", empty.body());
    }

    // ── the last owner ───────────────────────────────────────────────────────

    #[tokio::test]
    async fn the_last_owner_cannot_leave_a_team_with_people_still_in_it() {
        // The seeded team has one owner and two other people.
        let harness = Harness::new().await;
        let response = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
        assert!(
            response.message().contains("only owner"),
            "{}",
            response.message()
        );

        // The screen agrees with the refusal: both read the same computation.
        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        let closure = shown.data()["closure"].clone();
        assert_eq!(closure["soleOwner"], serde_json::json!(true));
        assert_eq!(closure["allowed"], serde_json::json!(false));
        assert!(
            closure["otherMembers"].as_i64().unwrap_or_default() > 0,
            "{closure}"
        );
    }

    #[tokio::test]
    async fn a_member_leaves_without_being_asked_about_the_team_at_all() {
        // Someone who is not the last owner is never counted or refused.
        let harness = Harness::new().await;
        let member = harness.member_session();

        let shown = harness
            .get_as_session(&member, "/api/session/account")
            .await;
        let closure = shown.data()["closure"].clone();
        assert_eq!(closure["soleOwner"], serde_json::json!(false));
        assert_eq!(closure["allowed"], serde_json::json!(true));
        assert_eq!(
            closure["scheduledPosts"],
            serde_json::json!(0),
            "a team with a live owner is never counted: {closure}"
        );

        let response = harness
            .delete_as_session_with(
                &member,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
    }

    #[tokio::test]
    async fn a_sole_owner_with_nothing_running_can_close_their_account() {
        // The most common account shape must still be able to close.
        let harness = Harness::new().await;
        harness.strip_to_solo_owner();

        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert_eq!(
            shown.data()["closure"]["allowed"],
            serde_json::json!(true),
            "{}",
            shown.body()
        );

        let response = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
    }

    #[tokio::test]
    async fn a_sole_owner_is_refused_while_a_key_would_go_on_acting() {
        // A live key would keep acting for the team with nobody able to revoke it.
        let harness = Harness::new().await;
        harness.strip_to_solo_owner();
        let key = harness
            .post_as_session(
                &harness.session,
                "/api/session/api-keys",
                serde_json::json!({ "password": harness.password.clone(), "name": "CI", "scopes": ["posts:read"] }),
            )
            .await;
        assert_eq!(key.status, 201, "{}", key.body());

        let response = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.body());
        assert!(
            response.message().contains("API keys"),
            "{}",
            response.message()
        );

        // Revoking the key clears the block.
        let id = key.data()["id"].as_str().unwrap_or_default().to_owned();
        assert_eq!(
            harness
                .delete_as_session(&harness.session, &format!("/api/session/api-keys/{id}"))
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .delete_as_session_with(
                    &harness.session,
                    "/api/session/account",
                    serde_json::json!({ "password": harness.password.clone() }),
                )
                .await
                .status,
            200
        );
    }

    #[tokio::test]
    async fn a_sole_owner_is_refused_while_a_post_would_publish_after_they_are_gone() {
        // The count is taken across every live workspace, not only the default one.
        let harness = Harness::new().await;
        harness.strip_to_solo_owner();
        harness.schedule_a_post();

        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert!(
            shown.data()["closure"]["scheduledPosts"]
                .as_i64()
                .unwrap_or_default()
                > 0,
            "{}",
            shown.body()
        );

        let response = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.body());
        assert!(
            response.message().contains("scheduled posts"),
            "{}",
            response.message()
        );
    }

    #[tokio::test]
    async fn the_refusal_is_decided_at_the_press_and_not_at_the_page_load() {
        // The gate reads state at the press, not what the screen loaded earlier.
        let harness = Harness::new().await;
        harness.strip_to_solo_owner();

        let shown = harness
            .get_as_session(&harness.session, "/api/session/account")
            .await;
        assert_eq!(shown.data()["closure"]["allowed"], serde_json::json!(true));

        harness.schedule_a_post();

        let response = harness
            .delete_as_session_with(
                &harness.session,
                "/api/session/account",
                serde_json::json!({ "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 409, "{}", response.body());
    }
}
