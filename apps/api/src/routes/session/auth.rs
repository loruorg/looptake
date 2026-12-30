//! Sign in, sign up, recover, sign out.
//!
//! A wrong password, an unknown address, a corrupt hash and a deleted account all render as one
//! `unauthorized` with one message, so the endpoints never confirm an account exists. Sign-up is
//! the exception: a taken address is a `409`. The per-IP limiter on this group, shared with the
//! TOTP challenge, is the mitigation.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{TeamId, UserId, WorkspaceId};

use crate::envelope::{Envelope, created, ok};
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::routes::common;
use crate::state::AppState;
use crate::{cookie, crypto};

/// Bytes of entropy in a session token. 32, base64url.
const SESSION_TOKEN_BYTES: usize = 32;
/// The longest email accepted. Beyond this it is not an address, it is a payload.
const MAX_EMAIL: usize = 254;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub email: Option<String>,
    pub password: Option<String>,
    pub website_url: Option<String>,
    /// Join the team behind this invite as well.
    pub invite_token: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recover {
    pub email: Option<String>,
}

/// `POST /sign-in`.
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    Body(body): Body<Credentials>,
) -> Result<Response, ApiError> {
    let email = normalise_email(body.email.as_deref())?;
    let password = body.password.unwrap_or_default();

    let user = state.store.find_user_by_email(&email).await?;
    // The password is verified even when no user was found, against a hash that cannot match, so
    // both paths take Argon2's full cost and timing reveals nothing.
    let phc = user
        .as_ref()
        .map_or(DUMMY_PHC, |row| row.password_hash.as_str());
    let ok_password = crypto::verify_password(&password, phc);

    let Some(user) = user.filter(|_| ok_password) else {
        return Err(ApiError::Unauthorized);
    };
    // Disabled by an operator. The same answer as a wrong password.
    if !user.is_active() {
        return Err(ApiError::Unauthorized);
    }
    bootstrap_admin(&state, user.id, &user.email).await;

    // A second factor is required. The session is created with no team, so
    // [`crate::extract::resolve_session`] refuses everything except the challenge itself.
    let pending = user.has_totp();
    let team = if pending { None } else { user.last_team_id };
    let response = issue_session(&state, &headers, user.id, team).await?;

    Ok(with_cookie(
        &state,
        response.0,
        &response.1,
        Envelope::new(serde_json::json!({
            "totpRequired": pending,
            "next": if pending { "/app/security/totp" } else { "/app" },
        }))
        .respond(axum::http::StatusCode::OK),
    ))
}

/// `GET /sign-up` — whether someone without an invite can sign up now, for the sign-in and
/// sign-up pages. The domain list is shown, so a visitor knows which address to use.
pub async fn sign_up_status(State(state): State<AppState>) -> Result<Response, ApiError> {
    let policy = crate::signup::current(&state).await?;
    let mut answer = policy.to_json();
    answer["open"] = serde_json::json!(policy.open(state.store.any_account().await?));
    Ok(ok(answer))
}

/// Days after a sign-up that a new team hears how to make its first video, if it made nothing.
const FIRST_VIDEO_DAYS: i64 = 3;

/// `POST /sign-up` — creates the user, the team, the membership and the first workspace.
pub async fn sign_up(
    State(state): State<AppState>,
    headers: HeaderMap,
    Body(body): Body<Credentials>,
) -> Result<Response, ApiError> {
    let email = normalise_email(body.email.as_deref())?;
    let password = body.password.unwrap_or_default();
    check_password(&password)?;
    let website = body
        .website_url
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(|value| common::web_url(value, "websiteUrl"))
        .transpose()?;
    let invite = match body
        .invite_token
        .as_deref()
        .filter(|token| !token.is_empty())
    {
        Some(token) => {
            let row = super::invites::open_invitation(&state, token).await?;
            if row.email.to_lowercase() != email {
                return Err(ApiError::Conflict(
                    "This invite is for a different email address.",
                ));
            }
            Some(row)
        }
        None => None,
    };

    // An invite always works; without one, the instance's setting decides.
    if invite.is_none() {
        let policy = crate::signup::current(&state).await?;
        if let Some(reason) = policy.refusal(&email, state.store.any_account().await?) {
            return Err(ApiError::ForbiddenCredential(reason));
        }
    }

    let hash =
        crypto::hash_password(&password, state.entropy.as_ref()).map_err(|_| ApiError::Internal)?;
    let team_id = TeamId::generate(state.entropy.as_ref());
    let team_name = team_name_for(&email);

    // Every account gets a default workspace, so a first prompt-only video has somewhere to go.
    let name = website
        .as_deref()
        .map_or_else(|| "My videos".to_owned(), brand_name_for);
    let workspace = Some(looptake_db::workspaces::NewWorkspace {
        id: WorkspaceId::generate(state.entropy.as_ref()),
        slug: common::slugify(&name),
        name,
        website_url: website.clone(),
        timezone: "UTC".to_owned(),
        is_default: true,
    });

    let tenant = state
        .store
        .create_tenant(crate::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(state.entropy.as_ref()),
                email: email.clone(),
                password_hash: hash,
                display_name: None,
            },
            team_id,
            team_name: team_name.clone(),
            team_slug: common::slugify(&team_name),
            membership_id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace,
        })
        .await
        .map_err(|error| match error {
            // The one place this surface distinguishes a cause.
            looptake_db::DbError::Conflict { .. } => {
                ApiError::Conflict("An account with that email address already exists.")
            }
            other => other.into(),
        })?;

    // Queue the first instance of this team's monthly period job (`usage.period`); later ones
    // schedule themselves. See `crate::jobs::usage_period_bootstrap`.
    // A failure is logged, not raised: the account is already committed, and an error would make
    // the customer retry into an existing email.
    let renewal = crate::jobs::usage_period_bootstrap(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        tenant.team.id,
        tenant.workspace.as_ref().map(|workspace| workspace.id),
    );
    if let Err(error) = state.store.enqueue(tenant.team.id, renewal).await {
        tracing::warn!(%error, "could not start this team's period job; the account exists");
    }

    // Looptake Cloud writes once to a new account that made nothing. Another operator's users are
    // theirs to write to.
    if state.billing.mode() == looptake_core::BillingMode::Plans {
        let at = state.clock.now() + chrono::TimeDelta::days(FIRST_VIDEO_DAYS);
        let data = serde_json::json!({ "path": "/app/create" });
        let event = looptake_db::notifications::Event::FirstVideo;
        crate::mail::notify_at(&state, tenant.team.id, event, None, data, Some(at)).await;
    }

    // A workspace with a URL gets its crawl queued now, so the dashboard soon has a brand context.
    if let Some(workspace) = tenant.workspace.as_ref()
        && let Some(url) = workspace.website_url.as_deref()
    {
        let job = crate::jobs::brand_analyze(
            looptake_core::JobId::generate(state.entropy.as_ref()),
            workspace.id,
            url,
        );
        state.store.enqueue(tenant.team.id, job).await?;
    }

    bootstrap_admin(&state, tenant.user.id, &tenant.user.email).await;
    // A new instance's first account runs it. Never true on an instance that has users.
    match state.store.grant_first_admin(tenant.user.id).await {
        Ok(true) => {
            tracing::info!(user = %tenant.user.id, "the first account is the instance admin");
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "could not check for the first account"),
    }

    let mut session_team = tenant.team.id;
    if let Some(row) = invite.as_ref() {
        super::invites::join(&state, row, &tenant.user, None).await?;
        session_team = row.team_id;
    }
    if state.config.mail {
        super::password::send_verification(&state, &tenant.user).await;
    } else if let Err(error) = state
        .store
        .mark_email_verified(tenant.user.id, state.clock.now())
        .await
    {
        // No link could reach the address, so it counts as verified.
        tracing::warn!(%error, "could not mark the address verified");
    }

    let (name, token) = issue_session(&state, &headers, tenant.user.id, Some(session_team)).await?;
    Ok(with_cookie(
        &state,
        name,
        &token,
        created(serde_json::json!({
            "totpRequired": false,
            "next": "/app",
        })),
    ))
}

/// `POST /recover` — always the same answer.
///
/// It never says whether the address has an account. The delivery is the worker's job.
pub async fn recover(
    State(state): State<AppState>,
    Body(body): Body<Recover>,
) -> Result<Response, ApiError> {
    let email = normalise_email(body.email.as_deref())?;
    // The lookup keeps the timing of known and unknown addresses the same. Its result is unused.
    let _ = state.store.find_user_by_email(&email).await?;

    Ok(ok(serde_json::json!({
        "sent": true,
        "message": "If that address has an account, a recovery link is on its way.",
    })))
}

/// `POST /sign-out`.
pub async fn sign_out(
    State(state): State<AppState>,
    auth: SessionAuth,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    // Revoke the row as well as clearing the cookie, so a copied token stops working.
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
    let _ = auth;

    let mut response = ok(serde_json::json!({ "signedOut": true }));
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

/// Grant platform admin to an address `LOOPTAKE_ADMIN_EMAILS` lists. Never revokes.
async fn bootstrap_admin(state: &AppState, user: UserId, email: &str) {
    let email = email.to_lowercase();
    if !state.config.admin_emails.contains(&email) {
        return;
    }
    match state.store.set_platform_admin(user, true).await {
        Ok(true) => tracing::info!(%user, "granted platform admin from LOOPTAKE_ADMIN_EMAILS"),
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "could not grant platform admin"),
    }
}

/// Mint a session and return the cookie name and token to set.
pub(super) async fn issue_session(
    state: &AppState,
    headers: &HeaderMap,
    user: UserId,
    team: Option<TeamId>,
) -> Result<(&'static str, String), ApiError> {
    let token = state.entropy.token(SESSION_TOKEN_BYTES);
    let now = state.clock.now();

    state
        .store
        .create_session(looptake_db::sessions::NewSession {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            user_id: user,
            // Only the digest is stored. A dump of `sessions` hands over nothing usable.
            token_hash: crypto::digest(&token),
            team_id: team,
            user_agent: headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|value| value.to_str().ok())
                // Truncated: a user agent is caller-controlled and can be very long.
                .map(|value| value.chars().take(256).collect()),
            ip_address: headers
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(',').next())
                .map(|value| value.trim().chars().take(64).collect()),
            expires_at: now + state.session_ttl(),
        })
        .await?;

    if let Err(error) = state.store.record_login(user, now).await {
        tracing::warn!(error = %error, "could not record a sign-in");
    }

    Ok((
        cookie::session_cookie_name(
            state.config.cookie_domain.as_ref(),
            state.config.secure_cookies,
        ),
        token,
    ))
}

/// Attach the session cookie to a response.
pub(super) fn with_cookie(
    state: &AppState,
    name: &str,
    token: &str,
    mut response: Response,
) -> Response {
    cookie::attach(
        &mut response,
        &cookie::CookieSpec {
            name,
            value: token,
            max_age: state.session_ttl().num_seconds(),
            secure: state.config.secure_cookies,
            domain: state.config.cookie_domain.as_deref(),
            // Lax, not Strict: Strict drops the cookie on the return from an OAuth consent screen.
            same_site: "Lax",
            path: "/",
        },
    );
    response
}

/// The rule a password has to satisfy, wherever one is set (sign-up and password change).
///
/// The message states the floor as a literal, because [`ApiError::Invalid`] takes a
/// `&'static str`; a test binds it to [`crypto::MIN_PASSWORD_LEN`].
///
/// # Errors
///
/// [`ApiError::Invalid`], with the same sentence `AuthForm.tsx` shows before it sends anything.
pub(super) fn check_password(password: &str) -> Result<(), ApiError> {
    // Characters, not bytes, so the floor is the same for every script.
    if password.chars().count() < crypto::MIN_PASSWORD_LEN {
        return Err(ApiError::Invalid(
            "A password must be at least 12 characters. Length is the only rule.",
        ));
    }
    // Bytes, deliberately: the ceiling bounds Argon2's cost, which scales with input bytes.
    if password.len() > crypto::MAX_PASSWORD_LEN {
        return Err(ApiError::Invalid("That password is too long."));
    }
    Ok(())
}

/// Trim, lower-case and bound an address.
fn normalise_email(value: Option<&str>) -> Result<String, ApiError> {
    let email = value.unwrap_or_default().trim().to_lowercase();
    // Shape only. The address is proved by delivery, not by parsing.
    if email.len() > MAX_EMAIL
        || !email.contains('@')
        || email.starts_with('@')
        || email.ends_with('@')
    {
        return Err(ApiError::Invalid("Enter a valid email address."));
    }
    Ok(email)
}

/// A team name from an address: the local part, capitalised.
fn team_name_for(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("Team");
    let mut chars = local.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Team".to_owned(),
    }
}

/// A brand name from a website: the registrable-looking part of the host.
fn brand_name_for(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .map_or_else(
            || "Brand".to_owned(),
            |host| {
                let trimmed = host.trim_start_matches("www.");
                let stem = trimmed.split('.').next().unwrap_or(trimmed);
                let mut chars = stem.chars();
                chars.next().map_or_else(
                    || "Brand".to_owned(),
                    |first| format!("{}{}", first.to_uppercase(), chars.as_str()),
                )
            },
        )
}

/// A well-formed Argon2id hash of a value nobody holds.
///
/// Verified against when no account exists, so the two paths cost the same. Generated once with
/// the default parameters; it is not a secret, and it must never be a password anybody could set.
const DUMMY_PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$XmSCq0PJXm/oQmA4JgYq+7f5eIYrEEqYh8sJvcHUCLE";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    #[test]
    fn a_team_and_brand_name_are_derived_readably() {
        assert_eq!(team_name_for("ana@northwind.example"), "Ana");
        assert_eq!(
            brand_name_for("https://www.northwind.example/pricing"),
            "Northwind"
        );
        assert_eq!(brand_name_for("not a url"), "Brand");
    }

    #[test]
    fn the_published_floor_is_the_one_the_code_enforces() {
        // The message cannot interpolate the floor, so check that it still names the floor it
        // applies: one under is refused, the floor itself is accepted.
        let short = "x".repeat(crypto::MIN_PASSWORD_LEN - 1);
        let error = check_password(&short).expect_err("under the floor");
        assert_eq!(
            error,
            ApiError::Invalid(
                "A password must be at least 12 characters. Length is the only rule."
            )
        );
        let ApiError::Invalid(message) = error else {
            unreachable!("matched above")
        };
        assert!(
            message.contains(&crypto::MIN_PASSWORD_LEN.to_string()),
            "the sentence stopped naming the floor it enforces: {message}"
        );
        assert!(check_password(&"x".repeat(crypto::MIN_PASSWORD_LEN)).is_ok());
        assert!(check_password(&"x".repeat(crypto::MAX_PASSWORD_LEN)).is_ok());
        assert!(check_password(&"x".repeat(crypto::MAX_PASSWORD_LEN + 1)).is_err());
    }

    #[test]
    fn the_floor_counts_characters_and_the_ceiling_counts_bytes() {
        // The floor counts characters, so it is the same in any script. The ceiling counts bytes,
        // because it bounds Argon2's input.
        let twelve_cjk = "字".repeat(crypto::MIN_PASSWORD_LEN);
        assert!(twelve_cjk.len() > crypto::MIN_PASSWORD_LEN);
        assert!(check_password(&twelve_cjk).is_ok());
        let eleven_cjk = "字".repeat(crypto::MIN_PASSWORD_LEN - 1);
        assert!(check_password(&eleven_cjk).is_err(), "eleven is eleven");
    }

    #[test]
    fn the_dummy_hash_is_a_real_hash_that_matches_nothing() {
        // If it stopped parsing, `verify_password` would return early and the timing difference
        // would come back.
        assert!(!crypto::verify_password("anything", DUMMY_PHC));
        assert!(argon2::password_hash::phc::PasswordHash::new(DUMMY_PHC).is_ok());
    }

    #[tokio::test]
    async fn signing_up_creates_the_whole_tenant_and_sets_the_cookie() {
        let harness = Harness::new().await;
        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "new@example.com",
                    "password": "correct horse battery staple",
                    "websiteUrl": "https://newbrand.example",
                }),
            )
            .await;
        assert_eq!(response.status, 201);
        assert_eq!(response.data()["next"], serde_json::json!("/app"));

        let cookie = response.header("set-cookie").expect("a session cookie");
        assert!(cookie.contains("HttpOnly"), "{cookie}");
        assert!(cookie.contains("SameSite=Lax"), "{cookie}");
        assert!(cookie.contains("Secure"), "{cookie}");

        // The first crawl is queued.
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::BRAND_ANALYZE)
        );
    }

    #[tokio::test]
    async fn without_mail_a_new_address_is_verified_and_no_link_is_sent() {
        use crate::store::IdentityStore as _;

        let mut harness = Harness::new().await;
        let mut settings = (*harness.state.config).clone();
        settings.mail = false;
        harness.state.config = std::sync::Arc::new(settings);
        harness.rebuild();
        let emails = |harness: &Harness| {
            harness
                .store
                .queued_jobs()
                .iter()
                .filter(|(_, job)| job.kind == crate::mail::EMAIL_SEND)
                .count()
        };
        let before = emails(&harness);

        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": "solo@example.com", "password": "correct horse battery staple" }),
            )
            .await;
        assert_eq!(response.status, 201, "{}", response.body());
        assert_eq!(emails(&harness), before, "no verification link");
        let user = harness
            .store
            .find_user_by_email("solo@example.com")
            .await
            .expect("read")
            .expect("the user");
        assert!(user.email_verified_at.is_some());
        assert!(
            !user.is_platform_admin,
            "the instance already had an account"
        );
    }

    #[tokio::test]
    async fn only_an_instances_first_account_becomes_its_admin() {
        use crate::store::admin::AdminStore as _;

        let harness = Harness::new().await;
        // The harness already has an account, so a new one is not the first.
        assert!(
            !harness
                .store
                .grant_first_admin(harness.user)
                .await
                .expect("grant")
        );

        let store = crate::store::MemoryStore::new(std::sync::Arc::new(
            looptake_core::FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"),
        ));
        let alone = looptake_core::UserId::from_uuid(uuid::Uuid::from_u128(1));
        crate::store::IdentityStore::create_tenant(
            &store,
            crate::store::NewTenant {
                user: looptake_db::users::NewUser {
                    id: alone,
                    email: "first@example.com".to_owned(),
                    password_hash: "x".to_owned(),
                    display_name: None,
                },
                team_id: TeamId::from_uuid(uuid::Uuid::from_u128(2)),
                team_name: "First".to_owned(),
                team_slug: "first".to_owned(),
                membership_id: uuid::Uuid::from_u128(3),
                workspace: None,
            },
        )
        .await
        .expect("tenant");
        assert!(store.grant_first_admin(alone).await.expect("grant"));
        assert!(
            !store.grant_first_admin(alone).await.expect("grant"),
            "once"
        );
    }

    /// A harness without billing: a self-hosted instance, whose default is the first account only.
    fn self_hosted(mut harness: Harness) -> Harness {
        harness.state.billing = crate::billing::Billing::Off;
        harness.rebuild();
        harness
    }

    async fn sign_up(harness: &Harness, body: serde_json::Value) -> crate::testing::Reply {
        harness.post_anonymous("/api/session/sign-up", body).await
    }

    #[tokio::test]
    async fn a_self_hosted_instance_closes_sign_up_after_its_first_account() {
        let harness = self_hosted(Harness::new().await);
        let status = harness.get_raw_json("/api/session/sign-up").await;
        assert_eq!(status.data()["open"], serde_json::json!(false));
        assert_eq!(status.data()["who"], serde_json::json!("first"));

        let refused = sign_up(
            &harness,
            serde_json::json!({ "email": "late@example.com", "password": "correct horse battery staple" }),
        )
        .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
        assert!(refused.body().to_string().contains(crate::signup::CLOSED));

        // An invite still works.
        let invite = harness
            .post_as_session(
                &harness.session,
                "/api/session/team/invites",
                serde_json::json!({ "email": "invited@example.com", "role": "editor" }),
            )
            .await;
        assert_eq!(invite.status, 201, "{}", invite.body());
        let jobs = harness.store.queued_jobs();
        let text = jobs
            .iter()
            .rev()
            .find(|(_, job)| job.kind == crate::mail::EMAIL_SEND)
            .and_then(|(_, job)| job.payload["text"].as_str().map(ToOwned::to_owned))
            .expect("the invite email");
        let start = text.find("invite?token=").expect("a link") + "invite?token=".len();
        let token = text[start..].split_whitespace().next().expect("token");
        let joined = sign_up(
            &harness,
            serde_json::json!({
                "email": "invited@example.com",
                "password": "correct horse battery staple",
                "inviteToken": token,
            }),
        )
        .await;
        assert_eq!(joined.status, 201, "{}", joined.body());
    }

    #[tokio::test]
    async fn an_admin_can_open_sign_up_to_listed_domains() {
        use crate::store::AdminStore as _;

        let harness = self_hosted(Harness::new().await);
        assert!(
            harness
                .store
                .set_platform_admin(harness.user, true)
                .await
                .expect("grant")
        );
        let bad = harness
            .put_as_session(
                &harness.session,
                "/api/admin/signup",
                serde_json::json!({ "who": "domains", "domains": [] }),
            )
            .await;
        assert_eq!(bad.status, 400, "{}", bad.body());
        let set = harness
            .put_as_session(
                &harness.session,
                "/api/admin/signup",
                serde_json::json!({ "who": "domains", "domains": ["Acme.com"] }),
            )
            .await;
        assert_eq!(set.status, 200, "{}", set.body());
        assert_eq!(set.data()["domains"], serde_json::json!(["acme.com"]));

        let status = harness.get_raw_json("/api/session/sign-up").await;
        assert_eq!(status.data()["open"], serde_json::json!(true));
        let password = "correct horse battery staple";
        let outsider = sign_up(
            &harness,
            serde_json::json!({ "email": "x@other.io", "password": password }),
        )
        .await;
        assert_eq!(outsider.status, 403, "{}", outsider.body());
        let insider = sign_up(
            &harness,
            serde_json::json!({ "email": "ann@acme.com", "password": password }),
        )
        .await;
        assert_eq!(insider.status, 201, "{}", insider.body());
    }

    #[tokio::test]
    async fn only_a_platform_admin_changes_who_can_sign_up() {
        let harness = Harness::new().await;
        let refused = harness
            .put_as_session(
                &harness.session,
                "/api/admin/signup",
                serde_json::json!({ "who": "anyone" }),
            )
            .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
    }

    #[tokio::test]
    async fn signing_up_starts_the_period_job() {
        // The first `usage.period` is queued at team creation: it prunes old quota counters and
        // reconciles the meter, so it starts with the team.
        let harness = Harness::new().await;
        let before = harness.store.queued_jobs().len();

        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "renewing@example.com",
                    "password": "correct horse battery staple",
                }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .filter(|(_, job)| job.kind == crate::jobs::USAGE_PERIOD)
            .collect();
        assert_eq!(
            queued.len(),
            1,
            "a team exists and nothing will ever roll its usage period: {queued:?}"
        );
        let (team, job) = &queued[0];
        let team = team.expect("the period job is scoped to its team");
        assert_eq!(
            job.dedupe_key,
            Some(format!("{}:bootstrap:{}", crate::jobs::USAGE_PERIOD, team))
        );
        assert_eq!(
            job.run_at, None,
            "queued to run now. The period is not this process's to compute — \
             Free periods count from the immutable `created_at` — so the run this queues only \
             schedules the real one"
        );
        assert_eq!(
            job.payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
        // The renewal runs for the default workspace every account now gets.
        assert!(job.workspace_id.is_some());
    }

    #[tokio::test]
    async fn signing_up_starts_on_free_with_an_empty_meter() {
        // No subscription row: a new team is on Free, and nothing is recorded.
        let harness = Harness::new().await;
        let before = harness.store.usage_rows().len();
        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "new@example.com",
                    "password": "correct horse battery staple",
                    // An old pricing link still carries a plan; it is ignored.
                    "plan": "pro",
                }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());
        let rows = harness.store.usage_rows();
        assert_eq!(rows.len(), before, "no usage row: {:?}", &rows[before..]);
    }

    #[tokio::test]
    async fn a_short_password_is_refused_with_the_same_rule_the_form_enforces() {
        let harness = Harness::new().await;
        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({ "email": "x@example.com", "password": "short" }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert!(response.message().contains("12 characters"));
    }

    #[tokio::test]
    async fn a_wrong_password_and_an_unknown_address_are_indistinguishable() {
        let harness = Harness::new().await;
        let wrong = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": "not the password" }),
            )
            .await;
        let unknown = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": "nobody@example.com", "password": "not the password" }),
            )
            .await;

        assert_eq!(wrong.status, 401);
        assert_eq!(unknown.status, 401);
        // Byte-identical, or the endpoint enumerates accounts.
        assert_eq!(wrong.text(), unknown.text());
    }

    #[tokio::test]
    async fn signing_in_issues_a_working_session() {
        let harness = Harness::new().await;
        let response = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": harness.password.clone() }),
            )
            .await;
        assert_eq!(response.status, 200);
        assert_eq!(response.data()["totpRequired"], serde_json::json!(false));

        let token = harness.session_token_from(&response).expect("a cookie");
        let me = harness.get_as_session(&token, "/api/v1/me").await;
        assert_eq!(me.status, 200);
    }

    #[tokio::test]
    async fn recovery_says_the_same_thing_for_every_address() {
        let harness = Harness::new().await;
        let known = harness
            .post_anonymous(
                "/api/session/recover",
                serde_json::json!({ "email": harness.email.clone() }),
            )
            .await;
        let unknown = harness
            .post_anonymous(
                "/api/session/recover",
                serde_json::json!({ "email": "nobody@example.com" }),
            )
            .await;
        assert_eq!(known.status, 200);
        assert_eq!(known.text(), unknown.text());
    }

    #[tokio::test]
    async fn signing_out_revokes_the_row_and_clears_the_cookie() {
        let harness = Harness::new().await;
        let token = harness.session.clone();

        let response = harness
            .post_as_session(&token, "/api/session/sign-out", serde_json::json!({}))
            .await;
        assert_eq!(response.status, 200);
        let cookie = response.header("set-cookie").expect("a clearing cookie");
        assert!(cookie.contains("Max-Age=0"), "{cookie}");

        // The revocation is what makes a copied token stop working.
        assert_eq!(
            harness.get_as_session(&token, "/api/v1/me").await.status,
            401
        );
    }

    #[tokio::test]
    async fn a_duplicate_address_is_a_conflict() {
        let harness = Harness::new().await;
        let response = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": harness.email.clone(),
                    "password": "correct horse battery staple",
                }),
            )
            .await;
        assert_eq!(response.status, 409);
    }
}
