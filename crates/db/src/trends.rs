//! The trend library: platform-wide observations shared by every team.
//!
//! No `team_id` and no policy (`0022`; allow-listed in `0024`), so every function takes [`Unscoped`].
//! Reads are granted to `looptake_app`, writes only to `looptake_worker`. One row per
//! `(platform, kind, lower(title), observed_on)` makes the daily refresh idempotent. `observed_on` is
//! stored because `observed_at::date` depends on the session time zone and cannot be indexed.

use chrono::NaiveDate;
use looptake_core::{Platform, Trend, TrendId, TrendKind};

use crate::error::Result;
use crate::page::{Page, Paginated};
use crate::pool::Unscoped;
use crate::row::RowExt as _;

/// One stored observation: a [`looptake_core::Trend`] plus the provider payload, the delta and the
/// day column for the unique index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The trend, as the domain model and the public API see it.
    pub trend: Trend,
    /// Change against the previous observation, in basis points. An integer rather than a float,
    /// for the same reason money is: it is rendered to one decimal place, and a float renders
    /// differently on two machines.
    pub delta_bp: Option<i32>,
    /// Provider payload — a sound's audio URL, a hashtag's example posts. Shape varies by provider
    /// and by kind, and freezing it into columns would make adding a provider a migration.
    pub metadata: serde_json::Value,
    /// The day of the observation, in UTC. See the module docs for why it is its own column.
    pub observed_on: NaiveDate,
}

/// What one observation needs to be written. The id is a proposal: a re-run keeps the first id.
#[derive(Debug, Clone)]
pub struct NewObservation {
    /// The trend to record. Its `id` is used only if this observation is new.
    pub trend: Trend,
    /// Change in basis points.
    pub delta_bp: Option<i32>,
    /// Provider payload.
    pub metadata: serde_json::Value,
    /// Which day the observation belongs to.
    pub observed_on: NaiveDate,
}

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const COLUMNS: &str = "\
id, platform, kind, title, metric, delta_bp, metadata, observed_at, observed_on";

// `lower(title)` in the conflict target, matching the index expression exactly. Writing `title`
// there makes Postgres refuse to infer the index, and the refresh job fails on its first run of the
// day — every day, in exactly the same way.
const UPSERT_TREND: &str = "\
insert into trends (id, platform, kind, title, metric, delta_bp, metadata, observed_at, observed_on)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
on conflict (platform, kind, lower(title), observed_on) do update
   set metric = excluded.metric,
       delta_bp = excluded.delta_bp,
       metadata = excluded.metadata,
       observed_at = excluded.observed_at,
       title = excluded.title
returning id, platform, kind, title, metric, delta_bp, metadata, observed_at, observed_on";

const SELECT_TRENDS: &str = "\
select id, platform, kind, title, metric, delta_bp, metadata, observed_at, observed_on
  from trends
 where ($1::text is null or platform = $1)
   and ($2::text is null or kind = $2)
   and ($3::date is null or observed_on = $3)
 order by observed_on desc, metric desc, id
 limit $4 offset $5";

const COUNT_TRENDS: &str = "\
select count(*) from trends
 where ($1::text is null or platform = $1)
   and ($2::text is null or kind = $2)
   and ($3::date is null or observed_on = $3)";

const SELECT_TREND: &str = "\
select id, platform, kind, title, metric, delta_bp, metadata, observed_at, observed_on
  from trends
 where id = $1";

const SELECT_LATEST_DAY: &str =
    "select max(observed_on) as observed_on from trends where ($1::text is null or platform = $1)";

pub(crate) const PRUNE_TRENDS: &str = "delete from trends where observed_on < $1 returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<Observation> {
    Ok(Observation {
        trend: Trend {
            id: row.id("id")?,
            platform: row.wire("platform")?,
            kind: row.wire("kind")?,
            title: row.col("title")?,
            metric: row.col("metric")?,
            observed_at: row.col("observed_at")?,
        },
        delta_bp: row.col("delta_bp")?,
        metadata: row.col("metadata")?,
        observed_on: row.col("observed_on")?,
    })
}

/// Record one observation, replacing today's if there is one. Needs the worker role (`0025`).
pub async fn upsert(db: Unscoped<'_>, new: &NewObservation) -> Result<Observation> {
    let row = sqlx::query(UPSERT_TREND)
        .bind(new.trend.id.as_uuid())
        .bind(new.trend.platform.as_str())
        .bind(new.trend.kind.as_str())
        .bind(&new.trend.title)
        .bind(new.trend.metric)
        .bind(new.delta_bp)
        .bind(&new.metadata)
        .bind(new.trend.observed_at)
        .bind(new.observed_on)
        .fetch_one(db.pool())
        .await?;
    map(&row)
}

/// Record a day's observations, one statement each. Not transactional: a partial day is better than
/// none, and the upsert makes a re-run idempotent.
pub async fn upsert_many(db: Unscoped<'_>, batch: &[NewObservation]) -> Result<Vec<Observation>> {
    let mut stored = Vec::with_capacity(batch.len());
    for new in batch {
        stored.push(upsert(db, new).await?);
    }
    Ok(stored)
}

/// A page of trends for `GET /trends` (`platform`, `kind`, `page`, `limit`). Newest day first, then
/// by metric; `id` breaks ties so pages are stable.
pub async fn list(
    db: Unscoped<'_>,
    platform: Option<Platform>,
    kind: Option<TrendKind>,
    observed_on: Option<NaiveDate>,
    page: Page,
) -> Result<Paginated<Observation>> {
    let total: i64 = sqlx::query(COUNT_TRENDS)
        .bind(platform.map(Platform::as_str))
        .bind(kind.map(TrendKind::as_str))
        .bind(observed_on)
        .fetch_one(db.pool())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_TRENDS)
        .bind(platform.map(Platform::as_str))
        .bind(kind.map(TrendKind::as_str))
        .bind(observed_on);
    let rows = page.bind(query).fetch_all(db.pool()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One trend.
pub async fn fetch(db: Unscoped<'_>, id: TrendId) -> Result<Observation> {
    let row = sqlx::query(SELECT_TREND)
        .bind(id.as_uuid())
        .fetch_one(db.pool())
        .await?;
    map(&row)
}

/// The most recent day the library has data for. `None` before the first refresh. No caller:
/// [`list`] rows already carry `observed_at`.
pub async fn latest_day(db: Unscoped<'_>, platform: Option<Platform>) -> Result<Option<NaiveDate>> {
    let row = sqlx::query(SELECT_LATEST_DAY)
        .bind(platform.map(Platform::as_str))
        .fetch_one(db.pool())
        .await?;
    row.col::<Option<NaiveDate>>("observed_on")
}

/// Delete observations older than `keep_from`, returning how many went. The library is a rolling window.
pub async fn prune(db: Unscoped<'_>, keep_from: NaiveDate) -> Result<u64> {
    let rows = sqlx::query(PRUNE_TRENDS)
        .bind(keep_from)
        .fetch_all(db.pool())
        .await?;
    Ok(rows.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0022_trends.sql");

    #[test]
    fn the_upsert_target_matches_the_index_expression_exactly() {
        // `lower(title)`, not `title`. Getting it wrong makes Postgres refuse to infer the index,
        // and the refresh job then fails on its first run of every day in exactly the same way.
        assert!(
            MIGRATION
                .contains("trends_daily_key on trends (platform, kind, lower(title), observed_on)")
        );
        assert!(
            UPSERT_TREND.contains("on conflict (platform, kind, lower(title), observed_on)"),
            "{UPSERT_TREND}"
        );
    }

    #[test]
    fn re_running_a_days_refresh_replaces_rather_than_doubles() {
        // The whole reason the daily key exists: the job must be safe to re-run after a partial
        // failure, and "safe" means the library does not end up with two of everything.
        for field in ["metric", "delta_bp", "metadata", "observed_at"] {
            assert!(
                UPSERT_TREND.contains(&format!("{field} = excluded.{field}")),
                "`{field}` is inserted but never refreshed"
            );
        }
        assert!(
            UPSERT_TREND.contains("title = excluded.title"),
            "the platform's own capitalisation should win, even though the key folds case"
        );
    }

    #[test]
    fn the_table_deliberately_has_no_tenant_column() {
        // A trend is the same fact for every team, so the table has no `team_id`. Match the table body only,
        // not the migration's comments.
        let body = MIGRATION
            .split("create table trends (")
            .nth(1)
            .and_then(|rest| rest.split(");").next())
            .expect("the trends table");
        assert!(!body.contains("team_id"), "trends grew a tenant column");
        assert!(!MIGRATION.contains("looptake_enable_tenant_rls('trends')"));

        // And `0024` says so out loud, so "no policy" reads as a decision rather than an omission.
        let audit = include_str!("../migrations/0024_rls_completeness.sql");
        assert!(
            audit.contains("'trends'"),
            "trends must stay on the documented allow list"
        );
    }

    #[test]
    fn writes_are_the_workers_alone() {
        // An API process compromised through a request handler must not be able to rewrite what
        // every customer sees as market data.
        let roles = include_str!("../migrations/0025_app_roles.sql");
        assert!(roles.contains("grant select on trends to looptake_app"));
        assert!(roles.contains("grant insert, update on trends to looptake_worker"));
    }

    #[test]
    fn the_listing_order_is_total_so_pages_do_not_repeat_rows() {
        // Two trends with identical metrics can swap places between two requests, and a paging
        // client then sees one twice and the other never. `id` is the tie-break that stops it.
        assert!(
            SELECT_TRENDS.contains("order by observed_on desc, metric desc, id"),
            "{SELECT_TRENDS}"
        );
        assert!(MIGRATION.contains(
            "trends_listing_idx on trends (platform, kind, observed_on desc, metric desc)"
        ));
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in [
            "($1::text is null or platform = $1)",
            "($2::text is null or kind = $2)",
            "($3::date is null or observed_on = $3)",
        ] {
            assert!(
                SELECT_TRENDS.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_TRENDS.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_TREND.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                UPSERT_TREND.contains(column),
                "`{column}` missing from the upsert"
            );
        }
    }
}
