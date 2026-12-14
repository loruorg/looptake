//! The dispatcher: argv in, exit code out.
//!
//! Everything outside this process (socket, clock, environment, stdin, stdout, stderr) arrives
//! in a [`Context`], so tests can run real argv against a scripted transport and assert on the
//! two streams and the exit code.

use std::sync::Arc;

use clap::{CommandFactory as _, FromArgMatches as _};
use looptake_core::Clock;
use serde_json::{Value, json};

use crate::commands::{AuthCmd, AuthLoginArgs, Cli, Command, Plan, row_for};
use crate::config::{
    EnvVars, KEY_VAR, config_path, looks_like_key, read_config, redact_key, resolve_auth,
    write_config,
};
use crate::exit::{CliError, Exit};
use crate::http::{ApiClient, ApiRequest, Sleeper, Transport};
use crate::idempotency::derive_key;
use crate::output::{Output, Sink};
use crate::values::{InputSource, query_pairs};
use crate::wait::{
    DEFAULT_POLL_INTERVAL_S, DEFAULT_WAIT_TIMEOUT_S, Poller, WaitKind, next_delay, refusal_reason,
};

/// This CLI's version, which goes in the User-Agent and in `looptake version`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Everything the process would otherwise reach for directly.
#[derive(Clone)]
pub struct Context {
    pub transport: Arc<dyn Transport>,
    pub sleeper: Arc<dyn Sleeper>,
    pub clock: Arc<dyn Clock>,
    pub env: Arc<dyn EnvVars>,
    pub input: Arc<dyn InputSource>,
    pub stdout: Arc<dyn Sink>,
    pub stderr: Arc<dyn Sink>,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context").finish_non_exhaustive()
    }
}

/// The few flags that change how a failure is reported, read before anything can fail.
///
/// So a bad `--format` on a `--json` invocation still prints an error envelope to stdout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Prescan {
    pub json: bool,
    pub quiet: bool,
    pub color: Option<bool>,
}

/// Read `--json`, `--quiet` and `--color` out of raw argv.
#[must_use]
pub fn prescan(argv: &[String]) -> Prescan {
    let mut scan = Prescan::default();
    for token in argv {
        match token.as_str() {
            "--json" | "--json=true" => scan.json = true,
            "--json=false" | "--no-json" => scan.json = false,
            "--quiet" | "--quiet=true" | "-q" => scan.quiet = true,
            "--quiet=false" | "--no-quiet" => scan.quiet = false,
            "--color" | "--color=true" => scan.color = Some(true),
            "--color=false" | "--no-color" => scan.color = Some(false),
            _ => {}
        }
    }
    scan
}

/// Rewrite `--no-flag` into `--flag=false` for the booleans the resolved command actually has.
///
/// clap does not accept `--no-` for an optional-valued flag. Negatable flags are read from
/// clap's own tree (an argument that takes no value), so new booleans need no extra wiring.
#[must_use]
pub fn expand_negations(argv: Vec<String>, command: &clap::Command) -> Vec<String> {
    let mut current = command;
    let mut out = Vec::with_capacity(argv.len());
    let mut passthrough = false;

    for token in argv {
        if passthrough {
            out.push(token);
            continue;
        }
        if token == "--" {
            passthrough = true;
            out.push(token);
            continue;
        }
        // `--no-thing` might itself be a real flag; only rewrite when it is not.
        if let Some(name) = token.strip_prefix("--no-")
            && !has_long(current, &token[2..])
            && !has_long(command, &token[2..])
            && (negatable(current, name) || negatable(command, name))
        {
            out.push(format!("--{name}=false"));
            continue;
        }
        if !token.starts_with('-')
            && let Some(sub) = current.find_subcommand(&token)
        {
            current = sub;
        }
        out.push(token);
    }
    out
}

fn has_long(command: &clap::Command, name: &str) -> bool {
    command.get_arguments().any(|arg| {
        arg.get_long() == Some(name)
            || arg
                .get_all_aliases()
                .is_some_and(|aliases| aliases.contains(&name))
    })
}

fn negatable(command: &clap::Command, name: &str) -> bool {
    command.get_arguments().any(|arg| {
        let matches = arg.get_long() == Some(name)
            || arg
                .get_all_aliases()
                .is_some_and(|aliases| aliases.contains(&name));
        matches
            && arg
                .get_num_args()
                .is_some_and(|range| range.min_values() == 0)
    })
}

/// The exit-code table `--help` prints, from the one place the codes are defined.
fn exit_code_help() -> String {
    let mut lines = vec!["Exit codes:".to_owned()];
    for code in Exit::ALL {
        lines.push(format!(
            "  {}  {:<21} {}",
            code.code(),
            code.name(),
            code.meaning()
        ));
    }
    lines.push(String::new());
    lines.push(
        "Environment: LOOPTAKE_API_KEY and LOOPTAKE_API_BASE override the stored config."
            .to_owned(),
    );
    lines.join("\n")
}

/// Run one invocation.
pub async fn run(argv: Vec<String>, ctx: &Context) -> Exit {
    let scan = prescan(&argv);
    let no_color = ctx
        .env
        .var("NO_COLOR")
        .is_some_and(|value| !value.is_empty());
    let early = Output::new(
        ctx.stdout.clone(),
        ctx.stderr.clone(),
        scan.json,
        scan.quiet,
        scan.color,
        no_color,
    );

    match dispatch(argv, ctx, &early, scan, no_color).await {
        Ok(exit) => exit,
        Err((error, output)) => {
            output.fail(&error);
            error.exit
        }
    }
}

/// The error type carries the output it should be reported on: the real one, once the flags are
/// parsed, or the prescanned one if parsing is what failed.
type Failure = (CliError, Output);

async fn dispatch(
    argv: Vec<String>,
    ctx: &Context,
    early: &Output,
    scan: Prescan,
    no_color: bool,
) -> Result<Exit, Failure> {
    let mut command = Cli::command()
        .version(VERSION)
        .after_help(exit_code_help())
        .after_long_help(exit_code_help());
    command.build();

    let argv = expand_negations(argv, &command);
    // clap reads argv[0] as the program name; `run` gets the arguments only.
    let argv = std::iter::once("looptake".to_owned()).chain(argv);
    let matches = match command.clone().try_get_matches_from(argv) {
        Ok(matches) => matches,
        Err(err) => return answer_clap(&err, early),
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => return answer_clap(&err, early),
    };

    // Rebuild the output now that the real flags are known, so long forms such as
    // `--json=true` and `--color=false` take effect too.
    let output = Output::new(
        ctx.stdout.clone(),
        ctx.stderr.clone(),
        cli.global.json.unwrap_or(scan.json),
        cli.global.quiet.unwrap_or(scan.quiet),
        cli.global.color.or(scan.color),
        no_color,
    );

    let fail = |error: CliError| (error, output.clone());

    if cli.global.version.unwrap_or(false) || matches!(cli.command, Some(Command::Version)) {
        output.result_human(
            &json!({"success": true, "data": {"version": VERSION}}),
            VERSION,
        );
        return Ok(Exit::Ok);
    }

    // `pricing` is compiled in (`looptake_core::plan`): the plans, their unlimited models and the
    // limits. It needs no key or network, and `scripts/check-plans.mjs` generates
    // `apps/web/src/data/plans.gen.ts` from it.
    if matches!(cli.command, Some(Command::Pricing)) {
        output.result_human(
            &json!({"success": true, "data": crate::plans::table()}),
            crate::plans::human().trim_end(),
        );
        return Ok(Exit::Ok);
    }

    // `auth login` and `auth logout` change this machine, not the account, and make no API call.
    // `auth whoami` is `GET /me` and goes through `COMMAND_ROWS` as an alias.
    if let Some(Command::Auth(auth_command @ (AuthCmd::Login(_) | AuthCmd::Logout))) = &cli.command
    {
        return local_auth(auth_command, ctx, &output, cli.global.base.as_deref())
            .await
            .map_err(fail);
    }

    let Some(mut command) = cli.command else {
        // `looptake --json` with nothing else: same outcome as a bare `looptake` (help, exit 0).
        output.say(&Cli::command().render_help().to_string());
        return Ok(Exit::Ok);
    };

    let words = subcommand_words(&matches);
    let row = row_for(&words).ok_or_else(|| {
        fail(CliError::failure(format!(
            "internal: `{}` has no endpoint in the command table",
            words.join(" ")
        )))
    })?;

    let plan = command.plan(row, ctx.input.as_ref()).map_err(fail)?;

    let auth = resolve_auth(
        ctx.env.as_ref(),
        cli.global.key.as_deref(),
        cli.global.base.as_deref(),
    )
    .map_err(fail)?;

    let mut client = ApiClient::new(
        ctx.transport.clone(),
        ctx.sleeper.clone(),
        ctx.clock.clone(),
        auth.api_base.clone(),
        auth.api_key.clone(),
        user_agent(),
    );
    if let Some(seconds) = cli.global.request_timeout {
        client = client.with_timeout_ms(seconds_to_ms(seconds));
    }
    if let Some(retries) = cli.global.retries {
        client = client.with_retries(retries);
    }

    let request = build_request(&plan);
    let verbose = cli.global.verbose.unwrap_or(false);

    if cli.global.dry_run.unwrap_or(false) {
        return dry_run(&plan, &request, &client, &auth, &output).map_err(fail);
    }

    let poller = Poller::new(ctx.sleeper.clone(), ctx.clock.clone());
    execute(&plan, &request, &client, &poller, &output, verbose)
        .await
        .map_err(fail)
}

/// `auth login` and `auth logout`: the two commands that write this machine rather than the account.
async fn local_auth(
    command: &AuthCmd,
    ctx: &Context,
    output: &Output,
    base: Option<&str>,
) -> Result<Exit, CliError> {
    match command {
        AuthCmd::Login(args) => login(args, ctx, output, base).await,
        AuthCmd::Logout => logout(ctx, output),
        // Unreachable: the caller matched on the two local variants before calling.
        AuthCmd::Whoami => Err(CliError::failure(
            "internal: `auth whoami` is an API call and must not reach `local_auth`",
        )),
    }
}

/// Store a key, after checking that it works.
async fn login(
    args: &AuthLoginArgs,
    ctx: &Context,
    output: &Output,
    base: Option<&str>,
) -> Result<Exit, CliError> {
    let key = resolve_new_key(args, ctx)?;
    if !looks_like_key(&key) {
        return Err(CliError::usage("that does not look like an Looptake API key").with_hint(
            "Keys start with lt_live_ or lt_test_. Create one in the dashboard under Developers.",
        ));
    }

    let auth = resolve_auth(ctx.env.as_ref(), Some(&key), base)?;
    let mut identity = Value::Null;
    if !args.force {
        // `GET /me` needs no scope, so it is the honest test of a key. Never store a dead key.
        output.note(&format!("verifying against {}/me", auth.api_base));
        let client = ApiClient::new(
            ctx.transport.clone(),
            ctx.sleeper.clone(),
            ctx.clock.clone(),
            auth.api_base.clone(),
            Some(key.clone()),
            user_agent(),
        );
        let response = client.call(&ApiRequest::get("/me"), output, false).await?;
        identity = response
            .envelope
            .get("data")
            .cloned()
            .unwrap_or(Value::Null);
    }

    let mut config = read_config(ctx.env.as_ref())?;
    if let Some(object) = config.as_object_mut() {
        object.insert("apiKey".to_owned(), json!(key));
        if let Some(explicit) = base {
            object.insert("apiBase".to_owned(), json!(explicit));
        }
    } else {
        config = json!({ "apiKey": key });
    }
    let path = write_config(ctx.env.as_ref(), &config)?;

    let stored = redact_key(&key);
    output.result_human(
        &json!({
            "success": true,
            "data": {
                "stored": true,
                "path": path.display().to_string(),
                "apiKey": stored,
                "apiBase": auth.api_base,
                "identity": identity,
            }
        }),
        &format!("stored {stored} in {}", path.display()),
    );
    Ok(Exit::Ok)
}

/// Remove the stored key, leaving the rest of the file alone.
fn logout(ctx: &Context, output: &Output) -> Result<Exit, CliError> {
    let mut config = read_config(ctx.env.as_ref())?;
    let had_key = config
        .as_object_mut()
        .and_then(|object| object.remove("apiKey"))
        .is_some();
    let path = write_config(ctx.env.as_ref(), &config)?;

    // An exported `LOOPTAKE_API_KEY` still wins over the file, so say that logging out does
    // not disarm it.
    if ctx
        .env
        .var(KEY_VAR)
        .is_some_and(|value| !value.trim().is_empty())
    {
        output.note(&format!(
            "{KEY_VAR} is still set in this shell and wins over the file"
        ));
    }

    output.result_human(
        &json!({
            "success": true,
            "data": { "removed": had_key, "path": path.display().to_string() }
        }),
        if had_key {
            "the stored key was removed"
        } else {
            "there was no stored key"
        },
    );
    Ok(Exit::Ok)
}

/// The key to store: `--key`, then the environment, then stdin. None of the three echoes.
fn resolve_new_key(args: &AuthLoginArgs, ctx: &Context) -> Result<String, CliError> {
    if let Some(explicit) = args.key.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        return Ok(explicit.to_owned());
    }
    if let Some(from_env) = ctx
        .env
        .var(KEY_VAR)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    {
        return Ok(from_env);
    }
    let piped = ctx.input.read_stdin()?.trim().to_owned();
    if piped.is_empty() {
        return Err(CliError::usage("no key was given").with_hint(format!(
            "Pass --key, export {KEY_VAR}, or pipe the key in: echo \"$KEY\" | looptake auth login. \
             This binary never prompts, because a key typed at an echoing prompt ends up in your \
             shell history."
        )));
    }
    Ok(piped)
}

/// Where the config file would be, for a message that names it.
#[must_use]
pub fn stored_config_path(env: &dyn EnvVars) -> String {
    config_path(env).map_or_else(
        || "the config file".to_owned(),
        |path| path.display().to_string(),
    )
}

/// Turn what clap says into either an answer or a usage failure.
///
/// Help and `--version` reach this function as errors; they exit 0, not 2.
fn answer_clap(err: &clap::Error, output: &Output) -> Result<Exit, Failure> {
    use clap::error::ErrorKind;
    let rendered = err.render().to_string();
    match err.kind() {
        ErrorKind::DisplayHelp
        | ErrorKind::DisplayVersion
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            // Under --json this goes to stderr, because stdout belongs to the envelope alone.
            output.say(rendered.trim_end());
            Ok(Exit::Ok)
        }
        _ => {
            let mut lines = rendered.lines();
            let message = lines
                .next()
                .unwrap_or("the command line was not understood")
                .trim_start_matches("error: ")
                .to_owned();
            let rest: Vec<&str> = lines
                .map(str::trim_end)
                .filter(|line| !line.is_empty())
                .collect();
            let mut error = CliError::usage(message);
            if !rest.is_empty() {
                error = error.with_hint(rest.join("\n  "));
            }
            Err((error, output.clone()))
        }
    }
}

/// The subcommand path clap resolved, which is also the name used in the idempotency material.
fn subcommand_words(matches: &clap::ArgMatches) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = matches;
    while let Some((name, sub)) = current.subcommand() {
        words.push(name.to_owned());
        current = sub;
    }
    words
}

fn user_agent() -> String {
    format!("looptake-cli/{VERSION} (rust; {})", std::env::consts::OS)
}

/// Seconds from the command line to milliseconds.
///
/// Clamped to a year: `--request-timeout 1e300` is a typo, not an overflow.
fn seconds_to_ms(seconds: f64) -> u64 {
    const MAX_MS: f64 = 365.0 * 24.0 * 60.0 * 60.0 * 1000.0;
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a positive, finite value far below the u64 range"
    )]
    {
        (seconds * 1000.0).min(MAX_MS) as u64
    }
}

fn build_request(plan: &Plan) -> ApiRequest {
    // Send the key only on calls the API honours it for, so a log never shows false protection.
    let idempotency_key = plan.endpoint.idempotent.then(|| {
        plan.idempotency_override.clone().unwrap_or_else(|| {
            derive_key(
                &plan.command,
                plan.endpoint.method,
                &plan.path,
                &plan.query,
                plan.body.as_ref(),
            )
        })
    });

    ApiRequest {
        method: plan.endpoint.method,
        path: plan.path.clone(),
        query: query_pairs(&plan.query),
        body: plan.body.clone(),
        idempotency_key,
    }
}

fn dry_run(
    plan: &Plan,
    request: &ApiRequest,
    client: &ApiClient,
    auth: &crate::config::Auth,
    output: &Output,
) -> Result<Exit, CliError> {
    let url = client.url_for(request)?;
    let mut headers = serde_json::Map::new();
    headers.insert(
        "Authorization".to_owned(),
        json!(auth.api_key.as_deref().map_or_else(
            || "(no key resolved)".to_owned(),
            |key| format!("Bearer {}", redact_key(key))
        )),
    );
    headers.insert("Accept".to_owned(), json!("application/json"));
    if request.body.is_some() {
        headers.insert("Content-Type".to_owned(), json!("application/json"));
    }
    if let Some(key) = &request.idempotency_key {
        headers.insert("Idempotency-Key".to_owned(), json!(key));
    }

    output.note(&plan.endpoint.cost_note());
    output.result(&json!({
        "success": true,
        "data": {
            "dryRun": true,
            "method": request.method.as_str(),
            "url": url,
            "headers": Value::Object(headers),
            "body": request.body.clone().unwrap_or(Value::Null),
            "keySource": auth.key_source.clone().unwrap_or_else(|| "none".to_owned()),
        },
    }));
    Ok(Exit::Ok)
}

async fn execute(
    plan: &Plan,
    request: &ApiRequest,
    client: &ApiClient,
    poller: &Poller,
    output: &Output,
    verbose: bool,
) -> Result<Exit, CliError> {
    let wants = plan.wait_args.wanted();
    let started_at = poller.now();
    let budget = poller.budget(
        plan.wait_args.timeout.unwrap_or(DEFAULT_WAIT_TIMEOUT_S),
        plan.wait_args
            .poll_interval
            .unwrap_or(DEFAULT_POLL_INTERVAL_S),
    );

    // `content download` answers 409 while the render it just started is running, so with --wait
    // the retry loop wraps the first call rather than following it.
    if wants && plan.retry_on_conflict {
        let envelope =
            retry_through_conflict(request, client, poller, output, budget, verbose).await?;
        output.result(&envelope);
        return Ok(Exit::Ok);
    }

    // The one endpoint that answers a file rather than the envelope; no `data` to poll, so no
    // wait machinery.
    if plan.endpoint.answers_a_file() {
        // `--json` is refused, not ignored: stdout under `--json` must always parse as one
        // JSON value, and this command writes CSV.
        if output.json {
            return Err(CliError::usage(format!(
                "this command answers {}, so --json has nothing to convert. Redirect stdout to a \
                 file instead, or use `looptake analytics posts --json` for the same rows as JSON.",
                plan.endpoint.produces()
            )));
        }
        let response = client.call(request, output, verbose).await?;
        output.file(&response.body);
        return Ok(Exit::Ok);
    }

    let first = client.call(request, output, verbose).await?;
    let Some(kind) = plan.wait.filter(|_| wants) else {
        output.result(&first.envelope);
        return Ok(Exit::Ok);
    };

    let data = first.envelope.get("data").cloned().unwrap_or(Value::Null);
    if kind.terminal(&data, started_at) {
        output.result(&first.envelope);
        return Ok(finish(kind, &data, output));
    }

    if let Some(reason) = refusal_reason(kind, &data, budget.deadline, started_at) {
        // Not a failure: the post was created as asked. Do not block a terminal for a month.
        output.note(&format!("not waiting: this {} is {reason}", kind.noun()));
        output.result(&first.envelope);
        return Ok(Exit::Ok);
    }

    output.note(&format!(
        "waiting for the {} ({})",
        kind.noun(),
        kind.progress(&data)
    ));
    let path = kind.poll_path(&data)?;
    let envelope = poller
        .run(kind, &path, budget, started_at, client, output, verbose)
        .await?;
    let data = envelope.get("data").cloned().unwrap_or(Value::Null);
    output.result(&envelope);
    Ok(finish(kind, &data, output))
}

/// A job that ended badly is exit 1, and says so on stderr rather than only in the envelope.
fn finish(kind: WaitKind, data: &Value, output: &Output) -> Exit {
    if kind.failed(data) {
        output.warn(&format!(
            "the {} finished in a failed state: {}",
            kind.noun(),
            kind.progress(data)
        ));
        return Exit::Failure;
    }
    Exit::Ok
}

async fn retry_through_conflict(
    request: &ApiRequest,
    client: &ApiClient,
    poller: &Poller,
    output: &Output,
    budget: crate::wait::WaitBudget,
    verbose: bool,
) -> Result<Value, CliError> {
    let mut delay = budget.interval_ms.max(50);
    loop {
        match client.call(request, output, verbose).await {
            Ok(success) => return Ok(success.envelope),
            Err(err) if err.kind == looptake_core::ApiErrorType::Conflict => {
                let remaining = (budget.deadline - poller.now()).num_milliseconds();
                if remaining <= 0 {
                    return Err(
                        CliError::timeout("gave up waiting for the render to finish").with_hint(
                            "The render is still running. Re-run the command to pick it up.",
                        ),
                    );
                }
                output.note("render in progress, asking again");
                poller.sleep_ms(delay.min(remaining.unsigned_abs())).await;
                delay = next_delay(delay);
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| (*token).to_owned()).collect()
    }

    #[test]
    fn the_prescan_sees_the_reporting_flags_before_anything_can_fail() {
        // A bad --format on a --json invocation must still print an envelope, and that decision
        // is made here, before the parser has run.
        assert!(prescan(&argv(&["posts", "list", "--json"])).json);
        assert!(prescan(&argv(&["--json=true", "whoami"])).json);
        assert!(!prescan(&argv(&["--json=false", "whoami"])).json);
        assert!(!prescan(&argv(&["--no-json", "whoami"])).json);
        assert!(prescan(&argv(&["-q", "whoami"])).quiet);
        assert_eq!(prescan(&argv(&["--no-color", "whoami"])).color, Some(false));
        assert_eq!(prescan(&argv(&["whoami"])).color, None);
    }

    #[test]
    fn a_no_prefixed_boolean_becomes_an_explicit_false() {
        let mut command = Cli::command();
        command.build();

        assert_eq!(
            expand_negations(
                argv(&["content", "listicle", "--no-mention-business"]),
                &command
            ),
            argv(&["content", "listicle", "--mention-business=false"])
        );
        // Globals are negatable from anywhere, because they are declared on the root.
        assert_eq!(
            expand_negations(argv(&["--no-json", "whoami"]), &command),
            argv(&["--json=false", "whoami"])
        );
        // A flag that takes a value is not a boolean, so `--no-` is left alone for clap to
        // reject by name rather than being turned into a value it never had.
        assert_eq!(
            expand_negations(argv(&["posts", "list", "--no-status"]), &command),
            argv(&["posts", "list", "--no-status"])
        );
        // A boolean that belongs to another command is not negatable here either.
        assert_eq!(
            expand_negations(argv(&["posts", "list", "--no-mention-business"]), &command),
            argv(&["posts", "list", "--no-mention-business"])
        );
        // Everything after `--` belongs to whatever the command launches.
        assert_eq!(
            expand_negations(argv(&["whoami", "--", "--no-json"]), &command),
            argv(&["whoami", "--", "--no-json"])
        );
    }

    #[test]
    fn the_exit_code_table_in_help_is_the_one_the_codes_define() {
        let help = exit_code_help();
        for code in Exit::ALL {
            assert!(
                help.contains(code.name()),
                "{} is missing from --help",
                code.name()
            );
            assert!(help.contains(&code.code().to_string()));
        }
        assert!(help.contains("LOOPTAKE_API_KEY"));
    }

    #[test]
    fn seconds_become_milliseconds_without_overflowing() {
        assert_eq!(seconds_to_ms(2.0), 2000);
        assert_eq!(seconds_to_ms(0.25), 250);
        assert_eq!(seconds_to_ms(-1.0), 0);
        assert_eq!(seconds_to_ms(f64::INFINITY), 0);
        // A typo, not a request for a 10^300 ms deadline.
        assert_eq!(seconds_to_ms(1e300), 365 * 24 * 60 * 60 * 1000);
    }
}
