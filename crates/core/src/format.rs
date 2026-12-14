//! The eighteen formats, and the one place their names and descriptions live.
//!
//! A format decides whether a piece renders from a deck or an AI provider (and so uses the plan's budget),
//! and its aspect ratio. [`Format::blurb`] is the single source for the description shown on the
//! marketing site, API docs, CLI and MCP server.

use crate::deck::Ratio;

/// One of the eighteen formats.
///
/// Wire strings are single lowercase words (`walloftext`). They are marketing URL path components
/// and stored API values, so changing one is a breaking change.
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
    strum::Display,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Format {
    // ---- Turbo: rendered from a deck, no AI media spend ----
    /// Bold full-frame typography.
    WallOfText,
    /// A stack of cards.
    Slideshow,
    /// A presenter keyed onto a backdrop.
    GreenScreen,

    // ---- Studio: produced by an AI media provider, uses the budget ----
    /// An AI presenter delivering a script to camera.
    TalkingHead,
    /// Creator-style testimonial.
    Ugc,
    /// A new face in an existing video.
    CharacterSwap,
    /// A numbered countdown.
    Listicle,
    /// A tier list.
    Ranking,
    /// A question on screen and an answer.
    AskMeAnything,
    /// Two panes, side by side.
    SplitScreen,
    /// Four panes at once.
    Grid2x2,
    /// A single image resolving out of the dark.
    FadeIn,
    /// A borrowed hook cut into your own demo.
    HookDemo,
    /// A two-shot question and answer.
    Interview,
    /// A presenter holding the product.
    ProductSpokesperson,
    /// A presenter beside an app screen recording.
    GreenScreenMobile,
    /// A shot-for-shot recreation of a video that is already working.
    CloneVideo,
    /// One number, animated.
    StatVideo,
}

/// A string that is not one of the eighteen formats.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known format")]
pub struct UnknownFormat(pub String);

impl Format {
    /// Every format, Turbo first.
    ///
    /// The order the pricing page and format picker use: free formats first.
    pub const ALL: [Self; 18] = [
        Self::WallOfText,
        Self::Slideshow,
        Self::GreenScreen,
        Self::TalkingHead,
        Self::Ugc,
        Self::CharacterSwap,
        Self::Listicle,
        Self::Ranking,
        Self::AskMeAnything,
        Self::SplitScreen,
        Self::Grid2x2,
        Self::FadeIn,
        Self::HookDemo,
        Self::Interview,
        Self::ProductSpokesperson,
        Self::GreenScreenMobile,
        Self::CloneVideo,
        Self::StatVideo,
    ];

    /// The three Turbo formats, in canonical order.
    pub const TURBO: [Self; 3] = [Self::WallOfText, Self::Slideshow, Self::GreenScreen];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WallOfText => "walloftext",
            Self::Slideshow => "slideshow",
            Self::GreenScreen => "greenscreen",
            Self::TalkingHead => "talkinghead",
            Self::Ugc => "ugc",
            Self::CharacterSwap => "characterswap",
            Self::Listicle => "listicle",
            Self::Ranking => "ranking",
            Self::AskMeAnything => "askmeanything",
            Self::SplitScreen => "splitscreen",
            Self::Grid2x2 => "grid2x2",
            Self::FadeIn => "fadein",
            Self::HookDemo => "hookdemo",
            Self::Interview => "interview",
            Self::ProductSpokesperson => "productspokesperson",
            Self::GreenScreenMobile => "greenscreenmobile",
            Self::CloneVideo => "clonevideo",
            Self::StatVideo => "statvideo",
        }
    }

    /// Whether this format renders from a deck with no AI media spend.
    ///
    /// "Turbo" is a pricing-page promise, so adding a format here changes what plans include.
    #[must_use]
    pub const fn is_turbo(self) -> bool {
        matches!(self, Self::WallOfText | Self::Slideshow | Self::GreenScreen)
    }

    /// Whether producing this format calls a model, and so uses the budget.
    ///
    /// Derived from [`Self::is_turbo`] so the two cannot disagree.
    #[must_use]
    pub const fn costs_usage(self) -> bool {
        !self.is_turbo()
    }

    /// The frame this format is composed for.
    ///
    /// 9:16 everywhere except the 2×2 grid, which must be square: four panes in 9:16 are too narrow.
    #[must_use]
    pub const fn default_ratio(self) -> Ratio {
        match self {
            Self::Grid2x2 => Ratio::R1x1,
            _ => Ratio::R9x16,
        }
    }

    /// The name shown to a person.
    #[must_use]
    pub const fn human_name(self) -> &'static str {
        match self {
            Self::WallOfText => "Wall of Text",
            Self::Slideshow => "Slideshow",
            Self::GreenScreen => "Green Screen",
            Self::TalkingHead => "Talking Head",
            Self::Ugc => "UGC",
            Self::CharacterSwap => "Character Swap",
            Self::Listicle => "Listicle",
            Self::Ranking => "Ranking",
            Self::AskMeAnything => "Ask Me Anything",
            Self::SplitScreen => "Split Screen",
            Self::Grid2x2 => "2x2 Grid",
            Self::FadeIn => "Fade In",
            Self::HookDemo => "Hook and Demo",
            Self::Interview => "Interview",
            Self::ProductSpokesperson => "Product Spokesperson",
            Self::GreenScreenMobile => "Green Screen Mobile",
            Self::CloneVideo => "Clone Video",
            Self::StatVideo => "Stat Video",
        }
    }

    /// One sentence describing what the format does, used on the marketing site and in the API
    /// docs so the sentence exists exactly once.
    #[must_use]
    pub const fn blurb(self) -> &'static str {
        match self {
            Self::WallOfText => "Full-frame typography that lands one idea before the thumb moves.",
            Self::Slideshow => {
                "A stack of scroll-stopping cards that carries a story from hook to call to action."
            }
            Self::GreenScreen => {
                "You in front of the thing you are talking about, keyed onto a live backdrop."
            }
            Self::TalkingHead => {
                "An AI presenter delivers your script straight to camera, in any language you sell in."
            }
            Self::Ugc => {
                "A creator-style testimonial that reads as a recommendation rather than an advert."
            }
            Self::CharacterSwap => {
                "Take a video that already worked and put a different face in it."
            }
            Self::Listicle => {
                "A numbered countdown that holds viewers for the item they have not seen yet."
            }
            Self::Ranking => {
                "A tier list that invites an argument, which is the cheapest engagement there is."
            }
            Self::AskMeAnything => {
                "A question on screen and a straight answer, built from the objections buyers actually raise."
            }
            Self::SplitScreen => {
                "Your product on one half of the frame and the problem it removes on the other."
            }
            Self::Grid2x2 => {
                "Four variations at once, so a single view compares options instead of describing them."
            }
            Self::FadeIn => {
                "One image resolves out of the dark while the claim lands, for launches and reveals."
            }
            Self::HookDemo => {
                "A hook that earns the first two seconds, cut straight into your own product demo."
            }
            Self::Interview => {
                "A two-shot question and answer that borrows the credibility of a podcast clip."
            }
            Self::ProductSpokesperson => {
                "A presenter holds your product and explains it the way a good shop assistant would."
            }
            Self::GreenScreenMobile => {
                "A presenter stands beside your app screen and walks through it tap by tap."
            }
            Self::CloneVideo => {
                "Recreate a video that is already performing, shot for shot, with your brand in it."
            }
            Self::StatVideo => {
                "A single number, animated, for the proof point that does the persuading on its own."
            }
        }
    }
}

impl std::str::FromStr for Format {
    type Err = UnknownFormat;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|format| format.as_str() == s)
            .ok_or_else(|| UnknownFormat(s.chars().take(64).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::str::FromStr as _;
    use strum::IntoEnumIterator as _;

    #[test]
    fn there_are_exactly_eighteen_formats() {
        // "All 18 formats" is a line on every pricing tier.
        assert_eq!(Format::iter().count(), 18);
        assert_eq!(Format::ALL.len(), 18);
        let from_iter: BTreeSet<Format> = Format::iter().collect();
        let from_all: BTreeSet<Format> = Format::ALL.into_iter().collect();
        assert_eq!(from_iter, from_all, "ALL must stay in sync with EnumIter");
    }

    #[test]
    fn the_wire_strings_are_the_ones_in_the_spec() {
        // In order. These are marketing URL path components as well as API values.
        let wire: Vec<&str> = Format::ALL.iter().map(|f| f.as_str()).collect();
        assert_eq!(
            wire,
            vec![
                "walloftext",
                "slideshow",
                "greenscreen",
                "talkinghead",
                "ugc",
                "characterswap",
                "listicle",
                "ranking",
                "askmeanything",
                "splitscreen",
                "grid2x2",
                "fadein",
                "hookdemo",
                "interview",
                "productspokesperson",
                "greenscreenmobile",
                "clonevideo",
                "statvideo",
            ]
        );
    }

    #[test]
    fn serde_display_and_from_str_all_agree() {
        // Keeps the derives and the hand-written match agreeing when a variant is renamed.
        for format in Format::ALL {
            let json = serde_json::to_string(&format).expect("serialise");
            assert_eq!(json, format!("\"{}\"", format.as_str()), "serde vs as_str");
            assert_eq!(format.to_string(), format.as_str(), "Display vs as_str");
            assert_eq!(Format::from_str(format.as_str()).expect("parse"), format);
            assert_eq!(
                serde_json::from_str::<Format>(&json).expect("deserialise"),
                format
            );
        }
    }

    #[test]
    fn an_unknown_format_is_rejected() {
        // Silently defaulting to `walloftext` would render the wrong video and charge for it.
        assert!(Format::from_str("wall_of_text").is_err());
        assert!(Format::from_str("WALLOFTEXT").is_err());
        assert!(Format::from_str("").is_err());
        assert!(serde_json::from_str::<Format>("\"tiktokdance\"").is_err());
    }

    #[test]
    fn exactly_the_three_deck_formats_are_turbo() {
        // "Turbo" is a pricing-page promise; a fourth member changes what plans include.
        let turbo: Vec<Format> = Format::ALL.into_iter().filter(|f| f.is_turbo()).collect();
        assert_eq!(
            turbo,
            vec![Format::WallOfText, Format::Slideshow, Format::GreenScreen]
        );
        assert_eq!(turbo, Format::TURBO.to_vec());
    }

    #[test]
    fn turbo_and_costs_usage_are_exact_opposites() {
        // Charging for free formats or giving away video generation are both wrong.
        for format in Format::ALL {
            assert_ne!(format.is_turbo(), format.costs_usage(), "{format}");
        }
    }

    #[test]
    fn every_format_is_vertical_except_the_grid() {
        // 16:9 in a Reels slot is letterboxed; four panes in 9:16 are too narrow to read.
        for format in Format::ALL {
            let expected = if format == Format::Grid2x2 {
                Ratio::R1x1
            } else {
                Ratio::R9x16
            };
            assert_eq!(format.default_ratio(), expected, "{format}");
        }
    }

    #[test]
    fn every_format_has_a_usable_human_name_and_blurb() {
        // An empty string here is a blank card on the marketing site.
        for format in Format::ALL {
            let name = format.human_name();
            assert!(!name.is_empty(), "{format} has no name");
            // Title case, except where the name starts with a digit ("2x2 Grid").
            assert!(
                name.chars().next().is_some_and(|c| !c.is_lowercase()),
                "{format}: {name} must not start lower case"
            );

            let blurb = format.blurb();
            assert!(
                blurb.len() > 30,
                "{format}: blurb is too short to be a sentence: {blurb}"
            );
            assert!(
                blurb.ends_with('.'),
                "{format}: blurb must be one sentence: {blurb}"
            );
            assert_eq!(
                blurb.matches(". ").count(),
                0,
                "{format}: blurb must be exactly one sentence: {blurb}"
            );
        }
    }

    #[test]
    fn names_and_blurbs_are_distinct() {
        // A copy-pasted blurb is obvious on a page that lists all eighteen.
        let names: BTreeSet<&str> = Format::ALL.iter().map(|f| f.human_name()).collect();
        assert_eq!(names.len(), 18, "two formats share a name");
        let blurbs: BTreeSet<&str> = Format::ALL.iter().map(|f| f.blurb()).collect();
        assert_eq!(blurbs.len(), 18, "two formats share a blurb");
        let wire: BTreeSet<&str> = Format::ALL.iter().map(|f| f.as_str()).collect();
        assert_eq!(wire.len(), 18, "two formats share a wire string");
    }
}
