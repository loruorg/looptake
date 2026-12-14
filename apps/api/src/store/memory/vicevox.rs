//! [`super::super::ViceVoxStore`] over the in-memory tables. The connections are
//! [`looptake_providers::MemoryConnections`], one async mutex per team like the row lock.

use looptake_core::{Connection, ConnectionState, OAuthClient, TeamId};
use looptake_db::DbError;
use looptake_db::vicevox::NewConnection;
use looptake_providers::{ConnectionLock, ConnectionStore};

use super::MemoryStore;
use crate::store::{Result, ViceVoxStore};

#[async_trait::async_trait]
impl ConnectionStore for MemoryStore {
    type Error = DbError;

    async fn connection(&self, team: TeamId) -> Result<Option<Connection>> {
        Ok(self.vicevox.get(team).await)
    }

    async fn lock(&self, team: TeamId) -> Result<Box<dyn ConnectionLock<Error = DbError> + '_>> {
        Ok(self.vicevox.lock_as(team).await)
    }
}

#[async_trait::async_trait]
impl ViceVoxStore for MemoryStore {
    async fn vicevox_client(
        &self,
        issuer: &str,
        redirect_uri: &str,
    ) -> Result<Option<OAuthClient>> {
        Ok(self
            .vicevox_clients
            .lock()
            .iter()
            .find(|(at, client)| at == issuer && client.redirect_uri == redirect_uri)
            .map(|(_, client)| client.clone()))
    }

    async fn save_vicevox_client(&self, issuer: &str, client: &OAuthClient) -> Result<OAuthClient> {
        let mut clients = self.vicevox_clients.lock();
        // `on conflict (issuer, redirect_uri) do nothing`, then the read of the row that stands.
        if let Some((_, standing)) = clients
            .iter()
            .find(|(at, held)| at == issuer && held.redirect_uri == client.redirect_uri)
        {
            return Ok(standing.clone());
        }
        clients.push((issuer.to_owned(), client.clone()));
        Ok(client.clone())
    }

    async fn save_vicevox_connection(&self, team: TeamId, new: &NewConnection<'_>) -> Result<()> {
        if !self.inner.lock().teams.iter().any(|row| row.id == team) {
            // The foreign key to `teams`.
            return Err(DbError::NotFound);
        }
        self.vicevox
            .put(
                team,
                Connection {
                    state: ConnectionState::Connected(new.credential.clone()),
                    scopes: new.scopes.to_vec(),
                    organization: new.organization.map(str::to_owned),
                    connected_at: new.connected_at,
                },
            )
            .await;
        Ok(())
    }

    async fn delete_vicevox_connection(&self, team: TeamId) -> Result<()> {
        self.vicevox.take(team).await;
        Ok(())
    }
}
