//! The one provider setting the environment may carry: an `OpenRouter` key, so a deployment that
//! has one keeps working with nothing set up in Settings. Everything else is set in Settings.

use looptake_core::{
    ConnectionId, ConnectionRecord, ConnectionScope, ConnectionSource, Entropy, ProviderKind,
    stable_uuid,
};

use super::build::Builder;
use crate::error::ProviderResult;

/// The variable.
pub const OPENROUTER_KEY_VAR: &str = "LOOPTAKE_OPENROUTER_API_KEY";

/// The id of the connection the environment's key makes. Stable, so every process and every
/// restart names the same row.
#[must_use]
pub fn environment_connection_id() -> ConnectionId {
    ConnectionId::from_uuid(stable_uuid("provider-connection", "environment/openrouter"))
}

/// The connection the environment names, if it names one, with its key sealed.
///
/// # Errors
///
/// When the key cannot be sealed, which a well-formed application key never causes.
pub fn environment_connection(
    builder: &Builder,
    entropy: &dyn Entropy,
    lookup: impl Fn(&str) -> Option<String>,
) -> ProviderResult<Option<ConnectionRecord>> {
    let Some(key) = lookup(OPENROUTER_KEY_VAR).filter(|key| !key.trim().is_empty()) else {
        return Ok(None);
    };
    let key = key.trim();
    let mut record = ConnectionRecord {
        id: environment_connection_id(),
        scope: ConnectionScope::Instance,
        kind: ProviderKind::OpenRouter,
        label: ProviderKind::OpenRouter.label().to_owned(),
        base_url: None,
        secret_sealed: None,
        key_hint: Some(key_hint(key)),
        settings: serde_json::json!({}),
        enabled: true,
        position: 0,
        source: ConnectionSource::Environment,
    };
    record.secret_sealed = Some(builder.seal(&record, key, entropy)?);
    Ok(Some(record))
}

/// `config` with the environment's connection in it, when the database does not hold it yet.
#[must_use]
pub fn with_environment(
    mut config: looptake_core::ProviderConfig,
    environment: Option<&ConnectionRecord>,
) -> looptake_core::ProviderConfig {
    if let Some(record) = environment
        && !config.connections.iter().any(|known| known.id == record.id)
    {
        config.connections.push(record.clone());
    }
    config
}

/// The last four characters of a key, which the settings screen shows.
#[must_use]
pub fn key_hint(key: &str) -> String {
    let chars: Vec<char> = key.trim().chars().collect();
    chars[chars.len().saturating_sub(4)..].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_is_the_last_four_characters() {
        assert_eq!(key_hint("sk-or-v1-abcdef"), "cdef");
        assert_eq!(key_hint("ab"), "ab");
    }
}
