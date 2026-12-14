//! The monthly abuse-limit counters: Turbo posts, content pieces, automations, suggestion batches.
//!
//! Each counter is checked and incremented in one statement (`looptake_consume_quota`), so
//! concurrent requests cannot both pass. Exhaustion is a 429 `quota_exceeded`, distinct from the
//! plan's usage (402 `usage_limit_reached`).

use chrono::NaiveDate;
use looptake_core::Quota;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The metered things `usage_counters` counts.
///
/// A closed set, because [`DbError::QuotaExhausted`] carries the metric name into the API response
/// and must never hold caller data. The column itself is free text (`0017`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuotaMetric {
    /// Turbo posts published this period.
    TurboPosts,
    /// Content pieces rendered this period.
    ContentPieces,
    /// Automations created this period.
    Automations,
    /// Suggestion batches generated this period.
    Generations,
}

impl QuotaMetric {
    /// Every metric.
    pub const ALL: &'static [Self] = &[
        Self::TurboPosts,
        Self::ContentPieces,
        Self::Automations,
        Self::Generations,
    ];

    /// The stored value, which is also what the error carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurboPosts => "turbo_posts",
            Self::ContentPieces => "content_pieces",
            Self::Automations => "automations",
            Self::Generations => "generations",
        }
    }

    /// The ceiling this counter is checked against, from the team's plan.
    ///
    /// The one place metric and ceiling are paired, so enforcement and `GET /me` usage agree.
    /// [`Self::Generations`] is not a plan line (generating is unlimited); it is a runaway-script
    /// guard set to the wider of the Turbo and content-piece ceilings.
    #[must_use]
    pub const fn ceiling(self, limits: &looptake_core::Limits) -> Quota {
        match self {
            Self::TurboPosts => limits.turbo_posts_per_month,
            Self::ContentPieces => limits.content_pieces_per_month,
            Self::Automations => limits.automations_per_month,
            Self::Generations => limits
                .content_pieces_per_month
                .widest(limits.turbo_posts_per_month),
        }
    }
}

impl std::fmt::Display for QuotaMetric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

const CONSUME_QUOTA: &str = "select looptake_consume_quota($1, $2, $3, $4, $5) as used";

// The clamp and predicate live in the migration's function. `select f(...)` always returns one
// row, so "no counter" arrives as a NULL value; read it as `Option`, not `i32`.
const RELEASE_QUOTA: &str = "select looptake_release_quota($1, $2, $3, $4) as used";

const SELECT_USAGE: &str = "\
select metric, used from usage_counters
 where period_start = $1
 order by metric";

const RESET_USAGE: &str = "delete from usage_counters where period_start < $1 returning team_id";

/// Take `wanted` units of `metric` for the period starting `period_start`, or take none.
///
/// Wraps `looptake_consume_quota`, which checks and increments in one statement so concurrent
/// requests cannot both pass.
///
/// Returns the new total. [`DbError::QuotaExhausted`] (a 429, never a 402) when the limit would be
/// exceeded.
pub async fn consume_quota(
    scope: &mut TeamScope<'_>,
    period_start: NaiveDate,
    metric: QuotaMetric,
    wanted: u32,
    limit: Quota,
) -> Result<i32> {
    // The function reads a negative limit as unlimited.
    let limit = match limit.limit() {
        Some(value) => i32::try_from(value).unwrap_or(i32::MAX),
        None => -1,
    };
    let wanted = i32::try_from(wanted).unwrap_or(i32::MAX);

    let row = sqlx::query(CONSUME_QUOTA)
        .bind(scope.team().as_uuid())
        .bind(period_start)
        .bind(metric.as_str())
        .bind(wanted)
        .bind(limit)
        .fetch_one(scope.conn())
        .await?;

    // The function returns NULL — not zero rows — when the `on conflict ... where` clause refused
    // the update, because `select f(...)` always produces one row.
    match row.col::<Option<i32>>("used")? {
        Some(used) => Ok(used),
        None => Err(DbError::QuotaExhausted {
            metric: metric.as_str(),
        }),
    }
}

/// Give `wanted` units of `metric` back, for work that did not happen.
///
/// The inverse of [`consume_quota`]. Metered endpoints take quota before usage, so a later 402
/// must give the unit back.
///
/// Clamps at zero rather than raising (`0035`). Returns the new value, or `None` when there is no
/// counter.
pub async fn release_quota(
    scope: &mut TeamScope<'_>,
    period_start: NaiveDate,
    metric: QuotaMetric,
    wanted: u32,
) -> Result<Option<i32>> {
    let wanted = i32::try_from(wanted).unwrap_or(i32::MAX);
    let row = sqlx::query(RELEASE_QUOTA)
        .bind(scope.team().as_uuid())
        .bind(period_start)
        .bind(metric.as_str())
        .bind(wanted)
        .fetch_one(scope.conn())
        .await?;
    row.col::<Option<i32>>("used")
}

/// Every counter for a period, metric order.
pub async fn usage(
    scope: &mut TeamScope<'_>,
    period_start: NaiveDate,
) -> Result<Vec<(String, i32)>> {
    let rows = sqlx::query(SELECT_USAGE)
        .bind(period_start)
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| Ok((row.col::<String>("metric")?, row.col::<i32>("used")?)))
        .collect()
}

/// Delete counters for periods before `keep_from`, returning how many rows went.
pub async fn prune_usage(scope: &mut TeamScope<'_>, keep_from: NaiveDate) -> Result<u64> {
    let rows = sqlx::query(RESET_USAGE)
        .bind(keep_from)
        .fetch_all(scope.conn())
        .await?;
    Ok(rows.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quota_metrics_are_the_ones_the_error_can_carry() {
        // `DbError::QuotaExhausted` holds a `&'static str`, never caller data.
        for metric in QuotaMetric::ALL {
            let err = DbError::QuotaExhausted {
                metric: metric.as_str(),
            };
            assert_eq!(
                err.api_error_type(),
                looptake_core::ApiErrorType::QuotaExceeded
            );
            assert_eq!(err.api_error_type().status(), 429);
            assert!(err.to_string().contains(metric.as_str()));
        }
        assert_eq!(QuotaMetric::TurboPosts.as_str(), "turbo_posts");
    }

    #[test]
    fn an_unlimited_quota_becomes_the_negative_the_function_reads_as_unlimited() {
        // `looptake_consume_quota` reads a negative limit as "no ceiling".
        assert_eq!(Quota::Unlimited.limit(), None);
        assert_eq!(Quota::Limited(30).limit(), Some(30));

        let migration = include_str!("../migrations/0017_credit_ledger.sql");
        assert!(migration.contains("p_limit < 0 or usage_counters.used + p_wanted <= p_limit"));
    }

    #[test]
    fn the_quota_check_and_its_increment_are_one_statement() {
        // A separate check and increment would let concurrent requests both pass.
        let migration = include_str!("../migrations/0017_credit_ledger.sql");
        assert!(migration.contains("on conflict (team_id, period_start, metric) do update"));
        assert!(
            CONSUME_QUOTA.contains("looptake_consume_quota($1, $2, $3, $4, $5)"),
            "{CONSUME_QUOTA}"
        );
    }
}
