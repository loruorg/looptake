//! The 2026-07-28 revision of MCP, beside the older ones, on `POST /mcp`.
//!
//! This revision has no `initialize` and no session. Each request names its revision and its client
//! in `params._meta`, and the transport repeats three of those fields as headers. A request with
//! that `_meta` is answered by the rules here, one without it by the older rules in [`super::mcp`].

use axum::http::{HeaderMap, StatusCode};
use base64::Engine as _;
use serde_json::{Value, json};

use super::mcp::PROTOCOL_VERSIONS;

/// The revision.
pub const REVISION: &str = "2026-07-28";

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// A header does not say what the body says.
const HEADER_MISMATCH: i64 = -32_020;
/// A revision this server does not speak.
const UNSUPPORTED_VERSION: i64 = -32_022;
const METHOD_NOT_FOUND: i64 = -32_601;

/// How long a client may keep a list. The tools change only with a release.
const CACHE_MS: u64 = 3_600_000;

/// Why a request is not answered. Always `400`.
#[derive(Debug)]
pub struct Refusal {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Refusal {
    fn mismatch(message: String) -> Self {
        Self {
            code: HEADER_MISMATCH,
            message,
            data: None,
        }
    }

    fn unsupported(asked: &str) -> Self {
        let supported: Vec<&str> = std::iter::once(REVISION)
            .chain(PROTOCOL_VERSIONS.iter().copied())
            .collect();
        Self {
            code: UNSUPPORTED_VERSION,
            message: format!("This server speaks MCP {}.", supported.join(", ")),
            data: Some(json!({ "supported": supported, "requested": asked })),
        }
    }

    /// The JSON-RPC error for the request `id`.
    pub fn reply(&self, id: &Value) -> Value {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let (Some(object), Some(data)) = (error.as_object_mut(), &self.data) {
            object.insert("data".to_owned(), data.clone());
        }
        json!({ "jsonrpc": "2.0", "id": id, "error": error })
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

/// A header value, out of the Base64 form that carries text a header cannot.
fn decoded(value: &str) -> String {
    value
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
        .and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| value.to_owned())
}

/// True for a request of this revision, false for one of the older ones.
pub fn speaks(headers: &HeaderMap, message: &Value) -> Result<bool, Refusal> {
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    let Some(version) = params["_meta"][META_VERSION].as_str() else {
        // A client of both eras may keep the header when it falls back to `initialize`.
        return if header(headers, "mcp-protocol-version") == Some(REVISION)
            && method != "initialize"
        {
            Err(Refusal::mismatch(format!(
                "MCP {REVISION} takes one request per POST, with `{META_VERSION}` in `params._meta`."
            )))
        } else {
            Ok(false)
        };
    };
    if version != REVISION {
        return Err(Refusal::unsupported(version));
    }
    let named = (method == "tools/call")
        .then(|| params["name"].as_str())
        .flatten();
    for (name, wanted) in [
        ("MCP-Protocol-Version", Some(version)),
        ("Mcp-Method", Some(method)),
        ("Mcp-Name", named),
    ] {
        let Some(wanted) = wanted else { continue };
        if header(headers, name).map(decoded).as_deref() != Some(wanted) {
            return Err(Refusal::mismatch(format!(
                "The `{name}` header must have the value from the request body."
            )));
        }
    }
    Ok(true)
}

/// The answer to `server/discover`, which takes the place of `initialize`.
pub fn discover(instructions: &str) -> Value {
    json!({
        "supportedVersions": [REVISION],
        "capabilities": { "tools": {} },
        "instructions": instructions,
    })
}

/// Add what this revision asks of an answer to `method`, and give its status.
pub fn finish(method: &str, server: &Value, reply: &mut Value) -> StatusCode {
    let Some(result) = reply.get_mut("result").and_then(Value::as_object_mut) else {
        return if reply["error"]["code"] == METHOD_NOT_FOUND {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::OK
        };
    };
    result.insert("resultType".to_owned(), json!("complete"));
    result.insert("_meta".to_owned(), json!({ META_SERVER: server }));
    let scope = match method {
        "server/discover" => Some("public"),
        // The list follows the scopes of the credential.
        "tools/list" => Some("private"),
        _ => None,
    };
    if let Some(scope) = scope {
        result.insert("ttlMs".to_owned(), json!(CACHE_MS));
        result.insert("cacheScope".to_owned(), json!(scope));
    }
    StatusCode::OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Harness, Reply};

    fn request(method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            META_VERSION: REVISION,
            "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
    }

    /// Send `message` with the headers that it needs, and `key` when there is one.
    async fn send(harness: &Harness, key: Option<&str>, message: &Value) -> Reply {
        let mut headers = vec![
            ("mcp-protocol-version", REVISION.to_owned()),
            (
                "mcp-method",
                message["method"].as_str().unwrap_or_default().to_owned(),
            ),
        ];
        if let Some(name) = message["params"]["name"].as_str() {
            headers.push(("mcp-name", name.to_owned()));
        }
        if let Some(key) = key {
            headers.push(("authorization", format!("Bearer {key}")));
        }
        harness
            .request_with("POST", "/mcp", Some(message.clone()), &headers)
            .await
    }

    #[tokio::test]
    async fn a_client_discovers_lists_and_calls_with_no_handshake() {
        let harness = Harness::new().await;
        let found = send(&harness, None, &request("server/discover", json!({}))).await;
        assert_eq!(found.status, 200, "{}", found.body());
        let result = &found.body()["result"];
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["supportedVersions"], json!([REVISION]));
        assert!(result["capabilities"]["tools"].is_object());
        assert_eq!(result["_meta"][META_SERVER]["name"], "looptake");
        assert_eq!(result["cacheScope"], "public");
        assert_eq!(result["ttlMs"], CACHE_MS);

        for key in [None, Some(harness.key.as_str())] {
            let listed = send(&harness, key, &request("tools/list", json!({}))).await;
            assert_eq!(listed.status, 200, "{}", listed.body());
            let result = &listed.body()["result"];
            assert!(result["tools"].as_array().is_some_and(|t| !t.is_empty()));
            assert_eq!(result["cacheScope"], "private");
        }

        let call = request(
            "tools/call",
            json!({ "name": "looptake_get_post", "arguments": { "id": harness.post.to_string() } }),
        );
        let called = send(&harness, Some(&harness.key), &call).await;
        assert_eq!(called.status, 200, "{}", called.body());
        let result = &called.body()["result"];
        assert_eq!(result["resultType"], "complete");
        assert_eq!(
            result["structuredContent"]["data"]["id"],
            harness.post.to_string()
        );
        assert!(result.get("ttlMs").is_none(), "a call is not cached");
        assert_eq!(send(&harness, None, &call).await.status, 401);
    }

    #[tokio::test]
    async fn a_removed_method_is_404_and_a_wrong_header_is_400() {
        let harness = Harness::new().await;
        let ping = send(&harness, Some(&harness.key), &request("ping", json!({}))).await;
        assert_eq!(ping.status, 404, "{}", ping.body());
        assert_eq!(ping.body()["error"]["code"], METHOD_NOT_FOUND);

        let list = request("tools/list", json!({}));
        for (method, version) in [("tools/call", REVISION), ("tools/list", "2025-11-25")] {
            let reply = harness
                .request_with(
                    "POST",
                    "/mcp",
                    Some(list.clone()),
                    &[
                        ("mcp-protocol-version", version.to_owned()),
                        ("mcp-method", method.to_owned()),
                    ],
                )
                .await;
            assert_eq!(reply.status, 400, "{}", reply.body());
            assert_eq!(reply.body()["error"]["code"], HEADER_MISMATCH);
            assert_eq!(reply.body()["id"], 7);
        }

        let mut newer = request("tools/list", json!({}));
        newer["params"]["_meta"][META_VERSION] = json!("2099-01-01");
        let reply = send(&harness, None, &newer).await;
        assert_eq!(reply.status, 400);
        let error = &reply.body()["error"];
        assert_eq!(error["code"], UNSUPPORTED_VERSION);
        assert_eq!(error["data"]["requested"], "2099-01-01");
        assert_eq!(error["data"]["supported"][0], REVISION);
    }

    #[test]
    fn the_older_revisions_keep_their_own_rules() {
        let old = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        let with = |version: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(
                "mcp-protocol-version",
                axum::http::HeaderValue::from_static(version),
            );
            headers
        };
        assert!(!speaks(&HeaderMap::new(), &old).expect("older"));
        assert!(!speaks(&with("2025-11-25"), &old).expect("older"));
        assert!(speaks(&with(REVISION), &old).is_err());
        let fallback = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        assert!(!speaks(&with(REVISION), &fallback).expect("a client that falls back"));
        assert!(!speaks(&HeaderMap::new(), &json!([old])).expect("a batch is no request"));
    }

    #[test]
    fn a_name_that_a_header_cannot_carry_comes_as_base64() {
        assert_eq!(
            decoded("=?base64?bG9vcHRha2VfZ2V0X21l?="),
            "looptake_get_me"
        );
        assert_eq!(decoded("looptake_get_me"), "looptake_get_me");
    }
}
