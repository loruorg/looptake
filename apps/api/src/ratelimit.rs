//! The sliding windows, mirroring `RATE_LIMIT_GROUPS` in `api-spec.ts`, and their headers.
//!
//! GCRA (governor) so a client cannot double the rate across a window edge. Governor uses a
//! monotonic clock; `X-RateLimit-Reset` uses [`looptake_core::Clock`] because a client reads it.
//! `X-RateLimit-*` go on every answer and `Retry-After` on every 429, from one place.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use axum::http::HeaderMap;
use governor::clock::Clock as _;
use governor::middleware::StateInformationMiddleware;
use governor::state::keyed::DefaultKeyedStateStore;
use governor::{Quota, RateLimiter};

/// The window every group shares, in seconds.
pub const WINDOW_SECONDS: u64 = 300;

/// Which bucket an endpoint counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// Every endpoint under `/generations`, plus `/trends`, which shares their scope. 10 per 300 s.
    Generations,
    /// Every endpoint under `/posts`, and `/calendar`. 60 per 300 s.
    Posts,
    /// The fourteen `POST /content/*` render endpoints. 30 per 300 s.
    Studio,
    /// Everything else. 600 per 300 s.
    Default,
    /// The unauthenticated free tools, counted per IP rather than per key.
    ///
    /// Not in `api-spec.ts`, because `/api/session` is not public. Enough to try a few variations,
    /// low enough that the tools cannot be scripted into a free rendering service.
    Tools,
    /// Sign-in, sign-up, recovery and the TOTP challenge, counted per IP.
    ///
    /// Its own group so being throttled is indistinguishable from being wrong: a lockout that differs
    /// from a bad password leaks that the password was right.
    Auth,
    /// OAuth client registration and authorization requests, counted per IP. Each writes a row
    /// before anyone has signed in.
    Connect,
    /// The OAuth token and revocation endpoints, counted per IP. Hosted clients call them for all
    /// their users from a few addresses, so the allowance is wide; guessing a code or a refresh
    /// token is hopeless at any rate.
    Token,
    /// The Lab's clip tools, counted per team across its keys and sessions. They run `ffmpeg` on
    /// our workers for no usage, so this window is what bounds the work. Checked by
    /// `POST /lab/runs` for those kinds, on top of the studio window.
    ClipTools,
    /// The public read behind a share page and its embed, counted per IP. Link previews fetch it
    /// for many people from a few addresses, so the allowance is wide; guessing a 128-bit token is
    /// hopeless at any rate.
    Share,
}

impl Group {
    /// Requests allowed in the window.
    ///
    /// The studio and auth groups share a number today, but they are separate decisions.
    #[expect(
        clippy::match_same_arms,
        reason = "two independent limits that coincide; merging them would couple them"
    )]
    #[must_use]
    pub const fn limit(self) -> u32 {
        match self {
            Self::Generations => 10,
            Self::Posts => 60,
            Self::Studio => 30,
            Self::Default => 600,
            Self::Tools => 20,
            Self::Auth => 30,
            Self::Connect => 120,
            Self::Token => 3_000,
            Self::ClipTools => 20,
            Self::Share => 600,
        }
    }

    /// Whether this group counts against the caller's *address* and nothing else.
    ///
    /// Declared per group, not inferred from the request: these groups guard endpoints whose caller
    /// has no valid credential yet, so a presented credential is a value the attacker chose and keying
    /// on it gives a fresh bucket per request.
    #[must_use]
    pub const fn is_per_address(self) -> bool {
        match self {
            Self::Auth | Self::Tools | Self::Connect | Self::Token | Self::Share => true,
            Self::Generations | Self::Posts | Self::Studio | Self::Default | Self::ClipTools => {
                false
            }
        }
    }

    /// The name used in the bucket key, so two groups cannot share a bucket by accident.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generations => "generations",
            Self::Posts => "posts",
            Self::Studio => "studio",
            Self::Default => "default",
            Self::Tools => "tools",
            Self::Auth => "auth",
            Self::Connect => "connect",
            Self::Token => "token",
            Self::ClipTools => "clip-tools",
            Self::Share => "share",
        }
    }

    fn quota(self) -> Quota {
        let limit = NonZeroU32::new(self.limit()).unwrap_or(NonZeroU32::MIN);
        // One cell replenishes every `window / limit`; the burst is the whole allowance.
        let period = Duration::from_millis(WINDOW_SECONDS * 1_000 / u64::from(limit.get()));
        Quota::with_period(period).map_or_else(
            || Quota::per_second(limit),
            |quota| quota.allow_burst(limit),
        )
    }
}

/// What a check decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub allowed: bool,
    pub limit: u32,
    pub remaining: u32,
    /// Unix seconds at which the window rolls over — the moment the bucket is full again.
    pub reset_at: i64,
    /// Seconds to wait. `Some` only on a refusal.
    pub retry_after: Option<u64>,
}

impl Decision {
    /// Write the three always-present headers, and `Retry-After` when there is one.
    pub fn write_headers(&self, headers: &mut HeaderMap) {
        insert(headers, "x-ratelimit-limit", self.limit);
        insert(headers, "x-ratelimit-remaining", self.remaining);
        insert(headers, "x-ratelimit-reset", self.reset_at);
        if let Some(seconds) = self.retry_after {
            insert(headers, "retry-after", seconds);
        }
    }
}

fn insert(headers: &mut HeaderMap, name: &'static str, value: impl std::fmt::Display) {
    if let Ok(value) = axum::http::HeaderValue::from_str(&value.to_string()) {
        headers.insert(name, value);
    }
}

type Keyed = RateLimiter<
    String,
    DefaultKeyedStateStore<String>,
    governor::clock::DefaultClock,
    StateInformationMiddleware,
>;

/// Every group's limiter, keyed by caller.
///
/// In-process: each API node allows the published rate, so N nodes allow N times it. A shared
/// limiter would add a round trip to every request. `X-RateLimit-Remaining` is true of the node
/// answering.
pub struct Limiter {
    generations: Keyed,
    posts: Keyed,
    studio: Keyed,
    default: Keyed,
    tools: Keyed,
    auth: Keyed,
    connect: Keyed,
    token: Keyed,
    clip_tools: Keyed,
    share: Keyed,
    clock: Arc<dyn looptake_core::Clock>,
}

impl std::fmt::Debug for Limiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Limiter")
    }
}

impl Limiter {
    #[must_use]
    pub fn new(clock: Arc<dyn looptake_core::Clock>) -> Self {
        let build = |group: Group| {
            RateLimiter::keyed(group.quota()).with_middleware::<StateInformationMiddleware>()
        };
        Self {
            generations: build(Group::Generations),
            posts: build(Group::Posts),
            studio: build(Group::Studio),
            default: build(Group::Default),
            tools: build(Group::Tools),
            auth: build(Group::Auth),
            connect: build(Group::Connect),
            token: build(Group::Token),
            clip_tools: build(Group::ClipTools),
            share: build(Group::Share),
            clock,
        }
    }

    const fn bucket(&self, group: Group) -> &Keyed {
        match group {
            Group::Generations => &self.generations,
            Group::Posts => &self.posts,
            Group::Studio => &self.studio,
            Group::Default => &self.default,
            Group::Tools => &self.tools,
            Group::Auth => &self.auth,
            Group::Connect => &self.connect,
            Group::Token => &self.token,
            Group::ClipTools => &self.clip_tools,
            Group::Share => &self.share,
        }
    }

    /// Take one request from `key`'s bucket in `group`.
    pub fn check(&self, group: Group, key: &str) -> Decision {
        let limiter = self.bucket(group);
        let now = self.clock.now().timestamp();
        let limit = group.limit();

        match limiter.check_key(&format!("{}:{key}", group.as_str())) {
            Ok(state) => {
                let remaining = state.remaining_burst_capacity();
                Decision {
                    allowed: true,
                    limit,
                    // One replenish interval per spent cell; nothing spent means `now`.
                    reset_at: now + seconds_to_refill(group, remaining),
                    remaining,
                    retry_after: None,
                }
            }
            Err(negative) => {
                // Governor's monotonic clock: a measured duration, not a timestamp.
                let wait = negative
                    .wait_time_from(governor::clock::DefaultClock::default().now())
                    .as_secs()
                    .max(1);
                Decision {
                    allowed: false,
                    limit,
                    remaining: 0,
                    reset_at: now + i64::try_from(wait).unwrap_or(i64::MAX),
                    retry_after: Some(wait),
                }
            }
        }
    }
}

/// How long until a bucket holding `remaining` of `limit` cells is full again.
fn seconds_to_refill(group: Group, remaining: u32) -> i64 {
    let spent = i64::from(group.limit().saturating_sub(remaining));
    let per_cell =
        i64::try_from(WINDOW_SECONDS).unwrap_or(i64::MAX) / i64::from(group.limit().max(1));
    spent * per_cell.max(1)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::FixedClock;

    use super::*;

    fn limiter() -> Limiter {
        Limiter::new(Arc::new(
            FixedClock::parse("2026-08-12T09:00:00Z").expect("a fixed instant"),
        ))
    }

    #[test]
    fn the_published_numbers_are_the_enforced_ones() {
        // `apps/web/src/data/api-spec.ts` publishes these four, also in `/openapi/v1.json`.
        assert_eq!(Group::Generations.limit(), 10);
        assert_eq!(Group::Posts.limit(), 60);
        assert_eq!(Group::Studio.limit(), 30);
        assert_eq!(Group::Default.limit(), 600);
        assert_eq!(WINDOW_SECONDS, 300);
    }

    #[test]
    fn exactly_the_unauthenticated_groups_count_against_an_address() {
        // These guard endpoints reachable with no valid credential, so only the address counts. The
        // other four are per-key, as published.
        let by_address: Vec<&str> = [
            Group::Generations,
            Group::Posts,
            Group::Studio,
            Group::Default,
            Group::Tools,
            Group::Auth,
            Group::Connect,
            Group::Token,
            Group::ClipTools,
            Group::Share,
        ]
        .into_iter()
        .filter(|group| group.is_per_address())
        .map(Group::as_str)
        .collect();
        assert_eq!(
            by_address,
            vec!["tools", "auth", "connect", "token", "share"]
        );
    }

    #[test]
    fn a_bucket_refuses_after_its_allowance_and_says_when_to_return() {
        let limiter = limiter();
        for index in 0..Group::Generations.limit() {
            let decision = limiter.check(Group::Generations, "key:one");
            assert!(decision.allowed, "request {index} should be allowed");
            assert_eq!(decision.limit, 10);
            assert_eq!(decision.retry_after, None);
        }
        let refused = limiter.check(Group::Generations, "key:one");
        assert!(!refused.allowed);
        assert_eq!(refused.remaining, 0);
        // A 429 with no `Retry-After` is a client that retries immediately, forever.
        let wait = refused.retry_after.expect("a refusal names a wait");
        assert!(wait >= 1, "the wait is never zero seconds");
    }

    #[test]
    fn remaining_counts_down() {
        let limiter = limiter();
        let first = limiter.check(Group::Posts, "key:two");
        let second = limiter.check(Group::Posts, "key:two");
        assert!(second.remaining < first.remaining);
        assert!(second.reset_at >= first.reset_at);
    }

    #[test]
    fn two_callers_have_two_buckets() {
        let limiter = limiter();
        for _ in 0..Group::Generations.limit() {
            assert!(limiter.check(Group::Generations, "key:a").allowed);
        }
        assert!(!limiter.check(Group::Generations, "key:a").allowed);
        // Exhausting one key must not touch another's allowance.
        assert!(limiter.check(Group::Generations, "key:b").allowed);
    }

    #[test]
    fn two_groups_do_not_share_a_bucket() {
        let limiter = limiter();
        for _ in 0..Group::Generations.limit() {
            assert!(limiter.check(Group::Generations, "key:c").allowed);
        }
        assert!(!limiter.check(Group::Generations, "key:c").allowed);
        // The same caller, a different group.
        assert!(limiter.check(Group::Posts, "key:c").allowed);
        assert!(limiter.check(Group::Default, "key:c").allowed);
    }

    #[test]
    fn the_headers_are_all_written() {
        let mut headers = HeaderMap::new();
        Decision {
            allowed: false,
            limit: 10,
            remaining: 0,
            reset_at: 1_786_000_000,
            retry_after: Some(7),
        }
        .write_headers(&mut headers);
        assert_eq!(headers["x-ratelimit-limit"], "10");
        assert_eq!(headers["x-ratelimit-remaining"], "0");
        assert_eq!(headers["x-ratelimit-reset"], "1786000000");
        assert_eq!(headers["retry-after"], "7");

        let mut headers = HeaderMap::new();
        Decision {
            allowed: true,
            limit: 600,
            remaining: 599,
            reset_at: 1_786_000_000,
            retry_after: None,
        }
        .write_headers(&mut headers);
        // Only a refusal carries `Retry-After`; a client that saw it on a 200 would sleep.
        assert!(!headers.contains_key("retry-after"));
    }
}
