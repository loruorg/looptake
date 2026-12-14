//! What the provider settings ask of storage. Implemented in `pg/providers.rs` and
//! `memory/providers.rs`.
//!
//! Every write names its owner: the instance's rows are written in a platform scope, a team's in
//! its own scope, so a team can never touch the instance's connections or another team's.

use chrono::{DateTime, Utc};
use looptake_core::{
    ConnectionId, ConnectionRecord, ConnectionScope, CustomModelRecord, ModelRole, ProviderConfig,
    RouteRecord,
};
use looptake_db::providers::ConnectionRow;

use super::Result;

#[async_trait::async_trait]
pub trait ProviderStore: Send + Sync {
    /// Everything a router is built from.
    async fn provider_config(&self) -> Result<ProviderConfig>;

    /// The connections `owner` holds, with their last check.
    async fn provider_connections(&self, owner: ConnectionScope) -> Result<Vec<ConnectionRow>>;

    /// Create or change a connection of `record.scope`.
    async fn save_provider_connection(&self, record: &ConnectionRecord) -> Result<()>;

    /// Remove one of `owner`'s connections. False when it holds none with that id.
    async fn delete_provider_connection(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
    ) -> Result<bool>;

    /// Record the result of a check on one of `owner`'s connections.
    async fn record_provider_check(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
        at: DateTime<Utc>,
        error: Option<&str>,
    ) -> Result<()>;

    /// Replace `model`'s routes on `connections` (all `owner`'s) with `routes`.
    async fn set_model_routes(
        &self,
        owner: ConnectionScope,
        model: &str,
        connections: &[ConnectionId],
        routes: &[RouteRecord],
    ) -> Result<()>;

    /// Set or clear the instance's default model of a role.
    async fn set_model_default(&self, role: ModelRole, model: Option<&str>) -> Result<()>;

    /// Add or change a model on one of `owner`'s connections.
    async fn save_custom_model(
        &self,
        owner: ConnectionScope,
        record: &CustomModelRecord,
    ) -> Result<()>;

    /// Remove a model `owner` added. False when it added none with that id.
    async fn delete_custom_model(&self, owner: ConnectionScope, id: &str) -> Result<bool>;
}
