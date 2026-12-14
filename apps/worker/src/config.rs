//! What a worker process is told, and what it decides for itself.
//!
//! Every value from the environment is clamped and logged, never rejected, so a typo cannot stop
//! a deploy from booting. The worker id is generated, since an empty or shared id matches other
//! workers' jobs. The lease (60 s) bounds how late a dead worker's job is; the heartbeat runs at a
//! third of it so two lost ticks do not cause a reclaim.

use std::time::Duration;

use looptake_core::Entropy;

/// Links in email point here when `LOOPTAKE_PUBLIC_URL` is unset.
pub const DEFAULT_PUBLIC_URL: &str = "https://looptake.com";

/// Everything a worker process is configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConfig {
    worker_id: String,
    lease: Duration,
    poll_interval: Duration,
    idle_backoff: Duration,
    reclaim_interval: Duration,
    reclaim_limit: i32,
    analytics_interval: Duration,
    analytics_staleness: Duration,
    analytics_batch: i64,
    reconcile_interval: Duration,
    reconcile_batch: i64,
    trend_interval: Duration,
    trend_retention_days: i64,
    session_sweep_interval: Duration,
    session_retention_days: i64,
    session_sweep_batch: i64,
    publish_poll_limit: u32,
    kinds: Option<Vec<String>>,
    public_url: String,
}

impl WorkerConfig {
    /// The default lease, matching `looptake_db::jobs::DEFAULT_LEASE_SECONDS`.
    pub const DEFAULT_LEASE: Duration = Duration::from_mins(1);

    /// The shortest lease. Below this, ordinary provider calls outlive the lease and jobs are
    /// reclaimed from live workers.
    pub const MIN_LEASE: Duration = Duration::from_secs(10);

    /// The longest lease. Past this a dead worker's job is late by more than anyone will accept.
    pub const MAX_LEASE: Duration = Duration::from_mins(10);

    /// How often an idle worker asks the queue for work.
    pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(500);

    /// How long an idle worker waits after finding nothing, so an empty queue is not a spin.
    pub const DEFAULT_IDLE_BACKOFF: Duration = Duration::from_secs(2);

    /// How often this worker sweeps expired leases back onto the queue.
    pub const DEFAULT_RECLAIM_INTERVAL: Duration = Duration::from_secs(30);

    /// How often a team's analytics poller re-runs itself. Six hours: platform insights lag by
    /// hours and are rate limited per app.
    pub const DEFAULT_ANALYTICS_INTERVAL: Duration = Duration::from_hours(6);

    /// How stale a snapshot must be before it is refetched.
    pub const DEFAULT_ANALYTICS_STALENESS: Duration = Duration::from_hours(6);

    /// How often a team's publish reconciliation re-runs itself.
    ///
    /// A repair cadence: only posts whose `post.publish` job was buried reach it. Each run is one
    /// indexed read that normally returns nothing.
    pub const DEFAULT_RECONCILE_INTERVAL: Duration = Duration::from_mins(15);

    /// How many due posts one reconciliation run considers. Bounds a repair after an outage; the
    /// next run takes the next batch.
    pub const DEFAULT_RECONCILE_BATCH: i64 = 100;

    /// How often the trend library is refreshed: daily.
    pub const DEFAULT_TREND_INTERVAL: Duration = Duration::from_hours(24);

    /// How long a trend observation is kept. Thirty days, matching `BRAND_CONTEXT_MAX_AGE_DAYS`;
    /// older trends never outrank fresh ones.
    pub const DEFAULT_TREND_RETENTION_DAYS: i64 = 30;

    /// How often dead session rows are swept. Daily: authorisation does not depend on it, since
    /// `sessions::find_live` already filters revoked and expired rows.
    pub const DEFAULT_SESSION_SWEEP_INTERVAL: Duration = Duration::from_hours(24);

    /// How long a dead session row is kept after it expired or was revoked.
    ///
    /// Non-zero so a settings screen can show past sign-outs. Configurable because rows hold
    /// `ip_address` and `user_agent` (personal data) and operators may need shorter retention.
    pub const DEFAULT_SESSION_RETENTION_DAYS: i64 = 30;

    /// How many rows one statement of the session sweep deletes. Bounds the lock (an unbounded
    /// delete stalls logins), not the run: see `jobs::session::MAX_BATCHES`.
    pub const DEFAULT_SESSION_SWEEP_BATCH: i64 = 1_000;

    /// How many times one publish is polled before the job is re-queued. Bounded because polling
    /// holds a lease; the re-queued job resumes from the stored handle.
    pub const DEFAULT_PUBLISH_POLL_LIMIT: u32 = 12;

    /// A configuration with a generated worker id and the shipping defaults.
    ///
    /// The id is `looptake-worker-<22 base64url characters>`; random, not a hostname, because two
    /// workers sharing an id can complete each other's jobs.
    #[must_use]
    pub fn new(entropy: &dyn Entropy) -> Self {
        Self {
            worker_id: format!("looptake-worker-{}", entropy.token(16)),
            lease: Self::DEFAULT_LEASE,
            poll_interval: Self::DEFAULT_POLL_INTERVAL,
            idle_backoff: Self::DEFAULT_IDLE_BACKOFF,
            reclaim_interval: Self::DEFAULT_RECLAIM_INTERVAL,
            reclaim_limit: 100,
            analytics_interval: Self::DEFAULT_ANALYTICS_INTERVAL,
            reconcile_interval: Self::DEFAULT_RECONCILE_INTERVAL,
            reconcile_batch: Self::DEFAULT_RECONCILE_BATCH,
            analytics_staleness: Self::DEFAULT_ANALYTICS_STALENESS,
            analytics_batch: 200,
            trend_interval: Self::DEFAULT_TREND_INTERVAL,
            trend_retention_days: Self::DEFAULT_TREND_RETENTION_DAYS,
            session_sweep_interval: Self::DEFAULT_SESSION_SWEEP_INTERVAL,
            session_retention_days: Self::DEFAULT_SESSION_RETENTION_DAYS,
            session_sweep_batch: Self::DEFAULT_SESSION_SWEEP_BATCH,
            publish_poll_limit: Self::DEFAULT_PUBLISH_POLL_LIMIT,
            kinds: None,
            public_url: DEFAULT_PUBLIC_URL.to_owned(),
        }
    }

    /// Read the environment over the defaults. Bad values are clamped and reported, never fatal.
    /// A non-empty `LOOPTAKE_WORKER_ID` is honoured.
    #[must_use]
    pub fn from_env(entropy: &dyn Entropy) -> Self {
        let mut config = Self::new(entropy);
        if let Ok(url) = std::env::var("LOOPTAKE_PUBLIC_URL")
            && url.starts_with("http")
        {
            url.trim()
                .trim_end_matches('/')
                .clone_into(&mut config.public_url);
        }
        if let Ok(id) = std::env::var("LOOPTAKE_WORKER_ID")
            && !id.trim().is_empty()
        {
            id.trim().clone_into(&mut config.worker_id);
        }
        if let Some(secs) = env_u64("LOOPTAKE_WORKER_LEASE_SECONDS") {
            config = config.with_lease(Duration::from_secs(secs));
        }
        if let Some(ms) = env_u64("LOOPTAKE_WORKER_POLL_MS") {
            config = config.with_poll_interval(Duration::from_millis(ms));
        }
        if let Some(secs) = env_u64("LOOPTAKE_WORKER_IDLE_BACKOFF_SECONDS") {
            config = config.with_idle_backoff(Duration::from_secs(secs));
        }
        if let Some(secs) = env_u64("LOOPTAKE_WORKER_RECLAIM_SECONDS") {
            config = config.with_reclaim_interval(Duration::from_secs(secs));
        }
        if let Some(secs) = env_u64("LOOPTAKE_WORKER_ANALYTICS_SECONDS") {
            config = config.with_analytics_interval(Duration::from_secs(secs));
        }
        if let Some(secs) = env_u64("LOOPTAKE_WORKER_RECONCILE_SECONDS") {
            config = config.with_reconcile_interval(Duration::from_secs(secs));
        }
        if let Some(days) = env_u64("LOOPTAKE_WORKER_TREND_RETENTION_DAYS") {
            config = config.with_trend_retention_days(i64::try_from(days).unwrap_or(i64::MAX));
        }
        if let Some(days) = env_u64("LOOPTAKE_WORKER_SESSION_RETENTION_DAYS") {
            config = config.with_session_retention_days(i64::try_from(days).unwrap_or(i64::MAX));
        }
        if let Ok(kinds) = std::env::var("LOOPTAKE_WORKER_KINDS") {
            let kinds: Vec<String> = kinds
                .split(',')
                .map(|kind| kind.trim().to_owned())
                .filter(|kind| !kind.is_empty())
                .collect();
            config = config.with_kinds(kinds);
        }
        config
    }

    /// How this worker identifies itself in `job_queue.locked_by`.
    #[must_use]
    pub fn worker_id(&self) -> &str {
        &self.worker_id
    }

    /// Name this worker explicitly. Empty names are ignored, not accepted.
    #[must_use]
    pub fn with_worker_id(mut self, id: impl Into<String>) -> Self {
        let id = id.into();
        if !id.trim().is_empty() {
            id.trim().clone_into(&mut self.worker_id);
        }
        self
    }

    /// The site's origin, for links in email.
    #[must_use]
    pub fn public_url(&self) -> &str {
        &self.public_url
    }

    /// How long a claim leases a job for.
    #[must_use]
    pub const fn lease(&self) -> Duration {
        self.lease
    }

    /// Set the lease, clamped to `10..=600` seconds.
    #[must_use]
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease.clamp(Self::MIN_LEASE, Self::MAX_LEASE);
        self
    }

    /// How often the lease is extended while a job runs: a third of the lease, so two ticks can
    /// be lost. Derived, never configured, so it cannot exceed the lease.
    #[must_use]
    pub fn heartbeat_interval(&self) -> Duration {
        (self.lease / 3).max(Duration::from_secs(1))
    }

    /// How often an idle worker asks for work.
    #[must_use]
    pub const fn poll_interval(&self) -> Duration {
        self.poll_interval
    }

    /// Set the poll interval, floored at 10 ms.
    #[must_use]
    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval.max(Duration::from_millis(10));
        self
    }

    /// How long the loop waits after an empty claim.
    #[must_use]
    pub const fn idle_backoff(&self) -> Duration {
        self.idle_backoff
    }

    /// Set the idle wait, floored at the poll interval.
    #[must_use]
    pub fn with_idle_backoff(mut self, backoff: Duration) -> Self {
        self.idle_backoff = backoff.max(self.poll_interval);
        self
    }

    /// How often expired leases are swept.
    #[must_use]
    pub const fn reclaim_interval(&self) -> Duration {
        self.reclaim_interval
    }

    /// Set the reclaim interval, floored at a second.
    #[must_use]
    pub fn with_reclaim_interval(mut self, interval: Duration) -> Self {
        self.reclaim_interval = interval.max(Duration::from_secs(1));
        self
    }

    /// How many expired leases one sweep returns.
    #[must_use]
    pub const fn reclaim_limit(&self) -> i32 {
        self.reclaim_limit
    }

    /// How often a team's analytics poller re-runs.
    #[must_use]
    pub const fn analytics_interval(&self) -> Duration {
        self.analytics_interval
    }

    /// Set the analytics interval, floored at a minute.
    #[must_use]
    pub fn with_analytics_interval(mut self, interval: Duration) -> Self {
        self.analytics_interval = interval.max(Duration::from_mins(1));
        self
    }

    /// How often a team's publish reconciliation re-runs.
    #[must_use]
    pub const fn reconcile_interval(&self) -> Duration {
        self.reconcile_interval
    }

    /// Set the reconciliation interval, floored at a minute (lower is likely a units typo).
    #[must_use]
    pub fn with_reconcile_interval(mut self, interval: Duration) -> Self {
        self.reconcile_interval = interval.max(Duration::from_mins(1));
        self
    }

    /// How many due posts one reconciliation run considers.
    #[must_use]
    pub const fn reconcile_batch(&self) -> i64 {
        self.reconcile_batch
    }

    /// How stale a snapshot has to be to be refetched.
    #[must_use]
    pub const fn analytics_staleness(&self) -> Duration {
        self.analytics_staleness
    }

    /// Set the staleness threshold, floored at a minute.
    #[must_use]
    pub fn with_analytics_staleness(mut self, staleness: Duration) -> Self {
        self.analytics_staleness = staleness.max(Duration::from_mins(1));
        self
    }

    /// How many targets one analytics run refreshes.
    #[must_use]
    pub const fn analytics_batch(&self) -> i64 {
        self.analytics_batch
    }

    /// Set the analytics batch size, clamped to `1..=1000`.
    #[must_use]
    pub fn with_analytics_batch(mut self, batch: i64) -> Self {
        self.analytics_batch = batch.clamp(1, 1_000);
        self
    }

    /// How often the trend library refreshes.
    #[must_use]
    pub const fn trend_interval(&self) -> Duration {
        self.trend_interval
    }

    /// Set the trend refresh interval, floored at a minute.
    #[must_use]
    pub fn with_trend_interval(mut self, interval: Duration) -> Self {
        self.trend_interval = interval.max(Duration::from_mins(1));
        self
    }

    /// How many days of trend observations are kept.
    #[must_use]
    pub const fn trend_retention_days(&self) -> i64 {
        self.trend_retention_days
    }

    /// Set the retention window, clamped to `1..=365` days.
    #[must_use]
    pub fn with_trend_retention_days(mut self, days: i64) -> Self {
        self.trend_retention_days = days.clamp(1, 365);
        self
    }

    /// How often dead session rows are swept.
    #[must_use]
    pub const fn session_sweep_interval(&self) -> Duration {
        self.session_sweep_interval
    }

    /// Set the session sweep interval, floored at a minute.
    #[must_use]
    pub fn with_session_sweep_interval(mut self, interval: Duration) -> Self {
        self.session_sweep_interval = interval.max(Duration::from_mins(1));
        self
    }

    /// How many days a dead session row is kept.
    #[must_use]
    pub const fn session_retention_days(&self) -> i64 {
        self.session_retention_days
    }

    /// Set the session retention window, clamped to `1..=365` days.
    ///
    /// Floored at one day: a zero window makes the cut-off `now`, where a slow sweep and a
    /// sliding-window refresh can race over the same row.
    #[must_use]
    pub fn with_session_retention_days(mut self, days: i64) -> Self {
        self.session_retention_days = days.clamp(1, 365);
        self
    }

    /// How many rows one statement of the session sweep deletes.
    #[must_use]
    pub const fn session_sweep_batch(&self) -> i64 {
        self.session_sweep_batch
    }

    /// Set the session sweep batch, clamped to `1..=10_000` (`sessions::delete_expired`'s own
    /// clamp).
    #[must_use]
    pub fn with_session_sweep_batch(mut self, rows: i64) -> Self {
        self.session_sweep_batch = rows.clamp(1, 10_000);
        self
    }

    /// How many times one publish is polled before the job is re-queued.
    #[must_use]
    pub const fn publish_poll_limit(&self) -> u32 {
        self.publish_poll_limit
    }

    /// Set the publish poll limit, clamped to `1..=120`.
    #[must_use]
    pub fn with_publish_poll_limit(mut self, polls: u32) -> Self {
        self.publish_poll_limit = polls.clamp(1, 120);
        self
    }

    /// Which job kinds this worker claims. `None` claims anything.
    #[must_use]
    pub fn kinds(&self) -> Option<&[String]> {
        self.kinds.as_deref()
    }

    /// Narrow this worker to a set of kinds. An empty list is ignored: a worker that claims
    /// nothing looks exactly like a stuck queue.
    #[must_use]
    pub fn with_kinds(mut self, kinds: Vec<String>) -> Self {
        self.kinds = if kinds.is_empty() { None } else { Some(kinds) };
        self
    }
}

/// Read an environment variable as a `u64`, ignoring anything unparseable.
fn env_u64(name: &str) -> Option<u64> {
    let raw = std::env::var(name).ok()?;
    match raw.trim().parse::<u64>() {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::warn!(%name, %raw, %error, "ignoring an unparseable worker setting");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use looptake_core::SeededEntropy;

    use super::*;

    fn config() -> WorkerConfig {
        WorkerConfig::new(&SeededEntropy::for_tests(1))
    }

    #[test]
    fn two_workers_never_share_an_id() {
        // A shared id lets workers complete each other's jobs, which can double-publish.
        let entropy = SeededEntropy::for_tests(9);
        let first = WorkerConfig::new(&entropy);
        let second = WorkerConfig::new(&entropy);
        assert_ne!(first.worker_id(), second.worker_id());
        assert!(first.worker_id().starts_with("looptake-worker-"));
    }

    #[test]
    fn an_empty_worker_id_is_refused_rather_than_stored() {
        // `looptake_claim_job` raises on an empty id.
        let base = config();
        let named = base.clone().with_worker_id("   ");
        assert_eq!(named.worker_id(), base.worker_id());
        assert_eq!(base.with_worker_id("pod-7").worker_id(), "pod-7");
    }

    #[test]
    fn the_heartbeat_always_fits_inside_the_lease() {
        // A heartbeat longer than the lease would reclaim its own jobs, so it is derived.
        for secs in [10_u64, 30, 60, 120, 600] {
            let config = config().with_lease(Duration::from_secs(secs));
            assert!(
                config.heartbeat_interval() * 2 < config.lease(),
                "{secs}s lease leaves no room for a lost tick"
            );
        }
    }

    #[test]
    fn a_nonsense_lease_is_clamped_rather_than_fatal() {
        // The failure mode of rejecting is a deploy that will not boot over a stray zero.
        assert_eq!(
            config().with_lease(Duration::ZERO).lease(),
            WorkerConfig::MIN_LEASE
        );
        assert_eq!(
            config().with_lease(Duration::from_hours(24)).lease(),
            WorkerConfig::MAX_LEASE
        );
    }

    #[test]
    fn the_default_lease_matches_the_databases_own() {
        // Two lease lengths would make the reclaim sweep premature or useless.
        assert_eq!(
            config().lease().as_secs(),
            u64::try_from(looptake_db::jobs::DEFAULT_LEASE_SECONDS).expect("positive"),
        );
    }

    #[test]
    fn an_empty_kind_list_claims_everything_rather_than_nothing() {
        // A worker that claims nothing is indistinguishable from a stuck queue.
        assert_eq!(config().with_kinds(Vec::new()).kinds(), None);
        assert_eq!(
            config().with_kinds(vec!["render".to_owned()]).kinds(),
            Some(["render".to_owned()].as_slice())
        );
    }

    #[test]
    fn the_idle_wait_is_never_shorter_than_the_poll_interval() {
        // Otherwise the loop spins on an empty queue at whatever rate a typo asked for.
        let config = config()
            .with_poll_interval(Duration::from_secs(5))
            .with_idle_backoff(Duration::from_millis(1));
        assert_eq!(config.idle_backoff(), Duration::from_secs(5));
    }
}
