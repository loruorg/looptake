//! One error type for the whole pipeline, and one function that decides what a caller learns.
//!
//! The status and body depend on the error kind, never on the cause. The key split: the caller
//! sent something unusable (400, do not retry) versus we could not do it now (500/429, retry).

use looptake_core::{ApiErrorType, BrandError, CadenceError, DeckError, PlatformViolation};
use looptake_providers::ProviderError;
use looptake_render::ComposeError;

/// Anything the pipeline can fail with.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AgentError {
    /// A call to the model or the site fetcher failed. `looptake_providers` already classifies
    /// retry and refund, so this is one variant.
    #[error(transparent)]
    Provider(#[from] ProviderError),

    /// The model answered, but not with the JSON its schema asked for.
    ///
    /// Carries the task and the parser's message, which goes into the retry prompt verbatim.
    #[error("the reply for `{task}` did not match its schema: {detail}")]
    Schema {
        /// Which prompt asked.
        task: &'static str,
        /// What the parser said.
        detail: String,
    },

    /// The model returned a different number of items than were asked for. Never silently
    /// truncated: the customer paid for the full batch.
    #[error("`{task}` asked for {wanted} items and got {found}")]
    WrongCount {
        /// Which prompt asked.
        task: &'static str,
        /// How many were requested.
        wanted: usize,
        /// How many arrived.
        found: usize,
    },

    /// Two suggestions in one batch open the same way. Refused rather than deduplicated, so the
    /// customer never gets a short batch; retriable.
    #[error("two suggestions in one batch open with the same hook: `{hook}`")]
    DuplicateHook {
        /// The colliding hook, normalised.
        hook: String,
    },

    /// The batch as a whole is not worth publishing.
    ///
    /// Measured with the published [`crate::hooks::score`]. The whole batch is refused rather
    /// than the weak members dropped, so a batch is never silently short.
    #[error("this batch averages {average} on the hook scale, under the {floor} floor")]
    WeakBatch {
        /// The batch's mean hook score.
        average: u8,
        /// The floor it had to clear.
        floor: u8,
    },

    /// A claim came back with a quote that is not on the crawled site.
    #[error("`{claim}` cites a sentence that is not on the crawled site")]
    UngroundedClaim {
        /// The claim, truncated.
        claim: String,
    },

    /// The crawl succeeded but the page has no readable text (often a JavaScript-rendered app).
    #[error("`{url}` has no readable text; a crawler sees an empty page")]
    NothingToRead {
        /// The root URL.
        url: String,
    },

    /// The batch has nothing to write about.
    #[error("there are no content angles to generate from")]
    NoAngles,

    /// A variant was asked for on a deck with no box to vary.
    #[error("this deck has no text box with the id `hook`, so there is nothing to A/B")]
    NoHookBox,

    /// A derived brand context is not usable.
    #[error(transparent)]
    Brand(#[from] BrandError),

    /// The copy does not fit the format's layout, or the composed deck failed validation.
    ///
    /// A palette error is the customer's brand data; every other case is our prompt.
    #[error(transparent)]
    Compose(#[from] ComposeError),

    /// A deck edited outside the composer no longer validates (see
    /// [`crate::variants::replace_hook`]).
    #[error(transparent)]
    Deck(#[from] DeckError),

    /// A caption or duration cannot be published where it is aimed.
    #[error(transparent)]
    Publishing(#[from] PlatformViolation),

    /// An automation's cadence cannot be expanded.
    #[error(transparent)]
    Cadence(#[from] CadenceError),

    /// A caller argument is out of range.
    #[error("{0}")]
    Invalid(&'static str),
}

impl AgentError {
    /// What the public API returns for this failure.
    ///
    /// A schema mismatch or wrong count is our problem: a retriable 500, not a 400.
    #[must_use]
    pub const fn api_error_type(&self) -> ApiErrorType {
        match self {
            Self::Provider(err) => err.api_error_type(),

            // Theirs: bad URL, workspace not set up, unparsable palette, argument out of range.
            // Matched first so the palette `Compose` variant lands here.
            Self::Compose(ComposeError::Palette(_))
            | Self::NothingToRead { .. }
            | Self::NoAngles
            | Self::Brand(_)
            | Self::Publishing(_)
            | Self::Cadence(_)
            | Self::Invalid(_) => ApiErrorType::InvalidInput,

            // Ours: the prompt, the model, or copy that does not fit the layout.
            Self::Schema { .. }
            | Self::WrongCount { .. }
            | Self::DuplicateHook { .. }
            | Self::WeakBatch { .. }
            | Self::UngroundedClaim { .. }
            | Self::NoHookBox
            | Self::Compose(_)
            | Self::Deck(_) => ApiErrorType::InternalError,
        }
    }

    /// Whether running the same request again could plausibly succeed. The worker uses this to
    /// choose between a retry and a refund.
    #[must_use]
    pub const fn is_retriable(&self) -> bool {
        match self {
            Self::Provider(err) => err.is_retriable(),
            Self::Schema { .. }
            | Self::WrongCount { .. }
            | Self::DuplicateHook { .. }
            | Self::WeakBatch { .. }
            | Self::UngroundedClaim { .. } => true,
            // A wrong line count can change on the next sampling; a bad palette cannot.
            Self::Compose(err) => !matches!(err, ComposeError::Palette(_)),
            _ => false,
        }
    }

    /// The HTTP status this failure renders as.
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.api_error_type().status()
    }
}

/// Cut a caller-supplied string down to something safe to put in an error message (model replies
/// can be tens of kilobytes).
pub(crate) fn clip(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().nth(max_chars).is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_reply_from_our_own_prompt_is_our_fault_not_the_callers() {
        // A 400 here would send the customer to edit a prompt that was fine, and the worker would
        // refund instead of retrying — which is the expensive half of getting this backwards.
        let err = AgentError::WrongCount {
            task: "caption_batch",
            wanted: 5,
            found: 4,
        };
        assert_eq!(err.api_error_type(), ApiErrorType::InternalError);
        assert_eq!(err.status(), 500);
        assert!(err.is_retriable());
    }

    #[test]
    fn an_unusable_brand_context_is_the_callers_problem_and_is_not_retried() {
        // Retrying this burns the customer's 10-per-300s generation budget on a request that
        // cannot succeed until they fix their workspace.
        let err = AgentError::Brand(BrandError::MissingField { field: "identity" });
        assert_eq!(err.api_error_type(), ApiErrorType::InvalidInput);
        assert_eq!(err.status(), 400);
        assert!(!err.is_retriable());
    }

    #[test]
    fn an_unreadable_site_is_reported_as_input_because_it_is_the_url_that_is_wrong() {
        let err = AgentError::NothingToRead {
            url: "https://example.com".to_owned(),
        };
        assert_eq!(err.status(), 400);
        assert!(!err.is_retriable());
        assert!(err.to_string().contains("no readable text"), "{err}");
    }

    #[test]
    fn a_fabricated_quote_is_an_internal_failure_and_is_retried() {
        // It is retried because a second sampling usually grounds correctly. It is never returned
        // to the customer as content, which is the part that matters.
        let err = AgentError::UngroundedClaim {
            claim: "Trusted by 4,000 teams".to_owned(),
        };
        assert_eq!(err.api_error_type(), ApiErrorType::InternalError);
        assert!(err.is_retriable());
    }

    #[test]
    fn clipping_marks_that_it_clipped_and_counts_characters_not_bytes() {
        // Byte truncation on a multi-byte boundary panics; a caption in any language we dub into
        // reaches this path.
        assert_eq!(clip("abcdef", 3), "abc…");
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("héllo wörld", 5), "héllo…");
        assert_eq!(clip("日本語のテキスト", 3), "日本語…");
    }
}
