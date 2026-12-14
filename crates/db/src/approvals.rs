//! Review batches: the row a signed external-reviewer link takes all its authority from.
//!
//! The token names one batch; the batch names a workspace and holds the signing secret;
//! `posts.approval_batch_id` names its posts. The token is signed with
//! [`looptake_providers::webhook::mac_hex`] (`<t>.<body>`), so its expiry is inside the signed message;
//! [`resolve`] also checks the row's `expires_at`. The secret is per batch, so [`revoke`] clearing it
//! kills every token minted for the batch.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// The most links [`list`] returns. A constant so the in-memory double obeys it too (see
/// [`crate::sessions::LIST_LIMIT`]). Ties on `created_at` (the transaction timestamp) break on `id desc`.
pub const LIST_LIMIT: usize = 100;

/// A review link as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalBatch {
    /// The batch's id. Also the id inside the token.
    pub id: Uuid,
    /// The workspace whose posts it covers.
    pub workspace_id: WorkspaceId,
    /// Who minted it, while that user still exists.
    pub created_by: Option<UserId>,
    /// Who it was minted for, as typed at mint time. The only answer the audit trail will have to
    /// "who approved this", because an external reviewer has no identity of their own.
    pub recipient_label: String,
    /// When it stops working. There is no "never".
    pub expires_at: DateTime<Utc>,
    /// When it was revoked, if it was.
    pub revoked_at: Option<DateTime<Utc>>,
    /// When it was minted.
    pub created_at: DateTime<Utc>,
}

impl ApprovalBatch {
    /// Whether this link would still be accepted at `now`, for the listing. Cannot see the secret;
    /// [`resolve`] is authoritative.
    #[must_use]
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

/// What a batch needs at mint time.
#[derive(Debug, Clone)]
pub struct NewApprovalBatch {
    /// The id the caller minted, which is also what goes in the token.
    pub id: Uuid,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The member who minted it.
    pub created_by: Option<UserId>,
    /// Who it is for.
    pub recipient_label: String,
    /// The sealed signing secret. Sealed by the caller, because this crate does not hold the
    /// deployment key and should not — the same division `webhooks` already draws.
    pub secret: Vec<u8>,
    /// When it stops working.
    pub expires_at: DateTime<Utc>,
}

/// What the token resolver returns to a request with no tenant: the team to scope to and the secret
/// to verify the signature, nothing more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBatch {
    /// The batch.
    pub id: Uuid,
    /// The tenant this request is about to become. Everything after this point runs in a
    /// [`TeamScope`] built from it.
    pub team_id: TeamId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The sealed signing secret, to be opened and compared by the caller.
    pub secret: Vec<u8>,
    /// Who the link was minted for.
    pub recipient_label: String,
    /// When it stops working, for the reviewer-facing "this link expires on" line.
    pub expires_at: DateTime<Utc>,
}

const INSERT_BATCH: &str = "\
insert into approval_batches (id, team_id, workspace_id, created_by, recipient_label, secret,
                              expires_at)
values ($1, $2, $3, $4, $5, $6, $7)
returning id, workspace_id, created_by, recipient_label, expires_at, revoked_at, created_at";

const SELECT_BATCHES: &str = "\
select id, workspace_id, created_by, recipient_label, expires_at, revoked_at, created_at
  from approval_batches
 where workspace_id = $1
 order by created_at desc, id desc
 limit 100";

const SELECT_BATCH: &str = "\
select id, workspace_id, created_by, recipient_label, expires_at, revoked_at, created_at
  from approval_batches
 where id = $1";

// Revocation clears the secret as well as stamping the time; with no secret,
// `looptake_resolve_approval_batch` refuses the row and no signature can verify.
const REVOKE_BATCH: &str = "\
update approval_batches set revoked_at = coalesce(revoked_at, $2), secret = null
 where id = $1
returning id, workspace_id, created_by, recipient_label, expires_at, revoked_at, created_at";

const RESOLVE_BATCH: &str = "\
select id, team_id, workspace_id, secret, recipient_label, expires_at
  from looptake_resolve_approval_batch($1, $2)";

fn map(row: &sqlx::postgres::PgRow) -> Result<ApprovalBatch> {
    Ok(ApprovalBatch {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        created_by: row.opt_id("created_by")?,
        recipient_label: row.col("recipient_label")?,
        expires_at: row.col("expires_at")?,
        revoked_at: row.col("revoked_at")?,
        created_at: row.col("created_at")?,
    })
}

/// Mint a review link's row. The caller builds the token from the returned id and the sealed secret;
/// this crate holds no key and reads no clock.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewApprovalBatch) -> Result<ApprovalBatch> {
    if new.recipient_label.trim().is_empty() {
        // Refused here as well as by the CHECK, because the constraint's message names a constraint
        // and this one names the field somebody left blank. An unlabelled link is one whose
        // approvals can never be attributed to anybody.
        return Err(DbError::InvalidRow {
            detail: "a review link must say who it is for".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_BATCH)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.created_by.map(UserId::as_uuid))
        .bind(new.recipient_label.trim())
        .bind(&new.secret)
        .bind(new.expires_at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The workspace's review links, newest first, capped at [`LIST_LIMIT`].
///
/// "Ever minted" until this was bounded, which is what it said and what it did.
pub async fn list(scope: &mut TeamScope<'_>, workspace: WorkspaceId) -> Result<Vec<ApprovalBatch>> {
    let rows = sqlx::query(SELECT_BATCHES)
        .bind(workspace.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// One review link, inside the tenant that owns it.
pub async fn fetch(scope: &mut TeamScope<'_>, id: Uuid) -> Result<ApprovalBatch> {
    let row = sqlx::query(SELECT_BATCH)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Kill a review link. Idempotent: `coalesce` keeps the first revocation time.
pub async fn revoke(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<ApprovalBatch> {
    let row = sqlx::query(REVOKE_BATCH)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Resolve a token's batch for a caller with no tenant.
///
/// Takes [`Unscoped`]: this call decides the team. Returns `None` for unknown, expired and revoked
/// alike, so a guessed id reveals nothing. The signature is checked by `apps/api` in constant time,
/// not here.
pub async fn resolve(
    unscoped: Unscoped<'_>,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<ResolvedBatch>> {
    let row = sqlx::query(RESOLVE_BATCH)
        .bind(id)
        .bind(now)
        .fetch_optional(unscoped.pool())
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ResolvedBatch {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        workspace_id: row.id("workspace_id")?,
        secret: row.col("secret")?,
        recipient_label: row.col("recipient_label")?,
        expires_at: row.col("expires_at")?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0032_post_approval.sql");

    #[test]
    fn the_resolver_refuses_expired_and_revoked_rows_in_sql() {
        // The row half of the two independent refusals. The token's own expiry is the other half,
        // inside the signed message; neither may be the only one, because a caller that forgets the
        // row check would otherwise honour a token forever.
        assert!(MIGRATION.contains("and b.revoked_at is null"));
        assert!(MIGRATION.contains("and b.expires_at > p_at"));
        assert!(
            MIGRATION.contains("and b.secret is not null"),
            "a revoked link clears its secret; the resolver must not hand back a null one"
        );
        assert!(MIGRATION.contains("security definer"));
    }

    #[test]
    fn the_listing_is_bounded_and_its_boundary_is_decided_by_the_statement() {
        // Both properties arrived together when this statement acquired its first caller, and both
        // are the same defect at different depths: an unbounded read grows without limit, and a
        // bounded one whose last sort key is not unique drops rows chosen by nothing.
        assert!(
            SELECT_BATCHES.contains(&format!("limit {LIST_LIMIT}")),
            "{SELECT_BATCHES}"
        );
        let clause = SELECT_BATCHES
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("order by "))
            .expect("the listing orders itself");
        assert!(
            clause.rsplit(',').next().map(str::trim) == Some("id desc"),
            "a `limit` needs a unique last key: {clause}"
        );
    }

    #[test]
    fn revoking_clears_the_secret_and_keeps_the_first_instant() {
        // Clearing is what actually ends the link — the MAC can no longer be computed. The
        // `coalesce` is so a second click does not move the answer to "when did we cut this off".
        assert!(REVOKE_BATCH.contains("secret = null"), "{REVOKE_BATCH}");
        assert!(
            REVOKE_BATCH.contains("revoked_at = coalesce(revoked_at, $2)"),
            "{REVOKE_BATCH}"
        );
    }

    #[test]
    fn no_scoped_statement_repeats_the_tenant_filter() {
        // `approval_batches` carries the generated policy on `team_id`. Repeating it in the
        // statement would be a second place for it to be wrong — and this table is one of the four
        // whose policy is not `force`d, so the statement half being right matters more here.
        for sql in [SELECT_BATCHES, SELECT_BATCH, REVOKE_BATCH] {
            assert!(!sql.contains("team_id = $"), "{sql}");
        }
        assert!(
            INSERT_BATCH.contains("team_id"),
            "the insert must stamp it: {INSERT_BATCH}"
        );
        // The resolver is the deliberate exception and says so by taking `Unscoped`.
        assert!(RESOLVE_BATCH.contains("looptake_resolve_approval_batch"));
    }

    #[test]
    fn a_link_has_to_say_who_it_is_for_and_when_it_dies() {
        assert!(MIGRATION.contains("expires_at timestamptz not null"));
        assert!(MIGRATION.contains("approval_batches_label_present"));

        let live = ApprovalBatch {
            id: Uuid::from_u128(1),
            workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(2)),
            created_by: None,
            recipient_label: "Dana at Acme".to_owned(),
            expires_at: DateTime::from_timestamp(2_000, 0).expect("an instant"),
            revoked_at: None,
            created_at: DateTime::from_timestamp(0, 0).expect("an instant"),
        };
        let now = DateTime::from_timestamp(1_000, 0).expect("an instant");
        assert!(live.is_live(now));

        let expired = ApprovalBatch {
            expires_at: DateTime::from_timestamp(500, 0).expect("an instant"),
            ..live.clone()
        };
        assert!(!expired.is_live(now));

        let revoked = ApprovalBatch {
            revoked_at: Some(DateTime::from_timestamp(600, 0).expect("an instant")),
            ..live
        };
        assert!(!revoked.is_live(now));
    }
}
