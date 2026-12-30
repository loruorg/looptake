//! A team's subscription, and what it is allowed now.
//!
//! The subscription mirrors Stripe, or is paid for a fixed time ([`Purchase`]), or is an admin's
//! grant. [`Allowance::of`] turns it into the limits that apply at one instant: the plan, budget, parallel jobs, seats and period. Billing off
//! (a self-hosted instance without Stripe) has no plans and no limits: [`Allowance::Unlimited`].

use chrono::{DateTime, SubsecRound as _, TimeDelta, Utc};

use crate::period::BillingPeriod;
use crate::plan::{Features, Interval, PlanId};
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
    /// Paid for with single payments. It does not renew: it ends at the period end, and each
    /// payment moves that end.
    Prepaid,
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
    /// The paid period Stripe reports (a year on a yearly plan), the time paid for in advance, or
    /// the grant's span.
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
    /// A grant, a prepaid plan and a canceling subscription end at the period end. A past-due one keeps its plan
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
                Source::Prepaid | Source::Grant => now < self.period_end,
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
            Source::Prepaid | Source::Grant => None,
        }
    }

    /// Whether Stripe bills it now, so no other payment may replace it.
    #[must_use]
    pub fn is_billed_by_stripe(&self) -> bool {
        self.stripe_id().is_some() && self.status != Status::Canceled
    }

    /// When a prepaid plan that applies at `now` ends. `None` for any other subscription.
    #[must_use]
    pub fn prepaid_until(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        (self.source == Source::Prepaid && self.applies_at(now)).then_some(self.period_end)
    }
}

/// A plan for a fixed time, bought with one payment that cannot renew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purchase {
    pub plan: PlanId,
    /// One month at the monthly price, or twelve at the yearly price.
    pub interval: Interval,
    pub seats: u32,
}

impl Purchase {
    /// What it costs, in cents. `None` for a plan or a number of seats that is not sold.
    #[must_use]
    pub fn cents(self) -> Option<i64> {
        let plan = self.plan.plan();
        if !plan.allows_seats(self.seats) {
            return None;
        }
        plan.invoice_cents(self.interval)?
            .checked_mul(i64::from(self.seats))
    }

    /// The team's subscription once this is paid.
    ///
    /// More time of the same plan and seats is added at the end. Any other plan starts now, and
    /// the prepaid time that is left becomes time on it, at the prices of the two plans. `unused`
    /// is what is left of this period's budget and that budget, in micro-USD: credits that are used
    /// are worth nothing on the new plan.
    #[must_use]
    pub fn applied_to(
        self,
        held: Option<&Subscription>,
        unused: (i64, i64),
        now: DateTime<Utc>,
    ) -> Subscription {
        let now = now.trunc_subsecs(0);
        let months = chrono::Months::new(u32::try_from(self.interval.months()).unwrap_or(1));
        let after = |from: DateTime<Utc>| from.checked_add_months(months).unwrap_or(from);
        let held = held.filter(|held| held.prepaid_until(now).is_some());
        match held {
            Some(held) if held.plan == self.plan && held.seats == self.seats => Subscription {
                // The lower price of the two, so a later change never returns more than was paid.
                interval: if self.interval == Interval::Yearly {
                    Interval::Yearly
                } else {
                    held.interval
                },
                period_end: after(held.period_end),
                ..held.clone()
            },
            _ => Subscription {
                plan: self.plan,
                interval: self.interval,
                seats: self.seats,
                status: Status::Active,
                source: Source::Prepaid,
                started_at: now,
                period_start: now,
                period_end: after(now)
                    + held.map_or(TimeDelta::zero(), |held| self.carried(held, unused, now)),
                budget_override: None,
                parallel_jobs_override: None,
            },
        }
    }

    /// The team's subscription after this purchase is refunded: its time is taken off the end, and
    /// a plan with no time left is over. Only a prepaid plan changes.
    #[must_use]
    pub fn taken_from(self, held: &Subscription, now: DateTime<Utc>) -> Subscription {
        if held.source != Source::Prepaid {
            return held.clone();
        }
        let months = chrono::Months::new(u32::try_from(self.interval.months()).unwrap_or(1));
        let end = if held.plan == self.plan && held.seats == self.seats {
            held.period_end.checked_sub_months(months)
        } else {
            // The plan changed after this purchase, so its time moved there at the two prices.
            let bought = now.checked_add_months(months).map(|end| end - now);
            bought.map(|time| {
                held.period_end
                    - TimeDelta::seconds(ratio(
                        time.num_seconds(),
                        month_cents(self.plan, self.interval, self.seats),
                        month_cents(held.plan, held.interval, held.seats),
                    ))
            })
        };
        match end {
            Some(end) if end > now && end > held.period_start => Subscription {
                period_end: end,
                ..held.clone()
            },
            _ => Subscription {
                status: Status::Canceled,
                ..held.clone()
            },
        }
    }

    /// The time `held` is worth on this plan.
    fn carried(self, held: &Subscription, unused: (i64, i64), now: DateTime<Utc>) -> TimeDelta {
        let period = BillingPeriod::containing(held.period_start, now);
        let period_end = period.end.min(held.period_end);
        let (left, budget) = unused;
        let this_period = ratio((period_end - period.start).num_seconds(), left, budget)
            .min((period_end - now).num_seconds());
        let later = (held.period_end - period_end).num_seconds();
        TimeDelta::seconds(ratio(
            this_period + later,
            month_cents(held.plan, held.interval, held.seats),
            month_cents(self.plan, self.interval, self.seats),
        ))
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
    /// When a plan paid for in advance ends. `None` on every other plan.
    pub prepaid_until: Option<DateTime<Utc>>,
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
        let month = BillingPeriod::containing(subscription.period_start, now);
        let prepaid_until = subscription.prepaid_until(now);
        // Time carried from another plan can end inside a month. That month has its share of the
        // credits.
        let (period, budget) = match prepaid_until {
            Some(until) if until < month.end => (
                BillingPeriod {
                    start: month.start,
                    end: until,
                },
                ratio(
                    budget,
                    (until - month.start).num_seconds(),
                    (month.end - month.start).num_seconds(),
                ),
            ),
            _ => (month, budget),
        };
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
            prepaid_until,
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
            prepaid_until: None,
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
    /// budget). Under a plan that allows own keys, a job on them is recorded and not counted.
    #[must_use]
    pub fn lane(&self, on_own_keys: bool) -> Lane {
        match self {
            Self::Plan(entitlement) if on_own_keys && entitlement.plan.plan().features.own_keys => {
                Lane::OwnKeys
            }
            Self::Unlimited { .. } | Self::Plan(_) => Lane::Metered,
        }
    }
}

/// What a month of a plan costs, in cents, for all its seats.
fn month_cents(plan: PlanId, interval: Interval, seats: u32) -> i64 {
    plan.plan()
        .invoice_cents(interval)
        .map_or(0, |cents| cents / interval.months() * i64::from(seats))
}

/// `amount * part / whole`, rounded down. Zero when there is nothing to take a part of.
fn ratio(amount: i64, part: i64, whole: i64) -> i64 {
    if whole <= 0 {
        return 0;
    }
    i64::try_from(i128::from(amount) * i128::from(part) / i128::from(whole)).unwrap_or(0)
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
        assert_eq!(
            allowance.lane(true),
            Lane::Metered,
            "recorded, never refused"
        );
    }

    #[test]
    fn no_subscription_is_free_counted_from_the_teams_creation() {
        let allowance = allowance(None, "2026-12-25T00:00:00Z");
        assert_eq!(allowance.plan(), Some(PlanId::Free));
        assert_eq!(allowance.budget(), Some(500_000));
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
        assert_eq!(allowance.budget(), Some(18_000_000));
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
        assert_eq!(allowance.budget(), Some(96_000_000));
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
        assert_eq!(rollover.budget, 310_000_000);
        assert_eq!(
            allowance(Some(&plus(Status::Active)), "2026-12-13T00:00:00Z").rollover(),
            None
        );
    }

    fn buy(plan: PlanId, interval: Interval, seats: u32) -> Purchase {
        Purchase {
            plan,
            interval,
            seats,
        }
    }

    /// All of a month's credits left.
    const UNUSED: (i64, i64) = (1, 1);

    #[test]
    fn a_purchase_costs_its_months_and_seats_and_only_what_is_sold() {
        assert_eq!(buy(PlanId::Plus, Interval::Monthly, 1).cents(), Some(2_900));
        assert_eq!(buy(PlanId::Plus, Interval::Yearly, 1).cents(), Some(27_600));
        assert_eq!(
            buy(PlanId::Team, Interval::Yearly, 3).cents(),
            Some(111_600)
        );
        assert_eq!(buy(PlanId::Team, Interval::Monthly, 1).cents(), None);
        assert_eq!(buy(PlanId::Plus, Interval::Monthly, 2).cents(), None);
        assert_eq!(buy(PlanId::Free, Interval::Monthly, 1).cents(), None);
        assert_eq!(buy(PlanId::Enterprise, Interval::Yearly, 9).cents(), None);
    }

    #[test]
    fn a_purchase_gives_the_plan_until_its_end_and_does_not_renew() {
        let now = at("2026-12-13T09:30:00.123456789Z");
        let sub = buy(PlanId::Plus, Interval::Yearly, 1).applied_to(None, UNUSED, now);
        assert_eq!(sub.source, Source::Prepaid);
        assert_eq!(
            sub.period_start,
            at("2026-12-13T09:30:00Z"),
            "whole seconds"
        );
        assert_eq!(sub.period_end, at("2027-12-13T09:30:00Z"));

        let running = allowance(Some(&sub), "2027-02-01T00:00:00Z");
        assert_eq!(running.plan(), Some(PlanId::Plus));
        assert_eq!(
            running.budget(),
            Some(18_000_000),
            "a full month of credits"
        );
        assert_eq!(running.period().start, at("2027-01-13T09:30:00Z"));
        let Allowance::Plan(entitlement) = &running else {
            panic!("a plan");
        };
        assert_eq!(entitlement.prepaid_until, Some(sub.period_end));
        assert!(!entitlement.managed_by_stripe);

        let ended = allowance(Some(&sub), "2027-12-13T09:30:00Z");
        assert_eq!(ended.plan(), Some(PlanId::Free));
    }

    #[test]
    fn more_of_the_same_plan_is_added_at_the_end() {
        let first = buy(PlanId::Plus, Interval::Monthly, 1).applied_to(
            None,
            UNUSED,
            at("2026-12-13T00:00:00Z"),
        );
        let more = buy(PlanId::Plus, Interval::Yearly, 1).applied_to(
            Some(&first),
            (0, 1),
            at("2026-12-20T00:00:00Z"),
        );
        assert_eq!(more.period_start, first.period_start, "the month goes on");
        assert_eq!(more.period_end, at("2028-01-13T00:00:00Z"));
        assert_eq!(more.interval, Interval::Yearly);

        let late = buy(PlanId::Plus, Interval::Monthly, 1).applied_to(
            Some(&first),
            UNUSED,
            at("2027-03-01T00:00:00Z"),
        );
        assert_eq!(
            late.period_start,
            at("2027-03-01T00:00:00Z"),
            "it had ended"
        );
    }

    #[test]
    fn another_plan_starts_now_and_the_time_left_moves_at_the_two_prices() {
        // Ultra is $59 a month and Plus is $29: 31 days of Ultra are worth 63 days of Plus.
        let ultra = buy(PlanId::Ultra, Interval::Monthly, 1).applied_to(
            None,
            UNUSED,
            at("2026-12-01T00:00:00Z"),
        );
        let change = |unused: (i64, i64), now: &str| {
            buy(PlanId::Plus, Interval::Monthly, 1).applied_to(Some(&ultra), unused, at(now))
        };
        let at_once = change(UNUSED, "2026-12-01T00:00:00Z");
        assert_eq!(at_once.plan, PlanId::Plus);
        assert_eq!(
            (at_once.period_end - at("2027-01-01T00:00:00Z")).num_seconds(),
            31 * 86_400 * 5_900 / 2_900
        );
        // Used credits are gone, however much time is left.
        assert_eq!(
            change((0, 37_000_000), "2026-12-02T00:00:00Z").period_end,
            at("2027-01-02T00:00:00Z")
        );
        // Unused credits are worth no more than the time that is left.
        assert_eq!(
            (change(UNUSED, "2026-12-31T00:00:00Z").period_end - at("2027-01-31T00:00:00Z"))
                .num_seconds(),
            86_400 * 5_900 / 2_900
        );
    }

    #[test]
    fn later_paid_months_move_whole_even_when_this_month_is_used_up() {
        let year = buy(PlanId::Plus, Interval::Yearly, 1).applied_to(
            None,
            UNUSED,
            at("2026-12-01T00:00:00Z"),
        );
        let ultra = buy(PlanId::Ultra, Interval::Yearly, 1).applied_to(
            Some(&year),
            (0, 18_000_000),
            at("2026-12-10T00:00:00Z"),
        );
        // Eleven months of Plus at $23 against Ultra at $47.
        assert_eq!(
            (ultra.period_end - at("2027-12-10T00:00:00Z")).num_seconds(),
            334 * 86_400 * 2_300 / 4_700
        );
    }

    #[test]
    fn a_refund_takes_its_time_back_and_ends_a_plan_with_none_left() {
        let start = at("2026-12-01T00:00:00Z");
        let month = buy(PlanId::Plus, Interval::Monthly, 1);
        let year = buy(PlanId::Plus, Interval::Yearly, 1);
        let one = month.applied_to(None, UNUSED, start);
        let both = year.applied_to(Some(&one), UNUSED, start);
        let now = at("2026-12-05T00:00:00Z");
        assert_eq!(
            year.taken_from(&both, now).period_end,
            at("2027-01-01T00:00:00Z")
        );
        assert_eq!(month.taken_from(&one, now).status, Status::Canceled);

        // Refunded after a change: the time that moved to the new plan goes too.
        let ultra = buy(PlanId::Ultra, Interval::Monthly, 1).applied_to(Some(&one), UNUSED, start);
        let left = month.taken_from(&ultra, start).period_end;
        assert!((left - at("2027-01-01T00:00:00Z")).num_seconds().abs() <= 1);

        let card = plus(Status::Active);
        assert_eq!(month.taken_from(&card, now), card, "a card plan stays");
    }

    #[test]
    fn a_month_that_the_plan_ends_in_has_its_share_of_the_credits() {
        let sub = Subscription {
            source: Source::Prepaid,
            period_start: at("2026-12-01T00:00:00Z"),
            period_end: at("2027-01-11T00:00:00Z"),
            ..plus(Status::Active)
        };
        let full = allowance(Some(&sub), "2026-12-20T00:00:00Z");
        assert_eq!(full.budget(), Some(18_000_000));
        let last = allowance(Some(&sub), "2027-01-05T00:00:00Z");
        assert_eq!(last.budget(), Some(18_000_000 * 10 / 31), "10 of 31 days");
        assert_eq!(last.period().start, at("2027-01-01T00:00:00Z"));
        assert_eq!(last.period().end, at("2027-01-11T00:00:00Z"));
        assert_eq!(full.period().end, at("2027-01-01T00:00:00Z"));
    }

    #[test]
    fn own_keys_are_not_counted_and_every_other_job_is() {
        let allowance = allowance(Some(&plus(Status::Active)), "2026-12-13T00:00:00Z");
        assert_eq!(allowance.lane(false), Lane::Metered);
        assert_eq!(allowance.lane(true), Lane::OwnKeys);
        let free = self::allowance(None, "2026-12-13T00:00:00Z");
        assert_eq!(free.lane(true), Lane::Metered, "Free has no own keys");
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
