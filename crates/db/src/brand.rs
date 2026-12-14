//! Brand context: one row per workspace, read by every generator.
//!
//! Written by upsert (`on conflict (workspace_id) do update`), because re-crawls are common and
//! read-then-branch would race. On conflict the row keeps its id; nothing references it by id.
//! Palette is three columns (read field by field); angles are one JSON array (read whole).

use chrono::{DateTime, Utc};
use looptake_core::{BrandContext, ContentAngle, Palette, WorkspaceId};
use uuid::Uuid;

use crate::error::Result;
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A stored brand context, with the storage identity the domain type does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBrandContext {
    /// The row's id. Nothing points at it; the workspace is the key everyone uses.
    pub id: Uuid,
    /// The domain value, exactly as `crates/agent` produced it.
    pub context: BrandContext,
    /// When the row was first written.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

const INSERT_CONTEXT: &str = "\
insert into brand_contexts (id, team_id, workspace_id, identity, audience, tone, value_props,
                            keywords, competitors, content_angles, palette_bg, palette_fg,
                            palette_accent, logo_url, source_url, refreshed_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
on conflict (workspace_id) do update
   set identity = excluded.identity,
       audience = excluded.audience,
       tone = excluded.tone,
       value_props = excluded.value_props,
       keywords = excluded.keywords,
       competitors = excluded.competitors,
       content_angles = excluded.content_angles,
       palette_bg = excluded.palette_bg,
       palette_fg = excluded.palette_fg,
       palette_accent = excluded.palette_accent,
       logo_url = excluded.logo_url,
       source_url = excluded.source_url,
       refreshed_at = excluded.refreshed_at
returning id, workspace_id, identity, audience, tone, value_props, keywords, competitors,
          content_angles, palette_bg, palette_fg, palette_accent, logo_url, source_url,
          refreshed_at, created_at, updated_at";

const SELECT_CONTEXT: &str = "\
select id, workspace_id, identity, audience, tone, value_props, keywords, competitors,
       content_angles, palette_bg, palette_fg, palette_accent, logo_url, source_url,
       refreshed_at, created_at, updated_at
  from brand_contexts
 where workspace_id = $1";

const SELECT_STALE: &str = "\
select id, workspace_id, identity, audience, tone, value_props, keywords, competitors,
       content_angles, palette_bg, palette_fg, palette_accent, logo_url, source_url,
       refreshed_at, created_at, updated_at
  from brand_contexts
 where refreshed_at < $1
 order by refreshed_at, id
 limit $2";

const TOUCH_REFRESHED: &str =
    "update brand_contexts set refreshed_at = $2 where workspace_id = $1 returning workspace_id";

const DELETE_CONTEXT: &str =
    "delete from brand_contexts where workspace_id = $1 returning workspace_id";

fn map(row: &sqlx::postgres::PgRow) -> Result<StoredBrandContext> {
    Ok(StoredBrandContext {
        id: row.col("id")?,
        context: BrandContext {
            workspace_id: row.id("workspace_id")?,
            identity: row.col("identity")?,
            audience: row.col("audience")?,
            tone: row.col("tone")?,
            value_props: row.col("value_props")?,
            content_angles: row.json::<Vec<ContentAngle>>("content_angles")?,
            keywords: row.col("keywords")?,
            competitors: row.col("competitors")?,
            palette: Palette {
                bg: row.col("palette_bg")?,
                fg: row.col("palette_fg")?,
                accent: row.col("palette_accent")?,
            },
            logo_url: row.col("logo_url")?,
            source_url: row.col("source_url")?,
            refreshed_at: row.col("refreshed_at")?,
        },
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Write the crawl's result, replacing whatever was there. `context.validate()` runs first for a
/// clear per-field error. `id` is used only when the row is new.
pub async fn upsert(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    context: &BrandContext,
) -> Result<StoredBrandContext> {
    context.validate()?;
    let angles = serde_json::to_value(&context.content_angles)
        .map_err(|err| crate::DbError::decode("content_angles", err))?;

    let row = sqlx::query(INSERT_CONTEXT)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(context.workspace_id.as_uuid())
        .bind(&context.identity)
        .bind(&context.audience)
        .bind(&context.tone)
        .bind(&context.value_props)
        .bind(&context.keywords)
        .bind(&context.competitors)
        .bind(angles)
        .bind(&context.palette.bg)
        .bind(&context.palette.fg)
        .bind(&context.palette.accent)
        .bind(context.logo_url.as_deref())
        .bind(&context.source_url)
        .bind(context.refreshed_at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The context for one workspace. `None` means the site has not been analysed yet.
pub async fn find(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
) -> Result<Option<StoredBrandContext>> {
    let row = sqlx::query(SELECT_CONTEXT)
        .bind(workspace_id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Contexts of the scoped team last crawled before `before`, oldest first. Scoped, because forced RLS
/// hides every row from an unscoped sweep; the nightly refresh is one job per team (see [`crate::jobs`]).
pub async fn stale(
    scope: &mut TeamScope<'_>,
    before: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<StoredBrandContext>> {
    let rows = sqlx::query(SELECT_STALE)
        .bind(before)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Move `refreshed_at` forward without rewriting the context, for a re-crawl that found no change.
///
/// Leaves the content columns alone. `updated_at` still moves: `0001`'s trigger has no `when` clause.
/// Nothing reads `updated_at` here. [`a_touch_does_not_pretend_the_brand_was_edited`] pins this.
pub async fn mark_refreshed(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(TOUCH_REFRESHED)
        .bind(workspace_id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Drop a workspace's context so the next analyse starts from nothing.
pub async fn delete(scope: &mut TeamScope<'_>, workspace_id: WorkspaceId) -> Result<bool> {
    let row = sqlx::query(DELETE_CONTEXT)
        .bind(workspace_id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upsert_conflicts_on_the_key_the_migration_declares() {
        // `brand_contexts_workspace_key` is `unique (workspace_id)`. Naming any other column in the
        // `on conflict` clause makes the statement fail at runtime with "no unique or exclusion
        // constraint matching", which is a 500 on the analyse path and nowhere else.
        let migration = include_str!("../migrations/0008_brand_contexts.sql");
        assert!(migration.contains("brand_contexts_workspace_key unique (workspace_id)"));
        assert!(
            INSERT_CONTEXT.contains("on conflict (workspace_id) do update"),
            "{INSERT_CONTEXT}"
        );
    }

    #[test]
    fn the_upsert_rewrites_every_field_the_crawl_produces() {
        // A field left out of the `do update` set keeps its old value silently, so a rebrand shows
        // up in the identity and not in the palette — and nothing anywhere says the row is half
        // old. Checked field by field against the domain type's own shape.
        for field in [
            "identity",
            "audience",
            "tone",
            "value_props",
            "keywords",
            "competitors",
            "content_angles",
            "palette_bg",
            "palette_fg",
            "palette_accent",
            "logo_url",
            "source_url",
            "refreshed_at",
        ] {
            assert!(
                INSERT_CONTEXT.contains(&format!("{field} = excluded.{field}")),
                "`{field}` is inserted but never updated on conflict"
            );
        }
    }

    #[test]
    fn the_row_id_is_not_rewritten_by_a_re_analyse() {
        // The conflict path must leave the stored id alone. Rewriting it would be harmless today —
        // nothing references a brand context by id — and would stop being harmless the moment
        // something did, with no test to notice.
        assert!(
            !INSERT_CONTEXT.contains("id = excluded.id"),
            "{INSERT_CONTEXT}"
        );
    }

    #[test]
    fn the_stale_sweep_reads_the_index_the_migration_built() {
        // `0008` indexes `refreshed_at` precisely for this query. Ordering by anything else turns
        // the nightly sweep into a sort of the whole table.
        let migration = include_str!("../migrations/0008_brand_contexts.sql");
        assert!(
            migration.contains("brand_contexts_refreshed_idx on brand_contexts (refreshed_at)")
        );
        assert!(
            SELECT_STALE.contains("order by refreshed_at"),
            "{SELECT_STALE}"
        );
        assert!(SELECT_STALE.contains("refreshed_at < $1"), "{SELECT_STALE}");
    }

    #[test]
    fn every_statement_binds_and_none_of_them_repeats_the_tenant() {
        for sql in [
            SELECT_CONTEXT,
            SELECT_STALE,
            TOUCH_REFRESHED,
            DELETE_CONTEXT,
        ] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
            assert!(sql.contains('$'), "{sql}");
        }
        assert!(
            INSERT_CONTEXT.contains("team_id"),
            "the insert must stamp it"
        );
    }

    #[test]
    fn a_touch_does_not_pretend_the_brand_was_edited() {
        // Only `refreshed_at`: every content column the upsert writes must stay out, checked one by one.
        assert!(
            TOUCH_REFRESHED.contains("set refreshed_at = $2"),
            "{TOUCH_REFRESHED}"
        );
        for field in [
            "identity",
            "audience",
            "tone",
            "value_props",
            "keywords",
            "competitors",
            "content_angles",
            "palette_bg",
            "palette_fg",
            "palette_accent",
            "logo_url",
            "source_url",
        ] {
            assert!(
                !TOUCH_REFRESHED.contains(field),
                "`{field}` is a content column and a touch must not write it: {TOUCH_REFRESHED}"
            );
        }

        // `looptake_attach_updated_at` is unconditional, so `updated_at` moves on this statement too. A
        // `when` clause here would change behaviour and the doc above.
        let foundation = include_str!("../migrations/0001_foundation.sql");
        let attach = foundation
            .split_once("create or replace function looptake_attach_updated_at")
            .expect("0001 must still define the trigger attacher")
            .1;
        let body = attach.split_once("$$;").expect("a plpgsql body").0;
        assert!(
            body.contains("create trigger %I before update on %I for each row"),
            "the shape this claim was measured against has changed: {body}"
        );
        assert!(
            !body.contains(" when "),
            "the trigger is now conditional, so `mark_refreshed` may no longer move `updated_at` \
             and the doc comment on it has to be rewritten: {body}"
        );
    }
}
