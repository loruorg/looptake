//! Time and randomness, injected rather than ambient.
//!
//! A hidden `Utc::now()` or `rand::random()` input cannot be set by a test, and the bugs that matter
//! (DST gaps, quota resets, expiry races, duplicate tokens) need a chosen time or seed to reach.
//! The workspace lints deny `SystemTime::now`, `Utc::now`, `rand::random` and `rand::rng`
//! everywhere; this module is the one allowed exception.

use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, TimeDelta, Utc};

/// The only way time enters the system.
///
/// `Send + Sync`: it is held in shared application state and read from every request task.
pub trait Clock: Send + Sync {
    /// The current instant, in UTC.
    ///
    /// Not local time: the process zone differs between machines; rendering uses the workspace zone.
    fn now(&self) -> DateTime<Utc>;
}

impl<T: Clock + ?Sized> Clock for std::sync::Arc<T> {
    fn now(&self) -> DateTime<Utc> {
        (**self).now()
    }
}

impl<T: Clock + ?Sized> Clock for Box<T> {
    fn now(&self) -> DateTime<Utc> {
        (**self).now()
    }
}

/// The real clock. The only implementation permitted in a running service.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[allow(
        clippy::disallowed_methods,
        reason = "this function is the sanctioned wrapper the lint points everyone else at"
    )]
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A clock that stands still until a test moves it.
///
/// Interior mutability because it is shared behind an `Arc` with the code under test. A `Mutex`
/// rather than an atomic integer so no precision is truncated.
pub struct FixedClock {
    at: Mutex<DateTime<Utc>>,
}

impl FixedClock {
    /// A clock frozen at `at`.
    #[must_use]
    pub fn new(at: DateTime<Utc>) -> Self {
        Self { at: Mutex::new(at) }
    }

    /// A clock frozen at an RFC 3339 instant, for tests that would rather read a date.
    pub fn parse(rfc3339: &str) -> Result<Self, chrono::ParseError> {
        Ok(Self::new(
            DateTime::parse_from_rfc3339(rfc3339)?.with_timezone(&Utc),
        ))
    }

    /// Jump to an absolute instant.
    pub fn set(&self, at: DateTime<Utc>) {
        *self.guard() = at;
    }

    /// Move by a signed delta. Negative deltas are allowed (out-of-order webhook replay).
    pub fn advance(&self, by: TimeDelta) {
        let mut guard = self.guard();
        *guard = guard.checked_add_signed(by).unwrap_or(*guard);
    }

    /// Take the lock, recovering from poisoning.
    ///
    /// The critical section cannot panic, so poisoning comes from an unrelated test panic;
    /// propagating it would bury the original failure.
    fn guard(&self) -> std::sync::MutexGuard<'_, DateTime<Utc>> {
        self.at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl fmt::Debug for FixedClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixedClock")
            .field("at", &*self.guard())
            .finish()
    }
}

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.guard()
    }
}

/// The only way randomness enters the system.
pub trait Entropy: Send + Sync {
    /// Fill `buf` with unpredictable bytes.
    ///
    /// Infallible: with no OS entropy the only safe response is to stop. See [`OsEntropy::fill`].
    fn fill(&self, buf: &mut [u8]);

    /// `bytes` bytes of entropy, base64url-encoded without padding.
    ///
    /// One encoding for all tokens, secrets and slugs: standard base64's `+`, `/` and `=` break in
    /// URL paths and some proxies.
    fn token(&self, bytes: usize) -> String {
        let mut buf = vec![0_u8; bytes];
        self.fill(&mut buf);
        URL_SAFE_NO_PAD.encode(&buf)
    }
}

impl<T: Entropy + ?Sized> Entropy for std::sync::Arc<T> {
    fn fill(&self, buf: &mut [u8]) {
        (**self).fill(buf);
    }
}

impl<T: Entropy + ?Sized> Entropy for Box<T> {
    fn fill(&self, buf: &mut [u8]) {
        (**self).fill(buf);
    }
}

/// The operating system CSPRNG. The only implementation permitted in a running service.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    /// # Panics
    ///
    /// If the operating system refuses to provide entropy. Deliberate: a zeroed buffer or a
    /// user-space fallback would mint predictable secrets that look like success.
    fn fill(&self, buf: &mut [u8]) {
        use rand::TryRng as _;

        if let Err(error) = rand::rngs::SysRng.try_fill_bytes(buf) {
            panic!("the operating system refused to provide entropy: {error}");
        }
    }
}

/// ChaCha20 uses ten double rounds.
const CHACHA_DOUBLE_ROUNDS: usize = 10;

/// The ChaCha constant, `"expand 32-byte k"` as four little-endian words.
const CHACHA_SIGMA: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

/// Fixed words mixed into the key so that seed `0` is not a key of mostly zeroes.
///
/// Arbitrary but must stay stable: changing them changes every recorded test fixture.
const SEED_DOMAIN: [u32; 6] = [
    0x0b17_a5e1,
    0x5eed_c0de,
    0x7e57_10ad,
    0xd15c_0de5,
    0xfeed_face,
    0xc0ff_ee15,
];

/// One 64-byte keystream block.
const CHACHA_BLOCK: usize = 64;

/// A deterministic entropy source for tests.
///
/// Real ChaCha20, so tokens have a realistic distribution (a counter gives nearly all `A`).
/// The *only* constructor is [`SeededEntropy::for_tests`] (no `new`, `Default` or `From<u64>`),
/// so production use is a visible, deliberate choice.
pub struct SeededEntropy {
    key: [u32; 8],
    /// Block counter. `Relaxed` is enough: `fetch_add` alone ensures no two `fill` calls share a
    /// block. Determinism is per call sequence.
    counter: AtomicU64,
}

impl SeededEntropy {
    /// A deterministic source. **Never** construct one outside a test.
    #[must_use]
    pub fn for_tests(seed: u64) -> Self {
        let [b0, b1, b2, b3, b4, b5, b6, b7] = seed.to_le_bytes();
        let lo = u32::from_le_bytes([b0, b1, b2, b3]);
        let hi = u32::from_le_bytes([b4, b5, b6, b7]);

        let mut key = [0_u32; 8];
        key[0] = lo;
        key[1] = hi;
        for (slot, domain) in key[2..].iter_mut().zip(SEED_DOMAIN) {
            *slot = domain ^ lo.rotate_left(7) ^ hi;
        }

        Self {
            key,
            counter: AtomicU64::new(0),
        }
    }

    /// The keystream block at `counter`.
    fn block(&self, counter: u64) -> [u8; CHACHA_BLOCK] {
        let [c0, c1, c2, c3, c4, c5, c6, c7] = counter.to_le_bytes();

        let mut initial = [0_u32; 16];
        initial[0..4].copy_from_slice(&CHACHA_SIGMA);
        initial[4..12].copy_from_slice(&self.key);
        initial[12] = u32::from_le_bytes([c0, c1, c2, c3]);
        initial[13] = u32::from_le_bytes([c4, c5, c6, c7]);
        // The remaining nonce words stay zero: one instance is one stream.

        let mut state = initial;
        for _ in 0..CHACHA_DOUBLE_ROUNDS {
            quarter_round(&mut state, 0, 4, 8, 12);
            quarter_round(&mut state, 1, 5, 9, 13);
            quarter_round(&mut state, 2, 6, 10, 14);
            quarter_round(&mut state, 3, 7, 11, 15);
            quarter_round(&mut state, 0, 5, 10, 15);
            quarter_round(&mut state, 1, 6, 11, 12);
            quarter_round(&mut state, 2, 7, 8, 13);
            quarter_round(&mut state, 3, 4, 9, 14);
        }

        let mut out = [0_u8; CHACHA_BLOCK];
        for (index, (mixed, original)) in state.iter().zip(initial).enumerate() {
            let word = mixed.wrapping_add(original);
            out[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        out
    }
}

impl fmt::Debug for SeededEntropy {
    /// The key is withheld even though a test key is not a secret, so the `Debug` impl is already
    /// safe if this is ever copied into something holding a real key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeededEntropy").finish_non_exhaustive()
    }
}

impl Entropy for SeededEntropy {
    fn fill(&self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(CHACHA_BLOCK) {
            let counter = self.counter.fetch_add(1, Ordering::Relaxed);
            let block = self.block(counter);
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
    }
}

/// The ChaCha quarter round.
///
/// `wrapping_add` is required: ChaCha is defined modulo 2^32, and this crate keeps overflow
/// checks on in release.
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(12);
    state[a] = state[a].wrapping_add(state[b]);
    state[d] = (state[d] ^ state[a]).rotate_left(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_left(7);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    #[test]
    fn a_fixed_clock_does_not_move_on_its_own() {
        // Two reads inside one logical operation must agree.
        let clock = FixedClock::new(instant("2026-03-08T06:30:00Z"));
        assert_eq!(clock.now(), clock.now());
        assert_eq!(clock.now(), instant("2026-03-08T06:30:00Z"));
    }

    #[test]
    fn a_fixed_clock_can_be_moved_through_a_shared_reference() {
        // Code under test holds the clock behind an `Arc`.
        let clock = std::sync::Arc::new(FixedClock::new(instant("2026-01-01T00:00:00Z")));
        let shared = std::sync::Arc::clone(&clock);
        shared.advance(TimeDelta::hours(25));
        assert_eq!(clock.now(), instant("2026-01-02T01:00:00Z"));
        shared.set(instant("2030-06-01T12:00:00Z"));
        assert_eq!(clock.now(), instant("2030-06-01T12:00:00Z"));
    }

    #[test]
    fn a_fixed_clock_can_move_backwards() {
        // Out-of-order webhook replay is a real case.
        let clock = FixedClock::new(instant("2026-01-10T00:00:00Z"));
        clock.advance(-TimeDelta::days(3));
        assert_eq!(clock.now(), instant("2026-01-07T00:00:00Z"));
    }

    #[test]
    fn a_fixed_clock_keeps_sub_second_precision() {
        // An integer-backed clock would truncate some precision.
        let precise = instant("2026-01-01T00:00:00.123456789Z");
        let clock = FixedClock::new(precise);
        assert_eq!(clock.now(), precise);
    }

    #[test]
    fn the_system_clock_moves_forward() {
        let clock = SystemClock;
        let first = clock.now();
        let second = clock.now();
        assert!(second >= first);
        // Sanity that we read a real wall clock and not an epoch default.
        assert!(first > instant("2024-01-01T00:00:00Z"), "{first}");
    }

    #[test]
    fn seeded_entropy_is_reproducible() {
        // Recorded fixtures in the workspace depend on this.
        let mut a = [0_u8; 96];
        let mut b = [0_u8; 96];
        SeededEntropy::for_tests(1234).fill(&mut a);
        SeededEntropy::for_tests(1234).fill(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn different_seeds_produce_different_streams() {
        let mut a = [0_u8; 32];
        let mut b = [0_u8; 32];
        SeededEntropy::for_tests(1).fill(&mut a);
        SeededEntropy::for_tests(2).fill(&mut b);
        assert_ne!(a, b, "the seed must reach the keystream");
    }

    #[test]
    fn successive_draws_do_not_repeat_a_block() {
        // A source that restarts its keystream would issue one session token to two people.
        let entropy = SeededEntropy::for_tests(9);
        let mut first = [0_u8; 64];
        let mut second = [0_u8; 64];
        entropy.fill(&mut first);
        entropy.fill(&mut second);
        assert_ne!(first, second);
    }

    #[test]
    fn a_draw_that_spans_blocks_is_not_a_repeated_block() {
        // An off-by-one in the chunking in `fill` would silently duplicate 64 bytes.
        let entropy = SeededEntropy::for_tests(5);
        let mut buf = [0_u8; 128];
        entropy.fill(&mut buf);
        assert_ne!(
            &buf[..64],
            &buf[64..],
            "the second block must use the next counter"
        );
    }

    #[test]
    fn tokens_are_url_safe_and_unpadded() {
        // A `+`, `/` or `=` breaks a token in a URL path or behind a proxy that trims padding.
        let entropy = SeededEntropy::for_tests(3);
        for bytes in [1_usize, 8, 32, 33, 64, 65] {
            let token = entropy.token(bytes);
            assert!(!token.contains('+'), "{token}");
            assert!(!token.contains('/'), "{token}");
            assert!(!token.contains('='), "{token}");
            assert!(
                token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "{token}"
            );
        }
    }

    #[test]
    fn token_length_follows_the_requested_byte_count() {
        // Callers size tokens in *bytes of entropy*, not characters.
        let entropy = SeededEntropy::for_tests(4);
        // base64 emits four characters per three bytes, rounded up, with no padding.
        assert_eq!(entropy.token(32).len(), 43);
        assert_eq!(entropy.token(16).len(), 22);
    }

    #[test]
    fn tokens_do_not_repeat() {
        let entropy = SeededEntropy::for_tests(6);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..500 {
            assert!(seen.insert(entropy.token(32)), "a token was issued twice");
        }
    }

    #[test]
    fn os_entropy_produces_varying_bytes() {
        let entropy = OsEntropy;
        let mut a = [0_u8; 32];
        let mut b = [0_u8; 32];
        entropy.fill(&mut a);
        entropy.fill(&mut b);
        assert_ne!(a, b);
        assert_ne!(
            a, [0_u8; 32],
            "a zeroed buffer means the source silently failed"
        );
    }

    #[test]
    fn chacha_matches_the_rfc_8439_test_vector() {
        // Pinned against RFC 8439 §2.3.2 so a subtly wrong `quarter_round` fails here.
        let key: [u32; 8] = [
            0x0302_0100,
            0x0706_0504,
            0x0b0a_0908,
            0x0f0e_0d0c,
            0x1312_1110,
            0x1716_1514,
            0x1b1a_1918,
            0x1f1e_1d1c,
        ];
        let mut initial = [0_u32; 16];
        initial[0..4].copy_from_slice(&CHACHA_SIGMA);
        initial[4..12].copy_from_slice(&key);
        initial[12] = 1;
        initial[13] = 0x0900_0000;
        initial[14] = 0x4a00_0000;
        initial[15] = 0x0000_0000;

        let mut state = initial;
        for _ in 0..CHACHA_DOUBLE_ROUNDS {
            quarter_round(&mut state, 0, 4, 8, 12);
            quarter_round(&mut state, 1, 5, 9, 13);
            quarter_round(&mut state, 2, 6, 10, 14);
            quarter_round(&mut state, 3, 7, 11, 15);
            quarter_round(&mut state, 0, 5, 10, 15);
            quarter_round(&mut state, 1, 6, 11, 12);
            quarter_round(&mut state, 2, 7, 8, 13);
            quarter_round(&mut state, 3, 4, 9, 14);
        }
        let mixed: Vec<u32> = state
            .iter()
            .zip(initial)
            .map(|(a, b)| a.wrapping_add(b))
            .collect();

        assert_eq!(
            mixed,
            vec![
                0xe4e7_f110,
                0x1559_3bd1,
                0x1fdd_0f50,
                0xc471_20a3,
                0xc7f4_d1c7,
                0x0368_c033,
                0x9aaa_2204,
                0x4e6c_d4c3,
                0x4664_82d2,
                0x09aa_9f07,
                0x05d7_c214,
                0xa202_8bd9,
                0xd19c_12b5,
                0xb94e_16de,
                0xe883_d0cb,
                0x4e3c_50a2,
            ]
        );
    }
}
