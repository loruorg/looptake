//! Notification preferences, and who a team notification reaches.

use looptake_core::{TeamId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::error::Result;
use crate::pool::TeamScope;
use crate::row::RowExt as _;
use crate::teams::members::Role;

/// The notification emails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Event {
    ApprovalRequested,
    CommentAdded,
    PostFailed,
    /// The month's credits reached 80% or 100%.
    UsageHigh,
    /// A new team made nothing in its first days.
    FirstVideo,
}

impl Event {
    pub const ALL: [Self; 5] = [
        Self::ApprovalRequested,
        Self::CommentAdded,
        Self::PostFailed,
        Self::UsageHigh,
        Self::FirstVideo,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApprovalRequested => "approval_requested",
            Self::CommentAdded => "comment_added",
            Self::PostFailed => "post_failed",
            Self::UsageHigh => "usage_high",
            Self::FirstVideo => "first_video",
        }
    }

    /// Whether the mail is about how the product is used. It carries an unsubscribe link, and a
    /// member gets at most one in [`NUDGE_DAYS`].
    #[must_use]
    pub const fn is_nudge(self) -> bool {
        matches!(self, Self::UsageHigh | Self::FirstVideo)
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str() == value)
    }
}

/// The least time between two mails about how the product is used, in days.
pub const NUDGE_DAYS: i64 = 3;

/// One member's switches. All on when nothing is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    pub approval_requested: bool,
    pub comment_added: bool,
    pub post_failed: bool,
    pub usage_high: bool,
    pub first_video: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            approval_requested: true,
            comment_added: true,
            post_failed: true,
            usage_high: true,
            first_video: true,
        }
    }
}

impl Preferences {
    #[must_use]
    pub const fn wants(self, event: Event) -> bool {
        match event {
            Event::ApprovalRequested => self.approval_requested,
            Event::CommentAdded => self.comment_added,
            Event::PostFailed => self.post_failed,
            Event::UsageHigh => self.usage_high,
            Event::FirstVideo => self.first_video,
        }
    }

    /// The same switches with one event off.
    #[must_use]
    pub const fn without(mut self, event: Event) -> Self {
        match event {
            Event::ApprovalRequested => self.approval_requested = false,
            Event::CommentAdded => self.comment_added = false,
            Event::PostFailed => self.post_failed = false,
            Event::UsageHigh => self.usage_high = false,
            Event::FirstVideo => self.first_video = false,
        }
        self
    }
}

/// A member who may get a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub user_id: UserId,
    pub email: String,
    pub name: Option<String>,
    pub role: Role,
    pub workspace_ids: Option<Vec<WorkspaceId>>,
    pub preferences: Preferences,
}

impl Recipient {
    /// Whether this member can reach `workspace`.
    #[must_use]
    pub fn reaches(&self, workspace: Option<WorkspaceId>) -> bool {
        match (&self.workspace_ids, workspace) {
            (Some(list), Some(workspace)) => list.contains(&workspace),
            _ => true,
        }
    }
}

const SELECT_PREFS: &str = "\
select approval_requested, comment_added, post_failed, usage_high, first_video
  from notification_preferences
 where user_id = $1";

const UPSERT_PREFS: &str = "\
insert into notification_preferences (team_id, user_id, approval_requested, comment_added,
                                      post_failed, usage_high, first_video)
values ($1, $2, $3, $4, $5, $6, $7)
on conflict (team_id, user_id) do update set approval_requested = excluded.approval_requested,
    comment_added = excluded.comment_added, post_failed = excluded.post_failed,
    usage_high = excluded.usage_high, first_video = excluded.first_video
returning approval_requested, comment_added, post_failed, usage_high, first_video";

/// Takes the member's one mail in three days. No row comes back when the last one is too recent.
const CLAIM_NUDGE: &str = "\
insert into notification_preferences (team_id, user_id, nudged_at)
values ($1, $2, $3)
on conflict (team_id, user_id) do update set nudged_at = excluded.nudged_at
 where notification_preferences.nudged_at is null
    or notification_preferences.nudged_at <= $4
returning user_id";

/// Every accepted, live member with their address and switches. Capped like the member list.
const SELECT_RECIPIENTS: &str = "\
select m.id, m.user_id, m.role, m.workspace_ids, u.email, u.display_name,
       coalesce(p.approval_requested, true) as approval_requested,
       coalesce(p.comment_added, true) as comment_added,
       coalesce(p.post_failed, true) as post_failed,
       coalesce(p.usage_high, true) as usage_high,
       coalesce(p.first_video, true) as first_video
  from team_members m
  join users u on u.id = m.user_id
  left join notification_preferences p on p.team_id = m.team_id and p.user_id = m.user_id
 where m.accepted_at is not null
   and u.deleted_at is null
 order by m.created_at, id
 limit 50";

fn prefs(row: &sqlx::postgres::PgRow) -> Result<Preferences> {
    Ok(Preferences {
        approval_requested: row.col("approval_requested")?,
        comment_added: row.col("comment_added")?,
        post_failed: row.col("post_failed")?,
        usage_high: row.col("usage_high")?,
        first_video: row.col("first_video")?,
    })
}

/// A member's switches in the scoped team.
pub async fn find(scope: &mut TeamScope<'_>, user: UserId) -> Result<Preferences> {
    let row = sqlx::query(SELECT_PREFS)
        .bind(user.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map_or(Ok(Preferences::default()), prefs)
}

/// Save a member's switches.
pub async fn save(
    scope: &mut TeamScope<'_>,
    user: UserId,
    preferences: Preferences,
) -> Result<Preferences> {
    let row = sqlx::query(UPSERT_PREFS)
        .bind(scope.team().as_uuid())
        .bind(user.as_uuid())
        .bind(preferences.approval_requested)
        .bind(preferences.comment_added)
        .bind(preferences.post_failed)
        .bind(preferences.usage_high)
        .bind(preferences.first_video)
        .fetch_one(scope.conn())
        .await?;
    prefs(&row)
}

/// Take a member's one usage mail in [`NUDGE_DAYS`]. `false` when the last one is too recent.
pub async fn claim_nudge(
    scope: &mut TeamScope<'_>,
    user: UserId,
    at: chrono::DateTime<chrono::Utc>,
) -> Result<bool> {
    let row = sqlx::query(CLAIM_NUDGE)
        .bind(scope.team().as_uuid())
        .bind(user.as_uuid())
        .bind(at)
        .bind(at - chrono::TimeDelta::days(NUDGE_DAYS))
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Everyone a team notification could reach.
pub async fn recipients(scope: &mut TeamScope<'_>) -> Result<Vec<Recipient>> {
    let rows = sqlx::query(SELECT_RECIPIENTS)
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| {
            Ok(Recipient {
                user_id: row.id("user_id")?,
                email: row.col("email")?,
                name: row.col("display_name")?,
                role: row.wire("role")?,
                workspace_ids: row
                    .col::<Option<Vec<Uuid>>>("workspace_ids")?
                    .map(|ids| ids.into_iter().map(WorkspaceId::from_uuid).collect()),
                preferences: prefs(row)?,
            })
        })
        .collect()
}

/// Whether `team` is the scope's team. Here so callers can assert it in tests.
#[must_use]
pub fn same_team(scope: &TeamScope<'_>, team: TeamId) -> bool {
    scope.team() == team
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipient_cap_is_the_membership_cap() {
        assert!(SELECT_RECIPIENTS.contains(&format!(
            "limit {}",
            crate::teams::members::MEMBERSHIP_LIMIT
        )));
    }

    #[test]
    fn events_round_trip() {
        for event in Event::ALL {
            assert_eq!(Event::parse(event.as_str()), Some(event));
        }
    }
}
