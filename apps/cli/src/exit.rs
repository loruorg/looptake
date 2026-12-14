//! Exit codes, and the single mapping from an API error type to one.
//!
//! The exit code is part of the contract, so scripts can branch without parsing prose. The table
//! must match the npm CLI (`packages/cli/src/exit.mjs`) exactly; a test walks every
//! [`ApiErrorType`] so a new error type cannot quietly collapse to 1.

use looptake_core::ApiErrorType;
use serde_json::{Value, json};

/// The nine outcomes a caller can branch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Exit {
    /// The command did what it said.
    Ok,
    /// Anything else: a 500, a network error, or a job that finished in a failed state.
    Failure,
    /// The command line was wrong, or the API rejected the input.
    Usage,
    /// No key, a rejected key, a key without the scope, or a team owner whose email is not
    /// verified.
    Auth,
    /// The id does not exist inside this team.
    NotFound,
    /// The resource is not in a state that allows the call.
    Conflict,
    /// The plan's usage cannot cover the job. Nothing was reserved and nothing was queued.
    UsageLimit,
    /// A monthly quota. Retrying will not clear it.
    Quota,
    /// After `Retry-After` was respected. Retrying later will clear it.
    RateLimited,
    /// `--wait` gave up. The job is still running.
    Timeout,
}

impl Exit {
    /// Every code, in numeric order. `--help` prints this table and the tests walk it.
    pub const ALL: [Self; 10] = [
        Self::Ok,
        Self::Failure,
        Self::Usage,
        Self::Auth,
        Self::NotFound,
        Self::Conflict,
        Self::UsageLimit,
        Self::Quota,
        Self::RateLimited,
        Self::Timeout,
    ];

    /// The number the process exits with.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Ok => 0,
            Self::Failure => 1,
            Self::Usage => 2,
            Self::Auth => 3,
            Self::NotFound => 4,
            Self::Conflict => 5,
            Self::UsageLimit => 6,
            Self::Quota => 7,
            Self::RateLimited => 8,
            // 9, because 8 is `rate_limited`. Nothing failed: we stopped watching, and the job is
            // still running.
            Self::Timeout => 9,
        }
    }

    /// The short name used in `--help` and in the README table.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ok => "success",
            Self::Failure => "failure",
            Self::Usage => "usage",
            Self::Auth => "auth",
            Self::NotFound => "not found",
            Self::Conflict => "conflict",
            Self::UsageLimit => "usage limit reached",
            Self::Quota => "quota exceeded",
            Self::RateLimited => "rate limited",
            Self::Timeout => "timeout",
        }
    }

    /// What the code means, in the words the npm CLI already prints.
    #[must_use]
    pub const fn meaning(self) -> &'static str {
        match self {
            Self::Ok => {
                "The command did what it said. With --wait, the job reached a terminal state that is not a failure."
            }
            Self::Failure => {
                "Anything else: a 500, a network error, or a job that finished in a failed state."
            }
            Self::Usage => {
                "The command line was wrong, or the API rejected the input (400 invalid_input)."
            }
            Self::Auth => {
                "No key, a rejected key (401), a key without the scope (403 forbidden_scope), or a team owner whose email is not verified (403 email_unverified)."
            }
            Self::NotFound => "404 not_found. The id does not exist inside this team.",
            Self::Conflict => "409 conflict. The resource is not in a state that allows the call.",
            Self::UsageLimit => {
                "402 usage_limit_reached. Nothing was reserved and nothing was queued."
            }
            Self::Quota => "429 quota_exceeded. A monthly quota, which retrying will not clear.",
            Self::RateLimited => {
                "429 rate_limited, after Retry-After was respected. Retrying later will clear it."
            }
            Self::Timeout => {
                "--wait gave up before the job reached a terminal state. The job is still running."
            }
        }
    }
}

/// One exit code per error type.
///
/// `quota_exceeded` (7) and `rate_limited` (8) are both HTTP 429 but differ: a monthly quota
/// never clears on retry, a burst does. `forbidden_scope` and `email_unverified` share 3 with
/// `unauthorized`: a person has to act before a retry can work. A `match`, so a new
/// [`ApiErrorType`] fails to compile here.
#[must_use]
pub const fn exit_for(kind: ApiErrorType) -> Exit {
    match kind {
        ApiErrorType::InvalidInput => Exit::Usage,
        ApiErrorType::Unauthorized
        | ApiErrorType::ForbiddenScope
        | ApiErrorType::EmailUnverified => Exit::Auth,
        ApiErrorType::NotFound => Exit::NotFound,
        ApiErrorType::Conflict => Exit::Conflict,
        ApiErrorType::UsageLimitReached => Exit::UsageLimit,
        ApiErrorType::QuotaExceeded => Exit::Quota,
        ApiErrorType::RateLimited => Exit::RateLimited,
        ApiErrorType::InternalError => Exit::Failure,
    }
}

/// Every failure the CLI reports, whether it came from the API or from the argument parser.
///
/// It always carries an envelope in the API's shape, so `--json` prints the same
/// `{"success":false,"error":{"type","message"}}` whether or not the request was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct CliError {
    /// The wire type an agent branches on.
    pub kind: ApiErrorType,
    /// Human text. Never parsed.
    pub message: String,
    /// The process exit code. Usually [`exit_for`], but `--wait` timeouts are 9 with an
    /// `internal_error` type, because the job did not fail — we stopped watching.
    pub exit: Exit,
    /// The HTTP status, when there was one.
    pub status: Option<u16>,
    /// One line of "what to do about it", printed dim under the error.
    pub hint: Option<String>,
    /// The server's own envelope, when it sent one. Kept verbatim, as it may carry fields this
    /// CLI does not know.
    ///
    /// Boxed because a `preserve_order` `Value` is wide and this is the `Err` of most results.
    pub envelope: Option<Box<Value>>,
}

impl CliError {
    /// An error whose exit code follows from its type.
    pub fn new(kind: ApiErrorType, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            exit: exit_for(kind),
            status: None,
            hint: None,
            envelope: None,
        }
    }

    /// Attach the "what now" line.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Attach the server's envelope and status.
    #[must_use]
    pub fn with_response(mut self, status: u16, envelope: Option<Value>) -> Self {
        self.status = Some(status);
        self.envelope = envelope.map(Box::new);
        self
    }

    /// Override the exit code. Only for the two cases where the type does not decide it.
    #[must_use]
    pub const fn with_exit(mut self, exit: Exit) -> Self {
        self.exit = exit;
        self
    }

    /// A wrong command line: unknown flag, missing argument, a local rule the API would reject.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ApiErrorType::InvalidInput, message)
    }

    /// No key, or a key the API refused.
    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(ApiErrorType::Unauthorized, message)
    }

    /// `--wait` gave up. `internal_error` with exit 9: the job is still running, so it is
    /// neither a failure nor a success.
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(ApiErrorType::InternalError, message).with_exit(Exit::Timeout)
    }

    /// Anything else that went wrong on this side of the wire.
    pub fn failure(message: impl Into<String>) -> Self {
        Self::new(ApiErrorType::InternalError, message)
    }

    /// The envelope to print under `--json`: the server's if there is one, otherwise ours in the
    /// same shape.
    #[must_use]
    pub fn envelope(&self) -> Value {
        self.envelope.as_deref().cloned().unwrap_or_else(|| {
            json!({
                "success": false,
                "error": { "type": self.kind.as_str(), "message": self.message },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_are_the_npm_clis_codes() {
        // Must match packages/cli/src/exit.mjs, so this list is copied, not derived.
        assert_eq!(Exit::Ok.code(), 0);
        assert_eq!(Exit::Failure.code(), 1);
        assert_eq!(Exit::Usage.code(), 2);
        assert_eq!(Exit::Auth.code(), 3);
        assert_eq!(Exit::NotFound.code(), 4);
        assert_eq!(Exit::Conflict.code(), 5);
        assert_eq!(Exit::UsageLimit.code(), 6);
        // 7 will not clear on a retry, 8 will.
        assert_eq!(Exit::Quota.code(), 7);
        assert_eq!(Exit::RateLimited.code(), 8);
        assert_eq!(Exit::Timeout.code(), 9);
    }

    #[test]
    fn every_error_type_maps_to_the_same_code_as_the_npm_cli() {
        let expected = [
            (ApiErrorType::InvalidInput, 2),
            (ApiErrorType::Unauthorized, 3),
            (ApiErrorType::ForbiddenScope, 3),
            (ApiErrorType::EmailUnverified, 3),
            (ApiErrorType::NotFound, 4),
            (ApiErrorType::Conflict, 5),
            (ApiErrorType::UsageLimitReached, 6),
            (ApiErrorType::QuotaExceeded, 7),
            (ApiErrorType::RateLimited, 8),
            (ApiErrorType::InternalError, 1),
        ];
        assert_eq!(
            expected.len(),
            ApiErrorType::ALL.len(),
            "an error type gained a variant with no exit code"
        );
        for (kind, code) in expected {
            assert_eq!(exit_for(kind).code(), code, "{kind}");
        }
    }

    #[test]
    fn codes_are_distinct_so_a_caller_can_branch_on_them() {
        let mut codes: Vec<i32> = Exit::ALL.iter().map(|e| e.code()).collect();
        codes.sort_unstable();
        let before = codes.len();
        codes.dedup();
        assert_eq!(before, codes.len(), "two outcomes share an exit code");
    }

    #[test]
    fn an_error_without_a_server_envelope_still_prints_one() {
        let err = CliError::usage("--count must be at most 10");
        let envelope = err.envelope();
        assert_eq!(envelope["success"], json!(false));
        assert_eq!(envelope["error"]["type"], json!("invalid_input"));
        assert_eq!(err.exit, Exit::Usage);
    }

    #[test]
    fn a_server_envelope_is_forwarded_verbatim() {
        // The server may send fields this CLI does not know; re-encoding would drop them.
        let server = json!({
            "success": false,
            "error": { "type": "rate_limited", "message": "slow down", "retryAfter": 42 },
        });
        let err = CliError::new(ApiErrorType::RateLimited, "slow down")
            .with_response(429, Some(server.clone()));
        assert_eq!(err.envelope(), server);
        assert_eq!(err.exit, Exit::RateLimited);
    }

    #[test]
    fn a_wait_timeout_is_nine_and_not_one() {
        // The job is still running: exit 1 would tell CI the render failed.
        let err = CliError::timeout("gave up waiting after 3 polls");
        assert_eq!(err.exit, Exit::Timeout);
        assert_eq!(err.exit.code(), 9);
        assert_eq!(err.kind, ApiErrorType::InternalError);
    }

    #[test]
    fn a_quota_and_a_burst_are_different_codes() {
        // Both are HTTP 429 but call for opposite actions: a quota never clears, a burst does.
        assert_ne!(
            exit_for(ApiErrorType::QuotaExceeded),
            exit_for(ApiErrorType::RateLimited)
        );
        assert_eq!(exit_for(ApiErrorType::UsageLimitReached).code(), 6);
        assert_eq!(exit_for(ApiErrorType::QuotaExceeded).code(), 7);
        assert_eq!(exit_for(ApiErrorType::RateLimited).code(), 8);
    }
}
