//! [`super::super::ProviderStore`] over in-memory tables, with the owner rule the row policies
//! apply.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use looptake_core::{
    ConnectionId, ConnectionRecord, ConnectionScope, CustomModelRecord, ModelRole, ProviderConfig,
    RouteRecord,
};
use looptake_db::DbError;
use looptake_db::providers::ConnectionRow;

use super::MemoryStore;
use crate::store::{ProviderStore, Result};

/// The provider tables.
#[derive(Debug, Default)]
pub(super) struct Providers {
    connections: Vec<ConnectionRow>,
    routes: Vec<RouteRecord>,
    custom: Vec<CustomModelRecord>,
    defaults: BTreeMap<ModelRole, String>,
}

impl Providers {
    fn owns(&self, owner: ConnectionScope, id: ConnectionId) -> bool {
        self.connections
            .iter()
            .any(|row| row.record.id == id && row.record.scope == owner)
    }
}

#[async_trait::async_trait]
impl ProviderStore for MemoryStore {
    async fn provider_config(&self) -> Result<ProviderConfig> {
        let inner = self.inner.lock();
        let providers = &inner.providers;
        Ok(ProviderConfig {
            connections: providers
                .connections
                .iter()
                .map(|row| row.record.clone())
                .collect(),
            routes: providers.routes.clone(),
            custom_models: providers.custom.clone(),
            defaults: providers
                .defaults
                .iter()
                .map(|(role, model)| (*role, model.clone()))
                .collect(),
        })
    }

    async fn provider_connections(&self, owner: ConnectionScope) -> Result<Vec<ConnectionRow>> {
        let inner = self.inner.lock();
        let mut rows: Vec<ConnectionRow> = inner
            .providers
            .connections
            .iter()
            .filter(|row| row.record.scope == owner)
            .cloned()
            .collect();
        rows.sort_by_key(|row| (row.record.position, row.record.id));
        Ok(rows)
    }

    async fn save_provider_connection(&self, record: &ConnectionRecord) -> Result<()> {
        let mut inner = self.inner.lock();
        let rows = &mut inner.providers.connections;
        let label_taken = rows.iter().any(|row| {
            row.record.id != record.id
                && row.record.scope == record.scope
                && row.record.label.eq_ignore_ascii_case(record.label.trim())
        });
        if label_taken {
            return Err(DbError::Conflict {
                constraint: "provider_connections_label_key".to_owned(),
            });
        }
        match rows.iter_mut().find(|row| row.record.id == record.id) {
            Some(row) if row.record.kind == record.kind && row.record.scope == record.scope => {
                if row.record.secret_sealed != record.secret_sealed
                    || row.record.base_url != record.base_url
                {
                    row.checked_at = None;
                    row.check_error = None;
                }
                row.record = record.clone();
            }
            Some(_) => return Err(DbError::NotFound),
            None => rows.push(ConnectionRow {
                record: record.clone(),
                checked_at: None,
                check_error: None,
            }),
        }
        Ok(())
    }

    async fn delete_provider_connection(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
    ) -> Result<bool> {
        let mut inner = self.inner.lock();
        let providers = &mut inner.providers;
        if !providers.owns(owner, id) {
            return Ok(false);
        }
        providers.connections.retain(|row| row.record.id != id);
        providers.routes.retain(|route| route.connection_id != id);
        providers.custom.retain(|custom| custom.connection_id != id);
        Ok(true)
    }

    async fn record_provider_check(
        &self,
        owner: ConnectionScope,
        id: ConnectionId,
        at: DateTime<Utc>,
        error: Option<&str>,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        if let Some(row) = inner
            .providers
            .connections
            .iter_mut()
            .find(|row| row.record.id == id && row.record.scope == owner)
        {
            row.checked_at = Some(at);
            row.check_error = error.map(str::to_owned);
        }
        Ok(())
    }

    async fn set_model_routes(
        &self,
        owner: ConnectionScope,
        model: &str,
        connections: &[ConnectionId],
        routes: &[RouteRecord],
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        let providers = &mut inner.providers;
        if routes
            .iter()
            .any(|route| !providers.owns(owner, route.connection_id))
        {
            return Err(DbError::NotFound);
        }
        providers
            .routes
            .retain(|route| route.model_id != model || !connections.contains(&route.connection_id));
        providers.routes.extend(routes.iter().cloned());
        Ok(())
    }

    async fn set_model_default(&self, role: ModelRole, model: Option<&str>) -> Result<()> {
        let mut inner = self.inner.lock();
        match model {
            Some(model) => {
                inner.providers.defaults.insert(role, model.to_owned());
            }
            None => {
                inner.providers.defaults.remove(&role);
            }
        }
        Ok(())
    }

    async fn save_custom_model(
        &self,
        owner: ConnectionScope,
        record: &CustomModelRecord,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        let providers = &mut inner.providers;
        if !providers.owns(owner, record.connection_id) {
            return Err(DbError::NotFound);
        }
        match providers
            .custom
            .iter_mut()
            .find(|custom| custom.model.id == record.model.id)
        {
            Some(custom) if custom.connection_id == record.connection_id => {
                *custom = record.clone();
            }
            Some(_) => return Err(DbError::NotFound),
            None => providers.custom.push(record.clone()),
        }
        Ok(())
    }

    async fn delete_custom_model(&self, owner: ConnectionScope, id: &str) -> Result<bool> {
        let mut inner = self.inner.lock();
        let providers = &mut inner.providers;
        let Some(index) = providers.custom.iter().position(|custom| {
            custom.model.id == id && providers.owns(owner, custom.connection_id)
        }) else {
            return Ok(false);
        };
        providers.custom.remove(index);
        Ok(true)
    }
}
