//! Abuse limits: the ceilings every team works under, whatever it pays.
//!
//! None of these is a price. What a plan includes (budget, parallel jobs, seats) is in
//! [`crate::plan`].

/// A limit that may be absent.
///
/// An enum, not a `u32::MAX` sentinel, so the UI cannot render the sentinel as a number.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Quota {
    /// At most this many per period.
    Limited(u32),
    /// No ceiling.
    Unlimited,
}

impl Quota {
    /// Whether one more unit is permitted given `used` already consumed.
    ///
    /// Strictly `used < limit`, so a limit of 100 permits exactly 100 units.
    #[must_use]
    pub const fn allows(self, used: u32) -> bool {
        match self {
            Self::Limited(limit) => used < limit,
            Self::Unlimited => true,
        }
    }

    /// Whether `wanted` more units are permitted at once.
    ///
    /// For batch endpoints (`POST /generations` takes 1–10); [`Self::allows`] checks only one.
    #[must_use]
    pub const fn allows_batch(self, used: u32, wanted: u32) -> bool {
        match self {
            Self::Limited(limit) => match used.checked_add(wanted) {
                Some(total) => total <= limit,
                // A total that overflows `u32` is past any real limit by an enormous margin.
                None => false,
            },
            Self::Unlimited => true,
        }
    }

    /// Units left, or `None` when there is no ceiling.
    ///
    /// `None` so the UI must render "Unlimited" rather than a number.
    #[must_use]
    pub const fn remaining(self, used: u32) -> Option<u32> {
        match self {
            Self::Limited(limit) => Some(limit.saturating_sub(used)),
            Self::Unlimited => None,
        }
    }

    /// The ceiling, when there is one.
    #[must_use]
    pub const fn limit(self) -> Option<u32> {
        match self {
            Self::Limited(limit) => Some(limit),
            Self::Unlimited => None,
        }
    }

    /// Whether this quota has no ceiling.
    #[must_use]
    pub const fn is_unlimited(self) -> bool {
        matches!(self, Self::Unlimited)
    }

    /// The wider of two quotas, with `Unlimited` beating every number.
    ///
    /// An explicit match, not the derived `Ord`, which depends on variant order.
    #[must_use]
    pub const fn widest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unlimited, _) | (_, Self::Unlimited) => Self::Unlimited,
            (Self::Limited(a), Self::Limited(b)) => Self::Limited(if a >= b { a } else { b }),
        }
    }
}

/// The limits every team works under. Each one stops abuse; none is a price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Turbo-format posts per month. Turbo uses no models, so this is a throughput limit.
    pub turbo_posts_per_month: Quota,
    /// Maximum characters in a UGC script.
    pub ugc_characters: u32,
    /// Synthetic presenters the team may keep.
    pub influencers: u32,
    /// Automations that may be created per month.
    pub automations_per_month: Quota,
    /// Accepted, renderable content pieces per month.
    pub content_pieces_per_month: Quota,
    /// Connected social accounts.
    pub accounts: Quota,
    /// Workspaces (brands) the team may hold.
    pub workspaces: Quota,
    /// Largest render size.
    pub max_resolution: Resolution,
}

/// The one set of limits.
pub const LIMITS: Limits = Limits {
    turbo_posts_per_month: Quota::Limited(10_000),
    ugc_characters: 5_000,
    influencers: 200,
    automations_per_month: Quota::Limited(500),
    content_pieces_per_month: Quota::Limited(10_000),
    accounts: Quota::Limited(200),
    workspaces: Quota::Limited(100),
    max_resolution: Resolution::P2160,
};

/// The largest frame a render may have.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Resolution {
    /// 720x1280.
    #[serde(rename = "720p")]
    P720,
    /// 1080x1920.
    #[serde(rename = "1080p")]
    P1080,
    /// 2160x3840.
    #[serde(rename = "4k")]
    P2160,
}

impl Resolution {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P2160 => "4k",
        }
    }

    /// The short side in pixels (the width of a 9:16 frame).
    #[must_use]
    pub const fn short_side(self) -> u32 {
        match self {
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P2160 => 2160,
        }
    }
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_stop_abuse_and_nothing_else() {
        // Generous enough that no real team meets them.
        assert_eq!(LIMITS.workspaces, Quota::Limited(100));
        assert_eq!(LIMITS.accounts, Quota::Limited(200));
        assert_eq!(LIMITS.max_resolution, Resolution::P2160);
    }

    #[test]
    fn resolutions_have_stable_wire_strings() {
        for (value, wire) in [
            (Resolution::P720, "\"720p\""),
            (Resolution::P1080, "\"1080p\""),
            (Resolution::P2160, "\"4k\""),
        ] {
            assert_eq!(serde_json::to_string(&value).expect("serialise"), wire);
            assert_eq!(format!("\"{value}\""), wire);
        }
    }

    #[test]
    fn a_limit_of_n_permits_exactly_n() {
        // Guards the `used <= limit` off-by-one.
        let quota = Quota::Limited(3);
        assert!(quota.allows(0));
        assert!(quota.allows(2));
        assert!(!quota.allows(3));
        assert!(!quota.allows(4));
        assert_eq!(quota.remaining(1), Some(2));
        assert_eq!(quota.remaining(99), Some(0), "remaining must not underflow");
    }

    #[test]
    fn a_batch_is_checked_as_a_batch() {
        // `POST /generations` creates up to ten rows from one request.
        let quota = Quota::Limited(100);
        assert!(quota.allows_batch(95, 5));
        assert!(!quota.allows_batch(95, 6));
        assert!(
            !quota.allows_batch(u32::MAX, 1),
            "overflow must refuse, not wrap"
        );
        assert!(Quota::Unlimited.allows_batch(u32::MAX, u32::MAX));
    }

    #[test]
    fn unlimited_reports_no_number() {
        // The UI must render "Unlimited", not a huge integer.
        assert!(Quota::Unlimited.allows(u32::MAX));
        assert_eq!(Quota::Unlimited.remaining(500), None);
        assert_eq!(Quota::Unlimited.limit(), None);
        assert!(Quota::Unlimited.is_unlimited());
        assert!(!Quota::Limited(1).is_unlimited());
    }

    #[test]
    fn a_quota_round_trips_through_json() {
        // The quota shape reaches the API in `GET /me`, so its encoding is a contract.
        for quota in [Quota::Limited(7), Quota::Unlimited] {
            let json = serde_json::to_string(&quota).expect("serialise");
            assert_eq!(
                serde_json::from_str::<Quota>(&json).expect("deserialise"),
                quota
            );
        }
    }

    #[test]
    fn the_widest_of_two_quotas_is_unlimited_whenever_either_one_is() {
        // A saved post uses the Turbo line or the content-piece line, so the guard sits at the
        // wider one.
        assert_eq!(
            Quota::Limited(30).widest(Quota::Limited(100)),
            Quota::Limited(100)
        );
        assert_eq!(
            Quota::Limited(100).widest(Quota::Limited(30)),
            Quota::Limited(100)
        );
        assert_eq!(
            Quota::Limited(250).widest(Quota::Unlimited),
            Quota::Unlimited
        );
        assert_eq!(
            Quota::Unlimited.widest(Quota::Limited(250)),
            Quota::Unlimited
        );
        assert_eq!(Quota::Unlimited.widest(Quota::Unlimited), Quota::Unlimited);
        assert_eq!(
            Quota::Limited(7).widest(Quota::Limited(7)),
            Quota::Limited(7)
        );

        assert_eq!(
            LIMITS
                .content_pieces_per_month
                .widest(LIMITS.turbo_posts_per_month),
            Quota::Limited(10_000)
        );
    }
}
