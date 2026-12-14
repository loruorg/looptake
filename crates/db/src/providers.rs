//! AI provider configuration: connections, routes, added models and default models (0160).
//!
//! Every process reads the whole set in a platform scope ([`load`]) and rebuilds its router when
//! the `provider_config` channel says something changed ([`PROVIDER_CHANNEL`]). Writes go through
//! the owner's scope: a platform scope for the instance's rows, the team's scope for its own.

use chrono::{DateTime, Utc};
use looptake_core::catalog::CatalogModel;
use looptake_core::{
    ConnectionId, ConnectionRecord, ConnectionScope, ConnectionSource, CustomModelRecord,
    ModelRole, ProviderConfig, RouteRecord, TeamId,
};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row as _};

use crate::error::{DbError, Result};
use crate::pool::{PlatformScope, TeamScope};

/// The channel the `provider_config` trigger notifies.
pub const PROVIDER_CHANNEL: &str = "provider_config";

/// A connection and the result of its last check, as the settings screen lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRow {
    pub record: ConnectionRecord,
    pub checked_at: Option<DateTime<Utc>>,
    pub check_error: Option<String>,
}

/// A scope that may write provider rows: the platform's, or one team's.
pub trait ProviderScope {
    #[doc(hidden)]
    fn connection(&mut self) -> &mut PgConnection;
}

impl ProviderScope for PlatformScope<'_> {
    fn connection(&mut self) -> &mut PgConnection {
        self.conn()
    }
}

impl ProviderScope for TeamScope<'_> {
    fn connection(&mut self) -> &mut PgConnection {
        self.conn()
    }
}

const LIST_CONNECTIONS: &str = "select id, team_id, kind, label, base_url, secret_sealed, \
     key_hint, settings, enabled, position, source, checked_at, check_error \
     from provider_connections order by team_id nulls first, position, id";

const LIST_ROUTES: &str = "select connection_id, model_id, priority, upstream, enabled from model_routes \
     order by model_id, priority, connection_id";

const LIST_CUSTOM: &str =
    "select id, connection_id, model, upstream, template from custom_models order by id";

const LIST_DEFAULTS: &str = "select role, model_id from model_defaults order by role";

const UPSERT_CONNECTION: &str = "insert into provider_connections \
     (id, team_id, kind, label, base_url, secret_sealed, key_hint, settings, enabled, position, \
      source) values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
     on conflict (id) do update set label = excluded.label, base_url = excluded.base_url, \
       secret_sealed = excluded.secret_sealed, key_hint = excluded.key_hint, \
       settings = excluded.settings, enabled = excluded.enabled, position = excluded.position, \
       checked_at = case when provider_connections.secret_sealed is distinct from \
         excluded.secret_sealed or provider_connections.base_url is distinct from \
         excluded.base_url then null else provider_connections.checked_at end, \
       check_error = case when provider_connections.secret_sealed is distinct from \
         excluded.secret_sealed or provider_connections.base_url is distinct from \
         excluded.base_url then null else provider_connections.check_error end \
     where provider_connections.kind = excluded.kind \
       and provider_connections.team_id is not distinct from excluded.team_id";

const DELETE_CONNECTION: &str =
    "delete from provider_connections where id = $1 and team_id is not distinct from $2";

const RECORD_CHECK: &str = "update provider_connections set checked_at = $2, check_error = $3 \
     where id = $1";

const DELETE_ROUTES: &str = "delete from model_routes where model_id = $1 \
     and connection_id = any($2)";

const INSERT_ROUTE: &str = "insert into model_routes \
     (connection_id, model_id, priority, upstream, enabled) values ($1, $2, $3, $4, $5)";

const UPSERT_DEFAULT: &str = "insert into model_defaults (role, model_id) values ($1, $2) \
     on conflict (role) do update set model_id = excluded.model_id";

const DELETE_DEFAULT: &str = "delete from model_defaults where role = $1";

const UPSERT_CUSTOM: &str = "insert into custom_models (id, connection_id, model, upstream, \
     template) values ($1, $2, $3, $4, $5) on conflict (id) do update set \
     model = excluded.model, upstream = excluded.upstream, template = excluded.template \
     where custom_models.connection_id = excluded.connection_id";

const DELETE_CUSTOM: &str = "delete from custom_models where id = $1";

fn invalid(detail: impl Into<String>) -> DbError {
    DbError::InvalidRow {
        detail: detail.into(),
    }
}

fn map_connection(row: &PgRow) -> Result<ConnectionRow> {
    let team: Option<uuid::Uuid> = row.try_get("team_id")?;
    let kind: String = row.try_get("kind")?;
    let source: String = row.try_get("source")?;
    Ok(ConnectionRow {
        record: ConnectionRecord {
            id: ConnectionId::from_uuid(row.try_get("id")?),
            scope: team.map_or(ConnectionScope::Instance, |team| {
                ConnectionScope::Team(TeamId::from_uuid(team))
            }),
            kind: kind
                .parse()
                .map_err(|_| invalid(format!("provider kind `{kind}`")))?,
            label: row.try_get("label")?,
            base_url: row.try_get("base_url")?,
            secret_sealed: row.try_get("secret_sealed")?,
            key_hint: row.try_get("key_hint")?,
            settings: row.try_get("settings")?,
            enabled: row.try_get("enabled")?,
            position: row.try_get("position")?,
            source: match source.as_str() {
                "environment" => ConnectionSource::Environment,
                _ => ConnectionSource::Settings,
            },
        },
        checked_at: row.try_get("checked_at")?,
        check_error: row.try_get("check_error")?,
    })
}

/// Every connection, route, added model and default: what a router is built from. Rows that no
/// longer parse (an added model whose shape changed) are skipped and logged, not fatal.
///
/// # Errors
///
/// [`DbError`] when a query fails.
pub async fn load(scope: &mut PlatformScope<'_>) -> Result<ProviderConfig> {
    let connections = connections(scope)
        .await?
        .into_iter()
        .map(|row| row.record)
        .collect();
    let routes = sqlx::query(LIST_ROUTES)
        .fetch_all(scope.conn())
        .await?
        .iter()
        .map(|row| {
            Ok(RouteRecord {
                connection_id: ConnectionId::from_uuid(row.try_get("connection_id")?),
                model_id: row.try_get("model_id")?,
                priority: row.try_get("priority")?,
                upstream: row.try_get("upstream")?,
                enabled: row.try_get("enabled")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut custom_models = Vec::new();
    for row in sqlx::query(LIST_CUSTOM).fetch_all(scope.conn()).await? {
        let id: String = row.try_get("id")?;
        let model: serde_json::Value = row.try_get("model")?;
        match serde_json::from_value::<CatalogModel>(model) {
            Ok(model) if model.id == id => custom_models.push(CustomModelRecord {
                connection_id: ConnectionId::from_uuid(row.try_get("connection_id")?),
                model,
                upstream: row.try_get("upstream")?,
                template: row.try_get("template")?,
            }),
            _ => tracing::warn!(%id, "an added model no longer reads as a model; skipped"),
        }
    }
    let mut defaults = Vec::new();
    for row in sqlx::query(LIST_DEFAULTS).fetch_all(scope.conn()).await? {
        let role: String = row.try_get("role")?;
        if let Ok(role) = role.parse::<ModelRole>() {
            defaults.push((role, row.try_get("model_id")?));
        }
    }
    Ok(ProviderConfig {
        connections,
        routes,
        custom_models,
        defaults,
    })
}

/// Call `apply` with the whole configuration now, and again after every change any process makes.
/// Returns only on a database failure; the caller waits and calls again.
///
/// # Errors
///
/// [`DbError`] when the listener or a load fails.
pub async fn watch(db: &crate::Db, mut apply: impl FnMut(ProviderConfig) + Send) -> Result<()> {
    let mut listener = db.listen(PROVIDER_CHANNEL).await?;
    loop {
        let mut scope = db.platform().await?;
        let config = load(&mut scope).await?;
        scope.commit().await?;
        apply(config);
        // `None` means the connection dropped and a notice may have been lost: load again.
        listener.try_recv().await?;
    }
}

/// Every connection the scope can see, with its last check. In a platform scope: all of them.
///
/// # Errors
///
/// [`DbError`] when the query fails.
pub async fn connections(scope: &mut impl ProviderScope) -> Result<Vec<ConnectionRow>> {
    sqlx::query(LIST_CONNECTIONS)
        .fetch_all(scope.connection())
        .await?
        .iter()
        .map(map_connection)
        .collect()
}

/// Create a connection, or change one the scope owns. The kind and the owner never change.
///
/// # Errors
///
/// [`DbError::Conflict`] for a label the owner already uses, [`DbError::NotFound`] for an id that
/// belongs to someone else or names another kind.
pub async fn save_connection(
    scope: &mut impl ProviderScope,
    record: &ConnectionRecord,
) -> Result<()> {
    let done = sqlx::query(UPSERT_CONNECTION)
        .bind(record.id.as_uuid())
        .bind(record.scope.team().map(TeamId::as_uuid))
        .bind(record.kind.as_str())
        .bind(record.label.trim())
        .bind(record.base_url.as_deref())
        .bind(record.secret_sealed.as_deref())
        .bind(record.key_hint.as_deref())
        .bind(&record.settings)
        .bind(record.enabled)
        .bind(record.position)
        .bind(record.source.as_str())
        .execute(scope.connection())
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Remove a connection, with its routes and added models.
///
/// # Errors
///
/// [`DbError`] when the query fails. `false` when the scope owns no such connection.
pub async fn delete_connection(
    scope: &mut impl ProviderScope,
    owner: ConnectionScope,
    id: ConnectionId,
) -> Result<bool> {
    let done = sqlx::query(DELETE_CONNECTION)
        .bind(id.as_uuid())
        .bind(owner.team().map(TeamId::as_uuid))
        .execute(scope.connection())
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Record a check's result.
///
/// # Errors
///
/// [`DbError`] when the query fails.
pub async fn record_check(
    scope: &mut impl ProviderScope,
    id: ConnectionId,
    at: DateTime<Utc>,
    error: Option<&str>,
) -> Result<()> {
    sqlx::query(RECORD_CHECK)
        .bind(id.as_uuid())
        .bind(at)
        .bind(error.map(|text| text.chars().take(500).collect::<String>()))
        .execute(scope.connection())
        .await?;
    Ok(())
}

/// Replace one model's routes on `connections` with `routes`, in order. Routes on connections not
/// listed are untouched (another owner's).
///
/// # Errors
///
/// [`DbError`] when a query fails; a connection the scope does not own refuses the insert.
pub async fn set_routes(
    scope: &mut impl ProviderScope,
    model: &str,
    connections: &[ConnectionId],
    routes: &[RouteRecord],
) -> Result<()> {
    let ids: Vec<uuid::Uuid> = connections.iter().map(|id| id.as_uuid()).collect();
    sqlx::query(DELETE_ROUTES)
        .bind(model)
        .bind(&ids)
        .execute(scope.connection())
        .await?;
    for route in routes {
        sqlx::query(INSERT_ROUTE)
            .bind(route.connection_id.as_uuid())
            .bind(model)
            .bind(route.priority)
            .bind(route.upstream.as_deref())
            .bind(route.enabled)
            .execute(scope.connection())
            .await?;
    }
    Ok(())
}

/// Set (`Some`) or clear (`None`) the default model of a role.
///
/// # Errors
///
/// [`DbError`] when the query fails.
pub async fn set_default(
    scope: &mut PlatformScope<'_>,
    role: ModelRole,
    model: Option<&str>,
) -> Result<()> {
    match model {
        Some(model) => {
            sqlx::query(UPSERT_DEFAULT)
                .bind(role.as_str())
                .bind(model)
                .execute(scope.conn())
                .await?;
        }
        None => {
            sqlx::query(DELETE_DEFAULT)
                .bind(role.as_str())
                .execute(scope.conn())
                .await?;
        }
    }
    Ok(())
}

/// Add a model, or change one on the same connection.
///
/// # Errors
///
/// [`DbError::NotFound`] when the id is taken on another connection.
pub async fn save_custom_model(
    scope: &mut impl ProviderScope,
    record: &CustomModelRecord,
) -> Result<()> {
    let model = serde_json::to_value(&record.model).map_err(|error| invalid(error.to_string()))?;
    let done = sqlx::query(UPSERT_CUSTOM)
        .bind(&record.model.id)
        .bind(record.connection_id.as_uuid())
        .bind(model)
        .bind(&record.upstream)
        .bind(record.template.as_ref())
        .execute(scope.connection())
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Remove an added model.
///
/// # Errors
///
/// [`DbError`] when the query fails. `false` when the scope owns no such model.
pub async fn delete_custom_model(scope: &mut impl ProviderScope, id: &str) -> Result<bool> {
    let done = sqlx::query(DELETE_CUSTOM)
        .bind(id)
        .execute(scope.connection())
        .await?;
    Ok(done.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_migration_allows_every_kind_and_role() {
        let migration = include_str!("../migrations/0160_providers.sql");
        for kind in looptake_core::ProviderKind::ALL {
            assert!(
                migration.contains(&format!("'{}'", kind.as_str())),
                "{kind}"
            );
        }
        for role in ModelRole::ALL {
            assert!(
                migration.contains(&format!("'{}'", role.as_str())),
                "{role}"
            );
        }
        assert!(migration.contains(&format!("pg_notify('{PROVIDER_CHANNEL}'")));
    }
}
