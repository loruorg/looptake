//! The [`Store`](super::Store) over `looptake-db`.
//!
//! Every method is one transaction: [`looptake_db::TeamScope`] is a transaction with
//! `SET LOCAL looptake.team_id` applied, and the only thing repository functions accept. So a
//! multi-step use case such as `start_studio` rolls back whole on failure. No SQL lives here: every
//! query is a `looptake-db` function, enforced because `TeamScope::conn` is not public.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use looptake_core::Clock as _;
use looptake_core::{
    AccountId, AccountStatus, ApiKeyId, AssetId, AutomationId, AutomationStatus, ContentId,
    GenerationId, GenerationStatus, InfluencerId, JobId, Platform, PostId, PostStatus, Quota,
    TeamId, TrendKind, UserId, VideoId, WorkspaceId,
};
use looptake_db::{Db, MAX_PAGE_SIZE, Page, Paginated, TeamScope};
use uuid::Uuid;

mod billing;
mod collab;
mod elements;
mod lab;
mod oauth;
mod productions;
mod providers;
mod share;
mod vicevox;

use super::{
    AssetFilter, CancelOutcome, InfluencerReservation, KeyState, MAX_AUTOMATION_SCAN, NewTenant,
    PerformanceQuery, PostFilter, Reservation, Result, StudioReservation, Tenant, VideoReservation,
    page_of,
};

/// The most consent records one read returns. Not paged, so a reader sees the whole history.
const CONSENT_HISTORY_LIMIT: i64 = 100;

/// The production store.
#[derive(Clone)]
pub struct PgStore {
    db: Db,
    /// The injected clock, for the columns a caller stamps rather than the database.
    clock: std::sync::Arc<dyn looptake_core::Clock>,
}

impl std::fmt::Debug for PgStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgStore")
    }
}

impl PgStore {
    #[must_use]
    pub fn new(db: Db, clock: std::sync::Arc<dyn looptake_core::Clock>) -> Self {
        Self { db, clock }
    }

    /// The pool, for the readiness probe.
    #[must_use]
    pub const fn db(&self) -> &Db {
        &self.db
    }
}

/// Take a reservation inside an open transaction, under the team's row lock.
///
/// `looptake_db::usage::reserve` raises the 402 [`looptake_core::OverLimit`]. A reservation of
/// nothing writes nothing.
async fn reserve(
    scope: &mut TeamScope<'_>,
    reservation: &Reservation,
    workspace: WorkspaceId,
    model: Option<&str>,
    at: chrono::DateTime<chrono::Utc>,
) -> Result<()> {
    if reservation.micros == 0 && reservation.lane.counts() {
        return Ok(());
    }
    let mut usage = looptake_db::usage::NewUsage::new(
        reservation.entry_id,
        reservation.kind,
        reservation.lane,
        reservation.micros,
        Some(reservation.ref_id),
        reservation.ref_kind,
    )
    .with_workspace(workspace);
    usage.model = model.map(str::to_owned);
    looptake_db::usage::reserve(scope, &reservation.terms, &usage, at)
        .await
        .map(|_| ())
}

/// Read every post an automation produced, up to [`MAX_AUTOMATION_SCAN`].
///
/// The schema filters by automation *or* by status, never both, so a filtered read is assembled
/// here, with a fixed ceiling.
async fn scan_automation_posts(
    scope: &mut TeamScope<'_>,
    id: AutomationId,
) -> Result<Vec<looptake_db::posts::Post>> {
    let mut all = Vec::new();
    let mut number = 1_u32;
    loop {
        let page = Page::new(Some(number), Some(MAX_PAGE_SIZE));
        let chunk = looptake_db::posts::list_for_automation(scope, id, page).await?;
        let received = chunk.items.len();
        all.extend(chunk.items);
        if received < MAX_PAGE_SIZE as usize || all.len() >= MAX_AUTOMATION_SCAN {
            break;
        }
        number += 1;
    }
    all.truncate(MAX_AUTOMATION_SCAN);
    Ok(all)
}

// ─────────────────────────────── identity ───────────────────────────────

#[async_trait::async_trait]
impl super::IdentityStore for PgStore {
    async fn authenticate_key(
        &self,
        key_hash: &[u8],
    ) -> Result<Option<looptake_db::api_keys::AuthenticatedKey>> {
        // Unscoped: resolving the key is how the tenant is discovered.
        looptake_db::api_keys::authenticate(self.db.unscoped(), key_hash).await
    }

    async fn touch_key(&self, id: ApiKeyId, at: DateTime<Utc>) -> Result<()> {
        looptake_db::api_keys::touch(self.db.unscoped(), id, at).await
    }

    async fn create_api_key(
        &self,
        team: TeamId,
        new: looptake_db::api_keys::NewApiKey,
    ) -> Result<looptake_db::api_keys::ApiKeyRecord> {
        let mut scope = self.db.scope(team).await?;
        let record = looptake_db::api_keys::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(record)
    }

    async fn list_api_keys(
        &self,
        team: TeamId,
    ) -> Result<Vec<looptake_db::api_keys::ApiKeyRecord>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::api_keys::list(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn revoke_api_key(&self, team: TeamId, id: ApiKeyId, at: DateTime<Utc>) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let revoked = looptake_db::api_keys::revoke(&mut scope, id, at).await?;
        scope.commit().await?;
        Ok(revoked)
    }

    async fn rename_api_key(
        &self,
        team: TeamId,
        id: ApiKeyId,
        name: &str,
    ) -> Result<Option<looptake_db::api_keys::ApiKeyRecord>> {
        let mut scope = self.db.scope(team).await?;
        // Both statements in one transaction, so the row returned is the row written.
        if !looptake_db::api_keys::rename(&mut scope, id, name).await? {
            return Ok(None);
        }
        let record = looptake_db::api_keys::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(Some(record))
    }

    async fn find_user_by_email(&self, email: &str) -> Result<Option<looptake_db::users::User>> {
        looptake_db::users::find_by_email(self.db.unscoped(), email).await
    }

    async fn find_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>> {
        looptake_db::users::find_by_id(self.db.unscoped(), id).await
    }

    /// Create the account.
    ///
    /// `users` is not tenant-scoped, so the user row is written first on its own; the team,
    /// membership and workspace follow in one transaction. A failure between them leaves a
    /// user with no membership, which sign-in treats as a credential failure.
    async fn create_tenant(&self, new: NewTenant) -> Result<Tenant> {
        let user = looptake_db::users::create(self.db.unscoped(), &new.user).await?;

        let mut scope = self.db.scope_as(new.team_id, user.id).await?;
        let team = looptake_db::teams::create(
            &mut scope,
            &looptake_db::teams::NewTeam {
                id: new.team_id,
                name: new.team_name,
                slug: new.team_slug,
            },
        )
        .await?;
        looptake_db::teams::members::add(
            &mut scope,
            new.membership_id,
            user.id,
            looptake_db::teams::members::Role::Owner,
            None,
            None,
            Some(team.created_at),
            None,
        )
        .await?;
        let workspace = match new.workspace {
            Some(spec) => Some(looptake_db::workspaces::create(&mut scope, &spec).await?),
            None => None,
        };

        scope.commit().await?;

        // The landing team is a preference, not a permission, and a failure to record it must not
        // fail the sign-up: the session already carries the team.
        let _ = looptake_db::users::set_last_team(self.db.unscoped(), user.id, Some(team.id)).await;

        Ok(Tenant {
            user,
            team,
            workspace,
        })
    }

    async fn record_login(&self, id: UserId, at: DateTime<Utc>) -> Result<()> {
        looptake_db::users::record_login(self.db.unscoped(), id, at)
            .await
            .map(|_| ())
    }

    /// Revoke first, then set (see the trait). Two calls, not one transaction: `Unscoped` borrows
    /// the pool and has no transaction.
    async fn change_password(
        &self,
        id: UserId,
        password_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        let revoked =
            looptake_db::sessions::revoke_all_for_user(self.db.unscoped(), id, at).await?;
        // `set_password` answers `false` for a closed account; report it as not found, not as a
        // change that did not happen.
        if !looptake_db::users::set_password(self.db.unscoped(), id, password_hash).await? {
            return Err(looptake_db::DbError::NotFound);
        }
        Ok(revoked)
    }

    async fn user_sessions(
        &self,
        id: UserId,
        current: Uuid,
    ) -> Result<Vec<looptake_db::sessions::Session>> {
        looptake_db::sessions::list_for_user(self.db.unscoped(), id, current).await
    }

    async fn count_live_other_sessions(
        &self,
        id: UserId,
        keep: Uuid,
        now: DateTime<Utc>,
    ) -> Result<i64> {
        looptake_db::sessions::count_live_others(self.db.unscoped(), id, keep, now).await
    }

    async fn revoke_other_sessions(
        &self,
        id: UserId,
        keep: Uuid,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        looptake_db::sessions::revoke_others_for_user(self.db.unscoped(), id, keep, at).await
    }

    async fn start_totp(&self, id: UserId, sealed_secret: &[u8]) -> Result<bool> {
        looptake_db::users::start_totp_enrolment(self.db.unscoped(), id, sealed_secret).await
    }

    async fn confirm_totp(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        code_hashes: &[(Uuid, String)],
    ) -> Result<()> {
        looptake_db::users::confirm_totp(self.db.unscoped(), id, at).await?;
        looptake_db::users::replace_recovery_codes(self.db.unscoped(), id, code_hashes).await
    }

    async fn redeem_recovery_code(
        &self,
        id: UserId,
        code_hash: &str,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        looptake_db::users::redeem_recovery_code(self.db.unscoped(), id, code_hash, at).await
    }

    async fn recovery_codes_remaining(&self, id: UserId) -> Result<i64> {
        looptake_db::users::count_recovery_codes(self.db.unscoped(), id).await
    }

    /// Clear the secret, then drop the codes that only made sense beside it.
    ///
    /// In this order, a failure between them leaves codes that redeem nowhere. The other order
    /// would leave a factor with no recovery codes: a lockout.
    async fn disable_totp(&self, id: UserId) -> Result<bool> {
        if !looptake_db::users::disable_totp(self.db.unscoped(), id).await? {
            return Ok(false);
        }
        looptake_db::users::replace_recovery_codes(self.db.unscoped(), id, &[]).await?;
        Ok(true)
    }

    async fn set_profile(
        &self,
        id: UserId,
        display_name: Option<&str>,
        avatar_url: Option<&str>,
    ) -> Result<bool> {
        looptake_db::users::set_profile(self.db.unscoped(), id, display_name, avatar_url).await
    }

    /// Redact the row, then drop the codes that name it.
    ///
    /// `soft_delete` carries the once-only predicate, so it decides first and a repeat deletes
    /// nothing. Codes left by a failure between the two are harmless.
    async fn close_account(&self, id: UserId, at: DateTime<Utc>) -> Result<bool> {
        if !looptake_db::users::soft_delete(self.db.unscoped(), id, at).await? {
            return Ok(false);
        }
        looptake_db::users::replace_recovery_codes(self.db.unscoped(), id, &[]).await?;
        Ok(true)
    }

    async fn create_session(
        &self,
        new: looptake_db::sessions::NewSession,
    ) -> Result<looptake_db::sessions::Session> {
        looptake_db::sessions::create(self.db.unscoped(), &new).await
    }

    async fn find_session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::sessions::Session>> {
        looptake_db::sessions::find_live(self.db.unscoped(), token_hash, now).await
    }

    async fn touch_session(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        looptake_db::sessions::touch(self.db.unscoped(), id, now, expires_at)
            .await
            .map(|_| ())
    }

    async fn revoke_session(&self, id: Uuid, at: DateTime<Utc>) -> Result<()> {
        looptake_db::sessions::revoke(self.db.unscoped(), id, at)
            .await
            .map(|_| ())
    }

    async fn memberships(
        &self,
        user: UserId,
    ) -> Result<Vec<looptake_db::teams::members::TeamMember>> {
        // Unscoped: the caller is authenticated and the rows are their own memberships, admitted
        // by the policy in `0042_own_memberships.sql`.
        looptake_db::teams::members::for_user(self.db.unscoped(), user).await
    }

    async fn switch_team(&self, session: Uuid, user: UserId, team: TeamId) -> Result<bool> {
        let moved =
            looptake_db::sessions::switch_team(self.db.unscoped(), session, Some(team)).await?;
        if !moved {
            // The session went away; do not record a landing team for a request that failed.
            return Ok(false);
        }
        // A preference: its failure must not fail the switch, which the session already carries.
        let _ = looptake_db::users::set_last_team(self.db.unscoped(), user, Some(team)).await;
        Ok(true)
    }
}

// ─────────────────────────────── tenancy ───────────────────────────────

#[async_trait::async_trait]
impl super::TenantStore for PgStore {
    async fn team(&self, team: TeamId) -> Result<looptake_db::teams::Team> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::fetch(&mut scope).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn rename_team(
        &self,
        team: TeamId,
        name: &str,
        slug: &str,
    ) -> Result<looptake_db::teams::Team> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::rename(&mut scope, name, slug).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn members(
        &self,
        team: TeamId,
    ) -> Result<
        Vec<(
            looptake_db::teams::members::TeamMember,
            Option<looptake_db::users::User>,
        )>,
    > {
        let mut scope = self.db.scope(team).await?;
        let members = looptake_db::teams::members::list(&mut scope).await?;
        scope.commit().await?;

        // `users` is not tenant-scoped, so user rows are point lookups outside the transaction.
        let mut out = Vec::with_capacity(members.len());
        for member in members {
            let user = looptake_db::users::find_by_id(self.db.unscoped(), member.user_id).await?;
            out.push((member, user));
        }
        Ok(out)
    }

    async fn membership(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<Option<looptake_db::teams::members::TeamMember>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::members::find(&mut scope, user).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn accept_membership(
        &self,
        team: TeamId,
        user: UserId,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let accepted = looptake_db::teams::members::accept(&mut scope, user, at).await?;
        scope.commit().await?;
        Ok(accepted)
    }

    async fn add_member(
        &self,
        team: TeamId,
        id: Uuid,
        user: UserId,
        role: looptake_db::teams::members::Role,
        invited_by: Option<UserId>,
        invited_at: DateTime<Utc>,
    ) -> Result<looptake_db::teams::members::TeamMember> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::members::add(
            &mut scope,
            id,
            user,
            role,
            invited_by,
            Some(invited_at),
            None,
            None,
        )
        .await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn set_member_role(
        &self,
        team: TeamId,
        user: UserId,
        role: looptake_db::teams::members::Role,
    ) -> Result<looptake_db::teams::members::TeamMember> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::teams::members::set_role(&mut scope, user, role).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::teams::members::remove(&mut scope, user).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn owner_count(&self, team: TeamId) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::teams::members::owner_count(&mut scope).await?;
        scope.commit().await?;
        Ok(count)
    }

    /// Every workspace, archived ones included, which is what makes the archive reversible.
    ///
    /// Every row carries `archivedAt`; the cap uses `count_active` instead.
    async fn workspaces(&self, team: TeamId) -> Result<Vec<looptake_db::workspaces::Workspace>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::workspaces::list(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn default_workspace(
        &self,
        team: TeamId,
    ) -> Result<Option<looptake_db::workspaces::Workspace>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::find_default(&mut scope).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_workspace(
        &self,
        team: TeamId,
        new: looptake_db::workspaces::NewWorkspace,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn count_workspaces(&self, team: TeamId) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::workspaces::count_active(&mut scope).await?;
        scope.commit().await?;
        Ok(count)
    }

    async fn workspace_by_slug(
        &self,
        team: TeamId,
        slug: &str,
    ) -> Result<Option<looptake_db::workspaces::Workspace>> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::find_by_slug(&mut scope, slug).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn update_workspace(
        &self,
        team: TeamId,
        id: WorkspaceId,
        patch: looptake_db::workspaces::WorkspacePatch,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::update(&mut scope, id, &patch).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn archive_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::archive(&mut scope, workspace, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn restore_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::restore(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(row)
    }

    /// `set_default` clears the old default before setting the new one, so a miss returns
    /// `NotFound` with the clear applied. The `?` drops `scope` uncommitted, which rolls it back.
    async fn set_default_workspace(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::workspaces::set_default(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(row)
    }

    /// Both counts in one scope, from the two `list` functions that already own these predicates.
    ///
    /// `Page::of(1)` because only `total` is read.
    async fn withheld_by_archiving(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<super::WithheldWork> {
        let mut scope = self.db.scope(team).await?;
        let posts = looptake_db::posts::list(
            &mut scope,
            workspace,
            Some(looptake_core::PostStatus::Scheduled),
            None,
            None,
            None,
            None,
            looptake_db::Page::of(1),
        )
        .await?;
        let automations = looptake_db::automations::list(
            &mut scope,
            workspace,
            Some(looptake_core::AutomationStatus::Launched),
            looptake_db::Page::of(1),
        )
        .await?;
        scope.commit().await?;
        Ok(super::WithheldWork {
            scheduled_posts: posts.total,
            launched_automations: automations.total,
        })
    }

    async fn set_workspace_approval(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        required: bool,
    ) -> Result<looptake_db::workspaces::Workspace> {
        let mut scope = self.db.scope(team).await?;
        let row =
            looptake_db::workspaces::set_approval_required(&mut scope, workspace, required).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn brand_context(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Option<looptake_db::brand::StoredBrandContext>> {
        let mut scope = self.db.scope(team).await?;
        // The workspace read is what enforces tenancy: row-level security answers "no rows" for
        // another team's id, and `fetch` turns that into a not-found before the brand read runs.
        looptake_db::workspaces::fetch(&mut scope, workspace).await?;
        let row = looptake_db::brand::find(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_brand_context(&self, team: TeamId, workspace: WorkspaceId) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        // The workspace read first, as in `brand_context`, so another team's id is a not-found.
        looptake_db::workspaces::fetch(&mut scope, workspace).await?;
        let deleted = looptake_db::brand::delete(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(deleted)
    }

    async fn audit(
        &self,
        team: TeamId,
        filter: &super::AuditFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::audit::AuditEntry>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::audit::list(
            &mut scope,
            filter.action.as_deref(),
            filter.actor_id,
            filter.from,
            filter.to,
            page,
        )
        .await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn audit_for_target(
        &self,
        team: TeamId,
        target_type: &str,
        target_id: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::audit::AuditEntry>> {
        let mut scope = self.db.scope(team).await?;
        let rows =
            looptake_db::audit::for_target(&mut scope, target_type, target_id, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }
}

// ─────────────────────────────── catalogue ───────────────────────────────

#[async_trait::async_trait]
impl super::CatalogStore for PgStore {
    async fn accounts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<AccountStatus>,
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::accounts::list(&mut scope, workspace, status).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn accounts_by_id(
        &self,
        team: TeamId,
        ids: &[AccountId],
    ) -> Result<Vec<looptake_db::accounts::SocialAccount>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::accounts::fetch_many(&mut scope, ids).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn connect_account(
        &self,
        team: TeamId,
        new: looptake_db::accounts::NewAccount,
        cap: looptake_core::Quota,
    ) -> Result<looptake_db::accounts::SocialAccount> {
        let mut scope = self.db.scope(team).await?;
        // The cap is checked in the insert's transaction, so concurrent connects cannot exceed it.
        let row = looptake_db::accounts::connect(&mut scope, &new, cap).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn revoke_account(&self, team: TeamId, id: AccountId) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        // One statement, from any state: it clears the credential columns with the status. See
        // `looptake_db::accounts::disconnect`.
        looptake_db::accounts::disconnect(&mut scope, id).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn count_connected(&self, team: TeamId) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::accounts::count_connected(&mut scope).await?;
        scope.commit().await?;
        Ok(count)
    }

    async fn assets(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: AssetFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::assets::Asset>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::assets::list(&mut scope, workspace, &filter, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn create_asset(
        &self,
        team: TeamId,
        new: looptake_db::assets::NewAsset,
    ) -> Result<looptake_db::assets::Asset> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::assets::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn refresh_asset_url(
        &self,
        team: TeamId,
        id: AssetId,
        url: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        // A `false` (the statement's guard refused) is ignored: failing a whole listing over one
        // row would be worse.
        looptake_db::assets::refresh_url(&mut scope, id, url, expires_at).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn update_asset(
        &self,
        team: TeamId,
        id: AssetId,
        edit: &crate::store::AssetEdit,
    ) -> Result<looptake_db::assets::Asset> {
        let mut scope = self.db.scope(team).await?;
        // One scope, so both statements land or neither does.
        let before = looptake_db::assets::fetch(&mut scope, id).await?;
        if edit.touches_label() {
            // `rename` writes both columns, so the unmentioned one is read back off the row.
            let name = edit.name.clone().unwrap_or(before.name);
            let category = match &edit.category {
                Some(value) => value.clone(),
                None => before.category,
            };
            looptake_db::assets::rename(&mut scope, id, &name, category.as_deref()).await?;
        }
        if let Some(enabled) = edit.turbo_enabled {
            looptake_db::assets::set_turbo(&mut scope, id, enabled).await?;
        }
        if let Some(liked) = edit.liked {
            looptake_db::assets::set_liked(&mut scope, id, liked).await?;
        }
        // Read back in the same transaction; `updated_at` is set by a trigger.
        let after = looptake_db::assets::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(after)
    }

    async fn asset(&self, team: TeamId, id: AssetId) -> Result<looptake_db::assets::Asset> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::assets::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_asset(&self, team: TeamId, id: AssetId) -> Result<crate::store::DeletedAsset> {
        let mut scope = self.db.scope(team).await?;
        // Read the row first: the object prefix needs its workspace. `fetch` is also the 404.
        let row = looptake_db::assets::fetch(&mut scope, id).await?;
        let storage_key = looptake_db::assets::delete(&mut scope, id).await?;
        scope.commit().await?;
        Ok(crate::store::DeletedAsset {
            workspace_id: row.workspace_id,
            storage_key,
        })
    }

    async fn influencers(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        niche: Option<&str>,
        search: Option<&str>,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::Influencer>> {
        let mut scope = self.db.scope(team).await?;
        let rows =
            looptake_db::influencers::list(&mut scope, workspace, niche, search, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
    ) -> Result<looptake_db::influencers::Influencer> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::influencers::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_influencer(
        &self,
        team: TeamId,
        reservation: InfluencerReservation,
    ) -> Result<looptake_db::influencers::Influencer> {
        let mut scope = self.db.scope(team).await?;
        // Debit first: its failure returns before any row is written, so a 402 charged nothing.
        reserve(
            &mut scope,
            &reservation.reservation,
            reservation.influencer.workspace_id,
            None,
            self.clock.now(),
        )
        .await?;

        // Re-check the cap after the debit, which holds the team's row lock, so concurrent
        // creates see each other. A refusal rolls the debit back. See `InfluencerReservation::cap`.
        if let Some(limit) = reservation.cap.limit() {
            let held = looptake_db::influencers::count_held(
                &mut scope,
                reservation.influencer.workspace_id,
            )
            .await?;
            if held >= i64::from(limit) {
                return Err(looptake_db::DbError::QuotaExhausted {
                    metric: "influencers",
                });
            }
        }

        let row = looptake_db::influencers::create(&mut scope, &reservation.influencer).await?;
        // After the row (foreign key), in the same transaction: a real likeness is never visible
        // without its attestation.
        if let Some(consent) = &reservation.consent {
            looptake_db::influencers::consent::record(&mut scope, consent).await?;
        }
        looptake_db::audit::record(&mut scope, &reservation.audit).await?;
        looptake_db::jobs::enqueue(&mut scope, &reservation.job).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_influencer(
        &self,
        team: TeamId,
        id: InfluencerId,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::Deleted> {
        let mut scope = self.db.scope(team).await?;
        let deleted = looptake_db::influencers::delete(&mut scope, id).await?;
        // The counts are only readable inside this transaction, before the cascade. `delete` runs
        // first so a `NotFound` rolls back rather than logging a deletion that never happened.
        looptake_db::audit::record(&mut scope, &super::deletion_metadata(audit, deleted)).await?;
        scope.commit().await?;
        Ok(deleted)
    }

    async fn record_consent(
        &self,
        team: TeamId,
        record: looptake_db::influencers::consent::NewConsentRecord,
        audit: looptake_db::audit::NewAuditEntry,
    ) -> Result<looptake_db::influencers::consent::ConsentRecord> {
        let mut scope = self.db.scope(team).await?;
        // Read the likeness first, so another team's is a not-found before any write.
        likeness_exists(&mut scope, record.target).await?;
        let row = looptake_db::influencers::consent::record(&mut scope, &record).await?;
        looptake_db::audit::record(&mut scope, &audit).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn consent_history(
        &self,
        team: TeamId,
        target: looptake_db::influencers::consent::ConsentTarget,
    ) -> Result<Vec<looptake_db::influencers::consent::ConsentRecord>> {
        let mut scope = self.db.scope(team).await?;
        likeness_exists(&mut scope, target).await?;
        let rows =
            looptake_db::influencers::consent::history(&mut scope, target, CONSENT_HISTORY_LIMIT)
                .await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn influencer_videos(
        &self,
        team: TeamId,
        influencer: InfluencerId,
        page: Page,
    ) -> Result<Paginated<looptake_db::influencers::InfluencerVideo>> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::influencers::fetch(&mut scope, influencer).await?;
        let rows = looptake_db::influencers::list_videos(&mut scope, influencer, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn video(
        &self,
        team: TeamId,
        id: VideoId,
    ) -> Result<looptake_db::influencers::InfluencerVideo> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::influencers::fetch_video(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_video(
        &self,
        team: TeamId,
        reservation: VideoReservation,
    ) -> Result<looptake_db::influencers::InfluencerVideo> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::influencers::fetch(&mut scope, reservation.video.influencer_id).await?;
        reserve(
            &mut scope,
            &reservation.reservation,
            reservation.video.workspace_id,
            None,
            self.clock.now(),
        )
        .await?;
        let row = looptake_db::influencers::create_video(&mut scope, &reservation.video).await?;
        looptake_db::jobs::enqueue(&mut scope, &reservation.job).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn trends(
        &self,
        platform: Option<Platform>,
        kind: Option<TrendKind>,
        page: Page,
    ) -> Result<Paginated<looptake_db::trends::Observation>> {
        // Unscoped: the trend library is the same feed for every team, and there is no tenant
        // column for a policy to key off.
        looptake_db::trends::list(self.db.unscoped(), platform, kind, None, page).await
    }
}

// ─────────────────────────────── content ───────────────────────────────

#[async_trait::async_trait]
impl super::ContentStore for PgStore {
    async fn create_generations(
        &self,
        team: TeamId,
        batch: Vec<looptake_db::generations::NewGeneration>,
    ) -> Result<Vec<looptake_db::generations::Generation>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::generations::create_many(&mut scope, &batch).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn generations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        status: Option<GenerationStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::generations::Generation>> {
        let mut scope = self.db.scope(team).await?;
        // No format filter: the API publishes none for this endpoint.
        let rows =
            looptake_db::generations::list(&mut scope, workspace, status, None, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn generation(
        &self,
        team: TeamId,
        id: GenerationId,
    ) -> Result<looptake_db::generations::Generation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::generations::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn accept_generation(
        &self,
        team: TeamId,
        id: GenerationId,
        content_id: ContentId,
    ) -> Result<looptake_db::content::Content> {
        let mut scope = self.db.scope(team).await?;
        let generation = looptake_db::generations::fetch(&mut scope, id).await?;

        // Accepting twice returns the first piece: a second would mean a second render and charge.
        if let Some(existing) = generation.content_id {
            let content = looptake_db::content::fetch(&mut scope, existing).await?;
            scope.commit().await?;
            return Ok(content);
        }

        let content = looptake_db::content::create(
            &mut scope,
            &looptake_db::content::NewContent {
                id: content_id,
                workspace_id: generation.workspace_id,
                generation_id: Some(generation.id),
                format: generation.format,
                deck: generation.deck.clone(),
                usage_micros: 0,
            },
        )
        .await?;
        looptake_db::generations::accept(&mut scope, id, content_id).await?;
        scope.commit().await?;
        Ok(content)
    }

    async fn content(&self, team: TeamId, id: ContentId) -> Result<looptake_db::content::Content> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::content::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_media_content(
        &self,
        team: TeamId,
        id: ContentId,
        workspace: WorkspaceId,
        format: looptake_core::Format,
    ) -> Result<looptake_db::content::Content> {
        let mut scope = self.db.scope(team).await?;
        // Left `pending` (the default): the queued `media.ingest` job fetches the media and marks
        // the row ready.
        let content = looptake_db::content::create(
            &mut scope,
            &looptake_db::content::NewContent {
                id,
                workspace_id: workspace,
                generation_id: None,
                format,
                deck: None,
                usage_micros: 0,
            },
        )
        .await?;
        scope.commit().await?;
        Ok(content)
    }

    async fn start_studio(
        &self,
        team: TeamId,
        reservation: StudioReservation,
    ) -> Result<looptake_db::content::Content> {
        let mut scope = self.db.scope(team).await?;
        reserve(
            &mut scope,
            &reservation.reservation,
            reservation.workspace_id,
            None,
            self.clock.now(),
        )
        .await?;
        let content = looptake_db::content::create(
            &mut scope,
            &looptake_db::content::NewContent {
                id: reservation.content_id,
                workspace_id: reservation.workspace_id,
                generation_id: None,
                format: reservation.format,
                deck: None,
                usage_micros: reservation.reservation.micros,
            },
        )
        .await?;
        looptake_db::content::create_studio_render(
            &mut scope,
            &looptake_db::content::NewStudioRender {
                id: reservation.studio_id,
                workspace_id: reservation.workspace_id,
                content_id: reservation.content_id,
                kind: reservation.kind,
                request: reservation.request,
                influencer_id: reservation.influencer_id,
                name: reservation.name,
                usage_micros: reservation.reservation.micros,
            },
        )
        .await?;
        looptake_db::jobs::enqueue(&mut scope, &reservation.job).await?;
        scope.commit().await?;
        Ok(content)
    }

    async fn start_creation(
        &self,
        team: TeamId,
        reservation: super::CreationReservation,
    ) -> Result<looptake_db::creations::Creation> {
        let mut scope = self.db.scope(team).await?;
        if let Some(spend) = &reservation.reservation {
            reserve(
                &mut scope,
                spend,
                reservation.creation.workspace_id,
                None,
                self.clock.now(),
            )
            .await?;
        }
        let row = looptake_db::creations::create(&mut scope, &reservation.creation).await?;
        looptake_db::jobs::enqueue(&mut scope, &reservation.job).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn creation(
        &self,
        team: TeamId,
        id: uuid::Uuid,
    ) -> Result<looptake_db::creations::Creation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::creations::get(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn start_creations(
        &self,
        team: TeamId,
        reservations: Vec<super::CreationReservation>,
    ) -> Result<Vec<looptake_db::creations::Creation>> {
        let mut scope = self.db.scope(team).await?;
        let now = self.clock.now();
        let mut rows = Vec::with_capacity(reservations.len());
        for reservation in &reservations {
            if let Some(spend) = &reservation.reservation {
                reserve(
                    &mut scope,
                    spend,
                    reservation.creation.workspace_id,
                    None,
                    now,
                )
                .await?;
            }
            rows.push(looptake_db::creations::create(&mut scope, &reservation.creation).await?);
            looptake_db::jobs::enqueue(&mut scope, &reservation.job).await?;
        }
        scope.commit().await?;
        Ok(rows)
    }

    async fn creation_batch(
        &self,
        team: TeamId,
        batch: uuid::Uuid,
    ) -> Result<Vec<looptake_db::creations::Creation>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::creations::batch(&mut scope, batch).await?;
        scope.commit().await?;
        Ok(rows)
    }
}

// ─────────────────────────────── schedule ───────────────────────────────

#[async_trait::async_trait]
impl super::ScheduleStore for PgStore {
    async fn create_post(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        self.create_post_in(team, new, false).await
    }

    async fn create_post_in(
        &self,
        team: TeamId,
        new: looptake_db::posts::NewPost,
        sandbox: bool,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        let mut scope = self.db.scope(team).await?;
        let mut row = looptake_db::posts::create_in(&mut scope, &new, sandbox).await?;
        // `INSERT_POST` does not write `render_status`, so it starts `pending`; correct it here,
        // in the insert's transaction, via `super::initial_post_render_status`. An unreadable
        // content row counts as `None` rather than failing the post.
        let mirrored = match new.content_id {
            None => None,
            Some(id) => looptake_db::content::fetch(&mut scope, id)
                .await
                .ok()
                .map(|content| content.render_status),
        };
        let initial = super::initial_post_render_status(mirrored);
        if initial != row.post.render_status {
            looptake_db::posts::set_render_status(&mut scope, row.post.id, initial).await?;
            row.post.render_status = initial;
        }
        scope.commit().await?;
        Ok(row)
    }

    async fn import_posts(
        &self,
        team: TeamId,
        rows: Vec<super::ImportedPost>,
        sandbox: bool,
    ) -> Result<Vec<looptake_db::posts::PostWithTargets>> {
        // One transaction for the whole file, so a failure leaves no posts behind.
        let mut scope = self.db.scope(team).await?;

        // Content rows first, because `posts.content_id` references them. The store sets the id.
        let mut posts = Vec::with_capacity(rows.len());
        for mut row in rows {
            let content = looptake_db::content::create(&mut scope, &row.content).await?;
            row.post.content_id = Some(content.id);
            posts.push(row.post);
        }

        let mut created = looptake_db::posts::create_many(&mut scope, &posts, sandbox).await?;

        // The same render-status correction as `create_post_in`. Every row is `pending` today,
        // but the rule lives in `initial_post_render_status`, not here.
        for row in &mut created {
            let mirrored = match row.post.content_id {
                None => None,
                Some(id) => looptake_db::content::fetch(&mut scope, id)
                    .await
                    .ok()
                    .map(|content| content.render_status),
            };
            let initial = super::initial_post_render_status(mirrored);
            if initial != row.post.render_status {
                looptake_db::posts::set_render_status(&mut scope, row.post.id, initial).await?;
                row.post.render_status = initial;
            }
        }
        scope.commit().await?;
        Ok(created)
    }

    async fn posts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: PostFilter,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>> {
        let mut scope = self.db.scope(team).await?;
        let rows = match filter.automation_id {
            None => {
                looptake_db::posts::list(
                    &mut scope,
                    workspace,
                    filter.status,
                    filter.approval,
                    filter.influencer_id,
                    filter.from,
                    filter.to,
                    page,
                )
                .await?
            }
            Some(automation) => {
                let scanned = scan_automation_posts(&mut scope, automation).await?;
                let filtered: Vec<_> = scanned
                    .into_iter()
                    .filter(|row| row.workspace_id == workspace)
                    .filter(|row| filter.status.is_none_or(|wanted| row.status == wanted))
                    // The same `matches` rule the SQL arm uses.
                    .filter(|row| {
                        filter
                            .approval
                            .is_none_or(|wanted| wanted.matches(row.approval_status))
                    })
                    // `SELECT_FOR_AUTOMATION` has no date filter, so `Post::in_window` applies the
                    // same window as the SQL arm.
                    .filter(|row| row.in_window(filter.from, filter.to))
                    // The influencer filter applies in both arms.
                    .filter(|row| {
                        filter
                            .influencer_id
                            .is_none_or(|wanted| row.influencer_id == Some(wanted))
                    })
                    .collect();
                page_of(&filtered, page)
            }
        };
        scope.commit().await?;
        Ok(rows)
    }

    async fn post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::PostWithTargets> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::posts::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn set_post_approval(
        &self,
        team: TeamId,
        id: PostId,
        from: looptake_core::ApprovalStatus,
        to: looptake_core::ApprovalStatus,
        decider: looptake_db::posts::Decider,
        at: DateTime<Utc>,
        note: looptake_db::posts::NoteUpdate,
    ) -> Result<looptake_db::posts::Post> {
        let mut scope = self.db.scope(team).await?;
        let row =
            looptake_db::posts::set_approval(&mut scope, id, from, to, &decider, at, &note).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn create_approval_batch(
        &self,
        team: TeamId,
        new: looptake_db::approvals::NewApprovalBatch,
        posts: Vec<PostId>,
    ) -> Result<(looptake_db::approvals::ApprovalBatch, Vec<PostId>)> {
        // One transaction: the batch and its attached posts land together.
        let mut scope = self.db.scope(team).await?;
        let batch = looptake_db::approvals::create(&mut scope, &new).await?;
        // `batch.workspace_id`: the attach is bounded by the workspace the reviewer is
        // authenticated against.
        let attached =
            looptake_db::posts::attach_to_batch(&mut scope, &posts, batch.workspace_id, batch.id)
                .await?;
        scope.commit().await?;
        Ok((batch, attached))
    }

    async fn approval_batches(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<looptake_db::approvals::ApprovalBatch>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::approvals::list(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn approval_batch_post_counts(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
    ) -> Result<Vec<(Uuid, i64)>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::posts::count_by_batch(&mut scope, workspace).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn revoke_approval_batch(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::approvals::ApprovalBatch> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::approvals::revoke(&mut scope, id, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn resolve_approval_batch(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::approvals::ResolvedBatch>> {
        // Unscoped: a review link is the caller's only credential, and this decides the tenant.
        // A one-argument `security definer` function; `looptake_db::pool` lists these crossings.
        looptake_db::approvals::resolve(self.db.unscoped(), id, now).await
    }

    async fn posts_in_batch(
        &self,
        team: TeamId,
        batch: Uuid,
    ) -> Result<Vec<looptake_db::posts::Post>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::posts::list_for_batch(&mut scope, batch).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn create_attribution_link(
        &self,
        team: TeamId,
        new: super::NewAttributionLink,
    ) -> Result<looptake_db::posts::links::AttributionLink> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::posts::links::create(
            &mut scope,
            new.id,
            new.workspace_id,
            new.post_id,
            &new.slug,
            &new.target_url,
            [
                new.utm_source.as_deref(),
                new.utm_medium.as_deref(),
                new.utm_campaign.as_deref(),
                None,
                None,
            ],
            None,
        )
        .await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn attribution_links(
        &self,
        team: TeamId,
        post: PostId,
    ) -> Result<Vec<looptake_db::posts::links::AttributionLink>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::posts::links::for_post(&mut scope, post).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn resolve_attribution_link(
        &self,
        slug: &str,
    ) -> Result<Option<looptake_db::posts::links::ResolvedLink>> {
        // Unscoped: knowing the slug is the only authorisation. A one-argument `security definer`
        // function; `looptake_db::pool` lists these crossings.
        looptake_db::posts::links::resolve(self.db.unscoped(), slug, self.clock.now()).await
    }

    async fn cancel_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post> {
        let mut scope = self.db.scope(team).await?;
        // `CANCEL_POST` allows `draft` and `scheduled`. Its real guard is the `not exists` over
        // `post_targets` (see `looptake_db::posts::NO_TARGET_HAS_STARTED`): a post mid-upload
        // still reads `scheduled`.
        let row = looptake_db::posts::cancel(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn reschedule_post(
        &self,
        team: TeamId,
        id: PostId,
        at: DateTime<Utc>,
        timezone: Option<&str>,
    ) -> Result<looptake_db::posts::Post> {
        let mut scope = self.db.scope(team).await?;
        // The row first; it is the authority. `RESCHEDULE`'s guard is its `not exists` over
        // `post_targets`; see `looptake_db::posts::NO_TARGET_HAS_STARTED`.
        let post = looptake_db::posts::reschedule(&mut scope, id, at, timezone).await?;
        // Then the queued job, in the same transaction, so post and queue never disagree.
        // `false` is normal: no pending job holds the key (see `jobs::reschedule_pending`).
        let moved = looptake_db::jobs::reschedule_pending(
            &mut scope,
            &crate::jobs::post_publish_key(id),
            at,
        )
        .await?;
        scope.commit().await?;
        tracing::info!(post_id = %id, %at, publisher_moved = moved, "rescheduled a post");
        Ok(post)
    }

    async fn release_post(&self, team: TeamId, id: PostId) -> Result<looptake_db::posts::Post> {
        let mut scope = self.db.scope(team).await?;
        // Moves the post and its target rows in one transaction. Queues nothing: a held draft has
        // no publisher; the route queues one through `requeue_publish` after commit.
        let post = looptake_db::posts::release(&mut scope, id).await?;
        scope.commit().await?;
        tracing::info!(post_id = %id, status = post.status.as_str(), "released a draft");
        Ok(post)
    }

    async fn edit_post(
        &self,
        team: TeamId,
        id: PostId,
        edit: looptake_db::posts::PostEdit<'_>,
    ) -> Result<looptake_db::posts::PostWithTargets> {
        let mut scope = self.db.scope(team).await?;
        // One statement, guarded like the move (see `looptake_db::posts::NO_TARGET_HAS_STARTED`).
        // The queue is untouched: a publish job reads the words at run time, and a job already
        // running is refused by `CLAIM_TARGET`.
        let post = looptake_db::posts::edit_post(&mut scope, id, &edit, self.clock.now()).await?;
        scope.commit().await?;
        tracing::info!(
            post_id = %id,
            caption = edit.caption.is_some(),
            hashtags = edit.hashtags.is_some(),
            copy = edit.copy.is_some(),
            // Whether, not what: the declarations are the customer's and stay out of logs.
            declarations = edit.declarations.is_some(),
            "edited a post"
        );
        Ok(post)
    }

    async fn calendar(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::posts::Post>> {
        let mut scope = self.db.scope(team).await?;
        // A calendar request is bounded by its own date range; the row cap is the backstop for a
        // range somebody asked for in years.
        let rows = looptake_db::posts::calendar(
            &mut scope,
            workspace,
            from,
            to,
            i64::try_from(MAX_AUTOMATION_SCAN).unwrap_or(i64::MAX),
        )
        .await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn thumbnails(
        &self,
        team: TeamId,
        contents: &[ContentId],
    ) -> Result<HashMap<ContentId, String>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::content::thumbnails(&mut scope, contents).await?;
        scope.commit().await?;
        Ok(rows.into_iter().collect())
    }

    async fn targets_for(
        &self,
        team: TeamId,
        posts: &[PostId],
    ) -> Result<Vec<looptake_db::posts::PostTarget>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::posts::list_targets_for(&mut scope, posts).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn create_automation(
        &self,
        team: TeamId,
        new: looptake_db::automations::NewAutomation,
    ) -> Result<looptake_db::automations::Automation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::automations::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn automations(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        page: Page,
    ) -> Result<Paginated<looptake_db::automations::Automation>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::automations::list(&mut scope, workspace, None, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn automation(
        &self,
        team: TeamId,
        id: AutomationId,
    ) -> Result<looptake_db::automations::Automation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::automations::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn update_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        patch: looptake_db::automations::AutomationPatch,
    ) -> Result<looptake_db::automations::Automation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::automations::update(&mut scope, id, &patch).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn advance_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        from: AutomationStatus,
        to: AutomationStatus,
        at: DateTime<Utc>,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<looptake_db::automations::Automation> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::automations::set_status(&mut scope, id, from, to, at).await?;
        // The job travels with the transition because the two are one fact: an automation left in
        // `generating` with no job queued sits there for ever, and no sweep would notice.
        if let Some(job) = job {
            looptake_db::jobs::enqueue(&mut scope, &job).await?;
        }
        scope.commit().await?;
        Ok(row)
    }

    async fn extend_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        through: NaiveDate,
    ) -> Result<NaiveDate> {
        let mut scope = self.db.scope(team).await?;
        let day = looptake_db::automations::extend_through(&mut scope, id, through).await?;
        scope.commit().await?;
        Ok(day)
    }

    async fn pause_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, u64)> {
        let mut scope = self.db.scope(team).await?;
        let current = looptake_db::automations::fetch(&mut scope, id).await?;
        // The compare-and-set is the whole write; posts and the queue are untouched (see `0044`).
        let row = looptake_db::automations::set_status(
            &mut scope,
            id,
            current.status,
            AutomationStatus::Paused,
            at,
        )
        .await?;
        let held = scan_automation_posts(&mut scope, id)
            .await?
            .iter()
            .filter(|post| post.status == PostStatus::Scheduled)
            .count();
        scope.commit().await?;
        Ok((row, u64::try_from(held).unwrap_or(u64::MAX)))
    }

    async fn resume_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
        entropy: &dyn looptake_core::Entropy,
    ) -> Result<(looptake_db::automations::Automation, super::ResumeOutcome)> {
        let mut scope = self.db.scope(team).await?;
        let current = looptake_db::automations::fetch(&mut scope, id).await?;
        // `0044` guarantees a paused row has `paused_at`; refuse rather than shift by zero, which
        // would publish the whole held stretch at once.
        let Some(paused_at) = current.paused_at else {
            return Err(looptake_db::DbError::NotFound);
        };
        let held_for = (at - paused_at).max(chrono::TimeDelta::zero());

        // 1. The rows, which are the authority.
        let moved = looptake_db::posts::shift_for_automation(&mut scope, id, held_for).await?;
        // 2. The publishers already queued, moved onto the instants those rows now hold. One
        //    statement rather than one call per post: see `0044`.
        let rearmed = looptake_db::jobs::rearm_automation_publishers(
            &mut scope,
            id,
            crate::jobs::POST_PUBLISH_KEY_PREFIX,
        )
        .await?;
        let rearmed_set: std::collections::BTreeSet<PostId> = rearmed.iter().copied().collect();

        let mut queued = 0_u64;
        let mut held_by_a_worker = 0_u64;
        let mut not_owed = 0_u64;
        for (post, when) in moved.iter().copied() {
            if rearmed_set.contains(&post) {
                continue;
            }
            // No pending job holds the key: the publisher already ran during the hold, or a worker
            // is running it now. The enqueue returns the live job's id on a collision, so a
            // different id means held by a worker.
            let stored = looptake_db::posts::fetch(&mut scope, post).await?.post;
            // Same check as `requeue_publish`: a post with nothing to send yet gets no publisher.
            if !crate::jobs::publisher_is_owed(&stored) {
                not_owed += 1;
                continue;
            }
            let job_id = JobId::generate(entropy);
            let job = crate::jobs::post_publish(
                job_id,
                stored.workspace_id,
                post,
                Some(when),
                stored.sandbox,
                // Interaction switches are not on the row, so a resumed post uses the network's
                // defaults, as the worker's reconcile sweep does.
                None,
            );
            let live = looptake_db::jobs::enqueue(&mut scope, &job).await?;
            if live == job_id {
                queued += 1;
            } else {
                held_by_a_worker += 1;
            }
        }

        // 3. The compare-and-set the other two commit under. `held_for` rounds **up** to whole
        //    days for the horizon: completing a run early cannot be undone.
        let held_days = i32::try_from(
            held_for
                .num_days()
                .saturating_add(i64::from(held_for.num_seconds() % 86_400 != 0)),
        )
        .unwrap_or(i32::MAX);
        let row = looptake_db::automations::resume(&mut scope, id, held_days).await?;
        scope.commit().await?;

        let outcome = super::ResumeOutcome {
            shifted_posts: u64::try_from(moved.len()).unwrap_or(u64::MAX),
            rearmed: u64::try_from(rearmed_set.len()).unwrap_or(u64::MAX),
            queued,
            held_by_a_worker,
            not_owed,
            held_for,
            first_post_at: moved.first().map(|(_, when)| *when),
        };
        tracing::info!(
            automation = %id,
            held_seconds = held_for.num_seconds(),
            shifted = outcome.shifted_posts,
            rearmed = outcome.rearmed,
            queued = outcome.queued,
            held_by_a_worker = outcome.held_by_a_worker,
            not_owed = outcome.not_owed,
            "resumed a held automation"
        );
        Ok((row, outcome))
    }

    async fn cancel_automation(
        &self,
        team: TeamId,
        id: AutomationId,
        at: DateTime<Utc>,
    ) -> Result<(looptake_db::automations::Automation, CancelOutcome)> {
        let mut scope = self.db.scope(team).await?;
        let current = looptake_db::automations::fetch(&mut scope, id).await?;
        let row = looptake_db::automations::set_status(
            &mut scope,
            id,
            current.status,
            AutomationStatus::Cancelled,
            at,
        )
        .await?;
        // Posts that already published are left alone: unpublishing is not something this API can
        // promise.
        let cancelled = looptake_db::posts::cancel_for_automation(&mut scope, id).await?;
        let total = scan_automation_posts(&mut scope, id).await?.len();
        let total = u64::try_from(total).unwrap_or(u64::MAX);
        scope.commit().await?;
        Ok((
            row,
            CancelOutcome {
                cancelled_posts: cancelled,
                kept_posts: total.saturating_sub(cancelled),
            },
        ))
    }

    async fn automation_posts(
        &self,
        team: TeamId,
        id: AutomationId,
        status: Option<PostStatus>,
        page: Page,
    ) -> Result<Paginated<looptake_db::posts::Post>> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::automations::fetch(&mut scope, id).await?;
        let rows = match status {
            None => looptake_db::posts::list_for_automation(&mut scope, id, page).await?,
            Some(wanted) => {
                let scanned = scan_automation_posts(&mut scope, id).await?;
                let filtered: Vec<_> = scanned
                    .into_iter()
                    .filter(|row| row.status == wanted)
                    .collect();
                page_of(&filtered, page)
            }
        };
        scope.commit().await?;
        Ok(rows)
    }

    async fn count_automations_since(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        since: DateTime<Utc>,
    ) -> Result<i64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::automations::count_since(&mut scope, workspace, since).await?;
        scope.commit().await?;
        Ok(count)
    }
}

// ─────────────────────────────── ledger ───────────────────────────────

#[async_trait::async_trait]
impl super::UsageStore for PgStore {
    async fn subscription(&self, team: TeamId) -> Result<looptake_db::subscriptions::Loaded> {
        let mut scope = self.db.scope(team).await?;
        let loaded = looptake_db::subscriptions::load(&mut scope).await?;
        scope.commit().await?;
        Ok(loaded)
    }

    async fn usage_reading(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<looptake_db::usage::Reading> {
        let mut scope = self.db.scope(team).await?;
        let reading = looptake_db::usage::reading(&mut scope, terms).await?;
        scope.commit().await?;
        Ok(reading)
    }

    async fn usage_history(
        &self,
        team: TeamId,
        period_start: Option<chrono::DateTime<chrono::Utc>>,
        page: Page,
    ) -> Result<Paginated<looptake_db::usage::UsageEntry>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::usage::history(&mut scope, period_start, page).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn usage_breakdown(
        &self,
        team: TeamId,
        period_start: chrono::DateTime<chrono::Utc>,
    ) -> Result<(
        Vec<looptake_db::usage::Group>,
        Vec<looptake_db::usage::Group>,
    )> {
        let mut scope = self.db.scope(team).await?;
        let groups = looptake_db::usage::breakdown(&mut scope, period_start).await?;
        scope.commit().await?;
        Ok(groups)
    }

    async fn record_usage(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
        usage: &looptake_db::usage::NewUsage,
    ) -> Result<looptake_db::usage::Moved> {
        let mut scope = self.db.scope(team).await?;
        let moved = looptake_db::usage::record(&mut scope, terms, usage, self.clock.now()).await?;
        scope.commit().await?;
        Ok(moved)
    }

    async fn claim_usage_threshold(
        &self,
        team: TeamId,
        terms: &looptake_db::usage::Terms,
    ) -> Result<Option<(u8, looptake_core::Meter)>> {
        let mut scope = self.db.scope(team).await?;
        let claimed = looptake_db::usage::claim_threshold(&mut scope, terms).await?;
        scope.commit().await?;
        Ok(claimed)
    }

    async fn consume_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
        limit: Quota,
    ) -> Result<i32> {
        let mut scope = self.db.scope(team).await?;
        let used =
            looptake_db::quotas::consume_quota(&mut scope, period_start, metric, wanted, limit)
                .await?;
        scope.commit().await?;
        Ok(used)
    }

    async fn release_quota(
        &self,
        team: TeamId,
        period_start: NaiveDate,
        metric: looptake_db::quotas::QuotaMetric,
        wanted: u32,
    ) -> Result<Option<i32>> {
        let mut scope = self.db.scope(team).await?;
        let used =
            looptake_db::quotas::release_quota(&mut scope, period_start, metric, wanted).await?;
        scope.commit().await?;
        Ok(used)
    }

    async fn quota_usage(
        &self,
        team: TeamId,
        period_start: NaiveDate,
    ) -> Result<Vec<(String, i32)>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::quotas::usage(&mut scope, period_start).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn begin_key(
        &self,
        team: TeamId,
        id: Uuid,
        key: &str,
        endpoint: &str,
        body: &serde_json::Value,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<KeyState> {
        let mut scope = self.db.scope(team).await?;
        let state =
            looptake_db::idempotency::begin(&mut scope, id, key, endpoint, body, now, expires_at)
                .await?;
        scope.commit().await?;

        // Sweep expired keys when a claim adds a row. A separate transaction, best effort: a
        // failure must not roll back the claim or fail the request. `delete_expired` deletes
        // strictly before `now`.
        if matches!(state, looptake_db::idempotency::Idempotency::Fresh) {
            match self.db.scope(team).await {
                Ok(mut sweep) => {
                    match looptake_db::idempotency::delete_expired(
                        &mut sweep,
                        now,
                        looptake_db::idempotency::MAX_SWEEP_BATCH,
                    )
                    .await
                    {
                        Ok(swept) => {
                            if let Err(error) = sweep.commit().await {
                                tracing::warn!(%error, "the idempotency sweep could not commit");
                            } else if swept > 0 {
                                tracing::debug!(
                                    swept,
                                    "swept idempotency keys whose window had closed"
                                );
                            }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "the idempotency sweep failed");
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "the idempotency sweep could not open a scope");
                }
            }
        }

        Ok(match state {
            looptake_db::idempotency::Idempotency::Fresh => KeyState::Fresh,
            looptake_db::idempotency::Idempotency::Replay {
                status_code,
                response_body,
            } => KeyState::Replay {
                status_code,
                body: response_body,
            },
            looptake_db::idempotency::Idempotency::InFlight => KeyState::InFlight,
            looptake_db::idempotency::Idempotency::Mismatch { .. } => KeyState::Mismatch,
        })
    }

    async fn complete_key(
        &self,
        team: TeamId,
        key: &str,
        status_code: i32,
        body: &serde_json::Value,
        at: DateTime<Utc>,
    ) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let stored =
            looptake_db::idempotency::complete(&mut scope, key, status_code, body, at).await?;
        scope.commit().await?;
        Ok(stored)
    }

    async fn release_key(&self, team: TeamId, key: &str) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let released = looptake_db::idempotency::release(&mut scope, key).await?;
        scope.commit().await?;
        Ok(released)
    }
}

// ─────────────────────────────── insight ───────────────────────────────

#[async_trait::async_trait]
impl super::InsightStore for PgStore {
    async fn totals(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        network: Option<&'static str>,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<looptake_db::analytics::Totals> {
        let mut scope = self.db.scope(team).await?;
        let totals =
            looptake_db::analytics::overview(&mut scope, workspace, network, from, to).await?;
        scope.commit().await?;
        Ok(totals)
    }

    async fn totals_by_platform(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<looptake_db::analytics::PlatformTotals>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::analytics::by_platform(&mut scope, workspace, from, to).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        page: Page,
    ) -> Result<Paginated<looptake_db::analytics::PostPerformance>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::analytics::posts(
            &mut scope,
            workspace,
            query.network,
            query.from,
            query.to,
            query.sort,
            query.order,
            page,
        )
        .await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn export_performance(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: PerformanceQuery,
        cap: i64,
    ) -> Result<Vec<looptake_db::analytics::PostPerformance>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::analytics::export(
            &mut scope,
            workspace,
            query.network,
            query.from,
            query.to,
            query.sort,
            query.order,
            cap,
        )
        .await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn create_analytics_report(
        &self,
        team: TeamId,
        new: looptake_db::reports::NewAnalyticsReport,
    ) -> Result<looptake_db::reports::AnalyticsReport> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::reports::create(&mut scope, &new).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn revoke_analytics_report(
        &self,
        team: TeamId,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<looptake_db::reports::AnalyticsReport> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::reports::revoke(&mut scope, id, at).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn resolve_analytics_report(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Option<looptake_db::reports::ResolvedReport>> {
        // Unscoped: a report link is the caller's only credential, and this decides the tenant.
        // A one-argument `security definer` function; `looptake_db::pool` lists these crossings.
        looptake_db::reports::resolve(self.db.unscoped(), id, now).await
    }

    async fn webhooks(&self, team: TeamId) -> Result<Vec<looptake_db::webhooks::Webhook>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::webhooks::list(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn create_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        workspace: Option<WorkspaceId>,
        url: &str,
        secret_encrypted: &[u8],
        events: &[String],
    ) -> Result<looptake_db::webhooks::Webhook> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::webhooks::create(
            &mut scope,
            id,
            workspace,
            url,
            secret_encrypted,
            events,
            None,
        )
        .await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn webhook_deliveries(
        &self,
        team: TeamId,
        webhook: Uuid,
        limit: i64,
    ) -> Result<Vec<looptake_db::webhooks::Delivery>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::webhooks::deliveries(&mut scope, webhook, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn update_webhook(
        &self,
        team: TeamId,
        id: Uuid,
        edit: &crate::store::WebhookEdit,
    ) -> Result<looptake_db::webhooks::Webhook> {
        let mut scope = self.db.scope(team).await?;
        let events: Option<Vec<String>> = edit.events.clone();
        let row = looptake_db::webhooks::update(
            &mut scope,
            id,
            edit.url.as_deref(),
            events.as_deref(),
            // The API publishes no `description`, so nothing here writes one.
            None,
            edit.active,
        )
        .await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn delete_webhook(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut scope = self.db.scope(team).await?;
        let deleted = looptake_db::webhooks::delete(&mut scope, id).await?;
        scope.commit().await?;
        Ok(deleted)
    }

    async fn enqueue(&self, team: TeamId, job: looptake_db::jobs::NewJob) -> Result<JobId> {
        let mut scope = self.db.scope(team).await?;
        let id = looptake_db::jobs::enqueue(&mut scope, &job).await?;
        scope.commit().await?;
        Ok(id)
    }

    async fn jobs(
        &self,
        team: TeamId,
        status: Option<looptake_db::enums::JobStatus>,
        limit: i64,
    ) -> Result<Vec<looptake_db::jobs::Job>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::jobs::list(&mut scope, status, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn job(&self, team: TeamId, id: JobId) -> Result<looptake_db::jobs::Job> {
        let mut scope = self.db.scope(team).await?;
        let row = looptake_db::jobs::fetch(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }
}

#[async_trait::async_trait]
impl super::AdminStore for PgStore {
    async fn admin_overview(&self, since: DateTime<Utc>) -> Result<looptake_db::admin::Overview> {
        let mut scope = self.db.platform().await?;
        let row = looptake_db::admin::overview(&mut scope, since).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn admin_users(
        &self,
        term: Option<&str>,
        limit: i64,
    ) -> Result<Vec<looptake_db::users::User>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::search_users(&mut scope, term, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>> {
        let mut scope = self.db.platform().await?;
        let row = looptake_db::admin::user(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn admin_user_teams(&self, id: UserId) -> Result<Vec<looptake_db::admin::UserTeam>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::user_teams(&mut scope, id).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_live_sessions(&self, id: UserId, now: DateTime<Utc>) -> Result<i64> {
        let mut scope = self.db.platform().await?;
        let count = looptake_db::admin::live_sessions(&mut scope, id, now).await?;
        scope.commit().await?;
        Ok(count)
    }

    async fn admin_set_disabled(
        &self,
        id: UserId,
        at: Option<DateTime<Utc>>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let mut scope = self.db.platform().await?;
        let changed = looptake_db::admin::set_disabled(&mut scope, id, at).await?;
        if changed {
            looptake_db::admin::record(&mut scope, action).await?;
        }
        scope.commit().await?;
        Ok(changed)
    }

    async fn admin_revoke_sessions(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<u64> {
        let mut scope = self.db.platform().await?;
        let revoked = looptake_db::admin::revoke_sessions(&mut scope, id, at).await?;
        looptake_db::admin::record(&mut scope, action).await?;
        scope.commit().await?;
        Ok(revoked)
    }

    async fn set_platform_admin(&self, id: UserId, admin: bool) -> Result<bool> {
        looptake_db::admin::set_platform_admin(self.db.unscoped(), id, admin).await
    }

    async fn grant_first_admin(&self, id: UserId) -> Result<bool> {
        looptake_db::admin::grant_first_admin(self.db.unscoped(), id).await
    }

    async fn any_account(&self) -> Result<bool> {
        looptake_db::admin::any_account(self.db.unscoped()).await
    }

    async fn admin_teams(
        &self,
        term: Option<&str>,
        limit: i64,
    ) -> Result<Vec<looptake_db::admin::TeamSummary>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::search_teams(&mut scope, term, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_team(&self, id: TeamId) -> Result<Option<looptake_db::admin::TeamSummary>> {
        let mut scope = self.db.platform().await?;
        let row = looptake_db::admin::team(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn admin_team_members(
        &self,
        id: TeamId,
    ) -> Result<Vec<looptake_db::admin::TeamMemberRow>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::team_members(&mut scope, id).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_team_usage(
        &self,
        id: TeamId,
        limit: i64,
    ) -> Result<Vec<looptake_db::usage::UsageEntry>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::team_usage(&mut scope, id, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_set_plan(
        &self,
        team: TeamId,
        grant: Option<&looptake_db::subscriptions::Grant>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        match grant {
            Some(grant) => {
                looptake_db::subscriptions::grant(&mut scope, grant, self.clock.now()).await?;
            }
            None => {
                looptake_db::subscriptions::revoke_grant(&mut scope).await?;
            }
        }
        looptake_db::admin::record_in_team(&mut scope, action).await?;
        scope.commit().await?;
        Ok(())
    }

    async fn admin_jobs(
        &self,
        filter: &looptake_db::admin::JobFilter,
    ) -> Result<Vec<looptake_db::jobs::Job>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::jobs(&mut scope, filter).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_job(&self, id: JobId) -> Result<Option<looptake_db::jobs::Job>> {
        let mut scope = self.db.platform().await?;
        let row = looptake_db::admin::job(&mut scope, id).await?;
        scope.commit().await?;
        Ok(row)
    }

    async fn admin_retry_job(
        &self,
        id: JobId,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let mut scope = self.db.platform().await?;
        let done = looptake_db::admin::retry_job(&mut scope, id).await?;
        if done {
            looptake_db::admin::record(&mut scope, action).await?;
        }
        scope.commit().await?;
        Ok(done)
    }

    async fn admin_cancel_job(
        &self,
        id: JobId,
        reason: &str,
        action: &looptake_db::admin::NewAction,
    ) -> Result<bool> {
        let mut scope = self.db.platform().await?;
        let done = looptake_db::admin::cancel_job(&mut scope, id, reason).await?;
        if done {
            looptake_db::admin::record(&mut scope, action).await?;
        }
        scope.commit().await?;
        Ok(done)
    }

    async fn admin_audit(
        &self,
        team: Option<TeamId>,
        action: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(TeamId, looptake_db::audit::AuditEntry)>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::audit(&mut scope, team, action, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_actions(&self, limit: i64) -> Result<Vec<looptake_db::admin::Action>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::actions(&mut scope, limit).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_flags(&self) -> Result<Vec<looptake_db::admin::Flag>> {
        let mut scope = self.db.platform().await?;
        let rows = looptake_db::admin::flags(&mut scope).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn admin_set_flag(
        &self,
        key: &str,
        value: &serde_json::Value,
        by: Option<UserId>,
        action: &looptake_db::admin::NewAction,
    ) -> Result<looptake_db::admin::Flag> {
        let mut scope = self.db.platform().await?;
        let flag = looptake_db::admin::set_flag(&mut scope, key, value, by).await?;
        looptake_db::admin::record(&mut scope, action).await?;
        scope.commit().await?;
        Ok(flag)
    }
}

/// Read the likeness a consent record names, so another team's is a not-found before any write.
async fn likeness_exists(
    scope: &mut looptake_db::TeamScope<'_>,
    target: looptake_db::influencers::consent::ConsentTarget,
) -> Result<()> {
    use looptake_db::influencers::consent::ConsentTarget;
    match target {
        ConsentTarget::Influencer(id) => {
            looptake_db::influencers::fetch(scope, id).await?;
        }
        ConsentTarget::Element(id) => {
            looptake_db::elements::fetch(scope, id).await?;
        }
    }
    Ok(())
}
