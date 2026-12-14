//! The trend library: what is working on each platform this week, ranked, and bound to a brand
//! angle so it can be used without borrowing someone else's claims.
//!
//! Rows are [`looptake_core::Trend`]. A trend is scored against the largest metric in its own
//! platform and kind (metrics are not comparable across kinds), plus recency at equal weight;
//! past [`TREND_MAX_AGE_DAYS`] it is dropped. [`remix`] is pure, not a model call, so a trend's
//! claims never carry over to the brand.

use chrono::{DateTime, Utc};
use looptake_core::{ContentAngle, Platform, Trend, TrendId, TrendKind};

/// How old an observation may be before it stops counting as a trend: after that, joining reads
/// as arriving last.
pub const TREND_MAX_AGE_DAYS: i64 = 14;

/// The age at which a trend has lost half its recency points. Short-form trends peak and decay
/// in about a week.
pub const TREND_HALF_LIFE_DAYS: i64 = 3;

/// Share of the score that comes from the metric. The two shares sum to 100, so the freshest,
/// largest trend of its kind scores exactly 100.
pub const METRIC_POINTS: u32 = 50;

/// Share of the score that comes from recency. See the module header for why it is this large.
pub const RECENCY_POINTS: u32 = 50;

/// A trend with its place in the order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedTrend {
    /// The observation.
    pub trend: Trend,
    /// 0–100.
    pub score: u32,
    /// How old it is.
    pub age_days: i64,
}

/// What one daily refresh did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshReport {
    /// Trends the library had not seen before.
    pub added: usize,
    /// Trends whose metric or observation time moved.
    pub updated: usize,
    /// Trends dropped for being older than [`TREND_MAX_AGE_DAYS`].
    pub expired: usize,
}

/// Everything currently believed to be working, across the three networks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrendLibrary {
    trends: Vec<Trend>,
}

impl TrendLibrary {
    /// A library over a set of observations. Duplicates by [`Trend::identity`] collapse to the most
    /// recent.
    #[must_use]
    pub fn new(trends: Vec<Trend>) -> Self {
        let mut library = Self {
            trends: Vec::with_capacity(trends.len()),
        };
        for trend in trends {
            library.absorb(trend);
        }
        library
    }

    /// Everything in the library, in insertion order.
    #[must_use]
    pub fn all(&self) -> &[Trend] {
        &self.trends
    }

    /// How many observations are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.trends.len()
    }

    /// Whether the library is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.trends.is_empty()
    }

    /// Merge a day's observations and drop what has expired.
    ///
    /// Merges on identity, so a daily job does not grow the library. An incoming observation
    /// replaces a held one only when newer, so an out-of-order refresh never makes a trend younger.
    pub fn refresh(&mut self, incoming: Vec<Trend>, now: DateTime<Utc>) -> RefreshReport {
        let mut report = RefreshReport::default();
        for trend in incoming {
            match self.absorb(trend) {
                Absorbed::Added => report.added += 1,
                Absorbed::Updated => report.updated += 1,
                Absorbed::Ignored => {}
            }
        }

        let before = self.trends.len();
        self.trends
            .retain(|trend| trend.age_days(now) <= TREND_MAX_AGE_DAYS);
        report.expired = before - self.trends.len();
        report
    }

    fn absorb(&mut self, trend: Trend) -> Absorbed {
        let identity = trend.identity();
        let Some(held) = self
            .trends
            .iter_mut()
            .find(|held| held.identity() == identity)
        else {
            self.trends.push(trend);
            return Absorbed::Added;
        };
        if trend.observed_at < held.observed_at {
            return Absorbed::Ignored;
        }
        if *held == trend {
            return Absorbed::Ignored;
        }
        *held = trend;
        Absorbed::Updated
    }

    /// Rank the library, best first. Expired trends are excluded, not ranked last.
    #[must_use]
    pub fn rank(&self, now: DateTime<Utc>) -> Vec<RankedTrend> {
        let live: Vec<&Trend> = self
            .trends
            .iter()
            .filter(|trend| trend.age_days(now) <= TREND_MAX_AGE_DAYS)
            .collect();

        let mut ranked: Vec<RankedTrend> = live
            .iter()
            .map(|trend| {
                let peer_max = live
                    .iter()
                    .filter(|other| other.platform == trend.platform && other.kind == trend.kind)
                    .map(|other| other.metric)
                    .max()
                    .unwrap_or(0);
                RankedTrend {
                    score: score(trend, peer_max, trend.age_days(now)),
                    age_days: trend.age_days(now),
                    trend: (*trend).clone(),
                }
            })
            .collect();

        // Title as the tie-break, not insertion order (which depends on database row order), so
        // every API node returns the same order.
        ranked.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.trend.title.cmp(&b.trend.title))
        });
        ranked
    }

    /// The best trends matching an optional platform and kind filter.
    #[must_use]
    pub fn top(
        &self,
        now: DateTime<Utc>,
        platform: Option<Platform>,
        kind: Option<TrendKind>,
        limit: usize,
    ) -> Vec<RankedTrend> {
        self.rank(now)
            .into_iter()
            .filter(|ranked| platform.is_none_or(|want| ranked.trend.platform == want))
            .filter(|ranked| kind.is_none_or(|want| ranked.trend.kind == want))
            .take(limit)
            .collect()
    }
}

enum Absorbed {
    Added,
    Updated,
    Ignored,
}

/// Score one trend against the biggest of its own platform and kind. Integer throughout, so every
/// node computes the same stored value.
fn score(trend: &Trend, peer_max: i64, age_days: i64) -> u32 {
    let metric_points = if peer_max > 0 && trend.metric > 0 {
        let capped = trend.metric.min(peer_max);
        u32::try_from(capped * i64::from(METRIC_POINTS) / peer_max).unwrap_or(METRIC_POINTS)
    } else {
        0
    };

    // Hyperbolic decay `half / (half + age)`: exact in integers, no `powf` (banned by the lint
    // table), and exactly half at the half-life.
    let half = TREND_HALF_LIFE_DAYS.max(1);
    let recency = i64::from(RECENCY_POINTS) * half / (half + age_days.max(0));
    let recency_points = u32::try_from(recency).unwrap_or(RECENCY_POINTS);

    (metric_points + recency_points).min(100)
}

/// How to use a trend without borrowing its claims.
///
/// The `instruction` goes into a script prompt as staging and the `guardrail` beside it. Separate
/// fields so a caller cannot use the first without the second.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemixInstruction {
    /// Which trend.
    pub trend_id: TrendId,
    /// What it is called.
    pub trend_title: String,
    /// What kind of thing it is.
    pub trend_kind: TrendKind,
    /// Where it is working.
    pub platform: Platform,
    /// The brand angle it is bound to.
    pub angle_title: String,
    /// What to do, in the shape of a staging note.
    pub instruction: String,
    /// What must not be carried across from the trend.
    pub guardrail: String,
}

/// The sentence every remix carries. One constant, so the safety rule has one wording.
pub const REMIX_GUARDRAIL: &str = "\
Borrow the trend's structure and timing only. Do not restate anything the trend claims as if this \
brand claimed it: the trend's subject, its numbers, its results and its endorsements belong to \
whoever made it. Every claim in this video must come from the angle's own proof.";

/// Bind a trend to a brand angle. Pure on purpose: a model would carry the trend's claims across.
#[must_use]
pub fn remix(trend: &Trend, angle: &ContentAngle) -> RemixInstruction {
    let title = trend.title.trim();
    let instruction = match trend.kind {
        TrendKind::Sound => format!(
            "Cut to the sound `{title}`. Land the hook on its first beat and the payoff on its \
             drop; the angle `{angle}` is what the cuts are carrying.",
            angle = angle.title
        ),
        TrendKind::Format => format!(
            "Use the `{title}` structure, beat for beat, with `{angle}` as the content: the \
             viewer should recognise the shape in the first second and the subject in the second.",
            angle = angle.title
        ),
        TrendKind::Topic => format!(
            "Enter the conversation about `{title}` from the angle `{angle}`. Say something only \
             this brand can say about it — agreeing with the consensus is the one contribution \
             nobody watches.",
            angle = angle.title
        ),
        TrendKind::Hashtag => format!(
            "Write for the audience already following `{title}`. They have seen the obvious take; \
             `{angle}` is the one they have not, and the tag goes in the post caption rather than \
             on screen.",
            angle = angle.title
        ),
    };

    RemixInstruction {
        trend_id: trend.id,
        trend_title: trend.title.trim().to_owned(),
        trend_kind: trend.kind,
        platform: trend.platform,
        angle_title: angle.title.trim().to_owned(),
        instruction,
        guardrail: REMIX_GUARDRAIL.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::at;
    use looptake_core::SeededEntropy;

    fn id(seed: u64) -> TrendId {
        TrendId::generate(&SeededEntropy::for_tests(seed))
    }

    fn trend(kind: TrendKind, title: &str, metric: i64, observed: &str) -> Trend {
        Trend {
            id: id(metric.unsigned_abs()),
            platform: Platform::TikTok,
            kind,
            title: title.to_owned(),
            metric,
            observed_at: at(observed),
        }
    }

    fn angle() -> ContentAngle {
        ContentAngle {
            title: "Marketing that ships while you build".to_owned(),
            premise: "Founders postpone marketing because it needs a person.".to_owned(),
            proof: "Customers publish 30 posts a month without touching a timeline.".to_owned(),
            audience_pain: "The product is done and nobody has heard of it.".to_owned(),
        }
    }

    const NOW: &str = "2026-08-12T09:00:00Z";

    #[test]
    fn a_sound_does_not_outrank_a_format_merely_for_being_counted_in_millions() {
        // Metrics are not comparable across kinds. Sorting on the raw number sorts the library by
        // kind, and the top of the list is always sounds.
        let library = TrendLibrary::new(vec![
            trend(TrendKind::Sound, "a quiet piano loop", 4_000_000, NOW),
            trend(TrendKind::Format, "text-first cold open", 4, NOW),
        ]);
        let ranked = library.rank(at(NOW));
        assert_eq!(ranked.len(), 2);
        assert_eq!(
            ranked[0].score, ranked[1].score,
            "each is the largest of its own kind"
        );
    }

    #[test]
    fn a_smaller_fresher_trend_overtakes_a_bigger_stale_one() {
        // Joining a trend a fortnight late is worse than not joining it: the audience has seen the
        // format hundreds of times and the brand reads as the last to arrive.
        let library = TrendLibrary::new(vec![
            trend(
                TrendKind::Sound,
                "last week's sound",
                1_000_000,
                "2026-08-03T09:00:00Z",
            ),
            trend(TrendKind::Sound, "this morning's sound", 400_000, NOW),
        ]);
        let ranked = library.rank(at(NOW));
        assert_eq!(ranked[0].trend.title, "this morning's sound", "{ranked:?}");
    }

    #[test]
    fn a_trend_past_the_window_is_dropped_rather_than_ranked_last() {
        // Ranking it low would still spend the caller's `limit` on something nobody should post.
        let library = TrendLibrary::new(vec![
            trend(TrendKind::Topic, "still live", 900, NOW),
            trend(
                TrendKind::Topic,
                "a month old",
                9_000_000,
                "2026-07-01T09:00:00Z",
            ),
        ]);
        assert_eq!(
            library.len(),
            2,
            "it is held, so a refresh can report expiring it"
        );
        let ranked = library.rank(at(NOW));
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].trend.title, "still live");
    }

    #[test]
    fn recency_is_worth_exactly_half_at_the_half_life() {
        let fresh = trend(TrendKind::Topic, "t", 100, NOW);
        let aged = trend(TrendKind::Topic, "t", 100, "2026-08-09T09:00:00Z");
        assert_eq!(aged.age_days(at(NOW)), TREND_HALF_LIFE_DAYS);
        assert_eq!(score(&fresh, 100, 0), METRIC_POINTS + RECENCY_POINTS);
        assert_eq!(
            score(&aged, 100, TREND_HALF_LIFE_DAYS),
            METRIC_POINTS + RECENCY_POINTS / 2
        );
    }

    #[test]
    fn a_clock_that_has_gone_backwards_does_not_score_above_a_fresh_trend() {
        // Skew between the worker that observed a trend and the one that ranks it is real.
        let future = trend(
            TrendKind::Topic,
            "observed in the future",
            100,
            "2026-08-20T09:00:00Z",
        );
        assert_eq!(future.age_days(at(NOW)), 0);
        assert_eq!(score(&future, 100, future.age_days(at(NOW))), 100);
    }

    #[test]
    fn a_daily_refresh_updates_a_trend_rather_than_adding_a_second_copy_of_it() {
        // Appending would turn one sound into three hundred rows over a year, and the oldest copy
        // would keep the library's idea of its age wrong.
        let mut library = TrendLibrary::new(vec![trend(
            TrendKind::Sound,
            "A Quiet Piano Loop",
            100_000,
            "2026-08-11T09:00:00Z",
        )]);
        let report = library.refresh(
            vec![trend(TrendKind::Sound, "a quiet piano loop", 260_000, NOW)],
            at(NOW),
        );
        assert_eq!(
            report,
            RefreshReport {
                added: 0,
                updated: 1,
                expired: 0
            }
        );
        assert_eq!(library.len(), 1);
        assert_eq!(library.all()[0].metric, 260_000);
    }

    #[test]
    fn a_refresh_that_arrives_out_of_order_does_not_move_a_trend_backwards_in_time() {
        // Two workers and a retry produce exactly this. Age is most of what ranks a trend, so an
        // older observation overwriting a newer one demotes something that is currently working.
        let mut library = TrendLibrary::new(vec![trend(TrendKind::Sound, "loop", 200_000, NOW)]);
        let report = library.refresh(
            vec![trend(
                TrendKind::Sound,
                "loop",
                100_000,
                "2026-08-10T09:00:00Z",
            )],
            at(NOW),
        );
        assert_eq!(report.updated, 0);
        assert_eq!(library.all()[0].metric, 200_000);
    }

    #[test]
    fn a_refresh_expires_what_has_aged_out_and_reports_it() {
        let mut library = TrendLibrary::new(vec![
            trend(TrendKind::Topic, "old", 10, "2026-07-01T09:00:00Z"),
            trend(TrendKind::Topic, "new", 10, NOW),
        ]);
        let report = library.refresh(vec![trend(TrendKind::Topic, "newer", 20, NOW)], at(NOW));
        assert_eq!(
            report,
            RefreshReport {
                added: 1,
                updated: 0,
                expired: 1
            }
        );
        assert_eq!(library.len(), 2);
        assert!(!library.is_empty());
    }

    #[test]
    fn the_library_answers_the_platform_and_kind_filters_the_api_exposes() {
        // `GET /trends?platform=&kind=`.
        let mut instagram = trend(TrendKind::Hashtag, "#buildinpublic", 80_000, NOW);
        instagram.platform = Platform::Instagram;
        let library = TrendLibrary::new(vec![
            trend(TrendKind::Sound, "a quiet piano loop", 900_000, NOW),
            trend(TrendKind::Hashtag, "#founderlife", 120_000, NOW),
            instagram,
        ]);
        assert_eq!(
            library.top(at(NOW), Some(Platform::TikTok), None, 10).len(),
            2
        );
        assert_eq!(
            library
                .top(at(NOW), None, Some(TrendKind::Hashtag), 10)
                .len(),
            2
        );
        assert_eq!(
            library
                .top(
                    at(NOW),
                    Some(Platform::Instagram),
                    Some(TrendKind::Hashtag),
                    10
                )
                .len(),
            1
        );
        assert_eq!(library.top(at(NOW), None, None, 1).len(), 1);
    }

    #[test]
    fn the_order_is_stable_so_two_api_nodes_answer_the_same_question_the_same_way() {
        // Insertion order depends on which rows the database returned first, which differs per node.
        let trends = vec![
            trend(TrendKind::Topic, "b topic", 100, NOW),
            trend(TrendKind::Topic, "a topic", 100, NOW),
            trend(TrendKind::Topic, "c topic", 100, NOW),
        ];
        let forward = TrendLibrary::new(trends.clone()).rank(at(NOW));
        let mut reversed = trends;
        reversed.reverse();
        let backward = TrendLibrary::new(reversed).rank(at(NOW));
        let titles = |ranked: &[RankedTrend]| -> Vec<String> {
            ranked.iter().map(|r| r.trend.title.clone()).collect()
        };
        assert_eq!(titles(&forward), titles(&backward));
        assert_eq!(titles(&forward), vec!["a topic", "b topic", "c topic"]);
    }

    #[test]
    fn a_duplicate_in_the_initial_load_is_collapsed_rather_than_ranked_twice() {
        let library = TrendLibrary::new(vec![
            trend(
                TrendKind::Sound,
                "a quiet piano loop",
                100,
                "2026-08-11T09:00:00Z",
            ),
            trend(TrendKind::Sound, "A Quiet, Piano Loop!", 200, NOW),
        ]);
        assert_eq!(library.len(), 1);
        assert_eq!(library.all()[0].metric, 200);
    }

    #[test]
    fn every_remix_carries_the_guardrail_that_stops_the_brand_borrowing_someone_elses_claims() {
        // The trend says a supplement cured a back; the brand sells project software. The cure must
        // not carry across.
        for kind in TrendKind::ALL {
            let instruction = remix(&trend(kind, "the trend", 10, NOW), &angle());
            assert_eq!(instruction.guardrail, REMIX_GUARDRAIL);
            assert!(
                instruction.guardrail.contains("belong to"),
                "{instruction:?}"
            );
            assert!(
                instruction
                    .instruction
                    .contains("Marketing that ships while you build"),
                "{kind}: {instruction:?}"
            );
            assert!(instruction.instruction.contains("the trend"), "{kind}");
        }
    }

    #[test]
    fn each_kind_of_trend_is_used_differently() {
        // A sound is a timing instruction, a hashtag is an audience instruction. Collapsing them to
        // one sentence produces videos that reference a sound they never play.
        let sound = remix(&trend(TrendKind::Sound, "piano loop", 10, NOW), &angle());
        let hashtag = remix(
            &trend(TrendKind::Hashtag, "#founderlife", 10, NOW),
            &angle(),
        );
        assert_ne!(sound.instruction, hashtag.instruction);
        assert!(sound.instruction.contains("beat"), "{}", sound.instruction);
        assert!(
            hashtag.instruction.contains("post caption"),
            "{}",
            hashtag.instruction
        );
    }

    #[test]
    fn trend_kinds_round_trip_through_their_wire_strings() {
        use std::str::FromStr as _;
        for kind in TrendKind::ALL {
            assert_eq!(TrendKind::from_str(kind.as_str()).expect("parse"), kind);
            assert_eq!(
                serde_json::to_string(&kind).expect("encode"),
                format!("\"{}\"", kind.as_str())
            );
            assert_eq!(kind.to_string(), kind.as_str());
            assert!(!kind.metric_label().is_empty());
        }
        assert!(TrendKind::from_str("sounds").is_err());
    }

    #[test]
    fn the_wire_shape_is_the_one_in_the_spec() {
        // Wire fields: `id, platform, kind, title, metric, observed_at`.
        let value = serde_json::to_value(trend(TrendKind::Sound, "loop", 12, NOW)).expect("encode");
        for key in ["id", "platform", "kind", "title", "metric", "observedAt"] {
            assert!(value.get(key).is_some(), "missing `{key}` in {value}");
        }
        let back: Trend = serde_json::from_value(value).expect("decode");
        assert_eq!(back.metric, 12);
    }
}
