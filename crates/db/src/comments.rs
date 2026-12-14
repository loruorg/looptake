//! Threaded comments on posts and content.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The most comments one thread returns.
pub const THREAD_LIMIT: i64 = 500;

/// The longest comment.
pub const MAX_BODY: usize = 2_000;

/// What a comment is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubjectType {
    Post,
    Content,
}

impl SubjectType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Content => "content",
        }
    }
}

impl std::str::FromStr for SubjectType {
    type Err = crate::enums::UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "post" => Ok(Self::Post),
            "content" => Ok(Self::Content),
            other => Err(crate::enums::UnknownValue {
                vocabulary: "SubjectType",
                value: other.chars().take(64).collect(),
            }),
        }
    }
}

/// Who wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthorKind {
    /// A signed-in team member.
    Member,
    /// A review-link visitor.
    Reviewer,
}

impl AuthorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Reviewer => "reviewer",
        }
    }
}

impl std::str::FromStr for AuthorKind {
    type Err = crate::enums::UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "member" => Ok(Self::Member),
            "reviewer" => Ok(Self::Reviewer),
            other => Err(crate::enums::UnknownValue {
                vocabulary: "AuthorKind",
                value: other.chars().take(64).collect(),
            }),
        }
    }
}

/// A comment as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: Uuid,
    pub team_id: TeamId,
    pub workspace_id: WorkspaceId,
    pub subject_type: SubjectType,
    pub subject_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub author_user_id: Option<UserId>,
    pub author_name: String,
    pub author_kind: AuthorKind,
    pub body: String,
    pub deleted_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// What creating one needs.
#[derive(Debug, Clone)]
pub struct NewComment {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub subject_type: SubjectType,
    pub subject_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub author_user_id: Option<UserId>,
    pub author_name: String,
    pub author_kind: AuthorKind,
    pub body: String,
}

const INSERT_COMMENT: &str = "\
insert into comments (id, team_id, workspace_id, subject_type, subject_id, parent_id,
                      author_user_id, author_name, author_kind, body)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
returning id, team_id, workspace_id, subject_type, subject_id, parent_id, author_user_id,
          author_name, author_kind, body, deleted_at, created_at";

const DELETE_COMMENT: &str = "\
update comments set deleted_at = $2, body = '[deleted]'
 where id = $1 and deleted_at is null
returning id, team_id, workspace_id, subject_type, subject_id, parent_id, author_user_id,
          author_name, author_kind, body, deleted_at, created_at";

const SELECT_THREAD: &str = "\
select id, team_id, workspace_id, subject_type, subject_id, parent_id, author_user_id,
       author_name, author_kind, body, deleted_at, created_at
  from comments
 where subject_type = $1 and subject_id = $2
 order by created_at, id
 limit 500";

const SELECT_ONE: &str = "\
select id, team_id, workspace_id, subject_type, subject_id, parent_id, author_user_id,
       author_name, author_kind, body, deleted_at, created_at
  from comments
 where id = $1";

fn map(row: &sqlx::postgres::PgRow) -> Result<Comment> {
    Ok(Comment {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        workspace_id: row.id("workspace_id")?,
        subject_type: row.wire("subject_type")?,
        subject_id: row.col("subject_id")?,
        parent_id: row.col("parent_id")?,
        author_user_id: row.opt_id("author_user_id")?,
        author_name: row.col("author_name")?,
        author_kind: row.wire("author_kind")?,
        body: row.col("body")?,
        deleted_at: row.col("deleted_at")?,
        created_at: row.col("created_at")?,
    })
}

/// A subject's comments, oldest first, deleted ones included so replies keep their place.
pub async fn thread(
    scope: &mut TeamScope<'_>,
    subject_type: SubjectType,
    subject_id: Uuid,
) -> Result<Vec<Comment>> {
    let rows = sqlx::query(SELECT_THREAD)
        .bind(subject_type.as_str())
        .bind(subject_id)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// One comment.
pub async fn find(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Comment> {
    let row = sqlx::query(SELECT_ONE)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Add a comment.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewComment) -> Result<Comment> {
    let row = sqlx::query(INSERT_COMMENT)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.subject_type.as_str())
        .bind(new.subject_id)
        .bind(new.parent_id)
        .bind(new.author_user_id.map(UserId::as_uuid))
        .bind(&new.author_name)
        .bind(new.author_kind.as_str())
        .bind(&new.body)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Soft-delete. The row stays so replies keep their parent.
pub async fn delete(scope: &mut TeamScope<'_>, id: Uuid, at: DateTime<Utc>) -> Result<Comment> {
    let row = sqlx::query(DELETE_COMMENT)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_cap_is_the_one_the_statement_applies() {
        assert!(SELECT_THREAD.contains(&format!("limit {THREAD_LIMIT}")));
    }

    #[test]
    fn the_vocabularies_match_the_checks() {
        let sql = include_str!("../migrations/0075_comments.sql");
        for subject in [SubjectType::Post, SubjectType::Content] {
            assert!(sql.contains(&format!("'{}'", subject.as_str())));
        }
        for kind in [AuthorKind::Member, AuthorKind::Reviewer] {
            assert!(sql.contains(&format!("'{}'", kind.as_str())));
        }
    }
}
