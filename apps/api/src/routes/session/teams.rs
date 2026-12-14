//! `/teams` — the teams this person belongs to, and moving between them.
//!
//! [`switch`] checks membership of the target in the target's own scope; another team's id is a
//! `404`, not a `403`. Switching rewrites `sessions.team_id` in place: other sessions keep their
//! team, and membership is re-read on every request. Switching also accepts a standing invitation.
//! A person removed from their current team cannot reach this endpoint (the session gives 401).

use axum::extract::State;
use axum::response::Response;
use looptake_core::TeamId;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Id, SessionAuth};
use crate::routes::view;
use crate::state::AppState;

/// `GET /teams` — every team this person belongs to.
///
/// `N + 1` reads, bounded by `looptake_db::teams::members::MEMBERSHIP_LIMIT`. Not a join:
/// `teams` has forced tenant isolation, so each row is read inside its own scope.
pub async fn list(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let memberships = state.store.memberships(user).await?;

    let mut rows = Vec::with_capacity(memberships.len());
    for member in memberships {
        // Propagated, not skipped: `on delete cascade` means a missing team cannot exist, and
        // omitting it would hide a team the customer is in.
        let team = state.store.team(member.team_id).await?;
        rows.push(serde_json::json!({
            "id": team.id,
            "name": team.name,
            "role": member.role.as_str(),
            // As `GET /team` renders it, minus `deleted`: the reader is not a closed account.
            "status": if member.accepted_at.is_some() { "active" } else { "invited" },
            "joinedAt": member.accepted_at.map(view::stamp),
            // From the session, not `users.last_team_id`: the session scopes the next request.
            "current": team.id == auth.team,
        }));
    }

    Ok(ok(serde_json::json!({ "teams": rows })))
}

/// `POST /teams/{id}/switch` — act as another team from now on.
pub async fn switch(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(target): Id<TeamId>,
) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let session = auth.session.ok_or(ApiError::Unauthorized)?;

    // Membership, read in the target team's own scope. Not a member is a 404, so "no such team"
    // and "not yours" look the same.
    let member = state
        .store
        .membership(target, user)
        .await?
        .ok_or(ApiError::NotFound)?;

    // No invitation mail exists, so switching into the team is the acceptance. Unconditional:
    // the statement has `and accepted_at is null`, so a prior check would only add a race.
    let accepted = state
        .store
        .accept_membership(target, user, state.clock.now())
        .await?;

    // A session that vanished mid-request is a sign-out: 401, not 500.
    if !state.store.switch_team(session, user, target).await? {
        return Err(ApiError::Unauthorized);
    }

    let team = state.store.team(target).await?;
    Ok(ok(serde_json::json!({
        "id": team.id,
        "name": team.name,
        "role": member.role.as_str(),
        // True only on the switch that accepted an invitation, so the screen can say "joined".
        "accepted": accepted,
    })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;
    use looptake_core::UserId;
    use looptake_db::teams::members::{Role, TeamMember};
    use uuid::Uuid;

    /// Put `who` in the harness's second team, as an outstanding invitation.
    ///
    /// Seeded on the store: the invite route is admin-only inside the inviting team, and the
    /// harness's owner is not a member of the second one.
    fn invite_into_the_other_team(
        harness: &Harness,
        who: UserId,
        at: chrono::DateTime<chrono::Utc>,
    ) {
        harness.store.put_member(TeamMember {
            id: Uuid::from_u128(0x0192_4f5a_7c11_4d2e_9b3a_5f60_9911_2233),
            team_id: harness.other_team,
            user_id: who,
            role: Role::Admin,
            invited_by: None,
            invited_at: Some(at),
            accepted_at: None,
            workspace_ids: None,
            created_at: at,
        });
    }

    #[tokio::test]
    async fn a_person_invited_to_a_second_team_can_reach_it() {
        // An invited person can reach the other team.
        let harness = Harness::new().await;
        invite_into_the_other_team(&harness, harness.user, harness.state.clock.now());

        let listing = harness
            .get_as_session(&harness.session, "/api/session/teams")
            .await;
        assert_eq!(listing.status, 200);
        let teams = listing.data()["teams"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(teams.len(), 2, "{teams:?}");
        let other = teams
            .iter()
            .find(|row| row["id"] == serde_json::json!(harness.other_team))
            .expect("the invited team is listed");
        assert_eq!(other["name"], serde_json::json!("Someone Else"));
        assert_eq!(other["status"], serde_json::json!("invited"));
        assert_eq!(other["current"], serde_json::json!(false));
        assert_eq!(other["role"], serde_json::json!("admin"));

        let switch = harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(switch.status, 200);
        assert_eq!(switch.data()["name"], serde_json::json!("Someone Else"));

        // The next request on the same cookie is scoped to the other team.
        let after = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        assert_eq!(after.status, 200);
        assert_eq!(after.data()["id"], serde_json::json!(harness.other_team));
        assert_eq!(after.data()["yourRole"], serde_json::json!("admin"));
    }

    #[tokio::test]
    async fn switching_into_a_team_is_what_accepts_its_invitation() {
        // Arriving is the acceptance: `accepted_at` is written.
        let harness = Harness::new().await;
        invite_into_the_other_team(&harness, harness.user, harness.state.clock.now());

        let first = harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(first.data()["accepted"], serde_json::json!(true));

        let seat = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        let me = seat.data()["members"]
            .as_array()
            .expect("an array")
            .iter()
            .find(|row| row["id"] == serde_json::json!(harness.user))
            .expect("my seat")
            .clone();
        assert_eq!(me["status"], serde_json::json!("active"));

        // Switching back in does not re-stamp the join date (`and accepted_at is null`).
        let again = harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(again.status, 200);
        assert_eq!(again.data()["accepted"], serde_json::json!(false));
    }

    #[tokio::test]
    async fn the_landing_team_moves_with_the_session() {
        // `users.last_team_id` decides where a new session starts; checked through a real second
        // sign-in.
        let harness = Harness::new().await;
        invite_into_the_other_team(&harness, harness.user, harness.state.clock.now());
        harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;

        let signed_in = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({
                    "email": harness.email.clone(),
                    "password": harness.password.clone(),
                }),
            )
            .await;
        assert_eq!(signed_in.status, 200);
        let token = harness.session_token_from(&signed_in).expect("a cookie");
        let team = harness.get_as_session(&token, "/api/session/team").await;
        assert_eq!(team.data()["id"], serde_json::json!(harness.other_team));
    }

    #[tokio::test]
    async fn a_team_this_person_is_not_in_is_not_found_rather_than_forbidden() {
        // A tenant may not learn that another tenant's row exists, so this is a 404, not a 403.
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 404);

        // Nothing moved: the next request is still the same team.
        let after = harness
            .get_as_session(&harness.session, "/api/session/team")
            .await;
        assert_eq!(after.data()["id"], serde_json::json!(harness.team));
    }

    #[tokio::test]
    async fn the_listing_shows_this_person_and_never_a_colleague() {
        // `0042`'s policy admits only `user_id = looptake_current_user_id()`: another person's
        // membership must not appear in my list.
        let harness = Harness::new().await;
        invite_into_the_other_team(&harness, harness.admin_id(), harness.state.clock.now());

        let listing = harness
            .get_as_session(&harness.session, "/api/session/teams")
            .await;
        let teams = listing.data()["teams"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(teams.len(), 1, "{teams:?}");
        assert_eq!(teams[0]["id"], serde_json::json!(harness.team));
        assert_eq!(teams[0]["current"], serde_json::json!(true));
        assert_eq!(teams[0]["status"], serde_json::json!("active"));
    }

    #[tokio::test]
    async fn the_listing_stops_at_the_cap_and_breaks_ties_the_way_the_statement_does() {
        // `order by created_at, id limit 50`. All rows share an instant (Postgres `now()` is the
        // transaction timestamp), so without the `id` tiebreak the page would be unstable.
        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let limit = looptake_db::teams::members::MEMBERSHIP_LIMIT;
        let mut ids: Vec<uuid::Uuid> = Vec::new();
        for index in 0..(limit + 2) {
            let team = looptake_core::TeamId::from_uuid(Uuid::from_u128(
                0x0192_5000_0000_4000_8000_0000_0000_0000 + index as u128,
            ));
            harness.store.put_team(looptake_db::teams::Team {
                id: team,
                name: format!("Team {index}"),
                slug: format!("team-{index}"),
                deleted_at: None,
                created_at: now,
                updated_at: now,
            });
            let membership =
                Uuid::from_u128(0x0192_6000_0000_4000_8000_0000_0000_0000 + index as u128);
            ids.push(membership);
            harness.store.put_member(TeamMember {
                id: membership,
                team_id: team,
                user_id: harness.user,
                role: Role::Editor,
                invited_by: None,
                invited_at: Some(now),
                accepted_at: Some(now),
                workspace_ids: None,
                // The tie: the same instant as every other row.
                created_at: now,
            });
        }

        let listing = harness
            .get_as_session(&harness.session, "/api/session/teams")
            .await;
        let teams = listing.data()["teams"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(
            teams.len(),
            limit,
            "the cap is the statement's, not the fixture's"
        );

        // Ties break by membership id, so the two dropped rows are the two highest.
        ids.sort_unstable();
        let dropped: Vec<_> = ids.iter().rev().take(2).collect();
        let names: Vec<String> = teams
            .iter()
            .filter_map(|row| row["name"].as_str().map(str::to_owned))
            .collect();
        for id in dropped {
            let index = ids.iter().position(|value| value == id).expect("seeded");
            assert!(
                !names.contains(&format!("Team {index}")),
                "the row with the highest id must fall off the end: {names:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_switch_does_not_sign_the_other_tabs_out() {
        // A second session of the same person keeps its own team.
        let harness = Harness::new().await;
        invite_into_the_other_team(&harness, harness.user, harness.state.clock.now());
        let second = harness
            .post_anonymous(
                "/api/session/sign-in",
                serde_json::json!({
                    "email": harness.email.clone(),
                    "password": harness.password.clone(),
                }),
            )
            .await;
        let other_tab = harness.session_token_from(&second).expect("a cookie");

        harness
            .post_as_session(
                &harness.session,
                &format!("/api/session/teams/{}/switch", harness.other_team),
                serde_json::json!({}),
            )
            .await;

        let still_here = harness
            .get_as_session(&other_tab, "/api/session/team")
            .await;
        assert_eq!(still_here.status, 200);
        assert_eq!(still_here.data()["id"], serde_json::json!(harness.team));
    }
}
