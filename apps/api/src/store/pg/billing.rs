//! [`super::super::BillingStore`] over `looptake-db`.

use chrono::{DateTime, Utc};
use looptake_core::{JobId, Purchase, Subscription, TeamId, WorkspaceId};
use looptake_db::orders::Payment;
use looptake_db::{Page, Paginated};
use uuid::Uuid;

use super::PgStore;
use crate::store::{Applied, BillingStore, Result};

#[async_trait::async_trait]
impl BillingStore for PgStore {
    async fn billing_customer(&self, team: TeamId) -> Result<Option<String>> {
        let mut scope = self.db.scope(team).await?;
        let customer = looptake_db::teams::billing_customer(&mut scope).await?;
        scope.commit().await?;
        Ok(customer)
    }

    async fn receipts(
        &self,
        team: TeamId,
        page: Page,
    ) -> Result<Paginated<looptake_db::billing::Receipt>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::billing::receipts(&mut scope, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn spend_caps(
        &self,
        team: TeamId,
        period_start: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::usage::Cap>> {
        let mut scope = self.db.scope(team).await?;
        let caps = looptake_db::usage::caps(&mut scope, period_start).await?;
        scope.commit().await?;
        Ok(caps)
    }

    async fn save_spend_cap(
        &self,
        team: TeamId,
        workspace: Option<WorkspaceId>,
        micros: Option<i64>,
    ) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::usage::set_cap(&mut scope, workspace, micros).await?;
        scope.commit().await
    }

    async fn apply_subscription_event(
        &self,
        team: TeamId,
        event_id: &str,
        event_type: &str,
        customer: Option<&str>,
        subscription: &Subscription,
    ) -> Result<Applied> {
        let mut scope = self.db.scope(team).await?;
        if !looptake_db::billing::record_event(&mut scope, event_id, event_type).await? {
            return Ok(Applied::Duplicate);
        }
        if let Some(customer) = customer
            && looptake_db::teams::billing_customer(&mut scope)
                .await?
                .is_none()
        {
            looptake_db::teams::set_billing_customer(&mut scope, customer).await?;
        }
        looptake_db::subscriptions::save_stripe(&mut scope, subscription).await?;
        scope.commit().await?;
        Ok(Applied::Done)
    }

    async fn open_order(
        &self,
        team: TeamId,
        id: Uuid,
        purchase: Purchase,
        amount_cents: i64,
    ) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::orders::open(&mut scope, id, purchase, amount_cents).await?;
        scope.commit().await
    }

    async fn pay_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<Payment> {
        let mut scope = self.db.scope(team).await?;
        let payment = looptake_db::orders::pay(&mut scope, id, amount_cents, now).await?;
        if let Payment::Applied(plan) = &payment {
            for job in crate::jobs::plan_ending(job_ids, plan.period_end, team) {
                looptake_db::jobs::enqueue(&mut scope, &job).await?;
            }
        }
        scope.commit().await?;
        Ok(payment)
    }

    async fn refund_order(
        &self,
        team: TeamId,
        id: Uuid,
        amount_cents: i64,
        now: DateTime<Utc>,
        job_ids: [JobId; crate::jobs::PLAN_ENDING_DAYS.len()],
    ) -> Result<Option<Subscription>> {
        let mut scope = self.db.scope(team).await?;
        let left = looptake_db::orders::refund(&mut scope, id, amount_cents, now).await?;
        if let Some(plan) = &left {
            for job in crate::jobs::plan_ending_after(job_ids, plan, team, now) {
                looptake_db::jobs::enqueue(&mut scope, &job).await?;
            }
        }
        scope.commit().await?;
        Ok(left)
    }

    async fn order_receipts(
        &self,
        team: TeamId,
        limit: u32,
    ) -> Result<Vec<looptake_db::billing::Receipt>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::orders::receipts(&mut scope, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }
}
