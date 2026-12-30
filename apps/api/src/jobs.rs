//! The work this API hands to `apps/worker`: the kind strings and the payload shapes.
//!
//! The API is the producer, so the contract lives here. The worker leaves an unknown kind in the
//! queue rather than failing it, so a new kind added here first is delayed, not lost.
//! Every payload is a flat JSON object with camelCase keys.

use looptake_core::{ContentId, InfluencerId, JobId, PostId, TeamId, VideoId, WorkspaceId};
use looptake_db::jobs::NewJob;

/// The `ref_kind` a release block names for a content row.
///
/// Must match `apps/worker`'s `RefundSubject::Content` and the reservation in
/// [`crate::routes::v1::studio`], or the worker looks for the wrong row.
pub const RELEASE_CONTENT: &str = "content";
/// The `ref_kind` a release block names for an influencer **video**.
pub const RELEASE_INFLUENCER_VIDEO: &str = "influencer_video";
/// The `ref_kind` a release block names for an influencer **preview**.
///
/// Differs from the video's token: the reservation in [`crate::routes::v1::influencers`] writes
/// `ref_kind = "influencer"` against the influencer's id.
///
/// The settle index ([`looptake_db::usage::SETTLE_INDEX`]) keys on `(team_id, ref_id)`, not on the
/// kind, so each kind must use a distinct id; a second kind on a settled id is dropped.
pub const RELEASE_INFLUENCER: &str = "influencer";
/// The `ref_kind` a release block names for a prompt-first video.
pub const RELEASE_CREATION: &str = looptake_db::creations::REF_KIND;
/// The `ref_kind` a release block names for one Lab item.
pub const RELEASE_LAB_ITEM: &str = looptake_db::lab::ITEM_REF_KIND;

/// Re-derive a workspace's brand context from its website.
pub const BRAND_ANALYZE: &str = "brand.analyze";
/// Read a product page into a product element.
pub const ELEMENT_PRODUCT: &str = "element.product";
/// Fill an automation's slots with suggestions.
pub const AUTOMATION_GENERATE: &str = "automation.generate";
/// Schedule every post a reviewed automation produced.
pub const AUTOMATION_LAUNCH: &str = "automation.launch";
/// Render a deck into a video.
pub const CONTENT_RENDER: &str = "content.render";
/// Run a content-studio job against a provider.
pub const STUDIO_RENDER: &str = "studio.render";
/// Turn a prompt into finished videos.
pub const VIDEO_CREATE: &str = "video.create";
/// Run one Lab item on its catalog model and settle it at the receipt.
pub const LAB_ITEM: &str = "lab.item";
/// Move a Lab plan on: start each step whose inputs are ready, stop at a failure, make its post.
pub const LAB_CHAIN: &str = "lab.chain";
/// Move a production on: start its queued stage, settle and start its takes.
pub const PRODUCTION_ADVANCE: &str = "production.advance";
/// Render an influencer's preview.
pub const INFLUENCER_PREVIEW: &str = "influencer.preview";
/// Render a talking-head video.
pub const INFLUENCER_VIDEO: &str = "influencer.video";
/// Publish a post to its targets.
pub const POST_PUBLISH: &str = "post.publish";
/// Read a newly added asset's real size, dimensions and duration.
pub const ASSET_PROBE: &str = "asset.probe";
/// Sign an event and post it to a customer's own endpoint.
pub const WEBHOOK_DELIVER: &str = "webhook.deliver";
/// Fetch a customer-supplied media URL into our own storage.
pub const MEDIA_INGEST: &str = "media.ingest";
/// One team's period housekeeping: reconcile the usage meter and prune old quota counters.
///
/// The API produces this **once per team**, and only to start the chain: see
/// [`usage_period_bootstrap`].
pub const USAGE_PERIOD: &str = "usage.period";

/// One mail to the owners before a plan paid in advance ends.
pub const PLAN_ENDING: &str = "plan.ending";

/// How many days before the end of a prepaid plan its owners get a mail.
pub const PLAN_ENDING_DAYS: [i64; 2] = [7, 1];

/// The webhook event sent when a period reaches 80% and 100% of its budget.
pub const USAGE_THRESHOLD_EVENT: &str = "usage.threshold";

/// The payload key that marks work authorised by an `lt_test_` key.
///
/// Carried on the payload because the worker cannot know which key queued the job. Written only
/// when `true`; absent reads as `false` on the consumer side.
pub const SANDBOX: &str = "sandbox";

/// TikTok's three interaction switches, as they travel from a request or an automation row to the
/// publisher.
///
/// Only the publisher can act on them, so they ride the job. Only switches that are set are
/// written.
#[must_use]
pub fn interaction_block(options: Option<&serde_json::Value>) -> Option<serde_json::Value> {
    let options = options?.as_object()?;
    let flag = |name: &str| options.get(name).and_then(serde_json::Value::as_bool);
    let mut block = serde_json::Map::new();
    for name in ["disableComment", "disableDuet", "disableStitch"] {
        if let Some(value) = flag(name) {
            block.insert(name.to_owned(), serde_json::json!(value));
        }
    }
    // The published `allow*` spellings: `allowComments: false` means `disableComment: true`.
    for (allow, disable) in [
        ("allowComments", "disableComment"),
        ("allowDuet", "disableDuet"),
        ("allowStitch", "disableStitch"),
    ] {
        if let Some(value) = flag(allow) {
            block
                .entry(disable.to_owned())
                .or_insert(serde_json::json!(!value));
        }
    }
    (!block.is_empty()).then(|| serde_json::Value::Object(block))
}

/// The switches the publisher will apply, from the body a caller sent.
///
/// Runs the publisher's own conversion, so `POST /posts/preview` shows exactly what the
/// publisher will send.
#[must_use]
pub fn interaction_switches(
    options: Option<&serde_json::Value>,
) -> looptake_providers::Interaction {
    interaction_block(options)
        .and_then(|block| serde_json::from_value::<looptake_providers::TikTokOptions>(block).ok())
        .unwrap_or_default()
        .interaction()
}

/// Add the sandbox marker to a payload when the credential cannot reach a platform.
fn mark_sandbox(payload: &mut serde_json::Value, sandbox: bool) {
    if sandbox && let Some(object) = payload.as_object_mut() {
        object.insert(SANDBOX.to_owned(), serde_json::json!(true));
    }
}

/// Every kind this API produces. A test in the worker will walk it.
pub const ALL: &[&str] = &[
    BRAND_ANALYZE,
    ELEMENT_PRODUCT,
    AUTOMATION_GENERATE,
    AUTOMATION_LAUNCH,
    CONTENT_RENDER,
    STUDIO_RENDER,
    VIDEO_CREATE,
    LAB_ITEM,
    LAB_CHAIN,
    INFLUENCER_PREVIEW,
    INFLUENCER_VIDEO,
    POST_PUBLISH,
    ASSET_PROBE,
    MEDIA_INGEST,
    WEBHOOK_DELIVER,
    USAGE_PERIOD,
    crate::mail::EMAIL_SEND,
    crate::mail::EMAIL_NOTIFY,
];

// ---------------------------------------------------------------------------------------------
// Bootstraps: the first instance of a chain that afterwards schedules itself.
// ---------------------------------------------------------------------------------------------

/// The background priority every recurring sweep in `apps/worker` runs at.
///
/// Higher is later, so this runs behind request-driven jobs (default 100).
const BACKGROUND_PRIORITY: i32 = 200;

/// [`plan_ending`] for a plan that a refund made shorter: only the mails whose day is not over.
pub fn plan_ending_after(
    ids: [JobId; PLAN_ENDING_DAYS.len()],
    plan: &looptake_core::Subscription,
    team: TeamId,
    now: chrono::DateTime<chrono::Utc>,
) -> impl Iterator<Item = NewJob> {
    let ends = plan.prepaid_until(now);
    ends.into_iter()
        .flat_map(move |until| plan_ending(ids, until, team))
        .filter(move |job| job.run_at.is_some_and(|at| at > now))
}

/// The mails before a prepaid plan ends at `until`. Queued by the payment that set that end. When
/// a later payment moves the end, the worker sees another end and sends nothing.
#[must_use]
pub fn plan_ending(
    ids: [JobId; PLAN_ENDING_DAYS.len()],
    until: chrono::DateTime<chrono::Utc>,
    team: TeamId,
) -> [NewJob; PLAN_ENDING_DAYS.len()] {
    std::array::from_fn(|index| {
        let days = PLAN_ENDING_DAYS[index];
        NewJob {
            id: ids[index],
            workspace_id: None,
            kind: PLAN_ENDING.to_owned(),
            payload: serde_json::json!({ "until": until, "days": days }),
            run_at: Some(until - chrono::TimeDelta::days(days)),
            priority: Some(BACKGROUND_PRIORITY),
            max_attempts: None,
            dedupe_key: Some(format!("{PLAN_ENDING}:{team}:{}:{days}", until.timestamp())),
        }
    })
}

/// The first `usage.period` for a team, queued by the sign-up that created it.
///
/// The immediate run only queues the successor at the next period boundary the store derives from
/// the immutable `created_at`. The chain ends when the team is deleted.
#[must_use]
pub fn usage_period_bootstrap(id: JobId, team: TeamId, workspace: Option<WorkspaceId>) -> NewJob {
    NewJob {
        id,
        // `None` for a sign-up with no website; usage lives at the team level.
        workspace_id: workspace,
        kind: USAGE_PERIOD.to_owned(),
        payload: serde_json::json!({ "reschedule": true }),
        run_at: None,
        priority: Some(BACKGROUND_PRIORITY),
        max_attempts: None,
        // Not the chain's per-period key: the store derives the period, not this process.
        dedupe_key: Some(format!("{USAGE_PERIOD}:bootstrap:{team}")),
    }
}

/// The cleanup block a failing job carries, read by the worker's runtime when it buries one.
///
/// The producer writes it so the usage is released also when no consumer code runs (a killed
/// worker whose job the reclaimer buries): the worker settles the reference to zero. A job that
/// reserved nothing carries one too, so its row still leaves its in-progress status. Every job
/// that owns a row with a render status carries one.
#[must_use]
pub fn release_block(kind: &str, ref_id: uuid::Uuid) -> serde_json::Value {
    serde_json::json!({ "kind": kind, "refId": ref_id })
}

/// A job with the fields every kind sets the same way.
///
/// `dedupe_key` is left to the caller, because each kind dedupes on a different subject.
fn job(
    id: JobId,
    workspace: WorkspaceId,
    kind: &'static str,
    payload: serde_json::Value,
) -> NewJob {
    NewJob {
        id,
        workspace_id: Some(workspace),
        kind: kind.to_owned(),
        payload,
        run_at: None,
        priority: None,
        max_attempts: None,
        dedupe_key: None,
    }
}

/// Make a prompt-first video. A terminal failure releases the whole reservation.
#[must_use]
pub fn video_create(id: JobId, workspace: WorkspaceId, creation: uuid::Uuid) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("video.create:{creation}")),
        ..job(
            id,
            workspace,
            VIDEO_CREATE,
            serde_json::json!({
                "creationId": creation,
                "release": release_block(RELEASE_CREATION, creation),
            }),
        )
    }
}

/// Run one Lab item. The release block gives the whole reservation back if the job dies.
///
/// Deduplicated on the item: two live jobs for one item are two provider charges.
#[must_use]
pub fn lab_item(id: JobId, workspace: WorkspaceId, item: uuid::Uuid) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("lab.item:{item}")),
        ..job(
            id,
            workspace,
            LAB_ITEM,
            serde_json::json!({
                "labItemId": item,
                "release": release_block(RELEASE_LAB_ITEM, item),
            }),
        )
    }
}

/// The first `lab.chain` job of a plan: it starts the steps that take no input. Each job queues
/// the next one until the plan settles, so the plan runs with no tab open.
#[must_use]
pub fn lab_chain(id: JobId, workspace: WorkspaceId, chain: uuid::Uuid) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("lab.chain:{chain}:0")),
        ..job(
            id,
            workspace,
            LAB_CHAIN,
            serde_json::json!({ "labChainId": chain }),
        )
    }
}

/// Look at a production: start its queued stage or its new takes. Keyed on the revision the
/// action saved, so two actions are two looks and a repeated one is one.
#[must_use]
pub fn production_advance(id: JobId, production: &looptake_core::production::Production) -> NewJob {
    NewJob {
        dedupe_key: Some(format!(
            "production.advance:{}:api:r{}:0",
            production.id,
            production.revision + 1
        )),
        ..job(
            id,
            production.workspace_id,
            PRODUCTION_ADVANCE,
            serde_json::json!({ "productionId": production.id }),
        )
    }
}

/// Re-read a website and rebuild the brand context.
///
/// Deduplicated on the workspace: two calls close together are one crawl.
#[must_use]
pub fn brand_analyze(id: JobId, workspace: WorkspaceId, url: &str) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("brand.analyze:{workspace}")),
        ..job(
            id,
            workspace,
            BRAND_ANALYZE,
            serde_json::json!({ "workspaceId": workspace, "url": url }),
        )
    }
}

/// Read a product page into the product element `element`. Deduplicated on the element.
#[must_use]
pub fn element_product(
    id: JobId,
    workspace: WorkspaceId,
    element: looptake_core::ElementId,
    url: &str,
    name: Option<&str>,
) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("element.product:{element}")),
        ..job(
            id,
            workspace,
            ELEMENT_PRODUCT,
            serde_json::json!({
                "workspaceId": workspace, "elementId": element, "url": url, "name": name,
            }),
        )
    }
}

/// Fill an automation's slots.
#[must_use]
pub fn automation_generate(
    id: JobId,
    workspace: WorkspaceId,
    automation: looptake_core::AutomationId,
    slots: usize,
) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("automation.generate:{automation}")),
        ..job(
            id,
            workspace,
            AUTOMATION_GENERATE,
            serde_json::json!({ "automationId": automation, "slots": slots }),
        )
    }
}

/// Schedule a reviewed automation's posts.
#[must_use]
pub fn automation_launch(
    id: JobId,
    workspace: WorkspaceId,
    automation: looptake_core::AutomationId,
    sandbox: bool,
    interaction: Option<serde_json::Value>,
    approval_required: bool,
) -> NewJob {
    let mut payload = serde_json::json!({ "automationId": automation });
    // The approval switch as read at launch, so every post in the run gets the same answer.
    // Written only when true.
    if approval_required {
        payload["approvalRequired"] = serde_json::json!(true);
    }
    // The run's `tiktokOptions`, carried down the chain this job starts.
    if let Some(interaction) = interaction {
        payload["tiktokOptions"] = interaction;
    }
    // Carried through launch, render and publish, so a test key never reaches a platform.
    mark_sandbox(&mut payload, sandbox);
    NewJob {
        dedupe_key: Some(format!("automation.launch:{automation}")),
        ..job(id, workspace, AUTOMATION_LAUNCH, payload)
    }
}

/// Stamp a render job with the largest frame. The worker decides the "Made with Looptake" mark
/// from the team's plan.
#[must_use]
pub fn with_limits(mut job: NewJob) -> NewJob {
    job.payload["maxShortSide"] =
        serde_json::json!(looptake_core::LIMITS.max_resolution.short_side());
    job
}

/// Render a deck.
///
/// `post` is the post waiting on this render, if any: the render queues its publish when the
/// video is ready. `None` for a waiting post leaves it in `scheduled` with no job.
///
/// `publish_at` becomes the publish job's `run_at`, so it is not claimed early and deferred.
#[must_use]
pub fn content_render(
    id: JobId,
    workspace: WorkspaceId,
    content: ContentId,
    post: Option<PostId>,
    publish_at: Option<chrono::DateTime<chrono::Utc>>,
    sandbox: bool,
    interaction: Option<serde_json::Value>,
) -> NewJob {
    let mut payload = serde_json::json!({
        "contentId": content,
        // A Turbo render reserves nothing. The block still resets the row's status on burial.
        "release": release_block(RELEASE_CONTENT, content.as_uuid()),
    });
    if let Some(post) = post {
        payload["postId"] = serde_json::json!(post);
    }
    if let Some(at) = publish_at {
        payload["publishAt"] = serde_json::json!(at);
    }
    // For the publish this job queues.
    mark_sandbox(&mut payload, sandbox);
    if let Some(interaction) = interaction {
        payload["tiktokOptions"] = interaction;
    }
    NewJob {
        dedupe_key: Some(format!("content.render:{content}")),
        ..job(id, workspace, CONTENT_RENDER, payload)
    }
}

/// Run a studio render against a provider.
///
/// The release names the content row with the same id and
/// `ref_kind` the reservation in [`crate::routes::v1::studio`] wrote (see [`RELEASE_INFLUENCER`]).
#[must_use]
pub fn studio_render(
    id: JobId,
    workspace: WorkspaceId,
    content: ContentId,
    studio: uuid::Uuid,
) -> NewJob {
    NewJob {
        // Required: the worker's reconcile sweep also queues these, and two live jobs for one row
        // are two provider submissions against one debit.
        dedupe_key: Some(format!("studio.render:{content}")),
        ..job(
            id,
            workspace,
            STUDIO_RENDER,
            serde_json::json!({
                "contentId": content,
                "studioRenderId": studio,
                "release": release_block(RELEASE_CONTENT, content.as_uuid()),
            }),
        )
    }
}

/// Render an influencer's preview.
#[must_use]
pub fn influencer_preview(id: JobId, workspace: WorkspaceId, influencer: InfluencerId) -> NewJob {
    job(
        id,
        workspace,
        INFLUENCER_PREVIEW,
        serde_json::json!({
            "influencerId": influencer,
            "release": release_block(RELEASE_INFLUENCER, influencer.as_uuid()),
        }),
    )
}

/// Render a talking-head video.
#[must_use]
pub fn influencer_video(
    id: JobId,
    workspace: WorkspaceId,
    influencer: InfluencerId,
    video: VideoId,
) -> NewJob {
    job(
        id,
        workspace,
        INFLUENCER_VIDEO,
        serde_json::json!({
            "influencerId": influencer,
            "videoId": video,
            "release": release_block(RELEASE_INFLUENCER_VIDEO, video.as_uuid()),
        }),
    )
}

/// A Lab item's job in its lane's place in the queue: a relaxed item after everyone's counted
/// work, a priority plan's item ahead of it. Lower runs first; the default is 100.
#[must_use]
pub fn lab_item_in_lane(
    id: JobId,
    workspace: WorkspaceId,
    item: uuid::Uuid,
    lane: looptake_core::Lane,
    priority_queue: bool,
) -> NewJob {
    let priority = match (lane, priority_queue) {
        (looptake_core::Lane::Relaxed, _) => 150,
        (_, true) => 50,
        (_, false) => 100,
    };
    NewJob {
        priority: Some(priority),
        ..lab_item(id, workspace, item)
    }
}

/// Read a new asset's real dimensions.
///
/// A job, because fetching a customer URL in a request handler is an SSRF risk. Deduplicated on
/// the asset, so retries collapse into one probe.
#[must_use]
pub fn asset_probe(id: JobId, workspace: WorkspaceId, asset: looptake_core::AssetId) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("asset.probe:{asset}")),
        ..job(
            id,
            workspace,
            ASSET_PROBE,
            serde_json::json!({ "assetId": asset }),
        )
    }
}

/// Fetch a customer-supplied `videoUrl` / `images` into our own bucket.
///
/// A job for the same SSRF reason as [`asset_probe`]. The bytes must be ours before publishing
/// (some platforms upload bytes, and the link may die), so the ingest queues the publish when the
/// row is `ready`, as [`content_render`] does. Deduplicated on the content row.
#[must_use]
pub fn media_ingest(
    id: JobId,
    workspace: WorkspaceId,
    content: ContentId,
    media: MediaSources<'_>,
    post: Option<PostId>,
    publish_at: Option<chrono::DateTime<chrono::Utc>>,
    sandbox: bool,
    interaction: Option<serde_json::Value>,
) -> NewJob {
    let mut payload = serde_json::json!({
        "contentId": content,
        // Nothing reserved; the block still resets the row's `pending` status on burial.
        "release": release_block(RELEASE_CONTENT, content.as_uuid()),
    });
    if let Some(url) = media.video_url {
        payload["videoUrl"] = serde_json::json!(url);
    }
    if !media.images.is_empty() {
        payload["images"] = serde_json::json!(media.images);
    }
    if let Some(url) = media.thumbnail_url {
        payload["thumbnailUrl"] = serde_json::json!(url);
    }
    if let Some(post) = post {
        payload["postId"] = serde_json::json!(post);
    }
    if let Some(at) = publish_at {
        payload["publishAt"] = serde_json::json!(at);
    }
    // For the publish this job queues.
    mark_sandbox(&mut payload, sandbox);
    if let Some(interaction) = interaction {
        payload["tiktokOptions"] = interaction;
    }
    NewJob {
        dedupe_key: Some(format!("media.ingest:{content}")),
        ..job(id, workspace, MEDIA_INGEST, payload)
    }
}

/// The URLs a media post named, as they travel to the ingest job.
///
/// A struct, so the video and thumbnail URLs cannot be swapped by position.
#[derive(Debug, Clone, Copy, Default)]
pub struct MediaSources<'a> {
    /// The video, when the caller sent one.
    pub video_url: Option<&'a str>,
    /// The slideshow images, in the order they were given.
    pub images: &'a [String],
    /// The cover frame.
    pub thumbnail_url: Option<&'a str>,
}

/// Tell every subscribed endpoint that something happened.
///
/// The API emits `usage.threshold` when a reservation crosses 80% or 100%; the worker emits the
/// other events and the thresholds its settlements cross. The worker resolves subscriptions, so the request does not read them.
///
/// `subject` (here, the team) is the dedupe key, so concurrent crossings send one notification.
#[must_use]
pub fn webhook_deliver(
    id: JobId,
    workspace: WorkspaceId,
    event: &str,
    subject: &uuid::Uuid,
    data: &serde_json::Value,
) -> NewJob {
    NewJob {
        dedupe_key: Some(format!("webhook.emit:{event}:{subject}")),
        // Behind the default of 100 (higher is later): due posts go first.
        priority: Some(200),
        ..job(
            id,
            workspace,
            WEBHOOK_DELIVER,
            serde_json::json!({
                "event": event,
                "workspaceId": workspace,
                "data": data,
            }),
        )
    }
}

/// The dedupe key one post's publisher is queued under.
///
/// Shared by the producers and by reschedule, which must find the queued publisher.
/// `apps/worker`'s `enqueue_publish` writes the same string;
/// [`the_publish_key_is_the_one_the_worker_writes`](tests::the_publish_key_is_the_one_the_worker_writes)
/// checks it.
#[must_use]
pub fn post_publish_key(post: PostId) -> String {
    format!("{POST_PUBLISH_KEY_PREFIX}{post}")
}

/// Whether this post is one to queue a publisher for.
///
/// One definition for approval, workspace restore and automation resume. Owed when the post:
/// - may publish per [`looptake_core::ApprovalStatus::may_publish`],
/// - is not held, finished or already `publishing`,
/// - has rendered media (otherwise its render queues the publish).
#[must_use]
pub fn publisher_is_owed(post: &looptake_db::posts::Post) -> bool {
    looptake_core::ApprovalStatus::may_publish(post.approval_status)
        // A held draft is owed nothing. This stops the job being made; `CLAIM_TARGET` and the
        // worker's `refuse_held` stop an existing one.
        && !post.status.is_held()
        && !post.status.is_poll_terminal()
        && post.status != looptake_core::PostStatus::Publishing
        && post.render_status == looptake_core::RenderStatus::Ready
}

/// Everything in a publisher's dedupe key except the post.
///
/// Passed to `looptake_rearm_automation_publishers` as a parameter, so SQL does not spell the key.
/// [`the_prefix_is_the_key_without_its_post`] keeps it in step with [`post_publish_key`].
pub const POST_PUBLISH_KEY_PREFIX: &str = "post.publish:";

/// Publish a post.
///
/// `at` becomes the job's `run_at`; otherwise each early claim is a failed attempt and the post
/// dead-letters before it is due. The publisher still re-checks the post's own time.
#[must_use]
pub fn post_publish(
    id: JobId,
    workspace: WorkspaceId,
    post: PostId,
    at: Option<chrono::DateTime<chrono::Utc>>,
    sandbox: bool,
    interaction: Option<serde_json::Value>,
) -> NewJob {
    let mut payload = serde_json::json!({ "postId": post });
    if let Some(interaction) = interaction {
        payload["tiktokOptions"] = interaction;
    }
    // With this set, the publisher settles the target without opening the token vault.
    mark_sandbox(&mut payload, sandbox);
    NewJob {
        dedupe_key: Some(post_publish_key(post)),
        run_at: at,
        ..job(id, workspace, POST_PUBLISH, payload)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_render_carries_the_frame_limit() {
        let job = || {
            super::content_render(
                looptake_core::JobId::from_uuid(uuid::Uuid::nil()),
                looptake_core::WorkspaceId::from_uuid(uuid::Uuid::nil()),
                looptake_core::ContentId::from_uuid(uuid::Uuid::nil()),
                None,
                None,
                false,
                None,
            )
        };
        let stamped = super::with_limits(job());
        assert_eq!(stamped.payload["maxShortSide"], 2160);
    }
    use looptake_core::SeededEntropy;

    use super::*;

    fn ids() -> (JobId, WorkspaceId) {
        let entropy = SeededEntropy::for_tests(9);
        (JobId::generate(&entropy), WorkspaceId::generate(&entropy))
    }

    #[test]
    fn the_prefix_is_the_key_without_its_post() {
        // The SQL prefix and the key built here must agree, or a resume re-arms nothing.
        let post = PostId::generate(&SeededEntropy::for_tests(11));
        assert_eq!(
            post_publish_key(post),
            format!("{POST_PUBLISH_KEY_PREFIX}{post}")
        );
        assert!(
            post_publish_key(post).starts_with(POST_PUBLISH_KEY_PREFIX),
            "the re-arm matches `prefix || id` and would match nothing"
        );
        assert!(
            POST_PUBLISH_KEY_PREFIX.ends_with(':'),
            "a prefix that does not end at the separator matches other keys by accident"
        );
    }

    #[test]
    fn the_publish_key_is_the_one_the_worker_writes() {
        // The API and the worker both queue publishers; different keys would allow two live
        // publishers for one post. The crates share no helper, so read the worker's source.
        let worker = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../worker/src/jobs/render.rs"),
        )
        .expect("the worker's render module must be readable");
        assert!(
            worker.contains(r#"dedupe_key: Some(format!("post.publish:{post_id}")),"#),
            "the worker spells the publish key differently from `post_publish_key`, so a post can \
             hold two live publishers and a reschedule can move neither"
        );

        let (_, workspace) = ids();
        let post = PostId::generate(&SeededEntropy::for_tests(3));
        assert_eq!(
            post_publish_key(post),
            format!("post.publish:{post}"),
            "the key changed and the worker was not moved with it"
        );
        assert_eq!(
            post_publish(
                JobId::generate(&SeededEntropy::for_tests(4)),
                workspace,
                post,
                None,
                false,
                None
            )
            .dedupe_key,
            Some(post_publish_key(post)),
            "the producer and the mover would look for different jobs"
        );
    }

    #[test]
    fn the_kinds_are_unique() {
        // A duplicate string would make one handler shadow another.
        let unique: std::collections::BTreeSet<&&str> = ALL.iter().collect();
        assert_eq!(unique.len(), ALL.len());
    }

    #[test]
    fn a_webhook_event_is_deduplicated_on_what_it_is_about() {
        // Two concurrent reservations that both cross a threshold are one notification.
        let (job_id, workspace) = ids();
        let team = uuid::Uuid::from_u128(0x11);
        let first = webhook_deliver(
            job_id,
            workspace,
            "usage.threshold",
            &team,
            &serde_json::json!({}),
        );
        let second = webhook_deliver(
            job_id,
            workspace,
            "usage.threshold",
            &team,
            &serde_json::json!({ "threshold": 80 }),
        );
        assert_eq!(first.dedupe_key, second.dedupe_key);
        assert_eq!(first.payload["event"], serde_json::json!("usage.threshold"));
        assert!(
            first.priority.is_some_and(|priority| priority > 100),
            "a notification must not be claimed before a post that is due"
        );
        // A different event about the same team is a different notification.
        assert_ne!(
            first.dedupe_key,
            webhook_deliver(
                job_id,
                workspace,
                "post.failed",
                &team,
                &serde_json::json!({})
            )
            .dedupe_key
        );
    }

    #[test]
    fn a_repeated_analysis_is_one_crawl() {
        let (job_id, workspace) = ids();
        let first = brand_analyze(job_id, workspace, "https://example.com");
        let second = brand_analyze(job_id, workspace, "https://example.com/other");
        // The key is the workspace, not the URL.
        assert_eq!(first.dedupe_key, second.dedupe_key);
        assert!(
            first
                .dedupe_key
                .is_some_and(|key| key.contains(&workspace.to_string()))
        );
    }

    #[test]
    fn two_studio_renders_are_two_jobs_and_one_studio_render_is_one() {
        // Keyed on the content row: two paid renders stay two jobs, and a re-queue of the same
        // row (the worker's reconcile sweep) collapses into the live job.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(3);
        let first = ContentId::generate(&entropy);
        let second = ContentId::generate(&entropy);
        assert_ne!(first, second, "the fixture must mint two different pieces");

        let one = studio_render(job_id, workspace, first, uuid::Uuid::nil());
        let two = studio_render(job_id, workspace, second, uuid::Uuid::nil());
        // The exact key first, so a missing key fails with the right message.
        assert_eq!(
            one.dedupe_key.as_deref(),
            Some(format!("studio.render:{first}").as_str()),
            "a studio render is queued under no key, or under a key `apps/worker`'s sweep does \
             not spell the same way, which is a second live job for one row"
        );
        assert_ne!(
            one.dedupe_key, two.dedupe_key,
            "two paid renders collapsed into one job, which takes the money for both and produces \
             one video"
        );
        // A re-queue of the same row collapses.
        assert_eq!(
            one.dedupe_key,
            studio_render(job_id, workspace, first, uuid::Uuid::nil()).dedupe_key
        );
    }

    #[test]
    fn every_payload_is_a_camel_case_object() {
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(4);
        let payloads = [
            brand_analyze(job_id, workspace, "https://example.com").payload,
            content_render(
                job_id,
                workspace,
                ContentId::generate(&entropy),
                None,
                None,
                false,
                None,
            )
            .payload,
            post_publish(
                job_id,
                workspace,
                PostId::generate(&entropy),
                None,
                false,
                None,
            )
            .payload,
            media_ingest(
                job_id,
                workspace,
                ContentId::generate(&entropy),
                MediaSources {
                    video_url: Some("https://cdn.example/v.mp4"),
                    images: &[],
                    thumbnail_url: Some("https://cdn.example/cover.png"),
                },
                None,
                None,
                false,
                None,
            )
            .payload,
        ];
        for payload in payloads {
            let object = payload.as_object().expect("an object");
            assert!(!object.is_empty());
            for key in object.keys() {
                assert!(!key.contains('_'), "`{key}` is not camelCase");
            }
        }
    }

    #[test]
    fn every_job_that_reserves_usage_carries_the_block_that_releases_it() {
        // The runtime releases only from this block, including when the reclaimer buries a job.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(5);
        let content = ContentId::generate(&entropy);
        let influencer = InfluencerId::generate(&entropy);
        let video = VideoId::generate(&entropy);

        let jobs = [
            (
                studio_render(job_id, workspace, content, uuid::Uuid::nil()),
                content.as_uuid(),
            ),
            (
                influencer_preview(job_id, workspace, influencer),
                influencer.as_uuid(),
            ),
            (
                influencer_video(job_id, workspace, influencer, video),
                video.as_uuid(),
            ),
            (
                lab_item(job_id, workspace, video.as_uuid()),
                video.as_uuid(),
            ),
            // Nothing reserved, and still present: the row must still leave `rendering`.
            (
                content_render(job_id, workspace, content, None, None, false, None),
                content.as_uuid(),
            ),
        ];
        for (job, ref_id) in jobs {
            let block = job.payload.get("release").expect("a release block");
            assert_eq!(block["refId"], serde_json::json!(ref_id), "{}", job.kind);
            assert!(
                block["kind"]
                    .as_str()
                    .is_some_and(|kind| kind == RELEASE_CONTENT
                        || kind == RELEASE_INFLUENCER_VIDEO
                        || kind == RELEASE_INFLUENCER
                        || kind == RELEASE_LAB_ITEM),
                "{} names a subject the worker cannot parse",
                job.kind
            );
        }
    }

    #[test]
    fn a_media_ingest_names_the_urls_the_worker_has_to_fetch() {
        // The whole payload: these key names are the only contract with the worker.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(12);
        let content = ContentId::generate(&entropy);
        let post = PostId::generate(&entropy);
        let images = vec!["https://cdn.example/a.png".to_owned()];

        let job = media_ingest(
            job_id,
            workspace,
            content,
            MediaSources {
                video_url: Some("https://cdn.example/v.mp4"),
                images: &images,
                thumbnail_url: None,
            },
            Some(post),
            None,
            false,
            None,
        );

        assert_eq!(job.kind, MEDIA_INGEST);
        assert_eq!(job.payload["contentId"], serde_json::json!(content));
        assert_eq!(
            job.payload["videoUrl"],
            serde_json::json!("https://cdn.example/v.mp4")
        );
        assert_eq!(job.payload["images"], serde_json::json!(images));
        assert_eq!(job.payload["postId"], serde_json::json!(post));
        assert_eq!(
            job.payload.get("thumbnailUrl"),
            None,
            "a key nobody set must not appear, so an existing payload keeps its meaning"
        );
        // Nothing reserved and still present: the row must leave `pending` on burial.
        assert_eq!(
            job.payload["release"]["refId"],
            serde_json::json!(content.as_uuid())
        );
        // One transfer per content row.
        assert_eq!(
            job.dedupe_key.as_deref(),
            Some(format!("media.ingest:{content}").as_str())
        );
    }

    #[test]
    fn a_sandbox_marker_appears_only_when_the_credential_cannot_publish() {
        // Absent, not `false`, when the key is live.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(8);
        let post = PostId::generate(&entropy);

        let live = post_publish(job_id, workspace, post, None, false, None).payload;
        assert_eq!(
            live.get(SANDBOX),
            None,
            "a live key marked its publish sandboxed"
        );

        let sandboxed = post_publish(job_id, workspace, post, None, true, None).payload;
        assert_eq!(sandboxed[SANDBOX], serde_json::json!(true));

        // The flag survives launch -> render -> publish.
        let content = ContentId::generate(&entropy);
        let automation = looptake_core::AutomationId::generate(&entropy);
        assert_eq!(
            content_render(job_id, workspace, content, Some(post), None, true, None).payload
                [SANDBOX],
            serde_json::json!(true)
        );
        assert_eq!(
            automation_launch(job_id, workspace, automation, true, None, false).payload[SANDBOX],
            serde_json::json!(true)
        );
    }

    #[test]
    fn a_scheduled_publish_is_queued_for_the_instant_it_is_due() {
        // Queued for now, each early claim would be a failed attempt.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(6);
        let at = chrono::DateTime::parse_from_rfc3339("2026-09-01T15:00:00Z")
            .map(|value| value.with_timezone(&chrono::Utc))
            .expect("an instant");
        let queued = post_publish(
            job_id,
            workspace,
            PostId::generate(&entropy),
            Some(at),
            false,
            None,
        );
        assert_eq!(queued.run_at, Some(at));
        assert_eq!(
            post_publish(
                job_id,
                workspace,
                PostId::generate(&entropy),
                None,
                false,
                None
            )
            .run_at,
            None,
            "an `asap` post runs as soon as a worker is free"
        );
    }

    #[test]
    fn a_render_that_a_post_is_waiting_on_names_the_post_and_its_time() {
        // Without `postId`, nothing queues the publish after the render.
        let (job_id, workspace) = ids();
        let entropy = SeededEntropy::for_tests(7);
        let post = PostId::generate(&entropy);
        let at = chrono::DateTime::parse_from_rfc3339("2026-09-01T15:00:00Z")
            .map(|value| value.with_timezone(&chrono::Utc))
            .expect("an instant");
        let payload = content_render(
            job_id,
            workspace,
            ContentId::generate(&entropy),
            Some(post),
            Some(at),
            false,
            None,
        )
        .payload;
        assert_eq!(payload["postId"], serde_json::json!(post));
        assert_eq!(payload["publishAt"], serde_json::json!(at));
    }
}
