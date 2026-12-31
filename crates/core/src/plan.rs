//! Looptake Cloud plans: prices, monthly credits, parallel jobs and seats, in the one place that
//! holds them.
//!
//! The pricing page, the docs, Checkout and every limit check read these values, so they cannot
//! disagree. A plan gives credits each period, and every job takes credits from the one credit
//! table ([`price_credits`](crate::usage::price_credits)). Money is `i64` cents.
//! There are no top-ups or credit packs. With billing off there are no plans (see
//! [`crate::subscription::Allowance`]).

/// One plan.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum PlanId {
    Free,
    Starter,
    Plus,
    Ultra,
    Team,
    Scale,
    Enterprise,
}

impl PlanId {
    /// Every plan, cheapest first.
    pub const ALL: [Self; 7] = [
        Self::Free,
        Self::Starter,
        Self::Plus,
        Self::Ultra,
        Self::Team,
        Self::Scale,
        Self::Enterprise,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Starter => "starter",
            Self::Plus => "plus",
            Self::Ultra => "ultra",
            Self::Team => "team",
            Self::Scale => "scale",
            Self::Enterprise => "enterprise",
        }
    }

    /// The plan's terms.
    #[must_use]
    pub const fn plan(self) -> &'static Plan {
        match self {
            Self::Free => &PLANS[0],
            Self::Starter => &PLANS[1],
            Self::Plus => &PLANS[2],
            Self::Ultra => &PLANS[3],
            Self::Team => &PLANS[4],
            Self::Scale => &PLANS[5],
            Self::Enterprise => &PLANS[6],
        }
    }
}

impl std::fmt::Display for PlanId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a plan.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a plan")]
pub struct UnknownPlan(pub String);

impl std::str::FromStr for PlanId {
    type Err = UnknownPlan;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|plan| plan.as_str() == s)
            .ok_or_else(|| UnknownPlan(s.chars().take(64).collect()))
    }
}

/// How often a subscription is billed.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Interval {
    Monthly,
    Yearly,
}

impl Interval {
    /// Both intervals.
    pub const ALL: [Self; 2] = [Self::Monthly, Self::Yearly];

    /// The wire string, also the last part of a Stripe lookup key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }

    /// Stripe's `recurring.interval`.
    #[must_use]
    pub const fn stripe_interval(self) -> &'static str {
        match self {
            Self::Monthly => "month",
            Self::Yearly => "year",
        }
    }

    /// Months one invoice covers.
    #[must_use]
    pub const fn months(self) -> i64 {
        match self {
            Self::Monthly => 1,
            Self::Yearly => 12,
        }
    }
}

impl std::str::FromStr for Interval {
    type Err = UnknownPlan;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|interval| interval.as_str() == s)
            .ok_or_else(|| UnknownPlan(s.chars().take(64).collect()))
    }
}

/// What a plan costs and how many seats it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Pricing {
    /// No charge, one seat.
    Free,
    /// One price for one seat.
    Flat {
        /// Billed monthly, in cents.
        monthly_cents: i64,
        /// Per month when billed yearly, in cents. The invoice is twelve of these.
        yearly_cents: i64,
    },
    /// A price per seat. Credits and parallel jobs multiply by seats into one team pool.
    PerSeat {
        monthly_cents: i64,
        yearly_cents: i64,
        min_seats: u32,
        max_seats: u32,
    },
    /// Agreed with sales. An admin sets the credits and parallel jobs by hand.
    Custom,
}

/// What a plan switches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches, each read by one check"
)]
pub struct Features {
    /// Exports carry the Looptake watermark.
    pub watermark: bool,
    /// API keys, MCP and the CLI.
    pub api: bool,
    /// The team's own provider keys. Jobs on them use no credits.
    pub own_keys: bool,
    /// Lab jobs go ahead of other teams' jobs in the queue.
    pub priority_queue: bool,
    /// The first period's unused credits are added to the second period, once.
    pub first_month_rollover: bool,
}

const FREE_FEATURES: Features = Features {
    watermark: true,
    api: true,
    own_keys: false,
    priority_queue: false,
    first_month_rollover: false,
};

const PAID_FEATURES: Features = Features {
    watermark: false,
    api: true,
    own_keys: true,
    priority_queue: false,
    first_month_rollover: false,
};

/// One plan's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: PlanId,
    pub name: &'static str,
    pub pricing: Pricing,
    /// Credits per period, per seat on a per-seat plan. `None` on a custom plan, whose credits
    /// an admin sets.
    pub credits: Option<i64>,
    /// Jobs that may run at once, per seat on a per-seat plan. `None` on a custom plan.
    pub parallel_jobs: Option<u32>,
    /// The most parallel jobs a per-seat plan reaches, however many seats.
    pub max_parallel_jobs: Option<u32>,
    pub features: Features,
    /// The plan the pricing page marks "Most popular".
    pub popular: bool,
}

/// Every plan, in [`PlanId::ALL`] order. [`PlanId::plan`] indexes into it.
pub const PLANS: [Plan; 7] = [
    Plan {
        id: PlanId::Free,
        name: "Free",
        pricing: Pricing::Free,
        credits: Some(50),
        parallel_jobs: Some(1),
        max_parallel_jobs: None,
        features: FREE_FEATURES,
        popular: false,
    },
    Plan {
        id: PlanId::Starter,
        name: "Starter",
        pricing: Pricing::Flat {
            monthly_cents: 900,
            yearly_cents: 800,
        },
        credits: Some(620),
        parallel_jobs: Some(2),
        max_parallel_jobs: None,
        features: PAID_FEATURES,
        popular: false,
    },
    Plan {
        id: PlanId::Plus,
        name: "Plus",
        pricing: Pricing::Flat {
            monthly_cents: 2_900,
            yearly_cents: 2_300,
        },
        credits: Some(1_800),
        parallel_jobs: Some(4),
        max_parallel_jobs: None,
        features: PAID_FEATURES,
        popular: true,
    },
    Plan {
        id: PlanId::Ultra,
        name: "Ultra",
        pricing: Pricing::Flat {
            monthly_cents: 5_900,
            yearly_cents: 4_700,
        },
        credits: Some(3_700),
        parallel_jobs: Some(8),
        max_parallel_jobs: None,
        features: PAID_FEATURES,
        popular: false,
    },
    Plan {
        id: PlanId::Team,
        name: "Team",
        pricing: Pricing::PerSeat {
            monthly_cents: 3_900,
            yearly_cents: 3_100,
            min_seats: 2,
            max_seats: 20,
        },
        credits: Some(2_400),
        parallel_jobs: Some(3),
        max_parallel_jobs: Some(32),
        features: PAID_FEATURES,
        popular: false,
    },
    Plan {
        id: PlanId::Scale,
        name: "Scale",
        pricing: Pricing::PerSeat {
            monthly_cents: 9_900,
            yearly_cents: 7_900,
            min_seats: 5,
            max_seats: 50,
        },
        credits: Some(6_200),
        parallel_jobs: Some(4),
        max_parallel_jobs: Some(64),
        features: Features {
            priority_queue: true,
            first_month_rollover: true,
            ..PAID_FEATURES
        },
        popular: false,
    },
    Plan {
        id: PlanId::Enterprise,
        name: "Enterprise",
        pricing: Pricing::Custom,
        credits: None,
        parallel_jobs: None,
        max_parallel_jobs: None,
        features: Features {
            priority_queue: true,
            ..PAID_FEATURES
        },
        popular: false,
    },
];

/// The prefix of every Looptake price's Stripe `lookup_key`.
pub const LOOKUP_KEY_PREFIX: &str = "looptake_";

impl Plan {
    /// Whether Checkout sells this plan. Free needs no purchase and Enterprise goes through sales.
    #[must_use]
    pub const fn is_sold(&self) -> bool {
        matches!(self.pricing, Pricing::Flat { .. } | Pricing::PerSeat { .. })
    }

    /// Whether credits and parallel jobs multiply by seats.
    #[must_use]
    pub const fn is_per_seat(&self) -> bool {
        matches!(self.pricing, Pricing::PerSeat { .. })
    }

    /// The seats a subscription of this plan may have: `(min, max)`, `None` for no ceiling.
    #[must_use]
    pub const fn seat_range(&self) -> (u32, Option<u32>) {
        match self.pricing {
            Pricing::Free | Pricing::Flat { .. } => (1, Some(1)),
            Pricing::PerSeat {
                min_seats,
                max_seats,
                ..
            } => (min_seats, Some(max_seats)),
            Pricing::Custom => (1, None),
        }
    }

    /// Whether `seats` is a seat count this plan sells.
    #[must_use]
    pub const fn allows_seats(&self, seats: u32) -> bool {
        let (min, max) = self.seat_range();
        seats >= min
            && match max {
                Some(max) => seats <= max,
                None => true,
            }
    }

    /// The price per seat for one billing period of `interval`, in cents: one month, or twelve
    /// months billed yearly. `None` for a free or custom plan.
    #[must_use]
    pub const fn invoice_cents(&self, interval: Interval) -> Option<i64> {
        let per_month = match (self.pricing, interval) {
            (
                Pricing::Flat { monthly_cents, .. } | Pricing::PerSeat { monthly_cents, .. },
                Interval::Monthly,
            ) => monthly_cents,
            (
                Pricing::Flat { yearly_cents, .. } | Pricing::PerSeat { yearly_cents, .. },
                Interval::Yearly,
            ) => yearly_cents,
            (Pricing::Free | Pricing::Custom, _) => return None,
        };
        Some(per_month * interval.months())
    }

    /// The Stripe `lookup_key` of this plan's price at `interval`: `looptake_plus_yearly`.
    #[must_use]
    pub fn lookup_key(&self, interval: Interval) -> String {
        format!(
            "{LOOKUP_KEY_PREFIX}{}_{}",
            self.id.as_str(),
            interval.as_str()
        )
    }

    /// The credits for `seats` seats. `None` on a custom plan.
    #[must_use]
    pub fn credits_for(&self, seats: u32) -> Option<i64> {
        Some(
            self.credits?
                .saturating_mul(i64::from(self.seat_multiplier(seats))),
        )
    }

    /// The provider cost the credits for `seats` seats stand for, in micro-USD. `None` on a
    /// custom plan.
    #[must_use]
    pub fn budget_micros(&self, seats: u32) -> Option<i64> {
        Some(
            self.credits_for(seats)?
                .saturating_mul(crate::usage::MICROS_PER_CREDIT),
        )
    }

    /// Jobs that may run at once with `seats` seats. `None` on a custom plan.
    #[must_use]
    pub fn parallel_jobs_for(&self, seats: u32) -> Option<u32> {
        let jobs = self
            .parallel_jobs?
            .saturating_mul(self.seat_multiplier(seats));
        Some(self.max_parallel_jobs.map_or(jobs, |max| jobs.min(max)))
    }

    /// The seats a per-seat figure multiplies by: the seat count on a per-seat plan, one
    /// otherwise. Never zero.
    const fn seat_multiplier(&self, seats: u32) -> u32 {
        if self.is_per_seat() {
            if seats == 0 { 1 } else { seats }
        } else {
            1
        }
    }
}

/// A job the pricing page counts a plan's credits in ("about N 10-second videos") and compares
/// with the main competitor's price for the same output. The model stays internal: public pages
/// name the output, never the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceJob {
    /// Plain words, no model name: "10 s video, 720p, with sound".
    pub label: &'static str,
    pub model: &'static str,
    pub tier: &'static str,
    /// `None` for an image.
    pub seconds: Option<u32>,
    /// Whether the clip has sound. `false` for an image.
    pub audio: bool,
}

/// The default model for a 720p clip with sound: the Lab picks it first.
pub const DEFAULT_CLIP_MODEL: &str = "bytedance/seedance-1-5-pro";
/// The default model for an image: the Lab picks it first.
pub const DEFAULT_PICTURE_MODEL: &str = "bytedance-seed/seedream-5-0-flash";

/// The jobs every plan's credits are shown in, on the Lab's default models.
pub const REFERENCE_JOBS: [ReferenceJob; 3] = [
    ReferenceJob {
        label: "10 s video, 720p, with sound",
        model: DEFAULT_CLIP_MODEL,
        tier: "720p",
        seconds: Some(10),
        audio: true,
    },
    ReferenceJob {
        label: "5 s video, 720p, with sound",
        model: DEFAULT_CLIP_MODEL,
        tier: "720p",
        seconds: Some(5),
        audio: true,
    },
    ReferenceJob {
        label: "Image, 1K",
        model: DEFAULT_PICTURE_MODEL,
        tier: "1K",
        seconds: None,
        audio: false,
    },
];

impl ReferenceJob {
    /// Its provider price, in micro-USD. `i64::MAX` when the model left the catalog, so it counts
    /// as none; a test keeps every reference job in the catalog.
    #[must_use]
    pub fn cost_micros(&self) -> i64 {
        crate::catalog::Catalog::get()
            .model(self.model)
            .map_or(i64::MAX, |model| {
                crate::catalog::quote_micros(
                    model,
                    &crate::catalog::QuoteInput {
                        tier: Some(self.tier.to_owned()),
                        seconds: self.seconds,
                        audio: Some(self.audio),
                        ..crate::catalog::QuoteInput::default()
                    },
                )
            })
    }

    /// What one of these takes, in credits.
    #[must_use]
    pub fn credits(&self) -> i64 {
        crate::usage::price_credits(self.cost_micros())
    }

    /// About how many fit in `budget` metered micro-USD, rounded down.
    #[must_use]
    pub fn how_many(&self, budget: i64) -> i64 {
        let charge = crate::usage::charge_micros(self.cost_micros());
        if charge <= 0 {
            0
        } else {
            budget.max(0) / charge
        }
    }
}

/// The plan and interval a Stripe price's `lookup_key` names, if it is one of ours.
#[must_use]
pub fn parse_lookup_key(key: &str) -> Option<(PlanId, Interval)> {
    let rest = key.strip_prefix(LOOKUP_KEY_PREFIX)?;
    let (plan, interval) = rest.rsplit_once('_')?;
    let plan: PlanId = plan.parse().ok()?;
    let interval: Interval = interval.parse().ok()?;
    plan.plan().is_sold().then_some((plan, interval))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plans_are_the_ones_in_the_pricing_decision() {
        let table: Vec<_> = PLANS
            .iter()
            .map(|plan| {
                (
                    plan.id.as_str(),
                    plan.invoice_cents(Interval::Monthly),
                    plan.invoice_cents(Interval::Yearly).map(|cents| cents / 12),
                    plan.credits,
                    plan.parallel_jobs,
                    plan.seat_range(),
                )
            })
            .collect();
        assert_eq!(
            table,
            [
                ("free", None, None, Some(50), Some(1), (1, Some(1))),
                (
                    "starter",
                    Some(900),
                    Some(800),
                    Some(620),
                    Some(2),
                    (1, Some(1))
                ),
                (
                    "plus",
                    Some(2_900),
                    Some(2_300),
                    Some(1_800),
                    Some(4),
                    (1, Some(1))
                ),
                (
                    "ultra",
                    Some(5_900),
                    Some(4_700),
                    Some(3_700),
                    Some(8),
                    (1, Some(1))
                ),
                (
                    "team",
                    Some(3_900),
                    Some(3_100),
                    Some(2_400),
                    Some(3),
                    (2, Some(20))
                ),
                (
                    "scale",
                    Some(9_900),
                    Some(7_900),
                    Some(6_200),
                    Some(4),
                    (5, Some(50))
                ),
                ("enterprise", None, None, None, None, (1, None)),
            ]
        );
        for (index, plan) in PLANS.iter().enumerate() {
            assert_eq!(PlanId::ALL[index], plan.id);
            assert_eq!(plan.id.plan(), plan);
        }
        assert_eq!(
            PLANS.iter().filter(|plan| plan.popular).count(),
            1,
            "exactly one plan is marked most popular"
        );
        assert!(PlanId::Plus.plan().popular);
    }

    #[test]
    fn yearly_saves_up_to_twenty_percent() {
        for plan in PLANS.iter().filter(|plan| plan.is_sold()) {
            let monthly = plan.invoice_cents(Interval::Monthly).expect("sold") * 12;
            let yearly = plan.invoice_cents(Interval::Yearly).expect("sold");
            assert!(yearly < monthly, "{}", plan.name);
            // Plus's $23 against $29 is 20.7%: "up to 20%" rounds, so allow a point.
            assert!(
                yearly * 100 >= monthly * 79,
                "{} saves more than 21%",
                plan.name
            );
        }
    }

    #[test]
    fn per_seat_plans_pool_credits_and_jobs_up_to_the_cap() {
        let team = PlanId::Team.plan();
        assert_eq!(team.credits_for(2), Some(4_800));
        assert_eq!(PlanId::Plus.plan().credits_for(9), Some(1_800));
        assert_eq!(team.budget_micros(2), Some(48_000_000));
        assert_eq!(team.budget_micros(20), Some(480_000_000));
        assert_eq!(team.parallel_jobs_for(2), Some(6));
        assert_eq!(team.parallel_jobs_for(20), Some(32), "capped at 32");
        let scale = PlanId::Scale.plan();
        assert_eq!(scale.parallel_jobs_for(50), Some(64), "capped at 64");
        assert_eq!(scale.budget_micros(5), Some(310_000_000));
        // Seats never multiply a personal plan.
        assert_eq!(PlanId::Plus.plan().budget_micros(9), Some(18_000_000));
        assert_eq!(PlanId::Plus.plan().parallel_jobs_for(9), Some(4));
        assert_eq!(PlanId::Free.plan().budget_micros(1), Some(500_000));
        assert_eq!(PlanId::Enterprise.plan().budget_micros(10), None);
        assert!(team.allows_seats(2) && team.allows_seats(20));
        assert!(!team.allows_seats(1) && !team.allows_seats(21));
        assert!(PlanId::Enterprise.plan().allows_seats(500));
        assert!(!PlanId::Plus.plan().allows_seats(2));
    }

    #[test]
    fn lookup_keys_name_a_sold_plan_and_an_interval() {
        assert_eq!(
            PlanId::Plus.plan().lookup_key(Interval::Yearly),
            "looptake_plus_yearly"
        );
        for plan in PLANS.iter().filter(|plan| plan.is_sold()) {
            for interval in Interval::ALL {
                assert_eq!(
                    parse_lookup_key(&plan.lookup_key(interval)),
                    Some((plan.id, interval))
                );
            }
        }
        assert_eq!(parse_lookup_key("looptake_free_monthly"), None);
        assert_eq!(parse_lookup_key("looptake_enterprise_yearly"), None);
        assert_eq!(parse_lookup_key("looptake_plus_weekly"), None);
        assert_eq!(parse_lookup_key("other_plus_monthly"), None);
        assert_eq!(parse_lookup_key("looptake_plus"), None);
    }

    #[test]
    fn only_free_has_a_watermark_and_every_plan_has_the_api() {
        for plan in &PLANS {
            let free = plan.id == PlanId::Free;
            assert_eq!(plan.features.watermark, free);
            assert!(plan.features.api);
            assert_eq!(plan.features.own_keys, !free);
        }
        assert!(PlanId::Scale.plan().features.first_month_rollover);
        assert!(PlanId::Scale.plan().features.priority_queue);
    }

    #[test]
    fn reference_jobs_are_catalog_models_and_count_a_budget() {
        for job in REFERENCE_JOBS {
            let model = crate::catalog::Catalog::get()
                .model(job.model)
                .unwrap_or_else(|| panic!("{} is in the catalog", job.model));
            assert!(model.has_tier(job.tier), "{}", job.label);
            assert!(job.cost_micros() > 0 && job.cost_micros() < i64::MAX);
        }
        // 720p with sound is $0.05184 a second: $0.5184 a clip, $0.5469 real, 55 credits.
        assert_eq!(REFERENCE_JOBS[0].cost_micros(), 518_400);
        assert_eq!(REFERENCE_JOBS[0].credits(), 55);
        assert_eq!(REFERENCE_JOBS[1].credits(), 28);
        assert_eq!(REFERENCE_JOBS[2].credits(), 2);
        let plus = PlanId::Plus.plan().budget_micros(1).expect("a budget");
        assert_eq!(REFERENCE_JOBS[0].how_many(plus), 32);
        assert_eq!(REFERENCE_JOBS[0].how_many(0), 0);
    }

    #[test]
    fn plan_ids_round_trip() {
        for plan in PlanId::ALL {
            assert_eq!(plan.as_str().parse::<PlanId>(), Ok(plan));
            assert_eq!(
                serde_json::to_string(&plan).expect("serialise"),
                format!("\"{plan}\"")
            );
        }
        assert!("credits".parse::<PlanId>().is_err());
    }
}
