//! `looptake-server`: the API, the worker and the migrations in one binary.
//!
//! `serve` is a whole instance in one process: migrations, then the API and the worker. `api`,
//! `worker` and `migrate` split them for a deployment that scales each on its own. A failed check
//! logs and exits non-zero, never panics: a backtrace could put the application key into the log.

mod key;
mod migrate;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use looptake_worker::Shutdown;

#[derive(Debug, Parser)]
#[command(name = "looptake-server", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, Subcommand)]
enum Command {
    /// Apply the migrations, then run the API and the worker in one process. Makes and keeps an
    /// application key in the data directory when the environment has none.
    Serve,
    /// Run the API and the web app.
    Api,
    /// Run the job worker.
    Worker,
    /// Apply the migrations as the schema owner, and make the app's login role when it is missing.
    Migrate,
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    looptake_api::trace::init();
    let cli = Cli::parse();
    match Box::pin(run(cli.command)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!(%reason, "looptake-server stopped");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Migrate => migrate::run().await,
        Command::Api => {
            let config = api_config(&key::from_env()?)?;
            let shutdown = on_signal();
            looptake_api::boot::serve(&config, async move { shutdown.wait().await })
                .await
                .map_err(|error| error.to_string())
        }
        Command::Worker => {
            let key = key::from_env()?;
            looptake_worker::boot::run(&key, on_signal())
                .await
                .map(|_| ())
        }
        Command::Serve => {
            migrate::run().await?;
            let key = key::from_env_or_data_dir()?;
            let config = api_config(&key)?;
            let shutdown = on_signal();
            // Whichever half stops first, for a signal or a failure, stops the other.
            let api = async {
                let stopping = shutdown.clone();
                let result =
                    looptake_api::boot::serve(&config, async move { stopping.wait().await })
                        .await
                        .map_err(|error| error.to_string());
                shutdown.stop();
                result
            };
            let worker = async {
                let result = looptake_worker::boot::run(&key, shutdown.clone())
                    .await
                    .map(|_| ());
                shutdown.stop();
                result
            };
            let (api, worker) = tokio::join!(api, worker);
            api.and(worker)
        }
    }
}

fn api_config(key: &looptake_providers::AppKey) -> Result<looptake_api::Config, String> {
    looptake_api::Config::from_env(key)
        .map_err(|error| format!("configuration is incomplete: {error}"))
}

/// A drain signal that `SIGTERM` or `SIGINT` fires. An in-flight job finishes under its lease and
/// an in-flight request finishes, instead of being cut off.
fn on_signal() -> Shutdown {
    let shutdown = Shutdown::new();
    let fired = shutdown.clone();
    tokio::spawn(async move {
        let interrupt = async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::error!(%error, "could not listen for SIGINT");
                std::future::pending::<()>().await;
            }
        };
        let terminate = async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut signal) => {
                    signal.recv().await;
                }
                Err(error) => {
                    tracing::error!(%error, "could not listen for SIGTERM");
                    std::future::pending::<()>().await;
                }
            }
        };
        tokio::select! {
            () = interrupt => tracing::info!("SIGINT: draining"),
            () = terminate => tracing::info!("SIGTERM: draining"),
        }
        fired.stop();
    });
    shutdown
}
