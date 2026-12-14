//! The application key: from `LOOPTAKE_APP_KEY_V1`, or, for `serve`, made once and kept in the
//! data directory so a self-hosted instance needs no secret to start.
//!
//! Only `serve` makes one. A split deployment must share one key between its processes, and a
//! process that made its own would quietly be unable to open what the others sealed.

use std::io::Write as _;
use std::path::Path;

use looptake_core::OsEntropy;
use looptake_providers::{AppKey, ENV_APP_KEY};

/// The key's file in the data directory.
const KEY_FILE: &str = "app-key";

/// Where `serve` keeps the key it made. The image sets its volume, `/var/lib/looptake`.
const ENV_DATA_DIR: &str = "LOOPTAKE_DATA_DIR";
const DEFAULT_DATA_DIR: &str = "/var/lib/looptake";

/// The key from the environment. Required.
pub(crate) fn from_env() -> Result<AppKey, String> {
    read_env()?.ok_or_else(|| format!("{ENV_APP_KEY} is not set"))
}

/// The key from the environment, else the one in the data directory, made on first start.
pub(crate) fn from_env_or_data_dir() -> Result<AppKey, String> {
    if let Some(key) = read_env()? {
        return Ok(key);
    }
    let dir = std::env::var(ENV_DATA_DIR)
        .ok()
        .filter(|dir| !dir.trim().is_empty())
        .map_or_else(
            || std::path::PathBuf::from(DEFAULT_DATA_DIR),
            std::path::PathBuf::from,
        );
    let key = load_or_create(&dir.join(KEY_FILE))?;
    tracing::info!(dir = %dir.display(), "application key from the data directory");
    Ok(key)
}

fn read_env() -> Result<Option<AppKey>, String> {
    match std::env::var(ENV_APP_KEY) {
        Ok(raw) if !raw.trim().is_empty() => AppKey::decode(&raw)
            .map(Some)
            .map_err(|error| format!("{ENV_APP_KEY} is not valid: {error}")),
        _ => Ok(None),
    }
}

/// Read the key at `path`, or make it there. Readable by its owner only. Two processes starting
/// at once agree: the file is created exclusively and the loser reads the winner's key.
fn load_or_create(path: &Path) -> Result<AppKey, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot make {}: {error}", parent.display()))?;
    }
    let key = AppKey::generate(&OsEntropy);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(format!("{}\n", key.encode()).as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            tracing::warn!(
                path = %path.display(),
                "made a new application key; back it up with the database"
            );
            Ok(key)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let raw = std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            AppKey::decode(&raw)
                .map_err(|error| format!("{} is not valid: {error}", path.display()))
        }
        Err(error) => Err(format!("cannot make {}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_start_makes_the_key_and_later_starts_read_it() {
        let dir = std::env::temp_dir().join(format!("looptake-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(KEY_FILE);

        let made = load_or_create(&path).expect("made");
        let read = load_or_create(&path).expect("read");
        assert_eq!(made, read);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
