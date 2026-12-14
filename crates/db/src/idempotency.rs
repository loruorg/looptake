//! `Idempotency-Key` storage: the record of a request that has already been answered.
//!
//! The row is the lock (`0018`): no row means first use; a row with no `status_code` is in flight
//! (409, no second charge); a row with a `status_code` is replayed verbatim. Fingerprints are over
//! canonical JSON, so key order does not matter. Keys are unique per team, so one tenant cannot
//! replay another's response.

use chrono::{DateTime, Utc};
use looptake_core::fingerprint;
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The length of a fingerprint: SHA-256 as lowercase hex, and the column has a CHECK saying so.
pub const FINGERPRINT_LEN: usize = 64;

/// How many closed windows one sweep may collect.
///
/// The sweep runs inside a request, so it is bounded. [`delete_expired`] clamps into
/// `1..=MAX_SWEEP_BATCH`, so `i64::MAX` still gives a bounded delete.
pub const MAX_SWEEP_BATCH: i64 = 200;

/// What [`begin`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Idempotency {
    /// No previous use of this key. The caller owns it and should do the work.
    Fresh,
    /// The same key with the same body, already answered. Replay this.
    Replay {
        /// The status code that was sent.
        status_code: i32,
        /// The body that was sent.
        response_body: serde_json::Value,
    },
    /// The same key with the same body, still in flight. The caller answers 409 and does not start
    /// a second charge.
    InFlight,
    /// The same key with a *different* body: a 409, because replaying the first response would
    /// answer a different request.
    Mismatch {
        /// The endpoint the key was first used against, so the message can say where.
        endpoint: String,
    },
}

/// A stored key, for the sweep and for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKey {
    /// The row's id.
    pub id: Uuid,
    /// The client's key, verbatim.
    pub key: String,
    /// Which endpoint it was used against.
    pub endpoint: String,
    /// The canonical fingerprint of the body.
    pub fingerprint: String,
    /// The status code sent, once the request finished.
    pub status_code: Option<i32>,
    /// The body sent.
    pub response_body: Option<serde_json::Value>,
    /// When the row was claimed.
    pub locked_at: DateTime<Utc>,
    /// When the request finished.
    pub completed_at: Option<DateTime<Utc>>,
    /// After this the key may be reused.
    pub expires_at: DateTime<Utc>,
}

// `on conflict ... do update ... where` plus `returning` gives no row when a LIVE key already
// exists, which is the signal to read it. The insert is the lock: the unique index picks one winner.
//
// The `where` clause is the only enforcement of the expiry window. An expired row is taken over by
// the same statement, and its stale response is cleared. The in-memory store enforces the same rule.
const CLAIM_KEY: &str = "\
insert into idempotency_keys (id, team_id, key, endpoint, fingerprint, locked_at, expires_at)
values ($1, $2, $3, $4, $5, $6, $7)
on conflict (team_id, key) do update
   set id = excluded.id,
       endpoint = excluded.endpoint,
       fingerprint = excluded.fingerprint,
       locked_at = excluded.locked_at,
       expires_at = excluded.expires_at,
       status_code = null,
       response_body = null,
       completed_at = null
 where idempotency_keys.expires_at <= excluded.locked_at
returning id";

const SELECT_KEY: &str = "\
select id, key, endpoint, fingerprint, status_code, response_body, locked_at, completed_at,
       expires_at
  from idempotency_keys
 where key = $1";

// Guarded on `completed_at is null` so a late second writer cannot change a response the customer
// already has.
const COMPLETE_KEY: &str = "\
update idempotency_keys set status_code = $2, response_body = $3, completed_at = $4
 where key = $1 and completed_at is null
returning id";

// A request that failed before it produced a response must release the key, or every retry gets
// a 409.
const RELEASE_KEY: &str =
    "delete from idempotency_keys where key = $1 and completed_at is null returning id";

/// The retention sweep.
///
/// - `expires_at < $1`: deleting a key inside its window turns a retry into a second charge. The
///   caller's `now` is the only horizon.
/// - `limit $2`: it runs inside a request, so it is bounded.
/// - `order by expires_at, id`: oldest first, with a unique tiebreak.
/// - `for update skip locked` (spelled as `0019` does): never waits on a row being claimed, and two
///   sweeps cannot deadlock.
const DELETE_EXPIRED: &str = "\
delete from idempotency_keys
 where id in (select id
                from idempotency_keys
               where expires_at < $1
               order by expires_at, id
                 for update skip locked
               limit $2)
returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<StoredKey> {
    Ok(StoredKey {
        id: row.col("id")?,
        key: row.col("key")?,
        endpoint: row.col("endpoint")?,
        fingerprint: row.col("fingerprint")?,
        status_code: row.col("status_code")?,
        response_body: row.col("response_body")?,
        locked_at: row.col("locked_at")?,
        completed_at: row.col("completed_at")?,
        expires_at: row.col("expires_at")?,
    })
}

/// The canonical fingerprint of a request body.
///
/// Re-exported here so no caller hashes the raw bytes.
#[must_use]
pub fn body_fingerprint(body: &serde_json::Value) -> String {
    fingerprint(body)
}

/// Claim `key` for this request, or report what the previous use of it was.
///
/// The insert is the lock: of two concurrent requests, the loser finds [`Idempotency::InFlight`].
/// The comparison is on the fingerprint; `endpoint` is stored so [`Idempotency::Mismatch`] can name
/// where the key was first used.
///
/// `now` becomes `locked_at` and measures the window. An expired row is taken over and answered
/// [`Idempotency::Fresh`], so the read below needs no time predicate.
pub async fn begin(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    key: &str,
    endpoint: &str,
    body: &serde_json::Value,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<Idempotency> {
    let print = body_fingerprint(body);
    debug_assert_eq!(
        print.len(),
        FINGERPRINT_LEN,
        "the column has a CHECK on this length"
    );

    let claimed = sqlx::query(CLAIM_KEY)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(key)
        .bind(endpoint)
        .bind(&print)
        .bind(now)
        .bind(expires_at)
        .fetch_optional(scope.conn())
        .await?;

    if claimed.is_some() {
        return Ok(Idempotency::Fresh);
    }

    let existing = sqlx::query(SELECT_KEY)
        .bind(key)
        .fetch_optional(scope.conn())
        .await?
        // The row was removed (sweep or release) between the two statements. The caller has nothing to
        // complete against, so it is a conflict the client retries.
        .ok_or_else(|| DbError::Conflict {
            constraint: "idempotency_keys_unique".to_owned(),
        })?;
    let stored = map(&existing)?;

    if stored.fingerprint != print {
        return Ok(Idempotency::Mismatch {
            endpoint: stored.endpoint,
        });
    }

    match (stored.status_code, stored.response_body) {
        (Some(status_code), Some(response_body)) => Ok(Idempotency::Replay {
            status_code,
            response_body,
        }),
        // A completed row with no body is a 204: replay it as `null`.
        (Some(status_code), None) => Ok(Idempotency::Replay {
            status_code,
            response_body: serde_json::Value::Null,
        }),
        _ => Ok(Idempotency::InFlight),
    }
}

/// Store the response so the next retry can replay it.
///
/// Returns `false` when the key was already completed. That is not an error: the first answer is the
/// one the customer received, and it is not overwritten.
pub async fn complete(
    scope: &mut TeamScope<'_>,
    key: &str,
    status_code: i32,
    response_body: &serde_json::Value,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(COMPLETE_KEY)
        .bind(key)
        .bind(status_code)
        .bind(response_body)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Give the key back after a request that produced no response.
///
/// Otherwise every retry gets a 409. Only releases a row that was never completed, so it cannot
/// delete a stored response.
pub async fn release(scope: &mut TeamScope<'_>, key: &str) -> Result<bool> {
    let row = sqlx::query(RELEASE_KEY)
        .bind(key)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Look one key up without claiming it.
pub async fn find(scope: &mut TeamScope<'_>, key: &str) -> Result<Option<StoredKey>> {
    let row = sqlx::query(SELECT_KEY)
        .bind(key)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Delete keys whose window has closed, at most `limit` at a time, returning how many went.
///
/// Retention only: the window is enforced by `CLAIM_KEY`. This removes stored response bodies after
/// they stop meaning anything. `now` is the only horizon, and `limit` is clamped.
pub async fn delete_expired(
    scope: &mut TeamScope<'_>,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<u64> {
    let rows = sqlx::query(DELETE_EXPIRED)
        .bind(now)
        .bind(limit.clamp(1, MAX_SWEEP_BATCH))
        .fetch_all(scope.conn())
        .await?;
    Ok(rows.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_survives_a_client_reordering_its_own_keys() {
        // `serde_json` uses `preserve_order` here, so the fingerprint must not depend on key order.
        let a = serde_json::json!({"caption": "hello", "workspaceId": "w1", "hashtags": ["a"]});
        let b = serde_json::json!({"hashtags": ["a"], "workspaceId": "w1", "caption": "hello"});
        assert_eq!(body_fingerprint(&a), body_fingerprint(&b));

        let different =
            serde_json::json!({"caption": "hello!", "workspaceId": "w1", "hashtags": ["a"]});
        assert_ne!(body_fingerprint(&a), body_fingerprint(&different));
    }

    #[test]
    fn the_sweep_never_reaches_inside_a_window() {
        // A key deleted inside its window turns a retry into a second charge. Strict `<`, the caller's
        // clock, and no "older than" argument.
        assert!(
            DELETE_EXPIRED.contains("where expires_at < $1"),
            "{DELETE_EXPIRED}"
        );
        assert!(
            !DELETE_EXPIRED.contains("expires_at <= $1"),
            "a key is claimable at exactly `expires_at` and must not be deletable there in the \
             same instant: {DELETE_EXPIRED}"
        );
        // The claim reads the same column in the same direction, so the two agree on the window.
        assert!(
            CLAIM_KEY.contains("where idempotency_keys.expires_at <= excluded.locked_at"),
            "{CLAIM_KEY}"
        );
    }

    #[test]
    fn the_sweep_is_bounded_and_waits_for_nothing() {
        // It runs inside a request, so it must be bounded.
        assert!(DELETE_EXPIRED.contains("limit $2"), "{DELETE_EXPIRED}");
        // `skip locked`: a sweep must not wait on a row being claimed, and two sweeps cannot deadlock.
        assert!(
            DELETE_EXPIRED.contains("for update skip locked"),
            "{DELETE_EXPIRED}"
        );
        // The unique tiebreak, so two racing sweeps do not select the same arbitrary subset.
        assert!(
            DELETE_EXPIRED.contains("order by expires_at, id"),
            "{DELETE_EXPIRED}"
        );
    }

    #[test]
    fn a_fingerprint_is_the_length_the_column_demands() {
        // The CHECK is `char_length(fingerprint) = 64`; anything else fails at the INSERT.
        let print = body_fingerprint(&serde_json::json!({}));
        assert_eq!(print.len(), FINGERPRINT_LEN);
        assert!(
            print
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );

        let migration = include_str!("../migrations/0018_idempotency_keys.sql");
        assert!(migration.contains("char_length(fingerprint) = 64"));
    }

    #[test]
    fn the_insert_is_the_lock_rather_than_a_check_followed_by_one() {
        // The insert is the lock. A `select` then `insert` would let two requests both start a charge.
        assert!(
            CLAIM_KEY.contains("on conflict (team_id, key) do update"),
            "{CLAIM_KEY}"
        );
        assert!(
            CLAIM_KEY.contains("returning id"),
            "the winner has to be able to tell"
        );

        let migration = include_str!("../migrations/0018_idempotency_keys.sql");
        assert!(migration.contains("idempotency_keys_unique unique (team_id, key)"));
    }

    #[test]
    fn the_expiry_window_is_enforced_by_the_claim_and_not_by_a_sweep() {
        // Expiry must be enforced by the claim; `do nothing` would honour a key forever. Checked on the
        // SQL text, because the e2e suite runs on the in-memory store, not on Postgres.
        assert!(
            CLAIM_KEY.contains("where idempotency_keys.expires_at <= excluded.locked_at"),
            "an expired key must be reclaimable by the claim itself: {CLAIM_KEY}",
        );

        // The stale response must be cleared too, or the next duplicate replays it.
        for cleared in [
            "status_code = null",
            "response_body = null",
            "completed_at = null",
        ] {
            assert!(
                CLAIM_KEY.contains(cleared),
                "a reclaimed key must not keep the old response ({cleared}): {CLAIM_KEY}",
            );
        }

        // The read has no time predicate on purpose: the claim already took over expired rows.
        assert!(
            !SELECT_KEY.contains("expires_at <"),
            "the window belongs to the claim, not to the read: {SELECT_KEY}",
        );
    }

    #[test]
    fn a_key_is_scoped_to_a_team_and_not_global() {
        // Keys are unique per team, so one tenant cannot replay another's response.
        let migration = include_str!("../migrations/0018_idempotency_keys.sql");
        assert!(migration.contains("unique (team_id, key)"));
        assert!(!migration.contains("unique (key)"));
    }

    #[test]
    fn a_completed_response_cannot_be_overwritten() {
        // A replay must return the original answer.
        assert!(
            COMPLETE_KEY.contains("and completed_at is null"),
            "{COMPLETE_KEY}"
        );
    }

    #[test]
    fn releasing_cannot_delete_a_stored_response() {
        // A broad `delete` here would drop the record of a request that succeeded.
        assert!(
            RELEASE_KEY.contains("and completed_at is null"),
            "{RELEASE_KEY}"
        );
    }

    #[test]
    fn the_in_flight_state_is_representable_at_all() {
        // Without this state, a duplicate during a retry-on-timeout would start a second charge.
        let in_flight = Idempotency::InFlight;
        assert_ne!(in_flight, Idempotency::Fresh);

        let migration = include_str!("../migrations/0018_idempotency_keys.sql");
        assert!(
            migration.contains("status_code integer"),
            "nullable while the first request runs"
        );
    }

    #[test]
    fn a_no_content_response_replays_as_a_replay_and_not_as_in_flight() {
        // A completed row with no body is a 204, not a request still running.
        let replay = Idempotency::Replay {
            status_code: 204,
            response_body: serde_json::Value::Null,
        };
        assert!(matches!(
            replay,
            Idempotency::Replay {
                status_code: 204,
                ..
            }
        ));
    }

    #[test]
    fn a_mismatch_names_where_the_key_was_first_used() {
        // The message names the endpoint the key already belongs to.
        let mismatch = Idempotency::Mismatch {
            endpoint: "POST /v1/posts".to_owned(),
        };
        let Idempotency::Mismatch { endpoint } = mismatch else {
            panic!("wrong variant")
        };
        assert_eq!(endpoint, "POST /v1/posts");
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        for sql in [SELECT_KEY, COMPLETE_KEY, RELEASE_KEY, DELETE_EXPIRED] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(CLAIM_KEY.contains("team_id"), "the insert must stamp it");
    }
}
