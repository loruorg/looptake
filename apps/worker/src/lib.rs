//! The job queue consumers: render, publish, analytics, automation, trends and refunds.
//!
//! Work here is already paid for, so jobs run under a heartbeat lease (a lost lease stops the
//! work), retry with jittered [`backoff`] only on retriable errors, refund on terminal failure,
//! and go `dead` with `last_error` kept. Publish is idempotent: a duplicate post cannot be
//! recalled, so [`jobs::publish`] quarantines rather than retries an unresolved attempt.
//! Consumers use [`ports`]; time, randomness and waiting are injected for tests.

pub mod backoff;
pub mod boot;
pub mod chain;
pub mod config;
pub mod context;
pub mod error;
pub mod feeds;
pub mod jobs;
pub mod memory;
pub mod own_media;
pub mod ports;
pub mod postgres;
pub mod probe;
pub mod production;
pub mod runtime;
pub mod sleep;

/// The fixture every consumer test drives. Compiled only under `cfg(test)`.
#[cfg(test)]
pub(crate) mod harness;

pub use backoff::Backoff;
pub use config::WorkerConfig;
pub use context::WorkerContext;
pub use error::{WorkerError, WorkerResult};
pub use feeds::{HttpTrendFeed, MisconfiguredFeed, PushOnlyFeed, WebSearchFeed};
pub use jobs::{JobKind, ReleaseHint, dispatch};
pub use memory::{AutomationPost, FakeTrendFeed, MemoryStore, PostSeed, content_row, target_row};
pub use ports::{
    AccountStore, AnalyticsSnapshot, AssetStore, AssetSubject, AttemptOutcome, AttemptVerdict,
    AutomationStore, AutomationSubject, BrandStore, ContentStore, CreationCopy, CreationStore,
    DeliveryProgress, DuePost, FinishedAutomation, HoldReason, Housekeeping, InfluencerStore,
    InfluencerSubject, JobQueue, PendingDelivery, PlannedPost, PostStore, PublishOutcome,
    ReadyRender, ReadyVideo, RenderClaim, ReviewedSuggestion, SessionStore, Settlement,
    StalledRender, StalledWork, StudioJob, TargetClaim, TrendFeed, TrendObservation, TrendStore,
    UsageStore, UsageSubject, VideoSubject, WebhookEndpoint, WebhookStore,
};
// Exported so the e2e bridge's `BrandStore::save` uses the same "site unchanged" check as the
// real store instead of reimplementing it.
pub use postgres::{PgStore, unchanged as brand_context_unchanged};
pub use probe::{MediaShape, probe};
pub use runtime::{JobOutcome, JobReport, Shutdown, Worker};
pub use sleep::{RecordingSleeper, Sleeper, TokioSleeper};
