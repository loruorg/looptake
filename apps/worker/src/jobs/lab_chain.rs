//! Move a Lab plan on (`lab.chain`): start each step whose inputs are ready, stop the plan at the
//! first failed step, and make its post step's post. See [`crate::chain`].
//!
//! The API queues the first job when the customer presses Run. While a step is still running, each
//! job queues one more look at the same plan, a little later each time, so the plan runs on with
//! no tab open and ends when it succeeds or fails.

use looptake_core::chain::ChainStatus;
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{payload, team};

/// What a `lab.chain` job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabChainPayload {
    pub lab_chain_id: Uuid,
    /// How many looks this plan has had. Zero on the job the API queued.
    #[serde(default)]
    pub ticks: u32,
}

/// The first wait before the next look, in seconds. Each further look adds a second, up to
/// [`MAX_TICK_SECS`]: a video takes minutes, a clip tool seconds.
pub const TICK_SECS: u64 = 5;

/// The longest wait between two looks, in seconds.
pub const MAX_TICK_SECS: u64 = 30;

/// How long the wait after the `ticks`-th look lasts.
#[must_use]
pub fn tick_wait(ticks: u32) -> chrono::TimeDelta {
    let seconds = (TICK_SECS + u64::from(ticks)).min(MAX_TICK_SECS);
    chrono::TimeDelta::seconds(i64::try_from(seconds).unwrap_or(30))
}

/// Look at one plan and move it on.
///
/// # Errors
///
/// [`crate::error::WorkerError`]: a plan this team does not have is missing, and a store failure
/// is retried by the runtime.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<Value> {
    let team = team(job)?;
    let input: LabChainPayload = payload(job)?;
    let mint = || context.uuid();
    let chain = context
        .chains
        .advance_lab_chain(team, input.lab_chain_id, context.now(), &mint)
        .await?;
    let mut result = json!({
        "labChainId": chain.id,
        "status": chain.status.as_str(),
        "failedStep": chain.failed_step,
    });
    if chain.status != ChainStatus::Running {
        tracing::info!(chain = %chain.id, status = chain.status.as_str(), "lab plan settled");
        return Ok(result);
    }
    // A new job rather than a retry, so waiting spends none of the job's attempts. Its dedupe key
    // counts the looks: the running job holds its own key.
    let ticks = input.ticks.saturating_add(1);
    let at = context.now() + tick_wait(input.ticks);
    let next = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: crate::jobs::JobKind::LabChain.as_str().to_owned(),
        payload: json!({ "labChainId": input.lab_chain_id, "ticks": ticks }),
        run_at: Some(at),
        priority: None,
        max_attempts: None,
        dedupe_key: Some(format!("lab.chain:{}:{ticks}", input.lab_chain_id)),
    };
    context.queue.enqueue(Some(team), &next).await?;
    result["nextLookAt"] = json!(at.to_rfc3339());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use looptake_core::chain::{
        Output, PostTarget, PostTemplate, RunTemplate, Slot, Step, StepState, Work,
    };
    use looptake_core::{AccountId, LabKind, Platform};
    use looptake_db::lab::ItemStatus;
    use looptake_db::lab_chains::{LabChain, NewLabChain};

    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::{JobKind, dispatch};

    const CHAIN: Uuid = Uuid::from_u128(0x700);

    fn step(kind: LabKind, from: &[usize], slots: &[Slot], params: Value) -> Step {
        Step {
            title: kind.as_str().to_owned(),
            from: from.to_vec(),
            slots: slots.to_vec(),
            output: Output::Video,
            seconds: Some(5),
            estimate_usd: 0.1,
            work: Work::Run(RunTemplate {
                kind,
                prompt: "An orange bottle on a hot bench.".to_owned(),
                draft: true,
                params,
                model: "bytedance/seedance-2.5".to_owned(),
                tier: "480p".to_owned(),
                seed: Some(7),
                item_params: json!({}),
                quote_micros: 100,
                reserved_micros: 150,
            }),
            state: StepState::Waiting,
            run_id: None,
            item_id: None,
            post_id: None,
            result: None,
            error: None,
        }
    }

    fn post_step(h: &Harness, from: usize, approval: bool) -> Step {
        Step {
            title: "Post to @bottles on TikTok".to_owned(),
            output: Output::Post,
            seconds: None,
            estimate_usd: 0.0,
            work: Work::Post(PostTemplate {
                targets: vec![PostTarget {
                    account_id: AccountId::from_uuid(Uuid::from_u128(0x20)),
                    platform: Platform::ViceVox,
                    handle: "@bottles".to_owned(),
                    vicevox_platform: Some("tiktok".to_owned()),
                }],
                at: h.now() + TimeDelta::hours(6),
                timezone: "Europe/Lisbon".to_owned(),
                caption: "Cold water, hot bench.".to_owned(),
                hashtags: vec!["#water".to_owned()],
                declarations: looptake_core::Declarations::default(),
                approval,
                sandbox: false,
            }),
            ..step(LabKind::Video, &[from], &[Slot::Post], json!({}))
        }
    }

    /// Video, then captions on it, then a post of the captioned clip.
    fn seed(h: &Harness, approval: bool) {
        let steps = vec![
            step(LabKind::Video, &[], &[], json!({ "seconds": 5 })),
            step(
                LabKind::Caption,
                &[1],
                &[Slot::SourceVideo],
                json!({ "seconds": 5, "sourceVideoUrl": "https://plan.looptake.invalid/step-1" }),
            ),
            post_step(h, 2, approval),
        ];
        h.store.seed_lab_chain(
            team(),
            LabChain::from_new(
                &NewLabChain {
                    id: CHAIN,
                    workspace_id: workspace(),
                    title: "Bottle ad".to_owned(),
                    sources: json!([]),
                    steps,
                },
                h.now(),
            ),
        );
    }

    fn look(ticks: u32) -> Job {
        job(
            JobKind::LabChain,
            Some(team()),
            json!({ "labChainId": CHAIN, "ticks": ticks }),
        )
    }

    fn chain(h: &Harness) -> LabChain {
        h.store.lab_chain_row(CHAIN).expect("the plan")
    }

    fn settle(h: &Harness, step: usize, status: ItemStatus, outputs: Value, error: Option<&str>) {
        let item = chain(h).steps[step].item_id.expect("started");
        h.store.with_lab_item_mut(item, |row| {
            row.status = status;
            row.outputs = outputs;
            row.error = error.map(str::to_owned);
        });
    }

    #[tokio::test]
    async fn run_starts_each_step_with_the_last_ones_output_and_posts_at_the_end() {
        let h = Harness::new();
        seed(&h, false);

        let first = dispatch(&h.context, &look(0)).await.expect("a look");
        assert_eq!(first["status"], "running");
        let plan = chain(&h);
        assert_eq!(plan.steps[0].state, StepState::Running);
        assert_eq!(plan.steps[1].state, StepState::Waiting);
        let item = plan.steps[0].item_id.expect("an item");
        let started = h.store.enqueued_of("lab.item");
        assert_eq!(started.len(), 1);
        assert_eq!(
            started[0].payload,
            json!({ "labItemId": item, "release": { "kind": "lab_item", "refId": item } })
        );
        // The next look is its own job, a little later, its key counting the looks.
        let next = h.store.enqueued_of("lab.chain");
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].payload["ticks"], 1);
        assert_eq!(
            next[0].dedupe_key.as_deref(),
            Some(format!("lab.chain:{CHAIN}:1").as_str())
        );
        assert_eq!(next[0].run_at, h.now() + tick_wait(0));

        // Nothing moves while the video runs.
        dispatch(&h.context, &look(1)).await.expect("a look");
        assert_eq!(h.store.enqueued_of("lab.item").len(), 1);

        settle(
            &h,
            0,
            ItemStatus::Succeeded,
            json!([{ "url": "https://cdn.looptake.com/a.mp4", "kind": "video", "seconds": 5.2 }]),
            None,
        );
        dispatch(&h.context, &look(2)).await.expect("a look");
        let plan = chain(&h);
        assert_eq!(plan.steps[0].state, StepState::Succeeded);
        assert_eq!(plan.steps[1].state, StepState::Running);
        let captioned = plan.steps[1].item_id.expect("the caption item");
        let queued = h.store.enqueued_of("lab.item");
        assert_eq!(queued.len(), 2);
        assert_eq!(queued[1].payload["labItemId"], json!(captioned));
        let params = &h
            .store
            .lab_job_row(captioned)
            .expect("the caption run")
            .run
            .params;
        assert_eq!(params["sourceVideoUrl"], "https://cdn.looptake.com/a.mp4");
        assert_eq!(params["seconds"], 6, "the measured length, rounded up");

        settle(
            &h,
            1,
            ItemStatus::Succeeded,
            json!([{ "url": "https://cdn.looptake.com/b.mp4", "kind": "video", "seconds": 5.2 }]),
            None,
        );
        let last = dispatch(&h.context, &look(3)).await.expect("a look");
        assert_eq!(last["status"], "succeeded");
        let plan = chain(&h);
        assert!(
            plan.steps
                .iter()
                .all(|step| step.state == StepState::Succeeded)
        );
        let posts = h.store.chain_posts();
        assert_eq!(posts.len(), 1);
        let made = &posts[0];
        assert_eq!(plan.post_id, Some(made.post.id.as_uuid()));
        assert_eq!(made.post.caption, "Cold water, hot bench.");
        assert_eq!(made.post.hashtags, vec!["#water".to_owned()]);
        assert_eq!(
            made.post.scheduled_time,
            Some(h.now() + TimeDelta::hours(6))
        );
        assert_eq!(made.post.approval_status, None);
        assert_eq!(made.post.targets.len(), 1);
        let ingest = h.store.enqueued_of("media.ingest");
        assert_eq!(ingest.len(), 1);
        assert_eq!(
            ingest[0].payload["videoUrl"],
            "https://cdn.looptake.com/b.mp4"
        );
        assert_eq!(ingest[0].payload["postId"], json!(made.post.id));
        // A settled plan queues no further look.
        assert_eq!(h.store.enqueued_of("lab.chain").len(), 3);
    }

    #[tokio::test]
    async fn a_failed_step_stops_the_plan_and_the_steps_after_it_never_start() {
        let h = Harness::new();
        seed(&h, false);
        dispatch(&h.context, &look(0)).await.expect("a look");
        settle(
            &h,
            0,
            ItemStatus::Failed,
            json!([]),
            Some("the provider refused the prompt."),
        );
        let result = dispatch(&h.context, &look(1)).await.expect("a look");
        assert_eq!(result["status"], "failed");
        assert_eq!(result["failedStep"], 1);
        let plan = chain(&h);
        assert_eq!(
            plan.error.as_deref(),
            Some("Step 1 failed: the provider refused the prompt.")
        );
        assert_eq!(plan.steps[1].state, StepState::Skipped);
        assert_eq!(plan.steps[2].state, StepState::Skipped);
        assert!(plan.finished_at.is_some());
        // Only the failed step ever held; its own job refunds it. Nothing posts.
        assert_eq!(h.store.enqueued_of("lab.item").len(), 1);
        assert!(h.store.chain_posts().is_empty());
        assert_eq!(h.store.enqueued_of("lab.chain").len(), 1);
    }

    #[tokio::test]
    async fn a_post_in_a_workspace_that_asks_for_approval_waits_for_a_reviewer() {
        let h = Harness::new();
        seed(&h, true);
        dispatch(&h.context, &look(0)).await.expect("a look");
        for index in 0..2 {
            settle(
                &h,
                index,
                ItemStatus::Succeeded,
                json!([{ "url": "https://cdn.looptake.com/a.mp4", "kind": "video", "seconds": 5.0 }]),
                None,
            );
            dispatch(&h.context, &look(1)).await.expect("a look");
        }
        let posts = h.store.chain_posts();
        assert_eq!(posts.len(), 1);
        assert_eq!(
            posts[0].post.approval_status,
            Some(looptake_core::ApprovalStatus::Pending)
        );
    }

    #[tokio::test]
    async fn a_step_the_month_cannot_hold_fails_the_plan_with_nothing_written() {
        let h = Harness::new();
        // A team on Free whose month is used up.
        h.store.seed_team(team(), h.now());
        h.store.set_used(team(), 750_000, h.now());
        seed(&h, false);
        let result = dispatch(&h.context, &look(0)).await.expect("a look");
        assert_eq!(result["status"], "failed");
        let plan = chain(&h);
        assert_eq!(
            plan.error.as_deref(),
            Some(
                "Step 1 failed: This month's usage could not hold this step. Upgrade, use your \
                 own keys or wait for the reset."
            )
        );
        assert!(h.store.enqueued_of("lab.item").is_empty());
    }

    #[tokio::test]
    async fn a_plan_still_running_after_a_day_stops() {
        let h = Harness::new();
        seed(&h, false);
        dispatch(&h.context, &look(0)).await.expect("a look");
        h.advance(TimeDelta::hours(25));
        let result = dispatch(&h.context, &look(1)).await.expect("a look");
        assert_eq!(result["status"], "failed");
        assert_eq!(
            chain(&h).error.as_deref(),
            Some("Step 1 failed: It did not finish within a day, so the plan stopped.")
        );
    }

    #[tokio::test]
    async fn another_teams_plan_is_missing() {
        let h = Harness::new();
        seed(&h, false);
        let other = job(
            JobKind::LabChain,
            Some(crate::harness::other_team()),
            json!({ "labChainId": CHAIN }),
        );
        assert!(dispatch(&h.context, &other).await.is_err());
        assert_eq!(chain(&h).steps[0].state, StepState::Waiting);
    }
}
