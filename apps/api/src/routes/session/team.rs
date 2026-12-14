//! Team membership. Session-only, and role-gated in the direction the copy promises.
//!
//! Not on `/api/v1`: a key that could add a member could make itself an owner.
//! The last owner cannot be removed or demoted; this is the rule, the UI copy is a courtesy.

use axum::extract::State;
use axum::response::Response;
use looptake_core::UserId;
use looptake_db::teams::members::Role;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, Id, SessionAuth};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest team name.
const MAX_NAME: usize = 80;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rename {
    pub name: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetRole {
    pub role: Option<String>,
}

/// `GET /team`.
pub async fn show(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    let team = state.store.team(auth.team).await?;
    let members = state.store.members(auth.team).await?;

    Ok(ok(serde_json::json!({
        "id": team.id,
        "name": team.name,
        // The member's own id, so the screen can stop a self-lockout before sending.
        "youId": auth.user,
        "yourRole": auth.role.map(role_str),
        "seats": super::invites::seats(&state, auth.team).await?,
        "members": members.iter().map(|(member, user)| serde_json::json!({
            "id": member.user_id,
            "email": user.as_ref().map(|row| row.email.clone()),
            "name": user.as_ref().and_then(|row| row.display_name.clone()),
            "role": role_str(member.role),
            "workspaceIds": member.workspace_ids,
            // `invited` while the invitation is outstanding, `active` once signed in, `deleted` once the
            // account is closed. Closing an account never closes its teams, so the seat still counts and the
            // owner must see it to remove it.
            "status": member_status(member, user.as_ref()),
            "joinedAt": member.accepted_at.map(view::stamp),
            "lastActiveAt": user.as_ref().and_then(|row| row.last_login_at).map(view::stamp),
        })).collect::<Vec<_>>(),
    })))
}

/// `PATCH /team` — rename.
pub async fn rename(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<Rename>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required.",
        "`name` is too long.",
    )?;
    let slug = common::slugify(&name);
    let team = state.store.rename_team(auth.team, &name, &slug).await?;
    Ok(ok(serde_json::json!({ "id": team.id, "name": team.name })))
}

/// `PATCH /team/members/{id}`.
pub async fn set_role(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<UserId>,
    Body(body): Body<SetRole>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let role = parse_role(body.role.as_deref())?;
    if role == Role::Owner {
        auth.require_role(Role::Owner)?;
    }

    let current = state
        .store
        .membership(auth.team, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    // Demoting the last owner leaves a team nobody can pay for or add an owner back to.
    if current.role == Role::Owner
        && role != Role::Owner
        && state.store.owner_count(auth.team).await? <= 1
    {
        return Err(ApiError::Conflict(
            "A team needs at least one owner. Promote somebody else first.",
        ));
    }

    let member = state.store.set_member_role(auth.team, id, role).await?;
    Ok(ok(serde_json::json!({
        "id": member.user_id,
        "role": role_str(member.role),
    })))
}

/// `DELETE /team/members/{id}`.
pub async fn remove(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<UserId>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;

    let current = state
        .store
        .membership(auth.team, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if current.role == Role::Owner && state.store.owner_count(auth.team).await? <= 1 {
        return Err(ApiError::Conflict(
            "A team needs at least one owner. Promote somebody else first.",
        ));
    }
    // Leaving is allowed when somebody else can still run the team (checked above).
    state.store.remove_member(auth.team, id).await?;
    Ok(ok(serde_json::json!({ "id": id, "removed": true })))
}

fn parse_role(value: Option<&str>) -> Result<Role, ApiError> {
    super::invites::parse_role(value)
}

/// The wire string, from the one place that owns it.
const fn role_str(role: Role) -> &'static str {
    role.as_str()
}

/// What this seat is: `deleted`, `invited` or `active`.
///
/// Closed is checked first: a closed account still has `accepted_at`, and `active` would hide the
/// seat from the owner. `user` is `None` only for a row the read could not resolve, which nothing
/// writes; the seat is then judged on its own fields.
fn member_status(
    member: &looptake_db::teams::members::TeamMember,
    user: Option<&looptake_db::users::User>,
) -> &'static str {
    if user.is_some_and(|row| !row.is_active()) {
        return "deleted";
    }
    if member.accepted_at.is_some() {
        "active"
    } else {
        "invited"
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn the_team_screen_gets_everything_it_renders() {
        let harness = Harness::new().await;
        let response = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert!(data.get("plan").is_none(), "plans are gone");
        assert_eq!(data["yourRole"], serde_json::json!("owner"));
        assert_eq!(data["youId"], serde_json::json!(harness.user));
        let members = data["members"].as_array().expect("an array");
        assert!(members.iter().any(|row| row["role"] == "owner"));
        assert!(members.iter().all(|row| row["email"].is_string()));
    }

    #[tokio::test]
    async fn a_member_who_closed_their_account_stops_reading_as_active() {
        // A membership outlives the closed account it names; `active` would hide a seat that still
        // counts against the plan.
        use crate::store::IdentityStore as _;

        let harness = Harness::new().await;
        let before = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        let seat = |body: &crate::testing::Reply| {
            body.data()["members"]
                .as_array()
                .expect("an array")
                .iter()
                .find(|row| row["id"] == serde_json::json!(harness.admin_id()))
                .expect("the admin's seat")
                .clone()
        };
        assert_eq!(seat(&before)["status"], serde_json::json!("active"));

        assert!(
            harness
                .store
                .close_account(harness.admin_id(), harness.state.clock.now())
                .await
                .expect("the closure runs")
        );

        let after = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        assert_eq!(seat(&after)["status"], serde_json::json!("deleted"));
        // The row is still there to be removed.
        assert_eq!(
            harness
                .delete_as_session(
                    &harness.session,
                    &format!("/api/session/team/members/{}", harness.admin_id()),
                )
                .await
                .status,
            200
        );
    }

    #[tokio::test]
    async fn the_last_owner_cannot_be_demoted_or_removed() {
        let harness = Harness::new().await;
        let path = format!("/api/session/team/members/{}", harness.user);

        let demoted = harness
            .patch_as_session(
                &harness.session,
                &path,
                serde_json::json!({ "role": "member" }),
            )
            .await;
        assert_eq!(demoted.status, 409);
        assert!(demoted.message().contains("at least one owner"));

        let removed = harness.delete_as_session(&harness.session, &path).await;
        assert_eq!(removed.status, 409);
    }

    #[tokio::test]
    async fn an_admin_cannot_make_an_owner() {
        let harness = Harness::new().await;
        let admin = harness.admin_session();
        let response = harness
            .post_as_session(
                &admin,
                "/api/session/team/invites",
                serde_json::json!({ "email": "new@example.com", "role": "owner" }),
            )
            .await;
        assert_eq!(response.status, 403);
    }

    #[tokio::test]
    async fn a_member_cannot_invite_anybody() {
        let harness = Harness::new().await;
        let member = harness.member_session();
        let response = harness
            .post_as_session(
                &member,
                "/api/session/team/invites",
                serde_json::json!({ "email": "someone@example.com", "role": "editor" }),
            )
            .await;
        assert_eq!(response.status, 403);
    }

    #[tokio::test]
    async fn renaming_takes_and_a_blank_name_does_not() {
        let harness = Harness::new().await;
        let renamed = harness
            .patch_as_session(
                &harness.session,
                "/api/session/team",
                serde_json::json!({ "name": "Northwind Labs" }),
            )
            .await;
        assert_eq!(renamed.status, 200);
        assert_eq!(renamed.data()["name"], serde_json::json!("Northwind Labs"));

        let blank = harness
            .patch_as_session(
                &harness.session,
                "/api/session/team",
                serde_json::json!({ "name": "   " }),
            )
            .await;
        assert_eq!(blank.status, 400);
    }
}
