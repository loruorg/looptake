//! Share links: the row a public page and an embed for one Lab take or one asset read. See
//! `0113_share_links.sql`.
//!
//! A row exists exactly while the item is shared: [`put`] writes it and [`delete`] removes it, so a
//! revoked token never resolves again. The token is drawn by the caller (this crate holds no
//! entropy) and is the whole credential. [`resolve`] runs before any tenant is known and yields the
//! team; the item itself is then read under an ordinary [`TeamScope`].

use chrono::{DateTime, Utc};
use looptake_core::{AssetId, TeamId, UserId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::{TeamScope, Unscoped};
use crate::row::RowExt as _;

/// The longest title a link may carry. Kept equal to the column check.
pub const MAX_TITLE: usize = 120;

/// What a link shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareTarget {
    /// A Lab item: one take and its outputs.
    Take(Uuid),
    /// A library asset.
    Asset(AssetId),
}

impl ShareTarget {
    fn columns(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Take(id) => (Some(id), None),
            Self::Asset(id) => (None, Some(id.as_uuid())),
        }
    }

    /// The item's id, which each per-target statement binds as `$1`.
    fn id(self) -> Uuid {
        match self {
            Self::Take(id) => id,
            Self::Asset(id) => id.as_uuid(),
        }
    }

    fn from_columns(take: Option<Uuid>, asset: Option<AssetId>) -> Result<Self> {
        match (take, asset) {
            (Some(take), None) => Ok(Self::Take(take)),
            (None, Some(asset)) => Ok(Self::Asset(asset)),
            // `share_links_one_target` makes this unreachable.
            _ => Err(DbError::InvalidRow {
                detail: "a share link names exactly one take or asset".to_owned(),
            }),
        }
    }
}

/// A live share link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLink {
    pub id: Uuid,
    pub target: ShareTarget,
    /// The path segment of `/s/<token>` and `/embed/<token>`.
    pub token: String,
    pub title: String,
    /// Whether the page shows the prompt.
    pub show_prompt: bool,
    /// Who shared it, while that user exists. `None` for an API key.
    pub created_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Share an item, or change the link it already has.
#[derive(Debug, Clone)]
pub struct ShareEdit {
    /// The id a new row takes. Unused when the item is already shared.
    pub id: Uuid,
    pub target: ShareTarget,
    /// The token a new row takes. Unused when the item is already shared, so its link stays the same.
    pub token: String,
    /// A new title, or `None` to keep the one it has (or `default_title` for a new row).
    pub title: Option<String>,
    /// The title a new row takes when `title` is `None`.
    pub default_title: String,
    /// A new setting, or `None` to keep the one it has (off for a new row).
    pub show_prompt: Option<bool>,
    pub created_by: Option<UserId>,
}

/// What a token resolved to, for a request that has no tenant yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedShare {
    /// The tenant the request is about to become.
    pub team_id: TeamId,
    pub target: ShareTarget,
    pub title: String,
    pub show_prompt: bool,
}

const TAKE_LINK: &str = "\
select id, lab_item_id, asset_id, token, title, show_prompt, created_by, created_at, updated_at
  from share_links where lab_item_id = $1";

const ASSET_LINK: &str = "\
select id, lab_item_id, asset_id, token, title, show_prompt, created_by, created_at, updated_at
  from share_links where asset_id = $1";

const DELETE_TAKE_LINK: &str = "delete from share_links where lab_item_id = $1";
const DELETE_ASSET_LINK: &str = "delete from share_links where asset_id = $1";

// One statement per target, because each conflicts on its own partial index. `xmax = 0` is true
// for a row this statement inserted and false for one it updated.
const PUT_TAKE: &str = "\
insert into share_links (id, team_id, lab_item_id, asset_id, token, title, show_prompt, created_by)
values ($1, $2, $3, $4, $5, coalesce($6, $7), coalesce($8, false), $9)
on conflict (lab_item_id) where lab_item_id is not null
do update set title = coalesce($6, share_links.title),
              show_prompt = coalesce($8, share_links.show_prompt)
returning id, lab_item_id, asset_id, token, title, show_prompt, created_by, created_at,
          updated_at, (xmax = 0) as created";

const PUT_ASSET: &str = "\
insert into share_links (id, team_id, lab_item_id, asset_id, token, title, show_prompt, created_by)
values ($1, $2, $3, $4, $5, coalesce($6, $7), coalesce($8, false), $9)
on conflict (asset_id) where asset_id is not null
do update set title = coalesce($6, share_links.title),
              show_prompt = coalesce($8, share_links.show_prompt)
returning id, lab_item_id, asset_id, token, title, show_prompt, created_by, created_at,
          updated_at, (xmax = 0) as created";

const RESOLVE: &str = "\
select team_id, lab_item_id, asset_id, title, show_prompt
  from looptake_resolve_share_link($1)";

fn map(row: &sqlx::postgres::PgRow) -> Result<ShareLink> {
    Ok(ShareLink {
        id: row.col("id")?,
        target: ShareTarget::from_columns(row.col("lab_item_id")?, row.opt_id("asset_id")?)?,
        token: row.col("token")?,
        title: row.col("title")?,
        show_prompt: row.col("show_prompt")?,
        created_by: row.opt_id("created_by")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// The live link of one item, if it is shared.
///
/// # Errors
///
/// Whatever the driver reports.
pub async fn of_target(
    scope: &mut TeamScope<'_>,
    target: ShareTarget,
) -> Result<Option<ShareLink>> {
    let sql = match target {
        ShareTarget::Take(_) => TAKE_LINK,
        ShareTarget::Asset(_) => ASSET_LINK,
    };
    let row = sqlx::query(sql)
        .bind(target.id())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Share an item, or change its link's title or prompt setting. The second value is `true` when
/// this call made the link.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a blank or long title, and whatever the driver reports, which
/// includes a foreign key error for an item that is not this team's.
pub async fn put(scope: &mut TeamScope<'_>, edit: &ShareEdit) -> Result<(ShareLink, bool)> {
    let title = edit.title.as_deref().map(str::trim);
    for candidate in [title, Some(edit.default_title.trim())]
        .into_iter()
        .flatten()
    {
        if candidate.is_empty() || candidate.chars().count() > MAX_TITLE {
            // Also refused by the CHECK; this error names the field.
            return Err(DbError::InvalidRow {
                detail: "a share link's title is 1 to 120 characters".to_owned(),
            });
        }
    }
    let (take, asset) = edit.target.columns();
    let sql = match edit.target {
        ShareTarget::Take(_) => PUT_TAKE,
        ShareTarget::Asset(_) => PUT_ASSET,
    };
    let row = sqlx::query(sql)
        .bind(edit.id)
        .bind(scope.team().as_uuid())
        .bind(take)
        .bind(asset)
        .bind(&edit.token)
        .bind(title)
        .bind(edit.default_title.trim())
        .bind(edit.show_prompt)
        .bind(edit.created_by.map(UserId::as_uuid))
        .fetch_one(scope.conn())
        .await?;
    Ok((map(&row)?, row.col("created")?))
}

/// Revoke an item's link. `false` when it had none.
///
/// # Errors
///
/// Whatever the driver reports.
pub async fn delete(scope: &mut TeamScope<'_>, target: ShareTarget) -> Result<bool> {
    let sql = match target {
        ShareTarget::Take(_) => DELETE_TAKE_LINK,
        ShareTarget::Asset(_) => DELETE_ASSET_LINK,
    };
    let done = sqlx::query(sql)
        .bind(target.id())
        .execute(scope.conn())
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Resolve a token for a caller who has no tenant.
///
/// Takes [`Unscoped`], like [`crate::reports::resolve`]: this call decides the team. An unknown and
/// a revoked token both answer `None`.
///
/// # Errors
///
/// Whatever the driver reports.
pub async fn resolve(unscoped: Unscoped<'_>, token: &str) -> Result<Option<ResolvedShare>> {
    let row = sqlx::query(RESOLVE)
        .bind(token)
        .fetch_optional(unscoped.pool())
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ResolvedShare {
        team_id: row.id("team_id")?,
        target: ShareTarget::from_columns(row.col("lab_item_id")?, row.opt_id("asset_id")?)?,
        title: row.col("title")?,
        show_prompt: row.col("show_prompt")?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0113_share_links.sql");

    /// The columns [`map`] reads.
    const COLUMNS: &str = "id, lab_item_id, asset_id, token, title, show_prompt, created_by, \
                           created_at, updated_at";

    #[test]
    fn the_crossing_is_locked_down_and_the_table_is_policied() {
        // A `security definer` function anyone could run would turn a guessed token into a team.
        assert!(
            MIGRATION
                .contains("revoke all on function looptake_resolve_share_link(text) from public")
        );
        assert!(MIGRATION.contains(
            "grant execute on function looptake_resolve_share_link(text) to looptake_app"
        ));
        assert!(MIGRATION.contains("select looptake_enable_tenant_rls('share_links', false)"));
        assert!(
            MIGRATION
                .contains("grant select, insert, update, delete on share_links to looptake_app")
        );
        assert!(MIGRATION.contains("select looptake_assert_rls_complete();"));
        assert!(MIGRATION.contains("select looptake_assert_functions_locked_down();"));
    }

    #[test]
    fn a_link_names_one_item_of_its_own_team() {
        assert!(MIGRATION.contains("check (num_nonnulls(lab_item_id, asset_id) = 1)"));
        assert!(MIGRATION.contains("foreign key (team_id, lab_item_id)"));
        assert!(MIGRATION.contains("foreign key (team_id, asset_id)"));
        assert!(MIGRATION.contains("on share_links (lab_item_id) where lab_item_id is not null"));
        assert!(MIGRATION.contains("on share_links (asset_id) where asset_id is not null"));
    }

    #[test]
    fn the_resolver_hands_back_no_token_and_no_creator() {
        // The page needs the team, the item and the two settings; nothing about who shared it.
        assert!(!RESOLVE.contains("created_by") && !RESOLVE.contains("token,"));
    }

    #[test]
    fn sharing_again_keeps_the_token_and_changes_only_the_settings() {
        for sql in [PUT_TAKE, PUT_ASSET] {
            let update = sql.split("do update set").nth(1).expect("an upsert");
            let set = update.split("returning").next().expect("a set list");
            assert!(!set.contains("token") && !set.contains("id ="), "{set}");
        }
        // Catches a column added to `map` but not to a statement, which fails only at runtime.
        for sql in [PUT_TAKE, PUT_ASSET, TAKE_LINK, ASSET_LINK] {
            for column in COLUMNS.split(", ") {
                assert!(sql.contains(column.trim()), "a statement omits {column}");
            }
        }
    }

    #[test]
    fn the_target_round_trips_through_its_columns() {
        let take = ShareTarget::Take(Uuid::nil());
        let (a, b) = take.columns();
        assert_eq!(
            ShareTarget::from_columns(a, b.map(AssetId::from_uuid)).expect("one"),
            take
        );
        assert!(ShareTarget::from_columns(None, None).is_err());
    }
}
