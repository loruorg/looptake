//! Outbound webhooks and their delivery attempts.
//!
//! The payload is stored once and resent verbatim, because the HMAC signature covers those bytes.
//! An empty `events` array means every event. The signing secret is encrypted at rest and only
//! [`fetch_secret`] returns it. `next_attempt_at` records intent for `GET /webhooks`; retries run as
//! `job_queue` jobs, so each delivery has one sender.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, WorkspaceId};
use uuid::Uuid;

use crate::enums::DeliveryStatus;
use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// Consecutive failures that disable an endpoint (about a day of retries), so the dashboard can show
/// a dead endpoint.
pub const FAILURE_LIMIT: i32 = 10;

/// Attempts kept per delivery row; a rolling window, oldest dropped first.
pub const ATTEMPT_LOG_LIMIT: usize = 10;

/// A webhook subscription as stored, without its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Webhook {
    /// The subscription's id.
    pub id: Uuid,
    /// The team.
    pub team_id: TeamId,
    /// The workspace, when the subscription is narrowed to one brand. `None` receives events from
    /// every workspace, which is what an agency with one endpoint wants.
    pub workspace_id: Option<WorkspaceId>,
    /// Where events are posted. HTTPS only, enforced by the column.
    pub url: String,
    /// Event names wanted. Empty means all; see the module docs.
    pub events: Vec<String>,
    /// The customer's note.
    pub description: Option<String>,
    /// Whether the customer has it turned on.
    pub active: bool,
    /// Consecutive failures. Reset to zero on any success.
    pub failure_count: i32,
    /// When we gave up on it.
    pub disabled_at: Option<DateTime<Utc>>,
    /// Why we gave up, in words a customer can act on. Set in the same statement as
    /// [`Self::disabled_at`].
    pub disabled_reason: Option<String>,
    /// When it last received anything.
    pub last_delivery_at: Option<DateTime<Utc>>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
}

impl Webhook {
    /// Whether this endpoint should receive `event`: active, not disabled, and subscribed to it or to all.
    #[must_use]
    pub fn wants(&self, event: &str) -> bool {
        self.active
            && self.disabled_at.is_none()
            && (self.events.is_empty() || self.events.iter().any(|e| e == event))
    }

    /// Whether this endpoint also covers `workspace`.
    #[must_use]
    pub fn covers(&self, workspace: WorkspaceId) -> bool {
        self.workspace_id.is_none_or(|scoped| scoped == workspace)
    }
}

/// What one attempt at a delivery did. Kept per attempt so later attempts do not hide earlier failures.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    /// When the request was sent.
    pub at: DateTime<Utc>,
    /// The endpoint's status code, when it answered at all.
    pub status: Option<i32>,
    /// How long we waited, in milliseconds.
    pub latency_ms: i64,
    /// The transport error, when there was no status at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Attempt {
    /// The row this appends to `webhook_deliveries.attempt_log`.
    #[must_use]
    pub fn as_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|_| serde_json::json!({}))
    }
}

/// One delivery attempt record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// The delivery's id.
    pub id: Uuid,
    /// The subscription it is for.
    pub webhook_id: Uuid,
    /// The event name.
    pub event: String,
    /// The exact body that was signed.
    pub payload: serde_json::Value,
    /// Where the attempt is.
    pub status: DeliveryStatus,
    /// How many times it has been tried.
    pub attempts: i32,
    /// The endpoint's status code, when it answered.
    pub response_status: Option<i32>,
    /// Its body, truncated by the caller before it got here — an endpoint that answers with a 4 MB
    /// HTML error page would otherwise put that page in this table once per event.
    pub response_body: Option<String>,
    /// The transport error, when it did not answer at all.
    pub last_error: Option<String>,
    /// Every attempt, oldest first, capped at [`ATTEMPT_LOG_LIMIT`].
    pub attempt_log: Vec<Attempt>,
    /// When to try again. Recorded intent, not the mechanism — see the module docs.
    pub next_attempt_at: Option<DateTime<Utc>>,
    /// When it succeeded.
    pub delivered_at: Option<DateTime<Utc>>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
}

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const WEBHOOK_COLUMNS: &str = "\
id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
disabled_reason, last_delivery_at, created_at";

const INSERT_WEBHOOK: &str = "\
insert into webhooks (id, team_id, workspace_id, url, secret_encrypted, events, description)
values ($1, $2, $3, $4, $5, $6, $7)
returning id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
          disabled_reason, last_delivery_at, created_at";

const SELECT_WEBHOOKS: &str = "\
select id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
       disabled_reason, last_delivery_at, created_at
  from webhooks
 order by created_at desc";

const SELECT_WEBHOOK: &str = "\
select id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
       disabled_reason, last_delivery_at, created_at
  from webhooks
 where id = $1";

// The dispatch query. `events = '{}'` is the empty-means-all case, spelled out rather than left to
// the caller: a dispatcher that filtered in Rust would have to read every subscription the team
// has on every event, which is the read amplification this index exists to avoid.
const SELECT_SUBSCRIBERS: &str = "\
select id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
       disabled_reason, last_delivery_at, created_at
  from webhooks
 where active
   and disabled_at is null
   and (workspace_id is null or workspace_id = $1)
   and (cardinality(events) = 0 or $2 = any(events))
 order by created_at";

const SELECT_SECRET: &str = "select secret_encrypted from webhooks where id = $1";

// Turning an endpoint back **on** also clears the disablement and resets the failure streak.
// Otherwise a disabled endpoint receives nothing, never succeeds and can never recover
// (`SELECT_SUBSCRIBERS` filters `disabled_at is null`; only `RECORD_SUCCESS` clears it). The
// `case when $6` is on the bind, so only an explicit `active: true` clears; pausing keeps the streak
// and reason.
const UPDATE_WEBHOOK: &str = "\
update webhooks
   set url = coalesce($2, url),
       events = coalesce($3, events),
       description = case when $4 then $5 else description end,
       active = coalesce($6, active),
       failure_count = case when $6 then 0 else failure_count end,
       disabled_at = case when $6 then null else disabled_at end,
       disabled_reason = case when $6 then null else disabled_reason end
 where id = $1
returning id, team_id, workspace_id, url, events, description, active, failure_count, disabled_at,
          disabled_reason, last_delivery_at, created_at";

const DELETE_WEBHOOK: &str = "delete from webhooks where id = $1 returning id";

// Success resets the counter *and* clears the disablement, so an endpoint that comes back works
// again without the customer having to notice it was ever off. The reason goes with the timestamp:
// a row saying "disabled: too many failures" with no `disabled_at` is worse than saying nothing.
const RECORD_SUCCESS: &str = "\
update webhooks
   set failure_count = 0, disabled_at = null, disabled_reason = null, last_delivery_at = $2
 where id = $1
returning failure_count";

const RECORD_FAILURE: &str = "\
update webhooks
   set failure_count = failure_count + 1,
       last_delivery_at = $2,
       disabled_at = case when failure_count + 1 >= $3 then coalesce(disabled_at, $2) else disabled_at end,
       disabled_reason = case when failure_count + 1 >= $3 then coalesce(disabled_reason, $4) else disabled_reason end
 where id = $1
returning failure_count, disabled_at";

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const DELIVERY_COLUMNS: &str = "\
id, webhook_id, event, payload, status, attempts, response_status, response_body, last_error,
attempt_log, next_attempt_at, delivered_at, created_at";

const INSERT_DELIVERY: &str = "\
insert into webhook_deliveries (id, team_id, webhook_id, event, payload, next_attempt_at)
values ($1, $2, $3, $4, $5, $6)
returning id, webhook_id, event, payload, status, attempts, response_status, response_body,
          last_error, attempt_log, next_attempt_at, delivered_at, created_at";

const SELECT_DELIVERY: &str = "\
select id, webhook_id, event, payload, status, attempts, response_status, response_body,
       last_error, attempt_log, next_attempt_at, delivered_at, created_at
  from webhook_deliveries
 where id = $1";

const SELECT_DELIVERIES: &str = "\
select id, webhook_id, event, payload, status, attempts, response_status, response_body,
       last_error, attempt_log, next_attempt_at, delivered_at, created_at
  from webhook_deliveries
 where webhook_id = $1
 order by created_at desc
 limit $2";

/// The rolling attempt window: `attempt_log - 0` drops the oldest element, so the statement caps the
/// array. Test-only, like [`WEBHOOK_COLUMNS`]; the literal `10` must equal [`ATTEMPT_LOG_LIMIT`].
#[cfg(test)]
const APPEND_ATTEMPT: &str =
    "(case when jsonb_array_length(attempt_log) >= 10 then attempt_log - 0 else attempt_log end)";

const MARK_DELIVERED: &str = "\
update webhook_deliveries
   set status = 'delivered', attempts = attempts + 1, response_status = $2, response_body = $3,
       delivered_at = $4, next_attempt_at = null, last_error = null,
       attempt_log = (case when jsonb_array_length(attempt_log) >= 10 then attempt_log - 0 else attempt_log end) || $5
 where id = $1 and status = 'pending'
returning id";

// `status` is decided by the statement rather than by the caller, so "was that the last attempt"
// is answered against the row's own counter instead of against a number the caller carried.
const MARK_ATTEMPT_FAILED: &str = "\
update webhook_deliveries
   set attempts = attempts + 1,
       response_status = $2,
       response_body = $3,
       last_error = $4,
       attempt_log = (case when jsonb_array_length(attempt_log) >= 10 then attempt_log - 0 else attempt_log end) || $7,
       next_attempt_at = case when attempts + 1 >= $5 then null else $6 end,
       status = case when attempts + 1 >= $5 then 'failed' else 'pending' end
 where id = $1 and status = 'pending'
returning status, attempts";

fn map(row: &sqlx::postgres::PgRow) -> Result<Webhook> {
    Ok(Webhook {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        workspace_id: row.opt_id("workspace_id")?,
        url: row.col("url")?,
        events: row.col("events")?,
        description: row.col("description")?,
        active: row.col("active")?,
        failure_count: row.col("failure_count")?,
        disabled_at: row.col("disabled_at")?,
        disabled_reason: row.col("disabled_reason")?,
        last_delivery_at: row.col("last_delivery_at")?,
        created_at: row.col("created_at")?,
    })
}

fn map_delivery(row: &sqlx::postgres::PgRow) -> Result<Delivery> {
    // An unreadable log reads as empty: it is history, and one bad entry must not break the listing.
    let attempt_log: serde_json::Value = row.col("attempt_log")?;
    let attempt_log = serde_json::from_value(attempt_log).unwrap_or_default();

    Ok(Delivery {
        id: row.col("id")?,
        webhook_id: row.col("webhook_id")?,
        event: row.col("event")?,
        payload: row.col("payload")?,
        status: row.wire("status")?,
        attempts: row.col("attempts")?,
        response_status: row.col("response_status")?,
        response_body: row.col("response_body")?,
        last_error: row.col("last_error")?,
        attempt_log,
        next_attempt_at: row.col("next_attempt_at")?,
        delivered_at: row.col("delivered_at")?,
        created_at: row.col("created_at")?,
    })
}

/// Subscribe an endpoint. A duplicate URL is [`DbError::Conflict`] on `webhooks_team_url_key`.
pub async fn create(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    workspace_id: Option<WorkspaceId>,
    url: &str,
    secret_encrypted: &[u8],
    events: &[String],
    description: Option<&str>,
) -> Result<Webhook> {
    if !url.starts_with("https://") {
        // The column has the same CHECK. Refusing here names the rule instead of the constraint,
        // and the rule is worth stating: an event carries post ids and captions, and a plain-HTTP
        // endpoint puts them on the wire in clear.
        return Err(DbError::InvalidRow {
            detail: "a webhook URL must be https".to_owned(),
        });
    }
    if secret_encrypted.is_empty() {
        return Err(DbError::InvalidRow {
            detail: "a webhook needs a signing secret".to_owned(),
        });
    }

    let row = sqlx::query(INSERT_WEBHOOK)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(workspace_id.map(WorkspaceId::as_uuid))
        .bind(url)
        .bind(secret_encrypted)
        .bind(events)
        .bind(description)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Every subscription the scoped team has, newest first.
pub async fn list(scope: &mut TeamScope<'_>) -> Result<Vec<Webhook>> {
    let rows = sqlx::query(SELECT_WEBHOOKS).fetch_all(scope.conn()).await?;
    rows.iter().map(map).collect()
}

/// One subscription.
pub async fn fetch(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Webhook> {
    let row = sqlx::query(SELECT_WEBHOOK)
        .bind(id)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The endpoints that should receive `event` from `workspace`, filtered in SQL.
pub async fn subscribers(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    event: &str,
) -> Result<Vec<Webhook>> {
    let rows = sqlx::query(SELECT_SUBSCRIBERS)
        .bind(workspace_id.as_uuid())
        .bind(event)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// The encrypted signing secret for one endpoint.
///
/// Its own function so the listing cannot carry it. See the module docs.
pub async fn fetch_secret(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Vec<u8>> {
    let row = sqlx::query(SELECT_SECRET)
        .bind(id)
        .fetch_one(scope.conn())
        .await?;
    row.col::<Vec<u8>>("secret_encrypted")
}

/// Change a subscription's URL, events, description or on/off state. `None` leaves a field alone;
/// `description` is a nested option so clearing differs from omitting. Callers pass `None` for
/// `description` today because no read returns it. `active: Some(true)` also clears a disablement
/// (see `UPDATE_WEBHOOK`).
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a URL that is not HTTPS. [`DbError::NotFound`] for an id this tenant
/// cannot see. [`DbError::Conflict`] on `webhooks_team_url_key` when the team already subscribes the
/// new URL.
pub async fn update(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    url: Option<&str>,
    events: Option<&[String]>,
    description: Option<Option<&str>>,
    active: Option<bool>,
) -> Result<Webhook> {
    if let Some(url) = url
        && !url.starts_with("https://")
    {
        return Err(DbError::InvalidRow {
            detail: "a webhook URL must be https".to_owned(),
        });
    }
    let row = sqlx::query(UPDATE_WEBHOOK)
        .bind(id)
        .bind(url)
        .bind(events)
        .bind(description.is_some())
        .bind(description.flatten())
        .bind(active)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Unsubscribe an endpoint. Its delivery history goes with it.
pub async fn delete(scope: &mut TeamScope<'_>, id: Uuid) -> Result<bool> {
    let row = sqlx::query(DELETE_WEBHOOK)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Record that an endpoint answered, clearing the failure streak and any disablement.
pub async fn record_success(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(RECORD_SUCCESS)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Record a failed delivery, disabling the endpoint once the streak reaches `FAILURE_LIMIT`.
///
/// Returns the new streak and whether the endpoint is now disabled. `coalesce(disabled_at, $2)` keeps
/// the time we first gave up.
pub async fn record_failure(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    at: DateTime<Utc>,
    reason: &str,
) -> Result<(i32, bool)> {
    let row = sqlx::query(RECORD_FAILURE)
        .bind(id)
        .bind(at)
        .bind(FAILURE_LIMIT)
        .bind(reason)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let count: i32 = row.col("failure_count")?;
    let disabled: Option<DateTime<Utc>> = row.col("disabled_at")?;
    Ok((count, disabled.is_some()))
}

/// Queue one delivery of an already-signed payload.
pub async fn enqueue_delivery(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    webhook_id: Uuid,
    event: &str,
    payload: &serde_json::Value,
    next_attempt_at: Option<DateTime<Utc>>,
) -> Result<Delivery> {
    let row = sqlx::query(INSERT_DELIVERY)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(webhook_id)
        .bind(event)
        .bind(payload)
        .bind(next_attempt_at)
        .fetch_one(scope.conn())
        .await?;
    map_delivery(&row)
}

/// One delivery, by id. A retry sends the bytes stored here, which the signature covers.
pub async fn fetch_delivery(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Delivery> {
    let row = sqlx::query(SELECT_DELIVERY)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_delivery(&row)
}

/// One endpoint's delivery history, newest first.
pub async fn deliveries(
    scope: &mut TeamScope<'_>,
    webhook_id: Uuid,
    limit: i64,
) -> Result<Vec<Delivery>> {
    let rows = sqlx::query(SELECT_DELIVERIES)
        .bind(webhook_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_delivery).collect()
}

/// Record a 2xx.
pub async fn mark_delivered(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    attempt: &Attempt,
    response_body: Option<&str>,
) -> Result<bool> {
    let row = sqlx::query(MARK_DELIVERED)
        .bind(id)
        .bind(attempt.status)
        .bind(response_body)
        .bind(attempt.at)
        .bind(attempt.as_json())
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Record a failed attempt; the statement decides from the row's own counter whether another follows.
/// Returns the resulting status.
pub async fn mark_attempt_failed(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    attempt: &Attempt,
    response_body: Option<&str>,
    error: &str,
    max_attempts: i32,
    next_attempt_at: DateTime<Utc>,
) -> Result<DeliveryStatus> {
    let row = sqlx::query(MARK_ATTEMPT_FAILED)
        .bind(id)
        .bind(attempt.status)
        .bind(response_body)
        .bind(error)
        .bind(max_attempts.max(1))
        .bind(next_attempt_at)
        .bind(attempt.as_json())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    row.wire::<DeliveryStatus>("status")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn webhook(events: Vec<String>, active: bool, disabled: bool) -> Webhook {
        Webhook {
            id: Uuid::nil(),
            team_id: TeamId::nil(),
            workspace_id: None,
            url: "https://example.com/hook".to_owned(),
            events,
            description: None,
            active,
            failure_count: 0,
            disabled_at: disabled.then_some(DateTime::UNIX_EPOCH),
            disabled_reason: disabled.then(|| "too many consecutive failures".to_owned()),
            last_delivery_at: None,
            created_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn an_empty_subscription_receives_everything() {
        // The most common webhook support ticket is an endpoint that silently receives nothing
        // because a box was not ticked. Empty-means-all makes the default useful.
        assert!(webhook(Vec::new(), true, false).wants("post.published"));
        assert!(webhook(vec!["post.published".to_owned()], true, false).wants("post.published"));
        assert!(!webhook(vec!["post.failed".to_owned()], true, false).wants("post.published"));
    }

    #[test]
    fn a_disabled_or_switched_off_endpoint_receives_nothing() {
        assert!(!webhook(Vec::new(), false, false).wants("post.published"));
        assert!(!webhook(Vec::new(), true, true).wants("post.published"));
    }

    #[test]
    fn the_dispatch_query_says_the_same_thing_as_wants() {
        // Two definitions of "should this endpoint get this event" is one too many: the dispatcher
        // uses the query and the dashboard uses the method, and a customer would see an endpoint
        // listed as subscribed that never receives anything.
        assert!(
            SELECT_SUBSCRIBERS.contains("active"),
            "{SELECT_SUBSCRIBERS}"
        );
        assert!(
            SELECT_SUBSCRIBERS.contains("disabled_at is null"),
            "{SELECT_SUBSCRIBERS}"
        );
        assert!(
            SELECT_SUBSCRIBERS.contains("cardinality(events) = 0 or $2 = any(events)"),
            "{SELECT_SUBSCRIBERS}"
        );
    }

    #[test]
    fn a_team_wide_endpoint_covers_every_workspace() {
        // Agencies want one endpoint for all their brands, and a scoped one for the brand that has
        // its own integration. Both, at once.
        let team_wide = webhook(Vec::new(), true, false);
        assert!(team_wide.covers(WorkspaceId::nil()));

        let scoped = Webhook {
            workspace_id: Some(WorkspaceId::nil()),
            ..team_wide
        };
        assert!(scoped.covers(WorkspaceId::nil()));
        assert!(SELECT_SUBSCRIBERS.contains("workspace_id is null or workspace_id = $1"));
    }

    #[test]
    fn a_plain_http_endpoint_is_refused_before_the_constraint_sees_it() {
        // An event carries post ids and captions. The column has the same CHECK; refusing here
        // names the rule rather than the constraint.
        let migration = include_str!("../migrations/0020_webhooks.sql");
        assert!(migration.contains("url like 'https://%'"));
    }

    #[test]
    fn a_recovered_endpoint_is_re_enabled_by_its_own_success() {
        // Otherwise a customer whose server was down for an hour has to find a button nobody told
        // them about.
        assert!(
            RECORD_SUCCESS.contains("failure_count = 0"),
            "{RECORD_SUCCESS}"
        );
        assert!(
            RECORD_SUCCESS.contains("disabled_at = null"),
            "{RECORD_SUCCESS}"
        );
    }

    #[test]
    fn disablement_records_when_we_first_gave_up_and_why() {
        // `coalesce(disabled_at, $2)` rather than `$2`: the date a customer needs is the day it
        // stopped working, not the most recent retry against a dead host. The reason is written by
        // the same statement, so a row cannot say "disabled" and offer nothing to fix.
        assert!(
            RECORD_FAILURE.contains("coalesce(disabled_at, $2)"),
            "{RECORD_FAILURE}"
        );
        assert!(
            RECORD_FAILURE.contains("coalesce(disabled_reason, $4)"),
            "{RECORD_FAILURE}"
        );
        assert!(
            RECORD_FAILURE.contains("failure_count + 1 >= $3"),
            "{RECORD_FAILURE}"
        );
        assert_eq!(FAILURE_LIMIT, 10);
    }

    #[test]
    fn every_attempt_is_kept_and_the_window_is_capped_by_the_statement() {
        // Each attempt is logged, capped in SQL.
        for sql in [MARK_DELIVERED, MARK_ATTEMPT_FAILED] {
            assert!(sql.contains(APPEND_ATTEMPT), "{sql}");
        }
        assert!(
            APPEND_ATTEMPT.contains(&format!(">= {ATTEMPT_LOG_LIMIT}")),
            "the literal in the statement drifted from ATTEMPT_LOG_LIMIT: {APPEND_ATTEMPT}"
        );
        let migration = include_str!("../migrations/0028_webhook_delivery.sql");
        assert!(migration.contains("add column attempt_log jsonb not null default '[]'::jsonb"));
        assert!(migration.contains("add column disabled_reason text"));
    }

    #[test]
    fn an_attempt_serialises_as_the_camel_case_object_the_api_returns() {
        // It reaches a customer through `GET /webhooks`, next to every other camelCase field in
        // this API. A `latency_ms` in one object and a `responseStatus` in the next is the kind of
        // inconsistency a client library discovers by failing to parse.
        let attempt = Attempt {
            at: DateTime::UNIX_EPOCH,
            status: Some(503),
            latency_ms: 412,
            error: None,
        };
        let json = attempt.as_json();
        assert_eq!(json["status"], serde_json::json!(503));
        assert_eq!(json["latencyMs"], serde_json::json!(412));
        assert_eq!(
            json.get("error"),
            None,
            "an absent error is absent, not null"
        );
        assert_eq!(
            serde_json::from_value::<Attempt>(json).ok(),
            Some(attempt),
            "the log has to read back as what was written"
        );
    }

    #[test]
    fn the_retry_decision_is_made_against_the_rows_own_counter() {
        // Two workers racing on one delivery must not disagree about whether that was the last
        // attempt; the row's counter is the only value they cannot each hold a stale copy of.
        assert!(
            MARK_ATTEMPT_FAILED.contains("attempts + 1 >= $5"),
            "{MARK_ATTEMPT_FAILED}"
        );
        assert!(
            MARK_ATTEMPT_FAILED.contains("then 'failed' else 'pending' end"),
            "{MARK_ATTEMPT_FAILED}"
        );
        assert!(
            MARK_ATTEMPT_FAILED.contains("and status = 'pending'"),
            "guarded on the state it read"
        );
    }

    #[test]
    fn a_settled_delivery_is_never_written_twice() {
        // Both writers are guarded on `status = 'pending'`, which is what makes two workers racing
        // on one delivery produce one write and one no-op rather than a delivered row that also
        // records a failure.
        for sql in [MARK_DELIVERED, MARK_ATTEMPT_FAILED] {
            assert!(sql.contains("and status = 'pending'"), "{sql}");
        }
    }

    #[test]
    fn switching_an_endpoint_back_on_is_the_only_way_out_of_a_disablement() {
        // These three clauses are what let `PATCH /webhooks/{id}` with `active: true` revive a disabled
        // endpoint.
        assert!(
            SELECT_SUBSCRIBERS.contains("disabled_at is null"),
            "the disablement stopped gating delivery, which is what makes the clause below \
             necessary: {SELECT_SUBSCRIBERS}"
        );
        assert!(
            RECORD_SUCCESS.contains("disabled_at = null"),
            "the only other writer that clears one: {RECORD_SUCCESS}"
        );
        for clause in [
            "failure_count = case when $6 then 0 else failure_count end",
            "disabled_at = case when $6 then null else disabled_at end",
            "disabled_reason = case when $6 then null else disabled_reason end",
        ] {
            assert!(
                UPDATE_WEBHOOK.contains(clause),
                "`{clause}` is gone, so a disabled endpoint cannot be revived: {UPDATE_WEBHOOK}"
            );
        }
        // `case when $6` and not `case when $6 is not null`: pausing an endpoint must keep its
        // streak and its reason, so only an explicit `true` clears. NULL and `false` both take the
        // `else` branch of a bare boolean `case`.
        assert!(
            !UPDATE_WEBHOOK.contains("$6 is not null"),
            "pausing an endpoint now clears its failure history: {UPDATE_WEBHOOK}"
        );
    }

    #[test]
    fn the_secret_is_never_in_a_listing() {
        for sql in [
            SELECT_WEBHOOKS,
            SELECT_WEBHOOK,
            SELECT_SUBSCRIBERS,
            UPDATE_WEBHOOK,
        ] {
            assert!(
                !sql.contains("secret_encrypted"),
                "the secret leaked into: {sql}"
            );
        }
        assert!(
            SELECT_SECRET.contains("secret_encrypted"),
            "{SELECT_SECRET}"
        );
    }

    #[test]
    fn the_column_lists_and_the_mappers_agree() {
        for column in WEBHOOK_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_WEBHOOK.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_WEBHOOK.contains(column),
                "`{column}` missing from the insert"
            );
        }
        for column in DELIVERY_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_DELIVERIES.contains(column),
                "`{column}` missing from the delivery read"
            );
            assert!(
                INSERT_DELIVERY.contains(column),
                "`{column}` missing from the delivery insert"
            );
        }
    }
}
