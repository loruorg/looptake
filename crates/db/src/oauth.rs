//! OAuth 2.1 for the hosted MCP server: clients, pending requests, grants, codes and tokens.
//!
//! Clients and pending requests precede any tenant and take [`Unscoped`]. Grants, codes and tokens
//! belong to a team; management and issuing take a [`TeamScope`]. The token endpoint and the bearer
//! check discover the team, so they read through the `security definer` lookups in
//! `0096_oauth.sql` (hash in, at most one row out), as API keys do. Single use (codes) and rotation
//! (refresh tokens) are a conditional `update … where used_at is null` inside the team's scope, so
//! two concurrent exchanges cannot both win.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// The length of every stored credential hash. SHA-256, and the columns have a CHECK saying so.
pub const HASH_LEN: usize = 32;

/// The most live grants one listing reads.
pub const APPS_LIMIT: i64 = 500;

/// How many expired requests one new request sweeps.
pub const SWEEP_BATCH: i64 = 50;

/// How a client came to exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientKind {
    /// Dynamic Client Registration (RFC 7591). The id is ours.
    Registered,
    /// A Client ID Metadata Document: the id is an https URL we read the metadata from.
    Metadata,
}

impl ClientKind {
    /// The stored word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Metadata => "metadata",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "registered" => Ok(Self::Registered),
            "metadata" => Ok(Self::Metadata),
            other => Err(DbError::InvalidRow {
                detail: format!("`{other}` is not an OAuth client kind"),
            }),
        }
    }
}

/// An OAuth client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// Our row id. Grants point at it.
    pub id: Uuid,
    /// The `client_id` the client presents.
    pub client_id: String,
    pub kind: ClientKind,
    pub client_name: Option<String>,
    pub client_uri: Option<String>,
    pub logo_uri: Option<String>,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    /// `none`, `client_secret_post` or `client_secret_basic`.
    pub token_endpoint_auth_method: String,
    /// SHA-256 of the secret, for a confidential client.
    pub secret_hash: Option<Vec<u8>>,
    /// When a metadata document was last read.
    pub fetched_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// What a new or refreshed client needs.
#[derive(Debug, Clone)]
pub struct NewClient {
    pub id: Uuid,
    pub client_id: String,
    pub kind: ClientKind,
    pub client_name: Option<String>,
    pub client_uri: Option<String>,
    pub logo_uri: Option<String>,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub token_endpoint_auth_method: String,
    pub secret_hash: Option<Vec<u8>>,
    pub fetched_at: Option<DateTime<Utc>>,
}

/// An authorization request waiting for the person's decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: Uuid,
    /// The client's row id.
    pub client: Uuid,
    pub redirect_uri: String,
    /// OAuth scope words.
    pub scopes: Vec<String>,
    pub state: String,
    pub code_challenge: String,
    pub resource: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

/// A grant, as the consent decision creates it. The team is the scope's.
#[derive(Debug, Clone)]
pub struct NewGrant {
    pub id: Uuid,
    pub user_id: UserId,
    pub client: Uuid,
    pub scopes: Vec<String>,
    pub resource: String,
}

/// A code, issued with its grant. Only the hash is stored.
#[derive(Debug, Clone)]
pub struct NewCode {
    pub code_hash: Vec<u8>,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub expires_at: DateTime<Utc>,
}

/// What [`find_code`] returns: the code and the grant it was issued under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRecord {
    pub grant_id: Uuid,
    pub team_id: TeamId,
    pub user_id: UserId,
    pub client: Uuid,
    pub scopes: Vec<String>,
    pub resource: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub grant_revoked_at: Option<DateTime<Utc>>,
}

/// Which of the two token kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Access,
    Refresh,
}

impl TokenKind {
    /// The stored word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Refresh => "refresh",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "access" => Ok(Self::Access),
            "refresh" => Ok(Self::Refresh),
            other => Err(DbError::InvalidRow {
                detail: format!("`{other}` is not an OAuth token kind"),
            }),
        }
    }
}

/// A token to store. Only the hash.
#[derive(Debug, Clone)]
pub struct NewToken {
    pub id: Uuid,
    pub grant_id: Uuid,
    pub kind: TokenKind,
    pub token_hash: Vec<u8>,
    pub expires_at: DateTime<Utc>,
}

/// What [`authenticate`] returns: the token and the grant it belongs to. No hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRecord {
    pub id: Uuid,
    pub kind: TokenKind,
    pub grant_id: Uuid,
    pub team_id: TeamId,
    pub user_id: UserId,
    pub client: Uuid,
    pub scopes: Vec<String>,
    pub resource: String,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub grant_revoked_at: Option<DateTime<Utc>>,
}

impl TokenRecord {
    /// Whether this token may still be used at `now`. A rotated refresh token is not: using it
    /// again is the reuse the caller must answer by revoking the grant.
    #[must_use]
    pub fn is_usable(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none()
            && self.grant_revoked_at.is_none()
            && self.used_at.is_none()
            && self.expires_at > now
    }
}

/// What a single-use exchange found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exchange {
    /// The credential was unused and is now spent; the new tokens are stored.
    Issued,
    /// It was spent already. The grant and every token under it are now revoked.
    Replayed,
}

/// One client the person has connected, across its grants in this team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedApp {
    /// The client's row id: what the revoke names.
    pub client: Uuid,
    /// The `client_id` it presents, for a name when it gave none.
    pub client_id: String,
    pub client_name: Option<String>,
    pub client_uri: Option<String>,
    pub logo_uri: Option<String>,
    /// The union of the live grants' scope words.
    pub scopes: Vec<String>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
const CLIENT_COLUMNS: &str = "id, client_id, kind, client_name, client_uri, logo_uri, \
     redirect_uris, grant_types, token_endpoint_auth_method, secret_hash, fetched_at, created_at";

const INSERT_CLIENT: &str = "\
insert into oauth_clients (id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris,
                           grant_types, token_endpoint_auth_method, secret_hash, fetched_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
returning id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris, grant_types,
          token_endpoint_auth_method, secret_hash, fetched_at, created_at";

// A metadata document is re-read once an hour; the row keeps its id, so grants survive.
const UPSERT_METADATA_CLIENT: &str = "\
insert into oauth_clients (id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris,
                           grant_types, token_endpoint_auth_method, secret_hash, fetched_at)
values ($1, $2, 'metadata', $3, $4, $5, $6, $7, $8, null, $9)
on conflict (client_id) do update
   set client_name = excluded.client_name,
       client_uri = excluded.client_uri,
       logo_uri = excluded.logo_uri,
       redirect_uris = excluded.redirect_uris,
       grant_types = excluded.grant_types,
       token_endpoint_auth_method = excluded.token_endpoint_auth_method,
       fetched_at = excluded.fetched_at
 where oauth_clients.kind = 'metadata'
returning id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris, grant_types,
          token_endpoint_auth_method, secret_hash, fetched_at, created_at";

const SELECT_CLIENT_BY_CLIENT_ID: &str = "\
select id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris, grant_types,
       token_endpoint_auth_method, secret_hash, fetched_at, created_at
  from oauth_clients
 where client_id = $1";

const SELECT_CLIENT: &str = "\
select id, client_id, kind, client_name, client_uri, logo_uri, redirect_uris, grant_types,
       token_endpoint_auth_method, secret_hash, fetched_at, created_at
  from oauth_clients
 where id = $1";

const SWEEP_REQUESTS: &str = "\
delete from oauth_requests
 where id in (select id from oauth_requests
              where expires_at < $1
              order by expires_at, id
              limit $2)";

const INSERT_REQUEST: &str = "\
insert into oauth_requests (id, client_id, redirect_uri, scopes, state, code_challenge, resource,
                            expires_at)
values ($1, $2, $3, $4, $5, $6, $7, $8)
returning id, client_id, redirect_uri, scopes, state, code_challenge, resource, expires_at,
          created_at";

const SELECT_LIVE_REQUEST: &str = "\
select id, client_id, redirect_uri, scopes, state, code_challenge, resource, expires_at, created_at
  from oauth_requests
 where id = $1 and expires_at > $2";

// Single use: the decision deletes the row it acts on, so a second decision finds nothing.
const TAKE_REQUEST: &str = "\
delete from oauth_requests
 where id = $1 and expires_at > $2
returning id, client_id, redirect_uri, scopes, state, code_challenge, resource, expires_at,
          created_at";

const INSERT_GRANT: &str = "\
insert into oauth_grants (id, team_id, user_id, client_id, scopes, resource)
values ($1, $2, $3, $4, $5, $6)";

const INSERT_CODE: &str = "\
insert into oauth_codes (code_hash, team_id, grant_id, redirect_uri, code_challenge, expires_at)
values ($1, $2, $3, $4, $5, $6)";

const FIND_CODE: &str = "\
select grant_id, team_id, user_id, client_id, scopes, resource, redirect_uri, code_challenge,
       expires_at, used_at, grant_revoked_at
  from looptake_oauth_find_code($1)";

const SPEND_CODE: &str = "\
update oauth_codes set used_at = $2
 where code_hash = $1 and used_at is null
returning grant_id";

const AUTHENTICATE: &str = "\
select id, kind, grant_id, team_id, user_id, client_id, scopes, resource, expires_at, used_at,
       revoked_at, grant_revoked_at
  from looptake_oauth_authenticate($1)";

const TOUCH_GRANT: &str = "select looptake_oauth_touch_grant($1, $2)";

const ROTATE_REFRESH: &str = "\
update oauth_tokens set used_at = $2
 where id = $1 and kind = 'refresh' and used_at is null and revoked_at is null
returning id";

const INSERT_TOKEN: &str = "\
insert into oauth_tokens (id, team_id, grant_id, kind, token_hash, expires_at)
values ($1, $2, $3, $4, $5, $6)";

const REVOKE_GRANT: &str =
    "update oauth_grants set revoked_at = $2 where id = $1 and revoked_at is null";

const REVOKE_GRANT_TOKENS: &str =
    "update oauth_tokens set revoked_at = $2 where grant_id = $1 and revoked_at is null";

const REVOKE_TOKEN: &str =
    "update oauth_tokens set revoked_at = $2 where id = $1 and revoked_at is null";

// One row per live grant: the grant stands and a refresh token under it can still be used. The
// listing folds them per client.
const SELECT_APP_GRANTS: &str = "\
select g.id, c.id as client, c.client_id, c.client_name, c.client_uri, c.logo_uri, g.scopes,
       g.last_used_at, g.created_at
  from oauth_grants g
  join oauth_clients c on c.id = g.client_id
 where g.user_id = $1
   and g.revoked_at is null
   and exists (select 1 from oauth_tokens t
                where t.grant_id = g.id and t.kind = 'refresh'
                  and t.revoked_at is null and t.used_at is null and t.expires_at > $2)
 order by g.created_at desc, id
 limit $3";

const REVOKE_APP_GRANTS: &str = "\
update oauth_grants set revoked_at = $3
 where user_id = $1 and client_id = $2 and revoked_at is null
returning id";

fn texts(row: &sqlx::postgres::PgRow, column: &'static str) -> Result<Vec<String>> {
    row.col(column)
}

fn map_client(row: &sqlx::postgres::PgRow) -> Result<Client> {
    let kind: String = row.col("kind")?;
    Ok(Client {
        id: row.col("id")?,
        client_id: row.col("client_id")?,
        kind: ClientKind::parse(&kind)?,
        client_name: row.col("client_name")?,
        client_uri: row.col("client_uri")?,
        logo_uri: row.col("logo_uri")?,
        redirect_uris: texts(row, "redirect_uris")?,
        grant_types: texts(row, "grant_types")?,
        token_endpoint_auth_method: row.col("token_endpoint_auth_method")?,
        secret_hash: row.col("secret_hash")?,
        fetched_at: row.col("fetched_at")?,
        created_at: row.col("created_at")?,
    })
}

fn map_request(row: &sqlx::postgres::PgRow) -> Result<Request> {
    Ok(Request {
        id: row.col("id")?,
        client: row.col("client_id")?,
        redirect_uri: row.col("redirect_uri")?,
        scopes: texts(row, "scopes")?,
        state: row.col("state")?,
        code_challenge: row.col("code_challenge")?,
        resource: row.col("resource")?,
        expires_at: row.col("expires_at")?,
        created_at: row.col("created_at")?,
    })
}

fn map_code(row: &sqlx::postgres::PgRow) -> Result<CodeRecord> {
    Ok(CodeRecord {
        grant_id: row.col("grant_id")?,
        team_id: row.id("team_id")?,
        user_id: row.id("user_id")?,
        client: row.col("client_id")?,
        scopes: texts(row, "scopes")?,
        resource: row.col("resource")?,
        redirect_uri: row.col("redirect_uri")?,
        code_challenge: row.col("code_challenge")?,
        expires_at: row.col("expires_at")?,
        used_at: row.col("used_at")?,
        grant_revoked_at: row.col("grant_revoked_at")?,
    })
}

fn map_token(row: &sqlx::postgres::PgRow) -> Result<TokenRecord> {
    let kind: String = row.col("kind")?;
    Ok(TokenRecord {
        id: row.col("id")?,
        kind: TokenKind::parse(&kind)?,
        grant_id: row.col("grant_id")?,
        team_id: row.id("team_id")?,
        user_id: row.id("user_id")?,
        client: row.col("client_id")?,
        scopes: texts(row, "scopes")?,
        resource: row.col("resource")?,
        expires_at: row.col("expires_at")?,
        used_at: row.col("used_at")?,
        revoked_at: row.col("revoked_at")?,
        grant_revoked_at: row.col("grant_revoked_at")?,
    })
}

fn check_hash(hash: &[u8], what: &str) -> Result<()> {
    if hash.len() == HASH_LEN {
        Ok(())
    } else {
        Err(DbError::InvalidRow {
            detail: format!(
                "an OAuth {what} hash must be {HASH_LEN} bytes, got {}",
                hash.len()
            ),
        })
    }
}

// ── clients ──

/// Store a registered client.
pub async fn register_client(db: Unscoped<'_>, new: &NewClient) -> Result<Client> {
    if let Some(hash) = &new.secret_hash {
        check_hash(hash, "client secret")?;
    }
    let row = sqlx::query(INSERT_CLIENT)
        .bind(new.id)
        .bind(&new.client_id)
        .bind(new.kind.as_str())
        .bind(&new.client_name)
        .bind(&new.client_uri)
        .bind(&new.logo_uri)
        .bind(&new.redirect_uris)
        .bind(&new.grant_types)
        .bind(&new.token_endpoint_auth_method)
        .bind(&new.secret_hash)
        .bind(new.fetched_at)
        .fetch_one(db.pool())
        .await?;
    map_client(&row)
}

/// Store or refresh a metadata-document client. `None` when the URL is already a registered
/// client's id, which a document must never overwrite.
pub async fn upsert_metadata_client(db: Unscoped<'_>, new: &NewClient) -> Result<Option<Client>> {
    let row = sqlx::query(UPSERT_METADATA_CLIENT)
        .bind(new.id)
        .bind(&new.client_id)
        .bind(&new.client_name)
        .bind(&new.client_uri)
        .bind(&new.logo_uri)
        .bind(&new.redirect_uris)
        .bind(&new.grant_types)
        .bind(&new.token_endpoint_auth_method)
        .bind(new.fetched_at)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_client).transpose()
}

/// The client that presents this `client_id`.
pub async fn client_by_client_id(db: Unscoped<'_>, client_id: &str) -> Result<Option<Client>> {
    let row = sqlx::query(SELECT_CLIENT_BY_CLIENT_ID)
        .bind(client_id)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_client).transpose()
}

/// A client by our row id.
pub async fn client(db: Unscoped<'_>, id: Uuid) -> Result<Option<Client>> {
    let row = sqlx::query(SELECT_CLIENT)
        .bind(id)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_client).transpose()
}

// ── pending requests ──

/// Store a request, sweeping a batch of expired ones first so the table stays small.
pub async fn create_request(
    db: Unscoped<'_>,
    new: &Request,
    now: DateTime<Utc>,
) -> Result<Request> {
    sqlx::query(SWEEP_REQUESTS)
        .bind(now)
        .bind(SWEEP_BATCH)
        .execute(db.pool())
        .await?;
    let row = sqlx::query(INSERT_REQUEST)
        .bind(new.id)
        .bind(new.client)
        .bind(&new.redirect_uri)
        .bind(&new.scopes)
        .bind(&new.state)
        .bind(&new.code_challenge)
        .bind(&new.resource)
        .bind(new.expires_at)
        .fetch_one(db.pool())
        .await?;
    map_request(&row)
}

/// A request that has not expired.
pub async fn live_request(
    db: Unscoped<'_>,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<Request>> {
    let row = sqlx::query(SELECT_LIVE_REQUEST)
        .bind(id)
        .bind(now)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_request).transpose()
}

/// Remove a live request and return it. A second call returns `None`.
pub async fn take_request(
    db: Unscoped<'_>,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<Request>> {
    let row = sqlx::query(TAKE_REQUEST)
        .bind(id)
        .bind(now)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_request).transpose()
}

// ── grants and codes ──

/// Store a grant and its code for the scoped team.
pub async fn create_grant(
    scope: &mut TeamScope<'_>,
    grant: &NewGrant,
    code: &NewCode,
) -> Result<()> {
    check_hash(&code.code_hash, "code")?;
    let team = scope.team().as_uuid();
    sqlx::query(INSERT_GRANT)
        .bind(grant.id)
        .bind(team)
        .bind(grant.user_id.as_uuid())
        .bind(grant.client)
        .bind(&grant.scopes)
        .bind(&grant.resource)
        .execute(scope.conn())
        .await?;
    sqlx::query(INSERT_CODE)
        .bind(&code.code_hash)
        .bind(team)
        .bind(grant.id)
        .bind(&code.redirect_uri)
        .bind(&code.code_challenge)
        .bind(code.expires_at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Resolve a code hash, spent and expired codes included. `None` only for an unknown hash.
pub async fn find_code(db: Unscoped<'_>, code_hash: &[u8]) -> Result<Option<CodeRecord>> {
    if code_hash.len() != HASH_LEN {
        return Ok(None);
    }
    let row = sqlx::query(FIND_CODE)
        .bind(code_hash)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_code).transpose()
}

/// Spend a code and store the tokens it buys, or, when it was spent already, revoke its grant.
pub async fn exchange_code(
    scope: &mut TeamScope<'_>,
    code_hash: &[u8],
    grant_id: Uuid,
    tokens: &[NewToken],
    at: DateTime<Utc>,
) -> Result<Exchange> {
    let spent = sqlx::query(SPEND_CODE)
        .bind(code_hash)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    if spent.is_none() {
        revoke_grant(scope, grant_id, at).await?;
        return Ok(Exchange::Replayed);
    }
    insert_tokens(scope, tokens).await?;
    Ok(Exchange::Issued)
}

// ── tokens ──

/// Resolve a token hash, revoked, rotated and expired tokens included.
pub async fn authenticate(db: Unscoped<'_>, token_hash: &[u8]) -> Result<Option<TokenRecord>> {
    if token_hash.len() != HASH_LEN {
        return Ok(None);
    }
    let row = sqlx::query(AUTHENTICATE)
        .bind(token_hash)
        .fetch_optional(db.pool())
        .await?;
    row.as_ref().map(map_token).transpose()
}

/// Record that a grant was used. Fire and forget; never moves `last_used_at` backwards.
pub async fn touch_grant(db: Unscoped<'_>, id: Uuid, at: DateTime<Utc>) -> Result<()> {
    sqlx::query(TOUCH_GRANT)
        .bind(id)
        .bind(at)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Rotate a refresh token: spend it and store its successors, or, when it was spent already,
/// revoke its whole grant (reuse detection).
pub async fn rotate_refresh(
    scope: &mut TeamScope<'_>,
    token: Uuid,
    grant_id: Uuid,
    tokens: &[NewToken],
    at: DateTime<Utc>,
) -> Result<Exchange> {
    let spent = sqlx::query(ROTATE_REFRESH)
        .bind(token)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    if spent.is_none() {
        revoke_grant(scope, grant_id, at).await?;
        return Ok(Exchange::Replayed);
    }
    insert_tokens(scope, tokens).await?;
    Ok(Exchange::Issued)
}

async fn insert_tokens(scope: &mut TeamScope<'_>, tokens: &[NewToken]) -> Result<()> {
    let team = scope.team().as_uuid();
    for token in tokens {
        check_hash(&token.token_hash, "token")?;
        sqlx::query(INSERT_TOKEN)
            .bind(token.id)
            .bind(team)
            .bind(token.grant_id)
            .bind(token.kind.as_str())
            .bind(&token.token_hash)
            .bind(token.expires_at)
            .execute(scope.conn())
            .await?;
    }
    Ok(())
}

/// Revoke a grant and every token under it.
pub async fn revoke_grant(
    scope: &mut TeamScope<'_>,
    grant_id: Uuid,
    at: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(REVOKE_GRANT)
        .bind(grant_id)
        .bind(at)
        .execute(scope.conn())
        .await?;
    sqlx::query(REVOKE_GRANT_TOKENS)
        .bind(grant_id)
        .bind(at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Revoke one token.
pub async fn revoke_token(scope: &mut TeamScope<'_>, token: Uuid, at: DateTime<Utc>) -> Result<()> {
    sqlx::query(REVOKE_TOKEN)
        .bind(token)
        .bind(at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

// ── connected apps ──

/// The clients this person has live grants for in the scoped team, newest first, one entry per
/// client: the union of the grants' scope words, the latest use and the first connection.
pub async fn apps(
    scope: &mut TeamScope<'_>,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Vec<ConnectedApp>> {
    let rows = sqlx::query(SELECT_APP_GRANTS)
        .bind(user.as_uuid())
        .bind(now)
        .bind(APPS_LIMIT)
        .fetch_all(scope.conn())
        .await?;
    let mut apps: Vec<ConnectedApp> = Vec::new();
    for row in &rows {
        let grant = ConnectedApp {
            client: row.col("client")?,
            client_id: row.col("client_id")?,
            client_name: row.col("client_name")?,
            client_uri: row.col("client_uri")?,
            logo_uri: row.col("logo_uri")?,
            scopes: texts(row, "scopes")?,
            last_used_at: row.col("last_used_at")?,
            created_at: row.col("created_at")?,
        };
        fold_app(&mut apps, grant);
    }
    Ok(apps)
}

/// Fold one live grant into the per-client list, which keeps first-seen order. Shared with the
/// in-memory store so both list the same way.
pub fn fold_app(apps: &mut Vec<ConnectedApp>, grant: ConnectedApp) {
    if let Some(app) = apps.iter_mut().find(|app| app.client == grant.client) {
        for word in grant.scopes {
            if !app.scopes.contains(&word) {
                app.scopes.push(word);
            }
        }
        app.last_used_at = app.last_used_at.max(grant.last_used_at);
        app.created_at = app.created_at.min(grant.created_at);
    } else {
        apps.push(grant);
    }
}

/// Revoke every grant this person gave one client in the scoped team, and their tokens. Returns
/// how many grants were live.
pub async fn revoke_app(
    scope: &mut TeamScope<'_>,
    user: UserId,
    client: Uuid,
    at: DateTime<Utc>,
) -> Result<u64> {
    let rows = sqlx::query(REVOKE_APP_GRANTS)
        .bind(user.as_uuid())
        .bind(client)
        .bind(at)
        .fetch_all(scope.conn())
        .await?;
    for row in &rows {
        let grant: Uuid = row.col("id")?;
        sqlx::query(REVOKE_GRANT_TOKENS)
            .bind(grant)
            .bind(at)
            .execute(scope.conn())
            .await?;
    }
    Ok(u64::try_from(rows.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("oauth.rs");
    const MIGRATION: &str = include_str!("../migrations/0096_oauth.sql");

    #[test]
    fn every_statement_binds_what_it_names() {
        for (name, sql) in [
            ("INSERT_CLIENT", INSERT_CLIENT),
            ("UPSERT_METADATA_CLIENT", UPSERT_METADATA_CLIENT),
            ("SELECT_CLIENT_BY_CLIENT_ID", SELECT_CLIENT_BY_CLIENT_ID),
            ("SELECT_CLIENT", SELECT_CLIENT),
            ("SWEEP_REQUESTS", SWEEP_REQUESTS),
            ("INSERT_REQUEST", INSERT_REQUEST),
            ("SELECT_LIVE_REQUEST", SELECT_LIVE_REQUEST),
            ("TAKE_REQUEST", TAKE_REQUEST),
            ("INSERT_GRANT", INSERT_GRANT),
            ("INSERT_CODE", INSERT_CODE),
            ("FIND_CODE", FIND_CODE),
            ("SPEND_CODE", SPEND_CODE),
            ("AUTHENTICATE", AUTHENTICATE),
            ("TOUCH_GRANT", TOUCH_GRANT),
            ("ROTATE_REFRESH", ROTATE_REFRESH),
            ("INSERT_TOKEN", INSERT_TOKEN),
            ("REVOKE_GRANT", REVOKE_GRANT),
            ("REVOKE_TOKEN", REVOKE_TOKEN),
            ("SELECT_APP_GRANTS", SELECT_APP_GRANTS),
            ("REVOKE_APP_GRANTS", REVOKE_APP_GRANTS),
        ] {
            crate::bind_audit::assert_agree(SOURCE, name, sql);
        }
    }

    #[test]
    fn the_client_columns_are_the_ones_every_client_statement_returns() {
        let listed: Vec<&str> = CLIENT_COLUMNS.split(", ").collect();
        for sql in [
            INSERT_CLIENT,
            UPSERT_METADATA_CLIENT,
            SELECT_CLIENT_BY_CLIENT_ID,
            SELECT_CLIENT,
        ] {
            for column in &listed {
                assert!(sql.contains(column), "{column} missing from {sql}");
            }
        }
    }

    #[test]
    fn credentials_are_read_through_the_sanctioned_crossings() {
        // Not `from oauth_tokens` or `from oauth_codes`: the application role sees one team at a
        // time, and these two run before the team is known.
        assert!(AUTHENTICATE.contains("looptake_oauth_authenticate($1)"));
        assert!(!AUTHENTICATE.contains("from oauth_tokens"));
        assert!(FIND_CODE.contains("looptake_oauth_find_code($1)"));
        assert!(!FIND_CODE.contains("from oauth_codes"));
        for function in [
            "looptake_oauth_authenticate(p_token_hash bytea)",
            "looptake_oauth_find_code(p_code_hash bytea)",
            "looptake_oauth_touch_grant(p_id uuid, p_at timestamptz)",
        ] {
            let at = MIGRATION.find(function).expect("the function is declared");
            let body = &MIGRATION[at..];
            let end = body.find("$$;").expect("the body closes");
            assert!(body[..end].contains("security definer"), "{function}");
            assert!(
                body[..end].contains("set search_path = pg_catalog, public"),
                "{function}"
            );
        }
    }

    #[test]
    fn single_use_is_a_conditional_update() {
        // The `used_at is null` predicate is what lets exactly one of two concurrent exchanges win.
        assert!(SPEND_CODE.contains("used_at is null"));
        assert!(ROTATE_REFRESH.contains("used_at is null"));
        assert!(TAKE_REQUEST.contains("delete from oauth_requests"));
    }

    #[test]
    fn the_lookups_return_spent_and_revoked_credentials() {
        // So the caller can tell a replay (revoke the grant) from an unknown string.
        assert!(!AUTHENTICATE.contains("where"));
        assert!(!FIND_CODE.contains("where"));
        assert!(AUTHENTICATE.contains("used_at"));
        assert!(FIND_CODE.contains("used_at"));
    }

    #[test]
    fn the_hash_length_is_the_columns() {
        assert_eq!(HASH_LEN, 32);
        assert!(MIGRATION.contains("octet_length(token_hash) = 32"));
        assert!(MIGRATION.contains("octet_length(code_hash) = 32"));
        assert!(MIGRATION.contains("octet_length(secret_hash) = 32"));
    }

    #[test]
    fn a_rotated_refresh_token_is_not_usable() {
        let now = DateTime::parse_from_rfc3339("2026-10-29T12:00:00Z")
            .expect("instant")
            .with_timezone(&Utc);
        let token = TokenRecord {
            id: Uuid::nil(),
            kind: TokenKind::Refresh,
            grant_id: Uuid::nil(),
            team_id: TeamId::nil(),
            user_id: UserId::nil(),
            client: Uuid::nil(),
            scopes: vec!["read".to_owned()],
            resource: "https://looptake.test/mcp".to_owned(),
            expires_at: now + chrono::Duration::days(1),
            used_at: None,
            revoked_at: None,
            grant_revoked_at: None,
        };
        assert!(token.is_usable(now));
        assert!(
            !TokenRecord {
                used_at: Some(now),
                ..token.clone()
            }
            .is_usable(now)
        );
        assert!(
            !TokenRecord {
                revoked_at: Some(now),
                ..token.clone()
            }
            .is_usable(now)
        );
        assert!(
            !TokenRecord {
                grant_revoked_at: Some(now),
                ..token.clone()
            }
            .is_usable(now)
        );
        assert!(
            !TokenRecord {
                expires_at: now,
                ..token
            }
            .is_usable(now)
        );
    }

    #[test]
    fn connected_apps_fold_per_client() {
        let at = |text: &str| {
            DateTime::parse_from_rfc3339(text)
                .expect("instant")
                .with_timezone(&Utc)
        };
        let one = Uuid::from_u128(1);
        let grant =
            |client: Uuid, scopes: &[&str], used: Option<&str>, created: &str| ConnectedApp {
                client,
                client_id: String::new(),
                client_name: None,
                client_uri: None,
                logo_uri: None,
                scopes: scopes.iter().map(|word| (*word).to_owned()).collect(),
                last_used_at: used.map(at),
                created_at: at(created),
            };
        let mut apps = Vec::new();
        fold_app(
            &mut apps,
            grant(one, &["read"], None, "2026-10-02T00:00:00Z"),
        );
        fold_app(
            &mut apps,
            grant(Uuid::from_u128(2), &["read"], None, "2026-10-01T00:00:00Z"),
        );
        fold_app(
            &mut apps,
            grant(
                one,
                &["read", "publish"],
                Some("2026-10-03T00:00:00Z"),
                "2026-09-01T00:00:00Z",
            ),
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(
            apps[0].scopes,
            vec!["read".to_owned(), "publish".to_owned()]
        );
        assert_eq!(apps[0].last_used_at, Some(at("2026-10-03T00:00:00Z")));
        assert_eq!(apps[0].created_at, at("2026-09-01T00:00:00Z"));
    }
}
