//! Team invitations by email.
//!
//! The token is `<team id as 32 hex><random>`, so the lookup runs in the team's scope. Only its
//! digest is stored. It works for 7 days and once.

use std::str::FromStr as _;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::Duration;
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::invitations::{Invitation, NewInvitation};
use looptake_db::teams::members::Role;
use looptake_providers::email::templates;
use uuid::Uuid;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, SessionAuth};
use crate::routes::view;
use crate::state::AppState;

/// How long an invitation link works.
pub const INVITE_DAYS: i64 = 7;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewInvite {
    pub email: Option<String>,
    pub role: Option<String>,
    /// `null` or absent for every workspace.
    pub workspace_ids: Option<Vec<WorkspaceId>>,
}

/// Parse a role, accepting the old name `member`.
pub(crate) fn parse_role(value: Option<&str>) -> Result<Role, ApiError> {
    match value {
        None => Ok(Role::Editor),
        Some(value) => Role::from_str(value).map_err(|_| {
            ApiError::Invalid(
                "`role` must be owner, admin, editor, client, reviewer or contributor.",
            )
        }),
    }
}

/// Check a workspace list names this team's workspaces. An empty list is refused.
pub(crate) async fn checked_workspaces(
    state: &AppState,
    team: TeamId,
    ids: Option<Vec<WorkspaceId>>,
) -> Result<Option<Vec<WorkspaceId>>, ApiError> {
    let Some(mut ids) = ids else {
        return Ok(None);
    };
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Err(ApiError::Invalid(
            "`workspaceIds` must name at least one workspace, or be null for all.",
        ));
    }
    let owned = state.store.workspaces(team).await?;
    if ids.iter().any(|id| !owned.iter().any(|row| row.id == *id)) {
        return Err(ApiError::Invalid(
            "`workspaceIds` names a workspace this team does not have.",
        ));
    }
    Ok(Some(ids))
}

fn mint(state: &AppState, team: TeamId) -> (String, Vec<u8>) {
    let token = format!("{}{}", team.as_uuid().simple(), state.entropy.token(24));
    let digest = crate::crypto::digest(&token);
    (token, digest)
}

fn team_of(token: &str) -> Result<TeamId, ApiError> {
    token
        .get(..32)
        .and_then(|hex| Uuid::parse_str(hex).ok())
        .map(TeamId::from_uuid)
        .ok_or(ApiError::NotFound)
}

fn invite_view(row: &Invitation, now: chrono::DateTime<chrono::Utc>) -> serde_json::Value {
    serde_json::json!({
        "id": row.id,
        "email": row.email,
        "role": row.role.as_str(),
        "workspaceIds": row.workspace_ids,
        "expiresAt": view::stamp(row.expires_at),
        "expired": row.expires_at <= now,
        "lastSentAt": view::stamp(row.last_sent_at),
    })
}

/// Seats in use (members plus open invitations) and the plan's seats (`null` with billing off).
pub(crate) async fn seats(state: &AppState, team: TeamId) -> Result<serde_json::Value, ApiError> {
    let (used, limit) = seat_count(state, team).await?;
    Ok(serde_json::json!({ "used": used, "limit": limit }))
}

async fn seat_count(state: &AppState, team: TeamId) -> Result<(i64, Option<u32>), ApiError> {
    let members = state.store.members(team).await?.len();
    let open = state
        .store
        .count_open_invitations(team, state.clock.now())
        .await?;
    let used = i64::try_from(members).unwrap_or(i64::MAX) + open;
    let limit = crate::routes::common::allowance(state, team).await?.seats();
    Ok((used, limit))
}

async fn has_free_seat(state: &AppState, team: TeamId) -> Result<bool, ApiError> {
    let (used, limit) = seat_count(state, team).await?;
    Ok(limit.is_none_or(|limit| used < i64::from(limit)))
}

/// Mail the invite. The link is the answer too, for an admin to pass on, when this instance sends
/// no mail; never otherwise, so a link only ever reaches the invited address.
async fn send_invite(
    state: &AppState,
    auth: &SessionAuth,
    email: &str,
    role: Role,
    token: &str,
) -> Result<Option<String>, ApiError> {
    let url = crate::mail::link(state, &format!("/app/invite?token={token}"));
    if !state.config.mail {
        return Ok(Some(url));
    }
    let team = state.store.team(auth.team).await?;
    let inviter = match auth.user {
        Some(user) => state.store.find_user(user).await?.map_or_else(
            || "A teammate".to_owned(),
            |row| row.display_name.unwrap_or(row.email),
        ),
        None => "A teammate".to_owned(),
    };
    let sender = crate::mail::sender(state, auth.team).await;
    let message = templates::invite(email, &sender, &team.name, &inviter, role.as_str(), &url);
    crate::mail::send(state, &message).await;
    Ok(None)
}

/// An invite as the API shows it, with the link when [`send_invite`] gave one.
fn with_link(mut view: serde_json::Value, link: Option<String>) -> serde_json::Value {
    if let (Some(link), Some(fields)) = (link, view.as_object_mut()) {
        fields.insert("link".to_owned(), serde_json::Value::String(link));
    }
    view
}

/// `GET /team/invites`.
pub async fn list(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let now = state.clock.now();
    let rows = state.store.invitations(auth.team).await?;
    Ok(ok(serde_json::json!({
        "invites": rows.iter().map(|row| invite_view(row, now)).collect::<Vec<_>>(),
        "seats": seats(&state, auth.team).await?,
    })))
}

/// `POST /team/invites`.
pub async fn create(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<NewInvite>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let email = body
        .email
        .as_deref()
        .map(|value| value.trim().to_lowercase())
        .filter(|value| looptake_providers::looks_like_address(value) && value.len() <= 254)
        .ok_or(ApiError::Invalid("Enter a valid email address."))?;
    let role = parse_role(body.role.as_deref())?;
    if role == Role::Owner {
        auth.require_role(Role::Owner)?;
    }
    let workspaces = checked_workspaces(&state, auth.team, body.workspace_ids).await?;

    if let Some(user) = state.store.find_user_by_email(&email).await?
        && state.store.membership(auth.team, user.id).await?.is_some()
    {
        return Err(ApiError::Conflict("That person is already on this team."));
    }
    if !has_free_seat(&state, auth.team).await? {
        return Err(ApiError::QuotaLimit(
            "Every seat is taken. Remove a member to invite another.",
        ));
    }

    let now = state.clock.now();
    let (token, digest) = mint(&state, auth.team);
    let row = state
        .store
        .create_invitation(
            auth.team,
            NewInvitation {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                email: email.clone(),
                role,
                workspace_ids: workspaces,
                token_hash: digest,
                invited_by: auth.user,
                expires_at: now + Duration::days(INVITE_DAYS),
                sent_at: now,
            },
        )
        .await
        .map_err(|error| match error {
            looptake_db::DbError::Conflict { .. } => {
                ApiError::Conflict("That address already has an open invite. Resend it instead.")
            }
            other => other.into(),
        })?;
    let link = send_invite(&state, &auth, &email, role, &token).await?;
    Ok(created(with_link(invite_view(&row, now), link)))
}

/// `POST /team/invites/{id}/resend` — a new link, a new 7 days.
pub async fn resend(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let now = state.clock.now();
    let (token, digest) = mint(&state, auth.team);
    let row = state
        .store
        .reissue_invitation(
            auth.team,
            id,
            &digest,
            now + Duration::days(INVITE_DAYS),
            now,
        )
        .await?;
    let link = send_invite(&state, &auth, &row.email, row.role, &token).await?;
    Ok(ok(with_link(invite_view(&row, now), link)))
}

/// `DELETE /team/invites/{id}`.
pub async fn revoke(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let row = state
        .store
        .revoke_invitation(auth.team, id, state.clock.now())
        .await?;
    Ok(ok(serde_json::json!({ "id": row.id, "revoked": true })))
}

/// An open invitation behind a token, or `NotFound`.
pub(crate) async fn open_invitation(state: &AppState, token: &str) -> Result<Invitation, ApiError> {
    let team = team_of(token)?;
    let row = state
        .store
        .invitation_by_token(team, &crate::crypto::digest(token))
        .await
        .map_err(|_| ApiError::NotFound)?
        .filter(|row| row.is_open(state.clock.now()))
        .ok_or(ApiError::NotFound)?;
    Ok(row)
}

/// `GET /invites/{token}` — what the invite page shows before anyone signs in.
pub async fn preview(
    State(state): State<AppState>,
    Id(token): Id<String>,
) -> Result<Response, ApiError> {
    let row = open_invitation(&state, &token).await?;
    let team = state.store.team(row.team_id).await?;
    Ok(ok(serde_json::json!({
        "team": team.name,
        "email": row.email,
        "role": row.role.as_str(),
        "expiresAt": view::stamp(row.expires_at),
        "branding": crate::mail::public_branding(&state, row.team_id).await,
    })))
}

/// Join the team behind an open invitation, as `user`, and point `session` at it.
pub(crate) async fn join(
    state: &AppState,
    row: &Invitation,
    user: &looptake_db::users::User,
    session: Option<Uuid>,
) -> Result<(), ApiError> {
    if user.email.to_lowercase() != row.email.to_lowercase() {
        return Err(ApiError::Conflict(
            "This invite is for a different email address. Sign in with that address.",
        ));
    }
    let now = state.clock.now();
    state
        .store
        .accept_invitation(
            row.team_id,
            row.id,
            looptake_core::uuid_v4(state.entropy.as_ref()),
            user.id,
            now,
        )
        .await
        .map_err(|error| match error {
            looptake_db::DbError::Conflict { .. } => {
                ApiError::Conflict("You are already on this team.")
            }
            looptake_db::DbError::NotFound => ApiError::NotFound,
            other => other.into(),
        })?;
    if let Some(session) = session {
        state
            .store
            .switch_team(session, user.id, row.team_id)
            .await?;
    }
    Ok(())
}

/// `POST /invites/{token}/accept`, signed in as the invited address.
pub async fn accept(
    State(state): State<AppState>,
    auth: SessionAuth,
    _headers: HeaderMap,
    Id(token): Id<String>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let row = open_invitation(&state, &token).await?;
    join(&state, &row, &user, auth.session).await?;
    let team = state.store.team(row.team_id).await?;
    Ok(ok(serde_json::json!({
        "teamId": team.id,
        "team": team.name,
        "role": row.role.as_str(),
        "next": "/app",
    })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    /// The token out of the last queued invite email.
    fn last_link(harness: &Harness, marker: &str) -> String {
        let jobs = harness.store.queued_jobs();
        let (team, job) = jobs
            .iter()
            .rev()
            .find(|(_, job)| job.kind == "email.send")
            .expect("an email was queued");
        assert!(team.is_none(), "email jobs belong to no team");
        let text = job.payload["text"].as_str().expect("a text body");
        let start = text.find(marker).expect("the link") + marker.len();
        text[start..]
            .split_whitespace()
            .next()
            .expect("a token")
            .to_owned()
    }

    async fn invite(harness: &Harness, body: serde_json::Value) -> crate::testing::Reply {
        harness
            .post_as_session(&harness.session, "/api/session/team/invites", body)
            .await
    }

    #[tokio::test]
    async fn a_new_person_signs_up_from_an_invite_and_lands_in_the_team() {
        let harness = Harness::new().await;
        let sent = invite(
            &harness,
            serde_json::json!({
                "email": "Client@Acme.example",
                "role": "client",
                "workspaceIds": [harness.workspace],
            }),
        )
        .await;
        assert_eq!(sent.status, 201, "{}", sent.body());
        assert_eq!(
            sent.data()["email"],
            serde_json::json!("client@acme.example")
        );
        let token = last_link(&harness, "invite?token=");

        let preview = harness
            .get_raw_json(&format!("/api/session/invites/{token}"))
            .await;
        assert_eq!(preview.status, 200, "{}", preview.body());
        assert_eq!(preview.data()["role"], serde_json::json!("client"));

        let joined = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "client@acme.example",
                    "password": "correct horse battery staple",
                    "inviteToken": token,
                }),
            )
            .await;
        assert_eq!(joined.status, 201, "{}", joined.body());
        let session = harness.session_token_from(&joined).expect("a session");
        let team = harness.get_as_session(&session, "/api/session/team").await;
        assert_eq!(team.data()["id"], serde_json::json!(harness.team));
        assert_eq!(team.data()["yourRole"], serde_json::json!("client"));

        // Spent.
        let again = harness
            .get_raw_json(&format!("/api/session/invites/{token}"))
            .await;
        assert_eq!(again.status, 404);

        // A client reaches only its workspace and cannot generate.
        let listed = harness.get_as_session(&session, "/api/v1/workspaces").await;
        let ids: Vec<_> = listed
            .data()
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(ids, vec![serde_json::json!(harness.workspace)]);
        let other = harness
            .get_as_session(
                &session,
                &format!("/api/v1/workspaces/{}/brand-kit", harness.bare_workspace),
            )
            .await;
        assert_eq!(other.status, 404);
        let generate = harness
            .post_as_session(
                &session,
                "/api/v1/generations",
                serde_json::json!({ "count": 1, "workspaceId": harness.workspace }),
            )
            .await;
        assert_eq!(generate.status, 403, "{}", generate.body());
    }

    #[tokio::test]
    async fn an_existing_account_accepts_with_its_own_session() {
        let harness = Harness::new().await;
        let signed_up = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "freelancer@example.com",
                    "password": "correct horse battery staple",
                }),
            )
            .await;
        let session = harness.session_token_from(&signed_up).expect("a session");
        invite(
            &harness,
            serde_json::json!({ "email": "freelancer@example.com" }),
        )
        .await;
        let token = last_link(&harness, "invite?token=");

        let accepted = harness
            .post_as_session(
                &session,
                &format!("/api/session/invites/{token}/accept"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(accepted.status, 200, "{}", accepted.body());
        let team = harness.get_as_session(&session, "/api/session/team").await;
        assert_eq!(team.data()["id"], serde_json::json!(harness.team));
        assert_eq!(team.data()["yourRole"], serde_json::json!("editor"));
    }

    #[tokio::test]
    async fn an_invite_for_someone_else_is_refused() {
        let harness = Harness::new().await;
        invite(&harness, serde_json::json!({ "email": "a@example.com" })).await;
        let token = last_link(&harness, "invite?token=");
        let refused = harness
            .post_anonymous(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": "b@example.com",
                    "password": "correct horse battery staple",
                    "inviteToken": token,
                }),
            )
            .await;
        assert_eq!(refused.status, 409);
    }

    #[tokio::test]
    async fn resend_rotates_the_link_and_revoke_kills_it() {
        let harness = Harness::new().await;
        let sent = invite(&harness, serde_json::json!({ "email": "a@example.com" })).await;
        let id = sent.data()["id"].as_str().expect("an id").to_owned();
        let first = last_link(&harness, "invite?token=");

        let duplicate = invite(&harness, serde_json::json!({ "email": "a@example.com" })).await;
        assert_eq!(duplicate.status, 409);

        let resent = harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/team/invites/{id}/resend"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(resent.status, 200, "{}", resent.body());
        let second = last_link(&harness, "invite?token=");
        assert_ne!(first, second);
        assert_eq!(
            harness
                .get_raw_json(&format!("/api/session/invites/{first}"))
                .await
                .status,
            404
        );

        let listed = harness
            .get_as_session(&harness.session, "/api/session/team/invites")
            .await;
        assert_eq!(listed.data()["invites"].as_array().map(Vec::len), Some(1));

        let revoked = harness
            .delete_as_session(&harness.session, &format!("/api/session/team/invites/{id}"))
            .await;
        assert_eq!(revoked.status, 200);
        assert_eq!(
            harness
                .get_raw_json(&format!("/api/session/invites/{second}"))
                .await
                .status,
            404
        );
    }

    #[tokio::test]
    async fn an_editor_or_a_client_cannot_invite() {
        let harness = Harness::new().await;
        for session in [harness.member_session(), harness.reviewer_session()] {
            let refused = harness
                .post_as_session(
                    &session,
                    "/api/session/team/invites",
                    serde_json::json!({ "email": "x@example.com" }),
                )
                .await;
            assert_eq!(refused.status, 403);
        }
    }

    #[tokio::test]
    async fn a_full_team_takes_no_more_invites() {
        let harness = Harness::new().await;
        // Fill every seat: the harness seeds five members.
        let seats =
            usize::try_from(harness.allowance().await.seats().expect("a plan")).expect("seats fit");
        for index in 5..seats {
            harness
                .store
                .put_member(looptake_db::teams::members::TeamMember {
                    id: uuid::Uuid::from_u128(0x5ea7_0000 + index as u128),
                    team_id: harness.team,
                    user_id: looptake_core::UserId::from_uuid(uuid::Uuid::from_u128(
                        0x5ea7_1000 + index as u128,
                    )),
                    role: looptake_db::teams::members::Role::Editor,
                    invited_by: None,
                    invited_at: None,
                    accepted_at: Some(looptake_core::Clock::now(harness.clock.as_ref())),
                    workspace_ids: None,
                    created_at: looptake_core::Clock::now(harness.clock.as_ref()),
                });
        }
        let refused = harness
            .post_as_session(
                &harness.session,
                "/api/session/team/invites",
                serde_json::json!({ "email": "x@example.com" }),
            )
            .await;
        assert_eq!(refused.error_type().as_deref(), Some("quota_exceeded"));
    }

    #[tokio::test]
    async fn an_invite_expires_after_a_week() {
        let harness = Harness::new().await;
        invite(&harness, serde_json::json!({ "email": "late@example.com" })).await;
        let token = last_link(&harness, "invite?token=");
        harness
            .clock
            .advance(chrono::TimeDelta::days(super::INVITE_DAYS) + chrono::TimeDelta::minutes(1));
        assert_eq!(
            harness
                .get_raw_json(&format!("/api/session/invites/{token}"))
                .await
                .status,
            404
        );
    }
}
