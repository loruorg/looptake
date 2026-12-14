//! Connecting, and the guard that makes an unscoped tenant query impossible to write.
//!
//! RLS fails closed (an unset `looptake.team_id` returns zero rows), so the scope is a type:
//! repository functions take a [`TeamScope`], which needs a [`TeamId`]. Forgetting it is a type
//! error. Scope settings use `set_config(..., true)`, which is `SET LOCAL` with a bound value, so a pooled
//! connection cannot carry one tenant into another's request.
//!
//! [`Unscoped`] is for the operations that precede a tenant. This is the complete list:
//!
//! - **Identity.** Sign-up, log-in, session lookup and password reset. `users` and `sessions` carry
//!   no policy (`0003_users.sql`).
//! - **API key authentication.** `looptake_authenticate_api_key` decides the team.
//! - **The job queue and the short-link resolver.** A worker drains every tenant's work; a link
//!   visitor has no tenant.
//! - **The external review-link resolver, the shared analytics report and the share link.** Each
//!   takes a key (a share link's token), returns one row, writes nothing, and yields the team for
//!   an ordinary [`TeamScope`].
//! - **The instance's `ViceVox` OAuth client.** [`crate::vicevox::client`] and
//!   [`crate::vicevox::save_client`]: one registration for the whole instance (`0120`).
//! - **A person's own memberships.** [`crate::teams::members::for_user`] lists a user's teams for the
//!   team switch and decides nothing. It is a policy (`0042_own_memberships.sql`) on
//!   `looptake.user_id`, not a `security definer` function, so it opens a transaction.

use std::time::Duration;

use looptake_core::{TeamId, UserId};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{PgConnection, Postgres, Transaction};

use crate::error::Result;

/// The setting row-level security reads the tenant from.
pub const TEAM_SETTING: &str = "looptake.team_id";

/// The setting the audit log reads the acting user from.
///
/// Separate from the team because a background worker acts for a team with no user.
pub const USER_SETTING: &str = "looptake.user_id";

/// Set to `on` in a platform admin transaction. Read by the `*_platform_*` policies in `0060`.
pub const PLATFORM_SETTING: &str = "looptake.platform";

/// Pin a setting to the current transaction. `$1` setting name, `$2` value.
///
/// `set_config(..., true)` *is* `SET LOCAL`; see the module docs for why it is written this way.
pub const SET_LOCAL_SQL: &str = "select set_config($1, $2, true)";

/// The connect-time assertion that the role is subject to its own policies.
///
/// Defined in `0025_app_roles.sql`; it raises on failure, so success is the only check.
pub const ASSERT_APP_ROLE_SQL: &str = "select looptake_assert_app_role()";

/// The readiness probe: every tenant table has row-level security, forced and policied.
pub const ASSERT_RLS_COMPLETE_SQL: &str = "select looptake_assert_rls_complete()";

/// Smallest pool that is not a deadlock.
const MIN_POOL_CONNECTIONS: u32 = 1;

/// Largest pool one process may open.
///
/// Postgres's `max_connections` (default 100) is shared by every process in the deployment.
const MAX_POOL_CONNECTIONS: u32 = 64;

/// How a pool is built.
///
/// Every field has a safe default. The setters clamp rather than reject, because the values come from
/// environment variables and a stray zero must not stop a deploy from booting.
#[derive(Debug, Clone)]
pub struct PoolConfig {
    url: String,
    max_connections: u32,
    min_connections: u32,
    acquire_timeout: Duration,
    idle_timeout: Option<Duration>,
    max_lifetime: Option<Duration>,
    statement_timeout: Duration,
    application_name: String,
}

impl PoolConfig {
    /// Defaults, for `url`.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            max_connections: 16,
            min_connections: 1,
            acquire_timeout: Duration::from_secs(5),
            // Half of a typical load balancer's idle cut-off, so the pool closes the connection first.
            idle_timeout: Some(Duration::from_secs(150)),
            max_lifetime: Some(Duration::from_mins(30)),
            // A long statement holds a connection and possibly a row lock that blocks a publish.
            statement_timeout: Duration::from_secs(15),
            application_name: "looptake".to_owned(),
        }
    }

    /// Cap the pool, clamped to `1..=64`.
    #[must_use]
    pub fn with_max_connections(mut self, max: u32) -> Self {
        self.max_connections = max.clamp(MIN_POOL_CONNECTIONS, MAX_POOL_CONNECTIONS);
        // `PgPoolOptions` panics when the floor exceeds the ceiling, so pull the floor down.
        self.min_connections = self.min_connections.min(self.max_connections);
        self
    }

    /// Keep this many connections warm, clamped to at most the maximum.
    #[must_use]
    pub fn with_min_connections(mut self, min: u32) -> Self {
        self.min_connections = min.min(self.max_connections);
        self
    }

    /// How long a caller waits for a free connection before giving up.
    #[must_use]
    pub fn with_acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout.max(Duration::from_millis(1));
        self
    }

    /// The server-side `statement_timeout` applied to every connection.
    #[must_use]
    pub fn with_statement_timeout(mut self, timeout: Duration) -> Self {
        self.statement_timeout = timeout.max(Duration::from_millis(1));
        self
    }

    /// The `application_name` this process reports, which `pg_stat_activity` shows.
    #[must_use]
    pub fn with_application_name(mut self, name: impl Into<String>) -> Self {
        self.application_name = name.into();
        self
    }

    /// The pool ceiling.
    #[must_use]
    pub const fn max_connections(&self) -> u32 {
        self.max_connections
    }

    /// The pool floor.
    #[must_use]
    pub const fn min_connections(&self) -> u32 {
        self.min_connections
    }

    /// The server-side statement timeout, in whole milliseconds, as Postgres wants it.
    #[must_use]
    pub fn statement_timeout_ms(&self) -> String {
        // `max(1)` because `statement_timeout = 0` means no timeout in Postgres.
        self.statement_timeout.as_millis().max(1).to_string()
    }
}

/// A connection pool that has proved it is subject to row-level security.
///
/// Cheap to clone: the inner pool is an `Arc`, so handing one to every axum handler costs nothing.
#[derive(Debug, Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    /// Open a pool and refuse to return it if the connected role escapes tenancy.
    ///
    /// `looptake_assert_app_role()` raises when the role is a superuser, has `BYPASSRLS`, or owns tables
    /// (owners skip unforced policies). Each would look like working software, so it is checked first.
    ///
    /// A failure arrives as [`DbError::Sql`] carrying the function's own message.
    pub async fn connect(config: &PoolConfig) -> Result<Self> {
        let db = Self::connect_unchecked(config).await?;
        db.assert_app_role().await?;
        Ok(db)
    }

    /// Connect WITHOUT the role assertion.
    ///
    /// Only for the migration runner (`looptake-server migrate`), which must connect as the schema owner, the
    /// role [`Self::connect`] rejects. A separate name, not a `bool` flag, so it is visible in review.
    ///
    /// Every long-lived process uses [`Self::connect`].
    pub async fn connect_unchecked(config: &PoolConfig) -> Result<Self> {
        let options: PgConnectOptions = config
            .url
            .parse::<PgConnectOptions>()?
            .application_name(&config.application_name)
            // Set on the connection, so it also bounds statements outside a transaction.
            .options([("statement_timeout", config.statement_timeout_ms().as_str())]);

        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .min_connections(config.min_connections)
            .acquire_timeout(config.acquire_timeout)
            .idle_timeout(config.idle_timeout)
            .max_lifetime(config.max_lifetime)
            .connect_with(options)
            .await?;

        Ok(Self { pool })
    }

    /// Wrap a pool somebody else built.
    ///
    /// Does **not** run the role check. Every long-lived process should use [`Self::connect`].
    #[must_use]
    pub const fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// The underlying pool, for the migration runner and for health checks.
    #[must_use]
    pub const fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Apply every migration in `migrations/`.
    ///
    /// Run as the schema owner, not as [`crate::APP_ROLE`]: the application role is granted no
    /// DDL, which is the point of it.
    pub async fn migrate(&self) -> Result<()> {
        crate::MIGRATOR.run(&self.pool).await?;
        Ok(())
    }

    /// Create the login role `app_url` names when it does not exist: `LOGIN`, the password in the
    /// URL, and membership of [`crate::WORKER_ROLE`], which includes [`crate::APP_ROLE`]. So a
    /// fresh install needs no SQL by hand.
    ///
    /// Run as the schema owner, after [`Self::migrate`]. An existing role is left as it is, and
    /// [`Self::connect`] still checks whatever role the app connects as. Names and passwords are
    /// quoted by Postgres (`format` with `%I` and `%L`), never by string building here.
    pub async fn ensure_login_role(&self, app_url: &str) -> Result<LoginRole> {
        let parsed = url::Url::parse(app_url).map_err(|_| {
            crate::DbError::Sql(sqlx::Error::Configuration(
                "DATABASE_URL is not a URL".into(),
            ))
        })?;
        let decode = |raw: &str| {
            percent_encoding::percent_decode_str(raw)
                .decode_utf8()
                .map_or_else(|_| String::new(), std::borrow::Cow::into_owned)
        };
        let role = decode(parsed.username());
        let password = parsed.password().map_or_else(String::new, decode);
        if role.is_empty() || password.is_empty() {
            return Err(crate::DbError::Sql(sqlx::Error::Configuration(
                "DATABASE_URL must name a role and its password".into(),
            )));
        }

        let owner: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&self.pool)
            .await?;
        if owner == role {
            return Ok(LoginRole::IsOwner(role));
        }
        let exists: bool =
            sqlx::query_scalar("select exists (select 1 from pg_roles where rolname = $1)")
                .bind(&role)
                .fetch_one(&self.pool)
                .await?;
        if exists {
            return Ok(LoginRole::Exists(role));
        }

        let create: String =
            sqlx::query_scalar("select format('create role %I login password %L', $1, $2)")
                .bind(&role)
                .bind(&password)
                .fetch_one(&self.pool)
                .await?;
        let grant: String = sqlx::query_scalar("select format('grant %I to %I', $1, $2)")
            .bind(crate::WORKER_ROLE)
            .bind(&role)
            .fetch_one(&self.pool)
            .await?;
        let mut tx = self.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(create))
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(grant))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(LoginRole::Created(role))
    }

    /// Re-run the connect-time role assertion.
    pub async fn assert_app_role(&self) -> Result<()> {
        sqlx::query(ASSERT_APP_ROLE_SQL).execute(&self.pool).await?;
        Ok(())
    }

    /// The readiness probe: assert every tenant table still has a complete policy.
    ///
    /// Also exposed here so a deploy after an out-of-band migration that forgot a policy is not ready.
    pub async fn assert_rls_complete(&self) -> Result<()> {
        sqlx::query(ASSERT_RLS_COMPLETE_SQL)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Begin a transaction pinned to `team`.
    ///
    /// Every repository function in this crate takes the result. Nothing else does.
    pub async fn scope(&self, team: TeamId) -> Result<TeamScope<'_>> {
        self.open(TenantScope::new(team)).await
    }

    /// Begin a transaction pinned to `team`, acting as `actor`.
    ///
    /// The actor reaches the audit log through `looptake_current_user_id()`. Use this on any path a
    /// human initiated; use [`Self::scope`] for the worker, which has no human actor.
    pub async fn scope_as(&self, team: TeamId, actor: UserId) -> Result<TeamScope<'_>> {
        self.open(TenantScope::with_actor(team, actor)).await
    }

    /// A handle for the operations that precede a tenant. See the module docs for the closed list.
    #[must_use]
    pub const fn unscoped(&self) -> Unscoped<'_> {
        Unscoped { pool: &self.pool }
    }

    /// A listener on `channel`, on a connection of its own. It reconnects by itself after a drop.
    ///
    /// # Errors
    ///
    /// [`crate::DbError`] when the connection or the `LISTEN` fails.
    pub async fn listen(&self, channel: &str) -> Result<sqlx::postgres::PgListener> {
        let mut listener = sqlx::postgres::PgListener::connect_with(&self.pool).await?;
        listener.listen(channel).await?;
        Ok(listener)
    }

    /// A platform admin transaction: cross-tenant reads, no tenant writes.
    ///
    /// Only `/api/admin` opens one, after it has checked the caller is a platform admin.
    pub async fn platform(&self) -> Result<PlatformScope<'_>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(SET_LOCAL_SQL)
            .bind(PLATFORM_SETTING)
            .bind("on")
            .execute(&mut *tx)
            .await?;
        Ok(PlatformScope { tx })
    }

    async fn open(&self, scope: TenantScope) -> Result<TeamScope<'_>> {
        let mut tx = self.pool.begin().await?;
        for statement in scope.statements() {
            sqlx::query(SET_LOCAL_SQL)
                .bind(statement.setting)
                .bind(statement.value)
                .execute(&mut *tx)
                .await?;
        }
        Ok(TeamScope { scope, tx })
    }
}

/// One `SET LOCAL`, as a setting name and a value to bind.
///
/// A value type, so [`TenantScope::statements`] can be tested without a database and the value is
/// always a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeStatement {
    /// The Postgres setting name, always one of the two constants in this module.
    pub setting: &'static str,
    /// The value to bind, already rendered as the text `set_config` takes.
    pub value: String,
}

/// Which tenant a transaction is pinned to, and who is acting.
///
/// Split from [`TeamScope`] so which settings get written is a pure function a test can check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenantScope {
    team: TeamId,
    actor: Option<UserId>,
}

impl TenantScope {
    /// A machine actor — the worker, a webhook consumer, an API key.
    #[must_use]
    pub const fn new(team: TeamId) -> Self {
        Self { team, actor: None }
    }

    /// A human actor.
    #[must_use]
    pub const fn with_actor(team: TeamId, actor: UserId) -> Self {
        Self {
            team,
            actor: Some(actor),
        }
    }

    /// The tenant.
    #[must_use]
    pub const fn team(self) -> TeamId {
        self.team
    }

    /// The acting user, if a human started this.
    #[must_use]
    pub const fn actor(self) -> Option<UserId> {
        self.actor
    }

    /// The settings to pin, in order.
    ///
    /// The team always. The user only when there is one; no empty string is sent for a missing user.
    #[must_use]
    pub fn statements(self) -> Vec<ScopeStatement> {
        let mut statements = vec![ScopeStatement {
            setting: TEAM_SETTING,
            value: self.team.as_uuid().to_string(),
        }];
        if let Some(actor) = self.actor {
            statements.push(ScopeStatement {
                setting: USER_SETTING,
                value: actor.as_uuid().to_string(),
            });
        }
        statements
    }
}

/// An open transaction pinned to one team.
///
/// Held by `&mut` through every repository call, so the request is one transaction: a spend and its
/// ledger row commit together or not at all. Dropping without [`Self::commit`] rolls back.
pub struct TeamScope<'a> {
    scope: TenantScope,
    tx: Transaction<'a, Postgres>,
}

impl TeamScope<'_> {
    /// The tenant every statement in this transaction is confined to.
    #[must_use]
    pub const fn team(&self) -> TeamId {
        self.scope.team()
    }

    /// The acting user, if a human started this.
    #[must_use]
    pub const fn actor(&self) -> Option<UserId> {
        self.scope.actor()
    }

    /// The scope as a value, for code that wants to report it without holding the transaction.
    #[must_use]
    pub const fn tenant(&self) -> TenantScope {
        self.scope
    }

    /// Commit.
    pub async fn commit(self) -> Result<()> {
        self.tx.commit().await?;
        Ok(())
    }

    /// Roll back explicitly.
    ///
    /// Dropping does the same; this makes the rollback visible in the code.
    pub async fn rollback(self) -> Result<()> {
        self.tx.rollback().await?;
        Ok(())
    }

    /// The connection, for this crate's repositories only.
    pub(crate) fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }
}

impl std::fmt::Debug for TeamScope<'_> {
    /// Names the tenant and nothing else; the connection would print a connection string.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeamScope")
            .field("team", &self.scope.team())
            .field("actor", &self.scope.actor())
            .finish_non_exhaustive()
    }
}

/// A handle for the operations that legitimately precede a tenant.
///
/// The complete list is in the module docs; anything else should take a [`TeamScope`]. Borrows the
/// pool so it cannot be stored and carried elsewhere.
#[derive(Debug, Clone, Copy)]
pub struct Unscoped<'a> {
    pool: &'a PgPool,
}

impl<'a> Unscoped<'a> {
    pub(crate) const fn pool(self) -> &'a PgPool {
        self.pool
    }
}

/// An open platform admin transaction. See [`Db::platform`].
pub struct PlatformScope<'a> {
    tx: Transaction<'a, Postgres>,
}

impl PlatformScope<'_> {
    pub async fn commit(self) -> Result<()> {
        self.tx.commit().await?;
        Ok(())
    }

    pub(crate) fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }
}

impl std::fmt::Debug for PlatformScope<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformScope").finish_non_exhaustive()
    }
}

/// What [`Db::ensure_login_role`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginRole {
    /// Made now.
    Created(String),
    /// There already; left as it is.
    Exists(String),
    /// The URL names the schema owner, which the app must not connect as. `connect` says so.
    IsOwner(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn team() -> TeamId {
        TeamId::from_uuid(Uuid::from_u128(0x0192_3f5a_7c11_4d2e_9b3a_5f60_1122_3344))
    }

    fn user() -> UserId {
        UserId::from_uuid(Uuid::from_u128(0x0192_3f5a_7c11_4d2e_9b3a_5f60_5566_7788))
    }

    #[test]
    fn the_scope_statement_is_transaction_local() {
        // `SET` without `LOCAL` would carry a tenant's identity into the next request on the connection.
        assert!(SET_LOCAL_SQL.contains("set_config"), "{SET_LOCAL_SQL}");
        assert!(
            SET_LOCAL_SQL.contains(", true)"),
            "the is_local argument must be a literal `true`: {SET_LOCAL_SQL}"
        );
    }

    #[test]
    fn the_scope_statement_binds_rather_than_interpolates() {
        // The value is bound, so the statement stays safe if the parameter type ever widens.
        assert!(SET_LOCAL_SQL.contains("$1"), "{SET_LOCAL_SQL}");
        assert!(SET_LOCAL_SQL.contains("$2"), "{SET_LOCAL_SQL}");
        assert!(
            !SET_LOCAL_SQL.contains('\''),
            "no literal may appear in it: {SET_LOCAL_SQL}"
        );
    }

    #[test]
    fn a_machine_scope_sets_the_team_and_no_user() {
        // The worker acts with no human, so no user setting is written.
        let statements = TenantScope::new(team()).statements();
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].setting, TEAM_SETTING);
        assert_eq!(statements[0].value, team().as_uuid().to_string());
    }

    #[test]
    fn a_human_scope_sets_both() {
        let statements = TenantScope::with_actor(team(), user()).statements();
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].setting, TEAM_SETTING);
        assert_eq!(statements[1].setting, USER_SETTING);
        assert_eq!(statements[1].value, user().as_uuid().to_string());
    }

    #[test]
    fn the_team_setting_is_the_one_the_policies_read() {
        // Every policy reads this exact name. A typo disables tenancy everywhere, silently.
        let foundation = include_str!("../migrations/0001_foundation.sql");
        assert!(foundation.contains(&format!("current_setting('{TEAM_SETTING}', true)")));
        assert!(foundation.contains(&format!("current_setting('{USER_SETTING}', true)")));
    }

    #[test]
    fn a_scope_cannot_be_built_without_a_team() {
        // The compiler is the guarantee: `TenantScope` has no `Default`, no argument-free `new()`, and
        // private fields.
        //
        // ```compile_fail
        // let _ = looptake_db::TenantScope::default();
        // ```
        let scope = TenantScope::new(team());
        assert_eq!(scope.team(), team());
        assert_eq!(scope.actor(), None);
    }

    #[test]
    fn the_pool_size_is_clamped_rather_than_trusted() {
        // These come from environment variables: a zero must not give an empty pool, and an extra digit
        // must not exhaust `max_connections`.
        assert_eq!(
            PoolConfig::new("postgres:///x")
                .with_max_connections(0)
                .max_connections(),
            1
        );
        assert_eq!(
            PoolConfig::new("postgres:///x")
                .with_max_connections(10_000)
                .max_connections(),
            MAX_POOL_CONNECTIONS
        );
    }

    #[test]
    fn the_pool_floor_never_exceeds_its_ceiling() {
        // `PgPoolOptions` panics on that, which would turn bad config into a crash loop.
        let config = PoolConfig::new("postgres:///x")
            .with_min_connections(40)
            .with_max_connections(4);
        assert!(config.min_connections() <= config.max_connections());
        let config = PoolConfig::new("postgres:///x")
            .with_max_connections(4)
            .with_min_connections(40);
        assert_eq!(config.min_connections(), 4);
    }

    #[test]
    fn a_sub_millisecond_statement_timeout_does_not_become_no_timeout() {
        // `statement_timeout = 0` means unlimited, so a small duration must not round to zero.
        let config =
            PoolConfig::new("postgres:///x").with_statement_timeout(Duration::from_micros(10));
        assert_eq!(config.statement_timeout_ms(), "1");
        assert_eq!(
            PoolConfig::new("postgres:///x")
                .with_statement_timeout(Duration::from_secs(30))
                .statement_timeout_ms(),
            "30000"
        );
    }
}
