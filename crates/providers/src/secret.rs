//! [`ApiKey`]: a credential whose `Debug` does not print it. Not encryption; it only stops the
//! key leaking through logs, error reports and panic messages.

use std::fmt;

use zeroize::Zeroizing;

use crate::error::{ProviderError, ProviderResult};

/// A provider credential.
///
/// Held in a [`Zeroizing`] so the bytes are wiped when the last clone drops rather than left in
/// freed heap for a core dump to pick up.
#[derive(Clone)]
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// Wrap a credential, refusing an empty one, so a missing env variable fails here and not as
    /// a `401` from a live API.
    pub fn new(value: impl Into<String>) -> ProviderResult<Self> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(ProviderError::Config("an API key was empty"));
        }
        Ok(Self(Zeroizing::new(value)))
    }

    /// The credential itself. Named so that every use is greppable.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_never_prints_itself() {
        let key = ApiKey::new("sk-ant-super-secret").expect("non-empty");
        assert_eq!(format!("{key:?}"), "ApiKey(***)");
        assert!(!format!("{key:?}").contains("secret"));
        assert_eq!(key.expose(), "sk-ant-super-secret");
    }

    #[test]
    fn a_key_nested_in_a_struct_still_hides() {
        // The real leak path: nobody prints the key, they print the client that holds it.
        #[derive(Debug)]
        struct Client {
            key: ApiKey,
        }
        let client = Client {
            key: ApiKey::new("lt_live_abc").expect("non-empty"),
        };
        assert!(!format!("{client:?}").contains("lt_live_abc"), "{client:?}");
        assert_eq!(
            client.key.expose(),
            "lt_live_abc",
            "the value is still reachable on purpose"
        );
    }

    #[test]
    fn an_empty_key_is_a_configuration_error_not_a_401_later() {
        assert!(ApiKey::new("").is_err());
        assert!(ApiKey::new("   ").is_err());
    }
}
