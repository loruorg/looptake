//! Boot: read the environment, build the one context, run the loop until [`Shutdown`] drains it.
//!
//! The rest of `looptake_worker` holds the logic; this file only wires URLs, keys and buckets.
//! Every configuration failure aborts before a job is claimed and names the variable. The
//! `looptake-server` binary calls [`run`].

use std::sync::Arc;

use looptake_core::{Clock, OsEntropy, SystemClock};
use looptake_providers::{
    AppKey, Builder, Connector, Gateway, HttpTransport, HttpWebhookSender, MediaFetcher, Router,
    Sealer, SiteCrawler, SiteFetcher, TokenVault, ViceVox, ViceVoxOAuth,
};
use looptake_render::{Encoder, FfmpegEncoder, FontSet, MediaSource, NullEncoder};

use crate::{
    Backoff, HttpTrendFeed, MisconfiguredFeed, PgStore, PushOnlyFeed, Shutdown, TokioSleeper,
    TrendFeed, Worker, WorkerConfig, WorkerContext,
};

/// Build the context from the environment and run the loop until `shutdown` drains it. The
/// answer is the number of jobs run, or a message naming what could not be configured.
pub async fn run(app_key: &AppKey, shutdown: Shutdown) -> Result<u64, String> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let entropy = Arc::new(OsEntropy);
    let config = WorkerConfig::from_env(entropy.as_ref());

    let db = connect_database(&config).await?;
    let watched = db.clone();
    // `ViceVox` tokens and the secrets `apps/api` sealed, opened with keys derived from the same
    // application key.
    let vault = TokenVault::from_master_secret(app_key.bytes())
        .map_err(|error| format!("the application key is unusable: {error}"))?;
    let sealer = Sealer::new(app_key.bytes());
    let connector = Arc::new(Connector::new(
        ViceVoxOAuth::new()
            .map_err(|error| format!("the ViceVox client could not be built: {error}"))?,
        vault,
        Arc::clone(&clock),
        Arc::clone(&entropy) as _,
    ));
    let store = Arc::new(
        PgStore::new(db, connector, sealer.clone(), Arc::clone(&clock)).with_billing(billing()),
    );

    let transport = HttpTransport::with_default_client(Arc::clone(&entropy) as _)
        .map_err(|error| format!("the shared HTTP client could not be built: {error}"))?;

    let public_url = url::Url::parse(config.public_url())
        .map_err(|error| format!("LOOPTAKE_PUBLIC_URL is not a URL: {error}"))?;
    let objects = looptake_storage::open_checked(&public_url, Arc::clone(&clock))
        .await
        .map_err(|error| error.to_string())?
        .objects;
    // With no provider set up, every model call is refused until an admin adds one in Settings.
    let router = providers(&transport, sealer, entropy.as_ref(), watched)?;
    // Instance scope; each job runs scoped to its team (`WorkerContext::for_team`).
    let gateway = Arc::new(Gateway::new(Arc::clone(&router), None));
    // Every `ViceVox` call carries the team's own token, so the client needs no deployment key.
    let publisher = Arc::new(
        ViceVox::new(Arc::clone(&clock))
            .map_err(|error| format!("the ViceVox client could not be built: {error}"))?,
    );
    // The crawler builds its own transports per host: it reads a customer's site.
    let site = Arc::new(SiteCrawler::new(
        SiteFetcher::new(Arc::clone(&entropy) as _),
    ));
    let feed = trend_feed(&transport, &gateway);
    // Fetches customer-named URLs; pins connections to addresses the guard vetted, so it cannot
    // share `transport`.
    let remote_media = Arc::new(
        MediaFetcher::new(Arc::clone(&entropy) as _).with_own(Arc::new(
            crate::own_media::StoredMedia::new(Arc::clone(&objects), public_url),
        )),
    );
    let sources = Arc::new(looptake_providers::HttpSourceResolver::new(
        transport.clone(),
        Arc::clone(&site) as _,
    ));
    let fonts = Arc::new(
        FontSet::embedded().map_err(|error| format!("the embedded fonts are unusable: {error}"))?,
    );

    let email = mailer(Arc::clone(&entropy) as _)?;

    let context = WorkerContext {
        config,
        clock,
        entropy: entropy as Arc<dyn looptake_core::Entropy>,
        sleeper: Arc::new(TokioSleeper),
        backoff: Backoff::new(),
        // Seconds, capped at 30 s: this waits on `ViceVox` inside a held lease.
        publish_backoff: Backoff::with(
            std::time::Duration::from_secs(2),
            std::time::Duration::from_secs(30),
        ),
        queue: Arc::clone(&store) as _,
        content: Arc::clone(&store) as _,
        creations: Arc::clone(&store) as _,
        lab: Arc::clone(&store) as _,
        chains: Arc::clone(&store) as _,
        productions: Arc::clone(&store) as _,
        posts: Arc::clone(&store) as _,
        accounts: Arc::clone(&store) as _,
        usage: Arc::clone(&store) as _,
        automations: Arc::clone(&store) as _,
        brand: Arc::clone(&store) as _,
        influencers: Arc::clone(&store) as _,
        assets: Arc::clone(&store) as _,
        trends: Arc::clone(&store) as _,
        sessions: Arc::clone(&store) as _,
        webhooks: Arc::clone(&store) as _,
        notify: Arc::clone(&store) as _,
        brand_kits: Arc::clone(&store) as _,
        elements: Arc::clone(&store) as _,
        feed,
        publisher,
        // Own client: it posts to a customer-chosen address, so it follows no redirects, retries
        // nothing, and runs the SSRF guard on every send. See `looptake_providers::webhook`.
        webhook_sender: Arc::new(
            HttpWebhookSender::with_default_client()
                .map_err(|error| format!("the webhook sender could not be built: {error}"))?,
        ),
        mailer: email,
        chat: Arc::clone(&gateway) as _,
        site,
        image: Arc::clone(&gateway) as _,
        lab_models: Arc::clone(&gateway) as _,
        video: Arc::clone(&gateway) as _,
        speech: Arc::clone(&gateway) as _,
        models: Arc::clone(&gateway) as _,
        router: Some(Arc::clone(&router)),
        remote_media,
        sources,
        transcriber: Arc::clone(&gateway) as _,
        clipper: clipper(),
        music: Arc::clone(&gateway) as _,
        objects,
        encoder: encoder(),
        fonts,
        media: media_source(),
        footage: footage(),
    };

    let worker = Worker::new(context, shutdown);
    let ran = worker
        .run()
        .await
        .map_err(|error| format!("the worker loop stopped: {error}"))?;
    tracing::info!(ran, "drained cleanly");
    Ok(ran)
}

/// The provider router, rebuilt whenever Settings change, with the environment's connection
/// until the API has stored it; and a background refresh of what each provider serves now.
fn providers(
    transport: &HttpTransport,
    sealer: Sealer,
    entropy: &dyn looptake_core::Entropy,
    db: looptake_db::Db,
) -> Result<Arc<Router>, String> {
    let builder = Builder::new(transport.clone(), sealer);
    let environment =
        looptake_providers::gateway::environment_connection(&builder, entropy, |name| {
            std::env::var(name).ok()
        })
        .map_err(|error| format!("the provider key could not be sealed: {error}"))?;
    let router = Arc::new(
        Router::new(Arc::new(builder)).with_traces(
            looptake_providers::traces::Traces::from_env("looptake-worker")
                .map_err(|error| error.to_string())?,
        ),
    );
    router.load(&looptake_providers::gateway::with_environment(
        looptake_core::ProviderConfig::default(),
        environment.as_ref(),
    ));
    let reloaded = Arc::clone(&router);
    tokio::spawn(async move {
        loop {
            let watching = looptake_db::providers::watch(&db, |config| {
                reloaded.load(&looptake_providers::gateway::with_environment(
                    config,
                    environment.as_ref(),
                ));
            });
            if let Err(error) = watching.await {
                tracing::warn!(%error, "provider settings could not be read; trying again");
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });
    router.keep_fresh();
    Ok(router)
}

/// How this deployment bills: plans exactly when Stripe is configured, as the API decides. The key
/// itself is not used here; only whether it is set.
fn billing() -> looptake_core::BillingMode {
    match std::env::var("LOOPTAKE_STRIPE_SECRET_KEY") {
        Ok(key) if !key.trim().is_empty() => looptake_core::BillingMode::Plans,
        _ => looptake_core::BillingMode::Off,
    }
}

/// Open the pool and prove the role is subject to row-level security.
///
/// [`Db::connect`](looptake_db::Db::connect) refuses a superuser, a `BYPASSRLS` role or a table
/// owner, all of which would silently see every tenant.
async fn connect_database(config: &WorkerConfig) -> Result<looptake_db::Db, String> {
    let url = required("DATABASE_URL")?;
    let pool = looptake_db::PoolConfig::new(url)
        .with_application_name(format!("looptake-worker/{}", config.worker_id()))
        // Smaller than the API's: a worker runs few jobs at once, and each port call uses a short
        // transaction.
        .with_max_connections(8)
        .with_min_connections(1);

    looptake_db::Db::connect(&pool)
        .await
        .map_err(|error| format!("DATABASE_URL could not be opened: {error}"))
}

/// Where the daily trend refresh gets its readings. See `looptake_worker::feeds`.
fn trend_feed(transport: &HttpTransport, gateway: &Arc<Gateway>) -> Arc<dyn TrendFeed> {
    match std::env::var("LOOPTAKE_TRENDS_FEED_URL") {
        Ok(url) if url.trim().is_empty() => Arc::new(PushOnlyFeed),
        Ok(url) if url.trim().starts_with("https://") => {
            let feed = HttpTrendFeed::new(transport.clone(), url.trim())
                .with_api_key(std::env::var("LOOPTAKE_TRENDS_FEED_KEY").unwrap_or_default());
            tracing::info!(base_url = feed.base_url(), "trend feed configured");
            Arc::new(feed)
        }
        Ok(_) => {
            // Loud: a push-only deployment also has an empty `GET /trends`, but is not a mistake.
            tracing::error!("LOOPTAKE_TRENDS_FEED_URL must be an https URL");
            Arc::new(MisconfiguredFeed::new(
                "LOOPTAKE_TRENDS_FEED_URL is not an https URL",
            ))
        }
        // Web search on the fast chat model, through the first connection that searches.
        Err(_) => Arc::new(crate::WebSearchFeed::new(Arc::clone(gateway))),
    }
}

/// The video encoder.
///
/// `ffmpeg` by default, at `LOOPTAKE_FFMPEG` or on the path. `LOOPTAKE_ENCODER=null` selects the
/// manifest encoder for smoke deployments, and warns loudly since it stores no MP4s.
fn encoder() -> Arc<dyn Encoder> {
    if std::env::var("LOOPTAKE_ENCODER").is_ok_and(|value| value == "null") {
        tracing::warn!("LOOPTAKE_ENCODER=null: renders will produce manifests, not video");
        return Arc::new(NullEncoder::new().without_frame_hashes());
    }
    let binary = std::env::var("LOOPTAKE_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned());
    let work_dir = std::env::var("LOOPTAKE_RENDER_DIR")
        .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    tracing::info!(%binary, %work_dir, "encoder configured");
    Arc::new(FfmpegEncoder::new(binary, work_dir))
}

/// `ffmpeg` for the frames of a deck's clip media, the same binary the encoder uses.
fn footage() -> Arc<dyn looptake_render::FootageDecoder> {
    let binary = std::env::var("LOOPTAKE_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned());
    Arc::new(looptake_render::FfmpegFootage::new(binary))
}

/// `ffmpeg` for cutting clips, the same binary the encoder uses.
fn clipper() -> Arc<dyn looptake_render::ClipTool> {
    let binary = std::env::var("LOOPTAKE_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned());
    let work_dir = std::env::var("LOOPTAKE_RENDER_DIR")
        .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    Arc::new(looptake_render::FfmpegClipTool::new(binary, work_dir))
}

/// Where a deck's image bytes come from: a directory the deploy populates. A missing file is a
/// render warning, not a failure.
fn media_source() -> Arc<dyn MediaSource> {
    let root = std::env::var("LOOPTAKE_MEDIA_DIR").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join("looptake-media")
            .to_string_lossy()
            .into_owned()
    });
    tracing::info!(%root, "media source configured");
    Arc::new(looptake_render::DirectoryMedia::new(root))
}

/// A required environment variable, or a message naming it.
fn required(name: &str) -> Result<String, String> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(format!("{name} is required")),
    }
}

/// The email client, or one that logs and drops when no mail transport is set.
fn mailer(
    entropy: Arc<dyn looptake_core::Entropy>,
) -> Result<Arc<dyn looptake_providers::Mailer>, String> {
    let Some(transport) =
        looptake_providers::MailTransport::from_env().map_err(|error| error.to_string())?
    else {
        tracing::warn!("no mail transport: email will be logged and dropped");
        return Ok(Arc::new(looptake_providers::LogMailer));
    };
    transport
        .mailer(entropy)
        .map_err(|error| format!("the email client could not be built: {error}"))
}
