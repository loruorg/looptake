//! One error type for the database layer, and the mapping that decides what callers learn.
//!
//! Classified once here, so `apps/api` maps a `DbError` to a status without matching SQLSTATEs and
//! `apps/worker` decides retries from the same data. A missing row and another tenant's row are both
//! [`DbError::NotFound`]: RLS makes them the same result, and the API must answer them identically.

use looptake_core::{
    ApiErrorType, BrandError, CadenceError, CoreError, DeckError, IllegalTransition, OverLimit,
};

/// The result type every repository function returns.
pub type Result<T> = std::result::Result<T, DbError>;

/// Everything `looptake-db` can fail with.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// No row matched. Covers "does not exist" and "exists but is another tenant's" — see the
    /// module docs.
    #[error("not found")]
    NotFound,

    /// A uniqueness or exclusion constraint refused the write. Carries the constraint name so the
    /// API can turn "which unique index" into a caller-facing message without a second query.
    #[error("conflict on {constraint}")]
    Conflict {
        /// The Postgres constraint name, e.g. `post_targets_unique`.
        constraint: String,
    },

    /// A CHECK constraint or a foreign key refused the write. This is a bug on our side almost
    /// every time: the domain types in `looptake-core` are supposed to have refused it first, and
    /// the constraint is the backstop that proves they did not.
    #[error("invalid row: {detail}")]
    InvalidRow {
        /// The constraint name, or the driver's message when there is none.
        detail: String,
    },

    /// [`crate::quotas::consume_quota`] found the counter at its limit. A 429, distinct from
    /// [`Self::Conflict`] and from the plan's usage (a 402).
    #[error("usage limit reached for {metric}")]
    QuotaExhausted {
        /// The counter that refused, e.g. `turbo_posts`.
        metric: &'static str,
    },

    /// Something tried to accept a suggestion the brand-safety review withheld.
    ///
    /// Raised only by [`crate::generations::accept`], the one statement every accept path runs, so no
    /// caller can skip the rule. Carries the rule so the edge renders the right refusal.
    #[error("brand-safety review withheld this suggestion: {rule}")]
    Withheld {
        /// The rule that fired, e.g. `impersonation`.
        rule: looptake_core::SafetyRule,
    },

    /// A statement tried to act on a team other than the transaction's scope (raised by
    /// `looptake_enqueue_job`). Rendered as `not_found`, so it never confirms an id exists.
    #[error("tenant scope mismatch")]
    TenantMismatch,

    /// A column could not be decoded into its domain type (unknown status, malformed deck, retired
    /// scope). Always internal, never a 400: we wrote the row, so a migration or deploy is wrong.
    #[error("cannot decode column `{column}`: {detail}")]
    Decode {
        /// Column name as it appears in the query.
        column: &'static str,
        /// Why the value did not parse.
        detail: String,
    },

    /// A domain invariant in `looptake-core` refused the value.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// The migration runner failed.
    #[error("migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),

    /// Anything else the driver reported: connection lost, timeout, syntax error, deadlock.
    #[error("database error: {0}")]
    Sql(sqlx::Error),
}

impl DbError {
    /// Build a decode failure without importing `std::fmt` at every call site.
    pub fn decode(column: &'static str, detail: impl std::fmt::Display) -> Self {
        Self::Decode {
            column,
            detail: detail.to_string(),
        }
    }

    /// What the API should tell the caller. Total, and shared by API, CLI and worker;
    /// [`Self::is_retriable`] derives from it.
    #[must_use]
    pub fn api_error_type(&self) -> ApiErrorType {
        match self {
            // Same answer for both, on purpose. See the module docs.
            Self::NotFound | Self::TenantMismatch => ApiErrorType::NotFound,
            // The same 409 `ApiError::Withheld` renders, and for its reason: nothing is wrong with
            // the credential and the block is not permanent — regenerating or editing the copy
            // clears it.
            Self::Conflict { .. } | Self::Withheld { .. } => ApiErrorType::Conflict,
            Self::InvalidRow { .. } => ApiErrorType::InvalidInput,
            Self::QuotaExhausted { .. } => ApiErrorType::QuotaExceeded,
            Self::Core(err) => err.api_error_type(),
            // A row we wrote that we can no longer read is our bug, not the caller's.
            Self::Decode { .. } | Self::Migrate(_) => ApiErrorType::InternalError,
            Self::Sql(err) => sql_error_type(err),
        }
    }

    /// Whether retrying could succeed. True for serialisation failures and lost connections; false for
    /// constraint violations.
    #[must_use]
    pub fn is_retriable(&self) -> bool {
        match self {
            Self::Sql(err) => is_transient(err),
            _ => false,
        }
    }
}

/// Classify a driver error by SQLSTATE class: `23` integrity violation, `40` transaction rollback,
/// `08` connection exception. Matching on the class covers codes added later.
fn sql_error_type(err: &sqlx::Error) -> ApiErrorType {
    if matches!(err, sqlx::Error::RowNotFound) {
        return ApiErrorType::NotFound;
    }
    match sqlstate(err).as_deref() {
        Some("23505") => ApiErrorType::Conflict,
        Some(code) if code.starts_with("23") => ApiErrorType::InvalidInput,
        // 42501 is `insufficient_privilege`, which is what `looptake_enqueue_job` raises when the
        // requested team does not match the transaction scope.
        Some("42501") => ApiErrorType::NotFound,
        _ => ApiErrorType::InternalError,
    }
}

/// Whether this driver error is worth another attempt.
fn is_transient(err: &sqlx::Error) -> bool {
    if matches!(err, sqlx::Error::PoolTimedOut | sqlx::Error::Io(_)) {
        return true;
    }
    match sqlstate(err).as_deref() {
        // 40001 serialisation failure, 40P01 deadlock detected. Both mean "one of us has to go
        // first"; the loser retrying is the entire point of the mechanism.
        Some(code) if code.starts_with("40") => true,
        // 08xxx connection exception, 57P01 admin shutdown (a failover).
        Some(code) if code.starts_with("08") => true,
        Some("57P01" | "57P02" | "57P03") => true,
        _ => false,
    }
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

/// Lift the domain errors a repository receives (`IllegalTransition`, `OverLimit`,
/// `BrandError`, ...) straight into [`DbError`], keeping their API error type.
macro_rules! from_core {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl From<$ty> for DbError {
                fn from(err: $ty) -> Self {
                    Self::Core(CoreError::from(err))
                }
            }
        )+
    };
}

from_core!(
    IllegalTransition,
    OverLimit,
    BrandError,
    CadenceError,
    DeckError,
);

impl From<sqlx::Error> for DbError {
    /// Classify at the boundary, so every `?` on a `sqlx` call is classified.
    fn from(err: sqlx::Error) -> Self {
        if matches!(err, sqlx::Error::RowNotFound) {
            return Self::NotFound;
        }
        let Some(db) = err.as_database_error() else {
            return Self::Sql(err);
        };
        let code = db.code().map(std::borrow::Cow::into_owned);
        let constraint = db.constraint().map(str::to_owned);
        match code.as_deref() {
            Some("23505") => Self::Conflict {
                constraint: constraint.unwrap_or_else(|| "unique".to_owned()),
            },
            Some(c) if c.starts_with("23") => Self::InvalidRow {
                detail: constraint.unwrap_or_else(|| db.message().to_owned()),
            },
            Some("42501") => Self::TenantMismatch,
            _ => Self::Sql(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_row_and_another_tenants_row_are_indistinguishable() {
        // The whole point of routing both through `not_found`. If these ever differ, an attacker
        // can ask "does workspace X exist" one id at a time and get an answer.
        assert_eq!(DbError::NotFound.api_error_type(), ApiErrorType::NotFound);
        assert_eq!(
            DbError::TenantMismatch.api_error_type(),
            ApiErrorType::NotFound
        );
        assert_eq!(
            DbError::NotFound.api_error_type().status(),
            DbError::TenantMismatch.api_error_type().status()
        );
    }

    #[test]
    fn a_quota_failure_is_not_a_usage_failure() {
        // Different statuses for different remedies: wait for next month, or change plan.
        let quota = DbError::QuotaExhausted {
            metric: "turbo_posts",
        };
        assert_eq!(quota.api_error_type(), ApiErrorType::QuotaExceeded);
        assert_eq!(quota.api_error_type().status(), 429);
        assert_ne!(quota.api_error_type(), ApiErrorType::UsageLimitReached);
    }

    #[test]
    fn a_row_we_cannot_decode_is_our_fault_not_the_callers() {
        // The row was written by this codebase. A caller who happens to read it did nothing wrong,
        // so answering 400 would blame them for a deploy that changed an enum.
        let err = DbError::decode("status", "unknown state `publishing_v2`");
        assert_eq!(err.api_error_type(), ApiErrorType::InternalError);
        assert_eq!(err.api_error_type().status(), 500);
    }

    #[test]
    fn a_conflict_keeps_the_constraint_name() {
        // `apps/api` turns the constraint into the caller-facing message ("that idempotency key
        // was already used with a different body"). Losing the name here means a second query, or
        // a generic message that helps nobody.
        let err = DbError::Conflict {
            constraint: "idempotency_keys_unique".to_owned(),
        };
        assert_eq!(err.api_error_type(), ApiErrorType::Conflict);
        assert!(err.to_string().contains("idempotency_keys_unique"));
    }

    #[test]
    fn only_transient_failures_are_retriable() {
        // A worker that retries a constraint violation burns all five attempts on a row that will
        // never be accepted, and the dead-letter entry then blames the retry rather than the bug.
        assert!(
            !DbError::Conflict {
                constraint: "x".to_owned()
            }
            .is_retriable()
        );
        assert!(!DbError::NotFound.is_retriable());
        assert!(
            !DbError::QuotaExhausted {
                metric: "content_pieces"
            }
            .is_retriable()
        );
        assert!(!DbError::decode("deck", "bad json").is_retriable());
        assert!(DbError::Sql(sqlx::Error::PoolTimedOut).is_retriable());
    }

    #[test]
    fn row_not_found_from_the_driver_becomes_not_found_not_an_internal_error() {
        // `fetch_one` on an empty result is how a `GET /posts/{id}` for a deleted post arrives.
        // Letting it fall through to `Sql` would answer 500 for the most ordinary 404 in the API.
        let err = DbError::from(sqlx::Error::RowNotFound);
        assert!(matches!(err, DbError::NotFound));
        assert_eq!(err.api_error_type().status(), 404);
    }

    #[test]
    fn a_domain_leaf_error_keeps_its_status_without_being_rewrapped_by_hand() {
        // The failure this prevents: a call site that reaches for `InvalidRow` because the leaf
        // error did not convert, turning a 409 illegal transition into a 400 and a 402
        // usage-limit-reached into a 400 as well.
        let illegal = looptake_core::PostStatus::Posted
            .transition_to(looptake_core::PostStatus::Scheduled)
            .expect_err("posted cannot go back to scheduled");
        let err = DbError::from(illegal);
        assert_eq!(err.api_error_type(), ApiErrorType::Conflict);

        let broke = DbError::from(OverLimit {
            ceiling: looptake_core::Ceiling::Budget,
            needed: 40,
            left: 5,
        });
        assert_eq!(broke.api_error_type(), ApiErrorType::UsageLimitReached);
        assert_eq!(broke.api_error_type().status(), 402);
    }

    #[test]
    fn a_core_invariant_keeps_its_own_status() {
        // `usage_limit_reached` is 402, and it must stay 402 after crossing this layer: the
        // whole reason `CoreError` carries `api_error_type` is so the mapping is not re-decided
        // by whoever wraps it.
        let err = DbError::Core(CoreError::Usage(OverLimit {
            ceiling: looptake_core::Ceiling::TeamCap,
            needed: 10,
            left: 3,
        }));
        assert_eq!(err.api_error_type(), ApiErrorType::UsageLimitReached);
        assert_eq!(err.api_error_type().status(), 402);
    }
}
