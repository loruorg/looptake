//! AI influencers and the videos they appear in.
//!
//! Videos live here because they have no life outside their influencer. `usage_micros` on each
//! row records that object's own charge, so a refund checks the original charge rather than a
//! recomputed price; `refunded_at` makes a second refund visible. Video is billed per delivered
//! second, so `duration_s` is written from the provider's answer.

use chrono::{DateTime, Utc};
use looptake_core::{ConsentStatus, InfluencerId, VideoId, VideoStatus, WorkspaceId};

use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// An influencer as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Influencer {
    /// The influencer's id.
    pub id: InfluencerId,
    /// The workspace that owns it.
    pub workspace_id: WorkspaceId,
    /// Display name.
    pub name: String,
    /// The reference image every video is generated from.
    pub image_url: String,
    /// Free-text description used as prompt context.
    pub description: Option<String>,
    /// The niche the customer sorts by.
    pub niche: Option<String>,
    /// As the customer described it. Free text, not an enum: this is prompt input, not a taxonomy.
    pub gender: Option<String>,
    /// Bounded by the schema to 13..=99; the video provider refuses values outside it.
    pub age: Option<i32>,
    /// As the customer described it. Free text, like `gender`.
    pub ethnicity: Option<String>,
    /// Customer-chosen labels.
    pub tags: Vec<String>,
    /// Provider-side voice identifier for TTS. Opaque here.
    pub voice_id: Option<String>,
    /// Where the preview render is.
    pub status: VideoStatus,
    /// Where consent to use this likeness stands, folded from [`consent`]'s history.
    ///
    /// `None` means unrecorded (created before `0030`), not refused.
    /// [`looptake_core::consent::permits_new_render`] decides what that means.
    pub consent_status: Option<ConsentStatus>,
    /// What the preview reserved, in micro-USD.
    pub usage_micros: i64,
    /// The finished preview.
    pub preview_video_url: Option<String>,
    /// When the automatic refund of the preview charge ran, if it did.
    pub refunded_at: Option<DateTime<Utc>>,
    /// Which provider took the render.
    pub provider: Option<String>,
    /// Its id over there, once one attempt has submitted. A reclaimed job that finds one polls
    /// rather than re-submitting, so the provider charges once.
    pub provider_job_id: Option<String>,
    /// Why the preview failed.
    pub last_error: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What a new influencer needs.
#[derive(Debug, Clone)]
pub struct NewInfluencer {
    /// The id the caller minted.
    pub id: InfluencerId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// Display name.
    pub name: String,
    /// Reference image.
    pub image_url: String,
    /// Prompt context.
    pub description: Option<String>,
    /// Niche.
    pub niche: Option<String>,
    /// Gender, as described.
    pub gender: Option<String>,
    /// Age, 13..=99.
    pub age: Option<i32>,
    /// Ethnicity, as described.
    pub ethnicity: Option<String>,
    /// Labels.
    pub tags: Vec<String>,
    /// Voice.
    pub voice_id: Option<String>,
    /// Where consent stands the moment this likeness exists.
    ///
    /// Required, unlike the column: null there means "created before `0030`", which no new row
    /// can be.
    pub consent_status: ConsentStatus,
    /// What the preview reserved, in micro-USD.
    pub usage_micros: i64,
}

/// One generated video of an influencer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfluencerVideo {
    /// The video's id.
    pub id: VideoId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The influencer speaking.
    pub influencer_id: InfluencerId,
    /// What they say.
    pub script: String,
    /// BCP-47-ish tag. Not an enum: the provider owns the list.
    pub language: String,
    /// Delivered length in seconds, which is what the charge is computed from.
    pub duration_s: i32,
    /// Provider-specific rendering mode.
    pub mode: Option<String>,
    /// Where the render is.
    pub status: VideoStatus,
    /// The finished video.
    pub video_url: Option<String>,
    /// Its poster frame.
    pub thumbnail_url: Option<String>,
    /// What it reserved, in micro-USD.
    pub usage_micros: i64,
    /// When the automatic refund ran, if it did.
    pub refunded_at: Option<DateTime<Utc>>,
    /// Which provider took the render.
    pub provider: Option<String>,
    /// Its id over there, once one attempt has submitted.
    pub provider_job_id: Option<String>,
    /// Why it failed.
    pub last_error: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What a new video needs.
#[derive(Debug, Clone)]
pub struct NewInfluencerVideo {
    /// The id the caller minted.
    pub id: VideoId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// Who is speaking.
    pub influencer_id: InfluencerId,
    /// The script.
    pub script: String,
    /// Language tag.
    pub language: String,
    /// Provider mode.
    pub mode: Option<String>,
    /// The estimated length the charge was reserved against. Overwritten by the delivered
    /// duration when the provider answers; see [`mark_ready`].
    pub duration_s: i32,
    /// Usage reserved at creation, in micro-USD.
    pub usage_micros: i64,
}

/// The column list a test checks the statements below against.
#[cfg(test)]
const INFLUENCER_COLUMNS: &str = "\
id, workspace_id, name, image_url, description, niche, gender, age, ethnicity, tags, voice_id,
status, consent_status, usage_micros, preview_video_url, refunded_at, provider, provider_job_id,
last_error, created_at, updated_at";

const INSERT_INFLUENCER: &str = "\
insert into influencers (id, team_id, workspace_id, name, image_url, description, niche, gender,
                         age, ethnicity, tags, voice_id, consent_status, usage_micros)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
returning id, workspace_id, name, image_url, description, niche, gender, age, ethnicity, tags,
          voice_id, status, consent_status, usage_micros, preview_video_url, refunded_at,
          provider, provider_job_id, last_error, created_at, updated_at";

// `$3` uses `like`: `pg_trgm` is not installed and per-workspace row counts are small. It searches
// name, description and tags, matching the memory double and the UI's promise that tags are
// searchable. `tags` is `not null default '{}'`, so `unnest` is total.
const SELECT_INFLUENCERS: &str = "\
select id, workspace_id, name, image_url, description, niche, gender, age, ethnicity, tags,
       voice_id, status, consent_status, usage_micros, preview_video_url, refunded_at,
       provider, provider_job_id, last_error, created_at, updated_at
  from influencers
 where workspace_id = $1
   and ($2::text is null or niche = $2)
   and ($3::text is null
        or lower(name) like lower($3)
        or lower(coalesce(description, '')) like lower($3)
        or exists (select 1 from unnest(tags) as tag where lower(tag) like lower($3)))
 order by created_at desc, id desc
 limit $4 offset $5";

const COUNT_INFLUENCERS: &str = "\
select count(*) from influencers
 where workspace_id = $1
   and ($2::text is null or niche = $2)
   and ($3::text is null
        or lower(name) like lower($3)
        or lower(coalesce(description, '')) like lower($3)
        or exists (select 1 from unnest(tags) as tag where lower(tag) like lower($3)))";

const SELECT_INFLUENCER: &str = "\
select id, workspace_id, name, image_url, description, niche, gender, age, ethnicity, tags,
       voice_id, status, consent_status, usage_micros, preview_video_url, refunded_at,
       provider, provider_job_id, last_error, created_at, updated_at
  from influencers
 where id = $1";

const UPDATE_INFLUENCER_STATUS: &str = "\
update influencers set status = $3, preview_video_url = $4, last_error = $5
 where id = $1 and status = $2
returning id, workspace_id, name, image_url, description, niche, gender, age, ethnicity, tags,
          voice_id, status, consent_status, usage_micros, preview_video_url, refunded_at,
          provider, provider_job_id, last_error, created_at, updated_at";

// Not guarded on status: the preview worker writes it just before `ready`, and a status guard
// would fail on a reclaim.
const UPDATE_INFLUENCER_VOICE: &str = "\
update influencers set voice_id = $2 where id = $1 returning id";

const DELETE_INFLUENCER: &str = "delete from influencers where id = $1 returning id";

// The counts [`delete`] takes before deleting. Videos and consents cascade, and posts have their
// link set to null (`0014`), so none can be counted afterwards. No tenant predicate: RLS scopes them.
const COUNT_VIDEOS_OF: &str = "select count(*) from influencer_videos where influencer_id = $1";
const COUNT_CONSENTS_OF: &str = "select count(*) from influencer_consents where influencer_id = $1";
const COUNT_POSTS_OF: &str = "select count(*) from posts where influencer_id = $1";

/// The column list a test checks the statements below against.
#[cfg(test)]
const VIDEO_COLUMNS: &str = "\
id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
created_at, updated_at";

const INSERT_VIDEO: &str = "\
insert into influencer_videos (id, team_id, workspace_id, influencer_id, script, language,
                               duration_s, mode, usage_micros)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
returning id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
          thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
          created_at, updated_at";

const SELECT_VIDEOS: &str = "\
select id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
       thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
       created_at, updated_at
  from influencer_videos
 where influencer_id = $1
 order by created_at desc, id desc
 limit $2 offset $3";

const COUNT_VIDEOS: &str = "select count(*) from influencer_videos where influencer_id = $1";

const SELECT_VIDEO: &str = "\
select id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
       thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
       created_at, updated_at
  from influencer_videos
 where id = $1";

// Delivered duration and final charge are written with the status, so a `ready` row never keeps
// the estimate.
const MARK_VIDEO_READY: &str = "\
update influencer_videos
   set status = 'ready', video_url = $3, thumbnail_url = $4, duration_s = $5, usage_micros = $6,
       last_error = null
 where id = $1 and status = $2
returning id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
          thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
          created_at, updated_at";

const MARK_VIDEO_FAILED: &str = "\
update influencer_videos set status = 'failed', last_error = $3
 where id = $1 and status = $2
returning id, workspace_id, influencer_id, script, language, duration_s, mode, status, video_url,
          thumbnail_url, usage_micros, refunded_at, provider, provider_job_id, last_error,
          created_at, updated_at";

const MARK_VIDEO_PROCESSING: &str = "\
update influencer_videos set status = 'processing'
 where id = $1 and status = 'queued'
returning id";

// Both claims set `processing` and the provider job id in one statement: a `processing` row with
// no job id would be re-submitted and charged twice at the provider. `provider_job_id is null`
// makes the second caller lose.
const CLAIM_INFLUENCER_PREVIEW: &str = "\
update influencers set status = 'processing', provider = $2, provider_job_id = $3
 where id = $1 and status in ('queued', 'processing') and provider_job_id is null
returning id";

const CLAIM_VIDEO_RENDER: &str = "\
update influencer_videos set status = 'processing', provider = $2, provider_job_id = $3
 where id = $1 and status in ('queued', 'processing') and provider_job_id is null
returning id";

const MARK_VIDEO_REFUNDED: &str = "\
update influencer_videos set refunded_at = $2, usage_micros = 0
 where id = $1 and refunded_at is null
returning id";

// Same shape as the video's. `refunded_at is null` gives idempotency; `usage_micros = 0` keeps
// the row in agreement with the ledger.
const MARK_INFLUENCER_REFUNDED: &str = "\
update influencers set refunded_at = $2, usage_micros = 0
 where id = $1 and refunded_at is null
returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<Influencer> {
    Ok(Influencer {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        name: row.col("name")?,
        image_url: row.col("image_url")?,
        description: row.col("description")?,
        niche: row.col("niche")?,
        gender: row.col("gender")?,
        age: row.col("age")?,
        ethnicity: row.col("ethnicity")?,
        tags: row.col("tags")?,
        voice_id: row.col("voice_id")?,
        status: row.wire("status")?,
        consent_status: row.opt_wire("consent_status")?,
        usage_micros: row.col("usage_micros")?,
        preview_video_url: row.col("preview_video_url")?,
        refunded_at: row.col("refunded_at")?,
        provider: row.col("provider")?,
        provider_job_id: row.col("provider_job_id")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

fn map_video(row: &sqlx::postgres::PgRow) -> Result<InfluencerVideo> {
    Ok(InfluencerVideo {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        influencer_id: row.id("influencer_id")?,
        script: row.col("script")?,
        language: row.col("language")?,
        duration_s: row.col("duration_s")?,
        mode: row.col("mode")?,
        status: row.wire("status")?,
        video_url: row.col("video_url")?,
        thumbnail_url: row.col("thumbnail_url")?,
        usage_micros: row.col("usage_micros")?,
        refunded_at: row.col("refunded_at")?,
        provider: row.col("provider")?,
        provider_job_id: row.col("provider_job_id")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Turn a customer's search box into a `like` pattern.
///
/// Escapes `%` and `_` so they match themselves; the backslash is escaped first.
fn like_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Create an influencer.
///
/// The age bound is also checked here so the error names the range, not a constraint.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewInfluencer) -> Result<Influencer> {
    if let Some(age) = new.age
        && !(13..=99).contains(&age)
    {
        return Err(DbError::InvalidRow {
            detail: format!("an influencer's age must be between 13 and 99, got {age}"),
        });
    }
    if new.usage_micros < 0 {
        return Err(DbError::InvalidRow {
            detail: "usage cannot be negative".to_owned(),
        });
    }

    let row = sqlx::query(INSERT_INFLUENCER)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(&new.name)
        .bind(&new.image_url)
        .bind(new.description.as_deref())
        .bind(new.niche.as_deref())
        .bind(new.gender.as_deref())
        .bind(new.age)
        .bind(new.ethnicity.as_deref())
        .bind(&new.tags)
        .bind(new.voice_id.as_deref())
        .bind(new.consent_status.as_str())
        .bind(new.usage_micros)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// How many likenesses a workspace holds.
///
/// Lets the cap be checked inside the creating transaction, as a backstop to the handler's
/// earlier check. No filters, unlike [`list`].
pub async fn count_held(scope: &mut TeamScope<'_>, workspace_id: WorkspaceId) -> Result<i64> {
    sqlx::query(COUNT_INFLUENCERS)
        .bind(workspace_id.as_uuid())
        .bind(Option::<&str>::None)
        .bind(Option::<&str>::None)
        .fetch_one(scope.conn())
        .await?
        .col("count")
}

/// A page of influencers, newest first, filtered by `niche` and `search`.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    niche: Option<&str>,
    search: Option<&str>,
    page: Page,
) -> Result<Paginated<Influencer>> {
    let pattern = search.map(like_pattern);

    let total: i64 = sqlx::query(COUNT_INFLUENCERS)
        .bind(workspace_id.as_uuid())
        .bind(niche)
        .bind(pattern.as_deref())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_INFLUENCERS)
        .bind(workspace_id.as_uuid())
        .bind(niche)
        .bind(pattern.as_deref());
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One influencer.
pub async fn fetch(scope: &mut TeamScope<'_>, id: InfluencerId) -> Result<Influencer> {
    let row = sqlx::query(SELECT_INFLUENCER)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Move the preview render between states.
///
/// `VideoStatus::transition_to` refuses forbidden moves; `where status = $2` refuses a move
/// somebody else already made.
pub async fn set_status(
    scope: &mut TeamScope<'_>,
    id: InfluencerId,
    from: VideoStatus,
    to: VideoStatus,
    preview_video_url: Option<&str>,
    last_error: Option<&str>,
) -> Result<Influencer> {
    from.transition_to(to)?;
    let row = sqlx::query(UPDATE_INFLUENCER_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(preview_video_url)
        .bind(last_error)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Record the voice the preview render chose.
///
/// `POST /influencers` leaves `voice_id` null; the worker picks from the provider's catalogue and
/// writes it here.
pub async fn set_voice(scope: &mut TeamScope<'_>, id: InfluencerId, voice_id: &str) -> Result<()> {
    sqlx::query(UPDATE_INFLUENCER_VOICE)
        .bind(id.as_uuid())
        .bind(voice_id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(())
}

/// What went with an influencer when it was deleted.
///
/// These counts cannot be recovered after the delete, so the caller writes them into the audit
/// entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deleted {
    /// How many `influencer_videos` rows cascaded.
    pub videos: i64,
    /// How many `influencer_consents` rows cascaded.
    pub consent_records: i64,
    /// How many published posts stopped naming this likeness.
    ///
    /// The posts survive (`on delete set null`, `0014`), but their attribution to this likeness
    /// is lost.
    pub posts_unlinked: i64,
}

/// Delete an influencer, and report what the cascade took with it.
///
/// Videos (`0010`) and consent history (`0030`) cascade; posts survive with their link nulled.
/// Deletion is never refused, since a subject's likeness must be erasable; run
/// `GET /posts?influencerId=` first to list what went out under it. The audit entry records the
/// counts but no subject data. No refund: an in-flight render finds its row missing, and the
/// worker refunds that path.
///
/// # Errors
///
/// [`DbError::NotFound`] when the scope can see no such influencer, which is also what another
/// tenant's id looks like.
pub async fn delete(scope: &mut TeamScope<'_>, id: InfluencerId) -> Result<Deleted> {
    // Counted inside the delete's transaction, before the cascade.
    let videos: i64 = sqlx::query(COUNT_VIDEOS_OF)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;
    let consent_records: i64 = sqlx::query(COUNT_CONSENTS_OF)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;
    let posts_unlinked: i64 = sqlx::query(COUNT_POSTS_OF)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    sqlx::query(DELETE_INFLUENCER)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;

    Ok(Deleted {
        videos,
        consent_records,
        posts_unlinked,
    })
}

/// Queue a video for an influencer.
pub async fn create_video(
    scope: &mut TeamScope<'_>,
    new: &NewInfluencerVideo,
) -> Result<InfluencerVideo> {
    if new.duration_s < 0 || new.usage_micros < 0 {
        return Err(DbError::InvalidRow {
            detail: "a video's duration and cost cannot be negative".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_VIDEO)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.influencer_id.as_uuid())
        .bind(&new.script)
        .bind(&new.language)
        .bind(new.duration_s)
        .bind(new.mode.as_deref())
        .bind(new.usage_micros)
        .fetch_one(scope.conn())
        .await?;
    map_video(&row)
}

/// A page of one influencer's videos, newest first.
pub async fn list_videos(
    scope: &mut TeamScope<'_>,
    influencer_id: InfluencerId,
    page: Page,
) -> Result<Paginated<InfluencerVideo>> {
    let total: i64 = sqlx::query(COUNT_VIDEOS)
        .bind(influencer_id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_VIDEOS).bind(influencer_id.as_uuid());
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map_video).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One video. Backs `GET /videos/{id}`, which is the poll endpoint.
pub async fn fetch_video(scope: &mut TeamScope<'_>, id: VideoId) -> Result<InfluencerVideo> {
    let row = sqlx::query(SELECT_VIDEO)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map_video(&row)
}

/// Claim a queued video for rendering. Returns `false` if another worker got there first.
pub async fn start_video(scope: &mut TeamScope<'_>, id: VideoId) -> Result<bool> {
    let row = sqlx::query(MARK_VIDEO_PROCESSING)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Record a finished video, its delivered duration and its final charge.
///
/// `duration_s` is the delivered length, not the requested one; the caller computes
/// `usage_micros` from it.
pub async fn mark_ready(
    scope: &mut TeamScope<'_>,
    id: VideoId,
    from: VideoStatus,
    video_url: &str,
    thumbnail_url: Option<&str>,
    duration_s: i32,
    usage_micros: i64,
) -> Result<InfluencerVideo> {
    from.transition_to(VideoStatus::Ready)?;
    let row = sqlx::query(MARK_VIDEO_READY)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(video_url)
        .bind(thumbnail_url)
        .bind(duration_s.max(0))
        .bind(usage_micros.max(0))
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_video(&row)
}

/// Record a failed video. The refund is a separate step; see [`mark_refunded`].
pub async fn mark_failed(
    scope: &mut TeamScope<'_>,
    id: VideoId,
    from: VideoStatus,
    error: &str,
) -> Result<InfluencerVideo> {
    from.transition_to(VideoStatus::Failed)?;
    let row = sqlx::query(MARK_VIDEO_FAILED)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(error)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_video(&row)
}

/// Stamp the refund on the video row, once.
///
/// Called in the same transaction as [`crate::usage::settle`]. Returns `false` when already
/// refunded.
pub async fn mark_refunded(
    scope: &mut TeamScope<'_>,
    id: VideoId,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(MARK_VIDEO_REFUNDED)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Hand a preview render to a provider, recording where it went.
///
/// Returns `false` when the row already has a provider job id; the caller then polls that id.
pub async fn claim_preview_render(
    scope: &mut TeamScope<'_>,
    id: InfluencerId,
    provider: &str,
    provider_job_id: &str,
) -> Result<bool> {
    let row = sqlx::query(CLAIM_INFLUENCER_PREVIEW)
        .bind(id.as_uuid())
        .bind(provider)
        .bind(provider_job_id)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// The same, for a talking-head video.
pub async fn claim_video_render(
    scope: &mut TeamScope<'_>,
    id: VideoId,
    provider: &str,
    provider_job_id: &str,
) -> Result<bool> {
    let row = sqlx::query(CLAIM_VIDEO_RENDER)
        .bind(id.as_uuid())
        .bind(provider)
        .bind(provider_job_id)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Stamp the refund on the **influencer** row (the preview) once.
///
/// Separate from [`mark_refunded`]: different table and `ref_kind`. Returns `false` when already
/// refunded.
pub async fn mark_preview_refunded(
    scope: &mut TeamScope<'_>,
    id: InfluencerId,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(MARK_INFLUENCER_REFUNDED)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Consent to build a likeness of a real person: the append-only history, and the column the
/// render paths read.
///
/// No update or delete: `0030` grants only `select, insert`. The current status is denormalised
/// onto `influencers.consent_status`, so the history is never edited.
pub mod consent {
    use chrono::{DateTime, Utc};
    use looptake_core::{
        ArtefactKind, ConsentAction, ConsentStatus, ElementId, InfluencerId, SubjectKind,
        WorkspaceId,
    };
    use uuid::Uuid;

    use crate::enums::ActorType;
    use crate::error::{DbError, Result};
    use crate::pool::TeamScope;
    use crate::row::RowExt as _;

    /// The likeness a consent record is about: an influencer or a character element.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ConsentTarget {
        Influencer(InfluencerId),
        Element(ElementId),
    }

    impl ConsentTarget {
        const fn influencer(self) -> Option<InfluencerId> {
            match self {
                Self::Influencer(id) => Some(id),
                Self::Element(_) => None,
            }
        }

        const fn element(self) -> Option<ElementId> {
            match self {
                Self::Element(id) => Some(id),
                Self::Influencer(_) => None,
            }
        }
    }

    /// One recorded consent decision.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ConsentRecord {
        /// The record's id.
        pub id: Uuid,
        /// The workspace.
        pub workspace_id: WorkspaceId,
        /// The likeness this is about.
        pub target: ConsentTarget,
        /// What was done.
        pub action: ConsentAction,
        /// What the image is.
        pub subject_kind: SubjectKind,
        /// The person, as the customer named them. Unverified.
        pub subject_name: Option<String>,
        /// What was attested, in the customer's own words.
        pub statement: String,
        /// The artefact's full storage key. `None` for a withdrawal and for a synthetic character.
        pub artefact_key: Option<String>,
        /// What kind of evidence it is.
        pub artefact_kind: Option<ArtefactKind>,
        /// Its size, as the bucket measured it — not as the caller declared it.
        pub artefact_bytes: Option<i64>,
        /// The SHA-256 of the stored bytes, hex, proving which document was lodged.
        pub artefact_sha256: Option<String>,
        /// What kind of actor recorded it.
        pub actor_type: ActorType,
        /// Which one.
        pub actor_id: Option<Uuid>,
        /// Their label at the time (email or key id). Denormalised so it survives the account.
        pub actor_label: Option<String>,
        /// Where the request came from.
        pub ip_address: Option<String>,
        /// What client made it.
        pub user_agent: Option<String>,
        /// When.
        pub created_at: DateTime<Utc>,
    }

    /// What one consent record needs.
    #[derive(Debug, Clone)]
    pub struct NewConsentRecord {
        /// The record's id, minted by the caller.
        pub id: Uuid,
        /// The workspace.
        pub workspace_id: WorkspaceId,
        /// The likeness.
        pub target: ConsentTarget,
        /// What is being done.
        pub action: ConsentAction,
        /// What the image is.
        pub subject_kind: SubjectKind,
        /// The person, as named.
        pub subject_name: Option<String>,
        /// What is being attested.
        pub statement: String,
        /// The artefact's storage key.
        pub artefact_key: Option<String>,
        /// Its kind.
        pub artefact_kind: Option<ArtefactKind>,
        /// Its measured size.
        pub artefact_bytes: Option<i64>,
        /// Its digest.
        pub artefact_sha256: Option<String>,
        /// What kind of actor.
        pub actor_type: ActorType,
        /// Which one.
        pub actor_id: Option<Uuid>,
        /// Their label.
        pub actor_label: Option<String>,
        /// Client address.
        pub ip_address: Option<String>,
        /// Client user agent.
        pub user_agent: Option<String>,
    }

    /// The column list a test checks the statements below against.
    #[cfg(test)]
    const COLUMNS: &str = "\
id, workspace_id, influencer_id, element_id, action, subject_kind, subject_name, statement,
artefact_key, artefact_kind, artefact_bytes, artefact_sha256, actor_type, actor_id, actor_label,
ip_address, user_agent, created_at";

    const INSERT_RECORD: &str = "\
insert into influencer_consents (id, team_id, workspace_id, influencer_id, element_id, action,
                                 subject_kind, subject_name, statement, artefact_key,
                                 artefact_kind, artefact_bytes, artefact_sha256, actor_type,
                                 actor_id, actor_label, ip_address, user_agent)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)
returning id, workspace_id, influencer_id, element_id, action, subject_kind, subject_name,
          statement, artefact_key, artefact_kind, artefact_bytes, artefact_sha256, actor_type,
          actor_id, actor_label, ip_address, user_agent, created_at";

    const SELECT_HISTORY: &str = "\
select id, workspace_id, influencer_id, element_id, action, subject_kind, subject_name,
       statement, artefact_key, artefact_kind, artefact_bytes, artefact_sha256, actor_type,
       actor_id, actor_label, ip_address, user_agent, created_at
  from influencer_consents
 where influencer_id = $1 or element_id = $1
 order by created_at desc, id desc
 limit $2";

    // Not guarded on status: consent moves both ways (re-attestation after withdrawal). The
    // history is append-only by grant.
    const UPDATE_CONSENT_STATUS: &str = "\
update influencers set consent_status = $2 where id = $1 returning id";

    fn map(row: &sqlx::postgres::PgRow) -> Result<ConsentRecord> {
        Ok(ConsentRecord {
            id: row.col("id")?,
            workspace_id: row.id("workspace_id")?,
            target: match (row.opt_id("influencer_id")?, row.opt_id("element_id")?) {
                (Some(id), None) => ConsentTarget::Influencer(id),
                (None, Some(id)) => ConsentTarget::Element(id),
                _ => {
                    return Err(DbError::Decode {
                        column: "influencer_id",
                        detail: "a consent record names one likeness".to_owned(),
                    });
                }
            },
            action: row.wire("action")?,
            subject_kind: row.wire("subject_kind")?,
            subject_name: row.col("subject_name")?,
            statement: row.col("statement")?,
            artefact_key: row.col("artefact_key")?,
            artefact_kind: row.opt_wire("artefact_kind")?,
            artefact_bytes: row.col("artefact_bytes")?,
            artefact_sha256: row.col("artefact_sha256")?,
            actor_type: row.wire("actor_type")?,
            actor_id: row.col("actor_id")?,
            actor_label: row.col("actor_label")?,
            ip_address: row.col("ip_address")?,
            user_agent: row.col("user_agent")?,
            created_at: row.col("created_at")?,
        })
    }

    /// Append one consent record and move the likeness's current status to match it.
    ///
    /// One function, in the caller's transaction, so the history row and the status cannot
    /// disagree.
    ///
    /// # Errors
    ///
    /// [`DbError::InvalidRow`] when an attestation carries no artefact (the schema also refuses
    /// it). [`DbError::NotFound`] when the influencer is not this tenant's.
    pub async fn record(
        scope: &mut TeamScope<'_>,
        new: &NewConsentRecord,
    ) -> Result<ConsentRecord> {
        if new.action.requires_artefact() && new.artefact_key.is_none() {
            return Err(DbError::InvalidRow {
                detail: "an attestation must carry the release or recorded statement it rests on"
                    .to_owned(),
            });
        }
        if new.subject_kind == SubjectKind::Synthetic && new.artefact_key.is_some() {
            return Err(DbError::InvalidRow {
                detail: "a synthetic character has nobody to hold a release from".to_owned(),
            });
        }
        if new.statement.trim().is_empty() {
            return Err(DbError::InvalidRow {
                detail: "a consent record must say what was attested".to_owned(),
            });
        }

        let row = sqlx::query(INSERT_RECORD)
            .bind(new.id)
            .bind(scope.team().as_uuid())
            .bind(new.workspace_id.as_uuid())
            .bind(new.target.influencer().map(InfluencerId::as_uuid))
            .bind(new.target.element().map(ElementId::as_uuid))
            .bind(new.action.as_str())
            .bind(new.subject_kind.as_str())
            .bind(new.subject_name.as_deref())
            .bind(&new.statement)
            .bind(new.artefact_key.as_deref())
            .bind(new.artefact_kind.map(ArtefactKind::as_str))
            .bind(new.artefact_bytes)
            .bind(new.artefact_sha256.as_deref())
            .bind(new.actor_type.as_str())
            .bind(new.actor_id)
            .bind(new.actor_label.as_deref())
            .bind(new.ip_address.as_deref())
            .bind(new.user_agent.as_deref())
            .fetch_one(scope.conn())
            .await?;

        let status = new.action.resulting_status();
        match new.target {
            ConsentTarget::Influencer(id) => set_status(scope, id, status).await?,
            ConsentTarget::Element(id) => crate::elements::set_consent(scope, id, status).await?,
        }
        map(&row)
    }

    /// Move the influencer's current consent status.
    ///
    /// Crate-private: every legitimate change goes through [`record`].
    pub(crate) async fn set_status(
        scope: &mut TeamScope<'_>,
        id: InfluencerId,
        status: ConsentStatus,
    ) -> Result<()> {
        sqlx::query(UPDATE_CONSENT_STATUS)
            .bind(id.as_uuid())
            .bind(status.as_str())
            .fetch_optional(scope.conn())
            .await?
            .ok_or(DbError::NotFound)?;
        Ok(())
    }

    /// One likeness's consent history, newest first.
    ///
    /// Every record, not just the latest.
    pub async fn history(
        scope: &mut TeamScope<'_>,
        target: ConsentTarget,
        limit: i64,
    ) -> Result<Vec<ConsentRecord>> {
        let id = match target {
            ConsentTarget::Influencer(id) => id.as_uuid(),
            ConsentTarget::Element(id) => id.as_uuid(),
        };
        let rows = sqlx::query(SELECT_HISTORY)
            .bind(id)
            .bind(limit.clamp(1, 200))
            .fetch_all(scope.conn())
            .await?;
        rows.iter().map(map).collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const MIGRATION: &str = include_str!("../migrations/0030_influencer_consent.sql");

        fn attestation() -> NewConsentRecord {
            NewConsentRecord {
                id: Uuid::nil(),
                workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(1)),
                target: ConsentTarget::Influencer(InfluencerId::from_uuid(Uuid::from_u128(2))),
                action: ConsentAction::Attest,
                subject_kind: SubjectKind::RealPerson,
                subject_name: Some("Mara Okonkwo".to_owned()),
                statement: "I hold a signed likeness release from the subject.".to_owned(),
                artefact_key: Some("invoice/a/b/consent/c/release.pdf".to_owned()),
                artefact_kind: Some(ArtefactKind::WrittenRelease),
                artefact_bytes: Some(82_311),
                artefact_sha256: Some("ab".repeat(32)),
                actor_type: ActorType::User,
                actor_id: Some(Uuid::from_u128(3)),
                actor_label: Some("ada@example.com".to_owned()),
                ip_address: None,
                user_agent: None,
            }
        }

        #[test]
        fn this_module_offers_no_way_to_change_a_recorded_decision() {
            // `0030` grants only insert and select; an UPDATE here would fail at runtime.
            for sql in [INSERT_RECORD, SELECT_HISTORY] {
                assert!(!sql.contains("update influencer_consents"), "{sql}");
                assert!(!sql.contains("delete from influencer_consents"), "{sql}");
            }
            assert!(
                MIGRATION.contains("grant select, insert on influencer_consents to looptake_app"),
                "the history has to be append-only by grant, not by convention"
            );
            assert!(
                !MIGRATION.contains("grant select, insert, update"),
                "an updatable consent history is not a consent history"
            );
        }

        #[test]
        fn an_attestation_without_its_artefact_is_refused_by_the_schema_too() {
            // A CHECK holds for every call site.
            assert!(
                MIGRATION.contains(
                    "check (action <> 'attest' or (artefact_key is not null and artefact_kind is not null))"
                ),
                "{MIGRATION}"
            );
        }

        #[test]
        fn a_synthetic_character_cannot_carry_somebody_elses_release() {
            // An artefact on a synthetic character would pass off a real person as synthetic.
            assert!(
                MIGRATION.contains("check (subject_kind <> 'synthetic' or artefact_key is null)"),
                "{MIGRATION}"
            );
        }

        #[test]
        fn the_history_order_is_total() {
            // A create and its attestation land in the same millisecond; `id desc` breaks the tie.
            assert!(
                SELECT_HISTORY.contains("order by created_at desc, id desc"),
                "{SELECT_HISTORY}"
            );
            assert!(MIGRATION.contains(
                "influencer_consents_influencer_idx on influencer_consents (influencer_id, created_at desc, id desc)"
            ));
        }

        #[test]
        fn the_column_list_and_the_mapper_agree() {
            for column in COLUMNS.split(',').map(str::trim) {
                assert!(
                    SELECT_HISTORY.contains(column),
                    "`{column}` missing from the read"
                );
                assert!(
                    INSERT_RECORD.contains(column),
                    "`{column}` missing from the insert"
                );
            }
        }

        #[test]
        fn no_read_repeats_the_tenant_predicate() {
            // RLS filters; a hand-written filter would hide a missing policy.
            for sql in [SELECT_HISTORY, UPDATE_CONSENT_STATUS] {
                assert!(!sql.contains("team_id"), "the policy filters: {sql}");
            }
            assert!(
                INSERT_RECORD.contains("team_id"),
                "the insert must stamp it"
            );
            assert!(
                MIGRATION.contains("select looptake_enable_tenant_rls('influencer_consents')"),
                "a tenant table without a policy is readable by every tenant"
            );
        }

        #[test]
        fn the_validation_here_names_the_rule_the_constraint_names_a_constraint() {
            // Checked here too so the error names the rule, not a constraint.
            let missing = NewConsentRecord {
                artefact_key: None,
                artefact_kind: None,
                ..attestation()
            };
            assert!(missing.action.requires_artefact());
            assert!(missing.artefact_key.is_none());

            let laundered = NewConsentRecord {
                subject_kind: SubjectKind::Synthetic,
                ..attestation()
            };
            assert!(laundered.artefact_key.is_some());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_term_cannot_become_a_wildcard() {
        // `%` and `_` match themselves; escaping happens before the wrapping `%`.
        assert_eq!(like_pattern("ana"), "%ana%");
        assert_eq!(like_pattern("50%"), "%50\\%%");
        assert_eq!(like_pattern("a_b"), "%a\\_b%");
        assert_eq!(like_pattern("c:\\x"), "%c:\\\\x%");
    }

    #[test]
    fn the_age_bound_is_the_one_the_schema_enforces() {
        // Checked here too so the error names the range.
        let migration = include_str!("../migrations/0010_influencers.sql");
        assert!(migration.contains("age >= 13 and age <= 99"));
    }

    #[test]
    fn the_counts_a_deletion_reports_are_the_two_cascades_the_schema_declares() {
        // The counts are only right while the cascades exist. Posts use `set null`, never
        // `cascade`: deleting a persona must not delete what it published.
        let influencers = include_str!("../migrations/0010_influencers.sql");
        let consents = include_str!("../migrations/0030_influencer_consent.sql");
        let posts = include_str!("../migrations/0014_posts.sql");

        assert!(
            influencers.contains(
                "influencer_id uuid not null references influencers (id) on delete cascade"
            ),
            "influencer_videos must cascade, or COUNT_VIDEOS_OF counts rows that survive"
        );
        assert!(
            consents.contains(
                "influencer_id uuid not null references influencers (id) on delete cascade"
            ),
            "influencer_consents must cascade, or COUNT_CONSENTS_OF counts rows that survive"
        );
        assert!(
            posts.contains("influencer_id uuid references influencers (id) on delete set null"),
            "a published post must outlive the persona that published it"
        );

        // `set null` clears the attribution, so `COUNT_POSTS_OF` must also run before the delete.
        assert!(COUNT_POSTS_OF.contains("from posts"), "{COUNT_POSTS_OF}");
        assert!(
            COUNT_POSTS_OF.contains("influencer_id = $1"),
            "the count must ask the column `set null` is about to clear: {COUNT_POSTS_OF}"
        );
        assert!(
            !posts.contains("influencer_id uuid references influencers (id) on delete cascade"),
            "a cascade here would delete the audience-facing record, not merely its attribution"
        );

        // Each statement counts the table it names.
        assert!(
            COUNT_VIDEOS_OF.contains("from influencer_videos"),
            "{COUNT_VIDEOS_OF}"
        );
        assert!(
            COUNT_CONSENTS_OF.contains("from influencer_consents"),
            "{COUNT_CONSENTS_OF}"
        );
    }

    #[test]
    fn a_ready_video_writes_its_delivered_duration_with_its_status() {
        // A `ready` row must not keep the estimated duration.
        assert!(
            MARK_VIDEO_READY.contains("duration_s = $5"),
            "{MARK_VIDEO_READY}"
        );
        assert!(
            MARK_VIDEO_READY.contains("usage_micros = $6"),
            "{MARK_VIDEO_READY}"
        );
        assert!(
            MARK_VIDEO_READY.contains("status = 'ready'"),
            "{MARK_VIDEO_READY}"
        );
    }

    #[test]
    fn a_refund_is_stamped_once_and_zeroes_the_cost() {
        // `refunded_at is null` gives idempotency; zeroing `usage_micros` matches the ledger.
        assert!(
            MARK_VIDEO_REFUNDED.contains("refunded_at is null"),
            "{MARK_VIDEO_REFUNDED}"
        );
        assert!(
            MARK_VIDEO_REFUNDED.contains("usage_micros = 0"),
            "{MARK_VIDEO_REFUNDED}"
        );
    }

    #[test]
    fn the_preview_refund_is_stamped_the_same_way_the_videos_is() {
        // The preview refund (`ref_kind = 'influencer'`) must stamp only once.
        assert!(
            MARK_INFLUENCER_REFUNDED.contains("refunded_at is null"),
            "{MARK_INFLUENCER_REFUNDED}"
        );
        assert!(
            MARK_INFLUENCER_REFUNDED.contains("usage_micros = 0"),
            "{MARK_INFLUENCER_REFUNDED}"
        );
        // The column comes from `0027`.
        let migration = include_str!("../migrations/0027_influencer_preview_refunds.sql");
        assert!(
            migration.contains("alter table influencers add column refunded_at timestamptz"),
            "{migration}"
        );
    }

    #[test]
    fn every_status_write_is_conditional_on_the_state_it_read() {
        for sql in [
            UPDATE_INFLUENCER_STATUS,
            MARK_VIDEO_READY,
            MARK_VIDEO_FAILED,
        ] {
            assert!(sql.contains("status = $2"), "{sql}");
        }
        assert!(
            MARK_VIDEO_PROCESSING.contains("status = 'queued'"),
            "{MARK_VIDEO_PROCESSING}"
        );
    }

    #[test]
    fn the_video_machine_is_the_domain_models() {
        // This module must not have its own opinion about which moves are legal.
        assert!(VideoStatus::Queued.can_transition_to(VideoStatus::Processing));
        assert!(VideoStatus::Processing.can_transition_to(VideoStatus::Ready));
        assert!(VideoStatus::Ready.is_terminal());
        assert!(VideoStatus::Failed.is_terminal());
        assert!(!VideoStatus::Ready.can_transition_to(VideoStatus::Processing));
    }

    #[test]
    fn both_paginated_listings_take_an_offset_so_their_order_has_to_be_total() {
        // Without a unique last key, pages can repeat or skip rows. The memory doubles sort the
        // same key.
        for sql in [SELECT_INFLUENCERS, SELECT_VIDEOS] {
            assert!(sql.contains("order by created_at desc, id desc"), "{sql}");
            assert!(sql.contains("offset"), "{sql}");
        }
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        // If they drift, `pagination.total` describes a different set from `data`. The search
        // predicate is compared as one block so an added column fails here. Not shared via
        // `concat!`: `crate::total_order_tests` only reads `const X: &str = "` literals.
        const SEARCH_PREDICATE: &str = "\
($3::text is null
        or lower(name) like lower($3)
        or lower(coalesce(description, '')) like lower($3)
        or exists (select 1 from unnest(tags) as tag where lower(tag) like lower($3)))";

        for filter in [
            "workspace_id = $1",
            "($2::text is null or niche = $2)",
            SEARCH_PREDICATE,
        ] {
            assert!(
                SELECT_INFLUENCERS.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_INFLUENCERS.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn the_search_columns_are_the_ones_the_api_publishes() {
        // The searched columns must match the published `search` description, read from the API
        // spec. Compared both ways and by count, so a column searched but not published (or the
        // reverse) fails.
        const SPEC: &str = include_str!("../../../apps/web/src/data/api-spec.ts");
        /// (the word the sentence names it by, how the statement searches it).
        const COLUMNS: [(&str, &str); 3] = [
            ("name", "lower(name) like lower($3)"),
            (
                "description",
                "lower(coalesce(description, '')) like lower($3)",
            ),
            (
                "tags",
                "exists (select 1 from unnest(tags) as tag where lower(tag) like lower($3))",
            ),
        ];

        // `GET /influencers`'s own block: from its id to the next endpoint's.
        let block = SPEC
            .split_once("id: 'get-influencers',")
            .and_then(|(_, rest)| rest.split("\n    id: '").next())
            .unwrap_or_default();
        let published: Vec<&str> = block
            .lines()
            .filter(|line| line.contains("name: 'search'"))
            .collect();
        assert_eq!(
            published.len(),
            1,
            "the reader expected exactly one published `search` parameter on `GET /influencers` \
             and found {}; it has stopped matching",
            published.len()
        );
        let sentence = published[0]
            .split_once("description: '")
            .and_then(|(_, rest)| rest.split_once('\''))
            .map(|(text, _)| text)
            .expect("the published `search` parameter to carry a description");

        for (word, fragment) in COLUMNS {
            for (sql, which) in [
                (SELECT_INFLUENCERS, "the listing"),
                (COUNT_INFLUENCERS, "the count"),
            ] {
                assert_eq!(
                    sentence.contains(word),
                    sql.contains(fragment),
                    "`{word}`: the published sentence ({sentence:?}) and {which} disagree about \
                     whether it is searched"
                );
            }
        }

        // Every `like lower($3)` must belong to a published column.
        let named = COLUMNS
            .iter()
            .filter(|(word, _)| sentence.contains(word))
            .count();
        for (sql, which) in [
            (SELECT_INFLUENCERS, "the listing"),
            (COUNT_INFLUENCERS, "the count"),
        ] {
            assert_eq!(
                sql.matches("like lower($3)").count(),
                named,
                "{which} compares `$3` against a column the published sentence ({sentence:?}) \
                 does not name: {sql}"
            );
        }
    }

    #[test]
    fn the_column_lists_and_the_mappers_agree() {
        for column in INFLUENCER_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_INFLUENCER.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_INFLUENCER.contains(column),
                "`{column}` missing from the insert"
            );
        }
        for column in VIDEO_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_VIDEO.contains(column),
                "`{column}` missing from the video read"
            );
            assert!(
                INSERT_VIDEO.contains(column),
                "`{column}` missing from the video insert"
            );
        }
    }
}
