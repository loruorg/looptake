//! Canonical JSON, and the fingerprint that decides whether two requests are the same request.
//!
//! `Idempotency-Key`: same key and same body replays; a *different* body is `409`. Raw bytes or
//! `serde_json` output (built with `preserve_order`) would make reordered keys look different, so
//! the fingerprint uses a canonical form: keys sorted by UTF-8 bytes, no whitespace, arrays kept.
//! The same form backs [`crate::deck::Deck::content_hash`].

use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// A stable hash of a request body, used to detect "same key, different body".
///
/// Lowercase hex of SHA-256 over the canonical encoding. Cryptographic because a collision would
/// replay one customer's stored response for another's request.
#[must_use]
pub fn fingerprint(body: &Value) -> String {
    sha256_hex(canonical_json(body).as_bytes())
}

/// A deterministic JSON encoding: object keys sorted, no insignificant whitespace.
///
/// Arrays keep their order (it is data). Floats use `serde_json`'s shortest round-trip form, so
/// equal values print identically.
#[must_use]
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

/// Lowercase hex of SHA-256.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // No `format!` per byte: this runs over every deck in the render cache.
        out.push(HEX_DIGITS[usize::from(byte >> 4)]);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)]);
    }
    out
}

const HEX_DIGITS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            // Byte order (`str`'s `Ord`), not locale collation, so every machine agrees forever.
            keys.sort_unstable();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                if let Some(child) = map.get(*key) {
                    write_canonical(child, out);
                } else {
                    // Unreachable: the key came from this map. `null` keeps the output valid JSON.
                    out.push_str("null");
                }
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::String(s) => write_json_string(s, out),
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        // Integers print exactly; floats print as the shortest round-tripping string.
        Value::Number(n) => out.push_str(&n.to_string()),
    }
}

/// Write a JSON string literal.
///
/// Escapes only quote, backslash and C0 controls; non-ASCII stays UTF-8. Hand-written so the
/// output is stable and infallible.
fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if c < '\u{20}' => {
                out.push_str("\\u");
                let code = c as u32;
                for shift in [12_u32, 8, 4, 0] {
                    let nibble = (code >> shift) & 0x0f;
                    out.push(HEX_DIGITS[nibble as usize]);
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Build an object by inserting keys in the given order.
    ///
    /// `serde_json` uses `preserve_order` here, so this yields distinct in-memory orderings.
    fn object_in_order(pairs: &[(&str, Value)]) -> Value {
        let mut map = serde_json::Map::new();
        for (key, value) in pairs {
            map.insert((*key).to_owned(), value.clone());
        }
        Value::Object(map)
    }

    #[test]
    fn key_order_does_not_change_the_fingerprint() {
        // A retry whose JSON library reorders keys must not be rejected as a different body.
        let forwards = object_in_order(&[
            ("caption", json!("hello")),
            ("format", json!("walloftext")),
            (
                "selectedAccounts",
                json!({"tiktok": ["a"], "youtube": ["b"]}),
            ),
        ]);
        let backwards = object_in_order(&[
            (
                "selectedAccounts",
                json!({"youtube": ["b"], "tiktok": ["a"]}),
            ),
            ("format", json!("walloftext")),
            ("caption", json!("hello")),
        ]);

        assert_ne!(
            forwards.to_string(),
            backwards.to_string(),
            "preconditions: preserve_order must actually be keeping insertion order"
        );
        assert_eq!(canonical_json(&forwards), canonical_json(&backwards));
        assert_eq!(fingerprint(&forwards), fingerprint(&backwards));
    }

    #[test]
    fn array_order_does_change_the_fingerprint() {
        // Arrays are data; sorting them would make a different request replay a stored response.
        let a = json!({"accounts": ["a", "b"]});
        let b = json!({"accounts": ["b", "a"]});
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn a_different_value_is_a_different_fingerprint() {
        assert_ne!(
            fingerprint(&json!({"count": 1})),
            fingerprint(&json!({"count": 2}))
        );
        assert_ne!(
            fingerprint(&json!({"count": 1})),
            fingerprint(&json!({"count": "1"}))
        );
        assert_ne!(fingerprint(&json!({"a": null})), fingerprint(&json!({})));
    }

    #[test]
    fn whitespace_and_re_encoding_do_not_matter() {
        // Two byte-different payloads that mean the same thing must fingerprint the same.
        let compact: Value = serde_json::from_str(r#"{"a":1,"b":[2,3]}"#).expect("parse");
        let spaced: Value =
            serde_json::from_str("{\n  \"b\" : [ 2 , 3 ],\n  \"a\" : 1\n}").expect("parse");
        assert_eq!(fingerprint(&compact), fingerprint(&spaced));
    }

    #[test]
    fn nested_objects_are_sorted_too() {
        // Nested objects must be sorted too, not just the top level.
        let a = object_in_order(&[(
            "outer",
            object_in_order(&[("z", json!(1)), ("a", json!(2))]),
        )]);
        let b = object_in_order(&[(
            "outer",
            object_in_order(&[("a", json!(2)), ("z", json!(1))]),
        )]);
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"{"outer":{"a":2,"z":1}}"#);
    }

    #[test]
    fn objects_inside_arrays_are_sorted_too() {
        let a = json!([object_in_order(&[("b", json!(1)), ("a", json!(2))])]);
        let b = json!([object_in_order(&[("a", json!(2)), ("b", json!(1))])]);
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"[{"a":2,"b":1}]"#);
    }

    #[test]
    fn the_canonical_form_is_valid_json_that_re_parses_to_the_same_value() {
        // The stored form must stay parseable for debugging a `409`.
        let value = json!({
            "quote": "she said \"go\"",
            "path": "a\\b",
            "control": "line\nbreak\ttab",
            "unicode": "caf\u{e9} \u{1f600}",
            "nested": {"z": [1, 2.5, true, null]},
        });
        let canonical = canonical_json(&value);
        let reparsed: Value = serde_json::from_str(&canonical).expect("canonical form must parse");
        assert_eq!(canonical_json(&reparsed), canonical);
    }

    #[test]
    fn control_characters_are_escaped() {
        // A raw control byte inside a JSON string is not legal JSON.
        let value = json!({"k": "\u{1}\u{8}\u{c}\u{1f}"});
        let canonical = canonical_json(&value);
        assert_eq!(canonical, "{\"k\":\"\\u0001\\b\\f\\u001f\"}");
        let reparsed: Value = serde_json::from_str(&canonical).expect("must re-parse");
        assert_eq!(reparsed, value);
    }

    #[test]
    fn floats_print_identically_for_equal_values() {
        // Equal `f64` values must never produce two hashes.
        let from_literal = json!({"x": 0.1_f64 + 0.2_f64});
        let from_parse: Value =
            serde_json::from_str(&serde_json::to_string(&from_literal).expect("encode"))
                .expect("parse");
        assert_eq!(fingerprint(&from_literal), fingerprint(&from_parse));
    }

    #[test]
    fn the_fingerprint_is_lowercase_hex_of_the_right_length() {
        let hash = fingerprint(&json!({}));
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{hash}");
        assert_eq!(
            hash,
            hash.to_lowercase(),
            "hex must be lowercase wherever it is stored"
        );
        // Pinned: SHA-256 of `{}`. If this changes, every stored idempotency record stops matching.
        assert_eq!(
            hash,
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn sha256_hex_matches_the_known_vector() {
        // Guards the hand-rolled hex encoder (a nibble swap looks plausible but never matches).
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
