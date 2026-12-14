//! A team's subscription, and what it is allowed now.
//!
//! The subscription mirrors Stripe (or an admin's grant). [`Allowance::of`] turns it into the
//! limits that apply at one instant: the plan, budget, parallel jobs, seats and period. Billing off
//! (a self-hosted instance without Stripe) has no plans and no limits: [`Allowance::Unlimited`].

use chrono::{DateTime, Utc};

use crate::period::BillingPeriod;
use crate::plan::{Features, Interval, Offer, PlanId};
use crate::usage::Lane;

/// Days a past-due subscription keeps its plan before the team falls back to Free.
pub const PAST_DUE_GRACE_DAYS: i64 = 7;

/// How this deployment bills. Decided once at startup: Stripe configured or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BillingMode {
    /// No plans and no limits: usage is recorded, nothing is reserved against a budget.
    Off,
    /// Looptake Cloud: subscriptions and budgets.
    Plans,
}

/// Where a subscription's state comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A Stripe subscription; its webhooks keep this row current.
    Stripe { subscription_id: String },
    /// Given by an admin, or by the migration from prepaid balances. Ends at the period end.
    Grant,
}

/// A subscription's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Paid and renewing.
    Active,
    /// Paid; ends at the period end and does not renew.
    Canceling,
    /// The last invoice failed. The plan stays for [`PAST_DUE_GRACE_DAYS`] from `since`.
    PastDue { since: DateTime<Utc> },
    /// Ended. The team is on Free.
    Canceled,
}

impl Status {
    /// The wire string, stored in `subscriptions.status`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Canceling => "canceling",
            Self::PastDue { .. } => "past_due",
            Self::Canceled => "canceled",
        }
    }

    /// A status from its stored parts. `None` for an unknown string, or `past_due` without a
    /// date.
    #[must_use]
    pub fn from_parts(status: &str, past_due_since: Option<DateTime<Utc>>) -> Option<Self> {
        match (status, past_due_since) {
            ("active", None) => Some(Self::Active),
            ("canceling", None) => Some(Self::Canceling),
            ("past_due", Some(since)) => Some(Self::PastDue { since }),
            ("canceled", None) => Some(Self::Canceled),
            _ => None,
        }
    }

    /// The date a past-due subscription started to fail, for the stored column.
    #[must_use]
    pub const fn past_due_since(self) -> Option<DateTime<Utc>> {
        match self {
            Self::PastDue { since } => Some(since),
            _ => None,
        }
    }
}

/// One team's subscription, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub plan: PlanId,
    pub interval: Interval,
    pub seats: u32,
    pub status: Status,
    pub source: Source,
    /// When the subscription started: its first usage period starts here.
    pub started_at: DateTime<Utc>,
    /// The paid period Stripe reports (a year on a yearly plan), or the grant's span.
    pub period_start: DateTime<Utc>,
    pub period_end: DateTime<Utc>,
    /// An admin's budget for this team, in micro-USD, instead of the plan's. Required on
    /// Enterprise.
    pub budget_override: Option<i64>,
    /// An admin's parallel-job limit instead of the plan's. Required on Enterprise.
    pub parallel_jobs_override: Option<u32>,
}

impl Subscription {
    /// Whether the subscription's plan applies at `now`.
    ///
    /// A grant and a canceling subscription end at the period end. A past-due one keeps its plan
    /// for [`PAST_DUE_GRACE_DAYS`]. An active Stripe subscription renews through its webhooks, so
    /// a late `customer.subscription.updated` does not drop a paying team to Free.
    #[must_use]
    pub fn applies_at(&self, now: DateTime<Utc>) -> bool {
        match self.status {
            Status::Canceled => false,
            Status::PastDue { since } => now < since + chrono::TimeDelta::days(PAST_DUE_GRACE_DAYS),
            Status::Canceling => now < self.period_end,
            Status::Active => match self.source {
                Source::Stripe { .. } => true,
                Source::Grant => now < self.period_end,
            },
        }
    }

    /// The end of the grace period, when the subscription is past due.
    #[must_use]
    pub fn grace_ends_at(&self) -> Option<DateTime<Utc>> {
        self.status
            .past_due_since()
            .map(|since| since + chrono::TimeDelta::days(PAST_DUE_GRACE_DAYS))
    }

    /// The Stripe subscription id, when Stripe manages it.
    #[must_use]
    pub fn stripe_id(&self) -> Option<&str> {
        match &self.source {
            Source::Stripe { subscription_id } => Some(subscription_id),
            Source::Grant => None,
        }
    }
}

/// The first period's unused budget, added to the second period once (Scale).
///
/// The meter adds `budget - used` of the period that started at `from` when it opens the period
/// that starts at `into`, and at no other boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rollover {
    pub from: DateTime<Utc>,
    pub into: DateTime<Utc>,
    pub budget: i64,
}

/// What a team may use under a plan at one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entitlement {
    pub plan: PlanId,
    /// `None` on Free.
    pub interval: Option<Interval>,
    pub seats: u32,
    /// The period's budget before any rollover, in micro-USD.
    pub budget: i64,
    pub parallel_jobs: u32,
    /// The usage period the meter counts now.
    pub period: BillingPeriod,
    /// The subscription's state, `None` on Free.
    pub status: Option<Status>,
    /// When a past-due plan falls back to Free.
    pub grace_ends_at: Option<DateTime<Utc>>,
    /// Whether Stripe manages it, so the Customer Portal can change it.
    pub managed_by_stripe: bool,
    pub rollover: Option<Rollover>,
}

/// What a team may use now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowance {
    /// Billing off: no plan, no budget, no parallel or seat limit. Usage is counted per calendar
    /// month for the team's own view and its spend caps.
    Unlimited { period: BillingPeriod },
    /// A plan's limits.
    Plan(Entitlement),
}

impl Allowance {
    /// The allowance at `now`, from the deployment's mode and the team's subscription.
    ///
    /// A subscription that does not apply (canceled, ended, past the grace period) is Free, whose
    /// periods count from the team's creation.
    #[must_use]
    pub fn of(
        mode: BillingMode,
        subscription: Option<&Subscription>,
        team_created_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Self {
        if mode == BillingMode::Off {
            return Self::Unlimited {
                period: BillingPeriod::calendar_month(now),
            };
        }
        let Some(subscription) = subscription.filter(|found| found.applies_at(now)) else {
            return Self::free(team_created_at, now);
        };
        let plan = subscription.plan.plan();
        let seats = subscription.seats.max(1);
        let budget = subscription
            .budget_override
            .or_else(|| plan.budget_micros(seats))
            .unwrap_or(0)
            .max(0);
        let parallel_jobs = subscription
            .parallel_jobs_override
            .or_else(|| plan.parallel_jobs_for(seats))
            .unwrap_or(1)
            .max(1);
        // A yearly plan's paid period is a year; its usage resets on each monthly anniversary.
        let period = BillingPeriod::containing(subscription.period_start, now);
        let first = BillingPeriod::containing(subscription.started_at, subscription.started_at);
        let rollover = plan.features.first_month_rollover.then_some(Rollover {
            from: first.start,
            into: first.end,
            budget,
        });
        Self::Plan(Entitlement {
            plan: subscription.plan,
            interval: Some(subscription.interval),
            seats,
            budget,
            parallel_jobs,
            period,
            status: Some(subscription.status),
            grace_ends_at: subscription.grace_ends_at(),
            managed_by_stripe: subscription.stripe_id().is_some(),
            rollover,
        })
    }

    /// The Free plan, its periods counted from the team's creation.
    fn free(team_created_at: DateTime<Utc>, now: DateTime<Utc>) -> Self {
        let plan = PlanId::Free.plan();
        Self::Plan(Entitlement {
            plan: PlanId::Free,
            interval: None,
            seats: 1,
            budget: plan.budget_micros(1).unwrap_or(0),
            parallel_jobs: plan.parallel_jobs_for(1).unwrap_or(1),
            period: BillingPeriod::containing(team_created_at, now),
            status: None,
            grace_ends_at: None,
            managed_by_stripe: false,
            rollover: None,
        })
    }

    /// The plan, `None` with billing off.
    #[must_use]
    pub const fn plan(&self) -> Option<PlanId> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => Some(entitlement.plan),
        }
    }

    /// The usage period the meter counts now.
    #[must_use]
    pub const fn period(&self) -> BillingPeriod {
        match self {
            Self::Unlimited { period } => *period,
            Self::Plan(entitlement) => entitlement.period,
        }
    }

    /// The period's budget before rollover, in micro-USD. `None` with billing off.
    #[must_use]
    pub const fn budget(&self) -> Option<i64> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => Some(entitlement.budget),
        }
    }

    /// Jobs that may run at once. `None` with billing off.
    #[must_use]
    pub const fn parallel_jobs(&self) -> Option<u32> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => Some(entitlement.parallel_jobs),
        }
    }

    /// Seats the team may fill, pending invites counted. `None` with billing off.
    #[must_use]
    pub const fn seats(&self) -> Option<u32> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => Some(entitlement.seats),
        }
    }

    /// The rollover the meter applies when it opens a period, if any.
    #[must_use]
    pub const fn rollover(&self) -> Option<Rollover> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => entitlement.rollover,
        }
    }

    /// What is switched on. With billing off, everything, and no watermark.
    #[must_use]
    pub const fn features(&self) -> Features {
        match self {
            Self::Unlimited { .. } => Features {
                watermark: false,
                api: true,
                own_keys: true,
                priority_queue: false,
                first_month_rollover: false,
            },
            Self::Plan(entitlement) => entitlement.plan.plan().features,
        }
    }

    /// The lane a job runs in.
    ///
    /// `on_own_keys` is whether the job will run on the team's own provider key: the providers
    /// layer decides that. With billing off every job is metered (recorded, never refused by a
    /// budget). Under a plan, own keys come first, then the plan's unlimited offers.
    #[must_use]
    pub fn lane(&self, job: &Job<'_>, on_own_keys: bool) -> Lane {
        match self {
            Self::Unlimited { .. } => Lane::Metered,
            Self::Plan(entitlement) => {
                if on_own_keys && entitlement.plan.plan().features.own_keys {
                    Lane::OwnKeys
                } else if self.unlimited_offer(job).is_some() {
                    Lane::Relaxed
                } else {
                    Lane::Metered
                }
            }
        }
    }

    /// The unlimited offer a job is under the plan, if any.
    #[must_use]
    pub fn unlimited_offer(&self, job: &Job<'_>) -> Option<&'static Offer> {
        match self {
            Self::Unlimited { .. } => None,
            Self::Plan(entitlement) => {
                entitlement
                    .plan
                    .plan()
                    .unlimited_offer(job.model, job.tier, job.seconds, job.count)
            }
        }
    }
}

/// The settings of one job, as far as its lane depends on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job<'a> {
    pub model: &'a str,
    pub tier: &'a str,
    pub seconds: Option<u32>,
    /// Outputs asked for. Unlimited offers cover one.
    pub count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rfc3339: &str) -> DateTime<Utc> {
        rfc3339.parse().expect("instant")
    }

    fn plus(status: Status) -> Subscription {
        Subscription {
            plan: PlanId::Plus,
            interval: Interval::Monthly,
            seats: 1,
            status,
            source: Source::Stripe {
                subscription_id: "sub_1".to_owned(),
            },
            started_at: at("2026-11-04T10:00:00Z"),
            period_start: at("2026-12-04T10:00:00Z"),
            period_end: at("2027-01-04T10:00:00Z"),
            budget_override: None,
            parallel_jobs_override: None,
        }
    }

    const CREATED: &str = "2026-01-20T08:00:00Z";

    fn allowance(subscription: Option<&Subscription>, now: &str) -> Allowance {
        Allowance::of(BillingMode::Plans, subscription, at(CREATED), at(now))
    }

    #[test]
    fn billing_off_is_unlimited_whatever_the_subscription_says() {
        let allowance = Allowance::of(
            BillingMode::Off,
            Some(&plus(Status::Canceled)),
            at(CREATED),
            at("2026-12-13T00:00:00Z"),
        );
        assert_eq!(allowance.plan(), None);
        assert_eq!(allowance.budget(), None);
        assert_eq!(allowance.parallel_jobs(), None);
        assert_eq!(allowance.seats(), None);
        assert_eq!(allowance.period().start, at("2026-12-01T00:00:00Z"));
        assert!(!allowance.features().watermark);
        let job = Job {
            model: "black-forest-labs/flux-3-image-klein",
            tier: "1K",
            seconds: None,
            count: 1,
        };
        assert_eq!(
            allowance.lane(&job, true),
            Lane::Metered,
            "recorded, never refused"
        );
    }

    #[test]
    fn no_subscription_is_free_counted_from_the_teams_creation() {
        let allowance = allowance(None, "2026-12-25T00:00:00Z");
        assert_eq!(allowance.plan(), Some(PlanId::Free));
        assert_eq!(allowance.budget(), Some(750_000));
        assert_eq!(allowance.parallel_jobs(), Some(1));
        assert_eq!(allowance.seats(), Some(1));
        assert_eq!(allowance.period().start, at("2026-12-20T08:00:00Z"));
        assert!(allowance.features().watermark);
        assert!(!allowance.features().api);
    }

    #[test]
    fn an_active_plan_applies_with_its_budget_and_period() {
        let sub = plus(Status::Active);
        let allowance = allowance(Some(&sub), "2026-12-13T00:00:00Z");
        assert_eq!(allowance.plan(), Some(PlanId::Plus));
        assert_eq!(allowance.budget(), Some(22_000_000));
        assert_eq!(allowance.parallel_jobs(), Some(4));
        assert_eq!(allowance.period().start, at("2026-12-04T10:00:00Z"));
        assert_eq!(allowance.period().end, at("2027-01-04T10:00:00Z"));
        // A late renewal webhook does not drop a paying team to Free.
        assert_eq!(
            Allowance::of(
                BillingMode::Plans,
                Some(&sub),
                at(CREATED),
                at("2027-01-05T00:00:00Z")
            )
            .plan(),
            Some(PlanId::Plus)
        );
    }

    #[test]
    fn a_yearly_plan_resets_monthly_on_the_anniversary() {
        let sub = Subscription {
            interval: Interval::Yearly,
            started_at: at("2026-03-31T09:00:00Z"),
            period_start: at("2026-03-31T09:00:00Z"),
            period_end: at("2027-03-31T09:00:00Z"),
            ..plus(Status::Active)
        };
        let period = allowance(Some(&sub), "2026-12-13T00:00:00Z").period();
        assert_eq!(period.start, at("2026-11-30T09:00:00Z"));
        assert_eq!(period.end, at("2026-12-31T09:00:00Z"));
    }

    #[test]
    fn past_due_keeps_the_plan_for_seven_days_then_falls_back_to_free() {
        let sub = plus(Status::PastDue {
            since: at("2026-12-04T10:00:00Z"),
        });
        assert_eq!(
            allowance(Some(&sub), "2026-12-11T09:59:59Z").plan(),
            Some(PlanId::Plus)
        );
        assert_eq!(
            allowance(Some(&sub), "2026-12-11T10:00:00Z").plan(),
            Some(PlanId::Free)
        );
        assert_eq!(sub.grace_ends_at(), Some(at("2026-12-11T10:00:00Z")));
    }

    #[test]
    fn canceling_runs_to_the_period_end_and_canceled_is_free() {
        let canceling = plus(Status::Canceling);
        assert_eq!(
            allowance(Some(&canceling), "2027-01-04T09:59:59Z").plan(),
            Some(PlanId::Plus)
        );
        assert_eq!(
            allowance(Some(&canceling), "2027-01-04T10:00:00Z").plan(),
            Some(PlanId::Free)
        );
        assert_eq!(
            allowance(Some(&plus(Status::Canceled)), "2026-12-13T00:00:00Z").plan(),
            Some(PlanId::Free)
        );
    }

    #[test]
    fn a_grant_ends_at_its_period_end() {
        let grant = Subscription {
            plan: PlanId::Starter,
            source: Source::Grant,
            period_end: at("2027-01-12T00:00:00Z"),
            ..plus(Status::Active)
        };
        assert_eq!(
            allowance(Some(&grant), "2027-01-11T23:59:59Z").plan(),
            Some(PlanId::Starter)
        );
        assert_eq!(
            allowance(Some(&grant), "2027-01-12T00:00:00Z").plan(),
            Some(PlanId::Free)
        );
    }

    #[test]
    fn an_admin_override_replaces_budget_and_jobs() {
        let enterprise = Subscription {
            plan: PlanId::Enterprise,
            seats: 30,
            budget_override: Some(2_000_000_000),
            parallel_jobs_override: Some(120),
            source: Source::Grant,
            period_end: at("2030-01-01T00:00:00Z"),
            ..plus(Status::Active)
        };
        let allowance = allowance(Some(&enterprise), "2026-12-13T00:00:00Z");
        assert_eq!(allowance.budget(), Some(2_000_000_000));
        assert_eq!(allowance.parallel_jobs(), Some(120));
        assert_eq!(allowance.seats(), Some(30));
    }

    #[test]
    fn business_plans_pool_by_seats() {
        let team = Subscription {
            plan: PlanId::Team,
            seats: 4,
            ..plus(Status::Active)
        };
        let allowance = allowance(Some(&team), "2026-12-13T00:00:00Z");
        assert_eq!(allowance.budget(), Some(100_000_000));
        assert_eq!(allowance.parallel_jobs(), Some(12));
    }

    #[test]
    fn scale_rolls_the_first_period_into_the_second_once() {
        let scale = Subscription {
            plan: PlanId::Scale,
            seats: 5,
            started_at: at("2026-11-04T10:00:00Z"),
            ..plus(Status::Active)
        };
        let rollover = allowance(Some(&scale), "2026-12-13T00:00:00Z")
            .rollover()
            .expect("scale rolls over");
        assert_eq!(rollover.from, at("2026-11-04T10:00:00Z"));
        assert_eq!(rollover.into, at("2026-12-04T10:00:00Z"));
        assert_eq!(rollover.budget, 300_000_000);
        assert_eq!(
            allowance(Some(&plus(Status::Active)), "2026-12-13T00:00:00Z").rollover(),
            None
        );
    }

    #[test]
    fn own_keys_come_first_then_unlimited_offers() {
        let allowance = allowance(Some(&plus(Status::Active)), "2026-12-13T00:00:00Z");
        let flash = Job {
            model: "bytedance-seed/seedream-5-0-flash",
            tier: "1K",
            seconds: None,
            count: 1,
        };
        assert_eq!(allowance.lane(&flash, false), Lane::Relaxed);
        assert_eq!(allowance.lane(&flash, true), Lane::OwnKeys);
        let batch = Job { count: 4, ..flash };
        assert_eq!(allowance.lane(&batch, false), Lane::Metered);
        let free = self::allowance(None, "2026-12-13T00:00:00Z");
        assert_eq!(
            free.lane(&flash, true),
            Lane::Metered,
            "Free has no own keys and no unlimited models"
        );
    }

    #[test]
    fn statuses_round_trip_through_their_stored_parts() {
        let since = at("2026-12-04T10:00:00Z");
        for status in [
            Status::Active,
            Status::Canceling,
            Status::PastDue { since },
            Status::Canceled,
        ] {
            assert_eq!(
                Status::from_parts(status.as_str(), status.past_due_since()),
                Some(status)
            );
        }
        assert_eq!(Status::from_parts("past_due", None), None);
        assert_eq!(Status::from_parts("active", Some(since)), None);
        assert_eq!(Status::from_parts("trialing", None), None);
    }
}
