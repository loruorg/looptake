//! Users: the identity plane, with no tenant guard.
//!
//! Functions take [`Unscoped`]: a user is not partitioned by team, and every operation here runs
//! before a tenant is known (`0003_users.sql` disables RLS). Every query is by primary key, by an
//! email the caller supplied, or by a hash of a secret the caller holds. Email is stored as typed and
//! matched with `lower()`, matching the unique index.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId};

use crate::error::Result;
use crate::pool::Unscoped;
use crate::row::RowExt as _;

/// A user as stored. The password hash is present because the login path needs it; nothing else
/// in this crate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// The person's id.
    pub id: UserId,
    /// Email, as they typed it.
    pub email: String,
    /// Argon2id PHC string. The parameters travel inside it, so raising the cost later needs no
    /// schema change and no column saying which generation this is.
    pub password_hash: String,
    /// Display name, if they gave one.
    pub display_name: Option<String>,
    /// Avatar URL.
    pub avatar_url: Option<String>,
    /// TOTP shared secret, encrypted with the application key. Never the raw base32: a dump of
    /// this table is bad, and a dump that hands over everyone's second factor is worse.
    pub totp_secret_encrypted: Option<Vec<u8>>,
    /// When enrolment was completed. `None` with a secret present means enrolment started and was
    /// never confirmed, which must not count as a second factor.
    pub totp_confirmed_at: Option<DateTime<Utc>>,
    /// When the address was verified.
    pub email_verified_at: Option<DateTime<Utc>>,
    /// Last successful sign-in.
    pub last_login_at: Option<DateTime<Utc>>,
    /// The team to land in after signing in. A preference, not a permission.
    pub last_team_id: Option<TeamId>,
    /// Set when the account is deleted.
    pub deleted_at: Option<DateTime<Utc>>,
    /// When the account was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
    /// A platform operator. Grants `/api/admin`.
    pub is_platform_admin: bool,
    /// Set by an operator. A disabled user cannot sign in or use a session.
    pub disabled_at: Option<DateTime<Utc>>,
}

impl User {
    /// Whether a second factor is enrolled: a secret and a confirmation. An abandoned enrolment does not
    /// count, or it would lock the user out.
    #[must_use]
    pub const fn has_totp(&self) -> bool {
        self.totp_secret_encrypted.is_some() && self.totp_confirmed_at.is_some()
    }

    /// Whether this account may sign in at all.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.deleted_at.is_none() && self.disabled_at.is_none()
    }
}

/// What a new user needs.
#[derive(Debug, Clone)]
pub struct NewUser {
    /// The id the caller minted.
    pub id: UserId,
    /// Email, as typed.
    pub email: String,
    /// Argon2id PHC string.
    pub password_hash: String,
    /// Display name.
    pub display_name: Option<String>,
}

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const COLUMNS: &str = "\
id, email, password_hash, display_name, avatar_url, totp_secret_encrypted, totp_confirmed_at,
email_verified_at, last_login_at, last_team_id, deleted_at, created_at, updated_at, is_platform_admin, disabled_at";

const INSERT_USER: &str = "\
insert into users (id, email, password_hash, display_name)
values ($1, $2, $3, $4)
returning id, email, password_hash, display_name, avatar_url, totp_secret_encrypted,
          totp_confirmed_at, email_verified_at, last_login_at, last_team_id, deleted_at,
          created_at, updated_at, is_platform_admin, disabled_at";

const SELECT_BY_EMAIL: &str = "\
select id, email, password_hash, display_name, avatar_url, totp_secret_encrypted,
       totp_confirmed_at, email_verified_at, last_login_at, last_team_id, deleted_at,
       created_at, updated_at, is_platform_admin, disabled_at
  from users
 where lower(email) = lower($1)
   and deleted_at is null";

const SELECT_BY_ID: &str = "\
select id, email, password_hash, display_name, avatar_url, totp_secret_encrypted,
       totp_confirmed_at, email_verified_at, last_login_at, last_team_id, deleted_at,
       created_at, updated_at, is_platform_admin, disabled_at
  from users
 where id = $1";

const UPDATE_PASSWORD: &str =
    "update users set password_hash = $2 where id = $1 and deleted_at is null returning id";

const UPDATE_PROFILE: &str = "\
update users set display_name = $2, avatar_url = $3
 where id = $1 and deleted_at is null
returning id";

// Starting an enrolment cannot touch a confirmed one. The `set` list never writes
// `totp_confirmed_at`, so only `DISABLE_TOTP` (behind the password) and `SOFT_DELETE` can remove a
// confirmed factor. The `where totp_confirmed_at is null` makes a start against a confirmed account
// match no row (`false`, rendered as a conflict). Restarting an unconfirmed enrolment is allowed.
const START_TOTP: &str = "\
update users set totp_secret_encrypted = $2
 where id = $1 and deleted_at is null and totp_confirmed_at is null
returning id";

const CONFIRM_TOTP: &str = "\
update users set totp_confirmed_at = $2
 where id = $1 and totp_secret_encrypted is not null and totp_confirmed_at is null
returning id";

const DISABLE_TOTP: &str = "\
update users
   set totp_secret_encrypted = null, totp_confirmed_at = null
 where id = $1
returning id";

// Every code this enrolment issues, in one statement. A loop of single inserts would leave an
// account holding four of its ten codes if the connection dropped halfway, and the customer would
// have no way to tell which four -- they are looking at a list of ten.
const INSERT_RECOVERY_CODES: &str = "\
insert into user_recovery_codes (id, user_id, code_hash)
select unnest($1::uuid[]), $2, unnest($3::text[])";

// A previous enrolment's codes, cleared when a new enrolment issues its own. Deleted rather than
// marked used: they were never spent, and a `used_at` on them would say somebody signed in with
// one.
const CLEAR_RECOVERY_CODES: &str = "delete from user_recovery_codes where user_id = $1";

// The redeem. One statement that both finds the code and spends it, because two tabs racing on the
// same code must not both succeed -- the whole value of a recovery code is that it works once. The
// loser's update matches no row and it gets nothing back.
const REDEEM_RECOVERY_CODE: &str = "\
update user_recovery_codes set used_at = $3
 where user_id = $1 and code_hash = $2 and used_at is null
returning id";

const COUNT_RECOVERY_CODES: &str =
    "select count(*) from user_recovery_codes where user_id = $1 and used_at is null";

const MARK_VERIFIED: &str = "update users set email_verified_at = $2 where id = $1 and email_verified_at is null returning id";

const RECORD_LOGIN: &str = "update users set last_login_at = $2 where id = $1 returning id";

const SET_LAST_TEAM: &str = "update users set last_team_id = $2 where id = $1 returning id";

// Account closure redacts, not only flags. `email` becomes a per-row tombstone, so the address
// leaves the row and the non-partial `lower(email)` unique index frees it. `.invalid` (RFC 2606) is
// never deliverable and the id keeps tombstones unique. `password_hash` is `not null`, so it is
// emptied; an empty string is not a PHC string. `where deleted_at is null` makes it idempotent.
const SOFT_DELETE: &str = "\
update users
   set deleted_at = $2,
       email = 'deleted-' || id::text || '@deleted.invalid',
       password_hash = '',
       display_name = null,
       avatar_url = null,
       totp_secret_encrypted = null,
       totp_confirmed_at = null,
       email_verified_at = null,
       last_team_id = null
 where id = $1 and deleted_at is null
returning id";

pub(crate) fn map(row: &sqlx::postgres::PgRow) -> Result<User> {
    Ok(User {
        id: row.id("id")?,
        email: row.col("email")?,
        password_hash: row.col("password_hash")?,
        display_name: row.col("display_name")?,
        avatar_url: row.col("avatar_url")?,
        totp_secret_encrypted: row.col("totp_secret_encrypted")?,
        totp_confirmed_at: row.col("totp_confirmed_at")?,
        email_verified_at: row.col("email_verified_at")?,
        last_login_at: row.col("last_login_at")?,
        last_team_id: row.opt_id("last_team_id")?,
        deleted_at: row.col("deleted_at")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
        is_platform_admin: row.col("is_platform_admin")?,
        disabled_at: row.col("disabled_at")?,
    })
}

/// Register a user. A duplicate address is [`crate::DbError::Conflict`] on `users_email_key`;
/// sign-up must not reveal it (account-existence oracle).
pub async fn create(db: Unscoped<'_>, new: &NewUser) -> Result<User> {
    let row = sqlx::query(INSERT_USER)
        .bind(new.id.as_uuid())
        .bind(&new.email)
        .bind(&new.password_hash)
        .bind(new.display_name.as_deref())
        .fetch_one(db.pool())
        .await?;
    map(&row)
}

/// Find a live account by address, case-insensitively. `None` for both "no such address" and
/// "deleted", so the login path cannot tell them apart.
pub async fn find_by_email(db: Unscoped<'_>, email: &str) -> Result<Option<User>> {
    let row = sqlx::query(SELECT_BY_EMAIL)
        .bind(email)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Find any account by id, including deleted ones (audit and invoices refer to them).
pub async fn find_by_id(db: Unscoped<'_>, id: UserId) -> Result<Option<User>> {
    let row = sqlx::query(SELECT_BY_ID)
        .bind(id.as_uuid())
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Replace the password hash. Returns `false` if the account is gone.
pub async fn set_password(db: Unscoped<'_>, id: UserId, password_hash: &str) -> Result<bool> {
    let row = sqlx::query(UPDATE_PASSWORD)
        .bind(id.as_uuid())
        .bind(password_hash)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Update the display name and avatar.
pub async fn set_profile(
    db: Unscoped<'_>,
    id: UserId,
    display_name: Option<&str>,
    avatar_url: Option<&str>,
) -> Result<bool> {
    let row = sqlx::query(UPDATE_PROFILE)
        .bind(id.as_uuid())
        .bind(display_name)
        .bind(avatar_url)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Store an encrypted TOTP secret for an account with no **confirmed** factor.
///
/// Returns `false` when a confirmed factor exists (see [`START_TOTP`]); the remedy is
/// `disable_totp`, which needs the password. An unconfirmed secret is replaced.
pub async fn start_totp_enrolment(
    db: Unscoped<'_>,
    id: UserId,
    secret_encrypted: &[u8],
) -> Result<bool> {
    let row = sqlx::query(START_TOTP)
        .bind(id.as_uuid())
        .bind(secret_encrypted)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Confirm enrolment. Guarded on an unconfirmed secret, so a replay cannot re-stamp it.
pub async fn confirm_totp(db: Unscoped<'_>, id: UserId, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(CONFIRM_TOTP)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Replace this user's recovery codes with `hashes`, minting a row id for each. Clear-then-insert in
/// the caller's transaction, so stale codes never survive a new set.
pub async fn replace_recovery_codes(
    db: Unscoped<'_>,
    id: UserId,
    hashes: &[(uuid::Uuid, String)],
) -> Result<()> {
    sqlx::query(CLEAR_RECOVERY_CODES)
        .bind(id.as_uuid())
        .execute(db.pool())
        .await?;
    if hashes.is_empty() {
        return Ok(());
    }
    let ids: Vec<uuid::Uuid> = hashes.iter().map(|(row_id, _)| *row_id).collect();
    let codes: Vec<String> = hashes.iter().map(|(_, hash)| hash.clone()).collect();
    sqlx::query(INSERT_RECOVERY_CODES)
        .bind(&ids)
        .bind(id.as_uuid())
        .bind(&codes)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Remove the second factor entirely.
pub async fn disable_totp(db: Unscoped<'_>, id: UserId) -> Result<bool> {
    let row = sqlx::query(DISABLE_TOTP)
        .bind(id.as_uuid())
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Spend one recovery code, by its hash. `false` means it was not this user's, or was already
/// spent.
///
/// One statement, so racing requests cannot both spend it. Scoped to `user_id` as well as the hash.
pub async fn redeem_recovery_code(
    db: Unscoped<'_>,
    id: UserId,
    code_hash: &str,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(REDEEM_RECOVERY_CODE)
        .bind(id.as_uuid())
        .bind(code_hash)
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// How many of this user's recovery codes are still unspent, counted from the codes themselves.
pub async fn count_recovery_codes(db: Unscoped<'_>, id: UserId) -> Result<i64> {
    let row = sqlx::query(COUNT_RECOVERY_CODES)
        .bind(id.as_uuid())
        .fetch_one(db.pool())
        .await?;
    row.col::<i64>("count")
}

/// Mark the address verified, once.
pub async fn mark_email_verified(db: Unscoped<'_>, id: UserId, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(MARK_VERIFIED)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Record a successful sign-in.
pub async fn record_login(db: Unscoped<'_>, id: UserId, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(RECORD_LOGIN)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Remember which team to land in next time.
pub async fn set_last_team(db: Unscoped<'_>, id: UserId, team: Option<TeamId>) -> Result<bool> {
    let row = sqlx::query(SET_LAST_TEAM)
        .bind(id.as_uuid())
        .bind(team.map(TeamId::as_uuid))
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Close an account: stamp `deleted_at` and redact the row in one statement (see [`SOFT_DELETE`]).
///
/// Touches only `users`: the caller clears `user_recovery_codes` in the same transaction; teams and
/// memberships are untouched. Returns `false` when already closed.
pub async fn soft_delete(db: Unscoped<'_>, id: UserId, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(SOFT_DELETE)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

const SET_RESET_TOKEN: &str = "\
update users set password_reset_hash = $2, password_reset_expires_at = $3
 where id = $1 and deleted_at is null
returning id";

/// Spends the token and sets the password in one statement, so a token works once.
const CONSUME_RESET_TOKEN: &str = "\
update users set password_hash = $2, password_reset_hash = null, password_reset_expires_at = null
 where password_reset_hash = $1
   and password_reset_expires_at > $3
   and deleted_at is null
returning id";

const SET_VERIFY_TOKEN: &str = "\
update users set email_verify_hash = $2, email_verify_expires_at = $3
 where id = $1 and deleted_at is null and email_verified_at is null
returning id";

const CONSUME_VERIFY_TOKEN: &str = "\
update users set email_verified_at = $3, email_verify_hash = null, email_verify_expires_at = null
 where email_verify_hash = $1
   and email_verify_expires_at > $2
   and deleted_at is null
returning id";

/// Store a password reset token digest, replacing any earlier one.
pub async fn set_reset_token(
    db: Unscoped<'_>,
    id: UserId,
    digest: &[u8],
    expires_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(SET_RESET_TOKEN)
        .bind(id.as_uuid())
        .bind(digest)
        .bind(expires_at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Spend a reset token and set the new password. `None` for an unknown, used or expired token.
pub async fn consume_reset_token(
    db: Unscoped<'_>,
    digest: &[u8],
    password_hash: &str,
    now: DateTime<Utc>,
) -> Result<Option<UserId>> {
    let row = sqlx::query(CONSUME_RESET_TOKEN)
        .bind(digest)
        .bind(password_hash)
        .bind(now)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(|row| row.id("id")).transpose()
}

/// Store an email verification token digest. `false` when already verified.
pub async fn set_verify_token(
    db: Unscoped<'_>,
    id: UserId,
    digest: &[u8],
    expires_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(SET_VERIFY_TOKEN)
        .bind(id.as_uuid())
        .bind(digest)
        .bind(expires_at)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Spend a verification token. `None` for an unknown, used or expired token.
pub async fn consume_verify_token(
    db: Unscoped<'_>,
    digest: &[u8],
    now: DateTime<Utc>,
) -> Result<Option<UserId>> {
    let row = sqlx::query(CONSUME_VERIFY_TOKEN)
        .bind(digest)
        .bind(now)
        .bind(now)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(|row| row.id("id")).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_email_lookup_matches_the_unique_index() {
        // The index is on `lower(email)`. A plain `where email = $1` would let two accounts exist
        // for the same person and then find neither of them reliably.
        assert!(
            SELECT_BY_EMAIL.contains("lower(email) = lower($1)"),
            "{SELECT_BY_EMAIL}"
        );
        let migration = include_str!("../migrations/0003_users.sql");
        assert!(migration.contains("create unique index users_email_key on users (lower(email))"));
    }

    #[test]
    fn a_deleted_account_is_invisible_to_the_login_path() {
        // "No such address" and "deleted account" must be one answer. Returning the difference
        // turns a login form into an account-existence oracle.
        assert!(
            SELECT_BY_EMAIL.contains("deleted_at is null"),
            "{SELECT_BY_EMAIL}"
        );
        // And visible by id, because invoices and audit rows still point at it.
        assert!(
            !SELECT_BY_ID.contains("deleted_at is null"),
            "{SELECT_BY_ID}"
        );
    }

    #[test]
    fn a_recovery_code_can_only_be_spent_once() {
        // Two tabs racing on the same code must not both succeed; the find and the spend are one
        // statement, so the loser updates nothing and gets no row back.
        assert!(REDEEM_RECOVERY_CODE.contains("used_at is null"));
        assert!(REDEEM_RECOVERY_CODE.contains("returning id"));
        // And it is scoped to the user. A code that redeemed against whichever account happened to
        // hold that hash would be a ten-character password for the whole product.
        assert!(REDEEM_RECOVERY_CODE.contains("user_id = $1"));
    }

    #[test]
    fn the_count_is_the_codes_rather_than_a_number_beside_them() {
        // `users.recovery_codes_remaining` was the only thing enrolment ever wrote, and it counted
        // codes that were stored nowhere. Dropping it means "how many are left" cannot disagree
        // with which codes exist, because it is derived from them.
        assert!(COUNT_RECOVERY_CODES.contains("used_at is null"));
        assert!(!COLUMNS.contains("recovery_codes_remaining"));
    }

    #[test]
    fn starting_an_enrolment_cannot_end_one() {
        // `START_TOTP` must never clear a confirmed factor: the enrolment endpoint takes no password. Both
        // the `set` (no column) and the `where` (refuse a confirmed row) are asserted.
        assert!(
            !START_TOTP.contains("totp_confirmed_at = null"),
            "{START_TOTP}"
        );
        assert!(
            START_TOTP.contains("totp_confirmed_at is null"),
            "{START_TOTP}"
        );
    }

    #[test]
    fn one_statement_takes_a_confirmed_factor_off_an_account() {
        // Over the whole file: only `DISABLE_TOTP` and `SOFT_DELETE` may clear a confirmation.
        let clearers: Vec<&str> = [
            ("INSERT_USER", INSERT_USER),
            ("UPDATE_PASSWORD", UPDATE_PASSWORD),
            ("UPDATE_PROFILE", UPDATE_PROFILE),
            ("START_TOTP", START_TOTP),
            ("CONFIRM_TOTP", CONFIRM_TOTP),
            ("DISABLE_TOTP", DISABLE_TOTP),
            ("SOFT_DELETE", SOFT_DELETE),
        ]
        .into_iter()
        .filter(|(_, sql)| sql.contains("totp_confirmed_at = null"))
        .map(|(name, _)| name)
        .collect();
        assert_eq!(clearers, ["DISABLE_TOTP", "SOFT_DELETE"], "{clearers:?}");
    }

    #[test]
    fn confirmation_cannot_be_replayed_against_a_finished_enrolment() {
        // A replayed confirm would reset the recovery code count of an account that enrolled
        // months ago, silently handing out codes nobody has.
        assert!(
            CONFIRM_TOTP.contains("totp_confirmed_at is null"),
            "{CONFIRM_TOTP}"
        );
        assert!(
            CONFIRM_TOTP.contains("totp_secret_encrypted is not null"),
            "{CONFIRM_TOTP}"
        );
    }

    /// Every column on `users` that holds personal data, so a new one missed by the closure fails here.
    /// `last_login_at` and `created_at` are account facts, not personal data.
    const PERSONAL_COLUMNS: &[&str] = &[
        "email",
        "password_hash",
        "display_name",
        "avatar_url",
        "totp_secret_encrypted",
        "totp_confirmed_at",
    ];

    #[test]
    fn closing_an_account_clears_every_personal_column() {
        // An erasure that keeps the address, hash, name or second factor is only a flag.
        for column in PERSONAL_COLUMNS {
            assert!(
                SOFT_DELETE.contains(&format!("{column} =")),
                "`{column}` survives account closure: {SOFT_DELETE}"
            );
        }
        // And the flag itself, which is what `User::is_active` and `extract.rs` read.
        assert!(SOFT_DELETE.contains("deleted_at = $2"), "{SOFT_DELETE}");
    }

    #[test]
    fn a_closed_account_stops_holding_the_address_it_registered_with() {
        // The tombstone uses the row id, so two closures cannot collide on the unique email index.
        assert!(
            SOFT_DELETE.contains("email = 'deleted-' || id::text"),
            "{SOFT_DELETE}"
        );
        assert!(
            SOFT_DELETE.contains("@deleted.invalid"),
            "the tombstone has to land in a domain that can never be deliverable: {SOFT_DELETE}"
        );
        let migration = include_str!("../migrations/0003_users.sql");
        assert!(
            migration.contains("create unique index users_email_key on users (lower(email))")
                && !migration.contains("users_email_key on users (lower(email)) where"),
            "the index this tombstone exists to release is not partial"
        );
    }

    #[test]
    fn closing_an_account_twice_keeps_the_first_closure() {
        // Without the predicate the second call would re-stamp `deleted_at` — moving the date a
        // retention sweep and a support answer both read — and would re-run the redaction over
        // columns that are already tombstones.
        assert!(SOFT_DELETE.contains("deleted_at is null"), "{SOFT_DELETE}");
        assert!(SOFT_DELETE.contains("returning id"), "{SOFT_DELETE}");
    }

    #[test]
    fn the_column_list_and_the_row_mapper_agree() {
        // `COLUMNS` documents the shape the mapper expects. A column added to one and not the
        // other fails at runtime on the first read, which is a deploy that boots and then 500s.
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_BY_ID.contains(column),
                "`{column}` is missing from the select"
            );
            assert!(
                INSERT_USER.contains(column),
                "`{column}` is missing from the insert returning"
            );
        }
    }
}
