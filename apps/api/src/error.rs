//! One place that decides what the outside world learns from a failure.
//!
//! Status and body are a function of the error kind, never of the cause, so failures a caller
//! must not tell apart (e.g. "no such workspace" vs "not your workspace") render identically.
//! The types come from [`looptake_core::ApiErrorType`]; this module adds a message and
//! `Retry-After`. [`ApiError::Unauthorized`] carries no payload, so no credential failure leaks.

use axum::response::{IntoResponse, Response};
use looptake_core::ApiErrorType;
use std::fmt::Write as _;

/// The failure envelope: `{"success": false, "error": {"type", "message"}}`.
///
/// `success` is always serialised, so a client can tell a failure body by shape alone.
#[derive(Debug, serde::Serialize)]
pub struct ErrorBody {
    pub success: bool,
    pub error: ErrorDetail,
}

#[derive(Debug, serde::Serialize)]
pub struct ErrorDetail {
    #[serde(rename = "type")]
    pub kind: ApiErrorType,
    pub message: String,
}

/// Everything the API can fail with.
///
/// Many internal failures map onto [`Self::Internal`], and every credential failure onto
/// [`Self::Unauthorized`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The body or the query failed validation. The reason is a fixed string, never caller data,
    /// so a message cannot echo another tenant's id.
    Invalid(&'static str),

    /// A caption, a duration or a ratio that one of the selected platforms will not accept.
    ///
    /// Rendered from a typed violation (platform, limit, measured count), with no caller text.
    /// A 400 on the request, so the customer finds out before the render is paid for.
    InvalidForPlatform(looptake_core::PlatformViolation),

    /// A body or a query with a name or a value that this endpoint does not take. The message lists
    /// the ones that it takes, which are this API's own, and has nothing the caller sent.
    Takes(String),

    /// Every authentication failure, on both surfaces. See the module docs.
    Unauthorized,

    /// The caller authenticated and the key lacks the scope this route requires.
    ///
    /// Safe to name the scope: the caller has already proved a valid credential.
    ForbiddenScope(looptake_core::Scope),

    /// The caller is a signed-in member whose role does not permit this. Renders as
    /// `forbidden_scope`, because the published taxonomy has no role type.
    ForbiddenRole,

    /// Billing is on and no owner of the team has verified their email address, so paid work cannot
    /// start. See [`crate::extract::Paid`].
    EmailUnverified,

    /// The credential holds the scope and is refused anyway, because of what it is.
    ///
    /// E.g. a workspace-pinned key calling `POST /workspaces/{id}/default`, which would redirect
    /// other workspaces' traffic. Not [`Self::ForbiddenRole`], because a key has no role. Renders
    /// as `forbidden_scope`.
    ForbiddenCredential(&'static str),

    /// The resource does not exist, **or** exists in another tenant. One variant on purpose.
    NotFound,

    /// The request contradicts the current state: cancelling a published post, editing a launched
    /// automation, replaying an idempotency key with a different body.
    Conflict(&'static str),

    /// The brand-safety gate withheld this suggestion, and the caller is trying to accept it.
    ///
    /// A 409, not a 403: regenerating or editing the suggestion clears the block. Carries the rule,
    /// not the finding text, so the body never interpolates row content; the full finding is on
    /// `GET /generations/{id}`.
    Withheld(looptake_core::SafetyRule),

    /// The period's usage, or a spend cap, cannot cover this job. `402`. Nothing is reserved or
    /// queued. `resets_at` is when the period starts again, when the caller knows it.
    OverLimit {
        ceiling: looptake_core::Ceiling,
        resets_at: Option<chrono::DateTime<chrono::Utc>>,
    },

    /// A monthly quota is exhausted. Distinct from [`Self::RateLimited`]: it clears when the month
    /// rolls, so a client retrying on `Retry-After` would retry forever.
    QuotaLimit(&'static str),

    /// The sliding window for this key and endpoint group is full.
    RateLimited { retry_after_secs: u64 },

    /// A file upload refused, with the position of everything wrong in it (`POST /posts/import`).
    ///
    /// An import is all-or-nothing, so the status stays an error and the report rides in the
    /// message. It may interpolate because it echoes no input: only line numbers and fixed or
    /// rendered `ApiError` reasons. Not truncated; the file's row count is already bounded.
    ImportRejected {
        /// Data rows read. Zero when the file could not be read at all.
        rows: usize,
        /// Every row refused, in file order.
        rejected: Vec<RowRejection>,
    },

    /// One step of a Lab plan refused: the step's number (the first is 1) and why. It
    /// interpolates no caller text, only the number and another `ApiError`'s rendered message.
    InvalidStep { step: usize, reason: Box<ApiError> },

    /// One input of a preset run refused: the preset's own input key (data we ship, never the
    /// caller's text) and why.
    InvalidInput {
        input: &'static str,
        reason: &'static str,
    },
    /// A production change its stage rules or limits refuse. The message is fixed text and
    /// numbers from `looptake_core::production`; a stage that is busy or not ready is a conflict.
    Production(looptake_core::production::ProductionError),

    /// A feature this deployment has not configured. `503`, rendered as `internal_error` with
    /// a message saying what is missing.
    Unavailable(&'static str),

    /// Anything unexpected. The cause is logged, never returned.
    Internal,
}

/// One row of an uploaded file, and why it was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowRejection {
    /// 1-based, counting physical lines, so it is the number the customer's editor shows.
    pub line: usize,
    /// What is wrong with it. Either a fixed sentence or another `ApiError`'s rendered message;
    /// never a byte of the file. See [`ApiError::ImportRejected`].
    pub reason: String,
}

/// What a client actually receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub kind: ApiErrorType,
    pub message: String,
    pub retry_after_secs: Option<u64>,
}

impl ApiError {
    /// The failure matrix, in one function.
    #[must_use]
    pub fn render(&self) -> Rendered {
        match self {
            Self::OverLimit { ceiling, resets_at } => Rendered {
                kind: ApiErrorType::UsageLimitReached,
                message: over_limit_message(*ceiling, *resets_at),
                retry_after_secs: None,
            },
            Self::Invalid(reason) => Rendered {
                kind: ApiErrorType::InvalidInput,
                message: (*reason).to_owned(),
                retry_after_secs: None,
            },
            // The platform's own description of what is wrong.
            Self::InvalidForPlatform(violation) => Rendered {
                kind: ApiErrorType::InvalidInput,
                message: violation.to_string(),
                retry_after_secs: None,
            },
            Self::Takes(message) => Rendered {
                kind: ApiErrorType::InvalidInput,
                message: message.clone(),
                retry_after_secs: None,
            },
            // Vague on purpose, and identical for every cause.
            Self::Unauthorized => Rendered {
                kind: ApiErrorType::Unauthorized,
                message: ApiErrorType::Unauthorized.default_message().to_owned(),
                retry_after_secs: None,
            },
            Self::ForbiddenScope(scope) => Rendered {
                kind: ApiErrorType::ForbiddenScope,
                message: format!(
                    "This API key does not carry the `{}` scope.",
                    scope.as_str()
                ),
                retry_after_secs: None,
            },
            Self::ForbiddenRole => Rendered {
                kind: ApiErrorType::ForbiddenScope,
                message: "Your role on this team does not permit that.".to_owned(),
                retry_after_secs: None,
            },
            Self::EmailUnverified => Rendered {
                kind: ApiErrorType::EmailUnverified,
                message: ApiErrorType::EmailUnverified.default_message().to_owned(),
                retry_after_secs: None,
            },
            Self::ForbiddenCredential(reason) => Rendered {
                kind: ApiErrorType::ForbiddenScope,
                message: (*reason).to_owned(),
                retry_after_secs: None,
            },
            Self::NotFound => Rendered {
                kind: ApiErrorType::NotFound,
                message: ApiErrorType::NotFound.default_message().to_owned(),
                retry_after_secs: None,
            },
            Self::Conflict(reason) => Rendered {
                kind: ApiErrorType::Conflict,
                message: (*reason).to_owned(),
                retry_after_secs: None,
            },
            Self::Withheld(rule) => Rendered {
                kind: ApiErrorType::Conflict,
                message: rule.refusal().to_owned(),
                retry_after_secs: None,
            },
            Self::QuotaLimit(what) => Rendered {
                kind: ApiErrorType::QuotaExceeded,
                message: (*what).to_owned(),
                retry_after_secs: None,
            },
            Self::RateLimited { retry_after_secs } => Rendered {
                kind: ApiErrorType::RateLimited,
                message: ApiErrorType::RateLimited.default_message().to_owned(),
                retry_after_secs: Some(*retry_after_secs),
            },
            // The header first, so a client that logs one line still says nothing was written.
            Self::ImportRejected { rows, rejected } => {
                let mut message = if *rows == 0 {
                    "This file could not be read, so nothing was imported.".to_owned()
                } else {
                    format!(
                        "{} of {rows} rows in this file are not valid, so nothing was imported. \
                         Fix them and upload the file again.",
                        rejected.len()
                    )
                };
                for row in rejected {
                    // `write!` into a `String` cannot fail.
                    let _ = write!(message, "\nline {}: {}", row.line, row.reason);
                }
                Rendered {
                    kind: ApiErrorType::InvalidInput,
                    message,
                    retry_after_secs: None,
                }
            }
            Self::Unavailable(reason) => Rendered {
                kind: ApiErrorType::InternalError,
                message: (*reason).to_owned(),
                retry_after_secs: None,
            },
            Self::Internal => Rendered {
                kind: ApiErrorType::InternalError,
                message: ApiErrorType::InternalError.default_message().to_owned(),
                retry_after_secs: None,
            },
            Self::InvalidInput { input, reason } => Rendered {
                kind: ApiErrorType::InvalidInput,
                message: format!("`inputs.{input}` {reason}"),
                retry_after_secs: None,
            },
            Self::Production(error) => Rendered {
                kind: if matches!(error, looptake_core::production::ProductionError::Stage(_)) {
                    ApiErrorType::Conflict
                } else {
                    ApiErrorType::InvalidInput
                },
                message: error.to_string(),
                retry_after_secs: None,
            },
            Self::InvalidStep { step, reason } => {
                let inner = reason.render();
                Rendered {
                    message: format!("Step {step}: {}", inner.message),
                    ..inner
                }
            }
        }
    }

    /// The status this failure renders as: the published taxonomy's, except `503` for
    /// [`Self::Unavailable`].
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::Unavailable(_) => 503,
            Self::InvalidStep { reason, .. } => reason.status(),
            _ => self.render().kind.status(),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rendered = self.render();
        write!(f, "{}: {}", rendered.kind, rendered.message)
    }
}

impl std::error::Error for ApiError {}

impl From<looptake_core::production::ProductionError> for ApiError {
    fn from(error: looptake_core::production::ProductionError) -> Self {
        Self::Production(error)
    }
}

impl IntoResponse for ApiError {
    /// One conversion, so no handler chooses its own status or body.
    fn into_response(self) -> Response {
        let rendered = self.render();
        let status = axum::http::StatusCode::from_u16(self.status())
            .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::Json(ErrorBody {
            success: false,
            error: ErrorDetail {
                kind: rendered.kind,
                message: rendered.message,
            },
        });
        let mut response = (status, body).into_response();
        if let Some(secs) = rendered.retry_after_secs
            && let Ok(value) = axum::http::HeaderValue::from_str(&secs.to_string())
        {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        response
    }
}

/// A storage failure is always ours, never the caller's.
impl From<looptake_storage::StorageError> for ApiError {
    fn from(error: looptake_storage::StorageError) -> Self {
        tracing::error!(error = %error, "object store failed");
        Self::Internal
    }
}

/// The one mapping from a database failure to a public one.
///
/// [`looptake_db::DbError`] already knows its type; this adds the message. The cause is only
/// logged.
impl From<looptake_db::DbError> for ApiError {
    fn from(error: looptake_db::DbError) -> Self {
        // Before the type table: a brand-safety refusal from the database gets the rule's own
        // message, not a generic conflict.
        if let looptake_db::DbError::Withheld { rule } = error {
            return Self::Withheld(rule);
        }
        let kind = error.api_error_type();
        match kind {
            ApiErrorType::NotFound => Self::NotFound,
            ApiErrorType::Conflict => Self::Conflict("That conflicts with the current state."),
            ApiErrorType::InvalidInput => Self::Invalid("The request is not valid."),
            ApiErrorType::QuotaExceeded => {
                Self::QuotaLimit("The team's monthly limit has been reached.")
            }
            ApiErrorType::UsageLimitReached => Self::OverLimit {
                // Matched on the typed cause; the fallback is the budget, the common case.
                ceiling: match &error {
                    looptake_db::DbError::Core(looptake_core::CoreError::Usage(over)) => {
                        over.ceiling
                    }
                    _ => looptake_core::Ceiling::Budget,
                },
                resets_at: None,
            },
            _ => {
                tracing::error!(error = %error, "database failed");
                Self::Internal
            }
        }
    }
}

/// Domain refusals, mapped by the domain's own table.
impl From<looptake_core::CoreError> for ApiError {
    fn from(error: looptake_core::CoreError) -> Self {
        match error.api_error_type() {
            ApiErrorType::Conflict => Self::Conflict("That is not a legal transition."),
            ApiErrorType::UsageLimitReached => match error {
                looptake_core::CoreError::Usage(over) => Self::OverLimit {
                    ceiling: over.ceiling,
                    resets_at: None,
                },
                _ => Self::Internal,
            },
            ApiErrorType::InvalidInput => Self::Invalid("The request is not valid."),
            _ => Self::Internal,
        }
    }
}

/// A provider failure is ours unless it is a refusal the caller can act on.
impl From<looptake_providers::ProviderError> for ApiError {
    fn from(error: looptake_providers::ProviderError) -> Self {
        use looptake_providers::ProviderError as P;
        match error {
            // A refusal about the content is the caller's to fix; everything else is ours.
            P::Blocked { .. } | P::ContentRefused { .. } | P::TooLarge { .. } => {
                Self::Invalid("A provider refused that content.")
            }
            P::Unsupported { .. } => Self::Invalid("A provider does not support that request."),
            other => {
                tracing::error!(error = %other, "provider failed");
                Self::Internal
            }
        }
    }
}

impl From<looptake_agent::AgentError> for ApiError {
    fn from(error: looptake_agent::AgentError) -> Self {
        use looptake_agent::AgentError as A;
        match error {
            A::Invalid(reason) => Self::Invalid(reason),
            A::Provider(inner) => inner.into(),
            // Caller input errors; the domain crate already classifies them.
            A::Brand(inner) => looptake_core::CoreError::from(inner).into(),
            A::Deck(inner) => looptake_core::CoreError::from(inner).into(),
            A::Cadence(inner) => looptake_core::CoreError::from(inner).into(),
            A::Publishing(inner) => looptake_core::CoreError::from(inner).into(),
            // Real failures, none of them the caller's to fix.
            other => {
                tracing::error!(error = %other, "generation failed");
                Self::Internal
            }
        }
    }
}

/// What a refused job tells the caller: why, and the ways on. Never an amount: Cloud usage is
/// shown as a share, and a spend cap's figure is on the settings screen.
fn over_limit_message(
    ceiling: looptake_core::Ceiling,
    resets_at: Option<chrono::DateTime<chrono::Utc>>,
) -> String {
    use looptake_core::Ceiling;
    match ceiling {
        Ceiling::Budget => {
            let wait = resets_at.map_or_else(
                || "wait for the reset".to_owned(),
                |at| format!("wait for the reset on {}", at.format("%b %-d")),
            );
            format!(
                "This job needs more of this period's usage than is left. Use your own provider \
                 keys, upgrade your plan, or {wait}. Nothing was reserved."
            )
        }
        Ceiling::TeamCap => "The team's monthly spend cap would be passed. An owner or admin can \
             change it in Settings. Nothing was reserved."
            .to_owned(),
        Ceiling::WorkspaceCap => "The workspace's monthly spend cap would be passed. An owner or \
             admin can change it in Settings. Nothing was reserved."
            .to_owned(),
    }
}

impl ApiError {
    /// The 402 for a period's budget that is used up, with the date it resets.
    #[must_use]
    pub const fn over_budget(resets_at: chrono::DateTime<chrono::Utc>) -> Self {
        Self::OverLimit {
            ceiling: looptake_core::Ceiling::Budget,
            resets_at: Some(resets_at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_credential_failure_renders_identically() {
        // If a second unauthorized variant ever appears, it must be justified here.
        let rendered = ApiError::Unauthorized.render();
        assert_eq!(rendered.kind, ApiErrorType::Unauthorized);
        assert_eq!(
            rendered.message,
            ApiErrorType::Unauthorized.default_message()
        );
        assert_eq!(rendered.retry_after_secs, None);
        assert_eq!(ApiError::Unauthorized.status(), 401);
    }

    #[test]
    fn the_statuses_are_the_published_ones() {
        // The status mapping, asserted: it appears in the OpenAPI document and the clients.
        assert_eq!(ApiError::Invalid("x").status(), 400);
        assert_eq!(
            ApiError::ForbiddenScope(looptake_core::Scope::PostsWrite).status(),
            403
        );
        assert_eq!(ApiError::ForbiddenRole.status(), 403);
        assert_eq!(ApiError::NotFound.status(), 404);
        assert_eq!(ApiError::Conflict("x").status(), 409);
        assert_eq!(
            ApiError::OverLimit {
                ceiling: looptake_core::Ceiling::Budget,
                resets_at: None
            }
            .status(),
            402
        );
        assert_eq!(ApiError::QuotaLimit("x").status(), 429);
        assert_eq!(
            ApiError::RateLimited {
                retry_after_secs: 5
            }
            .status(),
            429
        );
        assert_eq!(ApiError::Internal.status(), 500);
    }

    #[test]
    fn a_role_refusal_is_indistinguishable_from_a_scope_one_by_type() {
        // Both are `forbidden_scope` on the wire; clients cannot branch on a tenth type.
        assert_eq!(
            ApiError::ForbiddenRole.render().kind,
            ApiError::ForbiddenScope(looptake_core::Scope::PostsWrite)
                .render()
                .kind
        );
    }

    #[test]
    fn a_usage_refusal_says_what_to_do_and_names_no_amount() {
        let at = chrono::DateTime::parse_from_rfc3339("2027-01-04T10:00:00Z")
            .expect("an instant")
            .to_utc();
        let rendered = ApiError::over_budget(at).render();
        assert_eq!(rendered.kind.as_str(), "usage_limit_reached");
        for way in ["own provider keys", "upgrade", "Jan 4"] {
            assert!(
                rendered.message.contains(way),
                "{way}: {}",
                rendered.message
            );
        }
        assert!(!rendered.message.contains('$'));
        assert!(!rendered.message.to_lowercase().contains("credit"));
        assert!(rendered.message.contains("Nothing was reserved"));
    }

    #[test]
    fn only_a_throttle_carries_retry_after() {
        for error in [
            ApiError::Invalid("x"),
            ApiError::Unauthorized,
            ApiError::NotFound,
            ApiError::QuotaLimit("x"),
            ApiError::Internal,
        ] {
            assert_eq!(error.render().retry_after_secs, None, "{error:?}");
        }
        assert_eq!(
            ApiError::RateLimited {
                retry_after_secs: 7
            }
            .render()
            .retry_after_secs,
            Some(7)
        );
    }
}
