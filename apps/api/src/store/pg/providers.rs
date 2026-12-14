//! [`super::super::ProviderStore`] over `looptake-db`.

use chrono::{DateTime, Utc};
use looptake_core::{
    ConnectionId, ConnectionRecord, ConnectionScope, CustomModelRecord, ModelRole, ProviderConfig,
    RouteRecord,
};
use looptake_db::providers::{self, ConnectionRow};

use super::PgStore;
use crate::store::{ProviderStore, Result};

/// Run `$body` in the owner's scope, `$scope` bound to it, and commit.
macro_rules! in_scope {
    ($store:expr, $owner:expr, |$scope:ident| $body:expr) => {
        match $owner {
            ConnectionScope::Instance => {
                let mut $scope = $store.db.platform().await?;
                let value = $body;
                $scope.commit().await?;
                value
            }
            ConnectionScope::Team(team) => {
                let mut $scope = $store.db.scope(team).await?;
                let value = $body;
                $scope.commit().await?;
                value
            }
        }
    };
}

#[async_trait::async_trait]
impl ProviderStore for PgStore {
    async fn provider_config(&self) -> Result<ProviderConfig> {
        let mut scope = self.db.platform().await?;
        let config = providers::load(&mut scope).await?;
        scope.commit().await?;
        Ok(config)
    }

    async fn provider_connections(&self, owner: ConnectionScope) -> Result<Vec<ConnectionRow>> {
        let rows = in_scope!(self, owner, |scope| providers::connections(&mut scope)
            .await?);
        Ok(rows
            .into_iter()
            .filter(|row| row.record.scope == owner)
            .collect())
    }

    async fn save_provider_connection(&self, record: &ConnectionRecord) -> Result<()> {
        in_scope!(self, record.scope, |scope| {
            providers::save_connection(&mut scope, record).await?;
        });
        Ok(())
    }

    async fn delete_provider_connection(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
    ) -> Result<bool> {
        Ok(in_scope!(self, owner, |scope| {
            providers::delete_connection(&mut scope, owner, id).await?
        }))
    }

    async fn record_provider_check(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
        at: DateTime<Utc>,
        error: Option<&str>,
    ) -> Result<()> {
        in_scope!(self, owner, |scope| {
            providers::record_check(&mut scope, id, at, error).await?;
        });
        Ok(())
    }

    async fn set_model_routes(
        &self,
        owner: ConnectionScope,
        model: &str,
        connections: &[ConnectionId],
        routes: &[RouteRecord],
    ) -> Result<()> {
        in_scope!(self, owner, |scope| {
            providers::set_routes(&mut scope, model, connections, routes).await?;
        });
        Ok(())
    }

    async fn set_model_default(&self, role: ModelRole, model: Option<&str>) -> Result<()> {
        let mut scope = self.db.platform().await?;
        providers::set_default(&mut scope, role, model).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn save_custom_model(
        &self,
        owner: ConnectionScope,
        record: &CustomModelRecord,
    ) -> Result<()> {
        in_scope!(self, owner, |scope| {
            providers::save_custom_model(&mut scope, record).await?;
        });
        Ok(())
    }

    async fn delete_custom_model(&self, owner: ConnectionScope, id: &str) -> Result<bool> {
        Ok(in_scope!(self, owner, |scope| {
            providers::delete_custom_model(&mut scope, id).await?
        }))
    }
}
