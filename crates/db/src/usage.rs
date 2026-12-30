//! The usage meter and its ledger.
//!
//! Every write takes the `teams` row lock first (`for update`), so parallel jobs are ordered and a
//! reservation that passes the budget check stays inside it. The lock also opens the period: a
//! write in a new period resets `teams.usage_micros` before it adds
//! ([`looptake_core::usage::open_period`]). `usage_ledger` is the truth and the column its cache;
//! [`recompute`] re-derives the cache.
//!
//! Callers pass provider price. Under a plan each counted write is stored in credits, as the
//! credit table prices it ([`Terms::charge`]); billing off stores the provider price.
//!
//! A job [`reserve`]s its estimate, then [`settle`] brings its total to its price, once. A call
//! billed after it ran is a [`record`]. Billing off passes no budget: nothing is refused but a spend
//! cap.

use chrono::{DateTime, Utc};
use looptake_core::usage::{Ceiling, Opened, OverLimit, Stored, open_period, within_cap};
use looptake_core::{Allowance, BillingPeriod, Lane, Meter, Rollover, UsageKind, WorkspaceId};
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// What the meter checks a write against, from the team's allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// The period the allowance counts now.
    pub period: BillingPeriod,
    /// The period's budget before rollover. `None` with billing off.
    pub budget: Option<i64>,
    pub rollover: Option<Rollover>,
}

impl Terms {
    /// What `micros` of provider price moves the meter in `lane`: its credits in micro-USD under a
    /// plan ([`looptake_core::charge_micros`]), the price itself with billing off or in a lane that
    /// does not count.
    #[must_use]
    pub const fn charge(&self, lane: Lane, micros: i64) -> i64 {
        if self.budget.is_some() && lane.counts() {
            looptake_core::charge_micros(micros)
        } else if micros > 0 {
            micros
        } else {
            0
        }
    }

    /// The terms of an allowance.
    #[must_use]
    pub const fn of(allowance: &Allowance) -> Self {
        Self {
            period: allowance.period(),
            budget: allowance.budget(),
            rollover: allowance.rollover(),
        }
    }
}

/// Why a usage row exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryType {
    /// A job's estimate, before it runs.
    Reserve,
    /// The one row that brings a job's total to its receipt. Negative when it gives back.
    Settle,
    /// A call billed after it ran.
    Record,
}

impl EntryType {
    /// Every type, as `usage_ledger_type_valid` lists them.
    pub const ALL: [Self; 3] = [Self::Reserve, Self::Settle, Self::Record];

    /// The stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserve => "reserve",
            Self::Settle => "settle",
            Self::Record => "record",
        }
    }
}

impl std::str::FromStr for EntryType {
    type Err = looptake_core::UnknownUsageKind;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| looptake_core::UnknownUsageKind(s.chars().take(64).collect()))
    }
}

/// One ledger row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageEntry {
    pub id: Uuid,
    #[serde(skip)]
    pub team_id: looptake_core::TeamId,
    pub workspace_id: Option<WorkspaceId>,
    pub period_start: DateTime<Utc>,
    #[serde(serialize_with = "entry_type_wire")]
    pub entry_type: EntryType,
    /// Signed micro-USD.
    pub micros: i64,
    pub kind: Option<UsageKind>,
    pub lane: Lane,
    pub model: Option<String>,
    pub ref_id: Option<Uuid>,
    pub ref_kind: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `serialize_with` passes a reference"
)]
fn entry_type_wire<S: serde::Serializer>(
    value: &EntryType,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(value.as_str())
}

/// What a reservation or a record needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUsage {
    pub id: Uuid,
    pub kind: UsageKind,
    pub lane: Lane,
    /// Micro-USD, never negative.
    pub micros: i64,
    pub model: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    pub ref_id: Option<Uuid>,
    pub ref_kind: Option<String>,
    pub note: Option<String>,
}

impl NewUsage {
    /// `micros` of `kind` in `lane`, against `ref_id`.
    #[must_use]
    pub fn new(
        id: Uuid,
        kind: UsageKind,
        lane: Lane,
        micros: i64,
        ref_id: Option<Uuid>,
        ref_kind: &str,
    ) -> Self {
        Self {
            id,
            kind,
            lane,
            micros: micros.max(0),
            model: None,
            workspace_id: None,
            ref_id,
            ref_kind: Some(ref_kind.to_owned()),
            note: None,
        }
    }

    /// Attach the model that ran the job.
    #[must_use]
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// Attribute the usage to a workspace.
    #[must_use]
    pub const fn with_workspace(mut self, workspace: WorkspaceId) -> Self {
        self.workspace_id = Some(workspace);
        self
    }

    /// A note for the team's history.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// What a write did to the meter.
#[derive(Debug, Clone, PartialEq)]
pub struct Moved {
    pub entry: UsageEntry,
    /// The meter after the write, budget and rollover included.
    pub meter: Meter,
    /// The `usage.threshold` this write crossed and claimed, at most once per period. The caller
    /// sends the webhook.
    pub crossed: Option<u8>,
}

/// What [`settle`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum Settled {
    /// The settlement row. Its `micros` is the change: negative when usage went back.
    Written(Moved),
    /// The job was settled before; a retried worker sees this.
    AlreadySettled(UsageEntry),
    /// Nothing was reserved against the reference (a job from before usage existed).
    NothingReserved,
}

impl Settled {
    /// What the settlement gave back, in micro-USD, never negative.
    #[must_use]
    pub fn released(&self) -> i64 {
        match self {
            Self::Written(moved) => (-moved.entry.micros).max(0),
            Self::AlreadySettled(_) | Self::NothingReserved => 0,
        }
    }
}

/// The meter as read: the period it counts and what is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The period the meter counts (never earlier than the stored one).
    pub period: BillingPeriod,
    pub meter: Meter,
    /// The first period's unused budget in this period's budget (Scale).
    pub bonus: i64,
}

/// The column list a test checks the statements below against.
#[cfg(test)]
const COLUMNS: &str = "id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, \
model, ref_id, ref_kind, note, created_at";

/// Locks the team's row for the rest of the transaction and reads the stored meter. RLS leaves
/// only the scoped team's row.
const LOCK_METER: &str = "\
select usage_period_start, usage_micros, usage_bonus_micros, usage_notified
  from teams
   for update";

const SELECT_METER: &str =
    "select usage_period_start, usage_micros, usage_bonus_micros, usage_notified from teams";

const OPEN_PERIOD: &str = "\
update teams
   set usage_period_start = $1, usage_micros = 0, usage_bonus_micros = $2, usage_notified = 0";

const ADD_TO_METER: &str =
    "update teams set usage_micros = greatest(usage_micros + $1, 0) returning usage_micros";

const CLAIM_THRESHOLD: &str = "\
update teams set usage_notified = $2
 where usage_period_start = $1 and usage_notified < $2
returning usage_notified";

const INSERT_ENTRY: &str = "\
insert into usage_ledger (id, team_id, workspace_id, period_start, entry_type, micros, kind, lane,
                          model, ref_id, ref_kind, note, created_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
returning id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, model, ref_id,
          ref_kind, note, created_at";

/// Everything charged against one job, oldest first.
const SELECT_FOR_REF: &str = "\
select id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, model, ref_id,
       ref_kind, note, created_at
  from usage_ledger
 where ref_id = $1 and ref_kind = $2
 order by created_at asc, id asc";

const SELECT_SETTLED: &str = "\
select id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, model, ref_id,
       ref_kind, note, created_at
  from usage_ledger
 where ref_id = $1 and entry_type = 'settle'";

/// What one period spent, optionally in one workspace: every lane, for the spend caps.
const SPENT_IN_PERIOD: &str = "\
select coalesce(sum(micros), 0)::bigint as spent
  from usage_ledger
 where period_start = $1 and ($2::uuid is null or workspace_id = $2)";

const SELECT_CAPS: &str = "\
select null::uuid as workspace_id, 'Team' as name, t.spend_cap_micros as cap
  from teams t
union all
select w.id, w.name, w.spend_cap_micros from workspaces w where w.archived_at is null
order by 1 nulls first";

const SET_TEAM_CAP: &str = "update teams set spend_cap_micros = $1 returning id";
const SET_WORKSPACE_CAP: &str =
    "update workspaces set spend_cap_micros = $2 where id = $1 returning id";
const SELECT_CAP_FOR: &str = "\
select (select spend_cap_micros from teams) as team_cap,
       (select spend_cap_micros from workspaces where id = $1) as workspace_cap";

const RECOMPUTE: &str = "\
update teams
   set usage_micros = greatest(coalesce((
           select sum(micros) from usage_ledger
            where period_start = teams.usage_period_start and lane = 'metered'), 0), 0)
 where usage_period_start is not null
returning usage_micros";

const SELECT_HISTORY: &str = "\
select id, team_id, workspace_id, period_start, entry_type, micros, kind, lane, model, ref_id,
       ref_kind, note, created_at
  from usage_ledger
 where ($1::timestamptz is null or period_start = $1)
 order by created_at desc, id desc
 limit $2 offset $3";

const COUNT_HISTORY: &str = "select count(*) as total from usage_ledger where ($1::timestamptz is null or period_start = $1)";

const BY_WORKSPACE: &str = "\
select l.workspace_id::text as id,
       coalesce(w.name, case when l.workspace_id is null then 'Team' else 'Deleted workspace' end)
           as name,
       sum(l.micros)::bigint as micros
  from usage_ledger l left join workspaces w on w.id = l.workspace_id
 where l.period_start = $1
 group by l.workspace_id, w.name
having sum(l.micros) <> 0
 order by 3 desc";

const BY_MODEL: &str = "\
select coalesce(model, kind, 'other') as id, coalesce(model, kind, 'Other') as name,
       sum(micros)::bigint as micros
  from usage_ledger
 where period_start = $1
 group by 1, 2
having sum(micros) <> 0
 order by 3 desc";

pub(crate) fn map(row: &sqlx::postgres::PgRow) -> Result<UsageEntry> {
    Ok(UsageEntry {
        id: row.col("id")?,
        team_id: row.id("team_id")?,
        workspace_id: row.opt_id("workspace_id")?,
        period_start: row.col("period_start")?,
        entry_type: row.wire("entry_type")?,
        micros: row.col("micros")?,
        kind: row.opt_wire("kind")?,
        lane: row.wire("lane")?,
        model: row.col("model")?,
        ref_id: row.col("ref_id")?,
        ref_kind: row.col("ref_kind")?,
        note: row.col("note")?,
        created_at: row.col("created_at")?,
    })
}

/// The stored meter, and the threshold already sent in its period.
struct Locked {
    stored: Stored,
    notified: u8,
}

fn read_stored(row: &sqlx::postgres::PgRow) -> Result<Locked> {
    let notified: i16 = row.col("usage_notified")?;
    Ok(Locked {
        stored: Stored {
            period_start: row.col("usage_period_start")?,
            used: row.col("usage_micros")?,
            bonus: row.col("usage_bonus_micros")?,
        },
        notified: u8::try_from(notified).unwrap_or(0),
    })
}

/// Whether the scoped team ever ran a job that a provider prices.
pub async fn any(scope: &mut TeamScope<'_>) -> Result<bool> {
    sqlx::query("select exists (select 1 from usage_ledger) as used")
        .fetch_one(scope.conn())
        .await?
        .col("used")
}

/// Lock the scoped team's row, and with it the meter, for the rest of the transaction.
pub(crate) async fn lock_team(scope: &mut TeamScope<'_>) -> Result<()> {
    sqlx::query(LOCK_METER)
        .fetch_optional(scope.conn())
        .await?
        .map(|_| ())
        .ok_or(DbError::NotFound)
}

/// Lock the team's meter and open the period `terms` counts. Every write starts here.
async fn lock_and_open(scope: &mut TeamScope<'_>, terms: &Terms) -> Result<(Opened, u8)> {
    let row = sqlx::query(LOCK_METER)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let locked = read_stored(&row)?;
    let opened = open_period(locked.stored, terms.period.start, terms.rollover);
    if opened.reset {
        sqlx::query(OPEN_PERIOD)
            .bind(opened.period_start)
            .bind(opened.bonus)
            .execute(scope.conn())
            .await?;
        return Ok((opened, 0));
    }
    Ok((opened, locked.notified))
}

/// The budget of an opened period, rollover included.
fn budget_of(terms: &Terms, opened: &Opened) -> Option<i64> {
    terms
        .budget
        .map(|budget| budget.saturating_add(opened.bonus))
}

/// Add `delta` to the meter when `lane` counts. Returns the meter after.
async fn add(scope: &mut TeamScope<'_>, lane: Lane, delta: i64, used: i64) -> Result<i64> {
    if !lane.counts() || delta == 0 {
        return Ok(used);
    }
    sqlx::query(ADD_TO_METER)
        .bind(delta)
        .fetch_one(scope.conn())
        .await?
        .col("usage_micros")
}

/// Claim the threshold `meter` crossed from `before`, if one was crossed and not sent yet.
async fn claim(
    scope: &mut TeamScope<'_>,
    period_start: DateTime<Utc>,
    meter: Meter,
    before: i64,
    notified: u8,
) -> Result<Option<u8>> {
    let Some(threshold) = meter.crossed(before).filter(|&found| found > notified) else {
        return Ok(None);
    };
    let row = sqlx::query(CLAIM_THRESHOLD)
        .bind(period_start)
        .bind(i16::from(threshold))
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.map(|_| threshold))
}

async fn insert(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    period_start: DateTime<Utc>,
    entry_type: EntryType,
    micros: i64,
    template: &NewUsage,
    note: Option<&str>,
    at: DateTime<Utc>,
) -> Result<UsageEntry> {
    let row = sqlx::query(INSERT_ENTRY)
        .bind(id)
        .bind(scope.team().as_uuid())
        .bind(template.workspace_id.map(WorkspaceId::as_uuid))
        .bind(period_start)
        .bind(entry_type.as_str())
        .bind(micros)
        .bind(template.kind.as_str())
        .bind(template.lane.as_str())
        .bind(template.model.as_deref())
        .bind(template.ref_id)
        .bind(template.ref_kind.as_deref())
        .bind(note)
        .bind(at)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Refuse `amount` past a spend cap, team then workspace. Caps count every lane.
async fn check_caps(
    scope: &mut TeamScope<'_>,
    period_start: DateTime<Utc>,
    workspace: Option<WorkspaceId>,
    amount: i64,
) -> Result<()> {
    if amount <= 0 {
        return Ok(());
    }
    let row = sqlx::query(SELECT_CAP_FOR)
        .bind(workspace.map(WorkspaceId::as_uuid))
        .fetch_one(scope.conn())
        .await?;
    let caps: [(Ceiling, Option<i64>, Option<WorkspaceId>); 2] = [
        (Ceiling::TeamCap, row.col("team_cap")?, None),
        (Ceiling::WorkspaceCap, row.col("workspace_cap")?, workspace),
    ];
    for (ceiling, cap, filter) in caps {
        let Some(cap) = cap else { continue };
        if ceiling == Ceiling::WorkspaceCap && filter.is_none() {
            continue;
        }
        let spent: i64 = sqlx::query(SPENT_IN_PERIOD)
            .bind(period_start)
            .bind(filter.map(WorkspaceId::as_uuid))
            .fetch_one(scope.conn())
            .await?
            .col("spent")?;
        if !within_cap(Some(cap), spent, amount) {
            return Err(OverLimit {
                ceiling,
                needed: amount,
                left: cap.saturating_sub(spent).max(0),
            }
            .into());
        }
    }
    Ok(())
}

/// Reserve a job's estimate, or refuse it whole.
///
/// Under the row lock: a counted job must fit the period's budget (rollover included), and any job
/// must fit the spend caps. Fails with [`DbError::Core`] carrying [`OverLimit`]; nothing is written.
pub async fn reserve(
    scope: &mut TeamScope<'_>,
    terms: &Terms,
    new: &NewUsage,
    at: DateTime<Utc>,
) -> Result<Moved> {
    write(scope, terms, new, EntryType::Reserve, at).await
}

/// Record a call that already ran (a language model): never refused, the provider is paid.
pub async fn record(
    scope: &mut TeamScope<'_>,
    terms: &Terms,
    new: &NewUsage,
    at: DateTime<Utc>,
) -> Result<Moved> {
    write(scope, terms, new, EntryType::Record, at).await
}

async fn write(
    scope: &mut TeamScope<'_>,
    terms: &Terms,
    new: &NewUsage,
    entry_type: EntryType,
    at: DateTime<Utc>,
) -> Result<Moved> {
    let amount = terms.charge(new.lane, new.micros);
    let (opened, notified) = lock_and_open(scope, terms).await?;
    let budget = budget_of(terms, &opened);
    let before = Meter {
        used: opened.used,
        budget,
    };
    if entry_type == EntryType::Reserve {
        if new.lane.counts() && !before.fits(amount) {
            return Err(OverLimit {
                ceiling: Ceiling::Budget,
                needed: amount,
                left: before.left().unwrap_or(0),
            }
            .into());
        }
        check_caps(scope, opened.period_start, new.workspace_id, amount).await?;
    }
    let used = add(scope, new.lane, amount, opened.used).await?;
    let entry = insert(
        scope,
        new.id,
        opened.period_start,
        entry_type,
        amount,
        new,
        new.note.as_deref(),
        at,
    )
    .await?;
    let meter = Meter { used, budget };
    // A reservation's caller claims the threshold itself (`claim_threshold`), once its whole
    // request has reserved; a record is the last write of its job, so it claims here.
    let crossed = if entry_type == EntryType::Record {
        claim(scope, opened.period_start, meter, opened.used, notified).await?
    } else {
        None
    };
    Ok(Moved {
        entry,
        meter,
        crossed,
    })
}

/// Bring a job's usage to `total` micro-USD, once: the receipt on success, zero on failure.
///
/// The difference is one `settle` row in the period the job was reserved in. It moves the meter
/// only while that period is the one counting, so a job that ends after the reset gives nothing to
/// the new period. A raise is never refused: the provider is paid. Idempotent through
/// `usage_ledger_one_settle_per_ref`.
pub async fn settle(
    scope: &mut TeamScope<'_>,
    terms: &Terms,
    id: Uuid,
    ref_id: Uuid,
    ref_kind: &str,
    total: i64,
    note: Option<&str>,
    at: DateTime<Utc>,
) -> Result<Settled> {
    let (opened, notified) = lock_and_open(scope, terms).await?;
    if let Some(row) = sqlx::query(SELECT_SETTLED)
        .bind(ref_id)
        .fetch_optional(scope.conn())
        .await?
    {
        return Ok(Settled::AlreadySettled(map(&row)?));
    }
    let rows = sqlx::query(SELECT_FOR_REF)
        .bind(ref_id)
        .bind(ref_kind)
        .fetch_all(scope.conn())
        .await?
        .iter()
        .map(map)
        .collect::<Result<Vec<_>>>()?;
    let Some(first) = rows.first() else {
        return Ok(Settled::NothingReserved);
    };
    let so_far: i64 = rows.iter().map(|row| row.micros).sum();
    let delta = terms.charge(first.lane, total).saturating_sub(so_far);
    let template = NewUsage {
        id,
        kind: first.kind.unwrap_or(UsageKind::Lab),
        lane: first.lane,
        micros: delta,
        model: first.model.clone(),
        workspace_id: first.workspace_id,
        ref_id: Some(ref_id),
        ref_kind: Some(ref_kind.to_owned()),
        note: None,
    };
    let counting = first.period_start == opened.period_start;
    let used = if counting {
        add(scope, first.lane, delta, opened.used).await?
    } else {
        opened.used
    };
    let entry = match insert(
        scope,
        id,
        first.period_start,
        EntryType::Settle,
        delta,
        &template,
        note,
        at,
    )
    .await
    {
        Ok(entry) => entry,
        Err(DbError::Conflict { constraint }) if constraint == SETTLE_INDEX => {
            // Unreachable under the row lock; the read above answers a repeat.
            return Err(DbError::Conflict { constraint });
        }
        Err(other) => return Err(other),
    };
    let meter = Meter {
        used,
        budget: budget_of(terms, &opened),
    };
    let crossed = if counting {
        claim(scope, opened.period_start, meter, opened.used, notified).await?
    } else {
        None
    };
    Ok(Settled::Written(Moved {
        entry,
        meter,
        crossed,
    }))
}

/// The unique index that makes a settlement happen once per job.
pub const SETTLE_INDEX: &str = "usage_ledger_one_settle_per_ref";

/// Read the meter for `terms` without writing: a new period reads as reset.
pub async fn reading(scope: &mut TeamScope<'_>, terms: &Terms) -> Result<Reading> {
    let row = sqlx::query(SELECT_METER)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let locked = read_stored(&row)?;
    let opened = open_period(locked.stored, terms.period.start, terms.rollover);
    let period = if opened.period_start == terms.period.start {
        terms.period
    } else {
        BillingPeriod::containing(opened.period_start, opened.period_start)
    };
    Ok(Reading {
        period,
        meter: Meter {
            used: opened.used,
            budget: budget_of(terms, &opened),
        },
        bonus: opened.bonus,
    })
}

/// Claim the highest `usage.threshold` the period has reached and not sent, if any.
///
/// For writes whose [`Moved::crossed`] the caller could not see (a reservation inside another
/// store call). Once per threshold per period: the claim is a conditional update.
pub async fn claim_threshold(
    scope: &mut TeamScope<'_>,
    terms: &Terms,
) -> Result<Option<(u8, Meter)>> {
    let read = reading(scope, terms).await?;
    let row = sqlx::query(SELECT_METER)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let locked = read_stored(&row)?;
    if locked.stored.period_start != Some(read.period.start) {
        return Ok(None);
    }
    let Some(threshold) = read
        .meter
        .crossed(0)
        .filter(|&found| found > locked.notified)
    else {
        return Ok(None);
    };
    let claimed = sqlx::query(CLAIM_THRESHOLD)
        .bind(read.period.start)
        .bind(i16::from(threshold))
        .fetch_optional(scope.conn())
        .await?;
    Ok(claimed.map(|_| (threshold, read.meter)))
}

/// The rows charged against one job, oldest first.
pub async fn for_ref(
    scope: &mut TeamScope<'_>,
    ref_id: Uuid,
    ref_kind: &str,
) -> Result<Vec<UsageEntry>> {
    let rows = sqlx::query(SELECT_FOR_REF)
        .bind(ref_id)
        .bind(ref_kind)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// A page of the ledger, newest first, optionally one period.
pub async fn history(
    scope: &mut TeamScope<'_>,
    period_start: Option<DateTime<Utc>>,
    page: Page,
) -> Result<Paginated<UsageEntry>> {
    let total: i64 = sqlx::query(COUNT_HISTORY)
        .bind(period_start)
        .fetch_one(scope.conn())
        .await?
        .col("total")?;
    let query = sqlx::query(SELECT_HISTORY).bind(period_start);
    let rows = page.bind(query).fetch_all(scope.conn()).await?;
    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One line of a period's usage, by workspace or by model.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: Option<String>,
    pub name: String,
    /// Every lane, in micro-USD.
    pub micros: i64,
}

/// What a period used, by workspace and by model, every lane included. Largest first.
pub async fn breakdown(
    scope: &mut TeamScope<'_>,
    period_start: DateTime<Utc>,
) -> Result<(Vec<Group>, Vec<Group>)> {
    let mut out = Vec::with_capacity(2);
    for statement in [BY_WORKSPACE, BY_MODEL] {
        let rows = sqlx::query(statement)
            .bind(period_start)
            .fetch_all(scope.conn())
            .await?;
        out.push(
            rows.iter()
                .map(|row| {
                    Ok(Group {
                        id: row.col("id")?,
                        name: row.col("name")?,
                        micros: row.col("micros")?,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        );
    }
    let by_model = out.pop().unwrap_or_default();
    let by_workspace = out.pop().unwrap_or_default();
    Ok((by_workspace, by_model))
}

/// Re-derive the meter's cache from the ledger. Returns the counted usage.
pub async fn recompute(scope: &mut TeamScope<'_>) -> Result<i64> {
    let row = sqlx::query(RECOMPUTE).fetch_optional(scope.conn()).await?;
    match row {
        Some(row) => row.col("usage_micros"),
        None => Ok(0),
    }
}

/// One spend cap and what its period spent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cap {
    /// `None` for the team-wide cap.
    pub workspace_id: Option<WorkspaceId>,
    pub name: String,
    pub cap_micros: Option<i64>,
    pub spent_micros: i64,
}

/// The team cap and one per live workspace, with what the period spent against each.
pub async fn caps(scope: &mut TeamScope<'_>, period_start: DateTime<Utc>) -> Result<Vec<Cap>> {
    let rows = sqlx::query(SELECT_CAPS).fetch_all(scope.conn()).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let workspace_id: Option<WorkspaceId> = row.opt_id("workspace_id")?;
        let spent: i64 = sqlx::query(SPENT_IN_PERIOD)
            .bind(period_start)
            .bind(workspace_id.map(WorkspaceId::as_uuid))
            .fetch_one(scope.conn())
            .await?
            .col("spent")?;
        out.push(Cap {
            workspace_id,
            name: row.col("name")?,
            cap_micros: row.col("cap")?,
            spent_micros: spent,
        });
    }
    Ok(out)
}

/// Set or clear a cap: the team's with `workspace` `None`. Takes the team row lock, so a cap
/// lands between two reservations, never inside one.
///
/// # Errors
///
/// [`DbError::NotFound`] when the workspace is not this team's.
pub async fn set_cap(
    scope: &mut TeamScope<'_>,
    workspace: Option<WorkspaceId>,
    cap_micros: Option<i64>,
) -> Result<()> {
    if cap_micros.is_some_and(|cap| cap < 0) {
        return Err(DbError::InvalidRow {
            detail: "a spend cap cannot be negative".to_owned(),
        });
    }
    sqlx::query(LOCK_METER)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let row = match workspace {
        None => {
            sqlx::query(SET_TEAM_CAP)
                .bind(cap_micros)
                .fetch_optional(scope.conn())
                .await?
        }
        Some(workspace) => {
            sqlx::query(SET_WORKSPACE_CAP)
                .bind(workspace.as_uuid())
                .bind(cap_micros)
                .fetch_optional(scope.conn())
                .await?
        }
    };
    row.map(|_| ()).ok_or(DbError::NotFound)
}

/// The meter's rules over rows held in memory, for the in-memory stores: one team's stored meter,
/// its ledger and its caps. The same decisions as the statements above, so a test over a fake
/// store sees what Postgres would do.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub period_start: Option<DateTime<Utc>>,
    pub used: i64,
    pub bonus: i64,
    pub notified: u8,
    pub rows: Vec<UsageEntry>,
    pub team_cap: Option<i64>,
    pub workspace_caps: std::collections::BTreeMap<WorkspaceId, i64>,
}

impl Book {
    fn open(&mut self, terms: &Terms) -> Opened {
        let opened = open_period(
            Stored {
                period_start: self.period_start,
                used: self.used,
                bonus: self.bonus,
            },
            terms.period.start,
            terms.rollover,
        );
        if opened.reset {
            self.period_start = Some(opened.period_start);
            self.used = 0;
            self.bonus = opened.bonus;
            self.notified = 0;
        }
        opened
    }

    fn spent(&self, period_start: DateTime<Utc>, workspace: Option<WorkspaceId>) -> i64 {
        self.rows
            .iter()
            .filter(|row| row.period_start == period_start)
            .filter(|row| workspace.is_none() || row.workspace_id == workspace)
            .map(|row| row.micros)
            .sum()
    }

    fn claim(&mut self, meter: Meter, before: i64) -> Option<u8> {
        let threshold = meter
            .crossed(before)
            .filter(|&found| found > self.notified)?;
        self.notified = threshold;
        Some(threshold)
    }

    fn entry(
        team: looptake_core::TeamId,
        period_start: DateTime<Utc>,
        entry_type: EntryType,
        micros: i64,
        new: &NewUsage,
        at: DateTime<Utc>,
    ) -> UsageEntry {
        UsageEntry {
            id: new.id,
            team_id: team,
            workspace_id: new.workspace_id,
            period_start,
            entry_type,
            micros,
            kind: Some(new.kind),
            lane: new.lane,
            model: new.model.clone(),
            ref_id: new.ref_id,
            ref_kind: new.ref_kind.clone(),
            note: new.note.clone(),
            created_at: at,
        }
    }

    /// [`reserve`] (`reserve` true) or [`record`].
    ///
    /// # Errors
    ///
    /// [`OverLimit`] as [`reserve`] refuses.
    pub fn write(
        &mut self,
        team: looptake_core::TeamId,
        terms: &Terms,
        new: &NewUsage,
        reserve: bool,
        at: DateTime<Utc>,
    ) -> Result<Moved> {
        let amount = terms.charge(new.lane, new.micros);
        let opened = self.open(terms);
        let budget = budget_of(terms, &opened);
        let before = Meter {
            used: self.used,
            budget,
        };
        if reserve {
            if new.lane.counts() && !before.fits(amount) {
                return Err(OverLimit {
                    ceiling: Ceiling::Budget,
                    needed: amount,
                    left: before.left().unwrap_or(0),
                }
                .into());
            }
            let caps = [
                (Ceiling::TeamCap, self.team_cap, None),
                (
                    Ceiling::WorkspaceCap,
                    new.workspace_id
                        .and_then(|id| self.workspace_caps.get(&id).copied()),
                    new.workspace_id,
                ),
            ];
            for (ceiling, cap, workspace) in caps {
                let spent = self.spent(opened.period_start, workspace);
                if cap.is_some() && !within_cap(cap, spent, amount) {
                    return Err(OverLimit {
                        ceiling,
                        needed: amount,
                        left: cap.unwrap_or(0).saturating_sub(spent).max(0),
                    }
                    .into());
                }
            }
        }
        if new.lane.counts() {
            self.used = self.used.saturating_add(amount).max(0);
        }
        let entry_type = if reserve {
            EntryType::Reserve
        } else {
            EntryType::Record
        };
        let entry = Self::entry(team, opened.period_start, entry_type, amount, new, at);
        self.rows.push(entry.clone());
        let meter = Meter {
            used: self.used,
            budget,
        };
        let crossed = if reserve {
            None
        } else {
            self.claim(meter, before.used)
        };
        Ok(Moved {
            entry,
            meter,
            crossed,
        })
    }

    /// [`settle`].
    pub fn settle(
        &mut self,
        team: looptake_core::TeamId,
        terms: &Terms,
        id: Uuid,
        ref_id: Uuid,
        ref_kind: &str,
        total: i64,
        note: Option<&str>,
        at: DateTime<Utc>,
    ) -> Settled {
        let opened = self.open(terms);
        if let Some(done) = self
            .rows
            .iter()
            .find(|row| row.ref_id == Some(ref_id) && row.entry_type == EntryType::Settle)
        {
            return Settled::AlreadySettled(done.clone());
        }
        let rows: Vec<&UsageEntry> = self
            .rows
            .iter()
            .filter(|row| row.ref_id == Some(ref_id) && row.ref_kind.as_deref() == Some(ref_kind))
            .collect();
        let Some(first) = rows.first().copied().cloned() else {
            return Settled::NothingReserved;
        };
        let so_far: i64 = rows.iter().map(|row| row.micros).sum();
        let delta = terms.charge(first.lane, total).saturating_sub(so_far);
        let counting = first.period_start == opened.period_start;
        let before = self.used;
        if counting && first.lane.counts() {
            self.used = self.used.saturating_add(delta).max(0);
        }
        let entry = UsageEntry {
            id,
            entry_type: EntryType::Settle,
            micros: delta,
            note: note.map(str::to_owned),
            created_at: at,
            team_id: team,
            ..first
        };
        self.rows.push(entry.clone());
        let meter = Meter {
            used: self.used,
            budget: budget_of(terms, &opened),
        };
        let crossed = if counting {
            self.claim(meter, before)
        } else {
            None
        };
        Settled::Written(Moved {
            entry,
            meter,
            crossed,
        })
    }

    /// [`reading`].
    #[must_use]
    pub fn reading(&self, terms: &Terms) -> Reading {
        let opened = open_period(
            Stored {
                period_start: self.period_start,
                used: self.used,
                bonus: self.bonus,
            },
            terms.period.start,
            terms.rollover,
        );
        let period = if opened.period_start == terms.period.start {
            terms.period
        } else {
            BillingPeriod::containing(opened.period_start, opened.period_start)
        };
        Reading {
            period,
            meter: Meter {
                used: opened.used,
                budget: budget_of(terms, &opened),
            },
            bonus: opened.bonus,
        }
    }

    /// [`claim_threshold`].
    pub fn claim_threshold(&mut self, terms: &Terms) -> Option<(u8, Meter)> {
        let read = self.reading(terms);
        if self.period_start != Some(read.period.start) {
            return None;
        }
        let threshold = read
            .meter
            .crossed(0)
            .filter(|&found| found > self.notified)?;
        self.notified = threshold;
        Some((threshold, read.meter))
    }

    /// [`caps`].
    #[must_use]
    pub fn caps(
        &self,
        period_start: DateTime<Utc>,
        workspaces: &[(WorkspaceId, String)],
    ) -> Vec<Cap> {
        std::iter::once(Cap {
            workspace_id: None,
            name: "Team".to_owned(),
            cap_micros: self.team_cap,
            spent_micros: self.spent(period_start, None),
        })
        .chain(workspaces.iter().map(|(id, name)| Cap {
            workspace_id: Some(*id),
            name: name.clone(),
            cap_micros: self.workspace_caps.get(id).copied(),
            spent_micros: self.spent(period_start, Some(*id)),
        }))
        .collect()
    }

    /// [`set_cap`], for a workspace the caller checked is the team's.
    pub fn set_cap(&mut self, workspace: Option<WorkspaceId>, cap_micros: Option<i64>) {
        match (workspace, cap_micros) {
            (None, cap) => self.team_cap = cap,
            (Some(id), Some(cap)) => {
                self.workspace_caps.insert(id, cap);
            }
            (Some(id), None) => {
                self.workspace_caps.remove(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_list_and_the_statements_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            for statement in [INSERT_ENTRY, SELECT_FOR_REF, SELECT_SETTLED, SELECT_HISTORY] {
                assert!(
                    statement.contains(column),
                    "`{column}` missing: {statement}"
                );
            }
        }
    }

    #[test]
    fn every_write_locks_the_team_row_first() {
        // The budget check and the add are safe under concurrency only behind this lock.
        assert!(LOCK_METER.contains("for update"), "{LOCK_METER}");
        for function in [
            "async fn write(",
            "pub async fn settle(",
            "pub async fn set_cap(",
        ] {
            let body = include_str!("usage.rs")
                .split(function)
                .nth(1)
                .and_then(|rest| rest.split("\n}\n").next())
                .unwrap_or_else(|| panic!("{function} exists"));
            assert!(
                body.contains("lock_and_open(") || body.contains("LOCK_METER"),
                "{function} writes without the row lock"
            );
        }
    }

    #[test]
    fn the_meter_never_goes_negative_and_caps_count_every_lane() {
        assert!(ADD_TO_METER.contains("greatest(usage_micros + $1, 0)"));
        assert!(
            !SPENT_IN_PERIOD.contains("lane"),
            "a cap protects the keys whatever the lane"
        );
        assert!(RECOMPUTE.contains("lane = 'metered'"));
    }

    #[test]
    fn the_entry_types_are_the_ones_the_migration_allows() {
        let migration = include_str!("../migrations/0130_plans_and_usage.sql");
        let listed = EntryType::ALL
            .iter()
            .map(|kind| format!("'{}'", kind.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(
            migration.contains(&format!("entry_type in ({listed})")),
            "{listed}"
        );
        for kind in UsageKind::ALL {
            assert!(
                migration.contains(&format!("'{}'", kind.as_str())),
                "{kind} is not allowed by usage_ledger_kind_valid"
            );
        }
        for lane in Lane::ALL {
            assert!(migration.contains(&format!("'{}'", lane.as_str())));
        }
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        rfc3339.parse().expect("an instant")
    }

    fn terms(budget: Option<i64>, start: &str) -> Terms {
        Terms {
            period: BillingPeriod::containing(at(start), at(start)),
            budget,
            rollover: None,
        }
    }

    /// `credits` in metered micro-USD.
    const fn c(credits: i64) -> i64 {
        credits * looptake_core::MICROS_PER_CREDIT
    }

    /// A provider price that takes exactly `credits` under a plan.
    const fn p(credits: i64) -> i64 {
        c(credits) * 1_000 / (1_000 + looptake_core::PROVIDER_FEE_PERMILLE)
    }

    #[test]
    fn a_price_is_counted_in_credits_under_a_plan_and_as_is_with_billing_off() {
        let plan = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        assert_eq!(plan.charge(Lane::Metered, p(600)), c(600));
        assert_eq!(
            plan.charge(Lane::Metered, 1),
            c(1),
            "a part credit is a credit"
        );
        assert_eq!(plan.charge(Lane::OwnKeys, 1_000), 1_000, "not counted");
        let off = terms(None, "2026-12-01T00:00:00Z");
        assert_eq!(off.charge(Lane::Metered, 1_000), 1_000);
        assert_eq!(off.charge(Lane::Metered, -5), 0);
    }

    fn job(id: u128, micros: i64, lane: Lane) -> NewUsage {
        NewUsage::new(
            Uuid::from_u128(id),
            UsageKind::Lab,
            lane,
            micros,
            Some(Uuid::from_u128(id + 1_000)),
            "lab_item",
        )
    }

    fn team() -> looptake_core::TeamId {
        looptake_core::TeamId::from_uuid(Uuid::from_u128(1))
    }

    #[test]
    fn a_reservation_fits_the_budget_or_is_refused_whole() {
        let mut book = Book::default();
        let plan = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        let now = at("2026-12-02T00:00:00Z");
        book.write(team(), &plan, &job(1, p(600), Lane::Metered), true, now)
            .expect("fits");
        let refused = book
            .write(team(), &plan, &job(2, p(401), Lane::Metered), true, now)
            .expect_err("over");
        assert!(matches!(
            refused,
            DbError::Core(looptake_core::CoreError::Usage(OverLimit {
                ceiling: Ceiling::Budget,
                needed: 4_010_000,
                left: 4_000_000
            }))
        ));
        assert_eq!(book.used, c(600), "nothing of the refused job was reserved");
        book.write(team(), &plan, &job(3, p(5_000), Lane::Relaxed), true, now)
            .expect("relaxed is not counted");
        assert_eq!(book.used, c(600));
        book.write(team(), &plan, &job(4, p(400), Lane::Metered), true, now)
            .expect("exactly the rest fits");
        assert_eq!(book.reading(&plan).meter.left(), Some(0));
    }

    #[test]
    fn a_settle_brings_the_job_to_its_receipt_once() {
        let mut book = Book::default();
        let plan = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        let now = at("2026-12-02T00:00:00Z");
        let reserved = job(1, p(600), Lane::Metered);
        book.write(team(), &plan, &reserved, true, now)
            .expect("fits");
        let reference = reserved.ref_id.expect("a reference");
        let settled = book.settle(
            team(),
            &plan,
            Uuid::from_u128(9),
            reference,
            "lab_item",
            p(250),
            None,
            now,
        );
        assert_eq!(settled.released(), c(350));
        assert_eq!(book.used, c(250));
        assert!(matches!(
            book.settle(
                team(),
                &plan,
                Uuid::from_u128(10),
                reference,
                "lab_item",
                0,
                None,
                now
            ),
            Settled::AlreadySettled(_)
        ));
        assert_eq!(book.used, c(250), "a repeat settles nothing");
        assert_eq!(
            book.settle(
                team(),
                &plan,
                Uuid::from_u128(11),
                Uuid::from_u128(77),
                "lab_item",
                p(5),
                None,
                now
            ),
            Settled::NothingReserved
        );
    }

    #[test]
    fn a_receipt_above_the_reservation_is_recorded_and_never_refused() {
        let mut book = Book::default();
        let plan = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        let now = at("2026-12-02T00:00:00Z");
        let reserved = job(1, p(900), Lane::Metered);
        book.write(team(), &plan, &reserved, true, now)
            .expect("fits");
        let settled = book.settle(
            team(),
            &plan,
            Uuid::from_u128(9),
            reserved.ref_id.expect("ref"),
            "lab_item",
            p(1_100),
            None,
            now,
        );
        let Settled::Written(moved) = settled else {
            panic!("written")
        };
        assert_eq!(moved.entry.micros, c(200));
        assert_eq!(
            moved.crossed,
            Some(100),
            "the meter crossed 100% on the way up"
        );
        assert_eq!(book.used, c(1_100));
    }

    #[test]
    fn a_new_period_resets_and_an_old_jobs_settle_does_not_touch_it() {
        let mut book = Book::default();
        let december = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        let january = terms(Some(c(1_000)), "2027-01-01T00:00:00Z");
        let reserved = job(1, p(800), Lane::Metered);
        book.write(
            team(),
            &december,
            &reserved,
            true,
            at("2026-12-31T23:59:00Z"),
        )
        .expect("fits");
        assert_eq!(book.reading(&january).meter.used, 0, "reads as reset");
        book.settle(
            team(),
            &january,
            Uuid::from_u128(9),
            reserved.ref_id.expect("ref"),
            "lab_item",
            0,
            None,
            at("2027-01-01T00:01:00Z"),
        );
        assert_eq!(book.used, 0, "the release stays in December");
        assert_eq!(book.period_start, Some(january.period.start));
    }

    #[test]
    fn thresholds_are_claimed_once_per_period() {
        let mut book = Book::default();
        let plan = terms(Some(c(1_000)), "2026-12-01T00:00:00Z");
        let now = at("2026-12-02T00:00:00Z");
        let first = book
            .write(team(), &plan, &job(1, p(800), Lane::Metered), true, now)
            .expect("fits");
        assert_eq!(
            first.crossed, None,
            "a reservation leaves the claim to its caller"
        );
        assert_eq!(
            book.claim_threshold(&plan).map(|(threshold, _)| threshold),
            Some(80)
        );
        assert_eq!(book.claim_threshold(&plan), None, "80 was sent");
        let recorded = book
            .write(team(), &plan, &job(2, p(250), Lane::Metered), false, now)
            .expect("a record");
        assert_eq!(
            recorded.crossed,
            Some(100),
            "a record claims its own crossing"
        );
    }

    #[test]
    fn billing_off_refuses_nothing_but_a_spend_cap() {
        let mut book = Book::default();
        let off = terms(None, "2026-12-01T00:00:00Z");
        let now = at("2026-12-02T00:00:00Z");
        book.write(
            team(),
            &off,
            &job(1, 9_000_000_000, Lane::Metered),
            true,
            now,
        )
        .expect("no budget");
        book.set_cap(None, Some(9_000_000_100));
        book.write(team(), &off, &job(2, 100, Lane::Metered), true, now)
            .expect("up to the cap");
        let refused = book
            .write(team(), &off, &job(3, 1, Lane::Metered), true, now)
            .expect_err("past the cap");
        assert!(matches!(
            refused,
            DbError::Core(looptake_core::CoreError::Usage(OverLimit {
                ceiling: Ceiling::TeamCap,
                ..
            }))
        ));
        book.write(team(), &off, &job(4, 50, Lane::Metered), false, now)
            .expect("a record is never refused");
    }
}
