//! The platforms, and their publishing rules as data.
//!
//! [`Platform::ViceVox`] is the only platform an account or a post target can have: every post goes
//! out through `ViceVox`. TikTok, Instagram and YouTube are networks ([`Platform::NETWORKS`]): trends,
//! remix sources and suggestion copy fitting use them, and a post to an account on one meets its
//! limits ([`NetworkLimits`]).
//!
//! Every number is a real platform limit, checked *before* a render is queued so a bad post fails
//! before it uses the plan or a worker. One `const` struct per platform feeds the API validator,
//! the dashboard's counters and the docs table from one place.

use crate::deck::Ratio;

/// A platform: a network, or `ViceVox`, which posts to the networks.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    strum::EnumIter,
)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// TikTok, as a network.
    TikTok,
    /// Instagram Reels, as a network.
    Instagram,
    /// YouTube Shorts, as a network.
    YouTube,
    /// A social account connected through `ViceVox`. The only account and post-target platform.
    ViceVox,
}

/// A string that does not identify a platform.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a supported platform")]
pub struct UnknownPlatform(pub String);

/// What one platform will accept. Fully `const`, so a validation allocates nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishingConstraints {
    /// Longest caption body, in UTF-16 code units. See [`Platform::validate_caption`] for why the
    /// unit is UTF-16 and not characters.
    pub max_caption_units: u32,
    /// Longest title, where the platform has a title distinct from the caption.
    pub max_title_units: Option<u32>,
    /// Most hashtags the platform will index. Instagram rejects a post over this limit.
    pub max_hashtags: u32,
    /// Shortest video accepted, in seconds.
    pub min_video_seconds: u32,
    /// Longest video accepted, in seconds.
    pub max_video_seconds: u32,
    /// Aspect ratios that publish without letterboxing.
    pub accepted_ratios: &'static [Ratio],
}

/// The vertical frame Reels and Shorts take.
const VERTICAL_ONLY: &[Ratio] = &[Ratio::R9x16];

/// TikTok accepts square and landscape uploads as well as vertical; they are letterboxed in the
/// feed but they do publish, and customers do repurpose 16:9 material.
const ALL_RATIOS: &[Ratio] = &[Ratio::R9x16, Ratio::R1x1, Ratio::R16x9];

const TIKTOK: PublishingConstraints = PublishingConstraints {
    max_caption_units: 2_200,
    max_title_units: None,
    max_hashtags: 30,
    min_video_seconds: 3,
    max_video_seconds: 600,
    accepted_ratios: ALL_RATIOS,
};

const INSTAGRAM: PublishingConstraints = PublishingConstraints {
    max_caption_units: 2_200,
    max_title_units: None,
    // Hard limit: Instagram rejects a 31st hashtag with a generic, transient-looking error.
    max_hashtags: 30,
    min_video_seconds: 3,
    max_video_seconds: 900,
    accepted_ratios: VERTICAL_ONLY,
};

const YOUTUBE: PublishingConstraints = PublishingConstraints {
    // A Short has a title and a description; the caption maps to the description.
    max_caption_units: 5_000,
    max_title_units: Some(100),
    // Past fifteen hashtags YouTube treats the set as spam and drops the video from search.
    max_hashtags: 15,
    // The floor catches a render glitch that produced a near-empty file.
    min_video_seconds: 1,
    max_video_seconds: 180,
    accepted_ratios: VERTICAL_ONLY,
};

const VICEVOX: PublishingConstraints = PublishingConstraints {
    max_caption_units: 5_000,
    max_title_units: Some(300),
    max_hashtags: 30,
    min_video_seconds: 1,
    max_video_seconds: 900,
    accepted_ratios: ALL_RATIOS,
};

/// Who can see a video when it publishes.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Everyone.
    #[default]
    Public,
    /// Followers or friends, as defined by the platform.
    Followers,
    /// Only the account owner.
    Private,
    /// People with the link.
    Unlisted,
}

impl Visibility {
    /// The API value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Followers => "followers",
            Self::Private => "private",
            Self::Unlisted => "unlisted",
        }
    }
}

impl std::str::FromStr for Visibility {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "public" => Ok(Self::Public),
            "followers" => Ok(Self::Followers),
            "private" => Ok(Self::Private),
            "unlisted" => Ok(Self::Unlisted),
            _ => Err("unknown visibility"),
        }
    }
}

/// The statements the **account holder** makes about a video, carried per post.
///
/// These are answers in the customer's name, so none is defaulted or derived. `None` means "not
/// stated", not `false`: `ViceVox` omits the field and the network's default stands. None is
/// required. `ViceVox` sends each where the network takes it: made for kids and the AI label on
/// YouTube, the AI label on TikTok and Instagram, paid partnership and own brand on TikTok.
///
/// [`Self::ai_generated`] and [`Self::contains_synthetic_media`] are separate because TikTok and
/// YouTube word the questions differently.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Declarations {
    /// YouTube: is this video made for children?
    #[serde(default)]
    pub made_for_kids: Option<bool>,
    /// TikTok: does this video promote a third party in a paid partnership?
    #[serde(default)]
    pub branded_content: Option<bool>,
    /// TikTok: does this video promote the creator's own business?
    #[serde(default)]
    pub brand_organic: Option<bool>,
    /// TikTok and Instagram: is this video AI-generated content?
    #[serde(default)]
    pub ai_generated: Option<bool>,
    /// YouTube: does this video contain synthetic or altered media? Sent as YouTube's AI label.
    #[serde(default)]
    pub contains_synthetic_media: Option<bool>,
}

impl Declarations {
    /// The path a caller writes to state the audience declaration. A test asserts each path
    /// matches its serde field name.
    pub const MADE_FOR_KIDS: &'static str = "declarations.madeForKids";
    /// The path a caller writes to disclose a paid partnership.
    pub const BRANDED_CONTENT: &'static str = "declarations.brandedContent";
    /// The path a caller writes to disclose self-promotion.
    pub const BRAND_ORGANIC: &'static str = "declarations.brandOrganic";
    /// The path a caller writes to say the video is AI-generated.
    pub const AI_GENERATED: &'static str = "declarations.aiGenerated";
    /// The path a caller writes to tell YouTube the video contains synthetic or altered media.
    pub const CONTAINS_SYNTHETIC_MEDIA: &'static str = "declarations.containsSyntheticMedia";
}

impl Platform {
    /// Every platform.
    pub const ALL: [Self; 4] = [Self::TikTok, Self::Instagram, Self::YouTube, Self::ViceVox];

    /// The networks that trends, remix sources and suggestion copy fitting use. None of them can be
    /// an account or a post target: posts go out through [`Self::ViceVox`].
    pub const NETWORKS: [Self; 3] = [Self::TikTok, Self::Instagram, Self::YouTube];

    /// The wire string, as it appears in `selectedAccounts` and in `PostTarget.platform`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TikTok => "tiktok",
            Self::Instagram => "instagram",
            Self::YouTube => "youtube",
            Self::ViceVox => "vicevox",
        }
    }

    /// The name shown to a person.
    #[must_use]
    pub const fn human_name(self) -> &'static str {
        match self {
            Self::TikTok => "TikTok",
            Self::Instagram => "Instagram Reels",
            Self::YouTube => "YouTube Shorts",
            Self::ViceVox => "ViceVox",
        }
    }

    /// What this platform accepts.
    #[must_use]
    pub const fn constraints(self) -> PublishingConstraints {
        match self {
            Self::TikTok => TIKTOK,
            Self::Instagram => INSTAGRAM,
            Self::YouTube => YOUTUBE,
            Self::ViceVox => VICEVOX,
        }
    }

    /// Check a caption against this platform.
    ///
    /// Length is counted in **UTF-16 code units**, not `char`s, as the platforms count it: an emoji
    /// is two units, a flag four.
    ///
    /// # Errors
    ///
    /// The first violation found.
    pub fn validate_caption(&self, s: &str) -> Result<(), PlatformViolation> {
        let constraints = self.constraints();

        let units = s.encode_utf16().count();
        let units = u32::try_from(units).unwrap_or(u32::MAX);
        if units > constraints.max_caption_units {
            return Err(PlatformViolation::CaptionTooLong {
                platform: *self,
                max: constraints.max_caption_units,
                found: units,
            });
        }

        let hashtags = count_hashtags(s);
        if hashtags > constraints.max_hashtags {
            return Err(PlatformViolation::TooManyHashtags {
                platform: *self,
                max: constraints.max_hashtags,
                found: hashtags,
            });
        }

        // Platforms reject control bytes with a transient-looking error that would retry forever.
        if s.chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
        {
            return Err(PlatformViolation::CaptionHasControlCharacters { platform: *self });
        }

        Ok(())
    }

    /// Check a title. A no-op on the platforms that have no separate title.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::TitleTooLong`].
    pub fn validate_title(&self, s: &str) -> Result<(), PlatformViolation> {
        let Some(max) = self.constraints().max_title_units else {
            return Ok(());
        };
        let found = u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX);
        if found > max {
            return Err(PlatformViolation::TitleTooLong {
                platform: *self,
                max,
                found,
            });
        }
        Ok(())
    }

    /// Check a video length in seconds.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::VideoTooShort`] or [`PlatformViolation::VideoTooLong`].
    pub fn validate_duration(&self, seconds: u32) -> Result<(), PlatformViolation> {
        let constraints = self.constraints();
        if seconds < constraints.min_video_seconds {
            return Err(PlatformViolation::VideoTooShort {
                platform: *self,
                min: constraints.min_video_seconds,
                found: seconds,
            });
        }
        if seconds > constraints.max_video_seconds {
            return Err(PlatformViolation::VideoTooLong {
                platform: *self,
                max: constraints.max_video_seconds,
                found: seconds,
            });
        }
        Ok(())
    }

    /// Check an aspect ratio.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::UnsupportedRatio`].
    pub fn validate_ratio(&self, ratio: Ratio) -> Result<(), PlatformViolation> {
        if self.constraints().accepted_ratios.contains(&ratio) {
            Ok(())
        } else {
            Err(PlatformViolation::UnsupportedRatio {
                platform: *self,
                ratio,
            })
        }
    }
}

/// The networks whose accounts take video in `ViceVox`'s post action. An account's
/// `vicevox_platform` is one of them.
pub const ACCOUNT_NETWORKS: [&str; 12] = [
    "tiktok",
    "instagram",
    "youtube",
    "facebook",
    "linkedin",
    "pinterest",
    "reddit",
    "x",
    "threads",
    "bluesky",
    "mastodon",
    "discord",
];

/// The limits a post to a `ViceVox` account on one network must meet.
///
/// An account on TikTok, Instagram or YouTube meets that network's [`Platform`] limits, checked
/// first so a refusal names the network, and `ViceVox`'s. Every other network meets `ViceVox`'s
/// only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkLimits {
    network: Option<Platform>,
    /// The longest title `ViceVox` sends to this network, in UTF-16 units. `None`: the network
    /// gets no title.
    title_units: Option<u32>,
}

impl NetworkLimits {
    /// The limits for an account on `network`, the `ViceVox` network name (`tiktok`, `reddit`).
    #[must_use]
    pub fn of(network: &str) -> Self {
        let platform = Platform::NETWORKS
            .into_iter()
            .find(|platform| platform.as_str() == network);
        let title_units = match network {
            // `ViceVox` refuses a pin title over 100 characters.
            "pinterest" => Some(100),
            "reddit" => Some(300),
            _ => platform.and_then(|platform| platform.constraints().max_title_units),
        };
        Self {
            network: platform,
            title_units,
        }
    }

    /// Whether `ViceVox` sends a title to this network.
    #[must_use]
    pub const fn sends_title(self) -> bool {
        self.title_units.is_some()
    }

    /// The platforms whose limits apply, the network's own first.
    fn platforms(self) -> impl Iterator<Item = Platform> {
        self.network.into_iter().chain([Platform::ViceVox])
    }

    /// Check a caption (with its hashtags) against each limit.
    ///
    /// # Errors
    ///
    /// The first violation found.
    pub fn validate_caption(self, s: &str) -> Result<(), PlatformViolation> {
        self.platforms()
            .try_for_each(|platform| platform.validate_caption(s))
    }

    /// Check a written title against each limit.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::TitleTooLong`].
    pub fn validate_title(self, s: &str) -> Result<(), PlatformViolation> {
        self.platforms()
            .try_for_each(|platform| platform.validate_title(s))?;
        let found = u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX);
        match self.title_units {
            Some(max) if found > max => Err(PlatformViolation::TitleTooLong {
                platform: self.network.unwrap_or(Platform::ViceVox),
                max,
                found,
            }),
            _ => Ok(()),
        }
    }

    /// Check a video length in seconds against each limit.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::VideoTooShort`] or [`PlatformViolation::VideoTooLong`].
    pub fn validate_duration(self, seconds: u32) -> Result<(), PlatformViolation> {
        self.platforms()
            .try_for_each(|platform| platform.validate_duration(seconds))
    }

    /// Check an aspect ratio against each limit.
    ///
    /// # Errors
    ///
    /// [`PlatformViolation::UnsupportedRatio`].
    pub fn validate_ratio(self, ratio: Ratio) -> Result<(), PlatformViolation> {
        self.platforms()
            .try_for_each(|platform| platform.validate_ratio(ratio))
    }

    /// The longest title each limit accepts, in UTF-16 units.
    #[must_use]
    pub fn max_title_units(self) -> u32 {
        self.platforms()
            .filter_map(|platform| platform.constraints().max_title_units)
            .chain(self.title_units)
            .min()
            .unwrap_or(u32::MAX)
    }
}

/// The text a platform actually receives: the caption, then the hashtags, each normalised to one
/// `#`.
///
/// Limits apply to this joined string, not to the caption alone. The single implementation for the
/// API, preview and provider. Empty hashtags are dropped; a tag that already has `#` keeps one.
#[must_use]
pub fn body_text(caption: &str, hashtags: &[String]) -> String {
    let mut body = caption.trim().to_owned();
    for tag in hashtags {
        let tag = tag.trim().trim_start_matches('#');
        if tag.is_empty() {
            continue;
        }
        if !body.is_empty() {
            body.push(' ');
        }
        body.push('#');
        body.push_str(tag);
    }
    body
}

/// A target's own words and settings, where the customer has written them.
///
/// The post keeps the shared words; a target carries only the difference. `None` inherits;
/// `Some(String::new())` is a real value (an empty caption). Use the methods for fallback so the
/// API, preview and publisher resolve it the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CopyOverride {
    /// The caption body, without hashtags. `None` inherits the post's.
    #[serde(default)]
    pub caption: Option<String>,
    /// The hashtags. `None` inherits the post's; `Some(vec![])` is no hashtags here.
    #[serde(default)]
    pub hashtags: Option<Vec<String>>,
    /// The title, for a network that has one.
    ///
    /// A post has no title of its own. `None` falls back to `looptake_providers::derived_title`.
    #[serde(default)]
    pub title: Option<String>,
    /// Who can see the video. The default is public.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// A board, page, channel or community, for a network that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
}

impl CopyOverride {
    /// Whether this override says nothing at all, so the target publishes the post's own words.
    #[must_use]
    pub const fn inherits_everything(&self) -> bool {
        self.caption.is_none()
            && self.hashtags.is_none()
            && self.title.is_none()
            && self.visibility.is_none()
            && self.destination.is_none()
    }

    /// The caption this target receives, given the post's own.
    #[must_use]
    pub fn caption<'a>(&'a self, post: &'a str) -> &'a str {
        self.caption.as_deref().unwrap_or(post)
    }

    /// The hashtags this target receives, given the post's own.
    #[must_use]
    pub fn hashtags<'a>(&'a self, post: &'a [String]) -> &'a [String] {
        self.hashtags.as_deref().unwrap_or(post)
    }

    /// The written title, once blank is treated as unwritten. YouTube refuses a blank title.
    #[must_use]
    pub fn written_title(&self) -> Option<&str> {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
    }

    /// The string this target is actually handed: [`body_text`] over both fallbacks.
    #[must_use]
    pub fn body_text(&self, post_caption: &str, post_hashtags: &[String]) -> String {
        body_text(self.caption(post_caption), self.hashtags(post_hashtags))
    }
}

/// Count hashtags in a caption.
///
/// A `#` counts only after whitespace or the start and before a word character, so `C#` and URL
/// fragments do not count.
fn count_hashtags(s: &str) -> u32 {
    let mut count = 0_u32;
    let mut previous_was_boundary = true;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#'
            && previous_was_boundary
            && let Some(next) = chars.peek()
            && (next.is_alphanumeric() || *next == '_')
        {
            count = count.saturating_add(1);
        }
        previous_was_boundary = c.is_whitespace();
    }
    count
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Platform {
    type Err = UnknownPlatform;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|platform| platform.as_str() == s)
            .ok_or_else(|| UnknownPlatform(s.chars().take(64).collect()))
    }
}

/// A post that a platform would refuse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlatformViolation {
    /// The caption exceeds the platform's limit.
    #[error("{platform}: caption is {found} UTF-16 units, over the {max} limit")]
    CaptionTooLong {
        /// Which platform.
        platform: Platform,
        /// The limit.
        max: u32,
        /// What was supplied.
        found: u32,
    },

    /// The caption has more hashtags than the platform indexes.
    #[error("{platform}: {found} hashtags, over the {max} limit")]
    TooManyHashtags {
        /// Which platform.
        platform: Platform,
        /// The limit.
        max: u32,
        /// What was supplied.
        found: u32,
    },

    /// The caption contains a control character the platform will reject.
    #[error("{platform}: caption contains a control character")]
    CaptionHasControlCharacters {
        /// Which platform.
        platform: Platform,
    },

    /// The title exceeds the platform's limit.
    #[error("{platform}: title is {found} UTF-16 units, over the {max} limit")]
    TitleTooLong {
        /// Which platform.
        platform: Platform,
        /// The limit.
        max: u32,
        /// What was supplied.
        found: u32,
    },

    /// The video is shorter than the platform accepts.
    #[error("{platform}: {found}s video is under the {min}s minimum")]
    VideoTooShort {
        /// Which platform.
        platform: Platform,
        /// The floor.
        min: u32,
        /// What was supplied.
        found: u32,
    },

    /// The video is longer than the platform accepts.
    #[error("{platform}: {found}s video is over the {max}s maximum")]
    VideoTooLong {
        /// Which platform.
        platform: Platform,
        /// The ceiling.
        max: u32,
        /// What was supplied.
        found: u32,
    },

    /// The platform will not publish this aspect ratio without letterboxing.
    #[error("{platform}: does not accept a {ratio} video")]
    UnsupportedRatio {
        /// Which platform.
        platform: Platform,
        /// The offending ratio.
        ratio: Ratio,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;
    use strum::IntoEnumIterator as _;

    #[test]
    fn platforms_round_trip_through_their_wire_strings() {
        for platform in Platform::iter() {
            assert_eq!(
                Platform::from_str(platform.as_str()).expect("parse"),
                platform
            );
            let json = serde_json::to_string(&platform).expect("encode");
            assert_eq!(json, format!("\"{}\"", platform.as_str()));
        }
        // The keys of `selectedAccounts`.
        assert_eq!(Platform::TikTok.as_str(), "tiktok");
        assert_eq!(Platform::Instagram.as_str(), "instagram");
        assert_eq!(Platform::YouTube.as_str(), "youtube");
        assert_eq!(Platform::ViceVox.as_str(), "vicevox");
        assert!(Platform::from_str("twitter").is_err());
        assert_eq!(Platform::iter().count(), Platform::ALL.len());
    }

    #[test]
    fn the_limits_are_the_real_ones() {
        let tiktok = Platform::TikTok.constraints();
        assert_eq!(tiktok.max_caption_units, 2_200);
        assert_eq!(
            (tiktok.min_video_seconds, tiktok.max_video_seconds),
            (3, 600)
        );

        let instagram = Platform::Instagram.constraints();
        assert_eq!(instagram.max_caption_units, 2_200);
        assert_eq!(
            (instagram.min_video_seconds, instagram.max_video_seconds),
            (3, 900)
        );
        assert_eq!(instagram.max_hashtags, 30);

        let youtube = Platform::YouTube.constraints();
        assert_eq!(youtube.max_title_units, Some(100));
        assert_eq!(youtube.max_video_seconds, 180);

        let vicevox = Platform::ViceVox.constraints();
        assert_eq!(vicevox.max_caption_units, 5_000);
        assert_eq!(vicevox.max_title_units, Some(300));
        assert_eq!(
            (vicevox.min_video_seconds, vicevox.max_video_seconds),
            (1, 900)
        );
    }

    #[test]
    fn a_caption_at_the_limit_is_accepted_and_one_past_it_is_not() {
        let at_limit = "a".repeat(2_200);
        Platform::TikTok
            .validate_caption(&at_limit)
            .expect("2200 is the limit, inclusive");

        let over = "a".repeat(2_201);
        assert_eq!(
            Platform::TikTok.validate_caption(&over),
            Err(PlatformViolation::CaptionTooLong {
                platform: Platform::TikTok,
                max: 2_200,
                found: 2_201
            })
        );
    }

    #[test]
    fn captions_are_measured_in_utf16_units_like_the_platforms_measure_them() {
        // The platforms count UTF-16 units, where an emoji is two, so `chars().count()` is wrong.
        let emoji = "\u{1f600}"; // one char, two UTF-16 units
        assert_eq!(emoji.chars().count(), 1);
        assert_eq!(emoji.encode_utf16().count(), 2);

        let caption = emoji.repeat(1_100);
        assert_eq!(
            caption.chars().count(),
            1_100,
            "well under the limit by characters"
        );
        Platform::TikTok
            .validate_caption(&caption)
            .expect("2200 units exactly");

        let over = emoji.repeat(1_101);
        let err = Platform::TikTok
            .validate_caption(&over)
            .expect_err("2202 units");
        assert_eq!(
            err,
            PlatformViolation::CaptionTooLong {
                platform: Platform::TikTok,
                max: 2_200,
                found: 2_202
            }
        );
    }

    #[test]
    fn instagram_refuses_a_thirty_first_hashtag() {
        // Instagram rejects the post with a generic, transient-looking error.
        let thirty = (0..30)
            .map(|i| format!("#tag{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        Platform::Instagram
            .validate_caption(&thirty)
            .expect("thirty is the limit");

        let thirty_one = format!("{thirty} #onemore");
        assert_eq!(
            Platform::Instagram.validate_caption(&thirty_one),
            Err(PlatformViolation::TooManyHashtags {
                platform: Platform::Instagram,
                max: 30,
                found: 31
            })
        );
    }

    #[test]
    fn youtube_stops_indexing_after_fifteen_hashtags() {
        let sixteen = (0..16)
            .map(|i| format!("#tag{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(matches!(
            Platform::YouTube.validate_caption(&sixteen),
            Err(PlatformViolation::TooManyHashtags {
                max: 15,
                found: 16,
                ..
            })
        ));
    }

    #[test]
    fn things_that_look_like_hashtags_and_are_not_do_not_count() {
        // `C#`, a URL fragment and a `#` inside a word are not hashtags.
        assert_eq!(count_hashtags("built with C# and F#"), 0);
        assert_eq!(count_hashtags("see https://x.com/p#section"), 0);
        assert_eq!(count_hashtags("ranked no.1 #1 #growth"), 2);
        assert_eq!(count_hashtags("#a #b\n#c\t#d"), 4);
        assert_eq!(count_hashtags("# not a tag"), 0);
        assert_eq!(count_hashtags("#under_score"), 1);
        assert_eq!(count_hashtags(""), 0);
    }

    #[test]
    fn a_control_character_in_a_caption_is_refused() {
        let caption = "hook\u{0}line";
        assert_eq!(
            Platform::TikTok.validate_caption(caption),
            Err(PlatformViolation::CaptionHasControlCharacters {
                platform: Platform::TikTok
            })
        );
        Platform::TikTok
            .validate_caption("line one\nline two\ttabbed")
            .expect("newlines and tabs are legitimate caption content");
    }

    #[test]
    fn video_lengths_are_checked_against_the_right_platform() {
        // A 240-second video publishes to TikTok and Instagram and is refused by YouTube Shorts.
        Platform::TikTok
            .validate_duration(240)
            .expect("under TikTok's 600s");
        Platform::Instagram
            .validate_duration(240)
            .expect("under Instagram's 900s");
        assert_eq!(
            Platform::YouTube.validate_duration(240),
            Err(PlatformViolation::VideoTooLong {
                platform: Platform::YouTube,
                max: 180,
                found: 240
            })
        );
    }

    #[test]
    fn a_video_below_the_floor_is_refused() {
        assert_eq!(
            Platform::TikTok.validate_duration(2),
            Err(PlatformViolation::VideoTooShort {
                platform: Platform::TikTok,
                min: 3,
                found: 2
            })
        );
        Platform::TikTok
            .validate_duration(3)
            .expect("3s is the floor, inclusive");
        Platform::YouTube
            .validate_duration(1)
            .expect("a Short can be one second");
        assert!(Platform::YouTube.validate_duration(0).is_err());
    }

    #[test]
    fn reels_and_shorts_are_vertical_only() {
        for platform in [Platform::Instagram, Platform::YouTube] {
            platform
                .validate_ratio(Ratio::R9x16)
                .expect("vertical is the point");
            assert_eq!(
                platform.validate_ratio(Ratio::R16x9),
                Err(PlatformViolation::UnsupportedRatio {
                    platform,
                    ratio: Ratio::R16x9
                })
            );
        }
        // TikTok does publish repurposed landscape material, letterboxed.
        Platform::TikTok
            .validate_ratio(Ratio::R16x9)
            .expect("TikTok accepts it");
    }

    #[test]
    fn of_the_networks_only_youtube_has_a_separate_title() {
        let long = "t".repeat(101);
        assert_eq!(
            Platform::YouTube.validate_title(&long),
            Err(PlatformViolation::TitleTooLong {
                platform: Platform::YouTube,
                max: 100,
                found: 101
            })
        );
        Platform::YouTube
            .validate_title(&"t".repeat(100))
            .expect("100 is the limit, inclusive");
        for platform in [Platform::TikTok, Platform::Instagram] {
            platform
                .validate_title(&long)
                .expect("these platforms have no title field");
        }
    }

    #[test]
    fn a_network_meets_its_own_limits_and_vicevoxs() {
        // TikTok's 2200 is under ViceVox's 5000, and the refusal names TikTok.
        let caption = "a".repeat(2_201);
        assert_eq!(
            NetworkLimits::of("tiktok").validate_caption(&caption),
            Err(PlatformViolation::CaptionTooLong {
                platform: Platform::TikTok,
                max: 2_200,
                found: 2_201
            })
        );
        NetworkLimits::of("reddit")
            .validate_caption(&caption)
            .expect("reddit has ViceVox's limits only");

        assert!(matches!(
            NetworkLimits::of("youtube").validate_title(&"t".repeat(101)),
            Err(PlatformViolation::TitleTooLong {
                platform: Platform::YouTube,
                ..
            })
        ));
        assert_eq!(NetworkLimits::of("youtube").max_title_units(), 100);
        assert_eq!(NetworkLimits::of("tiktok").max_title_units(), 300);
        assert_eq!(
            NetworkLimits::of("pinterest").validate_title(&"t".repeat(101)),
            Err(PlatformViolation::TitleTooLong {
                platform: Platform::ViceVox,
                max: 100,
                found: 101
            })
        );
        assert_eq!(NetworkLimits::of("pinterest").max_title_units(), 100);
        assert_eq!(NetworkLimits::of("reddit").max_title_units(), 300);
        assert!(NetworkLimits::of("youtube").sends_title());
        assert!(!NetworkLimits::of("tiktok").sends_title());
        assert!(!NetworkLimits::of("linkedin").sends_title());

        assert!(NetworkLimits::of("youtube").validate_duration(181).is_err());
        NetworkLimits::of("instagram")
            .validate_duration(900)
            .expect("Instagram and ViceVox both take 900s");
        assert!(NetworkLimits::of("tiktok").validate_duration(2).is_err());
        assert!(
            NetworkLimits::of("instagram")
                .validate_ratio(Ratio::R16x9)
                .is_err()
        );
        NetworkLimits::of("x")
            .validate_ratio(Ratio::R16x9)
            .expect("ViceVox takes landscape");
        // A `ViceVox` platform name is not a network.
        assert_eq!(NetworkLimits::of("vicevox"), NetworkLimits::of("linkedin"));
    }

    #[test]
    fn an_override_that_says_nothing_publishes_the_posts_own_words() {
        // Rows with all-null override columns must publish exactly the post's own words.
        let silent = CopyOverride::default();
        assert!(silent.inherits_everything());
        assert_eq!(silent.caption("the post's own"), "the post's own");
        let tags = vec!["#retail".to_owned()];
        assert_eq!(silent.hashtags(&tags), tags.as_slice());
        assert_eq!(silent.written_title(), None);
        assert_eq!(
            silent.body_text("the post's own", &tags),
            body_text("the post's own", &tags),
            "a silent override composes to anything other than the post's own body"
        );
    }

    #[test]
    fn an_empty_caption_is_a_value_and_not_an_absence() {
        // `Some("")` publishes the hashtags alone and must not read as `None`.
        let cleared = CopyOverride {
            caption: Some(String::new()),
            ..CopyOverride::default()
        };
        assert!(!cleared.inherits_everything());
        assert_eq!(cleared.caption("the post's own"), "");
        let tags = vec!["#retail".to_owned()];
        assert_eq!(cleared.body_text("the post's own", &tags), "#retail");
        // And the same for the tags: an empty list is "no hashtags here", not "inherit".
        let untagged = CopyOverride {
            hashtags: Some(Vec::new()),
            ..CopyOverride::default()
        };
        assert_eq!(untagged.hashtags(&tags), &[] as &[String]);
        assert_eq!(
            untagged.body_text("the post's own", &tags),
            "the post's own"
        );
    }

    #[test]
    fn each_half_falls_back_on_its_own() {
        // Caption and hashtags each fall back independently.
        let caption_only = CopyOverride {
            caption: Some("shorter, for TikTok".to_owned()),
            ..CopyOverride::default()
        };
        let tags = vec!["retail".to_owned(), "#ops".to_owned()];
        assert_eq!(
            caption_only.body_text("the long one", &tags),
            "shorter, for TikTok #retail #ops",
            "the post's hashtags did not survive a caption-only override"
        );
    }

    #[test]
    fn a_title_of_whitespace_is_unwritten() {
        // A cleared field. `written_title` decides this once for the API and the publisher.
        for blank in ["", " ", "\n", "\t  \n"] {
            let copy = CopyOverride {
                title: Some(blank.to_owned()),
                ..CopyOverride::default()
            };
            assert_eq!(copy.written_title(), None, "{blank:?} read as a title");
            // Still not inherited: `inherits_everything` answers about what is stored.
            assert!(!copy.inherits_everything());
        }
        assert_eq!(
            CopyOverride {
                title: Some("  A headline  ".to_owned()),
                ..CopyOverride::default()
            }
            .written_title(),
            Some("A headline"),
            "a written title is not trimmed"
        );
    }

    #[test]
    fn every_platform_accepts_the_vertical_frame_the_product_defaults_to() {
        // Every format except the 2x2 grid composes at 9:16. If a platform stopped accepting it,
        // the default path would break for everyone at once.
        for platform in Platform::ALL {
            assert!(
                platform
                    .constraints()
                    .accepted_ratios
                    .contains(&Ratio::R9x16),
                "{platform}"
            );
            assert!(platform.constraints().max_caption_units > 0, "{platform}");
            assert!(
                platform.constraints().min_video_seconds < platform.constraints().max_video_seconds,
                "{platform}"
            );
        }
    }

    #[test]
    fn the_declaration_field_names_are_the_ones_serde_writes() {
        // The constants are quoted in refusals, so they must match serde. Compared as sets, both
        // ways, so a new field with no constant also fails.
        let json = serde_json::to_value(Declarations {
            made_for_kids: Some(true),
            branded_content: Some(false),
            brand_organic: None,
            ai_generated: Some(true),
            contains_synthetic_media: Some(false),
        })
        .expect("encode");
        let written: std::collections::BTreeSet<String> = json
            .as_object()
            .expect("object")
            .keys()
            .map(Clone::clone)
            .collect();
        let named: std::collections::BTreeSet<String> = [
            Declarations::MADE_FOR_KIDS,
            Declarations::BRANDED_CONTENT,
            Declarations::BRAND_ORGANIC,
            Declarations::AI_GENERATED,
            Declarations::CONTAINS_SYNTHETIC_MEDIA,
        ]
        .into_iter()
        .map(|path| {
            path.strip_prefix("declarations.")
                .expect("every constant is a path under the body's own object")
                .to_owned()
        })
        .collect();
        assert_eq!(
            written, named,
            "a declaration serde writes with no constant naming it cannot be quoted in a refusal, \
             and a constant naming a field serde does not write sends a caller to a key that is \
             not there"
        );
        // A floor, so a reader that stops matching cannot report a clean sweep of nothing.
        assert!(named.len() >= 5, "{named:?}");
        // Unstated fields serialise as `null`, distinct from `false`.
        assert_eq!(json["brandOrganic"], serde_json::Value::Null);
    }

    #[test]
    fn a_misspelled_declaration_is_refused_rather_than_ignored() {
        // `deny_unknown_fields` makes a typo a 400 rather than a silent `None`.
        let typo = serde_json::json!({ "madeforKids": true });
        assert!(serde_json::from_value::<Declarations>(typo).is_err());
        let good = serde_json::json!({ "madeForKids": true });
        assert_eq!(
            serde_json::from_value::<Declarations>(good).expect("parse"),
            Declarations {
                made_for_kids: Some(true),
                ..Declarations::default()
            }
        );
        // Vendor spellings and near-misses are refused too.
        for wrong in [
            serde_json::json!({ "isAigc": true }),
            serde_json::json!({ "is_aigc": true }),
            serde_json::json!({ "syntheticMedia": true }),
            serde_json::json!({ "containsSynthethicMedia": true }),
        ] {
            assert!(
                serde_json::from_value::<Declarations>(wrong.clone()).is_err(),
                "{wrong}"
            );
        }
        assert_eq!(
            serde_json::from_value::<Declarations>(
                serde_json::json!({ "aiGenerated": true, "containsSyntheticMedia": false })
            )
            .expect("parse"),
            Declarations {
                ai_generated: Some(true),
                contains_synthetic_media: Some(false),
                ..Declarations::default()
            }
        );
    }
}
