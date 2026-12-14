//! Turn a content row's deck into a video, put it in the bucket, and record it.
//!
//! A render is a pure function of its deck and is stored under the deck's content hash, so a
//! reclaimed render safely overwrites the same key ([`RenderClaim::Proceed`]). `AlreadyReady` and
//! `AlreadyFailed` skip: repeating would be free work or a free render after a refund.
//! Missing assets become `warnings`, not failures. The encoder is a trait so tests run without
//! `ffmpeg`.

use bytes::Bytes;
use looptake_core::{ContentId, Deck, PostId, RenderStatus};
use looptake_db::content::MediaAsset;
use looptake_db::jobs::{Job, NewJob};
use looptake_render::{RenderAssets, RenderOutput, render_deck};
use looptake_storage::{ObjectKind, PutOptions, StorageKey, Ttl};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, payload, team};
use crate::ports::{ReadyRender, RenderClaim};

/// What a render job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPayload {
    /// The content row to render.
    pub content_id: ContentId,
    /// The post waiting on this render, when one is. A deck-based `POST /posts` answers `202`,
    /// so this job hands off to the publisher once the video exists.
    #[serde(default)]
    pub post_id: Option<PostId>,
    /// When that post is due; becomes the publish job's `run_at`. Absent for an `asap` post.
    /// Queuing a scheduled publish for now would spend retry attempts on deferrals.
    #[serde(default)]
    pub publish_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Render at a percentage of native resolution. 100 is a delivery render.
    #[serde(default = "full_scale")]
    pub scale_percent: u32,
    /// Whether the publish this render hands off to may reach a platform. Set by `apps/api` for
    /// an `lt_test_` key and carried through, since the credential is gone by publish time.
    /// Absent means `false`.
    #[serde(default)]
    pub sandbox: bool,
    /// TikTok's interaction switches, carried to the publish this render hands off to. Opaque
    /// here.
    #[serde(default)]
    pub tiktok_options: Option<serde_json::Value>,
    /// The plan's largest short side in pixels (720, 1080, 2160). Absent means no cap.
    #[serde(default)]
    pub max_short_side: Option<u32>,
}

/// The short side of a delivery render.
const NATIVE_SHORT_SIDE: u32 = 1080;

/// The scale the plan allows, never above what was asked.
#[must_use]
pub fn plan_scale(asked: u32, max_short_side: Option<u32>) -> u32 {
    match max_short_side {
        Some(side) if side < NATIVE_SHORT_SIDE => asked.min(side * 100 / NATIVE_SHORT_SIDE).max(1),
        _ => asked,
    }
}

const fn full_scale() -> u32 {
    100
}

/// Render one content row.
///
/// # Errors
///
/// [`WorkerError`]. A deck that does not validate is terminal; a bucket that will not answer is
/// retriable.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: RenderPayload = payload(job)?;

    let content = context.content.load(team, input.content_id).await?;
    // Read before the claim, so a failed read leaves nothing half-started.
    let kit = context
        .brand_kits
        .brand_kit(team, content.workspace_id)
        .await?;
    match context.content.begin_render(team, input.content_id).await? {
        RenderClaim::Proceed => {}
        RenderClaim::AlreadyReady => {
            return Err(WorkerError::skipped("this content is already rendered"));
        }
        RenderClaim::AlreadyFailed => {
            return Err(WorkerError::skipped(
                "this content is already recorded as failed",
            ));
        }
    }

    let Some(mut deck) = content.deck.clone() else {
        // A Studio row has no deck until its provider returns media, so a render job for one is a
        // sequencing bug; waiting would hold a lease.
        return Err(WorkerError::payload(
            "the content row has no deck to render",
        ));
    };

    if let Some(kit) = &kit {
        kit.apply(&mut deck);
    }
    let scale = plan_scale(input.scale_percent, input.max_short_side);
    let mark = super::mark::applies(context, team).await?;
    let output = encode(context, &deck, scale, mark).await?;
    let stored = store(context, team, &content, &output).await?;

    context
        .content
        .finish_render(team, input.content_id, &stored)
        .await?;

    // The hand-off. Enqueued after the row is `ready` so a publisher that claims instantly finds a
    // video rather than a row still being written.
    let mut queued_publish = false;
    if let Some(post_id) = input.post_id {
        context
            .posts
            .set_post_render_status(team, post_id, RenderStatus::Ready, None)
            .await?;
        enqueue_publish(
            context,
            job,
            post_id,
            input.publish_at,
            input.sandbox,
            input.tiktok_options.clone(),
        )
        .await?;
        queued_publish = true;
    }

    // `content.ready`, after `finish_render`, so a handler that fetches `GET /content/{id}` finds
    // the video. Best effort: see `webhook::emit`.
    super::webhook::emit(
        context,
        team,
        content.workspace_id,
        "content.ready",
        input.content_id.as_uuid(),
        serde_json::json!({
            "contentId": input.content_id,
            "workspaceId": content.workspace_id,
            "outputUrl": stored.output_url,
            "thumbnailUrl": stored.thumbnail_url,
            "durationMs": stored.duration_ms,
            "postId": input.post_id,
        }),
    )
    .await;

    Ok(serde_json::json!({
        "contentId": input.content_id,
        "contentHash": output.content_hash,
        "outputUrl": stored.output_url,
        "durationMs": stored.duration_ms,
        "warnings": output.warnings,
        "queuedPublish": queued_publish,
    }))
}

/// Draw every frame and encode them, with the "Made with Looptake" mark when `mark`.
async fn encode(
    context: &WorkerContext,
    deck: &Deck,
    scale_percent: u32,
    mark: bool,
) -> WorkerResult<RenderOutput> {
    let assets = RenderAssets::new(context.fonts.as_ref(), context.media.as_ref())
        .with_footage(context.footage.as_ref())
        .at_scale(scale_percent)
        .marked(mark);
    let output = render_deck(deck, &assets, context.encoder.as_ref()).await?;
    if !output.warnings.is_empty() {
        // Warnings rather than a failure: see the module docs.
        tracing::warn!(
            content_hash = %output.content_hash,
            warnings = ?output.warnings,
            "the render completed with warnings"
        );
    }
    Ok(output)
}

/// Put the video and its poster in the bucket and describe what was written.
pub(crate) async fn store(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    content: &looptake_db::content::Content,
    output: &RenderOutput,
) -> WorkerResult<ReadyRender> {
    let video_key = StorageKey::new(
        team,
        content.workspace_id,
        ObjectKind::Render,
        content.id.as_uuid(),
        &format!(
            "{}.{}",
            output.stem(),
            extension_for(output.video.content_type)
        ),
    )?;
    let poster_key = poster_key(&video_key)?;

    let video_options =
        PutOptions::for_key(&video_key).with_content_type(output.video.content_type)?;
    context
        .objects
        .put(
            &video_key,
            Bytes::from(output.video.bytes.clone()),
            &video_options,
        )
        .await?;
    context
        .objects
        .put(
            &poster_key,
            Bytes::from(output.poster.bytes.clone()),
            &PutOptions::for_key(&poster_key),
        )
        .await?;

    let video_url = reachable_url(context, &video_key).await?;
    let poster_url = reachable_url(context, &poster_key).await?;

    Ok(ReadyRender {
        media: vec![
            MediaAsset {
                kind: "video".to_owned(),
                url: video_url.clone(),
                width: Some(output.spec.width),
                height: Some(output.spec.height),
                duration_ms: Some(output.video.duration_ms),
                frame_ms: None,
            },
            MediaAsset {
                kind: "image".to_owned(),
                url: poster_url.clone(),
                width: Some(output.poster.width),
                height: Some(output.poster.height),
                duration_ms: None,
                // Publish sends it as the cover, so the post shows the poster.
                frame_ms: Some(output.poster.at_ms),
            },
        ],
        output_url: video_url,
        thumbnail_url: Some(poster_url),
        storage_key: video_key.to_path(),
        duration_ms: Some(i32::try_from(output.video.duration_ms).unwrap_or(i32::MAX)),
        at: context.now(),
    })
}

/// Where the poster of a stored video is: the same owner and name under
/// [`ObjectKind::Thumbnail`], as a PNG.
///
/// The one place the rule lives. The render and the clip job write posters here, and publish
/// reads one back for a platform that takes its cover as an image after the upload.
pub(crate) fn poster_key(video: &StorageKey) -> WorkerResult<StorageKey> {
    let name = video.filename().as_str();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let workspace = video
        .workspace()
        .ok_or_else(|| WorkerError::payload("a video is stored under a workspace"))?;
    Ok(StorageKey::new(
        video.team(),
        workspace,
        ObjectKind::Thumbnail,
        video.id(),
        &format!("{stem}.png"),
    )?)
}

/// A URL a browser can fetch the object from: the CDN URL when a base is configured, else a
/// presigned `GET`. Shared with [`super::media`].
pub(crate) async fn reachable_url(
    context: &WorkerContext,
    key: &StorageKey,
) -> WorkerResult<String> {
    Ok(reachable_url_and_expiry(context, key).await?.0)
}

/// The same URL, and when it stops working. `None` for a CDN URL; `Some` for the presigned
/// fallback, twelve hours (`Ttl::MAX`) from now. Callers that store the URL (for example
/// `assets.url_expires_at`) need the exact expiry.
pub(crate) async fn reachable_url_and_expiry(
    context: &WorkerContext,
    key: &StorageKey,
) -> WorkerResult<(String, Option<chrono::DateTime<chrono::Utc>>)> {
    if let Some(url) = context.objects.public_url(key) {
        return Ok((url.to_string(), None));
    }
    let presigned = context
        .objects
        .presigned_get(key, Ttl::new(Ttl::MAX))
        .await?;
    let expires_at = presigned.expires_at();
    Ok((presigned.into_url().to_string(), Some(expires_at)))
}

/// Queue the publish that was waiting on this render. Shared with [`super::media`], so both use
/// one `post.publish:<id>` dedupe key.
pub(crate) async fn enqueue_publish(
    context: &WorkerContext,
    job: &Job,
    post_id: PostId,
    at: Option<chrono::DateTime<chrono::Utc>>,
    sandbox: bool,
    tiktok_options: Option<serde_json::Value>,
) -> WorkerResult<()> {
    let mut payload = serde_json::json!({ "postId": post_id });
    if let Some(options) = tiktok_options {
        payload["tiktokOptions"] = options;
    }
    // The second hand-off in the chain a test key starts. Dropping it here would mean a post
    // created with an `lt_test_` key rendered in the sandbox and then published for real.
    if sandbox && let Some(object) = payload.as_object_mut() {
        object.insert("sandbox".to_owned(), serde_json::json!(true));
    }
    let new = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: job.workspace_id,
        kind: JobKind::Publish.as_str().to_owned(),
        payload,
        run_at: at,
        priority: None,
        max_attempts: None,
        // One live publish per post, so a retried render cannot queue a second publisher. The key
        // must match what `apps/api` writes for the same work.
        dedupe_key: Some(format!("post.publish:{post_id}")),
    };
    context.queue.enqueue(job.team_id, &new).await?;
    Ok(())
}

/// The file extension for what the encoder produced, from the content type, because
/// [`NullEncoder`](looptake_render::NullEncoder) produces a JSON manifest, not an MP4.
#[must_use]
pub const fn extension_for(content_type: &str) -> &'static str {
    match content_type.as_bytes() {
        b"video/mp4" => "mp4",
        b"video/webm" => "webm",
        b"application/json" => "json",
        _ => "bin",
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_plan_caps_the_frame_size() {
        assert_eq!(super::plan_scale(100, Some(720)), 66);
        assert_eq!(super::plan_scale(50, Some(720)), 50);
        assert_eq!(super::plan_scale(100, Some(1080)), 100);
        assert_eq!(super::plan_scale(100, Some(2160)), 100);
        assert_eq!(super::plan_scale(100, None), 100);
    }
    use super::*;
    use crate::harness::{Harness, content_id, deck, job, post_id, team, workspace};
    use crate::jobs::JobKind;
    use crate::memory::{PostSeed, content_row, target_row};
    use looptake_core::{Format, RenderStatus};

    fn render_job(content: ContentId, post: Option<PostId>) -> Job {
        let mut payload = serde_json::json!({ "contentId": content });
        if let Some(post) = post {
            payload["postId"] = serde_json::json!(post);
        }
        job(JobKind::Render, Some(team()), payload)
    }

    #[tokio::test]
    async fn a_render_writes_the_video_and_its_poster_and_marks_the_row_ready() {
        // The whole path with no ffmpeg, through the null encoder.
        let h = Harness::new();
        let id = content_id(1);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );

        let result = run(&h.context, &render_job(id, None))
            .await
            .expect("the render succeeds");

        let row = h.store.content_row(id).expect("the content row");
        assert_eq!(row.render_status, RenderStatus::Ready);
        assert!(
            row.output_url.is_some(),
            "a ready row with no URL is one the publisher fails on"
        );
        assert!(row.thumbnail_url.is_some());
        assert_eq!(row.rendered_at, Some(h.now()));
        assert_eq!(row.media.len(), 2, "the video and its poster");
        // The poster keeps its instant for publish to send as the cover: the middle of frame 2
        // of 24, at 24 fps.
        let frames: Vec<Option<u32>> = row.media.iter().map(|asset| asset.frame_ms).collect();
        assert_eq!(frames, vec![None, Some(104)]);

        // The video and its poster, both named after the deck's content hash.
        assert_eq!(h.stored().len(), 2);
        let hash = result["contentHash"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(!hash.is_empty());
        assert!(
            h.stored()
                .iter()
                .all(|path| path.contains(&hash) && path.contains(&id.to_string())),
            "every object is filed under the deck hash and the content id: {:?}",
            h.stored()
        );
        assert_eq!(result["queuedPublish"], serde_json::json!(false));
    }

    #[tokio::test]
    async fn only_a_free_teams_render_carries_the_mark() {
        use crate::harness::Billing;
        for billing in Billing::ALL {
            let h = Harness::new();
            h.bill(billing);
            let id = content_id(1);
            h.store.seed_content(
                team(),
                content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
            );
            run(&h.context, &render_job(id, None))
                .await
                .expect("the render succeeds");
            let stored = h.stored();
            assert_eq!(stored.len(), 2);
            for path in stored {
                assert_eq!(
                    path.contains("-marked."),
                    billing == Billing::Free,
                    "{billing:?}: {path}"
                );
            }
        }
    }

    #[tokio::test]
    async fn rendering_the_same_deck_twice_writes_the_same_key() {
        // Two workers racing on one deck must produce one object.
        let h = Harness::new();
        for n in 1..=2 {
            let id = content_id(n);
            h.store.seed_content(
                team(),
                content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
            );
            run(&h.context, &render_job(id, None))
                .await
                .expect("render");
        }
        let paths = h.stored();
        let names: std::collections::BTreeSet<&str> = paths
            .iter()
            .filter_map(|path| path.rsplit('/').next())
            .collect();
        assert_eq!(
            names.len(),
            2,
            "one video name and one poster name for the same deck: {paths:?}"
        );
    }

    #[tokio::test]
    async fn a_reclaimed_render_of_a_finished_row_is_skipped_rather_than_repeated() {
        // Re-rendering would be free work; refunding would be a free render. `Skipped` is not a
        // failure.
        let h = Harness::new();
        let id = content_id(3);
        let mut row = content_row(id, workspace(), Format::Slideshow, Some(deck()), 10);
        row.render_status = RenderStatus::Ready;
        h.store.seed_content(team(), row);

        let error = run(&h.context, &render_job(id, None))
            .await
            .expect_err("already rendered");
        assert!(error.completes_job(), "{error:?}");
        assert!(
            !error.releases_usage(),
            "a job that finds its work already done must not refund"
        );
        assert_eq!(h.stored().len(), 0, "nothing was re-rendered");
    }

    #[tokio::test]
    async fn a_row_already_recorded_as_failed_is_not_rendered_over_the_top_of_its_refund() {
        let h = Harness::new();
        let id = content_id(4);
        let mut row = content_row(id, workspace(), Format::Slideshow, Some(deck()), 10);
        row.render_status = RenderStatus::Failed;
        h.store.seed_content(team(), row);

        let error = run(&h.context, &render_job(id, None))
            .await
            .expect_err("already failed");
        assert!(error.completes_job());
        assert_eq!(h.stored().len(), 0);
    }

    #[tokio::test]
    async fn a_render_with_no_deck_is_terminal_rather_than_waited_on() {
        // A Studio row has no deck until its provider returns media. Waiting would hold a lease.
        let h = Harness::new();
        let id = content_id(5);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::TalkingHead, None, 10),
        );

        let error = run(&h.context, &render_job(id, None))
            .await
            .expect_err("no deck");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(error.releases_usage());
    }

    #[tokio::test]
    async fn a_render_for_a_post_hands_off_to_the_publisher_exactly_once() {
        // A deck-based `POST /posts` answers 202 and this job makes the publish possible. The
        // dedupe key stops a retried render queueing two publishers.
        let h = Harness::new();
        let id = content_id(6);
        let post = post_id(1);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );
        h.store.seed_post(
            team(),
            PostSeed {
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace())
            },
            vec![target_row(
                crate::harness::target_id(1),
                post,
                crate::harness::account_id(1),
            )],
        );

        let result = run(&h.context, &render_job(id, Some(post)))
            .await
            .expect("render");
        assert_eq!(result["queuedPublish"], serde_json::json!(true));

        let queued = h.store.enqueued_of(JobKind::Publish.as_str());
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].dedupe_key.as_deref(),
            Some(format!("post.publish:{post}").as_str()),
            "one live publish per post, or the target compare-and-set is the only thing left"
        );
    }

    #[test]
    fn the_extension_follows_what_the_encoder_produced() {
        // A `.mp4` that contains JSON would be served as video to a player that cannot read it.
        assert_eq!(extension_for("video/mp4"), "mp4");
        assert_eq!(extension_for("application/json"), "json");
        assert_eq!(extension_for("something/else"), "bin");
    }

    #[test]
    fn a_payload_defaults_to_a_delivery_render() {
        // A preview scale below 100 by default would ship downscaled video.
        let parsed: RenderPayload = serde_json::from_value(serde_json::json!({
            "contentId": "0192f5a7-c114-4d2e-9b3a-5f6011223344"
        }))
        .expect("a minimal payload");
        assert_eq!(parsed.scale_percent, 100);
        assert_eq!(parsed.post_id, None);
        assert_eq!(parsed.publish_at, None);
    }

    #[tokio::test]
    async fn a_scheduled_posts_publish_is_queued_for_the_instant_it_is_due() {
        // The post goes out on Tuesday. Queuing the publish for now would spend its attempts on
        // deferrals.
        let h = Harness::new();
        let id = content_id(20);
        let post = post_id(20);
        let due = h.now() + chrono::TimeDelta::days(3);
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::Slideshow, Some(deck()), 0),
        );
        h.store.seed_post(
            team(),
            PostSeed {
                render_status: RenderStatus::Pending,
                ..PostSeed::ready(post, workspace()).at(due)
            },
            vec![target_row(
                crate::harness::target_id(20),
                post,
                crate::harness::account_id(1),
            )],
        );

        let mut payload = serde_json::json!({ "contentId": id, "postId": post });
        payload["publishAt"] = serde_json::json!(due);
        run(&h.context, &job(JobKind::Render, Some(team()), payload))
            .await
            .expect("render");

        let queued = h.store.enqueued_of(JobKind::Publish.as_str());
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].run_at, due,
            "the publish waits for the post's own time"
        );
    }
}
