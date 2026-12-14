//! Cadences: turning "three posts a day for two weeks, 9am, 1pm and 6pm, Europe/Berlin" into a
//! list of UTC instants.
//!
//! Daylight saving: a local time in a spring-forward gap shifts forward to the next instant that
//! exists; a local time that happens twice on a fall-back day takes the earlier occurrence.

use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeDelta, TimeZone as _, Utc};
use chrono_tz::Tz;

use crate::clock::Clock;

/// The furthest ahead a single cadence may schedule.
///
/// A year. Beyond that the brand context is stale (see
/// [`crate::brand::BRAND_CONTEXT_MAX_AGE_DAYS`]).
pub const MAX_CADENCE_DAYS: u32 = 365;

/// The most posts a cadence may schedule in one day.
///
/// Not a platform limit: past this, accounts risk being flagged for spam.
pub const MAX_POSTS_PER_DAY: u32 = 24;

/// The most instants one cadence may expand to.
///
/// `MAX_POSTS_PER_DAY * MAX_CADENCE_DAYS`. Bounds an allocation made from request data.
pub const MAX_CADENCE_SLOTS: usize = (MAX_POSTS_PER_DAY as usize) * (MAX_CADENCE_DAYS as usize);

/// How far forward to search for a local time that exists.
///
/// Four hours: real gaps are at most two hours, and the search must still terminate quickly.
const DST_GAP_SEARCH_MINUTES: i64 = 240;

/// One minute, as a compile-time constant so the search loop cannot panic on a delta construction.
const ONE_MINUTE: TimeDelta = TimeDelta::minutes(1);

/// A posting schedule, in the customer's own time zone.
///
/// The zone is stored, not an offset, so "9am" stays 9am across clock changes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cadence {
    /// How many posts per day. Must equal `times.len()`.
    pub posts_per_day: u32,
    /// How many consecutive days to run for.
    pub days: u32,
    /// The first day, in the cadence's own zone.
    pub start_date: NaiveDate,
    /// The local times of day to post at.
    #[serde(with = "hhmm")]
    pub times: Vec<NaiveTime>,
    /// IANA zone name, e.g. `Europe/Berlin`.
    pub timezone: Tz,
}

impl Cadence {
    /// Check the cadence is expandable, without needing a clock.
    ///
    /// # Errors
    ///
    /// The first problem found.
    pub fn validate(&self) -> Result<(), CadenceError> {
        if self.posts_per_day == 0 {
            return Err(CadenceError::NoPostsPerDay);
        }
        if self.posts_per_day > MAX_POSTS_PER_DAY {
            return Err(CadenceError::TooManyPostsPerDay {
                found: self.posts_per_day,
                max: MAX_POSTS_PER_DAY,
            });
        }
        if self.days == 0 {
            return Err(CadenceError::ZeroDays);
        }
        if self.days > MAX_CADENCE_DAYS {
            return Err(CadenceError::TooManyDays {
                found: self.days,
                max: MAX_CADENCE_DAYS,
            });
        }

        let times_len = u32::try_from(self.times.len()).unwrap_or(u32::MAX);
        if times_len != self.posts_per_day {
            // Refused rather than reconciled by truncating or repeating.
            return Err(CadenceError::TimesCountMismatch {
                posts_per_day: self.posts_per_day,
                times: times_len,
            });
        }

        let mut sorted = self.times.clone();
        sorted.sort_unstable();
        if let Some(window) = sorted.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(CadenceError::DuplicateTime { time: window[0] });
        }

        let total = (self.posts_per_day as usize).saturating_mul(self.days as usize);
        if total > MAX_CADENCE_SLOTS {
            return Err(CadenceError::TooManySlots {
                found: total,
                max: MAX_CADENCE_SLOTS,
            });
        }

        Ok(())
    }

    /// Expand the cadence into concrete UTC instants.
    ///
    /// Sorted ascending and deduplicated (two gap times can shift onto one instant). The clock
    /// refuses a cadence entirely in the past, which the worker would otherwise publish at once.
    ///
    /// # Errors
    ///
    /// [`CadenceError`], including [`CadenceError::UnresolvableLocalTime`] if a local time cannot
    /// be placed even after searching forward through a daylight-saving gap.
    pub fn slots(&self, clock: &dyn Clock) -> Result<Vec<DateTime<Utc>>, CadenceError> {
        self.validate()?;

        let mut sorted_times = self.times.clone();
        sorted_times.sort_unstable();

        let mut out =
            Vec::with_capacity((self.posts_per_day as usize).saturating_mul(self.days as usize));
        for day in 0..self.days {
            let date = self
                .start_date
                .checked_add_days(Days::new(u64::from(day)))
                .ok_or(CadenceError::StartDateOutOfRange {
                    start_date: self.start_date,
                })?;
            for time in &sorted_times {
                let instant = resolve_local(self.timezone, date, *time).ok_or(
                    CadenceError::UnresolvableLocalTime {
                        date,
                        time: *time,
                        timezone: self.timezone,
                    },
                )?;
                out.push(instant);
            }
        }

        // A time shifted out of a DST gap can overtake the next one, so sort after the loop.
        out.sort_unstable();
        out.dedup();

        let now = clock.now();
        match out.last() {
            Some(last) if *last < now => Err(CadenceError::EntirelyInThePast {
                last_slot: *last,
                now,
            }),
            // Unreachable: `validate` proved both `days` and `posts_per_day` are at least one.
            None => Err(CadenceError::NoPostsPerDay),
            Some(_) => Ok(out),
        }
    }

    /// The slots that have not happened yet.
    ///
    /// What the scheduler queues on launch. Filters [`Cadence::slots`], so the approved preview
    /// and the worker's jobs come from the same list.
    ///
    /// # Errors
    ///
    /// As [`Cadence::slots`].
    pub fn upcoming_slots(&self, clock: &dyn Clock) -> Result<Vec<DateTime<Utc>>, CadenceError> {
        let now = clock.now();
        Ok(self
            .slots(clock)?
            .into_iter()
            .filter(|slot| *slot >= now)
            .collect())
    }

    /// How many instants this cadence expands to, before daylight-saving collapse.
    #[must_use]
    pub const fn nominal_slot_count(&self) -> usize {
        (self.posts_per_day as usize).saturating_mul(self.days as usize)
    }
}

/// Place a local date and time on the timeline.
///
/// Returns `None` only if no instant within [`DST_GAP_SEARCH_MINUTES`] exists, which no real zone
/// produces.
fn resolve_local(tz: Tz, date: NaiveDate, time: NaiveTime) -> Option<DateTime<Utc>> {
    let start = date.and_time(time);
    let mut naive = start;
    let deadline = start.checked_add_signed(TimeDelta::minutes(DST_GAP_SEARCH_MINUTES))?;

    loop {
        // `earliest` takes the first occurrence of a repeated fall-back hour.
        if let Some(resolved) = tz.from_local_datetime(&naive).earliest() {
            return Some(resolved.with_timezone(&Utc));
        }
        naive = naive.checked_add_signed(ONE_MINUTE)?;
        if naive > deadline {
            return None;
        }
    }
}

/// Wire format for the times list: `"09:00"`, or `"09:00:30"` when seconds are significant.
///
/// Hand-written because `chrono`'s `NaiveTime` serialisation always emits seconds.
mod hhmm {
    use chrono::{NaiveTime, Timelike as _};
    use serde::{Deserialize as _, Deserializer, Serializer};

    /// Formats accepted on the way in, most specific first.
    const ACCEPTED: [&str; 2] = ["%H:%M:%S", "%H:%M"];

    pub(super) fn serialize<S: Serializer>(
        times: &[NaiveTime],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(times.iter().map(|time| {
            if time.second() == 0 && time.nanosecond() == 0 {
                time.format("%H:%M").to_string()
            } else {
                time.format("%H:%M:%S").to_string()
            }
        }))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<NaiveTime>, D::Error> {
        let raw = Vec::<String>::deserialize(deserializer)?;
        raw.iter()
            .map(|text| {
                ACCEPTED
                    .iter()
                    .find_map(|format| NaiveTime::parse_from_str(text, format).ok())
                    .ok_or_else(|| {
                        serde::de::Error::custom(format!(
                            "`{}` is not a time of day in HH:MM or HH:MM:SS form",
                            text.chars().take(32).collect::<String>()
                        ))
                    })
            })
            .collect()
    }
}

/// Why a cadence cannot be turned into a schedule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CadenceError {
    /// `postsPerDay` is zero.
    #[error("postsPerDay must be at least 1")]
    NoPostsPerDay,

    /// `postsPerDay` is past the point where a schedule becomes spam.
    #[error("postsPerDay {found} is over the {max} limit")]
    TooManyPostsPerDay {
        /// What was asked for.
        found: u32,
        /// The ceiling.
        max: u32,
    },

    /// `days` is zero.
    #[error("days must be at least 1")]
    ZeroDays,

    /// `days` reaches further ahead than a brand context stays fresh.
    #[error("days {found} is over the {max} limit")]
    TooManyDays {
        /// What was asked for.
        found: u32,
        /// The ceiling.
        max: u32,
    },

    /// `times` does not have exactly `postsPerDay` entries.
    #[error("postsPerDay is {posts_per_day} but {times} times were given")]
    TimesCountMismatch {
        /// The declared rate.
        posts_per_day: u32,
        /// How many times were supplied.
        times: u32,
    },

    /// The same local time appears twice.
    ///
    /// Refused rather than silently deduplicated, which would make `postsPerDay` wrong.
    #[error("`{time}` appears twice in the times list")]
    DuplicateTime {
        /// The repeated time.
        time: NaiveTime,
    },

    /// The cadence expands to more instants than one automation may hold.
    #[error("this cadence expands to {found} posts, over the {max} limit")]
    TooManySlots {
        /// How many it would produce.
        found: usize,
        /// The ceiling.
        max: usize,
    },

    /// `start_date` plus `days` runs off the end of the calendar.
    #[error("start date {start_date} plus the cadence length is not a representable date")]
    StartDateOutOfRange {
        /// The offending start date.
        start_date: NaiveDate,
    },

    /// A local time could not be placed on the timeline at all.
    #[error("{date} {time} does not exist in {timezone} and no nearby instant does either")]
    UnresolvableLocalTime {
        /// The local date.
        date: NaiveDate,
        /// The local time.
        time: NaiveTime,
        /// The zone.
        timezone: Tz,
    },

    /// Every slot in the cadence has already elapsed.
    ///
    /// Its own error rather than an empty list, so a stale automation cannot publish its whole
    /// batch at once.
    #[error("the cadence ended at {last_slot}, before now ({now})")]
    EntirelyInThePast {
        /// The last instant the cadence produces.
        last_slot: DateTime<Utc>,
        /// The current instant.
        now: DateTime<Utc>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("valid date")
    }

    fn time(text: &str) -> NaiveTime {
        NaiveTime::parse_from_str(text, "%H:%M").expect("valid time")
    }

    fn clock_at(rfc3339: &str) -> FixedClock {
        FixedClock::new(instant(rfc3339))
    }

    #[test]
    fn a_simple_cadence_expands_day_by_day() {
        let cadence = Cadence {
            posts_per_day: 2,
            days: 3,
            start_date: date("2026-06-01"),
            times: vec![time("09:00"), time("18:30")],
            timezone: chrono_tz::UTC,
        };
        let slots = cadence
            .slots(&clock_at("2026-05-31T00:00:00Z"))
            .expect("expands");
        assert_eq!(
            slots,
            vec![
                instant("2026-06-01T09:00:00Z"),
                instant("2026-06-01T18:30:00Z"),
                instant("2026-06-02T09:00:00Z"),
                instant("2026-06-02T18:30:00Z"),
                instant("2026-06-03T09:00:00Z"),
                instant("2026-06-03T18:30:00Z"),
            ]
        );
        assert_eq!(slots.len(), cadence.nominal_slot_count());
    }

    #[test]
    fn a_zoned_cadence_is_converted_to_utc() {
        // 09:00 in New York is 14:00 UTC in winter and 13:00 UTC in summer.
        let winter = Cadence {
            posts_per_day: 1,
            days: 1,
            start_date: date("2024-01-15"),
            times: vec![time("09:00")],
            timezone: chrono_tz::America::New_York,
        };
        assert_eq!(
            winter
                .slots(&clock_at("2024-01-01T00:00:00Z"))
                .expect("expands"),
            vec![instant("2024-01-15T14:00:00Z")]
        );

        let summer = Cadence {
            start_date: date("2024-07-15"),
            ..winter
        };
        assert_eq!(
            summer
                .slots(&clock_at("2024-01-01T00:00:00Z"))
                .expect("expands"),
            vec![instant("2024-07-15T13:00:00Z")]
        );
    }

    #[test]
    fn a_local_time_that_does_not_exist_shifts_forward() {
        // America/New_York, 10 March 2024: 02:30 never happens.
        let cadence = Cadence {
            posts_per_day: 1,
            days: 1,
            start_date: date("2024-03-10"),
            times: vec![time("02:30")],
            timezone: chrono_tz::America::New_York,
        };
        let slots = cadence
            .slots(&clock_at("2024-03-01T00:00:00Z"))
            .expect("expands");
        // 03:00 EDT is UTC-4.
        assert_eq!(slots, vec![instant("2024-03-10T07:00:00Z")]);

        // The days either side are not shifted.
        let before = Cadence {
            start_date: date("2024-03-09"),
            ..cadence.clone()
        };
        assert_eq!(
            before
                .slots(&clock_at("2024-03-01T00:00:00Z"))
                .expect("expands"),
            vec![instant("2024-03-09T07:30:00Z")],
            "02:30 EST is 07:30 UTC"
        );
        let after = Cadence {
            start_date: date("2024-03-11"),
            ..cadence
        };
        assert_eq!(
            after
                .slots(&clock_at("2024-03-01T00:00:00Z"))
                .expect("expands"),
            vec![instant("2024-03-11T06:30:00Z")],
            "02:30 EDT is 06:30 UTC"
        );
    }

    #[test]
    fn a_local_time_that_happens_twice_takes_the_first() {
        // America/New_York, 3 November 2024: 01:30 happens at UTC-4 and again at UTC-5.
        let cadence = Cadence {
            posts_per_day: 1,
            days: 1,
            start_date: date("2024-11-03"),
            times: vec![time("01:30")],
            timezone: chrono_tz::America::New_York,
        };
        let slots = cadence
            .slots(&clock_at("2024-11-01T00:00:00Z"))
            .expect("expands");
        assert_eq!(
            slots,
            vec![instant("2024-11-03T05:30:00Z")],
            "the EDT occurrence, not the EST one"
        );
        assert_eq!(slots.len(), 1, "a repeated hour must not repeat the post");
    }

    #[test]
    fn a_cadence_spanning_a_dst_change_keeps_the_local_time_the_customer_chose() {
        // 09:00 stays 09:00 locally while the UTC instant moves by an hour.
        let cadence = Cadence {
            posts_per_day: 1,
            days: 3,
            start_date: date("2024-11-02"),
            times: vec![time("09:00")],
            timezone: chrono_tz::America::New_York,
        };
        assert_eq!(
            cadence
                .slots(&clock_at("2024-11-01T00:00:00Z"))
                .expect("expands"),
            vec![
                instant("2024-11-02T13:00:00Z"), // EDT, UTC-4
                instant("2024-11-03T14:00:00Z"), // EST, UTC-5
                instant("2024-11-04T14:00:00Z"),
            ]
        );
    }

    #[test]
    fn two_times_that_collapse_onto_one_instant_produce_one_post() {
        // 02:15 and 02:45 are both in the gap and both shift to 03:00.
        let cadence = Cadence {
            posts_per_day: 2,
            days: 1,
            start_date: date("2024-03-10"),
            times: vec![time("02:15"), time("02:45")],
            timezone: chrono_tz::America::New_York,
        };
        let slots = cadence
            .slots(&clock_at("2024-03-01T00:00:00Z"))
            .expect("expands");
        assert_eq!(slots, vec![instant("2024-03-10T07:00:00Z")]);
        assert!(
            slots.len() < cadence.nominal_slot_count(),
            "the collapse is expected and visible"
        );
    }

    #[test]
    fn slots_come_back_sorted_even_when_the_shift_reorders_them() {
        // A time shifted out of a gap can overtake the next; the scheduler needs order.
        let cadence = Cadence {
            posts_per_day: 3,
            days: 2,
            start_date: date("2024-03-09"),
            times: vec![time("23:00"), time("02:30"), time("12:00")],
            timezone: chrono_tz::America::New_York,
        };
        let slots = cadence
            .slots(&clock_at("2024-03-01T00:00:00Z"))
            .expect("expands");
        assert!(slots.windows(2).all(|pair| pair[0] < pair[1]), "{slots:?}");
        assert_eq!(slots.len(), 6);
    }

    #[test]
    fn a_cadence_entirely_in_the_past_is_refused() {
        // Otherwise the worker would publish the whole batch at once.
        let cadence = Cadence {
            posts_per_day: 1,
            days: 2,
            start_date: date("2026-01-01"),
            times: vec![time("09:00")],
            timezone: chrono_tz::UTC,
        };
        let err = cadence
            .slots(&clock_at("2026-03-01T00:00:00Z"))
            .expect_err("must refuse");
        assert_eq!(
            err,
            CadenceError::EntirelyInThePast {
                last_slot: instant("2026-01-02T09:00:00Z"),
                now: instant("2026-03-01T00:00:00Z"),
            }
        );
    }

    #[test]
    fn a_cadence_that_has_started_but_not_finished_is_fine() {
        let cadence = Cadence {
            posts_per_day: 1,
            days: 5,
            start_date: date("2026-01-01"),
            times: vec![time("09:00")],
            timezone: chrono_tz::UTC,
        };
        let clock = clock_at("2026-01-03T12:00:00Z");
        assert_eq!(cadence.slots(&clock).expect("expands").len(), 5);
        assert_eq!(
            cadence.upcoming_slots(&clock).expect("expands"),
            vec![
                instant("2026-01-04T09:00:00Z"),
                instant("2026-01-05T09:00:00Z")
            ],
            "only the slots still ahead are queued"
        );
    }

    #[test]
    fn the_times_list_must_match_posts_per_day() {
        let cadence = Cadence {
            posts_per_day: 3,
            days: 1,
            start_date: date("2026-06-01"),
            times: vec![time("09:00"), time("18:00")],
            timezone: chrono_tz::UTC,
        };
        assert_eq!(
            cadence.validate(),
            Err(CadenceError::TimesCountMismatch {
                posts_per_day: 3,
                times: 2
            })
        );
    }

    #[test]
    fn a_repeated_time_is_refused() {
        let cadence = Cadence {
            posts_per_day: 2,
            days: 1,
            start_date: date("2026-06-01"),
            times: vec![time("09:00"), time("09:00")],
            timezone: chrono_tz::UTC,
        };
        assert_eq!(
            cadence.validate(),
            Err(CadenceError::DuplicateTime {
                time: time("09:00")
            })
        );
    }

    #[test]
    fn degenerate_cadences_are_refused() {
        let base = Cadence {
            posts_per_day: 1,
            days: 1,
            start_date: date("2026-06-01"),
            times: vec![time("09:00")],
            timezone: chrono_tz::UTC,
        };

        assert_eq!(
            Cadence {
                posts_per_day: 0,
                times: vec![],
                ..base.clone()
            }
            .validate(),
            Err(CadenceError::NoPostsPerDay)
        );
        assert_eq!(
            Cadence {
                days: 0,
                ..base.clone()
            }
            .validate(),
            Err(CadenceError::ZeroDays)
        );
        assert_eq!(
            Cadence {
                days: MAX_CADENCE_DAYS + 1,
                ..base.clone()
            }
            .validate(),
            Err(CadenceError::TooManyDays {
                found: MAX_CADENCE_DAYS + 1,
                max: MAX_CADENCE_DAYS
            })
        );

        let too_frequent = Cadence {
            posts_per_day: MAX_POSTS_PER_DAY + 1,
            times: (0..=MAX_POSTS_PER_DAY)
                .map(|i| {
                    NaiveTime::from_hms_opt(0, 0, 0).expect("midnight")
                        + TimeDelta::minutes(i64::from(i))
                })
                .collect(),
            ..base
        };
        assert_eq!(
            too_frequent.validate(),
            Err(CadenceError::TooManyPostsPerDay {
                found: MAX_POSTS_PER_DAY + 1,
                max: MAX_POSTS_PER_DAY
            })
        );
    }

    #[test]
    fn the_biggest_permitted_cadence_still_expands() {
        // Exercises the allocation bound.
        let cadence = Cadence {
            posts_per_day: MAX_POSTS_PER_DAY,
            days: MAX_CADENCE_DAYS,
            start_date: date("2026-01-01"),
            times: (0..MAX_POSTS_PER_DAY)
                .map(|hour| NaiveTime::from_hms_opt(hour, 0, 0).expect("valid hour"))
                .collect(),
            timezone: chrono_tz::Europe::Berlin,
        };
        let slots = cadence
            .slots(&clock_at("2025-12-01T00:00:00Z"))
            .expect("expands");
        // One instant is lost to the spring-forward gap: 02:00 local does not exist that day.
        assert_eq!(slots.len(), MAX_CADENCE_SLOTS - 1);
        assert!(slots.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_wire_shape_is_the_one_in_the_spec() {
        // `{ postsPerDay, days, startDate, times[], timezone }`.
        let cadence = Cadence {
            posts_per_day: 2,
            days: 14,
            start_date: date("2026-06-01"),
            times: vec![time("09:00"), time("18:30")],
            timezone: chrono_tz::Europe::Berlin,
        };
        let json = serde_json::to_string(&cadence).expect("encode");
        assert_eq!(
            json,
            r#"{"postsPerDay":2,"days":14,"startDate":"2026-06-01","times":["09:00","18:30"],"timezone":"Europe/Berlin"}"#
        );
        let back: Cadence = serde_json::from_str(&json).expect("decode");
        assert_eq!(back, cadence);
    }

    #[test]
    fn times_accept_seconds_on_the_way_in_and_omit_them_on_the_way_out() {
        let cadence: Cadence = serde_json::from_str(
            r#"{"postsPerDay":2,"days":1,"startDate":"2026-06-01","times":["09:00:00","18:30:45"],"timezone":"UTC"}"#,
        )
        .expect("decode");
        assert_eq!(cadence.times[0], time("09:00"));
        let json = serde_json::to_string(&cadence).expect("encode");
        assert!(json.contains(r#"["09:00","18:30:45"]"#), "{json}");
    }

    #[test]
    fn a_time_that_is_not_a_time_is_refused() {
        for bad in ["25:00", "9am", "", "09:00:00.5x"] {
            let body = format!(
                r#"{{"postsPerDay":1,"days":1,"startDate":"2026-06-01","times":["{bad}"],"timezone":"UTC"}}"#
            );
            assert!(
                serde_json::from_str::<Cadence>(&body).is_err(),
                "{bad} must be refused"
            );
        }
    }

    #[test]
    fn an_unknown_timezone_is_refused() {
        // An unknown zone must not silently fall back to UTC.
        let body = r#"{"postsPerDay":1,"days":1,"startDate":"2026-06-01","times":["09:00"],"timezone":"Mars/Olympus"}"#;
        assert!(serde_json::from_str::<Cadence>(body).is_err());
    }
}
