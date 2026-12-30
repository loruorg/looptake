//! [`super::super::BillingStore`] over the in-memory tables, applying the statements' predicates.

use chrono::{DateTime, Utc};
use looptake_core::{JobId, Purchase, Subscription, TeamId, WorkspaceId};
use looptake_db::orders::Payment;
use looptake_db::{DbError, Page, Paginated};
use uuid::Uuid;

use super::MemoryStore;
use crate::store::{Applied, BillingStore, Result};

/// `crypto_orders`.
#[derive(Debug, Clone)]
pub(super) struct Order {
    id: Uuid,
    team: TeamId,
    purchase: Purchase,
    amount_cents: i64,
    paid_at: Option<DateTime<Utc>>,
    refunded_at: Option<DateTime<Utc>>,
}

#[async_trait::async_trait]
impl BillingStore for MemoryStore {
    async fn billing_customer(&self, team: TeamId) -> Result<Option<String>> {
        Ok(self.inner.lock().billing_customers.get(&team).cloned())
    }

    async fn receipts(
        &self,
        team: TeamId,
        page: Page,
    ) -> Result<Paginated<looptake_db::billing::Receipt>> {
        let mut rows: Vec<_> = self
            .inner
            .lock()
            .receipts
            .iter()
            .filter(|row| row.team_id == team)
            .cloned()
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_at, row.id)));
        let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
        let items = rows
            .into_iter()
            .skip(usize::try_from(page.offset()).unwrap_or(0))
            .take(page.limit() as usize)
            .collect();
        Ok(Paginated::new(items, total, page))
    }

    async fn spend_caps(
        &self,
        team: TeamId,
        period_start: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::usage::Cap>> {
        let inner = self.inner.lock();
        let workspaces: Vec<(WorkspaceId, String)> = inner
            .workspaces
            .iter()
            .filter(|row| row.team_id == team && row.archived_at.is_none())
            .map(|row| (row.id, row.name.clone()))
            .collect();
        Ok(inner
            .books
            .get(&team)
            .cloned()
            .unwrap_or_default()
            .caps(period_start, &workspaces))
    }

    async fn save_spend_cap(
        &self,
        team: TeamId,
        workspace: Option<WorkspaceId>,
        micros: Option<i64>,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        if let Some(id) = workspace
            && !inner.owns(team, id)
        {
            return Err(DbError::NotFound);
        }
        inner
            .books
            .entry(team)
            .or_default()
            .set_cap(workspace, micros);
        Ok(())
    }

    async fn apply_subscription_event(
        &self,
        team: TeamId,
        event_id: &str,
        _event_type: &str,
        customer: Option<&str>,
        subscription: &Subscription,
    ) -> Result<Applied> {
        let mut inner = self.inner.lock();
        if !inner.billing_events.insert(event_id.to_owned()) {
            return Ok(Applied::Duplicate);
        }
        if let Some(customer) = customer {
            inner
                .billing_customers
                .entry(team)
                .or_insert_with(|| customer.to_owned());
        }
        // As the upsert: a past-due row keeps its first failure date, and the start stays while
        // the Stripe subscription is the same one.
        let mut next = subscription.clone();
        if let Some(stored) = inner.subscriptions.get(&team)
            && stored.stripe_id() == next.stripe_id()
        {
            next.started_at = stored.started_at;
            if let (
                looptake_core::SubscriptionStatus::PastDue { since: first },
                looptake_core::SubscriptionStatus::PastDue { .. },
            ) = (stored.status, next.status)
            {
                next.status = looptake_core::SubscriptionStatus::PastDue { since: first };
            }
        }
        inner.subscriptions.insert(team, next);
        Ok(Applied::Done)
    }

    async fn open_order(
        &self,
        team: TeamId,
        id: Uuid,
        purchase: Purchase,
        amount_cents: i64,
    ) -> Result<()> {
        self.inner.lock().orders.push(Order {
            id,
            team,
            purchase,
            amount_cents,
            paid_at: None,
            refunded_at: None,
        });
        Ok(())
    }

    async fn pay_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<Payment> {
        let loaded = crate::store::UsageStore::subscription(self, team).await?;
        let terms = looptake_db::usage::Terms::of(
            &loaded.allowance(looptake_core::BillingMode::Plans, now),
        );
        let mut inner = self.inner.lock();
        let Some(order) = inner
            .orders
            .iter_mut()
            .find(|row| row.id == id && row.team == team && row.amount_cents == amount_cents)
        else {
            return Ok(Payment::Unknown);
        };
        if order.paid_at.is_some() {
            return Ok(Payment::Repeated);
        }
        order.paid_at = Some(now);
        let purchase = order.purchase;
        let held = loaded.subscription.as_ref();
        if held.is_some_and(Subscription::is_billed_by_stripe) {
            return Ok(Payment::Held);
        }
        let meter = inner
            .books
            .get(&team)
            .cloned()
            .unwrap_or_default()
            .reading(&terms)
            .meter;
        let bought = purchase.applied_to(held, meter.unused(), now);
        inner.subscriptions.insert(team, bought.clone());
        for job in crate::jobs::plan_ending(job_ids, bought.period_end, team) {
            inner.queue(team, job, now);
        }
        Ok(Payment::Applied(bought))
    }

    async fn refund_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<Option<Subscription>> {
        let mut inner = self.inner.lock();
        let Some(order) = inner.orders.iter_mut().find(|row| {
            row.id == id
                && row.team == team
                && row.amount_cents == amount_cents
                && row.paid_at.is_some()
                && row.refunded_at.is_none()
        }) else {
            return Ok(None);
        };
        order.refunded_at = Some(now);
        let purchase = order.purchase;
        let held = inner.subscriptions.get(&team).cloned();
        let Some(held) = held.filter(|held| held.source == looptake_core::Source::Prepaid) else {
            return Ok(None);
        };
        let left = purchase.taken_from(&held, now);
        inner.subscriptions.insert(team, left.clone());
        for job in crate::jobs::plan_ending_after(job_ids, &left, team, now) {
            inner.queue(team, job, now);
        }
        Ok(Some(left))
    }

    async fn order_receipts(
        &self,
        team: TeamId,
        limit: u32,
    ) -> Result<Vec<looptake_db::billing::Receipt>> {
        let mut rows: Vec<_> = self
            .inner
            .lock()
            .orders
            .iter()
            .filter(|row| row.team == team && row.refunded_at.is_none())
            .filter_map(|row| {
                Some(looptake_db::billing::Receipt {
                    id: row.id,
                    team_id: team,
                    amount_cents: row.amount_cents,
                    currency: "usd".to_owned(),
                    method: looptake_db::orders::METHOD.to_owned(),
                    receipt_url: None,
                    created_at: row.paid_at?,
                })
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_at, row.id)));
        rows.truncate(limit as usize);
        Ok(rows)
    }
}
