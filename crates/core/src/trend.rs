//! The trend library's row: what is working on a platform right now.
//!
//! Written by `crates/db` (daily refresh), ranked by `crates/agent`, returned verbatim by
//! `GET /trends`; defined once here so the three cannot disagree on [`TrendKind`].
//! Storage-only columns (`delta_bp`, `metadata`, `observed_on`) live in `crates/db`'s
//! `trends::Observation`.

use chrono::{DateTime, Utc};

use crate::ids::TrendId;
use crate::platform::Platform;

/// What kind of thing is trending.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TrendKind {
    /// An audio track.
    Sound,
    /// A structural pattern: a cut, a transition, an on-screen convention.
    Format,
    /// A subject people are posting about.
    Topic,
    /// A tag that is being followed.
    Hashtag,
}

/// A string that is not one of the four trend kinds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known trend kind")]
pub struct UnknownTrendKind(pub String);

impl TrendKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 4] = [Self::Sound, Self::Format, Self::Topic, Self::Hashtag];

    /// The wire string. Also the value the `trends.kind` CHECK constraint lists.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sound => "sound",
            Self::Format => "format",
            Self::Topic => "topic",
            Self::Hashtag => "hashtag",
        }
    }

    /// What the metric on this kind counts, for the dashboard column header.
    #[must_use]
    pub const fn metric_label(self) -> &'static str {
        match self {
            Self::Sound => "videos using it",
            Self::Format => "median views vs baseline",
            Self::Topic => "posts in the last 24 hours",
            Self::Hashtag => "posts carrying the tag",
        }
    }
}

impl std::fmt::Display for TrendKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for TrendKind {
    type Err = UnknownTrendKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| UnknownTrendKind(s.chars().take(64).collect()))
    }
}

/// One observation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    /// Row id.
    pub id: TrendId,
    /// Where it was observed.
    pub platform: Platform,
    /// What kind of thing it is.
    pub kind: TrendKind,
    /// What it is called, as the platform spells it — capitalisation included.
    pub title: String,
    /// How big it is, in whatever [`TrendKind::metric_label`] says this kind counts.
    ///
    /// `i64`: view counts past four billion are real.
    pub metric: i64,
    /// When it was observed.
    pub observed_at: DateTime<Utc>,
}

impl Trend {
    /// The identity used to recognise the same trend across two daily refreshes.
    ///
    /// Platform, kind and the folded title. Not the id: providers re-assign ids on re-index.
    /// Looser than the database's `lower(title)` daily unique index on purpose: to a customer
    /// `#SmallBusiness` and `small business` are one trend.
    #[must_use]
    pub fn identity(&self) -> (Platform, TrendKind, String) {
        (self.platform, self.kind, fold_title(&self.title))
    }

    /// How old this observation is, in whole days, floored at zero.
    ///
    /// Floored because of clock skew; a negative age would outscore a fresh trend.
    #[must_use]
    pub fn age_days(&self, now: DateTime<Utc>) -> i64 {
        now.signed_duration_since(self.observed_at)
            .num_days()
            .max(0)
    }
}

/// Fold a trend title to the form [`Trend::identity`] compares on.
///
/// Lowercase, alphanumerics only, other runs collapsed to one space (platforms disagree on `#`,
/// `-`, `'`). Collapsed to a space, not deleted, so "the rapy" does not merge into "therapy".
#[must_use]
pub fn fold_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut pending_space = false;
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(ch.to_lowercase());
        } else {
            pending_space = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SeededEntropy;

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("a valid instant")
            .with_timezone(&Utc)
    }

    fn trend(title: &str, kind: TrendKind) -> Trend {
        Trend {
            id: TrendId::generate(&SeededEntropy::for_tests(7)),
            platform: Platform::TikTok,
            kind,
            title: title.to_owned(),
            metric: 120_000,
            observed_at: at("2026-08-10T09:00:00Z"),
        }
    }

    #[test]
    fn case_and_punctuation_do_not_split_one_tag_into_several_trends() {
        // Platforms are inconsistent about the `#` and about capitalisation.
        let plain = trend("#SmallBusiness", TrendKind::Hashtag).identity();
        for spelling in ["#smallbusiness", "smallbusiness", "  smallBusiness!  "] {
            assert_eq!(
                trend(spelling, TrendKind::Hashtag).identity(),
                plain,
                "{spelling}"
            );
        }
    }

    #[test]
    fn word_boundaries_survive_the_fold() {
        // Punctuation becomes a space, not nothing, so "the rapy" does not merge into "therapy".
        assert_eq!(fold_title("#SMALL-BUSINESS"), "small business");
        assert_eq!(fold_title("#smallbusiness"), "smallbusiness");
        assert_ne!(fold_title("small business"), fold_title("smallbusiness"));
    }

    #[test]
    fn kind_and_platform_are_part_of_the_identity() {
        // A sound and a hashtag can share a name, but their metrics count different things.
        let sound = trend("quiet piano", TrendKind::Sound);
        let topic = trend("quiet piano", TrendKind::Topic);
        assert_ne!(sound.identity(), topic.identity());

        let mut elsewhere = trend("quiet piano", TrendKind::Sound);
        elsewhere.platform = Platform::YouTube;
        assert_ne!(sound.identity(), elsewhere.identity());
    }

    #[test]
    fn age_is_floored_so_clock_skew_cannot_outrank_a_fresh_trend() {
        // Observer and ranker run on different hosts; a negative age would pin a stale trend on top.
        let t = trend("quiet piano", TrendKind::Sound);
        assert_eq!(t.age_days(at("2026-08-12T09:00:00Z")), 2);
        assert_eq!(
            t.age_days(at("2026-08-10T08:59:59Z")),
            0,
            "skew must not go negative"
        );
    }

    #[test]
    fn every_kind_has_a_distinct_wire_string_that_round_trips() {
        // The wire string is the `trends.kind` CHECK constraint's vocabulary.
        let mut seen = std::collections::BTreeSet::new();
        for kind in TrendKind::ALL {
            assert!(
                seen.insert(kind.as_str()),
                "{kind} duplicates a wire string"
            );
            assert_eq!(kind.as_str().parse::<TrendKind>(), Ok(kind));
            assert_eq!(kind.to_string(), kind.as_str());
            assert!(!kind.metric_label().is_empty());
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn an_unknown_kind_is_reported_without_echoing_an_unbounded_string() {
        // The value arrives from a query string; do not echo it whole into a log.
        let huge = "x".repeat(500);
        let err = huge.parse::<TrendKind>().expect_err("must reject");
        assert_eq!(err.0.len(), 64);
    }

    #[test]
    fn the_wire_form_is_what_get_trends_returns() {
        let value =
            serde_json::to_value(trend("Quiet piano loop", TrendKind::Sound)).expect("json");
        assert_eq!(value["kind"], "sound");
        assert_eq!(value["platform"], "tiktok");
        assert_eq!(
            value["title"], "Quiet piano loop",
            "the platform's spelling is preserved"
        );
        assert_eq!(value["metric"], 120_000);
        let back: Trend = serde_json::from_value(value).expect("round trip");
        assert_eq!(back.title, "Quiet piano loop");
    }
}
