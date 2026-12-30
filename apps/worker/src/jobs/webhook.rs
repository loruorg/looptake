//! Sign an event and post it to the customer's own endpoint.
//!
//! At-least-once: receivers deduplicate on `Looptake-Delivery`. Two job shapes: a **dispatch**
//! (`{event, workspaceId, data}`) writes one delivery row per subscription and queues attempts;
//! an **attempt** (`{deliveryId, webhookId}`) sends one signed POST. Only connection failures, 5xx
//! and 429 are retried. The delivery row's counter, not the queue, decides when to stop.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::enums::DeliveryStatus;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::webhooks::Attempt;
use looptake_providers::{
    DELIVERY_HEADER, EVENT_HEADER, ProviderError, SIGNATURE_HEADER, WebhookDelivery,
    WebhookResponse,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, payload, team};
use crate::ports::{AttemptOutcome, AttemptVerdict};

/// How many times one event is offered to one endpoint before we stop. Six, over roughly ten
/// minutes (10 s doubling); the endpoint's `failure_count` handles longer outages.
pub const MAX_ATTEMPTS: i32 = 6;

/// What a customer's endpoint is told when we disable it. Customer-visible through
/// `GET /webhooks`, so it states the reason and the number.
#[must_use]
pub fn disabled_reason(failures: i32) -> String {
    format!(
        "{failures} consecutive events could not be delivered to this endpoint, so it was \
         switched off. Fix the endpoint and re-enable it; the next successful delivery clears the \
         counter."
    )
}

/// What a webhook job is told. One struct, not an untagged enum, so a bad payload's error can name
/// the missing fields.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPayload {
    /// Dispatch: the event name.
    #[serde(default)]
    pub event: Option<String>,
    /// Dispatch: the workspace the event happened in, which is what scopes the subscriptions.
    #[serde(default)]
    pub workspace_id: Option<WorkspaceId>,
    /// Dispatch: the event's own body, which becomes `data` in the envelope.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// Attempt: the delivery row.
    #[serde(default)]
    pub delivery_id: Option<Uuid>,
    /// Attempt: the subscription, so the secret can be opened without a second read.
    #[serde(default)]
    pub webhook_id: Option<Uuid>,
}

/// Which of the two jobs this is.
#[derive(Debug, Clone, PartialEq)]
enum Work {
    Dispatch {
        event: String,
        workspace: WorkspaceId,
        data: serde_json::Value,
    },
    Attempt {
        delivery: Uuid,
        webhook: Uuid,
    },
}

impl WebhookPayload {
    /// Read the payload as one of the two jobs, or say what is missing.
    fn work(&self) -> WorkerResult<Work> {
        if let (Some(delivery), Some(webhook)) = (self.delivery_id, self.webhook_id) {
            return Ok(Work::Attempt { delivery, webhook });
        }
        match (self.event.as_deref(), self.workspace_id) {
            (Some(event), Some(workspace)) => Ok(Work::Dispatch {
                event: event.to_owned(),
                workspace,
                data: self.data.clone().unwrap_or_else(|| serde_json::json!({})),
            }),
            _ => Err(WorkerError::payload(
                "a webhook job needs either `deliveryId` and `webhookId`, or `event` and \
                 `workspaceId`",
            )),
        }
    }
}

/// Run one webhook job.
///
/// # Errors
///
/// [`WorkerError`]. Retriable only while a delivery has attempts left and the failure is
/// retriable; other failures are recorded on the delivery row and the job succeeds.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: WebhookPayload = payload(job)?;

    match input.work()? {
        Work::Dispatch {
            event,
            workspace,
            data,
        } => dispatch(context, job, team, workspace, &event, data).await,
        Work::Attempt { delivery, webhook } => attempt(context, team, delivery, webhook).await,
    }
}

/// Resolve the subscriptions and queue one attempt each.
async fn dispatch(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    workspace: WorkspaceId,
    event: &str,
    data: serde_json::Value,
) -> WorkerResult<serde_json::Value> {
    let subscribers = context.webhooks.subscribers(team, workspace, event).await?;
    if subscribers.is_empty() {
        // The common case: it must stay one indexed read.
        return Ok(serde_json::json!({ "event": event, "queued": 0 }));
    }

    let mut queued = Vec::with_capacity(subscribers.len());
    for endpoint in &subscribers {
        let delivery_id = context.uuid();
        // One envelope per subscription, because the delivery id is inside it.
        let envelope = envelope(delivery_id, event, context.now(), &data);
        context
            .webhooks
            .queue_delivery(team, delivery_id, endpoint.id, event, &envelope)
            .await?;
        enqueue_attempt(context, job, team, delivery_id, endpoint.id).await?;
        queued.push(delivery_id);
    }

    Ok(serde_json::json!({
        "event": event,
        "queued": queued.len(),
        "deliveryIds": queued,
    }))
}

/// The body a customer receives: an id to deduplicate on, the event name, when it happened, and
/// the event's own fields under `data`.
#[must_use]
pub fn envelope(
    delivery: Uuid,
    event: &str,
    at: DateTime<Utc>,
    data: &serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "id": delivery,
        "event": event,
        "createdAt": at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "data": data,
    })
}

/// One signed POST, and one recorded outcome.
async fn attempt(
    context: &WorkerContext,
    team: TeamId,
    delivery_id: Uuid,
    webhook_id: Uuid,
) -> WorkerResult<serde_json::Value> {
    let delivery = context.webhooks.delivery(team, delivery_id).await?;
    if delivery.status != DeliveryStatus::Pending {
        // A reclaimed job whose delivery is already settled. Re-sending would be a duplicate.
        return Err(WorkerError::skipped(format!(
            "this delivery is already `{}`",
            delivery.status.as_str()
        )));
    }
    if delivery.webhook_id != webhook_id {
        return Err(WorkerError::payload(
            "the job and the delivery row name different subscriptions",
        ));
    }

    // Serialised once, then signed and sent as the same `String`, so the signature matches the
    // body.
    let body = serde_json::to_string(&delivery.payload).map_err(|error| {
        WorkerError::payload(format!("this delivery has no sendable body: {error}"))
    })?;

    let secret = context.webhooks.signing_secret(team, webhook_id).await?;
    let sent_at = context.now();
    let mut headers = BTreeMap::new();
    headers.insert(
        SIGNATURE_HEADER,
        looptake_providers::signature(secret.expose(), sent_at.timestamp(), &body),
    );
    headers.insert(EVENT_HEADER, delivery.event.clone());
    headers.insert(DELIVERY_HEADER, delivery.id.to_string());
    drop(secret);

    let request = WebhookDelivery {
        url: delivery.url.clone(),
        body,
        headers,
    };

    let started = context.now();
    let answer = context.webhook_sender.deliver(&request).await;
    // Injected clock: zero in tests, the real wait in production. Recorded because a slow endpoint
    // is about to start timing out.
    let latency_ms = (context.now() - started).num_milliseconds().max(0);

    let outcome = classify(context, delivery.attempts, answer, sent_at, latency_ms);
    let progress = context
        .webhooks
        .record_attempt(team, delivery.id, webhook_id, &outcome)
        .await?;

    if progress.endpoint_disabled {
        tracing::warn!(
            webhook_id = %webhook_id,
            delivery_id = %delivery.id,
            "disabled a webhook endpoint after a run of consecutive failures"
        );
    }

    let result = serde_json::json!({
        "deliveryId": delivery.id,
        "webhookId": webhook_id,
        "event": delivery.event,
        "status": progress.status.as_str(),
        "attempts": progress.attempts,
        "responseStatus": outcome.attempt.status,
        "latencyMs": latency_ms,
        "endpointDisabled": progress.endpoint_disabled,
    });

    if let AttemptVerdict::Retry {
        next_attempt_at, ..
    } = outcome.verdict
        && progress.status == DeliveryStatus::Pending
    {
        // Back on the queue, at the instant the row now says. `Deferred` carries its own delay, so
        // the queue's schedule and the row's `next_attempt_at` stay the same number.
        let wait = (next_attempt_at - context.now())
            .to_std()
            .unwrap_or(context.backoff.base());
        return Err(WorkerError::deferred(
            format!(
                "{} did not accept this delivery; attempt {} of {MAX_ATTEMPTS}",
                delivery.url, progress.attempts
            ),
            wait,
        ));
    }

    Ok(result)
}

/// Turn what happened into what the row should record and what should happen next. The whole
/// retry policy is in this one function.
fn classify(
    context: &WorkerContext,
    attempts: i32,
    answer: Result<WebhookResponse, ProviderError>,
    sent_at: DateTime<Utc>,
    latency_ms: i64,
) -> AttemptOutcome {
    // The row's counter is 0-based before this attempt, and `Backoff::delay` is 1-based, so the
    // first retry gets one base delay rather than none.
    let next_attempt_at = context.now()
        + chrono::TimeDelta::from_std(
            context
                .backoff
                .delay(attempts.saturating_add(1), context.entropy.as_ref()),
        )
        .unwrap_or_else(|_| chrono::TimeDelta::seconds(60));
    let retry = AttemptVerdict::Retry {
        next_attempt_at,
        max_attempts: MAX_ATTEMPTS,
    };

    match answer {
        Ok(response) if response.is_accepted() => AttemptOutcome {
            attempt: Attempt {
                at: sent_at,
                status: Some(i32::from(response.status)),
                latency_ms,
                error: None,
            },
            response_body: truncate(&response.body),
            verdict: AttemptVerdict::Accepted,
        },
        Ok(response) => {
            let status = response.status;
            // 5xx and 429 come back; other 4xx refuse these exact bytes, and a 3xx went nowhere
            // (we follow no redirects).
            let retriable = status >= 500 || status == 429;
            let reason = format!("the endpoint answered {status}");
            AttemptOutcome {
                attempt: Attempt {
                    at: sent_at,
                    status: Some(i32::from(status)),
                    latency_ms,
                    error: Some(reason.clone()),
                },
                response_body: truncate(&response.body),
                verdict: if retriable {
                    retry
                } else {
                    AttemptVerdict::Refused { reason }
                },
            }
        }
        Err(error) => {
            // No response: DNS, a refused connection, or a timeout are retriable; a URL the guard
            // blocks is not.
            let retriable = !matches!(error, ProviderError::Blocked { .. });
            let reason = error.to_string();
            AttemptOutcome {
                attempt: Attempt {
                    at: sent_at,
                    status: None,
                    latency_ms,
                    error: Some(reason.clone()),
                },
                response_body: None,
                verdict: if retriable {
                    retry
                } else {
                    AttemptVerdict::Refused { reason }
                },
            }
        }
    }
}

/// What we keep of an endpoint's response body.
fn truncate(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    let end = trimmed
        .char_indices()
        .map(|(index, character)| index + character.len_utf8())
        .take_while(|end| *end <= looptake_providers::MAX_RESPONSE_BYTES)
        .last()
        .unwrap_or(0);
    Some(trimmed[..end].to_owned())
}

/// Queue the job that actually sends one delivery.
async fn enqueue_attempt(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    delivery: Uuid,
    webhook: Uuid,
) -> WorkerResult<()> {
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::WebhookDeliver.as_str().to_owned(),
        payload: serde_json::json!({ "deliveryId": delivery, "webhookId": webhook }),
        run_at: None,
        // Below the default: a due post must not wait behind notifications.
        priority: Some(LOW_PRIORITY),
        // One more than the delivery row allows, so the row always decides to stop.
        max_attempts: Some(MAX_ATTEMPTS + 1),
        // One live attempt per delivery, so the event is not sent twice.
        dedupe_key: Some(format!("webhook.deliver:{delivery}")),
    };
    context.queue.enqueue(Some(team), &new).await?;
    Ok(())
}

/// The queue priority a webhook job runs at. Higher is later; the default is 100.
const LOW_PRIORITY: i32 = 200;

/// Emit an event, best effort.
///
/// Failures are logged, not raised: retrying the calling publish or render job could publish
/// twice, which cannot be undone. `subject` (a post, content or team id) becomes the dedupe key,
/// so a consumer that runs twice emits once.
pub async fn emit(
    context: &WorkerContext,
    team: TeamId,
    workspace: WorkspaceId,
    event: &str,
    subject: Uuid,
    data: serde_json::Value,
) {
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: Some(workspace),
        kind: JobKind::WebhookDeliver.as_str().to_owned(),
        payload: serde_json::json!({
            "event": event,
            "workspaceId": workspace,
            "data": data,
        }),
        run_at: None,
        priority: Some(LOW_PRIORITY),
        max_attempts: None,
        dedupe_key: Some(format!("webhook.emit:{event}:{subject}")),
    };

    if let Err(error) = context.queue.enqueue(Some(team), &new).await {
        tracing::warn!(
            %error,
            event,
            %subject,
            "could not queue a webhook event; the work it describes still succeeded"
        );
    }
}

/// The webhook event a period sends at 80% and 100% of its credits used.
pub const USAGE_THRESHOLD_EVENT: &str = "usage.threshold";

/// Send `usage.threshold` for a threshold a settlement or a record crossed (and claimed), best
/// effort. The API sends the ones its reservations cross.
pub async fn emit_usage_threshold(
    context: &WorkerContext,
    team: TeamId,
    workspace: WorkspaceId,
    threshold: u8,
    meter: looptake_core::Meter,
) {
    emit(
        context,
        team,
        workspace,
        USAGE_THRESHOLD_EVENT,
        team.as_uuid(),
        serde_json::json!({ "threshold": threshold, "balance": meter.credits() }),
    )
    .await;
    let Some(credits) = meter.credits() else {
        return;
    };
    let mail = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: None,
        kind: JobKind::EmailNotify.as_str().to_owned(),
        payload: serde_json::json!({
            "event": looptake_db::notifications::Event::UsageHigh.as_str(),
            "used": credits.used,
            "total": credits.total,
            "path": "/app/settings/billing",
        }),
        run_at: None,
        priority: None,
        max_attempts: None,
        dedupe_key: None,
    };
    if let Err(error) = context.queue.enqueue(Some(team), &mail).await {
        tracing::warn!(%error, "could not queue the mail about usage");
    }
}

/// How long the whole retry run lasts, for the documentation to quote. Not read by the delivery
/// path; the schedule comes from [`crate::backoff::Backoff`].
#[must_use]
pub fn retry_window() -> Duration {
    let base = crate::backoff::Backoff::new().base().as_secs();
    // Five waits for six attempts, doubling: 10 + 20 + 40 + 80 + 160 seconds.
    let seconds: u64 = (0..MAX_ATTEMPTS.saturating_sub(1))
        .map(|step| base.saturating_mul(1_u64 << u32::try_from(step).unwrap_or(0)))
        .sum();
    Duration::from_secs(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::memory::WebhookSeed;

    fn dispatch_job(event: &str) -> Job {
        job(
            JobKind::WebhookDeliver,
            Some(team()),
            serde_json::json!({
                "event": event,
                "workspaceId": workspace(),
                "data": { "postId": "0192f5a7-c114-4d2e-9b3a-5f6011223344" },
            }),
        )
    }

    fn attempt_job(delivery: Uuid, webhook: Uuid) -> Job {
        job(
            JobKind::WebhookDeliver,
            Some(team()),
            serde_json::json!({ "deliveryId": delivery, "webhookId": webhook }),
        )
    }

    /// Dispatch, then run every attempt job the dispatch queued.
    async fn deliver_all(h: &Harness, event: &str) -> Vec<WorkerResult<serde_json::Value>> {
        run(&h.context, &dispatch_job(event))
            .await
            .expect("the dispatch succeeds");
        let mut results = Vec::new();
        for queued in h.store.enqueued_of(JobKind::WebhookDeliver.as_str()) {
            let payload: WebhookPayload =
                serde_json::from_value(queued.payload.clone()).expect("a payload");
            if let Ok(Work::Attempt { delivery, webhook }) = payload.work() {
                results.push(run(&h.context, &attempt_job(delivery, webhook)).await);
            }
        }
        results
    }

    #[tokio::test]
    async fn an_event_is_signed_and_posted_to_every_subscribed_endpoint() {
        let h = Harness::new();
        let hook = h.store.seed_webhook(WebhookSeed::new(
            team(),
            "https://northwind.example/hooks/looptake",
        ));
        let other = h.store.seed_webhook(
            WebhookSeed::new(team(), "https://second.example/hook").with_events(["post.published"]),
        );

        let results = deliver_all(&h, "post.published").await;
        assert_eq!(results.len(), 2, "both endpoints were offered the event");
        for result in &results {
            assert!(result.is_ok(), "{result:?}");
        }

        let sent = h.sender.sent();
        assert_eq!(sent.len(), 2);
        for request in &sent {
            let signature = request
                .headers
                .get(SIGNATURE_HEADER)
                .expect("every delivery is signed");
            assert!(signature.starts_with("t="), "{signature}");
            assert_eq!(
                request.headers.get(EVENT_HEADER).map(String::as_str),
                Some("post.published")
            );
            assert!(request.headers.contains_key(DELIVERY_HEADER));
        }
        assert!(
            h.store
                .deliveries_for(hook)
                .iter()
                .all(|row| row.1 == DeliveryStatus::Delivered),
            "the delivered rows must record it"
        );
        assert_eq!(h.store.deliveries_for(other).len(), 1);
    }

    #[tokio::test]
    async fn the_signature_verifies_with_the_recipe_the_documentation_publishes() {
        // Re-derive the MAC from the secret, the header's `t` and the exact body bytes, as the
        // recipe on `/developers/docs/webhooks` says to.
        let h = Harness::new();
        h.store.seed_webhook(
            WebhookSeed::new(team(), "https://northwind.example/hook").with_secret("whsec_known"),
        );

        deliver_all(&h, "content.ready").await;
        let request = h.sender.last().expect("a delivery");
        let header = request.headers.get(SIGNATURE_HEADER).expect("a signature");

        let (timestamp, mac) = header
            .split_once(',')
            .and_then(|(t, v)| Some((t.strip_prefix("t=")?, v.strip_prefix("v1=")?)))
            .expect("t=..,v1=..");
        let timestamp: i64 = timestamp.parse().expect("a unix timestamp");
        assert_eq!(
            mac,
            looptake_providers::mac_hex("whsec_known", timestamp, &request.body),
            "the published recipe must reproduce the header"
        );
        // The timestamp is in the signed message, so a captured delivery cannot be replayed with
        // a fresh `t`.
        assert_ne!(
            mac,
            looptake_providers::mac_hex("whsec_known", timestamp + 60, &request.body)
        );
    }

    #[tokio::test]
    async fn a_500_is_retried_and_a_422_is_not() {
        // A 5xx is retried; a 4xx refuses these exact bytes, so it is not.
        let h = Harness::new();
        h.store
            .seed_webhook(WebhookSeed::new(team(), "https://northwind.example/hook"));
        h.sender.push_response(503, "upstream down");

        let mut results = deliver_all(&h, "post.published").await;
        let retriable = results.remove(0).expect_err("a 503 comes back");
        assert!(retriable.is_retriable(), "{retriable:?}");

        let h = Harness::new();
        h.store
            .seed_webhook(WebhookSeed::new(team(), "https://northwind.example/hook"));
        h.sender.push_response(422, "I will never accept this");
        let mut results = deliver_all(&h, "post.published").await;
        let terminal = results
            .remove(0)
            .expect("a refusal is recorded, not raised");
        assert_eq!(terminal["status"], serde_json::json!("failed"));
        assert_eq!(terminal["attempts"], serde_json::json!(1));
        assert_eq!(
            h.sender.count(),
            1,
            "a refused payload must not be sent a second time"
        );
    }

    #[tokio::test]
    async fn a_429_is_retried_even_though_it_is_a_4xx() {
        // The one 4xx exception: 429 means "later", not "never".
        let h = Harness::new();
        h.store
            .seed_webhook(WebhookSeed::new(team(), "https://northwind.example/hook"));
        h.sender.push_response(429, "slow down");

        let mut results = deliver_all(&h, "post.published").await;
        let error = results.remove(0).expect_err("a 429 comes back");
        assert!(error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_timeout_is_retried_and_the_attempt_is_on_the_row() {
        let h = Harness::new();
        let hook = h
            .store
            .seed_webhook(WebhookSeed::new(team(), "https://slow.example/hook"));
        h.sender.push_error(ProviderError::Timeout {
            provider: "webhook",
            timeout: looptake_providers::DELIVERY_TIMEOUT,
        });

        let mut results = deliver_all(&h, "post.published").await;
        assert!(
            results
                .remove(0)
                .expect_err("a timeout comes back")
                .is_retriable()
        );

        let rows = h.store.deliveries_for(hook);
        let (delivery, status) = rows.first().expect("a delivery row");
        assert_eq!(*status, DeliveryStatus::Pending, "it is waiting on a retry");
        let logged = h.store.attempt_log(*delivery);
        assert_eq!(logged.len(), 1, "every attempt is recorded: {logged:?}");
        assert_eq!(logged[0].status, None, "a timeout has no status code");
        assert!(
            logged[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("timed out") || error.contains("timeout")),
            "{:?}",
            logged[0].error
        );
    }

    #[tokio::test]
    async fn a_run_of_failures_disables_the_endpoint_with_a_reason() {
        // A disabled endpoint gets a reason the customer can act on.
        let h = Harness::new();
        let hook = h.store.seed_webhook(
            WebhookSeed::new(team(), "https://gone.example/hook")
                .with_failures(looptake_db::webhooks::FAILURE_LIMIT - 1),
        );
        h.sender.push_response(410, "gone");

        deliver_all(&h, "post.published").await;

        let endpoint = h.store.webhook(hook).expect("the endpoint");
        assert!(endpoint.disabled_at.is_some(), "the endpoint stays enabled");
        assert!(
            endpoint
                .disabled_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("consecutive")),
            "{:?}",
            endpoint.disabled_reason
        );

        // And a disabled endpoint receives nothing afterwards.
        let before = h.sender.count();
        deliver_all(&h, "post.published").await;
        assert_eq!(
            h.sender.count(),
            before,
            "a disabled endpoint was delivered to"
        );
    }

    #[tokio::test]
    async fn a_success_clears_a_failure_streak() {
        let h = Harness::new();
        let hook = h
            .store
            .seed_webhook(WebhookSeed::new(team(), "https://flaky.example/hook").with_failures(4));

        deliver_all(&h, "post.published").await;
        let endpoint = h.store.webhook(hook).expect("the endpoint");
        assert_eq!(endpoint.failure_count, 0);
        assert!(endpoint.last_delivery_at.is_some());
    }

    #[tokio::test]
    async fn an_endpoint_that_did_not_subscribe_to_the_event_receives_nothing() {
        let h = Harness::new();
        h.store.seed_webhook(
            WebhookSeed::new(team(), "https://only-failures.example/hook")
                .with_events(["post.failed"]),
        );

        let results = deliver_all(&h, "post.published").await;
        assert!(results.is_empty());
        assert_eq!(h.sender.count(), 0);
    }

    #[tokio::test]
    async fn a_workspace_scoped_endpoint_receives_only_its_own_brands_events() {
        let h = Harness::new();
        h.store.seed_webhook(
            WebhookSeed::new(team(), "https://other-brand.example/hook")
                .with_workspace(crate::harness::other_workspace()),
        );
        h.store
            .seed_webhook(WebhookSeed::new(team(), "https://team-wide.example/hook"));

        let results = deliver_all(&h, "content.ready").await;
        assert_eq!(
            results.len(),
            1,
            "the scoped endpoint was offered another brand's event"
        );
        assert_eq!(
            h.sender.last().map(|request| request.url),
            Some("https://team-wide.example/hook".to_owned())
        );
    }

    #[tokio::test]
    async fn a_settled_delivery_is_not_sent_again_by_a_reclaimed_job() {
        // A reclaimed job whose delivery is already recorded must not send again.
        let h = Harness::new();
        let hook = h
            .store
            .seed_webhook(WebhookSeed::new(team(), "https://northwind.example/hook"));
        deliver_all(&h, "post.published").await;
        assert_eq!(h.sender.count(), 1);

        let (delivery, _) = h.store.deliveries_for(hook).remove(0);
        let error = run(&h.context, &attempt_job(delivery, hook))
            .await
            .expect_err("already delivered");
        assert!(error.completes_job(), "{error:?}");
        assert_eq!(h.sender.count(), 1, "a settled delivery was sent twice");
    }

    #[tokio::test]
    async fn a_cross_tenant_delivery_finds_nothing() {
        let h = Harness::new();
        let hook = h
            .store
            .seed_webhook(WebhookSeed::new(team(), "https://northwind.example/hook"));
        run(&h.context, &dispatch_job("post.published"))
            .await
            .expect("dispatch");
        let (delivery, _) = h.store.deliveries_for(hook).remove(0);

        let stray = job(
            JobKind::WebhookDeliver,
            Some(crate::harness::other_team()),
            serde_json::json!({ "deliveryId": delivery, "webhookId": hook }),
        );
        let error = run(&h.context, &stray).await.expect_err("wrong tenant");
        assert!(!error.is_retriable(), "{error:?}");
        assert_eq!(h.sender.count(), 0);
    }

    #[tokio::test]
    async fn an_event_nobody_subscribed_to_costs_one_read_and_no_jobs() {
        let h = Harness::new();
        let result = run(&h.context, &dispatch_job("usage.threshold"))
            .await
            .expect("a dispatch with no subscribers succeeds");
        assert_eq!(result["queued"], serde_json::json!(0));
        assert!(
            h.store
                .enqueued_of(JobKind::WebhookDeliver.as_str())
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_payload_that_is_neither_shape_is_terminal_and_says_why() {
        let h = Harness::new();
        let error = run(
            &h.context,
            &job(JobKind::WebhookDeliver, Some(team()), serde_json::json!({})),
        )
        .await
        .expect_err("neither shape");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(error.to_string().contains("deliveryId"), "{error}");
    }

    #[test]
    fn the_body_of_an_event_is_a_flat_envelope_a_receiver_can_route_on() {
        let at = DateTime::parse_from_rfc3339("2026-08-13T09:00:00Z")
            .map(|value| value.with_timezone(&Utc))
            .expect("an instant");
        let body = envelope(
            Uuid::from_u128(0x5150),
            "post.published",
            at,
            &serde_json::json!({ "postId": "p" }),
        );
        assert_eq!(body["event"], serde_json::json!("post.published"));
        assert_eq!(body["createdAt"], serde_json::json!("2026-08-13T09:00:00Z"));
        assert_eq!(body["data"]["postId"], serde_json::json!("p"));
        assert_eq!(
            body["id"],
            serde_json::json!(Uuid::from_u128(0x5150)),
            "the id in the body is the one in the header, so a receiver can deduplicate on either"
        );
    }

    #[test]
    fn a_long_response_body_is_cut_on_a_character_boundary() {
        // Slicing a `String` by byte index panics on a multi-byte character.
        let long = "é".repeat(4_000);
        let kept = truncate(&long).expect("something is kept");
        assert!(kept.len() <= looptake_providers::MAX_RESPONSE_BYTES);
        assert!(long.starts_with(&kept));
        assert_eq!(truncate("   "), None);
    }

    #[test]
    fn the_published_contract_and_these_constants_are_the_same_numbers() {
        // The retry budget published in the docs must match the implementation.
        let spec = include_str!("../../../../apps/web/src/data/api-spec.ts");
        for (field, value) in [
            ("maxAttempts", i64::from(MAX_ATTEMPTS)),
            (
                "timeoutSeconds",
                i64::try_from(looptake_providers::DELIVERY_TIMEOUT.as_secs()).unwrap_or(0),
            ),
            (
                "toleranceSeconds",
                i64::try_from(looptake_providers::SIGNATURE_TOLERANCE.as_secs()).unwrap_or(0),
            ),
            (
                "failureLimit",
                i64::from(looptake_db::webhooks::FAILURE_LIMIT),
            ),
            (
                "responseBytes",
                i64::try_from(looptake_providers::MAX_RESPONSE_BYTES).unwrap_or(0),
            ),
        ] {
            assert!(
                spec.contains(&format!("{field}: {value},")),
                "api-spec.ts publishes a different `{field}` than this build implements ({value})"
            );
        }
        // And the header names, which a receiver matches on literally.
        for header in [
            looptake_providers::SIGNATURE_HEADER,
            looptake_providers::EVENT_HEADER,
            looptake_providers::DELIVERY_HEADER,
        ] {
            assert!(
                spec.contains(header),
                "`{header}` is not in the published contract"
            );
        }
    }

    #[test]
    fn the_retry_run_is_bounded_and_documented() {
        // The number quoted on `/developers/docs/webhooks`. Must stay in minutes, not days.
        assert_eq!(MAX_ATTEMPTS, 6);
        assert!(
            retry_window() <= Duration::from_mins(20),
            "{:?}",
            retry_window()
        );
        assert!(
            retry_window() >= Duration::from_mins(5),
            "{:?}",
            retry_window()
        );
        assert!(disabled_reason(10).contains("10 consecutive"));
    }
}
