//! What `/api/admin` asks of storage. Implemented in `pg.rs` and `memory.rs`.
//!
//! Every write takes the [`NewAction`] that records it, so the audit row commits with the change.

use chrono::{DateTime, Utc};
use looptake_core::{JobId, TeamId, UserId};
use looptake_db::admin::{
    Action, Flag, JobFilter, NewAction, Overview, TeamMemberRow, TeamSummary, UserTeam,
};

use super::Result;

#[async_trait::async_trait]
pub trait AdminStore: Send + Sync {
    async fn admin_overview(&self, since: DateTime<Utc>) -> Result<Overview>;

    async fn admin_users(
        &self,
        term: Option<&str>,
        limit: i64,
    ) -> Result<Vec<looptake_db::users::User>>;

    /// Any user, deleted or not.
    async fn admin_user(&self, id: UserId) -> Result<Option<looptake_db::users::User>>;

    async fn admin_user_teams(&self, id: UserId) -> Result<Vec<UserTeam>>;

    async fn admin_live_sessions(&self, id: UserId, now: DateTime<Utc>) -> Result<i64>;

    /// Disable (`Some`) or enable (`None`). False when no live user has that id.
    async fn admin_set_disabled(
        &self,
        id: UserId,
        at: Option<DateTime<Utc>>,
        action: &NewAction,
    ) -> Result<bool>;

    async fn admin_revoke_sessions(
        &self,
        id: UserId,
        at: DateTime<Utc>,
        action: &NewAction,
    ) -> Result<u64>;

    /// The bootstrap grant. True when it changed.
    async fn set_platform_admin(&self, id: UserId, admin: bool) -> Result<bool>;

    /// Admin for the instance's first account, and for no later one. True when it changed.
    async fn grant_first_admin(&self, id: UserId) -> Result<bool>;

    /// Whether the instance has any account yet.
    async fn any_account(&self) -> Result<bool>;

    async fn admin_teams(&self, term: Option<&str>, limit: i64) -> Result<Vec<TeamSummary>>;

    async fn admin_team(&self, id: TeamId) -> Result<Option<TeamSummary>>;

    async fn admin_team_members(&self, id: TeamId) -> Result<Vec<TeamMemberRow>>;

    async fn admin_team_usage(
        &self,
        id: TeamId,
        limit: i64,
    ) -> Result<Vec<looptake_db::usage::UsageEntry>>;

    /// Give a team a plan by hand (`Some`) or take the grant away (`None`), with the audit row in
    /// the same transaction. Refused while the team has a live Stripe subscription.
    async fn admin_set_plan(
        &self,
        team: TeamId,
        grant: Option<&looptake_db::subscriptions::Grant>,
        action: &NewAction,
    ) -> Result<()>;

    async fn admin_jobs(&self, filter: &JobFilter) -> Result<Vec<looptake_db::jobs::Job>>;

    async fn admin_job(&self, id: JobId) -> Result<Option<looptake_db::jobs::Job>>;

    /// False when the job is not dead.
    async fn admin_retry_job(&self, id: JobId, action: &NewAction) -> Result<bool>;

    /// False when the job is not pending.
    async fn admin_cancel_job(&self, id: JobId, reason: &str, action: &NewAction) -> Result<bool>;

    async fn admin_audit(
        &self,
        team: Option<TeamId>,
        action: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(TeamId, looptake_db::audit::AuditEntry)>>;

    async fn admin_actions(&self, limit: i64) -> Result<Vec<Action>>;

    async fn admin_flags(&self) -> Result<Vec<Flag>>;

    async fn admin_set_flag(
        &self,
        key: &str,
        value: &serde_json::Value,
        by: Option<UserId>,
        action: &NewAction,
    ) -> Result<Flag>;
}
