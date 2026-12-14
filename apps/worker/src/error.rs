//! One failure type for a job, split along the axis the queue acts on: retry or bury.
//!
//! [`WorkerError::is_retriable`] is an exhaustive match, so every variant states which it is; it
//! delegates to the lower crates' own `is_retriable`. `LeaseLost` is never reported to the queue:
//! another worker owns the job, so [`crate::runtime`] drops it silently.

use looptake_agent::AgentError;
use looptake_db::DbError;
use looptake_providers::ProviderError;
use looptake_render::RenderError;
use looptake_storage::StorageError;

/// The result type every port and every consumer in this crate returns.
pub type WorkerResult<T> = Result<T, WorkerError>;

/// Anything a job can fail with.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WorkerError {
    /// A call to something we do not run failed. Retriable exactly when the provider says so.
    #[error(transparent)]
    Provider(#[from] ProviderError),

    /// The database refused or could not be reached.
    #[error(transparent)]
    Database(#[from] DbError),

    /// The object store refused or could not be reached.
    #[error(transparent)]
    Storage(#[from] StorageError),

    /// The generation pipeline failed.
    #[error(transparent)]
    Agent(#[from] AgentError),

    /// The renderer failed.
    #[error(transparent)]
    Render(#[from] RenderError),

    /// A row was not in the state this job needed it to be in.
    ///
    /// Terminal: `looptake_core` state machines refuse illegal moves (e.g. `publishing` back to
    /// `scheduled` would double-post), and retrying will not move the row backwards.
    #[error(transparent)]
    Transition(#[from] looptake_core::IllegalTransition),

    /// The job payload is not what this consumer needs. Terminal: the same bytes fail again.
    #[error("job payload is unusable: {0}")]
    Payload(String),

    /// The row this job is about has gone. Terminal.
    #[error("{subject} no longer exists")]
    Missing {
        /// What was being looked for, e.g. `"the content row"`.
        subject: &'static str,
    },

    /// The work was already done, or the row moved to a state this job cannot act on.
    ///
    /// Terminal, but the runtime records it as completed with a `skipped` reason, not a failure.
    #[error("nothing to do: {reason}")]
    Skipped {
        /// Why there was nothing to do.
        reason: String,
    },

    /// The work is not ready yet and the job should come back later.
    ///
    /// Retriable, no refund, carries its own delay. Used for a post scheduled in the future
    /// (publishing early cannot be undone) and a platform still transcoding past the poll budget.
    #[error("not yet: {reason}")]
    Deferred {
        /// What is being waited for.
        reason: String,
        /// How long to wait before claiming again.
        retry_in: std::time::Duration,
    },

    /// The lease expired or was taken. **Not reported to the queue.** See the module docs.
    #[error("the lease on this job was lost")]
    LeaseLost,
}

// A storage key that will not build is a terminal storage failure, as `StorageError::Key` models
// it; this lets `?` work on `StorageKey::new`.
impl From<looptake_storage::KeyError> for WorkerError {
    fn from(error: looptake_storage::KeyError) -> Self {
        Self::Storage(StorageError::Key(error))
    }
}

impl WorkerError {
    /// A terminal payload complaint.
    pub fn payload(detail: impl std::fmt::Display) -> Self {
        Self::Payload(detail.to_string())
    }

    /// "There was nothing left to do", which completes the job rather than failing it.
    pub fn skipped(reason: impl std::fmt::Display) -> Self {
        Self::Skipped {
            reason: reason.to_string(),
        }
    }

    /// "Come back in `retry_in`."
    pub fn deferred(reason: impl std::fmt::Display, retry_in: std::time::Duration) -> Self {
        Self::Deferred {
            reason: reason.to_string(),
            retry_in,
        }
    }

    /// Whether putting the job back on the queue could plausibly help.
    ///
    /// Exhaustive on purpose; see the module docs.
    #[must_use]
    pub fn is_retriable(&self) -> bool {
        match self {
            Self::Provider(err) => err.is_retriable(),
            Self::Database(err) => err.is_retriable(),
            Self::Agent(err) => err.is_retriable(),
            // Only "the backend said no right now" is retried; a bad key or an oversize object
            // fails identically next time.
            Self::Storage(err) => matches!(
                err,
                StorageError::Backend(_) | StorageError::Presign(_) | StorageError::NotFound { .. }
            ),
            // "Not yet" comes back by definition. Render failures (bad deck, font, missing
            // `ffmpeg`) fail the same way on every attempt, so they are buried.
            Self::Deferred { .. } => true,
            Self::Render(_)
            | Self::Transition(_)
            | Self::Payload(_)
            | Self::Missing { .. }
            | Self::Skipped { .. }
            | Self::LeaseLost => false,
        }
    }

    /// Whether the usage held before this job started must be released.
    ///
    /// The complement of [`Self::is_retriable`], except [`Self::Skipped`]: the work was done, so
    /// refunding would give a free render on every reclaim.
    #[must_use]
    pub fn releases_usage(&self) -> bool {
        !self.is_retriable() && !matches!(self, Self::Skipped { .. } | Self::LeaseLost)
    }

    /// Whether the runtime should drop the job without telling the queue anything.
    #[must_use]
    pub const fn abandons_job(&self) -> bool {
        matches!(self, Self::LeaseLost)
    }

    /// Whether this outcome completes the job rather than failing it.
    #[must_use]
    pub const fn completes_job(&self) -> bool {
        matches!(self, Self::Skipped { .. })
    }

    /// The provider's own wait hint (`Retry-After`), when the failure carries one. Honoured over
    /// our own backoff.
    #[must_use]
    pub fn retry_after(&self) -> Option<std::time::Duration> {
        match self {
            // The agent wraps a provider failure without changing what it means, so both arms
            // ask the same question of the same value.
            Self::Provider(err) | Self::Agent(AgentError::Provider(err)) => err.retry_after(),
            Self::Deferred { retry_in, .. } => Some(*retry_in),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn retrying_and_refunding_are_complements_except_where_nothing_was_lost() {
        // Refund on terminal failure, except when no work was owed: already done, or not ours.
        let cases: Vec<WorkerError> = vec![
            WorkerError::Provider(ProviderError::Timeout {
                provider: "anthropic",
                timeout: Duration::from_secs(5),
            }),
            WorkerError::Provider(ProviderError::ContentRefused {
                provider: "tiktok",
                reason: "policy".to_owned(),
            }),
            WorkerError::payload("not json"),
            WorkerError::Missing {
                subject: "the content row",
            },
        ];
        for error in cases {
            assert_ne!(
                error.is_retriable(),
                error.releases_usage(),
                "{error:?} must be exactly one of retriable / refundable"
            );
        }

        let skipped = WorkerError::skipped("already published");
        assert!(!skipped.is_retriable());
        assert!(
            !skipped.releases_usage(),
            "a job that was already done bought something; refunding it mints free renders"
        );
        assert!(skipped.completes_job());
    }

    #[test]
    fn a_lost_lease_is_never_reported_to_the_queue() {
        // Reporting it would move a row another worker now owns and reset its backoff.
        let lost = WorkerError::LeaseLost;
        assert!(lost.abandons_job());
        assert!(!lost.is_retriable());
        assert!(!lost.releases_usage());
        assert!(!lost.completes_job());
    }

    #[test]
    fn a_rate_limit_hint_survives_the_wrapping() {
        // Losing the hint means backing off on our own schedule and getting throttled again.
        let error = WorkerError::Provider(ProviderError::RateLimited {
            provider: "tiktok",
            retry_after: Some(Duration::from_secs(30)),
            message: String::new(),
        });
        assert_eq!(error.retry_after(), Some(Duration::from_secs(30)));
        assert!(error.is_retriable());

        let through_agent = WorkerError::Agent(AgentError::Provider(ProviderError::RateLimited {
            provider: "anthropic",
            retry_after: Some(Duration::from_secs(7)),
            message: String::new(),
        }));
        assert_eq!(through_agent.retry_after(), Some(Duration::from_secs(7)));
    }

    #[test]
    fn a_missing_ffmpeg_is_buried_rather_than_retried() {
        // Looks transient but is a deploy problem; retries only delay the fix.
        let error = WorkerError::Render(RenderError::Encode(looptake_render::EncodeError::Spawn {
            binary: "ffmpeg".to_owned(),
            reason: "No such file or directory".to_owned(),
        }));
        assert!(!error.is_retriable());
        assert!(error.releases_usage());
    }
}
