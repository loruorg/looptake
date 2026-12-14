//! The provider router at boot: store the environment's connection, load the settings, and
//! reload whenever any process changes them.

use std::sync::Arc;

use looptake_core::{ConnectionRecord, ConnectionScope};
use looptake_providers::Router;

use crate::store::{ProviderStore, Result};

/// Store the environment's connection (or drop it when the variable is gone), build the router,
/// and keep it current.
///
/// # Errors
///
/// [`looptake_db::DbError`] when the settings cannot be read or written.
pub async fn boot(
    store: &dyn ProviderStore,
    router: &Arc<Router>,
    environment: Option<ConnectionRecord>,
    db: looptake_db::Db,
) -> Result<()> {
    match &environment {
        Some(record) => store.save_provider_connection(record).await?,
        None => {
            store
                .delete_provider_connection(
                    ConnectionScope::Instance,
                    looptake_providers::gateway::environment_connection_id(),
                )
                .await?;
        }
    }
    router.load(&store.provider_config().await?);
    let reloaded = Arc::clone(router);
    tokio::spawn(async move {
        loop {
            let watching = looptake_db::providers::watch(&db, |config| reloaded.load(&config));
            if let Err(error) = watching.await {
                tracing::warn!(%error, "provider settings could not be read; trying again");
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });
    router.keep_fresh();
    Ok(())
}
