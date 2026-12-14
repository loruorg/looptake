//! One failure type for every outbound call, split into **retriable** and **terminal**.
//!
//! Usage is reserved before a generation starts. A retriable failure re-queues the job and keeps
//! the reservation; a terminal one releases it. [`ProviderError::is_retriable`] and
//! [`ProviderError::releases_usage`] are exact complements, both exhaustive matches. Our own
//! credential failures at a provider map to `internal_error`, never `unauthorized`.

use std::time::Duration;

use looptake_core::ApiErrorType;

/// Anything that can go wrong talking to a service we do not run. Every variant carries the
/// stable `provider` name, because these errors are logged far from the call site. `Clone` and
/// `Eq` let `looptake_agent::AgentError` wrap it and tests compare whole `Result`s.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProviderError {
    /// The call did not complete inside its deadline. **Retriable.**
    #[error("{provider}: timed out after {}ms", timeout.as_millis())]
    Timeout {
        /// Which integration.
        provider: &'static str,
        /// The deadline that elapsed.
        timeout: Duration,
    },

    /// DNS, TCP, or TLS failed before a response existed. **Retriable.**
    #[error("{provider}: transport failure: {message}")]
    Transport {
        /// Which integration.
        provider: &'static str,
        /// The underlying description. Never contains a credential.
        message: String,
    },

    /// The provider throttled us. **Retriable**, and the only variant that can carry a wait hint.
    #[error("{provider}: rate limited")]
    RateLimited {
        /// Which integration.
        provider: &'static str,
        /// The provider's own `Retry-After`, when it sent one. Honoured over our backoff.
        retry_after: Option<Duration>,
        /// The provider's message, for the log.
        message: String,
    },

    /// The provider returned `5xx`. **Retriable.**
    #[error("{provider}: upstream returned {status}")]
    Unavailable {
        /// Which integration.
        provider: &'static str,
        /// The HTTP status.
        status: u16,
        /// The provider's message, for the log.
        message: String,
    },

    /// The provider understood the request and refused it: `4xx` other than `401`/`403`/`404`.
    /// **Terminal** — the same bytes will be refused again, so retrying only burns quota.
    #[error("{provider}: rejected the request ({status}): {message}")]
    Rejected {
        /// Which integration.
        provider: &'static str,
        /// The HTTP status.
        status: u16,
        /// The provider's machine-readable code, when it has one. Worth keeping: one HTTP status
        /// can stand for a dozen distinct causes.
        code: Option<String>,
        /// The provider's message.
        message: String,
    },

    /// **Our** credentials for the provider were refused. **Terminal.** Carries no detail: the
    /// message can reach a customer-visible job error, and the token is ours.
    #[error("{provider}: our credentials were refused")]
    Unauthorized {
        /// Which integration.
        provider: &'static str,
    },

    /// The provider says the thing we asked about does not exist. **Terminal.**
    #[error("{provider}: {resource} does not exist upstream")]
    NotFound {
        /// Which integration.
        provider: &'static str,
        /// What we asked for, e.g. `"job pj_01"`.
        resource: String,
    },

    /// A `2xx` whose body did not match the contract we are written against. **Terminal.** Our
    /// bug or their breaking change; this one should page someone.
    #[error("{provider}: response did not match the contract: {detail}")]
    Malformed {
        /// Which integration.
        provider: &'static str,
        /// What was wrong with the body.
        detail: String,
    },

    /// The model or platform declined on content grounds. **Terminal**, and refundable.
    #[error("{provider}: declined to produce this content: {reason}")]
    ContentRefused {
        /// Which integration.
        provider: &'static str,
        /// The provider's stated reason, safe to show a customer.
        reason: String,
    },

    /// The integration does not implement this capability. **Terminal.** Used instead of a fake
    /// zero (e.g. `ViceVox` reports no saves), so missing and real values stay distinct.
    #[error("{provider}: does not support {capability}")]
    Unsupported {
        /// Which integration.
        provider: &'static str,
        /// The capability name, e.g. `"selecting a destination on this platform"`.
        capability: &'static str,
    },

    /// Every retry was spent on a retriable failure. **Terminal**, so the usage goes back.
    #[error("{provider}: gave up after {attempts} attempts")]
    Exhausted {
        /// Which integration.
        provider: &'static str,
        /// How many calls were made in total.
        attempts: u32,
        /// The failure from the last attempt.
        #[source]
        last: Box<ProviderError>,
    },

    /// A URL was refused by [`crate::site::UrlGuard`] before any packet left the process.
    /// **Terminal.**
    #[error("refusing to fetch {url}: {reason}")]
    Blocked {
        /// The offending URL, already truncated by the guard.
        url: String,
        /// Why it was refused.
        reason: BlockReason,
    },

    /// A response body exceeded the cap we are willing to buffer. **Terminal.**
    #[error("{provider}: response exceeded the {limit}-byte cap")]
    TooLarge {
        /// Which integration.
        provider: &'static str,
        /// The cap in bytes.
        limit: u64,
    },

    /// The bytes behind a customer-supplied media URL are not a format we store. **Terminal.**
    /// Unlike [`Self::Blocked`], the fetch happened; `found` is what the leading bytes say, not
    /// the `Content-Type`.
    #[error("{provider}: the bytes at {url} are {found}, not a video or image we can publish")]
    UnsupportedMedia {
        /// Which integration.
        provider: &'static str,
        /// The URL, already truncated.
        url: String,
        /// What the leading bytes say the body is.
        found: &'static str,
    },

    /// The integration is misconfigured: a missing key, an unparseable base URL. **Terminal.** A
    /// `&'static str` so the message never interpolates the wrong value, which is usually a secret.
    #[error("provider configuration is invalid: {0}")]
    Config(&'static str),
}

impl ProviderError {
    /// Whether calling again, later, could plausibly succeed. Exhaustive with no default arm:
    /// neither "refund" nor "retry forever" is a safe default for a new variant.
    #[must_use]
    pub const fn is_retriable(&self) -> bool {
        match self {
            Self::Timeout { .. }
            | Self::Transport { .. }
            | Self::RateLimited { .. }
            | Self::Unavailable { .. } => true,
            Self::Rejected { .. }
            | Self::Unauthorized { .. }
            | Self::NotFound { .. }
            | Self::Malformed { .. }
            | Self::ContentRefused { .. }
            | Self::Unsupported { .. }
            | Self::Exhausted { .. }
            | Self::Blocked { .. }
            | Self::TooLarge { .. }
            | Self::UnsupportedMedia { .. }
            | Self::Config(_) => false,
        }
    }

    /// Whether the worker must release the usage it reserved. The exact complement of
    /// [`Self::is_retriable`].
    #[must_use]
    pub const fn releases_usage(&self) -> bool {
        !self.is_retriable()
    }

    /// The provider's own wait hint, if it sent one.
    #[must_use]
    pub const fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// The integration this failure came from, where one is known.
    #[must_use]
    pub const fn provider(&self) -> Option<&'static str> {
        match self {
            Self::Timeout { provider, .. }
            | Self::Transport { provider, .. }
            | Self::RateLimited { provider, .. }
            | Self::Unavailable { provider, .. }
            | Self::Rejected { provider, .. }
            | Self::Unauthorized { provider }
            | Self::NotFound { provider, .. }
            | Self::Malformed { provider, .. }
            | Self::ContentRefused { provider, .. }
            | Self::Unsupported { provider, .. }
            | Self::Exhausted { provider, .. }
            | Self::TooLarge { provider, .. }
            | Self::UnsupportedMedia { provider, .. } => Some(provider),
            Self::Blocked { .. } | Self::Config(_) => None,
        }
    }

    /// How this renders to a customer through the public API. `Unauthorized` and `NotFound`
    /// concern our relationship with the provider, so they become `internal_error`. Only failures
    /// the caller caused (refused URL, rejected caption, declined prompt) become a `400`.
    #[must_use]
    pub const fn api_error_type(&self) -> ApiErrorType {
        match self {
            Self::RateLimited { .. } => ApiErrorType::RateLimited,
            Self::Rejected { .. }
            | Self::ContentRefused { .. }
            | Self::Blocked { .. }
            | Self::UnsupportedMedia { .. } => ApiErrorType::InvalidInput,
            Self::Timeout { .. }
            | Self::Transport { .. }
            | Self::Unavailable { .. }
            | Self::Unauthorized { .. }
            | Self::NotFound { .. }
            | Self::Malformed { .. }
            | Self::Unsupported { .. }
            | Self::Exhausted { .. }
            | Self::TooLarge { .. }
            | Self::Config(_) => ApiErrorType::InternalError,
        }
    }

    /// Wrap this failure as the last of `attempts` tries.
    #[must_use]
    pub fn exhausted(self, provider: &'static str, attempts: u32) -> Self {
        Self::Exhausted {
            provider,
            attempts,
            last: Box::new(self),
        }
    }
}

/// Why a URL was refused before it was fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockReason {
    /// Not `http` or `https`. `file:`, `gopher:` and `data:` are the classic SSRF escapes.
    UnsupportedScheme,
    /// The URL had no host to resolve.
    MissingHost,
    /// The URL did not parse at all.
    Unparseable,
    /// DNS returned nothing.
    Unresolvable,
    /// DNS resolved to an address inside our own network, or to the cloud metadata service.
    PrivateAddress,
    /// The redirect chain was longer than we follow.
    TooManyRedirects,
    /// `robots.txt` disallows this path for our user agent.
    RobotsDisallowed,
    /// The URL left the site we were asked to crawl.
    OffOrigin,
}

impl BlockReason {
    /// A stable snake-case token, for logs and metrics labels.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedScheme => "unsupported_scheme",
            Self::MissingHost => "missing_host",
            Self::Unparseable => "unparseable",
            Self::Unresolvable => "unresolvable",
            Self::PrivateAddress => "private_address",
            Self::TooManyRedirects => "too_many_redirects",
            Self::RobotsDisallowed => "robots_disallowed",
            Self::OffOrigin => "off_origin",
        }
    }

    /// A sentence safe to show the customer who supplied the URL.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::UnsupportedScheme => "only http and https URLs can be analysed",
            Self::MissingHost => "the URL has no host",
            Self::Unparseable => "the URL could not be parsed",
            Self::Unresolvable => "the host name does not resolve",
            Self::PrivateAddress => "the host resolves to a private network address",
            Self::TooManyRedirects => "the URL redirects too many times",
            Self::RobotsDisallowed => "robots.txt disallows this page",
            Self::OffOrigin => "the link leaves the site being analysed",
        }
    }
}

impl std::fmt::Display for BlockReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// Convenience alias for everything in this crate.
pub type ProviderResult<T> = Result<T, ProviderError>;

#[cfg(test)]
mod tests {
    use super::*;

    fn every_variant() -> Vec<ProviderError> {
        vec![
            ProviderError::Timeout {
                provider: "p",
                timeout: Duration::from_secs(1),
            },
            ProviderError::Transport {
                provider: "p",
                message: "reset".into(),
            },
            ProviderError::RateLimited {
                provider: "p",
                retry_after: Some(Duration::from_secs(3)),
                message: "slow down".into(),
            },
            ProviderError::Unavailable {
                provider: "p",
                status: 503,
                message: String::new(),
            },
            ProviderError::Rejected {
                provider: "p",
                status: 400,
                code: Some("bad_prompt".into()),
                message: "no".into(),
            },
            ProviderError::Unauthorized { provider: "p" },
            ProviderError::NotFound {
                provider: "p",
                resource: "job".into(),
            },
            ProviderError::Malformed {
                provider: "p",
                detail: "no content".into(),
            },
            ProviderError::ContentRefused {
                provider: "p",
                reason: "policy".into(),
            },
            ProviderError::Unsupported {
                provider: "p",
                capability: "saves",
            },
            ProviderError::Timeout {
                provider: "p",
                timeout: Duration::from_secs(1),
            }
            .exhausted("p", 3),
            ProviderError::Blocked {
                url: "http://169.254.169.254/".into(),
                reason: BlockReason::PrivateAddress,
            },
            ProviderError::TooLarge {
                provider: "p",
                limit: 2048,
            },
            ProviderError::UnsupportedMedia {
                provider: "p",
                url: "https://cdn.example/login".into(),
                found: "an HTML page",
            },
            ProviderError::Config("missing key"),
        ]
    }

    #[test]
    fn refunding_is_exactly_the_complement_of_retrying() {
        // The money rule: these two must never disagree.
        for error in every_variant() {
            assert_ne!(
                error.is_retriable(),
                error.releases_usage(),
                "{error:?} must be exactly one of retriable / refundable"
            );
        }
    }

    #[test]
    fn only_transient_failures_are_retriable() {
        let retriable: Vec<String> = every_variant()
            .into_iter()
            .filter(ProviderError::is_retriable)
            .map(|e| e.to_string())
            .collect();
        assert_eq!(
            retriable.len(),
            4,
            "unexpected retriable set: {retriable:?}"
        );
    }

    #[test]
    fn exhausted_retries_are_terminal_even_though_the_cause_was_not() {
        // A timeout that used the whole retry budget is terminal and must refund.
        let cause = ProviderError::Timeout {
            provider: "anthropic",
            timeout: Duration::from_secs(5),
        };
        assert!(cause.is_retriable());

        let exhausted = cause.exhausted("anthropic", 4);
        assert!(!exhausted.is_retriable());
        assert!(exhausted.releases_usage());
        assert!(matches!(
            exhausted,
            ProviderError::Exhausted { attempts: 4, .. }
        ));
    }

    #[test]
    fn a_provider_credential_failure_is_never_a_401_to_our_caller() {
        // Our expired provider secret is not the customer's problem.
        assert_eq!(
            ProviderError::Unauthorized {
                provider: "openrouter"
            }
            .api_error_type(),
            ApiErrorType::InternalError
        );
        assert_eq!(
            ProviderError::NotFound {
                provider: "openrouter",
                resource: "video".into()
            }
            .api_error_type(),
            ApiErrorType::InternalError
        );
    }

    #[test]
    fn caller_caused_failures_render_as_400_or_429() {
        assert_eq!(
            ProviderError::Blocked {
                url: "http://localhost/".into(),
                reason: BlockReason::PrivateAddress
            }
            .api_error_type(),
            ApiErrorType::InvalidInput
        );
        assert_eq!(
            ProviderError::ContentRefused {
                provider: "x",
                reason: "policy".into()
            }
            .api_error_type(),
            ApiErrorType::InvalidInput
        );
        assert_eq!(
            ProviderError::RateLimited {
                provider: "x",
                retry_after: None,
                message: String::new()
            }
            .api_error_type(),
            ApiErrorType::RateLimited
        );
    }

    #[test]
    fn a_credential_failure_message_carries_no_credential() {
        // The message reaches a job record a customer can read.
        let rendered = ProviderError::Unauthorized {
            provider: "vicevox",
        }
        .to_string();
        assert!(!rendered.contains("Bearer"), "{rendered}");
        assert!(!rendered.contains("token"), "{rendered}");
    }

    #[test]
    fn only_rate_limiting_carries_a_wait_hint() {
        assert_eq!(
            ProviderError::RateLimited {
                provider: "x",
                retry_after: Some(Duration::from_secs(7)),
                message: String::new(),
            }
            .retry_after(),
            Some(Duration::from_secs(7))
        );
        assert_eq!(
            ProviderError::Unavailable {
                provider: "x",
                status: 500,
                message: String::new()
            }
            .retry_after(),
            None
        );
    }

    #[test]
    fn block_reasons_have_distinct_stable_tokens() {
        let reasons = [
            BlockReason::UnsupportedScheme,
            BlockReason::MissingHost,
            BlockReason::Unparseable,
            BlockReason::Unresolvable,
            BlockReason::PrivateAddress,
            BlockReason::TooManyRedirects,
            BlockReason::RobotsDisallowed,
            BlockReason::OffOrigin,
        ];
        let mut tokens: Vec<&str> = reasons.iter().map(|r| r.as_str()).collect();
        tokens.sort_unstable();
        let before = tokens.len();
        tokens.dedup();
        assert_eq!(before, tokens.len(), "duplicate token: {tokens:?}");
    }
}
