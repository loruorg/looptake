//! Expand an automation's cadence and write a suggestion for every slot.
//!
//! A job, not the `POST /automations/{id}/generate` handler: several rate-limited model calls are
//! too slow for a request. Nothing is written until the whole batch is in hand, so a reclaimed job
//! starts over (suggestions use little of the plan). `draft → generating` is a compare-and-set interlock.
//! Recent angle history is read first so the batch does not repeat itself.

use looptake_agent::{ANGLE_REUSE_WINDOW_DAYS, AutomationPlan, TrendLibrary, refresh_angles};
use looptake_core::{AutomationId, AutomationStatus, GenerationId, TeamId};
use looptake_db::jobs::Job;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{AutomationSubject, PlannedGeneration};

/// How many angles to have in the rotation before planning.
///
/// Twelve: enough that a three-posts-a-day cadence does not reuse one inside a day (the planner
/// refuses to), and few enough that the mining call stays one request.
pub const ANGLES_WANTED: usize = 12;

/// How many trends are offered to the planner.
///
/// The planner remixes one slot in every few, so a longer list only adds tokens to a prompt.
pub const TRENDS_OFFERED: usize = 8;

/// How much history is read when looking for repeats.
///
/// A daily cadence writes thirty suggestions inside the reuse window and a three-a-day one writes
/// ninety, so anything under that reads a partial history and lets the planner repeat itself while
/// believing it has not.
pub const HISTORY_LIMIT: i64 = 200;

/// What a generation job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPayload {
    /// The automation to generate for.
    pub automation_id: AutomationId,
    /// Plan fewer posts than the automation's own setting, for `extend`.
    #[serde(default)]
    pub max_posts: Option<usize>,
}

/// Generate one automation's batch.
///
/// # Errors
///
/// [`WorkerError`]. A model that rate limited us is retriable and the automation stays
/// `generating` so the retry resumes; a cadence that cannot be expanded is terminal and the
/// automation goes back to `draft` for the customer to fix.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: AutomationPayload = payload(job)?;

    let subject = context.automations.load(team, input.automation_id).await?;
    claim(context, team, &subject).await?;

    match generate(context, team, &subject, input.max_posts).await {
        Ok(result) => Ok(result),
        Err(error) if error.is_retriable() => {
            // Left `generating` on purpose: the retry resumes, and moving it back to `draft` would
            // let the customer press the button again while a worker is still holding the job.
            Err(error)
        }
        Err(error) => {
            // Terminal. Back to `draft` so the customer can fix the cadence or brand context and
            // retry; `generating` forever cannot be rescued from the dashboard.
            context
                .automations
                .set_status(
                    team,
                    subject.id,
                    AutomationStatus::Generating,
                    AutomationStatus::Draft,
                )
                .await?;
            Err(error)
        }
    }
}

/// Become the one worker generating for this automation.
async fn claim(
    context: &WorkerContext,
    team: TeamId,
    subject: &AutomationSubject,
) -> WorkerResult<()> {
    match subject.status {
        // A reclaimed job finds its own previous attempt. Nothing was written, so it starts over.
        AutomationStatus::Generating => Ok(()),
        AutomationStatus::Draft | AutomationStatus::Review => {
            context
                .automations
                .set_status(
                    team,
                    subject.id,
                    subject.status,
                    AutomationStatus::Generating,
                )
                .await
        }
        status => Err(WorkerError::skipped(format!(
            "an automation that is `{}` does not generate",
            status.as_str()
        ))),
    }
}

/// A planned batch, with how many angles and trends it was planned from.
struct Planned {
    batch: looptake_agent::automation::AutomationBatch,
    angles: usize,
    trends: usize,
}

/// Mine fresh angles and plan the batch, every model call through `chat`.
async fn plan_batch(
    context: &WorkerContext,
    subject: &AutomationSubject,
    brand: &looptake_core::BrandContext,
    history: &[looptake_agent::UsedAngle],
    chat: &looptake_providers::Metered<'_>,
    max_posts: Option<usize>,
) -> WorkerResult<Planned> {
    let now = context.now();
    let angles = refresh_angles(chat, brand, history, now, ANGLES_WANTED).await?;

    // Ranked here, not in SQL, because ranking depends on *now* and the library's own scoring.
    let library = TrendLibrary::new(context.trends.recent(None, 200).await?);
    let trends = library.top(now, None, None, TRENDS_OFFERED);

    let mut plan = AutomationPlan::new(&subject.cadence, brand, &angles)
        .trends(&trends)
        .platforms(&subject.networks)
        .max_posts(max_posts.unwrap_or(subject.max_posts));
    if let Some(format) = subject.format {
        plan = plan.format(format);
    }
    if let Some(prompt) = subject.prompt.as_deref() {
        plan = plan.prompt(prompt);
    }

    let batch = looptake_agent::automation::plan(chat, &plan, context.clock.as_ref()).await?;
    Ok(Planned {
        batch,
        angles: angles.len(),
        trends: trends.len(),
    })
}

/// Read everything the planner needs, plan, and store the result.
async fn generate(
    context: &WorkerContext,
    team: TeamId,
    subject: &AutomationSubject,
    max_posts: Option<usize>,
) -> WorkerResult<serde_json::Value> {
    let now = context.now();
    crate::jobs::require_usage(context, team, "plan this automation").await?;
    let brand = context
        .automations
        .brand_context(team, subject.workspace_id)
        .await?;

    let history = context
        .automations
        .recent_angles(
            team,
            subject.workspace_id,
            now - chrono::TimeDelta::days(ANGLE_REUSE_WINDOW_DAYS),
            HISTORY_LIMIT,
        )
        .await?;

    // Angles and the plan are one feature, billed once below, whatever fails.
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let planned = plan_batch(context, subject, &brand, &history, &meter, max_posts).await;
    crate::jobs::record_language_model(
        context,
        team,
        subject.workspace_id,
        "automation.plan",
        &meter,
    )
    .await;
    let Planned {
        batch,
        angles,
        trends,
    } = planned?;

    let planned: Vec<PlannedGeneration> = batch
        .posts
        .iter()
        .map(|post| PlannedGeneration {
            // Minted from the injected entropy, so a batch generated under a seeded source is
            // reproducible down to which row is the automation's first post.
            id: GenerationId::from_uuid(context.uuid()),
            scheduled_for: post.scheduled_for,
            suggestion: post.suggestion.clone(),
        })
        .collect();

    let stored = context
        .automations
        .store_batch(team, subject.workspace_id, subject.id, &planned)
        .await?;

    if let Some(last) = batch.posts.last() {
        // How far the cadence has been expanded, so `extend` resumes after what is scheduled.
        context
            .automations
            .set_scheduled_through(team, subject.id, last.local_date)
            .await?;
    }

    context
        .automations
        .set_status(
            team,
            subject.id,
            AutomationStatus::Generating,
            AutomationStatus::Review,
        )
        .await?;

    Ok(serde_json::json!({
        "automationId": subject.id,
        "planned": stored,
        // Reported, not swallowed: a short batch would hide behind a full-looking calendar.
        "unplannedSlots": batch.unplanned_slots,
        "anglesUsed": angles,
        "trendsOffered": trends,
    }))
}

#[cfg(test)]
mod tests {
    use looptake_core::ChatTask;
    use looptake_providers::ProviderError;

    use super::*;
    use crate::harness::{Harness, automation, automation_id, brand, job, team, workspace};
    use crate::jobs::JobKind;

    /// A batch the assembler accepts: distinct hooks that clear the published hook floor, three
    /// beats for a slideshow's cards, and no figure the brand cannot support.
    ///
    /// Raw JSON, the wire shape a model returns, so drift from the Rust type is caught.
    fn batch(count: usize) -> serde_json::Value {
        const HOOKS: [&str; 3] = [
            "Your website already wrote tomorrow's video",
            "Nobody tells you why your first posts flop",
            "Stop rewriting your homepage into captions",
        ];
        let items: Vec<serde_json::Value> = (0..count)
            .map(|slot| {
                serde_json::json!({
                    "slot": slot,
                    "hook": HOOKS[slot % HOOKS.len()],
                    "lines": [
                        { "label": "The script exists", "text": "Your site already holds the script." },
                        { "label": "Read daily", "text": "Looptake reads it once a day." },
                        { "label": "Three platforms", "text": "Three platforms, no editor to open." }
                    ],
                    "postCaption": "Your website is already the script for tomorrow's video. \
                                    Looptake reads it once a day and posts.",
                    "hashtags": ["shortform", "#founders"],
                    "why": "It names a thing the viewer already owns and withholds what happens next."
                })
            })
            .collect();
        serde_json::json!({ "items": items })
    }

    fn generate_job(id: AutomationId) -> Job {
        job(
            JobKind::Automation,
            Some(team()),
            serde_json::json!({ "automationId": id }),
        )
    }

    /// Queue a batch reply and the clean brand-safety review that follows it.
    ///
    /// The gate calls `ChatTask::SafetyReview` once per batch; without a queued reply the
    /// generation fails, which is not what these tests are about.
    fn reviewed_batch(h: &Harness, count: usize) {
        h.chat.push_json(ChatTask::CaptionBatch, batch(count));
        h.chat.push_json_from(
            ChatTask::SafetyReview,
            &looptake_agent::ModelFindings::none(),
        );
    }

    fn seeded() -> (Harness, AutomationId) {
        let h = Harness::new();
        let id = automation_id(1);
        h.store
            .seed_automation(team(), automation(id, h.now().date_naive()));
        h.store.seed_brand(team(), workspace(), brand(h.now()));
        (h, id)
    }

    #[tokio::test]
    async fn a_generation_writes_one_suggestion_per_slot_and_moves_to_review() {
        let (h, id) = seeded();
        reviewed_batch(&h, 3);

        let result = run(&h.context, &generate_job(id))
            .await
            .expect("the batch generates");

        assert_eq!(result["planned"], serde_json::json!(3));
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Review),
            "the customer reviews before anything publishes"
        );

        let stored = h.store.generations();
        assert_eq!(stored.len(), 3);
        // Every suggestion carries a deck that already passed `Deck::validate`.
        assert!(
            stored
                .iter()
                .all(|planned| planned.suggestion.deck.validate().is_ok())
        );
        // In publishing order, one per cadence slot, a day apart.
        assert!(
            stored
                .windows(2)
                .all(|pair| pair[0].scheduled_for < pair[1].scheduled_for)
        );
    }

    #[tokio::test]
    async fn an_archived_workspace_still_generates_because_refusing_would_strand_the_run() {
        // Deliberate exception: unlike the publisher and launcher, this job accepts an archived
        // workspace. A suggestion reaches no audience, generating is free, and a refusal would
        // leave the automation stuck in `generating`.
        let (h, id) = seeded();
        reviewed_batch(&h, 3);
        h.store.archive_workspace(workspace());

        let result = run(&h.context, &generate_job(id))
            .await
            .expect("generating is not gated on the workspace");
        assert_eq!(result["planned"], serde_json::json!(3));
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Review),
            "it reaches a status the customer can act on rather than sticking in `generating`"
        );
    }

    #[tokio::test]
    async fn a_reclaimed_generation_starts_over_rather_than_leaving_holes() {
        // Nothing is written until the whole batch is in hand, so a job that finds its own
        // previous attempt in `generating` simply runs again.
        let (h, id) = seeded();
        crate::ports::AutomationStore::set_status(
            h.store.as_ref(),
            team(),
            id,
            AutomationStatus::Draft,
            AutomationStatus::Generating,
        )
        .await
        .expect("a previous attempt");
        reviewed_batch(&h, 3);

        run(&h.context, &generate_job(id))
            .await
            .expect("the reclaimed job generates");
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Review)
        );
        assert_eq!(h.store.generations().len(), 3);
    }

    #[tokio::test]
    async fn a_retriable_model_failure_leaves_the_automation_generating() {
        // Moving it back to `draft` would let the customer start a second batch on one calendar.
        let (h, id) = seeded();
        h.chat.push_json_error(
            ChatTask::CaptionBatch,
            ProviderError::RateLimited {
                provider: "anthropic",
                retry_after: None,
                message: "slow down".to_owned(),
            },
        );

        let error = run(&h.context, &generate_job(id))
            .await
            .expect_err("the model refused");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Generating)
        );
        assert!(h.store.generations().is_empty());
    }

    #[tokio::test]
    async fn a_terminal_failure_returns_the_automation_to_draft_for_the_customer_to_fix() {
        // Left `generating` forever, the automation cannot be rescued from the dashboard.
        let (h, id) = seeded();
        h.chat.push_json_error(
            ChatTask::CaptionBatch,
            ProviderError::ContentRefused {
                provider: "anthropic",
                reason: "the prompt was declined".to_owned(),
            },
        );

        let error = run(&h.context, &generate_job(id))
            .await
            .expect_err("the model declined");
        assert!(!error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Draft)
        );
    }

    #[tokio::test]
    async fn an_automation_with_no_brand_context_fails_before_a_model_is_paid_for() {
        // An empty context produces identical generic videos.
        let h = Harness::new();
        let id = automation_id(2);
        h.store
            .seed_automation(team(), automation(id, h.now().date_naive()));

        let error = run(&h.context, &generate_job(id))
            .await
            .expect_err("no brand context");
        assert!(matches!(error, WorkerError::Missing { .. }), "{error:?}");
        assert_eq!(h.chat.call_count(), 0, "a model was called for nothing");
    }

    #[test]
    fn the_history_window_matches_the_one_the_ranker_uses() {
        // A window shorter than `select_angles` penalises would call stale angles fresh.
        assert_eq!(ANGLE_REUSE_WINDOW_DAYS, 30);
        // At least a full batch, so the next run sees every angle the last one used.
        assert!(
            HISTORY_LIMIT >= i64::try_from(looptake_agent::MAX_PLANNED_POSTS).unwrap_or(i64::MAX),
            "a batch can use more angles than the history remembers"
        );
    }

    #[test]
    fn a_payload_takes_the_automations_own_size_by_default() {
        let parsed: AutomationPayload = serde_json::from_value(serde_json::json!({
            "automationId": "0192f5a7-c114-4d2e-9b3a-5f6011223344"
        }))
        .expect("a minimal payload");
        assert_eq!(parsed.max_posts, None);
    }
}
