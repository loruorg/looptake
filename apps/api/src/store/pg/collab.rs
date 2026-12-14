//! [`super::super::CollabStore`] over `looptake-db`.

use chrono::{DateTime, Utc};
use looptake_core::{JobId, TeamId, UserId, WorkspaceId};
use looptake_db::DbError;
use looptake_db::brand_kits::{BrandKitFields, StoredBrandKit};
use looptake_db::branding::{BrandingFields, TeamBranding};
use looptake_db::comments::{Comment, NewComment, SubjectType};
use looptake_db::invitations::{Invitation, NewInvitation};
use looptake_db::notifications::{Preferences, Recipient};
use looptake_db::teams::members::TeamMember;
use uuid::Uuid;

use super::PgStore;
use crate::store::{CollabStore, Result};

#[async_trait::async_trait]
impl CollabStore for PgStore {
    async fn enqueue_untenanted(&self, job: looptake_db::jobs::NewJob) -> Result<JobId> {
        looptake_db::jobs::enqueue_unscoped(self.db.unscoped(), None, &job).await
    }

    async fn set_reset_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool> {
        looptake_db::users::set_reset_token(self.db.unscoped(), user, digest, expires_at).await
    }

    async fn reset_password(
        &self,
        digest: &[u8],
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<UserId>> {
        // The token is spent by the same statement that sets the password, so it works once.
        let Some(user) =
            looptake_db::users::consume_reset_token(self.db.unscoped(), digest, password_hash, at)
                .await?
        else {
            return Ok(None);
        };
        looptake_db::sessions::revoke_all_for_user(self.db.unscoped(), user, at).await?;
        Ok(Some(user))
    }

    async fn set_verify_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool> {
        looptake_db::users::set_verify_token(self.db.unscoped(), user, digest, expires_at).await
    }

    async fn verify_email(&self, digest: &[u8], at: DateTime<Utc>) -> Result<Option<UserId>> {
        looptake_db::users::consume_verify_token(self.db.unscoped(), digest, at).await
    }

    async fn mark_email_verified(&self, user: UserId, at: DateTime<Utc>) -> Result<bool> {
        looptake_db::users::mark_email_verified(self.db.unscoped(), user, at).await
    }

    async fn create_invitation(&self, team: TeamId, new: NewInvitation) -> Result<Invitation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn invitations(&self, team: TeamId) -> Result<Vec<Invitation>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::invitations::list_open(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn invitation(&self, team: TeamId, id: Uuid) -> Result<Invitation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::find(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn invitation_by_token(&self, team: TeamId, digest: &[u8]) -> Result<Option<Invitation>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::find_by_token(&mut scope, digest).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn count_open_invitations(&self, team: TeamId, now: DateTime<Utc>) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::invitations::count_open(&mut scope, now).await?;
        scope.commit().await?;
        Ok(count)
    }

    async fn revoke_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<Invitation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::revoke(&mut scope, id, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn reissue_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        digest: &[u8],
        expires_at: DateTime<Utc>,
        at: DateTime<Utc>,
    ) -> Result<Invitation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::reissue(&mut scope, id, digest, expires_at, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn accept_invitation(
        &self,
        team: TeamId,
        invitation: Uuid,
        member_id: Uuid,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<TeamMember> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::invitations::find(&mut scope, invitation).await?;
        if !looptake_db::invitations::mark_accepted(&mut scope, invitation, at).await? {
            return Err(DbError::NotFound);
        }
        let member = looptake_db::teams::members::add(
            &mut scope,
            member_id,
            user,
            row.role,
            row.invited_by,
            Some(row.created_at),
            Some(at),
            row.workspace_ids.as_deref(),
        )
        .await?;
        scope.commit().await?;
        Ok(member)
    }

    async fn set_member_access(
        &self,
        team: TeamId,
        user: UserId,
        workspaces: Option<Vec<WorkspaceId>>,
    ) -> Result<TeamMember> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::members::set_access(&mut scope, user, workspaces.as_deref())
            .await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<StoredBrandKit>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::brand_kits::find(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn save_brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        fields: BrandKitFields,
    ) -> Result<StoredBrandKit> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::brand_kits::upsert(&mut scope, workspace, &fields).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_brand_kit(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let gone = looptake_db::brand_kits::delete(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(gone)
    }

    async fn branding(&self, team: TeamId) -> Result<Option<TeamBranding>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::branding::find(&mut scope).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn save_branding(&self, team: TeamId, fields: BrandingFields) -> Result<TeamBranding> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::branding::upsert(&mut scope, &fields).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn comments(
        &self,
        team: TeamId,
        subject_type: SubjectType,
        subject_id: Uuid,
    ) -> Result<Vec<Comment>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::comments::thread(&mut scope, subject_type, subject_id).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn comment(&self, team: TeamId, id: Uuid) -> Result<Comment> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::comments::find(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_comment(&self, team: TeamId, new: NewComment) -> Result<Comment> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::comments::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_comment(&self, team: TeamId, id: Uuid, at: DateTime<Utc>) -> Result<Comment> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::comments::delete(&mut scope, id, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn notification_preferences(&self, team: TeamId, user: UserId) -> Result<Preferences> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::notifications::find(&mut scope, user).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn save_notification_preferences(
        &self,
        team: TeamId,
        user: UserId,
        preferences: Preferences,
    ) -> Result<Preferences> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::notifications::save(&mut scope, user, preferences).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn notification_recipients(&self, team: TeamId) -> Result<Vec<Recipient>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::notifications::recipients(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }
}
