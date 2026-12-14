//! Run one Lab item on its catalog model and settle its usage at the provider's receipt.
//!
//! The API reserved 1.5 times the item's quote. On success this job stores every output in our
//! bucket and settles the item at the receipt: the rest of the hold goes back. On a terminal
//! failure the item is marked failed and the runtime releases the whole reservation from the
//! payload's `release` block, which also covers a worker killed before this runs. A video job's provider id is saved before the
//! first poll, so a retry polls instead of paying twice.

use bytes::Bytes;
use looptake_core::catalog::{Catalog, ModelKind};
use looptake_core::{LabKind, TeamId, WorkspaceId};
use looptake_db::jobs::Job;
use looptake_db::lab::{ItemClaim, ItemStatus, LabItem, LabRun};
use looptake_providers::{
    LabJobStatus, LabReference, LabRequest, ProviderError, ProviderJobId, ReferenceKind,
};
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{LabJob, UsageSubject};

/// The event a finished item sends to the team's webhooks.
pub const FINISHED_EVENT: &str = "lab.item.finished";

/// What a `lab.item` job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabItemPayload {
    pub lab_item_id: Uuid,
    /// How many times this item has already waited for a slot. Zero on the job the API queued.
    #[serde(default)]
    pub waits: u32,
}

/// The first wait for a free slot, in seconds. Each further wait adds a second, up to
/// [`MAX_SLOT_WAIT_SECS`], so a long line does not poll the database every few seconds per item.
pub const SLOT_WAIT_SECS: u64 = 5;

/// The longest wait between two tries for a slot, in seconds.
pub const MAX_SLOT_WAIT_SECS: u64 = 30;

/// How long the `waits`-th wait lasts.
#[must_use]
pub fn slot_wait(waits: u32) -> chrono::TimeDelta {
    let seconds = (SLOT_WAIT_SECS + u64::from(waits)).min(MAX_SLOT_WAIT_SECS);
    chrono::TimeDelta::seconds(i64::try_from(seconds).unwrap_or(30))
}

/// The team is at its parallel-job limit, or an older item is still waiting: queue the next try
/// of this item and finish this job.
///
/// A new job rather than a retry, so waiting spends none of the item's attempts. The successor
/// carries the same `release` block, so a worker lost while it waits still releases. Its dedupe key
/// counts the waits: the running job holds the item's own key.
async fn wait_for_slot(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    input: &LabItemPayload,
) -> WorkerResult<Value> {
    let waits = input.waits.saturating_add(1);
    let at = context.now() + slot_wait(input.waits);
    let mut payload = json!({ "labItemId": input.lab_item_id, "waits": waits });
    if let Some(release) = job.payload.get("release") {
        payload["release"] = release.clone();
    }
    let next = looptake_db::jobs::NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: crate::jobs::JobKind::LabItem.as_str().to_owned(),
        payload,
        run_at: Some(at),
        priority: None,
        max_attempts: None,
        dedupe_key: Some(format!("lab.item:{}:wait:{waits}", input.lab_item_id)),
    };
    context.queue.enqueue(Some(team), &next).await?;
    Ok(json!({
        "labItemId": input.lab_item_id,
        "waiting": true,
        "waits": waits,
        "nextTryAt": at.to_rfc3339(),
    }))
}

/// What an item used, in micro-USD: the provider's receipt, or the quote when no receipt came.
#[must_use]
pub fn cost_of(cost_usd: Option<f64>, quote: i64) -> i64 {
    cost_usd.map_or(quote, looptake_core::micros_for_usd)
}

/// Run one item.
///
/// # Errors
///
/// [`WorkerError`]. A provider refusal is terminal and refunds; a throttle is retriable and the
/// reservation stands.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<Value> {
    let team = team(job)?;
    let input: LabItemPayload = payload(job)?;
    let LabJob { run, .. } = context.lab.lab_job(team, input.lab_item_id).await?;

    let item = match context
        .lab
        .claim_lab_item(team, input.lab_item_id, context.now())
        .await?
    {
        ItemClaim::Started(item) => item,
        ItemClaim::Waiting => return wait_for_slot(context, job, team, &input).await,
        ItemClaim::Finished(item) => {
            // A reclaimed job whose item already finished: make sure its usage was settled.
            if item.status == ItemStatus::Succeeded {
                settle_usage(
                    context,
                    team,
                    run.workspace_id,
                    &item,
                    item.cost_micros.unwrap_or(0),
                )
                .await?;
            }
            return Err(WorkerError::skipped("this lab item already finished"));
        }
    };

    let produced = match produce(context, team, &run, &item).await {
        Ok(produced) => produced,
        Err(error) => {
            if !error.is_retriable() {
                // The reason goes on the item; the runtime refunds the reservation.
                context
                    .lab
                    .fail_lab_item(team, item.id, &error.to_string(), context.now())
                    .await?;
            }
            return Err(error);
        }
    };

    let cost = cost_of(produced.cost_usd, item.quote_micros);
    let own_keys = produced.team_owned
        && on_own_keys(&context.usage.allowance(team, context.now()).await?, &item);
    let settlement = looptake_db::lab::Settlement {
        outputs: Value::Array(produced.outputs.clone()),
        provider_usd: produced.cost_usd,
        cost_micros: cost,
        at: context.now(),
        transcript: produced.transcript.clone(),
    };
    // The item before its usage: a settlement that fails is retried by the branch above.
    let finished = context
        .lab
        .finish_lab_item(team, item.id, &settlement)
        .await?;
    let released = if own_keys {
        own_keys_usage(context, team, run.workspace_id, &item, cost).await?
    } else {
        settle_usage(context, team, run.workspace_id, &item, cost).await?
    };

    if finished.is_some() {
        super::webhook::emit(
            context,
            team,
            run.workspace_id,
            FINISHED_EVENT,
            item.id,
            json!({
                "itemId": item.id,
                "runId": run.id,
                "workspaceId": run.workspace_id,
                "model": item.model,
                "tier": item.tier,
                "status": ItemStatus::Succeeded.as_str(),
                "outputs": produced.outputs,
                "lane": item.lane.as_str(),
            }),
        )
        .await;
    }

    Ok(json!({
        "labItemId": item.id,
        "model": item.model,
        "outputs": produced.outputs.len(),
        "providerUsd": produced.cost_usd,
        "teamOwned": produced.team_owned,
        "costMicros": cost,
        "releasedMicros": released,
    }))
}

/// Bring the item's usage to its cost, once: the rest of the hold goes back, or a receipt above
/// it is recorded. Returns the micro-USD given back.
async fn settle_usage(
    context: &WorkerContext,
    team: TeamId,
    workspace: looptake_core::WorkspaceId,
    item: &LabItem,
    cost: i64,
) -> WorkerResult<i64> {
    let settled = context
        .usage
        .settle(
            team,
            &crate::ports::Settlement {
                entry_id: context.uuid(),
                total: cost,
                subject: UsageSubject::LabItem,
                ref_id: item.id,
                note: Some(format!("{}: settled at the provider's receipt", item.model)),
            },
        )
        .await?;
    if let looptake_db::usage::Settled::Written(moved) = &settled
        && let Some(threshold) = moved.crossed
    {
        super::webhook::emit_usage_threshold(context, team, workspace, threshold, moved.meter)
            .await;
    }
    Ok(settled.released())
}

/// Whether an item that ran on the team's own provider key leaves the month alone. The team paid
/// the provider: under a plan that allows own keys it uses nothing of the month. With billing off
/// it still counts, for the spend caps.
fn on_own_keys(allowance: &looptake_core::Allowance, item: &LabItem) -> bool {
    let job = looptake_core::UsageJob {
        model: &item.model,
        tier: &item.tier,
        seconds: None,
        count: 1,
    };
    allowance.lane(&job, true) == looptake_core::Lane::OwnKeys
}

/// Settle an item that ran on the team's own key: the whole hold goes back, and the provider's
/// cost is recorded in the own-keys lane, which the plan's meter does not count. Returns the
/// micro-USD given back.
async fn own_keys_usage(
    context: &WorkerContext,
    team: TeamId,
    workspace: looptake_core::WorkspaceId,
    item: &LabItem,
    cost: i64,
) -> WorkerResult<i64> {
    let released = settle_usage(context, team, workspace, item, 0).await?;
    context
        .usage
        .record(
            team,
            &looptake_db::usage::NewUsage::new(
                context.uuid(),
                looptake_core::UsageKind::Lab,
                looptake_core::Lane::OwnKeys,
                cost,
                Some(item.id),
                looptake_db::lab::ITEM_REF_KIND,
            )
            .with_model(item.model.clone()),
        )
        .await?;
    Ok(released)
}

/// What a finished item left in our bucket, and its receipt.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Produced {
    pub(super) outputs: Vec<Value>,
    /// The provider's receipt, in USD: the sum of every call for an item that chains several.
    pub(super) cost_usd: Option<f64>,
    /// What a caption item heard. See [`looptake_db::lab::LabItem::transcript`].
    pub(super) transcript: Option<Value>,
    /// Every provider call ran on the team's own key, so the provider billed the team and the
    /// item is not counted against the plan. The billing seam: see `looptake_providers::gateway`.
    pub(super) team_owned: bool,
}

/// The provider request for an item: the run's prompt and params at the item's tier and seed.
#[must_use]
pub fn request_for(run: &LabRun, item: &LabItem) -> LabRequest {
    let text = |key: &str| run.params[key].as_str().map(str::to_owned);
    let number = |key: &str| {
        run.params[key]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
    };
    let mut references: Vec<LabReference> = run.params["references"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|url| LabReference {
            kind: ReferenceKind::of_url(url),
            url: url.to_owned(),
        })
        .collect();
    if run.kind == LabKind::Lipsync {
        // The portrait and the recording both go as references: a lip-sync model takes no
        // frames, and the recording sets the length.
        references = [
            (ReferenceKind::Image, text("firstFrame")),
            (ReferenceKind::Audio, text("audioUrl")),
        ]
        .into_iter()
        .filter_map(|(kind, url)| url.map(|url| LabReference { kind, url }))
        .collect();
        return LabRequest {
            model: item.model.clone(),
            prompt: run.prompt.clone(),
            tier: Some(item.tier.clone()),
            aspect_ratio: text("aspectRatio"),
            references,
            ..LabRequest::default()
        };
    }
    LabRequest {
        model: item.model.clone(),
        prompt: run.prompt.clone(),
        tier: Some(item.tier.clone()),
        seconds: number("seconds"),
        aspect_ratio: text("aspectRatio"),
        audio: run.params["audio"].as_bool(),
        count: number("count"),
        seed: item.seed.and_then(|seed| u64::try_from(seed).ok()),
        references,
        first_frame: text("firstFrame"),
        last_frame: text("lastFrame"),
        source_video_url: text("sourceVideoUrl"),
        upscale_factor: None,
        transparent: false,
    }
}

async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
) -> WorkerResult<Produced> {
    if run.kind.is_clip_tool() {
        return super::lab_clip_tools::produce(context, team, run, item).await;
    }
    let model = Catalog::get()
        .model(&item.model)
        .ok_or_else(|| WorkerError::payload("the item's model is no longer in the catalog"))?;
    if run.kind.is_image_tool() {
        return super::lab_image_tools::produce(context, team, run, item, model).await;
    }
    if matches!(
        run.kind,
        LabKind::Speech | LabKind::Voice | LabKind::Music | LabKind::Dub
    ) {
        return super::lab_audio::produce(context, team, run, item, model).await;
    }
    if matches!(
        run.kind,
        LabKind::Caption | LabKind::Remix | LabKind::Faceswap
    ) {
        return super::lab_tools::produce(context, team, run, item, model).await;
    }
    if matches!(run.kind, LabKind::Lipsync | LabKind::Resync) {
        return super::lab_lips::produce(context, team, run, item, model).await;
    }
    let request = request_for(run, item);
    if model.kind == ModelKind::Image {
        let images = context.lab_models.generate_images(&request).await?;
        let mut outputs = Vec::with_capacity(images.images.len());
        for image in images.images {
            outputs
                .push(store(context, team, run.workspace_id, item.id, image.bytes, false).await?);
        }
        return Ok(Produced {
            outputs,
            cost_usd: images.cost_usd,
            transcript: None,
            team_owned: images.team_owned,
        });
    }

    let (clips, cost_usd, team_owned) = video_job(context, team, item, &request).await?;
    let mut outputs = Vec::with_capacity(clips.len());
    for bytes in clips {
        outputs.push(store(context, team, run.workspace_id, item.id, bytes, true).await?);
    }
    Ok(Produced {
        outputs,
        cost_usd,
        transcript: None,
        team_owned,
    })
}

/// Submit a video job (unless a retry already did), poll it and download every output: the
/// clips' bytes and the receipt. A failed job is a content refusal with the provider's reason.
pub(super) async fn video_job(
    context: &WorkerContext,
    team: TeamId,
    item: &LabItem,
    request: &LabRequest,
) -> WorkerResult<(Vec<Bytes>, Option<f64>, bool)> {
    let job_id = if let Some(existing) = item.provider_job_id.as_deref() {
        ProviderJobId::new(existing)
    } else {
        let id = context.lab_models.submit_video(request).await?;
        context
            .lab
            .record_lab_submission(team, item.id, id.as_str())
            .await?;
        id
    };
    let state = poll_until_terminal(context, &job_id).await?;
    if state.status == LabJobStatus::Failed {
        return Err(WorkerError::Provider(ProviderError::ContentRefused {
            provider: "lab",
            reason: state
                .error
                .unwrap_or_else(|| "the provider could not make this clip".to_owned()),
        }));
    }
    let mut clips = Vec::with_capacity(state.outputs);
    for index in 0..state.outputs {
        clips.push(context.lab_models.download_video(&job_id, index).await?);
    }
    Ok((clips, state.cost_usd, state.team_owned))
}

/// Poll until the job is terminal, or until the poll budget runs out.
///
/// Polling holds a lease, so past the budget the job defers; the provider id is on the item, so
/// the retry resumes from it.
async fn poll_until_terminal(
    context: &WorkerContext,
    id: &ProviderJobId,
) -> WorkerResult<looptake_providers::LabJobState> {
    let mut polls = 0_u32;
    loop {
        if polls >= context.config.publish_poll_limit() {
            return Err(WorkerError::deferred(
                format!("{} is still rendering this job", context.lab_models.name()),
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
        let state = context.lab_models.poll_video(id).await?;
        if state.status.is_terminal() {
            return Ok(state);
        }
    }
}

/// Put one output in our bucket and describe it: `{url, kind, width?, height?, seconds?}`.
///
/// Named by the hash of its bytes, so a rerun overwrites rather than duplicates. The bytes are
/// sniffed, never trusted: a provider bug is caught here. A Free team's output carries the mark
/// ([`super::mark`]).
pub(super) async fn store(
    context: &WorkerContext,
    team: TeamId,
    workspace: WorkspaceId,
    item: Uuid,
    bytes: Bytes,
    wants_video: bool,
) -> WorkerResult<Value> {
    let bytes = super::mark::file(context, team, bytes).await?;
    let media_type = looptake_providers::MediaType::sniff(&bytes)
        .ok_or_else(|| WorkerError::payload("the provider's output is not a format we store"))?;
    if media_type.is_video() != wants_video {
        return Err(WorkerError::payload(if wants_video {
            "the provider's output is not a video"
        } else {
            "the provider's output is not an image"
        }));
    }
    let digest = Sha256::digest(&bytes);
    let filename = format!("{}.{}", super::hex(&digest), media_type.extension());
    let key = StorageKey::new(team, workspace, ObjectKind::Render, item, &filename)?;
    let options = PutOptions::for_key(&key).with_content_type(media_type.content_type())?;
    let shape = crate::probe::probe(&bytes);
    context.objects.put(&key, bytes, &options).await?;
    let url = super::render::reachable_url(context, &key).await?;
    let mut output = json!({
        "url": url,
        "kind": if wants_video { "video" } else { "image" },
    });
    if let Some(width) = shape.width {
        output["width"] = json!(width);
    }
    if let Some(height) = shape.height {
        output["height"] = json!(height);
    }
    if let Some(ms) = shape.duration_ms {
        output["seconds"] = json!(ms.div_ceil(1_000));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use looptake_db::lab::{NewLabItem, NewLabRun};

    const MODEL: &str = "bytedance/seedance-2.5";

    fn seed(h: &Harness, model: &str, kind: LabKind, quote: i64, reserved: i64) -> Uuid {
        let run = NewLabRun {
            id: Uuid::from_u128(500),
            workspace_id: workspace(),
            kind,
            prompt: "A fox skateboards through a night market.".to_owned(),
            draft: true,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params: json!({ "seconds": 4, "aspectRatio": "9:16", "references": [
                "https://cdn.looptake.com/cast/a.png",
                "https://cdn.looptake.com/voice/a.mp3"
            ]}),
        }
        .row(h.now());
        let item = LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(501),
                run_id: run.id,
                model: model.to_owned(),
                tier: "480p".to_owned(),
                seed: Some(42),
                quote_micros: quote,
                reserved_micros: reserved,
                lane: looptake_core::Lane::Metered,
                params: json!({}),
            },
            h.now(),
        );
        let id = item.id;
        h.store.reserve_usage(
            team(),
            &looptake_db::usage::NewUsage::new(
                Uuid::from_u128(502),
                looptake_core::UsageKind::Lab,
                looptake_core::Lane::Metered,
                reserved,
                Some(id),
                looptake_db::lab::ITEM_REF_KIND,
            ),
        );
        h.store.seed_lab_item(team(), LabJob { run, item });
        id
    }

    fn lab_job(id: Uuid) -> Job {
        job(
            JobKind::LabItem,
            Some(team()),
            json!({
                "labItemId": id,
                "release": { "kind": "lab_item", "refId": id },
            }),
        )
    }

    #[test]
    fn the_cost_is_the_receipt_or_the_quote_when_none_came() {
        assert_eq!(cost_of(Some(0.4112), 616_800), 411_200);
        assert_eq!(
            cost_of(None, 37_000),
            37_000,
            "no receipt settles at the quote"
        );
        assert_eq!(
            cost_of(Some(9.0), 37_000),
            9_000_000,
            "a receipt above the hold is recorded"
        );
        assert_eq!(cost_of(Some(0.0), 32_000), 0);
    }

    #[test]
    fn the_request_repeats_the_run_at_the_items_tier_and_seed() {
        let h = Harness::new();
        let id = seed(&h, MODEL, LabKind::Video, 412_000, 412_000);
        let row = h.store.lab_item_row(id).expect("seeded");
        let run = NewLabRun {
            id: row.run_id,
            workspace_id: workspace(),
            kind: LabKind::Video,
            prompt: "p".to_owned(),
            draft: true,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params: json!({ "seconds": 4, "references": [
                "https://cdn.looptake.com/a.png",
                "https://cdn.looptake.com/v.mp3?x=1",
                "https://cdn.looptake.com/c.mp4"
            ]}),
        }
        .row(h.now());
        let request = request_for(&run, &row);
        assert_eq!(request.tier.as_deref(), Some("480p"));
        assert_eq!(request.seed, Some(42));
        assert_eq!(request.seconds, Some(4));
        let kinds: Vec<ReferenceKind> = request.references.iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            [
                ReferenceKind::Image,
                ReferenceKind::Audio,
                ReferenceKind::Video
            ]
        );
    }

    #[tokio::test]
    async fn a_clip_is_stored_billed_at_the_receipt_and_announced() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.25));
        let id = seed(&h, MODEL, LabKind::Video, 412_000, 412_000);
        let result = run(&h.context, &lab_job(id))
            .await
            .expect("the clip is made");
        // A $0.25 receipt against a $0.412 hold.
        assert_eq!(result["costMicros"], 250_000);
        assert_eq!(result["releasedMicros"], 162_000);

        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Succeeded);
        assert_eq!(row.cost_micros, Some(250_000));
        assert_eq!(row.provider_usd, Some(0.25));
        assert!(row.provider_job_id.is_some(), "saved before the first poll");
        let url = row.outputs[0]["url"].as_str().expect("a url");
        assert!(!url.contains("openrouter"), "never a provider URL: {url}");
        assert_eq!(row.outputs[0]["kind"], "video");
        assert_eq!(
            h.store.settlements().get(&(id, "lab_item".to_owned())),
            Some(&-162_000),
            "the rest of the reservation came back against the item"
        );
        let sent = h.lab.requests();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].seed, Some(42));
    }

    #[tokio::test]
    async fn only_a_free_teams_take_carries_the_mark() {
        use crate::harness::Billing;
        for billing in Billing::ALL {
            let h = Harness::new();
            h.bill(billing);
            let id = seed(&h, "openai/gpt-image-2", LabKind::Image, 32, 48);
            run(&h.context, &lab_job(id))
                .await
                .expect("the image is made");
            let marked = h
                .clipper
                .steps()
                .iter()
                .any(|step| step.starts_with("mark "));
            assert_eq!(marked, billing == Billing::Free, "{billing:?}");
        }
    }

    #[tokio::test]
    async fn a_refused_clip_fails_the_item_and_leaves_the_refund_to_the_runtime() {
        let h = Harness::new();
        h.lab.fail_jobs("content policy");
        let id = seed(&h, MODEL, LabKind::Video, 412_000, 412_000);
        let error = run(&h.context, &lab_job(id)).await.expect_err("refused");
        assert!(!error.is_retriable(), "{error}");
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Failed);
        assert!(
            row.error
                .as_deref()
                .is_some_and(|e| e.contains("content policy"))
        );
        let hint = crate::jobs::ReleaseHint::from_payload(&lab_job(id).payload).expect("a hint");
        assert_eq!(hint.subject(), Some(UsageSubject::LabItem));
    }

    #[tokio::test]
    async fn an_image_is_billed_per_receipt_and_stored_as_an_image() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.0126));
        let id = seed(&h, "openai/gpt-image-2", LabKind::Image, 32, 48);
        let result = run(&h.context, &lab_job(id))
            .await
            .expect("the image is made");
        assert!(
            result["costMicros"]
                .as_i64()
                .is_some_and(|micros| micros > 0)
        );
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "image");
        assert!(row.provider_job_id.is_none(), "images are synchronous");
    }

    /// Three items of one run for one team, oldest first.
    fn seed_four(h: &Harness) -> [Uuid; 4] {
        let run = NewLabRun {
            id: Uuid::from_u128(600),
            workspace_id: workspace(),
            kind: LabKind::Video,
            prompt: "A fox skateboards through a night market.".to_owned(),
            draft: true,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params: json!({ "seconds": 4 }),
        }
        .row(h.now());
        let mut ids = [Uuid::nil(); 4];
        for (index, model) in [
            MODEL,
            "bytedance/seedance-2.0",
            "bytedance/seedance-2.0-fast",
            "bytedance/seedance-2.0-mini",
        ]
        .into_iter()
        .enumerate()
        {
            let item = LabItem::queued(
                &NewLabItem {
                    id: Uuid::from_u128(601 + index as u128),
                    run_id: run.id,
                    model: model.to_owned(),
                    tier: "480p".to_owned(),
                    seed: Some(7),
                    quote_micros: 100,
                    reserved_micros: 100,
                    lane: looptake_core::Lane::Metered,
                    params: json!({}),
                },
                h.now(),
            );
            ids[index] = item.id;
            h.store.seed_lab_item(
                team(),
                LabJob {
                    run: run.clone(),
                    item,
                },
            );
        }
        ids
    }

    fn running(h: &Harness, id: Uuid) {
        h.store.with_lab_item_mut(id, |item| {
            item.status = ItemStatus::Running;
            item.provider_job_id = Some(format!("gen-vid-held-{id}"));
        });
    }

    #[test]
    fn own_keys_leave_a_plan_alone_but_count_with_billing_off_and_on_free() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .expect("an instant")
            .to_utc();
        let plus = looptake_core::Subscription {
            plan: looptake_core::PlanId::Plus,
            interval: looptake_core::Interval::Monthly,
            seats: 1,
            status: looptake_core::SubscriptionStatus::Active,
            source: looptake_core::Source::Grant,
            started_at: now,
            period_start: now,
            period_end: now + chrono::TimeDelta::days(30),
            budget_override: None,
            parallel_jobs_override: None,
        };
        let allowance = |mode, subscription: Option<&looptake_core::Subscription>| {
            looptake_core::Allowance::of(mode, subscription, now, now)
        };
        let item = LabItem::queued(
            &looptake_db::lab::NewLabItem {
                id: Uuid::from_u128(1),
                run_id: Uuid::from_u128(2),
                model: "bytedance/seedance-2.5".to_owned(),
                tier: "720p".to_owned(),
                seed: None,
                quote_micros: 100,
                reserved_micros: 150,
                lane: looptake_core::Lane::Metered,
                params: json!({}),
            },
            now,
        );
        assert!(on_own_keys(
            &allowance(looptake_core::BillingMode::Plans, Some(&plus)),
            &item
        ));
        assert!(
            !on_own_keys(&allowance(looptake_core::BillingMode::Plans, None), &item),
            "Free has no own keys, so the job counts"
        );
        assert!(
            !on_own_keys(&allowance(looptake_core::BillingMode::Off, None), &item),
            "with billing off every job counts, for the spend caps"
        );
    }

    #[tokio::test]
    async fn a_fourth_item_waits_for_a_slot_without_spending_an_attempt() {
        // A plan with three jobs at once.
        let h = Harness::new();
        h.store.seed_team(team(), h.now());
        h.store.set_subscription(
            team(),
            looptake_core::Subscription {
                plan: looptake_core::PlanId::Plus,
                interval: looptake_core::Interval::Monthly,
                seats: 1,
                status: looptake_core::SubscriptionStatus::Active,
                source: looptake_core::Source::Grant,
                started_at: h.now(),
                period_start: h.now(),
                period_end: h.now() + chrono::TimeDelta::days(30),
                budget_override: None,
                parallel_jobs_override: Some(3),
            },
        );
        let [first, second, third_running, third] = seed_four(&h);
        // Three are on the provider: every slot is taken.
        running(&h, first);
        running(&h, second);
        running(&h, third_running);

        let waited = run(&h.context, &lab_job(third))
            .await
            .expect("a wait is not a failure");
        assert_eq!(waited["waiting"], true);
        assert_eq!(h.lab.submitted(), 0, "nothing reached the provider");
        assert_eq!(
            h.store.lab_item_row(third).map(|row| row.status),
            Some(ItemStatus::Queued)
        );
        let next = h
            .store
            .enqueued_of("lab.item")
            .into_iter()
            .find(|queued| queued.payload["waits"] == 1)
            .expect("the next try is queued");
        assert_eq!(next.payload["labItemId"], json!(third));
        assert_eq!(
            next.payload["release"]["refId"],
            json!(third),
            "the release travels with it"
        );
        assert_eq!(
            next.dedupe_key.as_deref(),
            Some(format!("lab.item:{third}:wait:1").as_str())
        );
        assert!(next.run_at >= h.now() + slot_wait(0));

        // One of the three finishes: the next try starts the fourth.
        h.store.with_lab_item_mut(first, |item| {
            item.status = ItemStatus::Succeeded;
        });
        let started = run(&h.context, &lab_job(third)).await.expect("it runs");
        assert_eq!(started["labItemId"], json!(third));
        assert_eq!(
            h.store.lab_item_row(third).map(|row| row.status),
            Some(ItemStatus::Succeeded)
        );
    }

    #[tokio::test]
    async fn items_start_in_creation_order() {
        // One slot free, but the second item is older than the third: the third waits.
        let h = Harness::new();
        h.store.seed_team(team(), h.now());
        let [first, second, third, fourth] = seed_four(&h);
        running(&h, first);
        running(&h, fourth);
        let waited = run(&h.context, &lab_job(third)).await.expect("a wait");
        assert_eq!(waited["waiting"], true, "the second item goes first");
        let started = run(&h.context, &lab_job(second))
            .await
            .expect("the second runs");
        assert_eq!(started["labItemId"], json!(second));
    }

    #[test]
    fn the_wait_grows_and_stops_growing() {
        assert_eq!(slot_wait(0).num_seconds(), 5);
        assert_eq!(slot_wait(3).num_seconds(), 8);
        assert_eq!(slot_wait(400).num_seconds(), 30);
    }

    #[tokio::test]
    async fn a_finished_item_is_not_run_twice() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.25));
        let id = seed(&h, MODEL, LabKind::Video, 412_000, 412_000);
        run(&h.context, &lab_job(id)).await.expect("first");
        let again = run(&h.context, &lab_job(id))
            .await
            .expect_err("already done");
        assert!(again.completes_job(), "{again}");
        assert_eq!(h.lab.submitted(), 1, "one provider job, one charge");
        assert_eq!(h.store.settlements().len(), 1, "one settlement, made once");
    }
}
