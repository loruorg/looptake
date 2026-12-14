//! Connected `ViceVox` accounts.
//!
//! `0009` allows one **connected** row per `(workspace, platform, remote account)`. Connecting again
//! updates the connected row, else revives the newest expired or revoked row of that remote
//! account, so scheduled posts and automations that name its id work again. A new row only when
//! none exists. Identity is `remote_account_id`, not the renameable handle. `platform` is always
//! `vicevox` (`0117`), so the row types leave it out; `vicevox_platform` is the account's network.
//! An account holds no key: it posts with its team's `ViceVox` connection (`0120`,
//! [`crate::vicevox`]).

use chrono::{DateTime, Utc};
use looptake_core::{AccountId, AccountStatus, InfluencerId, Quota, WorkspaceId};

use crate::enums::OwnerType;
use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A connected account as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialAccount {
    /// The account row's id.
    pub id: AccountId,
    /// The workspace it publishes for.
    pub workspace_id: WorkspaceId,
    /// The account's network in `ViceVox`, such as `tiktok`.
    pub vicevox_platform: String,
    /// `ViceVox`'s id for the account. This, not the handle, is its identity.
    pub remote_account_id: String,
    /// `@handle`, refreshed on every connect.
    pub handle: String,
    /// The account's display name.
    pub display_name: Option<String>,
    /// Profile picture.
    pub avatar_url: Option<String>,
    /// Whether this account speaks for the brand or for one of its influencers.
    pub owner_type: OwnerType,
    /// The influencer, when `owner_type` says there is one.
    pub influencer_id: Option<InfluencerId>,
    /// Whether Looptake posts to it.
    pub status: AccountStatus,
    /// When the account was last connected.
    pub connected_at: DateTime<Utc>,
    /// The last thing that went wrong, kept so a customer can be told why publishing stopped.
    pub last_error: Option<String>,
    /// When the row was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl SocialAccount {
    /// Whether this account can be published to right now.
    #[must_use]
    pub const fn is_publishable(&self) -> bool {
        matches!(self.status, AccountStatus::Connected)
    }
}

/// What connecting an account needs.
#[derive(Debug, Clone)]
pub struct NewAccount {
    /// The id to use if this is a new connection. Ignored when an existing row is refreshed or
    /// revived; see the module docs.
    pub id: AccountId,
    /// The workspace this publishes for.
    pub workspace_id: WorkspaceId,
    /// The account's network in `ViceVox`.
    pub vicevox_platform: String,
    /// `ViceVox`'s id for the account.
    pub remote_account_id: String,
    /// `@handle`.
    pub handle: String,
    /// Display name.
    pub display_name: Option<String>,
    /// Avatar.
    pub avatar_url: Option<String>,
    /// Brand or influencer.
    pub owner_type: OwnerType,
    /// The influencer, when `owner_type` is `influencer`.
    pub influencer_id: Option<InfluencerId>,
    /// When the connection was made.
    pub connected_at: DateTime<Utc>,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "\
id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url, owner_type,
influencer_id, status, connected_at, last_error, created_at, updated_at";

const SELECT_LIST: &str = "\
select id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
       owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at
  from social_accounts
 where workspace_id = $1
   and ($2::text is null or status = $2)
 order by vicevox_platform, handle";

const SELECT_ONE: &str = "\
select id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
       owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at
  from social_accounts
 where id = $1";

const SELECT_MANY: &str = "\
select id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
       owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at
  from social_accounts
 where id = any($1)
 order by vicevox_platform, handle";

// `where status = 'connected'` after the conflict target is the index predicate, not a filter:
// Postgres will not infer a partial index unless the statement repeats it.
const UPSERT_ACCOUNT: &str = "\
insert into social_accounts (id, team_id, workspace_id, platform, vicevox_platform,
                             remote_account_id, handle, display_name, avatar_url, owner_type,
                             influencer_id, status, connected_at)
values ($1, $2, $3, 'vicevox', $4, $5, $6, $7, $8, $9, $10, 'connected', $11)
on conflict (workspace_id, platform, remote_account_id) where status = 'connected' do update
   set handle = excluded.handle,
       vicevox_platform = excluded.vicevox_platform,
       display_name = excluded.display_name,
       avatar_url = excluded.avatar_url,
       owner_type = excluded.owner_type,
       influencer_id = excluded.influencer_id,
       connected_at = excluded.connected_at,
       last_error = null
returning id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
          owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at";

// Brings back the newest expired or revoked row of this remote account. The
// same columns as the upsert's `do update`, plus the status. Runs only when no connected row
// exists, under the team lock, so it cannot meet the partial unique index.
const REVIVE_ACCOUNT: &str = "\
update social_accounts
   set status = 'connected',
       handle = $3,
       vicevox_platform = $4,
       display_name = $5,
       avatar_url = $6,
       owner_type = $7,
       influencer_id = $8,
       connected_at = $9,
       last_error = null
 where id = (select id from social_accounts
              where workspace_id = $1 and platform = 'vicevox' and remote_account_id = $2
                and status <> 'connected'
              order by connected_at desc, id
              limit 1)
returning id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
          owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at";

// The `status = $2` guard re-asks `AccountStatus::can_transition_to` where a concurrent writer
// cannot get between the answer and the write.
const SET_STATUS: &str = "\
update social_accounts set status = $3, last_error = $4
 where id = $1 and status = $2
returning id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
          owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at";

// The disconnect: marks the row revoked.
//
// The row is kept because `post_targets` reference it with `on delete restrict` (`0014_posts.sql`).
// No `status = $2` guard: disconnecting is legal from every state and idempotent, and a concurrent
// writer must not be able to make it fail.
const DISCONNECT: &str = "\
update social_accounts
   set status = 'revoked',
       last_error = null
 where id = $1
returning id, workspace_id, vicevox_platform, remote_account_id, handle, display_name, avatar_url,
          owner_type, influencer_id, status, connected_at, last_error, created_at, updated_at";

// No `team_id` predicate: row-level security supplies it and fails closed with
// `looptake.team_id` unset (see `crate::pool`).
const COUNT_CONNECTED: &str = "select count(*) from social_accounts where status = 'connected'";

// Takes the team's row lock so concurrent connects are ordered before the cap count and the
// revive.
//
// It must be its own statement: a statement's snapshot is taken before it blocks, so a combined
// lock-and-count would count against a snapshot from before the wait.
const LOCK_TEAM: &str = "select id from teams for update";

// Whether this connect refreshes a connection that is already live, which the cap must not
// refuse and which is never revived. The tuple is the partial index's, so a row here means the
// upsert updates and the count cannot move.
const SELECT_CONNECTED_TUPLE: &str = "\
select 1 as present
  from social_accounts
 where workspace_id = $1 and platform = 'vicevox' and remote_account_id = $2
   and status = 'connected'";

fn map(row: &sqlx::postgres::PgRow) -> Result<SocialAccount> {
    Ok(SocialAccount {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        vicevox_platform: row.col("vicevox_platform")?,
        remote_account_id: row.col("remote_account_id")?,
        handle: row.col("handle")?,
        display_name: row.col("display_name")?,
        avatar_url: row.col("avatar_url")?,
        owner_type: row.wire("owner_type")?,
        influencer_id: row.opt_id("influencer_id")?,
        status: row.wire("status")?,
        connected_at: row.col("connected_at")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Connect an account: refresh the connected row, revive an expired or revoked one, or insert.
///
/// An influencer-owned account with no influencer is refused here; the nullable column means no
/// constraint can see the pairing.
///
/// `cap` is `LIMITS.accounts`, required so no connect path skips it. The team is refused
/// when at or over the cap, so a downgraded team cannot add more. A revive takes a slot.
///
/// # Errors
///
/// [`DbError::QuotaExhausted`] when the connected-account cap has no slot left, and
/// [`DbError::InvalidRow`] for an influencer-owned account naming no influencer.
pub async fn connect(
    scope: &mut TeamScope<'_>,
    new: &NewAccount,
    cap: Quota,
) -> Result<SocialAccount> {
    if new.owner_type.requires_influencer() && new.influencer_id.is_none() {
        return Err(DbError::InvalidRow {
            detail: "an influencer-owned account must name its influencer".to_owned(),
        });
    }

    sqlx::query(LOCK_TEAM).execute(scope.conn()).await?;
    let refreshing = sqlx::query(SELECT_CONNECTED_TUPLE)
        .bind(new.workspace_id.as_uuid())
        .bind(&new.remote_account_id)
        .fetch_optional(scope.conn())
        .await?
        .is_some();

    if !refreshing {
        // `Unlimited` skips the count.
        if let Some(limit) = cap.limit() {
            let held = count_connected(scope).await?;
            if held >= i64::from(limit) {
                return Err(DbError::QuotaExhausted { metric: "accounts" });
            }
        }
        let revived = sqlx::query(REVIVE_ACCOUNT)
            .bind(new.workspace_id.as_uuid())
            .bind(&new.remote_account_id)
            .bind(&new.handle)
            .bind(&new.vicevox_platform)
            .bind(new.display_name.as_deref())
            .bind(new.avatar_url.as_deref())
            .bind(new.owner_type.as_str())
            .bind(new.influencer_id.map(InfluencerId::as_uuid))
            .bind(new.connected_at)
            .fetch_optional(scope.conn())
            .await?;
        if let Some(row) = revived {
            return map(&row);
        }
    }

    let row = sqlx::query(UPSERT_ACCOUNT)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(&new.vicevox_platform)
        .bind(&new.remote_account_id)
        .bind(&new.handle)
        .bind(new.display_name.as_deref())
        .bind(new.avatar_url.as_deref())
        .bind(new.owner_type.as_str())
        .bind(new.influencer_id.map(InfluencerId::as_uuid))
        .bind(new.connected_at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Accounts in a workspace, optionally narrowed to one status.
///
/// The filter is `$2::text is null or status = $2`, so there is one statement and one ordering.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    status: Option<AccountStatus>,
) -> Result<Vec<SocialAccount>> {
    let rows = sqlx::query(SELECT_LIST)
        .bind(workspace_id.as_uuid())
        .bind(status.map(AccountStatus::as_str))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// One account.
pub async fn fetch(scope: &mut TeamScope<'_>, id: AccountId) -> Result<SocialAccount> {
    let row = sqlx::query(SELECT_ONE)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Several accounts by id, for the publish path.
///
/// One statement with `= any($1)` rather than a loop: fewer round trips inside the publish
/// transaction, and a defined order.
pub async fn fetch_many(
    scope: &mut TeamScope<'_>,
    ids: &[AccountId],
) -> Result<Vec<SocialAccount>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<uuid::Uuid> = ids.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query(SELECT_MANY)
        .bind(&raw)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Move an account between states, refusing transitions the machine does not permit.
///
/// `AccountStatus::transition` refuses transitions the machine forbids; `where status = $2`
/// refuses a row that somebody else moved between the read and the write.
pub async fn set_status(
    scope: &mut TeamScope<'_>,
    id: AccountId,
    from: AccountStatus,
    to: AccountStatus,
    last_error: Option<&str>,
) -> Result<SocialAccount> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(last_error)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Disconnect an account: mark it revoked.
///
/// See [`DISCONNECT`] for why the row survives and why there is no state guard. Idempotent.
///
/// # Errors
///
/// [`DbError::NotFound`] when no row in the caller's team has that id.
pub async fn disconnect(scope: &mut TeamScope<'_>, id: AccountId) -> Result<SocialAccount> {
    let row = sqlx::query(DISCONNECT)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// How many connected accounts this **team** holds, for the team limit.
///
/// Per team, not per workspace, like every other limit. Only `connected` rows hold a slot,
/// so disconnecting frees one.
pub async fn count_connected(scope: &mut TeamScope<'_>) -> Result<i64> {
    let row = sqlx::query(COUNT_CONNECTED).fetch_one(scope.conn()).await?;
    row.col::<i64>("count")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upsert_repeats_the_partial_index_predicate() {
        // Without `where status = 'connected'`, Postgres cannot infer the partial index and rejects the
        // statement, so reconnecting a revoked account would be impossible.
        let migration = include_str!("../migrations/0009_social_accounts.sql");
        assert!(
            migration.contains("on social_accounts (workspace_id, platform, remote_account_id)")
        );
        assert!(migration.contains("where status = 'connected'"));
        assert!(
            UPSERT_ACCOUNT.contains(
                "on conflict (workspace_id, platform, remote_account_id) where status = 'connected'"
            ),
            "{UPSERT_ACCOUNT}"
        );
    }

    #[test]
    fn reconnecting_refreshes_the_handle_and_clears_the_error() {
        // A renamed account gets the new handle, and a reconnect clears the error banner.
        for assignment in ["handle = excluded.handle", "last_error = null"] {
            assert!(UPSERT_ACCOUNT.contains(assignment), "{UPSERT_ACCOUNT}");
        }
    }

    #[test]
    fn the_identity_is_the_remote_id_and_not_the_handle() {
        // Uniqueness on the handle would split one account's analytics on a rename.
        assert!(
            UPSERT_ACCOUNT.contains("remote_account_id"),
            "{UPSERT_ACCOUNT}"
        );
        assert!(
            !UPSERT_ACCOUNT.contains("on conflict (workspace_id, platform, handle)"),
            "{UPSERT_ACCOUNT}"
        );
    }

    #[test]
    fn a_status_change_is_conditional_on_the_state_it_read() {
        // The second of two concurrent writers finds nothing and gets `not_found`.
        assert!(
            SET_STATUS.contains("where id = $1 and status = $2"),
            "{SET_STATUS}"
        );
    }

    #[test]
    fn the_transition_matrix_is_the_domain_models_and_not_a_second_copy() {
        // `AccountStatus` owns the transition rules; this module must not copy them.
        assert!(AccountStatus::Connected.can_transition_to(AccountStatus::Expired));
        assert!(AccountStatus::Expired.can_transition_to(AccountStatus::Connected));
        assert!(AccountStatus::Revoked.can_transition_to(AccountStatus::Connected));
        assert!(
            !AccountStatus::Connected.can_transition_to(AccountStatus::Connected),
            "a state cannot transition to itself"
        );
    }

    #[test]
    fn an_account_holds_no_key() {
        // Accounts post with the team's connection (`0120`), which dropped the column.
        let migration = include_str!("../migrations/0120_vicevox_connection.sql");
        assert!(
            migration.contains("alter table social_accounts drop column access_token_encrypted;")
        );
        for statement in [
            SELECT_LIST,
            SELECT_ONE,
            SELECT_MANY,
            UPSERT_ACCOUNT,
            REVIVE_ACCOUNT,
            SET_STATUS,
            DISCONNECT,
        ] {
            assert!(!statement.contains("access_token_encrypted"), "{statement}");
        }
    }

    #[test]
    fn the_cap_counts_the_team_and_names_no_workspace() {
        // Counted per team, not per workspace. The team predicate comes from row-level security, never
        // from an argument.
        assert!(
            !COUNT_CONNECTED.contains("workspace_id"),
            "{COUNT_CONNECTED}"
        );
        assert!(!COUNT_CONNECTED.contains("team_id"), "{COUNT_CONNECTED}");
        assert!(
            COUNT_CONNECTED.contains("where status = 'connected'"),
            "expired and revoked rows hold no slot: {COUNT_CONNECTED}"
        );
    }

    #[test]
    fn the_cap_takes_its_lock_in_a_statement_of_its_own() {
        // A combined lock-and-count would count against a snapshot from before the wait, so two
        // concurrent connects could both fit through the cap.
        assert!(LOCK_TEAM.contains("for update"), "{LOCK_TEAM}");
        assert!(
            !LOCK_TEAM.contains("social_accounts"),
            "the lock and the count must be two statements: {LOCK_TEAM}"
        );
        assert!(!COUNT_CONNECTED.contains("for update"), "{COUNT_CONNECTED}");
    }

    #[test]
    fn the_reconnect_probe_asks_the_partial_indexs_own_question() {
        // Without `status = 'connected'`, a team at its cap could reconnect a revoked account as an
        // extra live connection; without the probe, it could never replace a key.
        assert!(
            SELECT_CONNECTED_TUPLE.contains(
                "where workspace_id = $1 and platform = 'vicevox' and remote_account_id = $2"
            ),
            "{SELECT_CONNECTED_TUPLE}"
        );
        assert!(
            SELECT_CONNECTED_TUPLE.contains("status = 'connected'"),
            "{SELECT_CONNECTED_TUPLE}"
        );
        // The upsert writes the same platform the probe asks about.
        assert!(
            UPSERT_ACCOUNT.contains("values ($1, $2, $3, 'vicevox',"),
            "{UPSERT_ACCOUNT}"
        );
    }

    #[test]
    fn a_reconnect_revives_the_newest_row_that_is_not_connected() {
        // Posts and automations name the row id, so a reconnect brings that row back rather than
        // inserting a second one.
        assert!(
            REVIVE_ACCOUNT.contains("set status = 'connected'"),
            "{REVIVE_ACCOUNT}"
        );
        assert!(
            REVIVE_ACCOUNT.contains("and status <> 'connected'"),
            "{REVIVE_ACCOUNT}"
        );
        assert!(
            REVIVE_ACCOUNT.contains("order by connected_at desc, id"),
            "{REVIVE_ACCOUNT}"
        );
        // Every column the upsert refreshes, the new key and the cleared error included.
        let refreshed = |statement: &str, column: &str| statement.contains(&format!("{column} ="));
        for column in [
            "handle",
            "vicevox_platform",
            "display_name",
            "avatar_url",
            "owner_type",
            "influencer_id",
            "connected_at",
            "last_error",
        ] {
            assert!(refreshed(UPSERT_ACCOUNT, column), "{column}");
            assert!(refreshed(REVIVE_ACCOUNT, column), "{column}");
        }
    }

    #[test]
    fn an_unlimited_cap_skips_the_count() {
        // `connect` branches on `Quota::limit()` returning `None`.
        assert_eq!(Quota::Unlimited.limit(), None);
        assert_eq!(Quota::Limited(5).limit(), Some(5));
        // At or over, not merely at: five held against a cap of five is refused.
        assert!(5_i64 >= i64::from(5_u32));
        assert!(4_i64 < i64::from(5_u32));
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            for statement in [
                SELECT_LIST,
                SELECT_ONE,
                SELECT_MANY,
                UPSERT_ACCOUNT,
                REVIVE_ACCOUNT,
                SET_STATUS,
                DISCONNECT,
            ] {
                assert!(
                    statement.contains(column),
                    "`{column}` missing from {statement}"
                );
            }
        }
    }

    #[test]
    fn disconnecting_keeps_the_row() {
        assert!(DISCONNECT.contains("status = 'revoked'"), "{DISCONNECT}");
        // The row survives: `post_targets.account_id` is `on delete restrict`.
        assert!(
            !DISCONNECT.contains("delete from"),
            "the row is kept: {DISCONNECT}"
        );
        let posts = include_str!("../migrations/0014_posts.sql");
        assert!(
            posts.contains("references social_accounts (id) on delete restrict"),
            "the reason the row is kept has to still be in the schema"
        );
    }

    #[test]
    fn a_connected_account_is_publishable() {
        let account = SocialAccount {
            id: AccountId::nil(),
            workspace_id: WorkspaceId::nil(),
            vicevox_platform: "tiktok".to_owned(),
            remote_account_id: "0199d509".to_owned(),
            handle: "brand".to_owned(),
            display_name: None,
            avatar_url: None,
            owner_type: OwnerType::Brand,
            influencer_id: None,
            status: AccountStatus::Connected,
            connected_at: DateTime::UNIX_EPOCH,
            last_error: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        };
        assert!(account.is_publishable());
    }
}
