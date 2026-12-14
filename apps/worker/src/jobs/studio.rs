//! Run a Studio format against the video provider and record what it produced.
//!
//! Usage is reserved when the row is written, so every terminal path must release it; the runtime
//! does that from the payload's `refund` block, which also covers a worker killed before this runs.
//! The provider job id is saved before polling, so a retry polls instead of paying again.
//! [`spec_for`] picks the format from the request body's shape (script first; see there).

use bytes::Bytes;
use looptake_core::{ContentId, Ratio, RenderStatus};
use looptake_db::content::MediaAsset;
use looptake_db::jobs::Job;
use looptake_providers::{ProviderError, ProviderJobId, VideoJobSpec, VideoOutput};
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{ReadyRender, RenderClaim};

/// The default length of a Studio render when the caller named none, in seconds.
pub const DEFAULT_DURATION_S: u32 = 15;

/// What a studio job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioPayload {
    /// The content row this fills.
    pub content_id: ContentId,
    /// The `studio_renders` row carrying the request.
    pub studio_render_id: Uuid,
}

/// Run one studio render.
///
/// # Errors
///
/// [`WorkerError`]. A provider that refused the content is terminal and refunds; one that
/// throttled us is retriable and the reservation stands.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: StudioPayload = payload(job)?;

    // Start this team's repair sweep if it is not running. Needed here as well as in publish:
    // a Studio customer may never publish, and Studio rows are the ones that hold render usage.
    crate::jobs::reconcile::ensure_scheduled(context, job, team).await;

    let studio = context.content.studio_job(team, input.content_id).await?;
    if studio.id != input.studio_render_id {
        // Terminal: acting on either would charge one customer's reservation against another's
        // request.
        return Err(WorkerError::payload(
            "the studio row and the job name different renders",
        ));
    }

    match context.content.begin_render(team, input.content_id).await? {
        RenderClaim::Proceed => {}
        RenderClaim::AlreadyReady => {
            return Err(WorkerError::skipped("this studio render already finished"));
        }
        RenderClaim::AlreadyFailed => {
            // Re-running would make a video the customer was already refunded for.
            return Err(WorkerError::skipped(
                "this studio render is already recorded as failed",
            ));
        }
    }

    // Re-read after the claim: the claim is on `content` but the provider id is on
    // `studio_renders`, so only a read made now shows whether another attempt already submitted.
    let studio = context.content.studio_job(team, input.content_id).await?;

    let provider = context.video.name();
    // The free UGC tool promises the mark whatever the plan.
    let mark = studio.request["watermark"] == true || super::mark::applies(context, team).await?;
    // A join of the customer's own clips runs no model: the worker cuts it here.
    let made = match spec_for(&studio.kind, &studio.request) {
        Ok(VideoJobSpec::Stitch { clips, .. }) => join(
            context,
            team,
            studio.workspace_id,
            input.content_id,
            &clips,
            mark,
        )
        .await
        .map(|ready| (ready, None)),
        _ => render(context, team, &studio, input.content_id, mark)
            .await
            .map(|(ready, id)| (ready, Some(id))),
    };
    let (ready, job_id) = match made {
        Ok(made) => made,
        Err(error) => {
            if !error.is_retriable() {
                // Recorded on the row so the customer reads why; the runtime releases the usage.
                context
                    .content
                    .settle_studio(
                        team,
                        input.content_id,
                        RenderStatus::Failed,
                        Some(&error.to_string()),
                    )
                    .await?;
            }
            return Err(error);
        }
    };
    context
        .content
        .finish_render(team, input.content_id, &ready)
        .await?;
    context
        .content
        .settle_studio(team, input.content_id, RenderStatus::Ready, None)
        .await?;

    // The same `content.ready` event the deck renderer emits.
    super::webhook::emit(
        context,
        team,
        studio.workspace_id,
        "content.ready",
        input.content_id.as_uuid(),
        serde_json::json!({
            "contentId": input.content_id,
            "workspaceId": studio.workspace_id,
            "outputUrl": ready.output_url,
            "thumbnailUrl": ready.thumbnail_url,
            "durationMs": ready.duration_ms,
            "studioKind": studio.kind,
        }),
    )
    .await;

    Ok(serde_json::json!({
        "contentId": input.content_id,
        "studioRenderId": studio.id,
        "provider": provider,
        "providerJobId": job_id.as_ref().map(ProviderJobId::as_str),
        "outputUrl": ready.output_url,
        "durationMs": ready.duration_ms,
    }))
}

/// Run the format on the video provider: submit (unless a retry already did), poll, and take
/// every output into our bucket.
async fn render(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    studio: &crate::ports::StudioJob,
    content_id: ContentId,
    mark: bool,
) -> WorkerResult<(ReadyRender, ProviderJobId)> {
    // Re-submitting would be a second charge at the provider for one ledger debit.
    let job_id = if let Some(existing) = studio.provider_job_id.as_deref() {
        ProviderJobId::new(existing)
    } else {
        let voice = context
            .brand_kits
            .brand_kit(team, studio.workspace_id)
            .await?
            .and_then(|kit| kit.voice_id);
        let spec = spec_with_voice(&studio.kind, &studio.request, voice.as_deref())?;
        spec.validate()?;
        let id = context.video.submit(&spec).await?;
        context
            .content
            .record_studio_submission(team, content_id, context.video.name(), id.as_str())
            .await?;
        id
    };
    let outputs = poll_until_terminal(context, &job_id).await?;
    // Before `finish_render`: `ready` means the download endpoint has an object of ours to sign.
    // A failure here leaves the row `rendering`, where the refund path can act on it.
    let ready = rehost(
        context,
        team,
        studio.workspace_id,
        content_id,
        &outputs,
        mark,
    )
    .await?;
    Ok((ready, job_id))
}

/// Play the customer's clips one after another, in our bucket.
async fn join(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    workspace_id: looptake_core::WorkspaceId,
    content_id: ContentId,
    clips: &[String],
    mark: bool,
) -> WorkerResult<ReadyRender> {
    use looptake_render::clip_tools::EditSource;

    let scratch = super::lab_audio::Scratch::new(context).await?;
    let mut fetched = Vec::with_capacity(clips.len());
    for (index, url) in clips.iter().enumerate() {
        fetched.push(
            super::lab_tools::fetch_clip(context, &scratch, url, &format!("clip-{index}")).await?,
        );
    }
    let sources: Vec<EditSource<'_>> = fetched
        .iter()
        .map(|(path, info)| EditSource::whole(path, *info))
        .collect();
    let output = scratch.path("joined.mp4");
    let edit = looptake_core::clip_tools::ClipEdit::Join {
        clips: clips.to_vec(),
        track: None,
        on_beat: false,
    };
    context
        .clipper
        .edit(&edit, &sources, None, &output)
        .await
        .map_err(super::lab_audio::clip_error)?;
    let bytes = super::lab_audio::read(&output).await?;
    let media_type = looptake_providers::MediaType::sniff(&bytes)
        .ok_or_else(|| WorkerError::payload("the joined clip is not a format we store"))?;
    let mut budget = MAX_REHOST_BYTES;
    let stored = store_fetched(
        context,
        team,
        workspace_id,
        content_id,
        looptake_providers::video::VideoOutputKind::Video,
        None,
        looptake_providers::FetchedMedia {
            url: String::new(),
            media_type,
            bytes,
        },
        &mut budget,
        mark,
    )
    .await?;
    Ok(ReadyRender {
        output_url: stored.asset.url.clone(),
        thumbnail_url: None,
        storage_key: stored.key.to_path(),
        duration_ms: stored
            .asset
            .duration_ms
            .and_then(|ms| i32::try_from(ms).ok()),
        media: vec![stored.asset],
        at: context.now(),
    })
}

/// Poll the provider until the job is terminal, or until the poll budget runs out.
///
/// The budget exists because polling holds a lease. A provider still rendering after the budget is
/// not stuck; the job id is on the row, so the retry resumes from it.
async fn poll_until_terminal(
    context: &WorkerContext,
    id: &ProviderJobId,
) -> WorkerResult<Vec<VideoOutput>> {
    let mut polls = 0_u32;
    loop {
        if polls >= context.config.publish_poll_limit() {
            return Err(WorkerError::deferred(
                format!("{} is still rendering this job", context.video.name()),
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

        let state = context.video.poll(id).await?;
        if state.is_terminal() {
            // `into_outputs` turns a failed provider job into a terminal `ProviderError` (and so a
            // refund).
            return Ok(state.into_outputs()?);
        }
    }
}

/// The most bytes one studio render pulls back from the provider, across every output.
///
/// Per-object limits are enforced in the fetcher. This reuses the post ingest's total budget,
/// which is larger than any studio output set.
const MAX_REHOST_BYTES: u64 = super::media::MAX_INGEST_TOTAL_BYTES;

/// What the content row records for a finished studio job, with every file in our own bucket.
///
/// Vendor URLs expire, and the download endpoint needs a `ready` row with a `storage_key`, so every
/// output is copied into our bucket before the row goes `ready`.
///
/// A retriable failure reruns the job (objects are content-addressed, so reruns overwrite). A
/// terminal failure on the video fails the render and refunds. A terminal failure on any other
/// output only drops that output from the row with a warning. With `mark`, every picture carries
/// the "Made with Looptake" mark.
async fn rehost(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    workspace_id: looptake_core::WorkspaceId,
    content_id: ContentId,
    outputs: &[VideoOutput],
    mark: bool,
) -> WorkerResult<ReadyRender> {
    use looptake_providers::video::VideoOutputKind;

    if !outputs
        .iter()
        .any(|output| output.kind == VideoOutputKind::Video)
    {
        return Err(WorkerError::Provider(ProviderError::Malformed {
            provider: "video",
            detail: "a finished studio job returned no video".to_owned(),
        }));
    }

    let mut budget = MAX_REHOST_BYTES;
    let mut media = Vec::with_capacity(outputs.len());
    let mut primary: Option<(StorageKey, String, Option<u32>)> = None;
    let mut thumbnail_url = None;

    for output in outputs {
        let is_video = output.kind == VideoOutputKind::Video;
        let stored = match store_output(
            context,
            team,
            workspace_id,
            content_id,
            output,
            &mut budget,
            mark,
        )
        .await
        {
            Ok(stored) => stored,
            Err(error) if is_video || error.is_retriable() => return Err(error),
            Err(error) => {
                // Reported, not raised: the customer keeps the video.
                tracing::warn!(
                    content = %content_id,
                    kind = ?output.kind,
                    %error,
                    "a studio output could not be taken into our bucket and is not on the row"
                );
                continue;
            }
        };
        if is_video && primary.is_none() {
            // `store_output` already measured the length and fell back to the provider's figure.
            primary = Some((
                stored.key.clone(),
                stored.asset.url.clone(),
                stored.asset.duration_ms,
            ));
        }
        if output.kind == VideoOutputKind::Thumbnail && thumbnail_url.is_none() {
            thumbnail_url = Some(stored.asset.url.clone());
        }
        media.push(stored.asset);
    }

    let (key, output_url, duration_ms) = primary.ok_or_else(|| {
        // Unreachable: video failures return above. An error, not `expect`, because this crate has
        // none.
        WorkerError::payload("a studio render stored no video")
    })?;

    Ok(ReadyRender {
        media,
        output_url,
        thumbnail_url,
        storage_key: key.to_path(),
        duration_ms: duration_ms.and_then(|ms| i32::try_from(ms).ok()),
        at: context.now(),
    })
}

/// One provider output, fetched through the guard, measured, and put in the bucket.
struct StoredOutput {
    asset: MediaAsset,
    key: StorageKey,
}

/// Fetch one output, check it is what the provider said it was, and store it.
///
/// The declared kind decides the object class and is checked against the sniffed bytes, so a
/// provider bug is caught here, not at platform upload.
async fn store_output(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    workspace_id: looptake_core::WorkspaceId,
    content_id: ContentId,
    output: &VideoOutput,
    budget: &mut u64,
    mark: bool,
) -> WorkerResult<StoredOutput> {
    // A provider whose output URLs need our key downloads them itself.
    let fetched = match context.video.fetch_output(&output.url).await? {
        Some(bytes) => looptake_providers::FetchedMedia {
            url: output.url.clone(),
            media_type: looptake_providers::MediaType::sniff(&bytes).ok_or_else(|| {
                WorkerError::payload("the provider's output is not a format we store")
            })?,
            bytes,
        },
        None => context.remote_media.fetch(&output.url).await?,
    };
    store_fetched(
        context,
        team,
        workspace_id,
        content_id,
        output.kind,
        output.duration_ms,
        fetched,
        budget,
        mark,
    )
    .await
}

/// Check fetched media is what it was said to be, and store it, with the mark on a picture when
/// `mark`.
async fn store_fetched(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    workspace_id: looptake_core::WorkspaceId,
    content_id: ContentId,
    kind: looptake_providers::video::VideoOutputKind,
    reported_ms: Option<u32>,
    fetched: looptake_providers::FetchedMedia,
    budget: &mut u64,
    mark: bool,
) -> WorkerResult<StoredOutput> {
    use looptake_providers::video::VideoOutputKind;

    let bytes = u64::try_from(fetched.bytes.len()).unwrap_or(u64::MAX);
    if bytes > *budget {
        return Err(WorkerError::payload(format!(
            "this render's outputs are larger in total than the {MAX_REHOST_BYTES}-byte budget"
        )));
    }
    *budget -= bytes;

    let (object_kind, asset_kind, wants_video) = match kind {
        VideoOutputKind::Video => (ObjectKind::Render, "video", true),
        VideoOutputKind::Thumbnail => (ObjectKind::Thumbnail, "image", false),
        // `Voice`, not `Render`: an audio track is the voice-over. No adapter returns audio yet,
        // and `MediaType` has no audio container, so today an audio output is refused and dropped
        // with a warning.
        VideoOutputKind::Audio => (ObjectKind::Voice, "audio", false),
    };
    if fetched.media_type.is_video() != wants_video {
        return Err(WorkerError::payload(format!(
            "the provider's {} output is not {}",
            asset_kind,
            if wants_video { "a video" } else { "an image" }
        )));
    }

    let fetched = if mark && kind != VideoOutputKind::Audio {
        let bytes = super::mark::stamp(context, fetched.bytes).await?;
        let media_type = looptake_providers::MediaType::sniff(&bytes)
            .ok_or_else(|| WorkerError::payload("the marked output is not a format we store"))?;
        looptake_providers::FetchedMedia {
            media_type,
            bytes,
            ..fetched
        }
    } else {
        fetched
    };

    // Named by the hash of its bytes, so a reclaimed job overwrites rather than duplicates.
    let digest = Sha256::digest(&fetched.bytes);
    let filename = format!("{}.{}", super::hex(&digest), fetched.media_type.extension());
    let key = StorageKey::new(
        team,
        workspace_id,
        object_kind,
        content_id.as_uuid(),
        &filename,
    )?;
    let options = PutOptions::for_key(&key).with_content_type(fetched.media_type.content_type())?;
    let shape = crate::probe::probe(&fetched.bytes);
    context
        .objects
        .put(&key, Bytes::clone(&fetched.bytes), &options)
        .await?;
    let url = super::render::reachable_url(context, &key).await?;

    Ok(StoredOutput {
        asset: MediaAsset {
            kind: asset_kind.to_owned(),
            url,
            // Measured from the object, not taken from the request.
            width: shape.width,
            height: shape.height,
            duration_ms: shape.duration_ms.or(reported_ms),
            frame_ms: None,
        },
        key,
    })
}

/// Read the caller's own body into the job the provider takes.
///
/// # Errors
///
/// [`WorkerError::Payload`] when the body names no media and no script. Terminal: the same bytes
/// are just as unusable on the next attempt.
pub fn spec_for(kind: &str, request: &serde_json::Value) -> WorkerResult<VideoJobSpec> {
    spec_with_voice(kind, request, None)
}

/// [`spec_for`], with the workspace brand kit's voice as the fallback.
pub fn spec_with_voice(
    kind: &str,
    request: &serde_json::Value,
    brand_voice: Option<&str>,
) -> WorkerResult<VideoJobSpec> {
    let text = |field: &str| {
        request
            .get(field)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    };
    // `videoDuration` is `clone-video`'s published name for the length; read both names.
    let duration_s = ["duration", "videoDuration"]
        .into_iter()
        .find_map(|field| request.get(field).and_then(serde_json::Value::as_u64))
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(DEFAULT_DURATION_S);

    // A driving video plus a face is a motion clone, whatever the endpoint called itself.
    let driving = text("videoUrl").or_else(|| text("demoVideoUrl"));
    let face = text("characterImageUrl")
        .or_else(|| text("imageUrl"))
        .or_else(|| text("avatarImageUrl"))
        .or_else(|| text("presenterImage"))
        .or_else(|| text("spokespersonImage"))
        .or_else(|| text("avatarImage"));
    // What goes behind the presenter: a screenshot, demo footage or a product shot. The provider
    // composites any of them, and `VideoJobSpec` has one slot for it.
    let background = text("appScreenshot")
        .or_else(|| text("demoVideoUrl"))
        .or_else(|| text("productImage"));

    // The script is tested before the motion clone: a script decides the format, and a face plus a
    // video only decides it when there is no script (else `talking-head-green-screen` loses its
    // script).
    if let Some(script) = text("script") {
        return Ok(match face {
            Some(image_url) => VideoJobSpec::TalkingHead {
                image_url,
                script,
                // The request's voice wins, then the workspace brand kit's.
                voice_id: text("voiceId")
                    .or_else(|| brand_voice.map(str::to_owned))
                    .unwrap_or_else(|| "default".to_owned()),
                language: text("language").unwrap_or_else(|| "en".to_owned()),
                // For example `green-screen-mobile`'s required `appScreenshot`.
                background_url: background,
                duration_s,
            },
            // No portrait: some endpoints send a description (`gender`, `age`, `appearance`)
            // instead, for a presenter the provider generates. A talking head with no image fails
            // validation.
            None => VideoJobSpec::TextToClip {
                prompt: presenter_prompt(&script, request),
                ratio: Ratio::R9x16,
                duration_s,
            },
        });
    }

    if let (Some(driving_video_url), Some(image_url)) = (driving, face) {
        return Ok(VideoJobSpec::MotionClone {
            image_url,
            driving_video_url,
            duration_s,
        });
    }

    // Clips to join, in play order (`hook-demo`). Without this branch both videos would be dropped
    // for a text-to-clip of the optional `caption`.
    let clips: Vec<String> = ["hookVideoUrl", "demoVideoUrl"]
        .into_iter()
        .filter_map(&text)
        .collect();
    if clips.len() >= 2 {
        return Ok(VideoJobSpec::Stitch {
            clips,
            ratio: Ratio::R9x16,
            duration_s,
        });
    }

    if let Some(prompt) = text("prompt").or_else(|| text("caption")) {
        return Ok(VideoJobSpec::TextToClip {
            prompt,
            ratio: Ratio::R9x16,
            duration_s,
        });
    }

    Err(WorkerError::payload(format!(
        "a `{kind}` render carries neither media, a script nor a prompt"
    )))
}

/// The prompt for a presenter the provider has to invent, from the body's own description fields.
///
/// The script first; the attributes only narrow who says it.
fn presenter_prompt(script: &str, request: &serde_json::Value) -> String {
    use std::fmt::Write as _;

    let mut prompt = format!("A presenter to camera saying: {script}");
    for field in ["gender", "age", "ethnicity", "appearance"] {
        // Numbers too: `age` is published as an integer. `null` or objects contribute nothing.
        let value = match request.get(field) {
            Some(serde_json::Value::String(text)) => text.trim().to_owned(),
            Some(number @ serde_json::Value::Number(_)) => number.to_string(),
            _ => String::new(),
        };
        if !value.is_empty() {
            // `write!` into a `String` cannot fail.
            let _ = write!(prompt, ". {field}: {value}");
        }
    }
    prompt
}

#[cfg(test)]
mod tests {
    use looptake_providers::video::VideoOutputKind;

    use super::*;
    use crate::harness::{Harness, content_id, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::memory::content_row;
    use crate::ports::StudioJob;

    fn studio_job_row(h: &Harness, id: Uuid, content: ContentId, request: serde_json::Value) {
        h.store.seed_content(
            team(),
            content_row(
                content,
                workspace(),
                looptake_core::Format::TalkingHead,
                None,
                10,
            ),
        );
        h.store.seed_studio(
            team(),
            StudioJob {
                id,
                content_id: content,
                workspace_id: workspace(),
                kind: "talking_head".to_owned(),
                request,
                status: RenderStatus::Pending,
                provider_job_id: None,
                // The Studio reservation, matching the content row's `10`. `stalled` rebuilds a
                // refund block from this, so zero would make a recovered render unrefundable.
                usage_micros: 10,
            },
        );
    }

    fn run_job(content: ContentId, studio: Uuid) -> Job {
        job(
            JobKind::Studio,
            Some(team()),
            serde_json::json!({ "contentId": content, "studioRenderId": studio }),
        )
    }

    /// An ISO base media header, which is all [`looptake_providers::MediaType::sniff`] reads.
    const MP4: &[u8] = b"\0\0\0\x14ftypisom\0\0\0\0isomiso2";
    /// A JPEG's magic, likewise.
    const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0";

    /// Let the fetcher answer for the provider's own output URLs.
    ///
    /// By suffix, because the fake provider mints these URLs from job ids the tests never see.
    /// Seeded per test so other tests' "unknown URL is `NotFound`" cases still hold.
    fn serve_the_providers_outputs(h: &Harness) {
        h.remote_media.insert_suffix(".mp4", MP4);
        h.remote_media.insert_suffix(".jpg", JPEG);
    }

    #[tokio::test]
    async fn a_submission_that_landed_during_the_claim_is_polled_rather_than_paid_for_twice() {
        // A worker submitted between this attempt's studio-row read and its content-row claim; the
        // id it left must be polled, not submitted again.
        use looptake_providers::VideoProvider as _;

        let h = Harness::new();
        serve_the_providers_outputs(&h);
        let studio = Uuid::from_u128(0x801);
        let content = content_id(9);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "Three numbers decide your reorder point." }),
        );

        let winner = h
            .video
            .submit(&VideoJobSpec::TalkingHead {
                image_url: "https://cdn.example/presenter.jpg".to_owned(),
                script: "Three numbers decide your reorder point.".to_owned(),
                voice_id: "default".to_owned(),
                language: "en".to_owned(),
                background_url: None,
                duration_s: DEFAULT_DURATION_S,
            })
            .await
            .expect("the other worker submitted");
        assert_eq!(h.video.job_count(), 1);
        h.store.submit_between_read_and_claim(winner.as_str());

        let result = run(&h.context, &run_job(content, studio))
            .await
            .expect("the render finishes");

        assert_eq!(
            h.video.job_count(),
            1,
            "one reservation bought two renders at the provider"
        );
        assert_eq!(result["providerJobId"], serde_json::json!(winner.as_str()));
    }

    #[tokio::test]
    async fn a_finished_render_lands_on_the_content_row_with_its_media() {
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        let studio = Uuid::from_u128(0x800);
        let content = content_id(1);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "Three numbers decide your reorder point.", "duration": 12 }),
        );

        let result = run(&h.context, &run_job(content, studio))
            .await
            .expect("the render finishes");
        assert!(
            result["outputUrl"]
                .as_str()
                .is_some_and(|url| !url.is_empty())
        );

        let row = h.store.content_row(content).expect("the content row");
        assert_eq!(row.render_status, RenderStatus::Ready);
        assert!(row.output_url.is_some());
        assert!(
            row.media.iter().any(|asset| asset.kind == "video"),
            "the publisher looks for a video asset: {:?}",
            row.media
        );
        assert_eq!(
            h.store.studio_row(studio).map(|row| row.status),
            Some(RenderStatus::Ready)
        );
    }

    #[tokio::test]
    async fn running_a_studio_render_starts_this_teams_repair_sweep() {
        // Without this bootstrap a Studio-only customer never gets a sweep, and a buried studio job
        // stays `rendering` with usage held. Driven through `run` so the wiring is tested, not
        // only the bootstrap.
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        let studio = Uuid::from_u128(0x8ff);
        let content = content_id(41);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A sweep exists for this team now." }),
        );

        run(&h.context, &run_job(content, studio))
            .await
            .expect("the render finishes");

        let sweeps = h.store.enqueued_of(JobKind::Reconcile.as_str());
        assert_eq!(
            sweeps.len(),
            1,
            "a studio render ran and this team still has no reconciliation: {sweeps:?}"
        );
        assert!(
            sweeps[0]
                .dedupe_key
                .as_deref()
                .is_some_and(|key| key.starts_with("post.reconcile:")),
            "the sweep was queued under a key that cannot collapse a second bootstrap: {:?}",
            sweeps[0].dedupe_key
        );
    }

    /// A finished studio render must have its file in our bucket, not only the provider's URLs, or
    /// the download endpoint answers 409 for ever.
    #[tokio::test]
    async fn a_finished_render_leaves_the_file_in_our_bucket_rather_than_at_the_provider() {
        use looptake_storage::ObjectStore as _;

        let h = Harness::new();
        serve_the_providers_outputs(&h);
        let studio = Uuid::from_u128(0x810);
        let content = content_id(11);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "Three numbers decide your reorder point." }),
        );

        run(&h.context, &run_job(content, studio))
            .await
            .expect("the render finishes");

        let row = h.store.content_row(content).expect("the content row");
        let key = row
            .storage_key
            .clone()
            .expect("a ready row carries the object the download signs");
        let parsed = StorageKey::parse(&key).expect("a key this crate can parse back");
        assert_eq!(parsed.kind(), ObjectKind::Render);
        assert!(
            h.objects.head(&parsed).await.is_ok(),
            "the bytes are not in the bucket"
        );
        for url in row
            .media
            .iter()
            .map(|asset| asset.url.as_str())
            .chain(row.output_url.as_deref())
            .chain(row.thumbnail_url.as_deref())
        {
            assert!(
                !url.contains("fake.looptake.test"),
                "the row still hands the customer the provider's own URL: {url}"
            );
        }
        assert!(
            row.media.iter().any(|asset| asset.kind == "image"),
            "the poster is taken too: {:?}",
            row.media
        );
    }

    /// The deliverable is the video, so failing to take it fails the render.
    #[tokio::test]
    async fn a_video_we_cannot_take_fails_the_render_rather_than_publishing_a_vendor_url() {
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        h.remote_media.fail_suffix(
            ".mp4",
            ProviderError::Blocked {
                url: "the output".to_owned(),
                reason: looptake_providers::BlockReason::PrivateAddress,
            },
        );
        let studio = Uuid::from_u128(0x811);
        let content = content_id(12);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A script." }),
        );

        let error = run(&h.context, &run_job(content, studio))
            .await
            .expect_err("the output could not be taken");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(
            error.releases_usage(),
            "the customer paid for a file they cannot have: {error:?}"
        );
        let row = h.store.content_row(content).expect("the content row");
        assert_ne!(
            row.render_status,
            RenderStatus::Ready,
            "a row with no object of ours must never say ready"
        );
        assert_eq!(
            h.store.studio_row(studio).map(|row| row.status),
            Some(RenderStatus::Failed),
            "the customer reads why off the studio row"
        );
    }

    /// A poster is not worth a video the customer has already paid for.
    #[tokio::test]
    async fn a_poster_we_cannot_take_does_not_cost_the_customer_the_video() {
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        h.remote_media.fail_suffix(
            ".jpg",
            ProviderError::UnsupportedMedia {
                provider: "media",
                url: "the poster".to_owned(),
                found: "an unrecognised format",
            },
        );
        let studio = Uuid::from_u128(0x812);
        let content = content_id(13);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A script." }),
        );

        run(&h.context, &run_job(content, studio))
            .await
            .expect("the video is still the deliverable");

        let row = h.store.content_row(content).expect("the content row");
        assert_eq!(row.render_status, RenderStatus::Ready);
        assert!(row.storage_key.is_some());
        assert_eq!(
            row.thumbnail_url, None,
            "an output we could not take is left off the row rather than published as a vendor URL"
        );
        assert_eq!(row.media.len(), 1, "{:?}", row.media);
    }

    /// A transfer that timed out is the retry budget's business, not the refund path's.
    #[tokio::test]
    async fn a_transfer_that_times_out_is_retried_rather_than_refunded() {
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        h.remote_media.fail_suffix(
            ".mp4",
            ProviderError::Timeout {
                provider: "media",
                timeout: std::time::Duration::from_mins(3),
            },
        );
        let studio = Uuid::from_u128(0x813);
        let content = content_id(14);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A script." }),
        );

        let error = run(&h.context, &run_job(content, studio))
            .await
            .expect_err("the transfer timed out");
        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.studio_row(studio).map(|row| row.status),
            Some(RenderStatus::Rendering),
            "a retriable failure must not settle the render as failed"
        );
    }

    #[tokio::test]
    async fn a_provider_that_refuses_the_content_fails_terminally_so_the_usage_is_released() {
        // Terminal, so the runtime refunds now instead of after an hour of backoff.
        let h = Harness::new();
        let studio = Uuid::from_u128(0x801);
        let content = content_id(2);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A script." }),
        );
        h.video.push_submit_error(ProviderError::ContentRefused {
            provider: "video",
            reason: "the reference image was rejected".to_owned(),
        });

        let error = run(&h.context, &run_job(content, studio))
            .await
            .expect_err("the provider refused");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(error.releases_usage(), "{error:?}");
    }

    #[tokio::test]
    async fn a_reclaimed_render_polls_the_submitted_job_rather_than_submitting_a_second_one() {
        // Re-submitting spends the customer's money a second time at the provider even though the
        // ledger debited once.
        let h = Harness::new();
        serve_the_providers_outputs(&h);
        let studio = Uuid::from_u128(0x802);
        let content = content_id(3);
        studio_job_row(
            &h,
            studio,
            content,
            serde_json::json!({ "script": "A script." }),
        );

        run(&h.context, &run_job(content, studio))
            .await
            .expect("first");
        assert_eq!(h.video.job_count(), 1);

        // The row is `ready`, so a reclaim is skipped; the submission count proves nothing was sent
        // twice.
        let error = run(&h.context, &run_job(content, studio))
            .await
            .expect_err("already finished");
        assert!(error.completes_job(), "{error:?}");
        assert_eq!(h.video.job_count(), 1, "a second job was submitted");
    }

    #[test]
    fn a_body_with_a_driving_video_and_a_face_is_a_motion_clone() {
        // Character swap and clone video, which are two endpoints with one shape.
        let spec = spec_for(
            "character_swap",
            &serde_json::json!({
                "videoUrl": "https://cdn.example/source.mp4",
                "characterImageUrl": "https://cdn.example/face.jpg"
            }),
        )
        .expect("a spec");
        assert_eq!(spec.kind(), "motion_clone");
        assert_eq!(spec.duration_s(), DEFAULT_DURATION_S);
    }

    #[test]
    fn a_body_with_a_script_and_a_portrait_is_a_talking_head() {
        let spec = spec_for(
            "talking_head",
            &serde_json::json!({
                "script": "Hello.",
                "avatarImageUrl": "https://cdn.example/face.jpg",
                "duration": 20
            }),
        )
        .expect("a spec");
        assert_eq!(spec.kind(), "talking_head");
        assert_eq!(spec.duration_s(), 20);
        assert!(spec.validate().is_ok(), "{spec:?}");
    }

    #[test]
    fn a_script_with_no_portrait_becomes_a_generated_presenter() {
        // A script with no portrait becomes a generated presenter: a talking head with an empty
        // image URL would fail `VideoJobSpec::validate`.
        let spec = spec_for(
            "talking_head",
            &serde_json::json!({ "script": "Hello.", "gender": "female", "age": 34 }),
        )
        .expect("a spec");
        assert_eq!(spec.kind(), "text_to_clip");
        assert!(spec.validate().is_ok(), "{spec:?}");

        // The description must be in the prompt, the only place this variant can carry it.
        let VideoJobSpec::TextToClip { prompt, .. } = &spec else {
            unreachable!("asserted above")
        };
        assert!(prompt.contains("gender: female"), "{prompt}");
        assert!(prompt.contains("age: 34"), "{prompt}");
    }

    #[test]
    fn clone_videos_own_spelling_of_a_length_is_the_length_it_renders() {
        // `clone-video` publishes only `videoDuration`.
        let spec = spec_for(
            "clone_video",
            &serde_json::json!({
                "imageUrl": "https://cdn.example/face.jpg",
                "videoUrl": "https://cdn.example/trend.mp4",
                "videoDuration": 9
            }),
        )
        .expect("a spec");
        assert_eq!(spec.kind(), "motion_clone");
        assert_eq!(spec.duration_s(), 9);

        // `duration` wins when both are sent: it is the name the other endpoints document.
        let spec = spec_for(
            "clone_video",
            &serde_json::json!({
                "imageUrl": "https://cdn.example/face.jpg",
                "videoUrl": "https://cdn.example/trend.mp4",
                "duration": 12,
                "videoDuration": 9
            }),
        )
        .expect("a spec");
        assert_eq!(spec.duration_s(), 12);
    }

    #[test]
    fn a_spokespersons_product_shot_is_on_screen_rather_than_discarded() {
        // The customer's uploaded product image must be on screen, not dropped.
        let spec = spec_for(
            "product_spokesperson",
            &serde_json::json!({
                "script": "This is the one that fits a pallet.",
                "spokespersonImage": "https://cdn.example/mara.jpg",
                "productImage": "https://cdn.example/crate.png",
            }),
        )
        .expect("a spec");
        assert_eq!(
            spec,
            VideoJobSpec::TalkingHead {
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                script: "This is the one that fits a pallet.".to_owned(),
                voice_id: "default".to_owned(),
                language: "en".to_owned(),
                background_url: Some("https://cdn.example/crate.png".to_owned()),
                duration_s: DEFAULT_DURATION_S,
            }
        );

        // It does not outrank demo footage, which stays behind the presenter.
        let spec = spec_for(
            "talking_head_green_screen",
            &serde_json::json!({
                "script": "Watch the stock drop.",
                "avatarImageUrl": "https://cdn.example/mara.jpg",
                "demoVideoUrl": "https://cdn.example/demo.mp4",
                "productImage": "https://cdn.example/crate.png",
            }),
        )
        .expect("a spec");
        let VideoJobSpec::TalkingHead { background_url, .. } = &spec else {
            panic!("{spec:?}")
        };
        assert_eq!(
            background_url.as_deref(),
            Some("https://cdn.example/demo.mp4")
        );
    }

    #[test]
    fn a_body_with_neither_is_a_terminal_payload_error() {
        // The same bytes are just as unusable on the next attempt.
        let error = spec_for(
            "grid_video",
            &serde_json::json!({ "mentionBusiness": true }),
        )
        .expect_err("nothing to render");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[test]
    fn a_prompt_only_body_generates_a_clip() {
        let spec = spec_for(
            "grid_video",
            &serde_json::json!({ "prompt": "Four product shots" }),
        )
        .expect("a spec");
        assert_eq!(spec.kind(), "text_to_clip");
    }

    #[tokio::test]
    async fn an_output_set_with_no_video_is_a_provider_fault_rather_than_a_ready_row() {
        // A row marked ready with no URL is one the publisher fails on, after the schedule.
        let h = Harness::new();
        let error = rehost(
            &h.context,
            team(),
            workspace(),
            content_id(41),
            &[VideoOutput {
                kind: VideoOutputKind::Thumbnail,
                url: "https://cdn.example/poster.png".to_owned(),
                duration_ms: None,
            }],
            false,
        )
        .await
        .expect_err("no video");
        assert!(matches!(error, WorkerError::Provider(_)), "{error:?}");
    }
}
