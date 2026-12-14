//! Publish a post through `ViceVox` to every account it selected, **exactly once per account,
//! ever**.
//!
//! A duplicate post cannot be recalled; a missing one can be re-queued, so every ambiguous case
//! resolves to "do not send". Idempotency lives in the `post_targets` row via [`TargetClaim`]:
//! `Claimed` publishes, `Resume` polls only, `Unresolved` (publishing, no handle) is quarantined,
//! `Settled` is skipped. Everything that can fail runs before the claim, including the upload to
//! `ViceVox` ([`prepare`]); a terminal pre-claim failure is settled `failed` on the row
//! ([`record_refusal`]). Each target settles on its own.

use std::time::Duration;

use bytes::Bytes;
use looptake_core::{AccountId, PostId, PostStatus};
use looptake_db::jobs::Job;
use looptake_providers::{
    Interaction, ProviderError, PublishCopy, PublishReceipt, PublishRequest, TikTokOptions,
    UploadSource,
};
use looptake_storage::StorageKey;
use serde::Deserialize;
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, reconnect_if_refused, team};
use crate::ports::{HoldReason, PublishOutcome, PublishPlan, PublishTarget, TargetClaim};

/// How long an attempt waits, in seconds, after finding the post's words changed under it.
///
/// The edit is already committed, so only a fresh read is needed. Not a re-read inside this job:
/// that would mix two versions of the plan in one loop.
const EDITED_RETRY_IN: Duration = Duration::from_secs(5);

/// What the customer and the operator are told about a target this worker refused to re-send.
///
/// Customer-visible via `PostTarget.error` in `GET /posts/{id}`; it says what is unknown so a person
/// can decide whether to post again.
pub const QUARANTINE_MESSAGE: &str = "a previous attempt started this publish and did not report \
    back, so it was not retried: the video may or may not have reached the platform. Check the \
    account and re-post if it did not.";

/// The prefix on the id a sandboxed target records instead of `ViceVox`'s.
///
/// Prefixed so nothing downstream can mistake a rehearsal for a real post.
pub const SANDBOX_ID_PREFIX: &str = "sandbox_";

/// What a sandboxed target's row says happened.
pub const SANDBOX_MESSAGE: &str = "this post was created with an lt_test_ key, so it was recorded \
    as published without being sent to ViceVox.";

/// What a customer reads on a target whose account was disconnected before its slot arrived.
///
/// Says what to do, rather than the operator-facing "no stored access token". Says "post it again",
/// not "retry", because [`PostStatus::Failed`] is terminal.
pub const DISCONNECTED_MESSAGE: &str = "this account was disconnected before the post's scheduled \
    time arrived, so nothing was sent to ViceVox. Reconnect the account and post it again.";

/// What a customer reads on a target whose publish `ViceVox` accepted and then refused to report on.
///
/// The action may have posted, so it says to look before posting again. The refusal follows it.
pub const POLL_REFUSED_MESSAGE: &str = "ViceVox accepted this post and then refused to report its \
    result, so it may or may not be live. Check the account before posting it again.";

/// What a publish job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishPayload {
    /// The post to publish.
    pub post_id: PostId,
    /// Whether this publish was authorised by a credential that may reach an audience.
    ///
    /// `true` means it may **not** (an `lt_test_` key): every target gets a simulated receipt and
    /// neither `ViceVox` nor the vault is touched. Absent means `false`.
    #[serde(default)]
    pub sandbox: bool,

    /// TikTok's three interaction switches, as the request or the automation set them. `ViceVox`
    /// sends them to TikTok accounts.
    ///
    /// Carried on the payload, like [`Self::sandbox`], because the request body is gone by the time
    /// this job runs.
    #[serde(default)]
    pub tiktok_options: Option<TikTokOptions>,
}

/// What happened to one target, for the job result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetReport {
    /// The target row.
    pub target_id: Uuid,
    /// The `ViceVox` account it went to.
    pub account_id: AccountId,
    /// One of `posted`, `failed`, `quarantined`, `skipped`, `sandboxed`, `pending`.
    pub outcome: &'static str,
    /// The network's id for the post, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    /// What went wrong, when something did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Publish one post.
///
/// # Errors
///
/// [`WorkerError`]. Retriable only when a target is genuinely unfinished: `ViceVox` is still
/// posting it, or rate limited us. Everything else is settled on the row and the job succeeds,
/// because retrying a refusal only burns the attempt budget.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: PublishPayload = payload(job)?;

    // Start this team's repair sweep, if it is not already running. See
    // [`crate::jobs::reconcile::ensure_scheduled`] for why it starts here.
    crate::jobs::reconcile::ensure_scheduled(context, job, team).await;

    let plan = context.posts.publish_plan(team, input.post_id).await?;
    let interaction = input.tiktok_options.unwrap_or_default().interaction();

    if plan.status.is_poll_terminal() && plan.status != PostStatus::Partial {
        // Posted, failed or cancelled. A retry of a settled post is exactly the shape of a
        // double-post, so it stops here rather than at the target loop.
        return Err(WorkerError::skipped(format!(
            "the post is already `{}`",
            plan.status.as_str()
        )));
    }

    // The queue's `run_at` is the primary schedule; this is the backstop for a job whose post was
    // rescheduled after it was queued. Publishing early is a real failure — a launch post that
    // goes out the night before is not recoverable either.
    if let Some(at) = plan.scheduled_time {
        let now = context.now();
        if at > now {
            let wait = (at - now).to_std().unwrap_or(Duration::from_mins(1));
            // A deferral is retriable and its hint is clamped to the backoff cap, so a wait longer than the
            // cap would spend every attempt and bury a post that was only moved. Inside the cap, defer
            // exactly (clock skew). Beyond it, skip: no budget spent, the dedupe key (partial on
            // `pending`/`running`) is released, and `jobs::reconcile` re-enqueues the post when it is due.
            if wait > context.backoff.cap() {
                return Err(WorkerError::skipped(format!(
                    "this post is scheduled for {at}, which is further out than this job can wait \
                     for; the reconcile sweep will queue it when it is due"
                )));
            }
            return Err(WorkerError::deferred(
                format!("this post is scheduled for {at}"),
                wait,
            ));
        }
    }

    // The author's own answer first: a post that is still a draft is not one anybody else has been
    // asked about yet. See `refuse_held`.
    refuse_held(&plan)?;
    // Before the first target is claimed, before the vault, before `ViceVox`. See
    // `refuse_unapproved`.
    refuse_unapproved(&plan)?;
    // And immediately after it, for the same reason and at the same depth: both are "a human
    // decided something about this post after the job was queued". See `refuse_archived`.
    refuse_archived(&plan)?;
    // And the third of the same sentence: the customer stopped the schedule this slot belongs to.
    // See `refuse_paused` — including why it is not the guard, and which statement is.
    refuse_paused(&plan)?;

    let Some(media_key) = plan.media_key.clone() else {
        // The render owns producing this. A publisher that waited for it would hold a lease on
        // work it is not doing, and the customer would see `publishing` on a post with no video.
        return Err(WorkerError::payload(
            "this post has no rendered video to publish",
        ));
    };

    let mut reports = Vec::with_capacity(plan.targets.len());
    let mut unfinished: Option<WorkerError> = None;

    for target in &plan.targets {
        match publish_target(
            context,
            team,
            &plan,
            target,
            &media_key,
            input.sandbox,
            interaction,
        )
        .await
        {
            Ok(report) => reports.push(report),
            Err(error) => {
                // Recorded and carried, not raised: the remaining targets are independent accounts
                // and a rate limit on one must not cost the customer the others.
                reports.push(TargetReport {
                    target_id: target.id,
                    account_id: target.account_id,
                    outcome: "pending",
                    remote_id: None,
                    error: Some(error.to_string()),
                });
                if unfinished.is_none() {
                    unfinished = Some(error);
                }
            }
        }
    }

    let status = context
        .posts
        .refresh_post_status(team, plan.post_id)
        .await?;

    // Start this team's analytics chain once something is live. See
    // [`crate::jobs::analytics::ensure_scheduled`]. Above the `unfinished` return on purpose:
    // `Partial` has numbers to fetch even while the job retries.
    if !input.sandbox && went_live(status) {
        super::analytics::ensure_scheduled(context, job, team).await;
    }

    if let Some(error) = unfinished {
        // The settled targets are on their rows already; when this job comes back they answer
        // `Settled` and are skipped, so the retry touches only what is actually unfinished.
        tracing::warn!(
            post_id = %plan.post_id,
            %error,
            "some targets are unfinished; the job will be retried"
        );
        return Err(error);
    }

    // `post.published` / `post.failed`, emitted only on a terminal status so a subscriber never gets
    // "published" followed later by "failed". Best effort (see `webhook::emit`): a publish must never
    // be retried because a notification could not be queued.
    if status == PostStatus::Failed && !input.sandbox {
        super::email::notify_post_failed(context, team, plan.workspace_id, plan.post_id).await;
    }
    if let Some(event) = published_event(status) {
        super::webhook::emit(
            context,
            team,
            plan.workspace_id,
            event,
            plan.post_id.as_uuid(),
            serde_json::json!({
                "postId": plan.post_id,
                "workspaceId": plan.workspace_id,
                "status": status.as_str(),
                "sandbox": input.sandbox,
                "targets": reports,
            }),
        )
        .await;
    }

    Ok(serde_json::json!({
        "postId": plan.post_id,
        "status": status.as_str(),
        "sandbox": input.sandbox,
        "targets": reports,
    }))
}

/// What a post whose slot arrived without an approval records.
///
/// Defined on [`HoldReason`] so this check and `PgStore::claim_target` report the same sentence.
pub const UNAPPROVED_MESSAGE: &str = HoldReason::AwaitingApproval.message();

/// What a held draft whose publisher ran anyway records. See [`UNAPPROVED_MESSAGE`] for why the
/// sentence lives on [`HoldReason`].
pub const HELD_MESSAGE: &str = HoldReason::Held.message();

/// Stop a post its author has not finished writing, before anything else is asked about it.
///
/// A held draft can reach a publisher through `render::enqueue_publish`, which deliberately does
/// not check the hold. Asked first, in the same order as `HoldReason::of`. A skip, not a retry:
/// only a human can release it, and `POST /posts/{id}/publish` then queues a fresh publisher.
fn refuse_held(plan: &PublishPlan) -> WorkerResult<()> {
    if !plan.status.is_held() {
        return Ok(());
    }
    tracing::info!(
        post_id = %plan.post_id,
        "refused to publish a post that is still a draft"
    );
    Err(WorkerError::skipped(HELD_MESSAGE.to_owned()))
}

/// What a post a reviewer refused records. See [`UNAPPROVED_MESSAGE`] for why the sentence lives on
/// [`HoldReason`].
pub const REJECTED_MESSAGE: &str = HoldReason::Rejected.message();

/// Stop a post no human has agreed to, at the last possible moment before `ViceVox` is called.
///
/// Checked here as well as in `apps/api` because a job outlives its request: approval can be
/// re-opened after queueing. The post is left `scheduled`, not cancelled, and the job is skipped,
/// not retried; approving queues a fresh publish (`POST /posts/{id}/approve`).
fn refuse_unapproved(plan: &PublishPlan) -> WorkerResult<()> {
    // `None` is "no approval was demanded", which is every post in every workspace that never
    // turned the switch on. It publishes, exactly as it always did.
    if looptake_core::ApprovalStatus::may_publish(plan.approval) {
        return Ok(());
    }
    // Through `HoldReason::of`, so this branch and `PgStore::claim_target` cannot disagree.
    let message = plan.hold().map_or(UNAPPROVED_MESSAGE, HoldReason::message);
    tracing::info!(
        post_id = %plan.post_id,
        approval = plan.approval.map(looptake_core::ApprovalStatus::as_str),
        "refused to publish a post no human has approved"
    );
    Err(WorkerError::skipped(message.to_owned()))
}

/// What a post whose workspace was archived before its slot arrived records. See
/// [`UNAPPROVED_MESSAGE`] for why the sentence lives on [`HoldReason`].
pub const ARCHIVED_MESSAGE: &str = HoldReason::WorkspaceArchived.message();

/// Stop a post whose brand has been archived, at the last possible moment before `ViceVox` is
/// called.
///
/// Archiving cancels nothing (it is reversible), and no archive-time sweep can reach a post already
/// `publishing`, so the check lives here. The post stays `scheduled` and the job is skipped;
/// `POST /workspaces/{id}/archive` reports `withheldPosts` so the skip is visible.
fn refuse_archived(plan: &PublishPlan) -> WorkerResult<()> {
    if !plan.workspace_archived {
        return Ok(());
    }
    tracing::info!(
        post_id = %plan.post_id,
        workspace_id = %plan.workspace_id,
        "refused to publish from an archived workspace"
    );
    Err(WorkerError::skipped(
        HoldReason::WorkspaceArchived.message().to_owned(),
    ))
}

/// What a post whose automation was held before its slot arrived records. See
/// [`UNAPPROVED_MESSAGE`] for why the sentence lives on [`HoldReason`].
pub const PAUSED_MESSAGE: &str = HoldReason::AutomationPaused.message();

/// Stop a post whose automation is being held, at the last cheap moment before `ViceVox` is
/// called.
///
/// A skip completes the job and releases the `post.publish:<id>` dedupe key, which
/// `POST /automations/{id}/resume` relies on to queue exactly one publisher. Not the guard: this
/// plan is several awaits old; `looptake_db::posts::CLAIM_TARGET` makes the binding check.
fn refuse_paused(plan: &PublishPlan) -> WorkerResult<()> {
    if !plan.automation_paused {
        return Ok(());
    }
    tracing::info!(
        post_id = %plan.post_id,
        workspace_id = %plan.workspace_id,
        "refused to publish a post whose automation is paused"
    );
    Err(WorkerError::skipped(
        HoldReason::AutomationPaused.message().to_owned(),
    ))
}

/// Whether at least one of this post's targets is live.
///
/// Derived from the status, not this run's report, so a reclaimed job that reports `skipped` still
/// counts. `Failed` and `Publishing` have nothing to poll.
const fn went_live(status: PostStatus) -> bool {
    matches!(status, PostStatus::Posted | PostStatus::Partial)
}

/// Which of the two post events a settled status is, if it is either.
///
/// `partial` is a publication (live on at least one account); `cancelled` is neither.
fn published_event(status: PostStatus) -> Option<&'static str> {
    match status {
        PostStatus::Posted | PostStatus::Partial => Some("post.published"),
        PostStatus::Failed => Some("post.failed"),
        _ => None,
    }
}

/// Publish to one account, or resume a publish that is already in flight.
async fn publish_target(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    plan: &PublishPlan,
    target: &PublishTarget,
    media_key: &str,
    plan_is_sandboxed: bool,
    interaction: Interaction,
) -> WorkerResult<TargetReport> {
    // Everything that can fail without an audience seeing it happens before the compare-and-set
    // (see the module docs), and only for targets the plan shows as unsent: a `Resume`, `Settled`
    // or `Unresolved` target must not open the vault.
    let prepared = if plan_is_sandboxed
        || !matches!(target.status, PostStatus::Scheduled | PostStatus::Queued)
    {
        None
    } else {
        match prepare(context, team, plan, target, media_key, interaction).await {
            Ok(prepared) => Some(prepared),
            // Terminal, and nothing was posted: settle the reason on the row now, as no later
            // attempt will.
            Err(error) if refusal_settles_on_the_row(&error) => {
                return record_refusal(context, team, plan, target, error).await;
            }
            Err(error) => return Err(error),
        }
    };

    // The plan's text, not the row's: the claim checks the post still says what this attempt
    // prepared.
    let claim = context
        .posts
        .claim_target(team, plan.post_id, target.id, plan.sending_text(target))
        .await?;

    if claim == TargetClaim::Stale {
        // The caption or hashtags were edited after this job read its plan. Nothing was sent.
        // Deferred, not skipped: the post is due now and the new text is committed, so a short deferral
        // re-reads the plan and publishes the corrected words on time.
        return Err(WorkerError::deferred(
            "this post's text was edited after this job read its plan, so the words prepared \
             here are not the ones to publish",
            EDITED_RETRY_IN,
        ));
    }

    if let TargetClaim::Held { reason } = claim {
        // A human is holding this post (approval, archive, pause). Skipped, not deferred: only a person
        // can lift it. The message is the hold reason's own.
        return Err(WorkerError::skipped(reason.message().to_owned()));
    }

    if claim == TargetClaim::Withdrawn {
        // The post was moved or cancelled after the plan read. Skipped, not deferred: a moved post cannot
        // wait on the retry curve, and `jobs::reconcile` re-queues it when due.
        return Err(WorkerError::skipped(
            "this post was cancelled or moved after this job read its plan".to_owned(),
        ));
    }

    if let TargetClaim::Settled { status } = claim {
        return Ok(TargetReport::of(target, "skipped")
            .with_remote_id(target.platform_post_id.clone())
            .settled(status));
    }

    // Sandboxed targets settle here, before the vault or `ViceVox`. After the claim on purpose, so a
    // rehearsal is exactly as idempotent as a real publish.
    if plan_is_sandboxed {
        let receipt_id = format!("{SANDBOX_ID_PREFIX}{}", target.id);
        let outcome = PublishOutcome {
            error: Some(SANDBOX_MESSAGE.to_owned()),
            ..PublishOutcome::posted(receipt_id.clone(), None, context.now())
        };
        context
            .posts
            .settle_target(team, plan.post_id, target.id, &outcome)
            .await?;
        tracing::info!(
            target_id = %target.id,
            "sandboxed: recorded as published without contacting ViceVox"
        );
        return Ok(TargetReport::of(target, "sandboxed").with_remote_id(Some(receipt_id)));
    }

    if claim == TargetClaim::Unresolved {
        // The one window that cannot be resolved. See the module docs for why this stops here
        // rather than sending again.
        let outcome = PublishOutcome::failed(QUARANTINE_MESSAGE);
        context
            .posts
            .settle_target(team, plan.post_id, target.id, &outcome)
            .await?;
        tracing::error!(
            target_id = %target.id,
            "quarantined a publish whose outcome is unknown; it was NOT re-sent"
        );
        return Ok(TargetReport::of(target, "quarantined").with_error(QUARANTINE_MESSAGE));
    }

    // The plaintext key lives only as long as the calls that need it; settled, sandboxed and
    // quarantined targets never open the vault.
    let (credentials, receipt) = if let TargetClaim::Resume { handle } = claim {
        tracing::info!(
            target_id = %target.id,
            "resuming a publish that already reached ViceVox"
        );
        let credentials = context
            .accounts
            .credentials(team, target.account_id)
            .await?;
        (credentials, PublishReceipt::pending(handle))
    } else {
        let prepared = match prepared {
            Some(prepared) => prepared,
            // Unreachable by any transition; prepared rather than unwrapped so it cannot panic.
            None => prepare(context, team, plan, target, media_key, interaction).await?,
        };

        let receipt = match context
            .publisher
            .publish(&prepared.credentials, &prepared.request)
            .await
        {
            Ok(receipt) => receipt,
            Err(error) if settles_on_the_row(&error) => {
                reconnect_if_refused(context, team, &prepared.credentials, &error).await;
                // Terminal refusal: record it on the row, since the job is buried on this attempt and no
                // later one will.
                let outcome = PublishOutcome::failed(error.to_string());
                context
                    .posts
                    .settle_target(team, plan.post_id, target.id, &outcome)
                    .await?;
                tracing::warn!(
                    target_id = %target.id,
                    %error,
                    "ViceVox refused this post; recorded on the target and not retried"
                );
                return Ok(TargetReport::of(target, "failed").with_error(error.to_string()));
            }
            Err(error) => return Err(error.into()),
        };
        // Written *first*. Everything about the reclaim story depends on this line running before
        // anything else can fail.
        context
            .posts
            .record_handle(team, plan.post_id, target.id, &receipt.handle)
            .await?;
        (prepared.credentials, receipt)
    };

    let finished = match poll_until_terminal(context, &receipt, &credentials).await {
        Ok(finished) => finished,
        Err(WorkerError::Provider(error)) if !error.is_retriable() => {
            reconnect_if_refused(context, team, &credentials, &error).await;
            // No later attempt reads this action, so the target settles here rather than staying
            // `publishing`. The handle stays on the row: the post may have gone out.
            let message = format!("{POLL_REFUSED_MESSAGE} {error}");
            let outcome =
                PublishOutcome::failed(message.clone()).with_remote_id(receipt.handle.to_string());
            context
                .posts
                .settle_target(team, plan.post_id, target.id, &outcome)
                .await?;
            tracing::warn!(
                target_id = %target.id,
                %error,
                "ViceVox refused a read of this publish; recorded on the target"
            );
            return Ok(TargetReport::of(target, "failed").with_error(message));
        }
        Err(error) => return Err(error),
    };

    match finished.into_published() {
        Ok(published) => {
            let outcome = PublishOutcome::posted(
                published.remote_id.clone(),
                published.permalink,
                context.now(),
            );
            context
                .posts
                .settle_target(team, plan.post_id, target.id, &outcome)
                .await?;
            Ok(TargetReport::of(target, "posted").with_remote_id(Some(published.remote_id)))
        }
        Err(error) if error.is_retriable() => Err(error.into()),
        Err(error) => {
            // Terminal: the network looked at the video and said no. Settled on the row so the
            // customer sees why, and the job succeeds — retrying a refusal only burns attempts.
            let mut outcome = PublishOutcome::failed(error.to_string());
            if let Some(handle) = &target.platform_post_id {
                outcome = outcome.with_remote_id(handle.clone());
            }
            context
                .posts
                .settle_target(team, plan.post_id, target.id, &outcome)
                .await?;
            Ok(TargetReport::of(target, "failed").with_error(error.to_string()))
        }
    }
}

/// Everything one send needs, opened, uploaded and built before the target is claimed.
struct Prepared {
    /// The account's credentials, opened from the vault for the duration of this publish.
    credentials: looptake_providers::AccountCredentials,
    /// The request `ViceVox` is handed, with the video already uploaded.
    request: PublishRequest,
}

impl std::fmt::Debug for Prepared {
    /// Hand-written for the reason `AccountCredentials` has one: the only field worth printing is
    /// the one that must never be printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared").finish_non_exhaustive()
    }
}

/// Open the credentials, build the request and upload the video, without touching the target row.
///
/// Runs before the compare-and-set so these failures (disconnected account, refused key, caption
/// too long, missing video) are never mistaken for a worker that died mid-send. The upload reaches
/// no audience, so its failure is retried or settled like any other failure here.
async fn prepare(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    plan: &PublishPlan,
    target: &PublishTarget,
    media_key: &str,
    interaction: Interaction,
) -> WorkerResult<Prepared> {
    let credentials = context
        .accounts
        .credentials(team, target.account_id)
        .await?;
    let request = build_request(context, plan, target, media_key, interaction).await?;

    // Checked before the upload so a caption the account's network will refuse costs nothing and
    // fails with the limit it breaks.
    request.validate()?;
    let request = match context.publisher.stage(&credentials, request).await {
        Ok(request) => request,
        Err(error) => {
            reconnect_if_refused(context, team, &credentials, &error).await;
            return Err(error.into());
        }
    };

    Ok(Prepared {
        credentials,
        request,
    })
}

/// Whether a failed `publish` call is one to record on the target row rather than raise.
///
/// Both must hold: it is terminal (not a rate limit or `5xx`), and `ViceVox` proved it created
/// nothing ([`created_nothing`]), so a `failed` row never invites a duplicate.
fn settles_on_the_row(error: &ProviderError) -> bool {
    !error.is_retriable() && created_nothing(error)
}

/// Whether a failure raised **before** the post was sent belongs on the target row.
///
/// Nothing was created, so only "is the job coming back?" matters. Retriable: write nothing.
/// Terminal: settle it, because a `scheduled` target under a post derived as `publishing` is seen
/// by neither `SELECT_DUE` nor [`crate::jobs::reconcile`]. `LeaseLost` and `Skipped` are excluded:
/// neither is this post's failure.
fn refusal_settles_on_the_row(error: &WorkerError) -> bool {
    !error.is_retriable() && !error.abandons_job() && !error.completes_job()
}

/// What a target's row says about a refusal raised before the post was sent.
///
/// The store's own message, except a disconnected account gets [`DISCONNECTED_MESSAGE`]; both
/// stores answer that case with [`crate::ports::NO_ACCESS_TOKEN`].
fn refusal_message(error: &WorkerError) -> String {
    match error {
        WorkerError::Provider(ProviderError::Config(detail))
            if *detail == crate::ports::NO_ACCESS_TOKEN =>
        {
            DISCONNECTED_MESSAGE.to_owned()
        }
        other => other.to_string(),
    }
}

/// Record a preparation failure on the target row, and report it as this target's outcome.
///
/// Claims first because `scheduled → failed` is not a [`PostStatus`] edge; no network call sits
/// between claim and settle. If the claim answers anything but [`TargetClaim::Claimed`], the row is
/// not ours: a settled row is reported as is, otherwise the original error is returned unchanged.
async fn record_refusal(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    plan: &PublishPlan,
    target: &PublishTarget,
    error: WorkerError,
) -> WorkerResult<TargetReport> {
    match context
        .posts
        .claim_target(team, plan.post_id, target.id, plan.sending_text(target))
        .await?
    {
        TargetClaim::Claimed => {}
        TargetClaim::Settled { status } => {
            return Ok(TargetReport::of(target, "skipped")
                .with_remote_id(target.platform_post_id.clone())
                .settled(status));
        }
        // A hold refused the claim: record the hold's skip, not the preparation failure.
        TargetClaim::Held { reason } => {
            return Err(WorkerError::skipped(reason.message().to_owned()));
        }
        // `Stale`: the refused text is no longer the post's text, so do not record the refusal; the
        // next attempt validates the new words.
        TargetClaim::Resume { .. }
        | TargetClaim::Unresolved
        | TargetClaim::Withdrawn
        | TargetClaim::Stale => {
            return Err(error);
        }
    }

    let message = refusal_message(&error);
    let outcome = PublishOutcome::failed(message.clone());
    context
        .posts
        .settle_target(team, plan.post_id, target.id, &outcome)
        .await?;
    tracing::warn!(
        target_id = %target.id,
        %error,
        "this publish was refused before the post was sent; recorded on the target"
    );
    Ok(TargetReport::of(target, "failed").with_error(message))
}

/// Whether `ViceVox`'s answer proves no post exists.
///
/// `true` only for a pronounced refusal or one that never left this process. Timeouts, dropped
/// connections and `Malformed` (a `2xx` with a lost handle) mean "unknown", and so does the
/// wildcard, so a new upstream variant can only make this more careful.
fn created_nothing(error: &ProviderError) -> bool {
    use ProviderError as E;
    match error {
        E::Rejected { .. }
        | E::Unauthorized { .. }
        | E::NotFound { .. }
        | E::ContentRefused { .. }
        | E::Unsupported { .. }
        | E::Blocked { .. }
        | E::UnsupportedMedia { .. }
        | E::Config(_) => true,
        // The wrapper is not the answer; the attempt that ran out is.
        E::Exhausted { last, .. } => created_nothing(last),
        _ => false,
    }
}

/// Poll `ViceVox` until the publish is terminal, or until the poll budget runs out.
///
/// Polling holds a lease, so after the budget the job is re-queued and resumes from the handle.
async fn poll_until_terminal(
    context: &WorkerContext,
    initial: &PublishReceipt,
    credentials: &looptake_providers::AccountCredentials,
) -> WorkerResult<PublishReceipt> {
    let mut receipt = initial.clone();
    let mut polls = 0_u32;

    while !receipt.is_terminal() {
        if polls >= context.config.publish_poll_limit() {
            // Not a failure: `ViceVox` accepted the post and is still working on it. The handle is
            // on the row, so the job comes back and resumes rather than re-sending.
            return Err(WorkerError::deferred(
                "ViceVox is still posting this video",
                context.publish_backoff.cap(),
            ));
        }
        polls += 1;
        context
            .sleeper
            .sleep(context.publish_backoff.delay(
                i32::try_from(polls).unwrap_or(i32::MAX),
                context.entropy.as_ref(),
            ))
            .await;

        receipt = context
            .publisher
            .poll_publish_status(credentials, &receipt.handle)
            .await?;
    }

    Ok(receipt)
}

/// Turn a post and a target into the request `ViceVox` takes.
async fn build_request(
    context: &WorkerContext,
    plan: &PublishPlan,
    target: &PublishTarget,
    media_key: &str,
    interaction: Interaction,
) -> WorkerResult<PublishRequest> {
    let media = upload_source(context, media_key).await?;
    let mut request = PublishRequest::compose(
        &target.network,
        &publish_copy(plan, target, interaction),
        media,
    )
    .with_privacy(target.copy.visibility.unwrap_or_default());
    request.destination.clone_from(&target.copy.destination);
    // One key per target row, so a retried post action posts once.
    request.idempotency_key = Some(format!("looptake-{}", target.id));
    Ok(request)
}

/// The values this post carries into a publish, in the one shape both consumers read.
///
/// `POST /posts/preview` in `apps/api` builds the same [`PublishCopy`] and calls the same
/// [`PublishRequest::compose`], so a preview matches what is sent.
fn publish_copy(
    plan: &PublishPlan,
    target: &PublishTarget,
    interaction: Interaction,
) -> PublishCopy {
    PublishCopy {
        // The target's own words where set, else the post's, resolved by `CopyOverride`. A target with
        // no overrides publishes the post's words.
        caption: target.copy.caption(&plan.caption).to_owned(),
        hashtags: target.copy.hashtags(&plan.hashtags).to_vec(),
        // Blank-filtered at the reader, so a title somebody cleared and left is unwritten rather
        // than a video called `"   "`. `PublishRequest::compose` derives the fallback.
        title: target.copy.written_title().map(str::to_owned),
        duration_s: plan.duration_s,
        ratio: plan.ratio,
        interaction,
        // Off the plan (the post row). No payload fallback: a declaration must have one source.
        declarations: plan.declarations,
        // The poster's instant, off the content row; `None` for an upload.
        cover_ms: plan.cover_ms,
    }
}

/// The video's bytes, read from the bucket for the upload to `ViceVox`.
async fn upload_source(context: &WorkerContext, media_key: &str) -> WorkerResult<UploadSource> {
    let key = StorageKey::parse(media_key)?;
    let data: Bytes = context.objects.get(&key).await?;
    Ok(UploadSource {
        data,
        mime: key.filename().content_type().to_owned(),
    })
}

impl TargetReport {
    /// A report on `target` with this outcome and nothing else.
    const fn of(target: &PublishTarget, outcome: &'static str) -> Self {
        Self {
            target_id: target.id,
            account_id: target.account_id,
            outcome,
            remote_id: None,
            error: None,
        }
    }

    /// Attach the network's id for the post.
    fn with_remote_id(mut self, remote_id: Option<String>) -> Self {
        self.remote_id = remote_id;
        self
    }

    /// Attach what went wrong.
    fn with_error(mut self, error: impl Into<String>) -> Self {
        self.error = Some(error.into());
        self
    }

    /// Attach the settled status to a skipped report, for the operator reading the job result.
    fn settled(self, status: PostStatus) -> Self {
        self.with_error(format!("already `{}`", status.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_providers::FakePlatform;

    use super::*;
    use crate::harness::{
        Harness, account_id, automation, automation_id, job, post_id, target_id, team, workspace,
    };
    use crate::jobs::JobKind;
    use crate::memory::{PostSeed, target_row};

    /// A post with one target, ready to publish, behind an approval gate.
    fn one_target_awaiting(
        h: &Harness,
        post: PostId,
        approval: looptake_core::ApprovalStatus,
    ) -> Uuid {
        let target = target_id(1);
        h.store.seed_account(team(), account_id(1), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).awaiting(approval),
            vec![target_row(target, post, account_id(1))],
        );
        target
    }

    /// A `PostStore` that is exactly `MemoryStore` except that the **claim** reports a hold.
    ///
    /// Covers a hold pressed between the plan read and the claim, which seeded rows cannot produce:
    /// there the plan-level refusal always fires first.
    #[derive(Debug)]
    struct HeldAtTheClaim {
        inner: std::sync::Arc<crate::memory::MemoryStore>,
        reason: HoldReason,
    }

    #[async_trait::async_trait]
    impl crate::ports::PostStore for HeldAtTheClaim {
        async fn claim_target(
            &self,
            _team: looptake_core::TeamId,
            _post: PostId,
            _target: Uuid,
            _sending: crate::ports::SendingText<'_>,
        ) -> WorkerResult<TargetClaim> {
            Ok(TargetClaim::Held {
                reason: self.reason,
            })
        }

        async fn publish_plan(
            &self,
            team: looptake_core::TeamId,
            post: PostId,
        ) -> WorkerResult<PublishPlan> {
            self.inner.publish_plan(team, post).await
        }
        async fn record_handle(
            &self,
            team: looptake_core::TeamId,
            post: PostId,
            target: Uuid,
            handle: &looptake_providers::PublishHandle,
        ) -> WorkerResult<()> {
            self.inner.record_handle(team, post, target, handle).await
        }
        async fn settle_target(
            &self,
            team: looptake_core::TeamId,
            post: PostId,
            target: Uuid,
            outcome: &PublishOutcome,
        ) -> WorkerResult<()> {
            self.inner.settle_target(team, post, target, outcome).await
        }
        async fn refresh_post_status(
            &self,
            team: looptake_core::TeamId,
            post: PostId,
        ) -> WorkerResult<PostStatus> {
            self.inner.refresh_post_status(team, post).await
        }
        async fn set_post_render_status(
            &self,
            team: looptake_core::TeamId,
            post: PostId,
            to: looptake_core::RenderStatus,
            error: Option<&str>,
        ) -> WorkerResult<()> {
            self.inner
                .set_post_render_status(team, post, to, error)
                .await
        }
        async fn stale_analytics(
            &self,
            team: looptake_core::TeamId,
            before: chrono::DateTime<chrono::Utc>,
            limit: i64,
        ) -> WorkerResult<Vec<looptake_db::posts::PostTarget>> {
            self.inner.stale_analytics(team, before, limit).await
        }
        async fn due(
            &self,
            team: looptake_core::TeamId,
            now: chrono::DateTime<chrono::Utc>,
            limit: i64,
        ) -> WorkerResult<Vec<crate::ports::DuePost>> {
            self.inner.due(team, now, limit).await
        }
        async fn record_analytics(
            &self,
            team: looptake_core::TeamId,
            target: Uuid,
            snapshot: &crate::ports::AnalyticsSnapshot,
        ) -> WorkerResult<bool> {
            self.inner.record_analytics(team, target, snapshot).await
        }
    }

    #[tokio::test]
    async fn a_hold_that_only_the_claim_can_see_is_recorded_in_its_own_words() {
        // The window `refuse_paused` cannot see. Every hold is walked, so one hold reported as another
        // fails.
        for reason in [
            HoldReason::AwaitingApproval,
            HoldReason::Rejected,
            HoldReason::WorkspaceArchived,
            HoldReason::AutomationPaused,
        ] {
            let h = Harness::new();
            let post = post_id(61);
            let target = one_target_awaiting(&h, post, looptake_core::ApprovalStatus::Approved);
            let mut context = h.context;
            context.posts = std::sync::Arc::new(HeldAtTheClaim {
                inner: std::sync::Arc::clone(&h.store),
                reason,
            });

            let error = run(&context, &publish_job(post))
                .await
                .expect_err("a held claim must not publish");
            match &error {
                WorkerError::Skipped { reason: recorded } => assert_eq!(
                    recorded,
                    reason.message(),
                    "the job recorded a different sentence from the hold that refused it"
                ),
                other => panic!("a hold must be a skip, not {other:?}"),
            }
            assert!(
                error.completes_job(),
                "a hold has to complete the job and release the dedupe key, or the human action \
                 that lifts it cannot queue a fresh publisher: {error:?}"
            );
            assert_eq!(h.publisher.publish_count(), 0, "it was sent");
            // Untouched, so the moment the hold lifts the post is claimable exactly as it was.
            assert_eq!(
                h.store.target(target).expect("the target row").status,
                PostStatus::Scheduled
            );
        }
    }

    #[tokio::test]
    async fn a_post_nobody_approved_reaches_no_platform_and_keeps_its_slot() {
        // The gate is here, not only in the API, because the job outlives the request that queued it.
        let h = Harness::new();
        let post = post_id(1);
        let target = one_target_awaiting(&h, post, looptake_core::ApprovalStatus::Pending);

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("an unapproved post must not publish");
        assert!(
            error.completes_job(),
            "waiting for a human is a normal state, not a retriable failure: {error:?}"
        );
        assert!(
            error.to_string().contains("waiting for approval"),
            "{error}"
        );

        assert_eq!(h.publisher.publish_count(), 0, "it was sent");
        // Nothing was claimed, so the slot is still publishable once approved.
        let row = h.store.target(target).expect("the target row");
        assert_eq!(row.status, PostStatus::Scheduled);
        assert_eq!(h.store.post_status(post), Some(PostStatus::Scheduled));
    }

    #[tokio::test]
    async fn a_rejected_post_reaches_no_platform_either() {
        let h = Harness::new();
        let post = post_id(2);
        one_target_awaiting(&h, post, looptake_core::ApprovalStatus::Rejected);

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("a rejected post must not publish");
        assert!(error.completes_job(), "{error:?}");
        assert!(error.to_string().contains("rejected"), "{error}");
        assert_eq!(h.publisher.publish_count(), 0);
    }

    #[tokio::test]
    async fn an_approved_post_publishes_and_so_does_one_nobody_was_asked_about() {
        // The two that must keep working. `None` is every post in every workspace that never
        // turned the switch on, and reading it as "unapproved" would stop the whole product.
        for (n, approval) in [
            (3_u128, Some(looptake_core::ApprovalStatus::Approved)),
            (4, None),
        ] {
            let h = Harness::new();
            let post = post_id(n);
            match approval {
                Some(state) => {
                    one_target_awaiting(&h, post, state);
                }
                None => {
                    one_target(&h, post);
                }
            }
            run(&h.context, &publish_job(post))
                .await
                .expect("it publishes");
            assert_eq!(h.publisher.publish_count(), 1, "{approval:?}");
        }
    }

    #[tokio::test]
    async fn a_post_in_an_archived_workspace_is_withheld_and_keeps_its_slot() {
        // Archiving cancels nothing, so this is the only check between an archived brand and a platform.
        let h = Harness::new();
        let post = post_id(20);
        let target = one_target(&h, post);
        h.store.archive_workspace(workspace());

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("an archived workspace must not publish");
        assert!(
            error.completes_job(),
            "only a human restoring the workspace can move this: {error:?}"
        );
        assert!(
            error.to_string().contains("workspace was archived"),
            "the reason has to say what happened: {error}"
        );

        assert_eq!(h.publisher.publish_count(), 0, "it was sent");
        // Withheld, not cancelled. The row is exactly where it was, on the slot it holds.
        let row = h.store.target(target).expect("the target row");
        assert_eq!(row.status, PostStatus::Scheduled);
        assert_eq!(h.store.post_status(post), Some(PostStatus::Scheduled));

        // The other direction: restore, and the same job publishes.
        h.store.restore_workspace(workspace());
        run(&h.context, &publish_job(post))
            .await
            .expect("a restored workspace publishes");
        assert_eq!(h.publisher.publish_count(), 1);
    }

    #[tokio::test]
    async fn a_held_runs_post_publishes_nothing_and_hands_its_key_back() {
        // The job was queued before the pause; only the current hold can stop this slot.
        let h = Harness::new();
        let post = post_id(30);
        let id = automation_id(4);
        let target = target_id(1);
        h.store.seed_account(team(), account_id(1), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).scheduled_by(id),
            vec![target_row(target, post, account_id(1))],
        );
        let mut subject = automation(id, h.now().date_naive());
        subject.status = looptake_core::AutomationStatus::Paused;
        h.store.seed_automation(team(), subject);

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("a held run must not publish");
        // Completes, releasing the `post.publish:<id>` key so the resume can queue exactly one
        // publisher. A retriable failure would hold the key and then bury the post.
        assert!(error.completes_job(), "{error:?}");
        assert!(
            error.to_string().contains("paused"),
            "the reason has to name what happened: {error}"
        );
        assert!(
            error.to_string().contains("Resuming the automation"),
            "and the way back, which is the difference from a cancel: {error}"
        );

        assert_eq!(h.publisher.publish_count(), 0, "it was sent");
        // Held, not cancelled. The row is exactly where it was, on the slot it holds.
        let row = h.store.target(target).expect("the target row");
        assert_eq!(row.status, PostStatus::Scheduled);
        assert_eq!(h.store.post_status(post), Some(PostStatus::Scheduled));

        // The other direction, which is the whole difference between a hold and a cancel: resume
        // the run and the same job publishes.
        let mut resumed = automation(id, h.now().date_naive());
        resumed.status = looptake_core::AutomationStatus::Launched;
        h.store.seed_automation(team(), resumed);
        run(&h.context, &publish_job(post))
            .await
            .expect("a resumed run publishes");
        assert_eq!(h.publisher.publish_count(), 1);
    }

    #[test]
    fn the_three_plan_level_refusals_and_the_claims_hold_are_one_question() {
        // Every combination of the three facts, asked of the three refusals in the job's order, must
        // produce exactly the message `HoldReason::of` gives.
        fn plan(
            approval: Option<looptake_core::ApprovalStatus>,
            archived: bool,
            paused: bool,
        ) -> PublishPlan {
            PublishPlan {
                post_id: post_id(41),
                workspace_id: workspace(),
                status: PostStatus::Scheduled,
                scheduled_time: None,
                caption: String::new(),
                hashtags: Vec::new(),
                media_key: None,
                approval,
                workspace_archived: archived,
                automation_paused: paused,
                duration_s: None,
                ratio: None,
                cover_ms: None,
                declarations: looptake_core::Declarations::default(),
                targets: Vec::new(),
            }
        }
        let mut seen: Vec<HoldReason> = Vec::new();
        let approvals = [None]
            .into_iter()
            .chain(looptake_core::ApprovalStatus::ALL.iter().copied().map(Some));
        for approval in approvals {
            for archived in [false, true] {
                for paused in [false, true] {
                    let plan = plan(approval, archived, paused);
                    // The job's own order, and the whole sequence, because the question is what a
                    // caller ends up recording — not whether each `if` is individually right.
                    let refused = refuse_unapproved(&plan)
                        .and_then(|()| refuse_archived(&plan))
                        .and_then(|()| refuse_paused(&plan));
                    match (plan.hold(), refused) {
                        (None, Ok(())) => {}
                        (Some(reason), Err(error)) => {
                            if !seen.contains(&reason) {
                                seen.push(reason);
                            }
                            let recorded = match &error {
                                WorkerError::Skipped { reason } => reason.as_str(),
                                other => panic!("a hold must be a skip, not {other:?}"),
                            };
                            assert_eq!(
                                recorded,
                                reason.message(),
                                "the plan-level refusal records a different sentence from the one \
                                 `PgStore::claim_target` reports for the same three facts \
                                 ({approval:?}, archived {archived}, paused {paused})"
                            );
                            assert!(
                                error.completes_job(),
                                "a hold has to complete the job and release the dedupe key, or the \
                                 human action that lifts it cannot queue a fresh publisher: \
                                 {error:?}"
                            );
                        }
                        (hold, refused) => panic!(
                            "the two halves disagree about whether this post may be sent: \
                             hold {hold:?}, refusals {refused:?}"
                        ),
                    }
                }
            }
        }
        // And the sweep reached every variant, so a reason that stopped being producible fails here
        // rather than reporting a clean run over three of four.
        assert_eq!(
            seen.len(),
            4,
            "the cross product produced {seen:?}, so a hold is unreachable from a plan"
        );
    }

    #[test]
    fn the_hold_gate_is_a_pure_function_of_the_column() {
        // Asserted directly as well as through the consumer: this is a decision to *not send*.
        fn plan(paused: bool) -> PublishPlan {
            PublishPlan {
                post_id: post_id(31),
                workspace_id: workspace(),
                status: PostStatus::Scheduled,
                scheduled_time: None,
                caption: String::new(),
                hashtags: Vec::new(),
                media_key: None,
                approval: None,
                workspace_archived: false,
                automation_paused: paused,
                duration_s: None,
                ratio: None,
                cover_ms: None,
                declarations: looptake_core::Declarations::default(),
                targets: Vec::new(),
            }
        }
        assert!(refuse_paused(&plan(false)).is_ok());
        let refused = refuse_paused(&plan(true)).expect_err("paused");
        assert!(refused.completes_job(), "{refused:?}");
        assert!(
            PAUSED_MESSAGE.contains("Resuming the automation"),
            "the customer-visible sentence has to name the way back: {PAUSED_MESSAGE}"
        );
        assert!(
            PAUSED_MESSAGE.contains("nothing was cancelled"),
            "and say what a hold is not: {PAUSED_MESSAGE}"
        );
    }

    #[test]
    fn the_hold_gate_is_a_pure_function_of_the_post_status() {
        // Asserted directly, for every state: `status == Draft` and `!status.can_publish()` differ only
        // on the states nobody thought about.
        fn plan(status: PostStatus) -> PublishPlan {
            PublishPlan {
                post_id: post_id(47),
                workspace_id: workspace(),
                status,
                scheduled_time: None,
                caption: String::new(),
                hashtags: Vec::new(),
                media_key: None,
                approval: None,
                workspace_archived: false,
                automation_paused: false,
                duration_s: None,
                ratio: None,
                cover_ms: None,
                declarations: looptake_core::Declarations::default(),
                targets: Vec::new(),
            }
        }
        for status in PostStatus::ALL {
            assert_eq!(
                refuse_held(&plan(*status)).is_err(),
                status.is_held(),
                "{status}"
            );
        }
        let refused = refuse_held(&plan(PostStatus::Draft)).expect_err("a draft");
        // Completed rather than retried: only the customer can release this, and five attempts and
        // a dead-letter row on a post somebody is still writing turns a drafts folder into an alert.
        assert!(refused.completes_job(), "{refused:?}");
        assert!(
            HELD_MESSAGE.contains("draft"),
            "the operator-visible sentence has to say what the post is: {HELD_MESSAGE}"
        );
        assert!(
            HELD_MESSAGE.contains("releases it"),
            "and name the way forward, as the other three do: {HELD_MESSAGE}"
        );
        // And it is asked **first**, so a draft is never reported as waiting for a reviewer who
        // has nothing in front of them. `HoldReason::of` decides the order and this is the
        // consumer's half of that: a held post with an approval pending answers `Held`.
        let mut both = plan(PostStatus::Draft);
        both.approval = Some(looptake_core::ApprovalStatus::Pending);
        assert_eq!(both.hold(), Some(HoldReason::Held));
    }

    #[test]
    fn the_archive_gate_is_a_pure_function_of_the_workspace_row() {
        // Asserted directly as well as through the consumer: this is a decision to *not send*.
        fn plan(archived: bool) -> PublishPlan {
            PublishPlan {
                post_id: post_id(21),
                workspace_id: workspace(),
                status: PostStatus::Scheduled,
                scheduled_time: None,
                caption: String::new(),
                hashtags: Vec::new(),
                media_key: None,
                approval: None,
                workspace_archived: archived,
                automation_paused: false,
                duration_s: None,
                ratio: None,
                cover_ms: None,
                declarations: looptake_core::Declarations::default(),
                targets: Vec::new(),
            }
        }
        assert!(refuse_archived(&plan(false)).is_ok());
        let refused = refuse_archived(&plan(true)).expect_err("archived");
        assert!(refused.completes_job(), "{refused:?}");
        assert!(
            ARCHIVED_MESSAGE.contains("Restoring the workspace"),
            "the customer-visible sentence has to name the way back: {ARCHIVED_MESSAGE}"
        );
    }

    #[test]
    fn the_gate_is_a_pure_function_of_the_column() {
        // Asserted directly as well as through the consumer, because this is the one decision in
        // the publisher that says "do not send" for a reason that is not about the platform.
        fn plan(approval: Option<looptake_core::ApprovalStatus>) -> PublishPlan {
            PublishPlan {
                post_id: post_id(9),
                workspace_id: workspace(),
                status: PostStatus::Scheduled,
                scheduled_time: None,
                caption: String::new(),
                hashtags: Vec::new(),
                media_key: None,
                approval,
                workspace_archived: false,
                automation_paused: false,
                duration_s: None,
                ratio: None,
                cover_ms: None,
                declarations: looptake_core::Declarations::default(),
                targets: Vec::new(),
            }
        }
        assert!(refuse_unapproved(&plan(None)).is_ok());
        assert!(refuse_unapproved(&plan(Some(looptake_core::ApprovalStatus::Approved))).is_ok());
        assert!(refuse_unapproved(&plan(Some(looptake_core::ApprovalStatus::Pending))).is_err());
        assert!(refuse_unapproved(&plan(Some(looptake_core::ApprovalStatus::Rejected))).is_err());
    }

    #[tokio::test]
    async fn a_rendered_videos_poster_is_its_cover_and_an_upload_gets_none() {
        // A stat video counts up from 0, so its first frame is the wrong cover. The poster's
        // instant goes out; an upload's video has none, and the network keeps its own pick.
        for (n, poster_ms) in [(61, Some(816)), (62, None)] {
            let h = Harness::new();
            let (post, content) = (post_id(n), crate::harness::content_id(n));
            let mut row = crate::memory::content_row(
                content,
                workspace(),
                looptake_core::Format::StatVideo,
                None,
                0,
            );
            row.media = ["video", "image"]
                .into_iter()
                .map(|kind| looptake_db::content::MediaAsset {
                    kind: kind.to_owned(),
                    url: format!("https://cdn.example/{kind}"),
                    width: Some(1080),
                    height: Some(1920),
                    duration_ms: None,
                    frame_ms: if kind == "image" { poster_ms } else { None },
                })
                .collect();
            h.store.seed_content(team(), row);
            h.store.seed_account(team(), account_id(n), "vicevox-key");
            h.store.seed_post(
                team(),
                PostSeed::ready(post, workspace()).holding(content),
                vec![target_row(target_id(n), post, account_id(n))],
            );

            run(
                &h.context,
                &job(
                    JobKind::Publish,
                    Some(team()),
                    serde_json::json!({ "postId": post }),
                ),
            )
            .await
            .expect("it publishes");

            let sent = h.publisher.publishes();
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0].cover_timestamp_ms, poster_ms);
        }
    }

    /// A post with one target, ready to publish.
    fn one_target(h: &Harness, post: PostId) -> Uuid {
        let target = target_id(1);
        h.store.seed_account(team(), account_id(1), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![target_row(target, post, account_id(1))],
        );
        target
    }

    /// Re-seed one post's words, leaving its target where it is.
    ///
    /// What `PATCH /posts/{id}` does to the row, for a test that needs it between a plan read and a
    /// claim.
    fn rewrite(h: &Harness, post: PostId, target: Uuid, caption: &str, hashtags: &[&str]) {
        let mut edited = PostSeed::ready(post, workspace());
        edited.caption = caption.to_owned();
        edited.hashtags = hashtags.iter().map(|tag| (*tag).to_owned()).collect();
        h.store.seed_post(
            team(),
            edited,
            vec![target_row(target, post, account_id(1))],
        );
    }

    #[tokio::test]
    async fn an_attempt_holding_words_the_customer_replaced_defers_instead_of_publishing() {
        // The window `PATCH /posts/{id}` opens and only the claim can close: between the plan read and
        // the claim no target has started, so the API allows the edit while this attempt holds a request
        // built from the old caption.
        let h = Harness::new();
        let post = post_id(41);
        let target = one_target(&h, post);

        // The plan, read before the edit. This is the value a job carries across every await
        // between `publish_plan` and `claim_target`.
        let plan = h
            .context
            .posts
            .publish_plan(team(), post)
            .await
            .expect("the plan the job reads");
        assert_eq!(plan.caption, "A caption", "the fixture's words");

        // The customer fixes the typo. Nothing has started, so this is allowed.
        rewrite(
            &h,
            post,
            target,
            "One stockout costs more than a year of forecasting",
            &["#retail"],
        );

        let error = publish_target(
            &h.context,
            team(),
            &plan,
            &plan.targets[0],
            crate::memory::SEEDED_VIDEO_KEY,
            false,
            Interaction::default(),
        )
        .await
        .expect_err("an attempt holding replaced words must not publish");

        assert_eq!(
            h.publisher.publish_count(),
            0,
            "the platform was sent the caption the customer replaced"
        );
        // Retriable and soon: the corrected words are committed, so only a fresh read is needed.
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(error.retry_after(), Some(EDITED_RETRY_IN));
        // And nothing was consumed: the row is exactly as it was, which is what makes deferring
        // safe rather than a second chance at a half-finished publish.
        assert_eq!(
            h.store.target(target).expect("the target row").status,
            PostStatus::Scheduled
        );

        // The next attempt reads the plan again and sends what is stored. This is the assertion the
        // whole feature is for: the words that reach the platform are the words the customer typed.
        run(&h.context, &publish_job(post))
            .await
            .expect("the retry publishes");
        assert_eq!(h.publisher.publish_count(), 1);
        let sent = h.publisher.last_publish().expect("a recorded publish");
        assert!(
            sent.body_text.contains("year of forecasting"),
            "the platform was not sent the corrected caption: {}",
            sent.body_text
        );
        assert!(
            !sent.body_text.contains("A caption"),
            "the platform was sent the replaced caption: {}",
            sent.body_text
        );
    }

    #[tokio::test]
    async fn an_attempt_holding_the_words_that_are_stored_publishes_them() {
        // The other direction: an unedited post still claims.
        let h = Harness::new();
        let post = post_id(42);
        let target = one_target(&h, post);
        rewrite(&h, post, target, "The words as stored", &["#retail"]);

        run(&h.context, &publish_job(post))
            .await
            .expect("an unedited post publishes");
        assert_eq!(h.publisher.publish_count(), 1);
        let sent = h.publisher.last_publish().expect("a recorded publish");
        assert_eq!(sent.body_text, "The words as stored #retail");
    }

    #[tokio::test]
    async fn the_hashtags_are_part_of_the_question_the_claim_asks() {
        // Hashtags are published in the same string as the caption, so the guard must compare them too.
        let h = Harness::new();
        let post = post_id(43);
        let target = one_target(&h, post);
        let plan = h
            .context
            .posts
            .publish_plan(team(), post)
            .await
            .expect("the plan");

        // Only the tags change.
        rewrite(&h, post, target, &plan.caption, &["#inventory"]);

        let error = publish_target(
            &h.context,
            team(),
            &plan,
            &plan.targets[0],
            crate::memory::SEEDED_VIDEO_KEY,
            false,
            Interaction::default(),
        )
        .await
        .expect_err("an attempt holding replaced hashtags must not publish");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(h.publisher.publish_count(), 0);
    }

    fn publish_job(post: PostId) -> Job {
        job(
            JobKind::Publish,
            Some(team()),
            serde_json::json!({ "postId": post }),
        )
    }

    #[tokio::test]
    async fn a_publish_reaches_the_platform_once_and_records_the_post() {
        let h = Harness::new();
        let post = post_id(1);
        let target = one_target(&h, post);

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the publish succeeds");

        assert_eq!(h.publisher.publish_count(), 1);
        assert_eq!(result["status"], serde_json::json!("posted"));

        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Posted);
        assert!(
            row.platform_post_id.is_some(),
            "the platform id must reach the row"
        );
        assert_eq!(row.published_at, Some(h.now()));
        assert_eq!(h.store.post_status(post), Some(PostStatus::Posted));
    }

    #[tokio::test]
    async fn running_the_same_publish_job_twice_does_not_post_twice() {
        // The single most important assertion in this crate. The second run is what a reclaimed
        // job, a duplicated queue message and an impatient operator all look like.
        let h = Harness::new();
        let post = post_id(2);
        let target = one_target(&h, post);

        run(&h.context, &publish_job(post)).await.expect("first");
        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("the post is already settled");

        assert_eq!(h.publisher.publish_count(), 1, "THE post went out twice");
        assert!(error.completes_job(), "{error:?}");
        assert_eq!(
            h.store.target(target).map(|row| row.status),
            Some(PostStatus::Posted)
        );
    }

    #[tokio::test]
    async fn a_reclaimed_job_polls_the_stored_handle_instead_of_publishing_again() {
        // The reclaim story, driven through the real code rather than by hand-writing the row: the
        // first run gets as far as the platform accepting the video and then runs out of poll
        // budget, exactly as a worker that was killed mid-poll would leave things. The second run
        // must resume from the handle on the row and must not send a second video.
        let h = Harness::new();
        let post = post_id(3);
        let target = one_target(&h, post);

        // A post that needs three polls, and a first run allowed only one — which is what a worker
        // killed part way through its polling leaves behind.
        let slow = Arc::new(FakePlatform::new().with_polls_until_terminal(3));

        let mut interrupted = h.context.clone();
        interrupted.config = interrupted.config.clone().with_publish_poll_limit(1);
        interrupted.publisher = Arc::clone(&slow) as _;

        let mut resumed = h.context.clone();
        resumed.publisher = Arc::clone(&slow) as _;

        let deferred = run(&interrupted, &publish_job(post))
            .await
            .expect_err("still transcoding when the budget ran out");
        assert!(deferred.is_retriable(), "{deferred:?}");
        assert_eq!(slow.publish_count(), 1);
        let handle = h
            .store
            .target(target)
            .and_then(|row| row.platform_post_id)
            .expect("the handle reached the row before anything was polled");

        // The reclaim.
        run(&resumed, &publish_job(post))
            .await
            .expect("the resumed publish finishes");

        assert_eq!(
            slow.publish_count(),
            1,
            "a resumed publish must poll, never publish"
        );
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Posted);
        assert!(
            row.platform_post_id
                .is_some_and(|id| id.contains(&handle) || !id.is_empty()),
            "the finished post keeps a platform id"
        );
    }

    #[tokio::test]
    async fn a_terminal_poll_error_settles_the_target_and_keeps_the_handle() {
        // A post `ViceVox` accepted and then refuses to report on must not stay `publishing`.
        let h = Harness::new();
        let post = post_id(4);
        let target = one_target(&h, post);
        let slow = Arc::new(FakePlatform::new().with_polls_until_terminal(3));
        let mut interrupted = h.context.clone();
        interrupted.config = interrupted.config.clone().with_publish_poll_limit(1);
        interrupted.publisher = Arc::clone(&slow) as _;
        run(&interrupted, &publish_job(post))
            .await
            .expect_err("still posting when the budget ran out");
        let handle = h
            .store
            .target(target)
            .and_then(|row| row.platform_post_id)
            .expect("the handle is on the row");

        slow.push_error(ProviderError::Malformed {
            provider: "vicevox",
            detail: "the action is gone".to_owned(),
        });
        let mut resumed = h.context.clone();
        resumed.publisher = Arc::clone(&slow) as _;
        let result = run(&resumed, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");
        assert_eq!(result["targets"][0]["outcome"], "failed", "{result}");

        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert_eq!(row.platform_post_id.as_deref(), Some(handle.as_str()));
        assert!(
            row.last_error
                .as_deref()
                .is_some_and(|error| error.starts_with(super::POLL_REFUSED_MESSAGE)),
            "{:?}",
            row.last_error
        );
        assert_eq!(slow.publish_count(), 1, "nothing was sent again");
        assert_eq!(
            h.store.post_status(post),
            Some(PostStatus::Failed),
            "the post leaves `publishing`"
        );
    }

    #[tokio::test]
    async fn an_attempt_holding_a_title_the_customer_replaced_defers_instead_of_publishing() {
        // The target's own words are part of the claim (`CLAIM_TARGET` compares the override), so
        // an edit to the title alone must stop an attempt built from the old one.
        let h = Harness::new();
        let post = post_id(46);
        let target = one_target(&h, post);
        h.store.with_target(target, |row| {
            row.copy.title = Some("Stockouts, explained".to_owned());
        });

        let plan = h
            .context
            .posts
            .publish_plan(team(), post)
            .await
            .expect("the plan the job reads");

        // The customer rewrites the title. Nothing has started, so `PATCH /posts/{id}` allows it.
        h.store.with_target(target, |row| {
            row.copy.title = Some("Why stockouts cost a year of forecasting".to_owned());
        });

        let error = publish_target(
            &h.context,
            team(),
            &plan,
            &plan.targets[0],
            crate::memory::SEEDED_VIDEO_KEY,
            false,
            Interaction::default(),
        )
        .await
        .expect_err("an attempt holding a replaced title must not publish");

        assert_eq!(h.publisher.publish_count(), 0);
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(error.retry_after(), Some(EDITED_RETRY_IN));
        assert_eq!(
            h.store.target(target).map(|row| row.status),
            Some(PostStatus::Scheduled)
        );

        run(&h.context, &publish_job(post))
            .await
            .expect("the retry publishes");
        assert_eq!(
            h.publisher
                .last_publish()
                .and_then(|sent| sent.title)
                .as_deref(),
            Some("Why stockouts cost a year of forecasting")
        );
    }

    #[tokio::test]
    async fn a_target_stranded_mid_publish_is_quarantined_and_never_re_sent() {
        // The one window the design cannot close: `publishing` with no handle means the `POST` may
        // or may not have left the process. Publishing again risks a duplicate that cannot be
        // recalled; stopping risks a post a person can re-send in thirty seconds.
        let h = Harness::new();
        let post = post_id(4);
        let target = one_target(&h, post);
        h.store.strand_target(target);

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the job settles rather than failing");

        assert_eq!(
            h.publisher.publish_count(),
            0,
            "a stranded target was re-sent"
        );
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert_eq!(row.last_error.as_deref(), Some(QUARANTINE_MESSAGE));
        assert_eq!(
            result["targets"][0]["outcome"],
            serde_json::json!("quarantined")
        );
    }

    #[tokio::test]
    async fn a_refusal_raised_before_the_upload_is_never_quarantined_on_the_next_attempt() {
        // A terminal preparation failure must not leave the row a crash leaves (and be quarantined).
        // A caption over the network's limit is raised by `request.validate`, before the upload.
        let h = Harness::new();
        let post = post_id(46);
        let target = target_id(46);
        h.store.seed_account(team(), account_id(46), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).with_caption("x".repeat(2_201)),
            vec![target_row(target, post, account_id(46))],
        );

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");

        assert_eq!(h.publisher.publish_count(), 0, "nothing may have been sent");
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert_ne!(
            row.last_error.as_deref(),
            Some(QUARANTINE_MESSAGE),
            "nothing was sent, so nothing may be quarantined: the customer must not be told to \
             check the account and re-post by hand"
        );
        assert!(
            row.last_error
                .as_deref()
                .is_some_and(|error| error.contains("tiktok") && error.contains("2200")),
            "the refusal's own words, naming the network, must reach the row: {:?}",
            row.last_error
        );
        assert_eq!(result["targets"][0]["outcome"], serde_json::json!("failed"));
        assert_eq!(h.store.post_status(post), Some(PostStatus::Failed));
    }

    #[tokio::test]
    async fn an_expired_accounts_key_is_not_used() {
        // `ViceVox` refused the key once; it is not sent again until the account is reconnected.
        let h = Harness::new();
        let post = post_id(51);
        let target = one_target(&h, post);
        h.store.expire_account(account_id(1));

        run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");

        assert_eq!(h.publisher.publish_count(), 0);
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert_eq!(row.last_error.as_deref(), Some(DISCONNECTED_MESSAGE));
    }

    #[tokio::test]
    async fn a_post_through_a_disconnected_account_fails_and_says_to_reconnect_it() {
        // `/privacy` promises *"If a token expires or is revoked, scheduled posts to that account
        // fail and we tell you which account needs reconnecting. We do not retry silently."*
        // `accounts::disconnect` nulls the token, so the failure is raised in `prepare`.
        let h = Harness::new();
        let post = post_id(52);
        let target = one_target(&h, post);
        h.store.disconnect_account(account_id(1));

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");

        // "We do not retry silently": the platform is not reached at all.
        assert_eq!(h.publisher.publish_count(), 0);
        // "Scheduled posts to that account fail."
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert_eq!(h.store.post_status(post), Some(PostStatus::Failed));
        // "We tell you which account needs reconnecting." The row names the account and its
        // platform; this is the half that says what to do about it, and it is not the operator's
        // sentence about a misconfigured provider.
        assert_eq!(row.last_error.as_deref(), Some(DISCONNECTED_MESSAGE));
        assert!(
            !row.last_error
                .as_deref()
                .is_some_and(|error| error.contains("configuration")),
            "the customer disconnected this on purpose; it is not a misconfiguration"
        );
        assert_eq!(result["targets"][0]["outcome"], serde_json::json!("failed"));

        // And the terminal status reaches a subscriber as `post.failed`.
        let queued = h.store.enqueued_of(JobKind::WebhookDeliver.as_str());
        assert_eq!(queued.len(), 1, "no post.failed was queued: {queued:?}");
        assert_eq!(queued[0].payload["event"], serde_json::json!("post.failed"));
    }

    #[tokio::test]
    async fn one_disconnected_account_of_two_leaves_the_post_partial() {
        // `usecases.ts` answers *"What happens if one platform fails to publish?"* with *"The post
        // comes back partial, with the error recorded on that platform target and the successful
        // ones untouched."*
        let h = Harness::new();
        let post = post_id(53);
        let refused_target = target_id(53);
        let posted_target = target_id(54);
        h.store
            .seed_account(team(), account_id(53), "vicevox-key-1");
        h.store
            .seed_account(team(), account_id(54), "vicevox-key-2");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![
                target_row(refused_target, post, account_id(53)),
                target_row(posted_target, post, account_id(54)),
            ],
        );
        h.store.disconnect_account(account_id(53));

        run(&h.context, &publish_job(post))
            .await
            .expect("the surviving target still publishes");

        // "The successful ones untouched."
        assert_eq!(h.publisher.publish_count(), 1);
        let posted = h.store.target(posted_target).expect("the connected target");
        assert_eq!(posted.status, PostStatus::Posted);
        // "The error recorded on that platform target."
        let refused = h
            .store
            .target(refused_target)
            .expect("the disconnected target");
        assert_eq!(refused.status, PostStatus::Failed);
        assert_eq!(refused.last_error.as_deref(), Some(DISCONNECTED_MESSAGE));
        // "The post comes back partial."
        assert_eq!(h.store.post_status(post), Some(PostStatus::Partial));
    }

    #[tokio::test]
    async fn each_target_is_sent_its_own_words_by_this_crates_own_publisher() {
        // `publish_copy`, tested in this crate. Three readings of one override: one target gets its
        // own caption and hashtags, the other a written title, and the other's body falls back to
        // the post's words.
        let h = Harness::new();
        let post = post_id(61);
        h.store
            .seed_account(team(), account_id(61), "vicevox-key-1");
        h.store
            .seed_account(team(), account_id(62), "vicevox-key-2");

        let mut own_words = target_row(target_id(61), post, account_id(61));
        own_words.copy = looptake_core::CopyOverride {
            caption: Some("What this account is told".to_owned()),
            hashtags: Some(vec!["#fyp".to_owned()]),
            ..Default::default()
        };
        let mut own_title = target_row(target_id(62), post, account_id(62));
        own_title.copy = looptake_core::CopyOverride {
            title: Some("A headline somebody wrote".to_owned()),
            ..Default::default()
        };
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace())
                .with_caption("What the post says")
                .with_hashtags(["#retail"]),
            vec![own_words, own_title],
        );

        run(&h.context, &publish_job(post))
            .await
            .expect("both targets publish");

        let sent = h.publisher.publishes();
        assert_eq!(sent.len(), 2);
        assert_eq!(
            sent[0].body_text, "What this account is told #fyp",
            "the target was not sent its own words"
        );
        assert_eq!(
            sent[0].title.as_deref(),
            Some("What this account is told"),
            "an unwritten title is derived from the target's own caption"
        );
        assert_eq!(
            sent[1].body_text, "What the post says #retail",
            "a target whose override says nothing about the body stopped inheriting the post's"
        );
        assert_eq!(
            sent[1].title.as_deref(),
            Some("A headline somebody wrote"),
            "the written title was replaced by the derivation it exists to override"
        );
    }

    #[tokio::test]
    async fn a_retriable_refusal_before_the_platform_still_writes_nothing() {
        // A retriable preparation failure leaves the row exactly as it was for the next attempt.
        let h = Harness::new();
        let post = post_id(55);
        let target = one_target(&h, post);
        h.store
            .push_failure(WorkerError::Provider(ProviderError::Unavailable {
                provider: "postgres",
                status: 503,
                message: "the database is down".to_owned(),
            }));

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("a retriable failure stays on the job");
        assert!(error.is_retriable(), "{error:?}");

        let row = h.store.target(target).expect("the target");
        assert_eq!(
            row.status,
            PostStatus::Scheduled,
            "a job that is coming back must find the row it left"
        );
        assert_eq!(row.last_error, None);
        assert_eq!(h.publisher.publish_count(), 0);
    }

    #[tokio::test]
    async fn a_platform_that_refuses_the_send_records_the_reason_instead_of_stalling_the_post() {
        // A terminal refusal from the call itself: settled on the row, since no later attempt will write
        // anything.
        let h = Harness::new();
        let post = post_id(47);
        let target = one_target(&h, post);
        h.publisher.push_error(ProviderError::ContentRefused {
            provider: "vicevox",
            reason: "this audio is not licensed for your region".to_owned(),
        });

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");

        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert!(
            row.last_error
                .as_deref()
                .is_some_and(|error| error.contains("not licensed")),
            "the platform's own reason must reach the customer: {:?}",
            row.last_error
        );
        assert_ne!(
            row.last_error.as_deref(),
            Some(QUARANTINE_MESSAGE),
            "a refusal is known, not unknown"
        );
        assert_eq!(result["status"], serde_json::json!("failed"));
        assert_eq!(h.store.post_status(post), Some(PostStatus::Failed));
    }

    #[tokio::test]
    async fn a_send_that_was_answered_with_a_body_we_cannot_read_is_left_unresolved() {
        // `Malformed` is a 2xx: the video is live and only the handle is lost. `failed` would invite a
        // duplicate, so it stays in the window and the next attempt quarantines it.
        let h = Harness::new();
        let post = post_id(48);
        let target = one_target(&h, post);
        h.publisher.push_error(ProviderError::Malformed {
            provider: "vicevox",
            detail: "publish_id missing from the response".to_owned(),
        });

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("nothing can be concluded from an unreadable answer");
        assert!(!error.is_retriable(), "{error:?}");

        let row = h.store.target(target).expect("the target");
        assert_eq!(
            row.status,
            PostStatus::Publishing,
            "a video that may be live must not be recorded as failed"
        );
        assert!(row.last_error.is_none());

        // And the attempt after it takes the conservative branch, which is the whole point.
        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the retry settles it");
        assert_eq!(
            result["targets"][0]["outcome"],
            serde_json::json!("quarantined"),
            "an unreadable answer is exactly what the quarantine is for"
        );
        assert_eq!(
            h.publisher.publish_count(),
            0,
            "the retry must not send a second video"
        );
    }

    #[test]
    fn only_a_refusal_the_platform_pronounced_may_be_written_on_the_row() {
        // The classification, asserted directly and in both directions, because getting one
        // variant wrong here is either a post stuck for ever (too careful) or a customer told a
        // live video failed (not careful enough).
        for error in [
            ProviderError::ContentRefused {
                provider: "vicevox",
                reason: "no".to_owned(),
            },
            ProviderError::Unauthorized {
                provider: "vicevox",
            },
            ProviderError::Rejected {
                provider: "vicevox",
                status: 400,
                code: None,
                message: "bad request".to_owned(),
            },
            ProviderError::Config("no client id"),
        ] {
            assert!(settles_on_the_row(&error), "{error:?}");
        }

        for error in [
            // Retriable: the job is coming back, and settling it would cost the customer the post.
            ProviderError::RateLimited {
                provider: "vicevox",
                retry_after: None,
                message: "slow down".to_owned(),
            },
            ProviderError::Unavailable {
                provider: "vicevox",
                status: 503,
                message: "later".to_owned(),
            },
            ProviderError::Timeout {
                provider: "vicevox",
                timeout: Duration::from_secs(30),
            },
            // Terminal, and still not ours to conclude: a 2xx we could not parse means the video
            // is live.
            ProviderError::Malformed {
                provider: "vicevox",
                detail: "no publish_id".to_owned(),
            },
        ] {
            assert!(!settles_on_the_row(&error), "{error:?}");
        }

        // The wrapper answers with its cause rather than for it.
        assert!(settles_on_the_row(&ProviderError::Exhausted {
            provider: "vicevox",
            attempts: 3,
            last: Box::new(ProviderError::Unauthorized {
                provider: "vicevox"
            }),
        }));
    }

    #[tokio::test]
    async fn a_platform_refusal_settles_the_target_and_does_not_retry() {
        // The platform looked at the video and said no. Retrying sends the same bytes to the same
        // refusal and burns the attempt budget; the customer needs the reason on the row instead.
        let h = Harness::new();
        let post = post_id(5);
        let target = one_target(&h, post);
        h.publisher
            .fail_next_publish("this caption violates community guidelines");

        let result = run(&h.context, &publish_job(post))
            .await
            .expect("the job records the refusal and succeeds");

        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert!(
            row.last_error
                .as_deref()
                .is_some_and(|error| error.contains("community guidelines")),
            "the platform's own reason must reach the customer: {:?}",
            row.last_error
        );
        assert_eq!(result["status"], serde_json::json!("failed"));
    }

    #[tokio::test]
    async fn a_transient_failure_before_the_claim_leaves_the_target_unsent_for_the_retry() {
        // A ViceVox upload sends nothing to the audience. Its outage must not quarantine the
        // target or fail it: the retry claims it and posts once.
        let h = Harness::new();
        let post = post_id(7);
        let target = one_target(&h, post);
        h.publisher.push_stage_error(ProviderError::Unavailable {
            provider: "vicevox",
            status: 503,
            message: "upload service down".to_owned(),
        });

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("the job comes back");
        assert!(error.is_retriable(), "{error:?}");
        let row = h.store.target(target).expect("the target");
        assert!(
            matches!(row.status, PostStatus::Scheduled | PostStatus::Queued),
            "unclaimed: {:?}",
            row.status
        );
        assert!(h.publisher.publishes().is_empty());

        run(&h.context, &publish_job(post))
            .await
            .expect("the retry publishes");
        assert_eq!(
            h.store.target(target).map(|row| row.status),
            Some(PostStatus::Posted)
        );
        assert_eq!(h.publisher.publishes().len(), 1);
    }

    #[tokio::test]
    async fn a_refusal_before_the_claim_settles_the_target_with_its_reason() {
        let h = Harness::new();
        let post = post_id(8);
        let target = one_target(&h, post);
        h.publisher.push_stage_error(ProviderError::Rejected {
            provider: "vicevox",
            status: 422,
            code: Some("invalid_input".to_owned()),
            message: "the video is too long".to_owned(),
        });

        run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded");
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Failed);
        assert!(
            row.last_error
                .as_deref()
                .is_some_and(|error| error.contains("the video is too long")),
            "{:?}",
            row.last_error
        );
        assert!(h.publisher.publishes().is_empty());
    }

    #[tokio::test]
    async fn one_accounts_outage_does_not_cost_the_customer_the_others() {
        // A rate limit on one account's post must not stop the next. The job comes back retriable
        // and the settled target answers `Settled` on the retry.
        let h = Harness::new();
        let post = post_id(6);
        let limited_target = target_id(10);
        let posted_target = target_id(11);
        h.store
            .seed_account(team(), account_id(10), "vicevox-key-1");
        h.store
            .seed_account(team(), account_id(11), "vicevox-key-2");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![
                target_row(limited_target, post, account_id(10)),
                target_row(posted_target, post, account_id(11)),
            ],
        );
        h.publisher.push_error(ProviderError::RateLimited {
            provider: "vicevox",
            retry_after: Some(std::time::Duration::from_secs(45)),
            message: "slow down".to_owned(),
        });

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("one target is unfinished");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            error.retry_after(),
            Some(std::time::Duration::from_secs(45)),
            "ViceVox's own wait hint must survive"
        );

        // The second account's post went out even though the first did not, and the post
        // reflects both.
        assert_eq!(
            h.store.target(posted_target).map(|row| row.status),
            Some(PostStatus::Posted)
        );
        assert_eq!(h.store.post_status(post), Some(PostStatus::Publishing));
    }

    /// Seed one ready post `after` from now and run the publish job against it.
    fn run_a_post_scheduled_ahead(
        h: &Harness,
        post: PostId,
        after: chrono::TimeDelta,
    ) -> impl std::future::Future<Output = WorkerError> + '_ {
        let target = one_target(h, post);
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).at(h.now() + after),
            vec![target_row(target, post, account_id(1))],
        );
        async move {
            run(&h.context, &publish_job(post))
                .await
                .expect_err("too early")
        }
    }

    #[tokio::test]
    async fn a_post_scheduled_inside_the_backoff_cap_waits_rather_than_publishing_early() {
        // Publishing early is as unrecoverable as publishing twice: a launch post that goes out
        // the night before cannot be unsent either.
        //
        // Inside the cap the deferral is exact, and this is the ordinary case — a worker whose
        // clock is slightly ahead of the queue's.
        let h = Harness::new();
        let error =
            run_a_post_scheduled_ahead(&h, post_id(7), chrono::TimeDelta::minutes(20)).await;
        assert!(error.is_retriable());
        assert_eq!(
            error.retry_after(),
            Some(std::time::Duration::from_mins(20))
        );
        assert!(error.retry_after().unwrap() <= h.context.backoff.cap());
        assert_eq!(h.publisher.publish_count(), 0);
    }

    #[tokio::test]
    async fn a_post_scheduled_beyond_the_backoff_cap_is_skipped_rather_than_buried() {
        // Beyond the backoff cap a deferral would be clamped and eventually bury a moved post. Skipped
        // spends no budget, releases the dedupe key, and `jobs::reconcile` re-queues the post when due.
        let h = Harness::new();
        let error = run_a_post_scheduled_ahead(&h, post_id(7), chrono::TimeDelta::hours(6)).await;
        assert!(
            !error.is_retriable(),
            "a retriable answer here is what spends the attempt budget: {error}"
        );
        assert!(
            matches!(error, WorkerError::Skipped { .. }),
            "expected a skip, got {error:?}"
        );
        assert_eq!(h.publisher.publish_count(), 0);
    }

    #[tokio::test]
    async fn a_post_with_no_rendered_video_fails_terminally_rather_than_waiting() {
        // The render job owns producing it. A publisher that waited would hold a lease on work it
        // is not doing, and the post would sit in `publishing` with nothing behind it.
        let h = Harness::new();
        let post = post_id(8);
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).without_media_key(),
            vec![target_row(target_id(20), post, account_id(1))],
        );

        let error = run(&h.context, &publish_job(post))
            .await
            .expect_err("no video");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn polling_backs_off_and_gives_the_lease_back_rather_than_holding_it_forever() {
        // A post ViceVox is still working on after the poll budget is not stuck; the handle is on
        // the row, so re-queuing costs one claim and frees this worker for something that can
        // finish.
        let h = Harness::new();
        let post = post_id(10);
        let target = one_target(&h, post);
        let patient = Arc::new(FakePlatform::new().with_polls_until_terminal(100));
        let mut context = h.context.clone();
        context.publisher = Arc::clone(&patient) as _;

        let error = run(&context, &publish_job(post))
            .await
            .expect_err("still transcoding");
        assert!(error.is_retriable(), "{error:?}");

        // The lease is given back with the handle recorded, so the retry resumes.
        assert!(
            h.store
                .target(target)
                .is_some_and(|row| row.platform_post_id.is_some())
        );
        assert_eq!(patient.publish_count(), 1);
        let waits = h.sleeper.waits();
        assert_eq!(
            waits.len(),
            usize::try_from(h.context.config.publish_poll_limit()).unwrap_or(0)
        );
        assert!(
            waits.windows(2).any(|pair| pair[1] > pair[0]),
            "the poll interval must grow: {waits:?}"
        );
        assert!(
            waits
                .iter()
                .all(|wait| *wait <= h.context.publish_backoff.cap()),
            "a poll interval past the cap holds the lease for nothing: {waits:?}"
        );
    }

    #[tokio::test]
    async fn a_cross_tenant_publish_finds_nothing() {
        // Row-level security's own answer. A job stamped for the wrong team must not reach another
        // customer's post, and "not found" is the only answer that does not confirm the id.
        let h = Harness::new();
        let post = post_id(11);
        one_target(&h, post);

        let stray = job(
            JobKind::Publish,
            Some(crate::harness::other_team()),
            serde_json::json!({ "postId": post }),
        );
        let error = run(&h.context, &stray).await.expect_err("wrong tenant");
        assert!(
            matches!(
                error,
                WorkerError::Missing { .. } | WorkerError::Database(looptake_db::DbError::NotFound)
            ),
            "a cross-tenant read must be indistinguishable from a missing row: {error:?}"
        );
        assert!(!error.is_retriable(), "{error:?}");
        assert_eq!(h.publisher.publish_count(), 0);
    }

    #[test]
    fn the_quarantine_message_says_what_is_unknown_and_what_to_do() {
        // It reaches the customer through `GET /posts/{id}`. "Internal error" would leave them
        // unable to decide whether to post it again, which is the only decision available.
        assert!(QUARANTINE_MESSAGE.contains("may or may not"));
        assert!(QUARANTINE_MESSAGE.contains("re-post"));
        assert!(!QUARANTINE_MESSAGE.contains("internal"));
    }

    #[tokio::test]
    async fn a_sandboxed_publish_never_reaches_the_platform() {
        // An `lt_test_` key must never put anything on a real account.
        let h = Harness::new();
        let post = post_id(41);
        let target = one_target(&h, post);

        let result = run(
            &h.context,
            &job(
                JobKind::Publish,
                Some(team()),
                serde_json::json!({ "postId": post, "sandbox": true }),
            ),
        )
        .await
        .expect("the sandbox settles every target");

        assert_eq!(result["sandbox"], serde_json::json!(true));
        assert_eq!(
            h.publisher.publish_count(),
            0,
            "a test key reached the platform"
        );

        // And the row is terminal, so the post does not sit in `publishing` for ever waiting for a
        // send that will never happen.
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.status, PostStatus::Posted);
        assert!(
            row.platform_post_id
                .as_deref()
                .is_some_and(|id| id.starts_with(SANDBOX_ID_PREFIX)),
            "a rehearsal must not be mistakable for a real post: {:?}",
            row.platform_post_id
        );
        assert_eq!(h.store.post_status(post), Some(PostStatus::Posted));
    }

    #[tokio::test]
    async fn a_payload_without_the_flag_still_publishes() {
        // The absent-means-live default, asserted rather than assumed. Getting this backwards
        // would silently stop every post already queued from going out.
        let h = Harness::new();
        let post = post_id(42);
        one_target(&h, post);

        run(
            &h.context,
            &job(
                JobKind::Publish,
                Some(team()),
                serde_json::json!({ "postId": post }),
            ),
        )
        .await
        .expect("it publishes");
        assert_eq!(h.publisher.publish_count(), 1);
    }

    #[tokio::test]
    async fn the_runs_tiktok_switches_reach_the_platform() {
        // The interaction switches from `POST /automations` and `POST /posts` must reach the platform
        // request.
        let h = Harness::new();
        let post = post_id(43);
        one_target(&h, post);

        run(
            &h.context,
            &job(
                JobKind::Publish,
                Some(team()),
                serde_json::json!({
                    "postId": post,
                    "tiktokOptions": { "disableDuet": true, "disableStitch": true }
                }),
            ),
        )
        .await
        .expect("it publishes");

        let sent = h.publisher.publishes();
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].interaction.disable_duet,
            "{:?}",
            sent[0].interaction
        );
        assert!(
            sent[0].interaction.disable_stitch,
            "{:?}",
            sent[0].interaction
        );
        // Unsaid is not the same as "no". A default of `true` here would turn comments off for
        // every post that never mentioned them.
        assert!(
            !sent[0].interaction.disable_comment,
            "{:?}",
            sent[0].interaction
        );
    }

    #[tokio::test]
    async fn the_declarations_reach_the_platform_from_the_row_and_not_from_the_payload() {
        // Read off the post row rather than the job: one source for a declaration. `true` because
        // `false` would pass even if the wire value were a constant.
        let h = Harness::new();
        let post = post_id(44);
        let target = target_id(44);
        h.store.seed_account(team(), account_id(44), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()).declaring(looptake_core::Declarations {
                made_for_kids: Some(true),
                branded_content: Some(true),
                ..looptake_core::Declarations::default()
            }),
            vec![target_row(target, post, account_id(44))],
        );

        // The payload names no declarations at all, which is the point: nothing here can supply
        // one, so anything that arrives came off the row.
        run(
            &h.context,
            &job(
                JobKind::Publish,
                Some(team()),
                serde_json::json!({ "postId": post }),
            ),
        )
        .await
        .expect("it publishes");

        let sent = h.publisher.publishes();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].declarations.made_for_kids, Some(true));
        assert_eq!(sent[0].declarations.branded_content, Some(true));
        // Unstated stays unstated all the way to the client, which omits the key rather than
        // sending a `false` nobody said.
        assert_eq!(sent[0].declarations.brand_organic, None);
    }

    #[tokio::test]
    async fn a_refused_token_fails_the_target_and_asks_for_a_reconnect() {
        // The token is the team's, so the connection needs a reconnect and the account stays as it
        // is. Refused at the upload, before the claim, and at the post action.
        for (n, at_stage) in [(70, true), (71, false)] {
            let h = Harness::new();
            let post = post_id(n);
            let target = one_target(&h, post);
            let refusal = ProviderError::Unauthorized {
                provider: "vicevox",
            };
            if at_stage {
                h.publisher.push_stage_error(refusal);
            } else {
                h.publisher.push_error(refusal);
            }

            run(&h.context, &publish_job(post))
                .await
                .expect("the refusal is recorded and the job settles");

            assert_eq!(h.publisher.publish_count(), 0, "at_stage: {at_stage}");
            let row = h.store.target(target).expect("the target");
            assert_eq!(row.status, PostStatus::Failed, "at_stage: {at_stage}");
            assert_eq!(
                h.store.reconnect_reason(team()).as_deref(),
                Some(looptake_providers::REFUSED),
                "at_stage: {at_stage}"
            );
            assert_eq!(
                h.store.account_state(account_id(1)),
                Some((looptake_core::AccountStatus::Connected, None)),
                "at_stage: {at_stage}"
            );
        }
    }

    #[tokio::test]
    async fn a_refusal_of_the_post_leaves_the_account_connected() {
        // Only a refused key says something about the account; a refused video does not.
        let h = Harness::new();
        let post = post_id(72);
        one_target(&h, post);
        h.publisher
            .fail_next_publish("this audio is not licensed for your region");

        run(&h.context, &publish_job(post))
            .await
            .expect("the refusal is recorded and the job settles");

        assert_eq!(
            h.store.account_state(account_id(1)),
            Some((looptake_core::AccountStatus::Connected, None))
        );
    }

    #[tokio::test]
    async fn the_stored_video_is_uploaded_to_the_accounts_network() {
        // ViceVox takes the file, never a URL, and each account's network shapes the post.
        let h = Harness::new();
        let post = post_id(73);
        let target = one_target(&h, post);
        let reddit = Arc::new(FakePlatform::new().with_network("reddit"));
        let mut context = h.context.clone();
        context.publisher = Arc::clone(&reddit) as _;
        h.store.with_target(target, |row| {
            row.copy.destination = Some("r/smallbusiness".to_owned());
        });

        run(&context, &publish_job(post))
            .await
            .expect("it publishes");

        let sent = reddit.last_publish().expect("a publish");
        assert_eq!(sent.network, "reddit");
        assert_eq!(sent.destination.as_deref(), Some("r/smallbusiness"));
        // The account's own ViceVox id, as `MemoryStore::seed_account` writes it.
        assert_eq!(
            sent.remote_id,
            format!("remote_{}", account_id(1).as_uuid().as_u128())
        );
        let row = h.store.target(target).expect("the target");
        assert_eq!(
            row.post_url,
            row.platform_post_id
                .map(|id| format!("https://fake.looptake.test/reddit/{id}"))
        );
    }

    #[test]
    fn the_permissive_spellings_mean_the_same_thing() {
        // `allowComments: false` is the same instruction as `disableComment: true`, and a customer
        // who sent the first and got neither would have no way to tell.
        let block = looptake_api_interaction(&serde_json::json!({ "allowDuet": false }));
        assert_eq!(block["disableDuet"], serde_json::json!(true));
        // An explicit `disable*` wins over the permissive spelling rather than being overwritten
        // by it, because it is the more specific of the two.
        let both = looptake_api_interaction(&serde_json::json!({
            "disableDuet": false,
            "allowDuet": false
        }));
        assert_eq!(both["disableDuet"], serde_json::json!(false));
    }

    /// The API's own reader, reproduced here because `apps/worker` does not depend on `apps/api`.
    ///
    /// Kept in step by `tests/e2e`, which drives the real one through HTTP and asserts at the
    /// platform fake — this is the unit-level check on the spelling rules alone.
    fn looptake_api_interaction(options: &serde_json::Value) -> serde_json::Value {
        let map = options.as_object().cloned().unwrap_or_default();
        let flag = |name: &str| map.get(name).and_then(serde_json::Value::as_bool);
        let mut block = serde_json::Map::new();
        for name in ["disableComment", "disableDuet", "disableStitch"] {
            if let Some(value) = flag(name) {
                block.insert(name.to_owned(), serde_json::json!(value));
            }
        }
        for (allow, disable) in [
            ("allowComments", "disableComment"),
            ("allowDuet", "disableDuet"),
            ("allowStitch", "disableStitch"),
        ] {
            if let Some(value) = flag(allow) {
                block
                    .entry(disable.to_owned())
                    .or_insert(serde_json::json!(!value));
            }
        }
        serde_json::Value::Object(block)
    }
}
