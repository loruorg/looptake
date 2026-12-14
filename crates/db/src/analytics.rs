//! Performance reporting: the totals for a window, and the per-post table under them.
//!
//! `ORDER BY` cannot take a bind parameter, so [`order_fragment`] maps two closed enums to a
//! `&'static str`; no request string reaches the statement text. Windows align on `published_at`
//! (not `created_at`) and are half-open `(from, to]`, so a post published at the request instant is
//! counted and `previous_range` ends exactly where `range` begins. There is no conversion count in
//! the schema, so `signups` is not answered here.
//!
//! A row's network is its account's (`social_accounts.vicevox_platform`), such as `tiktok`: every
//! target's platform is `vicevox`, so the breakdown and the filter are per network.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use looptake_core::{Format, PostId};

use crate::enums::UnknownValue;
use crate::error::Result;
use crate::page::{Page, Paginated, assert_built, list_sql};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The windows `GET /analytics/overview` offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Window {
    /// The last seven days.
    Days7,
    /// The last twenty-eight days. The default: four whole weeks compare like with like.
    Days28,
    /// The last ninety days.
    Days90,
}

impl Window {
    /// Every window, shortest first.
    pub const ALL: &'static [Self] = &[Self::Days7, Self::Days28, Self::Days90];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Days7 => "7d",
            Self::Days28 => "28d",
            Self::Days90 => "90d",
        }
    }

    /// How many days it spans.
    #[must_use]
    pub const fn days(self) -> i64 {
        match self {
            Self::Days7 => 7,
            Self::Days28 => 28,
            Self::Days90 => 90,
        }
    }

    /// The window ending at `now`, as the half-open `(from, to]` range every statement here takes.
    ///
    /// Half-open so the current window and the previous one meet exactly once.
    #[must_use]
    pub fn range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        (now - TimeDelta::days(self.days()), now)
    }

    /// The window immediately before [`Self::range`], for the comparison the endpoint returns.
    #[must_use]
    pub fn previous_range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let (from, _) = self.range(now);
        (from - TimeDelta::days(self.days()), from)
    }
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Window {
    type Err = UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|w| w.as_str() == s)
            .ok_or(UnknownValue {
                vocabulary: "Window",
                value: s.chars().take(64).collect(),
            })
    }
}

/// The longest span an arbitrary range may cover, in days.
///
/// 366 so a whole leap year is expressible. It also keeps the screen's one-element-per-day loop
/// guard (`MAX_TREND_DAYS` in `apps/web/src/lib/analyticsRange.ts`, 400) unreachable, and bounds the
/// comparison period to 732 days back.
pub const MAX_RANGE_DAYS: i64 = 366;

/// Why a pair of dates is not a period. Each variant names which end is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// `from` is after `to`.
    Backwards,
    /// `to` is after today, so the period has not finished.
    NotYet,
    /// The span exceeds [`MAX_RANGE_DAYS`].
    TooLong,
}

/// An arbitrary range of whole days.
///
/// The fields are private and [`DateRange::new`] is the only constructor, so every value has passed
/// all three refusals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    from: NaiveDate,
    to: NaiveDate,
}

impl DateRange {
    /// Refuse or accept a pair of days as a period, against the day the request is being served.
    ///
    /// `today` is a parameter because this crate does not read clocks.
    ///
    /// # Errors
    ///
    /// [`RangeError::Backwards`] when `from` is after `to`; [`RangeError::NotYet`] when `to` is
    /// after `today`; [`RangeError::TooLong`] when the span exceeds [`MAX_RANGE_DAYS`].
    pub fn new(
        from: NaiveDate,
        to: NaiveDate,
        today: NaiveDate,
    ) -> std::result::Result<Self, RangeError> {
        if from > to {
            return Err(RangeError::Backwards);
        }
        // `to`, not `from`: `from <= to` holds here, so the end is the one in the future.
        if to > today {
            return Err(RangeError::NotYet);
        }
        let range = Self { from, to };
        if range.days() > MAX_RANGE_DAYS {
            return Err(RangeError::TooLong);
        }
        Ok(range)
    }

    /// The two instants this range means, as the half-open `(from, to]` every statement here uses.
    fn bounds(self) -> (DateTime<Utc>, DateTime<Utc>) {
        (since(self.from), until(self.to))
    }

    /// How many whole days it spans, `from` and `to` both counted.
    ///
    /// Derived from the queried instants so the reported span and the queried interval cannot disagree.
    fn days(self) -> i64 {
        let (from, to) = self.bounds();
        (to - from).num_days()
    }

    /// `2026-01-01..2026-03-31`, for the label a shared report freezes onto its row.
    fn label(self) -> String {
        format!("{}..{}", self.from, self.to)
    }
}

/// What a caller asked to be summarised: one of the three named windows, or a range.
///
/// A sum type rather than a fourth [`Window`] variant, so `Window` stays closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    /// One of the three windows the API has always published.
    Named(Window),
    /// An arbitrary range of whole days.
    Custom(DateRange),
}

impl Period {
    /// The period, as the half-open `(from, to]` interval the statements take.
    ///
    /// `now` is used only by the named windows; a range is absolute.
    #[must_use]
    pub fn range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        match self {
            Self::Named(window) => window.range(now),
            Self::Custom(range) => range.bounds(),
        }
    }

    /// The period of equal length immediately before [`Self::range`], for the overview comparison.
    ///
    /// It ends exactly where this one starts, so no row is counted in both.
    #[must_use]
    pub fn previous_range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        match self {
            Self::Named(window) => window.previous_range(now),
            Self::Custom(range) => {
                let (from, to) = range.bounds();
                (from - (to - from), from)
            }
        }
    }

    /// How many days it spans.
    #[must_use]
    pub fn days(self) -> i64 {
        match self {
            Self::Named(window) => window.days(),
            Self::Custom(range) => range.days(),
        }
    }

    /// The window that was named, or `None` when a range was given instead.
    ///
    /// `None` rather than a `"custom"` string: a client switching on `window` must not see a fourth value.
    #[must_use]
    pub const fn named(self) -> Option<Window> {
        match self {
            Self::Named(window) => Some(window),
            Self::Custom(_) => None,
        }
    }

    /// A label for the row a shared report freezes this period onto.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Named(window) => window.as_str().to_owned(),
            Self::Custom(range) => range.label(),
        }
    }
}

/// The exclusive lower bound for a period that begins on `day`.
///
/// One microsecond before midnight, so a post at exactly 00:00:00 is inside `published_at > $lower`.
/// Microseconds because that is the `timestamptz` resolution.
#[must_use]
pub fn since(day: NaiveDate) -> DateTime<Utc> {
    let midnight = day.and_time(NaiveTime::MIN).and_utc();
    midnight
        .checked_sub_signed(TimeDelta::microseconds(1))
        .unwrap_or(midnight)
}

/// The first instant a `(lower, upper]` period actually contains.
///
/// Use it to publish a period's start: the exclusive bound would show the day before the one the
/// caller asked for. `[first_instant(lower), upper]` is exactly the set `(lower, upper]`.
#[must_use]
pub fn first_instant(lower_exclusive: DateTime<Utc>) -> DateTime<Utc> {
    lower_exclusive
        .checked_add_signed(TimeDelta::microseconds(1))
        .unwrap_or(lower_exclusive)
}

/// The inclusive upper bound for a period that ends on `day`: its last microsecond.
#[must_use]
pub fn until(day: NaiveDate) -> DateTime<Utc> {
    let midnight = day.and_time(NaiveTime::MIN).and_utc();
    midnight
        .checked_add_signed(TimeDelta::days(1) - TimeDelta::microseconds(1))
        .unwrap_or(midnight)
}

/// The columns `GET /analytics/posts` may be sorted by.
///
/// Closed, and that is the security property: this enum is the complete set of strings that can
/// reach an `ORDER BY` in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PostSort {
    /// Most-watched first.
    Views,
    /// Most-liked.
    Likes,
    /// Most-commented.
    Comments,
    /// Most-shared.
    Shares,
    /// Most-saved.
    Saves,
    /// Most click-throughs on the attribution link.
    Clicks,
    /// Most recently published.
    PublishedAt,
}

impl PostSort {
    /// Every sort, in the order the API reference lists them.
    pub const ALL: &'static [Self] = &[
        Self::Views,
        Self::Likes,
        Self::Comments,
        Self::Shares,
        Self::Saves,
        Self::Clicks,
        Self::PublishedAt,
    ];

    /// The wire string, camelCase like the rest of the query surface.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Likes => "likes",
            Self::Comments => "comments",
            Self::Shares => "shares",
            Self::Saves => "saves",
            Self::Clicks => "clicks",
            Self::PublishedAt => "publishedAt",
        }
    }
}

impl fmt::Display for PostSort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PostSort {
    type Err = UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|sort| sort.as_str() == s)
            .ok_or(UnknownValue {
                vocabulary: "PostSort",
                value: s.chars().take(64).collect(),
            })
    }
}

/// Which way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SortOrder {
    /// Smallest first.
    Ascending,
    /// Largest first. The default: the interesting end of each column is the top.
    #[default]
    Descending,
}

impl SortOrder {
    /// Every direction.
    pub const ALL: &'static [Self] = &[Self::Ascending, Self::Descending];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "asc",
            Self::Descending => "desc",
        }
    }
}

impl fmt::Display for SortOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SortOrder {
    type Err = UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|order| order.as_str() == s)
            .ok_or(UnknownValue {
                vocabulary: "SortOrder",
                value: s.chars().take(64).collect(),
            })
    }
}

/// Engagement totals for a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    /// Views.
    pub views: i64,
    /// Likes.
    pub likes: i64,
    /// Comments.
    pub comments: i64,
    /// Shares.
    pub shares: i64,
    /// Saves.
    pub saves: i64,
    /// Click-throughs on attribution links attached to posts published in this window. Cumulative
    /// per link rather than windowed, because `0021` counts clicks and not click events.
    pub clicks: i64,
    /// How many (post, account) results are behind these numbers.
    pub results: i64,
}

/// One network's share of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformTotals {
    /// The network, such as `tiktok`.
    pub network: String,
    /// Its totals.
    pub totals: Totals,
}

/// One row of the per-post table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostPerformance {
    /// The post.
    pub post_id: PostId,
    /// The network of the account this row is about. One post publishing to three accounts is
    /// three rows, because "which angle worked" has a different answer per network.
    pub network: String,
    /// The format, from the content row.
    pub format: Option<Format>,
    /// The brand angle, from the suggestion the content came from. `None` for content created
    /// directly in Studio, which has no suggestion behind it.
    pub angle: Option<String>,
    /// The caption the post published with.
    /// The caption the post published with.
    ///
    /// Used by the CSV export, where a row cannot link to `GET /posts/{id}`; not rendered by
    /// `GET /analytics/posts`.
    pub caption: String,
    /// When this target went live.
    pub published_at: Option<DateTime<Utc>>,
    /// Views.
    pub views: i64,
    /// Likes.
    pub likes: i64,
    /// Comments.
    pub comments: i64,
    /// Shares.
    pub shares: i64,
    /// Saves.
    pub saves: i64,
    /// Click-throughs on this post's attribution links.
    pub clicks: i64,
}

/// The sum expressions, written once. Used by the overall total and by the per-network breakdown,
/// so the two cannot drift into disagreeing about what a window contains.
///
/// `sum` of a `bigint` is a `numeric`, so each is cast back to the `bigint` the row reads.
const TOTALS_SELECT: &str = "\
coalesce(sum(t.views), 0)::bigint as views,
coalesce(sum(t.likes), 0)::bigint as likes,
coalesce(sum(t.comments), 0)::bigint as comments,
coalesce(sum(t.shares), 0)::bigint as shares,
coalesce(sum(t.saves), 0)::bigint as saves,
count(*) as results";

// `t.status = 'posted'` is not an optimisation. A target that failed carries zeroed counters, and
// counting it would divide every average by a denominator that includes posts nobody ever saw.
const OVERVIEW_FROM: &str = "\
  from post_targets t
  join posts p on p.id = t.post_id
  join social_accounts a on a.id = t.account_id
 where p.workspace_id = $1
   and t.status = 'posted'
   and t.published_at > $2
   and t.published_at <= $3
   and ($4::text is null or a.vicevox_platform = $4)";

const CLICKS_IN_WINDOW: &str = "\
select coalesce(sum(l.clicks), 0)::bigint as clicks
  from attribution_links l
  join posts p on p.id = l.post_id
 where p.workspace_id = $1
   and p.published_at > $2
   and p.published_at <= $3";

/// The per-post projection, up to but not including the ordering.
///
/// `left join` so a post with a deleted content row, or Studio content with no suggestion, still
/// appears.
const POSTS_BODY: &str = "\
select t.post_id as post_id,
       a.vicevox_platform as network,
       c.format as format,
       g.angle as angle,
       p.caption as caption,
       t.published_at as published_at,
       t.views as views,
       t.likes as likes,
       t.comments as comments,
       t.shares as shares,
       t.saves as saves,
       coalesce(l.clicks, 0) as clicks
  from post_targets t
  join posts p on p.id = t.post_id
  join social_accounts a on a.id = t.account_id
  left join content c on c.id = p.content_id
  left join generations g on g.id = c.generation_id
  left join lateral (
      select sum(al.clicks)::bigint as clicks from attribution_links al where al.post_id = p.id
  ) l on true
 where p.workspace_id = $1
   and t.status = 'posted'
   and ($2::timestamptz is null or t.published_at > $2)
   and ($3::timestamptz is null or t.published_at <= $3)
   and ($4::text is null or a.vicevox_platform = $4)";

const POSTS_COUNT: &str = "\
select count(*) as count
  from post_targets t
  join posts p on p.id = t.post_id
  join social_accounts a on a.id = t.account_id
 where p.workspace_id = $1
   and t.status = 'posted'
   and ($2::timestamptz is null or t.published_at > $2)
   and ($3::timestamptz is null or t.published_at <= $3)
   and ($4::text is null or a.vicevox_platform = $4)";

/// The complete set of `ORDER BY` fragments this crate can produce.
///
/// A `match` returning `&'static str` rather than `format!`, so a request string cannot reach the
/// statement. Every fragment ends with `, t.id` so the order is total and paging is stable.
#[must_use]
pub const fn order_fragment(sort: PostSort, order: SortOrder) -> &'static str {
    match (sort, order) {
        (PostSort::Views, SortOrder::Ascending) => "views asc, t.id",
        (PostSort::Views, SortOrder::Descending) => "views desc, t.id",
        (PostSort::Likes, SortOrder::Ascending) => "likes asc, t.id",
        (PostSort::Likes, SortOrder::Descending) => "likes desc, t.id",
        (PostSort::Comments, SortOrder::Ascending) => "comments asc, t.id",
        (PostSort::Comments, SortOrder::Descending) => "comments desc, t.id",
        (PostSort::Shares, SortOrder::Ascending) => "shares asc, t.id",
        (PostSort::Shares, SortOrder::Descending) => "shares desc, t.id",
        (PostSort::Saves, SortOrder::Ascending) => "saves asc, t.id",
        (PostSort::Saves, SortOrder::Descending) => "saves desc, t.id",
        (PostSort::Clicks, SortOrder::Ascending) => "clicks asc, t.id",
        (PostSort::Clicks, SortOrder::Descending) => "clicks desc, t.id",
        // `nulls last` in both directions: a `posted` target with no timestamp belongs at the end.
        (PostSort::PublishedAt, SortOrder::Ascending) => "published_at asc nulls last, t.id",
        (PostSort::PublishedAt, SortOrder::Descending) => "published_at desc nulls last, t.id",
    }
}

fn map_totals(row: &sqlx::postgres::PgRow) -> Result<Totals> {
    Ok(Totals {
        views: row.col("views")?,
        likes: row.col("likes")?,
        comments: row.col("comments")?,
        shares: row.col("shares")?,
        saves: row.col("saves")?,
        clicks: 0,
        results: row.col("results")?,
    })
}

fn map_performance(row: &sqlx::postgres::PgRow) -> Result<PostPerformance> {
    Ok(PostPerformance {
        post_id: row.id("post_id")?,
        network: row.col("network")?,
        format: row.opt_wire("format")?,
        angle: row.col("angle")?,
        caption: row.col("caption")?,
        published_at: row.col("published_at")?,
        views: row.col("views")?,
        likes: row.col("likes")?,
        comments: row.col("comments")?,
        shares: row.col("shares")?,
        saves: row.col("saves")?,
        clicks: row.col("clicks")?,
    })
}

/// Totals for one window, optionally one network.
///
/// The range is half-open, `(from, to]`; see [`Window::range`].
pub async fn overview(
    scope: &mut TeamScope<'_>,
    workspace_id: looptake_core::WorkspaceId,
    network: Option<&str>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Totals> {
    let sql = format!("select {TOTALS_SELECT}\n{OVERVIEW_FROM}");
    let row = sqlx::query(assert_built(sql))
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(network)
        .fetch_one(scope.conn())
        .await?;
    let mut totals = map_totals(&row)?;

    // A second statement rather than a join: joining `attribution_links` would multiply every
    // counter by the number of links per post.
    let clicks_row = sqlx::query(CLICKS_IN_WINDOW)
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .fetch_one(scope.conn())
        .await?;
    totals.clicks = clicks_row.col::<i64>("clicks")?;

    Ok(totals)
}

/// Totals broken down by network, in network name order.
///
/// Fixed rather than ordered by size, so the dashboard tiles do not reorder between refreshes.
pub async fn by_platform(
    scope: &mut TeamScope<'_>,
    workspace_id: looptake_core::WorkspaceId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<PlatformTotals>> {
    let sql = format!(
        "select a.vicevox_platform as network, {TOTALS_SELECT}\n{OVERVIEW_FROM}\n \
         group by a.vicevox_platform\n order by a.vicevox_platform"
    );
    let rows = sqlx::query(assert_built(sql))
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(None::<&str>)
        .fetch_all(scope.conn())
        .await?;

    rows.iter()
        .map(|row| {
            Ok(PlatformTotals {
                network: row.col("network")?,
                totals: map_totals(row)?,
            })
        })
        .collect()
}

/// A page of the per-post table.
///
/// `sort` and `order` reach the statement only through [`order_fragment`].
pub async fn posts(
    scope: &mut TeamScope<'_>,
    workspace_id: looptake_core::WorkspaceId,
    network: Option<&str>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    sort: PostSort,
    order: SortOrder,
    page: Page,
) -> Result<Paginated<PostPerformance>> {
    let total: i64 = sqlx::query(POSTS_COUNT)
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(network)
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    // `5` is the first free placeholder: the four filters above take `$1..$4`.
    let sql = list_sql(POSTS_BODY, order_fragment(sort, order), 5);
    let query = sqlx::query(assert_built(sql))
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(network);
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter()
            .map(map_performance)
            .collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// Every matching row at once, up to `cap`, for the CSV export.
///
/// [`Page`] clamps `limit` to [`crate::page::MAX_PAGE_SIZE`] for every listing, so the export
/// has its own read. It skips the `count(*)` and fetches `cap + 1` rows, so the caller can refuse an
/// oversized export instead of delivering a silently truncated file.
///
/// # Errors
///
/// Whatever the driver reports, or a row that no longer decodes.
pub async fn export(
    scope: &mut TeamScope<'_>,
    workspace_id: looptake_core::WorkspaceId,
    network: Option<&str>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    sort: PostSort,
    order: SortOrder,
    cap: i64,
) -> Result<Vec<PostPerformance>> {
    // The same builder and `&'static str` fragments as the paged read. `5` is the first free
    // placeholder: the four filters take `$1..$4`.
    let sql = list_sql(POSTS_BODY, order_fragment(sort, order), 5);
    let query = sqlx::query(assert_built(sql))
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(network)
        .bind(cap.saturating_add(1))
        .bind(0_i64);
    let rows = query.fetch_all(scope.conn()).await?;
    rows.iter().map(map_performance).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_export_reads_one_more_row_than_it_will_return() {
        // The export binds the cap plus one, so a full file is distinguishable from an overflowing
        // one.
        let sql = list_sql(
            POSTS_BODY,
            order_fragment(PostSort::Views, SortOrder::Descending),
            5,
        );
        assert!(sql.contains("limit $5 offset $6"), "{sql}");
        assert!(sql.contains("p.caption as caption"), "{sql}");
    }

    #[test]
    fn every_order_fragment_is_static_and_from_the_closed_set() {
        // Every string that can reach an `ORDER BY` is a static fragment from this file.
        for sort in PostSort::ALL {
            for order in SortOrder::ALL {
                let fragment = order_fragment(*sort, *order);
                assert!(
                    fragment.ends_with("t.id"),
                    "{fragment} does not break its ties"
                );
                assert!(!fragment.contains(';'), "{fragment}");
                assert!(!fragment.contains("--"), "{fragment}");
                assert!(
                    fragment.contains(" asc") || fragment.contains(" desc"),
                    "{fragment} has no direction"
                );
            }
        }
    }

    #[test]
    fn a_sort_parameter_that_is_not_in_the_enum_cannot_be_constructed() {
        // The parse is where a hostile value stops; `order_fragment` takes only the enum.
        assert_eq!(PostSort::from_str("views").expect("known"), PostSort::Views);
        assert_eq!(
            PostSort::from_str("publishedAt").expect("known"),
            PostSort::PublishedAt
        );

        let hostile = PostSort::from_str("views; drop table posts--").expect_err("must reject");
        assert_eq!(hostile.vocabulary, "PostSort");
        assert!(SortOrder::from_str("desc; drop table posts").is_err());
        assert!(Window::from_str("999d").is_err());
    }

    #[test]
    fn a_hostile_sort_value_is_not_echoed_whole() {
        // The value goes into a rendered error, so it is truncated.
        let err = PostSort::from_str(&"x".repeat(5_000)).expect_err("must reject");
        assert_eq!(err.value.chars().count(), 64);
    }

    #[test]
    fn every_documented_sort_column_has_a_variant() {
        // The published API reference lists exactly these. A missing one answers 400.
        let names: Vec<&str> = PostSort::ALL.iter().map(|sort| sort.as_str()).collect();
        assert_eq!(
            names,
            [
                "views",
                "likes",
                "comments",
                "shares",
                "saves",
                "clicks",
                "publishedAt"
            ]
        );
    }

    #[test]
    fn the_windows_are_the_three_the_endpoint_documents() {
        let names: Vec<&str> = Window::ALL.iter().map(|w| w.as_str()).collect();
        assert_eq!(names, ["7d", "28d", "90d"]);
        assert_eq!(Window::Days28.days(), 28);
    }

    /// A day, for the range tests, without an `unwrap` in each of them.
    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap_or_default()
    }

    #[test]
    fn a_range_that_is_not_a_period_cannot_be_constructed() {
        // The refusals are in the only constructor.
        let today = day("2026-08-19");

        // Backwards by one day: the interesting failure is the boundary.
        assert_eq!(
            DateRange::new(day("2026-08-19"), day("2026-08-18"), today),
            Err(RangeError::Backwards)
        );
        // And one day the other side of it is a legal one-day period.
        assert!(DateRange::new(day("2026-08-18"), day("2026-08-18"), today).is_ok());

        // An end that has not happened. `to == today` is the ordinary request and must pass.
        assert_eq!(
            DateRange::new(day("2026-08-01"), day("2026-08-20"), today),
            Err(RangeError::NotYet)
        );
        assert!(DateRange::new(day("2026-08-01"), day("2026-08-19"), today).is_ok());

        // Both ends in the future is `NotYet`, not `Backwards`.
        assert_eq!(
            DateRange::new(day("2026-09-01"), day("2026-09-30"), today),
            Err(RangeError::NotYet)
        );
    }

    #[test]
    fn a_whole_leap_year_is_expressible_and_a_day_more_is_not() {
        // 366, not 365: a whole leap year must fit.
        let today = day("2026-08-19");
        let leap = DateRange::new(day("2024-01-01"), day("2024-12-31"), today)
            .expect("a whole leap year is inside the cap");
        assert_eq!(leap.days(), 366);
        assert_eq!(leap.days(), MAX_RANGE_DAYS);

        assert_eq!(
            DateRange::new(day("2024-01-01"), day("2025-01-01"), today),
            Err(RangeError::TooLong)
        );
        // And a non-leap year, which is a day under the cap rather than at it.
        let plain = DateRange::new(day("2025-01-01"), day("2025-12-31"), today)
            .expect("a whole year is inside the cap");
        assert_eq!(plain.days(), 365);
    }

    #[test]
    fn the_span_a_caller_is_told_is_the_span_that_is_queried() {
        // `days()` is derived from the two instants, so the printed span and the queried interval
        // agree.
        for (from, to, days) in [
            ("2026-08-19", "2026-08-19", 1),
            ("2026-08-18", "2026-08-19", 2),
            ("2026-01-01", "2026-03-31", 90),
        ] {
            let range = DateRange::new(day(from), day(to), day("2026-08-19")).expect("a period");
            let (lower, upper) = range.bounds();
            assert_eq!(range.days(), days, "{from}..{to}");
            assert_eq!((upper - lower).num_days(), days, "{from}..{to}");
        }
    }

    #[test]
    fn a_day_becomes_the_two_instants_the_statements_actually_compare_against() {
        // The bounds feed `published_at > $lower` and `published_at <= $upper`. The first and last
        // microsecond must be in, and the microsecond either side must be out.
        let lower = since(day("2026-08-01"));
        let upper = until(day("2026-08-31"));

        let first = day("2026-08-01").and_time(NaiveTime::MIN).and_utc();
        assert!(
            first > lower,
            "a post published at exactly midnight is inside"
        );
        assert!(
            first - TimeDelta::microseconds(1) <= lower,
            "the microsecond before the range starts is outside"
        );

        let last =
            day("2026-09-01").and_time(NaiveTime::MIN).and_utc() - TimeDelta::microseconds(1);
        assert!(
            last <= upper,
            "the last microsecond of the last day is inside"
        );
        assert!(
            last + TimeDelta::microseconds(1) > upper,
            "the first microsecond of the next day is outside"
        );

        // Regression: an upper bound of `23:59:59` dropped the final second of the last day.
        let final_second = day("2026-08-31").and_time(NaiveTime::MIN).and_utc()
            + TimeDelta::hours(23)
            + TimeDelta::minutes(59)
            + TimeDelta::seconds(59)
            + TimeDelta::milliseconds(500);
        assert!(final_second <= upper, "{final_second} was being dropped");
    }

    #[test]
    fn a_range_and_its_predecessor_meet_exactly_once() {
        // Without this the comparison on an arbitrary range double counts a boundary post, or has a
        // gap.
        let now = DateTime::parse_from_rfc3339("2026-08-19T09:00:00Z")
            .expect("valid instant")
            .with_timezone(&Utc);
        let period = Period::Custom(
            DateRange::new(day("2026-04-01"), day("2026-06-30"), day("2026-08-19"))
                .expect("a period"),
        );

        let (from, to) = period.range(now);
        let (prev_from, prev_to) = period.previous_range(now);
        assert_eq!(
            prev_to, from,
            "the previous period ends where this one starts"
        );
        assert_eq!(to - from, prev_to - prev_from, "both are the same length");
        assert_eq!(period.days(), 91);

        // A range is absolute: the clock moving must not move it.
        let later = now + TimeDelta::days(30);
        assert_eq!(period.range(later), (from, to));
        assert_ne!(Period::Named(Window::Days28).range(later).1, to);
    }

    #[test]
    fn a_period_reports_which_window_was_named_and_never_invents_a_fourth() {
        // A range is not one of the three windows, so `named()` is `None`.
        assert_eq!(Period::Named(Window::Days90).named(), Some(Window::Days90));
        assert_eq!(Period::Named(Window::Days90).label(), "90d");

        let range = Period::Custom(
            DateRange::new(day("2026-01-01"), day("2026-03-31"), day("2026-08-19"))
                .expect("a period"),
        );
        assert_eq!(range.named(), None);
        assert_eq!(range.label(), "2026-01-01..2026-03-31");
        // The label carries both ends so a frozen report period can be reconstructed.
        assert!(Window::ALL.iter().all(|w| w.as_str() != range.label()));
    }

    #[test]
    fn a_window_and_its_predecessor_meet_exactly_once() {
        // Half-open ranges: a closed range counts the shared instant in both windows.
        let now = DateTime::parse_from_rfc3339("2026-09-30T00:00:00Z")
            .expect("valid instant")
            .with_timezone(&Utc);
        let (from, to) = Window::Days28.range(now);
        let (prev_from, prev_to) = Window::Days28.previous_range(now);

        assert_eq!(to, now);
        assert_eq!(
            prev_to, from,
            "the previous window ends where this one starts"
        );
        assert_eq!(
            to - from,
            prev_to - prev_from,
            "both windows are the same length"
        );
        assert_eq!(to - from, TimeDelta::days(28));
    }

    #[test]
    fn the_assembled_statement_puts_the_page_placeholders_after_the_filters() {
        // The body binds `$1..$4`; `limit` must start at `$5`.
        let sql = list_sql(
            POSTS_BODY,
            order_fragment(PostSort::Views, SortOrder::Descending),
            5,
        );
        assert!(sql.ends_with("limit $5 offset $6"), "{sql}");
        assert!(sql.contains("order by views desc, t.id"), "{sql}");
        assert!(
            POSTS_BODY.contains("$4") && !POSTS_BODY.contains("$5"),
            "the body owns $1..$4"
        );
    }

    #[test]
    fn failed_targets_are_excluded_from_every_figure() {
        // A failed target carries zeroed counters and would skew every average.
        assert!(
            OVERVIEW_FROM.contains("t.status = 'posted'"),
            "{OVERVIEW_FROM}"
        );
        assert!(POSTS_BODY.contains("t.status = 'posted'"), "{POSTS_BODY}");
        assert!(POSTS_COUNT.contains("t.status = 'posted'"), "{POSTS_COUNT}");
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in [
            "p.workspace_id = $1",
            "($2::timestamptz is null or t.published_at > $2)",
            "($3::timestamptz is null or t.published_at <= $3)",
            "($4::text is null or a.vicevox_platform = $4)",
        ] {
            assert!(
                POSTS_BODY.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                POSTS_COUNT.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn every_window_is_half_open_at_the_start_so_a_post_published_now_is_counted() {
        // With `< $3` a post published at the request instant is outside its window. Half-open at the
        // start keeps `previous_range` ending where `range` begins.
        for sql in [OVERVIEW_FROM, CLICKS_IN_WINDOW, POSTS_BODY, POSTS_COUNT] {
            assert!(
                !sql.contains("published_at < $3") && !sql.contains("published_at >= $2"),
                "a window is half-open at the wrong end: {sql}"
            );
        }
        assert!(
            OVERVIEW_FROM.contains("t.published_at <= $3"),
            "{OVERVIEW_FROM}"
        );
        assert!(
            CLICKS_IN_WINDOW.contains("p.published_at <= $3"),
            "{CLICKS_IN_WINDOW}"
        );
    }

    #[test]
    fn clicks_are_never_joined_into_the_engagement_aggregate() {
        // Joining a table with a different grain multiplies every counter (fan-out).
        assert!(
            !OVERVIEW_FROM.contains("attribution_links"),
            "{OVERVIEW_FROM}"
        );
        assert!(
            CLICKS_IN_WINDOW.contains("attribution_links"),
            "{CLICKS_IN_WINDOW}"
        );
        // The per-post query aggregates in a lateral subquery before it joins.
        assert!(POSTS_BODY.contains("left join lateral"), "{POSTS_BODY}");
    }

    #[test]
    fn a_post_without_a_suggestion_still_appears_in_its_own_analytics() {
        // Studio content has no generation, and a deleted content row leaves the post.
        assert!(POSTS_BODY.contains("left join content"), "{POSTS_BODY}");
        assert!(POSTS_BODY.contains("left join generations"), "{POSTS_BODY}");
    }

    #[test]
    fn the_network_is_the_accounts() {
        // Every target's platform is `vicevox`; the network is on the account.
        for sql in [OVERVIEW_FROM, POSTS_BODY, POSTS_COUNT] {
            assert!(
                sql.contains("join social_accounts a on a.id = t.account_id"),
                "{sql}"
            );
            assert!(!sql.contains("t.platform"), "{sql}");
        }
        assert!(POSTS_BODY.contains("a.vicevox_platform as network"));
    }

    #[test]
    fn the_totals_projection_is_written_once() {
        // The overall total and the per-network breakdown must agree.
        for column in ["views", "likes", "comments", "shares", "saves"] {
            assert!(
                TOTALS_SELECT
                    .contains(&format!("coalesce(sum(t.{column}), 0)::bigint as {column}")),
                "`{column}` missing from the shared projection"
            );
        }
    }

    #[test]
    fn no_statement_here_filters_by_a_team_id() {
        // Every joined table carries the generated policy; a repeated tenant predicate is a chance to
        // get it wrong.
        for sql in [OVERVIEW_FROM, POSTS_BODY, POSTS_COUNT, CLICKS_IN_WINDOW] {
            assert!(!sql.contains("team_id"), "{sql}");
        }
    }
}
