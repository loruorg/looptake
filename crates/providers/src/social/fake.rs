//! An in-memory [`SocialPlatform`] with no network, no clock and no randomness.
//!
//! Public API used by tests in `apps/api`, `apps/worker` and `tests/e2e`. It runs the same
//! validation and lifecycle as [`super::ViceVox`]: [`FakePlatform::stage`] checks the request and
//! the network's visibility and destination rules, [`FakePlatform::publish`] stages an unstaged
//! request first and returns `Pending`, so the polling loop is exercised. Ids come from a counter,
//! so they are stable across runs.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use looptake_core::Clock;

use crate::error::{ProviderError, ProviderResult};
use crate::social::types::{
    AccountCredentials, Insights, Interaction, Privacy, PublishHandle, PublishReceipt,
    PublishRequest, PublishState, StagedMedia,
};
use crate::social::{PROVIDER, SocialPlatform, vicevox};

/// The instant the fake's default clock is frozen at: `2026-01-01T00:00:00Z`.
///
/// Fixed, not "now", so tests can assert on `fetched_at`.
const FAKE_EPOCH_SECONDS: i64 = 1_767_225_600;

/// What the fake was asked to publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedPublish {
    /// The `ViceVox` account the call acted as.
    pub remote_id: String,
    /// The account's network, as staging found it.
    pub network: String,
    /// The text the network would have received, hashtags included.
    pub body_text: String,
    /// The title the request carried.
    ///
    /// Derived from the caption, so tests can compare it with what `POST /posts/preview` shows.
    pub title: Option<String>,
    /// The visibility the network would have been asked for.
    pub privacy: Privacy,
    /// The board, page, channel or community the request named.
    pub destination: Option<String>,
    /// TikTok's three interaction switches, exactly as the request carried them.
    pub interaction: Interaction,
    /// What the account holder stated, exactly as the request carried it.
    pub declarations: looptake_core::Declarations,
    /// The cover frame the request asked for, in milliseconds.
    pub cover_timestamp_ms: Option<u32>,
    /// The handle the fake issued.
    pub handle: PublishHandle,
}

/// One in-flight publish inside the fake.
#[derive(Debug, Clone)]
struct FakeJob {
    polls_remaining: u32,
    remote_id: String,
    permalink: String,
    error: Option<String>,
}

#[derive(Debug, Default)]
struct FakeState {
    sequence: u64,
    publishes: Vec<RecordedPublish>,
    jobs: BTreeMap<String, FakeJob>,
    errors: VecDeque<ProviderError>,
    /// Errors served by `stage`, before the claim, in order.
    stage_errors: VecDeque<ProviderError>,
    next_publish_fails: Option<String>,
    insights: BTreeMap<String, Insights>,
}

/// A [`SocialPlatform`] that answers from memory, as one `ViceVox` account on one network.
pub struct FakePlatform {
    network: String,
    polls_until_terminal: u32,
    clock: Option<Arc<dyn Clock>>,
    state: Mutex<FakeState>,
}

impl std::fmt::Debug for FakePlatform {
    /// Hand-written because `Arc<dyn Clock>` has no `Debug`. Prints the counts.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.lock();
        f.debug_struct("FakePlatform")
            .field("network", &self.network)
            .field("polls_until_terminal", &self.polls_until_terminal)
            .field("publishes", &state.publishes.len())
            .field("queued_errors", &state.errors.len())
            .finish_non_exhaustive()
    }
}

impl Default for FakePlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl FakePlatform {
    /// A fake whose accounts are on TikTok and whose publishes finish on the second poll.
    ///
    /// Not the first, so the worker's loop sees at least one `Pending`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            network: "tiktok".to_owned(),
            polls_until_terminal: 1,
            clock: None,
            state: Mutex::new(FakeState::default()),
        }
    }

    /// Put the accounts on another network, such as `reddit`, whose rules staging then applies.
    #[must_use]
    pub fn with_network(mut self, network: impl Into<String>) -> Self {
        self.network = network.into();
        self
    }

    /// How many `Pending` polls to serve before a publish becomes terminal.
    #[must_use]
    pub const fn with_polls_until_terminal(mut self, polls: u32) -> Self {
        self.polls_until_terminal = polls;
        self
    }

    /// Drive the fake from an injected clock rather than its frozen epoch.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// Fail the next `publish`, `poll_publish_status` or `fetch_insights` call.
    ///
    /// Lets a test reach the refund path.
    pub fn push_error(&self, error: ProviderError) {
        self.lock().errors.push_back(error);
    }

    /// Queue an error for the next `stage`, the step before the publish claim.
    pub fn push_stage_error(&self, error: ProviderError) {
        self.lock().stage_errors.push_back(error);
    }

    /// Make the next publish end in [`PublishState::Failed`] with `reason`.
    pub fn fail_next_publish(&self, reason: impl Into<String>) {
        self.lock().next_publish_fails = Some(reason.into());
    }

    /// Set what `fetch_insights` answers for one post.
    pub fn set_insights(&self, post: impl Into<String>, insights: Insights) {
        self.lock().insights.insert(post.into(), insights);
    }

    /// Everything that was published, in order.
    #[must_use]
    pub fn publishes(&self) -> Vec<RecordedPublish> {
        self.lock().publishes.clone()
    }

    /// The most recent publish.
    #[must_use]
    pub fn last_publish(&self) -> Option<RecordedPublish> {
        self.lock().publishes.last().cloned()
    }

    /// How many publishes were made. The assertion that catches a double-post.
    #[must_use]
    pub fn publish_count(&self) -> usize {
        self.lock().publishes.len()
    }

    /// The frozen or injected instant.
    fn now(&self) -> DateTime<Utc> {
        self.clock.as_ref().map_or_else(
            || DateTime::from_timestamp(FAKE_EPOCH_SECONDS, 0).unwrap_or_default(),
            |clock| Clock::now(clock.as_ref()),
        )
    }

    /// Take the lock, recovering from poisoning.
    ///
    /// The critical sections cannot panic, so poisoning only means another assertion failed.
    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The next deterministic id for `kind`.
    fn next_id(state: &mut FakeState, kind: &str) -> String {
        state.sequence += 1;
        format!("fake_vicevox_{kind}_{}", state.sequence)
    }

    /// Pop a scripted failure, if one is queued.
    fn scripted_error(&self) -> Option<ProviderError> {
        self.lock().errors.pop_front()
    }

    /// The checks and the upload `ViceVox` runs in `stage`.
    fn staged(&self, request: &PublishRequest) -> ProviderResult<StagedMedia> {
        if let Some(error) = self.lock().stage_errors.pop_front() {
            return Err(error);
        }
        request.validate()?;
        vicevox::validate_options(
            &self.network,
            request.privacy,
            request.destination.as_deref(),
        )?;
        let mut state = self.lock();
        Ok(StagedMedia {
            id: Self::next_id(&mut state, "media"),
            platform: self.network.clone(),
        })
    }
}

#[async_trait]
impl SocialPlatform for FakePlatform {
    async fn stage(
        &self,
        _credentials: &AccountCredentials,
        mut request: PublishRequest,
    ) -> ProviderResult<PublishRequest> {
        request.staged = Some(self.staged(&request)?);
        Ok(request)
    }

    async fn publish(
        &self,
        credentials: &AccountCredentials,
        request: &PublishRequest,
    ) -> ProviderResult<PublishReceipt> {
        let staged = match &request.staged {
            Some(staged) => staged.clone(),
            // As `ViceVox`: nothing was posted yet, so a failure here created nothing.
            None => self
                .staged(request)
                .map_err(|error| ProviderError::ContentRefused {
                    provider: PROVIDER,
                    reason: error.to_string(),
                })?,
        };
        if let Some(error) = self.scripted_error() {
            return Err(error);
        }

        let mut state = self.lock();
        let handle_id = Self::next_id(&mut state, "publish");
        let remote_id = format!("{handle_id}_post");
        let permalink = format!("https://fake.looptake.test/{}/{remote_id}", staged.platform);
        let error = state.next_publish_fails.take();

        state.jobs.insert(
            handle_id.clone(),
            FakeJob {
                polls_remaining: self.polls_until_terminal,
                remote_id,
                permalink,
                error,
            },
        );
        state.publishes.push(RecordedPublish {
            remote_id: credentials.remote_id.clone(),
            network: staged.platform,
            body_text: request.body_text(),
            title: request.title.clone(),
            privacy: request.privacy,
            destination: request.destination.clone(),
            interaction: request.interaction,
            declarations: request.declarations,
            cover_timestamp_ms: request.cover_timestamp_ms,
            handle: PublishHandle::new(handle_id.clone()),
        });

        Ok(PublishReceipt::pending(PublishHandle::new(handle_id)))
    }

    async fn poll_publish_status(
        &self,
        _credentials: &AccountCredentials,
        handle: &PublishHandle,
    ) -> ProviderResult<PublishReceipt> {
        if let Some(error) = self.scripted_error() {
            return Err(error);
        }

        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(handle.as_str()) else {
            // Not a silent `Pending`. A worker polling a handle nobody issued has lost track of a
            // post, and answering "still working on it" hides that until the lease expires.
            return Err(ProviderError::NotFound {
                provider: PROVIDER,
                resource: format!("publish {handle}"),
            });
        };

        if job.polls_remaining > 0 {
            job.polls_remaining -= 1;
            return Ok(PublishReceipt::pending(handle.clone()));
        }

        let job = job.clone();
        Ok(match job.error {
            Some(error) => PublishReceipt {
                handle: handle.clone(),
                state: PublishState::Failed,
                remote_id: None,
                permalink: None,
                error: Some(error),
            },
            None => PublishReceipt {
                handle: handle.clone(),
                state: PublishState::Published,
                remote_id: Some(job.remote_id),
                permalink: Some(job.permalink),
                error: None,
            },
        })
    }

    async fn fetch_insights(
        &self,
        _credentials: &AccountCredentials,
        post: &str,
    ) -> ProviderResult<Insights> {
        if let Some(error) = self.scripted_error() {
            return Err(error);
        }
        let now = self.now();
        Ok(self.lock().insights.get(post).copied().unwrap_or(Insights {
            views: Some(1_000),
            likes: Some(100),
            comments: Some(10),
            shares: Some(5),
            // `None`, as `ViceVox` reports no saves.
            saves: None,
            fetched_at: now,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::ApiKey;
    use crate::social::types::UploadSource;
    use bytes::Bytes;

    fn credentials() -> AccountCredentials {
        AccountCredentials::new(ApiKey::new("fake-key").expect("key"), "acc-1")
            .expect("credentials")
    }

    fn request() -> PublishRequest {
        PublishRequest::new(
            "tiktok",
            UploadSource {
                data: Bytes::from_static(b"mp4"),
                mime: "video/mp4".to_owned(),
            },
            "the one thing nobody tells you",
        )
        .with_hashtags(["saas"])
        .with_duration_s(28)
    }

    #[tokio::test]
    async fn a_publish_is_pending_first_and_terminal_only_after_a_poll() {
        // The worker's polling loop, its backoff and its terminal handling are the parts that
        // break. A fake that returns a finished post immediately exercises none of them.
        let fake = FakePlatform::new();
        let receipt = fake
            .publish(&credentials(), &request())
            .await
            .expect("accepted");
        assert_eq!(receipt.state, PublishState::Pending);

        let polled = fake
            .poll_publish_status(&credentials(), &receipt.handle)
            .await
            .expect("polls");
        assert_eq!(
            polled.state,
            PublishState::Pending,
            "one pending poll by default"
        );

        let finished = fake
            .poll_publish_status(&credentials(), &receipt.handle)
            .await
            .expect("polls");
        assert_eq!(finished.state, PublishState::Published);
        let published = finished.into_published().expect("terminal success");
        assert_eq!(published.remote_id, "fake_vicevox_publish_2_post");
    }

    #[tokio::test]
    async fn ids_are_the_same_string_on_every_run() {
        // Assertable values rather than shape assertions, which is the whole reason the fake
        // counts instead of drawing from entropy.
        let fake = FakePlatform::new();
        let staged = fake.stage(&credentials(), request()).await.expect("staged");
        let first = fake.publish(&credentials(), &staged).await.expect("ok");
        let second = fake.publish(&credentials(), &staged).await.expect("ok");
        assert_eq!(first.handle.as_str(), "fake_vicevox_publish_2");
        assert_eq!(second.handle.as_str(), "fake_vicevox_publish_3");
    }

    #[tokio::test]
    async fn the_number_of_polls_before_a_result_is_configurable() {
        let fake = FakePlatform::new().with_polls_until_terminal(3);
        let receipt = fake.publish(&credentials(), &request()).await.expect("ok");

        for _ in 0..3 {
            let polled = fake
                .poll_publish_status(&credentials(), &receipt.handle)
                .await
                .expect("polls");
            assert!(!polled.is_terminal());
        }
        assert!(
            fake.poll_publish_status(&credentials(), &receipt.handle)
                .await
                .expect("polls")
                .is_terminal()
        );
    }

    #[tokio::test]
    async fn the_fake_refuses_what_vicevox_refuses() {
        let fake = FakePlatform::new();
        let long_caption = request().with_hashtags(vec!["x"; 40]);
        assert!(
            fake.stage(&credentials(), long_caption).await.is_err(),
            "30 hashtag cap"
        );
        assert!(
            fake.stage(&credentials(), request().with_privacy(Privacy::Unlisted))
                .await
                .is_err(),
            "TikTok has no unlisted post"
        );

        let reddit = FakePlatform::new().with_network("reddit");
        assert!(
            reddit.stage(&credentials(), request()).await.is_err(),
            "a Reddit post needs a destination"
        );
        let mut to_a_community = request();
        to_a_community.destination = Some("r/startups".to_owned());
        reddit
            .stage(&credentials(), to_a_community)
            .await
            .expect("a Reddit post with a community");

        // An unstaged publish stages first, and its refusal created nothing.
        let error = fake
            .publish(&credentials(), &request().with_privacy(Privacy::Unlisted))
            .await
            .expect_err("refused");
        assert!(
            matches!(error, ProviderError::ContentRefused { .. }),
            "{error:?}"
        );
        assert_eq!(fake.publish_count(), 0, "nothing recorded");
    }

    #[tokio::test]
    async fn a_scripted_failure_reaches_the_refund_path() {
        let fake = FakePlatform::new().with_polls_until_terminal(0);
        fake.fail_next_publish("video was flagged");
        let receipt = fake
            .publish(&credentials(), &request())
            .await
            .expect("accepted");

        let polled = fake
            .poll_publish_status(&credentials(), &receipt.handle)
            .await
            .expect("polls");
        assert_eq!(polled.state, PublishState::Failed);
        let error = polled.into_published().expect_err("failed");
        assert!(error.releases_usage());
        assert!(error.to_string().contains("flagged"), "{error}");
    }

    #[tokio::test]
    async fn a_scripted_error_fails_the_next_call_only() {
        let fake = FakePlatform::new();
        fake.push_error(ProviderError::RateLimited {
            provider: PROVIDER,
            retry_after: None,
            message: "slow down".to_owned(),
        });
        let error = fake
            .fetch_insights(&credentials(), "post")
            .await
            .expect_err("scripted");
        assert!(error.is_retriable());
        assert!(
            fake.fetch_insights(&credentials(), "post").await.is_ok(),
            "the queue is one deep"
        );
    }

    #[tokio::test]
    async fn a_stage_error_fails_the_stage_only() {
        let fake = FakePlatform::new();
        fake.push_stage_error(ProviderError::Unavailable {
            provider: PROVIDER,
            status: 503,
            message: "busy".to_owned(),
        });
        assert!(fake.stage(&credentials(), request()).await.is_err());
        let staged = fake
            .stage(&credentials(), request())
            .await
            .expect("the queue is one deep");
        assert_eq!(
            staged.staged.map(|media| media.platform).as_deref(),
            Some("tiktok")
        );
    }

    #[tokio::test]
    async fn polling_a_handle_nobody_issued_is_an_error_not_a_pending() {
        // A worker polling an unknown handle has lost track of a post; "still working on it" hides
        // that until the lease expires.
        let fake = FakePlatform::new();
        let error = fake
            .poll_publish_status(&credentials(), &PublishHandle::new("nope"))
            .await
            .expect_err("unknown");
        assert!(matches!(error, ProviderError::NotFound { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn what_was_published_is_readable_including_the_joined_body() {
        let fake = FakePlatform::new();
        fake.publish(&credentials(), &request()).await.expect("ok");
        let recorded = fake.last_publish().expect("recorded");
        assert_eq!(recorded.body_text, "the one thing nobody tells you #saas");
        assert_eq!(recorded.remote_id, "acc-1");
        assert_eq!(recorded.network, "tiktok");
        assert_eq!(
            fake.publish_count(),
            1,
            "the assertion that catches a double-post"
        );
    }

    #[tokio::test]
    async fn scripted_insights_win_over_the_defaults() {
        let fake = FakePlatform::new();
        let scripted = Insights {
            views: Some(121_400),
            likes: Some(9_104),
            comments: None,
            shares: None,
            saves: None,
            fetched_at: DateTime::from_timestamp(FAKE_EPOCH_SECONDS, 0).unwrap_or_default(),
        };
        fake.set_insights("post-1", scripted);
        assert_eq!(
            fake.fetch_insights(&credentials(), "post-1")
                .await
                .expect("ok"),
            scripted
        );
        let defaults = fake
            .fetch_insights(&credentials(), "post-2")
            .await
            .expect("ok");
        assert_ne!(defaults, scripted);
        assert_eq!(defaults.saves, None, "ViceVox reports no saves");
    }
}
