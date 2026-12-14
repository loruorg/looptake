//! The external reviewer's token: a single-purpose, expiring link that lets someone without an
//! account approve or reject one batch of posts.
//!
//! Format: `<batch uuid>.<expiry unix seconds>.<hex hmac-sha-256>`, signed with the webhook MAC
//! ([`looptake_providers::mac_hex`]) over `"<exp>.<batch>"`, so the expiry cannot be edited.
//! The token only names a batch; the batch row supplies tenant, workspace and secret. Refusals:
//! the MAC (constant time, per-batch secret), the signed expiry, and the row checks in SQL.

use looptake_core::{Clock, Entropy};
use uuid::Uuid;

/// How many bytes of entropy a batch's signing secret carries.
///
/// The secret never leaves the server; the customer gets a token derived from it.
pub const SECRET_BYTES: usize = 32;

/// The longest a review link may live, in days.
///
/// There is deliberately no "never expires": a URL that grants approve/reject forever is a
/// credential nobody remembers issuing.
pub const MAX_LIFETIME_DAYS: i64 = 30;

/// The default when a caller does not name one, in days.
pub const DEFAULT_LIFETIME_DAYS: i64 = 7;

/// A token that parsed. Nothing here is trusted until [`verify`] has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The batch it claims to be for.
    pub batch_id: Uuid,
    /// The expiry it claims, in unix seconds. Inside the signed message, so editing it invalidates
    /// the MAC.
    pub expires_at_s: i64,
    /// The hex MAC as presented.
    mac: String,
}

/// Why a token was refused.
///
/// Every variant renders as the same 404, so "expired" and "not signed by us" are
/// indistinguishable from outside. The variants are for logs and tests only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// Not three dot-separated parts, or a part that will not parse.
    #[error("the review token is malformed")]
    Malformed,
    /// The MAC does not match.
    #[error("the review token is not signed by this deployment")]
    BadSignature,
    /// The expiry inside the signed message has passed.
    #[error("the review token has expired")]
    Expired,
}

/// Mint the token for a batch. `expires_at_s` is inside the MAC, not merely appended.
#[must_use]
pub fn mint(batch_id: Uuid, expires_at_s: i64, secret: &str) -> String {
    format!(
        "{batch_id}.{expires_at_s}.{}",
        looptake_providers::mac_hex(secret, expires_at_s, &batch_id.to_string())
    )
}

/// Draw a batch's signing secret through [`Entropy`], so a test can assert the exact token.
#[must_use]
pub fn mint_secret(entropy: &dyn Entropy) -> String {
    entropy.token(SECRET_BYTES)
}

/// Split a presented token without trusting any of it.
///
/// # Errors
///
/// [`TokenError::Malformed`].
pub fn parse(raw: &str) -> Result<Parsed, TokenError> {
    let mut parts = raw.trim().split('.');
    let (Some(id), Some(expiry), Some(mac), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(TokenError::Malformed);
    };
    // A UUID contains no `.`, so the split cannot cut the batch id.
    let batch_id = id.parse::<Uuid>().map_err(|_| TokenError::Malformed)?;
    let expires_at_s = expiry.parse::<i64>().map_err(|_| TokenError::Malformed)?;
    if mac.is_empty() {
        return Err(TokenError::Malformed);
    }
    Ok(Parsed {
        batch_id,
        expires_at_s,
        mac: mac.to_owned(),
    })
}

/// Check a parsed token against the batch's own secret and the clock.
///
/// The signature is checked before the expiry, so the expiry read is always a signed value.
///
/// # Errors
///
/// [`TokenError::BadSignature`] or [`TokenError::Expired`].
pub fn verify(parsed: &Parsed, secret: &str, clock: &dyn Clock) -> Result<(), TokenError> {
    let expected =
        looptake_providers::mac_hex(secret, parsed.expires_at_s, &parsed.batch_id.to_string());
    // Constant time: `==` returns at the first differing byte, which leaks the MAC by timing.
    if !crate::crypto::constant_time_eq(expected.as_bytes(), parsed.mac.as_bytes()) {
        return Err(TokenError::BadSignature);
    }
    if parsed.expires_at_s <= clock.now().timestamp() {
        return Err(TokenError::Expired);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};
    use looptake_core::{FixedClock, SeededEntropy};

    fn clock(at: i64) -> FixedClock {
        FixedClock::new(DateTime::<Utc>::from_timestamp(at, 0).expect("an instant"))
    }

    fn batch() -> Uuid {
        Uuid::from_u128(0x0192_f5a7_c114_4d2e_9b3a_5f60_1122_3344)
    }

    #[test]
    fn a_minted_token_verifies_and_round_trips() {
        let token = mint(batch(), 2_000, "s3cret");
        let parsed = parse(&token).expect("parses");
        assert_eq!(parsed.batch_id, batch());
        assert_eq!(parsed.expires_at_s, 2_000);
        assert_eq!(verify(&parsed, "s3cret", &clock(1_000)), Ok(()));
    }

    #[test]
    fn the_expiry_cannot_be_extended_by_editing_the_url() {
        // The expiry is inside the MAC, so editing it fails verification.
        let token = mint(batch(), 2_000, "s3cret");
        let tampered = token.replace(".2000.", ".9999999999.");
        assert_ne!(tampered, token, "the edit has to actually change the token");

        let parsed = parse(&tampered).expect("still parses");
        assert_eq!(parsed.expires_at_s, 9_999_999_999);
        assert_eq!(
            verify(&parsed, "s3cret", &clock(1_000)),
            Err(TokenError::BadSignature)
        );
    }

    #[test]
    fn a_token_for_one_batch_does_not_verify_for_another() {
        // The id is inside the MAC too, so swapping it fails the same way.
        let token = mint(batch(), 2_000, "s3cret");
        let other = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        let swapped = token.replace(&batch().to_string(), &other.to_string());
        let parsed = parse(&swapped).expect("parses");
        assert_eq!(
            verify(&parsed, "s3cret", &clock(1_000)),
            Err(TokenError::BadSignature)
        );
    }

    #[test]
    fn another_batchs_secret_does_not_open_this_one() {
        // Per-batch secrets: one leaked link exposes one batch only.
        let parsed = parse(&mint(batch(), 2_000, "secret-a")).expect("parses");
        assert_eq!(
            verify(&parsed, "secret-b", &clock(1_000)),
            Err(TokenError::BadSignature)
        );
    }

    #[test]
    fn expiry_is_checked_after_the_signature_and_at_the_boundary() {
        let parsed = parse(&mint(batch(), 2_000, "s3cret")).expect("parses");
        assert_eq!(verify(&parsed, "s3cret", &clock(1_999)), Ok(()));
        // `<=`, not `<`: the link is gone at its expiry instant.
        assert_eq!(
            verify(&parsed, "s3cret", &clock(2_000)),
            Err(TokenError::Expired)
        );
        // An expired token with a bad MAC reports the signature, because that check runs first.
        let mut forged = parsed.clone();
        forged.mac = "00".repeat(32);
        assert_eq!(
            verify(&forged, "s3cret", &clock(9_000)),
            Err(TokenError::BadSignature)
        );
    }

    #[test]
    fn malformed_tokens_are_refused_before_anything_is_looked_up() {
        for raw in [
            "",
            "not-a-token",
            "a.b",
            "a.b.c.d",
            "not-a-uuid.2000.deadbeef",
            "0192f5a7-c114-4d2e-9b3a-5f6011223344.not-a-number.deadbeef",
            "0192f5a7-c114-4d2e-9b3a-5f6011223344.2000.",
        ] {
            assert_eq!(parse(raw), Err(TokenError::Malformed), "{raw:?}");
        }
    }

    #[test]
    fn the_secret_comes_from_injected_entropy() {
        // No ambient randomness: two sealers seeded the same way mint the same secret.
        let a = SeededEntropy::for_tests(7);
        let b = SeededEntropy::for_tests(7);
        assert_eq!(mint_secret(&a), mint_secret(&b));
        assert!(!mint_secret(&SeededEntropy::for_tests(7)).is_empty());
    }

    #[test]
    fn a_lifetime_ceiling_exists_and_is_shorter_than_a_session() {
        // A link given to an outsider must not outlive an insider's session.
        const { assert!(MAX_LIFETIME_DAYS <= crate::state::SESSION_DAYS) };
        const { assert!(DEFAULT_LIFETIME_DAYS < MAX_LIFETIME_DAYS) };
    }

    /// Every token URL this API hands a customer must have a page and a rewrite behind it.
    ///
    /// Minted URLs appear on no page, so a link checker cannot see them. The prefixes are found by
    /// scanning `apps/api/src` for `format!("{}/…/{token}", …)`, and an empty scan fails.
    /// `/go/{slug}` is not matched: this binary serves it, so no static page is needed.
    #[test]
    fn every_token_url_this_api_mints_has_a_page_and_a_rewrite_behind_it() {
        let api_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("apps/web");

        let mut prefixes = std::collections::BTreeSet::new();
        for source in rust_sources(&api_src) {
            let text = std::fs::read_to_string(&source).expect("a readable source file");
            for line in text.lines() {
                // Comments are skipped, so doc text that describes the pattern does not match.
                if line.trim_start().starts_with("//") {
                    continue;
                }
                if !line.contains("public_url") {
                    continue;
                }
                // The segment between the origin placeholder and the token placeholder.
                let Some(rest) = line.split_once("format!(\"{}/").map(|(_, rest)| rest) else {
                    continue;
                };
                let Some((segment, _)) = rest.split_once("/{token}\"") else {
                    continue;
                };
                assert!(
                    !segment.is_empty() && !segment.contains('/') && !segment.contains('{'),
                    "unexpected minted path segment {segment:?} in {}",
                    source.display()
                );
                prefixes.insert(segment.to_owned());
            }
        }

        // The vacuity guard first: everything below is worthless without it.
        assert!(
            !prefixes.is_empty(),
            "no minted token URL was found in apps/api/src; the format changed and this test \
             stopped checking anything"
        );

        let redirects = std::fs::read_to_string(web.join("public/_redirects"))
            .expect("apps/web/public/_redirects must be readable");

        for prefix in &prefixes {
            // Either Astro layout counts (`pages/x.astro` or `pages/x/index.astro`), because
            // `build.format: 'file'` writes `<prefix>.html` for both.
            let candidates = [
                web.join(format!("src/pages/{prefix}/index.astro")),
                web.join(format!("src/pages/{prefix}.astro")),
            ];
            assert!(
                candidates.iter().any(|path| path.exists()),
                "the API mints {{public_url}}/{prefix}/{{token}} and there is no page at {} or \
                 at {}: every one of those links resolves to dist/404.html",
                candidates[0].display(),
                candidates[1].display()
            );

            // `from to status`. The target has no `.html`: the asset host would 307 it. A 301
            // drops the token.
            let wanted = format!("/{prefix}/* /{prefix} 200");
            let found = redirects.lines().any(|line| {
                let rule = line.split_whitespace().collect::<Vec<_>>().join(" ");
                rule == wanted
            });
            assert!(
                found,
                "apps/web/public/_redirects has no `{wanted}` rule, so a browser asking for \
                 /{prefix}/<token> is served dist/404.html rather than the page"
            );
        }
    }

    /// Every `.rs` under a directory, recursively, because a link can be minted from any handler.
    fn rust_sources(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let entries = std::fs::read_dir(dir).expect("a readable source directory");
        for entry in entries {
            let path = entry.expect("a readable dir entry").path();
            if path.is_dir() {
                out.extend(rust_sources(&path));
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
        out
    }
}
