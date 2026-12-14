//! [`super::super::BillingStore`] over `looptake-db`.

use chrono::{DateTime, Utc};
use looptake_core::{Subscription, TeamId, WorkspaceId};
use looptake_db::{Page, Paginated};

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
}
