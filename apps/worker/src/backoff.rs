//! Exponential backoff with equal jitter, drawn from the injected entropy.
//!
//! The defaults match the curve in `0019_job_queue.sql` (`least(3600, 10 * 2^least(attempts, 8))`),
//! so crashed and failed jobs retry on one schedule. Delay is `d/2 + uniform(0, d/2)`: the fixed
//! half stops hot loops, the random half desynchronises the fleet. [`Entropy`] makes the schedule
//! reproducible in tests.

use std::time::Duration;

use looptake_core::Entropy;

/// A retry schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    base: Duration,
    cap: Duration,
}

impl Backoff {
    /// The first retry delay, matching `0019`'s own `10 * 2^0`.
    pub const DEFAULT_BASE: Duration = Duration::from_secs(10);

    /// The ceiling, matching `0019`'s `least(3600, ...)`.
    pub const DEFAULT_CAP: Duration = Duration::from_hours(1);

    /// The exponent clamp, matching `least(j.attempts, 8)` in the migration.
    pub const MAX_EXPONENT: u32 = 8;

    /// The shipping schedule.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            base: Self::DEFAULT_BASE,
            cap: Self::DEFAULT_CAP,
        }
    }

    /// A schedule with a different first delay and ceiling (the publish poller wants seconds).
    #[must_use]
    pub const fn with(base: Duration, cap: Duration) -> Self {
        Self { base, cap }
    }

    /// The first delay.
    #[must_use]
    pub const fn base(&self) -> Duration {
        self.base
    }

    /// The ceiling.
    #[must_use]
    pub const fn cap(&self) -> Duration {
        self.cap
    }

    /// The delay before attempt `attempt`, jittered.
    ///
    /// `attempt` is 1-based (`looptake_claim_job` increments before handing over), so the first
    /// run gets one base delay, not zero.
    #[must_use]
    pub fn delay(&self, attempt: i32, entropy: &dyn Entropy) -> Duration {
        let exponent = u32::try_from(attempt.max(1) - 1)
            .unwrap_or(Self::MAX_EXPONENT)
            .min(Self::MAX_EXPONENT);

        let base_ms = u64::try_from(self.base.as_millis()).unwrap_or(u64::MAX);
        let cap_ms = u64::try_from(self.cap.as_millis()).unwrap_or(u64::MAX);
        let full_ms = base_ms.saturating_mul(1_u64 << exponent).min(cap_ms);

        let fixed = full_ms / 2;
        let span = full_ms - fixed;
        Duration::from_millis(fixed.saturating_add(uniform_below(span, entropy)))
    }

    /// The delay, honouring a provider's `Retry-After` when it sent one.
    ///
    /// The hint wins over our curve (retrying earlier risks a ban) but is still clamped to the cap.
    #[must_use]
    pub fn delay_with_hint(
        &self,
        attempt: i32,
        hint: Option<Duration>,
        entropy: &dyn Entropy,
    ) -> Duration {
        match hint {
            Some(hint) => hint.min(self.cap),
            None => self.delay(attempt, entropy),
        }
    }

    /// The delay as the whole seconds `looptake_fail_job` takes.
    ///
    /// Rounded up and floored at one: zero would re-queue the job for immediate re-claim.
    #[must_use]
    pub fn retry_seconds(
        &self,
        attempt: i32,
        hint: Option<Duration>,
        entropy: &dyn Entropy,
    ) -> i32 {
        let delay = self.delay_with_hint(attempt, hint, entropy);
        let seconds = delay.as_millis().div_ceil(1_000);
        i32::try_from(seconds).unwrap_or(i32::MAX).max(1)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// A uniform draw from `0..span`, from injected entropy.
///
/// Modulo bias is under `span / 2^64` (below 10^-13 for these spans); fine for jitter.
fn uniform_below(span: u64, entropy: &dyn Entropy) -> u64 {
    if span == 0 {
        return 0;
    }
    let mut bytes = [0_u8; 8];
    entropy.fill(&mut bytes);
    u64::from_le_bytes(bytes) % span
}

#[cfg(test)]
mod tests {
    use looptake_core::SeededEntropy;

    use super::*;

    #[test]
    fn the_delay_doubles_and_then_stops() {
        // The shape of the curve, asserted on the fixed half so the jitter cannot mask an exponent
        // that is off by one.
        let backoff = Backoff::new();
        let entropy = SeededEntropy::for_tests(1);
        for (attempt, expected_floor_secs) in [(1, 5), (2, 10), (3, 20), (4, 40), (5, 80)] {
            let delay = backoff.delay(attempt, &entropy);
            assert!(
                delay >= Duration::from_secs(expected_floor_secs),
                "attempt {attempt}: {delay:?} is below the fixed half"
            );
            assert!(
                delay <= Duration::from_secs(expected_floor_secs * 2),
                "attempt {attempt}: {delay:?} is above the full delay"
            );
        }
    }

    #[test]
    fn the_delay_is_capped_at_an_hour_however_many_attempts() {
        // Uncapped doubling reaches days by the tenth attempt.
        let backoff = Backoff::new();
        let entropy = SeededEntropy::for_tests(2);
        for attempt in [9, 20, 1_000, i32::MAX] {
            let delay = backoff.delay(attempt, &entropy);
            assert!(
                delay <= Backoff::DEFAULT_CAP,
                "attempt {attempt}: {delay:?}"
            );
            assert!(delay >= Backoff::DEFAULT_CAP / 2, "attempt {attempt}");
        }
    }

    #[test]
    fn the_schedule_is_reproducible_under_a_seeded_source() {
        // The property that makes a jittered schedule assertable at all. Two runs of the same seed
        // must produce the same list, or every test here degrades into "somewhere between".
        let backoff = Backoff::new();
        let first: Vec<Duration> = (1..=5)
            .map(|attempt| backoff.delay(attempt, &SeededEntropy::for_tests(7)))
            .collect();
        let second: Vec<Duration> = (1..=5)
            .map(|attempt| backoff.delay(attempt, &SeededEntropy::for_tests(7)))
            .collect();
        assert_eq!(first, second);
    }

    #[test]
    fn jitter_actually_varies_within_one_source() {
        // A fleet that all retries in the same millisecond re-creates the outage it is recovering
        // from. If the entropy were never consumed, every delay here would be identical.
        let backoff = Backoff::new();
        let entropy = SeededEntropy::for_tests(11);
        let draws: Vec<Duration> = (0..8).map(|_| backoff.delay(4, &entropy)).collect();
        let first = draws[0];
        assert!(
            draws.iter().any(|d| *d != first),
            "every draw was identical: {draws:?}"
        );
    }

    #[test]
    fn a_retry_after_hint_wins_over_the_curve_but_not_over_the_cap() {
        // Retrying before a `Retry-After` is how a temporary rate limit becomes a ban; honouring a
        // 24-hour hint is how a job silently leaves the queue.
        let backoff = Backoff::new();
        let entropy = SeededEntropy::for_tests(3);
        assert_eq!(
            backoff.delay_with_hint(1, Some(Duration::from_secs(45)), &entropy),
            Duration::from_secs(45)
        );
        assert_eq!(
            backoff.delay_with_hint(1, Some(Duration::from_hours(24)), &entropy),
            Backoff::DEFAULT_CAP
        );
    }

    #[test]
    fn a_sub_second_delay_never_rounds_down_to_an_immediate_re_claim() {
        // `looptake_fail_job` takes whole seconds. Rounding 900 ms to zero puts the job back for
        // immediate claim, which is the busy loop the backoff exists to prevent.
        let backoff = Backoff::with(Duration::from_millis(200), Duration::from_secs(30));
        let entropy = SeededEntropy::for_tests(5);
        for attempt in 1..=3 {
            assert!(backoff.retry_seconds(attempt, None, &entropy) >= 1);
        }
    }

    #[test]
    fn the_defaults_match_the_curve_the_migration_writes() {
        // The worker and the migration must share one curve.
        let migration = include_str!("../../../crates/db/migrations/0019_job_queue.sql");
        assert!(migration.contains("least(3600, 10 * (2 ^ least(j.attempts, 8)))"));
        assert_eq!(Backoff::DEFAULT_BASE, Duration::from_secs(10));
        assert_eq!(Backoff::DEFAULT_CAP, Duration::from_hours(1));
        assert_eq!(Backoff::MAX_EXPONENT, 8);
    }
}
