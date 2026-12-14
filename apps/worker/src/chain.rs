//! Lab plans in the worker: the rows a plan's next steps write, and the walk both stores run under
//! a plan's lock. The job is [`crate::jobs::lab_chain`]; the rule that moves a plan on is
//! [`looptake_core::chain`].
//!
//! A step's run and item were worked out when the API checked the plan. Starting the step fills in
//! its inputs, reserves the item's usage and queues its `lab.item` job, as `POST /lab/runs` does;
//! the item settles at the receipt, or to zero on failure, by that job's own path. A step the period
//! cannot hold fails the plan with nothing written. A post step writes a content row for its video,
//! the post (scheduled, or waiting for approval) and the `media.ingest` job that fetches the video
//! and queues the publish, as `POST /posts` does for a `videoUrl` post.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use looptake_core::chain::{ItemState, Move, RunTemplate, StepResult, StepState, Work};
use looptake_core::{ContentId, Format, JobId, PostId, WorkspaceId};
use looptake_db::content::NewContent;
use looptake_db::jobs::NewJob;
use looptake_db::lab::{ITEM_REF_KIND, ItemStatus, LabItem, NewLabItem, NewLabRun, PURPOSE_RUN};
use looptake_db::lab_chains::LabChain;
use looptake_db::posts::{NewPost, NewPostTarget};
use serde_json::json;
use uuid::Uuid;

use crate::error::WorkerResult;

/// How long a plan may run. Past it, the step still going fails the plan, so a provider job that
/// never answers does not keep a plan open for ever.
#[must_use]
pub fn max_running() -> chrono::TimeDelta {
    chrono::TimeDelta::hours(24)
}

/// What starting one step writes: its run, its item, the item's job, and the hold.
#[derive(Debug, Clone)]
pub struct StepRun {
    pub run: NewLabRun,
    pub item: NewLabItem,
    /// The ledger row the hold writes.
    pub entry_id: Uuid,
    pub job: NewJob,
}

/// What a post step writes: the content row its video goes in, the post, and the job that fetches
/// the video and queues the publish.
#[derive(Debug, Clone)]
pub struct StepPost {
    pub content: NewContent,
    pub post: NewPost,
    /// A test key's post never reaches a platform.
    pub sandbox: bool,
    pub job: NewJob,
}

/// The writes that start one priced run, inside the transaction that holds its owner's lock: a
/// plan's or a production's. The one place a run's hold is taken.
#[async_trait]
pub trait RunWrites: Send {
    /// Reserve the item's usage and write its run, item and job. `false` when the period cannot
    /// hold it; nothing is written then.
    async fn start(&mut self, rows: &StepRun) -> WorkerResult<bool>;
}

/// The writes a store makes for each step it starts, inside the plan's transaction.
#[async_trait]
pub trait ChainWrites: RunWrites {
    /// Write the post step's content row, post and job.
    async fn post(&mut self, rows: &StepPost) -> WorkerResult<()>;
}

/// The rows the step at `index` writes, its inputs filled in. `None` for a post step.
#[must_use]
pub fn step_run(
    chain: &LabChain,
    index: usize,
    inputs: &[StepResult],
    mint: &(dyn Fn() -> Uuid + Send + Sync),
) -> Option<StepRun> {
    let step = chain.steps.get(index)?;
    let Work::Run(template) = &step.work else {
        return None;
    };
    let mut params = template.params.clone();
    looptake_core::chain::fill(&mut params, &step.slots, inputs);
    Some(run_rows(chain.workspace_id, template, params, mint))
}

/// The rows one priced run writes: its run with `params`, its item, the ledger row of its hold,
/// and its `lab.item` job. A plan step and a production take both start this way, so they bill
/// and refund as a run from `POST /lab/runs` does.
#[must_use]
pub fn run_rows(
    workspace_id: WorkspaceId,
    template: &RunTemplate,
    params: serde_json::Value,
    mint: &(dyn Fn() -> Uuid + Send + Sync),
) -> StepRun {
    let run_id = mint();
    let item_id = mint();
    let reserved = template.reserved_micros;
    StepRun {
        run: NewLabRun {
            id: run_id,
            workspace_id,
            kind: template.kind,
            prompt: template.prompt.clone(),
            draft: template.draft,
            purpose: PURPOSE_RUN,
            source_item_id: None,
            params,
        },
        item: NewLabItem {
            id: item_id,
            run_id,
            model: template.model.clone(),
            tier: template.tier.clone(),
            seed: template.seed,
            quote_micros: template.quote_micros,
            reserved_micros: reserved,
            lane: looptake_core::Lane::Metered,
            params: template.item_params.clone(),
        },
        entry_id: mint(),
        // The job `POST /lab/runs` queues: the release block gives the hold back if the job dies.
        job: NewJob {
            id: JobId::from_uuid(mint()),
            workspace_id: Some(workspace_id),
            kind: crate::jobs::JobKind::LabItem.as_str().to_owned(),
            payload: json!({
                "labItemId": item_id,
                "release": { "kind": ITEM_REF_KIND, "refId": item_id },
            }),
            run_at: None,
            priority: None,
            max_attempts: None,
            dedupe_key: Some(format!("lab.item:{item_id}")),
        },
    }
}

/// The rows the post step at `index` writes for `video`. `None` for a run step. A video ready after
/// the post's time publishes at `at`, when it is ready.
#[must_use]
pub fn step_post(
    chain: &LabChain,
    index: usize,
    video: &StepResult,
    at: DateTime<Utc>,
    mint: &(dyn Fn() -> Uuid + Send + Sync),
) -> Option<StepPost> {
    let Work::Post(template) = &chain.steps.get(index)?.work else {
        return None;
    };
    let content = ContentId::from_uuid(mint());
    let post = PostId::from_uuid(mint());
    let publish_at = template.at.max(at);
    let mut payload = json!({
        "contentId": content,
        // Nothing reserved; the block still resets the row's `pending` status on burial.
        "release": { "kind": "content", "refId": content },
        "videoUrl": video.url,
        "postId": post,
        "publishAt": publish_at,
    });
    if template.sandbox {
        payload["sandbox"] = json!(true);
    }
    Some(StepPost {
        content: NewContent {
            id: content,
            workspace_id: chain.workspace_id,
            generation_id: None,
            // The row needs a format, as a `videoUrl` post's does. Nothing renders from it.
            format: Format::WallOfText,
            deck: None,
            usage_micros: 0,
        },
        post: NewPost {
            id: post,
            workspace_id: chain.workspace_id,
            content_id: Some(content),
            schedule_kind: looptake_db::ScheduleKind::Scheduled,
            scheduled_time: Some(publish_at),
            held: false,
            timezone: template.timezone.clone(),
            caption: template.caption.clone(),
            hashtags: template.hashtags.clone(),
            owner_type: looptake_db::OwnerType::Brand,
            influencer_id: None,
            automation_id: None,
            idempotency_key: None,
            approval_status: template
                .approval
                .then_some(looptake_core::ApprovalStatus::Pending),
            declarations: template.declarations,
            targets: template
                .targets
                .iter()
                .map(|target| NewPostTarget {
                    id: mint(),
                    account_id: target.account_id,
                    copy: looptake_core::CopyOverride::default(),
                })
                .collect(),
        },
        sandbox: template.sandbox,
        job: NewJob {
            id: JobId::from_uuid(mint()),
            workspace_id: Some(chain.workspace_id),
            kind: crate::jobs::JobKind::MediaIngest.as_str().to_owned(),
            payload,
            run_at: None,
            priority: None,
            max_attempts: None,
            dedupe_key: Some(format!("media.ingest:{content}")),
        },
    })
}

/// Where a step's item is, for [`looptake_core::chain::advance`].
pub(crate) fn item_state(items: &[LabItem], id: Uuid) -> Option<ItemState> {
    let item = items.iter().find(|item| item.id == id)?;
    Some(match item.status {
        ItemStatus::Queued | ItemStatus::Running => ItemState::Active,
        ItemStatus::Succeeded => ItemState::Succeeded(item.outputs.clone()),
        ItemStatus::Failed => ItemState::Failed(item.error.clone()),
    })
}

/// The walk both stores run under a plan's lock: settle its running steps from their items, start
/// each step whose inputs are ready, make the post, and settle the plan at `at`.
///
/// # Errors
///
/// The store's, from `writes`.
pub async fn move_on(
    chain: &mut LabChain,
    items: &[LabItem],
    at: DateTime<Utc>,
    mint: &(dyn Fn() -> Uuid + Send + Sync),
    writes: &mut dyn ChainWrites,
) -> WorkerResult<()> {
    if chain.status != looptake_core::chain::ChainStatus::Running {
        return Ok(());
    }
    let moves = looptake_core::chain::advance(&mut chain.steps, |id| item_state(items, id));
    if moves.is_empty() && at > chain.created_at + max_running() {
        if let Some(index) = chain
            .steps
            .iter()
            .position(|step| matches!(step.state, StepState::Running | StepState::Waiting))
        {
            looptake_core::chain::fail(
                &mut chain.steps,
                index,
                "It did not finish within a day, so the plan stopped.",
            );
        }
        chain.settle(at);
        return Ok(());
    }
    for next in moves {
        match next {
            Move::Start { step, inputs } => {
                let Some(rows) = step_run(chain, step, &inputs, mint) else {
                    continue;
                };
                if !writes.start(&rows).await? {
                    looptake_core::chain::fail(
                        &mut chain.steps,
                        step,
                        "This month's usage could not hold this step. Upgrade, use your own keys \
                         or wait for the reset."
                            .to_owned(),
                    );
                    break;
                }
                let started = &mut chain.steps[step];
                started.state = StepState::Running;
                started.run_id = Some(rows.run.id);
                started.item_id = Some(rows.item.id);
            }
            Move::Post { step, video } => {
                let Some(rows) = step_post(chain, step, &video, at, mint) else {
                    continue;
                };
                writes.post(&rows).await?;
                let posted = &mut chain.steps[step];
                posted.state = StepState::Succeeded;
                posted.post_id = Some(rows.post.id.as_uuid());
                posted.result = Some(video);
            }
        }
    }
    chain.settle(at);
    Ok(())
}
