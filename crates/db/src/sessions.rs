//! Browser sessions: opaque tokens, hashed at rest, looked up before any tenant exists.
//!
//! Identity plane, like [`crate::users`]: the session lookup establishes the tenant. Functions take
//! only the 32-byte hash; the token lives in the cookie. [`find_live`] filters liveness in SQL;
//! [`Session::is_live`] repeats the rule for the sessions screen, and a test pins them together.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::Unscoped;
use crate::row::RowExt as _;

/// The length of a session token hash. SHA-256, and the column has a CHECK saying so.
pub const TOKEN_HASH_LEN: usize = 32;

/// The most sessions [`list_for_user`] returns. A constant so `apps/api/src/store/memory.rs` obeys the
/// same cap; a test pins it to the statement.
pub const LIST_LIMIT: usize = 100;

/// A session as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The session's id. Not a credential — the token is.
    pub id: Uuid,
    /// Whose session it is.
    pub user_id: UserId,
    /// The team this session acts as. Switching teams rewrites it, so other tabs stay signed in.
    pub team_id: Option<TeamId>,
    /// Recorded for the "active sessions" screen and for revocation after a password change. Never
    /// used for authorisation: pinning a session to an address breaks every mobile network.
    pub user_agent: Option<String>,
    /// Likewise.
    pub ip_address: Option<String>,
    /// Absolute expiry.
    pub expires_at: DateTime<Utc>,
    /// Set when somebody pressed "sign out everywhere". Distinct from expiry because they are
    /// different answers to a customer asking why they were logged out.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Sliding-window refresh writes this.
    pub last_seen_at: DateTime<Utc>,
    /// When the session began.
    pub created_at: DateTime<Utc>,
}

impl Session {
    /// Whether this session may still authenticate a request at `now`.
    #[must_use]
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

/// What a new session needs.
#[derive(Debug, Clone)]
pub struct NewSession {
    /// The session id the caller minted.
    pub id: Uuid,
    /// Whose session.
    pub user_id: UserId,
    /// SHA-256 of the opaque token.
    pub token_hash: Vec<u8>,
    /// The team to start in.
    pub team_id: Option<TeamId>,
    /// Browser string, truncated by the caller.
    pub user_agent: Option<String>,
    /// Client address.
    pub ip_address: Option<String>,
    /// Absolute expiry.
    pub expires_at: DateTime<Utc>,
}

const INSERT_SESSION: &str = "\
insert into sessions (id, user_id, token_hash, team_id, user_agent, ip_address, expires_at)
values ($1, $2, $3, $4, $5, $6, $7)
returning id, user_id, team_id, user_agent, ip_address, expires_at, revoked_at,
          last_seen_at, created_at";

const SELECT_LIVE: &str = "\
select id, user_id, team_id, user_agent, ip_address, expires_at, revoked_at,
       last_seen_at, created_at
  from sessions
 where token_hash = $1
   and revoked_at is null
   and expires_at > $2";

// The reader's own session sorts first, so `limit 100` can never drop it; then newest activity,
// with `id desc` breaking ties.
const SELECT_FOR_USER: &str = "\
select id, user_id, team_id, user_agent, ip_address, expires_at, revoked_at,
       last_seen_at, created_at
  from sessions
 where user_id = $1
 order by case when id = $2 then 0 else 1 end, last_seen_at desc, id desc
 limit 100";

// How many other sessions of this person are signed in. Uncapped: the number beside a destructive
// button must not depend on the list's 100-row cap. Same predicate as `REVOKE_OTHERS_FOR_USER` plus
// liveness (checked by `the_count_beside_the_button_is_the_set_the_button_acts_on`).
const COUNT_LIVE_OTHERS: &str = "\
select count(*) from sessions
 where user_id = $1 and id <> $2 and revoked_at is null and expires_at > $3";

const TOUCH_SESSION: &str = "\
update sessions set last_seen_at = $2, expires_at = $3
 where id = $1 and revoked_at is null and expires_at > $2
returning id";

const SWITCH_TEAM: &str = "\
update sessions set team_id = $2
 where id = $1 and revoked_at is null
returning id";

const REVOKE_ONE: &str =
    "update sessions set revoked_at = $2 where id = $1 and revoked_at is null returning id";

const REVOKE_ALL_FOR_USER: &str = "\
update sessions set revoked_at = $2
 where user_id = $1 and revoked_at is null
returning id";

const REVOKE_OTHERS_FOR_USER: &str = "\
update sessions set revoked_at = $3
 where user_id = $1 and id <> $2 and revoked_at is null
returning id";

// `order by expires_at, id`: `expires_at` ties are common, and `, id` makes batches deterministic
// and matches the double in `apps/worker/src/memory.rs`.
const DELETE_EXPIRED: &str = "\
delete from sessions
 where id in (
     select id from sessions
      where expires_at < $1 or (revoked_at is not null and revoked_at < $1)
      order by expires_at, id
      limit $2
 )";

fn map(row: &sqlx::postgres::PgRow) -> Result<Session> {
    Ok(Session {
        id: row.col("id")?,
        user_id: row.id("user_id")?,
        team_id: row.opt_id("team_id")?,
        user_agent: row.col("user_agent")?,
        ip_address: row.col("ip_address")?,
        expires_at: row.col("expires_at")?,
        revoked_at: row.col("revoked_at")?,
        last_seen_at: row.col("last_seen_at")?,
        created_at: row.col("created_at")?,
    })
}

/// Open a session. A hash that is not 32 bytes is refused before Postgres, with a clearer error than
/// the CHECK.
pub async fn create(db: Unscoped<'_>, new: &NewSession) -> Result<Session> {
    if new.token_hash.len() != TOKEN_HASH_LEN {
        return Err(DbError::InvalidRow {
            detail: format!(
                "a session token hash must be {TOKEN_HASH_LEN} bytes, got {}",
                new.token_hash.len()
            ),
        });
    }
    let row = sqlx::query(INSERT_SESSION)
        .bind(new.id)
        .bind(new.user_id.as_uuid())
        .bind(&new.token_hash)
        .bind(new.team_id.map(TeamId::as_uuid))
        .bind(new.user_agent.as_deref())
        .bind(new.ip_address.as_deref())
        .bind(new.expires_at)
        .fetch_one(db.pool())
        .await?;
    map(&row)
}

/// Resolve a cookie into a session, or nothing. One answer for unknown, expired and revoked, so a
/// replayed cookie reveals nothing.
pub async fn find_live(
    db: Unscoped<'_>,
    token_hash: &[u8],
    now: DateTime<Utc>,
) -> Result<Option<Session>> {
    if token_hash.len() != TOKEN_HASH_LEN {
        return Ok(None);
    }
    let row = sqlx::query(SELECT_LIVE)
        .bind(token_hash)
        .bind(now)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Every session a user has, newest activity first, dead ones included, capped at [`LIST_LIMIT`].
///
/// `current` (the reader's own session) sorts first so the cap never drops it (see
/// [`SELECT_FOR_USER`]). Ties break on `id desc`, matching the in-memory double under a fixed clock.
pub async fn list_for_user(
    db: Unscoped<'_>,
    user_id: UserId,
    current: Uuid,
) -> Result<Vec<Session>> {
    let rows = sqlx::query(SELECT_FOR_USER)
        .bind(user_id.as_uuid())
        .bind(current)
        .fetch_all(db.pool())
        .await?;
    rows.iter().map(map).collect()
}

/// How many of this user's other sessions are signed in now. A count, not
/// `list_for_user(..).len()`, which stops at [`LIST_LIMIT`].
///
/// Narrower than [`revoke_others_for_user`] in one respect: already-expired rows, which that
/// statement also stamps, are not counted.
pub async fn count_live_others(
    db: Unscoped<'_>,
    user_id: UserId,
    keep: Uuid,
    now: DateTime<Utc>,
) -> Result<i64> {
    let row = sqlx::query(COUNT_LIVE_OTHERS)
        .bind(user_id.as_uuid())
        .bind(keep)
        .bind(now)
        .fetch_one(db.pool())
        .await?;
    row.col::<i64>("count")
}

/// Slide the window: record activity and push the expiry out. `false` means the session is dead and
/// the request is not authenticated.
pub async fn touch(
    db: Unscoped<'_>,
    id: Uuid,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(TOUCH_SESSION)
        .bind(id)
        .bind(now)
        .bind(expires_at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Point the session at a different team.
pub async fn switch_team(db: Unscoped<'_>, id: Uuid, team: Option<TeamId>) -> Result<bool> {
    let row = sqlx::query(SWITCH_TEAM)
        .bind(id)
        .bind(team.map(TeamId::as_uuid))
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Sign one session out.
pub async fn revoke(db: Unscoped<'_>, id: Uuid, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(REVOKE_ONE)
        .bind(id)
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Sign every session of a user out, including the current one. Returns how many were live. Used on
/// password change.
pub async fn revoke_all_for_user(
    db: Unscoped<'_>,
    user_id: UserId,
    at: DateTime<Utc>,
) -> Result<u64> {
    let rows = sqlx::query(REVOKE_ALL_FOR_USER)
        .bind(user_id.as_uuid())
        .bind(at)
        .fetch_all(db.pool())
        .await?;
    Ok(rows.len() as u64)
}

/// Sign every session of a user out except `keep`. Separate from [`revoke_all_for_user`] so a
/// password change cannot keep the current session by mistake.
pub async fn revoke_others_for_user(
    db: Unscoped<'_>,
    user_id: UserId,
    keep: Uuid,
    at: DateTime<Utc>,
) -> Result<u64> {
    let rows = sqlx::query(REVOKE_OTHERS_FOR_USER)
        .bind(user_id.as_uuid())
        .bind(keep)
        .bind(at)
        .fetch_all(db.pool())
        .await?;
    Ok(rows.len() as u64)
}

/// Delete sessions that expired or were revoked before `before`, at most `limit` at a time. Batched
/// so a large delete never stalls logins.
pub async fn delete_expired(db: Unscoped<'_>, before: DateTime<Utc>, limit: i64) -> Result<u64> {
    let result = sqlx::query(DELETE_EXPIRED)
        .bind(before)
        .bind(limit.clamp(1, 10_000))
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(expires_at: DateTime<Utc>, revoked_at: Option<DateTime<Utc>>) -> Session {
        Session {
            id: Uuid::nil(),
            user_id: UserId::nil(),
            team_id: None,
            user_agent: None,
            ip_address: None,
            expires_at,
            revoked_at,
            last_seen_at: expires_at,
            created_at: expires_at,
        }
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    #[test]
    fn the_sql_and_the_rust_agree_on_what_live_means() {
        // `find_live` filters in SQL so the caller cannot forget; the settings screen fetches dead
        // sessions too and needs `is_live` to render the difference. Two readings of one rule.
        assert!(SELECT_LIVE.contains("revoked_at is null"), "{SELECT_LIVE}");
        assert!(SELECT_LIVE.contains("expires_at > $2"), "{SELECT_LIVE}");

        let now = at("2026-08-12T12:00:00Z");
        assert!(session(at("2026-08-12T12:00:01Z"), None).is_live(now));
        assert!(
            !session(at("2026-08-12T12:00:00Z"), None).is_live(now),
            "expiry is exclusive"
        );
        assert!(!session(at("2026-08-12T11:59:59Z"), None).is_live(now));
        assert!(
            !session(at("2027-01-01T00:00:00Z"), Some(now)).is_live(now),
            "revoked wins"
        );
    }

    #[test]
    fn a_wrong_length_hash_never_reaches_postgres() {
        // The column has the same CHECK. Refusing here means a truncated hash is reported as a
        // truncated hash rather than as a constraint name the caller has to look up.
        let migration = include_str!("../migrations/0005_sessions.sql");
        assert!(migration.contains("octet_length(token_hash) = 32"));
        assert_eq!(TOKEN_HASH_LEN, 32);
    }

    #[test]
    fn revoking_everything_includes_the_current_session() {
        // A password change that leaves the requesting session alive is a password change that
        // does not evict whoever prompted it.
        assert!(
            !REVOKE_ALL_FOR_USER.contains("id <>"),
            "{REVOKE_ALL_FOR_USER}"
        );
        assert!(
            REVOKE_OTHERS_FOR_USER.contains("id <> $2"),
            "{REVOKE_OTHERS_FOR_USER}"
        );
    }

    #[test]
    fn the_count_beside_the_button_is_the_set_the_button_acts_on() {
        // The count beside "sign out other devices" must be the set the button revokes. Compared as text,
        // so a predicate added to one and not the other fails; the count adds only liveness.
        let revoke = where_clause(REVOKE_OTHERS_FOR_USER);
        let count = where_clause(COUNT_LIVE_OTHERS);
        assert_eq!(revoke, "user_id = $1 and id <> $2 and revoked_at is null");
        assert_eq!(
            count,
            format!("{revoke} and expires_at > $3"),
            "the count and the revoke disagree about which rows they mean"
        );
        // And it is not derived from the capped read.
        assert!(!COUNT_LIVE_OTHERS.contains("limit"), "{COUNT_LIVE_OTHERS}");
    }

    /// Everything after `where` in a single-clause statement, whitespace collapsed. Exact for the two
    /// statements it is used on; not a SQL parser.
    fn where_clause(sql: &str) -> String {
        let (_, rest) = sql.split_once(" where ").expect("a where clause");
        let end = rest.find("returning").unwrap_or(rest.len());
        rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_device_in_your_hand_is_never_the_row_the_cap_drops() {
        // Over the cap, the current device must still appear in the list.
        assert!(
            SELECT_FOR_USER.contains("case when id = $2 then 0 else 1 end"),
            "{SELECT_FOR_USER}"
        );
        // And the pin sorts, it does not filter: every other row is still in the list behind it.
        assert!(
            !SELECT_FOR_USER.contains("id = $2 and"),
            "{SELECT_FOR_USER}"
        );
    }

    #[test]
    fn the_listed_cap_is_the_one_the_statement_applies() {
        // `LIST_LIMIT` exists so the in-memory double can obey the same bound. If it stopped
        // matching the statement, the double would answer with rows Postgres would never return
        // and every test of the sessions screen would be measuring a cap that does not exist.
        assert!(
            SELECT_FOR_USER.contains(&format!("limit {LIST_LIMIT}")),
            "{SELECT_FOR_USER}"
        );
    }

    #[test]
    fn the_expiry_sweep_is_bounded() {
        // An unbounded delete on this table after a month of traffic holds a lock long enough to
        // stall every login, and the sweep is about disk rather than correctness.
        assert!(DELETE_EXPIRED.contains("limit $2"), "{DELETE_EXPIRED}");
    }

    #[test]
    fn every_lookup_is_by_a_secret_or_a_primary_key() {
        // This table has no tenant policy, so the protection is the shape of the queries: nothing
        // here returns "rows belonging to somebody else".
        for sql in [
            SELECT_LIVE,
            SELECT_FOR_USER,
            TOUCH_SESSION,
            SWITCH_TEAM,
            REVOKE_ONE,
        ] {
            let by_token = sql.contains("token_hash = $1");
            let by_id = sql.contains(" id = $1");
            let by_user = sql.contains("user_id = $1");
            assert!(by_token || by_id || by_user, "unanchored statement: {sql}");
        }
    }
}
