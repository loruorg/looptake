//! Prompt-first videos (`POST /videos`). See `0050_creations.sql`.

use chrono::{DateTime, Utc};
use looptake_core::WorkspaceId;
use serde_json::Value;
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The ledger `ref_kind` a creation's spend and refund carry.
pub const REF_KIND: &str = "creation";

pub const KIND_PROMPT: &str = "prompt";
pub const KIND_REMIX: &str = "remix";
pub const KIND_CLIP: &str = "clip";
/// A re-render from edited scenes. `source` holds the original and the scenes.
pub const KIND_EDIT: &str = "edit";

/// The stage a fresh row of this kind starts at.
#[must_use]
pub fn first_stage(kind: &str) -> &'static str {
    match kind {
        KIND_CLIP => "ingest",
        KIND_EDIT => "visuals",
        _ => "hook",
    }
}

/// A bulk row that posts once its video is ready. Stored in `creations.schedule`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreationSchedule {
    pub at: DateTime<Utc>,
    pub timezone: String,
    pub targets: Vec<ScheduleTarget>,
    #[serde(default)]
    pub approval_required: bool,
    /// A test key's work never reaches `ViceVox`.
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default)]
    pub made_for_kids: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleTarget {
    pub account_id: looptake_core::AccountId,
}

impl CreationSchedule {
    /// The scheduled post this asks for. `target_ids` has one id per target, in order.
    #[must_use]
    pub fn post(
        &self,
        workspace: WorkspaceId,
        post: looptake_core::PostId,
        content: looptake_core::ContentId,
        caption: String,
        hashtags: Vec<String>,
        target_ids: &[Uuid],
    ) -> crate::posts::NewPost {
        crate::posts::NewPost {
            id: post,
            workspace_id: workspace,
            content_id: Some(content),
            schedule_kind: crate::ScheduleKind::Scheduled,
            scheduled_time: Some(self.at),
            held: false,
            timezone: self.timezone.clone(),
            caption,
            hashtags,
            owner_type: crate::OwnerType::Brand,
            influencer_id: None,
            automation_id: None,
            idempotency_key: None,
            approval_status: self
                .approval_required
                .then_some(looptake_core::ApprovalStatus::Pending),
            declarations: looptake_core::Declarations {
                made_for_kids: self.made_for_kids,
                ..looptake_core::Declarations::default()
            },
            targets: self
                .targets
                .iter()
                .zip(target_ids)
                .map(|(target, id)| crate::posts::NewPostTarget {
                    id: *id,
                    account_id: target.account_id,
                    copy: looptake_core::CopyOverride::default(),
                })
                .collect(),
        }
    }
}

/// One creation.
#[derive(Debug, Clone, PartialEq)]
pub struct Creation {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub prompt: String,
    pub length_s: i32,
    pub format: Option<String>,
    pub language: String,
    pub voice: Option<String>,
    pub count: i32,
    pub media_allowed: bool,
    /// `prompt`, `remix`, `clip` or `edit`.
    pub kind: String,
    pub source: Option<Value>,
    pub batch_id: Option<Uuid>,
    pub schedule: Option<Value>,
    pub status: String,
    pub stage: String,
    pub progress: i32,
    pub chosen_format: Option<String>,
    pub viral_score: Option<i32>,
    pub brief: Option<Value>,
    pub hooks: Value,
    pub outputs: Value,
    pub reserved_micros: i64,
    pub usage_micros: i64,
    pub refunded_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Creation {
    /// A fresh `queued` row, as the API writes it.
    #[must_use]
    pub fn queued(new: &NewCreation, now: DateTime<Utc>) -> Self {
        Self {
            id: new.id,
            workspace_id: new.workspace_id,
            prompt: new.prompt.clone(),
            length_s: new.length_s,
            format: new.format.clone(),
            language: new.language.clone(),
            voice: new.voice.clone(),
            count: new.count,
            media_allowed: new.media_allowed,
            kind: new.kind.clone(),
            source: new.source.clone(),
            batch_id: new.batch_id,
            schedule: new.schedule.clone(),
            status: "queued".to_owned(),
            stage: first_stage(&new.kind).to_owned(),
            progress: 0,
            chosen_format: None,
            viral_score: None,
            brief: None,
            hooks: Value::Array(Vec::new()),
            outputs: Value::Array(Vec::new()),
            reserved_micros: new.reserved_micros,
            usage_micros: 0,
            refunded_at: None,
            error: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self.status.as_str(), "ready" | "failed")
    }
}

/// What `POST /videos` writes.
#[derive(Debug, Clone)]
pub struct NewCreation {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub prompt: String,
    pub length_s: i32,
    pub format: Option<String>,
    pub language: String,
    pub voice: Option<String>,
    pub count: i32,
    pub media_allowed: bool,
    pub reserved_micros: i64,
    pub kind: String,
    pub source: Option<Value>,
    pub batch_id: Option<Uuid>,
    pub schedule: Option<Value>,
}

/// The `source` key that holds how many B-roll cutaways a deck video asked for. Beside the other
/// request options kept there (`music`), so no column is needed for an opt-in.
const BROLL_KEY: &str = "broll";

/// The B-roll cutaways a `source` asks for; none when it says nothing.
fn broll_of(source: Option<&Value>) -> u8 {
    source
        .and_then(|source| source.get(BROLL_KEY))
        .and_then(Value::as_u64)
        .map_or(0, |n| u8::try_from(n).unwrap_or(u8::MAX))
}

impl Creation {
    /// How many B-roll cutaways each video of this creation asked for.
    #[must_use]
    pub fn broll(&self) -> u8 {
        broll_of(self.source.as_ref())
    }
}

impl NewCreation {
    /// Ask for `cutaways` B-roll cutaways per video. Zero leaves `source` as it was, so a request
    /// without B-roll stores what it always did.
    #[must_use]
    pub fn with_broll(mut self, cutaways: u8) -> Self {
        if cutaways > 0 {
            let mut source = self
                .source
                .take()
                .filter(Value::is_object)
                .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
            source[BROLL_KEY] = Value::from(cutaways);
            self.source = Some(source);
        }
        self
    }

    /// How many B-roll cutaways each video asks for.
    #[must_use]
    pub fn broll(&self) -> u8 {
        broll_of(self.source.as_ref())
    }

    /// A plain prompt-first row.
    #[must_use]
    pub fn prompt(
        id: Uuid,
        workspace_id: WorkspaceId,
        prompt: String,
        length_s: i32,
        count: i32,
    ) -> Self {
        Self {
            id,
            workspace_id,
            prompt,
            length_s,
            format: None,
            language: "en".to_owned(),
            voice: None,
            count,
            media_allowed: true,
            reserved_micros: 0,
            kind: KIND_PROMPT.to_owned(),
            source: None,
            batch_id: None,
            schedule: None,
        }
    }
}

macro_rules! columns {
    () => {
        "id, workspace_id, prompt, length_s, format, language, voice, count, media_allowed, \
         kind, source, batch_id, schedule, status, stage, progress, chosen_format, viral_score, brief, hooks, outputs, \
         reserved_micros, usage_micros, refunded_at, error, created_at, updated_at"
    };
}

const INSERT: &str = concat!(
    "insert into creations (id, team_id, workspace_id, prompt, length_s, format, language, \
     voice, count, media_allowed, reserved_micros, kind, source, batch_id, schedule, stage) \
     values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) returning ",
    columns!()
);

const SELECT: &str = concat!("select ", columns!(), " from creations where id = $1");

const SELECT_BATCH: &str = concat!(
    "select ",
    columns!(),
    " from creations where batch_id = $1 \
     order by (source ->> 'line')::int nulls last, created_at, id"
);

const SAVE: &str = concat!(
    "update creations set status = $2, stage = $3, progress = $4, chosen_format = $5, \
     viral_score = $6, brief = $7, hooks = $8, outputs = $9, usage_micros = $10, \
     refunded_at = coalesce(refunded_at, $11), error = $12, media_allowed = $13, source = $14 \
     where id = $1 returning ",
    columns!()
);

fn map(row: &sqlx::postgres::PgRow) -> Result<Creation> {
    Ok(Creation {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        prompt: row.col("prompt")?,
        length_s: row.col("length_s")?,
        format: row.col("format")?,
        language: row.col("language")?,
        voice: row.col("voice")?,
        count: row.col("count")?,
        media_allowed: row.col("media_allowed")?,
        kind: row.col("kind")?,
        source: row.col("source")?,
        batch_id: row.col("batch_id")?,
        schedule: row.col("schedule")?,
        status: row.col("status")?,
        stage: row.col("stage")?,
        progress: row.col("progress")?,
        chosen_format: row.col("chosen_format")?,
        viral_score: row.col("viral_score")?,
        brief: row.col("brief")?,
        hooks: row.col("hooks")?,
        outputs: row.col("outputs")?,
        reserved_micros: row.col("reserved_micros")?,
        usage_micros: row.col("usage_micros")?,
        refunded_at: row.col("refunded_at")?,
        error: row.col("error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Insert a queued creation.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for an empty prompt; otherwise the database's.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewCreation) -> Result<Creation> {
    if new.prompt.trim().is_empty() {
        return Err(DbError::InvalidRow {
            detail: "a creation needs a prompt".to_owned(),
        });
    }
    let row = sqlx::query(INSERT)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.prompt.trim())
        .bind(new.length_s)
        .bind(new.format.as_deref())
        .bind(&new.language)
        .bind(new.voice.as_deref())
        .bind(new.count)
        .bind(new.media_allowed)
        .bind(new.reserved_micros)
        .bind(&new.kind)
        .bind(new.source.as_ref())
        .bind(new.batch_id)
        .bind(new.schedule.as_ref())
        .bind(first_stage(&new.kind))
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// One creation.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such row.
pub async fn get(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Creation> {
    let row = sqlx::query(SELECT)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Every row of one bulk batch, oldest first.
///
/// # Errors
///
/// The database's.
pub async fn batch(scope: &mut TeamScope<'_>, batch_id: Uuid) -> Result<Vec<Creation>> {
    let rows = sqlx::query(SELECT_BATCH)
        .bind(batch_id)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Write every mutable column. The worker owns the row while it runs, so last write wins.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such row.
pub async fn save(scope: &mut TeamScope<'_>, creation: &Creation) -> Result<Creation> {
    let row = sqlx::query(SAVE)
        .bind(creation.id)
        .bind(&creation.status)
        .bind(&creation.stage)
        .bind(creation.progress.clamp(0, 100))
        .bind(creation.chosen_format.as_deref())
        .bind(creation.viral_score)
        .bind(creation.brief.as_ref())
        .bind(&creation.hooks)
        .bind(&creation.outputs)
        .bind(creation.usage_micros)
        .bind(creation.refunded_at)
        .bind(creation.error.as_deref())
        .bind(creation.media_allowed)
        .bind(creation.source.as_ref())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Stamp the refund, in the refund's own transaction.
///
/// # Errors
///
/// The database's.
pub async fn mark_refunded(scope: &mut TeamScope<'_>, id: Uuid, at: DateTime<Utc>) -> Result<()> {
    sqlx::query("update creations set refunded_at = coalesce(refunded_at, $2) where id = $1")
        .bind(id)
        .bind(at)
        .execute(scope.conn())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broll_rides_in_source_beside_the_other_options_and_none_changes_nothing() {
        let plain = NewCreation::prompt(Uuid::nil(), WorkspaceId::nil(), "x".to_owned(), 15, 1);
        assert_eq!(plain.clone().with_broll(0).source, None, "as before");
        let asked = plain.with_broll(2);
        assert_eq!(asked.source, Some(serde_json::json!({"broll": 2})));
        assert_eq!(asked.broll(), 2);

        let mut remix = NewCreation::prompt(Uuid::nil(), WorkspaceId::nil(), "x".to_owned(), 15, 1);
        remix.source = Some(serde_json::json!({"url": "https://example.com/v"}));
        let remix = remix.with_broll(1);
        assert_eq!(
            remix.source,
            Some(serde_json::json!({"url": "https://example.com/v", "broll": 1}))
        );
        assert_eq!(Creation::queued(&remix, DateTime::UNIX_EPOCH).broll(), 1);
    }
}
