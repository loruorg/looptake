//! [`super::super::LabStore`] over `looptake-db`.

use looptake_core::Clock as _;
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::lab::{
    ItemMarks, LabItem, LabRun, Look, NewLook, RunPage, RunQuery, RunWithItems,
};
use looptake_db::lab_chains::{LabChain, NewLabChain};
use uuid::Uuid;

use super::{PgStore, reserve};
use crate::store::{LabReservation, LabStore, Result, within_queue_limit};

#[async_trait::async_trait]
impl LabStore for PgStore {
    async fn start_lab_run(
        &self,
        team: TeamId,
        reservation: LabReservation,
    ) -> Result<RunWithItems> {
        let mut scope = self.db.scope(team).await?;
        let now = self.clock.now();
        // Debits first: the first one takes the team's row lock, so the count below sees every
        // concurrent run that got there before.
        for item in &reservation.items {
            reserve(
                &mut scope,
                &item.reservation,
                reservation.run.workspace_id,
                Some(&item.item.model),
                now,
            )
            .await?;
        }
        let active = looptake_db::lab::active_items(&mut scope).await?;
        within_queue_limit(active, reservation.items.len(), reservation.queue_limit)?;

        let run = looptake_db::lab::create_run(&mut scope, &reservation.run).await?;
        let mut items = Vec::with_capacity(reservation.items.len());
        for item in &reservation.items {
            items.push(looptake_db::lab::create_item(&mut scope, &item.item).await?);
            looptake_db::jobs::enqueue(&mut scope, &item.job).await?;
        }
        scope.commit().await?;
        Ok(RunWithItems { run, items })
    }

    async fn lab_run(&self, team: TeamId, id: Uuid) -> Result<RunWithItems> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab::run(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn lab_runs(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: RunQuery,
    ) -> Result<RunPage> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::lab::runs(&mut scope, workspace, &query).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn mark_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        marks: ItemMarks,
    ) -> Result<Option<LabItem>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab::mark_item(&mut scope, id, marks).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn lab_item(&self, team: TeamId, id: Uuid) -> Result<(LabRun, LabItem)> {
        let mut scope = self.db.scope(team).await?;
        let item = looptake_db::lab::item(&mut scope, id).await?;
        let run = looptake_db::lab::run(&mut scope, item.run_id).await?.run;
        scope.commit().await?;
        Ok((run, item))
    }

    async fn active_lab_items(&self, team: TeamId) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::lab::active_items(&mut scope).await?;
        scope.commit().await?;
        Ok(count)
    }

    async fn claim_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        slots: looptake_db::lab::Slots,
    ) -> Result<looptake_db::lab::ItemClaim> {
        let mut scope = self.db.scope(team).await?;
        let claim = looptake_db::lab::claim_item(&mut scope, id, slots, self.clock.now()).await?;
        scope.commit().await?;
        Ok(claim)
    }

    async fn looks(&self, team: TeamId, workspace: WorkspaceId) -> Result<Vec<Look>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::lab::looks(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn look(&self, team: TeamId, id: Uuid) -> Result<Look> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab::look(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_look(&self, team: TeamId, new: NewLook) -> Result<Look> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab::create_look(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_look(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let deleted = looptake_db::lab::delete_look(&mut scope, id).await?;
        scope.commit().await?;
        Ok(deleted)
    }

    async fn start_lab_chain(
        &self,
        team: TeamId,
        chain: NewLabChain,
        job: looptake_db::jobs::NewJob,
    ) -> Result<LabChain> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab_chains::create(&mut scope, &chain).await?;
        looptake_db::jobs::enqueue(&mut scope, &job).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn lab_chain(&self, team: TeamId, id: Uuid) -> Result<LabChain> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::lab_chains::get(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn lab_chains(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<LabChain>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::lab_chains::list(&mut scope, workspace, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }
}
