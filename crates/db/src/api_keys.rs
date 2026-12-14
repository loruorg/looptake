//! API keys: read both with and without a tenant scope.
//!
//! Management (list, create, revoke) takes a [`TeamScope`]. Authentication decides the team, so
//! [`authenticate`] goes through the one `security definer` lookup in `0006_api_keys.sql` (hash in,
//! at most one row out). [`touch`] records use separately, after the request. Usability (expired,
//! revoked) is [`AuthenticatedKey::is_usable`], so logs can name a revoked key; the API answers
//! `unauthorized` either way.

use chrono::{DateTime, Utc};
use looptake_core::{ApiKeyId, ScopeSet, TeamId, UserId, WorkspaceId};

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// The length of an API key hash. SHA-256, and the column has a CHECK saying so.
pub const KEY_HASH_LEN: usize = 32;

/// The length of the public id shown in dashboards and logs.
pub const PUBLIC_ID_LEN: usize = 8;

/// The two key environments.
pub const LIVE_PREFIX: &str = "lt_live_";
/// Test keys, which authenticate against the same table and reach no platform.
pub const TEST_PREFIX: &str = "lt_test_";

/// Which environment a key acts in. A type, because a test key must never publish to a real audience.
/// `key_prefix` is the storage form; each conversion lives in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum KeyEnvironment {
    /// The default. Reaches `ViceVox`.
    #[default]
    Live,
    /// `lt_test_`. Everything works except the platform call itself: a post scheduled with a test
    /// key is created, rendered, scheduled and settled, and the publisher records a simulated
    /// receipt instead of sending. Nothing this key does can appear on a real account.
    Test,
}

impl KeyEnvironment {
    /// Both, so a round-trip test walks them rather than listing them again.
    pub const ALL: [Self; 2] = [Self::Live, Self::Test];

    /// The prefix stored in `api_keys.key_prefix` and shown to the customer.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Live => LIVE_PREFIX,
            Self::Test => TEST_PREFIX,
        }
    }

    /// The wire word: `live` or `test`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Test => "test",
        }
    }

    /// Parse the wire word. `None` for anything else — an unrecognised environment must be a 400,
    /// never a silent fall back to `live`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|env| env.as_str() == value)
    }

    /// Which environment a stored prefix names. Unknown prefixes are `Live`, because a key that
    /// authenticates and cannot be classified must get the *stricter* treatment, not the weaker
    /// one — and `Live` is the treatment with no special powers.
    #[must_use]
    pub fn from_prefix(prefix: &str) -> Self {
        if prefix == TEST_PREFIX {
            Self::Test
        } else {
            Self::Live
        }
    }

    /// Whether work authorised by this key may reach a real platform.
    #[must_use]
    pub const fn reaches_platforms(self) -> bool {
        matches!(self, Self::Live)
    }
}

/// What [`authenticate`] returns: enough to authorise a request. No `key_hash`, so it cannot be logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedKey {
    /// The key's id.
    pub id: ApiKeyId,
    /// The team it acts for.
    pub team_id: TeamId,
    /// The customer's label for it.
    pub name: String,
    /// `lt_live_` or `lt_test_`.
    pub key_prefix: String,
    /// The eight public characters, safe to log.
    pub public_id: String,
    /// What this key may do.
    pub scopes: ScopeSet,
    /// Optional narrowing to one brand. A key scoped to a workspace cannot reach another one even
    /// with `workspaces:read`, which is what makes it safe to hand to an agency.
    pub workspace_id: Option<WorkspaceId>,
    /// When it stops working.
    pub expires_at: Option<DateTime<Utc>>,
    /// When it was withdrawn.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Carries the `admin` scope. Honoured only while `created_by` is a platform admin.
    pub admin: bool,
    /// Who minted the key.
    pub created_by: Option<UserId>,
}

impl AuthenticatedKey {
    /// Whether this key may authorise a request at `now`.
    #[must_use]
    pub fn is_usable(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at.is_none_or(|expiry| expiry > now)
    }

    /// Whether this is a live-environment key.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.key_prefix == LIVE_PREFIX
    }

    /// Which environment this key acts in.
    #[must_use]
    pub fn environment(&self) -> KeyEnvironment {
        KeyEnvironment::from_prefix(&self.key_prefix)
    }
}

/// A key row as the dashboard lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiKeyRecord {
    /// The key's id.
    pub id: ApiKeyId,
    /// The team it belongs to.
    pub team_id: TeamId,
    /// The customer's label.
    pub name: String,
    /// `lt_live_` or `lt_test_`.
    pub key_prefix: String,
    /// The eight public characters.
    pub public_id: String,
    /// What it may do.
    pub scopes: ScopeSet,
    /// Optional narrowing to one brand.
    pub workspace_id: Option<WorkspaceId>,
    /// Last time a request used it.
    pub last_used_at: Option<DateTime<Utc>>,
    /// When it stops working.
    pub expires_at: Option<DateTime<Utc>>,
    /// When it was withdrawn.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Who created it.
    pub created_by: Option<UserId>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// Carries the `admin` scope.
    pub admin: bool,
}

/// What a new key needs. Never the key string: only its SHA-256 is stored.
#[derive(Debug, Clone)]
pub struct NewApiKey {
    /// The key's id.
    pub id: ApiKeyId,
    /// The customer's label.
    pub name: String,
    /// `lt_live_` or `lt_test_`.
    pub key_prefix: String,
    /// The eight public characters, which are also the first eight after the prefix.
    pub public_id: String,
    /// SHA-256 of the whole key string.
    pub key_hash: Vec<u8>,
    /// What it may do.
    pub scopes: ScopeSet,
    /// Optional narrowing to one brand.
    pub workspace_id: Option<WorkspaceId>,
    /// When it should stop working.
    pub expires_at: Option<DateTime<Utc>>,
    /// Who created it.
    pub created_by: Option<UserId>,
    /// The `admin` scope. Only a platform admin may mint one.
    pub admin: bool,
}

const AUTHENTICATE: &str = "\
select id, team_id, name, key_prefix, public_id, scopes, workspace_id, expires_at, revoked_at,
       admin, created_by
  from looptake_authenticate_api_key($1)";

const TOUCH: &str = "select looptake_touch_api_key($1, $2)";

const INSERT_KEY: &str = "\
insert into api_keys (id, team_id, name, key_prefix, public_id, key_hash, scopes,
                      workspace_id, expires_at, created_by, admin)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
returning id, team_id, name, key_prefix, public_id, scopes, workspace_id, last_used_at,
          expires_at, revoked_at, created_by, created_at, admin";

const SELECT_KEYS: &str = "\
select id, team_id, name, key_prefix, public_id, scopes, workspace_id, last_used_at,
       expires_at, revoked_at, created_by, created_at, admin
  from api_keys
 order by created_at desc";

const SELECT_KEY: &str = "\
select id, team_id, name, key_prefix, public_id, scopes, workspace_id, last_used_at,
       expires_at, revoked_at, created_by, created_at, admin
  from api_keys
 where id = $1";

const REVOKE_KEY: &str =
    "update api_keys set revoked_at = $2 where id = $1 and revoked_at is null returning id";

const RENAME_KEY: &str =
    "update api_keys set name = $2 where id = $1 and revoked_at is null returning id";

fn map_authenticated(row: &sqlx::postgres::PgRow) -> Result<AuthenticatedKey> {
    Ok(AuthenticatedKey {
        id: row.id("id")?,
        team_id: row.id("team_id")?,
        name: row.col("name")?,
        key_prefix: row.col("key_prefix")?,
        public_id: row.col("public_id")?,
        scopes: row.scopes("scopes")?,
        workspace_id: row.opt_id("workspace_id")?,
        expires_at: row.col("expires_at")?,
        revoked_at: row.col("revoked_at")?,
        admin: row.col("admin")?,
        created_by: row.opt_id("created_by")?,
    })
}

fn map_record(row: &sqlx::postgres::PgRow) -> Result<ApiKeyRecord> {
    Ok(ApiKeyRecord {
        id: row.id("id")?,
        team_id: row.id("team_id")?,
        name: row.col("name")?,
        key_prefix: row.col("key_prefix")?,
        public_id: row.col("public_id")?,
        scopes: row.scopes("scopes")?,
        workspace_id: row.opt_id("workspace_id")?,
        last_used_at: row.col("last_used_at")?,
        expires_at: row.col("expires_at")?,
        revoked_at: row.col("revoked_at")?,
        created_by: row.opt_id("created_by")?,
        created_at: row.col("created_at")?,
        admin: row.col("admin")?,
    })
}

/// Resolve a key hash to its key, revoked and expired ones included. `None` only when the hash is unknown.
pub async fn authenticate(db: Unscoped<'_>, key_hash: &[u8]) -> Result<Option<AuthenticatedKey>> {
    if key_hash.len() != KEY_HASH_LEN {
        return Ok(None);
    }
    let row = sqlx::query(AUTHENTICATE)
        .bind(key_hash)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_authenticated).transpose()
}

/// Record that a key was used. Fire-and-forget; `0006`'s function never moves `last_used_at` backwards.
pub async fn touch(db: Unscoped<'_>, id: ApiKeyId, at: DateTime<Utc>) -> Result<()> {
    sqlx::query(TOUCH)
        .bind(id.as_uuid())
        .bind(at)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Issue a key for the scoped team. Checks the hash length first, for a clearer error than the CHECK.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewApiKey) -> Result<ApiKeyRecord> {
    if new.key_hash.len() != KEY_HASH_LEN {
        return Err(DbError::InvalidRow {
            detail: format!(
                "an API key hash must be {KEY_HASH_LEN} bytes, got {}",
                new.key_hash.len()
            ),
        });
    }
    if new.public_id.chars().count() != PUBLIC_ID_LEN {
        return Err(DbError::InvalidRow {
            detail: format!("an API key public id must be {PUBLIC_ID_LEN} characters"),
        });
    }
    if new.key_prefix != LIVE_PREFIX && new.key_prefix != TEST_PREFIX {
        return Err(DbError::InvalidRow {
            detail: format!("`{}` is not a known API key prefix", new.key_prefix),
        });
    }

    let wire: Vec<String> = new
        .scopes
        .iter()
        .map(|scope| scope.as_str().to_owned())
        .collect();
    let row = sqlx::query(INSERT_KEY)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(&new.name)
        .bind(&new.key_prefix)
        .bind(&new.public_id)
        .bind(&new.key_hash)
        .bind(&wire)
        .bind(new.workspace_id.map(WorkspaceId::as_uuid))
        .bind(new.expires_at)
        .bind(new.created_by.map(UserId::as_uuid))
        .bind(new.admin)
        .fetch_one(scope.conn())
        .await?;
    map_record(&row)
}

/// Every key the scoped team holds, newest first, revoked ones included.
pub async fn list(scope: &mut TeamScope<'_>) -> Result<Vec<ApiKeyRecord>> {
    let rows = sqlx::query(SELECT_KEYS).fetch_all(scope.conn()).await?;
    rows.iter().map(map_record).collect()
}

/// One key of the scoped team.
pub async fn fetch(scope: &mut TeamScope<'_>, id: ApiKeyId) -> Result<ApiKeyRecord> {
    let row = sqlx::query(SELECT_KEY)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map_record(&row)
}

/// Withdraw a key. Returns `false` if it was already revoked.
pub async fn revoke(scope: &mut TeamScope<'_>, id: ApiKeyId, at: DateTime<Utc>) -> Result<bool> {
    let row = sqlx::query(REVOKE_KEY)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Relabel a key.
pub async fn rename(scope: &mut TeamScope<'_>, id: ApiKeyId, name: &str) -> Result<bool> {
    let row = sqlx::query(RENAME_KEY)
        .bind(id.as_uuid())
        .bind(name)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Scope;

    fn key(
        expires_at: Option<DateTime<Utc>>,
        revoked_at: Option<DateTime<Utc>>,
    ) -> AuthenticatedKey {
        AuthenticatedKey {
            id: ApiKeyId::nil(),
            team_id: TeamId::nil(),
            name: "ci".to_owned(),
            key_prefix: LIVE_PREFIX.to_owned(),
            public_id: "a1b2c3d4".to_owned(),
            scopes: ScopeSet::new([Scope::PostsWrite]),
            workspace_id: None,
            expires_at,
            revoked_at,
            admin: false,
            created_by: None,
        }
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    #[test]
    fn authentication_goes_through_the_one_sanctioned_crossing() {
        // Not `select ... from api_keys`. A direct read would need the application role to be able
        // to see the whole table, which is the thing `0006` exists to avoid.
        assert!(
            AUTHENTICATE.contains("looptake_authenticate_api_key($1)"),
            "{AUTHENTICATE}"
        );
        assert!(!AUTHENTICATE.contains("from api_keys"), "{AUTHENTICATE}");

        let migration = include_str!("../migrations/0006_api_keys.sql");
        assert!(migration.contains("security definer"));
        assert!(migration.contains("set search_path = pg_catalog, public"));
    }

    #[test]
    fn the_lookup_returns_revoked_and_expired_keys() {
        // So the log line can say "that key was revoked in March and was used just now". What the
        // caller *tells the world* collapses to one `unauthorized`, which is the API layer's job.
        assert!(
            !AUTHENTICATE.contains("revoked_at is null"),
            "{AUTHENTICATE}"
        );
        // Selected but never filtered on: a filter would turn a revoked key into an unknown one in logs.
        assert!(
            !AUTHENTICATE.contains("where"),
            "no filter belongs here: {AUTHENTICATE}"
        );
        assert!(
            AUTHENTICATE.contains("expires_at"),
            "but the column is still returned"
        );
    }

    #[test]
    fn usability_is_the_two_conditions_and_nothing_else() {
        let now = at("2026-08-12T12:00:00Z");
        assert!(
            key(None, None).is_usable(now),
            "a key with no expiry never expires"
        );
        assert!(key(Some(at("2026-08-12T12:00:01Z")), None).is_usable(now));
        assert!(!key(Some(now), None).is_usable(now), "expiry is exclusive");
        assert!(!key(None, Some(now)).is_usable(now));
        assert!(!key(Some(at("2030-01-01T00:00:00Z")), Some(now)).is_usable(now));
    }

    #[test]
    fn a_hash_of_the_wrong_length_never_reaches_the_database() {
        // Both directions: the lookup answers "no such key" rather than asking Postgres to compare
        // a 16-byte value against a 32-byte column, and creation reports the truncation.
        assert_eq!(KEY_HASH_LEN, 32);
        let migration = include_str!("../migrations/0006_api_keys.sql");
        assert!(migration.contains("octet_length(key_hash) = 32"));
        assert!(migration.contains("char_length(public_id) = 8"));
        assert_eq!(PUBLIC_ID_LEN, 8);
    }

    #[test]
    fn the_prefixes_are_the_ones_the_constraint_accepts() {
        // A prefix the column refuses is a key the customer was shown and can never use.
        let migration = include_str!("../migrations/0006_api_keys.sql");
        assert!(migration.contains(&format!("'{LIVE_PREFIX}'")));
        assert!(migration.contains(&format!("'{TEST_PREFIX}'")));
        assert!(key(None, None).is_live());
    }

    #[test]
    fn the_insert_stamps_the_scoped_team_rather_than_taking_one() {
        // `NewApiKey` has no `team_id` field: the only team a key can be created for is the one the
        // transaction is scoped to, so there is no argument to get wrong.
        assert!(INSERT_KEY.contains("team_id"), "{INSERT_KEY}");
        assert!(
            !SELECT_KEYS.contains("team_id ="),
            "the policy filters, not the statement"
        );
    }

    #[test]
    fn revoked_keys_stay_in_the_listing() {
        // "When did we turn that off" is the question after an incident, and a list that hides
        // revoked keys cannot answer it.
        assert!(!SELECT_KEYS.contains("revoked_at is null"), "{SELECT_KEYS}");
        assert!(
            SELECT_KEYS.contains("order by created_at desc"),
            "{SELECT_KEYS}"
        );
    }
}
