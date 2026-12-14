//! [`super::super::ProductionStore`] over `looptake-db`.

use looptake_core::production::Production;
use looptake_core::production::cast::CastMember;
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::productions::{ListFilter, Series};
use uuid::Uuid;

use super::PgStore;
use crate::store::{ProductionStore, Result};

#[async_trait::async_trait]
impl ProductionStore for PgStore {
    async fn create_production(
        &self,
        team: TeamId,
        production: Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<Production> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::create(&mut scope, &production).await?;
        if let Some(job) = job {
            looptake_db::jobs::enqueue(&mut scope, &job).await?;
        }
        scope.commit().await?;
        Ok(row)
    }

    async fn production(&self, team: TeamId, id: Uuid) -> Result<Production> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::get(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn productions(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: ListFilter,
    ) -> Result<Vec<Production>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::productions::list(&mut scope, workspace, filter).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn save_production(
        &self,
        team: TeamId,
        production: &Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<Production> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::save(&mut scope, production).await?;
        if let Some(job) = job {
            looptake_db::jobs::enqueue(&mut scope, &job).await?;
        }
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_production(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let deleted = looptake_db::productions::delete(&mut scope, id).await?;
        scope.commit().await?;
        Ok(deleted)
    }

    async fn next_episode(&self, team: TeamId, series: Uuid) -> Result<u32> {
        let mut scope = self.db.scope(team).await?;
        let next = looptake_db::productions::next_episode(&mut scope, series).await?;
        scope.commit().await?;
        Ok(next)
    }

    async fn create_series(&self, team: TeamId, series: Series) -> Result<Series> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::create_series(&mut scope, &series).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn series(&self, team: TeamId, id: Uuid) -> Result<Series> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::get_series(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn series_list(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<Series>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::productions::list_series(&mut scope, workspace, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn save_series(&self, team: TeamId, series: &Series) -> Result<Series> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::productions::save_series(&mut scope, series).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> Result<Vec<CastMember>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::productions::elements(&mut scope, workspace, ids).await?;
        scope.commit().await?;
        Ok(rows)
    }
}
