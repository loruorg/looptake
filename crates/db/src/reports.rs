//! Shared analytics reports: the row a signed, account-less performance link derives its whole
//! authority from.
//!
//! The token only names a row; the row holds the scope (workspace, frozen period, signing secret).
//! Same design as [`crate::approvals`]: [`looptake_providers::mac_hex`] signs with the expiry inside
//! the MAC, a sealed per-row secret makes revocation cryptographic, and a `security definer`
//! resolver applies expiry and revocation in SQL. The period is two absolute instants fixed at mint
//! time, so a report shared in August still shows August later.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// A shared report as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyticsReport {
    /// The report's id. Also the id inside the token.
    pub id: Uuid,
    /// The workspace whose numbers it shows.
    pub workspace_id: WorkspaceId,
    /// Who minted it, while that user still exists. `None` when minted with an API key.
    pub created_by: Option<UserId>,
    /// Who it was minted for, as typed at mint time. The audit trail's only answer to "who did we
    /// send these numbers to".
    pub recipient_label: String,
    /// Start of the frozen period.
    pub period_from: DateTime<Utc>,
    /// End of the frozen period.
    pub period_to: DateTime<Utc>,
    /// The window the customer picked, as a caption. Nothing computes a range from it.
    pub window_label: String,
    /// When the link stops working. There is no "never".
    pub expires_at: DateTime<Utc>,
    /// When it was revoked, if it was.
    pub revoked_at: Option<DateTime<Utc>>,
    /// When it was minted.
    pub created_at: DateTime<Utc>,
}

impl AnalyticsReport {
    /// Whether this link would still be accepted at `now`.
    ///
    /// The same two conditions [`resolve`] applies in SQL. It cannot see the secret, so [`resolve`]
    /// is the authoritative answer.
    #[must_use]
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

/// What a report needs at mint time.
#[derive(Debug, Clone)]
pub struct NewAnalyticsReport {
    /// The id the caller minted, which is also what goes in the token.
    pub id: Uuid,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The member who minted it, when there was one.
    pub created_by: Option<UserId>,
    /// Who it is for.
    pub recipient_label: String,
    /// The sealed signing secret. Sealed by the caller, because this crate does not hold the
    /// deployment key.
    pub secret: Vec<u8>,
    /// Start of the period, resolved from the window against the clock by the caller.
    pub period_from: DateTime<Utc>,
    /// End of the period.
    pub period_to: DateTime<Utc>,
    /// The window's label.
    pub window_label: String,
    /// When the link stops working.
    pub expires_at: DateTime<Utc>,
}

/// What the token resolver hands back to a request that has no tenant yet.
///
/// Not an [`AnalyticsReport`]: carries the team to scope to, the secret to verify the signature,
/// and the period from the row (never from the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedReport {
    /// The report.
    pub id: Uuid,
    /// The tenant this request is about to become.
    pub team_id: TeamId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The sealed signing secret, to be opened and compared by the caller.
    pub secret: Vec<u8>,
    /// Who the link was minted for.
    pub recipient_label: String,
    /// Start of the frozen period.
    pub period_from: DateTime<Utc>,
    /// End of the frozen period.
    pub period_to: DateTime<Utc>,
    /// The window's caption.
    pub window_label: String,
    /// When it stops working, for the reader-facing "this link expires on" line.
    pub expires_at: DateTime<Utc>,
}

const INSERT_REPORT: &str = "\
insert into analytics_reports (id, team_id, workspace_id, created_by, recipient_label, secret,
                               period_from, period_to, window_label, expires_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
returning id, workspace_id, created_by, recipient_label, period_from, period_to, window_label,
          expires_at, revoked_at, created_at";

// Revocation clears the secret as well as stamping the time, as `approvals::REVOKE_BATCH` does.
// The cleared secret is what ends the link: the resolver refuses a row with no secret.
const REVOKE_REPORT: &str = "\
update analytics_reports set revoked_at = coalesce(revoked_at, $2), secret = null
 where id = $1
returning id, workspace_id, created_by, recipient_label, period_from, period_to, window_label,
          expires_at, revoked_at, created_at";

const RESOLVE_REPORT: &str = "\
select id, team_id, workspace_id, secret, recipient_label, period_from, period_to, window_label,
       expires_at
  from looptake_resolve_analytics_report($1, $2)";

fn map(row: &sqlx::postgres::PgRow) -> Result<AnalyticsReport> {
    Ok(AnalyticsReport {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        created_by: row.opt_id("created_by")?,
        recipient_label: row.col("recipient_label")?,
        period_from: row.col("period_from")?,
        period_to: row.col("period_to")?,
        window_label: row.col("window_label")?,
        expires_at: row.col("expires_at")?,
        revoked_at: row.col("revoked_at")?,
        created_at: row.col("created_at")?,
    })
}

/// Mint a shared report's row.
///
/// The caller assembles the token, because this crate holds no key and reads no clock.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for an unlabelled report or a period that does not run forwards, and
/// whatever the driver reports otherwise.
pub async fn create(
    scope: &mut TeamScope<'_>,
    new: &NewAnalyticsReport,
) -> Result<AnalyticsReport> {
    if new.recipient_label.trim().is_empty() {
        // Also refused by the CHECK; this error names the blank field. An unlabelled link leaves no
        // record of who received the numbers.
        return Err(DbError::InvalidRow {
            detail: "a shared report must say who it is for".to_owned(),
        });
    }
    if new.period_to <= new.period_from {
        return Err(DbError::InvalidRow {
            detail: "a shared report's period must run forwards".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_REPORT)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.created_by.map(UserId::as_uuid))
        .bind(new.recipient_label.trim())
        .bind(&new.secret)
        .bind(new.period_from)
        .bind(new.period_to)
        .bind(&new.window_label)
        .bind(new.expires_at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Kill a shared report.
///
/// Idempotent by `coalesce`: revoking twice keeps the first instant.
///
/// # Errors
///
/// [`DbError::NotFound`] when no row in this tenant has that id.
pub async fn revoke(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<AnalyticsReport> {
    let row = sqlx::query(REVOKE_REPORT)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Resolve a token's report for a caller who has no tenant.
///
/// Takes [`Unscoped`], like [`crate::approvals::resolve`]: this call decides the team. Unknown,
/// expired and revoked all return `None`, so a guessed id reveals nothing. The signature is
/// **not** checked here; `apps/api` holds the one implementation.
///
/// # Errors
///
/// Whatever the driver reports. A missing, expired or revoked report is `Ok(None)`.
pub async fn resolve(
    unscoped: Unscoped<'_>,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<ResolvedReport>> {
    let row = sqlx::query(RESOLVE_REPORT)
        .bind(id)
        .bind(now)
        .fetch_optional(unscoped.pool())
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ResolvedReport {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        workspace_id: row.id("workspace_id")?,
        secret: row.col("secret")?,
        recipient_label: row.col("recipient_label")?,
        period_from: row.col("period_from")?,
        period_to: row.col("period_to")?,
        window_label: row.col("window_label")?,
        expires_at: row.col("expires_at")?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0037_analytics_reports.sql");

    #[test]
    fn the_resolver_refuses_expired_and_revoked_rows_in_sql() {
        // The row half of the two independent refusals; `apps/api` checks the token's own expiry.
        assert!(MIGRATION.contains("and r.revoked_at is null"));
        assert!(MIGRATION.contains("and r.secret is not null"));
        assert!(MIGRATION.contains("and r.expires_at > p_at"));
    }

    #[test]
    fn the_crossing_is_locked_down_and_the_table_is_policied() {
        // A `security definer` function executable by PUBLIC would hand any role a workspace id and a
        // sealed signing secret for a guessed uuid.
        assert!(MIGRATION.contains(
            "revoke all on function looptake_resolve_analytics_report(uuid, timestamptz) from public"
        ));
        assert!(
            MIGRATION
                .contains("grant execute on function looptake_resolve_analytics_report(uuid, timestamptz) to looptake_app")
        );
        assert!(
            MIGRATION.contains("select looptake_enable_tenant_rls('analytics_reports', false)")
        );
        assert!(
            MIGRATION.contains(
                "grant select, insert, update, delete on analytics_reports to looptake_app"
            )
        );
        // Both assertions are re-run, so a schema that fails either cannot be applied at all.
        assert!(MIGRATION.contains("select looptake_assert_rls_complete();"));
        assert!(MIGRATION.contains("select looptake_assert_functions_locked_down();"));
    }

    #[test]
    fn the_period_is_stored_and_is_not_a_window_name() {
        // A `window_label` evaluated on read would make an August link show October.
        assert!(MIGRATION.contains("period_from timestamptz not null"));
        assert!(MIGRATION.contains("period_to timestamptz not null"));
        assert!(MIGRATION.contains("check (period_to > period_from)"));
        assert!(
            RESOLVE_REPORT.contains("period_from") && RESOLVE_REPORT.contains("period_to"),
            "the reader has to get the period from the row, not from the request"
        );
    }

    #[test]
    fn revoking_clears_the_secret_rather_than_only_stamping_a_flag() {
        // Cryptographic revocation: an existing copy of the link stops verifying.
        assert!(REVOKE_REPORT.contains("secret = null"));
        assert!(
            REVOKE_REPORT.contains("coalesce(revoked_at, $2)"),
            "a second revoke must not move the answer to when we cut this off"
        );
    }

    #[test]
    fn every_column_the_insert_writes_comes_back_out_of_it() {
        // Catches a column added to the table and `map` but not to `returning`, which fails only at
        // runtime.
        for column in [
            "id",
            "workspace_id",
            "created_by",
            "recipient_label",
            "period_from",
            "period_to",
            "window_label",
            "expires_at",
            "revoked_at",
            "created_at",
        ] {
            assert!(INSERT_REPORT.contains(column), "insert omits {column}");
            assert!(REVOKE_REPORT.contains(column), "revoke omits {column}");
        }
    }
}
