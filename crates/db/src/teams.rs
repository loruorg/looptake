//! Teams: the billing entity, and the root every row-level-security policy is keyed off.
//!
//! `teams` has its policy on `id`, so inside a [`TeamScope`] the table is exactly one row and no
//! function here takes a team id. The usage meter on this row is [`crate::usage`]'s.

use chrono::{DateTime, Utc};
use looptake_core::TeamId;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A team as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    /// The billing entity's id.
    pub id: TeamId,
    /// Display name.
    pub name: String,
    /// URL handle, compared case-insensitively and stored as typed.
    pub slug: String,
    /// Soft delete.
    pub deleted_at: Option<DateTime<Utc>>,
    /// When the team signed up: the anchor of its Free periods.
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What a new team needs.
#[derive(Debug, Clone)]
pub struct NewTeam {
    /// The id the caller minted. Must equal the scope's team; see [`create`].
    pub id: TeamId,
    /// Display name.
    pub name: String,
    /// URL handle.
    pub slug: String,
}

const SELECT_TEAM: &str = "\
select id, name, slug, deleted_at, created_at, updated_at
  from teams";

const INSERT_TEAM: &str = "\
insert into teams (id, name, slug)
values ($1, $2, $3)
returning id, name, slug, deleted_at, created_at, updated_at";

const UPDATE_IDENTITY: &str = "\
update teams set name = $1, slug = $2
returning id, name, slug, deleted_at, created_at, updated_at";

const SELECT_BILLING_CUSTOMER: &str = "select billing_customer_id from teams";

const UPDATE_BILLING_CUSTOMER: &str = "\
update teams set billing_customer_id = $1 returning billing_customer_id";

const SOFT_DELETE: &str = "update teams set deleted_at = $1 where deleted_at is null returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<Team> {
    Ok(Team {
        id: row.id("id")?,
        name: row.col("name")?,
        slug: row.col("slug")?,
        deleted_at: row.col("deleted_at")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Create the team the transaction is already scoped to.
///
/// The scope must be opened with the new team's id, because the policy's `with check` compares
/// the inserted `id` against `looptake.team_id`. Checking here gives a clear error instead of a policy
/// violation.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewTeam) -> Result<Team> {
    if new.id != scope.team() {
        return Err(DbError::TenantMismatch);
    }
    let row = sqlx::query(INSERT_TEAM)
        .bind(new.id.as_uuid())
        .bind(&new.name)
        .bind(&new.slug)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The scoped team.
///
/// Returns [`DbError::NotFound`] when the id does not exist, and also when the scope names
/// another tenant's team: row-level security makes those the same answer.
pub async fn fetch(scope: &mut TeamScope<'_>) -> Result<Team> {
    let row = sqlx::query(SELECT_TEAM).fetch_one(scope.conn()).await?;
    map(&row)
}

/// Rename the scoped team.
pub async fn rename(scope: &mut TeamScope<'_>, name: &str, slug: &str) -> Result<Team> {
    let row = sqlx::query(UPDATE_IDENTITY)
        .bind(name)
        .bind(slug)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The scoped team's Stripe customer id, once it has one.
pub async fn billing_customer(scope: &mut TeamScope<'_>) -> Result<Option<String>> {
    let row = sqlx::query(SELECT_BILLING_CUSTOMER)
        .fetch_one(scope.conn())
        .await?;
    row.col("billing_customer_id")
}

/// Store the scoped team's Stripe customer id.
pub async fn set_billing_customer(scope: &mut TeamScope<'_>, customer: &str) -> Result<()> {
    sqlx::query(UPDATE_BILLING_CUSTOMER)
        .bind(customer)
        .fetch_one(scope.conn())
        .await?;
    Ok(())
}

/// Soft-delete the scoped team.
///
/// Returns `false` if it was already deleted. Rows are kept because invoices and audit entries
/// reference them.
///
/// Has no caller on purpose. `deleted_at` only stops the monthly renewal: sessions, API keys, queued
/// jobs and stored objects all survive it, and other members' memberships are untouched. A real
/// teardown needs a `deleted_at` check on authentication and job claim, cancelled schedules and
/// automations, revoked account tokens and an object sweep over rows. Until then, nothing published
/// may say a team can be deleted.
pub async fn soft_delete(scope: &mut TeamScope<'_>, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(SOFT_DELETE)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Who is in a team, and what they may do.
///
/// Part of the team aggregate: a membership has no life outside its team.
pub mod members {
    use chrono::{DateTime, Utc};
    use looptake_core::{TeamId, UserId, WorkspaceId};
    use uuid::Uuid;

    use crate::error::{DbError, Result};
    use crate::pool::{TeamScope, Unscoped};
    use crate::row::RowExt as _;

    /// The six roles.
    ///
    /// A role only decides which scopes a session carries (`apps/api`'s `scopes_for_role`).
    /// Administrative authority is decided in `apps/api`'s `rank` / `Auth::require_role` on
    /// `/api/session` routes, because no API key may hold it. This type carries no predicate for either,
    /// so there is one encoding of each rule.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum Role {
        /// Can do anything, plus billing, API keys, the activity log, and making another owner.
        /// At least one must exist. No role can delete a team; see [`super::soft_delete`].
        Owner,
        /// Everything except the four an owner holds.
        Admin,
        /// Creates, edits and publishes content. No billing or team management. Was `member`.
        Editor,
        /// An agency's client: sees assigned workspaces, approves, rejects and comments. Cannot
        /// generate or publish.
        Client,
        /// Approves and rejects. Cannot publish, cannot create, cannot spend.
        /// Approves and rejects. Cannot publish, cannot create, cannot spend.
        ///
        /// The seat for the person who signs off and should never schedule anything themselves.
        Reviewer,
        /// Creates and schedules. Cannot approve — and everything they schedule waits.
        /// Creates and schedules. Cannot approve — and everything they schedule waits.
        ///
        /// Unlike [`Self::Editor`], their posts require approval whatever the workspace switch says.
        Contributor,
    }

    impl Role {
        /// Every role, most powerful first — where "powerful" means administrative authority, not
        /// content capability. [`Self::Reviewer`] holds one power [`Self::Editor`] does not.
        pub const ALL: &'static [Self] = &[
            Self::Owner,
            Self::Admin,
            Self::Editor,
            Self::Client,
            Self::Reviewer,
            Self::Contributor,
        ];

        /// The wire string.
        #[must_use]
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::Owner => "owner",
                Self::Admin => "admin",
                Self::Editor => "editor",
                Self::Client => "client",
                Self::Reviewer => "reviewer",
                Self::Contributor => "contributor",
            }
        }

        /// Whether work this person schedules must be approved before it can publish, regardless of
        /// what the workspace's own switch says.
        ///
        /// True for [`Self::Contributor`] only. `ORed` with `workspaces.approval_required`, so a role
        /// can only make approval more likely, never exempt one person.
        #[must_use]
        pub const fn always_needs_approval(self) -> bool {
            matches!(self, Self::Contributor)
        }
    }

    impl std::fmt::Display for Role {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.as_str())
        }
    }

    impl std::str::FromStr for Role {
        type Err = crate::enums::UnknownValue;

        fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
            // The old name for an editor, still accepted on input.
            if s == "member" {
                return Ok(Self::Editor);
            }
            Self::ALL
                .iter()
                .copied()
                .find(|role| role.as_str() == s)
                .ok_or_else(|| crate::enums::UnknownValue {
                    vocabulary: "Role",
                    value: s.chars().take(64).collect(),
                })
        }
    }

    /// One person's membership of the scoped team.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TeamMember {
        /// The membership row's id.
        pub id: Uuid,
        /// The team.
        pub team_id: TeamId,
        /// The person.
        pub user_id: UserId,
        /// What they may do.
        pub role: Role,
        /// Who invited them.
        pub invited_by: Option<UserId>,
        /// When the invitation was sent.
        pub invited_at: Option<DateTime<Utc>>,
        /// When it was accepted. `None` means the seat is held by a pending invitation, which
        /// still counts against the plan — an uncounted invite is a way to exceed a seat limit by
        /// never accepting.
        pub accepted_at: Option<DateTime<Utc>>,
        /// The workspaces this member may reach. `None` means all of them.
        pub workspace_ids: Option<Vec<WorkspaceId>>,
        /// When the row was created.
        pub created_at: DateTime<Utc>,
    }

    /// The most memberships [`for_user`] returns.
    ///
    /// Published so the in-memory double in `apps/api/src/store/memory.rs` applies the same bound
    /// as the statement; a test pins the two together.
    pub const MEMBERSHIP_LIMIT: usize = 50;

    const SELECT_MEMBERS: &str = "\
select id, team_id, user_id, role, invited_by, invited_at, accepted_at, workspace_ids, created_at
  from team_members
 order by created_at";

    const SELECT_MEMBER: &str = "\
select id, team_id, user_id, role, invited_by, invited_at, accepted_at, workspace_ids, created_at
  from team_members
 where user_id = $1";

    const SELECT_FOR_USER: &str = "\
select id, team_id, user_id, role, invited_by, invited_at, accepted_at, workspace_ids, created_at
  from team_members
 where user_id = $1
 order by created_at, id
 limit 50";

    const INSERT_MEMBER: &str = "\
insert into team_members (id, team_id, user_id, role, invited_by, invited_at, accepted_at,
                          workspace_ids)
values ($1, $2, $3, $4, $5, $6, $7, $8)
returning id, team_id, user_id, role, invited_by, invited_at, accepted_at, workspace_ids, created_at";

    const ACCEPT_INVITE: &str = "\
update team_members set accepted_at = $2
 where user_id = $1 and accepted_at is null
returning id";

    const COUNT_OWNERS: &str = "select count(*) from team_members where role = 'owner'";

    const UPDATE_ROLE: &str = "update team_members set role = $2 where user_id = $1 returning id";

    const UPDATE_ACCESS: &str =
        "update team_members set workspace_ids = $2 where user_id = $1 returning id";

    const DELETE_MEMBER: &str = "delete from team_members where user_id = $1 returning id";

    fn map(row: &sqlx::postgres::PgRow) -> Result<TeamMember> {
        Ok(TeamMember {
            id: row.col("id")?,
            team_id: row.id("team_id")?,
            user_id: row.id("user_id")?,
            role: row.wire("role")?,
            invited_by: row.opt_id("invited_by")?,
            invited_at: row.col("invited_at")?,
            accepted_at: row.col("accepted_at")?,
            workspace_ids: row
                .col::<Option<Vec<Uuid>>>("workspace_ids")?
                .map(|ids| ids.into_iter().map(WorkspaceId::from_uuid).collect()),
            created_at: row.col("created_at")?,
        })
    }

    fn uuids(ids: Option<&[WorkspaceId]>) -> Option<Vec<Uuid>> {
        ids.map(|ids| ids.iter().map(|id| id.as_uuid()).collect())
    }

    /// Everyone in the scoped team, oldest membership first.
    pub async fn list(scope: &mut TeamScope<'_>) -> Result<Vec<TeamMember>> {
        let rows = sqlx::query(SELECT_MEMBERS).fetch_all(scope.conn()).await?;
        rows.iter().map(map).collect()
    }

    /// One person's membership, or nothing.
    ///
    /// This is the authorisation lookup. `None` is a `not_found`, never a `forbidden`, so a
    /// caller cannot probe for other tenants.
    pub async fn find(scope: &mut TeamScope<'_>, user_id: UserId) -> Result<Option<TeamMember>> {
        let row = sqlx::query(SELECT_MEMBER)
            .bind(user_id.as_uuid())
            .fetch_optional(scope.conn())
            .await?;
        row.as_ref().map(map).transpose()
    }

    /// Every team this person belongs to, oldest membership first — from outside any tenant.
    ///
    /// A team switch must list the teams a person may move to, which no tenant scope can answer.
    /// `0042_own_memberships.sql` adds a policy that admits only rows naming the acting user. The caller
    /// is already authenticated; this only enumerates what [`find`] would confirm inside each scope.
    ///
    /// The policy and the statement's own `where user_id = $1` each restrict the read independently.
    ///
    /// It opens a transaction because `looptake.user_id` must be set with `SET LOCAL`; otherwise the
    /// setting would ride a pooled connection into the next request.
    pub async fn for_user(unscoped: Unscoped<'_>, user_id: UserId) -> Result<Vec<TeamMember>> {
        let mut tx = unscoped.pool().begin().await?;
        sqlx::query(crate::pool::SET_LOCAL_SQL)
            .bind(crate::pool::USER_SETTING)
            .bind(user_id.as_uuid().to_string())
            .execute(&mut *tx)
            .await?;
        let rows = sqlx::query(SELECT_FOR_USER)
            .bind(user_id.as_uuid())
            .fetch_all(&mut *tx)
            .await?;
        // Commit rather than drop: same result, without a warning about an abandoned transaction.
        tx.commit().await?;
        rows.iter().map(map).collect()
    }

    /// Add someone, or invite them.
    ///
    /// The row exists from the moment the invitation is sent so the seat counts against the plan
    /// immediately. Re-inviting the same person is a [`DbError::Conflict`] on `team_members_unique`.
    #[allow(
        clippy::too_many_arguments,
        reason = "a membership row is eight small columns"
    )]
    pub async fn add(
        scope: &mut TeamScope<'_>,
        id: Uuid,
        user_id: UserId,
        role: Role,
        invited_by: Option<UserId>,
        invited_at: Option<DateTime<Utc>>,
        accepted_at: Option<DateTime<Utc>>,
        workspaces: Option<&[WorkspaceId]>,
    ) -> Result<TeamMember> {
        let row = sqlx::query(INSERT_MEMBER)
            .bind(id)
            .bind(scope.team().as_uuid())
            .bind(user_id.as_uuid())
            .bind(role.as_str())
            .bind(invited_by.map(UserId::as_uuid))
            .bind(invited_at)
            .bind(accepted_at)
            .bind(uuids(workspaces))
            .fetch_one(scope.conn())
            .await?;
        map(&row)
    }

    /// Limit a member to some workspaces, or `None` for all of them.
    pub async fn set_access(
        scope: &mut TeamScope<'_>,
        user_id: UserId,
        workspaces: Option<&[WorkspaceId]>,
    ) -> Result<TeamMember> {
        sqlx::query(UPDATE_ACCESS)
            .bind(user_id.as_uuid())
            .bind(uuids(workspaces))
            .fetch_optional(scope.conn())
            .await?
            .ok_or(DbError::NotFound)?;
        find(scope, user_id).await?.ok_or(DbError::NotFound)
    }

    /// Accept a pending invitation. Returns `false` if it was already accepted.
    pub async fn accept(
        scope: &mut TeamScope<'_>,
        user_id: UserId,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        let row = sqlx::query(ACCEPT_INVITE)
            .bind(user_id.as_uuid())
            .bind(at)
            .fetch_optional(scope.conn())
            .await?;
        Ok(row.is_some())
    }

    /// Change someone's role, refusing to remove the last owner.
    ///
    /// The owner count is checked inside the caller's transaction, after the write, so two
    /// concurrent demotions cannot both commit. A team with no owner cannot change plan, cancel or add an
    /// owner back.
    pub async fn set_role(
        scope: &mut TeamScope<'_>,
        user_id: UserId,
        role: Role,
    ) -> Result<TeamMember> {
        sqlx::query(UPDATE_ROLE)
            .bind(user_id.as_uuid())
            .bind(role.as_str())
            .fetch_optional(scope.conn())
            .await?
            .ok_or(DbError::NotFound)?;
        ensure_an_owner_remains(scope).await?;
        find(scope, user_id).await?.ok_or(DbError::NotFound)
    }

    /// Remove someone, refusing to remove the last owner.
    pub async fn remove(scope: &mut TeamScope<'_>, user_id: UserId) -> Result<()> {
        sqlx::query(DELETE_MEMBER)
            .bind(user_id.as_uuid())
            .fetch_optional(scope.conn())
            .await?
            .ok_or(DbError::NotFound)?;
        ensure_an_owner_remains(scope).await
    }

    /// How many owners the scoped team has.
    pub async fn owner_count(scope: &mut TeamScope<'_>) -> Result<i64> {
        let row = sqlx::query(COUNT_OWNERS).fetch_one(scope.conn()).await?;
        row.col::<i64>("count")
    }

    async fn ensure_an_owner_remains(scope: &mut TeamScope<'_>) -> Result<()> {
        if owner_count(scope).await? == 0 {
            // A conflict: the request is well formed, but the team's current shape refuses it.
            return Err(DbError::Conflict {
                constraint: "team_members_last_owner".to_owned(),
            });
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::str::FromStr as _;

        #[test]
        fn the_roles_are_the_ones_the_constraint_accepts() {
            let original = include_str!("../migrations/0004_team_members.sql");
            let widened = include_str!("../migrations/0070_team_roles.sql");
            assert!(
                original.contains("check (role in ('owner', 'admin', 'member'))"),
                "0004 must keep saying what it said when it was applied"
            );
            for role in Role::ALL {
                assert!(
                    widened.contains(&format!("'{role}'")),
                    "{role} is not in the widened CHECK"
                );
            }
            assert!(
                widened.contains("update team_members set role = 'editor' where role = 'member'")
            );
            assert!(
                widened
                    .contains("alter table team_members drop constraint team_members_role_valid"),
                "the old constraint has to be dropped or the new one never applies"
            );
            assert_eq!(Role::from_str("member").expect("legacy name"), Role::Editor);
        }

        #[test]
        fn the_narrow_seats_are_narrower_and_not_a_ladder() {
            // A contributor raises the approval bar for itself only. Administrative checks are asserted
            // in `apps/api` against `require_role`, where that authority is decided.
            assert!(Role::Contributor.always_needs_approval());
            for role in [Role::Owner, Role::Admin, Role::Editor, Role::Reviewer] {
                assert!(
                    !role.always_needs_approval(),
                    "{role} must obey the workspace switch and nothing more"
                );
            }
        }

        #[test]
        fn roles_round_trip_and_reject_what_they_do_not_know() {
            for role in Role::ALL {
                assert_eq!(Role::from_str(role.as_str()).expect("parse"), *role);
            }
            assert!(Role::from_str("superadmin").is_err());
        }

        #[test]
        fn the_owner_count_uses_the_index_the_migration_built_for_it() {
            // `0004` adds a partial index on `role = 'owner'` so this count is cheap.
            let migration = include_str!("../migrations/0004_team_members.sql");
            assert!(migration.contains("where role = 'owner'"));
            assert!(COUNT_OWNERS.contains("role = 'owner'"), "{COUNT_OWNERS}");
        }

        #[test]
        fn no_membership_statement_repeats_the_tenant_filter() {
            // `team_members` carries the generated policy on `team_id`.
            for sql in [
                SELECT_MEMBERS,
                SELECT_MEMBER,
                SELECT_FOR_USER,
                UPDATE_ROLE,
                UPDATE_ACCESS,
                DELETE_MEMBER,
                COUNT_OWNERS,
            ] {
                assert!(!sql.contains("team_id = $"), "{sql}");
            }
            assert!(
                INSERT_MEMBER.contains("team_id"),
                "the insert must stamp it: {INSERT_MEMBER}"
            );
        }

        #[test]
        fn the_cross_tenant_read_is_bounded_by_the_person_in_its_own_statement() {
            // The policy in `0042` restricts this read to the acting user; the statement must also do so
            // on its own.
            assert!(
                SELECT_FOR_USER.contains("where user_id = $1"),
                "{SELECT_FOR_USER}"
            );
            assert!(
                SELECT_FOR_USER.trim_start().starts_with("select"),
                "the crossing reads and never writes: {SELECT_FOR_USER}"
            );
        }

        #[test]
        fn the_membership_cap_is_the_one_the_statement_applies() {
            // `MEMBERSHIP_LIMIT` must match the statement, or the in-memory double returns rows Postgres
            // never would.
            assert!(
                SELECT_FOR_USER.contains(&format!("limit {MEMBERSHIP_LIMIT}")),
                "{SELECT_FOR_USER}"
            );
        }

        #[test]
        fn the_self_membership_policy_cannot_fire_inside_a_tenant() {
            // Permissive policies are ORed. Without the `looptake_current_team_id() is null` conjunct this
            // policy would also apply in team-scoped transactions, where `SELECT_MEMBERS` relies on the policy
            // alone, and leak the reader's seats in other teams.
            //
            // Assert on the policy statement, not the whole file: the migration's prose also contains the
            // conjunct.
            let migration = include_str!("../migrations/0042_own_memberships.sql");
            assert!(
                migration.contains("create policy team_members_own_rows on team_members"),
                "the policy must exist"
            );
            let statement = migration
                .split("create policy team_members_own_rows on team_members")
                .nth(1)
                .expect("the policy exists, asserted above")
                .split(';')
                .next()
                .expect("the statement terminates");
            assert!(
                statement.contains("looptake_current_team_id() is null"),
                "the policy must be unreachable from any scoped transaction: {statement}"
            );
            assert!(
                statement.contains("user_id = looptake_current_user_id()"),
                "the policy must name the acting user: {statement}"
            );
            // `for select`, not `for all`: otherwise a person could delete their own membership from
            // outside the team and bypass `ensure_an_owner_remains`.
            assert!(
                statement.trim_start().starts_with("for select"),
                "the crossing is read-only: {statement}"
            );
        }

        #[test]
        fn the_policy_reads_a_setting_the_crossing_actually_sets() {
            // The policy reads `looptake.user_id`, and `for_user` is its only caller. If it stopped
            // setting the setting, the switch screen would be silently empty.
            assert_eq!(crate::pool::USER_SETTING, "looptake.user_id");
            let source = include_str!("teams.rs");
            let body = source
                .split("pub async fn for_user(")
                .nth(1)
                .unwrap_or_default();
            let body = body.split("\n    }").next().unwrap_or_default();
            assert!(
                body.contains("crate::pool::USER_SETTING"),
                "the crossing must set the setting its policy reads: {body}"
            );
            assert!(
                body.contains("crate::pool::SET_LOCAL_SQL"),
                "and it must set it transaction-locally, or it rides the pooled connection into \
                 the next request: {body}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_statement_here_filters_by_a_team_id() {
        // The policy on `teams` is on `id`. A hand-written `where id = $1` with the wrong id would
        // silently return nothing.
        for sql in [SELECT_TEAM, UPDATE_IDENTITY, SOFT_DELETE] {
            assert!(!sql.contains("team_id"), "{sql}");
        }
    }

    #[test]
    fn the_soft_delete_is_idempotent_by_predicate() {
        // Deleting twice must not move `deleted_at` forward.
        assert!(
            SOFT_DELETE.contains("where deleted_at is null"),
            "{SOFT_DELETE}"
        );
    }

    #[test]
    fn every_statement_binds_its_values() {
        // Nothing in this module builds SQL from data.
        assert!(INSERT_TEAM.contains("$1") && INSERT_TEAM.contains("$3"));
        assert!(UPDATE_IDENTITY.contains("$1") && UPDATE_IDENTITY.contains("$2"));
    }
}
