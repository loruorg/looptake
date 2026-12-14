//! Usage periods: the months a budget resets on.
//!
//! A period is counted in whole months from an anchor: the subscription's period start on a paid
//! plan (a yearly plan resets monthly on the anniversary day), the team's creation on Free, and the
//! first of the month with billing off. No I/O: callers pass the anchor and the instant.

/// The furthest a period search will walk from its anchor, in months.
///
/// Clamps a corrupt anchor (year 1 or 9999) so the month count cannot overflow on the way into
/// [`chrono::Months`].
const MAX_PERIODS_FROM_ANCHOR: i32 = 24_000;

/// One usage period: the boundary it starts on and the boundary it ends on.
///
/// The usage meter and the monthly quotas count per period. The anchor is a whole instant;
/// `checked_add_months` clamps the 31st to shorter months, which never skips a month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingPeriod {
    /// The instant this period began. **This is the period's identity**: the meter resets when it
    /// changes, so repeated reads must derive the same value.
    pub start: chrono::DateTime<chrono::Utc>,
    /// The instant it ends, which is the next period's `start`. Half-open.
    pub end: chrono::DateTime<chrono::Utc>,
}

impl BillingPeriod {
    /// The monthly period containing `at`, counted in whole months from `anchor`.
    ///
    /// An `at` before `anchor` yields the anchor's period, so the caller's guard refuses rather
    /// than resetting for a period that has not begun.
    #[must_use]
    pub fn containing(
        anchor: chrono::DateTime<chrono::Utc>,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Self {
        let elapsed = whole_months_between(anchor, at);
        let start = add_months(anchor, elapsed);
        Self {
            start,
            end: add_months(anchor, elapsed.saturating_add(1)),
        }
    }

    /// The UTC calendar month containing `at`: the period with billing off.
    #[must_use]
    pub fn calendar_month(at: chrono::DateTime<chrono::Utc>) -> Self {
        Self::containing(chrono::DateTime::UNIX_EPOCH, at)
    }

    /// Whether `at` falls inside this period. Half-open: `[start, end)`.
    #[must_use]
    pub fn contains(self, at: chrono::DateTime<chrono::Utc>) -> bool {
        at >= self.start && at < self.end
    }
}

/// `anchor` plus `months`, clamped to the range this product can represent.
///
/// Clamps instead of panicking (`expect` is denied outside tests). The ceiling is one month past
/// [`MAX_PERIODS_FROM_ANCHOR`] so a period at the ceiling still has a later `end`.
fn add_months(anchor: chrono::DateTime<chrono::Utc>, months: i32) -> chrono::DateTime<chrono::Utc> {
    let months = months.clamp(0, MAX_PERIODS_FROM_ANCHOR.saturating_add(1));
    let step = chrono::Months::new(months.unsigned_abs());
    anchor.checked_add_months(step).unwrap_or(anchor)
}

/// How many whole months have elapsed from `anchor` to `at`, never negative.
///
/// Calendar difference plus one boundary correction, not a month-by-month loop. The correction
/// handles clamped days and time of day (e.g. 28 Feb 09:00 against a 31 Jan 14:32 anchor is 0).
fn whole_months_between(
    anchor: chrono::DateTime<chrono::Utc>,
    at: chrono::DateTime<chrono::Utc>,
) -> i32 {
    use chrono::Datelike as _;

    if at <= anchor {
        return 0;
    }
    // `month()` is 1..=12, so the fallback is never used; it avoids a panic.
    let month_of =
        |value: &chrono::DateTime<chrono::Utc>| i32::try_from(value.month()).unwrap_or(1);
    let raw = at
        .year()
        .saturating_sub(anchor.year())
        .saturating_mul(MONTHS_PER_YEAR_I32)
        .saturating_add(month_of(&at) - month_of(&anchor))
        .clamp(0, MAX_PERIODS_FROM_ANCHOR);

    // Day and time of day are not in the subtraction; at most one correction either way.
    if add_months(anchor, raw) > at {
        raw.saturating_sub(1).max(0)
    } else if raw < MAX_PERIODS_FROM_ANCHOR && add_months(anchor, raw + 1) <= at {
        raw + 1
    } else {
        raw
    }
}

/// Months in a year.
const MONTHS_PER_YEAR_I32: i32 = 12;

#[cfg(test)]
mod tests {
    use super::*;

    /// An instant, or a panic naming the literal that is wrong.
    fn at(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339).map_or_else(
            |error| panic!("`{rfc3339}` is not an instant: {error}"),
            |value| value.with_timezone(&chrono::Utc),
        )
    }

    #[test]
    fn a_period_is_the_month_that_contains_the_instant() {
        // Periods count from the team's anchor, not the first of the month.
        let anchor = at("2026-01-12T14:32:00Z");

        // Before the first boundary: still the anchor's own period.
        let first = BillingPeriod::containing(anchor, at("2026-01-30T00:00:00Z"));
        assert_eq!(first.start, anchor);
        assert_eq!(first.end, at("2026-02-12T14:32:00Z"));
        assert!(first.contains(at("2026-01-30T00:00:00Z")));

        // Either side of the boundary are different periods.
        assert_eq!(
            BillingPeriod::containing(anchor, at("2026-02-12T14:31:59Z")).start,
            anchor
        );
        assert_eq!(
            BillingPeriod::containing(anchor, at("2026-02-12T14:32:00Z")).start,
            at("2026-02-12T14:32:00Z"),
            "the boundary instant belongs to the period it opens, not the one it closes"
        );

        // Months later, without walking a month at a time.
        let later = BillingPeriod::containing(anchor, at("2026-07-01T09:00:00Z"));
        assert_eq!(later.start, at("2026-06-12T14:32:00Z"));
        assert_eq!(later.end, at("2026-07-12T14:32:00Z"));
    }

    #[test]
    fn a_month_end_anchor_clamps_instead_of_skipping_a_month() {
        // February has no 31st: clamp to the 28th rather than skip February.
        let anchor = at("2026-01-31T14:32:00Z");
        let february = BillingPeriod::containing(anchor, at("2026-02-28T15:00:00Z"));
        assert_eq!(february.start, at("2026-02-28T14:32:00Z"));
        assert_eq!(february.end, at("2026-03-31T14:32:00Z"));

        // Before the clamped boundary's time of day, still January's period.
        assert_eq!(
            BillingPeriod::containing(anchor, at("2026-02-28T09:00:00Z")).start,
            anchor
        );

        // March has a 31st again, so the anchor's day comes back.
        assert_eq!(
            BillingPeriod::containing(anchor, at("2026-03-31T14:32:00Z")).start,
            at("2026-03-31T14:32:00Z")
        );
    }

    #[test]
    fn every_month_of_a_year_starts_exactly_once() {
        // A year walked hourly gives exactly twelve boundaries, across a leap day and a 31st anchor.
        let anchor = at("2024-01-31T00:00:00Z");
        let mut boundaries = std::collections::BTreeSet::new();
        let mut cursor = anchor;
        let stop = at("2025-01-31T00:00:00Z");
        while cursor < stop {
            let period = BillingPeriod::containing(anchor, cursor);
            assert!(
                period.contains(cursor),
                "{cursor} is not inside the period {period:?} it was derived from"
            );
            boundaries.insert(period.start);
            cursor += chrono::TimeDelta::hours(1);
        }
        assert_eq!(
            boundaries.len(),
            12,
            "a year produced {} periods: {boundaries:?}",
            boundaries.len()
        );
    }

    #[test]
    fn billing_off_counts_calendar_months() {
        let period = BillingPeriod::calendar_month(at("2028-02-29T23:59:59Z"));
        assert_eq!(period.start, at("2028-02-01T00:00:00Z"));
        assert_eq!(period.end, at("2028-03-01T00:00:00Z"));
        assert_eq!(
            BillingPeriod::calendar_month(at("2026-12-01T00:00:00Z")).start,
            at("2026-12-01T00:00:00Z")
        );
    }

    #[test]
    fn an_instant_before_the_anchor_produces_the_anchors_own_period() {
        // A clock that went backwards: the anchor's period makes the caller's guard refuse.
        let anchor = at("2026-05-01T00:00:00Z");
        let period = BillingPeriod::containing(anchor, at("2020-01-01T00:00:00Z"));
        assert_eq!(period.start, anchor);
        assert_eq!(period.end, at("2026-06-01T00:00:00Z"));
    }

    #[test]
    fn an_absurd_anchor_is_clamped_rather_than_overflowing() {
        // Must clamp, not panic.
        let anchor = at("0001-01-01T00:00:00Z");
        let period = BillingPeriod::containing(anchor, at("9999-12-31T23:59:59Z"));
        assert!(period.start >= anchor);
        assert!(period.end > period.start, "{period:?}");
    }
}
