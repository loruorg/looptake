//! AI video: talking heads, motion clones, text-to-clip and stitching.
//!
//! Renders take minutes, so the contract is asynchronous: [`VideoProvider::submit`] returns a
//! durable [`ProviderJobId`] (stored before the first poll, so a restart resumes the same job) and
//! [`VideoProvider::poll`] returns a [`VideoJobState`]. Status is [`looptake_core::VideoStatus`].

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use looptake_core::{Ratio, UsageKind, VideoStatus};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::error::{ProviderError, ProviderResult};

/// The short name this integration is logged under.
const PROVIDER: &str = "video";

/// The longest clip any of the three destinations accepts, in seconds (Instagram's 15 minutes).
pub const MAX_VIDEO_SECONDS: u32 = 900;

/// A provider-side job handle. A newtype so it cannot be confused with another id string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderJobId(String);

impl ProviderJobId {
    /// Wrap a handle the provider gave us.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The handle itself.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderJobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What kind of video to make. One enum, so all modes share one submit/poll/cancel lifecycle.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoJobSpec {
    /// A still portrait, a script and a voice, driven into a speaking clip.
    TalkingHead {
        /// The portrait.
        image_url: String,
        /// What they say.
        script: String,
        /// Which voice.
        voice_id: String,
        /// BCP-47 language tag, e.g. `"en-US"`.
        language: String,
        /// What plays behind the presenter: a still (app screenshot) or a clip (demo footage),
        /// composited by the provider. `None` is a presenter alone. Required by formats such as
        /// `green-screen-mobile` and `talking-head-green-screen`.
        background_url: Option<String>,
        /// Requested length in seconds; the provider may return slightly less.
        duration_s: u32,
    },
    /// A still portrait driven by the motion of a reference video — the character-swap and
    /// clone-video formats.
    MotionClone {
        /// The face to apply.
        image_url: String,
        /// The performance to copy.
        driving_video_url: String,
        /// Requested length in seconds.
        duration_s: u32,
    },
    /// A clip generated from a prompt, with no source media.
    TextToClip {
        /// What to generate.
        prompt: String,
        /// The frame shape.
        ratio: Ratio,
        /// Requested length in seconds.
        duration_s: u32,
    },
    /// Two or more of the customer's own clips, played one after another (the `hook-demo` format).
    Stitch {
        /// The clips, in the order they play. At least two; one clip is not a join.
        clips: Vec<String>,
        /// The frame shape.
        ratio: Ratio,
        /// Requested length in seconds, across the whole join.
        duration_s: u32,
    },
}

impl VideoJobSpec {
    /// The wire discriminator, and the label this job is logged and metered under.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::TalkingHead { .. } => "talking_head",
            Self::MotionClone { .. } => "motion_clone",
            Self::TextToClip { .. } => "text_to_clip",
            Self::Stitch { .. } => "stitch",
        }
    }

    /// The requested length.
    #[must_use]
    pub const fn duration_s(&self) -> u32 {
        match self {
            Self::TalkingHead { duration_s, .. }
            | Self::MotionClone { duration_s, .. }
            | Self::TextToClip { duration_s, .. }
            | Self::Stitch { duration_s, .. } => *duration_s,
        }
    }

    /// What this job costs, in micro-USD, from [`UsageKind`]. A talking head is priced per second,
    /// the others per render.
    #[must_use]
    pub fn usage_micros(&self) -> i64 {
        match self {
            Self::TalkingHead { duration_s, .. } => {
                UsageKind::InfluencerVideoPerSecond.cost(*duration_s)
            }
            // Per render: a join runs no model, so it is not priced as a premium generation.
            Self::MotionClone { .. } | Self::Stitch { .. } => UsageKind::StudioRender.cost(1),
            Self::TextToClip { .. } => UsageKind::PremiumVideo.cost(1),
        }
    }

    /// Check the job before it is submitted or debited.
    pub fn validate(&self) -> ProviderResult<()> {
        let duration = self.duration_s();
        if duration == 0 {
            return Err(ProviderError::Config("a video job has zero duration"));
        }
        if duration > MAX_VIDEO_SECONDS {
            return Err(ProviderError::Config(
                "a video job is longer than any platform accepts",
            ));
        }
        match self {
            Self::TalkingHead {
                image_url,
                script,
                voice_id,
                language,
                ..
            } => {
                require(image_url, "talking head has no portrait")?;
                require(script, "talking head has an empty script")?;
                require(voice_id, "talking head has no voice")?;
                require(language, "talking head has no language")?;
            }
            Self::MotionClone {
                image_url,
                driving_video_url,
                ..
            } => {
                require(image_url, "motion clone has no portrait")?;
                require(driving_video_url, "motion clone has no driving video")?;
            }
            Self::TextToClip { prompt, .. } => require(prompt, "text-to-clip has an empty prompt")?,
            Self::Stitch { clips, .. } => {
                // At least two: a single clip would silently render half of a `hook-demo`.
                if clips.len() < 2 {
                    return Err(ProviderError::Config("a stitch has fewer than two clips"));
                }
                for clip in clips {
                    require(clip, "a stitch has an empty clip URL")?;
                }
            }
        }
        Ok(())
    }
}

fn require(value: &str, message: &'static str) -> ProviderResult<()> {
    if value.trim().is_empty() {
        Err(ProviderError::Config(message))
    } else {
        Ok(())
    }
}

/// What kind of file an output is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoOutputKind {
    /// The rendered clip.
    Video,
    /// A poster frame.
    Thumbnail,
    /// A separate audio track, when the provider returns one.
    Audio,
}

/// One file a finished job produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoOutput {
    /// What it is.
    pub kind: VideoOutputKind,
    /// Where it is. Expiring vendor URL; re-hosted before it is stored on a row.
    pub url: String,
    /// Actual length, when the provider reports one. The platform duration checks in
    /// `looptake_core::Platform` use it, not the requested length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
}

/// Where a job is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoJobState {
    /// The job.
    pub id: ProviderJobId,
    /// The state machine position, shared with the database and the API.
    pub status: VideoStatus,
    /// Rough progress, `0..=100`. Display only — never used to decide anything.
    pub progress_percent: u8,
    /// The files, populated once the status is [`VideoStatus::Ready`].
    pub outputs: Vec<VideoOutput>,
    /// Why it failed, when it did.
    pub error: Option<String>,
}

impl VideoJobState {
    /// Whether polling can stop.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }

    /// The clip, if there is one.
    #[must_use]
    pub fn video_url(&self) -> Option<&str> {
        self.outputs
            .iter()
            .find(|output| output.kind == VideoOutputKind::Video)
            .map(|output| output.url.as_str())
    }

    /// Turn a terminal state into a result the worker can act on. A failed job becomes a terminal
    /// [`ProviderError`], so it refunds without each call site remembering to.
    ///
    /// # Errors
    ///
    /// [`ProviderError::ContentRefused`] when the provider failed the job,
    /// [`ProviderError::Malformed`] when it reported success with no video.
    pub fn into_outputs(self) -> ProviderResult<Vec<VideoOutput>> {
        match self.status {
            VideoStatus::Ready if self.video_url().is_some() => Ok(self.outputs),
            VideoStatus::Ready => Err(ProviderError::Malformed {
                provider: PROVIDER,
                detail: format!("job {} is ready with no video output", self.id),
            }),
            VideoStatus::Failed => Err(ProviderError::ContentRefused {
                provider: PROVIDER,
                reason: self.error.unwrap_or_else(|| "the render failed".to_owned()),
            }),
            VideoStatus::Queued | VideoStatus::Processing => Err(ProviderError::Malformed {
                provider: PROVIDER,
                detail: format!("job {} is not finished yet", self.id),
            }),
        }
    }
}

/// Asynchronous video generation.
#[async_trait]
pub trait VideoProvider: fmt::Debug + Send + Sync {
    /// The provider's short name.
    fn name(&self) -> &'static str;

    /// Start a job. Returns as soon as the provider has accepted it.
    async fn submit(&self, spec: &VideoJobSpec) -> ProviderResult<ProviderJobId>;

    /// Ask where a job is.
    async fn poll(&self, id: &ProviderJobId) -> ProviderResult<VideoJobState>;

    /// Ask the provider to stop, and stop paying for, a job.
    async fn cancel(&self, id: &ProviderJobId) -> ProviderResult<()>;

    /// The bytes behind an output URL that needs our credentials. `None` means it is a plain
    /// public URL; fetch it through the guard.
    async fn fetch_output(&self, _url: &str) -> ProviderResult<Option<bytes::Bytes>> {
        Ok(None)
    }
}

// ---------------------------------------------------------------------------------------------
// The deterministic fake.
// ---------------------------------------------------------------------------------------------

/// An in-memory [`VideoProvider`] that advances one step per poll, so the worker's polling loop
/// and terminal-state handling are exercised.
#[derive(Debug)]
pub struct FakeVideoProvider {
    state: Mutex<FakeVideoState>,
    polls_until_ready: u32,
}

#[derive(Debug, Default)]
struct FakeVideoState {
    jobs: BTreeMap<String, FakeJob>,
    submit_failures: VecDeque<ProviderError>,
    sequence: u64,
}

#[derive(Debug)]
struct FakeJob {
    spec: VideoJobSpec,
    polls: u32,
    fail: bool,
    cancelled: bool,
}

impl Default for FakeVideoProvider {
    fn default() -> Self {
        Self::new(2)
    }
}

impl FakeVideoProvider {
    /// A fake whose jobs become ready after `polls_until_ready` polls.
    #[must_use]
    pub fn new(polls_until_ready: u32) -> Self {
        Self {
            state: Mutex::new(FakeVideoState::default()),
            polls_until_ready,
        }
    }

    /// Make the next submission fail.
    pub fn push_submit_error(&self, error: ProviderError) {
        self.lock().submit_failures.push_back(error);
    }

    /// Make an already-submitted job fail instead of succeeding.
    pub fn fail_job(&self, id: &ProviderJobId) {
        if let Some(job) = self.lock().jobs.get_mut(id.as_str()) {
            job.fail = true;
        }
    }

    /// How many jobs have been submitted.
    #[must_use]
    pub fn job_count(&self) -> usize {
        self.lock().jobs.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeVideoState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl VideoProvider for FakeVideoProvider {
    fn name(&self) -> &'static str {
        "fake-video"
    }

    async fn submit(&self, spec: &VideoJobSpec) -> ProviderResult<ProviderJobId> {
        spec.validate()?;
        let mut state = self.lock();
        if let Some(error) = state.submit_failures.pop_front() {
            return Err(error);
        }
        state.sequence += 1;
        let sequence = state.sequence;
        let mut hasher = Sha256::new();
        hasher.update(spec.kind().as_bytes());
        hasher.update(sequence.to_le_bytes());
        let digest = crate::image::hex_prefix(&hasher.finalize(), 6);
        let id = format!("vj_{digest}");
        state.jobs.insert(
            id.clone(),
            FakeJob {
                spec: spec.clone(),
                polls: 0,
                fail: false,
                cancelled: false,
            },
        );
        Ok(ProviderJobId::new(id))
    }

    async fn poll(&self, id: &ProviderJobId) -> ProviderResult<VideoJobState> {
        let polls_until_ready = self.polls_until_ready;
        let mut state = self.lock();
        let Some(job) = state.jobs.get_mut(id.as_str()) else {
            return Err(ProviderError::NotFound {
                provider: "fake-video",
                resource: format!("job {id}"),
            });
        };
        job.polls += 1;

        if job.cancelled || job.fail {
            return Ok(VideoJobState {
                id: id.clone(),
                status: VideoStatus::Failed,
                progress_percent: 0,
                outputs: Vec::new(),
                error: Some(
                    if job.cancelled {
                        "cancelled"
                    } else {
                        "the render failed"
                    }
                    .to_owned(),
                ),
            });
        }

        if job.polls >= polls_until_ready {
            let duration_ms = job.spec.duration_s().saturating_mul(1_000);
            return Ok(VideoJobState {
                id: id.clone(),
                status: VideoStatus::Ready,
                progress_percent: 100,
                outputs: vec![
                    VideoOutput {
                        kind: VideoOutputKind::Video,
                        url: format!("https://fake.looptake.test/videos/{id}.mp4"),
                        duration_ms: Some(duration_ms),
                    },
                    VideoOutput {
                        kind: VideoOutputKind::Thumbnail,
                        url: format!("https://fake.looptake.test/videos/{id}.jpg"),
                        duration_ms: None,
                    },
                ],
                error: None,
            });
        }

        Ok(VideoJobState {
            id: id.clone(),
            status: VideoStatus::Processing,
            progress_percent: u8::try_from(job.polls * 100 / polls_until_ready.max(1))
                .unwrap_or(99)
                .min(99),
            outputs: Vec::new(),
            error: None,
        })
    }

    async fn cancel(&self, id: &ProviderJobId) -> ProviderResult<()> {
        let mut state = self.lock();
        match state.jobs.get_mut(id.as_str()) {
            Some(job) => {
                job.cancelled = true;
                Ok(())
            }
            None => Err(ProviderError::NotFound {
                provider: "fake-video",
                resource: format!("job {id}"),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talking_head(duration_s: u32) -> VideoJobSpec {
        VideoJobSpec::TalkingHead {
            image_url: "https://cdn/face.png".to_owned(),
            script: "here is the thing".to_owned(),
            voice_id: "voice_1".to_owned(),
            language: "en-US".to_owned(),
            background_url: None,
            duration_s,
        }
    }

    #[test]
    fn pricing_comes_from_the_one_place_it_is_written_down() {
        // Per second for a talking head, a flat premium clip for the other three.
        assert_eq!(
            talking_head(20).usage_micros(),
            UsageKind::InfluencerVideoPerSecond.cost(20)
        );
        assert_eq!(
            VideoJobSpec::MotionClone {
                image_url: "a".to_owned(),
                driving_video_url: "b".to_owned(),
                duration_s: 10,
            }
            .usage_micros(),
            UsageKind::StudioRender.cost(1)
        );
        assert_eq!(
            VideoJobSpec::TextToClip {
                prompt: "p".to_owned(),
                ratio: Ratio::R9x16,
                duration_s: 8,
            }
            .usage_micros(),
            UsageKind::PremiumVideo.cost(1)
        );
        // The studio's flat render price, as `POST /content/hook-demo` reserves: a join runs no
        // model.
        assert_eq!(
            VideoJobSpec::Stitch {
                clips: vec!["a".to_owned(), "b".to_owned()],
                ratio: Ratio::R9x16,
                duration_s: 12,
            }
            .usage_micros(),
            UsageKind::StudioRender.cost(1)
        );
    }

    #[test]
    fn a_job_is_validated_before_it_is_debited() {
        assert!(talking_head(0).validate().is_err(), "zero duration");
        assert!(
            talking_head(1_000).validate().is_err(),
            "longer than any platform accepts"
        );
        assert!(talking_head(30).validate().is_ok());

        let no_face = VideoJobSpec::TalkingHead {
            image_url: String::new(),
            script: "s".to_owned(),
            voice_id: "v".to_owned(),
            language: "en".to_owned(),
            background_url: None,
            duration_s: 5,
        };
        assert!(no_face.validate().is_err());

        // A join needs two clips; one would silently render half of a `hook-demo`.
        let one_clip = VideoJobSpec::Stitch {
            clips: vec!["https://cdn/hook.mp4".to_owned()],
            ratio: Ratio::R9x16,
            duration_s: 12,
        };
        assert!(one_clip.validate().is_err());
        let blank = VideoJobSpec::Stitch {
            clips: vec!["https://cdn/hook.mp4".to_owned(), String::new()],
            ratio: Ratio::R9x16,
            duration_s: 12,
        };
        assert!(blank.validate().is_err());
        let joined = VideoJobSpec::Stitch {
            clips: vec![
                "https://cdn/hook.mp4".to_owned(),
                "https://cdn/demo.mp4".to_owned(),
            ],
            ratio: Ratio::R9x16,
            duration_s: 12,
        };
        assert!(joined.validate().is_ok());
    }

    #[test]
    fn a_failed_job_becomes_a_refundable_error() {
        // A failed render releases its usage.
        let failed = VideoJobState {
            id: ProviderJobId::new("vj_2"),
            status: VideoStatus::Failed,
            progress_percent: 0,
            outputs: Vec::new(),
            error: Some("the face was not detected".to_owned()),
        };
        let error = failed.into_outputs().expect_err("failed");
        assert!(error.releases_usage());
        assert!(error.to_string().contains("face"), "{error}");
    }

    #[test]
    fn a_ready_job_with_no_video_is_not_a_success() {
        let empty = VideoJobState {
            id: ProviderJobId::new("vj_3"),
            status: VideoStatus::Ready,
            progress_percent: 100,
            outputs: vec![VideoOutput {
                kind: VideoOutputKind::Thumbnail,
                url: "https://cdn/t.jpg".to_owned(),
                duration_ms: None,
            }],
            error: None,
        };
        assert!(
            empty.into_outputs().is_err(),
            "a thumbnail alone is not a video"
        );
    }

    #[tokio::test]
    async fn the_fake_walks_the_whole_lifecycle() {
        let fake = FakeVideoProvider::new(3);
        let id = fake.submit(&talking_head(10)).await.expect("submitted");

        let first = fake.poll(&id).await.expect("poll");
        assert_eq!(first.status, VideoStatus::Processing);
        assert!(!first.is_terminal(), "the worker must keep polling");

        assert_eq!(
            fake.poll(&id).await.expect("poll").status,
            VideoStatus::Processing
        );

        let ready = fake.poll(&id).await.expect("poll");
        assert_eq!(ready.status, VideoStatus::Ready);
        assert_eq!(
            ready.outputs.first().and_then(|o| o.duration_ms),
            Some(10_000)
        );
    }

    #[tokio::test]
    async fn the_fake_reports_an_unknown_job_rather_than_inventing_one() {
        let fake = FakeVideoProvider::default();
        let error = fake
            .poll(&ProviderJobId::new("nope"))
            .await
            .expect_err("unknown");
        assert!(matches!(error, ProviderError::NotFound { .. }), "{error:?}");
    }

    #[tokio::test]
    async fn a_cancelled_fake_job_polls_as_failed() {
        let fake = FakeVideoProvider::new(5);
        let id = fake.submit(&talking_head(10)).await.expect("submitted");
        fake.cancel(&id).await.expect("cancelled");
        let state = fake.poll(&id).await.expect("poll");
        assert_eq!(state.status, VideoStatus::Failed);
        assert!(state.into_outputs().expect_err("failed").releases_usage());
    }

    #[tokio::test]
    async fn fake_job_ids_are_unique_per_submission() {
        let fake = FakeVideoProvider::default();
        let a = fake.submit(&talking_head(5)).await.expect("ok");
        let b = fake.submit(&talking_head(5)).await.expect("ok");
        assert_ne!(a, b, "two submissions must not share a handle");
        assert_eq!(fake.job_count(), 2);
    }
}
