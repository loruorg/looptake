//! [`super::super::BillingStore`] over the in-memory tables, applying the statements' predicates.

use chrono::{DateTime, Utc};
use looptake_core::{Subscription, TeamId, WorkspaceId};
use looptake_db::{DbError, Page, Paginated};

use super::MemoryStore;
use crate::store::{Applied, BillingStore, Result};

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
}
