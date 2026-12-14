//! The vocabulary of a publish: the request, its receipt, and a post's numbers.
//!
//! A missing metric is `None`, never `0` (`ViceVox` reports no saves).

use std::fmt;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use looptake_core::{NetworkLimits, PlatformViolation, Ratio};
use serde::{Deserialize, Serialize};

use crate::error::{ProviderError, ProviderResult};
use crate::secret::ApiKey;
use crate::social::PROVIDER;

/// What a call needs about the `ViceVox` account it acts as.
#[derive(Debug, Clone)]
pub struct AccountCredentials {
    /// The `ViceVox` API key, opened from [`crate::social::TokenVault`] immediately before the call
    /// and dropped immediately after.
    pub api_key: ApiKey,
    /// The `ViceVox` account id.
    pub remote_id: String,
}

impl AccountCredentials {
    /// Credentials for one `ViceVox` account.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the account id is empty.
    pub fn new(api_key: ApiKey, remote_id: impl Into<String>) -> ProviderResult<Self> {
        let remote_id = remote_id.into();
        if remote_id.trim().is_empty() {
            return Err(ProviderError::Config(
                "this call needs the ViceVox account id",
            ));
        }
        Ok(Self { api_key, remote_id })
    }
}

/// The finished video, uploaded to `ViceVox` in [`super::SocialPlatform::stage`].
#[derive(Clone)]
pub struct UploadSource {
    /// The file.
    pub data: Bytes,
    /// Its content type: `video/mp4` or `video/quicktime`.
    pub mime: String,
}

impl fmt::Debug for UploadSource {
    /// Hand-written because the derived one prints the whole file into whatever captured the
    /// output — a `tracing` field, a test failure, a panic message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UploadSource")
            .field("len", &self.data.len())
            .field("mime", &self.mime)
            .finish()
    }
}

impl UploadSource {
    /// An empty slot, for a preview taken before the video exists.
    ///
    /// [`PublishRequest::validate`] refuses it, so it never reaches `ViceVox`.
    #[must_use]
    pub fn pending() -> Self {
        Self {
            data: Bytes::new(),
            mime: "video/mp4".to_owned(),
        }
    }

    /// Whether there is nothing to publish.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// The visibility of a video when it publishes.
pub use looptake_core::Visibility as Privacy;

/// The interaction switches TikTok exposes on a post. `ViceVox` sends them to TikTok accounts as
/// `allow_comments` and `allow_reuse`.
///
/// Defaults are all "allowed": comments off reduce distribution. An automation can carry a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Interaction {
    /// Turn comments off.
    pub disable_comment: bool,
    /// Turn duets off.
    pub disable_duet: bool,
    /// Turn stitches off.
    pub disable_stitch: bool,
}

/// The three switches in the shape the wire spells them.
///
/// `Option<bool>`, because "not stated" and an explicit `false` differ. Shared by the publisher
/// and `POST /posts/preview` so they cannot disagree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TikTokOptions {
    /// Turn comments off.
    #[serde(default)]
    pub disable_comment: Option<bool>,
    /// Turn duets off.
    #[serde(default)]
    pub disable_duet: Option<bool>,
    /// Turn stitches off.
    #[serde(default)]
    pub disable_stitch: Option<bool>,
}

impl TikTokOptions {
    /// The provider's own type, with anything unsaid left at its default.
    #[must_use]
    pub fn interaction(self) -> Interaction {
        Interaction {
            disable_comment: self.disable_comment.unwrap_or(false),
            disable_duet: self.disable_duet.unwrap_or(false),
            disable_stitch: self.disable_stitch.unwrap_or(false),
        }
    }
}

/// Everything a post carries into a publish, before there is a video to carry it with.
///
/// Turned into a [`PublishRequest`] only by [`PublishRequest::compose`], which both the publisher
/// (`apps/worker`) and `POST /posts/preview` (`apps/api`) call, so the preview shows exactly what
/// will be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishCopy {
    /// The caption body, without hashtags, after the target's override is applied (see
    /// `looptake_core::CopyOverride`).
    pub caption: String,
    /// Hashtags, with or without the leading `#`. The target's, on the same terms.
    pub hashtags: Vec<String>,
    /// The title the customer wrote for this target, where they wrote one.
    ///
    /// `None` uses [`derived_title`] off the caption's first line. Already blank-filtered by
    /// `CopyOverride::written_title`.
    pub title: Option<String>,
    /// The video's real length, once something has measured it. `None` before the file exists.
    pub duration_s: Option<u32>,
    /// The video's aspect ratio, on the same terms.
    pub ratio: Option<Ratio>,
    /// TikTok's interaction switches.
    pub interaction: Interaction,
    /// What the account holder has stated about this video.
    pub declarations: looptake_core::Declarations,
    /// The frame to ask for as the cover, in milliseconds: the poster of a video Looptake made.
    /// `None` for an upload, which leaves the network to pick.
    pub cover_ms: Option<u32>,
}

/// The title a target on `network` gets when the customer wrote none, derived from the caption.
///
/// The first caption line, cut on a character boundary to the shortest title limit of the
/// network's [`NetworkLimits`], in UTF-16 units. Used by both publish and preview.
#[must_use]
pub fn derived_title(caption: &str, network: &str) -> String {
    title_within(caption, NetworkLimits::of(network).max_title_units())
}

/// The title itself, against a limit passed in rather than looked up.
///
/// The limit is a parameter so a test can reach the second empty-title fallback (only hit when
/// `max` is smaller than the first character). YouTube refuses an empty title.
fn title_within(caption: &str, max: u32) -> String {
    let first_line = caption.lines().next().unwrap_or(caption).trim();
    let source = if first_line.is_empty() {
        UNTITLED
    } else {
        first_line
    };

    let mut title = String::new();
    let mut units = 0_u32;
    for character in source.chars() {
        let width = u32::try_from(character.len_utf16()).unwrap_or(2);
        if units + width > max {
            break;
        }
        units += width;
        title.push(character);
    }
    if title.trim().is_empty() {
        UNTITLED.to_owned()
    } else {
        title
    }
}

/// The title this target is given: the customer's own where they wrote one, derived otherwise.
///
/// A written title is never truncated; `apps/api` and [`PublishRequest::validate_composed`]
/// refuse one over the limit.
fn composed_title(network: &str, copy: &PublishCopy) -> String {
    match copy.title.as_deref().map(str::trim) {
        Some(written) if !written.is_empty() => written.to_owned(),
        _ => derived_title(&copy.caption, network),
    }
}

/// Media uploaded before the publish claim, and the account's network.
///
/// The upload sends nothing to the audience, so a failed upload is safe to retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedMedia {
    /// `ViceVox`'s id for the uploaded file.
    pub id: String,
    /// The account's network, such as `tiktok`.
    pub platform: String,
}

/// What a video with no usable first line is called.
///
/// YouTube refuses an empty title. A constant so the preview quotes the same placeholder.
pub const UNTITLED: &str = "New video";

/// One publish through `ViceVox`.
#[derive(Debug, Clone)]
pub struct PublishRequest {
    /// The network of the account it goes to, such as `tiktok`. It sets the limits
    /// [`Self::validate`] checks.
    pub network: String,
    /// The video.
    pub media: UploadSource,
    /// The caption body, without hashtags. Kept separate because the limit applies to the two
    /// joined together.
    pub caption: String,
    /// Hashtags, with or without the leading `#`.
    pub hashtags: Vec<String>,
    /// The title, for the networks that have one.
    pub title: Option<String>,
    /// Who can see it.
    pub privacy: Privacy,
    /// A board, page, channel or community, for the networks that have one.
    pub destination: Option<String>,
    /// Stable key for the post action, so a retried call posts once.
    pub idempotency_key: Option<String>,
    /// Media uploaded in [`super::SocialPlatform::stage`], before the publish claim.
    pub staged: Option<StagedMedia>,
    /// The video's real length, for the pre-flight check.
    pub duration_s: Option<u32>,
    /// The video's aspect ratio, for the same check.
    pub ratio: Option<Ratio>,
    /// TikTok's interaction switches.
    pub interaction: Interaction,
    /// Which frame to use as the cover, in milliseconds from the start. Sent to TikTok and
    /// Instagram accounts.
    pub cover_timestamp_ms: Option<u32>,
    /// What the account holder has stated about this video.
    ///
    /// Kept apart from [`Self::interaction`]: a declaration is a statement, not a preference.
    pub declarations: looptake_core::Declarations,
}

impl PublishRequest {
    /// A public publish of `media` with `caption` to an account on `network`.
    #[must_use]
    pub fn new(
        network: impl Into<String>,
        media: UploadSource,
        caption: impl Into<String>,
    ) -> Self {
        Self {
            network: network.into(),
            media,
            caption: caption.into(),
            hashtags: Vec::new(),
            title: None,
            privacy: Privacy::Public,
            destination: None,
            idempotency_key: None,
            staged: None,
            duration_s: None,
            ratio: None,
            interaction: Interaction::default(),
            cover_timestamp_ms: None,
            // Silent: a `Default` that answered `false` would make a statement in the customer's
            // name.
            declarations: looptake_core::Declarations::default(),
        }
    }

    /// Attach hashtags.
    #[must_use]
    pub fn with_hashtags<I, S>(mut self, hashtags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.hashtags = hashtags.into_iter().map(Into::into).collect();
        self
    }

    /// Set the title.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the visibility.
    #[must_use]
    pub const fn with_privacy(mut self, privacy: Privacy) -> Self {
        self.privacy = privacy;
        self
    }

    /// Declare the rendered length, so the check runs against the real number.
    #[must_use]
    pub const fn with_duration_s(mut self, duration_s: u32) -> Self {
        self.duration_s = Some(duration_s);
        self
    }

    /// Declare the aspect ratio.
    #[must_use]
    pub const fn with_ratio(mut self, ratio: Ratio) -> Self {
        self.ratio = Some(ratio);
        self
    }

    /// Set the interaction switches.
    #[must_use]
    pub const fn with_interaction(mut self, interaction: Interaction) -> Self {
        self.interaction = interaction;
        self
    }

    /// Set the cover frame.
    #[must_use]
    pub const fn with_cover_timestamp_ms(mut self, cover_timestamp_ms: u32) -> Self {
        self.cover_timestamp_ms = Some(cover_timestamp_ms);
        self
    }

    /// Carry the account holder's declarations.
    #[must_use]
    pub const fn with_declarations(mut self, declarations: looptake_core::Declarations) -> Self {
        self.declarations = declarations;
        self
    }

    /// Compose the request one target on `network` receives from the values a post carries.
    ///
    /// The single assembly point for the publisher (with the video) and the preview (with
    /// [`UploadSource::pending`]). `privacy` is [`Privacy::Public`] until the caller sets the
    /// target's visibility with [`Self::with_privacy`].
    #[must_use]
    pub fn compose(network: &str, copy: &PublishCopy, media: UploadSource) -> Self {
        Self {
            network: network.to_owned(),
            media,
            caption: copy.caption.clone(),
            hashtags: copy.hashtags.clone(),
            title: Some(composed_title(network, copy)),
            privacy: Privacy::Public,
            destination: None,
            idempotency_key: None,
            staged: None,
            duration_s: copy.duration_s,
            ratio: copy.ratio,
            interaction: copy.interaction,
            cover_timestamp_ms: copy.cover_ms,
            // One source only: what the customer stated at request time, off the post row.
            declarations: copy.declarations,
        }
    }

    /// The text `ViceVox` receives: caption then hashtags, each normalised to one `#`.
    ///
    /// Delegates to [`looptake_core::body_text`], so the API validator measures the same string.
    #[must_use]
    pub fn body_text(&self) -> String {
        looptake_core::platform::body_text(&self.caption, &self.hashtags)
    }

    /// Check the request against its network's limits before anything is spent.
    ///
    /// Every rule comes from [`NetworkLimits`], shared with the API validator, the dashboard
    /// counter and the docs.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when there is no video, and [`ProviderError::ContentRefused`]
    /// (terminal, refunding) with the limit the post breaks.
    pub fn validate(&self) -> ProviderResult<()> {
        if self.media.is_empty() {
            return Err(ProviderError::Config("a publish request has no video"));
        }
        self.validate_composed()
    }

    /// Everything [`Self::validate`] checks except that there is a video at all.
    ///
    /// For `POST /posts/preview`, taken before the file exists. Same check order as
    /// [`Self::validate`], so both name the same violation first.
    ///
    /// # Errors
    ///
    /// The same errors [`Self::validate`] raises, minus [`ProviderError::Config`].
    pub fn validate_composed(&self) -> ProviderResult<()> {
        let refuse = |violation: PlatformViolation| ProviderError::ContentRefused {
            provider: PROVIDER,
            reason: violation.to_string(),
        };

        let limits = NetworkLimits::of(&self.network);
        limits.validate_caption(&self.body_text()).map_err(refuse)?;
        if let Some(title) = &self.title {
            limits.validate_title(title).map_err(refuse)?;
        }
        if let Some(duration_s) = self.duration_s {
            limits.validate_duration(duration_s).map_err(refuse)?;
        }
        if let Some(ratio) = self.ratio {
            limits.validate_ratio(ratio).map_err(refuse)?;
        }
        Ok(())
    }
}

/// `ViceVox`'s handle on an in-flight publish: the post action's id.
///
/// Opaque: `apps/worker` stores it and passes it back; it never parses it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PublishHandle(String);

impl PublishHandle {
    /// Wrap a handle.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The stored form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PublishHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a publish is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublishState {
    /// Accepted, still running. Keep polling.
    Pending,
    /// Live.
    Published,
    /// It will not publish.
    Failed,
}

impl PublishState {
    /// Whether polling can stop.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Published | Self::Failed)
    }

    /// A stable token for logs and metric labels.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Published => "published",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for PublishState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a publish or a poll came back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishReceipt {
    /// The handle to poll with.
    pub handle: PublishHandle,
    /// Where it is.
    pub state: PublishState,
    /// The network's id for the finished post, once there is one.
    pub remote_id: Option<String>,
    /// The public URL, once there is one.
    pub permalink: Option<String>,
    /// The failure text, safe to show the customer.
    pub error: Option<String>,
}

impl PublishReceipt {
    /// A receipt for a publish that is still in flight.
    #[must_use]
    pub fn pending(handle: PublishHandle) -> Self {
        Self {
            handle,
            state: PublishState::Pending,
            remote_id: None,
            permalink: None,
            error: None,
        }
    }

    /// Whether polling can stop.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        self.state.is_terminal()
    }

    /// Turn a terminal receipt into the row `apps/worker` writes, or into the right failure.
    ///
    /// A failed publish must become a terminal [`ProviderError`], because terminal refunds.
    ///
    /// # Errors
    ///
    /// [`ProviderError::ContentRefused`] when the post was refused, [`ProviderError::Malformed`]
    /// when it claims success with no id or is not finished.
    pub fn into_published(self) -> ProviderResult<PublishedPost> {
        match self.state {
            PublishState::Published => {
                let Some(remote_id) = self.remote_id else {
                    return Err(ProviderError::Malformed {
                        provider: PROVIDER,
                        detail: format!("publish {} finished without a post id", self.handle),
                    });
                };
                Ok(PublishedPost {
                    remote_id,
                    permalink: self.permalink,
                })
            }
            PublishState::Failed => Err(ProviderError::ContentRefused {
                provider: PROVIDER,
                reason: self
                    .error
                    .unwrap_or_else(|| "the post was refused".to_owned()),
            }),
            PublishState::Pending => Err(ProviderError::Malformed {
                provider: PROVIDER,
                detail: format!("publish {} is not finished yet", self.handle),
            }),
        }
    }
}

/// A post that went live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedPost {
    /// Stored as `PostTarget.platform_post_id`.
    pub remote_id: String,
    /// `PostTarget.post_url`.
    pub permalink: Option<String>,
}

/// A post's numbers, as `ViceVox` reports them.
///
/// Every field is optional: a metric that is not reported is `None`, never `0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insights {
    /// Views or plays.
    pub views: Option<i64>,
    /// Likes.
    pub likes: Option<i64>,
    /// Comments.
    pub comments: Option<i64>,
    /// Shares, where the network exposes them.
    pub shares: Option<i64>,
    /// Saves or bookmarks, where the network exposes them.
    pub saves: Option<i64>,
    /// When this snapshot was taken, from the injected clock.
    pub fetched_at: DateTime<Utc>,
}

impl Insights {
    /// An empty snapshot at `fetched_at`.
    #[must_use]
    pub const fn empty(fetched_at: DateTime<Utc>) -> Self {
        Self {
            views: None,
            likes: None,
            comments: None,
            shares: None,
            saves: None,
            fetched_at,
        }
    }

    /// Whether anything was reported at all.
    ///
    /// Worth alerting on: a read that finds no counts is an empty snapshot, not an error.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.views.is_none()
            && self.likes.is_none()
            && self.comments.is_none()
            && self.shares.is_none()
            && self.saves.is_none()
    }

    /// Total engagement, counting only the metrics actually reported.
    #[must_use]
    pub fn engagement(&self) -> i64 {
        [self.likes, self.comments, self.shares, self.saves]
            .into_iter()
            .flatten()
            .fold(0_i64, i64::saturating_add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video() -> UploadSource {
        UploadSource {
            data: Bytes::from_static(b"mp4"),
            mime: "video/mp4".to_owned(),
        }
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    #[test]
    fn the_caption_and_the_hashtags_are_measured_together() {
        // A caption checked alone passes at 4 990 characters and is refused at publish time once
        // the hashtags are appended — after the render, after the schedule.
        let caption = "a".repeat(4_990);
        let request =
            PublishRequest::new("reddit", video(), caption).with_hashtags(["growth", "#saas"]);

        assert!(request.body_text().ends_with("#growth #saas"));
        assert_eq!(request.body_text().len(), 4_990 + 1 + 7 + 1 + 5);

        let error = request.validate().expect_err("over the 5000 limit");
        assert!(error.releases_usage(), "nothing was published");
        assert!(error.to_string().contains("5000"), "{error}");
    }

    #[test]
    fn hashtags_are_normalised_to_exactly_one_hash() {
        let request = PublishRequest::new("reddit", video(), "hook")
            .with_hashtags(["#one", "two", "  ", "#three  "]);
        assert_eq!(request.body_text(), "hook #one #two #three");
    }

    #[test]
    fn a_caption_that_is_only_hashtags_still_produces_a_body() {
        let request = PublishRequest::new("reddit", video(), "   ").with_hashtags(["only"]);
        assert_eq!(request.body_text(), "#only");
    }

    #[test]
    fn every_limit_is_checked_before_anything_is_spent() {
        // The rules come from `looptake_core::Platform`, so this is also the test that the two
        // crates have not drifted.
        let long_title = PublishRequest::new("reddit", video(), "hook").with_title("t".repeat(301));
        assert!(long_title.validate().is_err(), "300 is the title limit");
        PublishRequest::new("reddit", video(), "hook")
            .with_title("t".repeat(300))
            .validate()
            .expect("300 is the limit, inclusive");

        let long = PublishRequest::new("reddit", video(), "hook").with_duration_s(901);
        assert!(long.validate().is_err(), "900s is the ceiling");
        PublishRequest::new("reddit", video(), "hook")
            .with_duration_s(900)
            .validate()
            .expect("900s is the ceiling, inclusive");

        PublishRequest::new("reddit", video(), "hook")
            .with_ratio(Ratio::R16x9)
            .validate()
            .expect("landscape publishes");
    }

    #[test]
    fn a_request_meets_its_networks_limits() {
        // TikTok's caption limit is under ViceVox's, and the refusal names TikTok.
        let error = PublishRequest::new("tiktok", video(), "a".repeat(2_201))
            .validate()
            .expect_err("over TikTok's 2200");
        assert!(error.to_string().contains("tiktok"), "{error}");
        PublishRequest::new("x", video(), "a".repeat(2_201))
            .validate()
            .expect("x has ViceVox's limits");

        let landscape = |network: &str| {
            PublishRequest::new(network, video(), "hook")
                .with_ratio(Ratio::R16x9)
                .validate()
        };
        assert!(landscape("instagram").is_err(), "Reels are vertical");
        landscape("tiktok").expect("TikTok takes landscape");
        assert!(
            PublishRequest::new("youtube", video(), "hook")
                .with_duration_s(181)
                .validate()
                .is_err(),
            "a Short is at most 180s"
        );
        assert!(
            PublishRequest::new("youtube", video(), "hook")
                .with_title("t".repeat(101))
                .validate()
                .is_err(),
            "a written title over YouTube's limit is refused, not cut"
        );
    }

    #[test]
    fn a_derived_title_fits_the_title_the_network_takes() {
        let caption = "t".repeat(400);
        assert_eq!(derived_title(&caption, "youtube").len(), 100);
        assert_eq!(derived_title(&caption, "pinterest").len(), 100);
        assert_eq!(derived_title(&caption, "reddit").len(), 300);
        let request = PublishRequest::compose("youtube", &copy(), video());
        request.validate().expect("a derived title always fits");
    }

    #[test]
    fn an_empty_video_is_caught_before_a_call() {
        let request = PublishRequest::new("reddit", UploadSource::pending(), "hook");
        assert!(matches!(request.validate(), Err(ProviderError::Config(_))));
        request
            .validate_composed()
            .expect("a preview checks everything but the file");
    }

    #[test]
    fn a_video_never_prints_the_file() {
        let source = UploadSource {
            data: Bytes::from_static(b"ftypisomBINARY-FRAME-DATA"),
            mime: "video/mp4".to_owned(),
        };
        let rendered = format!("{source:?}");
        assert!(!rendered.contains("BINARY"), "{rendered}");
        assert!(rendered.contains("len: 25"), "{rendered}");
    }

    #[test]
    fn credentials_need_the_account_id() {
        let key = || ApiKey::new("key").expect("key");
        assert!(AccountCredentials::new(key(), "  ").is_err());
        assert_eq!(
            AccountCredentials::new(key(), "acc-1")
                .expect("credentials")
                .remote_id,
            "acc-1"
        );
    }

    #[test]
    fn a_failed_receipt_becomes_a_refunding_error() {
        // The reason `into_published` exists rather than a match at each call site: terminal is
        // what refunds, and a call site that forgets charges for a post that never happened.
        let receipt = PublishReceipt {
            handle: PublishHandle::new("v_01"),
            state: PublishState::Failed,
            remote_id: None,
            permalink: None,
            error: Some("video was flagged as spam".to_owned()),
        };
        let error = receipt.into_published().expect_err("failed");
        assert!(error.releases_usage());
        assert!(error.to_string().contains("spam"), "{error}");
    }

    #[test]
    fn a_success_with_no_post_id_is_a_contract_violation() {
        let receipt = PublishReceipt {
            handle: PublishHandle::new("v_01"),
            state: PublishState::Published,
            remote_id: None,
            permalink: None,
            error: None,
        };
        let error = receipt.into_published().expect_err("no id");
        assert!(
            matches!(error, ProviderError::Malformed { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn polling_a_pending_publish_for_a_result_is_an_error_not_an_empty_row() {
        let receipt = PublishReceipt::pending(PublishHandle::new("v_01"));
        assert!(!receipt.is_terminal());
        assert!(receipt.into_published().is_err());
    }

    #[test]
    fn an_unmeasurable_metric_stays_none_all_the_way_to_the_column() {
        let insights = Insights {
            views: Some(48_210),
            likes: Some(2_140),
            comments: Some(96),
            shares: None,
            saves: None,
            fetched_at: at("2026-08-12T09:00:00Z"),
        };
        assert!(!insights.is_empty());
        assert_eq!(
            insights.engagement(),
            2_140 + 96,
            "an absent metric contributes nothing"
        );

        let none = Insights::empty(at("2026-08-12T09:00:00Z"));
        assert!(none.is_empty(), "an empty read must be visible");
        assert_eq!(none.engagement(), 0);
    }

    // ── the composition both `apps/worker` and `apps/api` go through ──────────────────────────
    //
    // Title derivation: `POST /posts/preview` shows the customer this string, so it must match
    // what `ViceVox` receives.

    #[test]
    fn a_derived_title_is_cut_on_a_character_boundary() {
        // Slicing a `String` by byte index panics on a multi-byte character, and captions are full
        // of emoji. This is the one place a caption is truncated.
        let long = "\u{1f3ac}".repeat(200);
        let title = derived_title(&long, "reddit");
        assert!(title.encode_utf16().count() <= 300);
        assert!(!title.is_empty());
        assert!(long.starts_with(&title));
    }

    #[test]
    fn a_derived_title_takes_only_the_first_line() {
        // A title with a newline in it is rejected by YouTube.
        assert_eq!(
            derived_title(
                "The one thing nobody tells you\n\nAnd the rest of the caption",
                "reddit"
            ),
            "The one thing nobody tells you"
        );
    }

    #[test]
    fn an_empty_caption_still_produces_a_title() {
        // YouTube refuses an upload with no title, and a post whose caption is only hashtags is a
        // real thing customers write.
        assert_eq!(derived_title("", "reddit"), UNTITLED);
        assert_eq!(derived_title("   \n  ", "reddit"), UNTITLED);
    }

    #[test]
    fn a_title_the_limit_cuts_to_nothing_falls_back_rather_than_going_up_empty() {
        // `title_within` takes its limit as an argument so this branch is reachable: one UTF-16
        // unit of room and a first character that needs two.
        assert_eq!(title_within("\u{1f3ac} a film", 1), UNTITLED);
        // And the ordinary limit, where the same caption keeps its first character.
        assert_eq!(title_within("\u{1f3ac} a film", 100), "\u{1f3ac} a film");
    }

    fn copy() -> PublishCopy {
        PublishCopy {
            caption: "One stockout costs more than a year of forecasting".to_owned(),
            hashtags: vec!["retail".to_owned(), "#ops".to_owned()],
            title: None,
            duration_s: Some(12),
            ratio: Some(Ratio::R9x16),
            interaction: Interaction {
                disable_duet: true,
                ..Interaction::default()
            },
            declarations: looptake_core::Declarations {
                made_for_kids: Some(false),
                branded_content: Some(true),
                brand_organic: None,
                ai_generated: Some(true),
                contains_synthetic_media: Some(true),
            },
            cover_ms: Some(816),
        }
    }

    #[test]
    fn a_written_title_wins_over_the_derived_one() {
        let written = PublishCopy {
            title: Some("Why your stockroom is lying to you".to_owned()),
            ..copy()
        };
        assert_eq!(
            PublishRequest::compose("reddit", &written, video())
                .title
                .as_deref(),
            Some("Why your stockroom is lying to you")
        );
    }

    #[test]
    fn a_title_of_spaces_is_not_a_title_and_falls_back_to_the_derivation() {
        // A cleared input; YouTube would refuse a `"   "` title.
        for blank in ["", "   ", "\n", "\t \n"] {
            let copy = PublishCopy {
                title: Some(blank.to_owned()),
                ..copy()
            };
            assert_eq!(
                PublishRequest::compose("reddit", &copy, video()).title,
                Some(derived_title(&copy.caption, "reddit")),
                "a blank title of {blank:?} did not fall back to the derivation"
            );
        }
    }

    #[test]
    fn compose_carries_every_value_vicevox_is_sent() {
        // Field by field, so a value that stops being carried fails the test.
        let source = copy();
        let request = PublishRequest::compose("reddit", &source, video());
        assert_eq!(request.caption, source.caption);
        assert_eq!(request.hashtags, source.hashtags);
        assert_eq!(request.duration_s, source.duration_s);
        assert_eq!(request.ratio, source.ratio);
        assert_eq!(request.interaction, source.interaction);
        assert_eq!(request.declarations, source.declarations);
        assert_eq!(request.cover_timestamp_ms, Some(816));
        assert_eq!(
            request.body_text(),
            "One stockout costs more than a year of forecasting #retail #ops"
        );
        assert_eq!(
            request.title.as_deref(),
            Some("One stockout costs more than a year of forecasting")
        );
        // Not set by anything upstream, on any path. Asserted rather than assumed, because the
        // preview publishes it to the customer as a fact about their post.
        assert_eq!(request.privacy, Privacy::Public);
        // An upload has no poster instant, and nothing invents one.
        let upload = PublishCopy {
            cover_ms: None,
            ..source
        };
        assert_eq!(
            PublishRequest::compose("reddit", &upload, UploadSource::pending()).cover_timestamp_ms,
            None
        );
    }

    #[test]
    fn a_preview_and_a_publish_refuse_the_same_thing_for_the_same_reason() {
        // Whatever the publisher refuses, the preview refuses first, in the same words.
        let mut over_long = copy();
        over_long.caption = "x".repeat(5_400);
        let real = PublishRequest::compose("reddit", &over_long, video());
        let preview = PublishRequest::compose("reddit", &over_long, UploadSource::pending());
        assert_eq!(
            real.validate().unwrap_err().to_string(),
            preview.validate_composed().unwrap_err().to_string()
        );
    }

    #[test]
    fn an_unsaid_switch_is_not_a_no() {
        // `Option<bool>` on the wire and `bool` on the request: only a stated value may overwrite
        // the network's own default, which is what `interaction()` is for.
        assert_eq!(
            TikTokOptions::default().interaction(),
            Interaction::default()
        );
        assert_eq!(
            TikTokOptions {
                disable_duet: Some(true),
                ..TikTokOptions::default()
            }
            .interaction(),
            Interaction {
                disable_duet: true,
                ..Interaction::default()
            }
        );
    }
}
