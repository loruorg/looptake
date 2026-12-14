//! Posts, their per-account targets, and the short links that tie them to revenue.
//!
//! A post's status is derived from its target rows by [`derive_status`], so one failed account
//! makes it `partial`. Retrying moves `partial -> publishing` and touches only targets not yet
//! `posted`, so successful targets never double-post. Targets reference accounts with
//! `on delete restrict`: accounts are disconnected by status, never removed. A target's `platform`
//! is always `vicevox` (`0117`), so the row types leave it out.

use chrono::{DateTime, Utc};
use looptake_core::{
    AccountId, AutomationId, ContentId, InfluencerId, PostId, PostStatus, RenderStatus, WorkspaceId,
};
use uuid::Uuid;

use crate::enums::{OwnerType, ScheduleKind};
use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A post as stored, without its targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    /// The post's id.
    pub id: PostId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The content it publishes.
    pub content_id: Option<ContentId>,
    /// Where the post is.
    pub status: PostStatus,
    /// Mirrored from the content row, because `GET /posts` returns it on every item.
    pub render_status: RenderStatus,
    /// Now, or at a time.
    pub schedule_kind: ScheduleKind,
    /// The instant, in UTC.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// The zone the instant was chosen in, so "9am" stays 9am across clock changes.
    pub timezone: String,
    /// The platform body.
    pub caption: String,
    /// Tags.
    pub hashtags: Vec<String>,
    /// Brand or influencer.
    pub owner_type: OwnerType,
    /// The influencer, when there is one.
    pub influencer_id: Option<InfluencerId>,
    /// The automation that scheduled it.
    pub automation_id: Option<AutomationId>,
    /// The `Idempotency-Key` it was created under, for audit. Retry safety lives in
    /// `idempotency_keys`.
    pub idempotency_key: Option<String>,
    /// Whether a human still has to agree before this may publish.
    ///
    /// `None` means no approval was demanded, not "not yet approved". Posts created before the
    /// workspace switch was turned on carry `None` and publish as before.
    pub approval_status: Option<looptake_core::ApprovalStatus>,
    /// The external review link this post was put out for, when it was.
    pub approval_batch_id: Option<Uuid>,
    /// The signed-in reviewer who decided. `None` for an external reviewer; then
    /// [`Post::approval_note`] carries the batch's recipient label.
    pub approval_decided_by: Option<looptake_core::UserId>,
    /// When the decision was made.
    pub approval_decided_at: Option<DateTime<Utc>>,
    /// The reviewer's reason. Customer-visible.
    pub approval_note: Option<String>,
    /// Whether the credential that created this post could reach `ViceVox`.
    ///
    /// The approval path reads it to queue a fresh publisher without a credential in hand, so a
    /// post made with an `lt_test_` key never publishes for real. `false` for posts before `0035`.
    pub sandbox: bool,
    /// What the account holder stated about this video, for the networks that ask.
    ///
    /// Stored because the request body is gone by the time a publisher runs. Every field is
    /// three-valued; `None` is *not stated*. `made_for_kids` is `Some(false)` on rows before
    /// `0036`, the value that was sent for them then.
    pub declarations: looptake_core::Declarations,
    /// When every target finished.
    pub published_at: Option<DateTime<Utc>>,
    /// Why it failed.
    pub last_error: Option<String>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Post {
    /// Whether this post falls in the `from`/`to` window, matching `SELECT_POSTS`.
    ///
    /// Places a post by `coalesce(scheduled_time, created_at)`; both bounds are inclusive.
    /// `SELECT_FOR_AUTOMATION` has no date filter, so its callers apply this in Rust.
    #[must_use]
    pub fn in_window(&self, from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> bool {
        let at = self.scheduled_time.unwrap_or(self.created_at);
        from.is_none_or(|bound| at >= bound) && to.is_none_or(|bound| at <= bound)
    }
}

/// One `ViceVox` account a post goes to, with its own result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostTarget {
    /// The target row's id.
    pub id: Uuid,
    /// The post.
    pub post_id: PostId,
    /// The account that publishes.
    pub account_id: AccountId,
    /// This target's own status, which is not the post's.
    pub status: PostStatus,
    /// The network's id for the published post, or `ViceVox`'s action id while it publishes.
    pub platform_post_id: Option<String>,
    /// Its public URL.
    pub post_url: Option<String>,
    /// The publish error, verbatim.
    pub last_error: Option<String>,
    /// The words and settings this target gets instead of the post's, where a customer wrote them.
    ///
    /// Nullable columns (`0045`, `0116`); null means inherit. Read through
    /// [`looptake_core::CopyOverride`], the one place the fallback is written.
    pub copy: looptake_core::CopyOverride,
    /// Views at the last snapshot. `bigint` because a viral video overflows an `integer`.
    pub views: i64,
    /// Likes at the last snapshot.
    pub likes: i64,
    /// Comments at the last snapshot.
    pub comments: i64,
    /// Shares at the last snapshot.
    pub shares: i64,
    /// Saves at the last snapshot.
    pub saves: i64,
    /// When the snapshot was taken.
    pub analytics_fetched_at: Option<DateTime<Utc>>,
    /// When this target went live.
    pub published_at: Option<DateTime<Utc>>,
}

/// A post and its targets, which is what every read of a post actually means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostWithTargets {
    /// The post.
    pub post: Post,
    /// Its per-account results, in a stable order.
    pub targets: Vec<PostTarget>,
}

/// What a new post needs.
#[derive(Debug, Clone)]
pub struct NewPost {
    /// The id the caller minted.
    pub id: PostId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The content to publish.
    pub content_id: Option<ContentId>,
    /// Now, or at a time.
    pub schedule_kind: ScheduleKind,
    /// The instant, required when `schedule_kind` is `scheduled`.
    pub scheduled_time: Option<DateTime<Utc>>,
    /// Whether the customer is saving this unfinished (`0047`).
    ///
    /// Not a third [`ScheduleKind`]: a held draft keeps its schedule, and releasing one with an
    /// instant publishes at that instant. `false` means not held.
    pub held: bool,
    /// The zone the instant was chosen in.
    pub timezone: String,
    /// The platform body.
    pub caption: String,
    /// Tags.
    pub hashtags: Vec<String>,
    /// Brand or influencer.
    pub owner_type: OwnerType,
    /// The influencer, when `owner_type` says there is one.
    pub influencer_id: Option<InfluencerId>,
    /// The automation that scheduled it.
    pub automation_id: Option<AutomationId>,
    /// The `Idempotency-Key`.
    pub idempotency_key: Option<String>,
    /// Whether this post starts out waiting for a human.
    /// Whether this post starts out waiting for a human.
    ///
    /// Decided by the caller (`apps/api`'s `common::initial_approval`), which knows the workspace
    /// switch and the author's role. `None` when the workspace has not turned approval on.
    pub approval_status: Option<looptake_core::ApprovalStatus>,
    /// What the account holder stated about this video.
    ///
    /// A field, not a parameter like `sandbox`: the default,
    /// [`looptake_core::Declarations::default`], is silence, a statement nobody made.
    pub declarations: looptake_core::Declarations,
    /// Which accounts to publish to.
    pub targets: Vec<NewPostTarget>,
}

/// One account a new post should reach.
#[derive(Debug, Clone)]
pub struct NewPostTarget {
    /// The target row's id.
    pub id: Uuid,
    /// The account.
    pub account_id: AccountId,
    /// This target's own words and settings, where the caller supplied them. The caller checks
    /// them against the limits of the account's network while the customer is still present.
    pub copy: looptake_core::CopyOverride,
}

/// Which approval states a listing was asked for (`GET /posts?approval=`).
///
/// `None` is a real value: posts nobody was asked about (null `approval_status`). The absence of
/// the filter is `Option::None` around this type. There is no `approved`: the filter serves the
/// review queue, which holds only open states ([`looptake_core::ApprovalStatus::is_open`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalFilter {
    /// Waiting on a human.
    Pending,
    /// Refused, and re-openable.
    Rejected,
    /// Nobody was asked.
    None,
}

impl ApprovalFilter {
    /// The wire spelling, which is also what the statement binds.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Rejected => "rejected",
            Self::None => "none",
        }
    }

    /// Parse the query-string value. `None` for anything else, which the caller turns into a 400.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "rejected" => Some(Self::Rejected),
            "none" => Some(Self::None),
            _ => Option::None,
        }
    }

    /// Whether a stored approval state is one this filter asked for.
    ///
    /// The Rust half of the predicate `SELECT_POSTS` runs in SQL, for the in-memory store and the
    /// automation-scan path.
    #[must_use]
    pub fn matches(self, state: Option<looptake_core::ApprovalStatus>) -> bool {
        match self {
            Self::Pending => state == Some(looptake_core::ApprovalStatus::Pending),
            Self::Rejected => state == Some(looptake_core::ApprovalStatus::Rejected),
            Self::None => state.is_none(),
        }
    }
}

/// The state a post is created in, from what the customer said about it.
///
/// `held` decides *whether* the post may go out; `schedule_kind` decides *when*. A held draft
/// keeps its schedule. Otherwise `scheduled` when there is an instant, else `queued`. The hold
/// must be stated by the caller: starting everything held and moving it later would hide a due
/// post from the publisher. A pure function so it is testable without a database and so the
/// in-memory double calls it rather than copying it.
#[must_use]
pub const fn initial_status(held: bool, schedule_kind: ScheduleKind) -> PostStatus {
    if held {
        PostStatus::Draft
    } else if schedule_kind.requires_time() {
        PostStatus::Scheduled
    } else {
        PostStatus::Queued
    }
}

/// The status a post lands in when [`reschedule`] gives it an instant.
///
/// `None` means leave the status alone: a `scheduled` post only changes its instant, and a held
/// `draft` stays held, because giving a draft a date must not publish unfinished work.
/// [`release`] stops holding it, and it then publishes at the instant this one set.
///
/// A pure function so it is exhaustively tested without a database, and so the in-memory double
/// calls it rather than copying it. [`initial_status`] and [`released_status`] do the same.
#[must_use]
pub const fn rescheduled_status(current: PostStatus) -> Option<PostStatus> {
    match current {
        PostStatus::Queued => Some(PostStatus::Scheduled),
        _ => None,
    }
}

/// Derive a post's status from its targets'.
///
/// The one definition of `partial`, so the worker and the API cannot disagree. A pure function so
/// it is testable without a database. A post with no targets is `failed`: it reached nobody.
#[must_use]
pub fn derive_status(targets: &[PostTarget]) -> PostStatus {
    if targets.is_empty() {
        return PostStatus::Failed;
    }
    // `cancelled` targets are neither failures nor successes: judge the post on the rest.
    let live: Vec<&PostTarget> = targets
        .iter()
        .filter(|t| t.status != PostStatus::Cancelled)
        .collect();
    if live.is_empty() {
        return PostStatus::Cancelled;
    }
    // Every live target held means the customer is still writing it. `release` moves all held
    // targets at once, so a mixed set cannot occur; if it did, it answers `publishing`.
    if live.iter().all(|t| t.status.is_held()) {
        return PostStatus::Draft;
    }
    if live.iter().any(|t| {
        matches!(
            t.status,
            PostStatus::Publishing | PostStatus::Scheduled | PostStatus::Queued | PostStatus::Draft
        )
    }) {
        return PostStatus::Publishing;
    }
    let posted = live
        .iter()
        .filter(|t| t.status == PostStatus::Posted)
        .count();
    if posted == live.len() {
        PostStatus::Posted
    } else if posted == 0 {
        PostStatus::Failed
    } else {
        PostStatus::Partial
    }
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const POST_COLUMNS: &str = "\
id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time, timezone,
caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key, approval_status,
approval_batch_id, approval_decided_by, approval_decided_at, approval_note, sandbox,
made_for_kids, branded_content, brand_organic,
ai_generated, contains_synthetic_media,
published_at, last_error, created_at, updated_at";

const INSERT_POST: &str = "\
insert into posts (id, team_id, workspace_id, content_id, status, schedule_kind, scheduled_time,
                   timezone, caption, hashtags, owner_type, influencer_id, automation_id,
                   idempotency_key, approval_status, sandbox, made_for_kids, branded_content,
                   brand_organic, ai_generated, contains_synthetic_media)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19,
        $20, $21)
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// `$5` is the approval filter. A `case` rather than an `or`, because `none` must never reach the
// column comparison: the check constraint forbids `approval_status = 'none'`.
//
// `pending` uses `posts_awaiting_approval_idx` (`0032`). `rejected` has no index on purpose: it is
// a small, transient set, and an index would cost every write.
//
// `$6` is the influencer axis: after a subject withdraws consent, it lists the posts published as
// that likeness. No index: it is a residual on a scan anchored by `workspace_id`, and runs rarely.
const SELECT_POSTS: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where workspace_id = $1
   and ($2::text is null or status = $2)
   and ($3::timestamptz is null or coalesce(scheduled_time, created_at) >= $3)
   and ($4::timestamptz is null or coalesce(scheduled_time, created_at) <= $4)
   and ($5::text is null
        or case when $5 = 'none' then approval_status is null else approval_status = $5 end)
   and ($6::uuid is null or influencer_id = $6)
 order by coalesce(scheduled_time, created_at) desc, id desc
 limit $7 offset $8";

const COUNT_POSTS: &str = "\
select count(*) from posts
 where workspace_id = $1
   and ($2::text is null or status = $2)
   and ($3::timestamptz is null or coalesce(scheduled_time, created_at) >= $3)
   and ($4::timestamptz is null or coalesce(scheduled_time, created_at) <= $4)
   and ($5::text is null
        or case when $5 = 'none' then approval_status is null else approval_status = $5 end)
   and ($6::uuid is null or influencer_id = $6)";

// The calendar is a window, not a page: a page size would hide the last days of a busy month.
// `$4` bounds a request for a decade.
const SELECT_CALENDAR: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where workspace_id = $1
   and scheduled_time >= $2
   and scheduled_time <= $3
   and status <> 'cancelled'
 order by scheduled_time
 limit $4";

const SELECT_FOR_AUTOMATION: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where automation_id = $1
 order by scheduled_time nulls last, id
 limit $2 offset $3";

const COUNT_FOR_AUTOMATION: &str = "select count(*) from posts where automation_id = $1";

const SELECT_POST: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where id = $1";

// The publisher's due-work query. `status = 'scheduled'` is the predicate of `posts_due_idx`.
//
// A post of a paused automation (`0044`) is not due: the customer stopped the schedule, and
// otherwise the sweep would re-queue a publisher that refuses it, every fifteen minutes. `not
// exists` rather than a join, so a post with no automation is untouched.
const SELECT_DUE: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where status = 'scheduled' and scheduled_time <= $1
   and not exists (select 1 from automations a
                    where a.id = posts.automation_id and a.status = 'paused')
 order by scheduled_time, id
 limit $2";

const SET_POST_STATUS: &str = "\
update posts set status = $3, last_error = $4, published_at = coalesce($5, published_at)
 where id = $1 and status = $2
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// The approval decision, as a compare-and-set on the approval status: `$2` is the state the caller
// believes the row is in. Two concurrent reviewers get one decision, not a race.
//
// The post's own status is not touched: a rejected post stays `scheduled` and never publishes,
// so it stays visible in the calendar with its reason.
//
// The note takes two parameters: `$7` says whether the caller said anything about the note, `$6`
// what they said. One nullable parameter cannot tell "write NULL" from "keep", and the note is the
// only record of a refusal reason. See [`NoteUpdate`].
//
// [`NO_TARGET_HAS_STARTED`] is here as in [`CANCEL_POST`] and [`RESCHEDULE`]: `posts.status`
// reads `scheduled` during a platform round trip, so without it a reject could succeed on a post
// already going out. It refuses both directions. [`REOPEN_APPROVAL`] does not carry it, because
// its callers ([`reschedule`], [`edit_post`]) already checked it in the same transaction.
const SET_APPROVAL: &str = "\
update posts
   set approval_status = $3,
       approval_decided_by = $4,
       approval_decided_at = $5,
       approval_note = case when $7::boolean then $6::text else approval_note end
 where id = $1 and approval_status = $2
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// Attach a set of posts to a review batch.
//
// Only rows that are `pending` and in no batch yet, as `and` clauses so a concurrent decision
// cannot slip between check and write. `$2` (workspace) is required: RLS keys on `team_id` only,
// so without it a link could attach posts from another workspace of the same team.
const ATTACH_TO_BATCH: &str = "\
update posts set approval_batch_id = $3
 where id = any($1)
   and workspace_id = $2
   and approval_status = 'pending'
   and approval_batch_id is null
returning id";

const SELECT_BATCH_POSTS: &str = "\
select id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
       timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
       approval_status, approval_batch_id, approval_decided_by, approval_decided_at, approval_note,
       sandbox, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       published_at, last_error, created_at, updated_at
  from posts
 where approval_batch_id = $1
 order by scheduled_time nulls last, id";

// How many posts each of a workspace's review links covers, in one round trip. No `limit`: the
// result is already bounded by the number of batches.
const COUNT_BY_BATCH: &str = "\
select approval_batch_id, count(*) as count
  from posts
 where workspace_id = $1 and approval_batch_id is not null
 group by approval_batch_id";

const SET_RENDER_STATUS: &str = "update posts set render_status = $2 where id = $1 returning id";

// The move. Guarded by status and by [`NO_TARGET_HAS_STARTED`], so a post already in flight
// matches no row. `status` is not written here; a needed transition goes through [`set_status`].
// `coalesce($3, timezone)`: an absent zone keeps the stored one, so "9am" keeps its meaning.
//
// The guard asks `post_targets`, not `posts.status`: the publisher claims targets
// (`claim_target`), and `posts.status` is only refreshed after the whole target loop, so the post
// row reads `scheduled` during the platform round trip. Without this, a move or cancel could
// answer 200 for a post already going out. [`CLAIM_TARGET`] holds the other half of the invariant.
#[cfg(test)]
const NO_TARGET_HAS_STARTED: &str = "\
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))";

// Orders the API's writers against the publisher's claim.
//
// [`EDIT_TEXT`] writes `posts` and reads `post_targets`; [`CLAIM_TARGET`] does the reverse. At READ
// COMMITTED nothing orders them, so both could succeed and publish replaced text, a cancelled post
// or a moved one. A separate statement because a statement's snapshot is taken before it blocks
// (see `accounts::LOCK_TEAM`). Every writer takes it first, on the post row: `posts` before
// `post_targets` everywhere, so no deadlock. Returns a row so callers can tell "locked" from
// "no such post".
const LOCK_POST: &str = "select id from posts where id = $1 for update";

const RESCHEDULE: &str = "\
update posts
   set scheduled_time = $2, timezone = coalesce($3, timezone), schedule_kind = 'scheduled'
 where id = $1 and status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// The words, under the same guard as the time. Editing in place keeps the id, so approvals,
// attribution links and integrations stay valid.
//
// An edit that lands while a publisher holds the target would publish text the customer believes
// they replaced. `coalesce` on both columns: absent is not empty (they are `not null`, and empty
// values still clear them). Neither `status` nor `scheduled_time` is written.
const EDIT_TEXT: &str = "\
update posts
   set caption = coalesce($2, caption), hashtags = coalesce($3, hashtags)
 where id = $1 and status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// The target words (`0045`), under the same guard as the post's own.
//
// Written to every target of the post: `perPlatform.vicevox` is one override for all of them.
// Assigned, not `coalesce`d, because null here means inherit, and clearing an override must be
// expressible. The guard repeats [`NO_TARGET_HAS_STARTED`] byte for byte (a test compares it), so
// safety does not depend on call order.
const EDIT_TARGET_TEXT: &str = "\
update post_targets
   set caption = $2, hashtags = $3, title = $4, visibility = $5, destination = $6
 where post_id = $1
   and exists (select 1 from posts
                where posts.id = post_targets.post_id
                  and posts.status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled')))
returning id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
          hashtags, title, visibility, destination, views, likes, comments, shares, saves,
          analytics_fetched_at, published_at";

// The five declarations of the account holder, under the same guard as the words.
//
// Lets a customer correct a declaration without deleting the post. Assigned, not `coalesce`d:
// the columns are nullable and null means "not stated", so withdrawing an answer must be
// expressible. The caller sends the whole object or none of it, as `PATCH /automations/{id}` does.
// The guard repeats [`NO_TARGET_HAS_STARTED`] so safety does not depend on call order.
const EDIT_DECLARATIONS: &str = "\
update posts
   set made_for_kids = $2, branded_content = $3, brand_organic = $4,
       ai_generated = $5, contains_synthetic_media = $6
 where id = $1 and status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// Reopens approval after a move or an edit. A compare-and-set on `approval_status = 'approved'`, so
// a concurrent reject wins or loses cleanly. `$2` is [`reopened_note`] or [`edited_note`].
//
// The decider is cleared: nobody decided the new slot or words. `posts_approval_decided_has_time`
// (`0032`) exempts `pending` from a decision time. The note is replaced so an old approval note
// does not read as a decision that still stands.
const REOPEN_APPROVAL: &str = "\
update posts
   set approval_status = 'pending', approval_decided_by = null, approval_decided_at = null,
       approval_note = $2
 where id = $1 and approval_status = 'approved'
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// Cancelling one post. See [`NO_TARGET_HAS_STARTED`] for the target predicate. Accepts `draft`,
// `queued` and `scheduled`.
const CANCEL_POST: &str = "\
update posts set status = 'cancelled'
 where id = $1 and status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, workspace_id, content_id, status, render_status, schedule_kind, scheduled_time,
          timezone, caption, hashtags, owner_type, influencer_id, automation_id, idempotency_key,
          approval_status, approval_batch_id, approval_decided_by, approval_decided_at,
          approval_note, sandbox, made_for_kids, branded_content, brand_organic,
          ai_generated, contains_synthetic_media,
          published_at, last_error, created_at, updated_at";

// The targets of a post being cancelled, moved with it, so `derive_status` and the screen agree.
// Safe as one statement because the guard above means no target has started.
const CANCEL_POST_TARGETS: &str = "\
update post_targets set status = 'cancelled'
 where post_id = $1 and status in ('draft', 'queued', 'scheduled')";

// The targets of a draft being released, moved with it (`0047`).
//
// `create_in` writes the post's status onto every target, so a held draft's targets read `draft`.
// Left behind, `CLAIM_TARGET` would never claim them and `derive_status` would report `draft`.
//
// `$2` because a release lands on `scheduled` with an instant or `queued` without; [`release`]
// passes the same value to both statements. Safe as one statement: nothing may claim a held
// post's targets.
const RELEASE_POST_TARGETS: &str = "\
update post_targets set status = $2
 where post_id = $1 and status = 'draft'";

const CANCEL_AUTOMATION_POSTS: &str = "\
update posts set status = 'cancelled'
 where automation_id = $1 and status in ('draft', 'queued', 'scheduled')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id";

// Move a held automation's remaining calendar forward by the length of the hold.
//
// Every waiting post moves by the same interval, so the cadence is kept and no held slots burst
// at once on resume; `slot + (now - paused_at) >= now` for every slot at or after the pause.
//
// Predicates: `status = 'scheduled'` (published posts keep their instant);
// [`NO_TARGET_HAS_STARTED`] (never move a post being uploaded); and the automation is still
// paused, so a resume that lost its race rolls this back. The interval is in seconds.
// `returning` gives the posts whose queued publisher must be re-armed.
const SHIFT_AUTOMATION_POSTS: &str = "\
update posts
   set scheduled_time = scheduled_time + make_interval(secs => $2)
 where automation_id = $1 and status = 'scheduled' and scheduled_time is not null
   and exists (select 1 from automations a
                where a.id = posts.automation_id and a.status = 'paused')
   and not exists (select 1 from post_targets t
                    where t.post_id = posts.id
                      and t.status not in ('draft', 'queued', 'scheduled'))
returning id, scheduled_time";

// The automation half of [`CANCEL_POST_TARGETS`], and the same argument.
const CANCEL_AUTOMATION_POST_TARGETS: &str = "\
update post_targets set status = 'cancelled'
 where post_id = any($1) and status in ('draft', 'queued', 'scheduled')";

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const TARGET_COLUMNS: &str = "\
id, post_id, account_id, status, platform_post_id, post_url, last_error, caption, hashtags, title,
visibility, destination, views, likes, comments, shares, saves, analytics_fetched_at, published_at";

const INSERT_TARGET: &str = "\
insert into post_targets (id, team_id, post_id, account_id, platform, status, caption, hashtags,
                          title, visibility, destination)
values ($1, $2, $3, $4, 'vicevox', $5, $6, $7, $8, $9, $10)
returning id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
          hashtags, title, visibility, destination, views, likes, comments, shares, saves,
          analytics_fetched_at, published_at";

const SELECT_TARGETS: &str = "\
select id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
       hashtags, title, visibility, destination, views, likes, comments, shares, saves,
       analytics_fetched_at, published_at
  from post_targets
 where post_id = $1
 order by id";

const SELECT_TARGETS_FOR_POSTS: &str = "\
select id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
       hashtags, title, visibility, destination, views, likes, comments, shares, saves,
       analytics_fetched_at, published_at
  from post_targets
 where post_id = any($1)
 order by post_id, id";

// The publisher's half of [`NO_TARGET_HAS_STARTED`]: claiming a target is when a post stops being
// cancellable, so the claim itself refuses every write that must stop a send. A caller-side check
// on a plan read earlier would leave a gap.
//
//   * `p.status not in ('cancelled', 'draft')`: cancelled, or a held draft (`0047`). A negative,
//     because a resumed job legally finds the post `publishing` or `partial`.
//   * `p.scheduled_time <= $3`: not rescheduled into the future.
//   * `p.caption = $4 and p.hashtags = $5`: the words were not edited since the plan was read.
//     Compares content rather than a revision counter nobody has to remember to bump. False
//     refusals (edit-and-revert) are safe: the attempt defers and re-reads.
//   * `caption`, `hashtags`, `title`, `visibility`, `destination` on `post_targets`: the target
//     words and settings (`0045`, `0116`). `is not distinct from` because null means inherit. The raw columns are compared,
//     not the composed text, which is stricter and avoids a second copy of the fallback.
//   * The automation is not paused (`0044`). Written as `is null or exists(... <> 'paused')` so
//     an invisible automation row fails closed.
//   * The approval is not open: `ApprovalStatus::may_publish` in SQL, held in step by
//     `an_open_approval_is_exactly_what_the_claim_refuses`.
//   * The workspace is not archived. A `join`, so an invisible workspace claims nothing.
//
// The worker's `refuse_*` checks and this statement answer from one place (`hold_reason`). This is
// a compare-and-set in both directions only because every writer takes [`LOCK_POST`] first.
const CLAIM_TARGET: &str = "\
update post_targets
   set status = 'publishing'
 where id = $1 and status = $2
   and exists (select 1 from posts p
                join workspaces w on w.id = p.workspace_id
                where p.id = post_targets.post_id
                  and p.status not in ('cancelled', 'draft')
                  and (p.scheduled_time is null or p.scheduled_time <= $3)
                  and p.caption = $4
                  and p.hashtags = $5
                  and (p.approval_status is null or p.approval_status = 'approved')
                  and w.archived_at is null
                  and (p.automation_id is null
                       or exists (select 1 from automations a
                                   where a.id = p.automation_id and a.status <> 'paused')))
   and caption is not distinct from $6
   and hashtags is not distinct from $7
   and title is not distinct from $8
   and visibility is not distinct from $9
   and destination is not distinct from $10
returning id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
          hashtags, title, visibility, destination, views, likes, comments, shares, saves,
          analytics_fetched_at, published_at";

const SET_TARGET_STATUS: &str = "\
update post_targets
   set status = $3, platform_post_id = coalesce($4, platform_post_id),
       post_url = coalesce($5, post_url), last_error = $6,
       published_at = coalesce($7, published_at)
 where id = $1 and status = $2
returning id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
          hashtags, title, visibility, destination, views, likes, comments, shares, saves,
          analytics_fetched_at, published_at";

// Write `ViceVox`'s handle onto a row that must stay `publishing`.
//
// Separate from `SET_TARGET_STATUS` because no state may transition to itself, so re-asserting
// `publishing` there is an `IllegalTransition`. The guard is in the `where`; this is not a new
// `publishing -> publishing` edge.
const RECORD_TARGET_HANDLE: &str = "\
update post_targets
   set platform_post_id = $2
 where id = $1 and status = 'publishing'
returning id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
          hashtags, title, visibility, destination, views, likes, comments, shares, saves,
          analytics_fetched_at, published_at";

// Counters are replaced, not incremented: the platform returns a running total, and adding it to
// what we already stored would double every figure on the second refresh.
const UPDATE_TARGET_ANALYTICS: &str = "\
update post_targets
   set views = $2, likes = $3, comments = $4, shares = $5, saves = $6, analytics_fetched_at = $7
 where id = $1
returning id";

// `nulls first, id`: never-fetched targets all tie on null, so `id` makes the batch deterministic
// and matches the in-memory doubles.
//
// `platform_post_id is not null` prevents a livelock: the refresher skips a target with no
// platform id without writing `analytics_fetched_at`, so such rows would sort first forever and
// fill every batch.
//
// Only targets whose account is `connected`: an expired or revoked account has no key `ViceVox`
// takes. Its targets come back into the sweep when the account is reconnected.
const SELECT_STALE_ANALYTICS: &str = "\
select id, post_id, account_id, status, platform_post_id, post_url, last_error, caption,
       hashtags, title, visibility, destination, views, likes, comments, shares, saves,
       analytics_fetched_at, published_at
  from post_targets
 where status = 'posted'
   and platform_post_id is not null
   and (analytics_fetched_at is null or analytics_fetched_at < $1)
   and exists (select 1 from social_accounts a
                where a.id = post_targets.account_id and a.status = 'connected')
 order by analytics_fetched_at nulls first, id
 limit $2";

fn map(row: &sqlx::postgres::PgRow) -> Result<Post> {
    Ok(Post {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        content_id: row.opt_id("content_id")?,
        status: row.wire("status")?,
        render_status: row.wire("render_status")?,
        schedule_kind: row.wire("schedule_kind")?,
        scheduled_time: row.col("scheduled_time")?,
        timezone: row.col("timezone")?,
        caption: row.col("caption")?,
        hashtags: row.col("hashtags")?,
        owner_type: row.wire("owner_type")?,
        influencer_id: row.opt_id("influencer_id")?,
        automation_id: row.opt_id("automation_id")?,
        idempotency_key: row.col("idempotency_key")?,
        approval_status: row.opt_wire("approval_status")?,
        approval_batch_id: row.col("approval_batch_id")?,
        approval_decided_by: row.opt_id("approval_decided_by")?,
        approval_decided_at: row.col("approval_decided_at")?,
        approval_note: row.col("approval_note")?,
        sandbox: row.col("sandbox")?,
        declarations: looptake_core::Declarations {
            made_for_kids: row.col("made_for_kids")?,
            branded_content: row.col("branded_content")?,
            brand_organic: row.col("brand_organic")?,
            ai_generated: row.col("ai_generated")?,
            contains_synthetic_media: row.col("contains_synthetic_media")?,
        },
        published_at: row.col("published_at")?,
        last_error: row.col("last_error")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

fn map_target(row: &sqlx::postgres::PgRow) -> Result<PostTarget> {
    Ok(PostTarget {
        id: row.col("id")?,
        post_id: row.id("post_id")?,
        account_id: row.id("account_id")?,
        status: row.wire("status")?,
        platform_post_id: row.col("platform_post_id")?,
        post_url: row.col("post_url")?,
        last_error: row.col("last_error")?,
        copy: looptake_core::CopyOverride {
            caption: row.col("caption")?,
            hashtags: row.col("hashtags")?,
            title: row.col("title")?,
            visibility: row.opt_wire("visibility")?,
            destination: row.col("destination")?,
        },
        views: row.col("views")?,
        likes: row.col("likes")?,
        comments: row.col("comments")?,
        shares: row.col("shares")?,
        saves: row.col("saves")?,
        analytics_fetched_at: row.col("analytics_fetched_at")?,
        published_at: row.col("published_at")?,
    })
}

/// Create a post that publishes to a real audience.
///
/// Passes `sandbox = false`; see [`create_in`]. Open issue: the automation scheduler in
/// `apps/worker/src/postgres.rs` should pass `LaunchPayload.sandbox` through [`create_in`]. Until
/// then, an automation launched with an `lt_test_` key and then approved publishes for real.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewPost) -> Result<PostWithTargets> {
    create_in(scope, new, false).await
}

/// Create a post and its targets in the caller's transaction, for a named audience.
///
/// Both or neither, in one transaction. A scheduled post with no instant is refused here as well
/// as by the CHECK, so the error names the field.
///
/// `sandbox` is a parameter, not a field on [`NewPost`], because it describes the credential, and
/// a forgotten value would mean "publishes for real". The compiler forces every caller to pass it.
pub async fn create_in(
    scope: &mut TeamScope<'_>,
    new: &NewPost,
    sandbox: bool,
) -> Result<PostWithTargets> {
    if new.schedule_kind.requires_time() && new.scheduled_time.is_none() {
        return Err(DbError::InvalidRow {
            detail: "a scheduled post must name the instant it publishes at".to_owned(),
        });
    }
    if new.owner_type.requires_influencer() && new.influencer_id.is_none() {
        return Err(DbError::InvalidRow {
            detail: "an influencer-owned post must name its influencer".to_owned(),
        });
    }
    if new.targets.is_empty() {
        return Err(DbError::InvalidRow {
            detail: "a post must name at least one account to publish to".to_owned(),
        });
    }

    let status = initial_status(new.held, new.schedule_kind);

    let row = sqlx::query(INSERT_POST)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.content_id.map(ContentId::as_uuid))
        .bind(status.as_str())
        .bind(new.schedule_kind.as_str())
        .bind(new.scheduled_time)
        .bind(&new.timezone)
        .bind(&new.caption)
        .bind(&new.hashtags)
        .bind(new.owner_type.as_str())
        .bind(new.influencer_id.map(InfluencerId::as_uuid))
        .bind(new.automation_id.map(AutomationId::as_uuid))
        .bind(new.idempotency_key.as_deref())
        .bind(
            new.approval_status
                .map(looptake_core::ApprovalStatus::as_str),
        )
        .bind(sandbox)
        .bind(new.declarations.made_for_kids)
        .bind(new.declarations.branded_content)
        .bind(new.declarations.brand_organic)
        .bind(new.declarations.ai_generated)
        .bind(new.declarations.contains_synthetic_media)
        .fetch_one(scope.conn())
        .await?;
    let post = map(&row)?;

    let mut targets = Vec::with_capacity(new.targets.len());
    for target in &new.targets {
        let row = sqlx::query(INSERT_TARGET)
            .bind(target.id)
            .bind(scope.team().as_uuid())
            .bind(new.id.as_uuid())
            .bind(target.account_id.as_uuid())
            .bind(status.as_str())
            // Null overrides for the ordinary post; `CopyOverride` falls back to the post's words.
            .bind(target.copy.caption.as_deref())
            .bind(target.copy.hashtags.as_deref())
            .bind(target.copy.title.as_deref())
            .bind(
                target
                    .copy
                    .visibility
                    .map(looptake_core::Visibility::as_str),
            )
            .bind(target.copy.destination.as_deref())
            .fetch_one(scope.conn())
            .await?;
        targets.push(map_target(&row)?);
    }

    Ok(PostWithTargets { post, targets })
}

/// Create a whole file's worth of posts, all of them or none of them.
///
/// `POST /posts/import` calls this once inside one [`TeamScope`] (a transaction), so a file
/// imports fully or not at all. A loop over a store method would commit each row separately.
/// Fixing one bad row and re-uploading is simpler than repairing a half-filled calendar.
///
/// It does not validate beyond [`create_in`]: the caller checks each row against its platforms
/// and reports every rejected row. An empty slice is `Ok(vec![])`; the endpoint refuses an empty
/// file by name.
pub async fn create_many(
    scope: &mut TeamScope<'_>,
    posts: &[NewPost],
    sandbox: bool,
) -> Result<Vec<PostWithTargets>> {
    let mut created = Vec::with_capacity(posts.len());
    for new in posts {
        created.push(create_in(scope, new, sandbox).await?);
    }
    Ok(created)
}

/// A page of posts, filtered by `status`, `approval`, `influencerId`, `from`, `to`.
///
/// Ordered and filtered by `coalesce(scheduled_time, created_at)`, so an unscheduled draft still
/// falls in date filters. `approval` filters in SQL so the review queue is not built client-side.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    status: Option<PostStatus>,
    approval: Option<ApprovalFilter>,
    influencer_id: Option<InfluencerId>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    page: Page,
) -> Result<Paginated<Post>> {
    let total: i64 = sqlx::query(COUNT_POSTS)
        .bind(workspace_id.as_uuid())
        .bind(status.map(PostStatus::as_str))
        .bind(from)
        .bind(to)
        .bind(approval.map(ApprovalFilter::as_str))
        .bind(influencer_id.map(InfluencerId::as_uuid))
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_POSTS)
        .bind(workspace_id.as_uuid())
        .bind(status.map(PostStatus::as_str))
        .bind(from)
        .bind(to)
        .bind(approval.map(ApprovalFilter::as_str))
        .bind(influencer_id.map(InfluencerId::as_uuid));
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// Every scheduled post in a window, in time order. Backs `GET /calendar`.
pub async fn calendar(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<Post>> {
    let rows = sqlx::query(SELECT_CALENDAR)
        .bind(workspace_id.as_uuid())
        .bind(from)
        .bind(to)
        .bind(limit.clamp(1, 2_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// A page of one automation's posts, in cadence order.
pub async fn list_for_automation(
    scope: &mut TeamScope<'_>,
    automation_id: AutomationId,
    page: Page,
) -> Result<Paginated<Post>> {
    let total: i64 = sqlx::query(COUNT_FOR_AUTOMATION)
        .bind(automation_id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_FOR_AUTOMATION).bind(automation_id.as_uuid());
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One post with its targets.
pub async fn fetch(scope: &mut TeamScope<'_>, id: PostId) -> Result<PostWithTargets> {
    let row = sqlx::query(SELECT_POST)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    let post = map(&row)?;
    let targets = list_targets(scope, id).await?;
    Ok(PostWithTargets { post, targets })
}

/// One post's targets, platform order.
pub async fn list_targets(scope: &mut TeamScope<'_>, post_id: PostId) -> Result<Vec<PostTarget>> {
    let rows = sqlx::query(SELECT_TARGETS)
        .bind(post_id.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_target).collect()
}

/// Targets for several posts at once, grouped by post.
///
/// One statement rather than one per post, to avoid N+1 round trips.
pub async fn list_targets_for(
    scope: &mut TeamScope<'_>,
    post_ids: &[PostId],
) -> Result<Vec<PostTarget>> {
    if post_ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<Uuid> = post_ids.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query(SELECT_TARGETS_FOR_POSTS)
        .bind(&raw)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_target).collect()
}

/// Posts whose time has come, oldest first. The publisher's due-work query.
///
/// Scoped, because `posts` has forced row-level security. A reconciliation that catches a post
/// whose job was lost; the fleet-wide loop is driven by the job queue.
pub async fn due(scope: &mut TeamScope<'_>, now: DateTime<Utc>, limit: i64) -> Result<Vec<Post>> {
    let rows = sqlx::query(SELECT_DUE)
        .bind(now)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Move a post between states.
///
/// Guarded by the state machine and by SQL. `published_at` is `coalesce`d so a retry does not move
/// the timestamp the customer was shown.
pub async fn set_status(
    scope: &mut TeamScope<'_>,
    id: PostId,
    from: PostStatus,
    to: PostStatus,
    last_error: Option<&str>,
    published_at: Option<DateTime<Utc>>,
) -> Result<Post> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_POST_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(last_error)
        .bind(published_at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Take the post's row lock, in a statement of its own, before a guard that reads another table.
///
/// See [`LOCK_POST`].
///
/// # Errors
///
/// [`DbError::NotFound`] when there is no such post visible to this tenant. Fails closed on the
/// publisher's path.
async fn lock_post(scope: &mut TeamScope<'_>, id: Uuid) -> Result<()> {
    sqlx::query(LOCK_POST)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(())
}

/// Cancel a post, and its targets with it.
///
/// Accepts `draft`, `queued` and `scheduled`; a post mid-publish cannot be un-sent. The guard is
/// [`CANCEL_POST`] with [`NO_TARGET_HAS_STARTED`]: `posts.status` does not say whether the
/// publisher has the post.
///
/// # Errors
///
/// [`DbError::NotFound`] when no row of this team is cancellable under this id: missing, past the
/// cancellable states, or a target has started. The caller reads the post first to tell them apart.
pub async fn cancel(scope: &mut TeamScope<'_>, id: PostId) -> Result<Post> {
    // First, on the post row, so the claim cannot evaluate against a pre-cancel snapshot.
    lock_post(scope, id.as_uuid()).await?;
    let row = sqlx::query(CANCEL_POST)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    // Same transaction, so a reader never sees a cancelled post with `scheduled` targets.
    sqlx::query(CANCEL_POST_TARGETS)
        .bind(id.as_uuid())
        .execute(scope.conn())
        .await?;
    map(&row)
}

/// Who decided, when a post's approval moved.
///
/// Two shapes, not an `Option<UserId>`, because an external reviewer has a name but no user id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decider {
    /// A signed-in member of the team.
    Member(looptake_core::UserId),
    /// Somebody holding a review link, identified only by the label whoever minted the link typed.
    External {
        /// The batch the link was scoped to.
        batch_id: Uuid,
        /// The label recorded at mint time, not supplied by the reviewer.
        label: String,
    },
}

/// What a decision says about [`Post::approval_note`].
///
/// Three cases, not `Option<&str>`, because "did not mention the note" and "empty the note" differ.
/// The note is the only record of a refusal reason (approvals are not in `audit_log`).
///
/// - `rejected -> pending` with nothing typed is [`Self::Keep`]: the refusal reason stays for the
///   next reviewer.
/// - `pending -> approved` / `pending -> rejected` with nothing typed is [`Self::Clear`]: a fresh
///   decision owns the note.
/// - An explicitly empty `reason` is [`Self::Clear`] on any transition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteUpdate {
    /// Leave whatever is stored. What a re-open with nothing to add means.
    Keep,
    /// Erase it. A fresh decision with no reason, or an explicitly empty reason.
    Clear,
    /// Replace it with this.
    Set(String),
}

impl NoteUpdate {
    /// The reviewer's own words, when they wrote any.
    ///
    /// [`Self::Keep`] and [`Self::Clear`] both answer `None`.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Set(value) => Some(value.as_str()),
            Self::Keep | Self::Clear => None,
        }
    }
}

/// Record an approval decision, guarded on the state the caller believes the post is in.
///
/// [`looptake_core::ApprovalStatus::transition_to`] refuses illegal pairs first, so they answer
/// `409` rather than a missing post. `where approval_status = $2` handles concurrent reviewers.
///
/// `note` is the reviewer's reason, and for an external reviewer it also carries the label (see
/// [`Decider`]). See [`NoteUpdate`]. An external decision always writes its label.
///
/// # Errors
///
/// [`crate::DbError::Core`] for an illegal transition, [`crate::DbError::NotFound`] when the post is
/// not in `from` — which is also what a caller sees when somebody else decided first.
pub async fn set_approval(
    scope: &mut TeamScope<'_>,
    id: PostId,
    from: looptake_core::ApprovalStatus,
    to: looptake_core::ApprovalStatus,
    decider: &Decider,
    at: DateTime<Utc>,
    note: &NoteUpdate,
) -> Result<Post> {
    from.transition_to(to)?;

    // `replace` is separate so `recorded = None` can mean "write NULL". See `SET_APPROVAL`.
    let (decided_by, recorded, replace) = match decider {
        Decider::Member(user) => (
            Some(user.as_uuid()),
            note.text().map(str::to_owned),
            !matches!(note, NoteUpdate::Keep),
        ),
        Decider::External { label, .. } => (
            None,
            // The label always survives, with the reason appended. This branch never keeps or
            // clears, so the decision stays attributable.
            Some(match note.text().map(str::trim) {
                Some(reason) if !reason.is_empty() => format!("{label}: {reason}"),
                _ => label.clone(),
            }),
            true,
        ),
    };

    // Same lock, same place as cancel and move. See [`LOCK_POST`] and [`SET_APPROVAL`].
    lock_post(scope, id.as_uuid()).await?;

    let row = sqlx::query(SET_APPROVAL)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(decided_by)
        .bind(at)
        .bind(recorded.as_deref())
        .bind(replace)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Put a set of posts out for external review, returning the ones that actually moved.
///
/// Posts already decided or already in another batch are skipped, so the caller can report
/// which ones the link does not cover. `workspace_id` is required because the tenant policy
/// cannot scope by workspace (see `ATTACH_TO_BATCH`); posts from another workspace are skipped too.
pub async fn attach_to_batch(
    scope: &mut TeamScope<'_>,
    posts: &[PostId],
    workspace_id: WorkspaceId,
    batch_id: Uuid,
) -> Result<Vec<PostId>> {
    if posts.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = posts.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query(ATTACH_TO_BATCH)
        .bind(&ids)
        .bind(workspace_id.as_uuid())
        .bind(batch_id)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(|row| row.id("id")).collect()
}

/// Every post one review link covers, in the order the reviewer should work through them.
pub async fn list_for_batch(scope: &mut TeamScope<'_>, batch_id: Uuid) -> Result<Vec<Post>> {
    let rows = sqlx::query(SELECT_BATCH_POSTS)
        .bind(batch_id)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// How many posts each review link in a workspace covers, as `(batch id, count)`.
///
/// A count rather than `list_for_batch(..).len()`, so it is not capped by a list bound. A batch
/// with nothing attached has no row; the caller reads a missing key as zero.
pub async fn count_by_batch(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
) -> Result<Vec<(Uuid, i64)>> {
    let rows = sqlx::query(COUNT_BY_BATCH)
        .bind(workspace.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter()
        .map(|row| Ok((row.col("approval_batch_id")?, row.col::<i64>("count")?)))
        .collect()
}

/// Mirror the content row's render status onto the post.
///
/// Runs in the same transaction as the change to `content.render_status`, which holds the guard,
/// so this is a bare update.
pub async fn set_render_status(
    scope: &mut TeamScope<'_>,
    id: PostId,
    render_status: RenderStatus,
) -> Result<bool> {
    let row = sqlx::query(SET_RENDER_STATUS)
        .bind(id.as_uuid())
        .bind(render_status.as_str())
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// What re-opening an approval writes into [`Post::approval_note`].
///
/// Names the post's new instant, so the next reviewer sees why it is back. Shared with
/// `apps/api`'s memory double so both write the same string.
#[must_use]
pub fn reopened_note(at: DateTime<Utc>) -> String {
    format!(
        "Approval re-opened: this post was moved to {}, and the decision it held was for a \
         different time.",
        at.to_rfc3339()
    )
}

/// Move a post to a new instant. Only while it has not started publishing.
///
/// Guarded by `RESCHEDULE` and [`NO_TARGET_HAS_STARTED`]. A claimed post, like another tenant's id,
/// answers [`crate::DbError::NotFound`].
///
/// An approved post re-opens to `pending`: an approval is for this post at this time, and moving
/// it must not release it at a time nobody agreed to. Pending, rejected and no-approval posts keep
/// their approval state.
///
/// A `queued` post becomes `scheduled`, so `SELECT_DUE` can see it. A held draft gets the new time
/// but stays held; [`release`] stops holding it. See [`rescheduled_status`].
///
/// # Errors
///
/// [`crate::DbError::NotFound`] when no row of this team is `draft`, `queued` or `scheduled` under
/// this id.
pub async fn reschedule(
    scope: &mut TeamScope<'_>,
    id: PostId,
    at: DateTime<Utc>,
    timezone: Option<&str>,
) -> Result<Post> {
    // See [`LOCK_POST`]: nothing else orders this against the claim.
    lock_post(scope, id.as_uuid()).await?;
    let row = sqlx::query(RESCHEDULE)
        .bind(id.as_uuid())
        .bind(at)
        .bind(timezone)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let mut post = map(&row)?;

    if let Some(to) = rescheduled_status(post.status) {
        // Through the machine; `SET_POST_STATUS`'s `where status = $2` is a second compare-and-set,
        // so a claim between the two statements rolls the move back. See [`rescheduled_status`].
        post = set_status(scope, id, post.status, to, None, None).await?;
    }

    if post.approval_status == Some(looptake_core::ApprovalStatus::Approved) {
        looptake_core::ApprovalStatus::Approved
            .transition_to(looptake_core::ApprovalStatus::Pending)?;
        let row = sqlx::query(REOPEN_APPROVAL)
            .bind(id.as_uuid())
            .bind(reopened_note(at))
            .fetch_optional(scope.conn())
            .await?
            // A reviewer decided between the two statements: refuse, so the caller retries.
            .ok_or(DbError::NotFound)?;
        post = map(&row)?;
    }

    Ok(post)
}

/// Which state releasing a held draft lands it in.
///
/// With an instant, `scheduled`; without, `queued`. Reads `scheduled_time` because the instant
/// becomes the publisher's `run_at`. `pub` so `apps/api`'s in-memory double calls it rather than
/// copying it.
#[must_use]
pub fn released_status(post: &Post) -> PostStatus {
    if post.scheduled_time.is_some() {
        PostStatus::Scheduled
    } else {
        PostStatus::Queued
    }
}

/// Release a held draft: stop holding it, and let it go out at the time it already carries.
///
/// The only operation that moves a post off `draft`. It does not choose a time: the row's own
/// instant decides, through [`released_status`].
///
/// [`set_status`] checks `draft -> to` in the state machine and binds `draft` as the expected
/// `from`, so a non-draft matches no row. [`DbError::NotFound`] then means "no such post" or "not a
/// draft"; the route reads the post first to tell them apart, as for [`cancel`].
///
/// Takes [`lock_post`] first, then re-reads the post under the lock. The caller queues the
/// publisher only if the render is `ready`, and the render worker queues one only if the post is
/// not a draft; a read before the lock could let both skip, so the post would never be sent.
///
/// # Errors
///
/// [`DbError::NotFound`] when no row of this team is a held draft under this id.
pub async fn release(scope: &mut TeamScope<'_>, id: PostId) -> Result<Post> {
    lock_post(scope, id.as_uuid()).await?;
    let current = fetch(scope, id).await?.post;
    let to = released_status(&current);
    // The machine, then the compare-and-set, both inside `set_status`.
    let post = set_status(scope, id, PostStatus::Draft, to, None, None).await?;
    // Same transaction and the same `to`, so the post and its targets cannot diverge.
    sqlx::query(RELEASE_POST_TARGETS)
        .bind(id.as_uuid())
        .bind(to.as_str())
        .execute(scope.conn())
        .await?;
    Ok(post)
}

/// What re-opening an approval writes into [`Post::approval_note`] when the *words* changed.
///
/// Separate from [`reopened_note`] so the reviewer knows to re-read the text, not the slot. Names
/// the instant of the edit, not the new caption. Shared with `apps/api`'s memory double.
#[must_use]
pub fn edited_note(at: DateTime<Utc>) -> String {
    format!(
        "Approval re-opened: this post's text was edited at {}, and the decision that stood was \
         about the words it had before.",
        at.to_rfc3339()
    )
}

/// The two columns a text edit may write, each three-valued through its `Option`.
///
/// `None` keeps what is stored; `Some` replaces it, and an empty value clears it. Both columns are
/// `not null`, so a plain `Option` is enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PostEdit<'a> {
    /// The new caption, when the caller sent one.
    pub caption: Option<&'a str>,
    /// The new hashtags, when the caller sent them.
    pub hashtags: Option<&'a [String]>,
    /// The override every target carries (`perPlatform.vicevox`), when the caller sent one.
    ///
    /// `None` leaves every target's words alone. `Some` replaces them, and a silent override
    /// falls back to the post's words. See [`EDIT_TARGET_TEXT`] for why this is not `coalesce`.
    pub copy: Option<&'a looptake_core::CopyOverride>,
    /// The five declarations, when the caller is replacing them.
    ///
    /// `None` leaves all five columns alone. `Some` replaces the whole object, and a `None` inside
    /// it clears that column to "not stated". See [`EDIT_DECLARATIONS`]. Same rule as
    /// `PATCH /automations/{id}`.
    pub declarations: Option<looptake_core::Declarations>,
}

/// The words of a target list, in a shape two lists can be compared by.
///
/// Keyed by target row id, so replaced targets do not compare as unchanged.
fn target_copy(targets: &[PostTarget]) -> Vec<(Uuid, looptake_core::CopyOverride)> {
    let mut copy: Vec<(Uuid, looptake_core::CopyOverride)> = targets
        .iter()
        .map(|target| (target.id, target.copy.clone()))
        .collect();
    copy.sort_by_key(|(id, _)| *id);
    copy
}

/// Replace what a post says, and what its account holder has declared about it, while it has not
/// started publishing.
///
/// Writes the caption and hashtags ([`EDIT_TEXT`]), the target words ([`EDIT_TARGET_TEXT`])
/// and the declarations ([`EDIT_DECLARATIONS`]), each only when named, in one transaction under one
/// [`LOCK_POST`]. The guard is [`NO_TARGET_HAS_STARTED`]; [`CLAIM_TARGET`] is the publisher's half.
///
/// An approved post re-opens to `pending`, but only when the stored values actually changed, so a
/// client that re-submits every field does not cost a reviewer their decision. This relies on every
/// writer storing trimmed captions. Pending and rejected posts keep their state.
///
/// # Errors
///
/// [`crate::DbError::NotFound`] when no row of this team under this id is editable with no target
/// started. The caller reads the post first to tell "not there" from "refused".
pub async fn edit_post(
    scope: &mut TeamScope<'_>,
    id: PostId,
    edit: &PostEdit<'_>,
    at: DateTime<Utc>,
) -> Result<PostWithTargets> {
    // First: orders this against the publisher's claim (see [`LOCK_POST`]) and makes the
    // before/after comparison atomic against a concurrent edit.
    lock_post(scope, id.as_uuid()).await?;

    let before = sqlx::query(SELECT_POST)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let before = map(&before)?;
    // The target words count as a change too.
    let before_targets = list_targets(scope, id).await?;

    let row = sqlx::query(EDIT_TEXT)
        .bind(id.as_uuid())
        .bind(edit.caption)
        .bind(edit.hashtags.map(<[String]>::to_vec))
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let mut post = map(&row)?;

    let mut after_targets = before_targets.clone();
    if let Some(copy) = edit.copy {
        sqlx::query(EDIT_TARGET_TEXT)
            .bind(id.as_uuid())
            .bind(copy.caption.as_deref())
            .bind(copy.hashtags.as_deref())
            .bind(copy.title.as_deref())
            .bind(copy.visibility.map(looptake_core::Visibility::as_str))
            .bind(copy.destination.as_deref())
            .execute(scope.conn())
            .await?;
        after_targets = list_targets(scope, id).await?;
    }

    // Last, so `post` holds the row after every write in this transaction.
    if let Some(declarations) = edit.declarations {
        let row = sqlx::query(EDIT_DECLARATIONS)
            .bind(id.as_uuid())
            .bind(declarations.made_for_kids)
            .bind(declarations.branded_content)
            .bind(declarations.brand_organic)
            .bind(declarations.ai_generated)
            .bind(declarations.contains_synthetic_media)
            .fetch_optional(scope.conn())
            .await?
            // Unreachable while the guards agree; `NotFound` rather than a panic.
            .ok_or(DbError::NotFound)?;
        post = map(&row)?;
    }

    // Compare stored values, not the request: a re-sent identical value changes nothing. The
    // target words and the declarations count, since a reviewer judged all of them.
    let changed = post.caption != before.caption
        || post.hashtags != before.hashtags
        || post.declarations != before.declarations
        || target_copy(&after_targets) != target_copy(&before_targets);

    if changed && post.approval_status == Some(looptake_core::ApprovalStatus::Approved) {
        looptake_core::ApprovalStatus::Approved
            .transition_to(looptake_core::ApprovalStatus::Pending)?;
        let row = sqlx::query(REOPEN_APPROVAL)
            .bind(id.as_uuid())
            .bind(edited_note(at))
            .fetch_optional(scope.conn())
            .await?
            // A reviewer decided between the two statements: refuse, so the caller retries.
            .ok_or(DbError::NotFound)?;
        post = map(&row)?;
    }

    // Return the targets too, so the caller can read back `perPlatform`.
    Ok(PostWithTargets {
        post,
        targets: after_targets,
    })
}

/// Cancel every not-yet-published post of an automation, returning how many.
///
/// Stops the posts the cadence already scheduled. Posts already published are left alone.
pub async fn cancel_for_automation(
    scope: &mut TeamScope<'_>,
    automation_id: AutomationId,
) -> Result<u64> {
    let rows = sqlx::query(CANCEL_AUTOMATION_POSTS)
        .bind(automation_id.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    let ids: Vec<Uuid> = rows
        .iter()
        .map(|row| row.col::<Uuid>("id"))
        .collect::<Result<_>>()?;
    if !ids.is_empty() {
        // The targets, in the same transaction, for the reason `CANCEL_POST_TARGETS` gives.
        sqlx::query(CANCEL_AUTOMATION_POST_TARGETS)
            .bind(&ids)
            .execute(scope.conn())
            .await?;
    }
    Ok(ids.len() as u64)
}

/// Move a paused automation's remaining calendar forward by `by`, and say which posts moved.
///
/// The first of the three writes a resume makes: the calendar moves, then the queue follows. See
/// [`SHIFT_AUTOMATION_POSTS`] and `looptake_db::automations::resume`.
///
/// Returns `(post, new instant)` for every moved post, oldest first. A non-positive `by` moves
/// nothing: shifting backwards could publish early.
///
/// # Errors
///
/// [`crate::DbError`] from the statement.
pub async fn shift_for_automation(
    scope: &mut TeamScope<'_>,
    automation_id: AutomationId,
    by: chrono::TimeDelta,
) -> Result<Vec<(PostId, DateTime<Utc>)>> {
    let seconds = by.num_seconds();
    if seconds <= 0 {
        return Ok(Vec::new());
    }
    // `f64` because `make_interval(secs => …)` takes double precision.
    #[expect(
        clippy::cast_precision_loss,
        reason = "make_interval takes double precision; a hold is hours or days, not 2^53 seconds"
    )]
    let seconds = seconds as f64;
    let rows = sqlx::query(SHIFT_AUTOMATION_POSTS)
        .bind(automation_id.as_uuid())
        .bind(seconds)
        .fetch_all(scope.conn())
        .await?;
    let mut moved: Vec<(PostId, DateTime<Utc>)> = rows
        .iter()
        .map(|row| Ok((row.id("id")?, row.col::<DateTime<Utc>>("scheduled_time")?)))
        .collect::<Result<_>>()?;
    // `update … returning` has no order; sort so both stores answer the same.
    moved.sort_by_key(|(id, at)| (*at, *id));
    Ok(moved)
}

/// Move one target between states, recording what the platform said.
pub async fn set_target_status(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    from: PostStatus,
    to: PostStatus,
    platform_post_id: Option<&str>,
    post_url: Option<&str>,
    last_error: Option<&str>,
    published_at: Option<DateTime<Utc>>,
) -> Result<PostTarget> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_TARGET_STATUS)
        .bind(id)
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(platform_post_id)
        .bind(post_url)
        .bind(last_error)
        .bind(published_at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_target(&row)
}

/// Claim a target for publishing, if its post still wants to be published **and still says what
/// this caller is about to send**.
///
/// The publisher's compare-and-set; see [`CLAIM_TARGET`]. `now` is the caller's clock, so a skewed
/// worker defers rather than publishes early.
///
/// `caption`, `hashtags` and `copy` must be the values the outgoing request was built from, not the
/// stored ones: they are compared against the row so an edit after the plan read refuses the claim.
///
/// # Errors
///
/// [`DbError::NotFound`] when the target is not in `from`, or its post was cancelled, moved into
/// the future or edited since this caller read it. The caller re-reads the row to tell them apart.
pub async fn claim_target_for_publish(
    scope: &mut TeamScope<'_>,
    post: PostId,
    id: Uuid,
    from: PostStatus,
    now: DateTime<Utc>,
    caption: &str,
    hashtags: &[String],
    copy: &looptake_core::CopyOverride,
) -> Result<PostTarget> {
    from.transition_to(PostStatus::Publishing)?;
    // The publisher's end of [`LOCK_POST`], so `CLAIM_TARGET` cannot read a snapshot that predates
    // a committing cancel, move, edit, rejection or archive. Fails closed.
    lock_post(scope, post.as_uuid()).await?;
    let row = sqlx::query(CLAIM_TARGET)
        .bind(id)
        .bind(from.as_str())
        .bind(now)
        .bind(caption)
        .bind(hashtags)
        .bind(copy.caption.as_deref())
        .bind(copy.hashtags.as_deref())
        .bind(copy.title.as_deref())
        .bind(copy.visibility.map(looptake_core::Visibility::as_str))
        .bind(copy.destination.as_deref())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_target(&row)
}

/// Write `ViceVox`'s handle onto a target that is still `publishing`.
///
/// Changes no status; [`set_target_status`] cannot express it because no state may move to itself.
/// See [`RECORD_TARGET_HANDLE`].
///
/// # Errors
///
/// [`DbError::NotFound`] when no row with this id is `publishing`, so a settled target gets no
/// handle.
pub async fn record_target_handle(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    platform_post_id: &str,
) -> Result<PostTarget> {
    let row = sqlx::query(RECORD_TARGET_HANDLE)
        .bind(id)
        .bind(platform_post_id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_target(&row)
}

/// Replace a target's analytics snapshot.
///
/// Replaced, not incremented: the platform returns a running total.
#[allow(
    clippy::too_many_arguments,
    reason = "five counters and their timestamp, from one API call"
)]
pub async fn set_target_analytics(
    scope: &mut TeamScope<'_>,
    id: Uuid,
    views: i64,
    likes: i64,
    comments: i64,
    shares: i64,
    saves: i64,
    fetched_at: DateTime<Utc>,
) -> Result<bool> {
    let row = sqlx::query(UPDATE_TARGET_ANALYTICS)
        .bind(id)
        .bind(views.max(0))
        .bind(likes.max(0))
        .bind(comments.max(0))
        .bind(shares.max(0))
        .bind(saves.max(0))
        .bind(fetched_at)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

/// Published targets of connected accounts whose snapshot is older than `before`, never-fetched
/// ones first.
pub async fn stale_analytics(
    scope: &mut TeamScope<'_>,
    before: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<PostTarget>> {
    let rows = sqlx::query(SELECT_STALE_ANALYTICS)
        .bind(before)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_target).collect()
}

/// Short links, so a post can be tied to sessions and revenue.
///
/// Part of the posts aggregate because a link exists to attribute a post.
pub mod links {
    use chrono::{DateTime, Utc};
    use looptake_core::{PostId, TeamId, WorkspaceId};
    use uuid::Uuid;

    use crate::error::{DbError, Result};
    use crate::pool::{TeamScope, Unscoped};
    use crate::row::RowExt as _;

    /// The shape `0021` demands of a slug: 4-32 URL-safe characters.
    ///
    /// Checked here as well as by the constraint, so the error names the rule, not a regex.
    pub const SLUG_PATTERN_DESCRIPTION: &str = "4 to 32 characters of A-Z, a-z, 0-9, `_` or `-`";

    /// A short link as stored.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AttributionLink {
        /// The link's id.
        pub id: Uuid,
        /// The workspace.
        pub workspace_id: WorkspaceId,
        /// The post it attributes, if it still exists.
        pub post_id: Option<PostId>,
        /// The path segment. Globally unique: an anonymous visitor supplies no tenant, so the slug
        /// is the entire lookup key.
        pub slug: String,
        /// Where it sends people.
        pub target_url: String,
        /// UTM parameters appended to the target.
        pub utm_source: Option<String>,
        /// UTM medium.
        pub utm_medium: Option<String>,
        /// UTM campaign.
        pub utm_campaign: Option<String>,
        /// UTM content.
        pub utm_content: Option<String>,
        /// UTM term.
        pub utm_term: Option<String>,
        /// How many times it has been followed. A counter, not a row per click: the redirect is on
        /// the visitor's critical path.
        pub clicks: i64,
        /// When it was last followed.
        pub last_click_at: Option<DateTime<Utc>>,
        /// When it stops working.
        pub expires_at: Option<DateTime<Utc>>,
        /// When it was created.
        pub created_at: DateTime<Utc>,
    }

    /// What a resolved click hands back to the redirect handler.
    ///
    /// Not an [`AttributionLink`]: the resolver serves anonymous traffic, so it carries only what
    /// the redirect needs, keeping extra columns out of logs.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ResolvedLink {
        /// The link.
        pub id: Uuid,
        /// The team it belongs to, so the click can be attributed without a second query.
        pub team_id: TeamId,
        /// The workspace.
        pub workspace_id: WorkspaceId,
        /// The post.
        pub post_id: Option<PostId>,
        /// Where to send the visitor.
        pub target_url: String,
        /// UTM source.
        pub utm_source: Option<String>,
        /// UTM medium.
        pub utm_medium: Option<String>,
        /// UTM campaign.
        pub utm_campaign: Option<String>,
        /// UTM content.
        pub utm_content: Option<String>,
        /// UTM term.
        pub utm_term: Option<String>,
    }

    const INSERT_LINK: &str = "\
insert into attribution_links (id, team_id, workspace_id, post_id, slug, target_url, utm_source,
                               utm_medium, utm_campaign, utm_content, utm_term, expires_at)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
returning id, workspace_id, post_id, slug, target_url, utm_source, utm_medium, utm_campaign,
          utm_content, utm_term, clicks, last_click_at, expires_at, created_at";

    const SELECT_FOR_POST: &str = "\
select id, workspace_id, post_id, slug, target_url, utm_source, utm_medium, utm_campaign,
       utm_content, utm_term, clicks, last_click_at, expires_at, created_at
  from attribution_links
 where post_id = $1
 order by created_at";

    const SELECT_BY_SLUG: &str = "\
select id, workspace_id, post_id, slug, target_url, utm_source, utm_medium, utm_campaign,
       utm_content, utm_term, clicks, last_click_at, expires_at, created_at
  from attribution_links
 where slug = $1";

    const RESOLVE: &str = "\
select id, team_id, workspace_id, post_id, target_url, utm_source, utm_medium, utm_campaign,
       utm_content, utm_term
  from looptake_resolve_attribution_link($1, $2)";

    const DELETE_LINK: &str = "delete from attribution_links where id = $1 returning id";

    fn map(row: &sqlx::postgres::PgRow) -> Result<AttributionLink> {
        Ok(AttributionLink {
            id: row.col("id")?,
            workspace_id: row.id("workspace_id")?,
            post_id: row.opt_id("post_id")?,
            slug: row.col("slug")?,
            target_url: row.col("target_url")?,
            utm_source: row.col("utm_source")?,
            utm_medium: row.col("utm_medium")?,
            utm_campaign: row.col("utm_campaign")?,
            utm_content: row.col("utm_content")?,
            utm_term: row.col("utm_term")?,
            clicks: row.col("clicks")?,
            last_click_at: row.col("last_click_at")?,
            expires_at: row.col("expires_at")?,
            created_at: row.col("created_at")?,
        })
    }

    fn map_resolved(row: &sqlx::postgres::PgRow) -> Result<ResolvedLink> {
        Ok(ResolvedLink {
            id: row.col("id")?,
            team_id: row.id("team_id")?,
            workspace_id: row.id("workspace_id")?,
            post_id: row.opt_id("post_id")?,
            target_url: row.col("target_url")?,
            utm_source: row.col("utm_source")?,
            utm_medium: row.col("utm_medium")?,
            utm_campaign: row.col("utm_campaign")?,
            utm_content: row.col("utm_content")?,
            utm_term: row.col("utm_term")?,
        })
    }

    /// Whether `slug` is one the column will accept.
    ///
    /// The same rule as the CHECK in `0021`, written as code because the short URL is shown to the
    /// customer before the row is committed and "that link is invalid" has to name the rule.
    #[must_use]
    pub fn is_valid_slug(slug: &str) -> bool {
        let length = slug.chars().count();
        (4..=32).contains(&length)
            && slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    /// Mint a short link.
    ///
    /// A slug collision arrives as [`DbError::Conflict`] on `attribution_links_slug_key`. The caller
    /// re-rolls; it must not retry with the same slug, because the collision is with somebody
    /// else's link and no amount of retrying makes it free.
    #[allow(
        clippy::too_many_arguments,
        reason = "five UTM fields, all optional, all one row"
    )]
    pub async fn create(
        scope: &mut TeamScope<'_>,
        id: Uuid,
        workspace_id: WorkspaceId,
        post_id: Option<PostId>,
        slug: &str,
        target_url: &str,
        utm: [Option<&str>; 5],
        expires_at: Option<DateTime<Utc>>,
    ) -> Result<AttributionLink> {
        if !is_valid_slug(slug) {
            return Err(DbError::InvalidRow {
                detail: format!("a short link slug must be {SLUG_PATTERN_DESCRIPTION}"),
            });
        }
        let row = sqlx::query(INSERT_LINK)
            .bind(id)
            .bind(scope.team().as_uuid())
            .bind(workspace_id.as_uuid())
            .bind(post_id.map(PostId::as_uuid))
            .bind(slug)
            .bind(target_url)
            .bind(utm[0])
            .bind(utm[1])
            .bind(utm[2])
            .bind(utm[3])
            .bind(utm[4])
            .bind(expires_at)
            .fetch_one(scope.conn())
            .await?;
        map(&row)
    }

    /// Every link attached to a post.
    pub async fn for_post(
        scope: &mut TeamScope<'_>,
        post_id: PostId,
    ) -> Result<Vec<AttributionLink>> {
        let rows = sqlx::query(SELECT_FOR_POST)
            .bind(post_id.as_uuid())
            .fetch_all(scope.conn())
            .await?;
        rows.iter().map(map).collect()
    }

    /// One link by slug, from inside the team that owns it.
    pub async fn find_by_slug(
        scope: &mut TeamScope<'_>,
        slug: &str,
    ) -> Result<Option<AttributionLink>> {
        let row = sqlx::query(SELECT_BY_SLUG)
            .bind(slug)
            .fetch_optional(scope.conn())
            .await?;
        row.as_ref().map(map).transpose()
    }

    /// Resolve a slug for an anonymous visitor and count the click, in one statement.
    ///
    /// [`Unscoped`] because the caller is an anonymous visitor whose only authorisation is the
    /// slug. One of the crossings [`crate::pool`]'s module docs list: a `security definer` function
    /// that takes one argument and can be asked for nothing else.
    ///
    /// `None` covers "no such slug" and "expired" (both a 404). The increment is in the same
    /// statement, so a restart mid-request cannot lose a click.
    pub async fn resolve(
        db: Unscoped<'_>,
        slug: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<ResolvedLink>> {
        let row = sqlx::query(RESOLVE)
            .bind(slug)
            .bind(at)
            .fetch_optional(db.pool())
            .await?;
        row.as_ref().map(map_resolved).transpose()
    }

    /// Delete a link.
    pub async fn delete(scope: &mut TeamScope<'_>, id: Uuid) -> Result<bool> {
        let row = sqlx::query(DELETE_LINK)
            .bind(id)
            .fetch_optional(scope.conn())
            .await?;
        Ok(row.is_some())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_slug_rule_is_the_one_the_constraint_enforces() {
            let migration = include_str!("../migrations/0021_attribution_links.sql");
            assert!(migration.contains("slug ~ '^[A-Za-z0-9_-]{4,32}$'"));

            assert!(is_valid_slug("abcd"));
            assert!(is_valid_slug("a-b_C9"));
            assert!(is_valid_slug(&"x".repeat(32)));
            assert!(!is_valid_slug("abc"), "three characters is below the floor");
            assert!(
                !is_valid_slug(&"x".repeat(33)),
                "thirty-three is above the ceiling"
            );
            assert!(!is_valid_slug("has space"));
            assert!(
                !is_valid_slug("has/slash"),
                "a slash would change which route matches"
            );
            assert!(!is_valid_slug("café"), "the constraint is ASCII-only");
        }

        #[test]
        fn resolving_goes_through_the_one_sanctioned_crossing() {
            // Not `select ... from attribution_links`. A direct read would need the application
            // role to see the whole table, and the caller here is an anonymous stranger.
            assert!(
                RESOLVE.contains("looptake_resolve_attribution_link($1, $2)"),
                "{RESOLVE}"
            );
            assert!(!RESOLVE.contains("from attribution_links"), "{RESOLVE}");

            let migration = include_str!("../migrations/0021_attribution_links.sql");
            assert!(migration.contains("security definer"));
            assert!(migration.contains("set search_path = pg_catalog, public"));
        }

        #[test]
        fn the_resolver_counts_the_click_in_the_same_statement() {
            // A separate `update` after a successful `select` loses a click every time the process
            // restarts mid-request, and adds a round trip to the visitor's critical path.
            let migration = include_str!("../migrations/0021_attribution_links.sql");
            assert!(migration.contains("set clicks = l.clicks + 1"));
            assert!(migration.contains("l.expires_at is null or l.expires_at > p_at"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed instant for the timestamp columns no test here reads.
    ///
    /// `Utc::now()` is disallowed in this workspace (`clippy.toml`), and a fixture should not
    /// depend on when the suite ran.
    fn fixed_stamp() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-19T00:00:00Z")
            .expect("a fixed instant")
            .with_timezone(&Utc)
    }

    /// A post row with nothing on it but the two fields `released_status` reads.
    fn post(status: PostStatus) -> Post {
        Post {
            id: PostId::nil(),
            workspace_id: WorkspaceId::nil(),
            content_id: None,
            status,
            render_status: RenderStatus::Ready,
            schedule_kind: ScheduleKind::Asap,
            scheduled_time: None,
            timezone: "UTC".to_owned(),
            caption: String::new(),
            hashtags: Vec::new(),
            owner_type: OwnerType::Brand,
            influencer_id: None,
            automation_id: None,
            idempotency_key: None,
            approval_status: None,
            approval_batch_id: None,
            approval_decided_by: None,
            approval_decided_at: None,
            approval_note: None,
            sandbox: false,
            declarations: looptake_core::Declarations::default(),
            published_at: None,
            last_error: None,
            created_at: fixed_stamp(),
            updated_at: fixed_stamp(),
        }
    }

    fn target(status: PostStatus) -> PostTarget {
        PostTarget {
            id: Uuid::nil(),
            post_id: PostId::nil(),
            account_id: AccountId::nil(),
            status,
            platform_post_id: None,
            post_url: None,
            last_error: None,
            copy: looptake_core::CopyOverride::default(),
            views: 0,
            likes: 0,
            comments: 0,
            shares: 0,
            saves: 0,
            analytics_fetched_at: None,
            published_at: None,
        }
    }

    #[test]
    fn a_post_is_partial_exactly_when_its_targets_disagree() {
        // The one definition of `partial`.
        assert_eq!(
            derive_status(&[target(PostStatus::Posted), target(PostStatus::Failed)]),
            PostStatus::Partial
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Posted), target(PostStatus::Posted)]),
            PostStatus::Posted
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Failed), target(PostStatus::Failed)]),
            PostStatus::Failed
        );
    }

    #[test]
    fn a_post_with_work_still_running_is_publishing() {
        // `partial` while a platform is still uploading would show a failure that has not happened
        // and let a retry start beside the upload.
        assert_eq!(
            derive_status(&[target(PostStatus::Posted), target(PostStatus::Publishing)]),
            PostStatus::Publishing
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Failed), target(PostStatus::Scheduled)]),
            PostStatus::Publishing
        );
    }

    #[test]
    fn a_post_whose_targets_are_all_held_is_a_draft_rather_than_publishing() {
        // `0047`'s held state: answering `Publishing` would show "going out now" for a post
        // nothing will send.
        assert_eq!(
            derive_status(&[target(PostStatus::Draft), target(PostStatus::Draft)]),
            PostStatus::Draft
        );
        // `all`, not `any`. A mixed set cannot occur; if it did, answer the state that stops a
        // retry.
        assert_eq!(
            derive_status(&[target(PostStatus::Draft), target(PostStatus::Posted)]),
            PostStatus::Publishing
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Draft), target(PostStatus::Publishing)]),
            PostStatus::Publishing
        );
        // Cancelled targets are filtered first.
        assert_eq!(
            derive_status(&[target(PostStatus::Draft), target(PostStatus::Cancelled)]),
            PostStatus::Draft
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Cancelled)]),
            PostStatus::Cancelled
        );
    }

    #[test]
    fn a_release_lands_where_the_rows_own_instant_says() {
        // A draft with a date publishes at that date, one without as soon as it can. Read off
        // `scheduled_time`, which becomes the publisher's `run_at`.
        let at = chrono::DateTime::parse_from_rfc3339("2026-09-04T09:00:00Z")
            .expect("a fixed instant")
            .with_timezone(&Utc);
        let mut held = post(PostStatus::Draft);
        assert_eq!(released_status(&held), PostStatus::Queued);
        held.scheduled_time = Some(at);
        assert_eq!(released_status(&held), PostStatus::Scheduled);
        // Both destinations are edges the machine has.
        assert!(PostStatus::Draft.can_transition_to(PostStatus::Queued));
        assert!(PostStatus::Draft.can_transition_to(PostStatus::Scheduled));
        // Neither destination is held, or releasing would change nothing.
        assert!(!PostStatus::Queued.is_held());
        assert!(!PostStatus::Scheduled.is_held());
    }

    #[test]
    fn dating_a_post_commits_a_queued_one_and_leaves_a_draft_held() {
        // `reschedule`'s status branch, every state. Widening `== Queued` would release every
        // held draft that gets a date.
        for status in PostStatus::ALL {
            let expected = match status {
                PostStatus::Queued => Some(PostStatus::Scheduled),
                _ => None,
            };
            assert_eq!(rescheduled_status(*status), expected, "{status}");
        }
        // The two the rule is about, by name.
        assert_eq!(
            rescheduled_status(PostStatus::Queued),
            Some(PostStatus::Scheduled),
            "an asap post that names an instant must become visible to `SELECT_DUE`"
        );
        assert_eq!(
            rescheduled_status(PostStatus::Draft),
            None,
            "dating a draft must not release it: that is `release`'s job and nobody asked for it \
             here"
        );
        // Every move follows an edge the machine has.
        for status in PostStatus::ALL {
            if let Some(to) = rescheduled_status(*status) {
                assert!(
                    status.can_transition_to(to),
                    "{status} -> {to} is not an edge this machine has"
                );
                assert!(!to.is_held(), "a move must never land a post back on hold");
            }
        }
    }

    #[test]
    fn releasing_moves_the_target_rows_and_only_the_held_ones() {
        // `create_in` writes the post's status onto every target, and `CLAIM_TARGET` claims only
        // from the stored status, so a target left at `draft` never publishes.
        assert!(
            RELEASE_POST_TARGETS.contains("where post_id = $1 and status = 'draft'"),
            "the release must touch the held targets and only those: {RELEASE_POST_TARGETS}"
        );
        assert!(
            RELEASE_POST_TARGETS.contains("set status = $2"),
            "the destination is bound, because a release has two: {RELEASE_POST_TARGETS}"
        );
        // Not a literal: a draft with an instant goes to `scheduled`, one without to `queued`.
        assert!(
            !RELEASE_POST_TARGETS.contains("set status = 'queued'"),
            "{RELEASE_POST_TARGETS}"
        );
        assert!(
            !RELEASE_POST_TARGETS.contains("set status = 'scheduled'"),
            "{RELEASE_POST_TARGETS}"
        );
    }

    #[test]
    fn the_post_status_checks_list_exactly_the_state_machine_and_its_one_exception() {
        // A state added to `PostStatus` and not to the constraint is an INSERT Postgres refuses.
        // `0047` replaces `0014`'s constraints, so the last one written is compared.
        let posts = last_check_list("posts_status_valid");
        let expected: Vec<String> = PostStatus::ALL
            .iter()
            .map(|state| state.as_str().to_owned())
            .collect();
        assert_eq!(
            posts, expected,
            "`posts.status` and `PostStatus` list different states"
        );

        // `post_targets` has the same states minus `partial`: a post is `partial` when its targets
        // disagree, so no single target can be. Derived, so a new state is added in one place.
        let targets = last_check_list("post_targets_status_valid");
        let expected_targets: Vec<String> = PostStatus::ALL
            .iter()
            .filter(|state| **state != PostStatus::Partial)
            .map(|state| state.as_str().to_owned())
            .collect();
        assert_eq!(
            targets, expected_targets,
            "`post_targets.status` must be `PostStatus` without `partial`"
        );
        assert_eq!(
            posts.len(),
            targets.len() + 1,
            "exactly one state is post-only"
        );
    }

    /// The values of the last `check (status in (...))` written under `constraint`, across every
    /// migration in order.
    ///
    /// The last, because a later migration replacing a constraint is the applied one (`0047` does
    /// it twice).
    fn last_check_list(constraint: &str) -> Vec<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("migrations/ must be readable")
            .map(|entry| entry.expect("a readable dir entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        files.sort();

        let mut listed: Option<Vec<String>> = None;
        for path in &files {
            let sql = std::fs::read_to_string(path).expect("a readable migration");
            let mut from = 0;
            while let Some(at) = sql[from..].find(constraint) {
                let rest = &sql[from + at..];
                let Some(open) = rest.find("status in (") else {
                    break;
                };
                let tail = &rest[open + "status in (".len()..];
                let close = tail.find(')').expect("a closed status list");
                listed = Some(
                    tail[..close]
                        .split(',')
                        .map(|word| word.trim().trim_matches('\'').to_owned())
                        .filter(|word| !word.is_empty())
                        .collect(),
                );
                from += at + open;
            }
        }
        listed.unwrap_or_else(|| panic!("no migration constrains `{constraint}`"))
    }

    #[test]
    fn a_post_with_no_targets_is_failed_rather_than_posted() {
        // It reached nobody. `all()` over an empty slice would say `posted`.
        assert_eq!(derive_status(&[]), PostStatus::Failed);
    }

    #[test]
    fn cancelled_targets_do_not_count_as_failures() {
        // A removed account must not make a good post `partial`.
        assert_eq!(
            derive_status(&[target(PostStatus::Posted), target(PostStatus::Cancelled)]),
            PostStatus::Posted
        );
        assert_eq!(
            derive_status(&[target(PostStatus::Cancelled), target(PostStatus::Cancelled)]),
            PostStatus::Cancelled
        );
    }

    #[test]
    fn a_post_starts_in_the_state_the_customer_asked_for() {
        // Every input, by value.
        assert_eq!(
            initial_status(false, ScheduleKind::Asap),
            PostStatus::Queued,
            "an asap post is committed and goes out as soon as it renders"
        );
        assert_eq!(
            initial_status(false, ScheduleKind::Scheduled),
            PostStatus::Scheduled,
            "starting a dated post held leaves a window where the publisher cannot see it"
        );
        // The hold wins over the schedule: a draft with a date must stay held.
        assert_eq!(initial_status(true, ScheduleKind::Asap), PostStatus::Draft);
        assert_eq!(
            initial_status(true, ScheduleKind::Scheduled),
            PostStatus::Draft
        );
        assert!(ScheduleKind::Scheduled.requires_time());
        assert!(
            INSERT_POST.contains("status"),
            "the insert must set it: {INSERT_POST}"
        );
        // A `queued` post is published by the job `POST /posts` enqueues, a `scheduled` one also by
        // the due sweep, a held one by neither until released.
        assert!(SELECT_DUE.contains("status = 'scheduled'"), "{SELECT_DUE}");
        for held in [true, false] {
            for kind in ScheduleKind::ALL {
                let status = initial_status(held, *kind);
                assert_eq!(
                    status.is_held(),
                    held,
                    "the hold must survive the schedule: held={held} kind={kind}"
                );
                assert!(status.has_not_started(), "{status}");
            }
        }
    }

    #[test]
    fn the_due_query_matches_its_partial_index() {
        // `posts_due_idx` is `(scheduled_time) where status = 'scheduled'`. It runs every few
        // seconds.
        let migration = include_str!("../migrations/0014_posts.sql");
        assert!(
            migration
                .contains("posts_due_idx on posts (scheduled_time) where status = 'scheduled'")
        );
        assert!(SELECT_DUE.contains("scheduled_time <= $1"), "{SELECT_DUE}");
        assert!(
            SELECT_DUE.contains("order by scheduled_time"),
            "{SELECT_DUE}"
        );
    }

    #[test]
    fn a_held_automations_post_is_not_due() {
        // Without this, every held slot becomes an overdue `scheduled` post that `post.reconcile`
        // re-queues every fifteen minutes, only for the publisher to refuse it.
        assert!(
            SELECT_DUE.contains(
                "not exists (select 1 from automations a\n                    where a.id = \
                 posts.automation_id and a.status = 'paused')"
            ),
            "{SELECT_DUE}"
        );
        // `not exists`, not a join, so hand-scheduled posts are unaffected.
        assert!(
            !SELECT_DUE.contains("join"),
            "a join would drop hand-scheduled posts, which have no automation row: {SELECT_DUE}"
        );
    }

    #[test]
    fn a_held_automations_target_cannot_be_claimed() {
        // The statement half of the hold: `refuse_paused` reads an older plan, so a pause during
        // the vault fetch is only seen here.
        assert!(
            CLAIM_TARGET.contains("a.id = p.automation_id and a.status <> 'paused'"),
            "{CLAIM_TARGET}"
        );
        // `automation_id is null or exists(...)` refuses a claim whose automation row is invisible;
        // the negative spelling would allow it.
        assert!(
            CLAIM_TARGET.contains("p.automation_id is null\n                       or exists"),
            "the claim must fail closed on an unreadable automation: {CLAIM_TARGET}"
        );
    }

    #[test]
    fn the_shift_moves_only_what_is_still_waiting_and_only_while_the_run_is_held() {
        // The first of a resume's three writes. Each predicate is asserted on its own.
        for predicate in [
            // Published posts keep their instant.
            "status = 'scheduled'",
            // A post being uploaded must not move; see `NO_TARGET_HAS_STARTED`.
            "and t.status not in ('draft', 'queued', 'scheduled')",
            // The run must still be held: a two-sided guard with `RESUME`.
            "where a.id = posts.automation_id and a.status = 'paused'",
            // The shift itself, to the second.
            "scheduled_time = scheduled_time + make_interval(secs => $2)",
        ] {
            assert!(
                SHIFT_AUTOMATION_POSTS.contains(predicate),
                "`{predicate}` missing from the shift: {SHIFT_AUTOMATION_POSTS}"
            );
        }
        // It returns where each post moved, for the queue re-arm and `firstPostAt`.
        assert!(
            SHIFT_AUTOMATION_POSTS.contains("returning id, scheduled_time"),
            "{SHIFT_AUTOMATION_POSTS}"
        );
        // The guard asks the target rows.
        assert!(NO_TARGET_HAS_STARTED.contains("post_targets"));
    }

    #[test]
    fn the_sweep_that_takes_a_limit_decides_for_itself_which_rows_it_drops() {
        // A `limit` over a non-unique sort key returns arbitrary rows at the boundary, and
        // automations create ties on `scheduled_time`. `, id` also matches the in-memory doubles.
        assert!(
            SELECT_DUE.contains("order by scheduled_time, id"),
            "a limited sweep needs a total order: {SELECT_DUE}"
        );
    }

    #[test]
    fn the_analytics_sweep_ties_by_id_like_both_of_its_doubles_already_did() {
        // `nulls first` puts every never-fetched target in one tie group, so without `id` the
        // batch is arbitrary. Matches the doubles.
        assert!(
            SELECT_STALE_ANALYTICS.contains("order by analytics_fetched_at nulls first, id"),
            "a limited sweep needs a total order: {SELECT_STALE_ANALYTICS}"
        );
    }

    #[test]
    fn the_analytics_sweep_reads_only_targets_that_can_be_asked_about() {
        // A target with no platform id is skipped by `jobs::analytics::refresh_one` without a
        // watermark, so it would sort first forever and fill every batch. The consumer's message
        // is read from disk: if that branch starts writing a watermark, this filter is no longer
        // required.
        const CONSUMER: &str = include_str!("../../../apps/worker/src/jobs/analytics.rs");
        assert!(
            CONSUMER.contains("a posted target has no post id"),
            "the consumer no longer skips a target with no platform id, so the reason this \
             statement filters them out has moved: read it before deleting the filter"
        );
        assert!(
            SELECT_STALE_ANALYTICS.contains("platform_post_id is not null"),
            "a row the consumer cannot ask about never gets a watermark, so an unfiltered sweep \
             re-reads it for ever: {SELECT_STALE_ANALYTICS}"
        );
    }

    #[test]
    fn the_listing_orders_by_a_date_a_draft_also_has() {
        // A draft has no `scheduled_time`; ordering on it alone drops drafts from date filters.
        assert!(
            SELECT_POSTS.contains("coalesce(scheduled_time, created_at)"),
            "{SELECT_POSTS}"
        );
        assert!(
            COUNT_POSTS.contains("coalesce(scheduled_time, created_at)"),
            "{COUNT_POSTS}"
        );
    }

    #[test]
    fn publishing_cannot_go_back_to_scheduled() {
        // The double-post edge: re-queueing a post in flight publishes it twice.
        assert!(!PostStatus::Publishing.can_transition_to(PostStatus::Scheduled));
        assert!(PostStatus::Partial.can_transition_to(PostStatus::Publishing));
        assert!(PostStatus::Posted.is_terminal());
        assert!(PostStatus::Scheduled.can_transition_to(PostStatus::Cancelled));
        assert!(!PostStatus::Posted.can_transition_to(PostStatus::Cancelled));
    }

    #[test]
    fn analytics_are_replaced_rather_than_accumulated() {
        // The platform returns a running total; adding it doubles every figure.
        assert!(
            UPDATE_TARGET_ANALYTICS.contains("views = $2"),
            "{UPDATE_TARGET_ANALYTICS}"
        );
        assert!(
            !UPDATE_TARGET_ANALYTICS.contains("views = views +"),
            "{UPDATE_TARGET_ANALYTICS}"
        );
    }

    #[test]
    fn the_analytics_sweep_matches_its_partial_index() {
        let migration = include_str!("../migrations/0014_posts.sql");
        assert!(migration.contains(
            "post_targets_refresh_idx on post_targets (analytics_fetched_at nulls first)"
        ));
        assert!(
            SELECT_STALE_ANALYTICS.contains("status = 'posted'"),
            "{SELECT_STALE_ANALYTICS}"
        );
        assert!(
            SELECT_STALE_ANALYTICS.contains("order by analytics_fetched_at nulls first"),
            "{SELECT_STALE_ANALYTICS}"
        );
    }

    #[test]
    fn the_analytics_sweep_skips_accounts_that_are_not_connected() {
        // An expired or revoked account has no key `ViceVox` takes; reading it again only fails.
        assert!(
            SELECT_STALE_ANALYTICS
                .contains("where a.id = post_targets.account_id and a.status = 'connected'"),
            "{SELECT_STALE_ANALYTICS}"
        );
    }

    #[test]
    fn a_finished_publish_keeps_the_first_timestamp_it_was_given() {
        // A retried `partial` post must keep the `published_at` the customer was shown.
        assert!(
            SET_POST_STATUS.contains("published_at = coalesce($5, published_at)"),
            "{SET_POST_STATUS}"
        );
    }

    #[test]
    fn cancelling_an_automation_leaves_published_posts_alone() {
        // Published rows record what reached an audience; cancelling them would break analytics.
        assert!(
            CANCEL_AUTOMATION_POSTS.contains("status in ('draft', 'queued', 'scheduled')"),
            "{CANCEL_AUTOMATION_POSTS}"
        );
    }

    #[test]
    fn a_post_can_only_be_moved_while_it_has_not_started_publishing() {
        // The status clause is required, but the guard is `NO_TARGET_HAS_STARTED`: the claim lands
        // on `post_targets`, and `posts.status` is only refreshed after the publisher's loop.
        assert!(
            RESCHEDULE.contains("where id = $1 and status in ('draft', 'queued', 'scheduled')"),
            "{RESCHEDULE}"
        );
        assert!(
            RESCHEDULE.contains(NO_TARGET_HAS_STARTED),
            "`RESCHEDULE` lost the predicate that is actually the compare-and-set against the \
             publisher: {RESCHEDULE}"
        );
        // It must not write the status: `draft -> scheduled` belongs to the state machine.
        assert!(
            !RESCHEDULE.contains("set status"),
            "the move writes a status transition the state machine never saw: {RESCHEDULE}"
        );
    }

    #[test]
    fn every_statement_that_changes_a_post_at_its_slot_asks_the_target_rows() {
        // `posts.status` is written by the worker after the fact; only `post_targets` can answer
        // "has this started" when a customer asks to stop or change a post.
        for (name, statement) in [
            ("RESCHEDULE", RESCHEDULE),
            ("EDIT_TEXT", EDIT_TEXT),
            ("CANCEL_POST", CANCEL_POST),
            ("CANCEL_AUTOMATION_POSTS", CANCEL_AUTOMATION_POSTS),
            // Otherwise a reject on a post already uploading answers 200 while the video goes out.
            ("SET_APPROVAL", SET_APPROVAL),
            // Runs after `EDIT_TEXT` under the same lock, but carries the guard itself.
            ("EDIT_TARGET_TEXT", EDIT_TARGET_TEXT),
            // A declaration rewritten mid-publish would misdescribe a video already out.
            ("EDIT_DECLARATIONS", EDIT_DECLARATIONS),
        ] {
            assert!(
                statement.contains(NO_TARGET_HAS_STARTED),
                "`{name}` can change a post the publisher is already uploading: {statement}"
            );
        }
    }

    #[test]
    fn a_post_can_only_be_edited_while_it_has_not_started_publishing() {
        // The status half: still required, not the guard. A `publishing` row with `scheduled`
        // targets occurs on a partial retry.
        assert!(
            EDIT_TEXT.contains("where id = $1 and status in ('draft', 'queued', 'scheduled')"),
            "{EDIT_TEXT}"
        );
        // Absent is not empty: an omitted field keeps its value.
        assert!(
            EDIT_TEXT.contains("caption = coalesce($2, caption)"),
            "an omitted caption is written as empty: {EDIT_TEXT}"
        );
        assert!(
            EDIT_TEXT.contains("hashtags = coalesce($3, hashtags)"),
            "an omitted hashtag list is written as empty: {EDIT_TEXT}"
        );
        // The edit moves nothing else.
        for forbidden in ["set status", "scheduled_time =", "schedule_kind ="] {
            assert!(
                !EDIT_TEXT.contains(forbidden),
                "the edit writes `{forbidden}`, which belongs to the move: {EDIT_TEXT}"
            );
        }
    }

    #[test]
    fn clearing_the_target_words_is_a_value_the_statement_can_express() {
        // The opposite of the `coalesce` pair above: null here means inherit, so `coalesce` would
        // turn a customer's clear (`perPlatform: {}`) into "say nothing", keeping the old override
        // while answering success.
        for column in [
            "caption = $2",
            "hashtags = $3",
            "title = $4",
            "visibility = $5",
            "destination = $6",
        ] {
            assert!(
                EDIT_TARGET_TEXT.contains(column),
                "`{column}` is no longer assigned, so clearing this override is unexpressible: \
                 {EDIT_TARGET_TEXT}"
            );
        }
        // Any `coalesce` in this statement is the defect, whichever column carries it.
        assert!(
            !EDIT_TARGET_TEXT.contains("coalesce"),
            "a `coalesce` here makes a cleared override unexpressible: {EDIT_TARGET_TEXT}"
        );
    }

    #[test]
    fn cancelling_accepts_both_states_the_registry_publishes() {
        // `draft`, `queued` and `scheduled` are all cancellable.
        assert!(
            CANCEL_POST.contains("where id = $1 and status in ('draft', 'queued', 'scheduled')"),
            "{CANCEL_POST}"
        );
    }

    #[test]
    fn cancelling_a_post_cancels_the_targets_that_have_not_started() {
        // Otherwise `GET /posts/{id}` shows a cancelled post above `scheduled` targets, and
        // `derive_status` answers `Publishing`.
        assert!(
            CANCEL_POST_TARGETS.contains("update post_targets set status = 'cancelled'"),
            "{CANCEL_POST_TARGETS}"
        );
        // Only targets that have not started; the guard means there are none.
        assert!(
            CANCEL_POST_TARGETS.contains("status in ('draft', 'queued', 'scheduled')"),
            "{CANCEL_POST_TARGETS}"
        );
        assert!(
            CANCEL_AUTOMATION_POST_TARGETS.contains("status in ('draft', 'queued', 'scheduled')"),
            "{CANCEL_AUTOMATION_POST_TARGETS}"
        );
    }

    #[test]
    fn a_claim_asks_whether_the_post_still_wants_to_be_sent() {
        // The publisher's half: closes the gap between the plan read and the claim.
        assert!(
            CLAIM_TARGET.contains("where id = $1 and status = $2"),
            "the target compare-and-set is gone: {CLAIM_TARGET}"
        );
        // The clause, not the order of the values inside it; the values are asserted below.
        assert!(
            CLAIM_TARGET.contains("p.status not in ("),
            "the claim no longer refuses a post by its own status: {CLAIM_TARGET}"
        );
        // Each refused value on its own, via `is_held`, so this cannot part from `PostStatus`.
        for refused in PostStatus::ALL.iter().filter(|s| s.is_held()) {
            assert!(
                CLAIM_TARGET.contains(&format!("'{}'", refused.as_str())),
                "the claim does not refuse `{refused}`, so a post nobody released can publish: \
                 {CLAIM_TARGET}"
            );
        }
        assert!(
            CLAIM_TARGET.contains("'cancelled'"),
            "the claim does not refuse a cancelled post: {CLAIM_TARGET}"
        );
        assert!(
            CLAIM_TARGET.contains("p.scheduled_time is null or p.scheduled_time <= $3"),
            "a post moved into the future is still claimable: {CLAIM_TARGET}"
        );
        // A negative on purpose: a resumed job legally finds its post `publishing` or `partial`.
        assert!(
            !CLAIM_TARGET.contains("p.status in ('draft', 'queued', 'scheduled')"),
            "this refuses the resume path, where the post is legally `publishing`: {CLAIM_TARGET}"
        );
        // The words: an edit after the plan read must refuse the claim.
        assert!(
            CLAIM_TARGET.contains("p.caption = $4"),
            "an edited caption is still claimable, so the old one publishes: {CLAIM_TARGET}"
        );
        assert!(
            CLAIM_TARGET.contains("p.hashtags = $5"),
            "edited hashtags are still claimable, so the old ones publish: {CLAIM_TARGET}"
        );
        // The same for this target's own words (`0045`, `0116`). The field list is derived from
        // `CopyOverride`'s `Serialize` (no `skip_serializing_if`), so a new column cannot be
        // silently left out the way a hand-written list allows.
        let shape = serde_json::to_value(looptake_core::CopyOverride {
            visibility: Some(looptake_core::Visibility::Private),
            destination: Some("sample".to_owned()),
            ..Default::default()
        })
        .expect("CopyOverride serialises");
        let fields: Vec<String> = shape
            .as_object()
            .expect("an object")
            .keys()
            .map(|camel| {
                // `camelCase` -> `camel_case`.
                let mut snake = String::with_capacity(camel.len() + 2);
                for c in camel.chars() {
                    if c.is_ascii_uppercase() {
                        snake.push('_');
                        snake.push(c.to_ascii_lowercase());
                    } else {
                        snake.push(c);
                    }
                }
                snake
            })
            .collect();
        assert!(
            fields.len() >= 4,
            "harvested {} fields from CopyOverride and expected at least the four columns `0045` \
             and `0116` added; a harvest that has stopped working reports a clean sweep over \
             nothing: {fields:?}",
            fields.len()
        );
        let source = source_of_this_module();
        let binds = source
            .split("pub async fn claim_target_for_publish(")
            .nth(1)
            .expect("claim_target_for_publish is gone from this module");
        for field in &fields {
            assert!(
                CLAIM_TARGET.contains(&format!("{field} is not distinct from $")),
                "`{field}` is not compared by the claim, so an edit to it is still claimable and \
                 the old value publishes: {CLAIM_TARGET}"
            );
            // `is not distinct from`, never `=`: the columns are nullable (null means inherit),
            // and `=` would make every post without an override unclaimable.
            assert!(
                !CLAIM_TARGET.contains(&format!("   and {field} = $")),
                "`{field}` is compared with `=`, which refuses every post that has no override: \
                 {CLAIM_TARGET}"
            );
            // The caller must bind it, or the clause compares a stale positional.
            assert!(
                binds.contains(&format!(".bind(copy.{field}")),
                "`claim_target_for_publish` never binds `copy.{field}`, so the clause comparing it \
                 is asking about a parameter this caller does not supply"
            );
        }
        // The count too: more clauses than fields would compare something no caller binds.
        assert_eq!(
            CLAIM_TARGET.matches("is not distinct from $").count(),
            fields.len(),
            "the claim compares a different number of target columns than `CopyOverride` \
             carries: {CLAIM_TARGET}"
        );
    }

    #[test]
    fn an_open_approval_is_exactly_what_the_claim_refuses() {
        // The statement half of `refuse_unapproved`. Walked over `ApprovalStatus::ALL` so this
        // clause and `ApprovalStatus::may_publish` cannot drift apart.
        for &state in looptake_core::ApprovalStatus::ALL {
            let named_as_publishable =
                CLAIM_TARGET.contains(&format!("p.approval_status = '{}'", state.as_str()));
            assert_eq!(
                named_as_publishable,
                looptake_core::ApprovalStatus::may_publish(Some(state)),
                "`{}` is {} by the claim and {} by ApprovalStatus::may_publish: {CLAIM_TARGET}",
                state.as_str(),
                if named_as_publishable {
                    "allowed"
                } else {
                    "refused"
                },
                if looptake_core::ApprovalStatus::may_publish(Some(state)) {
                    "allowed"
                } else {
                    "refused"
                },
            );
        }
        // `null` is "no approval demanded"; `may_publish(None)` is true and the SQL must agree.
        assert!(
            looptake_core::ApprovalStatus::may_publish(None),
            "may_publish disagrees with the null branch below"
        );
        assert!(
            CLAIM_TARGET.contains("p.approval_status is null or"),
            "a post with no approval demanded of it is unclaimable: {CLAIM_TARGET}"
        );
    }

    #[test]
    fn an_archived_workspaces_target_cannot_be_claimed() {
        // The statement half of `refuse_archived`, asked when the post would go out.
        assert!(
            CLAIM_TARGET.contains("join workspaces w on w.id = p.workspace_id"),
            "{CLAIM_TARGET}"
        );
        assert!(
            CLAIM_TARGET.contains("w.archived_at is null"),
            "an archived brand still publishes: {CLAIM_TARGET}"
        );
        // A join on the primary key, not an `exists`. An invisible workspace claims nothing.
        assert!(
            !CLAIM_TARGET.contains("exists (select 1 from workspaces"),
            "the workspace is a key lookup, not a search: {CLAIM_TARGET}"
        );
    }

    #[test]
    fn a_decision_about_a_post_whose_upload_has_started_is_refused() {
        // Membership is asserted in
        // `every_statement_that_changes_a_post_at_its_slot_asks_the_target_rows`. Here: the
        // compare-and-set on the column itself, which guards against a second reviewer.
        assert!(
            SET_APPROVAL.contains("where id = $1 and approval_status = $2"),
            "{SET_APPROVAL}"
        );
        // `REOPEN_APPROVAL` does not carry it: both callers passed it earlier in the transaction.
        assert!(
            !REOPEN_APPROVAL.contains("post_targets"),
            "the re-open should not repeat a guard its callers have already passed: \
             {REOPEN_APPROVAL}"
        );
    }

    #[test]
    fn an_edit_that_changes_only_the_target_words_still_withdraws_the_decision() {
        // A source scan, because no test executes this SQL. `perPlatform` writes `post_targets`
        // and leaves `posts.caption` alone, so `changed` must include the target words or a
        // target edit keeps an approval about different words.
        let source = source_of_this_module();
        let body = source
            .split("pub async fn edit_post(")
            .nth(1)
            .expect("edit_post is gone from this module");
        let changed = body
            .split("let changed =")
            .nth(1)
            .expect("edit_post no longer computes whether anything changed");
        let statement = &changed[..changed.find(';').unwrap_or(changed.len())];
        assert!(
            statement.contains("target_copy"),
            "the re-open comparison reads the post row only, so a target edit keeps an \
             approval a reviewer gave about different words: {statement}"
        );
        // Both readings are taken, or the comparison is a value compared with itself.
        assert!(
            body.contains("let before_targets = list_targets(scope, id)")
                && body.contains("after_targets = list_targets(scope, id)"),
            "edit_post no longer reads the targets on both sides of its write"
        );
    }

    #[test]
    fn every_writer_that_races_the_claim_takes_the_posts_row_lock_first() {
        // `EDIT_TEXT` and `CLAIM_TARGET` each write the table the other reads, so at READ COMMITTED
        // both can succeed. The lock orders them only if taken first, as its own statement, in the
        // same transaction; this asserts that position in the source.
        assert_eq!(
            LOCK_POST, "select id from posts where id = $1 for update",
            "the lock must be a statement of its own; see LOCK_POST for why it cannot be folded"
        );
        let source = source_of_this_module();
        for (function, statement) in [
            ("pub async fn cancel(", "sqlx::query(CANCEL_POST)"),
            ("pub async fn reschedule(", "sqlx::query(RESCHEDULE)"),
            ("pub async fn edit_post(", "sqlx::query(EDIT_TEXT)"),
            ("pub async fn set_approval(", "sqlx::query(SET_APPROVAL)"),
            (
                "pub async fn claim_target_for_publish(",
                "sqlx::query(CLAIM_TARGET)",
            ),
        ] {
            let body = source
                .split(function)
                .nth(1)
                .unwrap_or_else(|| panic!("{function} is gone from this module"));
            let lock = body
                .find("lock_post(scope,")
                .unwrap_or_else(|| panic!("{function} no longer takes the post's row lock"));
            let guarded = body
                .find(statement)
                .unwrap_or_else(|| panic!("{function} no longer runs {statement}"));
            assert!(
                lock < guarded,
                "{function} takes its lock after {statement}, which orders nothing: a snapshot is \
                 taken before a statement blocks"
            );
        }
        // The lock must fail closed on a missing post.
        let helper = source
            .split("async fn lock_post(")
            .nth(1)
            .expect("lock_post is gone");
        assert!(
            helper[..helper.find("\n}\n").unwrap_or(helper.len())].contains("DbError::NotFound"),
            "lock_post no longer refuses a post that is not there"
        );
    }

    /// Blank every comment body and every string-literal body, keeping byte offsets and newlines.
    ///
    /// A source scan of raw text answers "does this spelling appear", and a comment or literal
    /// can carry the spelling. Blanking rather than deleting keeps byte offsets, which the
    /// ordering scans compare.
    ///
    /// A lexer, not a parser: handles `//`, unnested `/* */`, `"…"` with escapes, `r"…"`/`r#"…"#`,
    /// and steps over character literals so `'"'` cannot open a string. A second copy lives in
    /// `apps/worker/src/postgres.rs`'s tests, to avoid a public test-only function in this crate.
    fn blank_comments_and_literals(source: &str) -> String {
        fn blank(out: &mut [u8], from: usize, to: usize) {
            for byte in &mut out[from..to] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        let src = source.as_bytes();
        let mut out = src.to_vec();
        let mut i = 0_usize;
        while i < src.len() {
            match src[i] {
                b'/' if src.get(i + 1) == Some(&b'/') => {
                    let end = src[i..]
                        .iter()
                        .position(|byte| *byte == b'\n')
                        .map_or(src.len(), |at| i + at);
                    blank(&mut out, i, end);
                    i = end;
                }
                b'/' if src.get(i + 1) == Some(&b'*') => {
                    let mut at = i + 2;
                    while at + 1 < src.len() && !(src[at] == b'*' && src[at + 1] == b'/') {
                        at += 1;
                    }
                    let end = (at + 2).min(src.len());
                    blank(&mut out, i, end);
                    i = end;
                }
                // `r"…"` and `r#"…"#`, only where the `r` starts a token.
                b'r' if i == 0 || !(src[i - 1].is_ascii_alphanumeric() || src[i - 1] == b'_') => {
                    let mut at = i + 1;
                    let mut hashes = 0_usize;
                    while src.get(at) == Some(&b'#') {
                        hashes += 1;
                        at += 1;
                    }
                    if src.get(at) != Some(&b'"') {
                        i += 1;
                        continue;
                    }
                    let open = at + 1;
                    let mut end = src.len();
                    let mut scan = open;
                    while scan < src.len() {
                        if src[scan] == b'"'
                            && (0..hashes).all(|h| src.get(scan + 1 + h) == Some(&b'#'))
                        {
                            end = scan;
                            break;
                        }
                        scan += 1;
                    }
                    blank(&mut out, open, end);
                    i = (end + 1 + hashes).min(src.len());
                }
                b'"' => {
                    let open = i + 1;
                    let mut at = open;
                    while at < src.len() {
                        if src[at] == b'\\' {
                            at += 2;
                            continue;
                        }
                        if src[at] == b'"' {
                            break;
                        }
                        at += 1;
                    }
                    let end = at.min(src.len());
                    blank(&mut out, open, end);
                    i = (end + 1).min(src.len());
                }
                // A character literal only in the two shapes below; otherwise a lifetime.
                b'\'' => {
                    if src.get(i + 1) == Some(&b'\\') {
                        let end = src[i + 1..]
                            .iter()
                            .position(|byte| *byte == b'\'')
                            .map_or(src.len(), |at| i + 1 + at + 1);
                        i = end;
                    } else if src.get(i + 2) == Some(&b'\'') {
                        i += 3;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        String::from_utf8(out).unwrap_or_else(|_| source.to_owned())
    }

    #[test]
    fn the_stripper_blanks_the_places_a_needle_can_hide_and_nothing_else() {
        // Tested directly, because a stripper bug only shows when a needle falls in a blanked span.
        let source = concat!(
            "let a = call_me(); // call_me()\n",
            "let b = \"call_me()\";\n",
            "let c = r#\"call_me()\"#;\n",
            "/* call_me() */\n",
            "let d = '\"';\n",
            "let e: &'static str = \"x\";\n",
            "call_me();\n"
        );
        let stripped = blank_comments_and_literals(source);
        // Two real calls survive; the four decoys do not.
        assert_eq!(
            stripped.matches("call_me()").count(),
            2,
            "the stripper let a decoy through or ate a call: {stripped}"
        );
        // Offsets and lines are preserved, for the ordering assertions.
        assert_eq!(stripped.len(), source.len());
        assert_eq!(stripped.lines().count(), source.lines().count());
        // The character literal must not open a string, or the last call would be blanked.
        assert!(
            stripped.trim_end().ends_with("call_me();"),
            "a character literal opened a string: {stripped}"
        );
    }

    /// This module's own source, comments and string-literal bodies blanked.
    ///
    /// Comments and literals are blanked in place, so a scan finds code only and byte offsets
    /// match the real file.
    fn source_of_this_module() -> String {
        blank_comments_and_literals(include_str!("posts.rs"))
    }

    #[test]
    fn a_move_that_names_no_zone_keeps_the_one_the_post_was_written_in() {
        // Absent is not empty: a move that names no zone keeps the stored one.
        assert!(
            RESCHEDULE.contains("timezone = coalesce($3, timezone)"),
            "{RESCHEDULE}"
        );
    }

    #[test]
    fn re_opening_an_approval_is_a_compare_and_set_that_clears_the_decider() {
        // A compare-and-set on `approved`, so a concurrent reviewer wins or loses cleanly. The
        // decider is nulled, not replaced by the rescheduler; `0032`'s
        // `posts_approval_decided_has_time` allows a null decision time for `pending`.
        assert!(
            REOPEN_APPROVAL.contains("where id = $1 and approval_status = 'approved'"),
            "{REOPEN_APPROVAL}"
        );
        assert!(
            REOPEN_APPROVAL.contains("approval_decided_by = null"),
            "{REOPEN_APPROVAL}"
        );
        assert!(
            REOPEN_APPROVAL.contains("approval_decided_at = null"),
            "{REOPEN_APPROVAL}"
        );
        assert!(
            REOPEN_APPROVAL.contains("approval_status = 'pending'"),
            "{REOPEN_APPROVAL}"
        );
        let constraint = include_str!("../migrations/0032_post_approval.sql");
        assert!(
            constraint.contains(
                "check (approval_status is null or approval_status = 'pending' or \
                 approval_decided_at is not null)"
            ),
            "the constraint that makes a null decision time legal for `pending` has moved, and \
             this statement writes exactly that pair"
        );
    }

    #[test]
    fn the_move_statements_return_every_column_the_mapper_reads() {
        // `map` reads the whole row; a missing column would fail at `row.col`.
        for column in POST_COLUMNS.split(',').map(str::trim) {
            assert!(
                RESCHEDULE.contains(column),
                "`{column}` missing from the reschedule"
            );
            assert!(
                REOPEN_APPROVAL.contains(column),
                "`{column}` missing from the approval re-open"
            );
        }
    }

    #[test]
    fn the_note_a_re_opened_approval_carries_names_the_instant_it_was_moved_to() {
        // One constant, so the SQL store and the memory double phrase it the same way.
        let at = "2026-09-01T09:00:00Z"
            .parse::<DateTime<Utc>>()
            .expect("an instant");
        let note = reopened_note(at);
        assert!(note.contains("2026-09-01T09:00:00+00:00"), "{note}");
        assert!(note.contains("re-opened"), "{note}");
    }

    /// This file, for the scans that read the chain a statement is run through.
    const THIS_FILE: &str = include_str!("posts.rs");

    #[test]
    fn the_synthetic_media_columns_are_added_without_a_backfill() {
        // `0046` must not backfill the synthetic-media columns: nothing was ever sent for them,
        // so any value would be a statement no customer made. (`0036` could backfill
        // `made_for_kids = false` because that literal had been sent.)
        //
        // Reads every migration from `0046` on, case-insensitively, since a backfill would arrive
        // in a later file.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut checked = 0_usize;
        let mut zero_zero_four_six = None;
        for entry in std::fs::read_dir(&dir).expect("crates/db/migrations must be readable") {
            let path = entry.expect("a directory entry").path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("sql") {
                continue;
            }
            let name = path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .expect("a utf-8 file name")
                .to_owned();
            // Earlier files predate these columns.
            if name.as_str() < "0046" {
                continue;
            }
            let sql = std::fs::read_to_string(&path).expect("a readable migration");
            let lower = sql.to_lowercase();
            for column in ["ai_generated", "contains_synthetic_media"] {
                for table in ["posts", "automations"] {
                    assert!(
                        !lower.contains(&format!("update {table} set {column}")),
                        "{name} backfills {table}.{column}, which writes a statement nobody made \
                         onto every row that predates the column. `0036` could backfill \
                         `made_for_kids = false` because `false` was a record of the literal this \
                         build had already sent; nothing was ever sent for these two, so there is \
                         no value that is not an invention"
                    );
                    // `set not null` would force a value onto every existing row: a backfill too.
                    assert!(
                        !lower.contains(&format!(
                            "alter table {table} alter column {column} set not null"
                        )),
                        "{name} makes {table}.{column} `not null`, which is the backfill wearing \
                         a schema change's clothes: not stated is one of three answers"
                    );
                }
            }
            if name.starts_with("0046") {
                zero_zero_four_six = Some(sql);
            }
            checked += 1;
        }
        // A floor, so a reader that stops matching cannot report a clean sweep over nothing.
        assert!(
            checked >= 1,
            "no migration at or after 0046 was read; this test measured nothing"
        );
        let m0046 = zero_zero_four_six.expect("0046 is the migration that adds these columns");
        for column in ["ai_generated", "contains_synthetic_media"] {
            for table in ["posts", "automations"] {
                assert!(
                    m0046.contains(&format!("alter table {table} add column {column} boolean;")),
                    "{table}.{column} is not added by 0046"
                );
            }
        }
        // Nullable: `not null default false` would be a backfill by another route.
        assert!(!m0046.to_lowercase().contains("not null"), "{m0046}");
    }

    #[test]
    fn withdrawing_a_declaration_is_a_value_the_statement_can_express() {
        // Null means "not stated", so `coalesce` would leave no way to withdraw an answer.
        for column in [
            "made_for_kids = $2",
            "branded_content = $3",
            "brand_organic = $4",
            "ai_generated = $5",
            "contains_synthetic_media = $6",
        ] {
            assert!(
                EDIT_DECLARATIONS.contains(column),
                "`{column}` is not assigned: {EDIT_DECLARATIONS}"
            );
        }
        assert!(
            !EDIT_DECLARATIONS.contains("coalesce"),
            "a `coalesce` here makes a withdrawn declaration unexpressible: {EDIT_DECLARATIONS}"
        );
        // All five or none, as `PATCH /automations/{id}` publishes.
        assert_eq!(
            crate::bind_audit::placeholders(EDIT_DECLARATIONS),
            6,
            "the id and the five answers, or this is not a whole-object replacement"
        );
        // It moves nothing else.
        for forbidden in ["set status", "scheduled_time =", "caption =", "hashtags ="] {
            assert!(
                !EDIT_DECLARATIONS.contains(forbidden),
                "the declaration write touches `{forbidden}`: {EDIT_DECLARATIONS}"
            );
        }
    }

    #[test]
    fn the_declaration_write_binds_as_many_values_as_it_names() {
        // Six binds and six placeholders, read from the call site.
        crate::bind_audit::assert_agree(THIS_FILE, "EDIT_DECLARATIONS", EDIT_DECLARATIONS);
    }

    #[test]
    fn changing_a_declaration_withdraws_a_decision_somebody_made_about_it() {
        // A source scan, because no test executes this SQL. `changed` must include the
        // declarations, or flipping an approved post's `aiGenerated` keeps the approval.
        let source = source_of_this_module();
        let body = source
            .split("pub async fn edit_post(")
            .nth(1)
            .expect("edit_post is gone from this module");
        let changed = body
            .split("let changed =")
            .nth(1)
            .expect("edit_post no longer computes whether anything changed");
        let statement = &changed[..changed.find(';').unwrap_or(changed.len())];
        assert!(
            statement.contains("declarations"),
            "the re-open comparison does not read the declarations, so flipping an approved \
             post's AI answer keeps the approval it was given under the other one: {statement}"
        );
        // Compared against stored values, not the request.
        assert!(
            statement.contains("before.declarations"),
            "the comparison is against something other than what was stored: {statement}"
        );
    }

    #[test]
    fn the_post_insert_binds_as_many_values_as_it_names() {
        // Without a database, this is what catches a column added to `INSERT_POST` without its
        // `.bind`.
        crate::bind_audit::assert_agree(THIS_FILE, "INSERT_POST", INSERT_POST);
        // A floor, so a reader that stops matching cannot report agreement between two zeroes.
        assert!(
            crate::bind_audit::placeholders(INSERT_POST) >= 21,
            "this statement has lost placeholders rather than gained them"
        );
    }

    #[test]
    fn the_column_lists_and_the_mappers_agree() {
        for column in POST_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_POST.contains(column),
                "`{column}` missing from the post read"
            );
            assert!(
                INSERT_POST.contains(column),
                "`{column}` missing from the post insert"
            );
        }
        for column in TARGET_COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_TARGETS.contains(column),
                "`{column}` missing from the target read"
            );
            assert!(
                INSERT_TARGET.contains(column),
                "`{column}` missing from the target insert"
            );
        }
    }

    #[test]
    fn a_decision_that_says_nothing_about_the_note_cannot_erase_it() {
        // An unconditional `approval_note = $6` erased the refusal reason on a re-open with no
        // reason typed, and the note is the only record of it.
        assert!(
            !SET_APPROVAL.contains("approval_note = $6"),
            "the note is assigned unconditionally again: {SET_APPROVAL}"
        );
        assert!(
            SET_APPROVAL.contains("approval_note = case when $7::boolean then $6::text"),
            "the note must be written only when the caller said something about it: {SET_APPROVAL}"
        );
        // `coalesce` is wrong too: the note could never be cleared.
        assert!(
            !SET_APPROVAL.contains("coalesce($6"),
            "coalesce keeps the note for ever; see NoteUpdate: {SET_APPROVAL}"
        );
    }

    #[test]
    fn the_attach_is_bounded_by_the_workspace() {
        // RLS keys on `team_id`, so without this clause a link for workspace A could attach a post
        // from workspace B in the same team.
        assert!(
            ATTACH_TO_BATCH.contains("and workspace_id = $2"),
            "the attach is not bounded by the batch's workspace: {ATTACH_TO_BATCH}"
        );
        // The tenant policy is not a substitute for these guards.
        assert!(
            ATTACH_TO_BATCH.contains("and approval_status = 'pending'")
                && ATTACH_TO_BATCH.contains("and approval_batch_id is null"),
            "the attach lost a guard: {ATTACH_TO_BATCH}"
        );
    }

    #[test]
    fn the_three_note_cases_are_not_two() {
        // `Keep` and `Clear` both carry no text but must stay distinct.
        assert_eq!(NoteUpdate::Keep.text(), None);
        assert_eq!(NoteUpdate::Clear.text(), None);
        assert_ne!(NoteUpdate::Keep, NoteUpdate::Clear);
        assert_eq!(
            NoteUpdate::Set("off-brand".to_owned()).text(),
            Some("off-brand")
        );
    }

    #[test]
    fn the_influencer_filter_is_on_the_page_and_on_the_count_that_sizes_it() {
        // Lists the posts published under a withdrawn likeness (`looptake_core::consent`). The
        // filter must be on both the page and its count, or `pagination.total` disagrees.
        for sql in [SELECT_POSTS, COUNT_POSTS] {
            assert!(
                sql.contains("($6::uuid is null or influencer_id = $6)"),
                "the influencer axis must be on both statements: {sql}"
            );
        }
        assert_eq!(
            SELECT_POSTS.matches("influencer_id = $6").count(),
            COUNT_POSTS.matches("influencer_id = $6").count(),
            "the page and the count filter differently"
        );

        // Without `::uuid` Postgres cannot infer the type from `$6 is null`, and the statement
        // fails to prepare.
        assert!(SELECT_POSTS.contains("$6::uuid is null"), "{SELECT_POSTS}");

        // `Page::bind` appends limit then offset, so they must follow the last filter.
        assert!(
            SELECT_POSTS.trim_end().ends_with("limit $7 offset $8"),
            "{SELECT_POSTS}"
        );
    }

    #[test]
    fn the_approval_filter_asks_the_column_a_question_it_can_answer() {
        // `none` is not a permitted column value, so it must become a null test.
        for sql in [SELECT_POSTS, COUNT_POSTS] {
            assert!(
                sql.contains("case when $5 = 'none' then approval_status is null"),
                "`none` must be answered as a null test: {sql}"
            );
            assert!(
                sql.contains("$5::text is null"),
                "an absent filter must mean every post: {sql}"
            );
        }
        // The page and its total must agree.
        assert_eq!(
            SELECT_POSTS.matches("approval_status is null").count(),
            COUNT_POSTS.matches("approval_status is null").count(),
            "the page and the count filter differently"
        );
    }

    #[test]
    fn the_approval_filter_matches_exactly_the_state_it_names() {
        use looptake_core::ApprovalStatus as A;
        let states = [None, Some(A::Pending), Some(A::Approved), Some(A::Rejected)];
        for state in states {
            assert_eq!(
                ApprovalFilter::Pending.matches(state),
                state == Some(A::Pending)
            );
            assert_eq!(
                ApprovalFilter::Rejected.matches(state),
                state == Some(A::Rejected)
            );
            // `none` is "nobody was asked", not "not yet approved".
            assert_eq!(ApprovalFilter::None.matches(state), state.is_none());
        }
        for filter in [
            ApprovalFilter::Pending,
            ApprovalFilter::Rejected,
            ApprovalFilter::None,
        ] {
            assert_eq!(ApprovalFilter::parse(filter.as_str()), Some(filter));
        }
        assert_eq!(ApprovalFilter::parse("approved"), None);
        assert_eq!(ApprovalFilter::parse(""), None);
    }

    #[test]
    fn the_handle_write_is_guarded_by_the_statement_because_the_machine_refuses_the_edge() {
        // A `publishing -> publishing` edge would be the double-post, so `RECORD_TARGET_HANDLE`
        // guards in its `where` instead.
        assert!(
            !PostStatus::Publishing.can_transition_to(PostStatus::Publishing),
            "a self-edge on `publishing` makes `set_target_status` able to express this write, and \
             makes 'already publishing, publish again' read as legal"
        );

        // The precondition is in the `where`: a settled target gets no handle.
        assert!(
            RECORD_TARGET_HANDLE.contains("where id = $1 and status = 'publishing'"),
            "the guard is the statement's own, not the caller's: {RECORD_TARGET_HANDLE}"
        );
        // One column only. Sliced to the assignment list, because `status` appears in the `where`
        // and every column in `returning`.
        let (assignments, _) = RECORD_TARGET_HANDLE
            .split_once("\n where")
            .expect("the statement has a where clause");
        let assignments = assignments
            .split_once("set ")
            .expect("the statement has a set clause")
            .1;
        assert_eq!(assignments.trim(), "platform_post_id = $2");
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        for sql in [
            SELECT_POSTS,
            SELECT_POST,
            SELECT_DUE,
            SELECT_TARGETS,
            SET_POST_STATUS,
        ] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(INSERT_POST.contains("team_id"), "the insert must stamp it");
        assert!(
            INSERT_TARGET.contains("team_id"),
            "and so must the target insert"
        );
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// A post with only the two fields the window rule reads set to anything meaningful.
    ///
    /// `schedule_kind` tracks `scheduled_time`, because `0014`'s CHECK refuses `scheduled` with a
    /// null time.
    fn at(scheduled: Option<&str>, created: &str) -> Post {
        let parse = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .expect("an rfc3339 fixture")
                .with_timezone(&Utc)
        };
        Post {
            id: PostId::nil(),
            workspace_id: WorkspaceId::nil(),
            content_id: None,
            status: PostStatus::Scheduled,
            render_status: RenderStatus::Ready,
            schedule_kind: if scheduled.is_some() {
                ScheduleKind::Scheduled
            } else {
                ScheduleKind::Asap
            },
            scheduled_time: scheduled.map(parse),
            timezone: "UTC".to_owned(),
            caption: String::new(),
            hashtags: Vec::new(),
            owner_type: OwnerType::Brand,
            influencer_id: None,
            automation_id: None,
            idempotency_key: None,
            approval_status: None,
            approval_batch_id: None,
            approval_decided_by: None,
            approval_decided_at: None,
            approval_note: None,
            sandbox: false,
            declarations: looptake_core::Declarations::default(),
            published_at: None,
            last_error: None,
            created_at: parse(created),
            updated_at: parse(created),
        }
    }

    /// The rule `Post::in_window` exists to state once, checked against the statement it mirrors.
    ///
    /// `SELECT_FOR_AUTOMATION` has no date filter, so the automation arm applies the window in
    /// Rust. Without a database, this asserts the Rust and the SQL agree.
    #[test]
    fn the_window_rule_and_the_statement_it_mirrors_agree_about_both_bounds() {
        // Both bounds coalesce and are inclusive. Whitespace is normalised first.
        let sql: String = SELECT_POSTS
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            sql.contains("coalesce(scheduled_time, created_at) >= $3"),
            "the lower bound no longer coalesces or is no longer inclusive: {sql}"
        );
        assert!(
            sql.contains("coalesce(scheduled_time, created_at) <= $4"),
            "the upper bound no longer coalesces or is no longer inclusive: {sql}"
        );

        let from = Some(
            DateTime::parse_from_rfc3339("2026-03-10T00:00:00Z")
                .expect("a bound")
                .with_timezone(&Utc),
        );
        let to = Some(
            DateTime::parse_from_rfc3339("2026-03-20T00:00:00Z")
                .expect("a bound")
                .with_timezone(&Utc),
        );

        // An unscheduled post is placed by its creation day, not admitted to every window.
        assert!(
            at(None, "2026-03-15T09:00:00Z").in_window(from, to),
            "an unscheduled post made inside the window is in it"
        );
        assert!(
            !at(None, "2026-03-01T09:00:00Z").in_window(from, to),
            "an unscheduled post made before the window is not in it"
        );
        assert!(
            !at(None, "2026-03-25T09:00:00Z").in_window(from, to),
            "an unscheduled post made after the window is not in it"
        );

        // Both bounds are inclusive, to the exact instant.
        assert!(
            at(Some("2026-03-10T00:00:00Z"), "2026-01-01T00:00:00Z").in_window(from, to),
            "a post at exactly `from` is in the window"
        );
        assert!(
            at(Some("2026-03-20T00:00:00Z"), "2026-01-01T00:00:00Z").in_window(from, to),
            "a post at exactly `to` is in the window"
        );

        // A scheduled time overrides the creation date in both directions.
        assert!(
            !at(Some("2026-03-25T00:00:00Z"), "2026-03-15T00:00:00Z").in_window(from, to),
            "a post made inside the window and scheduled outside it is out"
        );
        assert!(
            at(Some("2026-03-15T00:00:00Z"), "2026-01-01T00:00:00Z").in_window(from, to),
            "a post made outside the window and scheduled inside it is in"
        );

        // An absent bound is not a bound.
        assert!(at(None, "1999-01-01T00:00:00Z").in_window(None, None));
        assert!(at(None, "1999-01-01T00:00:00Z").in_window(None, to));
        assert!(!at(None, "1999-01-01T00:00:00Z").in_window(from, None));
    }

    /// The two readers of the rule both go through it, rather than spelling it out again.
    ///
    /// Reads the two store modules as text, because they are in another crate.
    #[test]
    fn neither_store_spells_the_window_out_instead_of_calling_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|crates| crates.parent())
            .expect("the workspace root")
            .join("apps/api/src/store");
        for name in ["pg.rs", "memory.rs"] {
            let source = std::fs::read_to_string(root.join(name))
                .unwrap_or_else(|_| panic!("{name} is readable"));
            assert!(
                source.contains("in_window(filter.from, filter.to)"),
                "{name} no longer calls the shared window rule"
            );
            assert!(
                !source.contains("scheduled_time.is_none_or(|at| at >= bound)")
                    && !source.contains("scheduled_time.is_none_or(|at| at < bound)"),
                "{name} has grown its own copy of the window back, and that copy is the defect: \
                 an unscheduled post matches every window and a post at exactly `to` is dropped"
            );
        }
    }
}
