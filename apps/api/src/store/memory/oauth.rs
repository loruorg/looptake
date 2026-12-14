//! [`super::super::OAuthStore`] over the in-memory tables, applying the statements' predicates.

use chrono::{DateTime, Utc};
use looptake_core::Clock as _;
use looptake_core::{TeamId, UserId};
use looptake_db::DbError;
use looptake_db::oauth::{
    Client, ClientKind, CodeRecord, ConnectedApp, Exchange, NewClient, NewCode, NewGrant, NewToken,
    Request, TokenKind, TokenRecord, fold_app,
};
use uuid::Uuid;

use super::MemoryStore;
use crate::store::{OAuthStore, Result};

/// The five OAuth tables. Grants, codes and tokens carry their team as the rows do.
#[derive(Debug, Default)]
pub(super) struct Tables {
    clients: Vec<Client>,
    requests: Vec<Request>,
    grants: Vec<GrantRow>,
    codes: Vec<CodeRow>,
    tokens: Vec<TokenRow>,
}

#[derive(Debug, Clone)]
struct GrantRow {
    id: Uuid,
    team: TeamId,
    user: UserId,
    client: Uuid,
    scopes: Vec<String>,
    resource: String,
    last_used_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
struct CodeRow {
    hash: Vec<u8>,
    team: TeamId,
    grant: Uuid,
    redirect_uri: String,
    code_challenge: String,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
struct TokenRow {
    id: Uuid,
    team: TeamId,
    grant: Uuid,
    kind: TokenKind,
    hash: Vec<u8>,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
}

impl Tables {
    fn grant(&self, id: Uuid) -> Option<&GrantRow> {
        self.grants.iter().find(|row| row.id == id)
    }

    /// `REVOKE_GRANT` and `REVOKE_GRANT_TOKENS`, inside one team.
    fn revoke_grant(&mut self, team: TeamId, grant: Uuid, at: DateTime<Utc>) {
        for row in self
            .grants
            .iter_mut()
            .filter(|row| row.team == team && row.id == grant && row.revoked_at.is_none())
        {
            row.revoked_at = Some(at);
        }
        for row in self
            .tokens
            .iter_mut()
            .filter(|row| row.team == team && row.grant == grant && row.revoked_at.is_none())
        {
            row.revoked_at = Some(at);
        }
    }

    fn insert_tokens(&mut self, team: TeamId, tokens: Vec<NewToken>) -> Result<()> {
        for token in tokens {
            if self.tokens.iter().any(|row| row.hash == token.token_hash) {
                return Err(DbError::Conflict {
                    constraint: "oauth_tokens_hash_key".to_owned(),
                });
            }
            self.tokens.push(TokenRow {
                id: token.id,
                team,
                grant: token.grant_id,
                kind: token.kind,
                hash: token.token_hash,
                expires_at: token.expires_at,
                used_at: None,
                revoked_at: None,
            });
        }
        Ok(())
    }
}

fn client_row(new: NewClient, created_at: DateTime<Utc>) -> Client {
    Client {
        id: new.id,
        client_id: new.client_id,
        kind: new.kind,
        client_name: new.client_name,
        client_uri: new.client_uri,
        logo_uri: new.logo_uri,
        redirect_uris: new.redirect_uris,
        grant_types: new.grant_types,
        token_endpoint_auth_method: new.token_endpoint_auth_method,
        secret_hash: new.secret_hash,
        fetched_at: new.fetched_at,
        created_at,
    }
}

impl MemoryStore {
    /// Move a stored code's expiry, for tests of the ten-minute window.
    pub fn expire_oauth_codes(&self, at: DateTime<Utc>) {
        for row in &mut self.inner.lock().oauth.codes {
            row.expires_at = at;
        }
    }

    /// Move every stored token's expiry, for tests of the access and refresh windows.
    pub fn expire_oauth_tokens(&self, kind: TokenKind, at: DateTime<Utc>) {
        for row in self
            .inner
            .lock()
            .oauth
            .tokens
            .iter_mut()
            .filter(|row| row.kind == kind)
        {
            row.expires_at = at;
        }
    }

    /// How many OAuth clients exist, for the registration tests.
    #[must_use]
    pub fn oauth_client_count(&self) -> usize {
        self.inner.lock().oauth.clients.len()
    }
}

#[async_trait::async_trait]
impl OAuthStore for MemoryStore {
    async fn register_oauth_client(&self, new: NewClient) -> Result<Client> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if inner
            .oauth
            .clients
            .iter()
            .any(|row| row.client_id == new.client_id)
        {
            return Err(DbError::Conflict {
                constraint: "oauth_clients_client_id_key".to_owned(),
            });
        }
        let row = client_row(new, now);
        inner.oauth.clients.push(row.clone());
        Ok(row)
    }

    async fn upsert_metadata_client(&self, new: NewClient) -> Result<Option<Client>> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if let Some(row) = inner
            .oauth
            .clients
            .iter_mut()
            .find(|row| row.client_id == new.client_id)
        {
            // `on conflict … where oauth_clients.kind = 'metadata'`.
            if row.kind != ClientKind::Metadata {
                return Ok(None);
            }
            row.client_name = new.client_name;
            row.client_uri = new.client_uri;
            row.logo_uri = new.logo_uri;
            row.redirect_uris = new.redirect_uris;
            row.grant_types = new.grant_types;
            row.token_endpoint_auth_method = new.token_endpoint_auth_method;
            row.fetched_at = new.fetched_at;
            return Ok(Some(row.clone()));
        }
        let row = client_row(
            NewClient {
                kind: ClientKind::Metadata,
                secret_hash: None,
                ..new
            },
            now,
        );
        inner.oauth.clients.push(row.clone());
        Ok(Some(row))
    }

    async fn oauth_client_by_client_id(&self, client_id: &str) -> Result<Option<Client>> {
        Ok(self
            .inner
            .lock()
            .oauth
            .clients
            .iter()
            .find(|row| row.client_id == client_id)
            .cloned())
    }

    async fn oauth_client(&self, id: Uuid) -> Result<Option<Client>> {
        Ok(self
            .inner
            .lock()
            .oauth
            .clients
            .iter()
            .find(|row| row.id == id)
            .cloned())
    }

    async fn create_oauth_request(&self, new: Request, now: DateTime<Utc>) -> Result<Request> {
        let mut inner = self.inner.lock();
        inner.oauth.requests.retain(|row| row.expires_at >= now);
        let row = Request {
            created_at: now,
            ..new
        };
        inner.oauth.requests.push(row.clone());
        Ok(row)
    }

    async fn oauth_request(&self, id: Uuid, now: DateTime<Utc>) -> Result<Option<Request>> {
        Ok(self
            .inner
            .lock()
            .oauth
            .requests
            .iter()
            .find(|row| row.id == id && row.expires_at > now)
            .cloned())
    }

    async fn take_oauth_request(&self, id: Uuid, now: DateTime<Utc>) -> Result<Option<Request>> {
        let mut inner = self.inner.lock();
        let Some(index) = inner
            .oauth
            .requests
            .iter()
            .position(|row| row.id == id && row.expires_at > now)
        else {
            return Ok(None);
        };
        Ok(Some(inner.oauth.requests.remove(index)))
    }

    async fn create_oauth_grant(&self, team: TeamId, grant: NewGrant, code: NewCode) -> Result<()> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        inner.oauth.grants.push(GrantRow {
            id: grant.id,
            team,
            user: grant.user_id,
            client: grant.client,
            scopes: grant.scopes,
            resource: grant.resource,
            last_used_at: None,
            revoked_at: None,
            created_at: now,
        });
        inner.oauth.codes.push(CodeRow {
            hash: code.code_hash,
            team,
            grant: grant.id,
            redirect_uri: code.redirect_uri,
            code_challenge: code.code_challenge,
            expires_at: code.expires_at,
            used_at: None,
        });
        Ok(())
    }

    async fn find_oauth_code(&self, code_hash: &[u8]) -> Result<Option<CodeRecord>> {
        let inner = self.inner.lock();
        let Some(code) = inner.oauth.codes.iter().find(|row| row.hash == code_hash) else {
            return Ok(None);
        };
        let Some(grant) = inner.oauth.grant(code.grant) else {
            return Ok(None);
        };
        Ok(Some(CodeRecord {
            grant_id: grant.id,
            team_id: code.team,
            user_id: grant.user,
            client: grant.client,
            scopes: grant.scopes.clone(),
            resource: grant.resource.clone(),
            redirect_uri: code.redirect_uri.clone(),
            code_challenge: code.code_challenge.clone(),
            expires_at: code.expires_at,
            used_at: code.used_at,
            grant_revoked_at: grant.revoked_at,
        }))
    }

    async fn exchange_oauth_code(
        &self,
        team: TeamId,
        code_hash: &[u8],
        grant: Uuid,
        tokens: Vec<NewToken>,
        at: DateTime<Utc>,
    ) -> Result<Exchange> {
        let mut inner = self.inner.lock();
        let spent = inner
            .oauth
            .codes
            .iter_mut()
            .find(|row| row.team == team && row.hash == code_hash && row.used_at.is_none())
            .map(|row| row.used_at = Some(at))
            .is_some();
        if !spent {
            inner.oauth.revoke_grant(team, grant, at);
            return Ok(Exchange::Replayed);
        }
        inner.oauth.insert_tokens(team, tokens)?;
        Ok(Exchange::Issued)
    }

    async fn authenticate_oauth_token(&self, token_hash: &[u8]) -> Result<Option<TokenRecord>> {
        let inner = self.inner.lock();
        let Some(token) = inner.oauth.tokens.iter().find(|row| row.hash == token_hash) else {
            return Ok(None);
        };
        let Some(grant) = inner.oauth.grant(token.grant) else {
            return Ok(None);
        };
        Ok(Some(TokenRecord {
            id: token.id,
            kind: token.kind,
            grant_id: grant.id,
            team_id: token.team,
            user_id: grant.user,
            client: grant.client,
            scopes: grant.scopes.clone(),
            resource: grant.resource.clone(),
            expires_at: token.expires_at,
            used_at: token.used_at,
            revoked_at: token.revoked_at,
            grant_revoked_at: grant.revoked_at,
        }))
    }

    async fn touch_oauth_grant(&self, grant: Uuid, at: DateTime<Utc>) -> Result<()> {
        if let Some(row) = self
            .inner
            .lock()
            .oauth
            .grants
            .iter_mut()
            .find(|row| row.id == grant)
            && row.last_used_at.is_none_or(|last| last < at)
        {
            row.last_used_at = Some(at);
        }
        Ok(())
    }

    async fn rotate_oauth_refresh(
        &self,
        team: TeamId,
        token: Uuid,
        grant: Uuid,
        tokens: Vec<NewToken>,
        at: DateTime<Utc>,
    ) -> Result<Exchange> {
        let mut inner = self.inner.lock();
        let spent = inner
            .oauth
            .tokens
            .iter_mut()
            .find(|row| {
                row.team == team
                    && row.id == token
                    && row.kind == TokenKind::Refresh
                    && row.used_at.is_none()
                    && row.revoked_at.is_none()
            })
            .map(|row| row.used_at = Some(at))
            .is_some();
        if !spent {
            inner.oauth.revoke_grant(team, grant, at);
            return Ok(Exchange::Replayed);
        }
        inner.oauth.insert_tokens(team, tokens)?;
        Ok(Exchange::Issued)
    }

    async fn revoke_oauth_grant(&self, team: TeamId, grant: Uuid, at: DateTime<Utc>) -> Result<()> {
        self.inner.lock().oauth.revoke_grant(team, grant, at);
        Ok(())
    }

    async fn revoke_oauth_token(&self, team: TeamId, token: Uuid, at: DateTime<Utc>) -> Result<()> {
        for row in self
            .inner
            .lock()
            .oauth
            .tokens
            .iter_mut()
            .filter(|row| row.team == team && row.id == token && row.revoked_at.is_none())
        {
            row.revoked_at = Some(at);
        }
        Ok(())
    }

    async fn oauth_apps(
        &self,
        team: TeamId,
        user: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ConnectedApp>> {
        let inner = self.inner.lock();
        let mut live: Vec<&GrantRow> = inner
            .oauth
            .grants
            .iter()
            .filter(|grant| grant.team == team && grant.user == user && grant.revoked_at.is_none())
            .filter(|grant| {
                inner.oauth.tokens.iter().any(|token| {
                    token.grant == grant.id
                        && token.kind == TokenKind::Refresh
                        && token.revoked_at.is_none()
                        && token.used_at.is_none()
                        && token.expires_at > now
                })
            })
            .collect();
        // `order by g.created_at desc, id`.
        live.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        let mut apps = Vec::new();
        for grant in live
            .into_iter()
            .take(usize::try_from(looptake_db::oauth::APPS_LIMIT).unwrap_or(usize::MAX))
        {
            let client = inner
                .oauth
                .clients
                .iter()
                .find(|row| row.id == grant.client);
            fold_app(
                &mut apps,
                ConnectedApp {
                    client: grant.client,
                    client_id: client.map_or_default(|row| row.client_id.clone()),
                    client_name: client.and_then(|row| row.client_name.clone()),
                    client_uri: client.and_then(|row| row.client_uri.clone()),
                    logo_uri: client.and_then(|row| row.logo_uri.clone()),
                    scopes: grant.scopes.clone(),
                    last_used_at: grant.last_used_at,
                    created_at: grant.created_at,
                },
            );
        }
        Ok(apps)
    }

    async fn revoke_oauth_app(
        &self,
        team: TeamId,
        user: UserId,
        client: Uuid,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        let mut inner = self.inner.lock();
        let grants: Vec<Uuid> = inner
            .oauth
            .grants
            .iter()
            .filter(|row| {
                row.team == team
                    && row.user == user
                    && row.client == client
                    && row.revoked_at.is_none()
            })
            .map(|row| row.id)
            .collect();
        for grant in &grants {
            inner.oauth.revoke_grant(team, *grant, at);
        }
        Ok(u64::try_from(grants.len()).unwrap_or(u64::MAX))
    }
}
