//! Where the key and the base URL come from, and in which order.
//!
//! The file is `~/.config/looptake/config.json` (or `$XDG_CONFIG_HOME/looptake/config.json`),
//! written by `looptake auth login` in either CLI. This binary never prompts for a key (it cannot
//! turn off echo), so `auth login` takes it from `--key`, `LOOPTAKE_API_KEY` or stdin.
//! Order: flag, then environment (so CI needs no login step), then file.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde_json::Value;

use crate::exit::CliError;
use crate::spec::DEFAULT_API_BASE;

/// The process environment, injected.
///
/// `std::env::set_var` is process-global and racy under a multi-threaded test runner.
pub trait EnvVars: Send + Sync + fmt::Debug {
    fn var(&self, name: &str) -> Option<String>;
}

/// The real environment.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemEnv;

impl EnvVars for SystemEnv {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

/// A fixed environment, for tests.
#[derive(Debug, Clone, Default)]
pub struct MapEnv(BTreeMap<String, String>);

impl MapEnv {
    #[must_use]
    pub fn new(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }
}

impl EnvVars for MapEnv {
    fn var(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }
}

/// The two environment variables this CLI reads, named once.
pub const KEY_VAR: &str = "LOOPTAKE_API_KEY";
/// The base URL override. Points a whole shell session at staging.
pub const BASE_VAR: &str = "LOOPTAKE_API_BASE";

const KEY_PREFIXES: [&str; 2] = ["lt_live_", "lt_test_"];

/// Whether a string is shaped like an Looptake key.
#[must_use]
pub fn looks_like_key(value: &str) -> bool {
    KEY_PREFIXES.iter().any(|prefix| value.starts_with(prefix))
}

/// `lt_live_1a2b…c3d4` — enough to tell two keys apart, not enough to use one.
#[must_use]
pub fn redact_key(value: &str) -> String {
    if value.chars().count() < 12 {
        return "****".to_owned();
    }
    let prefix = KEY_PREFIXES
        .iter()
        .find(|prefix| value.starts_with(**prefix))
        .map_or(&value[..3], |prefix| *prefix);
    let rest: String = value[prefix.len()..].chars().take(4).collect();
    let tail: String = value
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}{rest}…{tail}")
}

/// The config directory, from `XDG_CONFIG_HOME` or `HOME`.
#[must_use]
pub fn config_dir(env: &dyn EnvVars) -> Option<PathBuf> {
    let base = env
        .var("XDG_CONFIG_HOME")
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env.var("HOME")
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(base.join("looptake"))
}

/// The config file.
#[must_use]
pub fn config_path(env: &dyn EnvVars) -> Option<PathBuf> {
    config_dir(env).map(|dir| dir.join("config.json"))
}

/// Read the stored config, or `{}` when there is none.
///
/// A missing file is normal; a corrupt file is reported, not treated as "no key".
pub fn read_config(env: &dyn EnvVars) -> Result<Value, CliError> {
    let Some(path) = config_path(env) else {
        return Ok(Value::Object(serde_json::Map::new()));
    };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Value::Object(serde_json::Map::new()));
        }
        Err(err) => {
            return Err(CliError::failure(format!(
                "cannot read {}: {err}",
                path.display()
            )));
        }
    };
    serde_json::from_str(&raw).map_err(|_| {
        CliError::usage(format!("{} is not valid JSON", path.display()))
            .with_hint("Delete the file and run `looptake login` again.")
    })
}

/// Write the config file, creating its directory, at mode `0600`.
///
/// The file holds a live API key, so it must be owner-only. Written to a temporary file and
/// renamed, so an interrupted write cannot leave a half-written file.
pub fn write_config(env: &dyn EnvVars, config: &Value) -> Result<PathBuf, CliError> {
    let path = config_path(env).ok_or_else(|| {
        CliError::usage(
            "neither XDG_CONFIG_HOME nor HOME is set, so there is nowhere to store a key",
        )
        .with_hint("Export LOOPTAKE_API_KEY instead, or pass --key on each command.")
    })?;
    let dir = path
        .parent()
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| CliError::failure(format!("{} has no parent directory", path.display())))?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| CliError::failure(format!("cannot create {}: {err}", dir.display())))?;

    let body = serde_json::to_string_pretty(config)
        .map_err(|err| CliError::failure(format!("cannot encode the config: {err}")))?;
    let temporary = dir.join("config.json.tmp");
    std::fs::write(&temporary, format!("{body}\n"))
        .map_err(|err| CliError::failure(format!("cannot write {}: {err}", temporary.display())))?;
    restrict(&temporary)?;
    std::fs::rename(&temporary, &path)
        .map_err(|err| CliError::failure(format!("cannot write {}: {err}", path.display())))?;
    Ok(path)
}

/// Owner-only permissions on a file that holds a key.
#[cfg(unix)]
fn restrict(path: &std::path::Path) -> Result<(), CliError> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| {
        CliError::failure(format!(
            "cannot set permissions on {}: {err}",
            path.display()
        ))
    })
}

/// Windows has no mode bits to set, and the user profile directory is already per-user.
#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) -> Result<(), CliError> {
    Ok(())
}

/// The resolved key and base, with where each came from.
///
/// The sources let `--dry-run` and `--verbose` say which key is about to be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Auth {
    pub api_key: Option<String>,
    pub key_source: Option<String>,
    pub api_base: String,
    pub base_source: String,
}

/// Resolve the key and base for this invocation.
pub fn resolve_auth(
    env: &dyn EnvVars,
    key: Option<&str>,
    base: Option<&str>,
) -> Result<Auth, CliError> {
    let config = read_config(env)?;
    let config_key = config.get("apiKey").and_then(Value::as_str);
    let config_base = config.get("apiBase").and_then(Value::as_str);
    let stored_at = config_path(env).map_or_else(
        || "the config file".to_owned(),
        |path| path.display().to_string(),
    );

    let env_key = env.var(KEY_VAR).filter(|value| !value.trim().is_empty());
    let (api_key, key_source) = match (key, env_key, config_key) {
        (Some(explicit), _, _) => (Some(explicit.trim().to_owned()), Some("--key".to_owned())),
        (None, Some(from_env), _) => (Some(from_env.trim().to_owned()), Some(KEY_VAR.to_owned())),
        (None, None, Some(stored)) => (Some(stored.to_owned()), Some(stored_at.clone())),
        (None, None, None) => (None, None),
    };

    let env_base = env.var(BASE_VAR).filter(|value| !value.trim().is_empty());
    let (api_base, base_source) = match (base, env_base, config_base) {
        (Some(explicit), _, _) => (explicit.to_owned(), "--base".to_owned()),
        (None, Some(from_env), _) => (from_env, BASE_VAR.to_owned()),
        (None, None, Some(stored)) => (stored.to_owned(), stored_at),
        (None, None, None) => (DEFAULT_API_BASE.to_owned(), "default".to_owned()),
    };

    Ok(Auth {
        api_key,
        key_source,
        // A trailing slash would make every path `//posts`, which some proxies 404.
        api_base: api_base.trim_end_matches('/').to_owned(),
        base_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_beats_the_environment_which_beats_the_stored_key() {
        let env = MapEnv::new(&[(KEY_VAR, "lt_live_fromenv0000000000000000000")]);
        let auth =
            resolve_auth(&env, Some("lt_live_fromflag00000000000000000"), None).expect("resolves");
        assert_eq!(auth.key_source.as_deref(), Some("--key"));
        assert_eq!(
            auth.api_key.as_deref(),
            Some("lt_live_fromflag00000000000000000")
        );

        let auth = resolve_auth(&env, None, None).expect("resolves");
        assert_eq!(auth.key_source.as_deref(), Some(KEY_VAR));
    }

    #[test]
    fn the_base_falls_back_to_the_published_one_and_loses_its_trailing_slash() {
        let auth = resolve_auth(&MapEnv::default(), None, None).expect("resolves");
        assert_eq!(auth.api_base, DEFAULT_API_BASE);
        assert_eq!(auth.base_source, "default");

        let env = MapEnv::new(&[(BASE_VAR, "https://staging.example/api/v1/")]);
        let auth = resolve_auth(&env, None, None).expect("resolves");
        assert_eq!(auth.api_base, "https://staging.example/api/v1");
        assert_eq!(auth.base_source, BASE_VAR);
    }

    #[test]
    fn no_key_anywhere_is_not_an_error_until_something_needs_one() {
        // `--dry-run` and `--help` work without a key; only a request refuses.
        let auth = resolve_auth(&MapEnv::default(), None, None).expect("resolves");
        assert_eq!(auth.api_key, None);
        assert_eq!(auth.key_source, None);
    }

    #[test]
    fn a_stored_key_is_read_from_the_file_the_npm_cli_writes() {
        let dir = std::env::temp_dir().join(format!("looptake-cli-config-{}", std::process::id()));
        let looptake = dir.join("looptake");
        std::fs::create_dir_all(&looptake).expect("temp dir");
        std::fs::write(
            looptake.join("config.json"),
            r#"{"version":1,"apiKey":"lt_live_stored000000000000000000","apiBase":"https://stored.example/api/v1"}"#,
        )
        .expect("write config");

        let env = MapEnv::new(&[("XDG_CONFIG_HOME", &dir.display().to_string())]);
        let auth = resolve_auth(&env, None, None).expect("resolves");
        assert_eq!(
            auth.api_key.as_deref(),
            Some("lt_live_stored000000000000000000")
        );
        assert_eq!(auth.api_base, "https://stored.example/api/v1");
        assert!(
            auth.key_source
                .as_deref()
                .unwrap_or_default()
                .ends_with("config.json"),
            "{auth:?}"
        );

        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_corrupt_config_is_reported_rather_than_treated_as_no_key() {
        let dir = std::env::temp_dir().join(format!("looptake-cli-broken-{}", std::process::id()));
        let looptake = dir.join("looptake");
        std::fs::create_dir_all(&looptake).expect("temp dir");
        std::fs::write(looptake.join("config.json"), "{not json").expect("write config");

        let env = MapEnv::new(&[("XDG_CONFIG_HOME", &dir.display().to_string())]);
        let err = resolve_auth(&env, None, None).expect_err("reports the file");
        assert!(err.message.contains("not valid JSON"), "{}", err.message);

        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_redacted_key_identifies_without_disclosing() {
        let redacted = redact_key("lt_live_1a2b3c4d5e6f7g8h9i0j");
        assert_eq!(redacted, "lt_live_1a2b…9i0j");
        assert!(!redacted.contains("3c4d5e6f"));
        assert_eq!(redact_key("short"), "****");
    }

    #[test]
    fn only_the_two_documented_prefixes_look_like_keys() {
        assert!(looks_like_key("lt_live_x"));
        assert!(looks_like_key("lt_test_x"));
        assert!(!looks_like_key("sk-live-x"));
    }
}
