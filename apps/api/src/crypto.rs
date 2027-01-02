//! Cryptographic primitives for both authentication surfaces.
//!
//! - Passwords: Argon2id; parameters live in the PHC string.
//! - Bearer tokens and API keys: 256-bit random values stored as SHA-256 digests (no Argon2:
//!   there is no dictionary to slow down, and per-request Argon2 would be a `DoS`). Recovery codes
//!   are stored the same way, so they are long enough that no search finds one.
//! - TOTP: HMAC-SHA-1, 6 digits, 30 s, ±1 step. SHA-1 because some apps ignore `algorithm`.
//! - Secrets at rest: XChaCha20-Poly1305 with the purpose bound as associated data.
//!
//! Clock and entropy are always parameters, so everything here is testable.

use hmac::{Hmac, KeyInit, Mac};
use looptake_core::Entropy;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// What a cryptographic operation failed with.
///
/// One variant on purpose: callers must not reveal which part failed (no oracle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a cryptographic operation failed")]
pub struct CryptoError;

/// Constant-time byte comparison for secrets.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

/// SHA-256 of an opaque bearer artefact: the stored form of session tokens and API keys
/// (`bytea`, 32 bytes).
#[must_use]
pub fn digest(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

/// Lowercase hex for a digest stored or compared as text. Shared so all callers agree on case.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(out, "{byte:02x}");
            out
        })
}

// ─────────────────────────────── passwords ───────────────────────────────

/// The password length floor, mirrored by `apps/web/src/components/app/AuthForm.tsx`.
///
/// Length is the only rule; there are no character-class rules.
pub const MIN_PASSWORD_LEN: usize = 12;

/// The longest password that is hashed rather than refused.
///
/// Argon2 cost grows with input length, so this bounds CPU per unauthenticated request.
pub const MAX_PASSWORD_LEN: usize = 512;

/// Hash a password for storage.
///
/// # Errors
///
/// [`CryptoError`]. There is one caller-visible outcome: it worked, or the request is a 500.
pub fn hash_password(password: &str, entropy: &dyn Entropy) -> Result<String, CryptoError> {
    use argon2::password_hash::PasswordHasher as _;

    // Salt from the injected source, so seeded tests are reproducible.
    let mut salt_bytes = [0_u8; 16];
    entropy.fill(&mut salt_bytes);

    argon2::Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt_bytes)
        .map(|hash| hash.to_string())
        .map_err(|_| CryptoError)
}

/// Verify a password against a stored PHC string.
///
/// A malformed stored hash returns `false`, the same as a wrong password.
#[must_use]
pub fn verify_password(password: &str, phc: &str) -> bool {
    use argon2::password_hash::PasswordVerifier as _;

    argon2::Argon2::default()
        .verify_password(password.as_bytes(), phc)
        .is_ok()
}

// ─────────────────────────────── API keys ───────────────────────────────

/// The public prefix on a live key.
pub const LIVE_PREFIX: &str = looptake_db::api_keys::LIVE_PREFIX;
pub use looptake_db::api_keys::{KeyEnvironment, TEST_PREFIX};
/// Characters of public id after the prefix.
pub const PUBLIC_ID_LEN: usize = looptake_db::api_keys::PUBLIC_ID_LEN;
/// Bytes of entropy in the secret half.
pub const KEY_SECRET_BYTES: usize = 32;

/// A freshly minted API key: the string to show once, and what to store.
#[derive(Clone)]
pub struct MintedKey {
    /// The whole key, `lt_live_<public id><secret>` or `lt_test_…`. Shown exactly once.
    pub secret: String,
    /// The eight characters after the prefix. Safe to log, and what the dashboard lists.
    pub public_id: String,
    /// Which environment it was minted in. Carried so the caller stores the prefix that matches
    /// the string it just handed out, rather than a constant that might not.
    pub environment: KeyEnvironment,
    /// SHA-256 of `secret`.
    pub hash: Vec<u8>,
}

impl std::fmt::Debug for MintedKey {
    /// The point of the type is the field a derived `Debug` would print.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MintedKey")
            .field("public_id", &self.public_id)
            .finish_non_exhaustive()
    }
}

/// Mint a key in a named environment: prefix, public id, secret.
///
/// The public id is part of the key string, so a customer can identify a leaked key from the
/// string alone.
#[must_use]
pub fn mint_api_key(entropy: &dyn Entropy, environment: KeyEnvironment) -> MintedKey {
    // `token` is base64url (ASCII), so slicing cannot split a code point.
    let public_id: String = entropy
        .token(PUBLIC_ID_LEN)
        .chars()
        .take(PUBLIC_ID_LEN)
        .collect();
    let body = entropy.token(KEY_SECRET_BYTES);
    let secret = format!("{}{public_id}{body}", environment.prefix());
    let hash = digest(&secret);
    MintedKey {
        secret,
        public_id,
        environment,
        hash,
    }
}

// ─────────────────────────────── TOTP ───────────────────────────────

/// Digits in a code.
pub const TOTP_DIGITS: u32 = 6;
/// Seconds per step.
pub const TOTP_STEP_SECONDS: i64 = 30;
/// Steps either side of the current one that are accepted.
///
/// Each extra step widens the guessing surface; one step already gives 90 s of tolerance.
pub const TOTP_SKEW_STEPS: i64 = 1;
/// Bytes in a shared secret. 20 is the SHA-1 block-matched length every authenticator handles.
pub const TOTP_SECRET_BYTES: usize = 20;
/// Recovery codes issued at enrolment.
pub const RECOVERY_CODE_COUNT: usize = 10;
/// Characters in a recovery code, before the separator is inserted.
///
/// About 80 bits, because the stored form is a plain digest. Must be even: the code is shown as two
/// equal groups. `Harness::RECOVERY_CODES` and `TotpEnrol.tsx` must match.
const RECOVERY_CODE_LENGTH: usize = 16;

/// A base32 shared secret, as an authenticator app wants to be given it.
#[must_use]
pub fn mint_totp_secret(entropy: &dyn Entropy) -> String {
    let mut bytes = [0_u8; TOTP_SECRET_BYTES];
    entropy.fill(&mut bytes);
    base32_encode(&bytes)
}

/// The `otpauth://` URI an authenticator app scans.
///
/// The `otpauth://` URI an authenticator app scans.
///
/// The issuer appears in the label and as a parameter because apps differ in which one they read.
#[must_use]
pub fn otpauth_uri(issuer: &str, account: &str, secret: &str) -> String {
    let issuer_enc = percent_encode(issuer);
    let account_enc = percent_encode(account);
    format!(
        "otpauth://totp/{issuer_enc}:{account_enc}?secret={secret}&issuer={issuer_enc}&algorithm=SHA1&digits={TOTP_DIGITS}&period={TOTP_STEP_SECONDS}"
    )
}

/// Whether `code` is valid for `secret` at `now`, within ±[`TOTP_SKEW_STEPS`].
///
/// Takes the instant as a parameter so step boundaries are testable.
#[must_use]
pub fn verify_totp(secret_base32: &str, code: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != TOTP_DIGITS as usize {
        return false;
    }
    let Some(key) = base32_decode(secret_base32) else {
        return false;
    };

    let step = now.timestamp().div_euclid(TOTP_STEP_SECONDS);
    // No early exit: timing must not reveal which window matched.
    let mut matched = false;
    for offset in -TOTP_SKEW_STEPS..=TOTP_SKEW_STEPS {
        let expected = totp_at(&key, step + offset);
        matched |= constant_time_eq(expected.as_bytes(), digits.as_bytes());
    }
    matched
}

/// One HOTP value, formatted to [`TOTP_DIGITS`] with leading zeros.
fn totp_at(key: &[u8], counter: i64) -> String {
    type HmacSha1 = Hmac<sha1::Sha1>;

    // HMAC accepts any key length, so this is unreachable; return a non-matching value, not panic.
    let Ok(mut mac) = <HmacSha1 as KeyInit>::new_from_slice(key) else {
        return "x".repeat(TOTP_DIGITS as usize);
    };
    mac.update(&counter.to_be_bytes());
    let tag = mac.finalize().into_bytes();

    // RFC 4226 dynamic truncation. The low nibble of the last byte chooses the offset.
    let offset = usize::from(tag[tag.len() - 1] & 0x0f);
    let binary = (u32::from(tag[offset]) & 0x7f) << 24
        | (u32::from(tag[offset + 1])) << 16
        | (u32::from(tag[offset + 2])) << 8
        | (u32::from(tag[offset + 3]));
    let modulus = 10_u32.pow(TOTP_DIGITS);
    format!("{:0width$}", binary % modulus, width = TOTP_DIGITS as usize)
}

/// Ten single-use recovery codes, formatted in two groups of eight so they can be read aloud.
///
/// Draws until each code has its full length, because the alphanumeric filter on a base64url
/// token can drop characters.
#[must_use]
pub fn mint_recovery_codes(entropy: &dyn Entropy) -> Vec<String> {
    (0..RECOVERY_CODE_COUNT)
        .map(|_| {
            let mut raw = String::with_capacity(RECOVERY_CODE_LENGTH);
            while raw.len() < RECOVERY_CODE_LENGTH {
                raw.extend(
                    entropy
                        .token(8)
                        .chars()
                        .filter(char::is_ascii_alphanumeric)
                        // Lowercase here because redeem lowercases too.
                        .map(|value| value.to_ascii_lowercase())
                        .take(RECOVERY_CODE_LENGTH - raw.len()),
                );
            }
            let (left, right) = raw.split_at(RECOVERY_CODE_LENGTH / 2);
            format!("{left}-{right}")
        })
        .collect()
}

// ─────────────────────────────── secrets at rest ───────────────────────────────

/// Sealing for TOTP shared secrets and webhook signing secrets.
///
/// Re-exported from `crates/providers` so the API and `apps/worker` share one framing.
/// `ViceVox` keys use [`looptake_providers::TokenVault`] instead, which binds the workspace and
/// remote account into the associated data.
pub use looptake_providers::{SealPurpose, Sealer};

// ─────────────────────────────── base32 ───────────────────────────────

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 base32, unpadded and upper case.
#[must_use]
pub fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    for chunk in bytes.chunks(5) {
        let mut buffer = [0_u8; 5];
        buffer[..chunk.len()].copy_from_slice(chunk);
        let value = u64::from_be_bytes([
            0, 0, 0, buffer[0], buffer[1], buffer[2], buffer[3], buffer[4],
        ]);
        // 5 bytes are 40 bits, which is 8 characters; a short chunk contributes fewer.
        let characters = (chunk.len() * 8).div_ceil(5);
        for index in 0..characters {
            let shift = 35 - index * 5;
            let symbol = ((value >> shift) & 0x1f) as usize;
            out.push(char::from(BASE32_ALPHABET[symbol]));
        }
    }
    out
}

/// The inverse. `None` on any character outside the alphabet, including padding.
#[must_use]
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut bits = 0_u32;
    let mut accumulator = 0_u64;
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    for character in text.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let upper = character.to_ascii_uppercase();
        let value = BASE32_ALPHABET
            .iter()
            .position(|c| char::from(*c) == upper)?;
        accumulator = (accumulator << 5) | value as u64;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((accumulator >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// Percent-encode the few characters that break an `otpauth:` label.
fn percent_encode(value: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            // Writing into a `String` cannot fail; the result is discarded rather than unwrapped.
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use looptake_core::SeededEntropy;

    use super::*;

    fn entropy() -> SeededEntropy {
        SeededEntropy::for_tests(0xB0_1A)
    }

    #[test]
    fn a_password_round_trips_and_a_wrong_one_does_not() {
        let hash = hash_password("correct horse battery staple", &entropy()).expect("hashed");
        assert!(verify_password("correct horse battery staple", &hash));
        assert!(!verify_password("correct horse battery stapl", &hash));
        // A stored value that is not a PHC string is a wrong password, not a crash.
        assert!(!verify_password("anything", "not-a-phc-string"));
    }

    #[test]
    fn two_hashes_of_one_password_differ() {
        // The salt must advance, or a dump shows which accounts share a password.
        let source = entropy();
        let first = hash_password("correct horse battery staple", &source).expect("hashed");
        let second = hash_password("correct horse battery staple", &source).expect("hashed");
        assert_ne!(first, second);
    }

    #[test]
    fn a_minted_key_carries_its_prefix_and_public_id() {
        let key = mint_api_key(&entropy(), KeyEnvironment::Live);
        assert!(key.secret.starts_with(LIVE_PREFIX));
        assert_eq!(key.public_id.len(), PUBLIC_ID_LEN);
        assert!(key.secret[LIVE_PREFIX.len()..].starts_with(&key.public_id));
        assert_eq!(key.hash, digest(&key.secret));
        assert_eq!(key.hash.len(), 32);
        // The `Debug` impl exists to keep the secret out of a log line.
        assert!(!format!("{key:?}").contains(&key.secret));
    }

    #[test]
    fn a_test_key_is_minted_under_the_published_prefix() {
        // A key beginning `lt_test_` must be mintable.
        let key = mint_api_key(&entropy(), KeyEnvironment::Test);
        assert!(key.secret.starts_with(TEST_PREFIX), "{}", key.public_id);
        assert_eq!(key.environment, KeyEnvironment::Test);
        assert!(!key.secret.starts_with(LIVE_PREFIX));
        // Same shape otherwise: the environment changes what the key may do, not how it is built.
        assert_eq!(key.public_id.len(), PUBLIC_ID_LEN);
        assert_eq!(key.hash, digest(&key.secret));
    }

    #[test]
    fn an_unrecognised_prefix_is_treated_as_live() {
        // Unclassifiable keys must not get the test sandbox's exemption from platform calls.
        assert_eq!(
            KeyEnvironment::from_prefix("ob_staging_"),
            KeyEnvironment::Live
        );
        assert_eq!(
            KeyEnvironment::from_prefix(TEST_PREFIX),
            KeyEnvironment::Test
        );
        assert_eq!(KeyEnvironment::parse("sandbox"), None);
    }

    #[test]
    fn base32_round_trips_the_rfc_vectors() {
        // RFC 4648 §10, minus the padding this encoder does not emit.
        assert_eq!(base32_encode(b""), "");
        assert_eq!(base32_encode(b"f"), "MY");
        assert_eq!(base32_encode(b"fo"), "MZXQ");
        assert_eq!(base32_encode(b"foo"), "MZXW6");
        assert_eq!(base32_encode(b"foob"), "MZXW6YQ");
        assert_eq!(base32_encode(b"fooba"), "MZXW6YTB");
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        for original in [
            b"".as_slice(),
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
        ] {
            assert_eq!(
                base32_decode(&base32_encode(original)).expect("decodes"),
                original
            );
        }
        assert!(base32_decode("nope!").is_none());
    }

    #[test]
    fn the_rfc_6238_sha1_vectors_verify() {
        // The published vectors for the ASCII secret "12345678901234567890".
        let secret = base32_encode(b"12345678901234567890");
        let key = base32_decode(&secret).expect("decodes");
        for (unix, expected) in [
            (59_i64, "287082"),
            (1_111_111_109, "081804"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
        ] {
            assert_eq!(
                totp_at(&key, unix.div_euclid(TOTP_STEP_SECONDS)),
                expected,
                "vector at {unix}"
            );
        }
    }

    #[test]
    fn a_code_verifies_one_step_either_side_and_no_further() {
        let secret = base32_encode(b"12345678901234567890");
        let key = base32_decode(&secret).expect("decodes");
        let now = chrono::Utc
            .timestamp_opt(1_234_567_890, 0)
            .single()
            .expect("instant");
        let step = now.timestamp().div_euclid(TOTP_STEP_SECONDS);

        assert!(verify_totp(&secret, &totp_at(&key, step), now));
        assert!(verify_totp(&secret, &totp_at(&key, step - 1), now));
        assert!(verify_totp(&secret, &totp_at(&key, step + 1), now));
        // Two steps out is outside the tolerance.
        assert!(!verify_totp(&secret, &totp_at(&key, step + 2), now));
        assert!(!verify_totp(&secret, &totp_at(&key, step - 2), now));
        // Shape first: anything that is not six digits cannot be a code.
        assert!(!verify_totp(&secret, "12345", now));
        assert!(!verify_totp(&secret, "1234567", now));
    }

    #[test]
    fn the_otpauth_uri_names_the_issuer_twice() {
        let uri = otpauth_uri("Looptake", "person@example.com", "ABCDEFGH");
        assert!(uri.starts_with("otpauth://totp/Looptake:person%40example.com?"));
        assert!(uri.contains("issuer=Looptake"));
        assert!(uri.contains("algorithm=SHA1"));
        assert!(uri.contains("digits=6"));
        assert!(uri.contains("period=30"));
    }

    #[test]
    fn recovery_codes_are_unique_and_readable() {
        let codes = mint_recovery_codes(&entropy());
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        let unique: std::collections::BTreeSet<&String> = codes.iter().collect();
        assert_eq!(unique.len(), RECOVERY_CODE_COUNT);
    }

    #[test]
    fn every_recovery_code_is_two_groups_of_eight() {
        // Assert the shape, not just the separator (which `format!` always writes).
        // 50 draws to catch low-rate length defects; the count is asserted so a loop that does
        // not run fails.
        let source = entropy();
        let mut seen = 0_usize;
        for _ in 0..50 {
            for code in mint_recovery_codes(&source) {
                seen += 1;
                let (left, right) = code.split_once('-').unwrap_or((&code, ""));
                assert_eq!(left.len(), 8, "left group of `{code}`");
                assert_eq!(right.len(), 8, "right group of `{code}`");
                assert!(
                    left.chars()
                        .chain(right.chars())
                        .all(|value| value.is_ascii_lowercase() || value.is_ascii_digit()),
                    "`{code}` is typed by a person off a screenshot"
                );
            }
        }
        assert_eq!(seen, 50 * RECOVERY_CODE_COUNT);
    }
}
