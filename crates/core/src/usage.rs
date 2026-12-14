//! Usage: what a job costs the provider, and the meter a plan's credits are checked against.
//!
//! Usage is provider cost in integer micro-USD (`i64`): what the providers charge, no markup.
//! Floats break "the ledger sums to the meter", so the only floats are the catalog's own USD
//! prices. People see credits: one credit is [`MICROS_PER_CREDIT`] of provider cost. A job reserves its estimate before it runs, settles
//! to the provider's receipt after, and the rest goes back. A job on an unlimited model (the
//! relaxed lane) or on the team's own keys is recorded and not counted.

use chrono::{DateTime, Utc};

/// Micro-USD in one US dollar.
pub const MICROS_PER_USD: i64 = 1_000_000;

/// Micro-USD in one cent.
pub const MICROS_PER_CENT: i64 = 10_000;

/// The provider cost one credit stands for, in micro-USD: one US cent. Plans, the meter and every
/// job's estimate are shown in credits; the ledger stays in micro-USD.
pub const MICROS_PER_CREDIT: i64 = MICROS_PER_CENT;

/// The credits a cost of `micros` takes, rounded up, so a job never shows less than it uses.
#[must_use]
pub const fn credits_for(micros: i64) -> i64 {
    if micros <= 0 {
        return 0;
    }
    (micros - 1) / MICROS_PER_CREDIT + 1
}

/// The whole credits `micros` holds, rounded down: what a budget gives.
#[must_use]
pub const fn whole_credits(micros: i64) -> i64 {
    if micros <= 0 {
        return 0;
    }
    micros / MICROS_PER_CREDIT
}

/// Slack under which a USD figure counts as a whole number of micro-USD: binary floating point
/// must not round `0.009` up to `9001`.
const MICRO_EPSILON: f64 = 1e-6;

/// Micro-USD for a USD amount, rounded up. A non-finite or non-positive amount is zero; an absurdly
/// large one saturates.
#[must_use]
pub fn micros_for_usd(usd: f64) -> i64 {
    if !usd.is_finite() || usd <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "the scale is exact and only the result is rounded"
    )]
    let micros = (usd * MICROS_PER_USD as f64 - MICRO_EPSILON).ceil();
    if micros <= 0.0 {
        return 0;
    }
    // `i64::MAX as f64` rounds up to 2^63, so `>=` is the overflow test.
    #[expect(
        clippy::cast_precision_loss,
        reason = "only the comparison uses the rounded bound"
    )]
    if micros >= i64::MAX as f64 {
        return i64::MAX;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole, positive number checked to fit above"
    )]
    let whole = micros as i64;
    whole
}

/// USD for an amount of micro-USD: for the provider cost shown with billing off.
#[must_use]
pub fn usd_of(micros: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "display only; real amounts are far below 2^52"
    )]
    let usd = micros as f64 / MICROS_PER_USD as f64;
    usd
}

/// What a job reserves for a quote of `quote` micro-USD: half as much again, rounded up, so a
/// receipt above the list price is covered. The settle gives the rest back.
#[must_use]
pub const fn hold_for(quote: i64) -> i64 {
    if quote <= 0 {
        return 0;
    }
    quote.saturating_mul(3).saturating_add(1) / 2
}

/// Seconds of video a flat-priced premium clip runs for.
pub const PREMIUM_VIDEO_SECONDS: u32 = 5;
/// Seconds of video an influencer preview runs for.
pub const INFLUENCER_PREVIEW_SECONDS: u32 = 6;
/// Seconds of video a Studio render runs for when the request names no length.
pub const STUDIO_RENDER_SECONDS: u32 = 15;
/// Seconds of video one B-roll cutaway is generated at: the longest cutaway (4 s) plus the half
/// second of still frames generated clips open on, rounded up to a whole second.
pub const BROLL_SECONDS: u32 = 5;

/// The billing granularity of text-to-speech, in seconds. Used as both price unit and rounding
/// step in [`UsageKind::tts_units_for_seconds`], so the estimate and the record agree.
pub const TTS_BILLING_SECONDS: u32 = 15;

/// Provider cost of 15 seconds of speech, of one started minute of source video cut into clips,
/// and of one music track: the kinds no catalog model prices.
const SPEECH_15S_MICROS: i64 = 38_334;
const CLIP_MINUTE_MICROS: i64 = 38_334;
const MUSIC_TRACK_MICROS: i64 = 76_667;

/// The catalog price of `seconds` (or one image) of `model` at `tier`, in micro-USD.
///
/// Fails closed: a model missing from the catalog prices at `i64::MAX`, which no budget covers.
/// A test pins every derived price, so that cannot ship.
fn catalog_cost(model: &str, tier: &str, seconds: Option<u32>) -> i64 {
    crate::catalog::Catalog::get()
        .model(model)
        .map_or(i64::MAX, |found| {
            crate::catalog::quote_micros(
                found,
                &crate::catalog::QuoteInput {
                    tier: Some(tier.to_owned()),
                    seconds,
                    audio: Some(false),
                    count: None,
                    characters: None,
                    images: None,
                },
            )
        })
}

/// What a usage row was for.
///
/// Turbo suggestions, slideshows, text posts and publishing use no model, so they have no variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, strum::EnumIter)]
pub enum UsageKind {
    /// One AI-generated image.
    Image,
    /// One premium AI video generation.
    PremiumVideo,
    /// One second of influencer talking-head video.
    InfluencerVideoPerSecond,
    /// The preview rendered when an influencer is created.
    InfluencerPreview,
    /// One content-studio render: character swap, clone, green-screen studio.
    StudioRender,
    /// One started 15-second block of text-to-speech.
    TtsPer15s,
    /// One started minute of a long video cut into clips.
    ClipMinute,
    /// One background-music track.
    Music,
    /// A Lab job on any catalog model. One unit is one micro-USD: the job is quoted, reserved and
    /// settled at the provider's receipt.
    Lab,
    /// A language-model call: the Brief, compose, advise, looks, brand analysis, angles, hooks,
    /// automations and trends. One unit is one micro-USD, recorded at the receipt.
    LanguageModel,
    /// One generated B-roll cutaway in a composed video.
    Broll,
}

impl UsageKind {
    /// Every kind.
    pub const ALL: [Self; 11] = [
        Self::Image,
        Self::PremiumVideo,
        Self::InfluencerVideoPerSecond,
        Self::InfluencerPreview,
        Self::StudioRender,
        Self::TtsPer15s,
        Self::ClipMinute,
        Self::Music,
        Self::Lab,
        Self::LanguageModel,
        Self::Broll,
    ];

    /// The wire string, stored in `usage_ledger.kind`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::PremiumVideo => "premium_video",
            Self::InfluencerVideoPerSecond => "influencer_video_per_second",
            Self::InfluencerPreview => "influencer_preview",
            Self::StudioRender => "studio_render",
            Self::TtsPer15s => "tts_per_15s",
            Self::ClipMinute => "clip_minute",
            Self::Music => "music",
            Self::Lab => "lab",
            Self::LanguageModel => "language_model",
            Self::Broll => "broll",
        }
    }

    /// Provider cost of one unit, in micro-USD.
    ///
    /// Kinds a catalog model backs are its provider price: an image is one image on
    /// [`DEFAULT_IMAGE_MODEL`](crate::catalog::DEFAULT_IMAGE_MODEL), a clip and a Studio render are
    /// seconds of [`DEFAULT_VIDEO_MODEL`](crate::catalog::DEFAULT_VIDEO_MODEL), an influencer is
    /// seconds of [`DEFAULT_AVATAR_MODEL`](crate::catalog::DEFAULT_AVATAR_MODEL), and a cutaway is
    /// [`BROLL_SECONDS`] of [`BROLL_VIDEO_MODEL`](crate::catalog::BROLL_VIDEO_MODEL).
    #[must_use]
    pub fn unit_micros(self) -> i64 {
        use crate::catalog::{
            BROLL_VIDEO_MODEL, BROLL_VIDEO_TIER, DEFAULT_AVATAR_MODEL, DEFAULT_IMAGE_MODEL,
            DEFAULT_IMAGE_TIER, DEFAULT_VIDEO_MODEL, DEFAULT_VIDEO_TIER,
        };
        match self {
            Self::Image => catalog_cost(DEFAULT_IMAGE_MODEL, DEFAULT_IMAGE_TIER, None),
            Self::PremiumVideo => catalog_cost(
                DEFAULT_VIDEO_MODEL,
                DEFAULT_VIDEO_TIER,
                Some(PREMIUM_VIDEO_SECONDS),
            ),
            Self::InfluencerVideoPerSecond => {
                catalog_cost(DEFAULT_AVATAR_MODEL, DEFAULT_VIDEO_TIER, Some(1))
            }
            Self::InfluencerPreview => catalog_cost(
                DEFAULT_AVATAR_MODEL,
                DEFAULT_VIDEO_TIER,
                Some(INFLUENCER_PREVIEW_SECONDS),
            ),
            Self::StudioRender => catalog_cost(
                DEFAULT_VIDEO_MODEL,
                DEFAULT_VIDEO_TIER,
                Some(STUDIO_RENDER_SECONDS),
            ),
            Self::TtsPer15s => SPEECH_15S_MICROS,
            Self::ClipMinute => CLIP_MINUTE_MICROS,
            Self::Music => MUSIC_TRACK_MICROS,
            Self::Lab | Self::LanguageModel => 1,
            Self::Broll => catalog_cost(BROLL_VIDEO_MODEL, BROLL_VIDEO_TIER, Some(BROLL_SECONDS)),
        }
    }

    /// Provider cost of `units` units, in micro-USD. Saturates rather than overflowing.
    #[must_use]
    pub fn cost(self, units: u32) -> i64 {
        self.unit_micros().saturating_mul(i64::from(units))
    }

    /// Billing units for a voice-over of `seconds`, rounding a started block up to a whole one,
    /// as the provider bills.
    #[must_use]
    pub const fn tts_units_for_seconds(seconds: u32) -> u32 {
        seconds.div_ceil(TTS_BILLING_SECONDS)
    }
}

impl std::fmt::Display for UsageKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a known usage kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known usage kind")]
pub struct UnknownUsageKind(pub String);

impl std::str::FromStr for UsageKind {
    type Err = UnknownUsageKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| UnknownUsageKind(s.chars().take(64).collect()))
    }
}

impl serde::Serialize for UsageKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for UsageKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Which queue a job runs in, and whether it counts against the budget.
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
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// Counts against the budget. Every job with billing off is metered: it records what the
    /// team's keys spent, and no budget applies.
    Metered,
    /// An unlimited model at its default settings: the relaxed queue, fair use, not counted.
    Relaxed,
    /// Ran on the team's own provider keys: recorded, not counted.
    OwnKeys,
}

impl Lane {
    /// Every lane.
    pub const ALL: [Self; 3] = [Self::Metered, Self::Relaxed, Self::OwnKeys];

    /// The wire string, stored in `usage_ledger.lane` and `lab_items.lane`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metered => "metered",
            Self::Relaxed => "relaxed",
            Self::OwnKeys => "own_keys",
        }
    }

    /// Whether a job in this lane moves the meter.
    #[must_use]
    pub const fn counts(self) -> bool {
        matches!(self, Self::Metered)
    }
}

impl std::fmt::Display for Lane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Lane {
    type Err = UnknownUsageKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|lane| lane.as_str() == s)
            .ok_or_else(|| UnknownUsageKind(s.chars().take(64).collect()))
    }
}

/// The ceiling a job ran into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ceiling {
    /// The plan's budget for the period.
    Budget,
    /// The team's monthly spend cap (billing off).
    TeamCap,
    /// The workspace's monthly spend cap (billing off).
    WorkspaceCap,
}

/// A job was refused because the period's usage cannot cover it. Nothing was reserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("usage limit reached ({ceiling:?}): {needed} micro-USD needed, {left} left")]
pub struct OverLimit {
    pub ceiling: Ceiling,
    /// What the job would reserve, in micro-USD.
    pub needed: i64,
    /// What is left under the ceiling, in micro-USD, never negative.
    pub left: i64,
}

/// The share of the budget at which `usage.threshold` fires, once each per period.
pub const THRESHOLDS: [u8; 2] = [80, 100];

/// One period's usage against its budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    /// Counted usage this period, in micro-USD: settled jobs plus open reservations.
    pub used: i64,
    /// The period's budget, rollover included. `None` with billing off.
    pub budget: Option<i64>,
}

impl Meter {
    /// What is left, never negative. `None` without a budget.
    #[must_use]
    pub fn left(self) -> Option<i64> {
        self.budget
            .map(|budget| budget.saturating_sub(self.used).max(0))
    }

    /// Whether `amount` more fits. Always with no budget; zero always fits.
    #[must_use]
    pub fn fits(self, amount: i64) -> bool {
        amount <= 0
            || self
                .budget
                .is_none_or(|budget| self.used.saturating_add(amount) <= budget)
    }

    /// The period in credits: used, total and left. `None` without a budget.
    #[must_use]
    pub fn credits(self) -> Option<Credits> {
        let total = whole_credits(self.budget?);
        let used = credits_for(self.used);
        Some(Credits {
            used,
            total,
            left: total.saturating_sub(used).max(0),
        })
    }

    /// The highest threshold that `before` had not reached and this meter has, if any.
    #[must_use]
    pub fn crossed(self, before: i64) -> Option<u8> {
        let budget = self.budget?;
        THRESHOLDS.into_iter().rev().find(|&threshold| {
            reaches(self.used, budget, threshold) && !reaches(before, budget, threshold)
        })
    }

    /// What a job of `cost` micro-USD in `lane` would take of this period, for the run bar.
    #[must_use]
    pub fn estimate(self, cost: i64, lane: Lane) -> Estimate {
        let counted = lane.counts();
        match self.budget {
            None => Estimate {
                lane,
                credits: None,
                more_like_this: None,
                cost_usd: Some(usd_of(cost.max(0))),
            },
            Some(_) => Estimate {
                lane,
                credits: Some(if counted { credits_for(cost) } else { 0 }),
                more_like_this: if counted && cost > 0 {
                    Some(self.left().unwrap_or(0) / cost)
                } else {
                    None
                },
                cost_usd: None,
            },
        }
    }
}

/// One period in credits, as people see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Credits {
    /// Credits used this period, open reservations included, rounded up.
    pub used: i64,
    /// The period's credits, rollover included.
    pub total: i64,
    /// What is left, never negative.
    pub left: i64,
}

/// Whether `used` is at least `threshold` percent of `budget`, in integers.
fn reaches(used: i64, budget: i64, threshold: u8) -> bool {
    i128::from(used) * 100 >= i128::from(budget) * i128::from(threshold)
}

/// What one job would take, as the run bar shows it.
///
/// With a plan: its credits and how many more like it fit. With billing off: the provider cost in
/// USD. Never both.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub lane: Lane,
    /// The credits this job takes, zero when it is not counted. `None` with billing off.
    pub credits: Option<i64>,
    /// How many more like it fit in what is left. `None` when the job is not counted.
    pub more_like_this: Option<i64>,
    /// The provider cost, with billing off only.
    pub cost_usd: Option<f64>,
}

/// The meter as stored on the team: the period it counts, what it counted, and the rollover added
/// to that period's budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// `None` before the team's first job.
    pub period_start: Option<DateTime<Utc>>,
    pub used: i64,
    pub bonus: i64,
}

/// The meter a write works on, after the period it belongs to is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub period_start: DateTime<Utc>,
    pub used: i64,
    pub bonus: i64,
    /// Whether opening it reset the stored meter: the write must store the new period.
    pub reset: bool,
}

/// Open the period that starts at `period_start` on a stored meter.
///
/// The meter only moves forward: a later period resets it (with the first period's unused budget
/// added once when `rollover` names this boundary); an earlier one (a clock behind, or a plan that
/// lapsed to Free mid-period) keeps counting the stored period, so no reset can be bought.
#[must_use]
pub fn open_period(
    stored: Stored,
    period_start: DateTime<Utc>,
    rollover: Option<crate::subscription::Rollover>,
) -> Opened {
    match stored.period_start {
        Some(current) if current >= period_start => Opened {
            period_start: current,
            used: stored.used,
            bonus: stored.bonus,
            reset: false,
        },
        previous => {
            // What the first period used: the stored count when the stored period is the first,
            // nothing when the meter never opened it (no job, or only jobs before the plan).
            let bonus = rollover
                .filter(|rule| rule.into == period_start)
                .and_then(|rule| {
                    let used = match previous {
                        Some(start) if start == rule.from => stored.used,
                        Some(start) if start > rule.from => return None,
                        _ => 0,
                    };
                    Some(rule.budget.saturating_sub(used).max(0))
                })
                .unwrap_or(0);
            Opened {
                period_start,
                used: 0,
                bonus,
                reset: true,
            }
        }
    }
}

/// Whether a reservation of `amount` fits a spend cap of `cap` with `spent` already used in the
/// period. No cap always fits; zero always fits.
#[must_use]
pub fn within_cap(cap: Option<i64>, spent: i64, amount: i64) -> bool {
    amount <= 0
        || cap.is_none_or(|cap| {
            spent
                .max(0)
                .checked_add(amount)
                .is_some_and(|total| total <= cap)
        })
}

/// Relaxed jobs that may run at once per this many seats (at least one per team).
pub const RELAXED_SEATS_PER_SLOT: u32 = 4;

/// Relaxed images a seat may start in one UTC day before the spacing applies.
pub const RELAXED_DAILY_IMAGES_PER_SEAT: u32 = 300;

/// Relaxed video drafts a seat may start in one UTC day before the spacing applies.
pub const RELAXED_DAILY_VIDEOS_PER_SEAT: u32 = 40;

/// Minutes between two relaxed starts once the daily ceiling is passed.
pub const RELAXED_SPACING_MINUTES: i64 = 10;

/// What the relaxed queue looks like for one team when an item asks to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelaxedQueue {
    /// Relaxed items running now.
    pub running: u32,
    /// Counted items of the team still waiting to start: relaxed items go after them.
    pub metered_waiting: bool,
    /// Relaxed items of this media type started since the UTC day began.
    pub started_today: u32,
    /// When the team's last relaxed item started.
    pub last_start: Option<DateTime<Utc>>,
}

/// Whether a relaxed item may start now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaxedTurn {
    Start,
    /// Wait; try again at the instant given, or when a slot frees.
    Wait(Option<DateTime<Utc>>),
}

/// Relaxed jobs one team may run at once with `seats` seats.
#[must_use]
pub const fn relaxed_slots(seats: u32) -> u32 {
    let slots = seats / RELAXED_SEATS_PER_SLOT;
    if slots == 0 { 1 } else { slots }
}

/// The relaxed items of `media` a team with `seats` seats may start in one day before spacing.
#[must_use]
pub const fn relaxed_daily_ceiling(media: crate::plan::Media, seats: u32) -> u32 {
    let per_seat = match media {
        crate::plan::Media::Image => RELAXED_DAILY_IMAGES_PER_SEAT,
        crate::plan::Media::Video => RELAXED_DAILY_VIDEOS_PER_SEAT,
    };
    per_seat.saturating_mul(if seats == 0 { 1 } else { seats })
}

/// The relaxed-queue rule: one at a time per team (per four seats), after the team's counted
/// jobs, and past the daily ceiling at most one start every [`RELAXED_SPACING_MINUTES`].
#[must_use]
pub fn relaxed_turn(
    media: crate::plan::Media,
    seats: u32,
    queue: RelaxedQueue,
    now: DateTime<Utc>,
) -> RelaxedTurn {
    if queue.running >= relaxed_slots(seats) || queue.metered_waiting {
        return RelaxedTurn::Wait(None);
    }
    if queue.started_today < relaxed_daily_ceiling(media, seats) {
        return RelaxedTurn::Start;
    }
    let spacing = chrono::TimeDelta::minutes(RELAXED_SPACING_MINUTES);
    match queue.last_start {
        Some(last) if now < last + spacing => RelaxedTurn::Wait(Some(last + spacing)),
        _ => RelaxedTurn::Start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Media;
    use std::str::FromStr as _;
    use strum::IntoEnumIterator as _;

    #[test]
    fn the_flat_kinds_cost_their_default_models_provider_price() {
        // Pinned: each is the catalog price of the default model, no markup.
        assert_eq!(
            UsageKind::Image.cost(1),
            73_920,
            "gemini-3.1-flash-image at 1K"
        );
        assert_eq!(
            UsageKind::PremiumVideo.cost(1),
            378_000,
            "seedance-2.0-mini, 5 s at 720p"
        );
        assert_eq!(UsageKind::InfluencerVideoPerSecond.cost(1), 50_000);
        assert_eq!(UsageKind::InfluencerPreview.cost(1), 300_000);
        assert_eq!(UsageKind::StudioRender.cost(1), 1_134_000);
        assert_eq!(UsageKind::Broll.cost(1), 129_600);
        assert_eq!(UsageKind::TtsPer15s.cost(2), 76_668);
        assert_eq!(UsageKind::Lab.cost(412), 412, "a Lab unit is a micro-USD");
        for kind in UsageKind::ALL {
            assert!(kind.unit_micros() > 0, "{kind} is free");
            assert!(kind.unit_micros() < i64::MAX, "{kind} has no catalog price");
        }
    }

    #[test]
    fn usd_converts_to_micros_rounding_up_without_float_noise() {
        assert_eq!(micros_for_usd(0.009), 9_000);
        assert_eq!(micros_for_usd(0.1028 * 5.0), 514_000);
        assert_eq!(
            micros_for_usd(0.000_000_1),
            1,
            "a fraction of a micro rounds up"
        );
        assert_eq!(micros_for_usd(0.0), 0);
        assert_eq!(micros_for_usd(-1.0), 0);
        assert_eq!(micros_for_usd(f64::NAN), 0);
        assert_eq!(micros_for_usd(f64::INFINITY), 0);
        assert_eq!(micros_for_usd(1e300), i64::MAX);
        assert!((usd_of(1_250_000) - 1.25).abs() < f64::EPSILON);
    }

    #[test]
    fn a_hold_is_half_as_much_again() {
        assert_eq!(hold_for(100), 150);
        assert_eq!(hold_for(101), 152, "rounded up");
        assert_eq!(hold_for(0), 0);
        assert_eq!(hold_for(-5), 0);
        assert_eq!(hold_for(i64::MAX), i64::MAX / 2, "saturates, never wraps");
    }

    #[test]
    fn a_started_tts_block_is_a_whole_block() {
        assert_eq!(UsageKind::tts_units_for_seconds(0), 0);
        assert_eq!(UsageKind::tts_units_for_seconds(1), 1);
        assert_eq!(UsageKind::tts_units_for_seconds(15), 1);
        assert_eq!(UsageKind::tts_units_for_seconds(16), 2);
    }

    #[test]
    fn kinds_and_lanes_round_trip_through_their_wire_strings() {
        for kind in UsageKind::iter() {
            assert_eq!(UsageKind::from_str(kind.as_str()), Ok(kind));
            let json = serde_json::to_string(&kind).expect("serialise");
            assert_eq!(json, format!("\"{kind}\""));
        }
        assert_eq!(UsageKind::iter().count(), UsageKind::ALL.len());
        for lane in Lane::iter() {
            assert_eq!(Lane::from_str(lane.as_str()), Ok(lane));
            let json = serde_json::to_string(&lane).expect("serialise");
            assert_eq!(json, format!("\"{lane}\""));
        }
        assert_eq!(Lane::iter().count(), Lane::ALL.len());
        assert!(Lane::Metered.counts());
        assert!(!Lane::Relaxed.counts() && !Lane::OwnKeys.counts());
    }

    #[test]
    fn the_meter_fits_up_to_the_budget_and_not_past_it() {
        let meter = Meter {
            used: 900,
            budget: Some(1_000),
        };
        assert!(meter.fits(100));
        assert!(!meter.fits(101));
        assert!(meter.fits(0), "nothing always fits");
        assert_eq!(meter.left(), Some(100));
        let over = Meter {
            used: 1_200,
            budget: Some(1_000),
        };
        assert_eq!(over.left(), Some(0), "never negative");
        assert_eq!(
            over.credits(),
            Some(Credits {
                used: 1,
                total: 0,
                left: 0
            }),
            "never negative"
        );
        let off = Meter {
            used: i64::MAX,
            budget: None,
        };
        assert!(off.fits(i64::MAX), "billing off has no budget");
        assert_eq!(off.left(), None);
        assert_eq!(off.credits(), None);
        assert_eq!(
            Meter {
                used: 371 * MICROS_PER_CREDIT + 1,
                budget: Some(2_200 * MICROS_PER_CREDIT)
            }
            .credits(),
            Some(Credits {
                used: 372,
                total: 2_200,
                left: 1_828
            }),
            "a part credit counts as used"
        );
    }

    #[test]
    fn credits_round_a_cost_up_and_a_budget_down() {
        assert_eq!(credits_for(0), 0);
        assert_eq!(credits_for(-5), 0);
        assert_eq!(credits_for(1), 1);
        assert_eq!(credits_for(MICROS_PER_CREDIT), 1);
        assert_eq!(credits_for(MICROS_PER_CREDIT + 1), 2);
        assert_eq!(whole_credits(MICROS_PER_CREDIT * 3 - 1), 2);
        assert_eq!(whole_credits(-1), 0);
    }

    #[test]
    fn thresholds_fire_once_on_the_way_up() {
        let at = |used| Meter {
            used,
            budget: Some(1_000),
        };
        assert_eq!(at(799).crossed(0), None);
        assert_eq!(at(800).crossed(799), Some(80));
        assert_eq!(at(950).crossed(800), None, "80 already passed");
        assert_eq!(at(1_000).crossed(950), Some(100));
        assert_eq!(at(1_500).crossed(10), Some(100), "the highest one crossed");
        assert_eq!(at(700).crossed(900), None, "a release never fires");
        assert_eq!(
            Meter {
                used: 5,
                budget: None
            }
            .crossed(0),
            None
        );
    }

    #[test]
    fn an_estimate_shows_credits_in_the_cloud_and_a_cost_with_billing_off() {
        let meter = Meter {
            used: 400 * MICROS_PER_CREDIT,
            budget: Some(1_000 * MICROS_PER_CREDIT),
        };
        let metered = meter.estimate(21 * MICROS_PER_CREDIT - 5, Lane::Metered);
        assert_eq!(metered.credits, Some(21), "rounded up");
        assert_eq!(metered.more_like_this, Some(28), "600 left / 21");
        assert_eq!(metered.cost_usd, None, "never a cost in the cloud");
        let relaxed = meter.estimate(21, Lane::Relaxed);
        assert_eq!(relaxed.credits, Some(0));
        assert_eq!(relaxed.more_like_this, None);
        let off = Meter {
            used: 400,
            budget: None,
        }
        .estimate(2_500_000, Lane::Metered);
        assert_eq!(off.credits, None);
        assert_eq!(off.cost_usd, Some(2.5));
    }

    #[test]
    fn a_new_period_resets_the_meter_and_an_older_one_never_does() {
        let december = at("2026-12-04T10:00:00Z");
        let january = at("2027-01-04T10:00:00Z");
        let stored = Stored {
            period_start: Some(december),
            used: 700,
            bonus: 0,
        };
        assert_eq!(
            open_period(stored, december, None),
            Opened {
                period_start: december,
                used: 700,
                bonus: 0,
                reset: false
            }
        );
        assert_eq!(
            open_period(stored, january, None),
            Opened {
                period_start: january,
                used: 0,
                bonus: 0,
                reset: true
            }
        );
        let behind = open_period(stored, at("2026-11-20T08:00:00Z"), None);
        assert_eq!(
            behind.period_start, december,
            "a clock behind keeps the period"
        );
        assert_eq!(behind.used, 700);
        assert!(!behind.reset);
        let first_job = open_period(
            Stored {
                period_start: None,
                used: 0,
                bonus: 0,
            },
            december,
            None,
        );
        assert!(first_job.reset && first_job.used == 0);
    }

    #[test]
    fn the_first_periods_unused_budget_rolls_into_the_second_only() {
        let first = at("2026-11-04T10:00:00Z");
        let second = at("2026-12-04T10:00:00Z");
        let third = at("2027-01-04T10:00:00Z");
        let rule = crate::subscription::Rollover {
            from: first,
            into: second,
            budget: 1_000,
        };
        let after_first = Stored {
            period_start: Some(first),
            used: 300,
            bonus: 0,
        };
        assert_eq!(open_period(after_first, second, Some(rule)).bonus, 700);
        let overspent = Stored {
            used: 1_200,
            ..after_first
        };
        assert_eq!(open_period(overspent, second, Some(rule)).bonus, 0);
        let after_second = Stored {
            period_start: Some(second),
            used: 100,
            bonus: 700,
        };
        assert_eq!(
            open_period(after_second, third, Some(rule)).bonus,
            0,
            "once only"
        );
        let skipped = Stored {
            period_start: Some(first),
            used: 0,
            bonus: 0,
        };
        assert_eq!(
            open_period(skipped, third, Some(rule)).bonus,
            0,
            "only at the second period's start"
        );
        let untouched = Stored {
            period_start: None,
            used: 0,
            bonus: 0,
        };
        assert_eq!(
            open_period(untouched, second, Some(rule)).bonus,
            1_000,
            "an unused first period rolls over whole"
        );
    }

    #[test]
    fn caps_count_what_is_spent_in_the_period() {
        assert!(within_cap(None, i64::MAX, 1));
        assert!(within_cap(Some(1_000), 800, 200));
        assert!(!within_cap(Some(1_000), 800, 201));
        assert!(!within_cap(Some(0), 0, 1));
        assert!(within_cap(Some(0), 500, 0));
        assert!(!within_cap(Some(i64::MAX - 1), i64::MAX, 1));
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        rfc3339.parse().expect("instant")
    }

    #[test]
    fn relaxed_jobs_run_one_at_a_time_per_four_seats_after_counted_jobs() {
        assert_eq!(relaxed_slots(1), 1);
        assert_eq!(relaxed_slots(4), 1);
        assert_eq!(relaxed_slots(8), 2);
        assert_eq!(relaxed_slots(0), 1);
        let now = at("2026-12-13T12:00:00Z");
        let idle = RelaxedQueue {
            running: 0,
            metered_waiting: false,
            started_today: 0,
            last_start: None,
        };
        assert_eq!(relaxed_turn(Media::Image, 1, idle, now), RelaxedTurn::Start);
        let busy = RelaxedQueue { running: 1, ..idle };
        assert_eq!(
            relaxed_turn(Media::Image, 1, busy, now),
            RelaxedTurn::Wait(None)
        );
        assert_eq!(
            relaxed_turn(Media::Image, 8, busy, now),
            RelaxedTurn::Start,
            "two slots with eight seats"
        );
        let behind = RelaxedQueue {
            metered_waiting: true,
            ..idle
        };
        assert_eq!(
            relaxed_turn(Media::Image, 1, behind, now),
            RelaxedTurn::Wait(None),
            "counted jobs go first"
        );
    }

    #[test]
    fn past_the_daily_ceiling_relaxed_starts_are_ten_minutes_apart() {
        let now = at("2026-12-13T12:00:00Z");
        assert_eq!(relaxed_daily_ceiling(Media::Image, 1), 300);
        assert_eq!(relaxed_daily_ceiling(Media::Video, 3), 120);
        let full = RelaxedQueue {
            running: 0,
            metered_waiting: false,
            started_today: 40,
            last_start: Some(at("2026-12-13T11:55:00Z")),
        };
        assert_eq!(
            relaxed_turn(Media::Video, 1, full, now),
            RelaxedTurn::Wait(Some(at("2026-12-13T12:05:00Z")))
        );
        assert_eq!(
            relaxed_turn(Media::Image, 1, full, now),
            RelaxedTurn::Start,
            "40 images is under the image ceiling"
        );
        let later = RelaxedQueue {
            last_start: Some(at("2026-12-13T11:50:00Z")),
            ..full
        };
        assert_eq!(
            relaxed_turn(Media::Video, 1, later, now),
            RelaxedTurn::Start
        );
    }
}
