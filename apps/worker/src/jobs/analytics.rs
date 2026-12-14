//! Pull each published post's numbers back from `ViceVox`.
//!
//! One recurring job per team (forced row-level security means no query lists every team's posts).
//! The successor is queued first, keyed on team and slot (see [`dedupe_key`]). Snapshots are merged
//! so a metric `ViceVox` does not report stays `None`, not `0`. One target's failure does not fail
//! the job; it fails retriably only when every target failed.

use looptake_core::TeamId;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::posts::PostTarget;
use looptake_providers::ProviderError;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, payload, reconnect_if_refused, team};
use crate::ports::AnalyticsSnapshot;

/// What an analytics job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsPayload {
    /// Whether to queue the next run. `false` for a one-off refresh triggered by hand.
    #[serde(default = "yes")]
    pub reschedule: bool,
    /// How many targets to refresh, overriding the worker's own batch size.
    #[serde(default)]
    pub limit: Option<i64>,
}

const fn yes() -> bool {
    true
}

/// Refresh one team's post analytics.
///
/// # Errors
///
/// [`WorkerError`]. Retriable when every target failed, which is an outage; otherwise the job
/// succeeds with the failures counted in its result.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: AnalyticsPayload = payload(job)?;

    let now = context.now();

    // Queued before anything can fail: a store read that keeps failing is buried at
    // `max_attempts`, and only the retry dies with it, not the next scheduled run.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context, job, team).await?;
        queued_next = true;
    }

    let cutoff = now
        - chrono::TimeDelta::from_std(context.config.analytics_staleness())
            .unwrap_or_else(|_| chrono::TimeDelta::hours(6));
    let limit = input
        .limit
        .unwrap_or_else(|| context.config.analytics_batch());

    let stale = context.posts.stale_analytics(team, cutoff, limit).await?;

    let mut refreshed = 0_usize;
    let mut failed = 0_usize;
    let mut last_error: Option<WorkerError> = None;

    for target in &stale {
        match refresh_one(context, team, target).await {
            Ok(true) => refreshed += 1,
            // The row went away between read and write (post deleted mid-sweep). Not a failure.
            Ok(false) => {}
            Err(error) => {
                failed += 1;
                tracing::warn!(
                    target_id = %target.id,
                    %error,
                    "could not refresh analytics for one target"
                );
                last_error = Some(error);
            }
        }
    }

    if refreshed == 0 && failed > 0 {
        // Everything failed: an outage. Retried with backoff so the numbers arrive sooner than
        // the next scheduled run.
        return Err(last_error.unwrap_or_else(|| {
            WorkerError::Provider(ProviderError::Unavailable {
                provider: "analytics",
                status: 503,
                message: "every target failed".to_owned(),
            })
        }));
    }

    Ok(serde_json::json!({
        "teamRefreshed": refreshed,
        "failed": failed,
        "considered": stale.len(),
        "queuedNext": queued_next,
    }))
}

/// Refresh one target. `false` means the row was gone.
async fn refresh_one(
    context: &WorkerContext,
    team: TeamId,
    target: &PostTarget,
) -> WorkerResult<bool> {
    let Some(remote_id) = target.platform_post_id.as_deref() else {
        // A `posted` row with no post id cannot be queried. Log, not error: the post is live, only
        // its metrics are lost.
        tracing::warn!(target_id = %target.id, "a posted target has no post id");
        return Ok(false);
    };

    let credentials = context
        .accounts
        .credentials(team, target.account_id)
        .await?;
    // `ViceVox` reads the post from its page, so the URL first.
    let post = target.post_url.as_deref().unwrap_or(remote_id);
    let insights = match context.publisher.fetch_insights(&credentials, post).await {
        Ok(insights) => insights,
        Err(error) => {
            reconnect_if_refused(context, team, &credentials, &error).await;
            return Err(error.into());
        }
    };

    if insights.is_empty() {
        // Every metric absent: the page showed no counts. Logged; the row keeps the last observed
        // numbers.
        tracing::warn!(
            target_id = %target.id,
            "ViceVox reported no metrics at all"
        );
    }

    let snapshot = AnalyticsSnapshot::merge(target, &insights);
    context
        .posts
        .record_analytics(team, target.id, &snapshot)
        .await
}

/// What one team's poll for one slot is queued under.
///
/// The slot must be in the key: the dedupe index covers `pending` and `running` rows, so a key on
/// the team alone collides with the running job that queues its successor and the recurrence stops.
/// Two deliveries in one slot still collapse into one successor (see [`crate::jobs::next_slot`]).
fn dedupe_key(team: TeamId, slot: chrono::DateTime<chrono::Utc>) -> String {
    format!("analytics.poll:{team}:{}", slot.to_rfc3339())
}

/// Make sure this team is being polled, and never fail the caller for it.
///
/// Called from `publish::run` with the post's status after the attempt: only a live post has
/// numbers to poll. Sandbox publishes start no chain (their receipt ids are fake).
/// Queue errors are logged and swallowed. Uses [`dedupe_key`], so duplicate chains converge.
pub async fn ensure_scheduled(context: &WorkerContext, job: &Job, team: TeamId) {
    if let Err(error) = enqueue_next(context, job, team).await {
        tracing::warn!(%team, %error, "could not start this team's analytics polling");
    }
}

/// Queue this team's next refresh, for the slot its grid opens next.
async fn enqueue_next(context: &WorkerContext, job: &Job, team: TeamId) -> WorkerResult<()> {
    let interval = chrono::TimeDelta::from_std(context.config.analytics_interval())
        .unwrap_or_else(|_| chrono::TimeDelta::hours(6));
    // One binding for both the run time and the key, so the two cannot disagree (see
    // [`crate::jobs::next_slot`]).
    let at = crate::jobs::next_slot(Some(team), interval, context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::Analytics.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        // Lowest priority: renders and publishes must not wait behind a dashboard refresh.
        priority: Some(200),
        max_attempts: None,
        // One live poller per team per slot, so a manual re-queue does not double the polling
        // rate against `ViceVox`.
        dedupe_key: Some(dedupe_key(team, at)),
    };
    context.queue.enqueue(Some(team), &new).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use looptake_core::{AccountStatus, PostId, PostStatus};
    use looptake_providers::Insights;

    use super::*;
    use crate::harness::{Harness, account_id, job, post_id, target_id, team, workspace};
    use crate::jobs::JobKind;
    use crate::memory::{PostSeed, target_row};
    use crate::ports::PublishOutcome;

    fn analytics_job(payload: serde_json::Value) -> Job {
        job(JobKind::Analytics, Some(team()), payload)
    }

    /// A post with one posted target, whose page is at `post_url` when there is one.
    async fn posted_target_at(h: &Harness, post_url: Option<&str>) -> uuid::Uuid {
        let post = post_id(1);
        let target = target_id(1);
        h.store.seed_account(team(), account_id(1), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![target_row(target, post, account_id(1))],
        );
        // Settle it the way the publisher would, so the analytics sweep has something to find.
        crate::ports::PostStore::claim_target(
            h.store.as_ref(),
            team(),
            post,
            target,
            // The caption `PostSeed::ready` seeds; the claim compares it against the row.
            crate::ports::SendingText {
                caption: "A caption",
                hashtags: &[],
                over: &looptake_core::CopyOverride::default(),
            },
        )
        .await
        .expect("claim");
        crate::ports::PostStore::settle_target(
            h.store.as_ref(),
            team(),
            post,
            target,
            &PublishOutcome::posted("vv_1", post_url.map(str::to_owned), h.now()),
        )
        .await
        .expect("settle");
        target
    }

    /// A post with one posted target and no page URL.
    async fn posted_target(h: &Harness) -> uuid::Uuid {
        posted_target_at(h, None).await
    }

    #[tokio::test]
    async fn a_metric_vicevox_does_not_report_keeps_the_last_number_anybody_observed() {
        // ViceVox reports no saves, and some networks no shares; a zero would look like a real zero.
        let h = Harness::new();
        let target = posted_target(&h).await;
        crate::ports::PostStore::record_analytics(
            h.store.as_ref(),
            team(),
            target,
            &AnalyticsSnapshot {
                views: 100,
                likes: 10,
                comments: 1,
                shares: 7,
                saves: 3,
                fetched_at: h.now() - chrono::TimeDelta::days(1),
            },
        )
        .await
        .expect("a previous snapshot");

        h.publisher.set_insights(
            "vv_1",
            Insights {
                views: Some(900),
                likes: Some(80),
                comments: Some(4),
                shares: None,
                saves: None,
                fetched_at: h.now(),
            },
        );

        let result = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["teamRefreshed"], serde_json::json!(1));

        let row = h.store.target(target).expect("the target");
        assert_eq!(row.views, 900);
        assert_eq!(row.shares, 7, "an unreported metric must not become zero");
        assert_eq!(row.saves, 3);
        assert_eq!(row.analytics_fetched_at, Some(h.now()));
    }

    #[tokio::test]
    async fn the_sweep_skips_an_account_that_is_not_connected() {
        // An expired or revoked account has no key `ViceVox` takes; its posts are read again once
        // it is reconnected.
        let h = Harness::new();
        let target = posted_target(&h).await;
        h.store.expire_account(account_id(1));

        let result = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["considered"], serde_json::json!(0), "{result}");
        let row = h.store.target(target).expect("the target");
        assert_eq!(row.analytics_fetched_at, None);
    }

    /// The instant this team's grid opens next, counted from the harness epoch.
    ///
    /// The harness freezes at 2026-03-01T09:00Z, the interval is six hours, and `team()` is UUID
    /// `…0001`, so its grid sits one second past the epoch-aligned one: 06:00:01, 12:00:01, 18:00:01.
    const NEXT_SLOT: &str = "2026-03-01T12:00:01Z";
    /// The slot the *previous* run of this chain was queued for, one grid step back.
    const HELD_SLOT: &str = "2026-03-01T06:00:01Z";

    /// An instant, or a panic naming the literal that is wrong.
    fn instant(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339).map_or_else(
            |error| panic!("`{rfc3339}` is not an instant: {error}"),
            |value| value.with_timezone(&chrono::Utc),
        )
    }

    #[tokio::test]
    async fn the_poller_queues_its_own_next_run_behind_everything_a_customer_waits_for() {
        // The recurrence is this enqueue; its dedupe key stops a manual run doubling the rate.
        let h = Harness::new();
        posted_target(&h).await;

        let result = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["queuedNext"], serde_json::json!(true));

        let queued = h.store.enqueued_of(JobKind::Analytics.as_str());
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].dedupe_key.as_deref(),
            Some(dedupe_key(team(), instant(NEXT_SLOT)).as_str()),
            "keyed on the slot it is for, not on the team — a team-wide key collides with the \
             running job that queues it and the successor is silently dropped"
        );
        assert_eq!(
            queued[0].run_at,
            instant(NEXT_SLOT),
            "the run time is the slot the key names, not a free-running `now + interval`: an \
             operator can only collapse into a waiting run if they can compute what it is under"
        );
        assert!(
            queued[0].priority > 100,
            "a dashboard refresh must not sit in front of a render or a publish"
        );
    }

    #[tokio::test]
    async fn the_same_job_delivered_twice_queues_one_successor() {
        // The queue reclaims a job whose lease expired, so one job can run twice. Two successors
        // would permanently double this tenant's polling rate.
        let h = Harness::new();
        posted_target(&h).await;

        let delivery = analytics_job(serde_json::json!({}));
        run(&h.context, &delivery)
            .await
            .expect("the first delivery sweeps");

        // Two hours later, inside the same slot, where a reclaimed twin lands.
        h.advance(chrono::TimeDelta::hours(2));
        run(&h.context, &delivery)
            .await
            .expect("the second delivery sweeps");

        let queued = h.store.enqueued_of(JobKind::Analytics.as_str());
        assert_eq!(
            queued.len(),
            1,
            "one live poller per team per slot, however many times the job was delivered"
        );
        assert_eq!(queued[0].run_at, instant(NEXT_SLOT));
    }

    #[tokio::test]
    async fn the_successor_outlives_the_dedupe_key_the_running_job_is_holding() {
        // Claim the job first: in production it is `running`, and the dedupe index covers
        // `running` rows, so a successor with the producer's key would insert nothing.
        use crate::ports::JobQueue as _;

        let h = Harness::new();
        posted_target(&h).await;

        h.store
            .enqueue(
                Some(team()),
                &NewJob {
                    id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(0x9002)),
                    workspace_id: None,
                    kind: JobKind::Analytics.as_str().to_owned(),
                    payload: serde_json::json!({}),
                    // The slot this job is for, which is also when it became claimable, as a
                    // previous `enqueue_next` computed it.
                    run_at: Some(instant(HELD_SLOT)),
                    priority: Some(200),
                    max_attempts: None,
                    // Built by the same function `enqueue_next` uses, so the two cannot drift.
                    dedupe_key: Some(dedupe_key(team(), instant(HELD_SLOT))),
                },
            )
            .await
            .expect("the first poll is queued");

        h.worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("the poll was claimed");

        let queued = h.store.enqueued_of(JobKind::Analytics.as_str());
        assert_eq!(
            queued.len(),
            2,
            "the claimed job and the successor it queued; one means the successor was swallowed \
             by the dedupe key its own producer was holding, and this team is never polled again"
        );
        assert_eq!(
            queued[1].run_at,
            instant(NEXT_SLOT),
            "and the successor is the next slot's, one grid step past the one being held"
        );
        assert_ne!(
            queued[1].dedupe_key, queued[0].dedupe_key,
            "the successor's key must differ from the running job's, which is the whole defect"
        );
    }

    #[tokio::test]
    async fn a_store_outage_before_the_sweep_still_leaves_the_next_poll_behind_it() {
        // The successor must be queued before `stale_analytics`: a read still failing at
        // `max_attempts` would otherwise end the team's recurrence.
        let h = Harness::new();
        posted_target(&h).await;
        h.store
            .push_failure(WorkerError::Provider(ProviderError::Timeout {
                provider: "postgres",
                timeout: std::time::Duration::from_secs(5),
            }));

        let error = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect_err("the stale-target read failed");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.enqueued_of(JobKind::Analytics.as_str()).len(),
            1,
            "an outage must not also stop the recurrence: a store down past the retry budget \
             buries the job, and this team is then never polled again"
        );
    }

    #[tokio::test]
    async fn a_one_off_refresh_does_not_start_a_second_recurrence() {
        let h = Harness::new();
        posted_target(&h).await;

        run(
            &h.context,
            &analytics_job(serde_json::json!({ "reschedule": false })),
        )
        .await
        .expect("the sweep runs");
        assert!(h.store.enqueued_of(JobKind::Analytics.as_str()).is_empty());
    }

    #[tokio::test]
    async fn an_outage_on_every_target_retries_rather_than_reporting_success() {
        // Nothing was refreshed at all, so retry sooner than the next six-hourly run.
        let h = Harness::new();
        posted_target(&h).await;
        h.publisher.push_error(ProviderError::Unavailable {
            provider: "vicevox",
            status: 503,
            message: "upstream".to_owned(),
        });

        let error = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect_err("everything failed");
        assert!(error.is_retriable(), "{error:?}");
        assert!(
            !h.store.enqueued_of(JobKind::Analytics.as_str()).is_empty(),
            "an outage must not also stop the recurrence"
        );
    }

    #[tokio::test]
    async fn vicevox_is_asked_about_the_posts_page_when_it_has_one() {
        // ViceVox reads the post in a browser, so the URL finds it where the id may not.
        let h = Harness::new();
        let target = posted_target_at(&h, Some("https://www.tiktok.com/@shop/video/1")).await;
        h.publisher.set_insights(
            "https://www.tiktok.com/@shop/video/1",
            Insights {
                views: Some(42),
                ..Insights::empty(h.now())
            },
        );

        run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");

        assert_eq!(h.store.target(target).map(|row| row.views), Some(42));
    }

    #[tokio::test]
    async fn a_refused_token_asks_for_a_reconnect() {
        // The token is the team's: the connection needs a reconnect, the account stays as it is.
        let h = Harness::new();
        posted_target(&h).await;
        h.publisher.push_error(ProviderError::Unauthorized {
            provider: "vicevox",
        });

        run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect_err("the only target failed");

        assert_eq!(
            h.store.reconnect_reason(team()).as_deref(),
            Some(looptake_providers::REFUSED)
        );
        assert_eq!(
            h.store.account_state(account_id(1)),
            Some((AccountStatus::Connected, None))
        );
    }

    #[tokio::test]
    async fn an_outage_leaves_the_account_connected() {
        // Only a refused key expires an account; a 503 says nothing about the key.
        let h = Harness::new();
        posted_target(&h).await;
        h.publisher.push_error(ProviderError::Unavailable {
            provider: "vicevox",
            status: 503,
            message: "upstream".to_owned(),
        });

        run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect_err("the only target failed");

        assert_eq!(
            h.store.account_state(account_id(1)),
            Some((AccountStatus::Connected, None))
        );
    }

    #[tokio::test]
    async fn a_target_that_never_published_is_not_asked_about() {
        // A `scheduled` target has no post id, and asking would spend ViceVox calls.
        let h = Harness::new();
        let post = post_id(2);
        h.store.seed_account(team(), account_id(2), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![target_row(target_id(2), post, account_id(2))],
        );

        let result = run(&h.context, &analytics_job(serde_json::json!({})))
            .await
            .expect("the sweep runs");
        assert_eq!(result["considered"], serde_json::json!(0));
        assert_eq!(
            h.store.target(target_id(2)).map(|row| row.status),
            Some(PostStatus::Scheduled)
        );
    }

    #[test]
    fn a_payload_reschedules_by_default() {
        // A recurrence lost to an omitted field silently freezes the team's analytics.
        let parsed: AnalyticsPayload =
            serde_json::from_value(serde_json::json!({})).expect("an empty payload");
        assert!(parsed.reschedule);
        assert_eq!(parsed.limit, None);
    }

    #[test]
    fn a_one_off_refresh_can_opt_out_of_recurring() {
        let parsed: AnalyticsPayload =
            serde_json::from_value(serde_json::json!({ "reschedule": false, "limit": 5 }))
                .expect("payload");
        assert!(!parsed.reschedule);
        assert_eq!(parsed.limit, Some(5));
    }

    // ── generation one ──────────────────────────────────────────────────────
    //
    // A recurring job needs something else to queue its first run. These tests drive
    // `publish::run`, not `ensure_scheduled`, to prove the bootstrap is wired in.

    /// A post with one target the `ViceVox` fake will accept.
    fn publishable(h: &Harness, post: PostId) {
        h.store.seed_account(team(), account_id(9), "vicevox-key");
        h.store.seed_post(
            team(),
            PostSeed::ready(post, workspace()),
            vec![target_row(target_id(9), post, account_id(9))],
        );
    }

    /// Run the publisher over `post`, with `sandbox` as the request set it.
    async fn publish(h: &Harness, post: PostId, sandbox: bool) {
        let mut payload = serde_json::json!({ "postId": post });
        if sandbox {
            payload["sandbox"] = serde_json::json!(true);
        }
        let _ =
            crate::jobs::publish::run(&h.context, &job(JobKind::Publish, Some(team()), payload))
                .await;
    }

    /// Every `analytics.poll` this harness has been asked to queue.
    fn polls(h: &Harness) -> Vec<Job> {
        h.store.enqueued_of(JobKind::Analytics.as_str())
    }

    #[tokio::test]
    async fn a_first_real_publish_starts_this_teams_polling() {
        // A publish that goes live queues the first poll.
        let h = Harness::new();
        let post = post_id(30);
        publishable(&h, post);

        assert!(
            polls(&h).is_empty(),
            "nothing should have queued a poll before the publish ran"
        );

        publish(&h, post, false).await;

        let queued = polls(&h);
        assert_eq!(
            queued.len(),
            1,
            "a post is live and this team is still polled by nothing, so its numbers are never \
             fetched: {queued:?}"
        );
        // The chain's own key, so a second chain for one team collapses into the first.
        let interval = chrono::TimeDelta::from_std(h.context.config.analytics_interval())
            .unwrap_or_else(|_| chrono::TimeDelta::hours(6));
        let slot = crate::jobs::next_slot(Some(team()), interval, h.now());
        assert_eq!(queued[0].dedupe_key, Some(dedupe_key(team(), slot)));
        assert_eq!(queued[0].run_at, slot);
        assert_eq!(
            queued[0].payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
    }

    #[tokio::test]
    async fn a_sandbox_publish_starts_no_polling() {
        // An `lt_test_` publish settles as `posted` with a fake receipt id; polling it would send
        // recurring real traffic for a rehearsal that promises to touch nothing.
        let h = Harness::new();
        let post = post_id(31);
        publishable(&h, post);

        publish(&h, post, true).await;

        assert_eq!(
            h.store.post_status(post),
            Some(PostStatus::Posted),
            "the precondition this test exists for: the status alone cannot tell the two apart"
        );
        assert_eq!(h.publisher.publish_count(), 0);
        assert!(
            polls(&h).is_empty(),
            "a rehearsal started a recurring chain of real ViceVox calls: {:?}",
            polls(&h)
        );
    }

    #[tokio::test]
    async fn a_refused_publish_starts_no_polling() {
        // The condition is "a target is live", not "a publish job exists". A post refused on every
        // account has nothing to poll. Uses a terminal refusal, because an approval-gated post
        // returns before the bootstrap line and would not test it.
        let h = Harness::new();
        let post = post_id(32);
        publishable(&h, post);
        h.publisher.push_error(ProviderError::ContentRefused {
            provider: "vicevox",
            reason: "this audio is not licensed for your region".to_owned(),
        });

        publish(&h, post, false).await;

        assert_eq!(
            h.store.post_status(post),
            Some(PostStatus::Failed),
            "the precondition this test exists for: the run must reach the bootstrap line"
        );
        assert!(
            polls(&h).is_empty(),
            "a post nothing accepted started a polling chain with nothing to poll: {:?}",
            polls(&h)
        );
    }

    #[tokio::test]
    async fn a_second_publish_in_the_same_slot_does_not_start_a_second_chain() {
        // Many publishes a day must not mean many chains: two chains double the rate for good.
        let h = Harness::new();
        for number in 33..36_u128 {
            let post = post_id(number);
            publishable(&h, post);
            publish(&h, post, false).await;
        }

        let queued = polls(&h);
        assert!(!queued.is_empty(), "no chain was started at all");
        // Distinct keys, not `== 1`: publishing moves the clock, so publishes may straddle a grid
        // boundary and the next slot's poll is a correct successor.
        let mut keys: Vec<_> = queued.iter().map(|job| job.dedupe_key.clone()).collect();
        let before = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(
            keys.len(),
            before,
            "two polls under one key is two chains for one team: {queued:?}"
        );
    }
}
