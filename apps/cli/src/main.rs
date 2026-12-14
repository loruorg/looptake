//! The `looptake` binary.
//!
//! Wiring only: builds the real [`Context`], calls [`looptake_cli::app::run`] and exits with its
//! code. All testable logic lives behind that call.

use std::process::ExitCode;
use std::sync::Arc;

use looptake_cli::app::{Context, run};
use looptake_cli::config::SystemEnv;
use looptake_cli::exit::{CliError, Exit};
use looptake_cli::http::{ReqwestTransport, TokioSleeper};
use looptake_cli::output::{Output, Stderr, Stdout};
use looptake_cli::values::SystemInput;
use looptake_core::SystemClock;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let stdout = Arc::new(Stdout);
    let stderr = Arc::new(Stderr);

    let transport = match ReqwestTransport::new() {
        Ok(transport) => Arc::new(transport),
        Err(error) => return report_startup_failure(&error, stdout, stderr),
    };

    let ctx = Context {
        transport,
        sleeper: Arc::new(TokioSleeper),
        clock: Arc::new(SystemClock),
        env: Arc::new(SystemEnv),
        input: Arc::new(SystemInput),
        stdout,
        stderr,
    };

    let argv: Vec<String> = std::env::args().skip(1).collect();
    let exit = run(argv, &ctx).await;
    // Return `ExitCode` rather than call `std::process::exit`, so destructors and sink flushes run
    // and the last JSON line is not truncated.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "every Exit code is 0..=8"
    )]
    ExitCode::from(exit.code() as u8)
}

/// The one failure that can happen before there is anything to report it with.
fn report_startup_failure(error: &CliError, stdout: Arc<Stdout>, stderr: Arc<Stderr>) -> ExitCode {
    // Prescan argv for `--json` so a failure before parsing still prints an envelope.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let scan = looptake_cli::app::prescan(&argv);
    let output = Output::new(stdout, stderr, scan.json, scan.quiet, scan.color, false);
    output.fail(error);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "every Exit code is 0..=8"
    )]
    ExitCode::from(Exit::Failure.code() as u8)
}
