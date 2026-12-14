//! Injected waiting, like [`Clock`](looptake_core::Clock) for time.
//!
//! [`RecordingSleeper`] returns at once and records the durations, so tests assert on the backoff
//! schedule without waiting. Given a [`FixedClock`] it also advances that clock.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use chrono::TimeDelta;
use looptake_core::FixedClock;

/// The only way this crate waits.
#[async_trait]
pub trait Sleeper: Send + Sync + std::fmt::Debug {
    /// Pause for `duration`.
    async fn sleep(&self, duration: Duration);
}

#[async_trait]
impl<T: Sleeper + ?Sized> Sleeper for Arc<T> {
    async fn sleep(&self, duration: Duration) {
        (**self).sleep(duration).await;
    }
}

/// The real sleeper. The only implementation permitted in a running service.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

#[async_trait]
impl Sleeper for TokioSleeper {
    async fn sleep(&self, duration: Duration) {
        // Zero is valid (first-attempt backoff); `sleep(ZERO)` still yields to the scheduler.
        tokio::time::sleep(duration).await;
    }
}

/// A sleeper that returns at once and remembers what it was asked for.
///
/// Optionally advances a [`FixedClock`] by the same amount, so time seen by the code under test
/// moves exactly as far as it waited and no further.
#[derive(Debug, Default)]
pub struct RecordingSleeper {
    slept: Mutex<Vec<Duration>>,
    clock: Option<Arc<FixedClock>>,
}

impl RecordingSleeper {
    /// A sleeper that only records.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A sleeper that also advances `clock` by every duration it is asked to wait.
    #[must_use]
    pub fn advancing(clock: Arc<FixedClock>) -> Self {
        Self {
            slept: Mutex::new(Vec::new()),
            clock: Some(clock),
        }
    }

    /// Every duration waited, in order.
    #[must_use]
    pub fn waits(&self) -> Vec<Duration> {
        self.guard().clone()
    }

    /// How many times anything waited.
    #[must_use]
    pub fn wait_count(&self) -> usize {
        self.guard().len()
    }

    /// The total time waited.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.guard().iter().copied().sum()
    }

    /// Forget what has been recorded, for a test that reuses one sleeper across phases.
    pub fn clear(&self) {
        self.guard().clear();
    }

    /// Take the lock, recovering from poisoning (the critical section cannot panic, so poison
    /// only means another assertion failed).
    fn guard(&self) -> MutexGuard<'_, Vec<Duration>> {
        self.slept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl Sleeper for RecordingSleeper {
    async fn sleep(&self, duration: Duration) {
        self.guard().push(duration);
        if let Some(clock) = &self.clock {
            // `from_std` fails only past ~584 million years; leave the clock alone then.
            if let Ok(delta) = TimeDelta::from_std(duration) {
                clock.advance(delta);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use looptake_core::Clock as _;

    use super::*;

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    #[tokio::test]
    async fn a_recording_sleeper_returns_at_once_and_keeps_the_schedule() {
        let sleeper = RecordingSleeper::new();
        sleeper.sleep(Duration::from_secs(1)).await;
        sleeper.sleep(Duration::from_secs(2)).await;
        sleeper.sleep(Duration::from_secs(4)).await;
        assert_eq!(
            sleeper.waits(),
            vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4)
            ]
        );
        assert_eq!(sleeper.total(), Duration::from_secs(7));
    }

    #[tokio::test]
    async fn an_advancing_sleeper_moves_the_clock_by_exactly_what_it_waited() {
        // Without this, a consumer that stamps a row after a backoff stamps it at the same instant
        // it started, and "the snapshot is newer than the request" is untestable.
        let clock = Arc::new(FixedClock::new(instant("2026-01-01T00:00:00Z")));
        let sleeper = RecordingSleeper::advancing(Arc::clone(&clock));
        sleeper.sleep(Duration::from_secs(90)).await;
        assert_eq!(clock.now(), instant("2026-01-01T00:01:30Z"));
    }

    #[tokio::test]
    async fn clearing_forgets_the_schedule_but_not_the_clock() {
        let clock = Arc::new(FixedClock::new(instant("2026-01-01T00:00:00Z")));
        let sleeper = RecordingSleeper::advancing(Arc::clone(&clock));
        sleeper.sleep(Duration::from_secs(30)).await;
        sleeper.clear();
        assert_eq!(sleeper.wait_count(), 0);
        assert_eq!(clock.now(), instant("2026-01-01T00:00:30Z"));
    }
}
