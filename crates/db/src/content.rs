//! Renderable content, and the Studio jobs that produce it.
//!
//! `content_hash` (`Deck::content_hash()`) is the render cache key. It is not unique: two teams may
//! render identical decks and each owns its output. `0041` requires `usage_micros = 0` on a hashed
//! row, so a cache hit could save CPU but never usage. The media list is a JSON array because the
//! publish path reads it whole. Studio renders keep their validated request verbatim so a retry
//! replays exactly what was paid for.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use looptake_core::{
    ContentId, Deck, Format, GenerationId, InfluencerId, RenderStatus, WorkspaceId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::enums::UnknownValue;
use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// One finished file attached to a content row.
///
/// `camelCase` because this is stored as `jsonb` and returned to the API unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    /// `image`, `video` or `audio`.
    pub kind: String,
    /// Where the file is.
    pub url: String,
    /// Pixel width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Pixel height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Length in milliseconds, for video and audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// For a poster cut from the video: the instant of the video it shows, in milliseconds.
    ///
    /// Publish sends it as the cover ([`Content::cover_ms`]), so the post's cover is the poster
    /// and not the platform's pick: a stat video's first frame reads "0". Absent on anything
    /// else, and on a row written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_ms: Option<u32>,
}

/// The fourteen Content Studio endpoints, as the URL spells them.
///
/// Stored as the URL segment, so a request path and a log line read the same. `0013` keeps
/// `kind` as free text, so a new endpoint needs no migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StudioKind {
    /// Swap the presenter in an existing clip.
    CharacterSwap,
    /// Green screen, shot as if on a phone.
    GreenScreenMobile,
    /// Clone a video's structure with new content.
    CloneVideo,
    /// A presenter to camera.
    TalkingHead,
    /// A presenter to camera over a green screen.
    TalkingHeadGreenScreen,
    /// Two-sided question and answer.
    Interview,
    /// A presenter holding the product.
    ProductSpokesperson,
    /// Four clips in a 2x2 grid.
    GridVideo,
    /// A numbered list.
    Listicle,
    /// Questions answered to camera.
    AskMeAnything,
    /// A countdown.
    Ranking,
    /// Two clips side by side.
    SplitScreen,
    /// A fade-in title sequence.
    FadeInVideo,
    /// A hook followed by a demo.
    HookDemo,
}

impl StudioKind {
    /// Every kind, in the order the API reference lists them.
    pub const ALL: &'static [Self] = &[
        Self::CharacterSwap,
        Self::GreenScreenMobile,
        Self::CloneVideo,
        Self::TalkingHead,
        Self::TalkingHeadGreenScreen,
        Self::Interview,
        Self::ProductSpokesperson,
        Self::GridVideo,
        Self::Listicle,
        Self::AskMeAnything,
        Self::Ranking,
        Self::SplitScreen,
        Self::FadeInVideo,
        Self::HookDemo,
    ];

    /// The URL segment, which is also the stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CharacterSwap => "character-swap",
            Self::GreenScreenMobile => "green-screen-mobile",
            Self::CloneVideo => "clone-video",
            Self::TalkingHead => "talking-head",
            Self::TalkingHeadGreenScreen => "talking-head-green-screen",
            Self::Interview => "interview",
            Self::ProductSpokesperson => "product-spokesperson",
            Self::GridVideo => "grid-video",
            Self::Listicle => "listicle",
            Self::AskMeAnything => "ask-me-anything",
            Self::Ranking => "ranking",
            Self::SplitScreen => "split-screen",
            Self::FadeInVideo => "fade-in-video",
            Self::HookDemo => "hook-demo",
        }
    }

    /// The format the finished content is filed under.
    ///
    /// Not one-to-one: both talking-head kinds produce [`Format::TalkingHead`]. The format is what
    /// the video is; the Studio kind is how it was asked for.
    #[must_use]
    pub const fn format(self) -> Format {
        match self {
            Self::CharacterSwap => Format::CharacterSwap,
            Self::GreenScreenMobile => Format::GreenScreenMobile,
            Self::CloneVideo => Format::CloneVideo,
            Self::TalkingHead | Self::TalkingHeadGreenScreen => Format::TalkingHead,
            Self::Interview => Format::Interview,
            Self::ProductSpokesperson => Format::ProductSpokesperson,
            Self::GridVideo => Format::Grid2x2,
            Self::Listicle => Format::Listicle,
            Self::AskMeAnything => Format::AskMeAnything,
            Self::Ranking => Format::Ranking,
            Self::SplitScreen => Format::SplitScreen,
            Self::FadeInVideo => Format::FadeIn,
            Self::HookDemo => Format::HookDemo,
        }
    }
}

impl fmt::Display for StudioKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for StudioKind {
    type Err = UnknownValue;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == s)
            .ok_or(UnknownValue {
                vocabulary: "StudioKind",
                value: s.chars().take(64).collect(),
            })
    }
}

/// A content row as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    /// The content's id. Minted before the render so the storage key can be built from it.
    pub id: ContentId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The suggestion this came from, when it came from one.
    pub generation_id: Option<GenerationId>,
    /// Which of the eighteen formats.
    pub format: Format,
    /// The render blueprint. `None` until a Studio provider returns media.
    pub deck: Option<Deck>,
    /// Where the render is.
    pub render_status: RenderStatus,
    /// The finished files.
    pub media: Vec<MediaAsset>,
    /// The primary output.
    pub output_url: Option<String>,
    /// Its poster frame.
    pub thumbnail_url: Option<String>,
    /// The durable object key for the output.
    pub storage_key: Option<String>,
    /// Length of the finished video.
    pub duration_ms: Option<i32>,
    /// `Deck::content_hash()`. The render cache key; see the module docs.
    pub content_hash: Option<String>,
    /// What this render reserved, in micro-USD.
    pub usage_micros: i64,
    /// When the automatic refund ran.
    pub refunded_at: Option<DateTime<Utc>>,
    /// When the render finished.
    pub rendered_at: Option<DateTime<Utc>>,
    /// Why it failed.
    pub last_error: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Content {
    /// The two measurements a platform's pre-flight checks a video against.
    ///
    /// Seconds rounded **up** from milliseconds, and the ratio off the deck. Rounding up refuses a
    /// 900 001 ms render before publish instead of after.
    ///
    /// Shared by the worker's `publish_plan` and `POST /posts/preview`, so a preview never clears a
    /// video the publisher then refuses.
    #[must_use]
    pub fn publish_measurements(&self) -> (Option<u32>, Option<looptake_core::Ratio>) {
        (
            self.duration_ms
                .map(|ms| u32::try_from(ms.max(0)).unwrap_or(0).div_ceil(1_000)),
            self.deck.as_ref().map(|deck| deck.ratio),
        )
    }

    /// The frame publish asks the platform to use as the cover, in milliseconds.
    ///
    /// The poster's own instant ([`MediaAsset::frame_ms`]), which only a video Looptake rendered
    /// or cut has. `None` for an uploaded video: the platform keeps picking its own frame. Shared
    /// by the worker's `publish_plan` and `POST /posts/preview`, as [`Self::publish_measurements`]
    /// is.
    #[must_use]
    pub fn cover_ms(&self) -> Option<u32> {
        self.media.iter().find_map(|asset| asset.frame_ms)
    }
}

/// What a new content row needs.
#[derive(Debug, Clone)]
pub struct NewContent {
    /// The id the caller minted.
    pub id: ContentId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The suggestion it was accepted from.
    pub generation_id: Option<GenerationId>,
    /// The format.
    pub format: Format,
    /// The render blueprint, when there is one already.
    pub deck: Option<Deck>,
    /// Usage reserved for the render, in micro-USD.
    pub usage_micros: i64,
}

/// A Studio job as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioRender {
    /// The job's id.
    pub id: Uuid,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The content row this job fills in.
    pub content_id: Option<ContentId>,
    /// Which Studio endpoint it came from.
    pub kind: StudioKind,
    /// The validated request body, camelCase as it arrived, replayed verbatim on retry.
    pub request: serde_json::Value,
    /// Where the job is.
    pub status: RenderStatus,
    /// Which provider took it.
    pub provider: Option<String>,
    /// Its id over there, so a stuck job can be chased without guessing.
    pub provider_job_id: Option<String>,
    /// What it cost.
    pub usage_micros: i64,
    /// When it was refunded.
    pub refunded_at: Option<DateTime<Utc>>,
    /// The influencer it features.
    pub influencer_id: Option<InfluencerId>,
    /// The customer's label.
    pub name: Option<String>,
    /// Why it failed.
    pub last_error: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What a new Studio job needs.
#[derive(Debug, Clone)]
pub struct NewStudioRender {
    /// The job's id.
    pub id: Uuid,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The content row it will fill in.
    pub content_id: ContentId,
    /// Which endpoint.
    pub kind: StudioKind,
    /// The validated request body.
    pub request: serde_json::Value,
    /// The influencer, when the endpoint takes one.
    pub influencer_id: Option<InfluencerId>,
    /// The customer's label.
    pub name: Option<String>,
    /// Usage reserved for one Studio render, in micro-USD.
    pub usage_micros: i64,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const CONTENT_COLUMNS: &str = "\
id, workspace_id, generation_id, format, deck, render_status, media, output_url, thumbnail_url,
storage_key, duration_ms, content_hash, usage_micros, refunded_at, rendered_at, last_error,
created_at, updated_at";

const INSERT_CONTENT: &str = "\
insert into content (id, team_id, workspace_id, generation_id, format, deck, content_hash,
                     usage_micros)
values ($1, $2, $3, $4, $5, $6, $7, $8)
returning id, workspace_id, generation_id, format, deck, render_status, media, output_url,
          thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
          rendered_at, last_error, created_at, updated_at";

const SELECT_CONTENT: &str = "\
select id, workspace_id, generation_id, format, deck, render_status, media, output_url,
       thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
       rendered_at, last_error, created_at, updated_at
  from content
 where id = $1";

const SELECT_THUMBNAILS: &str = "\
select id, thumbnail_url from content
 where id = any($1) and thumbnail_url is not null";

// Limited to `ready` and ordered by `created_at`, so the cache lookup finds the oldest
// successful render, not a failed attempt with the same hash.
const SELECT_BY_HASH: &str = "\
select id, workspace_id, generation_id, format, deck, render_status, media, output_url,
       thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
       rendered_at, last_error, created_at, updated_at
  from content
 where content_hash = $1 and render_status = 'ready'
 order by created_at
 limit 1";

// Oldest first, and `id` breaks the tie so the `limit` boundary is deterministic.
// `apps/worker/src/memory.rs` sorts on the same pair.
const SELECT_PENDING: &str = "\
select id, workspace_id, generation_id, format, deck, render_status, media, output_url,
       thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
       rendered_at, last_error, created_at, updated_at
  from content
 where render_status in ('pending', 'rendering')
 order by created_at, id
 limit $1";

const SET_RENDER_STATUS: &str = "\
update content set render_status = $3, last_error = $4
 where id = $1 and render_status = $2
returning id, workspace_id, generation_id, format, deck, render_status, media, output_url,
          thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
          rendered_at, last_error, created_at, updated_at";

// Everything the finished render produced, written with the status in one statement, so no
// `ready` row lacks an `output_url`.
const MARK_READY: &str = "\
update content
   set render_status = 'ready', media = $3, output_url = $4, thumbnail_url = $5, storage_key = $6,
       duration_ms = $7, rendered_at = $8, last_error = null
 where id = $1 and render_status = $2
returning id, workspace_id, generation_id, format, deck, render_status, media, output_url,
          thumbnail_url, storage_key, duration_ms, content_hash, usage_micros, refunded_at,
          rendered_at, last_error, created_at, updated_at";

const MARK_CONTENT_REFUNDED: &str = "\
update content set refunded_at = $2, usage_micros = 0
 where id = $1 and refunded_at is null
returning id";

const UPDATE_CONTENT_DECK: &str =
    "update content set deck = $2, content_hash = $3 where id = $1 returning id";

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const STUDIO_COLUMNS: &str = "\
id, workspace_id, content_id, kind, request, status, provider, provider_job_id, usage_micros,
refunded_at, influencer_id, name, last_error, created_at, updated_at";

const INSERT_STUDIO: &str = "\
insert into studio_renders (id, team_id, workspace_id, content_id, kind, request, influencer_id,
                            name, usage_micros)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
returning id, workspace_id, content_id, kind, request, status, provider, provider_job_id,
          usage_micros, refunded_at, influencer_id, name, last_error, created_at, updated_at";

const SELECT_STUDIO_BY_CONTENT: &str = "\
select id, workspace_id, content_id, kind, request, status, provider, provider_job_id,
       usage_micros, refunded_at, influencer_id, name, last_error, created_at, updated_at
  from studio_renders
 where content_id = $1";

const SELECT_STUDIO_BY_PROVIDER_JOB: &str = "\
select id, workspace_id, content_id, kind, request, status, provider, provider_job_id,
       usage_micros, refunded_at, influencer_id, name, last_error, created_at, updated_at
  from studio_renders
 where provider = $1 and provider_job_id = $2";

const CLAIM_STUDIO: &str = "\
update studio_renders set status = 'rendering', provider = $2, provider_job_id = $3
 where id = $1 and status = 'pending'
returning id";

const SET_STUDIO_STATUS: &str = "\
update studio_renders set status = $3, last_error = $4
 where id = $1 and status = $2
returning id, workspace_id, content_id, kind, request, status, provider, provider_job_id,
          usage_micros, refunded_at, influencer_id, name, last_error, created_at, updated_at";

const MARK_STUDIO_REFUNDED: &str = "\
update studio_renders set refunded_at = $2, usage_micros = 0
 where id = $1 and refunded_at is null
returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<Content> {
    Ok(Content {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        generation_id: row.opt_id("generation_id")?,
        format: row.wire("format")?,
        deck: row.opt_json("deck")?,
        render_status: row.wire("render_status")?,
        media: row.json::<Vec<MediaAsset>>("media")?,
        output_url: row.col("output_url")?,
        thumbnail_url: row.col("thumbnail_url")?,
        storage_key: row.col("storage_key")?,
        duration_ms: row.col("duration_ms")?,
        content_hash: row.col("content_hash")?,
        usage_micros: row.col("usage_micros")?,
        refunded_at: row.col("refunded_at")?,
        rendered_at: row.col("rendered_at")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

fn map_studio(row: &sqlx::postgres::PgRow) -> Result<StudioRender> {
    Ok(StudioRender {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        content_id: row.opt_id("content_id")?,
        kind: row.wire("kind")?,
        request: row.col("request")?,
        status: row.wire("status")?,
        provider: row.col("provider")?,
        provider_job_id: row.col("provider_job_id")?,
        usage_micros: row.col("usage_micros")?,
        refunded_at: row.col("refunded_at")?,
        influencer_id: row.opt_id("influencer_id")?,
        name: row.col("name")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Validate a deck and produce the pair the columns want: the JSON and its hash.
///
/// One function, so the hash is always computed from the value that is stored.
fn encode_deck(deck: Option<&Deck>) -> Result<(Option<serde_json::Value>, Option<String>)> {
    let Some(deck) = deck else {
        return Ok((None, None));
    };
    deck.validate()?;
    let json = serde_json::to_value(deck).map_err(|err| DbError::decode("deck", err))?;
    Ok((Some(json), Some(deck.content_hash())))
}

/// Create a content row, ready to be rendered.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewContent) -> Result<Content> {
    let (deck, hash) = encode_deck(new.deck.as_ref())?;
    let row = sqlx::query(INSERT_CONTENT)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.generation_id.map(GenerationId::as_uuid))
        .bind(new.format.as_str())
        .bind(deck)
        .bind(hash)
        .bind(new.usage_micros.max(0))
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// One content row. Backs `GET /content/{id}`, which is the poll endpoint for every Studio job.
pub async fn fetch(scope: &mut TeamScope<'_>, id: ContentId) -> Result<Content> {
    let row = sqlx::query(SELECT_CONTENT)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// The poster frames of several pieces at once, for a listing. A piece without one is left out.
pub async fn thumbnails(
    scope: &mut TeamScope<'_>,
    ids: &[ContentId],
) -> Result<Vec<(ContentId, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<Uuid> = ids.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query(SELECT_THUMBNAILS)
        .bind(&raw)
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| {
            Ok((
                ContentId::from_uuid(row.col("id")?),
                row.col("thumbnail_url")?,
            ))
        })
        .collect()
}

/// The scoped team's earliest *ready* render of this deck, if it has one.
///
/// The render cache. Restricted to `ready`, so a failed attempt is never served as a hit.
///
/// Has no caller on purpose. The hash does not cover the render scale or the bytes behind a deck's
/// URLs, and sharing one `storage_key` between rows breaks the `crates/storage` sweep invariant that
/// no two content rows name one object. A hit would save only CPU.
pub async fn find_by_hash(scope: &mut TeamScope<'_>, hash: &str) -> Result<Option<Content>> {
    let row = sqlx::query(SELECT_BY_HASH)
        .bind(hash)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Content of the scoped team that still needs work, oldest first.
///
/// Scoped, because `content` has forced row-level security. See [`crate::jobs`].
///
/// For the reconciliation in `apps/worker/src/jobs/reconcile.rs`: `looptake_reclaim_expired_jobs`
/// (`0019`) can bury an expired lease and leave the row `pending` or `rendering` with nothing queued.
/// Both states are read; the caller re-queues under a dedupe key.
pub async fn pending(scope: &mut TeamScope<'_>, limit: i64) -> Result<Vec<Content>> {
    let rows = sqlx::query(SELECT_PENDING)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Move a render between states, without touching its output.
pub async fn set_render_status(
    scope: &mut TeamScope<'_>,
    id: ContentId,
    from: RenderStatus,
    to: RenderStatus,
    last_error: Option<&str>,
) -> Result<Content> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_RENDER_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(last_error)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Record a finished render: its files, its output and its status, in one statement.
///
/// A `ready` row with no `output_url` would fail at publish with a misleading error.
pub async fn mark_ready(
    scope: &mut TeamScope<'_>,
    id: ContentId,
    from: RenderStatus,
    media: &[MediaAsset],
    output_url: &str,
    thumbnail_url: Option<&str>,
    storage_key: Option<&str>,
    duration_ms: Option<i32>,
    at: DateTime<Utc>,
) -> Result<Content> {
    from.transition_to(RenderStatus::Ready)?;
    let media_json = serde_json::to_value(media).map_err(|err| DbError::decode("media", err))?;

    let row = sqlx::query(MARK_READY)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(media_json)
        .bind(output_url)
        .bind(thumbnail_url)
        .bind(storage_key)
        .bind(duration_ms)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Record a failed render.
pub async fn mark_failed(
    scope: &mut TeamScope<'_>,
    id: ContentId,
    from: RenderStatus,
    error: &str,
) -> Result<Content> {
    set_render_status(scope, id, from, RenderStatus::Failed, Some(error)).await
}

/// Stamp the refund on the content row, once.
///
/// Called in the same transaction as [`crate::usage::settle`], so the row and the ledger cannot
/// disagree about whether the money came back. `false` means it had already been refunded.
pub async fn mark_refunded(
    scope: &mut TeamScope<'_>,
    id: ContentId,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(MARK_CONTENT_REFUNDED)
        .bind(id.as_uuid())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Attach a deck to a content row, recomputing its cache key with it.
///
/// One statement for both columns, for [`encode_deck`]'s reason.
///
/// Not the Studio write-back: a Studio render produces files, not a deck. Putting a deck on a Studio
/// row would let a re-queued render overwrite the provider's video and expose it to
/// [`find_by_hash`]. Has no caller; an edited deck is a new content row.
pub async fn set_deck(
    scope: &mut TeamScope<'_>,
    id: ContentId,
    deck: Option<&Deck>,
) -> Result<bool> {
    let (json, hash) = encode_deck(deck)?;
    let row = sqlx::query(UPDATE_CONTENT_DECK)
        .bind(id.as_uuid())
        .bind(json)
        .bind(hash)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Record a Studio job.
pub async fn create_studio_render(
    scope: &mut TeamScope<'_>,
    new: &NewStudioRender,
) -> Result<StudioRender> {
    let row = sqlx::query(INSERT_STUDIO)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.content_id.as_uuid())
        .bind(new.kind.as_str())
        .bind(&new.request)
        .bind(new.influencer_id.map(InfluencerId::as_uuid))
        .bind(new.name.as_deref())
        .bind(new.usage_micros.max(0))
        .fetch_one(scope.conn())
        .await?;
    map_studio(&row)
}

/// The Studio job that produced a content row.
pub async fn find_studio_render(
    scope: &mut TeamScope<'_>,
    content_id: ContentId,
) -> Result<Option<StudioRender>> {
    let row = sqlx::query(SELECT_STUDIO_BY_CONTENT)
        .bind(content_id.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map_studio).transpose()
}

/// The Studio job a provider's callback is about.
///
/// `(provider, provider_job_id)` is uniquely indexed in `0013`, so a webhook that arrives twice
/// resolves to the same row.
///
/// Has no caller: the video provider contract is submit, poll and cancel, with no callback. The
/// worker polls instead.
pub async fn find_studio_by_provider_job(
    scope: &mut TeamScope<'_>,
    provider: &str,
    provider_job_id: &str,
) -> Result<Option<StudioRender>> {
    let row = sqlx::query(SELECT_STUDIO_BY_PROVIDER_JOB)
        .bind(provider)
        .bind(provider_job_id)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map_studio).transpose()
}

/// Hand a pending Studio job to a provider, recording where it went.
///
/// Returns `false` when the job is no longer pending, so a retried worker stops instead of
/// paying the provider twice.
pub async fn claim_studio_render(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    provider: &str,
    provider_job_id: &str,
) -> Result<bool> {
    let row = sqlx::query(CLAIM_STUDIO)
        .bind(id)
        .bind(provider)
        .bind(provider_job_id)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Move a Studio job between states.
pub async fn set_studio_status(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    from: RenderStatus,
    to: RenderStatus,
    last_error: Option<&str>,
) -> Result<StudioRender> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_STUDIO_STATUS)
        .bind(id)
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(last_error)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_studio(&row)
}

/// Stamp the refund on a Studio job, once.
pub async fn mark_studio_refunded(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(MARK_STUDIO_REFUNDED)
        .bind(id)
        .bind(at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Ratio;

    #[test]
    fn every_studio_kind_has_a_distinct_url_segment() {
        // These are URL segments; two variants sharing one would make an endpoint unroutable.
        let mut seen: Vec<&str> = StudioKind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(
            seen.len(),
            14,
            "the API reference documents fourteen Studio endpoints"
        );
        seen.sort_unstable();
        let unique = {
            let mut copy = seen.clone();
            copy.dedup();
            copy
        };
        assert_eq!(
            unique.len(),
            seen.len(),
            "two Studio kinds share a URL segment"
        );
    }

    #[test]
    fn studio_kinds_round_trip_and_reject_what_they_do_not_know() {
        for kind in StudioKind::ALL {
            assert_eq!(&StudioKind::from_str(kind.as_str()).expect("parses"), kind);
        }
        let err = StudioKind::from_str("teleport-video").expect_err("must reject");
        assert_eq!(err.vocabulary, "StudioKind");
    }

    #[test]
    fn two_studio_kinds_deliberately_share_one_format() {
        // Two ways to ask for the same kind of video map to one format.
        assert_eq!(StudioKind::TalkingHead.format(), Format::TalkingHead);
        assert_eq!(
            StudioKind::TalkingHeadGreenScreen.format(),
            Format::TalkingHead
        );
        assert_eq!(StudioKind::GridVideo.format(), Format::Grid2x2);
        assert_eq!(StudioKind::FadeInVideo.format(), Format::FadeIn);
    }

    #[test]
    fn every_studio_format_is_one_the_content_check_accepts() {
        // The `format` column has a CHECK; an unknown format would fail the INSERT after usage was
        // reserved.
        let migration = include_str!("../migrations/0013_content.sql");
        for kind in StudioKind::ALL {
            assert!(
                migration.contains(&format!("'{}'", kind.format().as_str())),
                "{kind} maps to a format the content CHECK refuses"
            );
        }
    }

    #[test]
    fn the_deck_and_its_hash_are_computed_together() {
        // Computed together so a row never holds a hash of a different deck.
        let deck = Deck::new(Ratio::R9x16, 8_000, 30);
        let (json, hash) = encode_deck(Some(&deck)).expect("valid deck");
        assert_eq!(hash.as_deref(), Some(deck.content_hash().as_str()));
        let back: Deck = serde_json::from_value(json.expect("json")).expect("round trip");
        assert_eq!(back.content_hash(), deck.content_hash());

        let (none_json, none_hash) = encode_deck(None).expect("no deck is fine");
        assert!(none_json.is_none() && none_hash.is_none());
    }

    #[test]
    fn the_cache_lookup_only_returns_a_render_that_finished() {
        // A failed attempt carries the same hash and must never be served as a hit.
        assert!(
            SELECT_BY_HASH.contains("render_status = 'ready'"),
            "{SELECT_BY_HASH}"
        );
        assert!(
            SELECT_BY_HASH.contains("order by created_at"),
            "{SELECT_BY_HASH}"
        );
    }

    #[test]
    fn a_row_that_carries_a_cache_key_carries_no_charge() {
        // `0041` enforces that a repeat render of an identical deck uses nothing. Asserted as text
        // because no test here runs a database.
        let migration = include_str!("../migrations/0041_hashed_render_is_free.sql");
        assert!(
            migration.contains("check (content_hash is null or credits_spent = 0)"),
            "0130 renamed the column; the constraint follows it: {migration}"
        );
        assert!(
            include_str!("../migrations/0130_plans_and_usage.sql")
                .contains("alter table content rename column credits_spent to usage_micros"),
            "{migration}"
        );
        // Named, so `DbError::InvalidRow` can report which rule refused.
        assert!(
            migration.contains("constraint content_hashed_render_is_free"),
            "{migration}"
        );
        // `set_deck` recomputes the hash without reading `usage_micros`, so the constraint must be on
        // the column.
        assert!(
            !UPDATE_CONTENT_DECK.contains("usage_micros"),
            "{UPDATE_CONTENT_DECK}"
        );
    }

    #[test]
    fn the_hash_index_is_per_team_and_is_not_unique() {
        // A unique index would make the second team's identical deck a conflict.
        let migration = include_str!("../migrations/0013_content.sql");
        assert!(migration.contains("content_hash_idx on content (team_id, content_hash)"));
        assert!(!migration.contains("unique index content_hash_idx"));
    }

    #[test]
    fn a_finished_render_writes_its_output_with_its_status() {
        for fragment in [
            "render_status = 'ready'",
            "media = $3",
            "output_url = $4",
            "rendered_at = $8",
        ] {
            assert!(
                MARK_READY.contains(fragment),
                "{fragment} missing from {MARK_READY}"
            );
        }
        assert!(
            MARK_READY.contains("render_status = $2"),
            "guarded on the state it read"
        );
    }

    #[test]
    fn claiming_a_studio_job_is_conditional_on_it_being_unclaimed() {
        // Two workers submitting the same job would pay the provider twice.
        assert!(
            CLAIM_STUDIO.contains("status = 'pending'"),
            "{CLAIM_STUDIO}"
        );
        let migration = include_str!("../migrations/0013_content.sql");
        assert!(migration.contains(
            "studio_renders_provider_job_key on studio_renders (provider, provider_job_id)"
        ));
    }

    #[test]
    fn a_refund_is_stamped_once_and_zeroes_the_cost() {
        for sql in [MARK_CONTENT_REFUNDED, MARK_STUDIO_REFUNDED] {
            assert!(sql.contains("refunded_at is null"), "{sql}");
            assert!(sql.contains("usage_micros = 0"), "{sql}");
        }
    }

    #[test]
    fn a_media_list_round_trips_through_its_column() {
        // The publish path reads this list whole; camelCase because it is returned unchanged.
        let media = vec![MediaAsset {
            kind: "video".to_owned(),
            url: "https://cdn.example/1.mp4".to_owned(),
            width: Some(1080),
            height: Some(1920),
            duration_ms: Some(8_000),
            frame_ms: None,
        }];
        let value = serde_json::to_value(&media).expect("encode");
        assert!(value.to_string().contains("durationMs"), "{value}");
        let back: Vec<MediaAsset> = serde_json::from_value(value).expect("decode");
        assert_eq!(back, media);
    }

    fn rendered(media: Vec<MediaAsset>) -> Content {
        let at = DateTime::<Utc>::default();
        Content {
            id: ContentId::from_uuid(Uuid::from_u128(1)),
            workspace_id: WorkspaceId::from_uuid(Uuid::from_u128(2)),
            generation_id: None,
            format: Format::StatVideo,
            deck: None,
            render_status: RenderStatus::Ready,
            media,
            output_url: Some("v.mp4".to_owned()),
            thumbnail_url: Some("p.png".to_owned()),
            storage_key: Some("k".to_owned()),
            duration_ms: Some(8_000),
            content_hash: None,
            usage_micros: 0,
            refunded_at: None,
            rendered_at: Some(at),
            last_error: None,
            created_at: at,
            updated_at: at,
        }
    }

    #[test]
    fn the_cover_is_the_posters_instant_and_an_upload_has_none() {
        let asset = |kind: &str, url: &str, frame_ms: Option<u32>| MediaAsset {
            kind: kind.to_owned(),
            url: url.to_owned(),
            width: Some(1080),
            height: Some(1920),
            duration_ms: None,
            frame_ms,
        };
        let render = rendered(vec![
            asset("video", "v.mp4", None),
            asset("image", "p.png", Some(816)),
        ]);
        assert_eq!(render.cover_ms(), Some(816));
        // An uploaded video and its cover image: nothing says where in the video the cover is.
        let upload = rendered(vec![
            asset("video", "v.mp4", None),
            asset("image", "p.png", None),
        ]);
        assert_eq!(upload.cover_ms(), None);
    }

    #[test]
    fn a_poster_keeps_its_instant_and_an_older_row_reads_without_one() {
        // `media` is `jsonb`: a row written before `frameMs` must still decode, and a list
        // without it must encode as it did.
        let old = serde_json::json!([
            {"kind": "video", "url": "v.mp4", "durationMs": 8000},
            {"kind": "image", "url": "p.png", "width": 1080, "height": 1920}
        ]);
        let media: Vec<MediaAsset> = serde_json::from_value(old.clone()).expect("an old row");
        assert!(media.iter().all(|asset| asset.frame_ms.is_none()));
        assert_eq!(serde_json::to_value(&media).expect("encode"), old);

        let mut poster = media[1].clone();
        poster.frame_ms = Some(816);
        assert_eq!(
            serde_json::to_value(&poster).expect("encode")["frameMs"],
            serde_json::json!(816)
        );
    }

    #[test]
    fn the_column_lists_and_the_mappers_agree() {
        for column in CONTENT_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_CONTENT.contains(column),
                "`{column}` missing from the content read"
            );
            assert!(
                INSERT_CONTENT.contains(column),
                "`{column}` missing from the content insert"
            );
        }
        for column in STUDIO_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_STUDIO_BY_CONTENT.contains(column),
                "`{column}` missing from the studio read"
            );
            assert!(
                INSERT_STUDIO.contains(column),
                "`{column}` missing from the studio insert"
            );
        }
    }
}
