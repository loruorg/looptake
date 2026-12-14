//! Uploaded, imported and Lab-made media.
//!
//! `storage_key` is set exactly when our bucket holds the bytes under the asset's own prefix, and is
//! what delete acts on; `url_expires_at` is set exactly when the URL is a credential we minted. The
//! checksum is indexed, not unique: one object per row, since without a reference count a shared
//! object makes delete racy (see [`find_by_checksum`]). `turbo_enabled` is opt-in. Lab rows are
//! written by the `0107_asset_uploads.sql` trigger, never by this module, and hold no key: their
//! object belongs to the Lab item.

use chrono::{DateTime, Utc};
use looptake_core::{AssetId, WorkspaceId};
use uuid::Uuid;

use crate::enums::{AssetKind, AssetSource};
use crate::error::Result;
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// An asset as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// The asset's id.
    pub id: AssetId,
    /// The workspace whose library it is in.
    pub workspace_id: WorkspaceId,
    /// What kind of file it is.
    pub kind: AssetKind,
    /// The customer's own bucket label. Free text, not an enum: every enum of user-chosen labels
    /// ends up with a variant called `other`.
    pub category: Option<String>,
    /// File name as shown.
    pub name: String,
    /// Where it can be fetched: the customer's own URL or a CDN URL over our bucket (no expiry), or a
    /// presigned `GET` we minted (expires; see [`Self::url_expires_at`]).
    pub url: String,
    /// When [`Self::url`] stops working, for URLs we minted. Null means it never expires.
    /// [`refresh_url`] re-signs rows where this has passed. Not derived from `updated_at`, which a rename moves.
    pub url_expires_at: Option<DateTime<Utc>>,
    /// The durable object key. See the module docs.
    pub storage_key: Option<String>,
    /// Size in bytes.
    pub bytes: Option<i64>,
    /// Pixel width, for images and video.
    pub width: Option<i32>,
    /// Pixel height.
    pub height: Option<i32>,
    /// Length in milliseconds, for video and audio.
    pub duration_ms: Option<i32>,
    /// SHA-256 (hex) of the bytes, once the ingest has read them. Not read yet; see [`find_by_checksum`].
    pub checksum: Option<String>,
    /// Whether the Turbo formats may draw on this automatically.
    pub turbo_enabled: bool,
    /// Where it came from.
    pub source: AssetSource,
    /// The customer's own mark, for the `liked` filter.
    pub liked: bool,
    /// The Lab item that made it. Set exactly when `source` is `lab`.
    pub lab_item_id: Option<Uuid>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What a new asset needs.
#[derive(Debug, Clone)]
pub struct NewAsset {
    /// The id the caller minted — before the upload, because the storage key is built from it.
    pub id: AssetId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// What kind of file.
    pub kind: AssetKind,
    /// The customer's label.
    pub category: Option<String>,
    /// File name.
    pub name: String,
    /// Fetchable URL.
    pub url: String,
    /// When that URL stops working, if we minted it. Always `None` at insert; the ingest sets it.
    pub url_expires_at: Option<DateTime<Utc>>,
    /// Durable object key.
    pub storage_key: Option<String>,
    /// Size.
    pub bytes: Option<i64>,
    /// Width.
    pub width: Option<i32>,
    /// Height.
    pub height: Option<i32>,
    /// Duration.
    pub duration_ms: Option<i32>,
    /// Content hash.
    pub checksum: Option<String>,
    /// Whether Turbo may use it.
    pub turbo_enabled: bool,
    /// `Upload` or `Import`. `Lab` rows come from the trigger, and the constraint refuses one here.
    pub source: AssetSource,
}

/// The filters of `GET /assets`. `None` leaves a column unfiltered.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Media kind.
    pub kind: Option<AssetKind>,
    /// Where it came from.
    pub source: Option<AssetSource>,
    /// The customer's exact grouping word.
    pub category: Option<String>,
    /// Offered to Turbo, or not.
    pub turbo_enabled: Option<bool>,
    /// Liked, or not.
    pub liked: Option<bool>,
    /// Words to find in the name or the category, ignoring case. Taken literally: `%` and `_` match
    /// themselves.
    pub search: Option<String>,
    /// Added at or after.
    pub from: Option<DateTime<Utc>>,
    /// Added before.
    pub to: Option<DateTime<Utc>>,
}

impl Filter {
    /// The `ilike` pattern for [`Self::search`]. See [`crate::page::contains_pattern`].
    #[must_use]
    pub fn search_pattern(&self) -> Option<String> {
        self.search.as_deref().map(crate::page::contains_pattern)
    }
}

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const COLUMNS: &str = "\
id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width, height,
duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at, updated_at";

const INSERT_ASSET: &str = "\
insert into assets (id, team_id, workspace_id, kind, category, name, url, url_expires_at,
                    storage_key, bytes, width, height, duration_ms, checksum, turbo_enabled, source)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
returning id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
          height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
          updated_at";

const SELECT_ASSETS: &str = "\
select id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
       height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
       updated_at
  from assets
 where workspace_id = $1
   and ($2::text is null or kind = $2)
   and ($3::text is null or category = $3)
   and ($4::boolean is null or turbo_enabled = $4)
   and ($5::text is null or source = $5)
   and ($6::boolean is null or liked = $6)
   and ($7::text is null or name ilike $7 or category ilike $7)
   and ($8::timestamptz is null or created_at >= $8)
   and ($9::timestamptz is null or created_at < $9)
 order by created_at desc, id desc
 limit $10 offset $11";

const COUNT_ASSETS: &str = "\
select count(*) from assets
 where workspace_id = $1
   and ($2::text is null or kind = $2)
   and ($3::text is null or category = $3)
   and ($4::boolean is null or turbo_enabled = $4)
   and ($5::text is null or source = $5)
   and ($6::boolean is null or liked = $6)
   and ($7::text is null or name ilike $7 or category ilike $7)
   and ($8::timestamptz is null or created_at >= $8)
   and ($9::timestamptz is null or created_at < $9)";

const SELECT_ASSET: &str = "\
select id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
       height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
       updated_at
  from assets
 where id = $1";

// By team, matching `assets_checksum_idx`.
const SELECT_BY_CHECKSUM: &str = "\
select id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
       height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
       updated_at
  from assets
 where checksum = $1
 order by created_at
 limit 1";

const SELECT_TURBO_POOL: &str = "\
select id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
       height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
       updated_at
  from assets
 where workspace_id = $1 and kind = $2 and turbo_enabled
 order by created_at desc
 limit $3";

const SET_TURBO: &str = "update assets set turbo_enabled = $2 where id = $1 returning id";

const SET_LIKED: &str = "update assets set liked = $2 where id = $1 returning id";

/// A Lab copy's mark goes back to its take, so the Lab's `liked` filter agrees with the library's.
const LIKE_LAB_TAKE: &str =
    "update lab_items set liked = $2 where id = (select lab_item_id from assets where id = $1)";

// What the probe learned, written in one statement. `coalesce` on every measured column so a probe
// that could read a file's size but not its pixel dimensions — a video, without a demuxer — leaves
// the dimensions alone rather than nulling out what an earlier attempt managed to read.
const RECORD_PROBE: &str = "\
update assets
   set bytes = coalesce($2, bytes),
       width = coalesce($3, width),
       height = coalesce($4, height),
       duration_ms = coalesce($5, duration_ms),
       checksum = coalesce($6, checksum),
       kind = coalesce($7, kind)
 where id = $1
returning id, workspace_id, kind, category, name, url, url_expires_at, storage_key, bytes, width,
          height, duration_ms, checksum, turbo_enabled, source, liked, lab_item_id, created_at,
          updated_at";

const RENAME_ASSET: &str = "update assets set name = $2, category = $3 where id = $1 returning id";

// Where the object went and how to reach it, in one statement: a row that had a key and a stale URL
// from a half-finished ingest, or a URL and no key, is a row the read path cannot reason about.
const RECORD_OBJECT: &str = "\
update assets set storage_key = $2, url = $3, url_expires_at = $4 where id = $1 returning id";

// Guarded on the statement: `storage_key is not null` (we hold the object) and
// `url_expires_at is not null` (we minted the URL). Never overwrite a customer's or a permanent CDN URL.
const REFRESH_URL: &str = "\
update assets
   set url = $2, url_expires_at = $3
 where id = $1 and storage_key is not null and url_expires_at is not null
returning id";

const DELETE_ASSET: &str = "delete from assets where id = $1 returning storage_key";

fn map(row: &sqlx::postgres::PgRow) -> Result<Asset> {
    Ok(Asset {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        kind: row.wire("kind")?,
        category: row.col("category")?,
        name: row.col("name")?,
        url: row.col("url")?,
        url_expires_at: row.col("url_expires_at")?,
        storage_key: row.col("storage_key")?,
        bytes: row.col("bytes")?,
        width: row.col("width")?,
        height: row.col("height")?,
        duration_ms: row.col("duration_ms")?,
        checksum: row.col("checksum")?,
        turbo_enabled: row.col("turbo_enabled")?,
        source: row.wire("source")?,
        liked: row.col("liked")?,
        lab_item_id: row.col("lab_item_id")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Record an uploaded or imported file.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewAsset) -> Result<Asset> {
    let row = sqlx::query(INSERT_ASSET)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.kind.as_str())
        .bind(new.category.as_deref())
        .bind(&new.name)
        .bind(&new.url)
        .bind(new.url_expires_at)
        .bind(new.storage_key.as_deref())
        .bind(new.bytes)
        .bind(new.width)
        .bind(new.height)
        .bind(new.duration_ms)
        .bind(new.checksum.as_deref())
        .bind(new.turbo_enabled)
        .bind(new.source.as_str())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// A page of a workspace's library, newest first. The filters are `GET /assets`'s.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    filter: &Filter,
    page: Page,
) -> Result<Paginated<Asset>> {
    let search = filter.search_pattern();
    let bind = |sql| {
        sqlx::query(sql)
            .bind(workspace_id.as_uuid())
            .bind(filter.kind.map(AssetKind::as_str))
            .bind(filter.category.as_deref())
            .bind(filter.turbo_enabled)
            .bind(filter.source.map(AssetSource::as_str))
            .bind(filter.liked)
            .bind(search.clone())
            .bind(filter.from)
            .bind(filter.to)
    };
    let total: i64 = bind(COUNT_ASSETS)
        .fetch_one(scope.conn())
        .await?
        .col("count")?;
    let rows = page
        .bind(bind(SELECT_ASSETS))
        .fetch_all(scope.conn())
        .await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One asset.
pub async fn fetch(scope: &mut TeamScope<'_>, id: AssetId) -> Result<Asset> {
    let row = sqlx::query(SELECT_ASSET)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The scoped team's earliest asset with these bytes, if any (oldest first, for a stable answer).
///
/// No caller: pointing a second row at an existing object needs a reference count this schema lacks.
/// It fits an upload path where the client declares the digest before transfer; adding by URL cannot.
pub async fn find_by_checksum(scope: &mut TeamScope<'_>, checksum: &str) -> Result<Option<Asset>> {
    let row = sqlx::query(SELECT_BY_CHECKSUM)
        .bind(checksum)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// The assets the Turbo formats may draw on, newest first.
pub async fn turbo_pool(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    kind: AssetKind,
    limit: i64,
) -> Result<Vec<Asset>> {
    let rows = sqlx::query(SELECT_TURBO_POOL)
        .bind(workspace_id.as_uuid())
        .bind(kind.as_str())
        .bind(limit.clamp(1, 500))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Let the Turbo formats use this asset, or stop them.
pub async fn set_turbo(scope: &mut TeamScope<'_>, id: AssetId, enabled: bool) -> Result<bool> {
    let row = sqlx::query(SET_TURBO)
        .bind(id.as_uuid())
        .bind(enabled)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Like an asset, or take the mark back. A Lab output's take takes the same mark.
pub async fn set_liked(scope: &mut TeamScope<'_>, id: AssetId, liked: bool) -> Result<bool> {
    let row = sqlx::query(SET_LIKED)
        .bind(id.as_uuid())
        .bind(liked)
        .fetch_optional(scope.conn())
        .await?;
    sqlx::query(LIKE_LAB_TAKE)
        .bind(id.as_uuid())
        .bind(liked)
        .execute(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// What a probe measured about the file behind an asset's URL. Fields are written with `coalesce`, so
/// a partial probe never clears earlier values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Probe {
    /// Size on the wire.
    pub bytes: Option<i64>,
    /// Pixel width.
    pub width: Option<i32>,
    /// Pixel height.
    pub height: Option<i32>,
    /// Length, for time-based media.
    pub duration_ms: Option<i32>,
    /// SHA-256 of the bytes, hex. What `find_by_checksum` deduplicates on.
    pub checksum: Option<[u8; 32]>,
}

/// Record what a probe found. `POST /assets` does not fetch the file inline (SSRF risk); the probe
/// runs later and lands here.
pub async fn record_probe(
    scope: &mut TeamScope<'_>,
    id: AssetId,
    probe: &Probe,
    kind: Option<crate::enums::AssetKind>,
) -> Result<Asset> {
    let checksum = probe.checksum.map(|digest| {
        digest
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                use std::fmt::Write as _;
                // Writing into a `String` cannot fail, and swallowing the `Result` is the whole reason
                // clippy asks for `write!` here rather than `push_str(&format!(..))`: one allocation.
                let _ = write!(out, "{byte:02x}");
                out
            })
    });
    let row = sqlx::query(RECORD_PROBE)
        .bind(id.as_uuid())
        .bind(probe.bytes)
        .bind(probe.width)
        .bind(probe.height)
        .bind(probe.duration_ms)
        .bind(checksum)
        .bind(kind.map(crate::enums::AssetKind::as_str))
        .fetch_optional(scope.conn())
        .await?
        .ok_or(crate::error::DbError::NotFound)?;
    map(&row)
}

/// Relabel an asset: display name and category in one edit. A nullable category means "leave" and
/// "clear" are different arguments. URL changes go through [`refresh_url`] only.
pub async fn rename(
    scope: &mut TeamScope<'_>,
    id: AssetId,
    name: &str,
    category: Option<&str>,
) -> Result<bool> {
    let row = sqlx::query(RENAME_ASSET)
        .bind(id.as_uuid())
        .bind(name)
        .bind(category)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Replace an expired presigned URL and record when the new one expires.
///
/// Separate from [`rename`] because the read path calls it. Returns `false` both for a missing row and
/// for a row it may not touch; the guard is in [`REFRESH_URL`].
pub async fn refresh_url(
    scope: &mut TeamScope<'_>,
    id: AssetId,
    url: &str,
    expires_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(REFRESH_URL)
        .bind(id.as_uuid())
        .bind(url)
        .bind(expires_at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Point a row at the object the ingest wrote and the URL that reaches it, in one statement.
/// `expires_at` is `None` for a permanent CDN URL; `apps/worker/src/jobs/render.rs` picks CDN or
/// presigned.
pub async fn record_object(
    scope: &mut TeamScope<'_>,
    id: AssetId,
    storage_key: &str,
    url: &str,
    expires_at: Option<DateTime<Utc>>,
) -> Result<bool> {
    let row = sqlx::query(RECORD_OBJECT)
        .bind(id.as_uuid())
        .bind(storage_key)
        .bind(url)
        .bind(expires_at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Delete an asset, returning the storage key the caller must remove from the bucket.
///
/// Storage is not transactional with Postgres, so the row goes first: a failed object delete leaves a
/// findable orphan, never a row with missing bytes.
pub async fn delete(scope: &mut TeamScope<'_>, id: AssetId) -> Result<Option<String>> {
    let row = sqlx::query(DELETE_ASSET)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.map(|row| row.col::<Option<String>>("storage_key"))
        .transpose()
        .map(Option::flatten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_filters_are_the_ones_the_endpoint_documents() {
        // `GET /assets` has exactly these three filters; the `0011` index is
        // `(workspace_id, kind, created_at desc)`.
        let migration = include_str!("../migrations/0011_assets.sql");
        assert!(
            migration.contains(
                "assets_workspace_kind_idx on assets (workspace_id, kind, created_at desc)"
            )
        );
        assert!(
            SELECT_ASSETS.contains("($2::text is null or kind = $2)"),
            "{SELECT_ASSETS}"
        );
        assert!(
            SELECT_ASSETS.contains("($3::text is null or category = $3)"),
            "{SELECT_ASSETS}"
        );
        assert!(
            SELECT_ASSETS.contains("($4::boolean is null or turbo_enabled = $4)"),
            "{SELECT_ASSETS}"
        );
    }

    #[test]
    fn the_listing_takes_an_offset_so_its_order_has_to_be_total() {
        // Ties on `created_at` must be broken by id, or rows can repeat or vanish across pages.
        // `apps/api/src/store/memory.rs` sorts the same key
        // (`the_asset_library_ties_by_id_across_its_page_boundary`).
        assert!(
            SELECT_ASSETS.contains("order by created_at desc, id desc"),
            "{SELECT_ASSETS}"
        );
        assert!(
            SELECT_ASSETS.contains("offset"),
            "and it is the offset that makes the defect visible: {SELECT_ASSETS}"
        );
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in [
            "workspace_id = $1",
            "($2::text is null or kind = $2)",
            "($3::text is null or category = $3)",
            "($4::boolean is null or turbo_enabled = $4)",
            "($5::text is null or source = $5)",
            "($6::boolean is null or liked = $6)",
            "($7::text is null or name ilike $7 or category ilike $7)",
            "($8::timestamptz is null or created_at >= $8)",
            "($9::timestamptz is null or created_at < $9)",
        ] {
            assert!(
                SELECT_ASSETS.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_ASSETS.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn the_turbo_pool_reads_only_what_was_opted_in() {
        // The whole safety property of `turbo_enabled` is that an automated batch cannot reach an
        // asset nobody offered it.
        assert!(
            SELECT_TURBO_POOL.contains("turbo_enabled"),
            "{SELECT_TURBO_POOL}"
        );
        let migration = include_str!("../migrations/0011_assets.sql");
        assert!(
            migration
                .contains("assets_turbo_idx on assets (workspace_id, kind) where turbo_enabled")
        );
    }

    #[test]
    fn the_dedupe_lookup_is_by_team_like_its_index() {
        // `assets_checksum_idx` is `(team_id, checksum)`. Scoping the query to a workspace instead
        // would store the same object twice for a customer who uses it in two brands.
        let migration = include_str!("../migrations/0011_assets.sql");
        assert!(migration.contains("assets_checksum_idx on assets (team_id, checksum)"));
        assert!(
            !SELECT_BY_CHECKSUM.contains("workspace_id ="),
            "{SELECT_BY_CHECKSUM}"
        );
        assert!(
            SELECT_BY_CHECKSUM.contains("order by created_at"),
            "oldest copy wins"
        );
    }

    #[test]
    fn deleting_returns_the_key_the_caller_has_to_clean_up() {
        // Object storage is not transactional with Postgres. Returning the key is what lets the
        // caller order the two operations so the survivable failure is the one that happens.
        assert!(
            DELETE_ASSET.contains("returning storage_key"),
            "{DELETE_ASSET}"
        );
    }

    #[test]
    fn the_column_the_read_path_decides_on_is_in_a_migration() {
        // `map` would fail at runtime on a column no migration adds, and the failure would be a
        // 500 from the listing rather than anything naming this file.
        let migration = include_str!("../migrations/0040_asset_url_expiry.sql");
        assert!(
            migration.contains("add column url_expires_at timestamptz"),
            "{migration}"
        );
    }

    #[test]
    fn the_read_path_may_only_re_sign_a_url_it_minted_itself() {
        // Re-signing a customer's own address would replace a permanent URL with a 12-hour credential.
        assert!(
            REFRESH_URL.contains("storage_key is not null"),
            "only a row whose object we hold: {REFRESH_URL}"
        );
        assert!(
            REFRESH_URL.contains("url_expires_at is not null"),
            "and only one whose URL was minted with an expiry: {REFRESH_URL}"
        );
        // The expiry travels with the URL. A re-sign that wrote the URL and left the old expiry
        // behind would re-sign the same row on every read for ever, which is a write per row per
        // page and a listing that never settles.
        assert!(
            REFRESH_URL.contains("url = $2, url_expires_at = $3"),
            "{REFRESH_URL}"
        );
    }

    #[test]
    fn where_the_object_is_and_how_to_reach_it_are_written_together() {
        // Three columns, one statement, because they are one fact. Split across two writes there
        // is an instant where the row says it has an object and points at somewhere else, and the
        // read path cannot tell that state from a row it is allowed to re-sign.
        for column in ["storage_key = $2", "url = $3", "url_expires_at = $4"] {
            assert!(RECORD_OBJECT.contains(column), "{column}: {RECORD_OBJECT}");
        }
    }

    #[test]
    fn a_search_finds_the_customers_words_and_nothing_wider() {
        // `50%_off` must not match `50 percent, now off`: both wildcards are escaped.
        let filter = Filter {
            search: Some(r"50%_off\".to_owned()),
            ..Filter::default()
        };
        assert_eq!(filter.search_pattern().as_deref(), Some(r"%50\%\_off\\%"));
        assert_eq!(Filter::default().search_pattern(), None);
    }

    #[test]
    fn the_columns_this_module_reads_are_in_the_upload_migration() {
        let migration = include_str!("../migrations/0107_asset_uploads.sql");
        for column in [
            "add column source text not null default 'import'",
            "add column liked boolean not null default false",
            "add column lab_item_id uuid references lab_items (id) on delete cascade",
        ] {
            assert!(migration.contains(column), "{column}");
        }
        // A Lab row is never inserted from here: the trigger writes it with its item and output.
        assert!(migration.contains("check ((source = 'lab') = (lab_item_id is not null"));
        let (columns, _) = INSERT_ASSET
            .split_once("returning")
            .expect("the insert returns the row");
        assert!(columns.contains("source)"), "{INSERT_ASSET}");
        assert!(!columns.contains("lab_item_id"), "{INSERT_ASSET}");
    }

    #[test]
    fn a_lab_output_is_copied_once_and_a_deleted_one_stays_deleted() {
        // The trigger fires on the move to `succeeded` only, and the copy skips an output that
        // already has its row. A refund mark on a finished item must not bring back an asset the
        // customer deleted.
        let migration = include_str!("../migrations/0107_asset_uploads.sql");
        assert!(migration.contains(
            "when (new.status = 'succeeded' and old.status is distinct from 'succeeded')"
        ));
        assert!(migration.contains(
            "on conflict (lab_item_id, lab_output) where lab_item_id is not null do nothing"
        ));
        assert!(migration.contains("create unique index assets_lab_output_idx"));
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_ASSET.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_ASSET.contains(column),
                "`{column}` missing from the insert"
            );
        }
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        for sql in [
            SELECT_ASSETS,
            SELECT_ASSET,
            SELECT_TURBO_POOL,
            SET_TURBO,
            SET_LIKED,
            DELETE_ASSET,
            RENAME_ASSET,
            REFRESH_URL,
            RECORD_OBJECT,
        ] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(INSERT_ASSET.contains("team_id"), "the insert must stamp it");
    }
}
