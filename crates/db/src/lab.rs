//! The Lab: runs, their items and looks. See `0095_lab.sql`,
//! `0097_lab_audio.sql`, `0100_lab_tools.sql` and `0110_lab_history.sql`.

use chrono::{DateTime, Utc};
use looptake_core::usage::{RelaxedQueue, RelaxedTurn, relaxed_turn};
use looptake_core::{Allowance, LabKind, Lane, WorkspaceId};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The ledger `ref_kind` an item's spend and refund carry. One refund slot per item.
pub const ITEM_REF_KIND: &str = "lab_item";

/// `lab_runs.purpose`: an ordinary run.
pub const PURPOSE_RUN: &str = "run";
/// A draft re-run at its final tier, or sent to the upscale model.
pub const PURPOSE_FINISH: &str = "finish";
/// An element's sheet.
pub const PURPOSE_SHEET: &str = "sheet";

/// Where an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
}

impl ItemStatus {
    pub const ALL: [Self; 4] = [Self::Queued, Self::Running, Self::Succeeded, Self::Failed];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }

    /// Whether the item still counts against the parallel-job limit.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

impl std::fmt::Display for ItemStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ItemStatus {
    type Err = DbError;

    fn from_str(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == s)
            .ok_or_else(|| DbError::Decode {
                column: "status",
                detail: format!("`{s}` is not a lab item status"),
            })
    }
}

/// What a claim on a parallel-job slot found.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemClaim {
    /// The item holds a slot and may be submitted: just claimed, or a reclaimed job resuming.
    Started(LabItem),
    /// The team is at its limit, an older item of the team is still waiting, or the relaxed
    /// queue says wait.
    Waiting,
    /// The item already succeeded or failed.
    Finished(LabItem),
}

/// The limits a slot claim is checked against, from the team's allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slots {
    /// Counted and own-keys jobs at once. `None` with billing off.
    pub parallel: Option<u32>,
    /// Seats: the relaxed queue's slots and daily ceiling grow with them.
    pub seats: u32,
}

impl Slots {
    /// The slots an allowance gives.
    #[must_use]
    pub fn of(allowance: &Allowance) -> Self {
        Self {
            parallel: allowance.parallel_jobs(),
            seats: allowance.seats().unwrap_or(1),
        }
    }
}

/// The media a relaxed item counts against: images, or video for everything else.
fn media_of(model: &str) -> looptake_core::plan::Media {
    let image = looptake_core::Catalog::get()
        .model(model)
        .is_some_and(|found| found.kind.is_image());
    if image {
        looptake_core::plan::Media::Image
    } else {
        looptake_core::plan::Media::Video
    }
}

/// The slot rule every store applies, over the team's items (the target included).
///
/// A counted item starts when the team has a free parallel slot and no older counted item is
/// still waiting. A relaxed item follows [`relaxed_turn`]: its own slots, after the team's counted
/// items, spaced out past the daily ceiling. `now` decides the UTC day.
#[must_use]
pub fn decide<'a>(
    target: &LabItem,
    team_items: impl Iterator<Item = &'a LabItem>,
    slots: Slots,
    now: DateTime<Utc>,
) -> ItemClaim {
    match target.status {
        ItemStatus::Succeeded | ItemStatus::Failed => return ItemClaim::Finished(target.clone()),
        ItemStatus::Running => return ItemClaim::Started(target.clone()),
        ItemStatus::Queued => {}
    }
    let relaxed = target.lane == Lane::Relaxed;
    let media = media_of(&target.model);
    let day_start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map_or(now, |midnight| midnight.and_utc());
    let mut running = 0_u32;
    let mut older_waiting = false;
    let mut counted_waiting = false;
    let mut started_today = 0_u32;
    let mut last_start: Option<DateTime<Utc>> = None;
    for other in team_items.filter(|other| other.id != target.id) {
        let other_relaxed = other.lane == Lane::Relaxed;
        if other.status == ItemStatus::Running && other_relaxed == relaxed {
            running += 1;
        }
        if other.status == ItemStatus::Queued && !other_relaxed {
            counted_waiting = true;
            if (other.created_at, other.id) < (target.created_at, target.id) {
                older_waiting = true;
            }
        }
        if other.status == ItemStatus::Queued
            && other_relaxed
            && relaxed
            && (other.created_at, other.id) < (target.created_at, target.id)
        {
            older_waiting = true;
        }
        if other_relaxed && let Some(started) = other.started_at {
            last_start = last_start.max(Some(started));
            if started >= day_start && media_of(&other.model) == media {
                started_today += 1;
            }
        }
    }
    let start = if relaxed {
        !older_waiting
            && relaxed_turn(
                media,
                slots.seats,
                RelaxedQueue {
                    running,
                    metered_waiting: counted_waiting,
                    started_today,
                    last_start,
                },
                now,
            ) == RelaxedTurn::Start
    } else {
        !older_waiting && slots.parallel.is_none_or(|limit| running < limit)
    };
    if start {
        ItemClaim::Started(target.clone())
    } else {
        ItemClaim::Waiting
    }
}

/// One run: a prompt, a kind and what was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct LabRun {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub kind: LabKind,
    pub prompt: String,
    pub draft: bool,
    pub purpose: String,
    pub source_item_id: Option<Uuid>,
    pub params: Value,
    pub created_at: DateTime<Utc>,
}

/// One model's job inside a run.
#[derive(Debug, Clone, PartialEq)]
pub struct LabItem {
    pub id: Uuid,
    pub run_id: Uuid,
    pub model: String,
    pub tier: String,
    pub status: ItemStatus,
    pub seed: Option<i64>,
    /// The catalog quote, in micro-USD.
    pub quote_micros: i64,
    /// What the item reserved, in micro-USD: the quote, or half as much again.
    pub reserved_micros: i64,
    /// The provider cost the item settled at, in micro-USD. `None` until it finishes.
    pub cost_micros: Option<i64>,
    pub lane: Lane,
    pub provider_usd: Option<f64>,
    pub provider_job_id: Option<String>,
    pub outputs: Value,
    pub error: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub refunded_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// What this item asks beyond its run: `{voice}`, `{clone}` or `{language}`. `{}` otherwise. A
    /// re-sync adds the frame it animated, `{frameSeconds, frameUrl}`, before its model job.
    pub params: Value,
    /// What a caption item heard: `{language?, lines}`. `None` for every other item.
    pub transcript: Option<Value>,
    /// The caller's own mark on a succeeded take.
    pub liked: bool,
    /// When a file of this take was last downloaded.
    pub downloaded_at: Option<DateTime<Utc>>,
}

impl LabItem {
    /// A fresh `queued` item, as the API writes it.
    #[must_use]
    pub fn queued(new: &NewLabItem, now: DateTime<Utc>) -> Self {
        Self {
            id: new.id,
            run_id: new.run_id,
            model: new.model.clone(),
            tier: new.tier.clone(),
            status: ItemStatus::Queued,
            seed: new.seed,
            quote_micros: new.quote_micros,
            reserved_micros: new.reserved_micros,
            cost_micros: None,
            lane: new.lane,
            provider_usd: None,
            provider_job_id: None,
            outputs: Value::Array(Vec::new()),
            error: None,
            started_at: None,
            finished_at: None,
            refunded_at: None,
            created_at: now,
            params: new.params.clone(),
            transcript: None,
            liked: false,
            downloaded_at: None,
        }
    }
}

/// A run with its items, oldest item first.
#[derive(Debug, Clone, PartialEq)]
pub struct RunWithItems {
    pub run: LabRun,
    pub items: Vec<LabItem>,
}

/// The filters of `GET /lab/runs`. `None` leaves a column unfiltered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFilter {
    /// Any of these kinds. Empty for every kind.
    pub kinds: Vec<LabKind>,
    /// A catalog id one of the run's items ran on.
    pub model: Option<String>,
    /// Started at or after.
    pub from: Option<DateTime<Utc>>,
    /// Started before.
    pub to: Option<DateTime<Utc>>,
    /// `Some(true)` keeps only runs whose every item failed; `Some(false)` hides them.
    pub failed: Option<bool>,
    /// Whether the run has a liked item.
    pub liked: Option<bool>,
    /// Whether the run has a downloaded item.
    pub downloaded: Option<bool>,
    /// Words to find in the prompt, ignoring case. Taken literally: `%` and `_` match themselves.
    pub search: Option<String>,
}

impl RunFilter {
    /// Whether a run passes every filter. [`runs`] applies the same predicates in SQL; the
    /// in-memory stores call this.
    #[must_use]
    pub fn matches(&self, row: &RunWithItems) -> bool {
        let run = &row.run;
        let any = |test: &dyn Fn(&LabItem) -> bool| row.items.iter().any(test);
        (self.kinds.is_empty() || self.kinds.contains(&run.kind))
            && self
                .model
                .as_deref()
                .is_none_or(|model| any(&|item| item.model == model))
            && self.from.is_none_or(|from| run.created_at >= from)
            && self.to.is_none_or(|to| run.created_at < to)
            && self.failed.is_none_or(|failed| {
                failed
                    == row
                        .items
                        .iter()
                        .all(|item| item.status == ItemStatus::Failed)
            })
            && self
                .liked
                .is_none_or(|liked| liked == any(&|item| item.liked))
            && self
                .downloaded
                .is_none_or(|downloaded| downloaded == any(&|item| item.downloaded_at.is_some()))
            && self
                .search
                .as_deref()
                .is_none_or(|words| run.prompt.to_lowercase().contains(&words.to_lowercase()))
    }

    /// The `ilike` pattern for [`Self::search`].
    #[must_use]
    pub fn search_pattern(&self) -> Option<String> {
        self.search.as_deref().map(crate::page::contains_pattern)
    }
}

/// Where a page of runs starts: right after this run, in the listing's order (newest first, ties
/// by id). Unlike an offset, a run started while the caller pages does not shift it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunCursor {
    /// Microseconds since the epoch: what `timestamptz` keeps.
    pub micros: i64,
    pub id: Uuid,
}

impl RunCursor {
    /// The cursor right after `run`.
    #[must_use]
    pub fn after(run: &LabRun) -> Self {
        Self {
            micros: run.created_at.timestamp_micros(),
            id: run.id,
        }
    }

    /// Whether `run` comes after the cursor in the listing's order.
    #[must_use]
    pub fn precedes(self, run: &LabRun) -> bool {
        (run.created_at.timestamp_micros(), run.id) < (self.micros, self.id)
    }

    /// The instant, for the statement.
    #[must_use]
    pub fn at(self) -> Option<DateTime<Utc>> {
        DateTime::from_timestamp_micros(self.micros)
    }

    /// The wire form: `<micros>.<id>`. Opaque to callers.
    #[must_use]
    pub fn encode(self) -> String {
        format!("{}.{}", self.micros, self.id.simple())
    }

    /// Read [`Self::encode`]'s form. `None` for anything else.
    #[must_use]
    pub fn decode(raw: &str) -> Option<Self> {
        let (micros, id) = raw.trim().split_once('.')?;
        let micros: i64 = micros.parse().ok()?;
        DateTime::from_timestamp_micros(micros)?;
        Some(Self {
            micros,
            id: Uuid::try_parse(id).ok()?,
        })
    }
}

/// What `GET /lab/runs` asks: the filters, where to start, and how many.
///
/// With [`Self::after`], the page number is ignored: the cursor says where the page starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunQuery {
    pub filter: RunFilter,
    pub after: Option<RunCursor>,
    pub page: Page,
}

/// One page of runs, and the cursor of the next when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct RunPage {
    /// `total` counts every run that passes the filters, on every page.
    pub runs: Paginated<RunWithItems>,
    pub next: Option<RunCursor>,
}

impl RunPage {
    /// Cut a listing already filtered and in order, as the in-memory stores hold it.
    #[must_use]
    pub fn of(all: Vec<RunWithItems>, query: &RunQuery) -> Self {
        let total = i64::try_from(all.len()).unwrap_or(i64::MAX);
        let skip = if query.after.is_some() {
            0
        } else {
            usize::try_from(query.page.offset()).unwrap_or(usize::MAX)
        };
        let limit = query.page.limit() as usize;
        let mut rows: Vec<RunWithItems> = all
            .into_iter()
            .filter(|row| query.after.is_none_or(|cursor| cursor.precedes(&row.run)))
            .skip(skip)
            .take(limit + 1)
            .collect();
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| RunCursor::after(&row.run))
        } else {
            None
        };
        Self {
            runs: Paginated::new(rows, total, query.page),
            next,
        }
    }
}

/// What `PATCH /lab/items/{id}` changes. `None` leaves a mark as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemMarks {
    pub liked: Option<bool>,
    /// Stamp the download at this instant.
    pub downloaded_at: Option<DateTime<Utc>>,
}

impl ItemMarks {
    /// Apply to a row, as [`mark_item`] does.
    pub fn apply(self, item: &mut LabItem) {
        if let Some(liked) = self.liked {
            item.liked = liked;
        }
        if let Some(at) = self.downloaded_at {
            item.downloaded_at = Some(at);
        }
    }
}

/// What `POST /lab/runs` writes for the run.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLabRun {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub kind: LabKind,
    pub prompt: String,
    pub draft: bool,
    pub purpose: &'static str,
    pub source_item_id: Option<Uuid>,
    pub params: Value,
}

impl NewLabRun {
    /// The row, as it reads back.
    #[must_use]
    pub fn row(&self, now: DateTime<Utc>) -> LabRun {
        LabRun {
            id: self.id,
            workspace_id: self.workspace_id,
            kind: self.kind,
            prompt: self.prompt.trim().to_owned(),
            draft: self.draft,
            purpose: self.purpose.to_owned(),
            source_item_id: self.source_item_id,
            params: self.params.clone(),
            created_at: now,
        }
    }
}

/// What `POST /lab/runs` writes for one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLabItem {
    pub id: Uuid,
    pub run_id: Uuid,
    pub model: String,
    pub tier: String,
    pub seed: Option<i64>,
    pub quote_micros: i64,
    pub reserved_micros: i64,
    pub lane: Lane,
    /// See [`LabItem::params`]. Must be a JSON object.
    pub params: Value,
}

/// A finished item's settlement.
#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub outputs: Value,
    pub provider_usd: Option<f64>,
    /// The provider cost the item settles at, in micro-USD.
    pub cost_micros: i64,
    pub at: DateTime<Utc>,
    /// A caption item's transcript. See [`LabItem::transcript`].
    pub transcript: Option<Value>,
}

/// A saved look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub summary: String,
    pub prompt: String,
    pub palette: Vec<String>,
    pub created_at: DateTime<Utc>,
}

/// What `POST /looks` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLook {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub summary: String,
    pub prompt: String,
    pub palette: Vec<String>,
}

impl NewLook {
    /// The row, as it reads back.
    #[must_use]
    pub fn row(&self, now: DateTime<Utc>) -> Look {
        Look {
            id: self.id,
            workspace_id: self.workspace_id,
            name: self.name.trim().to_owned(),
            summary: self.summary.clone(),
            prompt: self.prompt.trim().to_owned(),
            palette: self.palette.clone(),
            created_at: now,
        }
    }
}

macro_rules! run_columns {
    () => {
        "id, workspace_id, kind, prompt, draft, purpose, source_item_id, params, created_at"
    };
}

macro_rules! item_columns {
    () => {
        "id, run_id, model, tier, status, seed, quote_micros, reserved_micros, cost_micros, lane, \
         provider_usd, provider_job_id, outputs, error, started_at, finished_at, refunded_at, \
         created_at, params, transcript, liked, downloaded_at"
    };
}

const INSERT_RUN: &str = concat!(
    "insert into lab_runs (id, team_id, workspace_id, kind, prompt, draft, purpose, \
     source_item_id, params) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning ",
    run_columns!()
);

const INSERT_ITEM: &str = concat!(
    "insert into lab_items (id, team_id, run_id, model, tier, seed, quote_micros, \
     reserved_micros, lane, params) values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) returning ",
    item_columns!()
);

const SELECT_RUN: &str = concat!("select ", run_columns!(), " from lab_runs where id = $1");

/// The filters of `GET /lab/runs`, shared by the listing and its count. See [`RunFilter`].
macro_rules! run_filters {
    () => {
        " where r.workspace_id = $1 \
           and ($2::text[] is null or r.kind = any($2)) \
           and ($3::text is null or exists (select 1 from lab_items i \
                where i.run_id = r.id and i.model = $3)) \
           and ($4::timestamptz is null or r.created_at >= $4) \
           and ($5::timestamptz is null or r.created_at < $5) \
           and ($6::boolean is null or $6 = (not exists (select 1 from lab_items i \
                where i.run_id = r.id and i.status <> 'failed'))) \
           and ($7::boolean is null or $7 = (exists (select 1 from lab_items i \
                where i.run_id = r.id and i.liked))) \
           and ($8::boolean is null or $8 = (exists (select 1 from lab_items i \
                where i.run_id = r.id and i.downloaded_at is not null))) \
           and ($9::text is null or r.prompt ilike $9)"
    };
}

/// One page, newest first. `$10` and `$11` are the cursor; a page starts after it. One row past
/// the page is read, to know whether a next page exists.
const SELECT_RUNS: &str = concat!(
    "select ",
    run_columns!(),
    " from lab_runs r",
    run_filters!(),
    " and ($10::timestamptz is null or (r.created_at, r.id) < ($10, $11::uuid)) \
     order by r.created_at desc, r.id desc limit $12 offset $13"
);

const COUNT_RUNS: &str = concat!("select count(*) as total from lab_runs r", run_filters!());

const SELECT_ITEMS: &str = concat!(
    "select ",
    item_columns!(),
    " from lab_items where run_id = any($1) order by created_at, id"
);

const SELECT_ITEM: &str = concat!("select ", item_columns!(), " from lab_items where id = $1");

/// Items in flight, queued or running: what the per-team queue cap counts. RLS scopes it.
const COUNT_ACTIVE: &str =
    "select count(*) as total from lab_items where status in ('queued', 'running')";

/// What a slot claim weighs: the team's items in flight, and its relaxed items started since
/// `$1` (the UTC day's start), for the daily ceiling and the spacing.
const SLOT_ITEMS: &str = concat!(
    "select ",
    item_columns!(),
    " from lab_items where status in ('queued', 'running') \
       or (lane = 'relaxed' and started_at >= $1)"
);

/// Serialises slot claims within one team for the rest of the transaction, so two workers cannot
/// both take the last slot. Keyed on the team, so other teams never wait on it.
const LOCK_TEAM_SLOTS: &str =
    "select pg_advisory_xact_lock(hashtextextended('looptake.lab_slots:' || $1::text, 0))";

/// Take a slot for a queued item.
const CLAIM_ITEM: &str = concat!(
    "update lab_items set status = 'running', started_at = coalesce(started_at, $2) \
     where id = $1 and status = 'queued' returning ",
    item_columns!()
);

const RECORD_SUBMISSION: &str = "update lab_items set provider_job_id = $2 \
     where id = $1 and provider_job_id is null and status = 'running'";

const NOTE_ITEM: &str = "update lab_items set params = params || $2 \
     where id = $1 and provider_job_id is null and status = 'running'";

const FINISH_ITEM: &str = concat!(
    "update lab_items set status = 'succeeded', outputs = $2, provider_usd = $3, \
     cost_micros = $4, finished_at = $5, error = null, transcript = $6 \
     where id = $1 and status in ('queued', 'running') returning ",
    item_columns!()
);

const FAIL_ITEM: &str = concat!(
    "update lab_items set status = 'failed', error = $2, finished_at = $3, cost_micros = 0 \
     where id = $1 and status in ('queued', 'running') returning ",
    item_columns!()
);

const MARK_REFUNDED: &str =
    "update lab_items set refunded_at = coalesce(refunded_at, $2) where id = $1";

/// Like a take or stamp its download. Only a succeeded take has files to like or download.
const MARK_ITEM: &str = concat!(
    "update lab_items set liked = coalesce($2, liked), downloaded_at = coalesce($3, downloaded_at) \
     where id = $1 and status = 'succeeded' returning ",
    item_columns!()
);

/// A take's library copies (`0107_asset_uploads.sql`) follow its liked mark.
const LIKE_ITEM_ASSETS: &str = "update assets set liked = $2 where lab_item_id = $1";

macro_rules! look_columns {
    () => {
        "id, workspace_id, name, summary, prompt, palette, created_at"
    };
}

const INSERT_LOOK: &str = concat!(
    "insert into looks (id, team_id, workspace_id, name, summary, prompt, palette) \
     values ($1, $2, $3, $4, $5, $6, $7) returning ",
    look_columns!()
);

const SELECT_LOOKS: &str = concat!(
    "select ",
    look_columns!(),
    " from looks where workspace_id = $1 order by created_at desc, id desc"
);

const SELECT_LOOK: &str = concat!("select ", look_columns!(), " from looks where id = $1");

const DELETE_LOOK: &str = "delete from looks where id = $1";

fn map_run(row: &sqlx::postgres::PgRow) -> Result<LabRun> {
    Ok(LabRun {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        kind: row.wire("kind")?,
        prompt: row.col("prompt")?,
        draft: row.col("draft")?,
        purpose: row.col("purpose")?,
        source_item_id: row.col("source_item_id")?,
        params: row.col("params")?,
        created_at: row.col("created_at")?,
    })
}

fn map_item(row: &sqlx::postgres::PgRow) -> Result<LabItem> {
    Ok(LabItem {
        id: row.col("id")?,
        run_id: row.col("run_id")?,
        model: row.col("model")?,
        tier: row.col("tier")?,
        status: row.wire("status")?,
        seed: row.col("seed")?,
        quote_micros: row.col("quote_micros")?,
        reserved_micros: row.col("reserved_micros")?,
        cost_micros: row.col("cost_micros")?,
        lane: row.wire("lane")?,
        provider_usd: row.col("provider_usd")?,
        provider_job_id: row.col("provider_job_id")?,
        outputs: row.col("outputs")?,
        error: row.col("error")?,
        started_at: row.col("started_at")?,
        finished_at: row.col("finished_at")?,
        refunded_at: row.col("refunded_at")?,
        created_at: row.col("created_at")?,
        params: row.col("params")?,
        transcript: row.col("transcript")?,
        liked: row.col("liked")?,
        downloaded_at: row.col("downloaded_at")?,
    })
}

fn map_look(row: &sqlx::postgres::PgRow) -> Result<Look> {
    Ok(Look {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        name: row.col("name")?,
        summary: row.col("summary")?,
        prompt: row.col("prompt")?,
        palette: row.json("palette")?,
        created_at: row.col("created_at")?,
    })
}

/// Insert a run.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for an empty prompt; otherwise the database's.
pub async fn create_run(scope: &mut TeamScope<'_>, new: &NewLabRun) -> Result<LabRun> {
    if new.prompt.trim().is_empty() {
        return Err(DbError::InvalidRow {
            detail: "a lab run needs a prompt".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_RUN)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.kind.as_str())
        .bind(new.prompt.trim())
        .bind(new.draft)
        .bind(new.purpose)
        .bind(new.source_item_id)
        .bind(&new.params)
        .fetch_one(scope.conn())
        .await?;
    map_run(&row)
}

/// Insert a queued item.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a reservation below the quote; otherwise the database's.
pub async fn create_item(scope: &mut TeamScope<'_>, new: &NewLabItem) -> Result<LabItem> {
    if new.reserved_micros < new.quote_micros || new.quote_micros < 0 {
        return Err(DbError::InvalidRow {
            detail: "a lab item's reservation must cover its quote".to_owned(),
        });
    }
    if !new.params.is_object() {
        return Err(DbError::InvalidRow {
            detail: "a lab item's params must be an object".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_ITEM)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.run_id)
        .bind(&new.model)
        .bind(&new.tier)
        .bind(new.seed)
        .bind(new.quote_micros)
        .bind(new.reserved_micros)
        .bind(new.lane.as_str())
        .bind(&new.params)
        .fetch_one(scope.conn())
        .await?;
    map_item(&row)
}

async fn items_of(scope: &mut TeamScope<'_>, runs: &[Uuid]) -> Result<Vec<LabItem>> {
    let rows = sqlx::query(SELECT_ITEMS)
        .bind(runs)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_item).collect()
}

/// One run and its items.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such run.
pub async fn run(scope: &mut TeamScope<'_>, id: Uuid) -> Result<RunWithItems> {
    let row = sqlx::query(SELECT_RUN)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let run = map_run(&row)?;
    let items = items_of(scope, &[run.id]).await?;
    Ok(RunWithItems { run, items })
}

/// One workspace's runs that pass the filters, newest first, each with its items.
///
/// # Errors
///
/// The database's.
pub async fn runs(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    query: &RunQuery,
) -> Result<RunPage> {
    let filter = &query.filter;
    let search = filter.search_pattern();
    let bind = |sql| {
        sqlx::query(sql)
            .bind(workspace.as_uuid())
            .bind((!filter.kinds.is_empty()).then(|| {
                filter
                    .kinds
                    .iter()
                    .map(|kind| kind.as_str())
                    .collect::<Vec<_>>()
            }))
            .bind(filter.model.as_deref())
            .bind(filter.from)
            .bind(filter.to)
            .bind(filter.failed)
            .bind(filter.liked)
            .bind(filter.downloaded)
            .bind(search.clone())
    };
    let total: i64 = bind(COUNT_RUNS)
        .fetch_one(scope.conn())
        .await?
        .col("total")?;
    let offset = if query.after.is_some() {
        0
    } else {
        query.page.offset()
    };
    let rows = bind(SELECT_RUNS)
        .bind(query.after.and_then(RunCursor::at))
        .bind(query.after.map(|cursor| cursor.id))
        .bind(query.page.limit_i64() + 1)
        .bind(offset)
        .fetch_all(scope.conn())
        .await?;
    let mut runs: Vec<LabRun> = rows.iter().map(map_run).collect::<Result<_>>()?;
    let limit = query.page.limit() as usize;
    let next = if runs.len() > limit {
        runs.truncate(limit);
        runs.last().map(RunCursor::after)
    } else {
        None
    };
    let ids: Vec<Uuid> = runs.iter().map(|run| run.id).collect();
    let mut items = items_of(scope, &ids).await?;
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        let (mine, rest): (Vec<LabItem>, Vec<LabItem>) =
            items.into_iter().partition(|item| item.run_id == run.id);
        items = rest;
        out.push(RunWithItems { run, items: mine });
    }
    Ok(RunPage {
        runs: Paginated::new(out, total, query.page),
        next,
    })
}

/// One item.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such item.
pub async fn item(scope: &mut TeamScope<'_>, id: Uuid) -> Result<LabItem> {
    let row = sqlx::query(SELECT_ITEM)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_item(&row)
}

/// Items of the scoped team still queued or running.
///
/// # Errors
///
/// The database's.
pub async fn active_items(scope: &mut TeamScope<'_>) -> Result<i64> {
    sqlx::query(COUNT_ACTIVE)
        .fetch_one(scope.conn())
        .await?
        .col("total")
}

/// Take a parallel-job slot for an item, in its team's creation order, under `slots`.
///
/// Under a per-team advisory lock held to the end of the transaction, so the read and the claim
/// are one step for every worker. [`decide`] is the rule. A running item is a reclaimed job
/// resuming the slot it holds.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such item; otherwise the database's.
pub async fn claim_item(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    slots: Slots,
    at: DateTime<Utc>,
) -> Result<ItemClaim> {
    sqlx::query(LOCK_TEAM_SLOTS)
        .bind(scope.team().as_uuid())
        .execute(scope.conn())
        .await?;
    let found = item(scope, id).await?;
    if found.status != ItemStatus::Queued {
        return Ok(decide(&found, std::iter::empty(), slots, at));
    }
    let day_start = at
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map_or(at, |midnight| midnight.and_utc());
    let team_items = sqlx::query(SLOT_ITEMS)
        .bind(day_start)
        .fetch_all(scope.conn())
        .await?
        .iter()
        .map(map_item)
        .collect::<Result<Vec<_>>>()?;
    if decide(&found, team_items.iter(), slots, at) == ItemClaim::Waiting {
        return Ok(ItemClaim::Waiting);
    }
    let row = sqlx::query(CLAIM_ITEM)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    match row {
        Some(row) => Ok(ItemClaim::Started(map_item(&row)?)),
        // Unreachable under the lock; a waiting answer is the safe one.
        None => Ok(ItemClaim::Waiting),
    }
}

/// Save the provider's job id, once.
///
/// # Errors
///
/// The database's.
pub async fn record_submission(scope: &mut TeamScope<'_>, id: Uuid, job: &str) -> Result<()> {
    sqlx::query(RECORD_SUBMISSION)
        .bind(id)
        .bind(job)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Add `note` (a JSON object) to a running item's `params`, before its provider job is
/// submitted: what a chained item made first, so a retry that polls the job can finish it.
///
/// # Errors
///
/// The database's.
pub async fn note_item(scope: &mut TeamScope<'_>, id: Uuid, note: &Value) -> Result<()> {
    sqlx::query(NOTE_ITEM)
        .bind(id)
        .bind(note)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Mark an item succeeded with its outputs and what it was billed. `None` when it had already
/// finished.
///
/// # Errors
///
/// The database's.
pub async fn finish_item(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    settlement: &Settlement,
) -> Result<Option<LabItem>> {
    let row = sqlx::query(FINISH_ITEM)
        .bind(id)
        .bind(&settlement.outputs)
        .bind(settlement.provider_usd)
        .bind(settlement.cost_micros)
        .bind(settlement.at)
        .bind(&settlement.transcript)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map_item).transpose()
}

/// Mark an item failed. `None` when it had already finished.
///
/// # Errors
///
/// The database's.
pub async fn fail_item(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    error: &str,
    at: DateTime<Utc>,
) -> Result<Option<LabItem>> {
    let row = sqlx::query(FAIL_ITEM)
        .bind(id)
        .bind(error)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map_item).transpose()
}

/// Stamp the refund, in the refund's own transaction.
///
/// # Errors
///
/// The database's.
pub async fn mark_refunded(scope: &mut TeamScope<'_>, id: Uuid, at: DateTime<Utc>) -> Result<()> {
    sqlx::query(MARK_REFUNDED)
        .bind(id)
        .bind(at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Like or unlike a take, or stamp its download, and carry the liked mark to its library copies.
/// `None` when this tenant has no succeeded item with this id.
///
/// # Errors
///
/// The database's.
pub async fn mark_item(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    marks: ItemMarks,
) -> Result<Option<LabItem>> {
    let row = sqlx::query(MARK_ITEM)
        .bind(id)
        .bind(marks.liked)
        .bind(marks.downloaded_at)
        .fetch_optional(scope.conn())
        .await?;
    let Some(row) = row else { return Ok(None) };
    if let Some(liked) = marks.liked {
        sqlx::query(LIKE_ITEM_ASSETS)
            .bind(id)
            .bind(liked)
            .execute(scope.conn())
            .await?;
    }
    map_item(&row).map(Some)
}

/// Save a look.
///
/// # Errors
///
/// The database's.
pub async fn create_look(scope: &mut TeamScope<'_>, new: &NewLook) -> Result<Look> {
    let row = sqlx::query(INSERT_LOOK)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.name.trim())
        .bind(&new.summary)
        .bind(new.prompt.trim())
        .bind(serde_json::json!(new.palette))
        .fetch_one(scope.conn())
        .await?;
    map_look(&row)
}

/// A workspace's looks, newest first.
///
/// # Errors
///
/// The database's.
pub async fn looks(scope: &mut TeamScope<'_>, workspace: WorkspaceId) -> Result<Vec<Look>> {
    let rows = sqlx::query(SELECT_LOOKS)
        .bind(workspace.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_look).collect()
}

/// One look.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such look.
pub async fn look(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Look> {
    let row = sqlx::query(SELECT_LOOK)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_look(&row)
}

/// Delete a look. `false` when this tenant has no such look.
///
/// # Errors
///
/// The database's.
pub async fn delete_look(scope: &mut TeamScope<'_>, id: Uuid) -> Result<bool> {
    let done = sqlx::query(DELETE_LOOK)
        .bind(id)
        .execute(scope.conn())
        .await?;
    Ok(done.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0095_lab.sql");
    const AUDIO_MIGRATION: &str = include_str!("../migrations/0097_lab_audio.sql");
    const TOOLS_MIGRATION: &str = include_str!("../migrations/0100_lab_tools.sql");
    const HISTORY_MIGRATION: &str = include_str!("../migrations/0110_lab_history.sql");
    const LIPS_MIGRATION: &str = include_str!("../migrations/0109_lab_lips.sql");

    #[test]
    fn the_status_and_kind_checks_list_exactly_the_domain_values() {
        let statuses: Vec<&str> = ItemStatus::ALL.iter().map(|s| s.as_str()).collect();
        assert!(MIGRATION.contains(&format!(
            "status in ({})",
            statuses
                .iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
        let kinds: Vec<String> = LabKind::ALL
            .iter()
            .map(|k| format!("'{}'", k.as_str()))
            .collect();
        assert!(LIPS_MIGRATION.contains(&format!("kind in ({})", kinds.join(", "))));
        assert!(TOOLS_MIGRATION.contains("lab_runs_faceswap_consented"));
        assert!(TOOLS_MIGRATION.contains("lab_items_transcript_object"));
        assert!(AUDIO_MIGRATION.contains("lab_items_params_object"));
        for purpose in [PURPOSE_RUN, PURPOSE_FINISH, PURPOSE_SHEET] {
            assert!(MIGRATION.contains(&format!("'{purpose}'")), "{purpose}");
        }
    }

    #[test]
    fn every_lab_table_is_tenant_isolated_and_granted() {
        for table in ["lab_runs", "lab_items", "looks"] {
            assert!(
                MIGRATION.contains(&format!("select looptake_enable_tenant_rls('{table}');")),
                "{table} has no policy"
            );
            assert!(
                MIGRATION.contains(&format!(
                    "grant select, insert, update, delete on {table} to looptake_app;"
                )),
                "{table} is not granted"
            );
        }
        assert!(
            MIGRATION
                .trim_end()
                .ends_with("select looptake_assert_rls_complete();")
        );
    }

    #[test]
    fn the_statements_bind_what_they_name() {
        let source = include_str!("lab.rs");
        for (name, sql) in [
            ("INSERT_RUN", INSERT_RUN),
            ("INSERT_ITEM", INSERT_ITEM),
            ("CLAIM_ITEM", CLAIM_ITEM),
            ("SLOT_ITEMS", SLOT_ITEMS),
            ("FINISH_ITEM", FINISH_ITEM),
            ("FAIL_ITEM", FAIL_ITEM),
            ("INSERT_LOOK", INSERT_LOOK),
            ("MARK_ITEM", MARK_ITEM),
            ("LIKE_ITEM_ASSETS", LIKE_ITEM_ASSETS),
        ] {
            crate::bind_audit::assert_agree(source, name, sql);
        }
        // The listing binds its nine filters through one closure, then the cursor, the limit and
        // the offset; the count binds the filters alone.
        assert_eq!(crate::bind_audit::placeholders(COUNT_RUNS), 9);
        assert_eq!(crate::bind_audit::placeholders(SELECT_RUNS), 13);
        assert!(SELECT_RUNS.starts_with(&format!("select {}", run_columns!())));
        assert!(COUNT_RUNS.ends_with("r.prompt ilike $9)"));
    }

    #[test]
    fn the_history_columns_and_indexes_are_in_their_migration() {
        for line in [
            "add column liked boolean not null default false",
            "add column downloaded_at timestamptz",
            "check (status = 'succeeded' or (not liked and downloaded_at is null))",
            "lab_runs_workspace_idx on lab_runs (workspace_id, created_at desc, id desc)",
            "lab_items_liked_idx on lab_items (run_id) where liked",
            "lab_items_downloaded_idx on lab_items (run_id) where downloaded_at is not null",
            "lab_items_model_idx on lab_items (model, run_id)",
        ] {
            assert!(HISTORY_MIGRATION.contains(line), "{line}");
        }
        assert!(
            HISTORY_MIGRATION
                .trim_end()
                .ends_with("select looptake_assert_rls_complete();")
        );
        // The listing pages on the order the workspace index keeps.
        assert!(SELECT_RUNS.contains("order by r.created_at desc, r.id desc"));
        assert!(SELECT_RUNS.contains("(r.created_at, r.id) < ($10, $11::uuid)"));
        // Only a succeeded take is marked, which the constraint also holds.
        assert!(MARK_ITEM.contains("status = 'succeeded'"));
        assert!(LIKE_ITEM_ASSETS.contains("where lab_item_id = $1"));
    }

    fn row(id: u128, at: i64, prompt: &str, items: Vec<LabItem>) -> RunWithItems {
        RunWithItems {
            run: NewLabRun {
                id: Uuid::from_u128(id),
                workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(9)),
                kind: LabKind::Video,
                prompt: prompt.to_owned(),
                draft: false,
                purpose: PURPOSE_RUN,
                source_item_id: None,
                params: Value::Object(serde_json::Map::new()),
            }
            .row(DateTime::from_timestamp(at, 0).expect("an instant")),
            items,
        }
    }

    #[test]
    fn a_cursor_round_trips_and_refuses_anything_else() {
        let run = row(7, 1_761_728_400, "a fox", Vec::new()).run;
        let cursor = RunCursor::after(&run);
        assert_eq!(RunCursor::decode(&cursor.encode()), Some(cursor));
        assert_eq!(cursor.at(), Some(run.created_at));
        for raw in [
            "",
            "12",
            "x.00000000000000000000000000000007",
            "12.nope",
            "9223372036854775807.0",
        ] {
            assert_eq!(RunCursor::decode(raw), None, "{raw}");
        }
        // Newer rows and the cursor's own row are before it; older ones, and a tie with a lower
        // id, come after.
        assert!(!cursor.precedes(&run));
        assert!(!cursor.precedes(&row(6, 1_761_728_401, "", Vec::new()).run));
        assert!(cursor.precedes(&row(6, 1_761_728_400, "", Vec::new()).run));
        assert!(cursor.precedes(&row(8, 1_761_728_399, "", Vec::new()).run));
    }

    #[test]
    fn the_filters_read_the_run_and_its_items() {
        let mut liked = queued(1, 10);
        liked.status = ItemStatus::Succeeded;
        liked.liked = true;
        let mut failed = queued(2, 10);
        failed.status = ItemStatus::Failed;
        failed.model = "kling/kling-3".to_owned();
        let mixed = row(
            1,
            100,
            "A Fox on a 50%_off skateboard",
            vec![liked, failed.clone()],
        );
        let lost = row(2, 200, "rain", vec![failed]);
        let pass = |filter: RunFilter, row: &RunWithItems| filter.matches(row);

        assert!(pass(RunFilter::default(), &mixed));
        assert!(pass(
            RunFilter {
                failed: Some(false),
                ..RunFilter::default()
            },
            &mixed
        ));
        assert!(!pass(
            RunFilter {
                failed: Some(false),
                ..RunFilter::default()
            },
            &lost
        ));
        assert!(pass(
            RunFilter {
                failed: Some(true),
                ..RunFilter::default()
            },
            &lost
        ));
        assert!(pass(
            RunFilter {
                liked: Some(true),
                ..RunFilter::default()
            },
            &mixed
        ));
        assert!(!pass(
            RunFilter {
                liked: Some(true),
                ..RunFilter::default()
            },
            &lost
        ));
        assert!(pass(
            RunFilter {
                downloaded: Some(false),
                ..RunFilter::default()
            },
            &mixed
        ));
        assert!(!pass(
            RunFilter {
                downloaded: Some(true),
                ..RunFilter::default()
            },
            &mixed
        ));
        let model = |id: &str| RunFilter {
            model: Some(id.to_owned()),
            ..RunFilter::default()
        };
        assert!(pass(model("kling/kling-3"), &lost));
        assert!(!pass(model("openai/sora-2"), &lost));
        let words = |said: &str| RunFilter {
            search: Some(said.to_owned()),
            ..RunFilter::default()
        };
        assert!(pass(words("fox ON"), &mixed));
        assert!(pass(words("50%_off"), &mixed));
        assert!(!pass(words("fox"), &lost));
        let at = |seconds| DateTime::from_timestamp(seconds, 0);
        let window = RunFilter {
            from: at(100),
            to: at(200),
            ..RunFilter::default()
        };
        assert!(pass(window.clone(), &mixed));
        assert!(!pass(window, &lost), "the upper bound is exclusive");
        assert!(!pass(
            RunFilter {
                kinds: vec![LabKind::Image],
                ..RunFilter::default()
            },
            &mixed
        ));
        assert!(pass(
            RunFilter {
                kinds: vec![LabKind::Image, LabKind::Video],
                ..RunFilter::default()
            },
            &mixed
        ));
        assert_eq!(
            words(r"50%_off").search_pattern().as_deref(),
            Some(r"%50\%\_off%")
        );
    }

    #[test]
    fn a_page_cut_in_memory_carries_the_next_cursor_until_the_last() {
        let all: Vec<RunWithItems> = (0..5_u128)
            .map(|index| {
                row(
                    10 - index,
                    1_000 - i64::try_from(index).expect("small"),
                    "x",
                    Vec::new(),
                )
            })
            .collect();
        let first = RunPage::of(
            all.clone(),
            &RunQuery {
                page: Page::new(None, Some(2)),
                ..RunQuery::default()
            },
        );
        assert_eq!(first.runs.total, 5);
        assert_eq!(first.runs.items.len(), 2);
        let next = first.next.expect("three more");
        let second = RunPage::of(
            all.clone(),
            &RunQuery {
                after: Some(next),
                page: Page::new(Some(9), Some(2)),
                ..RunQuery::default()
            },
        );
        assert_eq!(
            second.runs.items[0].run.id, all[2].run.id,
            "the page number is ignored"
        );
        let last = RunPage::of(
            all.clone(),
            &RunQuery {
                after: second.next,
                page: Page::new(None, Some(2)),
                ..RunQuery::default()
            },
        );
        assert_eq!(last.runs.items.len(), 1);
        assert_eq!(last.next, None);
    }

    #[test]
    fn marks_change_only_what_they_name() {
        let mut item = queued(1, 10);
        let at = DateTime::from_timestamp(50, 0);
        ItemMarks {
            liked: Some(true),
            downloaded_at: None,
        }
        .apply(&mut item);
        assert!(item.liked && item.downloaded_at.is_none());
        ItemMarks {
            liked: None,
            downloaded_at: at,
        }
        .apply(&mut item);
        assert!(item.liked);
        assert_eq!(item.downloaded_at, at);
    }

    fn queued(id: u128, at: i64) -> LabItem {
        LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(id),
                run_id: Uuid::from_u128(1),
                model: "bytedance/seedance-2.5".to_owned(),
                tier: "480p".to_owned(),
                seed: None,
                quote_micros: 1,
                reserved_micros: 1,
                lane: Lane::Metered,
                params: Value::Object(serde_json::Map::new()),
            },
            DateTime::from_timestamp(at, 0).expect("an instant"),
        )
    }

    fn slots(parallel: u32) -> Slots {
        Slots {
            parallel: Some(parallel),
            seats: 1,
        }
    }

    fn noon() -> DateTime<Utc> {
        DateTime::from_timestamp(1_797_163_200, 0).expect("an instant")
    }

    #[test]
    fn items_take_slots_in_creation_order_up_to_the_limit() {
        let now = noon();
        let mut items = [queued(1, 10), queued(2, 10), queued(3, 11)];
        for index in 0..2 {
            let claim = decide(&items[index], items.iter(), slots(2), now);
            assert!(matches!(claim, ItemClaim::Started(_)), "{index}: {claim:?}");
            items[index].status = ItemStatus::Running;
        }
        assert_eq!(
            decide(&items[2], items.iter(), slots(2), now),
            ItemClaim::Waiting,
            "both slots taken"
        );
        items[0].status = ItemStatus::Succeeded;
        assert!(matches!(
            decide(&items[2], items.iter(), slots(2), now),
            ItemClaim::Started(_)
        ));

        // A younger item never jumps an older one that is still waiting.
        let fresh = [queued(5, 20), queued(4, 21)];
        assert!(matches!(
            decide(&fresh[0], fresh.iter(), slots(2), now),
            ItemClaim::Started(_)
        ));
        assert_eq!(
            decide(&fresh[1], fresh.iter(), slots(2), now),
            ItemClaim::Waiting
        );
        // A running item resumes its own slot; a finished one is finished.
        let mut resumed = queued(6, 30);
        resumed.status = ItemStatus::Running;
        assert!(matches!(
            decide(&resumed, [].iter(), slots(0), now),
            ItemClaim::Started(_)
        ));
        resumed.status = ItemStatus::Failed;
        assert!(matches!(
            decide(&resumed, [].iter(), slots(9), now),
            ItemClaim::Finished(_)
        ));
    }

    #[test]
    fn billing_off_has_no_parallel_limit() {
        let now = noon();
        let mut items: Vec<LabItem> = (1..=40).map(|n| queued(n, 10)).collect();
        for item in &mut items[..39] {
            item.status = ItemStatus::Running;
        }
        let unlimited = Slots {
            parallel: None,
            seats: 1,
        };
        assert!(matches!(
            decide(&items[39], items.iter(), unlimited, now),
            ItemClaim::Started(_)
        ));
    }

    fn relaxed(id: u128, at: i64) -> LabItem {
        let mut item = queued(id, at);
        item.model = "black-forest-labs/flux-3-image-klein".to_owned();
        item.tier = "1K".to_owned();
        item.lane = Lane::Relaxed;
        item
    }

    #[test]
    fn relaxed_items_run_one_at_a_time_after_counted_items() {
        let now = noon();
        let mut items = [relaxed(1, 10), relaxed(2, 11)];
        assert!(matches!(
            decide(&items[0], items.iter(), slots(4), now),
            ItemClaim::Started(_)
        ));
        items[0].status = ItemStatus::Running;
        items[0].started_at = Some(now);
        assert_eq!(
            decide(&items[1], items.iter(), slots(4), now),
            ItemClaim::Waiting,
            "one relaxed slot"
        );
        // A relaxed item does not take a counted slot.
        let counted = queued(3, 12);
        let all = [items[0].clone(), items[1].clone(), counted.clone()];
        assert!(matches!(
            decide(&counted, all.iter(), slots(1), now),
            ItemClaim::Started(_)
        ));
        // A waiting counted item goes first.
        items[0].status = ItemStatus::Succeeded;
        let all = [items[0].clone(), items[1].clone(), counted];
        assert_eq!(
            decide(&items[1], all.iter(), slots(1), now),
            ItemClaim::Waiting
        );
    }

    #[test]
    fn past_the_daily_ceiling_relaxed_items_wait_ten_minutes() {
        let now = noon();
        let mut done: Vec<LabItem> = (1..=300)
            .map(|n| {
                let mut item = relaxed(n, 10);
                item.status = ItemStatus::Succeeded;
                item.started_at = Some(now - chrono::TimeDelta::minutes(5));
                item
            })
            .collect();
        let next = relaxed(1_000, 20);
        done.push(next.clone());
        assert_eq!(
            decide(&next, done.iter(), slots(1), now),
            ItemClaim::Waiting,
            "300 images today and the last one five minutes ago"
        );
        assert!(matches!(
            decide(
                &next,
                done.iter(),
                slots(1),
                now + chrono::TimeDelta::minutes(5)
            ),
            ItemClaim::Started(_)
        ));
    }

    #[test]
    fn statuses_round_trip() {
        use std::str::FromStr as _;
        for status in ItemStatus::ALL {
            assert_eq!(
                ItemStatus::from_str(status.as_str()).expect("parse"),
                status
            );
        }
        assert!(ItemStatus::Queued.is_active() && ItemStatus::Running.is_active());
        assert!(!ItemStatus::Succeeded.is_active() && !ItemStatus::Failed.is_active());
        assert!(ItemStatus::from_str("done").is_err());
    }
}
