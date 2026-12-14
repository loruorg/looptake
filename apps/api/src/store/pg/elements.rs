//! [`super::super::ElementStore`] over `looptake-db`.

use looptake_core::{ElementId, TeamId, WorkspaceId};
use looptake_db::elements::{Element, ElementQuery, ElementVersion};

use super::PgStore;
use crate::store::{ElementCreation, ElementEdit, ElementStore, Result};

#[async_trait::async_trait]
impl ElementStore for PgStore {
    async fn create_element(&self, team: TeamId, creation: ElementCreation) -> Result<Element> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::elements::create(&mut scope, &creation.element).await?;
        if let Some(consent) = &creation.consent {
            looptake_db::influencers::consent::record(&mut scope, consent).await?;
        }
        if let Some(audit) = &creation.audit {
            looptake_db::audit::record(&mut scope, audit).await?;
        }
        scope.commit().await?;
        Ok(row)
    }

    async fn list_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: ElementQuery,
    ) -> Result<Vec<Element>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::elements::list(&mut scope, workspace, &query).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn element(&self, team: TeamId, id: ElementId) -> Result<Element> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::elements::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn elements_by_handle(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        handles: Vec<String>,
    ) -> Result<Vec<Element>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::elements::by_handles(&mut scope, workspace, &handles).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn element_versions(&self, team: TeamId, id: ElementId) -> Result<Vec<ElementVersion>> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::elements::fetch(&mut scope, id).await?;
        let rows = looptake_db::elements::versions(&mut scope, id).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn element_version(
        &self,
        team: TeamId,
        id: ElementId,
        version: i32,
    ) -> Result<ElementVersion> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::elements::version(&mut scope, id, version).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn edit_element(
        &self,
        team: TeamId,
        id: ElementId,
        edit: ElementEdit,
    ) -> Result<Element> {
        let mut scope = self.db.scope(team).await?;
        if let Some(handle) = edit.handle() {
            looptake_db::elements::set_handle(&mut scope, id, handle).await?;
        }
        let row = match edit.version() {
            Some(next) => {
                looptake_db::elements::revise(&mut scope, id, &next.body, &next.note, next.based_on)
                    .await?
            }
            None => looptake_db::elements::fetch(&mut scope, id).await?,
        };
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_element(&self, team: TeamId, id: ElementId) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let deleted = looptake_db::elements::delete(&mut scope, id).await?;
        scope.commit().await?;
        Ok(deleted)
    }
}
