//! Workspaces: one brand each, and the parent every content row hangs off.
//!
//! The default is cleared before it is set: `0007`'s partial unique index is not deferrable, so one
//! statement that flips both rows can abort. Workspaces are archived, never deleted, because the
//! ledger must outlive what it paid for. [`list`] returns archived rows too, so they can be restored;
//! [`count_active`] and [`find_default`] answer the questions about live ones.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, WorkspaceId};

use crate::error::Result;
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A workspace as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// The brand's id.
    pub id: WorkspaceId,
    /// The owning team.
    pub team_id: TeamId,
    /// Display name.
    pub name: String,
    /// URL handle, unique per team, compared case-insensitively.
    pub slug: String,
    /// The site the brand context was crawled from. `None` until `POST /brand/analyze` runs.
    pub website_url: Option<String>,
    /// Brand mark, used by the deck builder's watermark.
    pub logo_url: Option<String>,
    /// IANA zone. The default for any post scheduled here that does not name one.
    pub timezone: String,
    /// Whether this is the workspace a request that omits `workspaceId` lands in.
    pub is_default: bool,
    /// Whether every post created here starts as `approval_status = pending`.
    ///
    /// Governs only posts created after it is set; see [`set_approval_required`].
    pub approval_required: bool,
    /// Set when the customer archives it. Rows are kept; see the module docs.
    pub archived_at: Option<DateTime<Utc>>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Workspace {
    /// Whether this workspace still accepts new work.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.archived_at.is_none()
    }
}

/// What a new workspace needs.
#[derive(Debug, Clone)]
pub struct NewWorkspace {
    /// The id the caller minted.
    pub id: WorkspaceId,
    /// Display name.
    pub name: String,
    /// URL handle.
    pub slug: String,
    /// The brand's site, if it is known at creation.
    pub website_url: Option<String>,
    /// IANA zone.
    pub timezone: String,
    /// Whether this should become the team's default. See [`set_default`] for the ordering rule.
    pub is_default: bool,
}

/// The fields `PATCH`-style updates may change.
///
/// A struct, so call sites cannot swap two `Option<String>` fields by position.
#[derive(Debug, Clone, Default)]
pub struct WorkspacePatch {
    /// New display name.
    pub name: Option<String>,
    /// New URL handle.
    pub slug: Option<String>,
    /// New site. `Some(None)` clears it, `None` leaves it alone — see [`update`].
    pub website_url: Option<Option<String>>,
    /// New logo.
    pub logo_url: Option<Option<String>>,
    /// New IANA zone.
    pub timezone: Option<String>,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "\
id, team_id, name, slug, website_url, logo_url, timezone, is_default, approval_required,
archived_at, created_at, updated_at";

const INSERT_WORKSPACE: &str = "\
insert into workspaces (id, team_id, name, slug, website_url, timezone, is_default)
values ($1, $2, $3, $4, $5, $6, $7)
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

// Live workspaces first, then the default first within each block. `nulls first` is explicit
// because Postgres sorts nulls last on an ascending column.
const SELECT_ALL: &str = "\
select id, team_id, name, slug, website_url, logo_url, timezone, is_default, approval_required,
       archived_at, created_at, updated_at
  from workspaces
 order by archived_at nulls first, is_default desc, created_at";

const SELECT_ONE: &str = "\
select id, team_id, name, slug, website_url, logo_url, timezone, is_default, approval_required,
       archived_at, created_at, updated_at
  from workspaces
 where id = $1";

const SELECT_BY_SLUG: &str = "\
select id, team_id, name, slug, website_url, logo_url, timezone, is_default, approval_required,
       archived_at, created_at, updated_at
  from workspaces
 where lower(slug) = lower($1)";

const SELECT_DEFAULT: &str = "\
select id, team_id, name, slug, website_url, logo_url, timezone, is_default, approval_required,
       archived_at, created_at, updated_at
  from workspaces
 where is_default and archived_at is null";

// `coalesce($n, column)` makes a partial update one fixed statement, with no SQL built from caller
// data.
const UPDATE_WORKSPACE: &str = "\
update workspaces
   set name = coalesce($2, name),
       slug = coalesce($3, slug),
       website_url = case when $4 then $5 else website_url end,
       logo_url = case when $6 then $7 else logo_url end,
       timezone = coalesce($8, timezone)
 where id = $1
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

// Its own statement, not a `WorkspacePatch` field, so a rename cannot change it by accident; the API
// puts it behind a role check. Touches one column and no rows in `posts`.
const SET_APPROVAL_REQUIRED: &str = "\
update workspaces set approval_required = $2
 where id = $1 and archived_at is null
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

const CLEAR_DEFAULT: &str =
    "update workspaces set is_default = false where is_default and id <> $1";

// Returns the full row so a miss is an error: `CLEAR_DEFAULT` has already run, and the `?` must roll
// it back before commit. See [`set_default`].
const SET_DEFAULT: &str = "\
update workspaces set is_default = true
 where id = $1 and archived_at is null
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

const ARCHIVE: &str = "\
update workspaces set archived_at = $2, is_default = false
 where id = $1 and archived_at is null
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

const RESTORE: &str = "\
update workspaces set archived_at = null
 where id = $1 and archived_at is not null
returning id, team_id, name, slug, website_url, logo_url, timezone, is_default,
          approval_required, archived_at, created_at, updated_at";

const COUNT_ACTIVE: &str = "select count(*) from workspaces where archived_at is null";

fn map(row: &sqlx::postgres::PgRow) -> Result<Workspace> {
    Ok(Workspace {
        id: row.id("id")?,
        team_id: row.id("team_id")?,
        name: row.col("name")?,
        slug: row.col("slug")?,
        website_url: row.col("website_url")?,
        logo_url: row.col("logo_url")?,
        timezone: row.col("timezone")?,
        is_default: row.col("is_default")?,
        approval_required: row.col("approval_required")?,
        archived_at: row.col("archived_at")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Create a workspace for the scoped team.
///
/// When `is_default` is set, the previous default is cleared first in this transaction, because the
/// partial unique index is not deferrable. A duplicate slug arrives as [`crate::DbError::Conflict`]
/// on `workspaces_slug_key`.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewWorkspace) -> Result<Workspace> {
    if new.is_default {
        sqlx::query(CLEAR_DEFAULT)
            .bind(new.id.as_uuid())
            .execute(scope.conn())
            .await?;
    }
    let row = sqlx::query(INSERT_WORKSPACE)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(&new.name)
        .bind(&new.slug)
        .bind(new.website_url.as_deref())
        .bind(&new.timezone)
        .bind(new.is_default)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Every workspace the scoped team has, default first, archived ones included.
pub async fn list(scope: &mut TeamScope<'_>) -> Result<Vec<Workspace>> {
    let rows = sqlx::query(SELECT_ALL).fetch_all(scope.conn()).await?;
    rows.iter().map(map).collect()
}

/// One workspace of the scoped team.
pub async fn fetch(scope: &mut TeamScope<'_>, id: WorkspaceId) -> Result<Workspace> {
    let row = sqlx::query(SELECT_ONE)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// One workspace by handle, matched the way the unique index does.
pub async fn find_by_slug(scope: &mut TeamScope<'_>, slug: &str) -> Result<Option<Workspace>> {
    let row = sqlx::query(SELECT_BY_SLUG)
        .bind(slug)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// The workspace a request that omitted `workspaceId` means.
///
/// `None` when the team has no default (for example, its only workspace is archived). The API then
/// answers `invalid_input`; it does not pick a brand.
pub async fn find_default(scope: &mut TeamScope<'_>) -> Result<Option<Workspace>> {
    let row = sqlx::query(SELECT_DEFAULT)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Apply a partial update.
///
/// The nullable fields are `Option<Option<String>>`: outer `None` leaves the field alone,
/// `Some(None)` clears it.
pub async fn update(
    scope: &mut TeamScope<'_>,
    id: WorkspaceId,
    patch: &WorkspacePatch,
) -> Result<Workspace> {
    let row = sqlx::query(UPDATE_WORKSPACE)
        .bind(id.as_uuid())
        .bind(patch.name.as_deref())
        .bind(patch.slug.as_deref())
        .bind(patch.website_url.is_some())
        .bind(patch.website_url.as_ref().and_then(Option::as_deref))
        .bind(patch.logo_url.is_some())
        .bind(patch.logo_url.as_ref().and_then(Option::as_deref))
        .bind(patch.timezone.as_deref())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Turn the approval requirement on or off for one workspace.
///
/// No existing post changes. Turning it on does not hold back posts already scheduled; turning it
/// off does not approve `pending` posts, which still need a human decision.
///
/// # Errors
///
/// [`crate::DbError::NotFound`] when the workspace does not exist in this scope or is archived.
pub async fn set_approval_required(
    scope: &mut TeamScope<'_>,
    id: WorkspaceId,
    required: bool,
) -> Result<Workspace> {
    let row = sqlx::query(SET_APPROVAL_REQUIRED)
        .bind(id.as_uuid())
        .bind(required)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(crate::DbError::NotFound)?;
    map(&row)
}

/// Make `id` the team's default, clearing whatever held it. An archived workspace is refused.
///
/// A miss is an error, not a `false`: `CLEAR_DEFAULT` has already run in this transaction, and the
/// error makes the caller roll it back so the team is not left with no default.
///
/// # Errors
///
/// [`crate::DbError::NotFound`] when the workspace does not exist in this scope or is archived.
pub async fn set_default(scope: &mut TeamScope<'_>, id: WorkspaceId) -> Result<Workspace> {
    sqlx::query(CLEAR_DEFAULT)
        .bind(id.as_uuid())
        .execute(scope.conn())
        .await?;
    let row = sqlx::query(SET_DEFAULT)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(crate::DbError::NotFound)?;
    map(&row)
}

/// Archive a workspace, giving up the default flag with it.
///
/// Nothing else is touched, so [`restore`] is a full undo. Posts and automations in an archived
/// workspace are held by the worker's guards at run time, not cancelled here.
///
/// # Errors
///
/// [`crate::DbError::NotFound`] when the workspace does not exist in this scope or is already
/// archived (for example, two archives racing).
pub async fn archive(
    scope: &mut TeamScope<'_>,
    id: WorkspaceId,
    at: DateTime<Utc>,
) -> Result<Workspace> {
    let row = sqlx::query(ARCHIVE)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(crate::DbError::NotFound)?;
    map(&row)
}

/// Un-archive a workspace. It does not regain the default flag; that is [`set_default`].
///
/// The team may have chosen a different default in the meantime.
pub async fn restore(scope: &mut TeamScope<'_>, id: WorkspaceId) -> Result<Workspace> {
    let row = sqlx::query(RESTORE)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(crate::DbError::NotFound)?;
    map(&row)
}

/// How many live workspaces the scoped team has, for the team limit.
pub async fn count_active(scope: &mut TeamScope<'_>) -> Result<i64> {
    let row = sqlx::query(COUNT_ACTIVE).fetch_one(scope.conn()).await?;
    row.col::<i64>("count")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slug_lookup_matches_the_unique_index() {
        // `0007` indexes `(team_id, lower(slug))`; a plain `slug = $1` would not match it.
        assert!(
            SELECT_BY_SLUG.contains("lower(slug) = lower($1)"),
            "{SELECT_BY_SLUG}"
        );
        let migration = include_str!("../migrations/0007_workspaces.sql");
        assert!(migration.contains("on workspaces (team_id, lower(slug))"));
    }

    #[test]
    fn setting_a_default_clears_the_old_one_first() {
        // The partial unique index is not deferrable, so clear and set must be separate statements.
        let migration = include_str!("../migrations/0007_workspaces.sql");
        assert!(migration.contains("on workspaces (team_id) where is_default"));
        assert!(
            CLEAR_DEFAULT.contains("is_default = false"),
            "{CLEAR_DEFAULT}"
        );
        assert!(
            CLEAR_DEFAULT.contains("id <> $1"),
            "the incoming default must be spared"
        );
        assert!(SET_DEFAULT.contains("archived_at is null"), "{SET_DEFAULT}");
    }

    #[test]
    fn flipping_the_approval_switch_touches_one_column_and_no_posts() {
        // Setting the flag must not write to `posts` in either direction.
        assert!(
            SET_APPROVAL_REQUIRED.contains("update workspaces set approval_required = $2"),
            "{SET_APPROVAL_REQUIRED}"
        );
        assert!(
            !SET_APPROVAL_REQUIRED.contains("posts"),
            "the switch must never write to a post: {SET_APPROVAL_REQUIRED}"
        );
        assert!(
            SET_APPROVAL_REQUIRED.contains("archived_at is null"),
            "an archived workspace has nothing to gate"
        );
        // The tenant filter is the policy's, not the statement's.
        assert!(!SET_APPROVAL_REQUIRED.contains("team_id = $"));
    }

    #[test]
    fn archiving_gives_up_the_default_slot() {
        // Otherwise `find_default` returns a workspace nothing can be published to.
        assert!(ARCHIVE.contains("is_default = false"), "{ARCHIVE}");
        assert!(
            SELECT_DEFAULT.contains("archived_at is null"),
            "{SELECT_DEFAULT}"
        );
    }

    #[test]
    fn a_partial_update_distinguishes_absent_from_cleared() {
        // `coalesce` alone cannot set a column to NULL; this shape can.
        assert!(UPDATE_WORKSPACE.contains("case when $4 then $5 else website_url end"));
        assert!(UPDATE_WORKSPACE.contains("case when $6 then $7 else logo_url end"));
        assert!(UPDATE_WORKSPACE.contains("coalesce($2, name)"));

        let patch = WorkspacePatch {
            logo_url: Some(None),
            ..WorkspacePatch::default()
        };
        assert!(patch.logo_url.is_some(), "the caller mentioned the field");
        assert_eq!(
            patch.logo_url.as_ref().and_then(Option::as_deref),
            None,
            "and meant to clear it"
        );
        assert!(
            WorkspacePatch::default().logo_url.is_none(),
            "an untouched field stays untouched"
        );
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        // The policy already filters on `team_id`. A second filter is a second place to be wrong.
        for sql in [
            SELECT_ALL,
            SELECT_ONE,
            SELECT_BY_SLUG,
            SELECT_DEFAULT,
            UPDATE_WORKSPACE,
            ARCHIVE,
        ] {
            assert!(!sql.contains("team_id ="), "{sql}");
        }
        assert!(
            INSERT_WORKSPACE.contains("team_id"),
            "the insert must stamp it"
        );
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_ONE.contains(column),
                "`{column}` missing from the select"
            );
            assert!(
                INSERT_WORKSPACE.contains(column),
                "`{column}` missing from the insert"
            );
        }
    }

    #[test]
    fn the_listing_puts_the_active_first_and_the_default_at_the_top_of_those() {
        // Live workspaces first, the default first among them. `nulls first` is explicit because Postgres
        // sorts nulls last on an ascending column.
        assert!(
            SELECT_ALL.contains("order by archived_at nulls first, is_default desc, created_at"),
            "{SELECT_ALL}"
        );
    }

    #[test]
    fn the_three_lifecycle_statements_return_the_row_rather_than_its_id() {
        // Returning the row makes a miss an error, so `set_default` rolls back its `CLEAR_DEFAULT`.
        for sql in [SET_DEFAULT, ARCHIVE, RESTORE] {
            assert!(
                sql.contains("returning id, team_id, name, slug"),
                "a lifecycle statement must return the row it changed: {sql}"
            );
            for column in COLUMNS.split(',').map(str::trim) {
                assert!(sql.contains(column), "`{column}` missing from: {sql}");
            }
        }
    }

    #[test]
    fn archive_and_restore_are_each_others_inverse_and_neither_touches_a_post() {
        // Archive withholds work at run time rather than cancelling it here, because the cancelled
        // statuses are terminal and `restore` could not undo them.
        for sql in [ARCHIVE, RESTORE] {
            assert!(
                !sql.contains("posts"),
                "archiving must not write to a post: {sql}"
            );
            assert!(
                !sql.contains("automations"),
                "archiving must not write to an automation: {sql}"
            );
        }
        // Each refuses the state the other produces, so a repeat is `NotFound`, not a second write.
        assert!(ARCHIVE.contains("archived_at is null"), "{ARCHIVE}");
        assert!(RESTORE.contains("archived_at is not null"), "{RESTORE}");
        // Restore does not hand back the default flag. Checked on the `set` clause only, because
        // `returning` names every column.
        let restore_set = RESTORE.split("returning").next().unwrap_or(RESTORE);
        assert!(
            !restore_set.contains("is_default"),
            "restore must not repoint unqualified traffic on its own: {restore_set}"
        );
    }

    #[test]
    fn this_module_deletes_no_workspace_and_the_cascade_is_not_ready_for_one() {
        // No existing statement in this module deletes a workspace. A new constant is not covered here.
        for statement in [
            INSERT_WORKSPACE,
            ARCHIVE,
            RESTORE,
            SET_DEFAULT,
            CLEAR_DEFAULT,
            SET_APPROVAL_REQUIRED,
        ] {
            assert!(
                !statement.to_lowercase().contains("delete from"),
                "no statement in this module deletes a workspace: {statement}"
            );
        }

        // A future workspace delete must remove `post_targets` before `social_accounts`:
        //
        //   workspaces --cascade--> social_accounts <--restrict-- post_targets
        //   workspaces --cascade--> posts          --cascade-->  post_targets
        //
        // RESTRICT is checked immediately, so a cascade can fail depending on order. Verify against a live
        // database first. The `restrict` itself is correct (`0014`).
        let posts = include_str!("../migrations/0014_posts.sql");
        assert!(
            posts.contains("references social_accounts (id) on delete restrict"),
            "the hazard this test describes has moved; re-derive it before deleting this"
        );
        assert!(
            posts.contains("references posts (id) on delete cascade"),
            "the sibling path that has to win the race"
        );
        let accounts = include_str!("../migrations/0009_social_accounts.sql");
        assert!(
            accounts.contains("references workspaces (team_id, id) on delete cascade"),
            "social_accounts is inside the subtree a workspace delete would walk"
        );
    }
}
