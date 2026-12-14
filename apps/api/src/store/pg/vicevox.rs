//! [`super::super::ViceVoxStore`] over `looptake-db`.

use looptake_core::{Connection, OAuthClient, OAuthGrant, TeamId};
use looptake_db::vicevox::NewConnection;
use looptake_db::{DbError, TeamScope};
use looptake_providers::{ConnectionLock, ConnectionStore};

use super::PgStore;
use crate::store::{Result, ViceVoxStore};

/// The team's connection under its row lock, until the scope commits or drops.
struct Locked<'a> {
    scope: TeamScope<'a>,
    connection: Option<Connection>,
}

#[async_trait::async_trait]
impl ConnectionLock for Locked<'_> {
    type Error = DbError;

    fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    async fn renew(self: Box<Self>, grant: &OAuthGrant, scopes: &[String]) -> Result<()> {
        let Self { mut scope, .. } = *self;
        looptake_db::vicevox::renew(&mut scope, grant, scopes).await?;
        scope.commit().await
    }

    async fn needs_reconnect(self: Box<Self>, reason: &str) -> Result<()> {
        let Self { mut scope, .. } = *self;
        looptake_db::vicevox::needs_reconnect(&mut scope, reason).await?;
        scope.commit().await
    }
}

#[async_trait::async_trait]
impl ConnectionStore for PgStore {
    type Error = DbError;

    async fn connection(&self, team: TeamId) -> Result<Option<Connection>> {
        let mut scope = self.db.scope(team).await?;
        let connection = looptake_db::vicevox::fetch(&mut scope).await?;
        scope.commit().await?;
        Ok(connection)
    }

    async fn lock(&self, team: TeamId) -> Result<Box<dyn ConnectionLock<Error = DbError> + '_>> {
        let mut scope = self.db.scope(team).await?;
        let connection = looptake_db::vicevox::lock(&mut scope).await?;
        Ok(Box::new(Locked { scope, connection }))
    }
}

#[async_trait::async_trait]
impl ViceVoxStore for PgStore {
    async fn vicevox_client(
        &self,
        issuer: &str,
        redirect_uri: &str,
    ) -> Result<Option<OAuthClient>> {
        looptake_db::vicevox::client(self.db.unscoped(), issuer, redirect_uri).await
    }

    async fn save_vicevox_client(&self, issuer: &str, client: &OAuthClient) -> Result<OAuthClient> {
        looptake_db::vicevox::save_client(self.db.unscoped(), issuer, client).await
    }

    async fn save_vicevox_connection(&self, team: TeamId, new: &NewConnection<'_>) -> Result<()> {
        let mut scope = match new.connected_by {
            Some(user) => self.db.scope_as(team, user).await?,
            None => self.db.scope(team).await?,
        };
        looptake_db::vicevox::save(&mut scope, new).await?;
        scope.commit().await
    }

    async fn delete_vicevox_connection(&self, team: TeamId) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::vicevox::delete(&mut scope).await?;
        scope.commit().await
    }
}
