//! Put work back on the queue when the job that was going to do it is gone.
//!
//! `looptake_reclaim_expired_jobs` buries a job whose lease expired on its last attempt, so no
//! runtime settles it. This per-team recurring job re-queues publishes for overdue `scheduled`
//! posts (approved, media ready) and renders for content rows still `pending`/`rendering`.
//! Re-queues use the normal dedupe keys, which conflict with any live job, so they cannot
//! double-publish or double-render. Recovered publishes lose TikTok's interaction switches
//! (payload-only fields).

use looptake_core::{ApprovalStatus, RenderStatus, TeamId};
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{JobKind, payload, team};
use crate::ports::StalledWork;

/// What a reconciliation job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconcilePayload {
    /// Whether to queue the next run. `false` for a one-off sweep triggered by hand.
    #[serde(default = "yes")]
    pub reschedule: bool,
    /// How many rows each sweep considers, overriding the worker's own batch size. One limit for
    /// both halves: both are bounded by the same lease.
    #[serde(default)]
    pub limit: Option<i64>,
}

const fn yes() -> bool {
    true
}

/// Re-queue one team's abandoned publishes.
///
/// # Errors
///
/// [`crate::error::WorkerError`]. A job with no team is a terminal payload error, because the scope
/// cannot be opened without one; a store or queue failure is whatever the port reported, which is
/// retriable for an outage.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: ReconcilePayload = payload(job)?;

    // Before anything that can fail: this job is its own only producer, so an early return would
    // end the recurrence for this team.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context, job, team).await?;
        queued_next = true;
    }

    let now = context.now();
    let limit = input
        .limit
        .unwrap_or_else(|| context.config.reconcile_batch());
    let due = context.posts.due(team, now, limit).await?;

    let mut requeued = 0_usize;
    let mut waiting_on_a_human = 0_usize;
    let mut waiting_on_media = 0_usize;
    let mut mirrored = 0_usize;

    for post in &due {
        if !ApprovalStatus::may_publish(post.approval_status) {
            waiting_on_a_human += 1;
            continue;
        }
        if post.render_status != RenderStatus::Ready {
            // The post's mirror may lag a render recovered by this sweep. See
            // [`catch_up_render_status`].
            if !catch_up_render_status(context, team, post).await {
                waiting_on_media += 1;
                continue;
            }
            mirrored += 1;
        }

        let new = NewJob {
            id: looptake_core::JobId::from_uuid(context.uuid()),
            workspace_id: Some(post.workspace_id),
            kind: JobKind::Publish.as_str().to_owned(),
            // The shape `apps/api::jobs::post_publish` builds, with `sandbox` from the row.
            // `tiktokOptions` is not on the row, so it is absent.
            payload: serde_json::json!({ "postId": post.id, "sandbox": post.sandbox }),
            // Now: the slot has already passed.
            run_at: None,
            // Default priority, not the sweep's background 200: a late post must not wait behind a
            // refresh.
            priority: None,
            max_attempts: None,
            // A live publish job for this post already holds this key, so the insert is then a
            // no-op.
            dedupe_key: Some(format!("post.publish:{}", post.id)),
        };

        // A failure here is one post, not the sweep: the post stays `scheduled` and is found next
        // run.
        match context.queue.enqueue(Some(team), &new).await {
            Ok(_) => {
                requeued += 1;
                tracing::info!(
                    post_id = %post.id,
                    scheduled_time = ?post.scheduled_time,
                    "re-queued a publish for a scheduled post that had none"
                );
            }
            Err(error) => {
                tracing::warn!(post_id = %post.id, %error, "could not re-queue a due post");
            }
        }
    }

    // Not the sweep's own `workspace_id`: each stalled row names its own workspace.
    let renders = sweep_renders(context, team, limit).await?;

    Ok(serde_json::json!({
        "considered": due.len(),
        // Counts enqueues the queue accepted, including dedupe no-ops; not "posts that were stuck".
        "requeued": requeued,
        "waitingOnAHuman": waiting_on_a_human,
        "waitingOnMedia": waiting_on_media,
        // Posts whose `render_status` lagged a `ready` content row; a rising count means renders
        // finished without their post attached (recovered renders). See [`catch_up_render_status`].
        "renderStatusMirrored": mirrored,
        "queuedNext": queued_next,
        "renders": renders,
    }))
}

/// Bring one post's `render_status` up to date with the content row it names, and say whether it
/// is now publishable.
///
/// `posts.render_status` is a mirror, moved to `Ready` only by a render or ingest that has the post
/// on its payload. A render recovered by [`sweep_renders`] has no post, so without this the post
/// would wait on media that already exists for ever. Writes the column so every reader sees it.
/// Only moves from a content row that is `ready`, never writes `Failed`. A failed read or write
/// returns `false` with a warning; the next pass retries.
async fn catch_up_render_status(
    context: &WorkerContext,
    team: TeamId,
    post: &crate::ports::DuePost,
) -> bool {
    // No content row: `create_post_in` already writes `ready` for that case, so do not guess.
    let Some(content_id) = post.content_id else {
        return false;
    };
    let row = match context.content.load(team, content_id).await {
        Ok(row) => row,
        Err(error) => {
            tracing::warn!(
                post_id = %post.id,
                %content_id,
                %error,
                "could not read the content row a due post is waiting on"
            );
            return false;
        }
    };
    if row.render_status != RenderStatus::Ready {
        return false;
    }
    if let Err(error) = context
        .posts
        .set_post_render_status(team, post.id, RenderStatus::Ready, None)
        .await
    {
        tracing::warn!(
            post_id = %post.id,
            %error,
            "could not mirror a finished render onto the post waiting for it"
        );
        return false;
    }
    tracing::info!(
        post_id = %post.id,
        %content_id,
        "a post was waiting on a render that had already finished under another job"
    );
    true
}

/// Re-queue the renders whose job is gone, and report the ones that cannot be re-queued.
///
/// A render job buried by the reclaimer never queues its release, leaving the row `rendering` with
/// usage held. Re-queueing can still produce the video (Studio rows poll their saved provider
/// job id); if it fails again, the normal release path runs. Dedupe keys `content.render:<id>` and
/// `studio.render:<id>` stop duplicate renders and duplicate provider submissions.
/// A recovered render has no post hand-off; [`catch_up_render_status`] unblocks the post later.
/// Fetched rows cannot be rebuilt and are counted instead. See [`StalledWork::Fetched`].
async fn sweep_renders(
    context: &WorkerContext,
    team: TeamId,
    limit: i64,
) -> WorkerResult<serde_json::Value> {
    let stalled = context.content.stalled(team, limit).await?;

    let mut requeued = 0_usize;
    let mut nothing_to_requeue = 0_usize;

    for row in &stalled {
        // The shapes `apps/api::jobs::content_render` and `studio_render` build, duplicated because
        // this crate does not depend on `apps/api`; `tests/e2e` holds them to each other.
        let (kind, payload, dedupe) = match &row.work {
            StalledWork::Deck => (
                JobKind::Render,
                serde_json::json!({
                    "contentId": row.id,
                    // Nothing is held, but the block is still required: the row must stop saying
                    // `rendering` if this render is buried too.
                    "release": {
                        "kind": "content",
                        "refId": row.id.as_uuid(),
                    },
                }),
                format!("content.render:{}", row.id),
            ),
            StalledWork::Studio { studio_render_id } => (
                JobKind::Studio,
                serde_json::json!({
                    "contentId": row.id,
                    "studioRenderId": studio_render_id,
                    // The ledger knows what is held against the row; a second release finds nothing.
                    "release": {
                        "kind": "content",
                        "refId": row.id.as_uuid(),
                    },
                }),
                format!("studio.render:{}", row.id),
            ),
            StalledWork::Fetched => {
                nothing_to_requeue += 1;
                tracing::warn!(
                    content_id = %row.id,
                    status = %row.status.as_str(),
                    "a fetched piece is unfinished and its source URLs were only ever on the job \
                     that was going to fetch them"
                );
                continue;
            }
        };

        let new = NewJob {
            id: looptake_core::JobId::from_uuid(context.uuid()),
            workspace_id: Some(row.workspace_id),
            kind: kind.as_str().to_owned(),
            payload,
            // Now: the row has been waiting.
            run_at: None,
            // Default priority: a customer is polling for this.
            priority: None,
            max_attempts: None,
            // Stops duplicate renders. See the doc above.
            dedupe_key: Some(dedupe),
        };

        // A failure here is one row, not the sweep: the row is found again next run.
        match context.queue.enqueue(Some(team), &new).await {
            Ok(_) => {
                requeued += 1;
                tracing::info!(
                    content_id = %row.id,
                    kind = kind.as_str(),
                    "re-queued a render for a content row that had none"
                );
            }
            Err(error) => {
                tracing::warn!(content_id = %row.id, %error, "could not re-queue a stalled render");
            }
        }
    }

    Ok(serde_json::json!({
        "considered": stalled.len(),
        // Enqueues accepted, including dedupe no-ops; not "rows that were stuck".
        "requeued": requeued,
        "nothingToRequeue": nothing_to_requeue,
    }))
}

/// What one team's sweep for one slot is queued under.
///
/// The slot is in the key: a team-only key would collide with the running job and drop its
/// successor (see [`crate::jobs::next_slot`]). The `post.reconcile:` prefix keeps this disjoint
/// from the `post.publish:` keys the sweep hands out.
fn dedupe_key(team: TeamId, slot: chrono::DateTime<chrono::Utc>) -> String {
    format!("post.reconcile:{team}:{}", slot.to_rfc3339())
}

/// Make sure this team has a sweep running, and never fail the caller for it.
///
/// The successor chain needs a first job, and no request produces one. Called at the top of the
/// publish and studio consumers: those are the teams with work that can be lost, it runs long
/// before a retry budget is spent, and every route to a scheduled post ends in a publish job. Never
/// fails the caller: errors are logged. The dedupe key makes repeat calls a no-op.
pub async fn ensure_scheduled(context: &WorkerContext, job: &Job, team: TeamId) {
    if let Err(error) = enqueue_next(context, job, team).await {
        tracing::warn!(%team, %error, "could not start this team's publish reconciliation");
    }
}

/// Queue this team's next sweep, for the slot its grid opens next.
async fn enqueue_next(context: &WorkerContext, job: &Job, team: TeamId) -> WorkerResult<()> {
    let interval = chrono::TimeDelta::from_std(context.config.reconcile_interval())
        .unwrap_or_else(|_| chrono::TimeDelta::minutes(15));
    // One binding for both run time and key: the collision argument needs the job to run at the
    // slot its key names.
    let at = crate::jobs::next_slot(Some(team), interval, context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::Reconcile.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Background priority: this sweep normally finds nothing.
        priority: Some(200),
        max_attempts: None,
        dedupe_key: Some(dedupe_key(team, at)),
    };
    context.queue.enqueue(Some(team), &new).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{
        Harness, account_id, automation, automation_id, content_id, job, post_id, target_id, team,
        workspace,
    };
    use crate::memory::{PostSeed, target_row};
    use chrono::{DateTime, Utc};
    use looptake_core::{ContentId, Format, PostStatus};
    use uuid::Uuid;

    fn reconcile_job(payload: serde_json::Value) -> Job {
        job(JobKind::Reconcile, Some(team()), payload)
    }

    /// A scheduled post whose slot passed an hour before the harness epoch.
    fn seed_due(h: &Harness, seed: PostSeed) {
        let id = seed.id;
        h.store.seed_post(
            team(),
            seed,
            vec![target_row(target_id(1), id, account_id(1))],
        );
    }

    fn overdue(h: &Harness) -> chrono::DateTime<chrono::Utc> {
        h.context.now() - chrono::TimeDelta::hours(1)
    }

    #[tokio::test]
    async fn a_post_whose_publish_job_was_lost_is_put_back_on_the_queue() {
        // A reclaimer-buried publish job leaves the post `scheduled` with nothing to read it again.
        let h = Harness::new();
        let post = post_id(1);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                ..PostSeed::ready(post, workspace())
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(1));
        assert_eq!(result["requeued"], serde_json::json!(1));

        let publishes: Vec<_> = h
            .store
            .enqueued()
            .into_iter()
            .filter(|queued| queued.kind == JobKind::Publish.as_str())
            .collect();
        assert_eq!(publishes.len(), 1, "{publishes:?}");
        assert_eq!(
            publishes[0].payload["postId"],
            serde_json::json!(post.to_string())
        );
        assert_eq!(
            publishes[0].dedupe_key.as_deref(),
            Some(format!("post.publish:{post}").as_str()),
            "without this key the sweep is a duplicate publisher rather than a repair"
        );
    }

    #[tokio::test]
    async fn a_sandbox_post_is_recovered_as_a_sandbox_post() {
        // `sandbox` is on the row so it survives; a recovered `lt_test_` post must never reach a
        // real platform.
        let h = Harness::new();
        let post = post_id(2);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                sandbox: true,
                ..PostSeed::ready(post, workspace())
            },
        );

        run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");

        let publish = h
            .store
            .enqueued()
            .into_iter()
            .find(|queued| queued.kind == JobKind::Publish.as_str())
            .expect("a publish job");
        assert_eq!(
            publish.payload["sandbox"],
            serde_json::json!(true),
            "a recovered sandbox post was queued to reach real platforms"
        );
    }

    #[tokio::test]
    async fn a_post_waiting_on_a_reviewer_is_left_alone() {
        // Waiting for review, not late. The publisher would refuse it, and `requeue_publish`
        // re-queues it when the reviewer acts.
        let h = Harness::new();
        let post = post_id(3);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                ..PostSeed::ready(post, workspace())
                    .awaiting(looptake_core::ApprovalStatus::Pending)
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(1));
        assert_eq!(result["requeued"], serde_json::json!(0));
        assert_eq!(result["waitingOnAHuman"], serde_json::json!(1));
        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Publish.as_str())
        );
    }

    #[tokio::test]
    async fn a_held_runs_overdue_post_is_not_swept_up() {
        // During a hold the held slots pass and look like abandoned posts. Without the predicate in
        // `SELECT_DUE` they would be queued every run and refused. A held post is not considered at
        // all.
        let h = Harness::new();
        let post = post_id(31);
        let id = automation_id(7);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                ..PostSeed::ready(post, workspace()).scheduled_by(id)
            },
        );
        let mut subject = automation(id, h.now().date_naive());
        subject.status = looptake_core::AutomationStatus::Paused;
        h.store.seed_automation(team(), subject);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(0));
        assert_eq!(result["requeued"], serde_json::json!(0));
        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Publish.as_str()),
            "the sweep queued a publisher for a run the customer is holding"
        );

        // And resuming the run makes the same post sweepable.
        let mut resumed = automation(id, h.now().date_naive());
        resumed.status = looptake_core::AutomationStatus::Launched;
        h.store.seed_automation(team(), resumed);
        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(1));
        assert_eq!(result["requeued"], serde_json::json!(1));
    }

    #[tokio::test]
    async fn a_post_whose_video_does_not_exist_yet_is_left_alone() {
        // Its render owns queueing the publish; a publisher with no media would fail terminally.
        let h = Harness::new();
        let post = post_id(4);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace())
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["requeued"], serde_json::json!(0));
        assert_eq!(result["waitingOnMedia"], serde_json::json!(1));
        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Publish.as_str())
        );
    }

    #[tokio::test]
    async fn a_post_waiting_on_a_render_that_has_already_finished_is_published() {
        // A render recovered by `sweep_renders` does not update `posts.render_status`; the sweep
        // must read the content row and publish.
        let h = Harness::new();
        let post = post_id(20);
        let content = content_id(20);
        let mut row = crate::memory::content_row(content, workspace(), Format::WallOfText, None, 0);
        row.render_status = RenderStatus::Ready;
        row.output_url = Some("https://cdn.example/recovered.mp4".to_owned());
        h.store.seed_content(team(), row);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace()).holding(content)
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(
            result["renderStatusMirrored"],
            serde_json::json!(1),
            "the sweep believed the mirror over the row it can read: {result}"
        );
        assert_eq!(result["waitingOnMedia"], serde_json::json!(0), "{result}");
        assert_eq!(result["requeued"], serde_json::json!(1), "{result}");
        assert!(
            h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Publish.as_str()),
            "no publisher was queued for a post whose video exists"
        );
        // Written back to the row: `GET /posts` and `requeue_publish` read this column.
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Ready),
            "the mirror was not written back"
        );
    }

    #[tokio::test]
    async fn a_post_whose_content_row_is_still_rendering_is_still_left_alone() {
        // A content row that is not `ready` must leave the post alone.
        let h = Harness::new();
        let post = post_id(21);
        let content = content_id(21);
        h.store.seed_content(
            team(),
            crate::memory::content_row(content, workspace(), Format::WallOfText, None, 0),
        );
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace()).holding(content)
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(
            result["renderStatusMirrored"],
            serde_json::json!(0),
            "{result}"
        );
        assert_eq!(result["waitingOnMedia"], serde_json::json!(1), "{result}");
        assert_eq!(result["requeued"], serde_json::json!(0), "{result}");
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Pending),
            "a post whose render has not finished was marked ready"
        );
    }

    #[tokio::test]
    async fn a_post_whose_content_row_belongs_to_another_team_is_not_mirrored() {
        // The content read is team-scoped; a refusal counts as "not ready".
        let h = Harness::new();
        let post = post_id(22);
        let content = content_id(22);
        let mut row = crate::memory::content_row(content, workspace(), Format::WallOfText, None, 0);
        row.render_status = RenderStatus::Ready;
        h.store.seed_content(crate::harness::other_team(), row);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace()).holding(content)
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(
            result["renderStatusMirrored"],
            serde_json::json!(0),
            "{result}"
        );
        assert_eq!(result["waitingOnMedia"], serde_json::json!(1), "{result}");
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Pending),
            "another team's content row moved this team's post"
        );
    }

    #[tokio::test]
    async fn a_post_whose_slot_has_not_come_is_not_touched() {
        let h = Harness::new();
        let post = post_id(5);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(h.context.now() + chrono::TimeDelta::hours(1)),
                ..PostSeed::ready(post, workspace())
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(0));
        assert_eq!(result["requeued"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn a_post_that_has_already_published_is_not_republished() {
        // `due` filters on `scheduled`, so a `posted` row is invisible. Asserted, not assumed.
        let h = Harness::new();
        let post = post_id(6);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                status: PostStatus::Posted,
                ..PostSeed::ready(post, workspace())
            },
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(0));
        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Publish.as_str())
        );
    }

    #[tokio::test]
    async fn another_teams_overdue_post_is_not_this_teams_business() {
        let h = Harness::new();
        let post = post_id(7);
        let id = post;
        h.store.seed_post(
            crate::harness::other_team(),
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                ..PostSeed::ready(post, workspace())
            },
            vec![target_row(target_id(2), id, account_id(2))],
        );

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["considered"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn the_sweep_queues_its_successor_before_it_reads_anything() {
        // A store that will not answer must cost this team one run, never the schedule.
        let h = Harness::new();
        h.store.push_failure(crate::error::WorkerError::Provider(
            looptake_providers::ProviderError::Timeout {
                provider: "postgres",
                timeout: std::time::Duration::from_secs(5),
            },
        ));

        let error = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect_err("the read failed");
        assert!(error.is_retriable(), "{error:?}");

        assert!(
            h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Reconcile.as_str()),
            "the failure took the team's recurrence with it"
        );
    }

    #[tokio::test]
    async fn publishing_starts_this_teams_sweep_if_nothing_else_has() {
        // Generation one: the first sweep must come from the publish path. Driven through
        // `publish::run` so the wiring is tested, not only `ensure_scheduled`.
        let h = Harness::new();
        let post = post_id(20);
        seed_due(
            &h,
            PostSeed {
                scheduled_time: Some(overdue(&h)),
                ..PostSeed::ready(post, workspace())
            },
        );
        h.store.seed_account(team(), account_id(1), "vicevox-key");

        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Reconcile.as_str()),
            "nothing should have queued a sweep before the publish ran"
        );

        let _ = crate::jobs::publish::run(
            &h.context,
            &job(
                JobKind::Publish,
                Some(team()),
                serde_json::json!({ "postId": post }),
            ),
        )
        .await;

        assert!(
            h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Reconcile.as_str()),
            "a publish ran and this team still has no reconciliation scheduled, so a post whose \
             publish job is buried is never looked at again"
        );
    }

    #[tokio::test]
    async fn a_second_publish_in_the_same_slot_does_not_start_a_second_chain() {
        // The bootstrap runs on every publish; the dedupe key keeps that to one chain per team.
        let h = Harness::new();
        h.store.seed_account(team(), account_id(1), "vicevox-key");
        for number in 21..24_u128 {
            let post = post_id(number);
            seed_due(
                &h,
                PostSeed {
                    scheduled_time: Some(overdue(&h)),
                    ..PostSeed::ready(post, workspace())
                },
            );
            let _ = crate::jobs::publish::run(
                &h.context,
                &job(
                    JobKind::Publish,
                    Some(team()),
                    serde_json::json!({ "postId": post }),
                ),
            )
            .await;
        }

        // Asserted as "no two sweeps under one key", not "exactly one sweep": publishing advances
        // the harness clock, so publishes can straddle a slot boundary and queue a correct
        // successor.
        let sweeps = h.store.enqueued_of(JobKind::Reconcile.as_str());
        assert!(!sweeps.is_empty(), "no sweep was started at all");
        let mut keys: Vec<_> = sweeps.iter().map(|job| job.dedupe_key.clone()).collect();
        let before = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(
            keys.len(),
            before,
            "two sweeps were queued under one key, which is two chains for one team: {sweeps:?}"
        );
    }

    // ─────────────────────────── the render half ───────────────────────────

    /// The sweep only checks whether the deck column is null, so the smallest valid deck is enough.
    fn a_deck() -> looptake_core::Deck {
        looptake_core::Deck::new(looptake_core::Ratio::R9x16, 6_000, 30)
    }

    fn seed_deck_render(h: &Harness, id: ContentId, status: RenderStatus) {
        seed_deck_render_at(h, id, status, DateTime::UNIX_EPOCH);
    }

    fn seed_deck_render_at(
        h: &Harness,
        id: ContentId,
        status: RenderStatus,
        created_at: DateTime<Utc>,
    ) {
        let mut row = crate::memory::content_row(
            id,
            workspace(),
            looptake_core::Format::Slideshow,
            Some(a_deck()),
            0,
        );
        row.render_status = status;
        row.created_at = created_at;
        h.store.seed_content(team(), row);
    }

    fn seed_studio_render(h: &Harness, id: ContentId, studio: Uuid, micros: i64) {
        let mut row = crate::memory::content_row(
            id,
            workspace(),
            looptake_core::Format::TalkingHead,
            // No deck: Studio rows never have one. See `db::content::set_deck`.
            None,
            micros,
        );
        row.render_status = RenderStatus::Rendering;
        h.store.seed_content(team(), row);
        h.store.seed_studio(
            team(),
            crate::ports::StudioJob {
                id: studio,
                content_id: id,
                workspace_id: workspace(),
                kind: "talking-head".to_owned(),
                request: serde_json::json!({ "script": "hello" }),
                status: RenderStatus::Rendering,
                provider_job_id: Some("vj_1".to_owned()),
                usage_micros: micros,
            },
        );
    }

    #[tokio::test]
    async fn a_deck_render_whose_job_was_lost_is_put_back_on_the_queue() {
        // A reclaimer-buried render leaves the row `rendering` with nothing to read it again.
        let h = Harness::new();
        let content = content_id(1);
        seed_deck_render(&h, content, RenderStatus::Rendering);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["renders"]["considered"], serde_json::json!(1));
        assert_eq!(result["renders"]["requeued"], serde_json::json!(1));

        let renders = h.store.enqueued_of(JobKind::Render.as_str());
        assert_eq!(renders.len(), 1, "{renders:?}");
        assert_eq!(
            renders[0].payload["contentId"],
            serde_json::json!(content.to_string())
        );
        assert_eq!(
            renders[0].dedupe_key.as_deref(),
            Some(format!("content.render:{content}").as_str()),
            "without this key the sweep races the render it is repairing rather than collapsing \
             into it"
        );
        assert_eq!(
            renders[0].workspace_id,
            Some(workspace()),
            "a recovered render was filed under the sweep's workspace instead of the row's"
        );
    }

    #[tokio::test]
    async fn a_recovered_deck_render_carries_the_release_block_that_unsticks_its_row() {
        // Nothing held is not the same as no block: without it, a re-queued render buried again
        // would leave the row stuck at `rendering` again.
        let h = Harness::new();
        let content = content_id(2);
        seed_deck_render(&h, content, RenderStatus::Pending);

        run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");

        let renders = h.store.enqueued_of(JobKind::Render.as_str());
        assert_eq!(
            renders[0].payload["release"],
            serde_json::json!({
                "kind": "content",
                "refId": content.as_uuid(),
            }),
            "the shape `apps/api::jobs::content_render` builds"
        );
    }

    #[tokio::test]
    async fn a_studio_render_is_re_queued_as_a_studio_job_carrying_what_it_actually_took() {
        // Studio rows are already charged. It must go back as `studio.render` (the deck renderer
        // cannot render it), with the reservation read off the row: 45 is a per-second price, not
        // the per-render 10.
        let h = Harness::new();
        let content = content_id(3);
        let studio = Uuid::from_u128(9_001);
        seed_studio_render(&h, content, studio, 45);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["renders"]["requeued"], serde_json::json!(1));
        assert!(
            h.store.enqueued_of(JobKind::Render.as_str()).is_empty(),
            "a studio row was handed to the deck renderer, which cannot render it"
        );

        let studios = h.store.enqueued_of(JobKind::Studio.as_str());
        assert_eq!(studios.len(), 1, "{studios:?}");
        assert_eq!(
            studios[0].payload["studioRenderId"],
            serde_json::json!(studio.to_string()),
            "the consumer refuses a job whose studio id does not match the row"
        );
        assert_eq!(
            studios[0].payload["release"],
            serde_json::json!({
                "kind": "content",
                "refId": content.as_uuid(),
            }),
            "a recovered studio render that fails again would hold the month forever"
        );
        assert_eq!(
            studios[0].dedupe_key.as_deref(),
            Some(format!("studio.render:{content}").as_str()),
            "two live studio jobs for one row are two submissions at the provider against one \
             debit in our ledger"
        );
    }

    #[tokio::test]
    async fn a_fetched_piece_is_counted_rather_than_re_queued() {
        // A `media.ingest` row: its source URLs were only on the lost job, so it is counted, not
        // rebuilt and not silently skipped.
        let h = Harness::new();
        let content = content_id(4);
        let mut row = crate::memory::content_row(
            content,
            workspace(),
            looptake_core::Format::Slideshow,
            None,
            0,
        );
        row.render_status = RenderStatus::Pending;
        h.store.seed_content(team(), row);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["renders"]["considered"], serde_json::json!(1));
        assert_eq!(result["renders"]["requeued"], serde_json::json!(0));
        assert_eq!(result["renders"]["nothingToRequeue"], serde_json::json!(1));
        assert!(
            h.store.enqueued_of(JobKind::Render.as_str()).is_empty()
                && h.store.enqueued_of(JobKind::Studio.as_str()).is_empty(),
            "a fetch was invented for a row that records no URLs"
        );
    }

    #[tokio::test]
    async fn a_finished_piece_is_not_swept() {
        // Only `pending` or `rendering`. A `ready` row would render twice; a `failed` one would
        // race its refund.
        let h = Harness::new();
        seed_deck_render(&h, content_id(5), RenderStatus::Ready);
        seed_deck_render(&h, content_id(6), RenderStatus::Failed);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["renders"]["considered"], serde_json::json!(0));
        assert!(h.store.enqueued_of(JobKind::Render.as_str()).is_empty());
    }

    #[tokio::test]
    async fn a_full_batch_takes_the_rows_that_have_been_waiting_longest() {
        // The oldest stuck rows must be taken first, or new rows starve them. Ids run opposite to
        // ages on purpose: the double stores rows in id order, so equal ages would pass with any
        // ordering. The `id` tiebreak is checked in `crates/db`, not here.
        let h = Harness::new();
        for (offset, number) in [(0_i64, 30_u128), (60, 20), (120, 10)] {
            seed_deck_render_at(
                &h,
                content_id(number),
                RenderStatus::Rendering,
                DateTime::UNIX_EPOCH + chrono::TimeDelta::seconds(offset),
            );
        }

        let result = run(
            &h.context,
            &reconcile_job(serde_json::json!({ "limit": 2 })),
        )
        .await
        .expect("the sweep");
        assert_eq!(result["renders"]["considered"], serde_json::json!(2));

        let mut taken: Vec<String> = h
            .store
            .enqueued_of(JobKind::Render.as_str())
            .iter()
            .filter_map(|queued| queued.payload["contentId"].as_str().map(ToOwned::to_owned))
            .collect();
        taken.sort();
        let mut expected = vec![content_id(30).to_string(), content_id(20).to_string()];
        expected.sort();
        assert_eq!(
            taken, expected,
            "the batch took the newest rows and left the oldest, which is the one row a repair \
             sweep exists to reach"
        );
    }

    #[tokio::test]
    async fn one_team_never_sees_another_team_s_unfinished_render() {
        // `content` has forced RLS; the double must filter foreign rows the same way, not error on
        // them.
        let h = Harness::new();
        let mine = content_id(20);
        seed_deck_render(&h, mine, RenderStatus::Rendering);
        let mut theirs = crate::memory::content_row(
            content_id(21),
            workspace(),
            looptake_core::Format::Slideshow,
            Some(a_deck()),
            0,
        );
        theirs.render_status = RenderStatus::Rendering;
        h.store
            .seed_content(TeamId::from_uuid(Uuid::from_u128(4_242)), theirs);

        let result = run(&h.context, &reconcile_job(serde_json::json!({})))
            .await
            .expect("the sweep");
        assert_eq!(result["renders"]["considered"], serde_json::json!(1));
        let renders = h.store.enqueued_of(JobKind::Render.as_str());
        assert_eq!(renders.len(), 1);
        assert_eq!(
            renders[0].payload["contentId"],
            serde_json::json!(mine.to_string())
        );
    }

    #[tokio::test]
    async fn a_hand_queued_sweep_can_ask_for_no_successor() {
        let h = Harness::new();
        let result = run(
            &h.context,
            &reconcile_job(serde_json::json!({ "reschedule": false })),
        )
        .await
        .expect("the sweep");
        assert_eq!(result["queuedNext"], serde_json::json!(false));
        assert!(
            !h.store
                .enqueued()
                .iter()
                .any(|queued| queued.kind == JobKind::Reconcile.as_str())
        );
    }
}
