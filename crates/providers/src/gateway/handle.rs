//! A job reference that names the connection that owns it.
//!
//! A job is stored before its first poll, and polled until it ends on the connection that
//! accepted it: polling another provider would ask about a job it never saw. The stored string
//! is `gw1:<connection id>:<provider's reference>`. A string without the prefix is a job from
//! before the router, which `OpenRouter` ran.

use std::fmt;

use looptake_core::ConnectionId;

use crate::video::ProviderJobId;

const PREFIX: &str = "gw1:";

/// Where a job lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobHandle {
    /// A job the router started.
    On {
        connection: ConnectionId,
        /// The adapter's reference. Opaque to everyone else.
        job: String,
    },
    /// A job from before the router: an `OpenRouter` id.
    Legacy(String),
}

impl JobHandle {
    /// A job `connection` accepted.
    #[must_use]
    pub fn on(connection: ConnectionId, job: impl Into<String>) -> Self {
        Self::On {
            connection,
            job: job.into(),
        }
    }

    /// Read a stored reference. Infallible: anything that is not ours is a legacy id.
    #[must_use]
    pub fn parse(stored: &str) -> Self {
        stored
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once(':'))
            .and_then(|(id, job)| {
                let connection = id.parse::<ConnectionId>().ok()?;
                (!job.is_empty()).then(|| Self::on(connection, job))
            })
            .unwrap_or_else(|| Self::Legacy(stored.to_owned()))
    }

    /// The provider's reference.
    #[must_use]
    pub fn job(&self) -> &str {
        match self {
            Self::On { job, .. } | Self::Legacy(job) => job,
        }
    }

    /// As a [`ProviderJobId`], for the rows that store one.
    #[must_use]
    pub fn to_job_id(&self) -> ProviderJobId {
        ProviderJobId::new(self.to_string())
    }
}

impl fmt::Display for JobHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::On { connection, job } => write!(f, "{PREFIX}{connection}:{job}"),
            Self::Legacy(job) => f.write_str(job),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn a_handle_round_trips_with_colons_in_the_job() {
        let connection = ConnectionId::from_uuid(Uuid::from_u128(42));
        let handle = JobHandle::on(connection, "fal-ai/veo3.1:req-1");
        let stored = handle.to_string();
        assert!(stored.starts_with("gw1:00000000-0000-0000-0000-00000000002a:"));
        assert_eq!(JobHandle::parse(&stored), handle);
        assert_eq!(handle.job(), "fal-ai/veo3.1:req-1");
    }

    #[test]
    fn an_id_from_before_the_router_is_legacy() {
        assert_eq!(
            JobHandle::parse("gen-vid-123"),
            JobHandle::Legacy("gen-vid-123".to_owned())
        );
        assert_eq!(
            JobHandle::parse("gw1:not-a-uuid:x"),
            JobHandle::Legacy("gw1:not-a-uuid:x".to_owned())
        );
        let connection = ConnectionId::from_uuid(Uuid::from_u128(1));
        assert!(matches!(
            JobHandle::parse(&format!("gw1:{connection}:")),
            JobHandle::Legacy(_)
        ));
    }
}
