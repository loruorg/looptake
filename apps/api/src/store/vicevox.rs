//! What the `ViceVox` connection asks of storage. Implemented in `pg/vicevox.rs` and
//! `memory/vicevox.rs`.
//!
//! The team's connection is read and refreshed through [`ConnectionStore`], which
//! [`looptake_providers::Connector`] drives; the rest is here.

use looptake_core::{OAuthClient, TeamId};
use looptake_db::DbError;
use looptake_db::vicevox::NewConnection;
use looptake_providers::ConnectionStore;

use super::Result;

#[async_trait::async_trait]
pub trait ViceVoxStore: ConnectionStore<Error = DbError> {
    /// The client this instance registered at `issuer` for `redirect_uri`.
    async fn vicevox_client(&self, issuer: &str, redirect_uri: &str)
    -> Result<Option<OAuthClient>>;

    /// Store a registration and answer the one that stands.
    async fn save_vicevox_client(&self, issuer: &str, client: &OAuthClient) -> Result<OAuthClient>;

    /// Store the team's connection, replacing any.
    async fn save_vicevox_connection(&self, team: TeamId, new: &NewConnection<'_>) -> Result<()>;

    /// Delete the team's connection.
    async fn delete_vicevox_connection(&self, team: TeamId) -> Result<()>;
}
