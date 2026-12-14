//! Encryption at rest for `ViceVox` secrets: API keys, OAuth tokens, the OAuth client secret and
//! a pending authorization. The only place one is decrypted.
//!
//! `crates/db` stores a [`SealedToken`] it cannot read; `apps/api` and `apps/worker` seal and open
//! it through [`super::vicevox::Connector`]. The key is HKDF-derived from the master secret (one
//! secret, domain-separated). `XChaCha20Poly1305` because nonces are random and a 96-bit nonce
//! repeat leaks both plaintexts. [`TokenAad`] binds each ciphertext to its owner and use, so a value
//! moved to another team or column fails.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use looptake_core::Entropy;
use sha2::Sha256;
use zeroize::Zeroizing;

pub use looptake_core::SealedToken;

use crate::error::{ProviderError, ProviderResult};
use crate::secret::ApiKey;

/// The envelope version, and the first thing in every sealed string.
///
/// An opener that does not recognise the prefix refuses instead of decrypting arbitrary bytes.
pub const TOKEN_ENVELOPE_VERSION: &str = "ob1";

/// The HKDF salt. Public and fixed; a salt need not be secret.
const HKDF_SALT: &[u8] = b"looptake.social-token.salt.v1";

/// The HKDF `info` string: the domain separator.
///
/// Keeps this key independent of other keys from the same master secret. Changing it
/// invalidates every stored token.
const HKDF_INFO: &[u8] = b"looptake.social-token.xchacha20poly1305.v1";

/// Shortest master secret we accept, in bytes.
///
/// HKDF would expand a short secret into a key with only that much entropy; refuse it here.
const MIN_MASTER_SECRET_BYTES: usize = 32;

/// What a ciphertext is bound to: an owner and a use, such as a team's refresh token.
///
/// Rebuilt by the caller from the row it uses, never stored with the ciphertext: a stored binding
/// would be attacker-controlled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenAad<'a> {
    /// The binding.
    pub binding: &'a str,
}

impl<'a> TokenAad<'a> {
    /// Bind a secret to `binding`.
    #[must_use]
    pub const fn new(binding: &'a str) -> Self {
        Self { binding }
    }

    /// The exact bytes fed to the AEAD.
    fn bytes(&self) -> Vec<u8> {
        format!("looptake.social-token.v2\u{1f}{}", self.binding).into_bytes()
    }
}

/// The key that seals and opens `ViceVox` API keys.
///
/// Cloneable and cheap to hold in application state. The cipher owns the derived key; the master
/// secret is zeroized inside [`TokenVault::from_master_secret`] and never stored.
#[derive(Clone)]
pub struct TokenVault {
    cipher: XChaCha20Poly1305,
}

impl fmt::Debug for TokenVault {
    /// No fields, so a key can never reach a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenVault(<key>)")
    }
}

impl TokenVault {
    /// Derive the token key from the deployment's master secret.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the secret is too short to be one.
    pub fn from_master_secret(master_secret: &[u8]) -> ProviderResult<Self> {
        if master_secret.len() < MIN_MASTER_SECRET_BYTES {
            return Err(ProviderError::Config(
                "the master secret must be at least 32 bytes to key ViceVox keys",
            ));
        }

        let mut key = Zeroizing::new([0_u8; 32]);
        Hkdf::<Sha256>::new(Some(HKDF_SALT), master_secret)
            .expand(HKDF_INFO, key.as_mut_slice())
            .map_err(|_| ProviderError::Config("token key derivation failed"))?;

        Ok(Self {
            cipher: XChaCha20Poly1305::new(<&Key>::from(&*key)),
        })
    }

    /// Encrypt a key for storage.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the plaintext is empty or the AEAD refuses.
    pub fn seal(
        &self,
        plaintext: &str,
        aad: &TokenAad<'_>,
        entropy: &dyn Entropy,
    ) -> ProviderResult<SealedToken> {
        if plaintext.is_empty() {
            // An empty ciphertext is indistinguishable from "no token stored" once it round-trips,
            // and the account then reports connected with nothing behind it.
            return Err(ProviderError::Config("refusing to seal an empty token"));
        }

        let mut nonce = [0_u8; 24];
        entropy.fill(&mut nonce);

        let ciphertext = self
            .cipher
            .encrypt(
                <&XNonce>::from(&nonce),
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: &aad.bytes(),
                },
            )
            .map_err(|_| ProviderError::Config("sealing a ViceVox key failed"))?;

        let mut framed = Vec::with_capacity(nonce.len() + ciphertext.len());
        framed.extend_from_slice(&nonce);
        framed.extend_from_slice(&ciphertext);
        Ok(SealedToken::from_stored(format!(
            "{TOKEN_ENVELOPE_VERSION}.{}",
            URL_SAFE_NO_PAD.encode(&framed)
        )))
    }

    /// Decrypt a stored key.
    ///
    /// Returns an [`ApiKey`], not a `String`, so the plaintext cannot leak through `Debug`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] for every failure, with one message, so the AAD check cannot be
    /// used as an oracle for account ids.
    pub fn open(&self, sealed: &SealedToken, aad: &TokenAad<'_>) -> ProviderResult<ApiKey> {
        let framed = decode_envelope(sealed)?;
        let (nonce, ciphertext) = framed.split_at(24);

        let plaintext = self
            .cipher
            .decrypt(
                <&XNonce>::try_from(nonce).map_err(|_| {
                    ProviderError::Config("a stored ViceVox key could not be decrypted")
                })?,
                Payload {
                    msg: ciphertext,
                    aad: &aad.bytes(),
                },
            )
            .map_err(|_| ProviderError::Config("a stored ViceVox key could not be decrypted"))?;
        let plaintext = Zeroizing::new(plaintext);

        let text = std::str::from_utf8(&plaintext)
            .map_err(|_| ProviderError::Config("a stored ViceVox key was not valid UTF-8"))?;
        ApiKey::new(text)
    }
}

/// Unwrap the `ob1.<base64url>` framing.
///
/// The length check stops `split_at(24)` from panicking on attacker-controlled input.
fn decode_envelope(sealed: &SealedToken) -> ProviderResult<Vec<u8>> {
    let Some(body) = sealed
        .as_str()
        .strip_prefix(TOKEN_ENVELOPE_VERSION)
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return Err(ProviderError::Config(
            "a stored ViceVox key has an unknown envelope",
        ));
    };
    let framed = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| ProviderError::Config("a stored ViceVox key is not valid base64url"))?;
    // 24-byte nonce plus a 16-byte Poly1305 tag is the floor for any well-formed envelope.
    if framed.len() < 24 + 16 {
        return Err(ProviderError::Config(
            "a stored ViceVox key is too short to be one",
        ));
    }
    Ok(framed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::SeededEntropy;

    const MASTER: &[u8] = b"an-looptake-master-secret-32-bytes-long-at-least";

    fn vault() -> TokenVault {
        TokenVault::from_master_secret(MASTER).expect("valid secret")
    }

    fn aad() -> TokenAad<'static> {
        TokenAad::new("ws_1/acc_91b2")
    }

    #[test]
    fn a_token_round_trips() {
        let vault = vault();
        let entropy = SeededEntropy::for_tests(1);
        let sealed = vault
            .seal("act.example.token", &aad(), &entropy)
            .expect("seals");
        assert_eq!(
            vault.open(&sealed, &aad()).expect("opens").expose(),
            "act.example.token"
        );
    }

    #[test]
    fn the_sealed_form_contains_no_trace_of_the_plaintext() {
        let vault = vault();
        let entropy = SeededEntropy::for_tests(2);
        let sealed = vault
            .seal("act.recognisable-secret", &aad(), &entropy)
            .expect("seals");
        assert!(!sealed.as_str().contains("recognisable"), "{sealed}");
        assert!(sealed.as_str().starts_with("ob1."), "{sealed}");
    }

    #[test]
    fn sealing_the_same_token_twice_produces_different_ciphertext() {
        // A deterministic ciphertext leaks equality: an observer with read access to the column
        // could see two workspaces sharing a key.
        let vault = vault();
        let entropy = SeededEntropy::for_tests(3);
        let first = vault.seal("act.same", &aad(), &entropy).expect("seals");
        let second = vault.seal("act.same", &aad(), &entropy).expect("seals");
        assert_ne!(first, second);
        assert_eq!(
            vault.open(&first, &aad()).expect("opens").expose(),
            "act.same"
        );
        assert_eq!(
            vault.open(&second, &aad()).expect("opens").expose(),
            "act.same"
        );
    }

    #[test]
    fn nonces_do_not_repeat_across_many_seals() {
        // A nonce repeat under ChaCha20 reuses the key stream; the extended nonce must not repeat.
        let vault = vault();
        let entropy = SeededEntropy::for_tests(4);
        let nonces: std::collections::BTreeSet<Vec<u8>> = (0..512)
            .map(|index| {
                let sealed = vault
                    .seal(&format!("act.{index}"), &aad(), &entropy)
                    .expect("seals");
                decode_envelope(&sealed).expect("decodes")[..24].to_vec()
            })
            .collect();
        assert_eq!(nonces.len(), 512);
    }

    #[test]
    fn a_ciphertext_moved_to_another_account_does_not_open() {
        // A ciphertext moved to another account must not decrypt.
        let vault = vault();
        let entropy = SeededEntropy::for_tests(5);
        let sealed = vault.seal("act.victim", &aad(), &entropy).expect("seals");

        let attacker = TokenAad::new("ws_1/acc_attacker");
        assert!(
            vault.open(&sealed, &attacker).is_err(),
            "a moved row must not decrypt"
        );
    }

    #[test]
    fn a_tampered_ciphertext_is_refused_rather_than_returning_garbage() {
        let vault = vault();
        let entropy = SeededEntropy::for_tests(8);
        let sealed = vault.seal("act.value", &aad(), &entropy).expect("seals");

        let mut framed = decode_envelope(&sealed).expect("decodes");
        let last = framed.len() - 1;
        framed[last] ^= 0x01;
        let tampered = SealedToken::from_stored(format!(
            "{TOKEN_ENVELOPE_VERSION}.{}",
            URL_SAFE_NO_PAD.encode(&framed)
        ));
        assert!(vault.open(&tampered, &aad()).is_err());
    }

    #[test]
    fn a_token_sealed_under_a_different_master_secret_does_not_open() {
        let entropy = SeededEntropy::for_tests(9);
        let sealed = vault().seal("act.value", &aad(), &entropy).expect("seals");
        let other = TokenVault::from_master_secret(b"a-completely-different-master-secret-value")
            .expect("valid secret");
        assert!(other.open(&sealed, &aad()).is_err());
    }

    #[test]
    fn a_short_master_secret_is_refused_instead_of_stretched() {
        // HKDF would happily expand eight characters into a 256-bit key with eight characters of
        // entropy, and nothing downstream would ever look different.
        assert!(TokenVault::from_master_secret(b"tooshort").is_err());
        assert!(TokenVault::from_master_secret(&[0_u8; 31]).is_err());
        assert!(TokenVault::from_master_secret(&[0_u8; 32]).is_ok());
    }

    #[test]
    fn malformed_stored_values_are_errors_and_never_panics() {
        // Attacker-controlled input: `split_at(24)` on a short buffer must not panic.
        let vault = vault();
        for stored in [
            "",
            "ob1",
            "ob1.",
            "ob1.!!!not-base64!!!",
            "ob1.AAAA",
            "ob2.AAAA",
            "plaintext-token",
            &format!("ob1.{}", URL_SAFE_NO_PAD.encode([0_u8; 39])),
        ] {
            assert!(
                vault
                    .open(&SealedToken::from_stored(stored), &aad())
                    .is_err(),
                "{stored:?} must be an error"
            );
        }
    }

    #[test]
    fn an_empty_token_is_refused_at_seal_time() {
        // An empty ciphertext round-trips into "no token stored", and the account then reports
        // connected with nothing behind it.
        let entropy = SeededEntropy::for_tests(10);
        assert!(vault().seal("", &aad(), &entropy).is_err());
    }

    #[test]
    fn a_sealed_token_debug_says_nothing_that_looks_like_a_token() {
        let entropy = SeededEntropy::for_tests(11);
        let sealed = vault().seal("act.value", &aad(), &entropy).expect("seals");
        let rendered = format!("{sealed:?}");
        assert!(rendered.starts_with("SealedToken(ob1, "), "{rendered}");
        assert!(!rendered.contains(sealed.as_str().split('.').nth(1).unwrap_or("x")));
    }

    #[test]
    fn a_vault_debug_prints_no_key_material() {
        assert_eq!(format!("{:?}", vault()), "TokenVault(<key>)");
    }

    #[test]
    fn the_derived_key_is_stable_across_vaults_built_from_the_same_secret() {
        // Two API nodes must open each other's ciphertext, which they only do if the derivation
        // has no hidden input.
        let entropy = SeededEntropy::for_tests(13);
        let sealed = vault().seal("act.value", &aad(), &entropy).expect("seals");
        assert_eq!(
            vault().open(&sealed, &aad()).expect("opens").expose(),
            "act.value"
        );
    }

    #[test]
    fn a_sealed_token_serialises_as_a_plain_string() {
        // It is a `text` column and a JSON field in job payloads; a struct wrapper on the wire
        // would make every consumer aware of the framing.
        let entropy = SeededEntropy::for_tests(14);
        let sealed = vault().seal("act.value", &aad(), &entropy).expect("seals");
        let json = serde_json::to_string(&sealed).expect("encodes");
        assert!(json.starts_with("\"ob1."), "{json}");
        let parsed: SealedToken = serde_json::from_str(&json).expect("decodes");
        assert_eq!(parsed, sealed);
    }
}
