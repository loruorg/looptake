//! Pending team invitations.
//!
//! The token's plaintext names the team, so every statement here runs inside the tenant scope.
//! Only the digest is stored.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;
use crate::teams::members::Role;

/// The most open invitations a team may hold.
pub const MAX_OPEN: i64 = 200;

/// An invitation as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub id: Uuid,
    pub team_id: TeamId,
    pub email: String,
    pub role: Role,
    /// `None` means every workspace.
    pub workspace_ids: Option<Vec<WorkspaceId>>,
    pub invited_by: Option<UserId>,
    pub expires_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_sent_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl Invitation {
    /// Open: not accepted, not revoked, not expired.
    #[must_use]
    pub fn is_open(&self, now: DateTime<Utc>) -> bool {
        self.accepted_at.is_none() && self.revoked_at.is_none() && self.expires_at > now
    }
}

/// What creating one needs.
#[derive(Debug, Clone)]
pub struct NewInvitation {
    pub id: Uuid,
    pub email: String,
    pub role: Role,
    pub workspace_ids: Option<Vec<WorkspaceId>>,
    pub token_hash: Vec<u8>,
    pub invited_by: Option<UserId>,
    pub expires_at: DateTime<Utc>,
    pub sent_at: DateTime<Utc>,
}

const INSERT_INVITE: &str = "\
insert into team_invitations (id, team_id, email, role, workspace_ids, token_hash, invited_by,
                              expires_at, last_sent_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
returning id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at,
          revoked_at, last_sent_at, created_at";

const REVOKE_INVITE: &str = "\
update team_invitations set revoked_at = $2
 where id = $1 and accepted_at is null and revoked_at is null
returning id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at,
          revoked_at, last_sent_at, created_at";

const REISSUE_INVITE: &str = "\
update team_invitations set token_hash = $2, expires_at = $3, last_sent_at = $4
 where id = $1 and accepted_at is null and revoked_at is null
returning id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at,
          revoked_at, last_sent_at, created_at";

const ACCEPT_INVITE: &str = "\
update team_invitations set accepted_at = $2
 where id = $1 and accepted_at is null and revoked_at is null and expires_at > $2
returning id";

const SELECT_OPEN: &str = "\
select id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at, revoked_at,
       last_sent_at, created_at
  from team_invitations
 where accepted_at is null and revoked_at is null
 order by created_at desc, id
 limit 200";

const SELECT_ONE: &str = "\
select id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at, revoked_at,
       last_sent_at, created_at
  from team_invitations
 where id = $1";

const SELECT_BY_TOKEN: &str = "\
select id, team_id, email, role, workspace_ids, invited_by, expires_at, accepted_at, revoked_at,
       last_sent_at, created_at
  from team_invitations
 where token_hash = $1";

const COUNT_OPEN: &str = "\
select count(*) from team_invitations
 where accepted_at is null and revoked_at is null and expires_at > $1";

fn map(row: &sqlx::postgres::PgRow) -> Result<Invitation> {
    Ok(Invitation {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        email: row.col("email")?,
        role: row.wire("role")?,
        workspace_ids: row
            .col::<Option<Vec<Uuid>>>("workspace_ids")?
            .map(|ids| ids.into_iter().map(WorkspaceId::from_uuid).collect()),
        invited_by: row.opt_id("invited_by")?,
        expires_at: row.col("expires_at")?,
        accepted_at: row.col("accepted_at")?,
        revoked_at: row.col("revoked_at")?,
        last_sent_at: row.col("last_sent_at")?,
        created_at: row.col("created_at")?,
    })
}

fn uuids(ids: Option<&[WorkspaceId]>) -> Option<Vec<Uuid>> {
    ids.map(|ids| ids.iter().map(|id| id.as_uuid()).collect())
}

/// Create one. A second open invitation to the same address is a conflict on
/// `team_invitations_open_email_idx`.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewInvitation) -> Result<Invitation> {
    let row = sqlx::query(INSERT_INVITE)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(&new.email)
        .bind(new.role.as_str())
        .bind(uuids(new.workspace_ids.as_deref()))
        .bind(&new.token_hash)
        .bind(new.invited_by.map(UserId::as_uuid))
        .bind(new.expires_at)
        .bind(new.sent_at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Open invitations, newest first. Expired ones are included so they can be resent.
pub async fn list_open(scope: &mut TeamScope<'_>) -> Result<Vec<Invitation>> {
    let rows = sqlx::query(SELECT_OPEN).fetch_all(scope.conn()).await?;
    rows.iter().map(map).collect()
}

/// One by id.
pub async fn find(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Invitation> {
    let row = sqlx::query(SELECT_ONE)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// One by token digest.
pub async fn find_by_token(scope: &mut TeamScope<'_>, digest: &[u8]) -> Result<Option<Invitation>> {
    let row = sqlx::query(SELECT_BY_TOKEN)
        .bind(digest)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Seats held by invitations that can still be accepted.
pub async fn count_open(scope: &mut TeamScope<'_>, now: DateTime<Utc>) -> Result<i64> {
    let row = sqlx::query(COUNT_OPEN)
        .bind(now)
        .fetch_one(scope.conn())
        .await?;
    row.col::<i64>("count")
}

/// Revoke an open invitation.
pub async fn revoke(scope: &mut TeamScope<'_>, id: Uuid, at: DateTime<Utc>) -> Result<Invitation> {
    let row = sqlx::query(REVOKE_INVITE)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Rotate the token and push the expiry out, for a resend.
pub async fn reissue(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    digest: &[u8],
    expires_at: DateTime<Utc>,
    at: DateTime<Utc>,
) -> Result<Invitation> {
    let row = sqlx::query(REISSUE_INVITE)
        .bind(id)
        .bind(digest)
        .bind(expires_at)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Mark accepted. `false` if it was no longer open.
pub async fn mark_accepted(scope: &mut TeamScope<'_>, id: Uuid, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(ACCEPT_INVITE)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_leave_the_tenant_filter_to_the_policy() {
        for sql in [SELECT_OPEN, SELECT_ONE, SELECT_BY_TOKEN, COUNT_OPEN] {
            assert!(!sql.contains("team_id = $"), "{sql}");
        }
    }

    #[test]
    fn the_open_listing_is_capped_where_the_constant_says() {
        assert!(SELECT_OPEN.contains(&format!("limit {MAX_OPEN}")));
    }
}
