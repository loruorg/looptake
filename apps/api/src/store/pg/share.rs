//! [`super::super::ShareStore`] over `looptake-db`.

use looptake_core::TeamId;
use looptake_db::shares::{ResolvedShare, ShareEdit, ShareLink, ShareTarget};

use super::PgStore;
use crate::store::{Result, ShareStore};

#[async_trait::async_trait]
impl ShareStore for PgStore {
    async fn share_link(&self, team: TeamId, target: ShareTarget) -> Result<Option<ShareLink>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::shares::of_target(&mut scope, target).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn put_share_link(&self, team: TeamId, edit: ShareEdit) -> Result<(ShareLink, bool)> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::shares::put(&mut scope, &edit).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_share_link(&self, team: TeamId, target: ShareTarget) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let gone = looptake_db::shares::delete(&mut scope, target).await?;
        scope.commit().await?;
        Ok(gone)
    }

    async fn resolve_share_link(&self, token: &str) -> Result<Option<ResolvedShare>> {
        // Unscoped: the token is the caller's only credential, and this decides the tenant. A
        // one-argument `security definer` function; `looptake_db::pool` lists these crossings.
        looptake_db::shares::resolve(self.db.unscoped(), token).await
    }
}
