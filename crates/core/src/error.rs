//! One place that decides what the outside world learns from a failure.
//!
//! Status and body depend on the error KIND, never on the cause. Failures a caller must not tell
//! apart ("no such workspace" vs "not your workspace") map to one response built here, so call
//! sites cannot leak a tenant enumeration oracle. [`ApiErrorType`] is the whole public taxonomy:
//! ten variants; detail goes in `message`, which clients never parse.

use crate::brand::BrandError;
use crate::deck::DeckError;
use crate::format::UnknownFormat;
use crate::ids::IdParseError;
use crate::platform::{PlatformViolation, UnknownPlatform};
use crate::schedule::CadenceError;
use crate::scope::ScopeParseError;
use crate::state::IllegalTransition;
use crate::usage::OverLimit;

/// The ten error types the public API is allowed to emit.
///
/// The wire strings and status mapping are a compatibility surface: the SDK, CLI and MCP server
/// all branch on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, strum::EnumIter)]
pub enum ApiErrorType {
    /// The request was understood and is wrong: a missing field, a malformed id, an invalid deck,
    /// a caption too long for its platform.
    InvalidInput,

    /// **Every** authentication failure, collapsed into one.
    ///
    /// Missing, malformed, unknown or revoked key, expired session, wrong password, wrong TOTP code:
    /// all render with the same status and message, so an attacker cannot tell real keys or accounts
    /// apart. The cause is logged. It is never returned.
    Unauthorized,

    /// The caller authenticated and the key lacks the scope for this route.
    ///
    /// Safe to distinguish from [`Self::Unauthorized`]: the caller already holds a valid key, and
    /// this reveals nothing `GET /me` does not.
    ForbiddenScope,

    /// Billing is on and no owner of the team has verified their email address, so paid work
    /// (Lab runs, production stages, apps, videos) cannot start. `403`.
    EmailUnverified,

    /// The resource does not exist, **or** exists and belongs to another tenant.
    ///
    /// One variant so an attacker cannot enumerate which ids are real.
    NotFound,

    /// The request contradicts the current state: cancelling a post that already published,
    /// re-launching a launched automation, replaying an idempotency key with a different body.
    Conflict,

    /// The plan's usage for the period cannot cover the job, or a spend cap would be passed.
    /// `402`. Nothing was reserved. The way on: the team's own keys, a higher plan, or the next
    /// period.
    UsageLimitReached,

    /// An abuse limit is exhausted — turbo posts, content pieces, accounts, workspaces. `429`.
    QuotaExceeded,

    /// The sliding-window rate limit for this key and route is full. `429`.
    ///
    /// Same status as [`Self::QuotaExceeded`] but a different type: this one clears after a wait,
    /// the other only next month, so a client must not retry that one on `Retry-After`.
    RateLimited,

    /// Anything unexpected. The cause is logged, never returned.
    InternalError,
}

impl ApiErrorType {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::InvalidInput,
        Self::Unauthorized,
        Self::ForbiddenScope,
        Self::EmailUnverified,
        Self::NotFound,
        Self::Conflict,
        Self::UsageLimitReached,
        Self::QuotaExceeded,
        Self::RateLimited,
        Self::InternalError,
    ];

    /// The wire string, as it appears in `{"error": {"type": …}}`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid_input",
            Self::Unauthorized => "unauthorized",
            Self::ForbiddenScope => "forbidden_scope",
            Self::EmailUnverified => "email_unverified",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::UsageLimitReached => "usage_limit_reached",
            Self::QuotaExceeded => "quota_exceeded",
            Self::RateLimited => "rate_limited",
            Self::InternalError => "internal_error",
        }
    }

    /// The HTTP status this type renders as.
    #[must_use]
    pub const fn status(self) -> u16 {
        match self {
            Self::InvalidInput => 400,
            Self::Unauthorized => 401,
            Self::UsageLimitReached => 402,
            Self::ForbiddenScope | Self::EmailUnverified => 403,
            Self::NotFound => 404,
            Self::Conflict => 409,
            Self::QuotaExceeded | Self::RateLimited => 429,
            Self::InternalError => 500,
        }
    }

    /// The message used when the caller supplies none.
    ///
    /// [`Self::Unauthorized`] and [`Self::NotFound`] must stay vague.
    #[must_use]
    pub const fn default_message(self) -> &'static str {
        match self {
            Self::InvalidInput => "The request body or query is not valid.",
            Self::Unauthorized => {
                "Authentication failed. The API takes a key as `Authorization: Bearer lt_live_...`. \
                 See https://looptake.com/developers/docs/authentication.md"
            }
            Self::ForbiddenScope => "This API key does not have the scope required for that.",
            Self::EmailUnverified => {
                "Verify the team owner's email address to start paid work. Open the link in the \
                 verification email, or send a new one from the app."
            }
            Self::NotFound => "That does not exist.",
            Self::Conflict => "That conflicts with the current state of the resource.",
            Self::UsageLimitReached => {
                "This period's credits cannot cover that. Use your own provider keys, upgrade, or \
                 wait for the reset."
            }
            Self::QuotaExceeded => "The monthly limit for that has been reached.",
            Self::RateLimited => "Too many requests. Try again shortly.",
            Self::InternalError => "Something went wrong on our side.",
        }
    }

    /// Whether a client is expected to retry after waiting.
    ///
    /// Only the two throttles. Retrying `usage_limit_reached` loops until the period resets.
    #[must_use]
    pub const fn is_retriable(self) -> bool {
        matches!(self, Self::RateLimited | Self::InternalError)
    }
}

impl std::fmt::Display for ApiErrorType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the ten error types.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known API error type")]
pub struct UnknownApiErrorType(pub String);

impl std::str::FromStr for ApiErrorType {
    type Err = UnknownApiErrorType;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.as_str() == s)
            .ok_or_else(|| UnknownApiErrorType(s.chars().take(64).collect()))
    }
}

impl serde::Serialize for ApiErrorType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ApiErrorType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

/// Everything the domain layer can fail with.
///
/// Only domain failures; no I/O variant, as this crate does no I/O. [`CoreError::api_error_type`]
/// is the single mapping to the public taxonomy, shared by the API, CLI and worker.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CoreError {
    /// A typed id was not a UUID.
    #[error(transparent)]
    Id(#[from] IdParseError),

    /// An API key or request asked for a scope that does not exist.
    #[error(transparent)]
    Scope(#[from] ScopeParseError),

    /// A `format` field named something that is not one of the eighteen.
    #[error(transparent)]
    Format(#[from] UnknownFormat),

    /// A `platform` field that names no known platform.
    #[error(transparent)]
    Platform(#[from] UnknownPlatform),

    /// A post would violate a platform's publishing rules.
    #[error(transparent)]
    Publishing(#[from] PlatformViolation),

    /// A deck failed validation and must not reach the renderer.
    #[error(transparent)]
    Deck(#[from] DeckError),

    /// A cadence could not be expanded into concrete instants.
    #[error(transparent)]
    Cadence(#[from] CadenceError),

    /// A brand context is missing something the generation pipeline requires.
    #[error(transparent)]
    Brand(#[from] BrandError),

    /// The period's usage, or a spend cap, cannot cover this job.
    #[error(transparent)]
    Usage(#[from] OverLimit),

    /// A state machine refused a transition.
    #[error(transparent)]
    Transition(#[from] IllegalTransition),

    /// An invariant with no richer type of its own. The message is a fixed string chosen by the
    /// caller, never interpolated from caller-supplied data.
    #[error("{0}")]
    Invalid(&'static str),
}

impl CoreError {
    /// The one mapping from a domain failure to the public taxonomy.
    ///
    /// No variant maps to [`ApiErrorType::Unauthorized`] or [`ApiErrorType::NotFound`]:
    /// authentication and existence are decided at the edge, where the tenant is known.
    #[must_use]
    pub const fn api_error_type(&self) -> ApiErrorType {
        match self {
            Self::Id(_)
            | Self::Scope(_)
            | Self::Format(_)
            | Self::Platform(_)
            | Self::Publishing(_)
            | Self::Deck(_)
            | Self::Cadence(_)
            | Self::Brand(_)
            | Self::Invalid(_) => ApiErrorType::InvalidInput,

            Self::Usage(_) => ApiErrorType::UsageLimitReached,

            // A refused transition means "not in a state where that is possible": 409, never 400.
            Self::Transition(_) => ApiErrorType::Conflict,
        }
    }

    /// The HTTP status this failure renders as.
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.api_error_type().status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;
    use strum::IntoEnumIterator as _;

    #[test]
    fn there_are_exactly_ten_error_types() {
        // An eleventh type breaks every SDK that matches on the string; adding one must fail this
        // first.
        assert_eq!(ApiErrorType::iter().count(), 10);
        assert_eq!(ApiErrorType::ALL.len(), 10);
        let iterated: Vec<ApiErrorType> = ApiErrorType::iter().collect();
        assert_eq!(
            iterated,
            ApiErrorType::ALL.to_vec(),
            "ALL must stay in sync with EnumIter"
        );
    }

    #[test]
    fn the_status_mapping_is_the_one_in_the_spec() {
        assert_eq!(ApiErrorType::InvalidInput.status(), 400);
        assert_eq!(ApiErrorType::Unauthorized.status(), 401);
        assert_eq!(ApiErrorType::UsageLimitReached.status(), 402);
        assert_eq!(ApiErrorType::ForbiddenScope.status(), 403);
        assert_eq!(ApiErrorType::EmailUnverified.status(), 403);
        assert_eq!(ApiErrorType::NotFound.status(), 404);
        assert_eq!(ApiErrorType::Conflict.status(), 409);
        assert_eq!(ApiErrorType::QuotaExceeded.status(), 429);
        assert_eq!(ApiErrorType::RateLimited.status(), 429);
        assert_eq!(ApiErrorType::InternalError.status(), 500);
    }

    #[test]
    fn the_wire_strings_are_the_ones_in_the_spec() {
        let wire: Vec<&str> = ApiErrorType::ALL.iter().map(|t| t.as_str()).collect();
        assert_eq!(
            wire,
            vec![
                "invalid_input",
                "unauthorized",
                "forbidden_scope",
                "email_unverified",
                "not_found",
                "conflict",
                "usage_limit_reached",
                "quota_exceeded",
                "rate_limited",
                "internal_error",
            ]
        );
    }

    #[test]
    fn wire_strings_round_trip_through_serde_and_from_str() {
        for kind in ApiErrorType::ALL {
            let json = serde_json::to_string(&kind).expect("serialise");
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
            let back: ApiErrorType = serde_json::from_str(&json).expect("deserialise");
            assert_eq!(kind, back);
            assert_eq!(ApiErrorType::from_str(kind.as_str()).expect("parse"), kind);
        }
    }

    #[test]
    fn an_unknown_error_type_is_rejected_rather_than_defaulted() {
        // Defaulting to `internal_error` would hide a typo in a client's mock server.
        assert!(ApiErrorType::from_str("teapot").is_err());
        assert!(serde_json::from_str::<ApiErrorType>("\"invalid-input\"").is_err());
    }

    #[test]
    fn every_wire_string_is_distinct() {
        let mut wire: Vec<&str> = ApiErrorType::ALL.iter().map(|t| t.as_str()).collect();
        wire.sort_unstable();
        let before = wire.len();
        wire.dedup();
        assert_eq!(
            before,
            wire.len(),
            "two error types share a wire string: {wire:?}"
        );
    }

    #[test]
    fn authentication_failures_reveal_nothing_about_the_credential() {
        // Unknown key, revoked key, expired session and wrong password all arrive here, so the
        // message must not describe any of them.
        let message = ApiErrorType::Unauthorized.default_message().to_lowercase();
        for leak in [
            "unknown",
            "revoked",
            "expired",
            "not found",
            "no such",
            "password",
        ] {
            assert!(!message.contains(leak), "must not say {leak:?}: {message}");
        }
    }

    #[test]
    fn a_missing_resource_and_someone_elses_resource_look_the_same() {
        // Pins the message so nobody makes it descriptive later.
        let message = ApiErrorType::NotFound.default_message().to_lowercase();
        assert!(!message.contains("permission"), "{message}");
        assert!(!message.contains("access"), "{message}");
    }

    #[test]
    fn internal_errors_reveal_nothing() {
        let message = ApiErrorType::InternalError.default_message();
        assert!(!message.contains("sqlx"), "{message}");
        assert!(!message.contains('/'), "{message}");
    }

    #[test]
    fn only_the_genuinely_transient_failures_are_marked_retriable() {
        // An SDK that retries `usage_limit_reached` turns one refusal into a hot loop.
        assert!(ApiErrorType::RateLimited.is_retriable());
        assert!(ApiErrorType::InternalError.is_retriable());
        for kind in [
            ApiErrorType::InvalidInput,
            ApiErrorType::Unauthorized,
            ApiErrorType::ForbiddenScope,
            ApiErrorType::EmailUnverified,
            ApiErrorType::NotFound,
            ApiErrorType::Conflict,
            ApiErrorType::UsageLimitReached,
            ApiErrorType::QuotaExceeded,
        ] {
            assert!(!kind.is_retriable(), "{kind} must not be retried blindly");
        }
    }

    #[test]
    fn a_refused_transition_is_a_conflict_and_never_a_bad_request() {
        // The request was well formed and arrived too late: 409, which the CLI retry logic keys off.
        let err = CoreError::Transition(IllegalTransition {
            machine: "PostStatus",
            from: "posted",
            to: "cancelled",
        });
        assert_eq!(err.api_error_type(), ApiErrorType::Conflict);
        assert_eq!(err.status(), 409);
    }

    #[test]
    fn running_out_of_usage_is_402_not_403() {
        // 403 sends the customer to an admin who cannot help; 402 sends them to billing.
        let err = CoreError::Usage(OverLimit {
            ceiling: crate::usage::Ceiling::Budget,
            needed: 10,
            left: 3,
        });
        assert_eq!(err.api_error_type(), ApiErrorType::UsageLimitReached);
        assert_eq!(err.status(), 402);
    }

    #[test]
    fn a_malformed_id_is_the_callers_problem() {
        let bad_id = "nope"
            .parse::<crate::ids::TeamId>()
            .expect_err("must reject");
        assert_eq!(
            CoreError::from(bad_id).api_error_type(),
            ApiErrorType::InvalidInput
        );
    }

    #[test]
    fn no_domain_error_can_produce_a_401_or_a_404() {
        // A domain type that could produce a 401 could be tricked into producing one from a request body.
        let samples = [
            CoreError::Invalid("x"),
            CoreError::Usage(OverLimit {
                ceiling: crate::usage::Ceiling::WorkspaceCap,
                needed: 1,
                left: 0,
            }),
            CoreError::Transition(IllegalTransition {
                machine: "PostStatus",
                from: "posted",
                to: "draft",
            }),
        ];
        for error in samples {
            let kind = error.api_error_type();
            assert_ne!(kind, ApiErrorType::Unauthorized, "{error}");
            assert_ne!(kind, ApiErrorType::NotFound, "{error}");
        }
    }
}
