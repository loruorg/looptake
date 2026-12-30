//! Sealing for secrets Looptake mints and reads back: TOTP shared secrets, webhook signing
//! secrets, and review and report link keys.
//!
//! Shared by `apps/api` (seals) and `apps/worker` (opens), so the framing must be identical in
//! both. Separate from [`TokenVault`](crate::TokenVault): its own key, and a [`SealPurpose`] in
//! the associated data so a value moved between columns does not decrypt.

use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use looptake_core::Entropy;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::error::{ProviderError, ProviderResult};

/// The framing version on a sealed value. Present so a key rotation has somewhere to say which
/// generation a ciphertext belongs to without guessing from its length.
pub const SEAL_VERSION: &str = "ob1";

/// `XChaCha20`'s extended nonce, in bytes. Nonces are random and secrets are re-sealed often, so
/// the 96-bit nonce would risk reuse, which exposes both plaintexts.
const SEAL_NONCE_BYTES: usize = 24;

/// The decoded length of the application key. 32 bytes.
pub const APP_KEY_BYTES: usize = 32;

/// The HKDF salt. Fixed and public: a salt has to be constant, not secret.
const HKDF_SALT: &[u8] = b"looptake/api/seal/v1";

/// The HKDF `info` string. Changing it invalidates every sealed secret in the deployment.
const HKDF_INFO: &[u8] = b"looptake-api-secret-seal";

/// The variable that carries the [`AppKey`].
pub const ENV_APP_KEY: &str = "LOOPTAKE_APP_KEY_V1";

/// The deployment's application key. Every key that seals or signs is derived from it.
///
/// In the environment it is base64url without padding, decoding to exactly [`APP_KEY_BYTES`]. A
/// short key is refused, not expanded: HKDF would turn eight characters into a weak key that looks
/// good in every log. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct AppKey(Zeroizing<[u8; APP_KEY_BYTES]>);

impl std::fmt::Debug for AppKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppKey(<key>)")
    }
}

impl AppKey {
    /// A new random key.
    #[must_use]
    pub fn generate(entropy: &dyn Entropy) -> Self {
        let mut key = Zeroizing::new([0_u8; APP_KEY_BYTES]);
        entropy.fill(key.as_mut_slice());
        Self(key)
    }

    /// The key as the environment carries it.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the value is not base64url or does not decode to 32 bytes.
    /// The message never carries the value.
    pub fn decode(raw: &str) -> ProviderResult<Self> {
        use base64::Engine as _;

        let decoded = Zeroizing::new(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(raw.trim())
                .map_err(|_| {
                    ProviderError::Config(
                        "the application key must be base64url without padding; generate one with \
                         `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`",
                    )
                })?,
        );
        let mut key = Zeroizing::new([0_u8; APP_KEY_BYTES]);
        if decoded.len() != APP_KEY_BYTES {
            return Err(ProviderError::Config(
                "the application key must decode to exactly 32 bytes",
            ));
        }
        key.copy_from_slice(&decoded);
        Ok(Self(key))
    }

    /// The form [`Self::decode`] reads.
    #[must_use]
    pub fn encode(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.0.as_slice())
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8; APP_KEY_BYTES] {
        &self.0
    }
}

/// What a sealed value is for. Bound in as associated data, so a webhook secret lifted into the
/// TOTP column decrypts as nothing rather than as a valid second factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealPurpose {
    /// A user's TOTP shared secret.
    TotpSecret,
    /// A webhook subscription's HMAC signing secret.
    WebhookSecret,
    /// An approval batch's HMAC signing secret (signs an external reviewer's link). Separate from
    /// [`Self::WebhookSecret`], which the customer can read back, so that secret cannot be
    /// replayed to mint a review link.
    ReviewToken,
    /// A shared analytics report's HMAC signing secret (signs a read-only performance link).
    /// Separate from [`Self::ReviewToken`] so the weaker report secret cannot be replayed as a
    /// review link that approves posts.
    ReportToken,
    /// An AI provider connection's key. Sealed with the connection's id as well (see
    /// [`Sealer::seal_for`]), so a key copied onto another connection row does not open.
    ProviderSecret,
    /// The link in a mail that turns that mail off. It names the member and the mail, and does
    /// nothing else.
    Unsubscribe,
}

impl SealPurpose {
    /// Every purpose, so a test can check domain separation pairwise.
    pub const ALL: &'static [Self] = &[
        Self::TotpSecret,
        Self::WebhookSecret,
        Self::ReviewToken,
        Self::ReportToken,
        Self::ProviderSecret,
        Self::Unsubscribe,
    ];

    /// The associated-data token. A wire contract with every row already stored: changing one of
    /// these strings makes every secret sealed under it permanently unreadable.
    const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::TotpSecret => b"totp-secret",
            Self::WebhookSecret => b"webhook-secret",
            Self::ReviewToken => b"review-token",
            Self::ReportToken => b"report-token",
            Self::ProviderSecret => b"provider-secret",
            Self::Unsubscribe => b"unsubscribe",
        }
    }
}

/// Seals and opens the secrets this deployment mints for itself.
#[derive(Clone)]
pub struct Sealer {
    cipher: XChaCha20Poly1305,
}

impl std::fmt::Debug for Sealer {
    /// Hand-written so the key material never reaches a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealer(<key>)")
    }
}

impl Sealer {
    /// Derive the sealing key from the deployment's application key. Infallible: HKDF cannot fail
    /// for a 32-byte output, and the unreachable fallback is a digest, not a panic.
    #[must_use]
    pub fn new(app_key: &[u8]) -> Self {
        let mut key = Zeroizing::new([0_u8; 32]);
        if hkdf::Hkdf::<Sha256>::new(Some(HKDF_SALT), app_key)
            .expand(HKDF_INFO, key.as_mut_slice())
            .is_err()
        {
            key.copy_from_slice(&Sha256::digest(app_key));
        }
        Self {
            cipher: XChaCha20Poly1305::new(<&Key>::from(&*key)),
        }
    }

    /// Encrypt a secret for storage. Returns the framed bytes the column holds.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the AEAD refuses, which is unreachable for a well-formed key.
    pub fn seal(
        &self,
        plaintext: &str,
        purpose: SealPurpose,
        entropy: &dyn Entropy,
    ) -> ProviderResult<Vec<u8>> {
        self.seal_with(plaintext, purpose.as_bytes(), entropy)
    }

    /// [`Self::seal`], bound to `owner` as well (a row's id), so the value opens only with the
    /// same owner.
    ///
    /// # Errors
    ///
    /// As [`Self::seal`].
    pub fn seal_for(
        &self,
        plaintext: &str,
        purpose: SealPurpose,
        owner: &[u8],
        entropy: &dyn Entropy,
    ) -> ProviderResult<Vec<u8>> {
        self.seal_with(plaintext, &bound(purpose, owner), entropy)
    }

    /// [`Self::open`] for a value sealed with [`Self::seal_for`].
    ///
    /// # Errors
    ///
    /// As [`Self::open`], and for another owner.
    pub fn open_for(
        &self,
        framed: &[u8],
        purpose: SealPurpose,
        owner: &[u8],
    ) -> ProviderResult<String> {
        self.open_with(framed, &bound(purpose, owner))
    }

    fn seal_with(
        &self,
        plaintext: &str,
        aad: &[u8],
        entropy: &dyn Entropy,
    ) -> ProviderResult<Vec<u8>> {
        let mut nonce = [0_u8; SEAL_NONCE_BYTES];
        entropy.fill(&mut nonce);
        let ciphertext = self
            .cipher
            .encrypt(
                <&XNonce>::from(&nonce),
                Payload {
                    msg: plaintext.as_bytes(),
                    aad,
                },
            )
            .map_err(|_| ProviderError::Config("sealing a stored secret failed"))?;

        let mut framed =
            Vec::with_capacity(SEAL_VERSION.len() + 1 + nonce.len() + ciphertext.len());
        framed.extend_from_slice(SEAL_VERSION.as_bytes());
        framed.push(b'.');
        framed.extend_from_slice(&nonce);
        framed.extend_from_slice(&ciphertext);
        Ok(framed)
    }

    /// Decrypt a stored secret.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] for every failure. Wrong key, tampered ciphertext and a value
    /// moved between columns are deliberately indistinguishable.
    pub fn open(&self, framed: &[u8], purpose: SealPurpose) -> ProviderResult<String> {
        self.open_with(framed, purpose.as_bytes())
    }

    fn open_with(&self, framed: &[u8], aad: &[u8]) -> ProviderResult<String> {
        let prefix = SEAL_VERSION.len() + 1;
        // `split_at` on a short buffer panics, and this buffer is a database column.
        if framed.len() < prefix + SEAL_NONCE_BYTES
            || &framed[..SEAL_VERSION.len()] != SEAL_VERSION.as_bytes()
            || framed[SEAL_VERSION.len()] != b'.'
        {
            return Err(ProviderError::Config("a stored secret is not readable"));
        }
        let (nonce, ciphertext) = framed[prefix..].split_at(SEAL_NONCE_BYTES);
        let plaintext = self
            .cipher
            .decrypt(
                <&XNonce>::try_from(nonce)
                    .map_err(|_| ProviderError::Config("a stored secret is not readable"))?,
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| ProviderError::Config("a stored secret could not be decrypted"))?;
        String::from_utf8(plaintext)
            .map_err(|_| ProviderError::Config("a stored secret was not valid UTF-8"))
    }
}

/// The associated data of a value bound to an owner: the purpose, a separator, the owner.
fn bound(purpose: SealPurpose, owner: &[u8]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(purpose.as_bytes().len() + 1 + owner.len());
    aad.extend_from_slice(purpose.as_bytes());
    aad.push(b'/');
    aad.extend_from_slice(owner);
    aad
}

#[cfg(test)]
mod tests {
    use looptake_core::SeededEntropy;

    use super::*;

    fn entropy() -> SeededEntropy {
        SeededEntropy::for_tests(4242)
    }

    #[test]
    fn a_bound_secret_opens_only_for_its_owner() {
        let sealer = Sealer::new(&[3_u8; 32]);
        let sealed = sealer
            .seal_for("sk-or-1", SealPurpose::ProviderSecret, b"row-1", &entropy())
            .expect("seals");
        assert_eq!(
            sealer
                .open_for(&sealed, SealPurpose::ProviderSecret, b"row-1")
                .expect("opens"),
            "sk-or-1"
        );
        assert!(
            sealer
                .open_for(&sealed, SealPurpose::ProviderSecret, b"row-2")
                .is_err()
        );
        assert!(sealer.open(&sealed, SealPurpose::ProviderSecret).is_err());
    }

    #[test]
    fn a_sealed_secret_only_opens_for_its_own_purpose() {
        let sealer = Sealer::new(&[3_u8; 32]);
        let sealed = sealer
            .seal("JBSWY3DPEHPK3PXP", SealPurpose::TotpSecret, &entropy())
            .expect("sealed");

        assert_eq!(
            sealer
                .open(&sealed, SealPurpose::TotpSecret)
                .expect("opens"),
            "JBSWY3DPEHPK3PXP"
        );
        // The associated data is why a webhook secret cannot be read as a factor.
        assert!(sealer.open(&sealed, SealPurpose::WebhookSecret).is_err());
        // A different deployment key opens nothing.
        assert!(
            Sealer::new(&[4_u8; 32])
                .open(&sealed, SealPurpose::TotpSecret)
                .is_err()
        );
        // A truncated column does not panic.
        assert!(sealer.open(&sealed[..6], SealPurpose::TotpSecret).is_err());
        assert!(sealer.open(b"", SealPurpose::TotpSecret).is_err());
    }

    #[test]
    fn every_pair_of_purposes_is_separated_and_every_token_is_distinct() {
        // Pairwise over `ALL`, so a new purpose is checked against every other.
        let sealer = Sealer::new(&[11_u8; 32]);
        for purpose in SealPurpose::ALL {
            let sealed = sealer.seal("s3cret", *purpose, &entropy()).expect("sealed");
            for other in SealPurpose::ALL {
                if other == purpose {
                    assert_eq!(sealer.open(&sealed, *other).ok().as_deref(), Some("s3cret"));
                } else {
                    assert!(
                        sealer.open(&sealed, *other).is_err(),
                        "{purpose:?} opened as {other:?}"
                    );
                }
            }
        }

        // The associated data itself is distinct; two variants sharing a token would separate nothing.
        let tokens: std::collections::BTreeSet<&[u8]> =
            SealPurpose::ALL.iter().map(|p| p.as_bytes()).collect();
        assert_eq!(tokens.len(), SealPurpose::ALL.len());
    }

    #[test]
    fn the_api_and_the_worker_open_each_others_ciphertext() {
        // `apps/api` seals and `apps/worker` opens: both must use this one framing.
        let key = [9_u8; 32];
        let sealed = Sealer::new(&key)
            .seal("whsec_9f13c0a8", SealPurpose::WebhookSecret, &entropy())
            .expect("sealed");
        assert_eq!(
            Sealer::new(&key)
                .open(&sealed, SealPurpose::WebhookSecret)
                .expect("opens"),
            "whsec_9f13c0a8"
        );
    }

    #[test]
    fn the_frame_names_its_version_before_anything_is_decrypted() {
        // An unknown prefix is refused, so a future rotation is a readable migration.
        let sealed = Sealer::new(&[1_u8; 32])
            .seal("x", SealPurpose::TotpSecret, &entropy())
            .expect("sealed");
        assert!(sealed.starts_with(b"ob1."));
        assert!(sealed.len() > SEAL_VERSION.len() + 1 + SEAL_NONCE_BYTES);
    }

    #[test]
    fn an_application_key_that_is_not_thirty_two_bytes_is_refused() {
        use base64::Engine as _;
        let good = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([5_u8; 32]);
        assert_eq!(AppKey::decode(&good).expect("valid").bytes(), &[5_u8; 32]);
        let short = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([5_u8; 16]);
        assert!(AppKey::decode(&short).is_err());
        assert!(AppKey::decode("not base64!!").is_err());
    }

    #[test]
    fn a_generated_key_survives_its_encoding_and_never_prints() {
        let key = AppKey::generate(&entropy());
        assert_eq!(AppKey::decode(&key.encode()).expect("round trip"), key);
        assert_eq!(format!("{key:?}"), "AppKey(<key>)");
        let error = AppKey::decode("hunter2-the-actual-secret").expect_err("refused");
        assert!(!error.to_string().contains("hunter2"));
    }

    #[test]
    fn a_key_never_prints_itself() {
        assert_eq!(format!("{:?}", Sealer::new(&[7_u8; 32])), "Sealer(<key>)");
    }
}
