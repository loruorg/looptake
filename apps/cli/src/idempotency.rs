//! The automatic `Idempotency-Key`.
//!
//! Every POST marked `idempotent` uses the plan or publishes, so a retry after a timeout must
//! replay, not repeat. The key is a pure function of the request (no clock, no randomness): the
//! same command next week returns last week's post; use `--idempotency-key` for a new one.
//! Material is canonicalised by [`looptake_core::canonical_json`], the same function the API uses.

use looptake_core::idempotency::fingerprint;
use serde_json::{Value, json};

use crate::spec::Method;

/// Marks a key as this CLI's, so a support conversation can tell it from an SDK's.
const PREFIX: &str = "ob-cli";

/// 32 hex characters is 128 bits: enough for one team's request history, short enough for a log.
const DIGEST_CHARS: usize = 32;

/// Derive the key for one call.
///
/// Must match the npm CLI (`packages/cli/src/idempotency.mjs`) exactly, so a re-run under either
/// CLI replays instead of posting twice.
#[must_use]
pub fn derive_key(
    command: &str,
    method: Method,
    path: &str,
    query: &Value,
    body: Option<&Value>,
) -> String {
    let material = json!({
        "command": command,
        "method": method.as_str(),
        "path": path,
        "query": query.clone(),
        "body": body.cloned().unwrap_or(Value::Null),
        // Reserved for two workspaces that would otherwise share a key. Always null today; kept
        // so adding it later does not change every existing key.
        "workspaceHint": Value::Null,
    });
    let digest: String = fingerprint(&material).chars().take(DIGEST_CHARS).collect();
    format!("{PREFIX}-{digest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_matches_the_npm_clis_key_for_the_same_command() {
        // Computed from packages/cli/src/idempotency.mjs. If this fails, the two CLIs disagree
        // on "the same request" and a retry from one of them will publish twice.
        let body = json!({
            "caption": "hi there",
            "selectedAccounts": {"vicevox": ["acc_1"]},
            "schedule": "asap",
        });
        assert_eq!(
            derive_key(
                "posts create",
                Method::Post,
                "/posts",
                &json!({}),
                Some(&body)
            ),
            "ob-cli-71954c5016d95a8815c96bf8eec0a0aa"
        );

        let render = json!({"script": "Three numbers decide your reorder point.", "duration": 12});
        assert_eq!(
            derive_key(
                "influencers render",
                Method::Post,
                "/influencers/inf_6d20aa/videos",
                &json!({}),
                Some(&render),
            ),
            "ob-cli-3d1790147ab0a89d8886f1deee325c39"
        );

        assert_eq!(
            derive_key(
                "automations launch",
                Method::Post,
                "/automations/auto_3ba71c",
                &json!({}),
                None,
            ),
            "ob-cli-f258f42a24bb4a1130fdeea2b9030aa9"
        );
    }

    #[test]
    fn field_order_does_not_change_the_key() {
        // With `preserve_order` these are different objects in memory; the key must not differ.
        let forwards = json!({"caption": "hi there", "selectedAccounts": {"vicevox": ["acc_1"]}, "schedule": "asap"});
        let backwards = json!({"schedule": "asap", "selectedAccounts": {"vicevox": ["acc_1"]}, "caption": "hi there"});
        assert_ne!(forwards.to_string(), backwards.to_string());
        assert_eq!(
            derive_key(
                "posts create",
                Method::Post,
                "/posts",
                &json!({}),
                Some(&forwards)
            ),
            derive_key(
                "posts create",
                Method::Post,
                "/posts",
                &json!({}),
                Some(&backwards)
            )
        );
    }

    #[test]
    fn anything_that_changes_what_is_created_changes_the_key() {
        let base = derive_key(
            "posts create",
            Method::Post,
            "/posts",
            &json!({}),
            Some(&json!({"caption": "a"})),
        );
        let other_caption = derive_key(
            "posts create",
            Method::Post,
            "/posts",
            &json!({}),
            Some(&json!({"caption": "b"})),
        );
        let other_path = derive_key(
            "posts create",
            Method::Post,
            "/posts/x",
            &json!({}),
            Some(&json!({"caption": "a"})),
        );
        let other_query = derive_key(
            "posts create",
            Method::Post,
            "/posts",
            &json!({"workspaceId": "ws_2"}),
            Some(&json!({"caption": "a"})),
        );
        let other_command = derive_key(
            "posts hidden",
            Method::Post,
            "/posts",
            &json!({}),
            Some(&json!({"caption": "a"})),
        );
        let mut keys = vec![base, other_caption, other_path, other_query, other_command];
        keys.sort();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "two different requests share a key");
    }

    #[test]
    fn the_key_is_stable_across_runs_because_nothing_ambient_goes_into_it() {
        let first = derive_key("posts create", Method::Post, "/posts", &json!({}), None);
        let second = derive_key("posts create", Method::Post, "/posts", &json!({}), None);
        assert_eq!(first, second);
        assert!(first.starts_with("ob-cli-"));
        assert_eq!(first.len(), PREFIX.len() + 1 + DIGEST_CHARS);
    }
}
