//! A team's `ViceVox` connection, and the OAuth client this instance registered with `ViceVox`.
//!
//! The client precedes any team and takes [`Unscoped`]: `0120` gives it a hand-written policy that
//! lets every app session read and register it. A connection belongs to its team. [`lock`] reads it
//! with a row lock that holds until the scope ends, so one refresh runs per grant; see
//! `looptake_providers::Connector`. Every secret is sealed and this crate cannot open it.

use chrono::{DateTime, Utc};
use looptake_core::{
    Connection, ConnectionMethod, ConnectionState, Credential, OAuthClient, OAuthGrant,
    SealedToken, UserId,
};

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "method, status, access_token_encrypted, refresh_token_encrypted, \
     access_expires_at, client_id, scopes, organization_name, last_error, connected_at";

/// One connection with its client's secret and redirect URI. RLS confines it to the scope's team.
const SELECT: &str = "\
select c.method, c.status, c.access_token_encrypted, c.refresh_token_encrypted,
       c.access_expires_at, c.client_id, c.scopes, c.organization_name, c.last_error,
       c.connected_at, k.client_secret_encrypted, k.redirect_uri
  from vicevox_connections c
  left join vicevox_oauth_clients k on k.client_id = c.client_id";

/// [`SELECT`] with the row lock a refresh holds. `of c`: the client row is shared by every team
/// and stays free.
const LOCK: &str = "\
select c.method, c.status, c.access_token_encrypted, c.refresh_token_encrypted,
       c.access_expires_at, c.client_id, c.scopes, c.organization_name, c.last_error,
       c.connected_at, k.client_secret_encrypted, k.redirect_uri
  from vicevox_connections c
  left join vicevox_oauth_clients k on k.client_id = c.client_id
   for update of c";

// A new connection replaces the team's old one whole, whatever it held.
const UPSERT: &str = "\
insert into vicevox_connections (team_id, method, status, access_token_encrypted,
                                 refresh_token_encrypted, access_expires_at, client_id, scopes,
                                 organization_name, last_error, connected_by, connected_at)
values ($1, $2, 'connected', $3, $4, $5, $6, $7, $8, null, $9, $10)
on conflict (team_id) do update
   set method = excluded.method,
       status = 'connected',
       access_token_encrypted = excluded.access_token_encrypted,
       refresh_token_encrypted = excluded.refresh_token_encrypted,
       access_expires_at = excluded.access_expires_at,
       client_id = excluded.client_id,
       scopes = excluded.scopes,
       organization_name = excluded.organization_name,
       last_error = null,
       connected_by = excluded.connected_by,
       connected_at = excluded.connected_at";

// Only a working OAuth connection is renewed: one that was replaced or ended meanwhile is not.
const RENEW: &str = "\
update vicevox_connections
   set access_token_encrypted = $1,
       refresh_token_encrypted = $2,
       access_expires_at = $3,
       scopes = $4
 where status = 'connected' and method = 'oauth'";

const NEEDS_RECONNECT: &str = "\
update vicevox_connections
   set status = 'needs_reconnect',
       access_token_encrypted = null,
       refresh_token_encrypted = null,
       access_expires_at = null,
       last_error = $1";

const DELETE: &str = "delete from vicevox_connections";

const SELECT_CLIENT: &str = "\
select client_id, client_secret_encrypted, redirect_uri
  from vicevox_oauth_clients
 where issuer = $1 and redirect_uri = $2";

// Two replicas that register at once both reach `ViceVox`; the first row stays, and the second
// replica reads it back. The other registration is left unused.
const INSERT_CLIENT: &str = "\
insert into vicevox_oauth_clients (client_id, issuer, redirect_uri, client_secret_encrypted)
values ($1, $2, $3, $4)
on conflict (issuer, redirect_uri) do nothing";

/// What a new connection needs.
#[derive(Debug, Clone)]
pub struct NewConnection<'a> {
    /// The working credential.
    pub credential: &'a Credential,
    /// The permissions it holds.
    pub scopes: &'a [String],
    /// The `ViceVox` organization's name.
    pub organization: Option<&'a str>,
    /// Who connected it.
    pub connected_by: Option<UserId>,
    /// When.
    pub connected_at: DateTime<Utc>,
}

fn sealed(row: &sqlx::postgres::PgRow, column: &'static str) -> Result<SealedToken> {
    row.col::<String>(column).map(SealedToken::from_stored)
}

fn map(row: &sqlx::postgres::PgRow) -> Result<Connection> {
    let method: String = row.col("method")?;
    let method = ConnectionMethod::parse(&method).ok_or_else(|| DbError::InvalidRow {
        detail: format!("`{method}` is not a ViceVox connection method"),
    })?;
    let status: String = row.col("status")?;
    let state = match status.as_str() {
        "connected" => {
            let access = sealed(row, "access_token_encrypted")?;
            ConnectionState::Connected(match method {
                ConnectionMethod::ApiKey => Credential::ApiKey(access),
                ConnectionMethod::OAuth => Credential::OAuth(OAuthGrant {
                    access,
                    refresh: sealed(row, "refresh_token_encrypted")?,
                    expires_at: row.col("access_expires_at")?,
                    client: OAuthClient {
                        client_id: row.col("client_id")?,
                        secret: row
                            .col::<Option<String>>("client_secret_encrypted")?
                            .map(SealedToken::from_stored),
                        redirect_uri: row.col("redirect_uri")?,
                    },
                }),
            })
        }
        "needs_reconnect" => ConnectionState::NeedsReconnect {
            method,
            reason: row.col("last_error")?,
        },
        other => {
            return Err(DbError::InvalidRow {
                detail: format!("`{other}` is not a ViceVox connection status"),
            });
        }
    };
    Ok(Connection {
        state,
        scopes: row.col("scopes")?,
        organization: row.col("organization_name")?,
        connected_at: row.col("connected_at")?,
    })
}

/// The scope's team's connection.
pub async fn fetch(scope: &mut TeamScope<'_>) -> Result<Option<Connection>> {
    let row = sqlx::query(SELECT).fetch_optional(scope.conn()).await?;
    row.as_ref().map(map).transpose()
}

/// The scope's team's connection, locked until the scope commits or rolls back.
pub async fn lock(scope: &mut TeamScope<'_>) -> Result<Option<Connection>> {
    let row = sqlx::query(LOCK).fetch_optional(scope.conn()).await?;
    row.as_ref().map(map).transpose()
}

/// Store a new connection for the scope's team, replacing any.
pub async fn save(scope: &mut TeamScope<'_>, new: &NewConnection<'_>) -> Result<()> {
    let (refresh, expires_at, client_id) = match new.credential {
        Credential::ApiKey(_) => (None, None, None),
        Credential::OAuth(grant) => (
            Some(grant.refresh.as_str()),
            Some(grant.expires_at),
            Some(grant.client.client_id.as_str()),
        ),
    };
    let team = scope.team().as_uuid();
    sqlx::query(UPSERT)
        .bind(team)
        .bind(new.credential.method().as_str())
        .bind(new.credential.access().as_str())
        .bind(refresh)
        .bind(expires_at)
        .bind(client_id)
        .bind(new.scopes)
        .bind(new.organization)
        .bind(new.connected_by.map(UserId::as_uuid))
        .bind(new.connected_at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Store a refreshed grant. Answers `false` when the connection was replaced or ended meanwhile.
pub async fn renew(
    scope: &mut TeamScope<'_>,
    grant: &OAuthGrant,
    scopes: &[String],
) -> Result<bool> {
    let done = sqlx::query(RENEW)
        .bind(grant.access.as_str())
        .bind(grant.refresh.as_str())
        .bind(grant.expires_at)
        .bind(scopes)
        .execute(scope.conn())
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Destroy the secrets and record why the connection needs a reconnect.
pub async fn needs_reconnect(scope: &mut TeamScope<'_>, reason: &str) -> Result<()> {
    sqlx::query(NEEDS_RECONNECT)
        .bind(reason)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Delete the scope's team's connection. Accounts keep their rows.
pub async fn delete(scope: &mut TeamScope<'_>) -> Result<()> {
    sqlx::query(DELETE).execute(scope.conn()).await?;
    Ok(())
}

/// The client this instance registered at `issuer` for `redirect_uri`.
pub async fn client(
    db: Unscoped<'_>,
    issuer: &str,
    redirect_uri: &str,
) -> Result<Option<OAuthClient>> {
    let row = sqlx::query(SELECT_CLIENT)
        .bind(issuer)
        .bind(redirect_uri)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref()
        .map(|row| {
            Ok(OAuthClient {
                client_id: row.col("client_id")?,
                secret: row
                    .col::<Option<String>>("client_secret_encrypted")?
                    .map(SealedToken::from_stored),
                redirect_uri: row.col("redirect_uri")?,
            })
        })
        .transpose()
}

/// Store a registration, then read back the one that stands: a replica that registered at the same
/// moment may have stored its own first.
pub async fn save_client(
    db: Unscoped<'_>,
    issuer: &str,
    registered: &OAuthClient,
) -> Result<OAuthClient> {
    sqlx::query(INSERT_CLIENT)
        .bind(&registered.client_id)
        .bind(issuer)
        .bind(&registered.redirect_uri)
        .bind(registered.secret.as_ref().map(SealedToken::as_str))
        .execute(db.pool())
        .await?;
    client(db, issuer, &registered.redirect_uri)
        .await?
        .ok_or(DbError::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0120_vicevox_connection.sql");

    #[test]
    fn the_statements_read_and_write_every_column() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(SELECT.contains(column), "`{column}` missing from the read");
            assert!(MIGRATION.contains(column), "`{column}` missing from 0120");
        }
        for column in [
            "access_token_encrypted",
            "refresh_token_encrypted",
            "access_expires_at",
            "client_id",
            "scopes",
            "organization_name",
            "last_error",
        ] {
            assert!(
                UPSERT.contains(column),
                "`{column}` missing from the upsert"
            );
        }
    }

    #[test]
    fn a_refresh_locks_the_connection_and_not_the_shared_client() {
        assert!(LOCK.ends_with("for update of c"));
        assert_eq!(LOCK.strip_suffix("\n   for update of c"), Some(SELECT));
    }

    #[test]
    fn ending_a_connection_destroys_every_secret() {
        for column in [
            "access_token_encrypted = null",
            "refresh_token_encrypted = null",
            "access_expires_at = null",
        ] {
            assert!(NEEDS_RECONNECT.contains(column), "{column}");
        }
        assert!(MIGRATION.contains(
            "status = 'needs_reconnect'\n            and access_token_encrypted is null"
        ));
    }

    #[test]
    fn only_a_working_oauth_connection_is_renewed() {
        assert!(RENEW.contains("where status = 'connected' and method = 'oauth'"));
    }

    #[test]
    fn the_connection_is_tenant_scoped_and_the_client_is_not() {
        assert!(MIGRATION.contains("select looptake_enable_tenant_rls('vicevox_connections');"));
        assert!(MIGRATION.contains("create policy vicevox_oauth_clients_instance"));
        assert!(
            MIGRATION.contains("grant select, insert on vicevox_oauth_clients to looptake_app;")
        );
    }

    #[test]
    fn the_stored_methods_are_the_domain_ones() {
        for method in ConnectionMethod::ALL {
            assert!(
                MIGRATION.contains(&format!("'{}'", method.as_str())),
                "{method:?}"
            );
        }
    }
}
