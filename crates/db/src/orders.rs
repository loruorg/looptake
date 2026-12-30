//! Plans paid for a fixed time with one payment: the orders, and what a payment gives.
//!
//! An order is written before its invoice opens. The payment server's webhook pays it, at most
//! once and only at its price, in the transaction that gives the team the plan.

use chrono::{DateTime, Utc};
use looptake_core::{BillingMode, Purchase, Source, Subscription};
use uuid::Uuid;

use crate::billing::Receipt;
use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;
use crate::usage::Terms;

const INSERT: &str = "\
insert into crypto_orders (id, team_id, plan, billing_interval, seats, amount_cents)
values ($1, $2, $3, $4, $5, $6)";

const PAY: &str = "\
update crypto_orders set paid_at = $3
 where id = $1 and amount_cents = $2 and paid_at is null
returning plan, billing_interval, seats";

const REFUND: &str = "\
update crypto_orders set refunded_at = $3
 where id = $1 and amount_cents = $2 and paid_at is not null and refunded_at is null
returning plan, billing_interval, seats";

const IS_PAID: &str =
    "select paid_at is not null as paid from crypto_orders where id = $1 and amount_cents = $2";

const SELECT_PAID: &str = "\
select id, team_id, amount_cents, paid_at
  from crypto_orders
 where paid_at is not null and refunded_at is null
 order by paid_at desc, id desc
 limit $1";

/// What came of a payment for an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payment {
    /// The order is paid now, and the team has this plan.
    Applied(Subscription),
    /// The order is paid now, but Stripe bills the team, so its plan did not change. A person has
    /// to give the money back.
    Held,
    /// The order was paid before.
    Repeated,
    /// No order of the team has this id and this price.
    Unknown,
}

/// Write an order for `purchase` at `amount_cents`.
pub async fn open(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    purchase: Purchase,
    amount_cents: i64,
) -> Result<()> {
    sqlx::query(INSERT)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(purchase.plan.as_str())
        .bind(purchase.interval.as_str())
        .bind(i32::try_from(purchase.seats).unwrap_or(i32::MAX))
        .bind(amount_cents)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Mark an order paid and give the team its plan, both or neither.
pub async fn pay(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    amount_cents: i64,
    now: DateTime<Utc>,
) -> Result<Payment> {
    // Two orders of one team can be paid at the same moment: the second reads what the first left.
    crate::usage::lock_team(scope).await?;
    let Some(row) = sqlx::query(PAY)
        .bind(id)
        .bind(amount_cents)
        .bind(now)
        .fetch_optional(scope.conn())
        .await?
    else {
        let known = sqlx::query(IS_PAID)
            .bind(id)
            .bind(amount_cents)
            .fetch_optional(scope.conn())
            .await?;
        return Ok(match known {
            Some(_) => Payment::Repeated,
            None => Payment::Unknown,
        });
    };
    let purchase = purchase_of(&row)?;
    let loaded = crate::subscriptions::load(scope).await?;
    let terms = Terms::of(&loaded.allowance(BillingMode::Plans, now));
    let meter = crate::usage::reading(scope, &terms).await?.meter;
    let bought = purchase.applied_to(loaded.subscription.as_ref(), meter.unused(), now);
    match crate::subscriptions::save_prepaid(scope, &bought).await {
        Ok(()) => Ok(Payment::Applied(bought)),
        Err(DbError::Conflict { constraint })
            if constraint == crate::subscriptions::STRIPE_LIVE =>
        {
            Ok(Payment::Held)
        }
        Err(other) => Err(other),
    }
}

/// Mark a paid order refunded and take its time off the team's plan, both or neither. Returns the
/// plan that is left, or `None` when nothing changed: another plan, or a refund that came twice.
pub async fn refund(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    amount_cents: i64,
    now: DateTime<Utc>,
) -> Result<Option<Subscription>> {
    crate::usage::lock_team(scope).await?;
    let Some(row) = sqlx::query(REFUND)
        .bind(id)
        .bind(amount_cents)
        .bind(now)
        .fetch_optional(scope.conn())
        .await?
    else {
        return Ok(None);
    };
    let purchase = purchase_of(&row)?;
    let held = crate::subscriptions::load(scope).await?.subscription;
    let Some(held) = held.filter(|held| held.source == Source::Prepaid) else {
        return Ok(None);
    };
    let left = purchase.taken_from(&held, now);
    crate::subscriptions::save_prepaid(scope, &left).await?;
    Ok(Some(left))
}

fn purchase_of(row: &sqlx::postgres::PgRow) -> Result<Purchase> {
    let bad = |column: &'static str, error: looptake_core::UnknownPlan| DbError::Decode {
        column,
        detail: error.to_string(),
    };
    let seats: i32 = row.col("seats")?;
    Ok(Purchase {
        plan: row
            .col::<String>("plan")?
            .parse()
            .map_err(|error| bad("plan", error))?,
        interval: row
            .col::<String>("billing_interval")?
            .parse()
            .map_err(|error| bad("billing_interval", error))?,
        seats: u32::try_from(seats).unwrap_or(1),
    })
}

/// The team's paid orders as receipts, newest first.
pub async fn receipts(scope: &mut TeamScope<'_>, limit: u32) -> Result<Vec<Receipt>> {
    sqlx::query(SELECT_PAID)
        .bind(i64::from(limit))
        .fetch_all(scope.conn())
        .await?
        .iter()
        .map(|row| {
            Ok(Receipt {
                id: row.col("id")?,
                team_id: row.id("team_id")?,
                amount_cents: row.col("amount_cents")?,
                currency: "usd".to_owned(),
                method: METHOD.to_owned(),
                receipt_url: None,
                created_at: row.col("paid_at")?,
            })
        })
        .collect()
}

/// A crypto order's [`Receipt::method`].
pub const METHOD: &str = "crypto";

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0170_crypto_orders.sql");

    #[test]
    fn an_order_is_paid_once_and_only_at_its_price() {
        assert!(
            PAY.contains("amount_cents = $2 and paid_at is null"),
            "{PAY}"
        );
    }

    #[test]
    fn the_app_can_only_mark_an_order_paid() {
        assert!(MIGRATION.contains("grant update (paid_at) on crypto_orders to looptake_app"));
        assert!(!MIGRATION.contains("delete on crypto_orders"));
    }

    #[test]
    fn every_plan_that_is_sold_can_be_ordered() {
        for plan in looptake_core::PLANS.iter().filter(|plan| plan.is_sold()) {
            assert!(MIGRATION.contains(&format!("'{}'", plan.id.as_str())));
        }
    }
}
