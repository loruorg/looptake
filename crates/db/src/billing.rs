//! Stripe's side: webhook events already handled, and the top-up receipts from before plans.

use chrono::{DateTime, Utc};
use looptake_core::TeamId;
use uuid::Uuid;

use crate::error::Result;
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A top-up paid before plans. Kept so the billing history shows its receipt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub id: Uuid,
    #[serde(skip)]
    pub team_id: TeamId,
    /// What the customer paid, in cents, before any tax.
    pub amount_cents: i64,
    pub currency: String,
    pub method: String,
    pub receipt_url: Option<String>,
    pub created_at: DateTime<Utc>,
}

const RECORD_EVENT: &str = "\
insert into billing_events (id, team_id, event_type)
values ($1, $2, $3)
on conflict (id) do nothing
returning id";

const SELECT_RECEIPTS: &str = "\
select id, team_id, amount_cents, currency, method, receipt_url, created_at
  from topups
 order by created_at desc, id desc
 limit $1 offset $2";

const COUNT_RECEIPTS: &str = "select count(*) as total from topups";

fn map(row: &sqlx::postgres::PgRow) -> Result<Receipt> {
    Ok(Receipt {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        amount_cents: row.col("amount_cents")?,
        currency: row.col("currency")?,
        method: row.col("method")?,
        receipt_url: row.col("receipt_url")?,
        created_at: row.col("created_at")?,
    })
}

/// Mark a webhook event handled. `false` when it already was: the caller does nothing.
pub async fn record_event(scope: &mut TeamScope<'_>, id: &str, event_type: &str) -> Result<bool> {
    let row = sqlx::query(RECORD_EVENT)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(event_type)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// The old top-up receipts, newest first.
pub async fn receipts(
    scope: &mut TeamScope<'_>,
    page: crate::Page,
) -> Result<crate::Paginated<Receipt>> {
    let total = sqlx::query(COUNT_RECEIPTS)
        .fetch_one(scope.conn())
        .await?
        .col("total")?;
    let rows = sqlx::query(SELECT_RECEIPTS)
        .bind(i64::from(page.limit()))
        .bind(page.offset())
        .fetch_all(scope.conn())
        .await?;
    Ok(crate::Paginated::new(
        rows.iter().map(map).collect::<Result<_>>()?,
        total,
        page,
    ))
}
