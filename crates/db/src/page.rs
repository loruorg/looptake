//! Pagination, and the one place a listing statement is allowed to be built as a string.
//!
//! `page` and `limit` come from query strings; [`Page`] clamps them once, so no handler can run
//! `limit 4294967295`. `LIMIT`/`OFFSET` are bound, but `ORDER BY` columns cannot be, so [`list_sql`]
//! takes only `&'static str` fragments: never a string from a request.

use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Postgres};

/// Page size when the caller does not ask for one.
pub const DEFAULT_PAGE_SIZE: u32 = 25;

/// The largest page a caller may ask for.
///
/// A screen's worth of rows, about 40 kB of JSON at most; larger reads are exports.
pub const MAX_PAGE_SIZE: u32 = 100;

/// One page of a listing, already clamped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    number: u32,
    limit: u32,
}

impl Page {
    /// Clamp a caller's `page` and `limit` into something safe to run.
    ///
    /// Page numbers are 1-based; `page=0` is treated as page one.
    #[must_use]
    pub fn new(number: Option<u32>, limit: Option<u32>) -> Self {
        Self {
            number: number.unwrap_or(1).max(1),
            limit: limit.unwrap_or(DEFAULT_PAGE_SIZE).clamp(1, MAX_PAGE_SIZE),
        }
    }

    /// The first page at the default size.
    #[must_use]
    pub const fn first() -> Self {
        Self {
            number: 1,
            limit: DEFAULT_PAGE_SIZE,
        }
    }

    /// A page of exactly `limit` rows, for internal sweeps that are not serving a customer.
    #[must_use]
    pub fn of(limit: u32) -> Self {
        Self {
            number: 1,
            limit: limit.clamp(1, MAX_PAGE_SIZE),
        }
    }

    /// The 1-based page number.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.number
    }

    /// Rows per page.
    #[must_use]
    pub const fn limit(self) -> u32 {
        self.limit
    }

    /// Rows per page, as Postgres wants it.
    #[must_use]
    pub const fn limit_i64(self) -> i64 {
        self.limit as i64
    }

    /// Rows to skip.
    ///
    /// Widened to `i64` before the multiply: a wrapped `u32` offset silently returns the wrong page.
    #[must_use]
    pub const fn offset(self) -> i64 {
        (self.number as i64 - 1) * self.limit as i64
    }

    /// Bind `limit` then `offset`, in that order, onto a query.
    ///
    /// Always together and in the order [`list_sql`] writes them; a swap runs and returns wrong rows.
    pub fn bind(self, query: Query<'_, Postgres, PgArguments>) -> Query<'_, Postgres, PgArguments> {
        query.bind(self.limit_i64()).bind(self.offset())
    }
}

impl Default for Page {
    fn default() -> Self {
        Self::first()
    }
}

/// A page of results plus the totals the API envelope needs:
/// `{"pagination": {total, page, limit, pages}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paginated<T> {
    /// The rows.
    pub items: Vec<T>,
    /// How many rows match the filter across every page.
    pub total: i64,
    /// The 1-based page number these rows came from.
    pub page: u32,
    /// The page size that produced them.
    pub limit: u32,
}

impl<T> Paginated<T> {
    /// Assemble a page.
    #[must_use]
    pub const fn new(items: Vec<T>, total: i64, page: Page) -> Self {
        Self {
            items,
            total,
            page: page.number(),
            limit: page.limit(),
        }
    }

    /// An empty page, for a filter that cannot match anything.
    #[must_use]
    pub const fn empty(page: Page) -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            page: page.number(),
            limit: page.limit(),
        }
    }

    /// How many pages the full result set spans.
    ///
    /// Rounded up, and zero for an empty result, so a paging client never fetches a missing page.
    #[must_use]
    pub fn pages(&self) -> u32 {
        if self.total <= 0 || self.limit == 0 {
            return 0;
        }
        // `unsigned_abs` and `try_from` rather than `as`: stays correct even if the early return moves.
        let total = self.total.unsigned_abs();
        let limit = u64::from(self.limit);
        // Ceiling division; the result cannot exceed `total`, which came from a `count(*)`.
        u32::try_from(total.div_ceil(limit)).unwrap_or(u32::MAX)
    }

    /// Transform each row, keeping the page metadata.
    pub fn map<U, F: FnMut(T) -> U>(self, f: F) -> Paginated<U> {
        Paginated {
            items: self.items.into_iter().map(f).collect(),
            total: self.total,
            page: self.page,
            limit: self.limit,
        }
    }

    /// Transform each row fallibly.
    ///
    /// A row that no longer decodes is a deploy problem, not a row to drop.
    pub fn try_map<U, E, F: FnMut(T) -> Result<U, E>>(self, f: F) -> Result<Paginated<U>, E> {
        let items = self
            .items
            .into_iter()
            .map(f)
            .collect::<Result<Vec<U>, E>>()?;
        Ok(Paginated {
            items,
            total: self.total,
            page: self.page,
            limit: self.limit,
        })
    }
}

/// The `like` pattern that finds `words` anywhere, with the wildcards in them escaped, so a
/// customer's `50%_off` matches only itself. Backslash is Postgres' default `like` escape.
#[must_use]
pub fn contains_pattern(words: &str) -> String {
    let escaped = words
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Assemble a listing statement from static fragments plus the two bind placeholders.
///
/// `body` is everything up to the ordering, with its own `$1..$n`; `order_by` is the clause
/// without keywords; `next_param` is the first free placeholder. `&'static str` fragments mean a
/// sort column from a query string cannot compile. Input whitelists live beside the endpoints
/// (see [`crate::analytics`]).
#[must_use]
pub fn list_sql(body: &'static str, order_by: &'static str, next_param: usize) -> String {
    format!(
        "{body} order by {order_by} limit ${next_param} offset ${}",
        next_param + 1
    )
}

/// Wrap built SQL for `sqlx::query`.
///
/// `sqlx` 0.9 needs an explicit assertion for non-`'static` SQL; this is the only one in the
/// crate, reachable only from [`list_sql`] output.
#[must_use]
pub fn assert_built(sql: String) -> AssertSqlSafe<String> {
    AssertSqlSafe(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_page_is_the_first_one_at_the_default_size() {
        let page = Page::new(None, None);
        assert_eq!(page.number(), 1);
        assert_eq!(page.limit(), DEFAULT_PAGE_SIZE);
        assert_eq!(page.offset(), 0);
    }

    #[test]
    fn a_limit_of_four_billion_becomes_a_hundred() {
        // `limit 4294967295` would scan a customer's whole history into one response.
        assert_eq!(Page::new(None, Some(u32::MAX)).limit(), MAX_PAGE_SIZE);
        assert_eq!(
            Page::new(None, Some(0)).limit(),
            1,
            "a limit of zero returns nothing forever"
        );
        assert_eq!(Page::new(None, Some(10)).limit(), 10);
    }

    #[test]
    fn page_zero_is_page_one() {
        // Clients that count from zero are common and harmless here.
        assert_eq!(Page::new(Some(0), None).number(), 1);
        assert_eq!(Page::new(Some(0), None).offset(), 0);
    }

    #[test]
    fn the_offset_does_not_wrap_at_a_huge_page_number() {
        // In `u32` this wraps silently and returns the wrong page.
        let page = Page::new(Some(u32::MAX), Some(100));
        assert_eq!(page.offset(), (i64::from(u32::MAX) - 1) * 100);
        assert!(
            page.offset() > i64::from(u32::MAX),
            "must be computed in i64"
        );
    }

    #[test]
    fn the_page_count_rounds_up() {
        // Rounding down would lose the last row for clients that trust `pages`.
        let page = Page::new(None, Some(25));
        assert_eq!(Paginated::new(vec![()], 26, page).pages(), 2);
        assert_eq!(Paginated::new(vec![()], 25, page).pages(), 1);
        assert_eq!(Paginated::new(vec![()], 50, page).pages(), 2);
        assert_eq!(Paginated::new(vec![()], 51, page).pages(), 3);
    }

    #[test]
    fn an_empty_result_spans_no_pages() {
        // Reporting one page would make a paging client fetch a page that does not exist.
        let empty: Paginated<()> = Paginated::empty(Page::first());
        assert_eq!(empty.pages(), 0);
        assert_eq!(empty.total, 0);
        assert!(empty.items.is_empty());
    }

    #[test]
    fn the_listing_statement_puts_limit_before_offset() {
        // Reversed binds still run and return rows, but the wrong ones.
        let sql = list_sql(
            "select 1 from posts where workspace_id = $1",
            "created_at desc",
            2,
        );
        assert_eq!(
            sql,
            "select 1 from posts where workspace_id = $1 order by created_at desc limit $2 offset $3"
        );
        let limit_at = sql.find("limit").expect("has a limit");
        let offset_at = sql.find("offset").expect("has an offset");
        assert!(limit_at < offset_at);
    }

    #[test]
    fn the_placeholders_follow_the_filters_parameters() {
        // With three filter binds, `limit` must be `$4`.
        let sql = list_sql(
            "select 1 from x where a = $1 and b = $2 and c = $3",
            "id",
            4,
        );
        assert!(sql.ends_with("limit $4 offset $5"), "{sql}");
    }

    #[test]
    fn mapping_a_page_keeps_its_envelope() {
        let page = Paginated::new(vec![1_i32, 2, 3], 17, Page::new(Some(2), Some(3)));
        let mapped = page.map(|n| n * 2);
        assert_eq!(mapped.items, vec![2, 4, 6]);
        assert_eq!(mapped.total, 17);
        assert_eq!(mapped.page, 2);
        assert_eq!(mapped.limit, 3);
        assert_eq!(mapped.pages(), 6);
    }

    #[test]
    fn a_failed_row_decode_fails_the_page_rather_than_dropping_the_row() {
        // Fail the page (500 naming the column) rather than silently drop a row.
        let page = Paginated::new(vec![1_i32, -2, 3], 3, Page::first());
        let result: Result<Paginated<u32>, &str> =
            page.try_map(|n| u32::try_from(n).map_err(|_| "negative"));
        assert_eq!(result.expect_err("must fail"), "negative");
    }
}
