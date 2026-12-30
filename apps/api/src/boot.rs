//! Boot: configuration is given; then the database (the role must be subject to row-level
//! security), RLS policy completeness, providers and storage; then serve until shutdown.
//!
//! A failed check is an error, never a panic: a backtrace could put the application key into the
//! log. The `looptake-server` binary calls [`serve`].

use std::future::Future;
use std::sync::Arc;

use crate::config::Config;
use crate::state::{AppState, Settings};

/// Serve the API and the web app until `shutdown` resolves, then drain.
///
/// Shutting down gracefully lets an in-flight request that has reserved usage finish instead of
/// being cut off (which would cause a duplicate charge on retry).
pub async fn serve(
    config: &Config,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), BootError> {
    let (state, storage) = boot(config).await?;
    let listener = tokio::net::TcpListener::bind(&config.bind)
        .await
        .map_err(|source| BootError::Bind {
            bind: config.bind.clone(),
            source,
        })?;
    tracing::info!(bind = %config.bind, origin = %config.public_url, "listening");
    let app = crate::routes::router(state.clone()).merge(crate::web::router(state, storage));
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(BootError::Serve)
}

/// What a failed boot check is.
#[derive(Debug, thiserror::Error)]
pub enum BootError {
    #[error("database: {0}")]
    Database(#[from] looptake_db::DbError),
    #[error("providers: {0}")]
    Providers(#[from] looptake_providers::ProviderError),
    #[error("{0}")]
    Storage(#[from] looptake_storage::SetupError),
    #[error("billing: {0}")]
    Billing(#[from] crate::billing::StripeError),
    #[error("crypto payments could not start: {0}")]
    Crypto(#[from] crate::billing::TurmiteError),
    #[error("could not bind {bind}: {source}")]
    Bind {
        bind: String,
        source: std::io::Error,
    },
    #[error("the server stopped: {0}")]
    Serve(std::io::Error),
}

async fn boot(config: &Config) -> Result<(AppState, looptake_storage::Storage), BootError> {
    let clock: Arc<dyn looptake_core::Clock> = Arc::new(looptake_core::SystemClock);
    let entropy: Arc<dyn looptake_core::Entropy> = Arc::new(looptake_core::OsEntropy);

    // `connect` refuses to hand back a pool when the connected role escapes tenancy.
    let db = looptake_db::Db::connect(&looptake_db::PoolConfig::new(config.database_url.clone()))
        .await?;
    db.assert_rls_complete().await?;
    let watched = db.clone();
    let store = Arc::new(crate::store::PgStore::new(db, Arc::clone(&clock)));

    let http = looptake_providers::default_client_builder()
        .build()
        .map_err(|error| looptake_providers::ProviderError::Transport {
            provider: "http",
            message: error.to_string(),
        })?;
    let transport = looptake_providers::HttpTransport::new(http, Arc::clone(&entropy));
    let sealer = crate::crypto::Sealer::new(&config.app_key);
    let builder = looptake_providers::Builder::new(transport, sealer.clone());
    let environment =
        looptake_providers::gateway::environment_connection(&builder, entropy.as_ref(), |name| {
            std::env::var(name).ok()
        })?;
    // With no provider set up, every model call is refused until an admin adds one in Settings.
    let router = Arc::new(
        looptake_providers::Router::new(Arc::new(builder)).with_traces(
            looptake_providers::traces::Traces::from_env("looptake-api")?,
        ),
    );
    crate::providers::boot(store.as_ref(), &router, environment, watched).await?;
    // Callers ask for a `ChatTask`; the router picks the model and the provider.
    let chat: Arc<dyn looptake_providers::ChatProvider> =
        Arc::new(looptake_providers::Gateway::new(Arc::clone(&router), None));

    let site = url::Url::parse(&config.public_url).map_err(|_| {
        looptake_storage::SetupError::Config(looptake_storage::ConfigError::NotAUrl {
            name: crate::config::ENV_PUBLIC_URL,
            reason: "not a URL".to_owned(),
        })
    })?;
    let storage = looptake_storage::open_checked(&site, Arc::clone(&clock)).await?;

    let state = AppState {
        store,
        clock: Arc::clone(&clock),
        entropy: Arc::clone(&entropy),
        sealer,
        router,
        connector: Arc::new(looptake_providers::Connector::new(
            looptake_providers::ViceVoxOAuth::new()?,
            looptake_providers::TokenVault::from_master_secret(&config.app_key)?,
            Arc::clone(&clock),
            Arc::clone(&entropy),
        )),
        vicevox: Arc::new(looptake_providers::ViceVox::new(Arc::clone(&clock))?),
        chat: Arc::clone(&chat),
        suggester: Arc::new(crate::ports::AgentSuggester::new(chat, Arc::clone(&clock))),
        extractor: Arc::new(crate::ports::UnavailableExtractor),
        storage: Arc::clone(&storage.objects),
        client_metadata: Arc::new(crate::oauth::HttpClientMetadata::new(Arc::clone(&entropy))),
        pages: Arc::new(crate::pages::HttpPages::new(Arc::clone(&entropy))),
        limiter: Arc::new(crate::ratelimit::Limiter::new(clock)),
        config: Arc::new(Settings::from_config(config)),
        // Billing is on exactly when Stripe is configured; a self-hosted instance without it has
        // no plans and no limits.
        billing: match &config.stripe {
            Some(keys) => crate::billing::Billing::Stripe(
                crate::billing::Stripe::new(
                    Arc::new(crate::billing::StripeHttp::new(keys.secret_key.clone())?),
                    keys.webhook_secret.clone(),
                )
                .with_crypto(keys.turmite.as_ref().map(crypto).transpose()?),
            ),
            None => crate::billing::Billing::Off,
        },
    };
    Ok((state, storage))
}

/// Crypto payments through the project of `keys`.
fn crypto(
    keys: &crate::config::TurmiteKeys,
) -> Result<crate::billing::Crypto, crate::billing::TurmiteError> {
    let api = crate::billing::TurmiteHttp::new(&keys.url, keys.api_key.clone())?;
    Ok(crate::billing::Crypto::new(
        Arc::new(api),
        keys.ipn_secret.clone(),
    ))
}
