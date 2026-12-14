//! Fetch the media a `POST /posts` named by URL, store it, measure it, and hand off to the
//! publisher.
//!
//! The bytes are fetched once, when the post is created, and stored under our own key, so the
//! publisher never depends on the customer's URL still answering. The URL is untrusted, so the
//! fetch runs here behind [`looptake_providers::MediaFetcher`], not in a request handler. Objects
//! are content-addressed, so a reclaimed ingest is safe to repeat.

use bytes::Bytes;
use looptake_core::{ContentId, NetworkLimits, PostId, RenderStatus};
use looptake_db::content::MediaAsset;
use looptake_db::jobs::Job;
use looptake_providers::FetchedMedia;
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::probe::MediaShape;

/// The most objects one ingest will fetch, thumbnail included. Matches the `images` cap in
/// `POST /posts`, so a payload from any other source cannot cause unbounded fetches.
pub const MAX_INGEST_OBJECTS: usize = 37;

/// The most bytes one ingest will transfer across every object. The per-object cap is
/// `looptake_providers::MAX_MEDIA_BYTES`; this bounds the job as a whole.
pub const MAX_INGEST_TOTAL_BYTES: u64 = 400 * 1024 * 1024;

/// What an ingest job is told. The URLs travel on the payload, not on the content row, because
/// until they are fetched they are not media we hold.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestPayload {
    /// The content row this fills in.
    pub content_id: ContentId,
    /// The video, when the caller sent one.
    #[serde(default)]
    pub video_url: Option<String>,
    /// The slideshow images, in the order the caller gave them.
    #[serde(default)]
    pub images: Vec<String>,
    /// The cover frame.
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// The post waiting on this media, when one is.
    #[serde(default)]
    pub post_id: Option<PostId>,
    /// When that post is due, so the publish is queued for the right instant rather than claimed
    /// immediately and deferred once per attempt until its retry budget is gone.
    #[serde(default)]
    pub publish_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Whether the publish this ingest hands off to may reach a platform. Absent means it may.
    #[serde(default)]
    pub sandbox: bool,
    /// TikTok's interaction switches, carried to that publish. Opaque here.
    #[serde(default)]
    pub tiktok_options: Option<serde_json::Value>,
}

/// Which field of the request a URL came from. An enum, so the slot-vs-format check cannot be
/// skipped by a typo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// `videoUrl`. Becomes the post's `output_url`.
    Video,
    /// One entry of `images`.
    Image,
    /// `thumbnailUrl`.
    Thumbnail,
}

impl Slot {
    /// Whether the bytes fetched for this slot are the wrong kind for it.
    const fn refuses(self, is_video: bool) -> Option<&'static str> {
        match (self, is_video) {
            (Self::Video, false) => Some("`videoUrl` points at an image, not a video"),
            (Self::Image, true) => {
                Some("`images` names a video; a slideshow entry has to be an image")
            }
            (Self::Thumbnail, true) => {
                Some("`thumbnailUrl` points at a video; a cover frame has to be an image")
            }
            _ => None,
        }
    }
}

impl IngestPayload {
    /// The URLs to fetch, in the order they become the content row's media list. The video comes
    /// first, because the first entry is the post's `output_url`.
    fn sources(&self) -> Vec<(Slot, &str)> {
        let mut out = Vec::with_capacity(1 + self.images.len());
        if let Some(url) = self
            .video_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
        {
            out.push((Slot::Video, url));
        }
        for image in &self.images {
            let url = image.trim();
            if !url.is_empty() {
                out.push((Slot::Image, url));
            }
        }
        out
    }
}

/// Ingest one media post.
///
/// # Errors
///
/// [`WorkerError`]. A refused URL, an unpublishable format, and a video no selected platform
/// accepts are terminal. A timed-out transfer or an unavailable bucket is retriable.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: IngestPayload = payload(job)?;

    let outcome = ingest(context, job, team, &input).await;

    // A terminal failure must also mark the *post* failed. The refund block moves only the content
    // row, so without this `GET /posts/{id}` would report `renderStatus: pending` forever.
    if let (Err(error), Some(post)) = (&outcome, input.post_id)
        && !error.is_retriable()
        && !error.completes_job()
        && !error.abandons_job()
    {
        let reason = super::release::truncate(&error.to_string());
        if let Err(second) = context
            .posts
            .set_post_render_status(team, post, RenderStatus::Failed, Some(&reason))
            .await
        {
            // Reported, not raised: keep the original failure reason.
            tracing::warn!(%post, %second, "could not mark the post's render failed");
        }
    }
    outcome
}

/// The work, separated so [`run`] has one place to settle the post's render status.
async fn ingest(
    context: &WorkerContext,
    job: &Job,
    team: looptake_core::TeamId,
    input: &IngestPayload,
) -> WorkerResult<serde_json::Value> {
    let content = context.content.load(team, input.content_id).await?;
    match context.content.begin_render(team, input.content_id).await? {
        crate::ports::RenderClaim::Proceed => {}
        crate::ports::RenderClaim::AlreadyReady => {
            // A reclaimed ingest whose objects are already stored. Skip, to not pay for the
            // transfer twice.
            return Err(WorkerError::skipped("this media has already been ingested"));
        }
        crate::ports::RenderClaim::AlreadyFailed => {
            return Err(WorkerError::skipped(
                "this media is already recorded as failed",
            ));
        }
    }

    let sources = input.sources();
    if sources.is_empty() {
        return Err(WorkerError::payload("a media ingest names no URL to fetch"));
    }
    if sources.len() + usize::from(input.thumbnail_url.is_some()) > MAX_INGEST_OBJECTS {
        return Err(WorkerError::payload(
            "a media ingest names more files than one post may carry",
        ));
    }

    let mut budget = MAX_INGEST_TOTAL_BYTES;
    let mut media = Vec::with_capacity(sources.len());
    let mut primary: Option<(StorageKey, MediaShape)> = None;

    for (slot, url) in sources {
        let stored = store_one(context, team, &content, slot, url, &mut budget).await?;
        if primary.is_none() {
            primary = Some((stored.key.clone(), stored.shape));
        }
        media.push(stored.asset);
    }

    // The cover frame must be a still; a video here would reach the platform as a poster.
    let mut thumbnail_url = None;
    if let Some(url) = input
        .thumbnail_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        let stored = store_one(context, team, &content, Slot::Thumbnail, url, &mut budget).await?;
        thumbnail_url = Some(stored.asset.url);
    }

    let (primary_key, shape) = primary.ok_or_else(|| {
        // Unreachable: `sources` is non-empty, so the loop sets this. An error, not an `expect`,
        // because this crate has none.
        WorkerError::payload("a media ingest produced no primary object")
    })?;

    if shape.is_empty() {
        // Stored, but not measured: a container we cannot read a header from is still published,
        // and `ViceVox` does the length and shape checks. Logged so this can be traced.
        tracing::warn!(
            content_id = %content.id,
            "stored media whose header states neither dimensions nor duration; the length and \
             shape checks cannot run on it"
        );
    }

    // Before the row is marked ready, so a video `ViceVox` does not accept never becomes a
    // `ready` post.
    if let Some(post) = input.post_id {
        validate_for_targets(context, team, post, shape).await?;
    }

    let output_url = media.first().map_or_default(|asset| asset.url.clone());
    let objects = media.len();
    context
        .content
        .finish_render(
            team,
            input.content_id,
            &crate::ports::ReadyRender {
                media,
                output_url: output_url.clone(),
                thumbnail_url: thumbnail_url.clone(),
                // The publisher uploads this object's bytes to `ViceVox`.
                storage_key: primary_key.to_path(),
                duration_ms: shape.duration_ms.and_then(|ms| i32::try_from(ms).ok()),
                at: context.now(),
            },
        )
        .await?;

    // `content.ready`, emitted once the row is `ready`. Media posts reach that state here, not
    // through a render. Best effort: see `webhook::emit`.
    super::webhook::emit(
        context,
        team,
        content.workspace_id,
        "content.ready",
        input.content_id.as_uuid(),
        serde_json::json!({
            "contentId": input.content_id,
            "workspaceId": content.workspace_id,
            "outputUrl": output_url,
            "thumbnailUrl": thumbnail_url,
            "durationMs": shape.duration_ms,
            "postId": input.post_id,
        }),
    )
    .await;

    // The hand-off, after the row is `ready` so the publisher finds media. Same function as the
    // render job, so both use one `post.publish:<id>` dedupe key.
    let mut queued_publish = false;
    if let Some(post) = input.post_id {
        context
            .posts
            .set_post_render_status(team, post, RenderStatus::Ready, None)
            .await?;
        super::render::enqueue_publish(
            context,
            job,
            post,
            input.publish_at,
            input.sandbox,
            input.tiktok_options.clone(),
        )
        .await?;
        queued_publish = true;
    }

    Ok(serde_json::json!({
        "contentId": input.content_id,
        "objects": objects,
        "outputUrl": output_url,
        "storageKey": primary_key.to_path(),
        "durationMs": shape.duration_ms,
        "width": shape.width,
        "height": shape.height,
        "queuedPublish": queued_publish,
    }))
}

/// One object, fetched through the guard, measured, and put in the bucket.
struct Stored {
    asset: MediaAsset,
    key: StorageKey,
    shape: MediaShape,
}

/// Fetch one URL, check it is what its slot needs, measure it, and put it in the bucket.
///
/// `budget` is what is left of the job's total. It is spent after the transfer, once the size is
/// known; the per-fetch cap is enforced while streaming, inside the fetcher.
async fn store_one(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    content: &looptake_db::content::Content,
    slot: Slot,
    url: &str,
    budget: &mut u64,
) -> WorkerResult<Stored> {
    let fetched: FetchedMedia = context.remote_media.fetch(url).await?;
    let bytes = u64::try_from(fetched.bytes.len()).unwrap_or(u64::MAX);
    if bytes > *budget {
        return Err(WorkerError::payload(format!(
            "this post's media is larger in total than the {MAX_INGEST_TOTAL_BYTES}-byte ingest budget"
        )));
    }
    *budget -= bytes;

    if let Some(refusal) = slot.refuses(fetched.media_type.is_video()) {
        return Err(WorkerError::payload(refusal));
    }

    let shape = crate::probe::probe(&fetched.bytes);
    let object_kind = if slot == Slot::Thumbnail {
        ObjectKind::Thumbnail
    } else {
        // `Asset`, not `Render`: this is the customer's own file, which we cannot regenerate, so a
        // sweep over our renders must not reach it.
        ObjectKind::Asset
    };

    // Named by the hash of its own bytes, so a reclaimed ingest overwrites rather than duplicates.
    let digest = Sha256::digest(&fetched.bytes);
    let filename = format!("{}.{}", super::hex(&digest), fetched.media_type.extension());
    let key = StorageKey::new(
        team,
        content.workspace_id,
        object_kind,
        content.id.as_uuid(),
        &filename,
    )?;

    let options = PutOptions::for_key(&key).with_content_type(fetched.media_type.content_type())?;
    context
        .objects
        .put(&key, Bytes::clone(&fetched.bytes), &options)
        .await?;
    let url = super::render::reachable_url(context, &key).await?;

    Ok(Stored {
        asset: MediaAsset {
            kind: if fetched.media_type.is_video() {
                "video".to_owned()
            } else {
                "image".to_owned()
            },
            url,
            width: shape.width,
            height: shape.height,
            duration_ms: shape.duration_ms,
            // An upload's cover is the customer's or the platform's, never a frame we chose.
            frame_ms: None,
        },
        key,
        shape,
    })
}

/// Check the fetched video against the limits of each target's network.
///
/// Fails the whole post rather than one target, so the post does not go out on only some
/// accounts.
async fn validate_for_targets(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    post: PostId,
    shape: MediaShape,
) -> WorkerResult<()> {
    let plan = context.posts.publish_plan(team, post).await?;
    for target in &plan.targets {
        let limits = NetworkLimits::of(&target.network);
        if let Some(seconds) = shape.duration_s() {
            limits
                .validate_duration(seconds)
                .map_err(|violation| WorkerError::payload(violation.to_string()))?;
        }
        if let Some(ratio) = shape.ratio() {
            limits
                .validate_ratio(ratio)
                .map_err(|violation| WorkerError::payload(violation.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{
        Harness, account_id, content_id, job, post_id, target_id, team, workspace,
    };
    use crate::jobs::JobKind;
    use crate::memory::{PostSeed, content_row, target_row};
    use looptake_core::Format;
    use looptake_providers::{BlockReason, MediaType, ProviderError};
    use looptake_storage::{FileName, ObjectStore as _};

    /// A real ISO base media header: `ftyp`, then a `moov` with an `mvhd` and one video `trak`.
    fn mp4(seconds: u32, width: u32, height: u32) -> Vec<u8> {
        fn iso(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(payload.len() + 8);
            let size = u32::try_from(payload.len() + 8).expect("small fixture");
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(&kind);
            out.extend_from_slice(payload);
            out
        }
        let mut mvhd = vec![0, 0, 0, 0];
        mvhd.extend_from_slice(&[0; 8]);
        mvhd.extend_from_slice(&1_000_u32.to_be_bytes());
        mvhd.extend_from_slice(&(seconds * 1_000).to_be_bytes());
        mvhd.extend_from_slice(&[0; 80]);

        let mut tkhd = vec![0, 0, 0, 0];
        tkhd.extend_from_slice(&[0; 72]);
        tkhd.extend_from_slice(&(width << 16).to_be_bytes());
        tkhd.extend_from_slice(&(height << 16).to_be_bytes());

        let mut moov = iso(*b"mvhd", &mvhd);
        moov.extend_from_slice(&iso(*b"trak", &iso(*b"tkhd", &tkhd)));
        let mut out = iso(*b"ftyp", b"isom\0\0\0\0isomiso2");
        out.extend_from_slice(&iso(*b"moov", &moov));
        out
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    /// A content row waiting for its media, as `POST /posts` creates one.
    fn pending(h: &Harness, id: ContentId) {
        h.store.seed_content(
            team(),
            content_row(id, workspace(), Format::WallOfText, None, 0),
        );
    }

    /// A post pointing at that row, with one target.
    fn waiting_post(h: &Harness, post: PostId) {
        waiting_post_on(h, post, "x");
    }

    /// A post waiting for its media, to one account on `network`.
    fn waiting_post_on(h: &Harness, post: PostId, network: &str) {
        h.store
            .seed_account_on(team(), account_id(1), "vicevox-key", network);
        h.store.seed_post(
            team(),
            PostSeed {
                render_status: RenderStatus::Pending,
                media_key: None,
                duration_s: None,
                ratio: None,
                ..PostSeed::ready(post, workspace())
            },
            vec![target_row(target_id(1), post, account_id(1))],
        );
    }

    fn ingest_job(payload: serde_json::Value) -> Job {
        job(JobKind::MediaIngest, Some(team()), payload)
    }

    #[tokio::test]
    async fn a_video_url_becomes_an_object_we_own_and_a_publish() {
        // Without this consumer the row had no `storage_key`, and the publisher (which uploads
        // bytes to ViceVox) could not publish.
        let h = Harness::new();
        let content = content_id(1);
        let post = post_id(1);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media
            .insert("https://cdn.customer.example/final.mp4", mp4(9, 1080, 1920));

        let result = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/final.mp4",
                "postId": post,
            })),
        )
        .await
        .expect("the ingest succeeds");

        assert_eq!(result["objects"], serde_json::json!(1));
        assert_eq!(result["durationMs"], serde_json::json!(9_000));
        assert_eq!(result["queuedPublish"], serde_json::json!(true));

        let row = h.store.content_row(content).expect("the content row");
        assert_eq!(row.render_status, RenderStatus::Ready);
        assert_eq!(row.duration_ms, Some(9_000), "measured, not declared");
        assert_eq!(row.media[0].width, Some(1080));
        assert_eq!(row.media[0].height, Some(1920));

        // The two things the publisher reads.
        let key = row.storage_key.clone().expect("the object key");
        assert!(
            !row.output_url
                .clone()
                .unwrap_or_default()
                .contains("cdn.customer.example"),
            "the row still points at the customer's server: {:?}",
            row.output_url
        );
        let parsed = StorageKey::parse(&key).expect("a key this crate can parse back");
        assert_eq!(parsed.retention(), looptake_storage::RetentionClass::Media);
        assert!(
            h.objects.head(&parsed).await.is_ok(),
            "the bytes are not in the bucket"
        );

        // And the publish is queued under the one key the render job also uses, so a retried
        // ingest cannot produce a second live publisher for the same post.
        let queued = h.store.enqueued_of(JobKind::Publish.as_str());
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].dedupe_key.as_deref(),
            Some(format!("post.publish:{post}").as_str())
        );
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Ready),
            "the post has to stop saying pending or the caller polls forever"
        );
    }

    #[tokio::test]
    async fn a_url_that_resolves_into_our_network_is_refused_and_the_post_says_why() {
        // The guard, driven through the consumer rather than only through the fetcher: a refusal
        // has to end as a *terminal* job and a post the customer can see has failed.
        let h = Harness::new();
        let content = content_id(2);
        let post = post_id(2);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media.fail(
            "http://brand.example/video.mp4",
            ProviderError::Blocked {
                url: "http://brand.example/video.mp4".to_owned(),
                reason: BlockReason::PrivateAddress,
            },
        );

        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "http://brand.example/video.mp4",
                "postId": post,
            })),
        )
        .await
        .expect_err("the guard refuses it");

        assert!(!error.is_retriable(), "{error:?}");
        assert!(error.releases_usage());
        assert_eq!(h.stored().len(), 0, "nothing was stored");
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Failed),
            "a post whose media can never be fetched must reach a terminal state"
        );
        assert!(h.store.enqueued_of(JobKind::Publish.as_str()).is_empty());
    }

    #[tokio::test]
    async fn a_login_page_behind_a_video_url_is_refused_on_its_bytes() {
        // What an expired signed URL actually returns: a `200` with a page in it. The fake applies
        // the same sniffing allowlist the real fetcher does, so this is the production behaviour.
        let h = Harness::new();
        let content = content_id(3);
        pending(&h, content);
        h.remote_media.insert(
            "https://cdn.customer.example/expired.mp4",
            b"<!DOCTYPE html><html>Sign in</html>".to_vec(),
        );

        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/expired.mp4",
            })),
        )
        .await
        .expect_err("not a video");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(
            error.to_string().contains("HTML"),
            "the customer has to be told what their link returned: {error}"
        );
        assert_eq!(h.stored().len(), 0);
    }

    #[tokio::test]
    async fn a_twenty_minute_video_is_over_vicevoxs_limit_and_is_refused_at_ingest() {
        // The length is known only once the file is fetched, which is still before anything
        // reaches a platform.
        let h = Harness::new();
        let content = content_id(4);
        let post = post_id(4);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media.insert(
            "https://cdn.customer.example/long.mp4",
            mp4(20 * 60, 1080, 1920),
        );

        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/long.mp4",
                "postId": post,
            })),
        )
        .await
        .expect_err("over ViceVox's limit");

        assert!(!error.is_retriable(), "{error:?}");
        let message = error.to_string();
        assert!(message.to_lowercase().contains("vicevox"), "{message}");
        assert!(
            message.contains("900"),
            "the limit has to be in it: {message}"
        );
        assert_eq!(
            h.store.content_row(content).map(|row| row.render_status),
            Some(RenderStatus::Rendering),
            "the refund block moves the row; this job only stops"
        );
        assert_eq!(h.store.post_render_status(post), Some(RenderStatus::Failed));
        assert!(h.store.enqueued_of(JobKind::Publish.as_str()).is_empty());
    }

    #[tokio::test]
    async fn a_video_meets_the_limits_of_its_accounts_network() {
        // Landscape publishes through ViceVox, but Reels are vertical; four minutes is over a
        // Short's three.
        for (number, network, seconds, width, height, named) in [
            (11, "instagram", 30, 1920, 1080, "instagram"),
            (12, "youtube", 240, 1080, 1920, "youtube"),
        ] {
            let h = Harness::new();
            let content = content_id(number);
            let post = post_id(number);
            pending(&h, content);
            waiting_post_on(&h, post, network);
            h.remote_media.insert(
                "https://cdn.customer.example/clip.mp4",
                mp4(seconds, width, height),
            );
            let error = run(
                &h.context,
                &ingest_job(serde_json::json!({
                    "contentId": content,
                    "videoUrl": "https://cdn.customer.example/clip.mp4",
                    "postId": post,
                })),
            )
            .await
            .expect_err("the network refuses it");
            assert!(!error.is_retriable(), "{error:?}");
            assert!(error.to_string().contains(named), "{error}");
            assert!(h.store.enqueued_of(JobKind::Publish.as_str()).is_empty());
        }
    }

    #[tokio::test]
    async fn a_video_inside_vicevoxs_limits_is_accepted_in_any_shape() {
        // Nine minutes, landscape: ViceVox takes both, and each network checks its own limits.
        let h = Harness::new();
        let content = content_id(5);
        let post = post_id(5);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media.insert(
            "https://cdn.customer.example/nine.mp4",
            mp4(9 * 60, 1920, 1080),
        );

        run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/nine.mp4",
                "postId": post,
            })),
        )
        .await
        .expect("nine minutes is inside the limit");
    }

    #[tokio::test]
    async fn a_slideshow_and_its_cover_are_all_stored_in_order() {
        let h = Harness::new();
        let content = content_id(7);
        pending(&h, content);
        h.remote_media
            .insert("https://cdn.customer.example/1.png", png(1080, 1080));
        h.remote_media
            .insert("https://cdn.customer.example/2.png", png(720, 720));
        h.remote_media
            .insert("https://cdn.customer.example/cover.png", png(400, 400));

        let result = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "images": [
                    "https://cdn.customer.example/1.png",
                    "https://cdn.customer.example/2.png"
                ],
                "thumbnailUrl": "https://cdn.customer.example/cover.png",
            })),
        )
        .await
        .expect("the slideshow lands");

        assert_eq!(result["objects"], serde_json::json!(2));
        let row = h.store.content_row(content).expect("the row");
        assert_eq!(row.media.len(), 2);
        assert_eq!(row.media[0].width, Some(1080), "order is the caller's");
        assert_eq!(row.media[1].width, Some(720));
        assert!(row.thumbnail_url.is_some());
        assert_eq!(h.stored().len(), 3, "two images and the cover");
        assert_eq!(
            row.duration_ms, None,
            "a slideshow has no length, and zero would be a lie the platform checks against"
        );
    }

    #[tokio::test]
    async fn only_the_first_image_of_a_slideshow_becomes_the_media_a_platform_is_sent() {
        // Every `images` entry is fetched and stored, but `PublishPlan` carries a single
        // `media_key`, so only the first becomes `output_url` and reaches ViceVox. This test pins
        // what is published.
        let h = Harness::new();
        let content = content_id(31);
        pending(&h, content);
        for (name, size) in [("1.png", 1080), ("2.png", 720), ("3.png", 640)] {
            h.remote_media.insert(
                &format!("https://cdn.customer.example/{name}"),
                png(size, size),
            );
        }

        run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "images": [
                    "https://cdn.customer.example/1.png",
                    "https://cdn.customer.example/2.png",
                    "https://cdn.customer.example/3.png"
                ],
            })),
        )
        .await
        .expect("the slideshow lands");

        let row = h.store.content_row(content).expect("the row");
        assert_eq!(
            row.media.len(),
            3,
            "all three are stored, which is not the point"
        );
        let published = row
            .output_url
            .as_deref()
            .expect("a post publishes something");
        assert_eq!(
            published, row.media[0].url,
            "the asset a platform is sent is no longer the first, which is what `notSent` says"
        );
        // Said the other way round, because "equals the first" is satisfiable by three identical
        // assets: the other two are distinct objects and neither of them is what goes out.
        for asset in &row.media[1..] {
            assert_ne!(
                asset.url, published,
                "a second asset shares the published URL, so this test proves nothing"
            );
        }
    }

    #[tokio::test]
    async fn a_thumbnail_that_is_really_a_video_is_refused() {
        let h = Harness::new();
        let content = content_id(8);
        pending(&h, content);
        h.remote_media
            .insert("https://cdn.customer.example/v.mp4", mp4(5, 1080, 1920));
        h.remote_media
            .insert("https://cdn.customer.example/cover.mp4", mp4(5, 1080, 1920));

        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/v.mp4",
                "thumbnailUrl": "https://cdn.customer.example/cover.mp4",
            })),
        )
        .await
        .expect_err("a cover frame is a still");
        assert!(error.to_string().contains("cover frame"), "{error}");
    }

    #[tokio::test]
    async fn a_reclaimed_ingest_does_not_pay_for_the_transfer_twice() {
        let h = Harness::new();
        let content = content_id(9);
        pending(&h, content);
        h.remote_media
            .insert("https://cdn.customer.example/v.mp4", mp4(5, 1080, 1920));
        let payload = serde_json::json!({
            "contentId": content,
            "videoUrl": "https://cdn.customer.example/v.mp4",
        });

        run(&h.context, &ingest_job(payload.clone()))
            .await
            .expect("first");
        let error = run(&h.context, &ingest_job(payload))
            .await
            .expect_err("already ingested");

        assert!(error.completes_job(), "{error:?}");
        assert_eq!(
            h.remote_media.fetched().len(),
            1,
            "the second run re-fetched the customer's file"
        );
        assert_eq!(h.stored().len(), 1);
    }

    #[tokio::test]
    async fn an_object_is_named_by_the_hash_of_its_own_bytes() {
        // The property that makes a reclaimed ingest overwrite rather than duplicate, and the same
        // one the render relies on for its deck hash.
        let h = Harness::new();
        let content = content_id(10);
        pending(&h, content);
        h.remote_media
            .insert("https://cdn.customer.example/v.mp4", mp4(5, 1080, 1920));

        run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/v.mp4",
            })),
        )
        .await
        .expect("stored");

        let paths = h.stored();
        assert_eq!(paths.len(), 1);
        let name = paths[0].rsplit('/').next().unwrap_or_default();
        let (stem, extension) = name.rsplit_once('.').expect("a stem and an extension");
        assert_eq!(extension, "mp4", "{name}");
        assert_eq!(stem.len(), 64, "a sha-256 hex digest names the object");
        assert!(paths[0].contains(&content.to_string()));
        assert!(paths[0].starts_with("media/"), "{}", paths[0]);
    }

    #[tokio::test]
    async fn a_transfer_that_times_out_is_retried_rather_than_failing_the_post() {
        // A slow CDN is not a bad URL: do not fail a scheduled post over a transient timeout.
        let h = Harness::new();
        let content = content_id(11);
        let post = post_id(11);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media.fail(
            "https://cdn.customer.example/slow.mp4",
            ProviderError::Timeout {
                provider: "media",
                timeout: std::time::Duration::from_mins(3),
            },
        );

        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/slow.mp4",
                "postId": post,
            })),
        )
        .await
        .expect_err("timed out");

        assert!(error.is_retriable(), "{error:?}");
        assert_eq!(
            h.store.post_render_status(post),
            Some(RenderStatus::Pending),
            "a retriable failure must not mark the post failed"
        );
    }

    #[tokio::test]
    async fn a_cross_tenant_ingest_finds_nothing() {
        let h = Harness::new();
        let content = content_id(12);
        pending(&h, content);
        h.remote_media
            .insert("https://cdn.customer.example/v.mp4", mp4(5, 1080, 1920));

        let stray = job(
            JobKind::MediaIngest,
            Some(crate::harness::other_team()),
            serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/v.mp4",
            }),
        );
        let error = run(&h.context, &stray).await.expect_err("wrong tenant");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(h.remote_media.fetched().is_empty(), "it fetched anyway");
    }

    #[tokio::test]
    async fn the_sandbox_flag_and_the_tiktok_switches_survive_the_hand_off() {
        // The third hop in a chain a test key can start. Dropping the flag here would publish for
        // real a post created with an `lt_test_` key.
        let h = Harness::new();
        let content = content_id(13);
        let post = post_id(13);
        pending(&h, content);
        waiting_post(&h, post);
        h.remote_media
            .insert("https://cdn.customer.example/v.mp4", mp4(5, 1080, 1920));

        run(
            &h.context,
            &ingest_job(serde_json::json!({
                "contentId": content,
                "videoUrl": "https://cdn.customer.example/v.mp4",
                "postId": post,
                "sandbox": true,
                "tiktokOptions": { "disableDuet": true },
            })),
        )
        .await
        .expect("ingested");

        let queued = h.store.enqueued_of(JobKind::Publish.as_str());
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].payload["sandbox"], serde_json::json!(true));
        assert_eq!(
            queued[0].payload["tiktokOptions"]["disableDuet"],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn a_payload_with_no_url_is_terminal_rather_than_retried() {
        let h = Harness::new();
        let content = content_id(14);
        pending(&h, content);
        let error = run(
            &h.context,
            &ingest_job(serde_json::json!({ "contentId": content })),
        )
        .await
        .expect_err("nothing to fetch");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[test]
    fn every_stored_extension_is_one_the_object_store_will_write() {
        // The two allowlists must agree, or a valid video would fail at the `put`, after the
        // transfer.
        for media_type in MediaType::ALL {
            let name = format!("abc.{}", media_type.extension());
            let file = FileName::new(&name)
                .unwrap_or_else(|error| panic!("{media_type} -> {name}: {error}"));
            assert_eq!(
                file.content_type(),
                media_type.content_type(),
                "{media_type} is stored under an extension that means something else"
            );
        }
    }

    #[test]
    fn the_video_is_the_first_object_when_there_is_one() {
        // `output_url` is the first entry, and it is what every platform publishes. A slideshow
        // image ahead of the video would publish the still.
        let payload: IngestPayload = serde_json::from_value(serde_json::json!({
            "contentId": content_id(1),
            "videoUrl": " https://cdn.example/v.mp4 ",
            "images": ["https://cdn.example/a.png", "  "],
        }))
        .expect("a payload");
        assert_eq!(
            payload.sources(),
            vec![
                (Slot::Video, "https://cdn.example/v.mp4"),
                (Slot::Image, "https://cdn.example/a.png"),
            ],
            "an empty entry is dropped rather than fetched"
        );
    }
}
