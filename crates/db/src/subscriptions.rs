//! A team's subscription: Stripe's, mirrored by the webhook, one paid for a fixed time, or an
//! admin's grant. No row is Free.

use chrono::{DateTime, Utc};
use looptake_core::{
    Allowance, BillingMode, Interval, PlanId, Source, Subscription, SubscriptionStatus,
};

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

#[cfg(test)]
const COLUMNS: &str = "plan, billing_interval, seats, status, past_due_since, \
stripe_subscription_id, prepaid, started_at, period_start, period_end, budget_override_micros, \
parallel_jobs_override";

const SELECT_WITH_TEAM: &str = "\
select t.created_at as team_created_at, s.plan, s.billing_interval, s.seats, s.status,
       s.past_due_since, s.stripe_subscription_id, s.prepaid, s.started_at, s.period_start,
       s.period_end, s.budget_override_micros, s.parallel_jobs_override
  from teams t left join subscriptions s on s.team_id = t.id";

/// The Stripe mirror: the subscription object is the truth, so every event writes all of it.
/// `started_at` keeps the first value, so a plan change does not restart the rollover.
const UPSERT_STRIPE: &str = "\
insert into subscriptions (team_id, plan, billing_interval, seats, status, past_due_since,
                           stripe_subscription_id, started_at, period_start, period_end)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
on conflict (team_id) do update
   set plan = excluded.plan, billing_interval = excluded.billing_interval,
       seats = excluded.seats, status = excluded.status,
       past_due_since = case when excluded.status = 'past_due'
                             then coalesce(subscriptions.past_due_since, excluded.past_due_since)
                        end,
       stripe_subscription_id = excluded.stripe_subscription_id, prepaid = false,
       started_at = case when subscriptions.stripe_subscription_id = excluded.stripe_subscription_id
                         then subscriptions.started_at else excluded.started_at end,
       period_start = excluded.period_start, period_end = excluded.period_end,
       budget_override_micros = case when excluded.plan = 'enterprise'
                                     then subscriptions.budget_override_micros end,
       parallel_jobs_override = case when excluded.plan = 'enterprise'
                                     then subscriptions.parallel_jobs_override end,
       note = null
returning plan";

/// A payment's plan. Refused while Stripe bills the team, as a grant is.
const UPSERT_PREPAID: &str = "\
insert into subscriptions (team_id, plan, billing_interval, seats, status, prepaid, started_at,
                           period_start, period_end)
values ($1, $2, $3, $4, $8, true, $5, $6, $7)
on conflict (team_id) do update
   set plan = excluded.plan, billing_interval = excluded.billing_interval,
       seats = excluded.seats, status = excluded.status, past_due_since = null,
       stripe_subscription_id = null, prepaid = true, started_at = excluded.started_at,
       period_start = excluded.period_start, period_end = excluded.period_end,
       budget_override_micros = null, parallel_jobs_override = null, note = null
 where subscriptions.stripe_subscription_id is null or subscriptions.status = 'canceled'
returning plan";

const UPSERT_GRANT: &str = "\
insert into subscriptions (team_id, plan, billing_interval, seats, status, started_at,
                           period_start, period_end, budget_override_micros,
                           parallel_jobs_override, note)
values ($1, $2, 'monthly', $3, 'active', $4, $4, $5, $6, $7, $8)
on conflict (team_id) do update
   set plan = excluded.plan, billing_interval = 'monthly', seats = excluded.seats,
       status = 'active', past_due_since = null, stripe_subscription_id = null, prepaid = false,
       started_at = excluded.started_at, period_start = excluded.period_start,
       period_end = excluded.period_end,
       budget_override_micros = excluded.budget_override_micros,
       parallel_jobs_override = excluded.parallel_jobs_override, note = excluded.note
 where subscriptions.stripe_subscription_id is null or subscriptions.status = 'canceled'
returning plan";

const DELETE_GRANT: &str = "\
delete from subscriptions where stripe_subscription_id is null and not prepaid returning team_id";

/// What [`load`] reads: the team's subscription and when the team was created (Free's anchor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub subscription: Option<Subscription>,
    pub team_created_at: DateTime<Utc>,
}

impl Loaded {
    /// What the team may use at `now`.
    #[must_use]
    pub fn allowance(&self, mode: BillingMode, now: DateTime<Utc>) -> Allowance {
        Allowance::of(mode, self.subscription.as_ref(), self.team_created_at, now)
    }
}

fn decode(row: &sqlx::postgres::PgRow) -> Result<Option<Subscription>> {
    let Some(plan) = row.col::<Option<String>>("plan")? else {
        return Ok(None);
    };
    let bad = |column: &'static str, detail: String| DbError::Decode { column, detail };
    let plan: PlanId = plan
        .parse()
        .map_err(|error: looptake_core::UnknownPlan| bad("plan", error.to_string()))?;
    let interval: Interval = row
        .col::<String>("billing_interval")?
        .parse()
        .map_err(|error: looptake_core::UnknownPlan| bad("billing_interval", error.to_string()))?;
    let status_text: String = row.col("status")?;
    let status = SubscriptionStatus::from_parts(&status_text, row.col("past_due_since")?)
        .ok_or_else(|| bad("status", status_text))?;
    let seats: i32 = row.col("seats")?;
    let parallel: Option<i32> = row.col("parallel_jobs_override")?;
    Ok(Some(Subscription {
        plan,
        interval,
        seats: u32::try_from(seats).unwrap_or(1),
        status,
        source: match row.col::<Option<String>>("stripe_subscription_id")? {
            Some(subscription_id) => Source::Stripe { subscription_id },
            None if row.col("prepaid")? => Source::Prepaid,
            None => Source::Grant,
        },
        started_at: row.col("started_at")?,
        period_start: row.col("period_start")?,
        period_end: row.col("period_end")?,
        budget_override: row.col("budget_override_micros")?,
        parallel_jobs_override: parallel.and_then(|jobs| u32::try_from(jobs).ok()),
    }))
}

/// The scoped team's subscription, if any, and its creation time.
///
/// # Errors
///
/// [`DbError::NotFound`] when the scope names no team.
pub async fn load(scope: &mut TeamScope<'_>) -> Result<Loaded> {
    let row = sqlx::query(SELECT_WITH_TEAM)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(Loaded {
        subscription: decode(&row)?,
        team_created_at: row.col("team_created_at")?,
    })
}

/// Mirror a Stripe subscription. It replaces whatever the team had, a grant included.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a grant or an Enterprise plan: neither comes from Stripe.
pub async fn save_stripe(scope: &mut TeamScope<'_>, subscription: &Subscription) -> Result<()> {
    let Some(stripe_id) = subscription.stripe_id() else {
        return Err(DbError::InvalidRow {
            detail: "a Stripe mirror needs a Stripe subscription id".to_owned(),
        });
    };
    sqlx::query(UPSERT_STRIPE)
        .bind(scope.team().as_uuid())
        .bind(subscription.plan.as_str())
        .bind(subscription.interval.as_str())
        .bind(i32::try_from(subscription.seats).unwrap_or(i32::MAX))
        .bind(subscription.status.as_str())
        .bind(subscription.status.past_due_since())
        .bind(stripe_id)
        .bind(subscription.started_at)
        .bind(subscription.period_start)
        .bind(subscription.period_end)
        .fetch_one(scope.conn())
        .await?;
    Ok(())
}

/// Save the plan a payment bought, or what a refund left of it. It replaces whatever the team had
/// but a live Stripe subscription.
///
/// # Errors
///
/// [`DbError::Conflict`] when a live Stripe subscription is in the way.
pub async fn save_prepaid(scope: &mut TeamScope<'_>, subscription: &Subscription) -> Result<()> {
    let row = sqlx::query(UPSERT_PREPAID)
        .bind(scope.team().as_uuid())
        .bind(subscription.plan.as_str())
        .bind(subscription.interval.as_str())
        .bind(i32::try_from(subscription.seats).unwrap_or(i32::MAX))
        .bind(subscription.started_at)
        .bind(subscription.period_start)
        .bind(subscription.period_end)
        .bind(subscription.status.as_str())
        .fetch_optional(scope.conn())
        .await?;
    row.map(|_| ()).ok_or_else(|| DbError::Conflict {
        constraint: STRIPE_LIVE.to_owned(),
    })
}

/// What an admin grants: a plan until a date, with Enterprise's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub plan: PlanId,
    pub seats: u32,
    pub until: DateTime<Utc>,
    pub budget_override: Option<i64>,
    pub parallel_jobs_override: Option<u32>,
    /// Why, for support.
    pub note: String,
}

/// Give the team a plan by hand. Refused while a Stripe subscription is live: the customer
/// changes that one in the Customer Portal.
///
/// # Errors
///
/// [`DbError::Conflict`] when a live Stripe subscription is in the way; [`DbError::InvalidRow`]
/// when Enterprise comes without its terms.
pub async fn grant(scope: &mut TeamScope<'_>, grant: &Grant, at: DateTime<Utc>) -> Result<()> {
    let row = sqlx::query(UPSERT_GRANT)
        .bind(scope.team().as_uuid())
        .bind(grant.plan.as_str())
        .bind(i32::try_from(grant.seats).unwrap_or(i32::MAX))
        .bind(at)
        .bind(grant.until)
        .bind(grant.budget_override)
        .bind(
            grant
                .parallel_jobs_override
                .map(|jobs| i32::try_from(jobs).unwrap_or(i32::MAX)),
        )
        .bind(&grant.note)
        .fetch_optional(scope.conn())
        .await?;
    row.map(|_| ()).ok_or_else(|| DbError::Conflict {
        constraint: STRIPE_LIVE.to_owned(),
    })
}

/// The conflict [`grant`] and [`save_prepaid`] report when a live Stripe subscription is in the way.
pub const STRIPE_LIVE: &str = "subscriptions_stripe_live";

/// Remove a grant, so the team is on Free. `false` when there was none: a plan that somebody paid
/// for stays.
pub async fn revoke_grant(scope: &mut TeamScope<'_>) -> Result<bool> {
    let row = sqlx::query(DELETE_GRANT)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_column_is_read_and_written() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(SELECT_WITH_TEAM.contains(column), "`{column}` is not read");
            assert!(
                UPSERT_GRANT.contains(column)
                    || column == "stripe_subscription_id"
                    || column == "past_due_since"
                    || column == "prepaid",
                "`{column}` is not granted"
            );
        }
    }

    #[test]
    fn neither_a_grant_nor_a_payment_replaces_a_live_stripe_subscription() {
        for statement in [UPSERT_GRANT, UPSERT_PREPAID] {
            assert!(
                statement.contains(
                    "where subscriptions.stripe_subscription_id is null or subscriptions.status = 'canceled'"
                ),
                "{statement}"
            );
        }
    }

    #[test]
    fn every_write_says_whether_the_plan_is_prepaid() {
        assert!(UPSERT_STRIPE.contains("prepaid = false"));
        assert!(UPSERT_GRANT.contains("prepaid = false"));
        assert!(UPSERT_PREPAID.contains("prepaid = true"));
        assert!(DELETE_GRANT.contains("not prepaid"));
    }

    #[test]
    fn past_due_keeps_the_first_failure_date() {
        // A second failed invoice must not restart the seven days.
        assert!(
            UPSERT_STRIPE
                .contains("coalesce(subscriptions.past_due_since, excluded.past_due_since)")
        );
    }
}
