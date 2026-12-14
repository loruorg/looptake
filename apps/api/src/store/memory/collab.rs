//! [`super::super::CollabStore`] over the in-memory tables, applying the statements' predicates.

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

use super::{MemoryStore, QueuedJob};
use crate::store::{CollabStore, Result, missing};

/// What a token protects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Reset,
    Verify,
}

/// One live token, as the user row's two columns hold it.
#[derive(Debug, Clone)]
pub(super) struct AccountToken {
    user: UserId,
    purpose: Purpose,
    digest: Vec<u8>,
    expires_at: DateTime<Utc>,
}

impl MemoryStore {
    /// The open invitations of a team, for tests.
    #[must_use]
    pub fn invitation_count(&self, team: TeamId) -> usize {
        self.inner
            .lock()
            .invitations
            .iter()
            .filter(|(row, _)| row.team_id == team && row.accepted_at.is_none())
            .count()
    }

    /// Seed a white-label row, for tests.
    pub fn put_branding(&self, branding: TeamBranding) {
        let mut inner = self.inner.lock();
        inner.branding.retain(|row| row.team_id != branding.team_id);
        inner.branding.push(branding);
    }
}

fn set_token(
    store: &MemoryStore,
    user: UserId,
    purpose: Purpose,
    digest: &[u8],
    expires_at: DateTime<Utc>,
) -> bool {
    let mut inner = store.inner.lock();
    let Some(row) = inner
        .users
        .iter()
        .find(|row| row.id == user && row.deleted_at.is_none())
    else {
        return false;
    };
    if purpose == Purpose::Verify && row.email_verified_at.is_some() {
        return false;
    }
    inner
        .user_tokens
        .retain(|token| !(token.user == user && token.purpose == purpose));
    inner.user_tokens.push(AccountToken {
        user,
        purpose,
        digest: digest.to_vec(),
        expires_at,
    });
    true
}

fn take_token(
    store: &MemoryStore,
    purpose: Purpose,
    digest: &[u8],
    now: DateTime<Utc>,
) -> Option<UserId> {
    let mut inner = store.inner.lock();
    let index = inner.user_tokens.iter().position(|token| {
        token.purpose == purpose && token.digest == digest && token.expires_at > now
    })?;
    let token = inner.user_tokens.remove(index);
    inner
        .users
        .iter()
        .any(|row| row.id == token.user && row.deleted_at.is_none())
        .then_some(token.user)
}

#[async_trait::async_trait]
impl CollabStore for MemoryStore {
    async fn enqueue_untenanted(&self, job: looptake_db::jobs::NewJob) -> Result<JobId> {
        let at = self.clock.now();
        let mut inner = self.inner.lock();
        if let Some(key) = job.dedupe_key.as_deref()
            && let Some(live) = inner.jobs.iter().find(|row| {
                row.new.dedupe_key.as_deref() == Some(key) && row.status.holds_dedupe_key()
            })
        {
            return Ok(live.new.id);
        }
        let id = job.id;
        inner.jobs.push(QueuedJob {
            team: None,
            new: job,
            created_at: at,
            status: looptake_db::enums::JobStatus::Pending,
            attempts: 0,
            last_error: None,
            finished_at: None,
        });
        Ok(id)
    }

    async fn set_reset_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool> {
        Ok(set_token(self, user, Purpose::Reset, digest, expires_at))
    }

    async fn reset_password(
        &self,
        digest: &[u8],
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<UserId>> {
        let Some(user) = take_token(self, Purpose::Reset, digest, at) else {
            return Ok(None);
        };
        let mut inner = self.inner.lock();
        if let Some(row) = inner.users.iter_mut().find(|row| row.id == user) {
            password_hash.clone_into(&mut row.password_hash);
        }
        for (session, _) in &mut inner.sessions {
            if session.user_id == user && session.revoked_at.is_none() {
                session.revoked_at = Some(at);
            }
        }
        Ok(Some(user))
    }

    async fn set_verify_token(
        &self,
        user: UserId,
        digest: &[u8],
        expires_at: DateTime<Utc>,
    ) -> Result<bool> {
        Ok(set_token(self, user, Purpose::Verify, digest, expires_at))
    }

    async fn verify_email(&self, digest: &[u8], at: DateTime<Utc>) -> Result<Option<UserId>> {
        let Some(user) = take_token(self, Purpose::Verify, digest, at) else {
            return Ok(None);
        };
        let mut inner = self.inner.lock();
        if let Some(row) = inner.users.iter_mut().find(|row| row.id == user) {
            row.email_verified_at = Some(at);
        }
        Ok(Some(user))
    }

    async fn mark_email_verified(&self, user: UserId, at: DateTime<Utc>) -> Result<bool> {
        let mut inner = self.inner.lock();
        Ok(inner
            .users
            .iter_mut()
            .find(|row| row.id == user && row.email_verified_at.is_none())
            .is_some_and(|row| {
                row.email_verified_at = Some(at);
                true
            }))
    }

    async fn create_invitation(&self, team: TeamId, new: NewInvitation) -> Result<Invitation> {
        let mut inner = self.inner.lock();
        let email = new.email.to_lowercase();
        if inner.invitations.iter().any(|(row, _)| {
            row.team_id == team
                && row.email.to_lowercase() == email
                && row.accepted_at.is_none()
                && row.revoked_at.is_none()
        }) {
            return Err(DbError::Conflict {
                constraint: "team_invitations_open_email_idx".to_owned(),
            });
        }
        let row = Invitation {
            id: new.id,
            team_id: team,
            email: new.email,
            role: new.role,
            workspace_ids: new.workspace_ids,
            invited_by: new.invited_by,
            expires_at: new.expires_at,
            accepted_at: None,
            revoked_at: None,
            last_sent_at: new.sent_at,
            created_at: new.sent_at,
        };
        inner.invitations.push((row.clone(), new.token_hash));
        Ok(row)
    }

    async fn invitations(&self, team: TeamId) -> Result<Vec<Invitation>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Invitation> = inner
            .invitations
            .iter()
            .map(|(row, _)| row)
            .filter(|row| row.team_id == team && row.accepted_at.is_none())
            .filter(|row| row.revoked_at.is_none())
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        rows.truncate(usize::try_from(looptake_db::invitations::MAX_OPEN).unwrap_or(200));
        Ok(rows)
    }

    async fn invitation(&self, team: TeamId, id: Uuid) -> Result<Invitation> {
        let inner = self.inner.lock();
        inner
            .invitations
            .iter()
            .map(|(row, _)| row)
            .find(|row| row.team_id == team && row.id == id)
            .cloned()
            .map_or_else(missing, Ok)
    }

    async fn invitation_by_token(&self, team: TeamId, digest: &[u8]) -> Result<Option<Invitation>> {
        let inner = self.inner.lock();
        Ok(inner
            .invitations
            .iter()
            .find(|(row, hash)| row.team_id == team && hash.as_slice() == digest)
            .map(|(row, _)| row.clone()))
    }

    async fn count_open_invitations(&self, team: TeamId, now: DateTime<Utc>) -> Result<i64> {
        let inner = self.inner.lock();
        let open = inner
            .invitations
            .iter()
            .filter(|(row, _)| row.team_id == team && row.is_open(now))
            .count();
        Ok(i64::try_from(open).unwrap_or(i64::MAX))
    }

    async fn revoke_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<Invitation> {
        let mut inner = self.inner.lock();
        let Some((row, _)) = inner.invitations.iter_mut().find(|(row, _)| {
            row.team_id == team
                && row.id == id
                && row.accepted_at.is_none()
                && row.revoked_at.is_none()
        }) else {
            return missing();
        };
        row.revoked_at = Some(at);
        Ok(row.clone())
    }

    async fn reissue_invitation(
        &self,
        team: TeamId,
        id: Uuid,
        digest: &[u8],
        expires_at: DateTime<Utc>,
        at: DateTime<Utc>,
    ) -> Result<Invitation> {
        let mut inner = self.inner.lock();
        let Some((row, hash)) = inner.invitations.iter_mut().find(|(row, _)| {
            row.team_id == team
                && row.id == id
                && row.accepted_at.is_none()
                && row.revoked_at.is_none()
        }) else {
            return missing();
        };
        *hash = digest.to_vec();
        row.expires_at = expires_at;
        row.last_sent_at = at;
        Ok(row.clone())
    }

    async fn accept_invitation(
        &self,
        team: TeamId,
        invitation: Uuid,
        member_id: Uuid,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<TeamMember> {
        let mut inner = self.inner.lock();
        if inner
            .members
            .iter()
            .any(|row| row.team_id == team && row.user_id == user)
        {
            return Err(DbError::Conflict {
                constraint: "team_members_unique".to_owned(),
            });
        }
        let Some((row, _)) = inner
            .invitations
            .iter_mut()
            .find(|(row, _)| row.team_id == team && row.id == invitation && row.is_open(at))
        else {
            return missing();
        };
        row.accepted_at = Some(at);
        let member = TeamMember {
            id: member_id,
            team_id: team,
            user_id: user,
            role: row.role,
            invited_by: row.invited_by,
            invited_at: Some(row.created_at),
            accepted_at: Some(at),
            workspace_ids: row.workspace_ids.clone(),
            created_at: at,
        };
        inner.members.push(member.clone());
        Ok(member)
    }

    async fn set_member_access(
        &self,
        team: TeamId,
        user: UserId,
        workspaces: Option<Vec<WorkspaceId>>,
    ) -> Result<TeamMember> {
        let mut inner = self.inner.lock();
        let Some(member) = inner
            .members
            .iter_mut()
            .find(|row| row.team_id == team && row.user_id == user)
        else {
            return missing();
        };
        member.workspace_ids = workspaces;
        Ok(member.clone())
    }

    async fn brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<StoredBrandKit>> {
        let inner = self.inner.lock();
        Ok(inner
            .brand_kits
            .iter()
            .find(|row| row.team_id == team && row.workspace_id == workspace)
            .cloned())
    }

    async fn save_brand_kit(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        fields: BrandKitFields,
    ) -> Result<StoredBrandKit> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        // The composite foreign key: the workspace must be this team's.
        if !inner
            .workspaces
            .iter()
            .any(|row| row.team_id == team && row.id == workspace)
        {
            return Err(DbError::Conflict {
                constraint: "brand_kits_workspace_fk".to_owned(),
            });
        }
        let created_at = inner
            .brand_kits
            .iter()
            .find(|row| row.workspace_id == workspace)
            .map_or(now, |row| row.created_at);
        inner.brand_kits.retain(|row| row.workspace_id != workspace);
        let row = StoredBrandKit {
            workspace_id: workspace,
            team_id: team,
            logo_asset_id: fields.logo_asset_id,
            primary_color: fields.primary_color,
            secondary_color: fields.secondary_color,
            text_color: fields.text_color,
            font: fields.font,
            caption_preset: fields.caption_preset,
            caption_fill: fields.caption_fill,
            caption_stroke: fields.caption_stroke,
            caption_highlight: fields.caption_highlight,
            caption_position: fields.caption_position,
            voice_id: fields.voice_id,
            outro_text: fields.outro_text,
            outro_logo: fields.outro_logo,
            watermark: fields.watermark,
            created_at,
            updated_at: now,
        };
        inner.brand_kits.push(row.clone());
        Ok(row)
    }

    async fn delete_brand_kit(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.brand_kits.len();
        inner
            .brand_kits
            .retain(|row| !(row.team_id == team && row.workspace_id == workspace));
        Ok(inner.brand_kits.len() != before)
    }

    async fn branding(&self, team: TeamId) -> Result<Option<TeamBranding>> {
        let inner = self.inner.lock();
        Ok(inner
            .branding
            .iter()
            .find(|row| row.team_id == team)
            .cloned())
    }

    async fn save_branding(&self, team: TeamId, fields: BrandingFields) -> Result<TeamBranding> {
        let row = TeamBranding {
            team_id: team,
            enabled: fields.enabled,
            display_name: fields.display_name,
            logo_url: fields.logo_url,
            accent_color: fields.accent_color,
            support_email: fields.support_email,
            custom_subdomain: fields.custom_subdomain,
            updated_at: self.clock.now(),
        };
        self.put_branding(row.clone());
        Ok(row)
    }

    async fn comments(
        &self,
        team: TeamId,
        subject_type: SubjectType,
        subject_id: Uuid,
    ) -> Result<Vec<Comment>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Comment> = inner
            .comments
            .iter()
            .filter(|row| {
                row.team_id == team
                    && row.subject_type == subject_type
                    && row.subject_id == subject_id
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        rows.truncate(usize::try_from(looptake_db::comments::THREAD_LIMIT).unwrap_or(500));
        Ok(rows)
    }

    async fn comment(&self, team: TeamId, id: Uuid) -> Result<Comment> {
        let inner = self.inner.lock();
        inner
            .comments
            .iter()
            .find(|row| row.team_id == team && row.id == id)
            .cloned()
            .map_or_else(missing, Ok)
    }

    async fn create_comment(&self, team: TeamId, new: NewComment) -> Result<Comment> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if new.body.trim().is_empty() || new.author_name.trim().is_empty() {
            return Err(DbError::InvalidRow {
                detail: "a comment needs a body and an author".to_owned(),
            });
        }
        let row = Comment {
            id: new.id,
            team_id: team,
            workspace_id: new.workspace_id,
            subject_type: new.subject_type,
            subject_id: new.subject_id,
            parent_id: new.parent_id,
            author_user_id: new.author_user_id,
            author_name: new.author_name,
            author_kind: new.author_kind,
            body: new.body,
            deleted_at: None,
            created_at: now,
        };
        inner.comments.push(row.clone());
        Ok(row)
    }

    async fn delete_comment(&self, team: TeamId, id: Uuid, at: DateTime<Utc>) -> Result<Comment> {
        let mut inner = self.inner.lock();
        let Some(row) = inner
            .comments
            .iter_mut()
            .find(|row| row.team_id == team && row.id == id && row.deleted_at.is_none())
        else {
            return missing();
        };
        row.deleted_at = Some(at);
        "[deleted]".clone_into(&mut row.body);
        Ok(row.clone())
    }

    async fn notification_preferences(&self, team: TeamId, user: UserId) -> Result<Preferences> {
        let inner = self.inner.lock();
        Ok(inner
            .notification_prefs
            .get(&(team, user))
            .copied()
            .unwrap_or_default())
    }

    async fn save_notification_preferences(
        &self,
        team: TeamId,
        user: UserId,
        preferences: Preferences,
    ) -> Result<Preferences> {
        self.inner
            .lock()
            .notification_prefs
            .insert((team, user), preferences);
        Ok(preferences)
    }

    async fn notification_recipients(&self, team: TeamId) -> Result<Vec<Recipient>> {
        let inner = self.inner.lock();
        let mut members: Vec<&TeamMember> = inner
            .members
            .iter()
            .filter(|row| row.team_id == team && row.accepted_at.is_some())
            .collect();
        members.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        Ok(members
            .into_iter()
            .filter_map(|member| {
                let user = inner
                    .users
                    .iter()
                    .find(|user| user.id == member.user_id && user.deleted_at.is_none())?;
                Some(Recipient {
                    user_id: member.user_id,
                    email: user.email.clone(),
                    name: user.display_name.clone(),
                    role: member.role,
                    workspace_ids: member.workspace_ids.clone(),
                    preferences: inner
                        .notification_prefs
                        .get(&(team, member.user_id))
                        .copied()
                        .unwrap_or_default(),
                })
            })
            .take(looptake_db::teams::members::MEMBERSHIP_LIMIT)
            .collect())
    }
}
