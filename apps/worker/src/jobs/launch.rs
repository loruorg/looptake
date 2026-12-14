//! Turn a reviewed automation into a calendar: one scheduled post per cadence slot.
//!
//! Separate from `automation.generate` so a month is reviewable before launch. Instants are
//! recomputed with `upcoming_slots`, the same function the approved preview used, so no past slot
//! is scheduled. Safe to run twice: [`AutomationStore::reviewed`] returns only unscheduled
//! suggestions (filtered inside the `limit`), and `schedule_post` removes each in its own write.

use looptake_core::{AutomationId, AutomationStatus, ContentId, PostId};
use looptake_db::jobs::{Job, NewJob};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, payload, team};
use crate::ports::{AutomationSubject, PlannedPost};

/// What a launch job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPayload {
    /// The automation to schedule.
    pub automation_id: AutomationId,
    /// Whether the publishes this launch eventually produces may reach an audience. See
    /// [`crate::jobs::render::RenderPayload::sandbox`]; this is the first link in that chain.
    #[serde(default)]
    pub sandbox: bool,
    /// The run's TikTok interaction switches, carried to every publish this launch produces. Read
    /// from the automation row by `apps/api` at launch time.
    #[serde(default)]
    pub tiktok_options: Option<serde_json::Value>,
    /// Whether every post this launch schedules starts out waiting for a human.
    ///
    /// Read once by `apps/api` at launch time, so the whole month is gated the same way. Absent
    /// means `false`.
    #[serde(default)]
    pub approval_required: bool,
}

/// Schedule one automation's calendar.
///
/// # Errors
///
/// [`WorkerError`]. A cadence that cannot be expanded is terminal: only the customer can fix it.
/// A store that will not answer is retriable, and posts already written stay written.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: LaunchPayload = payload(job)?;

    let subject = context.automations.load(team, input.automation_id).await?;
    if subject.status != AutomationStatus::Launched {
        // The API moves `review → launched` before it queues this. Anything else was cancelled in
        // between, and scheduling now would publish content the customer stopped.
        return Err(WorkerError::skipped(format!(
            "an automation that is `{}` does not schedule",
            subject.status.as_str()
        )));
    }
    // Right below the `launched` check, so it runs exactly when this team has a launched automation.
    // It cannot fail the launch. Above the archive check on purpose: an archived workspace's
    // automation is still `launched` and must still reach `completed`.
    // See [`crate::jobs::automation_sweep::ensure_scheduled`].
    crate::jobs::automation_sweep::ensure_scheduled(context, job, team).await;
    if subject.workspace_archived {
        // The workspace was archived between the launch request and this job; scheduling now
        // would fill an archived brand's calendar. Nothing is cancelled: restoring the workspace
        // and launching again finds the same reviewed suggestions.
        return Err(WorkerError::skipped(
            "this automation's workspace was archived before its launch ran, so no posts were \
             scheduled. Restoring the workspace and launching again schedules them."
                .to_owned(),
        ));
    }
    if subject.accounts.is_empty() {
        // Terminal: a post with no targets would sit in the calendar looking scheduled for ever.
        return Err(WorkerError::payload(
            "this automation selected no accounts to publish to",
        ));
    }

    // A cadence that cannot be expanded is terminal; `CoreError` carries the retriable/terminal
    // split.
    let slots = subject
        .cadence
        .upcoming_slots(context.clock.as_ref())
        .map_err(|error| WorkerError::payload(looptake_core::CoreError::from(error).to_string()))?;
    let reviewed = context
        .automations
        .reviewed(team, subject.id, slots.len())
        .await?;

    let mut scheduled = 0_usize;
    let mut skipped = 0_usize;
    let mut withheld = 0_usize;
    let mut first: Option<chrono::DateTime<chrono::Utc>> = None;

    for (suggestion, slot) in reviewed.iter().zip(slots.iter().copied()) {
        if let Some(rule) = suggestion.withheld {
            // Brand-safety review. Counted apart from `skipped` (waiting for a renderer): this one
            // is refused and never launches. Left in the review queue: only the customer discards.
            tracing::info!(
                generation = %suggestion.id,
                rule = %rule,
                automation = %subject.id,
                "launch refused a suggestion the brand-safety review withheld"
            );
            withheld += 1;
            continue;
        }
        if !suggestion.has_deck {
            // A Studio piece has no deck until a provider has made its media. Counted and left in
            // the review queue, not scheduled into a post that could never publish.
            skipped += 1;
            continue;
        }

        let plan = PlannedPost {
            generation_id: suggestion.id,
            // Every slot is created, scheduled and rendered; approval gates only the publish, so a
            // reviewer can watch the video. See `jobs::publish::refuse_unapproved`.
            approval_status: input
                .approval_required
                .then_some(looptake_core::ApprovalStatus::Pending),
            content_id: ContentId::from_uuid(context.uuid()),
            post_id: PostId::from_uuid(context.uuid()),
            scheduled_time: slot,
            timezone: subject.timezone.clone(),
            caption: suggestion.post_caption.clone(),
            hashtags: suggestion.hashtags.clone(),
            targets: subject
                .accounts
                .iter()
                .map(|account| (context.uuid(), *account))
                .collect(),
        };

        context
            .automations
            .schedule_post(team, subject.id, subject.workspace_id, &plan)
            .await?;
        enqueue_render(
            context,
            job,
            &subject,
            &plan,
            input.sandbox,
            input.tiktok_options.clone(),
        )
        .await?;

        scheduled += 1;
        first = Some(first.map_or(slot, |earliest| earliest.min(slot)));
    }

    Ok(serde_json::json!({
        "automationId": subject.id,
        "scheduled": scheduled,
        // Reported, so a customer whose month came back short sees it here.
        "slots": slots.len(),
        "skipped": skipped,
        "withheld": withheld,
        "firstPostAt": first,
    }))
}

/// Queue the render that will, in turn, queue the publish.
///
/// Render → publish, not both from here: a publisher claimed before the video exists holds a lease
/// on work it cannot do.
async fn enqueue_render(
    context: &WorkerContext,
    job: &Job,
    subject: &AutomationSubject,
    plan: &PlannedPost,
    sandbox: bool,
    tiktok_options: Option<serde_json::Value>,
) -> WorkerResult<()> {
    let mut payload = serde_json::json!({
        "contentId": plan.content_id,
        "postId": plan.post_id,
        "publishAt": plan.scheduled_time,
        // A Turbo render costs nothing. The block is still written so a buried render does not
        // leave its content row `rendering` for ever.
        "release": { "kind": "content", "refId": plan.content_id.as_uuid() },
    });
    // First hand-off of three: launch → render → publish. A run launched with a test key stays in
    // the sandbox for the whole month.
    if sandbox && let Some(object) = payload.as_object_mut() {
        object.insert("sandbox".to_owned(), serde_json::json!(true));
    }
    if let Some(options) = tiktok_options {
        payload["tiktokOptions"] = options;
    }
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: Some(subject.workspace_id),
        kind: JobKind::Render.as_str().to_owned(),
        payload,
        run_at: None,
        priority: None,
        max_attempts: None,
        // One live render per piece, even when a reclaimed launch re-enqueues.
        dedupe_key: Some(format!("content.render:{}", plan.content_id)),
    };
    context.queue.enqueue(job.team_id, &new).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use looptake_core::PostStatus;

    use super::*;
    use crate::harness::{Harness, account_id, automation, automation_id, job, team};
    use crate::jobs::JobKind;
    use crate::ports::{AutomationStore as _, ReviewedSuggestion};

    fn launch_job(id: AutomationId) -> Job {
        job(
            JobKind::Launch,
            Some(team()),
            serde_json::json!({ "automationId": id }),
        )
    }

    /// A launched automation with `count` reviewed suggestions and two connected accounts.
    fn seeded(count: usize) -> (Harness, AutomationId) {
        let h = Harness::new();
        let id = automation_id(1);
        let mut subject = automation(id, h.now().date_naive() + chrono::Days::new(1));
        subject.status = AutomationStatus::Launched;
        subject.accounts = vec![account_id(1), account_id(2)];
        h.store.seed_automation(team(), subject);
        h.store.seed_reviewed(
            team(),
            id,
            (0..count)
                .map(|n| ReviewedSuggestion {
                    id: looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(
                        0x600 + n as u128,
                    )),
                    post_caption: format!("Suggestion {n}"),
                    hashtags: vec!["#retail".to_owned()],
                    has_deck: true,
                    withheld: None,
                })
                .collect(),
        );
        (h, id)
    }

    #[tokio::test]
    async fn a_launch_writes_one_scheduled_post_per_cadence_slot() {
        // One post a day for three days at 09:00 UTC from tomorrow: the instants the preview showed.
        let (h, id) = seeded(3);

        let result = run(&h.context, &launch_job(id))
            .await
            .expect("the launch runs");
        assert_eq!(result["scheduled"], serde_json::json!(3));
        assert_eq!(result["skipped"], serde_json::json!(0));

        let posts = h.store.automation_post_rows(id);
        assert_eq!(posts.len(), 3);
        let expected: Vec<chrono::DateTime<chrono::Utc>> = (1..=3)
            .map(|day| h.now().date_naive() + chrono::Days::new(day))
            .map(|date| date.and_hms_opt(9, 0, 0).unwrap_or_default().and_utc())
            .collect();
        let actual: Vec<_> = posts
            .iter()
            .filter_map(|post| post.scheduled_time)
            .collect();
        assert_eq!(
            actual, expected,
            "the posts must land on the cadence's own instants"
        );
        assert!(
            posts
                .iter()
                .all(|post| post.status == PostStatus::Scheduled)
        );
        // Two accounts were selected, so every post fans out to both.
        assert!(posts.iter().all(|post| post.targets.len() == 2));
    }

    #[tokio::test]
    async fn a_launch_starts_this_teams_automation_sweep() {
        // Drives the real consumer and checks the queue, so the completion sweep's first job is
        // proven to be produced.
        let (h, id) = seeded(3);

        run(&h.context, &launch_job(id)).await.expect("the launch");

        let queued = h.store.enqueued_of(JobKind::AutomationSweep.as_str());
        assert_eq!(
            queued.len(),
            1,
            "launching an automation left nothing to complete it"
        );
        assert_eq!(
            queued[0].payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
        assert!(
            queued[0]
                .dedupe_key
                .as_deref()
                .is_some_and(|key| key.starts_with(&format!("automation.sweep:{}:", team()))),
            "the sweep must be keyed in its own namespace and on its slot: {:?}",
            queued[0].dedupe_key
        );
    }

    #[tokio::test]
    async fn a_launch_that_finds_a_cancelled_automation_still_starts_the_sweep() {
        // A run cancelled between the request and the job has nothing to complete and must not
        // get a per-team queue slot.
        let h = Harness::new();
        let id = automation_id(9);
        let mut subject = automation(id, h.now().date_naive() + chrono::Days::new(1));
        subject.status = AutomationStatus::Cancelled;
        h.store.seed_automation(team(), subject);

        run(&h.context, &launch_job(id))
            .await
            .expect_err("a cancelled automation does not schedule");
        assert!(
            h.store
                .enqueued_of(JobKind::AutomationSweep.as_str())
                .is_empty(),
            "a cancelled automation started a sweep that will never find it"
        );
    }

    #[tokio::test]
    async fn every_scheduled_slot_inherits_the_runs_declarations() {
        // These posts are written weeks after anyone touched them, so the automation is the only
        // place the audience answer can come from. `true` because `false` is the default and would
        // pass even if the value were not inherited.
        let h = Harness::new();
        let id = automation_id(2);
        let mut subject = automation(id, h.now().date_naive() + chrono::Days::new(1));
        subject.status = AutomationStatus::Launched;
        subject.accounts = vec![account_id(2)];
        subject.declarations = looptake_core::Declarations {
            made_for_kids: Some(true),
            branded_content: Some(true),
            ..looptake_core::Declarations::default()
        };
        h.store.seed_automation(team(), subject);
        h.store.seed_reviewed(
            team(),
            id,
            vec![ReviewedSuggestion {
                id: looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x611)),
                post_caption: "Suggestion".to_owned(),
                hashtags: Vec::new(),
                has_deck: true,
                withheld: None,
            }],
        );

        run(&h.context, &launch_job(id)).await.expect("launch");

        let rows = h.store.automation_post_rows(id);
        assert_eq!(rows.len(), 1);
        let seed = h
            .store
            .post_seed(rows[0].id)
            .expect("the launch wrote a post row");
        assert_eq!(seed.declarations.made_for_kids, Some(true));
        assert_eq!(seed.declarations.branded_content, Some(true));
        // Silence is inherited as silence, not filled in.
        assert_eq!(seed.declarations.brand_organic, None);
    }

    #[tokio::test]
    async fn every_scheduled_post_gets_a_render_that_carries_it_and_its_time() {
        // Without the post on the render job nothing queues the publish.
        let (h, id) = seeded(2);
        run(&h.context, &launch_job(id)).await.expect("launch");

        let renders = h.store.enqueued_of(JobKind::Render.as_str());
        assert_eq!(renders.len(), 2);
        for queued in &renders {
            assert!(queued.payload["postId"].is_string(), "{:?}", queued.payload);
            assert!(
                queued.payload["publishAt"].is_string(),
                "{:?}",
                queued.payload
            );
            assert!(
                queued
                    .dedupe_key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("content.render:")),
                "one live render per piece"
            );
        }
    }

    #[tokio::test]
    async fn running_the_launch_twice_does_not_schedule_the_month_twice() {
        // A reclaimed job, a duplicated queue message or an impatient operator.
        let (h, id) = seeded(3);
        run(&h.context, &launch_job(id)).await.expect("first");
        let second = run(&h.context, &launch_job(id)).await.expect("second");

        assert_eq!(second["scheduled"], serde_json::json!(0));
        assert_eq!(
            h.store.automation_post_rows(id).len(),
            3,
            "a second launch scheduled a second month"
        );
    }

    #[tokio::test]
    async fn a_cancelled_run_is_skipped_rather_than_scheduled() {
        // The status is re-read here: scheduling a cancelled run would publish stopped content.
        let h = Harness::new();
        let id = automation_id(2);
        let mut subject = automation(id, h.now().date_naive() + chrono::Days::new(1));
        subject.status = AutomationStatus::Cancelled;
        h.store.seed_automation(team(), subject);

        let error = run(&h.context, &launch_job(id))
            .await
            .expect_err("cancelled");
        assert!(error.completes_job(), "{error:?}");
        assert!(h.store.automation_post_rows(id).is_empty());
    }

    #[tokio::test]
    async fn a_launch_into_an_archived_workspace_schedules_nothing_and_cancels_nothing() {
        // The archive lands between `POST /automations/{id}/launch` and this job, so the flag is
        // read here, not carried on the payload.
        let (h, id) = seeded(3);
        h.store.archive_workspace(crate::harness::workspace());

        let error = run(&h.context, &launch_job(id))
            .await
            .expect_err("an archived workspace does not schedule");
        assert!(
            error.completes_job(),
            "only a human restoring the workspace can move this, so retrying burns attempts: {error:?}"
        );
        assert!(
            h.store.automation_post_rows(id).is_empty(),
            "not one slot may be written"
        );
        // Nothing was cancelled: the automation keeps `launched`, so a later launch finds the same
        // reviewed suggestions.
        assert_eq!(
            h.store.automation(id).map(|row| row.status),
            Some(AutomationStatus::Launched)
        );

        // Restore it, and the same job schedules the month.
        h.store.restore_workspace(crate::harness::workspace());
        let result = run(&h.context, &launch_job(id))
            .await
            .expect("a restored workspace launches");
        assert_eq!(result["scheduled"], serde_json::json!(3));
    }

    #[tokio::test]
    async fn an_automation_with_no_accounts_fails_terminally() {
        // A post with no targets would sit in the calendar for ever looking scheduled.
        let h = Harness::new();
        let id = automation_id(3);
        let mut subject = automation(id, h.now().date_naive() + chrono::Days::new(1));
        subject.status = AutomationStatus::Launched;
        subject.accounts = Vec::new();
        h.store.seed_automation(team(), subject);

        let error = run(&h.context, &launch_job(id))
            .await
            .expect_err("nowhere to post");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_studio_suggestion_is_left_in_the_review_queue_rather_than_scheduled() {
        // It has no deck until a provider has made its media, so a post for it could never publish.
        let (h, id) = seeded(0);
        h.store.seed_reviewed(
            team(),
            id,
            vec![ReviewedSuggestion {
                id: looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x700)),
                post_caption: "A talking head".to_owned(),
                hashtags: Vec::new(),
                has_deck: false,
                withheld: None,
            }],
        );

        let result = run(&h.context, &launch_job(id)).await.expect("launch");
        assert_eq!(result["scheduled"], serde_json::json!(0));
        assert_eq!(result["skipped"], serde_json::json!(1));
        assert!(
            !h.store
                .reviewed(team(), id, 10)
                .await
                .expect("the queue")
                .is_empty(),
            "the suggestion stays reviewable rather than being lost"
        );
    }

    #[tokio::test]
    async fn a_withheld_suggestion_is_not_scheduled_by_launch() {
        // Launch reaches `generations::accept` too, so the brand-safety gate must hold here as it
        // does for `POST /generations/{id}/accept` and `POST /posts`.
        let (h, id) = seeded(0);
        h.store.seed_reviewed(
            team(),
            id,
            vec![
                ReviewedSuggestion {
                    id: looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x710)),
                    post_caption: "Dr Chen recommends this".to_owned(),
                    hashtags: Vec::new(),
                    has_deck: true,
                    withheld: Some(looptake_core::SafetyRule::Impersonation),
                },
                ReviewedSuggestion {
                    id: looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x711)),
                    post_caption: "The shelf that never empties".to_owned(),
                    hashtags: Vec::new(),
                    has_deck: true,
                    withheld: None,
                },
            ],
        );

        let result = run(&h.context, &launch_job(id)).await.expect("launch");
        // The clean one still launches: one refused suggestion does not stop the month.
        assert_eq!(result["scheduled"], serde_json::json!(1));
        assert_eq!(result["withheld"], serde_json::json!(1));
        // Apart from `skipped`, which means "waiting for a renderer". This one never launches.
        assert_eq!(result["skipped"], serde_json::json!(0));

        let rows = h.store.automation_post_rows(id);
        assert_eq!(rows.len(), 1, "only the cleared suggestion became a post");
        assert_eq!(
            rows[0].generation_id,
            looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x711)),
            "the post came from the cleared suggestion, not the withheld one"
        );

        // Left reviewable: the gate decides what may not publish, the customer what is discarded.
        let left = h.store.reviewed(team(), id, 10).await.expect("the queue");
        assert_eq!(left.len(), 1);
        assert_eq!(
            left[0].withheld,
            Some(looptake_core::SafetyRule::Impersonation)
        );
    }

    #[tokio::test]
    async fn the_store_refuses_to_schedule_a_withheld_suggestion_even_when_asked_directly() {
        // The backstop under the filter: the statement that accepts must refuse too.
        let (h, id) = seeded(0);
        let generation = looptake_core::GenerationId::from_uuid(uuid::Uuid::from_u128(0x720));
        h.store.seed_reviewed(
            team(),
            id,
            vec![ReviewedSuggestion {
                id: generation,
                post_caption: "Clinically proven".to_owned(),
                hashtags: Vec::new(),
                has_deck: true,
                withheld: Some(looptake_core::SafetyRule::RegulatedClaim),
            }],
        );

        let plan = PlannedPost {
            generation_id: generation,
            approval_status: None,
            content_id: ContentId::from_uuid(uuid::Uuid::from_u128(0x721)),
            post_id: PostId::from_uuid(uuid::Uuid::from_u128(0x722)),
            scheduled_time: h.now() + chrono::Duration::days(1),
            timezone: "UTC".to_owned(),
            caption: "Clinically proven".to_owned(),
            hashtags: Vec::new(),
            targets: vec![(uuid::Uuid::from_u128(0x723), account_id(1))],
        };
        let workspace = h
            .store
            .load(team(), id)
            .await
            .expect("the automation")
            .workspace_id;

        let error = h
            .store
            .schedule_post(team(), id, workspace, &plan)
            .await
            .expect_err("the store refuses it");
        assert!(
            error.to_string().contains("regulated_claim"),
            "the refusal names the rule that fired, got: {error}"
        );
        assert!(
            h.store.automation_post_rows(id).is_empty(),
            "nothing was written"
        );
        // And it is still reviewable: refused before the queue retain, not dropped by it.
        assert_eq!(
            h.store.reviewed(team(), id, 10).await.expect("queue").len(),
            1
        );

        // ── and the double refuses it the same *way* Postgres does ──────────────────
        //
        // `PgStore` raises `DbError::Withheld`; the memory store raises a terminal payload error.
        // They may differ only if the runtime treats them alike (terminal, not retried). The
        // Postgres error is constructed here, as there is no Postgres in this environment.
        let from_postgres = WorkerError::Database(looptake_db::DbError::Withheld {
            rule: looptake_core::SafetyRule::RegulatedClaim,
        });
        assert_eq!(
            (
                error.is_retriable(),
                error.releases_usage(),
                error.completes_job(),
                error.abandons_job()
            ),
            (
                from_postgres.is_retriable(),
                from_postgres.releases_usage(),
                from_postgres.completes_job(),
                from_postgres.abandons_job()
            ),
            "the two stores refuse a withheld suggestion differently as far as the runtime is \
             concerned: memory `{error}`, postgres `{from_postgres}`"
        );
        // Spelled out as well, so a change that makes both wrong the same way still fails.
        assert!(
            !error.is_retriable(),
            "a withholding is the same withholding on the next attempt"
        );
        assert!(
            error.releases_usage(),
            "nothing was rendered, so nothing was bought"
        );
        assert!(
            !error.completes_job(),
            "a refused slot is a failure to report, not a slot somebody else already filled"
        );
        // Both name the rule, because `last_error` is where a human finds out which one fired.
        assert!(
            from_postgres.to_string().contains("regulated_claim"),
            "{from_postgres}"
        );
    }

    #[tokio::test]
    async fn a_gated_launch_schedules_the_whole_month_and_publishes_none_of_it_yet() {
        // Launch neither blocks nor drops: every slot is created, scheduled and queued for render,
        // and each is `pending` until a human decides it.
        let (h, id) = seeded(3);
        let job = job(
            JobKind::Launch,
            Some(team()),
            serde_json::json!({ "automationId": id, "approvalRequired": true }),
        );

        let result = run(&h.context, &job).await.expect("the launch runs");
        assert_eq!(
            result["scheduled"],
            serde_json::json!(3),
            "a gated launch dropped slots"
        );

        let posts = h.store.automation_post_rows(id);
        assert_eq!(posts.len(), 3, "the month is in the calendar");
        // The renders were queued: approval gates publication, not production.
        assert_eq!(h.store.enqueued_of(JobKind::Render.as_str()).len(), 3);

        for post in &posts {
            assert_eq!(
                h.store
                    .post_approval(post.id)
                    .expect("the post row carries an approval state"),
                Some(looptake_core::ApprovalStatus::Pending),
                "a slot launched into a gated workspace was not put out for review"
            );
        }
    }

    #[tokio::test]
    async fn an_ungated_launch_is_exactly_what_it_always_was() {
        // A payload with no `approvalRequired` schedules a month that publishes on its own.
        let (h, id) = seeded(2);
        run(&h.context, &launch_job(id)).await.expect("launch");
        for post in h.store.automation_post_rows(id) {
            assert_eq!(h.store.post_approval(post.id), Some(None));
        }
    }

    #[test]
    fn a_payload_names_only_the_automation() {
        let parsed: LaunchPayload = serde_json::from_value(serde_json::json!({
            "automationId": "0192f5a7-c114-4d2e-9b3a-5f6011223344"
        }))
        .expect("a payload");
        assert_eq!(
            parsed.automation_id.to_string(),
            "0192f5a7-c114-4d2e-9b3a-5f6011223344"
        );
        // Absent means ungated.
        assert!(!parsed.approval_required);
    }
}
