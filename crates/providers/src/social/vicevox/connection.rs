//! A team's `ViceVox` connection: its sealed secrets, and an access token that always works.
//!
//! Every `ViceVox` call takes an [`ApiKey`] and cannot tell an OAuth access token from a pasted
//! key. [`Connector::access_token`] gives one that works: a pasted key as it is, an OAuth access
//! token refreshed first when it has less than [`looptake_core::vicevox::REFRESH_MARGIN_SECONDS`]
//! left.
//!
//! A refresh rotates the refresh token, and `ViceVox` revokes the grant when an old one comes back.
//! So a refresh runs only under the store's lock on the team's connection (a row lock in Postgres),
//! and a caller that waited for the lock finds the new token and refreshes nothing. A refresh that
//! `ViceVox` answers with `invalid_grant` marks the connection [`RECONNECT`].

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use looptake_core::{
    Clock, Connection, ConnectionState, Credential, Entropy, OAuthClient, OAuthGrant, SealedToken,
    TeamId, UserId,
};

use super::oauth::{ClientAuth, OAuth, Registration, Tokens};
use crate::{ApiKey, ProviderError, ProviderResult, TokenAad, TokenVault};

/// What a call answers when the team has no `ViceVox` connection.
pub const NOT_CONNECTED: &str = "ViceVox is not connected. Connect ViceVox in Accounts.";

/// Why a connection needs a reconnect after `ViceVox` revoked the grant.
pub const RECONNECT: &str = "ViceVox ended Looptake's access. Connect ViceVox again in Accounts.";

/// Why a connection needs a reconnect after `ViceVox` refused its token.
pub const REFUSED: &str = "ViceVox refused Looptake's access. Connect ViceVox again in Accounts.";

/// A failure to give a token: the store's, or `ViceVox`'s and the connection's.
#[derive(Debug)]
pub enum ConnectionError<E> {
    /// The store failed.
    Store(E),
    /// `ViceVox` failed, or the connection does not work: [`NOT_CONNECTED`], [`RECONNECT`].
    Provider(ProviderError),
}

impl<E> From<ProviderError> for ConnectionError<E> {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

/// Where the teams' connections are stored. Each app's store implements it; the Postgres ones lock
/// the row, [`MemoryConnections`] holds one mutex per team.
#[async_trait]
pub trait ConnectionStore: Send + Sync {
    /// The store's error.
    type Error: Send;

    /// The team's connection, without a lock.
    async fn connection(&self, team: TeamId) -> Result<Option<Connection>, Self::Error>;

    /// Lock the team's connection until the lock is settled or dropped. A second caller waits.
    async fn lock(
        &self,
        team: TeamId,
    ) -> Result<Box<dyn ConnectionLock<Error = Self::Error> + '_>, Self::Error>;
}

/// A team's connection, held so nobody else refreshes it. Dropping it changes nothing.
#[async_trait]
pub trait ConnectionLock: Send {
    /// The store's error.
    type Error;

    /// The connection as it is now, read under the lock.
    fn connection(&self) -> Option<&Connection>;

    /// Store a refreshed grant, then release the lock.
    async fn renew(
        self: Box<Self>,
        grant: &OAuthGrant,
        scopes: &[String],
    ) -> Result<(), Self::Error>;

    /// Destroy the secrets and record why the connection needs a reconnect, then release the lock.
    async fn needs_reconnect(self: Box<Self>, reason: &str) -> Result<(), Self::Error>;
}

/// Seals, opens and refreshes `ViceVox` credentials.
pub struct Connector {
    oauth: OAuth,
    vault: TokenVault,
    clock: Arc<dyn Clock>,
    entropy: Arc<dyn Entropy>,
}

impl fmt::Debug for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connector")
            .field("oauth", &self.oauth)
            .finish_non_exhaustive()
    }
}

/// What a team's access token is bound to.
fn access_binding(team: TeamId) -> String {
    format!("vicevox/team/{team}/access")
}

/// What a team's refresh token is bound to.
fn refresh_binding(team: TeamId) -> String {
    format!("vicevox/team/{team}/refresh")
}

/// What a started authorization is bound to.
fn pending_binding(team: TeamId, user: UserId) -> String {
    format!("vicevox/team/{team}/pending/{user}")
}

/// What the instance's client secret is bound to.
fn client_binding(client_id: &str) -> String {
    format!("vicevox/client/{client_id}")
}

impl Connector {
    /// A connector for `oauth`, sealing with `vault`.
    #[must_use]
    pub fn new(
        oauth: OAuth,
        vault: TokenVault,
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> Self {
        Self {
            oauth,
            vault,
            clock,
            entropy,
        }
    }

    /// The authorization server.
    #[must_use]
    pub const fn oauth(&self) -> &OAuth {
        &self.oauth
    }

    fn seal(&self, plaintext: &str, binding: &str) -> ProviderResult<SealedToken> {
        self.vault
            .seal(plaintext, &TokenAad::new(binding), self.entropy.as_ref())
    }

    fn open(&self, sealed: &SealedToken, binding: &str) -> ProviderResult<ApiKey> {
        self.vault.open(sealed, &TokenAad::new(binding))
    }

    /// A registration as it is stored: the secret sealed to its `client_id`.
    ///
    /// # Errors
    ///
    /// When sealing fails.
    pub fn client(
        &self,
        registration: &Registration,
        redirect_uri: &str,
    ) -> ProviderResult<OAuthClient> {
        let secret = registration
            .client_secret
            .as_ref()
            .map(|secret| self.seal(secret.expose(), &client_binding(&registration.client_id)))
            .transpose()?;
        Ok(OAuthClient {
            client_id: registration.client_id.clone(),
            secret,
            redirect_uri: redirect_uri.to_owned(),
        })
    }

    fn client_secret(&self, client: &OAuthClient) -> ProviderResult<Option<ApiKey>> {
        client
            .secret
            .as_ref()
            .map(|secret| self.open(secret, &client_binding(&client.client_id)))
            .transpose()
    }

    /// A pasted API key, sealed for `team`.
    ///
    /// # Errors
    ///
    /// When sealing fails.
    pub fn api_key(&self, team: TeamId, key: &ApiKey) -> ProviderResult<Credential> {
        Ok(Credential::ApiKey(
            self.seal(key.expose(), &access_binding(team))?,
        ))
    }

    fn grant(
        &self,
        team: TeamId,
        tokens: &Tokens,
        client: &OAuthClient,
        now: DateTime<Utc>,
    ) -> ProviderResult<OAuthGrant> {
        let lifetime = Duration::from_std(tokens.expires_in)
            .map_err(|_| ProviderError::Config("ViceVox gave an access token with no end"))?;
        Ok(OAuthGrant {
            access: self.seal(tokens.access.expose(), &access_binding(team))?,
            refresh: self.seal(tokens.refresh.expose(), &refresh_binding(team))?,
            expires_at: now + lifetime,
            client: client.clone(),
        })
    }

    /// Exchange the callback's code for a grant, sealed for `team`, and the permissions it has.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unauthorized`] for a spent, expired or foreign code.
    pub async fn exchange(
        &self,
        team: TeamId,
        client: &OAuthClient,
        code: &str,
        verifier: &ApiKey,
    ) -> ProviderResult<(OAuthGrant, Vec<String>)> {
        let secret = self.client_secret(client)?;
        let auth = ClientAuth {
            client_id: &client.client_id,
            secret: secret.as_ref(),
        };
        let now = self.clock.now();
        let tokens = self
            .oauth
            .exchange(auth, code, verifier, &client.redirect_uri)
            .await?;
        let grant = self.grant(team, &tokens, client, now)?;
        Ok((grant, tokens.scopes))
    }

    /// Seal what a started authorization keeps until the person comes back, bound to the team and
    /// the person, so another person's browser cannot finish it.
    ///
    /// # Errors
    ///
    /// When sealing fails.
    pub fn seal_pending(
        &self,
        team: TeamId,
        user: UserId,
        plaintext: &str,
    ) -> ProviderResult<SealedToken> {
        self.seal(plaintext, &pending_binding(team, user))
    }

    /// Open what [`Self::seal_pending`] sealed.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when it was sealed for another team or person, or not at all.
    pub fn open_pending(
        &self,
        team: TeamId,
        user: UserId,
        sealed: &SealedToken,
    ) -> ProviderResult<ApiKey> {
        self.open(sealed, &pending_binding(team, user))
    }

    /// Open the access token of a working credential.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the stored token does not open for `team`.
    pub fn open_access(&self, team: TeamId, credential: &Credential) -> ProviderResult<ApiKey> {
        self.open(credential.access(), &access_binding(team))
    }

    /// An access token for `team` that works for at least the refresh margin, refreshed first when
    /// it has to be.
    ///
    /// A refresh that fails on the way (a timeout, a `5xx`) keeps the stored grant and answers the
    /// old access token while it still works.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] with [`NOT_CONNECTED`], or with [`RECONNECT`] once `ViceVox`
    /// revoked the grant. A store error as the store's.
    pub async fn access_token<S>(
        &self,
        store: &S,
        team: TeamId,
    ) -> Result<ApiKey, ConnectionError<S::Error>>
    where
        S: ConnectionStore + ?Sized,
    {
        let connection = store
            .connection(team)
            .await
            .map_err(ConnectionError::Store)?;
        let credential = usable(connection.as_ref())?;
        if !credential.needs_refresh(self.clock.now()) {
            return Ok(self.open_access(team, credential)?);
        }

        let lock = store.lock(team).await.map_err(ConnectionError::Store)?;
        let credential = usable(lock.connection())?.clone();
        let Credential::OAuth(grant) = &credential else {
            // Replaced by a pasted key while this caller waited.
            return Ok(self.open_access(team, &credential)?);
        };
        let now = self.clock.now();
        if !credential.needs_refresh(now) {
            // Another caller refreshed it while this one waited for the lock.
            return Ok(self.open_access(team, &credential)?);
        }

        match self.refresh(team, grant, now).await {
            Ok((renewed, scopes)) => {
                lock.renew(&renewed, &scopes)
                    .await
                    .map_err(ConnectionError::Store)?;
                Ok(self.open(&renewed.access, &access_binding(team))?)
            }
            Err(ProviderError::Unauthorized { .. }) => {
                tracing::warn!(%team, "ViceVox revoked the grant; the connection needs a reconnect");
                lock.needs_reconnect(RECONNECT)
                    .await
                    .map_err(ConnectionError::Store)?;
                Err(ProviderError::Config(RECONNECT).into())
            }
            Err(error) if credential.is_live(now) => {
                tracing::warn!(%team, %error, "a ViceVox refresh failed; the access token still works");
                drop(lock);
                Ok(self.open_access(team, &credential)?)
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn refresh(
        &self,
        team: TeamId,
        grant: &OAuthGrant,
        now: DateTime<Utc>,
    ) -> ProviderResult<(OAuthGrant, Vec<String>)> {
        let secret = self.client_secret(&grant.client)?;
        let refresh = self.open(&grant.refresh, &refresh_binding(team))?;
        let auth = ClientAuth {
            client_id: &grant.client.client_id,
            secret: secret.as_ref(),
        };
        let tokens = self.oauth.refresh(auth, &refresh).await?;
        let renewed = self.grant(team, &tokens, &grant.client, now)?;
        Ok((renewed, tokens.scopes))
    }

    /// `ViceVox` answered `used` with a `401`: mark the connection for a reconnect, unless a
    /// refresh replaced the token since `used` was read. A refresh makes the old access token stop
    /// at once, so a call that was on the way meets a `401` that says nothing about the grant.
    ///
    /// Answers whether the connection is now marked.
    ///
    /// # Errors
    ///
    /// A store error as the store's.
    pub async fn refused<S>(
        &self,
        store: &S,
        team: TeamId,
        used: &ApiKey,
    ) -> Result<bool, ConnectionError<S::Error>>
    where
        S: ConnectionStore + ?Sized,
    {
        let lock = store.lock(team).await.map_err(ConnectionError::Store)?;
        let Some(credential) = lock.connection().and_then(Connection::credential) else {
            return Ok(false);
        };
        if self.open_access(team, credential)?.expose() != used.expose() {
            return Ok(false);
        }
        lock.needs_reconnect(REFUSED)
            .await
            .map_err(ConnectionError::Store)?;
        Ok(true)
    }

    /// End Looptake's access in `ViceVox`: revoke an OAuth grant. A pasted key stays valid in
    /// `ViceVox`; only its owner can revoke it there.
    ///
    /// # Errors
    ///
    /// When `ViceVox` cannot be reached. A grant that is already gone is not an error.
    pub async fn revoke(&self, team: TeamId, credential: &Credential) -> ProviderResult<()> {
        let Credential::OAuth(grant) = credential else {
            return Ok(());
        };
        let secret = self.client_secret(&grant.client)?;
        let refresh = self.open(&grant.refresh, &refresh_binding(team))?;
        let auth = ClientAuth {
            client_id: &grant.client.client_id,
            secret: secret.as_ref(),
        };
        match self.oauth.revoke(auth, &refresh).await {
            Err(ProviderError::Unauthorized { .. }) | Ok(()) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// The working credential of a stored connection.
fn usable(connection: Option<&Connection>) -> ProviderResult<&Credential> {
    match connection.map(|connection| &connection.state) {
        None => Err(ProviderError::Config(NOT_CONNECTED)),
        Some(ConnectionState::NeedsReconnect { .. }) => Err(ProviderError::Config(RECONNECT)),
        Some(ConnectionState::Connected(credential)) => Ok(credential),
    }
}

/// Connections in memory, for the memory stores and tests: one async mutex per team, held across
/// a refresh like the row lock in Postgres.
#[derive(Debug, Default)]
pub struct MemoryConnections {
    teams: std::sync::Mutex<HashMap<TeamId, Arc<tokio::sync::Mutex<Option<Connection>>>>>,
}

impl MemoryConnections {
    fn slot(&self, team: TeamId) -> Arc<tokio::sync::Mutex<Option<Connection>>> {
        let mut teams = self
            .teams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(teams.entry(team).or_default())
    }

    /// The team's connection.
    pub async fn get(&self, team: TeamId) -> Option<Connection> {
        self.slot(team).lock().await.clone()
    }

    /// Store the team's connection, replacing any.
    pub async fn put(&self, team: TeamId, connection: Connection) {
        *self.slot(team).lock().await = Some(connection);
    }

    /// Remove the team's connection and return it.
    pub async fn take(&self, team: TeamId) -> Option<Connection> {
        self.slot(team).lock().await.take()
    }

    /// Put a connection in place without waiting, for a test's setup.
    pub fn seed(&self, team: TeamId, connection: Connection) {
        self.teams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(team, Arc::new(tokio::sync::Mutex::new(Some(connection))));
    }

    /// The team's connection without waiting. `None` while a refresh holds it.
    pub fn peek(&self, team: TeamId) -> Option<Connection> {
        self.slot(team)
            .try_lock()
            .ok()
            .and_then(|held| held.clone())
    }

    /// Lock the team's connection for a store whose error is `E`.
    pub async fn lock_as<E: Send + 'static>(
        &self,
        team: TeamId,
    ) -> Box<dyn ConnectionLock<Error = E> + 'static> {
        let guard = self.slot(team).lock_owned().await;
        Box::new(MemoryLock {
            guard,
            error: PhantomData,
        })
    }
}

struct MemoryLock<E> {
    guard: tokio::sync::OwnedMutexGuard<Option<Connection>>,
    error: PhantomData<fn() -> E>,
}

#[async_trait]
impl<E: Send + 'static> ConnectionLock for MemoryLock<E> {
    type Error = E;

    fn connection(&self) -> Option<&Connection> {
        self.guard.as_ref()
    }

    async fn renew(
        mut self: Box<Self>,
        grant: &OAuthGrant,
        scopes: &[String],
    ) -> Result<(), Self::Error> {
        if let Some(connection) = self.guard.as_mut() {
            connection.state = ConnectionState::Connected(Credential::OAuth(grant.clone()));
            connection.scopes = scopes.to_vec();
        }
        Ok(())
    }

    async fn needs_reconnect(mut self: Box<Self>, reason: &str) -> Result<(), Self::Error> {
        if let Some(connection) = self.guard.as_mut() {
            connection.state = ConnectionState::NeedsReconnect {
                method: connection.method(),
                reason: reason.to_owned(),
            };
        }
        Ok(())
    }
}

#[async_trait]
impl ConnectionStore for MemoryConnections {
    type Error = std::convert::Infallible;

    async fn connection(&self, team: TeamId) -> Result<Option<Connection>, Self::Error> {
        Ok(self.get(team).await)
    }

    async fn lock(
        &self,
        team: TeamId,
    ) -> Result<Box<dyn ConnectionLock<Error = Self::Error> + '_>, Self::Error> {
        Ok(self.lock_as(team).await)
    }
}

#[cfg(test)]
mod tests;
