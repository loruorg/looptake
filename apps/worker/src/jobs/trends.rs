//! Refresh the trend library, once a day, for everybody.
//!
//! Trends are deployment state, not workspace state, so this job carries no `team_id`. Row ids and
//! observation times come from the injected entropy and clock, so a seeded refresh is
//! reproducible. `delta_bp` is computed here, against what the library already holds. Tomorrow's
//! refresh is queued first, under a key that names its day: this job is its own only scheduler.

use chrono::{DateTime, Utc};
use looptake_core::{Platform, Trend, TrendId, TrendKind, fold_title};
use looptake_db::jobs::{Job, NewJob};
use looptake_db::trends::NewObservation;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::JobKind;
use crate::ports::TrendObservation;

/// One basis point is a hundredth of a percent.
const BASIS_POINTS: i64 = 10_000;

/// What a trend refresh is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendsPayload {
    /// Which platforms to refresh. Empty means all three.
    #[serde(default)]
    pub platforms: Vec<Platform>,
    /// Whether to queue tomorrow's run.
    #[serde(default = "yes")]
    pub reschedule: bool,
    /// Readings supplied in the payload itself, keyed by platform. Lets a deployment with no
    /// licensed feed push its own observations, which are folded, stored and pruned as usual.
    #[serde(default)]
    pub readings: Vec<PushedReading>,
}

/// A reading supplied in the job payload rather than fetched.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushedReading {
    /// Where it was observed.
    pub platform: Platform,
    /// What kind of thing it is.
    pub kind: TrendKind,
    /// What it is called.
    pub title: String,
    /// How big it is.
    pub metric: i64,
}

const fn yes() -> bool {
    true
}

/// Refresh the library.
///
/// # Errors
///
/// [`WorkerError`]. A rate-limited feed is retriable; a feed that answered with rubbish is
/// terminal, and the library keeps yesterday's rows (a stale library still ranks).
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let input: TrendsPayload = crate::jobs::payload(job)?;
    let now = context.now();

    // Queued before anything can fail or skip, so an empty day or a feed outage cannot end the
    // recurrence.
    let mut queued_next = false;
    if input.reschedule {
        enqueue_next(context).await?;
        queued_next = true;
    }

    let platforms = if input.platforms.is_empty() {
        Platform::NETWORKS.to_vec()
    } else {
        input.platforms.clone()
    };

    // Loaded before anything is fetched, so the delta is against what the library held, not a row
    // this run just wrote.
    let previous = context.trends.recent(None, 1_000).await?;

    let mut observations = Vec::new();
    let mut fetched = 0_usize;
    let mut failures = 0_usize;
    let mut last_error: Option<WorkerError> = None;

    for platform in &platforms {
        match context.feed.observe(*platform).await {
            Ok(readings) => {
                fetched += readings.len();
                for reading in readings {
                    observations.push(observation(context, *platform, &reading, &previous, now));
                }
            }
            Err(error) => {
                failures += 1;
                tracing::warn!(%platform, %error, "a trend feed did not answer");
                last_error = Some(error.into());
            }
        }
    }

    for pushed in &input.readings {
        let reading = TrendObservation {
            kind: pushed.kind,
            title: pushed.title.clone(),
            metric: pushed.metric,
        };
        observations.push(observation(
            context,
            pushed.platform,
            &reading,
            &previous,
            now,
        ));
    }

    if observations.is_empty() {
        // Nothing to store. If something failed, that is the retriable reason; otherwise the
        // library keeps what it has.
        if let Some(error) = last_error {
            return Err(error);
        }
        return Err(WorkerError::skipped("no trend readings were available"));
    }

    let recorded = context.trends.record(&observations).await?;

    let keep_from =
        (now - chrono::TimeDelta::days(context.config.trend_retention_days())).date_naive();
    let pruned = context.trends.prune(keep_from).await?;

    Ok(serde_json::json!({
        "platforms": platforms.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "fetched": fetched,
        "recorded": recorded,
        "pruned": pruned,
        "feedFailures": failures,
        "queuedNext": queued_next,
    }))
}

/// Turn one reading into the row the database stores.
fn observation(
    context: &WorkerContext,
    platform: Platform,
    reading: &TrendObservation,
    previous: &[Trend],
    now: DateTime<Utc>,
) -> NewObservation {
    let trend = Trend {
        id: TrendId::from_uuid(context.uuid()),
        platform,
        kind: reading.kind,
        title: reading.title.clone(),
        metric: reading.metric,
        observed_at: now,
    };
    NewObservation {
        delta_bp: delta_bp(previous, &trend),
        metadata: serde_json::json!({ "source": context.feed.name() }),
        observed_on: now.date_naive(),
        trend,
    }
}

/// The change against the most recent previous reading of the same trend, in basis points.
/// Matched on [`Trend::identity`] (the folded title), so case variants are one trend.
#[must_use]
fn delta_bp(previous: &[Trend], fresh: &Trend) -> Option<i32> {
    let identity = fresh.identity();
    let last = previous
        .iter()
        .filter(|candidate| candidate.identity() == identity)
        .max_by_key(|candidate| candidate.observed_at)?;

    if last.metric <= 0 {
        // A previous reading of zero makes the percentage undefined; render nothing.
        return None;
    }
    let change = fresh.metric.saturating_sub(last.metric);
    let bp = change.saturating_mul(BASIS_POINTS) / last.metric;
    Some(i32::try_from(bp).unwrap_or(i32::MAX))
}

/// What the whole deployment's refresh for one day is queued under.
///
/// The day must be in the key: the dedupe index covers `pending` and `running`, so a constant key
/// would make the successor collide with its running producer and silently end the schedule.
/// Two queues for the same day still collapse. No anchor: one job, at midnight UTC.
fn dedupe_key(slot: DateTime<Utc>) -> String {
    format!("trends.refresh:{}", slot.to_rfc3339())
}

/// Make sure the deployment has a trend refresh scheduled, and never fail the caller for it.
///
/// Called at worker start, since this job has no tenant event to start it. Queues exactly the job
/// the recurrence would (same key, next daily slot), so a fleet or restart loop collapses into one
/// row. On a fresh deployment the first refresh can be up to one `trend_interval` away. Failures
/// are logged and swallowed so a queue blip cannot stop the worker starting.
pub async fn ensure_scheduled(context: &WorkerContext) {
    if let Err(error) = enqueue_next(context).await {
        tracing::warn!(%error, "could not start the deployment's trend refresh");
    }
}

/// Queue tomorrow's refresh, for the instant the next daily slot opens.
async fn enqueue_next(context: &WorkerContext) -> WorkerResult<()> {
    let interval = chrono::TimeDelta::from_std(context.config.trend_interval())
        .unwrap_or_else(|_| chrono::TimeDelta::days(1));
    // One binding for the run time and the key, so the key names the slot the job really runs at
    // (see [`crate::jobs::next_slot`]).
    let at = crate::jobs::next_slot(None, interval, context.now());
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: None,
        kind: JobKind::Trends.as_str().to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: Some(at),
        priority: Some(200),
        max_attempts: None,
        // Exactly one live refresh per day for the whole deployment. See [`dedupe_key`].
        dedupe_key: Some(dedupe_key(at)),
    };
    // `None` team: this job belongs to no tenant.
    context.queue.enqueue(None, &new).await?;
    Ok(())
}

/// Whether two readings describe the same trend, by the library's own folding. Exposed for the
/// store implementations, which key their daily upsert the same way.
#[must_use]
pub fn identity_of(
    platform: Platform,
    kind: TrendKind,
    title: &str,
) -> (Platform, TrendKind, String) {
    (platform, kind, fold_title(title))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trend(title: &str, metric: i64, observed_at: DateTime<Utc>) -> Trend {
        Trend {
            id: TrendId::nil(),
            platform: Platform::TikTok,
            kind: TrendKind::Hashtag,
            title: title.to_owned(),
            metric,
            observed_at,
        }
    }

    #[test]
    fn a_delta_is_measured_against_the_same_trend_however_it_is_capitalised() {
        // Case variants are one trend. An exact-string match would report it as new every day.
        let previous = vec![trend("#SmallBusiness", 1_000, DateTime::UNIX_EPOCH)];
        let fresh = trend("#smallbusiness", 1_500, DateTime::UNIX_EPOCH);
        assert_eq!(delta_bp(&previous, &fresh), Some(5_000));
    }

    #[test]
    fn a_previous_reading_of_zero_has_no_delta_rather_than_an_infinite_one() {
        let previous = vec![trend("#new", 0, DateTime::UNIX_EPOCH)];
        assert_eq!(
            delta_bp(&previous, &trend("#new", 400, DateTime::UNIX_EPOCH)),
            None
        );
        assert_eq!(
            delta_bp(&[], &trend("#new", 400, DateTime::UNIX_EPOCH)),
            None
        );
    }

    #[test]
    fn a_falling_trend_reports_a_negative_delta() {
        // A sound on the way down is one to stop remixing.
        let previous = vec![trend("#fading", 2_000, DateTime::UNIX_EPOCH)];
        assert_eq!(
            delta_bp(&previous, &trend("#fading", 1_000, DateTime::UNIX_EPOCH)),
            Some(-5_000)
        );
    }

    #[test]
    fn the_newest_previous_reading_is_the_one_compared_against() {
        // Compare against the most recent reading, not an arbitrary one from the past month.
        let previous = vec![
            trend("#x", 100, DateTime::UNIX_EPOCH),
            trend(
                "#x",
                500,
                DateTime::UNIX_EPOCH + chrono::TimeDelta::days(10),
            ),
        ];
        let fresh = trend(
            "#x",
            600,
            DateTime::UNIX_EPOCH + chrono::TimeDelta::days(11),
        );
        assert_eq!(delta_bp(&previous, &fresh), Some(2_000));
    }

    #[tokio::test]
    async fn a_refresh_stores_readings_computes_a_delta_and_queues_tomorrow() {
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        h.feed.set(
            Platform::TikTok,
            vec![TrendObservation {
                kind: TrendKind::Hashtag,
                title: "#SmallBusiness".to_owned(),
                metric: 1_000,
            }],
        );

        let first = run(
            &h.context,
            &job(JobKind::Trends, None, serde_json::json!({})),
        )
        .await
        .expect("the first refresh");
        assert_eq!(first["recorded"], serde_json::json!(1));
        assert_eq!(first["queuedNext"], serde_json::json!(true));

        // A day later, the same trend at a higher metric.
        h.advance(chrono::TimeDelta::days(1));
        h.feed.set(
            Platform::TikTok,
            vec![TrendObservation {
                kind: TrendKind::Hashtag,
                // Different capitalisation on purpose.
                title: "#smallbusiness".to_owned(),
                metric: 1_500,
            }],
        );
        run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({ "reschedule": false }),
            ),
        )
        .await
        .expect("the second refresh");

        let rows = h.store.trend_rows();
        assert_eq!(rows.len(), 2, "one row per day, not one row overwritten");
        assert_eq!(rows[0].metric, 1_500, "newest first");

        let queued = h.store.enqueued_of(JobKind::Trends.as_str());
        assert_eq!(
            queued.len(),
            1,
            "exactly one live refresh for the deployment"
        );
        assert_eq!(
            queued[0].dedupe_key.as_deref(),
            Some(dedupe_key(instant(TOMORROW)).as_str()),
            "keyed on the day it is for, not on a constant — a constant is held by the running \
             job that queues it and the successor is silently dropped"
        );
        assert_eq!(
            queued[0].run_at,
            instant(TOMORROW),
            "the run time is the slot the key names"
        );
        assert!(
            queued[0].team_id.is_none(),
            "the trend refresh belongs to no tenant"
        );
    }

    /// The daily slot after the harness epoch of 2026-03-01T09:00Z, on an epoch-anchored grid.
    const TOMORROW: &str = "2026-03-02T00:00:00Z";
    /// The slot the run that is *currently* executing was queued for.
    const TODAY: &str = "2026-03-01T00:00:00Z";

    /// An instant, or a panic naming the literal that is wrong.
    fn instant(rfc3339: &str) -> DateTime<Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339).map_or_else(
            |error| panic!("`{rfc3339}` is not an instant: {error}"),
            |value| value.with_timezone(&Utc),
        )
    }

    #[tokio::test]
    async fn the_successor_outlives_the_dedupe_key_the_running_job_is_holding() {
        // A claimed job is `running`, and the dedupe index covers `pending` and `running`, so a
        // successor under a constant key would be dropped. This seeds the running producer
        // first, which the other tests do not.
        use crate::harness::Harness;
        use crate::jobs::JobKind;
        use crate::ports::JobQueue as _;

        let h = Harness::new();
        h.feed.set(
            Platform::TikTok,
            vec![TrendObservation {
                kind: TrendKind::Hashtag,
                title: "#SmallBusiness".to_owned(),
                metric: 1_000,
            }],
        );

        h.store
            .enqueue(
                None,
                &NewJob {
                    id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(0x9003)),
                    workspace_id: None,
                    kind: JobKind::Trends.as_str().to_owned(),
                    payload: serde_json::json!({}),
                    run_at: Some(instant(TODAY)),
                    priority: Some(200),
                    max_attempts: None,
                    // Built by the same function as `enqueue_next`, so the seed and the successor
                    // cannot drift apart.
                    dedupe_key: Some(dedupe_key(instant(TODAY))),
                },
            )
            .await
            .expect("today's refresh is queued");

        h.worker()
            .run_once()
            .await
            .expect("the loop ran")
            .expect("the refresh was claimed");

        let queued = h.store.enqueued_of(JobKind::Trends.as_str());
        assert_eq!(
            queued.len(),
            2,
            "the claimed job and tomorrow's; one means the successor was swallowed by the key its \
             own producer was holding, and the library is never refreshed again"
        );
        assert_eq!(queued[1].run_at, instant(TOMORROW));
    }

    #[tokio::test]
    async fn a_day_with_nothing_to_store_still_leaves_tomorrows_refresh_behind_it() {
        // `skipped` completes the job without retrying, so the enqueue must come before it, or
        // one empty day would end the schedule.
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        let error = run(
            &h.context,
            &job(JobKind::Trends, None, serde_json::json!({})),
        )
        .await
        .expect_err("nothing was available");
        assert!(error.completes_job(), "{error:?}");

        let queued = h.store.enqueued_of(JobKind::Trends.as_str());
        assert_eq!(
            queued.len(),
            1,
            "an empty day is not a reason to stop refreshing for ever"
        );
        assert_eq!(queued[0].run_at, instant(TOMORROW));
    }

    #[tokio::test]
    async fn the_same_job_delivered_twice_queues_one_refresh() {
        // A lapsed lease can deliver one job twice. Both deliveries must queue the same single
        // successor; keying on raw `now + interval` would give two.
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        h.feed.set(
            Platform::YouTube,
            vec![TrendObservation {
                kind: TrendKind::Topic,
                title: "Build in public".to_owned(),
                metric: 42,
            }],
        );

        let delivery = job(JobKind::Trends, None, serde_json::json!({}));
        run(&h.context, &delivery)
            .await
            .expect("the first delivery");
        h.advance(chrono::TimeDelta::hours(3));
        run(&h.context, &delivery)
            .await
            .expect("the second delivery");

        let queued = h.store.enqueued_of(JobKind::Trends.as_str());
        assert_eq!(
            queued.len(),
            1,
            "one live refresh per day for the deployment"
        );
        assert_eq!(queued[0].run_at, instant(TOMORROW));
    }

    #[tokio::test]
    async fn readings_pushed_in_the_payload_work_with_no_feed_at_all() {
        // The self-hosted path: readings pushed in the payload.
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        let result = run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({
                    "reschedule": false,
                    "readings": [
                        { "platform": "youtube", "kind": "topic", "title": "Build in public", "metric": 42 }
                    ]
                }),
            ),
        )
        .await
        .expect("the refresh runs");

        assert_eq!(result["recorded"], serde_json::json!(1));
        assert_eq!(result["fetched"], serde_json::json!(0));
        let rows = h.store.trend_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].platform, Platform::YouTube);
        assert_eq!(rows[0].observed_at, h.now());
    }

    #[tokio::test]
    async fn a_refresh_with_nothing_to_store_keeps_yesterdays_library() {
        // A stale library still ranks; an empty one removes remixing from every automation.
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        let error = run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({ "reschedule": false }),
            ),
        )
        .await
        .expect_err("nothing was available");
        assert!(error.completes_job(), "{error:?}");
        assert!(h.store.trend_rows().is_empty());
    }

    #[tokio::test]
    async fn a_feed_outage_is_retried_rather_than_recorded_as_an_empty_day() {
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;
        use looptake_providers::ProviderError;

        let h = Harness::new();
        h.feed.push_error(ProviderError::Unavailable {
            provider: "trend-feed",
            status: 503,
            message: "upstream".to_owned(),
        });

        let error = run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({ "platforms": ["tiktok"] }),
            ),
        )
        .await
        .expect_err("the feed failed");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.enqueued_of(JobKind::Trends.as_str()).len(),
            1,
            "an outage must not also stop the recurrence: the retry of *this* run and tomorrow's \
             run are different things, and a feed down past the retry budget buries the job"
        );
    }

    #[tokio::test]
    async fn observations_older_than_the_retention_window_are_pruned() {
        use crate::harness::{Harness, job};
        use crate::jobs::JobKind;

        let h = Harness::new();
        h.feed.set(
            Platform::TikTok,
            vec![TrendObservation {
                kind: TrendKind::Sound,
                title: "Blue Hour".to_owned(),
                metric: 90_000,
            }],
        );
        run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({ "reschedule": false }),
            ),
        )
        .await
        .expect("day one");

        // Far enough forward that day one falls outside the window.
        h.advance(chrono::TimeDelta::days(
            h.context.config.trend_retention_days() + 1,
        ));
        let result = run(
            &h.context,
            &job(
                JobKind::Trends,
                None,
                serde_json::json!({ "reschedule": false }),
            ),
        )
        .await
        .expect("day thirty-two");

        assert_eq!(result["pruned"], serde_json::json!(1));
        assert_eq!(h.store.trend_rows().len(), 1);
    }

    #[test]
    fn a_payload_defaults_to_every_platform_and_keeps_recurring() {
        let parsed: TrendsPayload =
            serde_json::from_value(serde_json::json!({})).expect("an empty payload");
        assert!(parsed.platforms.is_empty(), "empty means all three");
        assert!(parsed.reschedule);
        assert!(parsed.readings.is_empty());
    }

    #[test]
    fn pushed_readings_parse_in_the_shape_a_self_hosted_install_would_send() {
        let parsed: TrendsPayload = serde_json::from_value(serde_json::json!({
            "reschedule": false,
            "readings": [
                { "platform": "tiktok", "kind": "sound", "title": "Blue Hour", "metric": 91_000 }
            ]
        }))
        .expect("payload");
        assert_eq!(parsed.readings.len(), 1);
        assert_eq!(parsed.readings[0].kind, TrendKind::Sound);
        assert_eq!(parsed.readings[0].platform, Platform::TikTok);
    }
}
