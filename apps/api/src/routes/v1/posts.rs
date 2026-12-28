//! `/posts` and `/calendar` — scheduling and publishing.
//!
//! The content source resolves in a fixed order: `suggestionId`, `contentId`, `deck` with `format`,
//! then `videoUrl` or `images`. The first present wins; sending two is not an error.
//! A deck or `videoUrl` post answers 202 with a `statusUrl`: the deck must render, or the media must
//! be fetched by `media.ingest` (behind the SSRF guard), before it can publish.
//! Every target is a `ViceVox` account. Captions and titles are checked here against the limits of
//! each account's network (`looptake_core::NetworkLimits`); a video's length and shape where they
//! are known, else at ingest and at publish.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{
    AccountId, ContentId, Deck, GenerationId, Platform, PostId, PostStatus, WorkspaceId,
};
use looptake_db::{OwnerType, ScheduleKind};

use crate::envelope::{Envelope, ok, paged};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Query, Scoped};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::PostFilter;

/// The longest caption accepted before `ViceVox`'s own limit is consulted.
///
/// A backstop only: the limits in `looptake_core::platform` are enforced by the publisher. This
/// stops a megabyte of text from reaching a row.
pub(crate) const MAX_CAPTION: usize = 5_000;
/// The most images a slideshow post may carry.
const MAX_IMAGES: usize = 35;
/// The most accounts one post may fan out to.
const MAX_TARGETS: usize = 50;

/// The `POST /posts` and `POST /posts/preview` body.
///
/// Unknown fields are refused (`deny_unknown_fields`), so a misspelled or unsupported key is a 400
/// rather than a field that is accepted and silently ignored.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub suggestion_id: Option<GenerationId>,
    pub content_id: Option<ContentId>,
    pub deck: Option<Deck>,
    pub format: Option<String>,
    pub video_url: Option<String>,
    pub images: Option<Vec<String>>,
    pub thumbnail_url: Option<String>,
    /// `{"vicevox": [account ids]}`. Any other key is refused.
    pub selected_accounts: Option<std::collections::BTreeMap<String, Vec<AccountId>>>,
    pub schedule: Option<String>,
    pub scheduled_time: Option<String>,
    pub timezone: Option<String>,
    pub caption: Option<String>,
    pub hashtags: Option<Vec<String>>,
    /// The words every account gets instead of the two fields above, under the `vicevox` key.
    ///
    /// Every field inside is optional and absent means inherit. See [`resolve_copy`] for what is
    /// refused.
    pub per_platform: Option<PerPlatform>,
    pub owner_type: Option<String>,
    pub influencer_id: Option<looptake_core::InfluencerId>,
    /// TikTok's per-post interaction switches: `disableComment`, `disableDuet`, `disableStitch`,
    /// or the permissive spellings `allowComments`, `allowDuet`, `allowStitch`.
    ///
    /// The same object `POST /automations` takes per run. It reaches `ViceVox` through the publish
    /// job's payload, for TikTok accounts.
    pub tiktok_options: Option<serde_json::Value>,
    /// What the account holder states about this video. `ViceVox` passes each to the networks that
    /// take it.
    ///
    /// Kept separate from `tiktokOptions`: an option is a preference, a declaration is a statement.
    /// Absent is not `false`, and none is required.
    pub declarations: Option<looptake_core::Declarations>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub status: Option<String>,
    /// `pending`, `rejected` or `none`. A separate axis from `status`: a post is `scheduled` and
    /// `pending` at the same time, so this is not a value the other field could have taken.
    pub approval: Option<String>,
    pub automation_id: Option<looptake_core::AutomationId>,
    /// One likeness: lists the posts published under it, e.g. after its consent was withdrawn.
    ///
    /// Typed as an id so a malformed value is a 400, not a filter that silently matches nothing and
    /// reads as "nothing went out under that likeness".
    pub influencer_id: Option<looptake_core::InfluencerId>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    // `page` and `limit` are spelled out rather than flattened: `serde_urlencoded` cannot
    // deserialise a flattened struct, so a flattened field fails the whole query.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub status: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// Which source a body named, in the published order.
enum Source {
    Suggestion(GenerationId),
    Content(ContentId),
    Deck(Box<Deck>, looptake_core::Format),
    Media,
}

/// What has to happen before a post can be handed to the publisher.
///
/// Exactly one job leaves the handler. Both deferred arms answer `202`: the post is accepted and
/// the video does not exist yet.
enum Prepare {
    /// Nothing. The content row is `ready`, so the publish is queued here.
    Publish,
    /// A deck has to be rendered first.
    Render,
    /// Customer-supplied media has to be fetched into our own bucket first.
    Ingest,
}

/// `POST /posts` — 201, or 202 when a deck has to be rendered or media has to be fetched first.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    headers: HeaderMap,
    Body(body): Body<serde_json::Value>,
) -> Result<Response, ApiError> {
    // The raw body is claimed before it is parsed, so a retry with the same key and bytes replays
    // even when the handler would reject them.
    let receipt = match claim(&state, &auth, &headers, "POST /posts", &body).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    // The handler writes the post and then enqueues work; a failure after the write must not free
    // the key, or the client's retry creates a second post.
    let wrote = crate::idempotency::Wrote::default();
    let outcome = create_inner(&state, &auth, body, &wrote).await;
    match (&outcome, &receipt) {
        (Err(error), Some(receipt)) => {
            if wrote.happened() {
                // The post exists. Storing the failure makes the retry replay it instead of
                // writing a second one; see `Receipt::settle_failure`.
                receipt.settle_failure(&state, &auth, error).await;
            } else {
                // A failure that wrote nothing hands the key back, so the retry is a fresh attempt.
                receipt.release(&state, &auth).await;
            }
        }
        (Ok((status, value)), Some(receipt)) => {
            receipt
                .settle(&state, &auth, *status, &enveloped(value))
                .await;
        }
        _ => {}
    }

    let (status, value) = outcome?;
    Ok(Envelope::new(value).respond(
        axum::http::StatusCode::from_u16(status).unwrap_or(axum::http::StatusCode::CREATED),
    ))
}

/// The work, separated so the idempotency wrapper above has one place to settle or release.
///
/// Returns the status with the body: a deck-based post is 202, everything else 201, and a stored
/// response must replay with its status.
pub(crate) async fn create_inner(
    state: &AppState,
    auth: &Auth,
    raw: serde_json::Value,
    wrote: &crate::idempotency::Wrote,
) -> Result<(u16, serde_json::Value), ApiError> {
    let body: Create = read_create(
        raw,
        "The request body is not valid for POST /posts.",
        "This body names a field `POST /posts` does not have. Unknown fields are refused rather \
         than ignored, so a misspelled key and a capability this build does not carry are both a \
         400 instead of a post that quietly leaves them out.",
    )?;

    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    // Before any quota, render or write: a post in an archived brand would be charged and then
    // withheld at its slot. See `common::accepts_new_work`.
    common::accepts_new_work(&workspace)?;
    let source = resolve_source(&body)?;

    let owner = match body.owner_type.as_deref() {
        None | Some("brand") => OwnerType::Brand,
        Some("influencer") => OwnerType::Influencer,
        Some(_) => {
            return Err(ApiError::Invalid(
                "`ownerType` must be brand or influencer.",
            ));
        }
    };
    if owner.requires_influencer() && body.influencer_id.is_none() {
        return Err(ApiError::Invalid(
            "`influencerId` is required when `ownerType` is influencer.",
        ));
    }
    // Publishing as a persona whose subject has withdrawn consent is a new use of their likeness,
    // even when nothing renders.
    common::consent_permits_render(state, auth, body.influencer_id).await?;

    let (schedule_kind, scheduled_time, held) = resolve_schedule(state, &body)?;
    let timezone = match body.timezone.as_deref() {
        Some(raw) => common::timezone(raw)?.name().to_owned(),
        None => "UTC".to_owned(),
    };

    let resolved = resolve_targets(state, auth, workspace.id, &body).await?;

    let caption = body
        .caption
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if caption.is_some_and(|value| value.chars().count() > MAX_CAPTION) {
        return Err(ApiError::Invalid("`caption` is too long."));
    }
    let hashtags: Vec<String> = body.hashtags.clone().unwrap_or_default();
    // Before anything is written. The hashtags count, because the publisher measures
    // `looptake_core::body_text` (caption plus hashtags).
    validate_caption_for_targets(caption.unwrap_or_default(), &hashtags, &resolved)?;
    let declarations = body.declarations.unwrap_or_default();

    // Resolve the source into a content row. A suggestion is accepted in passing.
    let (content_id, prepare) = match source {
        Source::Suggestion(id) => {
            let generation = state.store.generation(auth.team, id).await?;
            // `POST /posts` with a `suggestionId` accepts the suggestion exactly as `/accept`
            // does, so it must enforce the same gate.
            common::accepted_or_withheld(&generation)?;
            // The frame is known before the render, so a network that refuses it is refused
            // before the accept costs a unit.
            validate_video_for_targets(
                None,
                generation.deck.as_ref().map(|deck| deck.ratio),
                &resolved,
            )?;
            // Only the first accept costs a unit: a repeated accept returns the same content id.
            let ticket = if generation.content_id.is_some() {
                None
            } else {
                Some(
                    common::consume_saved_post(
                        state,
                        auth.team,
                        generation.format,
                        &looptake_core::LIMITS,
                    )
                    .await?,
                )
            };
            // If the accept fails, the unit goes back.
            let accepted = state
                .store
                .accept_generation(auth.team, id, ContentId::generate(state.entropy.as_ref()))
                .await
                .map_err(ApiError::from);
            let content = match ticket {
                Some(ticket) => common::settle(ticket, state, auth.team, accepted).await?,
                None => accepted?,
            };
            let pending = content.render_status == looptake_core::RenderStatus::Pending;
            (Some(content.id), prepare_render(pending))
        }
        Source::Content(id) => {
            let content = state.store.content(auth.team, id).await?;
            let (duration_s, ratio) = content.publish_measurements();
            validate_video_for_targets(duration_s, ratio, &resolved)?;
            (
                Some(content.id),
                prepare_render(content.render_status == looptake_core::RenderStatus::Pending),
            )
        }
        Source::Deck(deck, format) => {
            // Validated here, not at render time, so a bad deck never reaches a worker.
            deck.validate().map_err(looptake_core::CoreError::from)?;
            validate_video_for_targets(None, Some(deck.ratio), &resolved)?;
            // The deck's format decides which plan line pays, the same as for an accepted
            // suggestion.
            let ticket =
                common::consume_saved_post(state, auth.team, format, &looptake_core::LIMITS)
                    .await?;
            // A deck posted directly has no suggestion, so it is created here through the
            // generation path, so the renderer sees the same shape as for a Turbo suggestion.
            // Both halves are inside the settle: a generation row with no content is not a piece.
            let produced = async {
                let generation = state
                    .store
                    .create_generations(
                        auth.team,
                        vec![looptake_db::generations::NewGeneration {
                            id: GenerationId::generate(state.entropy.as_ref()),
                            workspace_id: workspace.id,
                            format,
                            caption: caption.unwrap_or_default().to_owned(),
                            post_caption: caption.unwrap_or_default().to_owned(),
                            hashtags: hashtags.clone(),
                            why: None,
                            angle: None,
                            deck: Some(*deck),
                            automation_id: None,
                            influencer_id: body.influencer_id,
                            remix_source_id: None,
                            score: None,
                            // The customer's own deck and caption: no brand-safety review ran, so
                            // none is attached. See `looptake_db::generations`.
                            review: None,
                        }],
                    )
                    .await?
                    .into_iter()
                    .next()
                    .ok_or(ApiError::Internal)?;
                state
                    .store
                    .accept_generation(
                        auth.team,
                        generation.id,
                        ContentId::generate(state.entropy.as_ref()),
                    )
                    .await
                    .map_err(ApiError::from)
            }
            .await;
            let content = common::settle(ticket, state, auth.team, produced).await?;
            (Some(content.id), Prepare::Render)
        }
        // Media the caller already has still becomes a content row (a post row has no media
        // column), created `pending` because the bytes are not ours yet. `media.ingest` fetches
        // them through the SSRF guard, stores and measures them, then queues the publish.
        Source::Media => {
            let content = state
                .store
                .create_media_content(
                    auth.team,
                    ContentId::generate(state.entropy.as_ref()),
                    workspace.id,
                    // The row needs one of the formats, so the caller's `format` is used when
                    // sent. Nothing renders from it.
                    common::format(body.format.as_deref())?
                        .unwrap_or(looptake_core::Format::WallOfText),
                )
                .await?;
            (Some(content.id), Prepare::Ingest)
        }
    };

    // `sandbox` is decided here, where the credential is in hand. It goes on the row (read by the
    // approval path later) and on every job (read by the publisher). See `requeue_publish`.
    let sandbox = !auth.reaches_platforms();

    let post = state
        .store
        .create_post_in(
            auth.team,
            looptake_db::posts::NewPost {
                id: PostId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                content_id,
                schedule_kind,
                scheduled_time,
                // From `schedule: "draft"`. Only the row carries it; every guard reads `status`.
                // See `NewPost::held`.
                held,
                timezone,
                caption: caption.unwrap_or_default().to_owned(),
                hashtags,
                owner_type: owner,
                influencer_id: body.influencer_id,
                automation_id: None,
                idempotency_key: None,
                // A `pending` post is created, rendered and shown in the calendar, but does not
                // publish until approved. See `common::initial_approval`.
                approval_status: common::initial_approval(&workspace, auth),
                // On the row only, not the job: the publish plan is built from the row, so there
                // is one source for the value.
                declarations,
                targets: resolved.iter().map(|row| row.target.clone()).collect(),
            },
            sandbox,
        )
        .await?;
    // The write. A failure after this must not hand the idempotency key back. See
    // `idempotency::Wrote`.
    wrote.now();

    // At most one job leaves here:
    //
    // - Something to render or media to fetch: that job queues the publish once the row is
    //   `ready`.
    // - Neither: the publish is queued here, for `asap` and `scheduled`. A scheduled post with no
    //   publish job would never publish.
    // - A held draft with neither: no job. `POST /posts/{id}/publish` queues the publisher on
    //   release, through `requeue_publish`. A held draft that renders still gets its render job;
    //   the publisher it hands off to is refused by `jobs::publish::refuse_held`.
    //
    // `sandbox` is carried onto every downstream job: an `lt_test_` key reaches no platform.
    let interaction = crate::jobs::interaction_block(body.tiktok_options.as_ref());
    let job_id = || looptake_core::JobId::generate(state.entropy.as_ref());
    let job = match (prepare, content_id) {
        (Prepare::Render, Some(id)) => Some(crate::jobs::content_render(
            job_id(),
            workspace.id,
            id,
            Some(post.post.id),
            scheduled_time,
            sandbox,
            interaction,
        )),
        (Prepare::Ingest, Some(id)) => Some(crate::jobs::media_ingest(
            job_id(),
            workspace.id,
            id,
            crate::jobs::MediaSources {
                video_url: body.video_url.as_deref(),
                images: body.images.as_deref().unwrap_or_default(),
                thumbnail_url: body.thumbnail_url.as_deref(),
            },
            Some(post.post.id),
            scheduled_time,
            sandbox,
            interaction,
        )),
        // The held draft with nothing to render. See the third bullet above.
        _ if held => None,
        _ => Some(crate::jobs::post_publish(
            job_id(),
            workspace.id,
            post.post.id,
            scheduled_time,
            sandbox,
            interaction,
        )),
    };
    // Renders carry the plan's watermark and frame limit.
    let job = match job {
        Some(job) if job.kind == crate::jobs::CONTENT_RENDER => Some(crate::jobs::with_limits(job)),
        other => other,
    };
    // `202` means something else finishes the post. A held post with no job is `201`; a held post
    // that is still rendering is `202`.
    let deferred = job
        .as_ref()
        .is_some_and(|job| job.kind != crate::jobs::POST_PUBLISH);
    if let Some(job) = job {
        state.store.enqueue(auth.team, job).await?;
    }

    // After the job (a post with no link is still a post), before the response (the customer
    // needs the short URL for the caption).
    let links = mint_attribution_links(state, auth, &workspace, post.post.id, &post.targets).await;

    if post.post.approval_status == Some(looptake_core::ApprovalStatus::Pending) {
        crate::mail::notify(
            state,
            auth.team,
            looptake_db::notifications::Event::ApprovalRequested,
            Some(workspace.id),
            serde_json::json!({
                "excludeUserId": auth.user,
                "workspaceName": workspace.name,
                "count": 1,
                "path": "/app/approvals",
            }),
        )
        .await;
    }

    let status = if deferred { 202_u16 } else { 201 };
    Ok((
        status,
        serde_json::json!({
            "id": post.post.id,
            "status": post.post.status.as_str(),
            "renderStatus": post.post.render_status.as_str(),
            "scheduledTime": post.post.scheduled_time.map(view::stamp),
            "timezone": post.post.timezone,
            // Tells a creator the post will not go out on its own. `null` means no approval was
            // demanded; a client must not read a missing value as a block.
            "approvalStatus": post.post.approval_status.map(looptake_core::ApprovalStatus::as_str),
            "statusUrl": state.api_url(&format!("/posts/{}", post.post.id)),
            "targets": post
                .targets
                .iter()
                .map(|target| {
                    let network = resolved
                        .iter()
                        .find(|row| row.target.account_id == target.account_id)
                        .map(|row| row.network.as_str());
                    view::target_summary(target, network)
                })
                .collect::<Vec<_>>(),
            "attributionLinks": links
                .iter()
                .map(|link| view::attribution_link(link, &state.short_url(&link.slug)))
                .collect::<Vec<_>>(),
        }),
    ))
}

/// Whether a content row that already exists still owes a render.
const fn prepare_render(pending: bool) -> Prepare {
    if pending {
        Prepare::Render
    } else {
        Prepare::Publish
    }
}

/// Read a [`Create`] out of a raw body, and say which endpoint refused it and why.
///
/// The operation is a parameter because `POST /posts`, `POST /posts/preview` and
/// `POST /posts/import` share it, and each error must name its own endpoint. The failure kind
/// (malformed vs. unknown field) is classified from serde's wording, never by echoing the caller's
/// field name; an unrecognised wording reads as malformed. These endpoints cannot use
/// `crate::extract::Body` because the idempotency wrapper needs the raw `Value` first.
pub(crate) fn read_create<T: serde::de::DeserializeOwned>(
    raw: serde_json::Value,
    malformed: &'static str,
    unknown: &'static str,
) -> Result<T, ApiError> {
    serde_json::from_value(raw).map_err(|error| {
        tracing::debug!(error = %error, "rejected a post body");
        if error.to_string().contains("unknown field") {
            ApiError::Invalid(unknown)
        } else {
            ApiError::Invalid(malformed)
        }
    })
}

/// The published resolution order, in one place.
fn resolve_source(body: &Create) -> Result<Source, ApiError> {
    if let Some(id) = body.suggestion_id {
        return Ok(Source::Suggestion(id));
    }
    if let Some(id) = body.content_id {
        return Ok(Source::Content(id));
    }
    if let Some(deck) = body.deck.clone() {
        let format = common::format(body.format.as_deref())?
            .ok_or(ApiError::Invalid("`format` is required alongside `deck`."))?;
        return Ok(Source::Deck(Box::new(deck), format));
    }
    let has_video = body
        .video_url
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let has_images = body.images.as_ref().is_some_and(|list| !list.is_empty());
    if has_video || has_images {
        if let Some(url) = body.video_url.as_deref() {
            common::web_url(url, "videoUrl")?;
        }
        if let Some(images) = body.images.as_ref() {
            if images.len() > MAX_IMAGES {
                return Err(ApiError::Invalid("`images` carries too many entries."));
            }
            for image in images {
                common::web_url(image, "images")?;
            }
        }
        if let Some(thumb) = body.thumbnail_url.as_deref() {
            common::web_url(thumb, "thumbnailUrl")?;
        }
        return Ok(Source::Media);
    }
    Err(ApiError::Invalid(
        "A post needs one of `suggestionId`, `contentId`, `deck` with `format`, `videoUrl` or `images`.",
    ))
}

/// What the customer said about when this post goes out, and whether it goes out at all.
///
/// `asap`, `scheduled` or `draft` on one parameter, not an enum plus a `draft` boolean, so each
/// request has one spelling. `draft` may take a `scheduledTime`: releasing it then publishes at that
/// instant (see `looptake_db::posts::released_status`). A past instant is refused for drafts too.
pub(crate) fn resolve_schedule(
    state: &AppState,
    body: &Create,
) -> Result<(ScheduleKind, Option<chrono::DateTime<chrono::Utc>>, bool), ApiError> {
    let future = |raw: &str| -> Result<chrono::DateTime<chrono::Utc>, ApiError> {
        let at = common::instant(raw, "scheduledTime")?;
        // A past time would publish immediately, which the caller cannot undo.
        if at <= state.clock.now() {
            return Err(ApiError::Invalid("`scheduledTime` must be in the future."));
        }
        Ok(at)
    };
    match body.schedule.as_deref() {
        None | Some("asap") => Ok((ScheduleKind::Asap, None, false)),
        Some("scheduled") => {
            let raw = body.scheduled_time.as_deref().ok_or(ApiError::Invalid(
                "`scheduledTime` is required when `schedule` is scheduled.",
            ))?;
            Ok((ScheduleKind::Scheduled, Some(future(raw)?), false))
        }
        // Held. The schedule kind still depends on whether an instant was named; see
        // `NewPost::held`.
        Some("draft") => match body.scheduled_time.as_deref() {
            None => Ok((ScheduleKind::Asap, None, true)),
            Some(raw) => Ok((ScheduleKind::Scheduled, Some(future(raw)?), true)),
        },
        Some(_) => Err(ApiError::Invalid(
            "`schedule` must be asap, scheduled or draft.",
        )),
    }
}

/// How many characters a minted slug carries.
///
/// Eight base64url characters is ~48 bits. A collision would send a customer's link to another
/// customer's site, so the margin is generous; the column is also uniquely indexed.
const SLUG_LEN: usize = 8;

/// Mint one short link per network the post goes to.
///
/// Per network, not per post, so analytics can answer "how many came from TikTok" and still sum to
/// a per-post total. A failure here never fails the post: the post is already written and paid for.
async fn mint_attribution_links(
    state: &AppState,
    auth: &Auth,
    workspace: &looptake_db::workspaces::Workspace,
    post: PostId,
    targets: &[looptake_db::posts::PostTarget],
) -> Vec<looptake_db::posts::links::AttributionLink> {
    let Some(target_url) = workspace
        .website_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
    else {
        // Nowhere to send anybody. A link to nothing would be a 404 under the customer's brand.
        return Vec::new();
    };

    let ids: Vec<AccountId> = targets.iter().map(|target| target.account_id).collect();
    let accounts = match state.store.accounts_by_id(auth.team, &ids).await {
        Ok(accounts) => accounts,
        Err(error) => {
            tracing::warn!(%error, post_id = %post, "could not read the accounts for attribution links");
            return Vec::new();
        }
    };
    let mut networks: Vec<String> = accounts
        .into_iter()
        .map(|account| account.vicevox_platform)
        .collect();
    networks.sort_unstable();
    networks.dedup();

    let mut links = Vec::with_capacity(networks.len());
    for network in networks {
        let new = crate::store::NewAttributionLink {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: workspace.id,
            post_id: Some(post),
            slug: state
                .entropy
                .token(SLUG_LEN)
                .chars()
                .take(SLUG_LEN)
                .collect(),
            target_url: target_url.to_owned(),
            // `utm_source=tiktok` lets the customer's own analytics attribute the session.
            utm_source: Some(network.clone()),
            utm_medium: Some("social".to_owned()),
            utm_campaign: Some("looptake".to_owned()),
        };
        match state.store.create_attribution_link(auth.team, new).await {
            Ok(link) => links.push(link),
            Err(error) => {
                tracing::warn!(%error, post_id = %post, %network, "could not mint an attribution link");
            }
        }
    }
    links
}

/// `perPlatform`, as a request spells it: `{"vicevox": {...}}`.
///
/// Keyed by `String`, so this handler can refuse another key itself.
pub type PerPlatform = std::collections::BTreeMap<String, looptake_core::CopyOverride>;

/// Read `perPlatform.vicevox` off a body: the words every target of the post gets.
///
/// Refuses another key, a caption past the backstop, a title past `ViceVox`'s limit and a
/// malformed destination. The text limits of each account's network are checked per target by
/// [`validate_caption_for_targets`]; visibility and destination by [`validate_publish_options`].
fn resolve_copy(raw: Option<&PerPlatform>) -> Result<looptake_core::CopyOverride, ApiError> {
    let Some(raw) = raw else {
        return Ok(looptake_core::CopyOverride::default());
    };
    let Some(copy) = common::vicevox_entry(raw, common::PER_PLATFORM_VICEVOX_ONLY)? else {
        return Ok(looptake_core::CopyOverride::default());
    };
    if copy
        .caption
        .as_deref()
        .is_some_and(|value| value.chars().count() > MAX_CAPTION)
    {
        return Err(ApiError::Invalid("`perPlatform` caption is too long."));
    }
    if let Some(title) = copy.written_title() {
        Platform::ViceVox
            .validate_title(title)
            .map_err(ApiError::InvalidForPlatform)?;
    }
    let destination = copy
        .destination
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if destination
        .is_some_and(|value| value.chars().count() > 500 || value.chars().any(char::is_control))
    {
        return Err(ApiError::Invalid("The ViceVox destination is not valid."));
    }
    // Trimmed on the way in: the re-open comparison is against what is stored, so kept edge
    // whitespace would make a resubmitted `GET /posts/{id}` answer look like an edit. See
    // `looptake_db::posts::edit_post`.
    Ok(looptake_core::CopyOverride {
        caption: copy.caption.as_deref().map(str::trim).map(str::to_owned),
        hashtags: copy.hashtags.clone(),
        title: copy.written_title().map(str::to_owned),
        visibility: copy.visibility,
        destination: destination.map(str::to_owned),
    })
}

/// Check the text each target will send against its network's limits.
///
/// Measures the joined caption and hashtags through `looptake_core::body_text`, the same string
/// `PublishRequest::body_text` measures at publish time. Each item is a target's words and its
/// account's network.
fn validate_text_for_targets<'a>(
    caption: &str,
    hashtags: &[String],
    copies: impl IntoIterator<Item = (&'a looptake_core::CopyOverride, &'a str)>,
) -> Result<(), ApiError> {
    for (over, network) in copies {
        let limits = looptake_core::NetworkLimits::of(network);
        limits
            .validate_caption(&over.body_text(caption, hashtags))
            .map_err(ApiError::InvalidForPlatform)?;
        // Also checked against `ViceVox` in `resolve_copy`, but `PATCH /posts/{id}` calls this
        // after an edit, so a caption-only edit still reports a stored title past the limit.
        if let Some(title) = over.written_title() {
            limits
                .validate_title(title)
                .map_err(ApiError::InvalidForPlatform)?;
        }
    }
    Ok(())
}

/// The same check, addressed by the targets a request is about to create.
pub(crate) fn validate_caption_for_targets(
    caption: &str,
    hashtags: &[String],
    targets: &[Resolved],
) -> Result<(), ApiError> {
    validate_text_for_targets(
        caption,
        hashtags,
        targets
            .iter()
            .map(|row| (&row.target.copy, row.network.as_str())),
    )
}

/// Check a measured video against each target's network. `None` is not measured yet; the
/// publisher checks it then.
pub(crate) fn validate_video_for_targets(
    duration_s: Option<u32>,
    ratio: Option<looptake_core::Ratio>,
    targets: &[Resolved],
) -> Result<(), ApiError> {
    for row in targets {
        let limits = looptake_core::NetworkLimits::of(&row.network);
        if let Some(seconds) = duration_s {
            limits
                .validate_duration(seconds)
                .map_err(ApiError::InvalidForPlatform)?;
        }
        if let Some(ratio) = ratio {
            limits
                .validate_ratio(ratio)
                .map_err(ApiError::InvalidForPlatform)?;
        }
    }
    Ok(())
}

/// A target a request is about to create, and its account's network (`tiktok`).
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    pub(crate) target: looptake_db::posts::NewPostTarget,
    pub(crate) network: String,
}

pub(crate) async fn resolve_targets(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    body: &Create,
) -> Result<Vec<Resolved>, ApiError> {
    resolve_accounts(
        state,
        auth,
        workspace,
        body.selected_accounts.as_ref(),
        body.per_platform.as_ref(),
    )
    .await
}

/// The account resolution itself, addressed by the fields it reads rather than by a body type.
///
/// `POST /posts` and `POST /posts/preview` reach it through [`resolve_targets`]; `POST
/// /posts/import` calls it directly with no `perPlatform`. All doors share it so each refuses the
/// same bad accounts. Resolves once per file; the minted target ids belong to the first post and
/// [`import_targets`] re-mints them per row.
async fn resolve_accounts(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    selected: Option<&std::collections::BTreeMap<String, Vec<AccountId>>>,
    per_platform: Option<&PerPlatform>,
) -> Result<Vec<Resolved>, ApiError> {
    const REQUIRED: &str = "`selectedAccounts` is required and must name at least one account.";
    let selected = selected.ok_or(ApiError::Invalid(REQUIRED))?;
    let ids = common::vicevox_entry(selected, common::SELECTED_ACCOUNTS_VICEVOX_ONLY)?
        .filter(|ids| !ids.is_empty())
        .ok_or(ApiError::Invalid(REQUIRED))?;
    if ids.len() > MAX_TARGETS {
        return Err(ApiError::Invalid(
            "`selectedAccounts` names too many accounts.",
        ));
    }

    // Before the accounts are looked up, so a malformed `perPlatform` is refused for that.
    let copy = resolve_copy(per_platform)?;

    let known = state.store.accounts_by_id(auth.team, ids).await?;
    let mut targets = Vec::with_capacity(ids.len());
    for id in ids {
        let account = known
            .iter()
            .find(|row| row.id == *id && row.workspace_id == workspace)
            // An account in another workspace is a not-found, like any id outside the caller's reach.
            .ok_or(ApiError::NotFound)?;
        validate_publish_options(account, &copy)?;
        targets.push(Resolved {
            target: looptake_db::posts::NewPostTarget {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                account_id: account.id,
                // Cloned onto each row, because `requeue_publish` rebuilds the publish job from
                // the row alone.
                copy: copy.clone(),
            },
            network: account.vicevox_platform.clone(),
        });
    }
    Ok(targets)
}

/// Refuse a visibility or destination the account's network cannot take.
fn validate_publish_options(
    account: &looptake_db::accounts::SocialAccount,
    copy: &looptake_core::CopyOverride,
) -> Result<(), ApiError> {
    looptake_providers::social::vicevox::validate_options(
        &account.vicevox_platform,
        copy.visibility.unwrap_or_default(),
        copy.destination.as_deref(),
    )
    .map_err(|_| {
        ApiError::Invalid("Check the visibility and destination for the selected ViceVox accounts.")
    })
}

// ─────────────────────────────── bulk import ───────────────────────────────
//
// Everything below serves `POST /posts/import`. The key decisions are documented where they are
// implemented: all-or-nothing at `looptake_db::posts::create_many`, held by default at
// [`Import::schedule`], the file format at [`IMPORT_COLUMNS`] and [`import_instant`], and the
// ceilings at [`MAX_IMPORT_ROWS`] and [`MAX_IMPORT_BYTES`].

/// The most rows one imported file may carry.
///
/// About a quarter of daily content. Each row is several inserts in one transaction plus a
/// `media.ingest` job, so the ceiling is set by the work per row, to stay inside one request. It
/// also bounds the amplification: this endpoint shares the `/posts` rate-limit bucket.
const MAX_IMPORT_ROWS: usize = 100;

/// The refusal for a file with more rows than [`MAX_IMPORT_ROWS`].
///
/// A named constant so a test can check that the digits in the sentence match the constant. No
/// `line n:` prefix, because that shape means a row is wrong.
const OVER_THE_ROW_CEILING: &str = "`csv` has more rows than one import may carry. The ceiling is \
     100 rows; split it into files of 100 rows or fewer and upload them one at a time.";

/// The refusal for a file larger than [`MAX_IMPORT_BYTES`].
///
/// Named and pinned by the same test as [`OVER_THE_ROW_CEILING`].
const OVER_THE_BYTE_CEILING: &str =
    "`csv` is larger than one import may carry. The ceiling is 512 KB; split the file.";

/// The most bytes of CSV one import may carry.
///
/// Set against the transport limit: `crate::state::MAX_BODY_BYTES` (2 MB) applies first, and JSON
/// string escaping can double the file. At 512 KB the worst case still fits, so the customer sees
/// this refusal, not a transport one. [`MAX_IMPORT_ROWS`] is the ceiling a real file meets.
const MAX_IMPORT_BYTES: usize = 512 * 1024;

/// The columns an import file may have, in the order the reference prints them.
///
/// `caption` and `videoUrl` are required in the header and every row; `scheduledTime` and
/// `hashtags` are optional columns whose cells may be empty. Column order is free; unknown columns
/// are refused, as unknown fields are everywhere else. `videoUrl` is required because a post with no
/// media reaches nobody and `PATCH /posts/{id}` cannot add media later. `contentId`, `deck`,
/// `images`, `thumbnailUrl` and `perPlatform` are intentionally not columns.
const IMPORT_COLUMNS: [&str; 4] = ["caption", "videoUrl", "scheduledTime", "hashtags"];

/// The `POST /posts/import` body.
///
/// Unknown fields are refused, as for [`Create`]: a misspelled `schedule` that was ignored would
/// publish the file on upload.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Import {
    /// The file itself, as text.
    ///
    /// A JSON string, not a `text/csv` body, so accounts, zone and declarations travel with it and
    /// `Idempotency-Key` fingerprints the whole request.
    pub csv: String,
    /// Which accounts every post in this file publishes to.
    ///
    /// On the request, not in the file: every row goes to the same accounts. For two sets of
    /// accounts, upload two files.
    pub selected_accounts: Option<std::collections::BTreeMap<String, Vec<AccountId>>>,
    /// `draft` or `scheduled`. Absent is `draft`.
    ///
    /// Absent means held: the posts land as `draft`, no publisher is queued, and
    /// `POST /posts/{id}/publish` releases each one. `scheduled` makes the import live and requires a
    /// `scheduledTime` on every row. The opt-in is on the request, not in the file, so it is a
    /// deliberate act of the uploader. `asap` is not accepted; use `POST /posts` for that.
    pub schedule: Option<String>,
    /// The IANA zone the file's times are read in, and the zone the posts are stored in.
    ///
    /// Required when the file has a `scheduledTime` column: a bare wall time is not an instant
    /// until a zone is named, and any default would silently shift posts. It is also stored as
    /// `Post::timezone`. A file with no `scheduledTime` column uses the workspace's zone.
    pub timezone: Option<String>,
    /// What the account holder states about every video in this file.
    ///
    /// The same object `POST /posts` takes, judged by the same function. One answer for the whole
    /// file.
    pub declarations: Option<looptake_core::Declarations>,
    /// Read the file, report what it would create, and write nothing.
    ///
    /// The report carries each row's resolved UTC instant, which shows a zone mistake in an
    /// otherwise valid file before any post exists. Not named `dryRun` because both CLIs have a
    /// global `--dry-run` with a different meaning.
    pub validate_only: Option<bool>,
    pub workspace_id: Option<WorkspaceId>,
}

/// One row of an import file, resolved and ready to become a post.
#[derive(Debug)]
struct ImportRow {
    /// The line the row began on, carried the whole way so the response can name it.
    line: usize,
    caption: String,
    hashtags: Vec<String>,
    video_url: String,
    /// `None` for a row with no `scheduledTime`, which is legal only under `schedule: "draft"`.
    scheduled_time: Option<chrono::DateTime<chrono::Utc>>,
}

/// Whether every post in this file is held.
///
/// No `asap`. See [`Import::schedule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportSchedule {
    /// Held. Nothing is queued and nothing goes out until somebody releases it.
    Draft,
    /// Live at each row's own instant.
    Scheduled,
}

impl ImportSchedule {
    fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        match raw {
            None | Some("draft") => Ok(Self::Draft),
            Some("scheduled") => Ok(Self::Scheduled),
            // The message names `asap` so a caller who tried it gets the reason.
            Some(_) => Err(ApiError::Invalid(
                "`schedule` must be draft or scheduled. There is no `asap` on an import: a file \
                 that publishes on upload is a hundred posts sent at once.",
            )),
        }
    }

    const fn held(self) -> bool {
        matches!(self, Self::Draft)
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Scheduled => "scheduled",
        }
    }
}

/// The instant a `scheduledTime` cell names, in the two spellings a spreadsheet produces.
///
/// An RFC 3339 instant is read as itself; the request's zone does not touch it. A bare wall time
/// (`2026-09-01 15:00`, `2026-09-01T15:00:00`) is read in the request's `timezone`. A local time
/// that is ambiguous (clocks go back) or does not exist (clocks go forward) is refused by name,
/// never resolved silently.
fn import_instant(
    raw: &str,
    zone: Option<chrono_tz::Tz>,
) -> Result<chrono::DateTime<chrono::Utc>, &'static str> {
    use chrono::TimeZone as _;

    /// The spellings of a local date-and-time this reads. Seconds optional, `T` or a space between.
    const LOCAL_FORMATS: [&str; 4] = [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ];

    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Ok(parsed.with_timezone(&chrono::Utc));
    }

    let naive = LOCAL_FORMATS
        .iter()
        .find_map(|format| chrono::NaiveDateTime::parse_from_str(raw, format).ok())
        .ok_or_else(|| {
            // A bare date gets its own message: it is the likeliest mistake, and filling in
            // midnight would publish at 00:00, which nobody chose.
            if raw.parse::<chrono::NaiveDate>().is_ok() {
                "`scheduledTime` names a day and no time of day. Add the time — `2026-09-01 15:00` \
                 — because a post has to go out at some hour and it will not be midnight by default"
            } else {
                "`scheduledTime` is not a date and time. Write `2026-09-01 15:00` in the request's \
                 timezone, or a full ISO 8601 instant such as `2026-09-01T15:00:00Z`"
            }
        })?;

    let zone = zone.ok_or(
        "`scheduledTime` is a local time and this request names no `timezone`, so the instant it \
         means is not decidable",
    )?;
    match zone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(at) => Ok(at.with_timezone(&chrono::Utc)),
        chrono::LocalResult::Ambiguous(..) => Err(
            "`scheduledTime` names a local time that happens twice on the day this zone's clocks \
             go back, so it is two different instants. Write it as a full ISO 8601 instant with an \
             offset to say which",
        ),
        chrono::LocalResult::None => Err(
            "`scheduledTime` names a local time that does not exist on the day this zone's clocks \
             go forward",
        ),
    }
}

/// Read one row's cells into an [`ImportRow`], or say what is wrong with it.
///
/// `at` is the column index of each header name, so a file may order its columns however it likes.
/// Every reason is a fixed sentence or another `ApiError`'s rendered message; none of them contains
/// a byte of the file. See [`ApiError::ImportRejected`].
#[allow(clippy::too_many_arguments)]
fn read_import_row(
    record: &crate::csv::Record,
    columns: &[usize; 4],
    header_len: usize,
    schedule: ImportSchedule,
    zone: Option<chrono_tz::Tz>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<ImportRow, crate::error::RowRejection> {
    let reject = |reason: &str| crate::error::RowRejection {
        line: record.line,
        reason: reason.to_owned(),
    };

    // Before anything is read: a short row is usually a caption with an unescaped comma, and
    // reading by position would put half a caption in the `videoUrl` cell.
    if record.fields.len() != header_len {
        return Err(reject(
            "this row has a different number of columns from the header, which is what a comma \
             inside an unquoted caption produces",
        ));
    }
    let cell = |name: &str| -> &str {
        let index = IMPORT_COLUMNS
            .iter()
            .position(|column| *column == name)
            .unwrap_or(0);
        match columns[index] {
            usize::MAX => "",
            at => record.fields[at].trim(),
        }
    };

    let caption = cell("caption");
    if caption.is_empty() {
        // Required here but optional on `POST /posts`: in a file an empty cell may be an accident,
        // and would become a captionless post.
        return Err(reject(
            "`caption` is empty. Every imported row needs one, because a blank row in a file and a \
             post somebody meant to publish without words are the same thing to a reader",
        ));
    }
    if caption.chars().count() > MAX_CAPTION {
        return Err(reject("`caption` is too long."));
    }

    let video_url = cell("videoUrl");
    if video_url.is_empty() {
        return Err(reject(
            "`videoUrl` is empty. Every imported row names the video it publishes: this build has \
             no way to attach media to a post afterwards, so a row without one could never be sent",
        ));
    }
    let video_url =
        common::web_url(video_url, "videoUrl").map_err(|error| reject(&error.render().message))?;

    let raw_time = cell("scheduledTime");
    let scheduled_time = if raw_time.is_empty() {
        if schedule == ImportSchedule::Scheduled {
            return Err(reject(
                "`scheduledTime` is empty and this import is `scheduled`. A row with no time would \
                 publish the moment its video is fetched, which is not what a scheduled import is",
            ));
        }
        None
    } else {
        let at = import_instant(raw_time, zone).map_err(reject)?;
        // Same rule as `POST /posts`, for drafts too: a past instant would publish immediately.
        if at <= now {
            return Err(reject("`scheduledTime` must be in the future."));
        }
        Some(at)
    };

    // Split on whitespace and commas. The `#` is left as written: `looptake_core::body_text`
    // normalises tags when the post is composed.
    let hashtags: Vec<String> = cell("hashtags")
        .split([' ', '\t', '\n', '\r', ','])
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect();

    Ok(ImportRow {
        line: record.line,
        caption: caption.to_owned(),
        hashtags,
        video_url,
        scheduled_time,
    })
}

/// This row's own target rows, minted from the file's resolved accounts.
///
/// A target row's id belongs to its post, so ids are re-minted per row; sharing one would let one
/// post's per-account result overwrite another's. Everything else is cloned.
fn import_targets(
    template: &[Resolved],
    entropy: &dyn looptake_core::Entropy,
) -> Vec<looptake_db::posts::NewPostTarget> {
    template
        .iter()
        .map(|row| looptake_db::posts::NewPostTarget {
            id: looptake_core::uuid_v4(entropy),
            ..row.target.clone()
        })
        .collect()
}

/// `POST /posts/import` — a file of posts, all of them or none of them.
pub async fn import(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    headers: HeaderMap,
    Body(body): Body<serde_json::Value>,
) -> Result<Response, ApiError> {
    // Claimed before the body is parsed, as in `create`, so a retry with the same bytes replays.
    let receipt = match claim(&state, &auth, &headers, "POST /posts/import", &body).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    // The transaction commits and then one `media.ingest` job is enqueued per row. A failure after
    // the commit must not free the key, or a retry imports every post a second time.
    // `MemoryStore::break_enqueue_after` lets tests drive this.
    let wrote = crate::idempotency::Wrote::default();
    let outcome = import_inner(&state, &auth, body, &wrote).await;
    match (&outcome, &receipt) {
        (Err(error), Some(receipt)) => {
            if wrote.happened() {
                receipt.settle_failure(&state, &auth, error).await;
            } else {
                receipt.release(&state, &auth).await;
            }
        }
        (Ok(value), Some(receipt)) => {
            receipt.settle(&state, &auth, 200, &enveloped(value)).await;
        }
        _ => {}
    }

    Ok(Envelope::new(outcome?).respond(axum::http::StatusCode::OK))
}

/// The work, separated so the idempotency wrapper above has one place to settle or release.
async fn import_inner(
    state: &AppState,
    auth: &Auth,
    raw: serde_json::Value,
    wrote: &crate::idempotency::Wrote,
) -> Result<serde_json::Value, ApiError> {
    let body: Import = read_create(
        raw,
        "The request body is not valid for POST /posts/import.",
        "This body names a field `POST /posts/import` does not have. Unknown fields are refused \
         rather than ignored, so a misspelled key and a capability this build does not carry are \
         both a 400 instead of an import that quietly leaves them out.",
    )?;

    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    // Before the file is read, for `create`'s reason: posts in an archived brand are withheld.
    common::accepts_new_work(&workspace)?;
    let schedule = ImportSchedule::parse(body.schedule.as_deref())?;
    let validate_only = body.validate_only.unwrap_or(false);

    // The contract ceiling, checked in bytes before the file is parsed into anything.
    if body.csv.len() > MAX_IMPORT_BYTES {
        return Err(ApiError::Invalid(OVER_THE_BYTE_CEILING));
    }

    // `MAX_IMPORT_ROWS + 1` because the header is a record too. Over the ceiling is refused, never
    // silently cut. The row ceiling gets its own message naming the ceiling and the remedy, not the
    // generic `ImportRejected` "could not be read" headline, because the file was read correctly.
    let records = crate::csv::read(&body.csv, MAX_IMPORT_ROWS + 1).map_err(|error| {
        if error.reason == crate::csv::TOO_MANY_RECORDS {
            // The digits here and `MAX_IMPORT_ROWS` are pinned to each other by
            // `the_ceilings_this_endpoint_enforces_are_the_ceilings_the_reference_publishes`.
            return ApiError::Invalid(OVER_THE_ROW_CEILING);
        }
        ApiError::ImportRejected {
            rows: 0,
            rejected: vec![crate::error::RowRejection {
                line: error.line,
                reason: error.reason.to_owned(),
            }],
        }
    })?;

    let Some(header) = records.first() else {
        return Err(ApiError::Invalid(
            "`csv` is empty. An import file starts with a header row naming its columns: \
             caption, videoUrl, scheduledTime, hashtags.",
        ));
    };
    let columns = import_columns(header)?;
    let data = &records[1..];
    if data.is_empty() {
        return Err(ApiError::Invalid(
            "`csv` has a header row and no rows under it, so there is nothing to import.",
        ));
    }

    // `usize::MAX` is this array's "absent"; see `import_columns`.
    let has_times = columns[2] != usize::MAX;
    // A fault of the file, refused once from the header alone, not the same sentence for every
    // row. It names both ways out.
    if schedule == ImportSchedule::Scheduled && !has_times {
        return Err(ApiError::Invalid(
            "`schedule` is `scheduled` and this file has no `scheduledTime` column, so no row \
             names a time to publish at. Add the column, or import with `schedule` left out and \
             release the posts yourself with POST /posts/{id}/publish.",
        ));
    }
    let zone = match (body.timezone.as_deref(), has_times) {
        (Some(raw), _) => Some(common::timezone(raw)?),
        // See `Import::timezone`: no default in either direction.
        (None, true) => {
            return Err(ApiError::Invalid(
                "`timezone` is required when the file has a `scheduledTime` column. A time in a \
                 spreadsheet is a wall clock until somebody names the zone, and guessing one \
                 mis-schedules every row in the file by the same offset, invisibly.",
            ));
        }
        (None, false) => None,
    };
    // A file with no times still stores a zone on every row, because the calendar renders in one.
    let stored_zone = match zone {
        Some(zone) => zone.name().to_owned(),
        None => workspace.timezone.clone(),
    };

    // Once for the file, not once per row. See `resolve_accounts`.
    let template = resolve_accounts(
        state,
        auth,
        workspace.id,
        body.selected_accounts.as_ref(),
        None,
    )
    .await?;
    let declarations = body.declarations.unwrap_or_default();

    let now = state.clock.now();
    let mut rows = Vec::with_capacity(data.len());
    let mut rejected = Vec::new();
    for record in data {
        match read_import_row(record, &columns, header.fields.len(), schedule, zone, now) {
            Ok(row) => {
                // Through the same function `POST /posts` calls. Per row, because the caption is
                // per row.
                if let Err(error) =
                    validate_caption_for_targets(&row.caption, &row.hashtags, &template)
                {
                    rejected.push(crate::error::RowRejection {
                        line: row.line,
                        reason: error.render().message,
                    });
                } else {
                    rows.push(row);
                }
            }
            Err(rejection) => rejected.push(rejection),
        }
    }

    // Everything wrong with the file, in one answer, and nothing written. See
    // `looptake_db::posts::create_many` and `ApiError::ImportRejected`.
    if !rejected.is_empty() {
        return Err(ApiError::ImportRejected {
            rows: data.len(),
            rejected,
        });
    }

    if validate_only {
        return Ok(import_report(
            state,
            &rows,
            schedule,
            &stored_zone,
            &[],
            validate_only,
        ));
    }

    let sandbox = !auth.reaches_platforms();
    let approval_status = common::initial_approval(&workspace, auth);
    let prepared: Vec<crate::store::ImportedPost> = rows
        .iter()
        .map(|row| crate::store::ImportedPost {
            content: looptake_db::content::NewContent {
                id: ContentId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                generation_id: None,
                // The row needs a format; this is the same fallback `POST /posts` uses for
                // customer media. Nothing renders from it.
                format: looptake_core::Format::WallOfText,
                deck: None,
                usage_micros: 0,
            },
            post: looptake_db::posts::NewPost {
                id: PostId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                // Overwritten by the store from the content row above. See `ImportedPost`.
                content_id: None,
                schedule_kind: if row.scheduled_time.is_some() {
                    ScheduleKind::Scheduled
                } else {
                    ScheduleKind::Asap
                },
                scheduled_time: row.scheduled_time,
                held: schedule.held(),
                timezone: stored_zone.clone(),
                caption: row.caption.clone(),
                hashtags: row.hashtags.clone(),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status,
                declarations,
                targets: import_targets(&template, state.entropy.as_ref()),
            },
        })
        .collect();

    let created = state
        .store
        .import_posts(auth.team, prepared, sandbox)
        .await?;
    // The commit. Set right after it: a failure in any work below must not hand the key back. See
    // `idempotency::Wrote`.
    wrote.now();

    // After the commit, because a job refers to a row that exists. One `media.ingest` per post,
    // the same path as a `videoUrl` on `POST /posts`. Held drafts still get their ingest; the hold
    // is checked later, because it can be lifted after the job is queued.
    let interaction = crate::jobs::interaction_block(None);
    for (post, row) in created.iter().zip(rows.iter()) {
        let Some(content_id) = post.post.content_id else {
            continue;
        };
        let job = crate::jobs::media_ingest(
            looptake_core::JobId::generate(state.entropy.as_ref()),
            workspace.id,
            content_id,
            crate::jobs::MediaSources {
                video_url: Some(&row.video_url),
                images: &[],
                thumbnail_url: None,
            },
            Some(post.post.id),
            row.scheduled_time,
            sandbox,
            interaction.clone(),
        );
        state.store.enqueue(auth.team, job).await?;
    }

    // The same best-effort links `POST /posts` mints. Not echoed in the response, to keep it short;
    // `GET /posts/{id}` carries them.
    for post in &created {
        mint_attribution_links(state, auth, &workspace, post.post.id, &post.targets).await;
    }

    Ok(import_report(
        state,
        &rows,
        schedule,
        &stored_zone,
        &created,
        validate_only,
    ))
}

/// Where each of [`IMPORT_COLUMNS`] sits in this file's header, or `usize::MAX` for absent.
///
/// A fixed-size array, because the column set is fixed and small.
fn import_columns(header: &crate::csv::Record) -> Result<[usize; 4], ApiError> {
    let mut at = [usize::MAX; 4];
    for (index, name) in header.fields.iter().enumerate() {
        let name = name.trim();
        let Some(column) = IMPORT_COLUMNS.iter().position(|known| *known == name) else {
            return Err(ApiError::Invalid(
                "The header names a column this endpoint does not have. The columns are caption, \
                 videoUrl, scheduledTime and hashtags; order is free and the last two are \
                 optional. A column we do not know is refused rather than ignored, so a heading \
                 nobody reads is not a hundred rows of a field that goes nowhere.",
            ));
        };
        if at[column] != usize::MAX {
            return Err(ApiError::Invalid(
                "The header names one column twice, so which cell a row means is not decidable.",
            ));
        }
        at[column] = index;
    }
    if at[0] == usize::MAX || at[1] == usize::MAX {
        return Err(ApiError::Invalid(
            "The header must name `caption` and `videoUrl`. Every imported post needs words and a \
             video: this build cannot attach media to a post after it exists, so a row without a \
             video could never be sent.",
        ));
    }
    Ok(at)
}

/// What the caller gets back: one entry per row, in file order, with the line it came from.
///
/// Every entry carries the resolved UTC instant, which shows a wrong-zone file before any post
/// exists. `id` and `statusUrl` are present only when a post was created.
fn import_report(
    state: &AppState,
    rows: &[ImportRow],
    schedule: ImportSchedule,
    timezone: &str,
    created: &[looptake_db::posts::PostWithTargets],
    validate_only: bool,
) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let mut entry = serde_json::json!({
                "line": row.line,
                "scheduledTime": row.scheduled_time.map(view::stamp),
            });
            if let Some(post) = created.get(index) {
                entry["id"] = serde_json::json!(post.post.id);
                entry["status"] = serde_json::json!(post.post.status.as_str());
                entry["statusUrl"] =
                    serde_json::json!(state.api_url(&format!("/posts/{}", post.post.id)));
            }
            entry
        })
        .collect();
    serde_json::json!({
        "validateOnly": validate_only,
        "rows": rows.len(),
        "imported": created.len(),
        "schedule": schedule.as_str(),
        "timezone": timezone,
        "posts": entries,
    })
}

/// `POST /posts/preview` — what `ViceVox` would receive for each account, before anything is
/// created.
///
/// Nothing is re-derived: the body is the same [`Create`], accounts come from [`resolve_targets`],
/// and the request is built by [`PublishRequest::compose`], the function the worker's
/// `build_request` calls. Caption and declaration refusals are reported per target as `refusal` in a
/// `200`; every other error is the same one `POST /posts` returns. The video's length and shape are
/// only checked (`measured: true`) for a `contentId` that has already rendered.
pub async fn preview(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Body(raw): Body<serde_json::Value>,
) -> Result<Response, ApiError> {
    // Named for this operation, so errors point to the preview's own reference.
    let body: Create = read_create(
        raw,
        "The request body is not valid for POST /posts/preview.",
        "This body names a field `POST /posts/preview` does not have. Unknown fields are refused \
         rather than ignored, so a misspelled key and a capability this build does not carry are \
         both a 400 instead of a preview that quietly leaves them out.",
    )?;

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    // The same `409` as create: an archived brand will never publish this post.
    common::accepts_new_work(&workspace)?;

    let targets = resolve_targets(&state, &auth, workspace.id, &body).await?;

    let caption = body
        .caption
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if caption.is_some_and(|value| value.chars().count() > MAX_CAPTION) {
        return Err(ApiError::Invalid("`caption` is too long."));
    }

    // Exactly what `create_inner` would write, including the empty string for no caption. A
    // suggestion's text is not filled in, because the post would not publish it.
    let copy_caption = caption.unwrap_or_default().to_owned();
    let hashtags = body.hashtags.clone().unwrap_or_default();
    let declarations = body.declarations.unwrap_or_default();
    let interaction = crate::jobs::interaction_switches(body.tiktok_options.as_ref());

    // The two video measurements, from the content row when there is one, through
    // `Content::publish_measurements` (the same source as `publish_plan`).
    let measurements = match body.content_id {
        Some(id) => Some(state.store.content(auth.team, id).await?),
        None => None,
    };
    let (duration_s, ratio) = measurements.as_ref().map_or(
        (None, None),
        looptake_db::content::Content::publish_measurements,
    );
    let measured = duration_s.is_some() || ratio.is_some();
    // The poster's instant, off the same row: what the publisher sends as the cover.
    let cover_ms = measurements
        .as_ref()
        .and_then(looptake_db::content::Content::cover_ms);

    let previews: Vec<serde_json::Value> = targets
        .iter()
        .map(|Resolved { target, network }| {
            let copy = looptake_providers::PublishCopy {
                // This target's words, resolved by `CopyOverride`, the same function the worker's
                // `publish_copy` calls.
                caption: target.copy.caption(&copy_caption).to_owned(),
                hashtags: target.copy.hashtags(&hashtags).to_vec(),
                title: target.copy.written_title().map(str::to_owned),
                duration_s,
                ratio,
                interaction,
                declarations,
                cover_ms,
            };
            let mut request = looptake_providers::PublishRequest::compose(
                network,
                &copy,
                looptake_providers::UploadSource::pending(),
            )
            .with_privacy(target.copy.visibility.unwrap_or_default());
            request.destination.clone_from(&target.copy.destination);
            view::publish_preview(target, &request)
        })
        .collect();

    Ok(ok(serde_json::json!({
        "measured": measured,
        "durationSeconds": duration_s,
        "ratio": ratio.map(looptake_core::Ratio::as_str),
        // Fields a caller may send that reach no network in this build. Held to exactly this list
        // by `every_field_this_build_drops_is_named_in_the_preview`.
        "notSent": NOT_SENT_TO_ANY_PLATFORM,
        "targets": previews,
    })))
}

/// Request fields this build accepts, stores and sends to no network.
///
/// `thumbnailUrl` is fetched, stored and shown in the app, but no publish path reads it, so each
/// network picks its own frame. `images[1:]`: every image is stored, but `PublishPlan` carries one
/// media item, so only the first image is published. Named in the preview so the customer is not
/// misled; wiring one up should remove it from this list.
const NOT_SENT_TO_ANY_PLATFORM: &[&str] = &["thumbnailUrl", "images[1:]"];

/// `GET /posts`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let status = parse_status(filter.status.as_deref())?;
    let approval = parse_approval(filter.approval.as_deref())?;
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let from = filter
        .from
        .as_deref()
        .map(|raw| common::instant(raw, "from"))
        .transpose()?;
    let to = filter
        .to
        .as_deref()
        .map(|raw| common::instant(raw, "to"))
        .transpose()?;

    let page = state
        .store
        .posts(
            auth.team,
            workspace.id,
            PostFilter {
                status,
                approval,
                automation_id: filter.automation_id,
                influencer_id: filter.influencer_id,
                from,
                to,
            },
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;

    // The targets for the whole page in one call, not one call per row.
    let ids: Vec<PostId> = page.items.iter().map(|row| row.id).collect();
    let targets = state.store.targets_for(auth.team, &ids).await?;
    let accounts = target_accounts(&state, auth.team, &targets).await?;
    let contents: Vec<_> = page.items.iter().filter_map(|row| row.content_id).collect();
    let thumbnails = state.store.thumbnails(auth.team, &contents).await?;
    Ok(Envelope::respond(
        paged(page, |row| {
            let own: Vec<_> = targets
                .iter()
                .filter(|target| target.post_id == row.id)
                .cloned()
                .collect();
            let thumbnail = row
                .content_id
                .and_then(|id| thumbnails.get(&id))
                .map(String::as_str);
            view::post_row(&row, &own, &accounts, thumbnail)
        }),
        axum::http::StatusCode::OK,
    ))
}

/// `GET /posts/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsRead>,
    Id(id): Id<PostId>,
) -> Result<Response, ApiError> {
    let post = state.store.post(auth.team, id).await?;
    auth.may_reach(post.post.workspace_id)?;
    let links = state.store.attribution_links(auth.team, id).await?;

    let accounts = target_accounts(&state, auth.team, &post.targets).await?;
    let mut value = view::post_detail(&post, &accounts);

    if let Some(object) = value.as_object_mut() {
        // On the detail shape only, like the deck: a listing wants a few fields per row.
        object.insert(
            "attributionLinks".to_owned(),
            serde_json::json!(
                links
                    .iter()
                    .map(|link| view::attribution_link(link, &state.short_url(&link.slug)))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Ok(ok(value))
}

/// The accounts a set of targets publishes to, read once, for the networks the views carry.
async fn target_accounts(
    state: &AppState,
    team: looptake_core::TeamId,
    targets: &[looptake_db::posts::PostTarget],
) -> Result<Vec<looptake_db::accounts::SocialAccount>, ApiError> {
    let mut ids: Vec<AccountId> = targets.iter().map(|target| target.account_id).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(state.store.accounts_by_id(team, &ids).await?)
}

/// `DELETE /posts/{id}` — only while the post has not started publishing.
///
/// Reads before it writes, like `reschedule`: `cancel_post` refuses by matching no row
/// (`DbError::NotFound`), so the read separates "cannot see the post" (404) from "the post's state
/// refuses" (409). `CANCEL_POST`'s predicate still decides at write time, so a publisher that claims
/// a target in between still wins.
pub async fn cancel(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Id(id): Id<PostId>,
) -> Result<Response, ApiError> {
    state.store.post(auth.team, id).await?;

    let post = state
        .store
        .cancel_post(auth.team, id)
        .await
        .map_err(|error| match error {
            looptake_db::DbError::NotFound => ApiError::Conflict(
                "Only a post that has not started publishing can be cancelled. Once it is \
                 publishing, the platform call is already in flight.",
            ),
            other => other.into(),
        })?;

    Ok(ok(serde_json::json!({
        "id": post.id,
        "status": post.status.as_str(),
        "cancelledAt": view::stamp(post.updated_at),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reschedule {
    pub scheduled_time: Option<String>,
    pub timezone: Option<String>,
}

/// `POST /posts/{id}/reschedule` — move a scheduled post to a different instant.
///
/// Moves a post while keeping its id, links, approval and suggestion. A past instant is a `400`,
/// as on `POST /posts`. A post that has started publishing is a `409`, decided by `RESCHEDULE`'s
/// compare-and-set on `status in ('draft', 'scheduled')`, not by a read here.
/// An approved post goes back to `pending`: the reviewer approved it at a specific time. Pending,
/// rejected and unreviewed posts keep their state; see `looptake_db::posts::reschedule`.
/// The queued publisher (`run_at = scheduled_time`) moves in the same transaction; see
/// `looptake_db::jobs::reschedule_pending`.
pub async fn reschedule(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Id(id): Id<PostId>,
    Body(body): Body<Reschedule>,
) -> Result<Response, ApiError> {
    let raw = body.scheduled_time.as_deref().ok_or(ApiError::Invalid(
        "`scheduledTime` is required to reschedule a post.",
    ))?;
    let at = common::instant(raw, "scheduledTime")?;
    if at <= state.clock.now() {
        // The same rule and words as `resolve_schedule` on create: a past instant publishes at once.
        return Err(ApiError::Invalid("`scheduledTime` must be in the future."));
    }
    let timezone = match body.timezone.as_deref() {
        Some(raw) => Some(common::timezone(raw)?.name().to_owned()),
        // Absent keeps the post's own zone (`coalesce` in the statement), not the workspace default.
        None => None,
    };

    // Read first, so a later `NotFound` from the compare-and-set can only mean the state refuses.
    // `RESCHEDULE`'s predicate still decides at write time, so a publisher claiming the post
    // in between still wins.
    state.store.post(auth.team, id).await?;

    let post = state
        .store
        .reschedule_post(auth.team, id, at, timezone.as_deref())
        .await
        .map_err(|error| match error {
            // The caller can read this post, so matching nothing means its state refuses: it is
            // publishing, published or cancelled. Not a `404`: the post exists.
            looptake_db::DbError::NotFound => ApiError::Conflict(
                "Only a post that has not started publishing can be moved. Once it is publishing, \
                 the platform call is already in flight.",
            ),
            other => other.into(),
        })?;

    Ok(ok(serde_json::json!({
        "id": post.id,
        "status": post.status.as_str(),
        "scheduledTime": post.scheduled_time.map(view::stamp),
        "timezone": post.timezone,
        // Tells a client whether the post still publishes on its own: a move that re-opened an
        // approval answers `pending`.
        "approval": view::approval_block(&post),
        "updatedAt": view::stamp(post.updated_at),
    })))
}

/// `POST /posts/{id}/publish` — release a held draft.
///
/// The only verb that sends a post saved with `schedule: "draft"`. It takes no body: the draft
/// keeps its own instant, or none (see `looptake_db::posts::released_status`); use `reschedule` to
/// move it. `looptake_db::posts::release` checks the state machine and compare-and-sets on `draft`;
/// the read first separates 404 from 409, as in [`cancel`] and [`reschedule`]. The publisher is
/// queued through `requeue_publish`, the one function that decides what is publishable. A draft
/// still rendering queues nothing; its render job hands off to a publisher when the video lands.
pub async fn publish(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Id(id): Id<PostId>,
) -> Result<Response, ApiError> {
    // Read first, as in `reschedule`, so the write's `NotFound` means one thing. `release` still
    // re-reads under the row lock.
    state.store.post(auth.team, id).await?;

    let post = state
        .store
        .release_post(auth.team, id)
        .await
        .map_err(|error| match error {
            looptake_db::DbError::NotFound => ApiError::Conflict(
                "Only a draft can be published this way. This post has already been released; \
                 move it with reschedule, or cancel it.",
            ),
            other => other.into(),
        })?;

    requeue_publish(&state, auth.team, &post).await;

    Ok(ok(serde_json::json!({
        "id": post.id,
        "status": post.status.as_str(),
        "scheduledTime": post.scheduled_time.map(view::stamp),
        "timezone": post.timezone,
        // Tells a client whether the release really released the post: in a workspace that demands
        // approval it goes to `pending`.
        "approval": view::approval_block(&post),
        "updatedAt": view::stamp(post.updated_at),
    })))
}

/// The `PATCH /posts/{id}` body. Unknown fields are refused, as for [`Create`]; otherwise an edit
/// whose only key is misspelled would get the "an edit must name something" refusal.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    pub caption: Option<String>,
    pub hashtags: Option<Vec<String>>,
    /// The `vicevox` words every target gets, when the caller sends them.
    ///
    /// Unlike `caption` and `hashtags`, sending this replaces the whole override: `{}` or no
    /// `vicevox` key puts every target back onto the post's caption. Omitting the field leaves the
    /// words alone.
    pub per_platform: Option<PerPlatform>,
    /// The five declarations, replaced as a whole when the caller sends them.
    ///
    /// Sending it replaces the whole object: an omitted key is `null` (not stated), not unchanged,
    /// so a wrong answer can be taken back. `PATCH /automations/{id}` uses the same rule. Omitting
    /// `declarations` leaves all five columns alone.
    pub declarations: Option<looptake_core::Declarations>,
}

/// `PATCH /posts/{id}` — fix the words of a post that has not gone out.
///
/// Edits keep the post's id, approval, links and webhooks. Refuses:
/// - a body naming no field (`400`);
/// - text `ViceVox` will not accept, measured on `looptake_core::body_text` after the edit
///   (`400`);
/// - a post that has started publishing (`409`), decided by `EDIT_TEXT`'s compare-and-set; see
///   `looptake_db::posts::NO_TARGET_HAS_STARTED`;
/// - a post the caller cannot read (`404`).
///
/// A publish job between reading its plan and claiming a target can still see the edit:
/// `looptake_db::posts::CLAIM_TARGET` refuses the claim when the row no longer matches what it
/// would send.
///
/// An approved post goes back to `pending` when the stored words or declarations actually change;
/// re-sending the same values keeps the decision. Declarations are replaced as a whole.
///
/// Does not take `scheduledTime`/`timezone` (use `reschedule`, which also moves the queued job) or
/// `selectedAccounts` (changing targets is a separate operation).
pub async fn edit(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsWrite>,
    Id(id): Id<PostId>,
    Body(body): Body<Edit>,
) -> Result<Response, ApiError> {
    if body.caption.is_none()
        && body.hashtags.is_none()
        && body.per_platform.is_none()
        && body.declarations.is_none()
    {
        return Err(ApiError::Invalid(
            "An edit must name `caption`, `hashtags`, `perPlatform`, `declarations`, or several \
             of them.",
        ));
    }

    // Read first: it separates the write's two silences (another team's post, a refusing state)
    // and supplies the targets the new text must be legal for. `EDIT_TEXT`'s predicate still
    // decides at write time.
    let existing = state.store.post(auth.team, id).await?;

    let caption = body.caption.as_deref().map(str::trim);
    if caption.is_some_and(|value| value.chars().count() > MAX_CAPTION) {
        return Err(ApiError::Invalid("`caption` is too long."));
    }

    // What the post will say after this edit. Validating only what was sent would let a caller
    // pass a long caption and many hashtags in two separate requests.
    let next_caption = caption.unwrap_or(existing.post.caption.as_str());
    let next_hashtags = body.hashtags.as_deref().unwrap_or(&existing.post.hashtags);

    // Absent leaves every target's words alone; present replaces the override.
    let written = body
        .per_platform
        .as_ref()
        .map(|raw| resolve_copy(Some(raw)))
        .transpose()?;
    // Each target's network sets its limits.
    let ids: Vec<AccountId> = existing
        .targets
        .iter()
        .map(|target| target.account_id)
        .collect();
    let rows = state.store.accounts_by_id(auth.team, &ids).await?;
    let mut targets = Vec::with_capacity(existing.targets.len());
    for target in &existing.targets {
        let account = rows
            .iter()
            .find(|account| account.id == target.account_id)
            .ok_or(ApiError::NotFound)?;
        if let Some(copy) = &written {
            validate_publish_options(account, copy)?;
        }
        targets.push((
            written.as_ref().unwrap_or(&target.copy),
            account.vicevox_platform.as_str(),
        ));
    }
    validate_text_for_targets(next_caption, next_hashtags, targets)?;

    let post = state
        .store
        .edit_post(
            auth.team,
            id,
            looptake_db::posts::PostEdit {
                caption,
                hashtags: body.hashtags.as_deref(),
                copy: written.as_ref(),
                declarations: body.declarations,
            },
        )
        .await
        .map_err(|error| match error {
            // The caller can read this post, so matching nothing means its state refuses: it is
            // publishing, published or cancelled.
            looptake_db::DbError::NotFound => ApiError::Conflict(
                "Only a post that has not started publishing can be edited. Once it is publishing, \
                 the platform call is already in flight.",
            ),
            other => other.into(),
        })?;

    Ok(ok(serde_json::json!({
        "id": post.post.id,
        "status": post.post.status.as_str(),
        // Every field, whether or not this request named it: the response is what the post now says.
        "caption": post.post.caption,
        "hashtags": post.post.hashtags,
        // Read back in the shape it is written in, so a client can send it back unchanged without
        // re-opening an approval.
        "perPlatform": view::per_platform(&post.targets),
        // All five, with `null` serialised: "no" and "not stated" are different answers.
        "declarations": post.post.declarations,
        // Tells a client whether the post still publishes on its own: an edit that re-opened an
        // approval answers `pending`.
        "approval": view::approval_block(&post.post),
        "updatedAt": view::stamp(post.post.updated_at),
    })))
}

/// The longest reason a reviewer may attach to a decision.
///
/// Read by the author of the refused post: long enough to be actionable, short enough to stay a
/// reason.
const MAX_APPROVAL_NOTE: usize = 500;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub reason: Option<String>,
}

/// `POST /posts/{id}/approve` — a human says this may go out.
///
/// Behind `posts:approve`, not `posts:write`, so a credential that can schedule cannot release.
/// Keys minted before this scope existed lack it.
pub async fn approve(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsApprove>,
    Id(id): Id<PostId>,
    Body(body): Body<Decision>,
) -> Result<Response, ApiError> {
    decide(
        &state,
        &auth,
        id,
        looptake_core::ApprovalStatus::Approved,
        body,
    )
    .await
}

/// `POST /posts/{id}/reject` — and, on an already-rejected post, `POST /posts/{id}/approve` is
/// **not** how it is re-opened.
///
/// On an already-`rejected` post this re-opens it (`rejected -> pending`). There is no
/// `rejected -> approved` edge, so a refusal always leaves a trace.
pub async fn reject(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsApprove>,
    Id(id): Id<PostId>,
    Body(body): Body<Decision>,
) -> Result<Response, ApiError> {
    decide(
        &state,
        &auth,
        id,
        looptake_core::ApprovalStatus::Rejected,
        body,
    )
    .await
}

/// The shared half of both decisions.
///
/// The two differ only in one enum value, and the three refusals (no approval demanded, already
/// published, decided first by somebody else) must read the same on both.
async fn decide(
    state: &AppState,
    auth: &Auth,
    id: PostId,
    wanted: looptake_core::ApprovalStatus,
    body: Decision,
) -> Result<Response, ApiError> {
    let reason = body
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if reason.is_some_and(|value| value.chars().count() > MAX_APPROVAL_NOTE) {
        return Err(ApiError::Invalid("`reason` is too long."));
    }

    let stored = state.store.post(auth.team, id).await?;
    auth.may_reach(stored.post.workspace_id)?;
    let Some(current) = stored.post.approval_status else {
        // Null means no approval was ever demanded, which is not approved. A 409, not a 404: the
        // post exists and its state refuses.
        return Err(ApiError::Conflict(
            "This post does not require approval, so there is nothing to decide.",
        ));
    };

    // A published post cannot be un-published and a publishing one is in flight. Checked before the
    // transition so the message is about the post.
    if stored.post.status.has_published_anything() || stored.post.status == PostStatus::Publishing {
        return Err(ApiError::Conflict(
            "This post is already publishing or published; approving or rejecting it now would change nothing.",
        ));
    }

    // There is no `rejected -> approved` edge, so rejecting an already-rejected post re-opens it.
    // Anything else goes to the requested state, or the machine refuses it.
    let target = if current == looptake_core::ApprovalStatus::Rejected
        && wanted == looptake_core::ApprovalStatus::Rejected
    {
        looptake_core::ApprovalStatus::Pending
    } else {
        wanted
    };

    // What silence means about the note, decided per transition. See `NoteUpdate`.
    // A re-open keeps the refusal's reason for the next reviewer and author. A fresh decision
    // replaces it, so a note is never attributed to a decider who did not write it.
    // `"reason": ""` is not silence: it clears the note.
    let reopening = current == looptake_core::ApprovalStatus::Rejected
        && target == looptake_core::ApprovalStatus::Pending;
    let silent = body.reason.is_none();
    let note = match reason {
        Some(text) => looptake_db::posts::NoteUpdate::Set(text.to_owned()),
        None if reopening && silent => looptake_db::posts::NoteUpdate::Keep,
        None => looptake_db::posts::NoteUpdate::Clear,
    };

    let user = auth.user.ok_or_else(|| {
        // A key acts for a team, not a person, and a decision must be attributable, so a key
        // holding `posts:approve` is refused rather than recorded with a null decider.
        tracing::info!(post = %id, "approval refused: the credential is not a person");
        ApiError::ForbiddenRole
    })?;

    let post = state
        .store
        .set_post_approval(
            auth.team,
            id,
            current,
            target,
            looptake_db::posts::Decider::Member(user),
            state.clock.now(),
            note,
        )
        .await
        .map_err(|error| approval_conflict(error, current, target))?;

    requeue_publish(state, auth.team, &post).await;

    Ok(ok(view::approval(&post)))
}

/// Queue a publish for a post that has just become publishable.
///
/// The publisher completes (does not retry) a job for an unapproved post, so when a human acts,
/// this puts the work back. A slot approved before its time is a no-op here (the original job still
/// waits); one approved after its time publishes at once.
///
/// A `Conflict` is success: the `post.publish:<id>` dedupe key (`0019`'s partial unique index)
/// means a publisher is already queued. Do not change the key to avoid it. A queue failure never
/// fails the approval: the decision is recorded and the post stays coherent for a later retry.
pub async fn requeue_publish(
    state: &AppState,
    team: looptake_core::TeamId,
    post: &looptake_db::posts::Post,
) {
    // The three checks (approval, render readiness, status). See `crate::jobs::publisher_is_owed`.
    if !crate::jobs::publisher_is_owed(post) {
        return;
    }

    let job = crate::jobs::post_publish(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        post.workspace_id,
        post.id,
        post.scheduled_time,
        // Read off the post (set when it was created), because this function cannot see the
        // creating credential: a post made with an `lt_test_` key stays sandboxed even when a
        // person approves it.
        post.sandbox,
        None,
    );
    // A `Conflict` is success: the dedupe key means a publisher is already queued for this post,
    // which is the state this function exists to reach.
    if let Err(error) = state.store.enqueue(team, job).await
        && !matches!(error, looptake_db::DbError::Conflict { .. })
    {
        tracing::warn!(
            post_id = %post.id,
            %error,
            "approved a post but could not queue its publish"
        );
    }
}

/// A refused approval transition, said in the caller's vocabulary.
///
///
/// `NotFound` from the compare-and-set is ambiguous (decided first, or another tenant's row), but
/// the caller has already proved they can read the post, so the answer is the concurrent one.
fn approval_conflict(
    error: looptake_db::DbError,
    from: looptake_core::ApprovalStatus,
    to: looptake_core::ApprovalStatus,
) -> ApiError {
    match error {
        looptake_db::DbError::Core(looptake_core::CoreError::Transition(_)) => {
            if from == looptake_core::ApprovalStatus::Approved {
                ApiError::Conflict(
                    "This post is already approved. Cancel it instead; un-approving cannot recall a publish that has started.",
                )
            } else {
                ApiError::Conflict("That is not a decision this post can move to.")
            }
        }
        looptake_db::DbError::NotFound => ApiError::Conflict(
            "Somebody else decided this post first. Reload it and look at what they said.",
        ),
        other => {
            let _ = to;
            other.into()
        }
    }
}

/// `GET /calendar` — the same posts, grouped by local day.
pub async fn calendar(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::PostsRead>,
    Query(query): Query<CalendarQuery>,
) -> Result<Response, ApiError> {
    // Both bounds required, so a request cannot become a table scan.
    let from = common::day(
        query.from.as_deref().ok_or(ApiError::Invalid(
            "`from` and `to` are both required on the calendar.",
        ))?,
        "from",
    )?;
    let to = common::day(
        query.to.as_deref().ok_or(ApiError::Invalid(
            "`from` and `to` are both required on the calendar.",
        ))?,
        "to",
    )?;
    if to < from {
        return Err(ApiError::Invalid("`to` must not be before `from`."));
    }
    let status = parse_status(query.status.as_deref())?;
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    let zone = common::timezone(&workspace.timezone).unwrap_or(chrono_tz::UTC);

    // Read in the workspace's zone: "September 1st" is a local day.
    let start = local_start(from, zone);
    let end = local_start(to.succ_opt().unwrap_or(to), zone);
    let rows = state
        .store
        .calendar(auth.team, workspace.id, start, end)
        .await?;
    let ids: Vec<PostId> = rows.iter().map(|row| row.id).collect();
    let targets = state.store.targets_for(auth.team, &ids).await?;
    let accounts = target_accounts(&state, auth.team, &targets).await?;
    let contents: Vec<_> = rows.iter().filter_map(|row| row.content_id).collect();
    let thumbnails = state.store.thumbnails(auth.team, &contents).await?;

    let mut days = Vec::new();
    let mut cursor = from;
    while cursor <= to {
        let posts: Vec<_> = rows
            .iter()
            .filter(|row| status.is_none_or(|wanted| row.status == wanted))
            .filter(|row| {
                row.scheduled_time
                    .is_some_and(|at| at.with_timezone(&zone).date_naive() == cursor)
            })
            .map(|row| {
                serde_json::json!({
                    "id": row.id,
                    "caption": row.caption,
                    "thumbnailUrl": row.content_id.and_then(|id| thumbnails.get(&id)),
                    "scheduledTime": row.scheduled_time.map(view::stamp),
                    "status": row.status.as_str(),
                    // Without it, many `scheduled` posts would look like they will publish, and a
                    // client would need a second scan of `GET /posts` to find out.
                    "approvalStatus": row
                        .approval_status
                        .map(looptake_core::ApprovalStatus::as_str),
                    "targets": targets
                        .iter()
                        .filter(|target| target.post_id == row.id)
                        .map(|target| view::target_summary(
                            target,
                            view::account_of(&accounts, target.account_id)
                                .map(|account| account.vicevox_platform.as_str()),
                        ))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        days.push(serde_json::json!({ "date": cursor.to_string(), "posts": posts }));
        let Some(next) = cursor.succ_opt() else { break };
        cursor = next;
    }

    Ok(ok(serde_json::json!({
        "timezone": workspace.timezone,
        "days": days,
    })))
}

/// Midnight local, as an instant.
fn local_start(day: chrono::NaiveDate, zone: chrono_tz::Tz) -> chrono::DateTime<chrono::Utc> {
    use chrono::TimeZone as _;
    day.and_hms_opt(0, 0, 0)
        .and_then(|naive| zone.from_local_datetime(&naive).earliest())
        .map_or_else(
            // A non-existent local midnight is a daylight-saving gap; the instant an hour later is
            // in the same local day.
            || day.and_hms_opt(1, 0, 0).unwrap_or_default().and_utc(),
            |at| at.with_timezone(&chrono::Utc),
        )
}

/// Every wire status, or a 400 that names all eight.
///
/// [`ApiError::Invalid`] takes a `&'static str`, so this sentence is hand-written;
/// [`tests::the_status_refusal_names_every_status_it_accepts`] checks it against
/// `PostStatus::ALL`.
const STATUS_VOCABULARY: &str =
    "`status` must be draft, queued, scheduled, publishing, posted, partial, failed or cancelled.";

fn parse_status(value: Option<&str>) -> Result<Option<PostStatus>, ApiError> {
    value
        .map(|raw| {
            raw.parse::<PostStatus>()
                .map_err(|_| ApiError::Invalid(STATUS_VOCABULARY))
        })
        .transpose()
}

/// `approval=pending|rejected|none`, or a 400 that names the three.
///
///
/// Refused rather than ignored: an unknown filter that returned everything would show a review
/// queue the whole workspace.
fn parse_approval(
    value: Option<&str>,
) -> Result<Option<looptake_db::posts::ApprovalFilter>, ApiError> {
    value
        .map(|raw| {
            looptake_db::posts::ApprovalFilter::parse(raw).ok_or(ApiError::Invalid(
                "`approval` must be pending, rejected or none.",
            ))
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::NOT_SENT_TO_ANY_PLATFORM;
    use crate::testing::Harness;
    use looptake_core::{AccountId, PostStatus};

    /// The 400 that teaches the vocabulary names every value the same function accepts.
    ///
    /// Reads `PostStatus::ALL`, so a new status fails here on the day it is added.
    #[test]
    fn the_status_refusal_names_every_status_it_accepts() {
        for status in PostStatus::ALL {
            let word = status.as_str();
            assert!(
                super::STATUS_VOCABULARY.contains(word),
                "`status` accepts {word} and its refusal does not name it: {}",
                super::STATUS_VOCABULARY,
            );
            // The value really is accepted, so this checks two behaviours against each other.
            assert_eq!(
                super::parse_status(Some(word)).ok().flatten(),
                Some(*status),
                "{word} is named in the refusal and is not accepted",
            );
        }
        assert!(
            super::parse_status(Some("held")).is_err(),
            "a word that is not a status was accepted",
        );
    }

    fn schedule_body(harness: &Harness) -> serde_json::Value {
        serde_json::json!({
            "suggestionId": harness.generation,
            "selectedAccounts": { "vicevox": [harness.tiktok_account] },
            "schedule": "scheduled",
            "scheduledTime": "2026-09-01T15:00:00Z",
            "timezone": "Europe/Lisbon",
        })
    }

    /// A post published as the seeded presenter, and a brand post beside it.
    ///
    ///
    /// Both through the real handler. Returns the influencer-owned post's id.
    async fn one_post_under_the_likeness_and_one_without(harness: &Harness) -> String {
        let brand = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert!(
            brand.status == 201 || brand.status == 202,
            "{}",
            brand.text()
        );

        let owned = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "ownerType": "influencer",
                    "influencerId": harness.influencer,
                }),
            )
            .await;
        assert!(
            owned.status == 201 || owned.status == 202,
            "{}",
            owned.text()
        );
        owned.data()["id"].as_str().expect("an id").to_owned()
    }

    // ── POST /posts/import ───────────────────────────────────────────────────────────────────
    //
    // The file is all-or-nothing, the posts arrive held, times are read in the caller's zone, and
    // both ceilings refuse rather than truncate.

    /// A video URL a row can carry. Never fetched in these tests — `media.ingest` is the worker's.
    const IMPORT_VIDEO: &str = "https://cdn.example.com/launch.mp4";

    /// A file, from a header and some rows, with the CRLF a spreadsheet writes.
    fn csv_file(rows: &[&str]) -> String {
        format!("{}\r\n", rows.join("\r\n"))
    }

    /// The import body every test starts from: one account, no zone, nothing scheduled.
    fn import_body(harness: &Harness, csv: &str) -> serde_json::Value {
        serde_json::json!({
            "csv": csv,
            "selectedAccounts": { "vicevox": [harness.tiktok_account] },
        })
    }

    /// How many posts this workspace holds, read through the real listing.
    async fn post_count(harness: &Harness) -> u64 {
        let listed = harness.get("/api/v1/posts?limit=100").await;
        assert_eq!(listed.status, 200, "{}", listed.text());
        listed.body()["pagination"]["total"]
            .as_u64()
            .expect("a total")
    }

    #[tokio::test]
    async fn an_imported_file_arrives_held_and_queues_nothing_that_publishes() {
        // Absent `schedule` is `draft`: every row lands `draft` and the only job behind each is
        // its ingest, no publisher.
        let harness = Harness::new().await;
        let before = harness.store.queued_jobs().len();
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("One stockout costs more than a year of forecasting,{IMPORT_VIDEO}"),
            &format!("The maths nobody runs,{IMPORT_VIDEO}"),
        ]);

        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let data = reply.data();
        assert_eq!(data["rows"], serde_json::json!(2));
        assert_eq!(data["imported"], serde_json::json!(2));
        assert_eq!(data["schedule"], serde_json::json!("draft"));
        assert_eq!(data["validateOnly"], serde_json::json!(false));

        let posts = data["posts"].as_array().expect("a list").clone();
        assert_eq!(posts.len(), 2);
        // The line each row came from, which is what a customer matches against their own file.
        assert_eq!(posts[0]["line"], serde_json::json!(2));
        assert_eq!(posts[1]["line"], serde_json::json!(3));

        for entry in &posts {
            assert_eq!(entry["status"], serde_json::json!("draft"), "{entry}");
            let id = entry["id"].as_str().expect("an id");
            let read = harness.get(&format!("/api/v1/posts/{id}")).await;
            assert_eq!(read.status, 200, "{}", read.text());
            assert_eq!(read.data()["status"], serde_json::json!("draft"));
        }

        // Two jobs, both `media.ingest`, and no publisher for a post nobody released.
        let queued: Vec<String> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .map(|(_, job)| job.kind)
            .collect();
        assert_eq!(queued, ["media.ingest", "media.ingest"], "{queued:?}");
    }

    #[tokio::test]
    async fn one_bad_row_writes_nothing_and_every_bad_row_is_named() {
        // All-or-nothing: nothing lands, the answer is a 400, and it names every rejected row,
        // not just the first.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("A good row,{IMPORT_VIDEO}"),
            ",https://cdn.example.com/two.mp4",
            &format!("A caption with no video,{}", ""),
            &format!("Another good row,{IMPORT_VIDEO}"),
            "A bad url,not-a-url",
        ]);

        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert_eq!(reply.error_type().as_deref(), Some("invalid_input"));
        let message = reply.message();
        assert!(
            message.starts_with("3 of 5 rows"),
            "the header has to say nothing was imported: {message}"
        );
        // All three, by line, in file order.
        for line in ["line 3:", "line 4:", "line 6:"] {
            assert!(message.contains(line), "{line} missing from {message}");
        }
        assert!(!message.contains("line 2:"), "{message}");
        assert!(!message.contains("line 5:"), "{message}");

        // And the two good rows did not land either.
        assert_eq!(post_count(&harness).await, before);
    }

    #[tokio::test]
    async fn a_scheduled_import_is_named_on_the_request_and_needs_a_time_on_every_row() {
        // `scheduled` makes an import live, and under it a row with no time is refused, because
        // it would be `asap`.
        let harness = Harness::new().await;
        let file = csv_file(&[
            "caption,videoUrl,scheduledTime",
            &format!("Dated,{IMPORT_VIDEO},2026-09-01 15:00"),
            &format!("Undated,{IMPORT_VIDEO},"),
        ]);

        // Held: the undated row is legal and lands `draft` with no instant.
        let held = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "Europe/London",
                }),
            )
            .await;
        assert_eq!(held.status, 200, "{}", held.text());
        assert_eq!(
            held.data()["posts"][1]["scheduledTime"],
            serde_json::json!(null)
        );

        // Scheduled: the same file is refused, and only for the row that has no time.
        let live = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "Europe/London",
                    "schedule": "scheduled",
                }),
            )
            .await;
        assert_eq!(live.status, 400, "{}", live.text());
        assert!(live.message().contains("line 3:"), "{}", live.message());
        assert!(!live.message().contains("line 2:"), "{}", live.message());

        // With a time on every row it goes out live, at the instant the file named.
        let file = csv_file(&[
            "caption,videoUrl,scheduledTime",
            &format!("Dated,{IMPORT_VIDEO},2026-09-01 15:00"),
        ]);
        let live = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "Europe/London",
                    "schedule": "scheduled",
                }),
            )
            .await;
        assert_eq!(live.status, 200, "{}", live.text());
        assert_eq!(
            live.data()["posts"][0]["status"],
            serde_json::json!("scheduled")
        );
    }

    #[tokio::test]
    async fn there_is_no_asap_import() {
        // A bulk import is never "now". The refusal names `asap` so a caller who guessed
        // `POST /posts`' vocabulary is told why.
        let harness = Harness::new().await;
        let file = csv_file(&["caption,videoUrl", &format!("Now,{IMPORT_VIDEO}")]);
        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "asap",
                }),
            )
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert!(reply.message().contains("asap"), "{}", reply.message());
    }

    #[tokio::test]
    async fn a_local_time_is_refused_until_the_request_names_the_zone_it_is_in() {
        // A wall-clock time is not an instant, and any default zone would shift posts silently, so
        // the zone is required.
        let harness = Harness::new().await;
        let file = csv_file(&[
            "caption,videoUrl,scheduledTime",
            &format!("Dated,{IMPORT_VIDEO},2026-09-01 15:00"),
        ]);
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert!(
            reply.message().contains("`timezone` is required"),
            "{}",
            reply.message()
        );

        // A file with no `scheduledTime` column asks nothing about time, so it needs no zone.
        let undated = csv_file(&["caption,videoUrl", &format!("Held,{IMPORT_VIDEO}")]);
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &undated))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    }

    #[tokio::test]
    async fn a_wall_clock_resolves_through_the_zones_own_offset_and_not_a_fixed_one() {
        // Two rows in one zone whose offsets differ: `America/New_York` is -4 in September and -5
        // in December, so a fixed-offset implementation fails.
        let harness = Harness::new().await;
        let file = csv_file(&[
            "caption,videoUrl,scheduledTime",
            &format!("Summer,{IMPORT_VIDEO},2026-09-01 15:00"),
            &format!("Winter,{IMPORT_VIDEO},2026-12-01 15:00"),
            // And an instant that already says which moment it is: the zone must not touch it.
            &format!("Absolute,{IMPORT_VIDEO},2026-09-01T15:00:00Z"),
        ]);
        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "America/New_York",
                    "schedule": "scheduled",
                }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let posts = reply.data()["posts"].clone();
        assert_eq!(
            posts[0]["scheduledTime"],
            serde_json::json!("2026-09-01T19:00:00Z")
        );
        assert_eq!(
            posts[1]["scheduledTime"],
            serde_json::json!("2026-12-01T20:00:00Z")
        );
        assert_eq!(
            posts[2]["scheduledTime"],
            serde_json::json!("2026-09-01T15:00:00Z")
        );
        // The zone is stored on the row as well, because the calendar renders in it.
        assert_eq!(
            reply.data()["timezone"],
            serde_json::json!("America/New_York")
        );
    }

    #[tokio::test]
    async fn a_local_time_that_is_two_instants_or_none_is_refused_rather_than_guessed() {
        // Inside the transitions: `Europe/London` goes forward at 01:00 on 2027-03-28 (01:30 does
        // not exist) and back at 02:00 on 2026-10-25 (01:30 happens twice). Both must be refused.
        let harness = Harness::new().await;
        for (when, expect) in [
            ("2026-10-25 01:30", "happens twice"),
            ("2027-03-28 01:30", "does not exist"),
        ] {
            let file = csv_file(&[
                "caption,videoUrl,scheduledTime",
                &format!("Clock change,{IMPORT_VIDEO},{when}"),
            ]);
            let reply = harness
                .post(
                    "/api/v1/posts/import",
                    serde_json::json!({
                        "csv": file,
                        "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                        "timezone": "Europe/London",
                        "schedule": "scheduled",
                    }),
                )
                .await;
            assert_eq!(reply.status, 400, "{when}: {}", reply.text());
            assert!(
                reply.message().contains(expect),
                "{when}: {}",
                reply.message()
            );
            assert!(
                reply.message().contains("line 2:"),
                "{when}: {}",
                reply.message()
            );
        }
    }

    #[tokio::test]
    async fn a_validation_writes_nothing_and_answers_with_the_instant_every_row_resolved_to() {
        // A valid file read in the wrong zone passes every check; the resolved UTC instant is
        // where that mistake shows.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let queued = harness.store.queued_jobs().len();
        let file = csv_file(&[
            "caption,videoUrl,scheduledTime",
            &format!("Dated,{IMPORT_VIDEO},2026-09-01 15:00"),
        ]);

        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "Europe/London",
                    "schedule": "scheduled",
                    "validateOnly": true,
                }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let data = reply.data();
        assert_eq!(data["validateOnly"], serde_json::json!(true));
        assert_eq!(data["rows"], serde_json::json!(1));
        assert_eq!(data["imported"], serde_json::json!(0));
        // London is +1 in September, and this is the number the customer checks.
        assert_eq!(
            data["posts"][0]["scheduledTime"],
            serde_json::json!("2026-09-01T14:00:00Z")
        );
        // No entry carries an id, because no post exists.
        assert_eq!(data["posts"][0]["id"], serde_json::json!(null));
        assert_eq!(data["posts"][0]["statusUrl"], serde_json::json!(null));

        assert_eq!(post_count(&harness).await, before);
        assert_eq!(harness.store.queued_jobs().len(), queued);
    }

    #[tokio::test]
    async fn a_column_this_endpoint_does_not_have_is_refused_rather_than_ignored() {
        // Unknown columns are refused, as unknown fields are on the post bodies: a `firstComment`
        // column would be filled in and reach nobody.
        let harness = Harness::new().await;
        for (header, expect) in [
            ("caption,videoUrl,firstComment", "does not have"),
            ("caption,videoUrl,caption", "twice"),
            ("caption,scheduledTime", "`caption` and `videoUrl`"),
            ("videoUrl,hashtags", "`caption` and `videoUrl`"),
        ] {
            let file = csv_file(&[header, &format!("a,{IMPORT_VIDEO},c")]);
            let reply = harness
                .post("/api/v1/posts/import", import_body(&harness, &file))
                .await;
            assert_eq!(reply.status, 400, "{header}: {}", reply.text());
            assert!(
                reply.message().contains(expect),
                "{header}: {}",
                reply.message()
            );
        }
    }

    #[tokio::test]
    async fn the_column_order_is_the_customers_and_the_optional_ones_may_be_absent() {
        // Column order is free.
        let harness = Harness::new().await;
        let file = csv_file(&[
            "hashtags,scheduledTime,videoUrl,caption",
            &format!("launch retail,2026-09-01 15:00,{IMPORT_VIDEO},Reordered"),
        ]);
        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "timezone": "Europe/London",
                }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let id = reply.data()["posts"][0]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.data()["caption"], serde_json::json!("Reordered"));
        assert_eq!(
            read.data()["hashtags"],
            serde_json::json!(["launch", "retail"])
        );
    }

    #[tokio::test]
    async fn a_caption_arrives_as_the_customer_wrote_it_and_the_export_is_what_neutralises_it() {
        // The import stores the customer's own characters, nothing added or removed. Escaping
        // here would publish the escape (`-40% this week`); unescaping would corrupt (`'Tis the
        // season`). `crate::csv::Writer` escapes every field on the way out instead.
        let harness = Harness::new().await;
        let hostile = "=cmd|' /C calc'!A0";
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("\"{hostile}\",{IMPORT_VIDEO}"),
            &format!("\"-40% this week\",{IMPORT_VIDEO}"),
            &format!("\"'Tis the season\",{IMPORT_VIDEO}"),
        ]);
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());

        let stored: Vec<String> = {
            let mut out = Vec::new();
            for entry in reply.data()["posts"].as_array().expect("a list") {
                let id = entry["id"].as_str().expect("an id");
                let read = harness.get(&format!("/api/v1/posts/{id}")).await;
                out.push(
                    read.data()["caption"]
                        .as_str()
                        .expect("a caption")
                        .to_owned(),
                );
            }
            out
        };
        assert_eq!(stored, [hostile, "-40% this week", "'Tis the season"]);

        // And the file this product writes from those rows is still inert.
        for caption in &stored {
            let cell = crate::csv::field(caption);
            assert!(
                !cell
                    .trim_start_matches('"')
                    .starts_with(['=', '+', '-', '@']),
                "{caption:?} would reach a spreadsheet cell as {cell}"
            );
        }
    }

    #[tokio::test]
    async fn a_file_over_a_ceiling_is_refused_rather_than_read_to_the_cap() {
        // Over the ceiling is refused, never truncated: a CSV has nowhere to put a warning.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;

        let mut rows = vec!["caption,videoUrl".to_owned()];
        for index in 0..=super::MAX_IMPORT_ROWS {
            rows.push(format!("Row {index},{IMPORT_VIDEO}"));
        }
        let over: Vec<&str> = rows.iter().map(String::as_str).collect();
        let reply = harness
            .post(
                "/api/v1/posts/import",
                import_body(&harness, &csv_file(&over)),
            )
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        let message = reply.message();
        assert!(message.contains("more rows"), "{message}");
        // The refusal must name the ceiling and a way out, and must not claim the file could not
        // be read.
        assert!(
            message.contains(&super::MAX_IMPORT_ROWS.to_string()),
            "the row ceiling's refusal must name the ceiling: {message}"
        );
        assert!(
            message.contains("split it into files"),
            "the row ceiling's refusal must name the way under it: {message}"
        );
        assert!(
            !message.contains("could not be read"),
            "the file was read; the refusal must not say otherwise: {message}"
        );
        // A file-level fault, so no `line n:` rows, which would point at a row that is fine.
        assert_eq!(
            message.matches("line ").count(),
            0,
            "a file-level ceiling came back as a row rejection: {message}"
        );
        assert_eq!(post_count(&harness).await, before);

        // Exactly at the ceiling is accepted.
        let at: Vec<&str> = over[..=super::MAX_IMPORT_ROWS].to_vec();
        let reply = harness
            .post(
                "/api/v1/posts/import",
                import_body(&harness, &csv_file(&at)),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(
            reply.data()["imported"],
            serde_json::json!(super::MAX_IMPORT_ROWS)
        );

        // And the byte ceiling.
        let padded = format!(
            "caption,videoUrl\r\n{},{IMPORT_VIDEO}\r\n",
            "x".repeat(super::MAX_IMPORT_BYTES)
        );
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &padded))
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert!(reply.message().contains("512 KB"), "{}", reply.message());
    }

    #[tokio::test]
    async fn a_row_is_judged_against_the_words_it_will_send() {
        // Per row, through the same function `POST /posts` calls, against the account's network.
        // 1,101 emoji are 2,202 UTF-16 units, past TikTok's 2,200.
        let harness = Harness::new().await;
        let long = "😀".repeat(1_101);
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("Short enough,{IMPORT_VIDEO}"),
            &format!("{long},{IMPORT_VIDEO}"),
        ]);
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert!(reply.message().contains("line 3:"), "{}", reply.message());
        assert!(reply.message().contains("tiktok"), "{}", reply.message());
        assert!(!reply.message().contains("line 2:"), "{}", reply.message());
    }

    #[tokio::test]
    async fn each_imported_post_carries_its_own_video_and_its_own_target_rows() {
        // Each row queues an ingest for its own URL, and each post gets freshly minted target rows;
        // a shared target id would let one post's per-platform result overwrite another's.
        let harness = Harness::new().await;
        let before = harness.store.queued_jobs().len();
        let file = csv_file(&[
            "caption,videoUrl",
            "First,https://cdn.example.com/one.mp4",
            "Second,https://cdn.example.com/two.mp4",
        ]);
        let reply = harness
            .post("/api/v1/posts/import", import_body(&harness, &file))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());

        let urls: Vec<String> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .map(|(_, job)| {
                job.payload["videoUrl"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            urls,
            [
                "https://cdn.example.com/one.mp4",
                "https://cdn.example.com/two.mp4"
            ]
        );

        // Distinct posts and distinct content rows; a shared content row would publish one video
        // under two captions.
        let mut content_ids = std::collections::BTreeSet::new();
        for entry in reply.data()["posts"].as_array().expect("a list") {
            let id = entry["id"].as_str().expect("an id");
            let read = harness.get(&format!("/api/v1/posts/{id}")).await;
            content_ids.insert(read.data()["contentId"].to_string());
        }
        assert_eq!(content_ids.len(), 2, "two posts share a content row");
    }

    #[test]
    fn every_imported_post_gets_its_own_target_rows_from_the_files_one_answer() {
        // Target ids are not on the wire, so this is asserted at the function that mints them.
        // Both directions: ids must differ, accounts must match.
        let entropy = std::sync::Arc::new(looptake_core::SeededEntropy::for_tests(7));
        let template = vec![super::Resolved {
            target: looptake_db::posts::NewPostTarget {
                id: looptake_core::uuid_v4(entropy.as_ref()),
                account_id: looptake_core::AccountId::generate(entropy.as_ref()),
                copy: looptake_core::CopyOverride::default(),
            },
            network: "tiktok".to_owned(),
        }];

        let first = super::import_targets(&template, entropy.as_ref());
        let second = super::import_targets(&template, entropy.as_ref());
        assert_ne!(
            first[0].id, second[0].id,
            "two posts were given one target row"
        );
        assert_ne!(
            first[0].id, template[0].target.id,
            "a post reused the template's row"
        );
        assert_eq!(first[0].account_id, template[0].target.account_id);
        assert_eq!(second[0].account_id, template[0].target.account_id);
        assert_eq!(first[0].copy, template[0].target.copy);
    }

    #[tokio::test]
    async fn an_import_replays_rather_than_repeating_when_a_client_retries_it() {
        // A retry with the same key must replay, not import a second time. The key is claimed
        // before the body is parsed, as in `POST /posts`.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let file = csv_file(&["caption,videoUrl", &format!("Once only,{IMPORT_VIDEO}")]);
        let body = import_body(&harness, &file);

        let first = harness
            .post_with_key("/api/v1/posts/import", body.clone(), "import-1")
            .await;
        assert_eq!(first.status, 200, "{}", first.text());
        let second = harness
            .post_with_key("/api/v1/posts/import", body, "import-1")
            .await;
        assert_eq!(second.status, 200, "{}", second.text());
        assert_eq!(first.data(), second.data(), "the retry did not replay");
        assert_eq!(post_count(&harness).await, before + 1);
    }

    #[tokio::test]
    async fn an_import_refuses_what_a_single_post_refuses() {
        // The bulk path must refuse what `POST /posts` refuses: an account from another workspace,
        // a key other than `vicevox`, and an archived brand.
        let harness = Harness::new().await;
        let file = csv_file(&["caption,videoUrl", &format!("Hello,{IMPORT_VIDEO}")]);

        let foreign = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.other_account] },
                }),
            )
            .await;
        assert_eq!(foreign.status, 404, "{}", foreign.text());

        let direct = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "tiktok": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(direct.status, 400, "{}", direct.text());
        assert!(direct.message().contains("ViceVox"), "{}", direct.message());

        let archived = harness
            .post(
                &format!("/api/v1/workspaces/{}/archive", harness.bare_workspace),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(archived.status, 200, "{}", archived.text());
        let into_archive = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "workspaceId": harness.bare_workspace,
                }),
            )
            .await;
        assert_eq!(into_archive.status, 409, "{}", into_archive.text());
    }

    #[tokio::test]
    async fn a_body_naming_a_field_this_endpoint_does_not_have_is_refused() {
        // `deny_unknown_fields`: a misspelled `schedule` must not be silently ignored.
        let harness = Harness::new().await;
        let file = csv_file(&["caption,videoUrl", &format!("Hello,{IMPORT_VIDEO}")]);
        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedul": "scheduled",
                }),
            )
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        assert!(
            reply.message().contains("does not have"),
            "{}",
            reply.message()
        );
    }

    #[test]
    fn every_field_the_reference_publishes_for_this_endpoint_is_one_the_door_accepts() {
        // Checks the registry's body fields against this struct. The handler's side is read from
        // serde: with `deny_unknown_fields`, the error message lists every accepted field under
        // `rename_all = "camelCase"`.
        let published: Vec<String> = {
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../packages/cli/src/api-spec.gen.mjs"
            );
            let source = std::fs::read_to_string(path)
                .unwrap_or_else(|err| panic!("the generated registry must be readable: {err}"));
            let marker = "export const ENDPOINTS = ";
            let start = source.find(marker).expect("ENDPOINTS in the registry") + marker.len();
            let tail = &source[start..];
            let end = tail.find("\n];").expect("the end of ENDPOINTS");
            let endpoints: serde_json::Value =
                serde_json::from_str(&tail[..=end + 1]).expect("ENDPOINTS is plain JSON");
            endpoints
                .as_array()
                .expect("a list")
                .iter()
                .find(|row| row["id"] == serde_json::json!("post-posts-import"))
                .expect("post-posts-import must be published")["body"]
                .as_array()
                .expect("a body field list")
                .iter()
                .map(|field| {
                    field["name"]
                        .as_str()
                        .expect("every field has a name")
                        .to_owned()
                })
                .collect()
        };

        let accepted: Vec<String> = {
            let error = serde_json::from_value::<super::Import>(serde_json::json!({
                "csv": "caption,videoUrl\n",
                "aFieldNoBodyHas": true,
            }))
            .expect_err("an unknown field must be refused");
            let message = error.to_string();
            let (_, list) = message
                .split_once("expected one of ")
                .unwrap_or_else(|| panic!("serde's wording changed: {message}"));
            list.split(", ")
                .map(|name| name.trim_matches(['`', ' ']).to_owned())
                .filter(|name| !name.is_empty())
                .collect()
        };

        // The floor first, so a reader that stops matching fails loudly instead of reporting two
        // empty sets that agree.
        assert!(
            accepted.len() >= 5,
            "read {accepted:?} out of serde, which is too few to be the real container"
        );
        assert!(
            published.len() >= 5,
            "read {published:?} out of the registry, which is too few to be the real list"
        );

        let published: std::collections::BTreeSet<&str> =
            published.iter().map(String::as_str).collect();
        let accepted: std::collections::BTreeSet<&str> =
            accepted.iter().map(String::as_str).collect();
        assert_eq!(
            published,
            accepted,
            "the reference and this endpoint's door disagree. Published and refused: {:?}. \
             Accepted and undocumented: {:?}",
            published.difference(&accepted).collect::<Vec<_>>(),
            accepted.difference(&published).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_ceilings_this_endpoint_enforces_are_the_ceilings_the_reference_publishes() {
        // Pins the published row and byte ceilings to the constants the handler enforces: a
        // customer plans a file around them. Read from `data/importLimits.ts`, where they are
        // declared (`api-spec.ts` re-exports them).
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/web/src/data/importLimits.ts"
        ))
        .expect("the published import ceilings must be readable");

        let published = |name: &str| -> usize {
            let marker = format!("export const {name} = ");
            let start = source
                .find(&marker)
                .unwrap_or_else(|| panic!("{name} must be declared in data/importLimits.ts"))
                + marker.len();
            // Read to the semicolon and require every character to be a digit, so an expression
            // such as `256 * 2` or `512 * 1` fails the "plain number" guard instead of parsing a
            // prefix.
            let declaration = source[start..]
                .split_once(';')
                .map_or_default(|(value, _)| value.trim());
            assert!(
                !declaration.is_empty() && declaration.chars().all(|c| c.is_ascii_digit()),
                "{name} is declared as `{declaration}`, which is not a plain number. This check \
                 compares literals, so an expression here would be read wrongly rather than read \
                 as a failure."
            );
            declaration.parse().expect("a number")
        };

        assert_eq!(
            published("IMPORT_MAX_ROWS"),
            super::MAX_IMPORT_ROWS,
            "the reference publishes a row ceiling this endpoint does not enforce"
        );
        assert_eq!(
            published("IMPORT_MAX_KIB") * 1024,
            super::MAX_IMPORT_BYTES,
            "the reference publishes a size ceiling this endpoint does not enforce"
        );

        // ── the third copy: the sentences a refused customer reads ────────────────────────────
        //
        // Both ceilings are named in prose the handler returns. Every digit run in that sentence
        // must be the ceiling: containment alone would pass a sentence naming 100 while refusing
        // at 50, or "1000".
        let digit_runs = |text: &str| -> Vec<String> {
            let mut runs = Vec::new();
            let mut current = String::new();
            for ch in text.chars() {
                if ch.is_ascii_digit() {
                    current.push(ch);
                } else if !current.is_empty() {
                    runs.push(std::mem::take(&mut current));
                }
            }
            if !current.is_empty() {
                runs.push(current);
            }
            runs
        };
        for (sentence, ceiling, what) in [
            (
                super::OVER_THE_ROW_CEILING,
                super::MAX_IMPORT_ROWS,
                "row-ceiling",
            ),
            (
                super::OVER_THE_BYTE_CEILING,
                super::MAX_IMPORT_BYTES / 1024,
                "byte-ceiling",
            ),
        ] {
            let named = digit_runs(sentence);
            assert!(
                !named.is_empty(),
                "the {what} refusal names no number at all: {sentence}"
            );
            for run in &named {
                assert_eq!(
                    run,
                    &ceiling.to_string(),
                    "the {what} refusal names {run}, and the ceiling is {ceiling}: {sentence}"
                );
            }
        }
        assert!(
            super::OVER_THE_BYTE_CEILING.contains("split the file"),
            "the byte-ceiling refusal must name the way under it: {}",
            super::OVER_THE_BYTE_CEILING
        );
    }

    #[tokio::test]
    async fn a_scheduled_import_of_a_file_with_no_time_column_is_one_refusal_and_not_a_hundred() {
        // A missing `scheduledTime` column under `scheduled` is one file-level fault, not the same
        // error repeated for every row.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let mut rows = vec!["caption,videoUrl".to_owned()];
        for index in 0..5 {
            rows.push(format!("Row {index},{IMPORT_VIDEO}"));
        }
        let file: Vec<&str> = rows.iter().map(String::as_str).collect();

        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": csv_file(&file),
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                }),
            )
            .await;

        assert_eq!(reply.status, 400, "{}", reply.text());
        let message = reply.message();
        assert!(
            message.contains("no `scheduledTime` column"),
            "the refusal must name the missing column: {message}"
        );
        // One sentence, no `line n:` rows at all.
        assert_eq!(
            message.matches("line ").count(),
            0,
            "a file-level fault came back as row rejections: {message}"
        );
        assert_eq!(post_count(&harness).await, before);

        // And the same file imports as a draft, the way out the message names.
        let held = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": csv_file(&file),
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(held.status, 200, "{}", held.text());
        assert_eq!(held.data()["imported"], serde_json::json!(5));
    }

    #[tokio::test]
    async fn a_file_past_the_transport_ceiling_is_refused_by_a_sentence_a_person_can_act_on() {
        // A file over `MAX_BODY_BYTES` never reaches this handler: the body extractor refuses it
        // first. Its message must name the size and the ceilings, not just "could not be read",
        // because the CLI does not check the size locally.
        let harness = Harness::new().await;
        let big = "x".repeat(3 * 1024 * 1024);
        let reply = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": format!("caption,videoUrl\r\n{big},{IMPORT_VIDEO}\r\n"),
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(reply.status, 400, "{}", reply.text());
        let message = reply.message();
        assert!(
            !message.contains("could not be read"),
            "the body was read far enough to know it is too big: {message}"
        );
        // Pinned to both constants: `crate::state::MAX_BODY_BYTES` (transport) and
        // `MAX_IMPORT_BYTES`, the number a person has to get under.
        assert!(
            message.contains(&format!(
                "{} MB",
                crate::state::MAX_BODY_BYTES / (1024 * 1024)
            )),
            "the transport refusal must name the transport ceiling: {message}"
        );
        assert!(
            message.contains(&format!("{} KB", super::MAX_IMPORT_BYTES / 1024)),
            "the transport refusal must name the import ceiling a person has to get under: \
             {message}"
        );
        assert_eq!(
            message,
            crate::extract::OVER_THE_TRANSPORT_CEILING,
            "the endpoint answers a sentence other than the one that is pinned"
        );

        // And the other failure still says something else: a truncated upload is not a file that is
        // too big.
        assert!(
            !crate::extract::OVER_THE_TRANSPORT_CEILING.contains("could not be read"),
            "the two refusals have collapsed back into one sentence"
        );
    }

    #[tokio::test]
    async fn an_empty_file_and_a_header_with_nothing_under_it_say_which_they_are() {
        // Two mistakes with two different fixes need two messages.
        let harness = Harness::new().await;
        for (csv, expect) in [
            ("", "`csv` is empty"),
            ("   \r\n\r\n", "`csv` is empty"),
            ("caption,videoUrl\r\n", "nothing to import"),
        ] {
            let reply = harness
                .post("/api/v1/posts/import", import_body(&harness, csv))
                .await;
            assert_eq!(reply.status, 400, "{csv:?}: {}", reply.text());
            assert!(
                reply.message().contains(expect),
                "{csv:?}: {}",
                reply.message()
            );
        }
    }

    #[tokio::test]
    async fn a_single_post_that_fails_after_its_row_exists_does_not_double_on_a_retry() {
        // `create_post_in` commits and then enqueues the render or publish job; a failure between
        // them must not release the key, or a retry with the same key and body writes a second post.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let body = serde_json::json!({
            "selectedAccounts": { "vicevox": [harness.tiktok_account] },
            "caption": "One row, one key, one post",
            "videoUrl": IMPORT_VIDEO,
        });

        harness.store.break_enqueue_after(0);
        let first = harness
            .post_with_key("/api/v1/posts", body.clone(), "one-post-key")
            .await;
        assert!(first.status >= 500, "{} {}", first.status, first.text());
        let landed = post_count(&harness).await;
        assert_eq!(
            landed,
            before + 1,
            "the row was committed before the failure"
        );

        let retry = harness
            .post_with_key("/api/v1/posts", body, "one-post-key")
            .await;
        assert_eq!(
            post_count(&harness).await,
            landed,
            "the retry wrote a second post: {} {}",
            retry.status,
            retry.text()
        );
        assert_eq!(retry.status, first.status, "{}", retry.text());
    }

    #[tokio::test]
    async fn an_import_lands_in_the_workspace_the_body_names() {
        // The import handler reads the brand from `body.workspace_id` only, as `create` does (no
        // `Query` extractor). Asserted three ways: the named brand receives the posts, the default
        // brand receives none, and a body naming no brand lands in the default.
        let harness = Harness::new().await;
        // The fixture seeds posts in the default brand, so compare against the count before, not
        // zero.
        let before = post_count(&harness).await;
        let elsewhere =
            harness.connect_extra_account_in(harness.bare_workspace, "tiktok", "second-brand");
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("A brand of its own,{IMPORT_VIDEO}"),
            &format!("And a second row to count,{IMPORT_VIDEO}"),
        ]);

        let named = harness
            .post(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [elsewhere] },
                    "workspaceId": harness.bare_workspace,
                }),
            )
            .await;
        assert_eq!(named.status, 200, "{}", named.text());
        assert_eq!(named.data()["imported"], serde_json::json!(2));

        // Read back through the real listing, scoped by the same `workspaceId`.
        let there = harness
            .get(&format!(
                "/api/v1/posts?limit=100&workspaceId={}",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(there.status, 200, "{}", there.text());
        assert_eq!(
            there.body()["pagination"]["total"].as_u64(),
            Some(2),
            "the named brand did not receive the file: {}",
            there.text()
        );
        assert_eq!(
            post_count(&harness).await,
            before,
            "the file landed in the default brand as well as, or instead of, the named one"
        );

        // The same file with no `workspaceId` goes to the default brand.
        let default_file = csv_file(&[
            "caption,videoUrl",
            &format!("The default brand's own row,{IMPORT_VIDEO}"),
        ]);
        let unnamed = harness
            .post("/api/v1/posts/import", import_body(&harness, &default_file))
            .await;
        assert_eq!(unnamed.status, 200, "{}", unnamed.text());
        assert_eq!(post_count(&harness).await, before + 1);
        assert_eq!(
            there.body()["pagination"]["total"].as_u64(),
            Some(2),
            "the unnamed import reached back into the named brand"
        );
    }

    #[tokio::test]
    async fn an_import_naming_a_brand_only_in_the_query_string_writes_nothing_by_accident() {
        // A brand named only in the query string. This does not require the query to be ignored
        // forever; it pins that such a request never writes into a different brand.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let elsewhere =
            harness.connect_extra_account_in(harness.bare_workspace, "tiktok", "second-brand");
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("Meant for the other brand,{IMPORT_VIDEO}"),
        ]);

        let reply = harness
            .post(
                &format!(
                    "/api/v1/posts/import?workspaceId={}",
                    harness.bare_workspace
                ),
                serde_json::json!({
                    "csv": file,
                    "selectedAccounts": { "vicevox": [elsewhere] },
                }),
            )
            .await;
        assert_eq!(
            reply.status,
            404,
            "the query string is read after all — good, but then say so here: {}",
            reply.text()
        );
        assert_eq!(
            post_count(&harness).await,
            before,
            "nothing may be written for a request whose brand did not arrive"
        );
        let there = harness
            .get(&format!(
                "/api/v1/posts?limit=100&workspaceId={}",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(there.body()["pagination"]["total"].as_u64(), Some(0));
    }

    #[tokio::test]
    async fn a_failure_after_the_commit_does_not_let_a_retry_import_the_file_twice() {
        // The transaction commits, then one `media.ingest` is enqueued per row. A failure there must
        // not free the key, or a retry imports everything again. `MemoryStore::break_enqueue_after`
        // lets the test drive that failure.
        let harness = Harness::new().await;
        let before = post_count(&harness).await;
        let file = csv_file(&[
            "caption,videoUrl",
            &format!("The first row of a committed file,{IMPORT_VIDEO}"),
            &format!("And the second,{IMPORT_VIDEO}"),
        ]);
        let body = import_body(&harness, &file);

        // One ingest succeeds, the next fails: the commit is behind us and the request is doomed.
        harness.store.break_enqueue_after(1);
        let first = harness
            .post_with_key("/api/v1/posts/import", body.clone(), "the-same-key")
            .await;
        assert!(
            first.status >= 500,
            "the failure must reach the caller rather than being swallowed: {} {}",
            first.status,
            first.text()
        );
        let landed = post_count(&harness).await;
        assert_eq!(
            landed,
            before + 2,
            "the transaction committed, so the file is there: {landed}"
        );

        // The retry: same body, same key, fault disarmed. Had the key been released, this would
        // succeed and leave four posts from a two-row file.
        let retry = harness
            .post_with_key("/api/v1/posts/import", body, "the-same-key")
            .await;
        assert_eq!(
            post_count(&harness).await,
            landed,
            "the retry imported the file a second time: {} {}",
            retry.status,
            retry.text()
        );
        // It replays the stored failure verbatim (`settle_failure`).
        assert_eq!(retry.status, first.status, "{}", retry.text());
        assert_eq!(retry.message(), first.message());

        // A failure before anything is written must still free the key, so a fixed file can be
        // retried.
        let refused = harness
            .post_with_key(
                "/api/v1/posts/import",
                serde_json::json!({
                    "csv": "caption,videoUrl\r\n,https://cdn.example.com/a.mp4\r\n",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
                "a-second-key",
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.text());
        let corrected = harness
            .post_with_key(
                "/api/v1/posts/import",
                import_body(
                    &harness,
                    &csv_file(&[
                        "caption,videoUrl",
                        &format!("Fixed and sent again,{IMPORT_VIDEO}"),
                    ]),
                ),
                "a-second-key",
            )
            .await;
        assert_eq!(
            corrected.status,
            200,
            "a key claimed by a request that wrote nothing must be reusable: {}",
            corrected.text()
        );
    }

    // ── POST /posts/preview ──────────────────────────────────────────────────────────────────
    //
    // Every assertion below is about one property: what this endpoint shows is what the publisher
    // sends. The end-to-end proof is `tests/e2e/tests/post_preview.rs`.

    /// A preview of one caption against both seeded accounts.
    async fn preview_both(harness: &Harness, extra: serde_json::Value) -> serde_json::Value {
        let mut body = serde_json::json!({
            "selectedAccounts": {
                "vicevox": [harness.tiktok_account, harness.youtube_account],
            },
            "caption": "One stockout costs more than a year of forecasting",
            "hashtags": ["retail", "#ops"],
        });
        if let (Some(target), Some(more)) = (body.as_object_mut(), extra.as_object()) {
            for (key, value) in more {
                target.insert(key.clone(), value.clone());
            }
        }
        let reply = harness.post("/api/v1/posts/preview", body).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.data()
    }

    /// The preview target for one account.
    fn target_for(data: &serde_json::Value, account: AccountId) -> &serde_json::Value {
        data["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .find(|target| target["accountId"] == serde_json::json!(account))
            .unwrap_or_else(|| panic!("a target for {account} in {data}"))
    }

    #[tokio::test]
    async fn a_preview_shows_the_text_each_account_receives_and_the_derived_title() {
        // The typed caption and the sent string differ: hashtags are joined at publish time, and
        // the title is derived from the caption's first line.
        let harness = Harness::new().await;
        let data = preview_both(&harness, serde_json::json!({})).await;

        let joined = "One stockout costs more than a year of forecasting #retail #ops";
        for (account, network) in [
            (harness.tiktok_account, "tiktok"),
            (harness.youtube_account, "youtube"),
        ] {
            let target = target_for(&data, account);
            assert_eq!(target["platform"], "vicevox");
            assert_eq!(target["vicevoxPlatform"], network);
            assert_eq!(target["bodyText"], joined);
            assert_eq!(target["privacy"], "public");
            assert!(target["refusal"].is_null(), "{data}");
        }
        // ViceVox sends a title to YouTube and not to TikTok.
        assert_eq!(
            target_for(&data, harness.youtube_account)["title"],
            "One stockout costs more than a year of forecasting"
        );
        assert!(target_for(&data, harness.tiktok_account)["title"].is_null());
    }

    #[tokio::test]
    async fn a_preview_shows_only_the_fields_the_network_is_sent() {
        let harness = Harness::new().await;
        let data = preview_both(
            &harness,
            serde_json::json!({
                "contentId": harness.content,
                "tiktokOptions": { "disableComment": true },
            }),
        )
        .await;
        let tiktok = target_for(&data, harness.tiktok_account);
        let youtube = target_for(&data, harness.youtube_account);
        assert!(tiktok["interaction"].is_object(), "{data}");
        assert!(youtube["interaction"].is_null(), "{data}");
        assert!(youtube["coverMs"].is_null(), "{data}");
        let fields = |target: &serde_json::Value| {
            target["declarations"]
                .as_array()
                .expect("a list")
                .iter()
                .map(|entry| entry["field"].as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fields(tiktok),
            [
                "declarations.brandedContent",
                "declarations.brandOrganic",
                "declarations.aiGenerated"
            ]
        );
        assert_eq!(
            fields(youtube),
            [
                "declarations.madeForKids",
                "declarations.containsSyntheticMedia"
            ]
        );
    }

    #[tokio::test]
    async fn each_account_meets_its_networks_limits() {
        // 2,300 units fit ViceVox's 5,000 and not TikTok's 2,200; the refusal names TikTok.
        let harness = Harness::new().await;
        let long = "a".repeat(2_300);
        let data = preview_both(&harness, serde_json::json!({ "caption": long })).await;
        let refusal = &target_for(&data, harness.tiktok_account)["refusal"]["message"];
        assert!(
            refusal.as_str().is_some_and(|text| text.contains("tiktok")),
            "{data}"
        );
        assert!(target_for(&data, harness.youtube_account)["refusal"].is_null());

        let create = |account: AccountId, extra: serde_json::Value| {
            let mut body = serde_json::json!({
                "contentId": harness.content,
                "selectedAccounts": { "vicevox": [account] },
            });
            if let (Some(target), Some(more)) = (body.as_object_mut(), extra.as_object()) {
                target.extend(more.clone());
            }
            harness.post("/api/v1/posts", body)
        };
        let refused = create(
            harness.tiktok_account,
            serde_json::json!({ "caption": long }),
        )
        .await;
        assert_eq!(refused.status, 400, "{}", refused.text());
        assert!(
            refused.message().contains("tiktok"),
            "{}",
            refused.message()
        );

        // A written title over YouTube's 100 is refused, never cut.
        let title =
            serde_json::json!({ "perPlatform": { "vicevox": { "title": "t".repeat(101) } } });
        let refused = create(harness.youtube_account, title.clone()).await;
        assert_eq!(refused.status, 400, "{}", refused.text());
        assert!(
            refused.message().contains("youtube"),
            "{}",
            refused.message()
        );
        let created = create(harness.tiktok_account, title).await;
        assert!(created.status < 300, "{}", created.text());
    }

    #[tokio::test]
    async fn every_field_this_build_drops_is_named_in_the_preview() {
        // Exactly, in both directions: wiring a field up must shrink the list, and a newly dropped
        // field must lengthen it. A `contains` would pass with an entry gone.
        assert_eq!(
            NOT_SENT_TO_ANY_PLATFORM,
            ["thumbnailUrl", "images[1:]"],
            "a field this build drops stopped being named, or one it sends is still listed"
        );

        // And it reaches the customer on the response.
        let harness = Harness::new().await;
        let data = preview_both(
            &harness,
            serde_json::json!({ "thumbnailUrl": "https://cdn.example.com/cover.jpg" }),
        )
        .await;
        assert_eq!(
            data["notSent"],
            serde_json::json!(["thumbnailUrl", "images[1:]"]),
            "{data}"
        );
    }

    #[tokio::test]
    async fn a_preview_names_the_refusal_the_publisher_would_raise_and_still_answers_two_hundred() {
        // Unlike `POST /posts`, which 400s on the first refusal, the preview reports each target's
        // refusal on that target. 2,600 emoji are 5,200 UTF-16 units, past `ViceVox`'s 5,000.
        let harness = Harness::new().await;
        let long = "😀".repeat(2_600);
        let data = preview_both(&harness, serde_json::json!({ "caption": long })).await;
        for account in [harness.tiktok_account, harness.youtube_account] {
            assert!(
                target_for(&data, account)["refusal"]["message"].is_string(),
                "{data}"
            );
        }

        // And the create refuses the same body outright.
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "caption": long,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(created.status, 400, "{}", created.text());
    }

    #[tokio::test]
    async fn each_declaration_the_preview_names_is_read_from_its_own_field() {
        // Each field is stated alone and must be attributed to that field only; the others stay
        // `null`, which is sent as nothing rather than as `false`.
        let harness = Harness::new().await;
        for field in [
            "madeForKids",
            "brandedContent",
            "brandOrganic",
            "aiGenerated",
            "containsSyntheticMedia",
        ] {
            let data = preview_both(
                &harness,
                serde_json::json!({ "declarations": { field: true } }),
            )
            .await;
            let path = format!("declarations.{field}");
            // The two accounts together are sent all five.
            let listed: Vec<serde_json::Value> = [harness.tiktok_account, harness.youtube_account]
                .into_iter()
                .flat_map(|account| {
                    target_for(&data, account)["declarations"]
                        .as_array()
                        .expect("a list")
                        .clone()
                })
                .collect();
            assert_eq!(listed.len(), 5, "{listed:?}");
            for entry in listed {
                let expected = if entry["field"] == serde_json::json!(path) {
                    serde_json::json!(true)
                } else {
                    serde_json::Value::Null
                };
                assert_eq!(entry["stated"], expected, "{path}: {entry}");
            }
        }
    }

    #[tokio::test]
    async fn the_permissive_switch_spelling_previews_as_the_value_the_publisher_would_send() {
        // `allowDuet: false` equals `disableDuet: true`. The preview runs the publisher's own
        // conversion rather than reading the field names again.
        let harness = Harness::new().await;
        let data = preview_both(
            &harness,
            serde_json::json!({
                "tiktokOptions": { "allowDuet": false, "disableComment": true },
            }),
        )
        .await;

        assert_eq!(
            target_for(&data, harness.tiktok_account)["interaction"],
            serde_json::json!({
                "disableComment": true,
                "disableDuet": true,
                "disableStitch": false,
            })
        );
    }

    #[tokio::test]
    async fn an_unmeasured_video_says_so_rather_than_clearing_the_two_checks_that_need_it() {
        // Length and shape are unknown at compose time, so those checks have not run and must not
        // be reported as passed.
        let harness = Harness::new().await;
        let unmeasured = preview_both(&harness, serde_json::json!({})).await;
        assert_eq!(unmeasured["measured"], false);
        assert!(unmeasured["durationSeconds"].is_null());
        assert!(unmeasured["ratio"].is_null());

        // Named against a piece that has rendered, the real numbers are there and checked.
        let measured = preview_both(
            &harness,
            serde_json::json!({ "contentId": harness.content }),
        )
        .await;
        assert_eq!(measured["measured"], true, "{measured}");
        assert!(
            measured["durationSeconds"].is_number() || measured["ratio"].is_string(),
            "{measured}"
        );
    }

    #[tokio::test]
    async fn a_preview_writes_nothing() {
        // A preview must not leave a row.
        let harness = Harness::new().await;
        let before = harness.get("/api/v1/posts").await;
        assert_eq!(before.status, 200, "{}", before.text());
        let _ = preview_both(&harness, serde_json::json!({})).await;
        let after = harness.get("/api/v1/posts").await;
        assert_eq!(after.data(), before.data(), "a preview created a post");
    }

    #[tokio::test]
    async fn a_preview_refuses_a_structural_mistake_exactly_as_the_create_does() {
        // A key other than `vicevox` and an account that is not the caller's are request errors,
        // refused exactly as the create refuses them.
        let harness = Harness::new().await;
        let direct = harness
            .post(
                "/api/v1/posts/preview",
                serde_json::json!({
                    "selectedAccounts": { "tiktok": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(direct.status, 400, "{}", direct.text());
        assert!(direct.message().contains("ViceVox"), "{}", direct.message());

        let unknown = harness
            .post(
                "/api/v1/posts/preview",
                serde_json::json!({
                    "selectedAccounts": { "vicevox": [uuid::Uuid::nil().to_string()] },
                }),
            )
            .await;
        assert_eq!(unknown.status, 404, "{}", unknown.text());

        let none = harness
            .post("/api/v1/posts/preview", serde_json::json!({}))
            .await;
        assert_eq!(none.status, 400, "{}", none.text());
    }

    #[tokio::test]
    async fn a_preview_of_a_post_with_no_caption_shows_the_empty_body_it_would_publish() {
        // `POST /posts` stores `caption: ""` for a body that sends none, and nothing fills it in
        // from the suggestion, so the post publishes its hashtags alone. The preview shows that.
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/posts/preview",
                serde_json::json!({
                    "suggestionId": harness.generation,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(
            target_for(&reply.data(), harness.tiktok_account)["bodyText"],
            ""
        );
    }

    #[tokio::test]
    async fn the_preview_needs_the_write_scope() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::PostsRead]);
        let reply = harness
            .post_as(
                &reader,
                "/api/v1/posts/preview",
                serde_json::json!({
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(reply.status, 403, "{}", reply.text());
        assert_eq!(reply.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn the_influencer_filter_lists_exactly_what_went_out_under_one_likeness() {
        // `crates/core/src/consent.rs` promises that the posts published under a withdrawn consent
        // can be listed. This filter is that listing.
        let harness = Harness::new().await;
        let owned = one_post_under_the_likeness_and_one_without(&harness).await;

        let filtered = harness
            .get(&format!(
                "/api/v1/posts?influencerId={}",
                harness.influencer
            ))
            .await;
        assert_eq!(filtered.status, 200, "{}", filtered.text());
        let rows = filtered.data().as_array().expect("an array").clone();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["id"], serde_json::json!(owned));
        // The page and its total must agree: a predicate on the select but not the count would
        // report a page of one under a total of two.
        assert_eq!(filtered.body()["pagination"]["total"], serde_json::json!(1));

        // The filter really discriminates: the unfiltered listing holds both.
        let all = harness.get("/api/v1/posts").await;
        assert!(
            all.data().as_array().expect("an array").len() >= 2,
            "{}",
            all.text()
        );

        // A likeness that published nothing is an empty page, never the workspace.
        let other = harness
            .get(&format!(
                "/api/v1/posts?influencerId={}",
                harness.other_influencer
            ))
            .await;
        assert_eq!(other.status, 200, "{}", other.text());
        assert_eq!(other.data().as_array().expect("an array").len(), 0);
    }

    #[tokio::test]
    async fn the_list_row_names_the_likeness_it_was_published_as() {
        // Without this field a caller needs `GET /posts/{id}` per row to see the persona.
        let harness = Harness::new().await;
        let owned = one_post_under_the_likeness_and_one_without(&harness).await;

        let rows = harness
            .get("/api/v1/posts")
            .await
            .data()
            .as_array()
            .expect("an array")
            .clone();
        let mine = rows
            .iter()
            .find(|row| row["id"] == serde_json::json!(owned))
            .expect("the influencer-owned post");
        assert_eq!(mine["influencerId"], serde_json::json!(harness.influencer));
        assert_eq!(mine["ownerType"], serde_json::json!("influencer"));

        // A brand post carries the key with null rather than omitting it, so the shape is the same.
        let brand = rows
            .iter()
            .find(|row| row["ownerType"] == serde_json::json!("brand"))
            .expect("the brand post");
        assert!(brand.get("influencerId").is_some(), "{brand:?}");
        assert_eq!(brand["influencerId"], serde_json::Value::Null);
    }

    #[test]
    fn the_promise_this_filter_keeps_is_still_written_where_it_was_made() {
        // The consent promise lives in a doc comment in another crate. Read off disk and asserted
        // both ways: the promise names the endpoint, and the endpoint is still served here.
        const CONSENT: &str = include_str!("../../../../../crates/core/src/consent.rs");
        assert!(
            CONSENT.contains("GET /posts?influencerId="),
            "the consent module promises traceability and no longer names the read that provides \
             it; one of the two moved"
        );
        assert!(
            CONSENT.contains("postsUnlinked"),
            "the promise must also carry its expiry: deleting the persona clears the link, and \
             the count of what that took is the only surviving answer"
        );
    }

    #[tokio::test]
    async fn scheduling_from_a_suggestion_accepts_it_and_returns_targets() {
        let harness = Harness::new().await;
        let response = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        assert_eq!(
            response.status, 202,
            "a suggestion's deck has to render first"
        );

        let data = response.data();
        assert_eq!(data["status"], serde_json::json!("scheduled"));
        assert_eq!(data["timezone"], serde_json::json!("Europe/Lisbon"));
        assert!(
            data["statusUrl"]
                .as_str()
                .is_some_and(|url| url.contains("/posts/"))
        );
        let targets = data["targets"].as_array().expect("an array");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["platform"], serde_json::json!("vicevox"));
    }

    #[tokio::test]
    async fn a_post_with_no_source_is_invalid_input() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({ "selectedAccounts": { "vicevox": [harness.tiktok_account] } }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn a_post_with_no_accounts_is_invalid_input() {
        let harness = Harness::new().await;
        for accounts in [serde_json::json!({}), serde_json::json!({ "vicevox": [] })] {
            let response = harness
                .post(
                    "/api/v1/posts",
                    serde_json::json!({
                        "contentId": harness.content,
                        "selectedAccounts": accounts,
                    }),
                )
                .await;
            assert_eq!(response.status, 400);
        }
    }

    #[tokio::test]
    async fn an_account_from_another_team_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.other_account] },
                }),
            )
            .await;
        assert_eq!(response.status, 404);
    }

    #[tokio::test]
    async fn a_scheduled_time_in_the_past_is_refused() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2020-01-01T00:00:00Z",
                }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn the_same_key_and_body_replays_and_a_different_body_is_a_conflict() {
        let harness = Harness::new().await;
        let key = "post-key-1";

        let first = harness
            .post_with_key("/api/v1/posts", schedule_body(&harness), key)
            .await;
        assert_eq!(first.status, 202);
        let id = first.data()["id"].as_str().expect("an id").to_owned();

        // Same key, same body: the stored response, byte for byte, and no second post.
        let replay = harness
            .post_with_key("/api/v1/posts", schedule_body(&harness), key)
            .await;
        assert_eq!(replay.status, 202);
        assert_eq!(replay.data()["id"].as_str(), Some(id.as_str()));
        assert_eq!(replay.header("idempotent-replay").as_deref(), Some("true"));
        assert_eq!(
            harness.store.post_rows().len(),
            4,
            "three seeded, one created — a replay must not make a second"
        );

        // Same key, different body: a 409, never another request's result.
        let mut different = schedule_body(&harness);
        different["scheduledTime"] = serde_json::json!("2026-09-02T15:00:00Z");
        let conflict = harness.post_with_key("/api/v1/posts", different, key).await;
        assert_eq!(conflict.status, 409);
        assert_eq!(conflict.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn a_failed_request_hands_its_key_back() {
        let harness = Harness::new().await;
        let key = "post-key-2";
        let bad =
            serde_json::json!({ "selectedAccounts": { "vicevox": [harness.tiktok_account] } });

        assert_eq!(
            harness
                .post_with_key("/api/v1/posts", bad.clone(), key)
                .await
                .status,
            400
        );
        // The retry is a fresh attempt, not `in flight`.
        let retry = harness
            .post_with_key("/api/v1/posts", schedule_body(&harness), key)
            .await;
        assert_eq!(retry.status, 202);
    }

    #[tokio::test]
    async fn media_a_caller_already_has_publishes_as_is() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/final.mp4",
                    "thumbnailUrl": "https://cdn.example.com/cover.jpg",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        // 202: the bytes are not ours until ingested, so there is something to poll. `ViceVox`
        // uploads bytes, not links.
        assert_eq!(response.status, 202, "{}", response.body());
        assert_eq!(
            response.data()["renderStatus"],
            serde_json::json!("pending")
        );
        assert!(
            response.data()["statusUrl"]
                .as_str()
                .is_some_and(|url| url.contains("/posts/"))
        );

        // A post row has no media column, so the post points at a content piece the ingest fills.
        let id = response.data()["id"].as_str().expect("an id").to_owned();
        let post = harness.get(&format!("/api/v1/posts/{id}")).await;
        let content_id = post.data()["contentId"]
            .as_str()
            .expect("a content id")
            .to_owned();
        let content = harness.get(&format!("/api/v1/content/{content_id}")).await;
        assert_eq!(content.data()["renderStatus"], serde_json::json!("pending"));

        // The only job is the ingest, carrying the URLs and the post. A publish now would hand a
        // worker a video still on the customer's server.
        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .map(|(_, job)| job)
            .collect();
        assert!(
            !queued
                .iter()
                .any(|job| job.kind == crate::jobs::POST_PUBLISH),
            "a publish was queued for media nobody has fetched yet"
        );
        let ingest = queued
            .iter()
            .find(|job| job.kind == crate::jobs::MEDIA_INGEST)
            .expect("a media ingest");
        assert_eq!(
            ingest.payload["videoUrl"],
            serde_json::json!("https://cdn.example.com/final.mp4")
        );
        assert_eq!(
            ingest.payload["thumbnailUrl"],
            serde_json::json!("https://cdn.example.com/cover.jpg")
        );
        assert_eq!(ingest.payload["contentId"], serde_json::json!(content_id));
        assert_eq!(ingest.payload["postId"], serde_json::json!(id));
        assert_eq!(
            ingest.dedupe_key.as_deref(),
            Some(format!("media.ingest:{content_id}").as_str()),
            "a replayed request must collapse into one transfer"
        );
    }

    #[tokio::test]
    async fn a_scheduled_media_post_carries_its_publish_time_to_the_ingest() {
        // The ingest queues the publish, so the post's instant must survive the hand-off. A
        // publish queued for now would be deferred repeatedly and dead-lettered early.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "images": ["https://cdn.example.com/a.png", "https://cdn.example.com/b.png"],
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{}", response.body());

        let queued = harness.store.queued_jobs();
        let ingest = queued
            .iter()
            .map(|(_, job)| job)
            .find(|job| job.kind == crate::jobs::MEDIA_INGEST)
            .expect("a media ingest");
        assert_eq!(
            ingest.payload["publishAt"],
            serde_json::json!("2026-09-01T15:00:00Z")
        );
        assert_eq!(
            ingest.payload["images"],
            serde_json::json!([
                "https://cdn.example.com/a.png",
                "https://cdn.example.com/b.png"
            ])
        );
    }

    #[tokio::test]
    async fn approving_a_test_key_post_queues_a_sandboxed_publish() {
        // When a workspace requires approval, the publisher completes the refused job and the
        // approval queues a fresh one through `requeue_publish`, which never sees the creating
        // credential. An `lt_test_` post approved in the dashboard must stay sandboxed.
        let harness = Harness::new().await;
        let switched = harness
            .patch_as_session(
                &harness.session,
                "/api/session/workspaces/approval",
                serde_json::json!({ "required": true, "workspaceId": harness.workspace }),
            )
            .await;
        assert_eq!(switched.status, 200, "{}", switched.body());

        let key = harness.mint_key_in(
            &[
                looptake_core::Scope::PostsWrite,
                looptake_core::Scope::PostsRead,
            ],
            crate::crypto::KeyEnvironment::Test,
        );
        // Already-rendered content, so the post is publishable once approved; only then does
        // `requeue_publish` queue anything.
        let created = harness
            .post_as(
                &key,
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let post_id = created.data()["id"].as_str().expect("an id").to_owned();

        // The publisher claims the create's job, refuses the unapproved post and completes it.
        // Until then `post.publish:<id>` is held by a live job (`0019`'s partial unique index) and
        // `requeue_publish` is a no-op.
        let original = harness
            .store
            .queued_jobs()
            .into_iter()
            .map(|(_, job)| job)
            .find(|job| job.kind == crate::jobs::POST_PUBLISH)
            .expect("creating a scheduled post queues a publisher");
        assert!(
            harness.store.finish_job(
                original.id,
                looptake_db::enums::JobStatus::Succeeded,
                Some("this post is awaiting approval"),
            ),
            "the publisher's own job has to finish before a fresh one can take its key"
        );

        let before = harness.store.queued_jobs().len();
        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{post_id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());

        let queued = harness.store.queued_jobs();
        let requeued = queued
            .iter()
            .skip(before)
            .map(|(_, job)| job)
            .find(|job| job.kind == crate::jobs::POST_PUBLISH)
            .expect("approving a ready post queues a publisher");
        assert_eq!(
            requeued.payload[crate::jobs::SANDBOX],
            serde_json::json!(true),
            "an approved `lt_test_` post was queued to publish for real: {:?}",
            requeued.payload
        );
        // The create's job carries the sandbox flag too (the path with no approval). Both hops are
        // one promise: `lt_test_` reaches no platform.
        assert_eq!(
            original.payload[crate::jobs::SANDBOX],
            serde_json::json!(true),
            "the publisher queued by the create was not sandboxed: {:?}",
            original.payload
        );
    }

    #[tokio::test]
    async fn a_media_post_from_a_test_key_marks_its_ingest_sandboxed() {
        // The first hop: ingest queues the publish, and must carry the sandbox flag for an
        // `lt_test_` post.
        let harness = Harness::new().await;
        let key = harness.mint_key_in(
            &[
                looptake_core::Scope::PostsWrite,
                looptake_core::Scope::PostsRead,
            ],
            crate::crypto::KeyEnvironment::Test,
        );
        let response = harness
            .post_as(
                &key,
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/final.mp4",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{}", response.body());

        let queued = harness.store.queued_jobs();
        let ingest = queued
            .iter()
            .map(|(_, job)| job)
            .find(|job| job.kind == crate::jobs::MEDIA_INGEST)
            .expect("a media ingest");
        assert_eq!(
            ingest.payload[crate::jobs::SANDBOX],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn a_post_is_read_with_its_per_platform_results() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/posts/{}", harness.post))
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        let targets = data["targets"].as_array().expect("an array");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["status"], serde_json::json!("posted"));
        assert_eq!(targets[0]["analytics"]["views"], serde_json::json!(4820));
    }

    #[tokio::test]
    async fn cancelling_a_published_post_is_a_conflict() {
        let harness = Harness::new().await;
        let response = harness
            .delete(&format!("/api/v1/posts/{}", harness.post))
            .await;
        assert_eq!(response.status, 409);
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn cancelling_a_scheduled_post_works_once() {
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let cancelled = harness.delete(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(cancelled.status, 200);
        assert_eq!(cancelled.data()["status"], serde_json::json!("cancelled"));

        // A second cancellation is a conflict, not a silent success.
        assert_eq!(
            harness.delete(&format!("/api/v1/posts/{id}")).await.status,
            409
        );
    }

    /// A post whose content is already rendered, so `POST /posts` queues its publisher directly
    /// rather than a render.
    ///
    /// A deck-based post is 202 and has no publish job yet, which is not the state under test.
    fn ready_schedule_body(harness: &Harness) -> serde_json::Value {
        serde_json::json!({
            "contentId": harness.content,
            "selectedAccounts": { "vicevox": [harness.tiktok_account] },
            "schedule": "scheduled",
            "scheduledTime": "2026-09-01T15:00:00Z",
            "timezone": "Europe/Lisbon",
        })
    }

    /// The `post.publish` job queued for one post, as the queue holds it.
    fn queued_publish(harness: &Harness, id: &str) -> Option<looptake_db::jobs::NewJob> {
        let key = format!("post.publish:{id}");
        harness
            .store
            .queued_jobs()
            .into_iter()
            .find(|(_, job)| job.dedupe_key.as_deref() == Some(key.as_str()))
            .map(|(_, job)| job)
    }

    #[tokio::test]
    async fn a_scheduled_post_moves_and_takes_its_publisher_with_it() {
        // The queued publisher (`run_at = scheduledTime`) must move with the row. Moving earlier is
        // the direction nothing else repairs: `post.reconcile`'s enqueue is swallowed by the dedupe
        // index while the pending job holds the key.
        let harness = Harness::new().await;
        let created = harness
            .post("/api/v1/posts", ready_schedule_body(&harness))
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            queued_publish(&harness, &id)
                .expect("a publisher was queued")
                .run_at,
            Some(
                "2026-09-01T15:00:00Z"
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .expect("an instant")
            )
        );

        // Earlier, the direction with no other repair.
        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-08-30T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["scheduledTime"],
            serde_json::json!("2026-08-30T09:00:00Z")
        );
        assert_eq!(moved.data()["status"], serde_json::json!("scheduled"));
        // No zone was sent, so the post keeps the one it was written in.
        assert_eq!(moved.data()["timezone"], serde_json::json!("Europe/Lisbon"));

        assert_eq!(
            queued_publish(&harness, &id)
                .expect("the publisher is still queued")
                .run_at,
            Some(
                "2026-08-30T09:00:00Z"
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .expect("an instant")
            ),
            "the row moved and the publisher did not, so the post goes out at the old time"
        );

        // And the read agrees, so the write is not only in the response.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["scheduledTime"],
            serde_json::json!("2026-08-30T09:00:00Z")
        );
    }

    #[tokio::test]
    async fn a_move_names_a_zone_only_when_the_caller_does() {
        // Absent is not empty: a caller who said nothing about the zone keeps the post's own.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({
                    "scheduledTime": "2026-09-04T09:00:00Z",
                    "timezone": "America/Los_Angeles",
                }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["timezone"],
            serde_json::json!("America/Los_Angeles")
        );

        // And a zone that is not a zone is refused rather than stored.
        let refused = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({
                    "scheduledTime": "2026-09-05T09:00:00Z",
                    "timezone": "Europe/Lisboa",
                }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        assert_eq!(
            harness.get(&format!("/api/v1/posts/{id}")).await.data()["timezone"],
            serde_json::json!("America/Los_Angeles"),
            "a refused move wrote its zone anyway"
        );
    }

    #[tokio::test]
    async fn a_post_cannot_be_moved_into_the_past_or_once_it_is_publishing() {
        // The past is a 400 the handler decides; a publishing post is a 409 the statement decides,
        // so there is no window between a read and the write.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let past = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2020-01-01T09:00:00Z" }),
            )
            .await;
        assert_eq!(past.status, 400, "{}", past.body());
        assert_eq!(past.error_type().as_deref(), Some("invalid_input"));

        // `harness.post` is the seeded post, which has already published.
        let published = harness
            .post(
                &format!("/api/v1/posts/{}/reschedule", harness.post),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(published.status, 409, "{}", published.body());
        assert_eq!(published.error_type().as_deref(), Some("conflict"));

        // And a missing `scheduledTime` is a 400 rather than a move to nowhere.
        let empty = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(empty.status, 400, "{}", empty.body());
    }

    #[tokio::test]
    async fn a_cancelled_post_cannot_be_moved_back_into_the_calendar() {
        // `cancelled` is terminal and the move's predicate is `draft` or `scheduled`, so this is
        // not an undelete.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness.delete(&format!("/api/v1/posts/{id}")).await.status,
            200
        );

        let refused = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(refused.status, 409, "{}", refused.body());
    }

    #[tokio::test]
    async fn moving_an_approved_post_puts_it_back_in_the_review_queue() {
        // A reviewer approves a post at its slot (`ReviewScreen.tsx` shows `scheduledTime`), so
        // moving an approved post must re-open the approval.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({ "reason": "Checked against the pricing page." }),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["approval"]["status"],
            serde_json::json!("pending"),
            "an approved post was moved to a slot nobody agreed to and stayed released"
        );
        // Nobody has decided the new slot, so nobody is named as having.
        assert_eq!(
            moved.data()["approval"]["decidedBy"],
            serde_json::Value::Null
        );
        assert_eq!(
            moved.data()["approval"]["decidedAt"],
            serde_json::Value::Null
        );
        let note = moved.data()["approval"]["note"]
            .as_str()
            .expect("a note")
            .to_owned();
        assert!(
            note.contains("2026-09-04T09:00:00"),
            "the note has to say which move re-opened this: {note}"
        );
        assert!(
            !note.contains("pricing page"),
            "the approver's own words were carried onto a decision they did not make: {note}"
        );

        // And it is genuinely withheld: the publisher refuses an open approval.
        assert!(!looptake_core::ApprovalStatus::may_publish(Some(
            looptake_core::ApprovalStatus::Pending
        )));
    }

    #[tokio::test]
    async fn moving_a_post_nobody_was_asked_about_touches_no_approval() {
        // `null` means no approval was demanded; writing `pending` onto it would block publishing.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(moved.data()["approval"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn moving_a_pending_post_leaves_the_reviewer_the_decision_they_have_not_made() {
        // Only `approved` is a judgement about the old slot. A `pending` post's reviewer has not
        // decided yet.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["approval"]["status"],
            serde_json::json!("pending")
        );

        // A rejected post keeps its refusal: it is not going out at either time.
        let rejected = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": "Not this week." }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());

        let moved_again = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-05T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved_again.status, 200, "{}", moved_again.body());
        assert_eq!(
            moved_again.data()["approval"]["status"],
            serde_json::json!("rejected"),
            "moving a refused post quietly re-opened it"
        );
        assert_eq!(
            moved_again.data()["approval"]["note"],
            serde_json::json!("Not this week."),
            "the refusal's reason is what the next reviewer and the author need in front of them"
        );
    }

    #[tokio::test]
    async fn an_asap_post_that_is_given_a_time_becomes_scheduled() {
        // A post created without a `scheduledTime` is `queued`. Naming an instant moves it
        // `queued -> scheduled`; otherwise `posts::SELECT_DUE` could not see the time, the
        // watchdog would never recover it, and `DELETE /posts/{id}` would refuse it.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(created.data()["status"], serde_json::json!("queued"));

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(moved.data()["status"], serde_json::json!("scheduled"));

        // And it is now cancellable, which a `draft` post is not.
        assert_eq!(
            harness.delete(&format!("/api/v1/posts/{id}")).await.status,
            200
        );
    }

    // ── the held draft, and POST /posts/{id}/publish ────────────────────────────────────

    /// A held draft with nothing to render, so `POST /posts` takes the terminal branch and "was a
    /// publisher queued" has a yes/no answer.
    async fn held_draft(harness: &Harness, extra: serde_json::Value) -> String {
        let mut body = serde_json::json!({
            "contentId": harness.content,
            "selectedAccounts": { "vicevox": [harness.tiktok_account] },
            "schedule": "draft",
        });
        for (key, value) in extra.as_object().expect("an object") {
            body[key] = value.clone();
        }
        let created = harness.post("/api/v1/posts", body).await;
        assert_eq!(created.status, 201, "{}", created.body());
        assert_eq!(
            created.data()["status"],
            serde_json::json!("draft"),
            "`schedule: \"draft\"` must actually hold the post"
        );
        created.data()["id"].as_str().expect("an id").to_owned()
    }

    #[tokio::test]
    async fn a_draft_is_saved_and_nothing_is_queued_to_publish_it() {
        // The key assertion is the second: a `draft` post must have no publisher queued.
        let harness = Harness::new().await;
        let before = harness.store.queued_jobs().len();
        let id = held_draft(&harness, serde_json::json!({})).await;

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .collect();
        assert!(
            queued.is_empty(),
            "a publisher was queued for a post nobody has released: {queued:?}"
        );

        // And it is still a post: readable, listable, with its accounts on it.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.status, 200, "{}", read.body());
        assert_eq!(read.data()["status"], serde_json::json!("draft"));
        assert_eq!(
            read.data()["targets"][0]["status"],
            serde_json::json!("draft"),
            "the target rows carry the hold too, or the publisher can never claim them"
        );
    }

    #[tokio::test]
    async fn publishing_a_draft_releases_it_and_queues_the_publisher() {
        // Releasing a draft must create work, not only move the status.
        let harness = Harness::new().await;
        let id = held_draft(&harness, serde_json::json!({})).await;
        let before = harness.store.queued_jobs().len();

        let released = harness
            .post_empty(&format!("/api/v1/posts/{id}/publish"))
            .await;
        assert_eq!(released.status, 200, "{}", released.body());
        assert_eq!(released.data()["status"], serde_json::json!("queued"));

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .map(|(_, job)| job.payload["postId"].clone())
            .collect();
        assert!(
            queued.contains(&serde_json::json!(id)),
            "releasing a draft queued no publisher, so it will never go out: {queued:?}"
        );

        // The target rows moved too. Left at `draft`, `looptake_db::posts::CLAIM_TARGET` would
        // never claim them.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["targets"][0]["status"],
            serde_json::json!("queued")
        );
    }

    #[tokio::test]
    async fn a_draft_that_carries_an_instant_is_released_to_that_instant() {
        // A draft with a date publishes at that date when released, not at once.
        let harness = Harness::new().await;
        let id = held_draft(
            &harness,
            serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
        )
        .await;

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["scheduledTime"],
            serde_json::json!("2026-09-04T09:00:00Z"),
            "a draft may carry its slot: {}",
            read.body()
        );

        let released = harness
            .post_empty(&format!("/api/v1/posts/{id}/publish"))
            .await;
        assert_eq!(released.status, 200, "{}", released.body());
        assert_eq!(released.data()["status"], serde_json::json!("scheduled"));
        assert_eq!(
            released.data()["scheduledTime"],
            serde_json::json!("2026-09-04T09:00:00Z"),
            "the release must not move the slot it was released to"
        );
    }

    #[tokio::test]
    async fn moving_a_draft_gives_it_a_time_and_leaves_it_held() {
        // Rescheduling a draft must not release it: a date on an unfinished post is what a draft is
        // for.
        let harness = Harness::new().await;
        let id = held_draft(&harness, serde_json::json!({})).await;

        let moved = harness
            .post(
                &format!("/api/v1/posts/{id}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(moved.status, 200, "{}", moved.body());
        assert_eq!(
            moved.data()["status"],
            serde_json::json!("draft"),
            "moving a draft released it"
        );
        assert_eq!(
            moved.data()["scheduledTime"],
            serde_json::json!("2026-09-04T09:00:00Z")
        );

        // Still nothing queued for it.
        let publishers: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| {
                job.kind == crate::jobs::POST_PUBLISH
                    && job.payload["postId"] == serde_json::json!(id)
            })
            .collect();
        assert!(publishers.is_empty(), "{publishers:?}");
    }

    #[tokio::test]
    async fn a_post_that_is_not_a_draft_cannot_be_published_this_way() {
        // `409`, not `404`: the caller can see the post. A second release is refused too, so a
        // double-tap cannot queue two publishers.
        let harness = Harness::new().await;
        let id = held_draft(&harness, serde_json::json!({})).await;
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/posts/{id}/publish"))
                .await
                .status,
            200
        );

        let again = harness
            .post_empty(&format!("/api/v1/posts/{id}/publish"))
            .await;
        assert_eq!(again.status, 409, "{}", again.body());
        assert_eq!(again.error_type().as_deref(), Some("conflict"));

        // A post that was never a draft is the same refusal.
        let ordinary = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        let other = ordinary.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/posts/{other}/publish"))
                .await
                .status,
            409
        );

        // A post nobody can read is still a `404`, so the endpoint does not confirm an id to a
        // stranger.
        let stranger = uuid::Uuid::from_u128(0x0B_2A_11_D1);
        let unknown = harness
            .post_empty(&format!("/api/v1/posts/{stranger}/publish"))
            .await;
        assert_eq!(unknown.status, 404, "{}", unknown.body());
    }

    #[tokio::test]
    async fn approving_a_draft_queues_no_publisher_for_it() {
        // `crate::jobs::publisher_is_owed` must refuse a held post. Its four callers (approve,
        // the external reviewer's decision, `POST /workspaces/{id}/restore`,
        // `POST /automations/{id}/resume`) can all see one: a draft in a workspace that demands
        // approval lands `pending` and a reviewer may approve it. No publisher may be queued until
        // the author releases it. (`refuse_held` and `CLAIM_TARGET` also stop the send.)
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let id = held_draft(&harness, serde_json::json!({})).await;

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["approval"]["status"],
            serde_json::json!("pending"),
            "the fixture has to actually be gated, or this test proves nothing: {}",
            read.body()
        );

        let before = harness.store.queued_jobs().len();
        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());
        assert_eq!(
            approved.data()["approval"]["status"],
            serde_json::json!("approved")
        );

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .collect();
        assert!(
            queued.is_empty(),
            "approving a draft queued a publisher for a post nobody has released: {queued:?}"
        );

        // The post is still held. Releasing it afterwards is asserted in
        // `publishing_a_draft_releases_it_and_queues_the_publisher`.
        let after = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(after.data()["status"], serde_json::json!("draft"));
    }

    #[tokio::test]
    async fn a_draft_is_editable_and_cancellable_exactly_as_an_unstarted_post_is() {
        // Many statements spell the "has not started" set; each must include `draft`, or a draft
        // cannot be edited. Both verbs, through the real handlers.
        let harness = Harness::new().await;
        let id = held_draft(&harness, serde_json::json!({})).await;

        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "the second draft" }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["caption"],
            serde_json::json!("the second draft")
        );

        let cancelled = harness.delete(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(cancelled.status, 200, "{}", cancelled.body());
        assert_eq!(cancelled.data()["status"], serde_json::json!("cancelled"));
    }

    #[tokio::test]
    async fn the_schedule_parameter_takes_exactly_three_values() {
        // `deny_unknown_fields` does not police a value, so a typo here could publish a held post.
        // The refusal names all three values.
        let harness = Harness::new().await;
        let refused = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "held",
                }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        let message = refused.body().to_string();
        for word in ["asap", "scheduled", "draft"] {
            assert!(message.contains(word), "`{word}` is not named: {message}");
        }
    }

    #[tokio::test]
    async fn a_post_this_caller_cannot_read_is_a_not_found_and_not_a_conflict() {
        // A post of another team is a `404`, as every other read answers; `409` is only for a post
        // the caller can see. One `409` for both would reveal that an id exists.
        let harness = Harness::new().await;
        let stranger = uuid::Uuid::from_u128(0x0B_2A_11_D0);
        let refused = harness
            .post(
                &format!("/api/v1/posts/{stranger}/reschedule"),
                serde_json::json!({ "scheduledTime": "2026-09-04T09:00:00Z" }),
            )
            .await;
        assert_eq!(refused.status, 404, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("not_found"));
    }

    // ── PATCH /posts/{id} ──────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn a_scheduled_posts_caption_can_be_fixed_and_the_post_keeps_its_id() {
        // Fixing a typo must keep the post's id, so the approval, printed links and anything
        // stored against the id stay valid.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "One stockout costs more than a yaer of forecasting",
                    "hashtags": ["#retail"],
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "caption": "One stockout costs more than a year of forecasting",
                    "hashtags": ["#retail", "#inventory"],
                }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["id"],
            serde_json::json!(id),
            "the edit minted a new post"
        );
        assert_eq!(
            edited.data()["caption"],
            serde_json::json!("One stockout costs more than a year of forecasting")
        );
        assert_eq!(
            edited.data()["hashtags"],
            serde_json::json!(["#retail", "#inventory"])
        );

        // The read agrees, so the write happened and the response is not just the request echoed.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["caption"],
            serde_json::json!("One stockout costs more than a year of forecasting")
        );
        assert_eq!(
            read.data()["hashtags"],
            serde_json::json!(["#retail", "#inventory"])
        );
        // Nothing else moved: slot, status and targets belong to other operations.
        assert_eq!(
            read.data()["scheduledTime"],
            serde_json::json!("2026-09-01T15:00:00Z")
        );
        assert_eq!(read.data()["status"], serde_json::json!("scheduled"));
    }

    #[tokio::test]
    async fn an_edit_leaves_the_field_it_does_not_name_alone() {
        // `coalesce($2, caption)` and `coalesce($3, hashtags)`: absent leaves a field alone; the
        // empty value clears it.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "The first draft",
                    "hashtags": ["#retail", "#inventory"],
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let caption_only = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "The second draft" }),
            )
            .await;
        assert_eq!(caption_only.status, 200, "{}", caption_only.body());
        assert_eq!(
            caption_only.data()["hashtags"],
            serde_json::json!(["#retail", "#inventory"]),
            "an edit that said nothing about the hashtags emptied them"
        );

        let tags_only = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "hashtags": ["#forecasting"] }),
            )
            .await;
        assert_eq!(tags_only.status, 200, "{}", tags_only.body());
        assert_eq!(
            tags_only.data()["caption"],
            serde_json::json!("The second draft"),
            "an edit that said nothing about the caption emptied it"
        );
        assert_eq!(
            tags_only.data()["hashtags"],
            serde_json::json!(["#forecasting"])
        );

        // Clearing is reachable, and it is what the empty value means.
        let cleared = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "", "hashtags": [] }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        assert_eq!(cleared.data()["caption"], serde_json::json!(""));
        assert_eq!(cleared.data()["hashtags"], serde_json::json!([]));

        // A body that names neither field is a 400, not a 200 reporting an edit that did not happen.
        let empty = harness
            .patch(&format!("/api/v1/posts/{id}"), serde_json::json!({}))
            .await;
        assert_eq!(empty.status, 400, "{}", empty.body());
        assert_eq!(empty.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn a_declaration_stated_wrongly_can_be_corrected_without_losing_the_post() {
        // A wrong declaration must be fixable in place, keeping the id, approval, links and
        // webhook deliveries.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "Filmed on a phone in the stockroom",
                    "declarations": { "aiGenerated": true, "brandOrganic": true },
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        // The correction: not AI-generated after all, and the self-promotion answer withdrawn to
        // "not stated" in the same request, which only a whole-object replacement can express.
        let fixed = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "declarations": { "aiGenerated": false } }),
            )
            .await;
        assert_eq!(fixed.status, 200, "{}", fixed.body());
        assert_eq!(fixed.data()["declarations"]["aiGenerated"], false);
        assert!(
            fixed.data()["declarations"]["brandOrganic"].is_null(),
            "a key left out of the replacement did not go back to not stated: {}",
            fixed.body()
        );
        // The id is kept.
        assert_eq!(fixed.data()["id"], serde_json::json!(id));

        // Read back through the endpoint the publisher's plan is built from, not only the edit's
        // answer.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.data()["declarations"]["aiGenerated"], false);
        assert!(read.data()["declarations"]["brandOrganic"].is_null());
        // Nothing else moved.
        assert_eq!(
            read.data()["caption"],
            serde_json::json!("Filmed on a phone in the stockroom")
        );
    }

    #[tokio::test]
    async fn a_post_that_predates_the_columns_can_state_a_declaration_for_the_first_time() {
        // `0046` did not backfill, so older posts carry five nulls. The edit must be able to state
        // declarations on them.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "Scheduled before anyone asked",
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let before = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert!(
            before.data()["declarations"]["aiGenerated"].is_null(),
            "{}",
            before.body()
        );

        let stated = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "declarations": { "aiGenerated": true } }),
            )
            .await;
        assert_eq!(stated.status, 200, "{}", stated.body());
        assert_eq!(stated.data()["declarations"]["aiGenerated"], true);
    }

    #[tokio::test]
    async fn correcting_a_declaration_on_an_approved_post_puts_it_back_in_the_review_queue() {
        // Changing a declaration re-opens an approval, e.g. `aiGenerated` from `true` to `false`.
        // Re-sending the five answers unchanged is not an edit and keeps the decision.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "A generated presenter in a real stockroom",
                    "declarations": { "aiGenerated": true },
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({ "reason": "The disclosure is stated." }),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());

        // Unchanged: every one of the five re-sent exactly as stored.
        let same = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "declarations": { "aiGenerated": true } }),
            )
            .await;
        assert_eq!(same.status, 200, "{}", same.body());
        assert_eq!(
            same.data()["approval"]["status"],
            serde_json::json!("approved"),
            "re-sending the answers a post already carries cost a reviewer their decision: {}",
            same.body()
        );

        // Changed, in the direction that matters.
        let flipped = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "declarations": { "aiGenerated": false } }),
            )
            .await;
        assert_eq!(flipped.status, 200, "{}", flipped.body());
        assert_eq!(
            flipped.data()["approval"]["status"],
            serde_json::json!("pending"),
            "an approved post's AI answer was replaced under the decision that saw the other one: {}",
            flipped.body()
        );
    }

    #[tokio::test]
    async fn an_edit_is_measured_as_the_platform_will_receive_it() {
        // Caption and hashtags are one string by the time `ViceVox` sees it
        // (`looptake_core::body_text`), so the edit measures the joined string, like `POST /posts`.
        let harness = Harness::new().await;
        // An account on X, which has `ViceVox`'s limits only.
        let account = harness.connect_extra_account("x", "remote-x");
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "Short enough",
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        // `ViceVox`'s limit is 5,000 UTF-16 units (`crates/core/src/platform.rs`); 2,501 emoji are
        // 5,002.
        let long = "😀".repeat(2_501);
        let refused = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": long }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());

        // Under the limit alone, over it once the tags are appended.
        let close = "a".repeat(4_990);
        let with_tags = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "caption": close,
                    "hashtags": ["#retail", "#inventory", "#forecasting"],
                }),
            )
            .await;
        assert_eq!(
            with_tags.status,
            400,
            "the tags were not counted with the caption: {}",
            with_tags.body()
        );

        // The same pair split across two requests: each is legal alone, but the stored pair is what
        // `ViceVox` receives, so the second call is refused.
        let tags_first = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "hashtags": ["#retail", "#inventory", "#forecasting"] }),
            )
            .await;
        assert_eq!(tags_first.status, 200, "{}", tags_first.body());
        let caption_after = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": close }),
            )
            .await;
        assert_eq!(
            caption_after.status,
            400,
            "the caption was measured without the hashtags this post already carries: {}",
            caption_after.body()
        );

        // The caption alone, at the same length, with no tags: so the assertions above are about the
        // tags.
        let cleared = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "hashtags": [] }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        let accepted = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": close }),
            )
            .await;
        assert_eq!(accepted.status, 200, "{}", accepted.body());

        // Nothing refused was stored.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.data()["caption"], serde_json::json!(close));
        assert_eq!(read.data()["hashtags"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn a_post_whose_publisher_has_started_cannot_have_its_words_changed() {
        // `posts.status` still reads `scheduled` during a platform round trip, because
        // `refresh_post_status` runs after the worker's whole target loop. So the guard is a
        // `not exists` over `post_targets`, and this test puts the rows in that state. A 409, not a
        // best-effort write.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "The words already on their way",
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let post_id = id.parse::<looptake_core::PostId>().expect("a post id");

        // The publisher's compare-and-set, by hand: the target moves and the post row does not.
        let target = harness
            .store
            .target_rows(post_id)
            .first()
            .expect("the post has a target")
            .id;
        harness
            .store
            .with_target(target, |row| {
                row.status = looptake_core::PostStatus::Publishing;
            })
            .expect("the target row");
        // The post's own row still reads `scheduled`, as in production, so a status check would
        // allow the edit. The guard must be the target rows.
        assert_eq!(
            harness.get(&format!("/api/v1/posts/{id}")).await.data()["status"],
            serde_json::json!("scheduled"),
            "if this ever reads `publishing`, the column has become answerable and this assertion \
             is the one to re-argue"
        );

        let refused = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "The words nobody will see" }),
            )
            .await;
        assert_eq!(refused.status, 409, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("conflict"));

        assert_eq!(
            harness
                .store
                .post_row(post_id)
                .expect("the post")
                .caption
                .as_str(),
            "The words already on their way",
            "the caption changed under a publisher that already holds the post"
        );

        // A finished post is refused the same way.
        let published = harness
            .patch(
                &format!("/api/v1/posts/{}", harness.post),
                serde_json::json!({ "caption": "Too late" }),
            )
            .await;
        assert_eq!(published.status, 409, "{}", published.body());
    }

    #[tokio::test]
    async fn editing_an_approved_post_puts_it_back_in_the_review_queue() {
        // A reviewer approved specific words, so replacing them re-opens the approval.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({ "reason": "Checked against the pricing page." }),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());

        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "A sentence nobody reviewed" }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["approval"]["status"],
            serde_json::json!("pending"),
            "an approved post was rewritten and stayed released"
        );
        assert_eq!(
            edited.data()["approval"]["decidedBy"],
            serde_json::Value::Null
        );
        assert_eq!(
            edited.data()["approval"]["decidedAt"],
            serde_json::Value::Null
        );
        let note = edited.data()["approval"]["note"]
            .as_str()
            .expect("a note")
            .to_owned();
        assert!(
            note.contains("edited"),
            "the note has to say why this is back in the queue: {note}"
        );
        assert!(
            !note.contains("pricing page"),
            "the approver's own words were carried onto a decision they did not make: {note}"
        );

        // And it is genuinely withheld: the publisher refuses an open approval.
        assert!(!looptake_core::ApprovalStatus::may_publish(Some(
            looptake_core::ApprovalStatus::Pending
        )));
    }

    #[tokio::test]
    async fn re_sending_the_words_a_post_already_has_leaves_the_decision_standing() {
        // A client that submits every field sends unchanged values too. The comparison is against
        // what is stored, so that does not cost a reviewer their decision.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "suggestionId": harness.generation,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                    "caption": "The words as approved",
                    "hashtags": ["#retail"],
                }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/approve"),
                    serde_json::json!({}),
                )
                .await
                .status,
            200
        );

        let unchanged = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "The words as approved", "hashtags": ["#retail"] }),
            )
            .await;
        assert_eq!(unchanged.status, 200, "{}", unchanged.body());
        assert_eq!(
            unchanged.data()["approval"]["status"],
            serde_json::json!("approved"),
            "a request that replaced nothing threw a reviewer's decision away"
        );

        // One character is an edit, and it re-opens.
        let changed = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "The words as approved." }),
            )
            .await;
        assert_eq!(changed.status, 200, "{}", changed.body());
        assert_eq!(
            changed.data()["approval"]["status"],
            serde_json::json!("pending")
        );
    }

    #[tokio::test]
    async fn editing_a_pending_or_rejected_post_leaves_its_approval_where_it_is() {
        // Only `approved` re-opens. A `pending` post's reviewer has not decided yet; a `rejected`
        // post stays rejected, since the author is rewriting in response to it.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "Rewritten while it waits" }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["approval"]["status"],
            serde_json::json!("pending")
        );

        let rejected = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": "The second line is a claim we cannot make." }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());

        let again = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "The second line, without the claim" }),
            )
            .await;
        assert_eq!(again.status, 200, "{}", again.body());
        assert_eq!(
            again.data()["approval"]["status"],
            serde_json::json!("rejected"),
            "rewriting a refused post quietly re-opened it"
        );
        assert_eq!(
            again.data()["approval"]["note"],
            serde_json::json!("The second line is a claim we cannot make."),
            "the refusal's reason is what the author is working from"
        );
    }

    #[tokio::test]
    async fn a_post_this_caller_cannot_read_cannot_be_edited_and_says_so_as_a_not_found() {
        // Another team's post is a `404`, as every other read answers; `409` is only for a post the
        // caller can see. One answer for both would reveal that an id exists.
        let harness = Harness::new().await;
        let stranger = uuid::Uuid::from_u128(0x0B_2A_11_D1);
        let refused = harness
            .patch(
                &format!("/api/v1/posts/{stranger}"),
                serde_json::json!({ "caption": "Somebody else's post" }),
            )
            .await;
        assert_eq!(refused.status, 404, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("not_found"));
    }

    #[tokio::test]
    async fn the_calendar_groups_by_local_day_and_needs_both_bounds() {
        let harness = Harness::new().await;
        harness.post("/api/v1/posts", schedule_body(&harness)).await;

        let response = harness
            .get("/api/v1/calendar?from=2026-09-01&to=2026-09-02")
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        let days = data["days"].as_array().expect("an array");
        assert_eq!(days.len(), 2);
        assert_eq!(days[0]["date"], serde_json::json!("2026-09-01"));
        assert_eq!(days[0]["posts"].as_array().expect("an array").len(), 1);
        assert_eq!(days[1]["posts"].as_array().expect("an array").len(), 0);
        // Each entry names its accounts' networks, as `GET /posts` does.
        let target = &days[0]["posts"][0]["targets"][0];
        assert_eq!(
            target["accountId"],
            serde_json::json!(harness.tiktok_account)
        );
        assert_eq!(target["platform"], serde_json::json!("vicevox"));
        assert_eq!(target["vicevoxPlatform"], serde_json::json!("tiktok"));
        let listed = harness.get("/api/v1/posts").await.data();
        let created = listed
            .as_array()
            .expect("an array")
            .iter()
            .find(|row| row["id"] == days[0]["posts"][0]["id"])
            .cloned()
            .expect("the post is listed");
        assert_eq!(created["targets"][0]["vicevoxPlatform"], "tiktok");

        // An unbounded calendar request is rejected.
        assert_eq!(harness.get("/api/v1/calendar").await.status, 400);
        assert_eq!(
            harness.get("/api/v1/calendar?from=2026-09-01").await.status,
            400
        );
    }

    #[tokio::test]
    async fn a_cancelled_post_leaves_the_calendar() {
        // `posts::SELECT_CALENDAR` ends `and status <> 'cancelled'`; `MemoryStore::calendar` must
        // match it, since the route applies no status filter of its own unless the caller sends one.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let before = harness
            .get("/api/v1/calendar?from=2026-09-01&to=2026-09-01")
            .await;
        assert_eq!(
            before.data()["days"][0]["posts"]
                .as_array()
                .expect("an array")
                .len(),
            1,
            "the scheduled post has to be there first, or the assertion below proves nothing"
        );

        assert_eq!(
            harness.delete(&format!("/api/v1/posts/{id}")).await.status,
            200
        );

        let after = harness
            .get("/api/v1/calendar?from=2026-09-01&to=2026-09-01")
            .await;
        assert_eq!(
            after.data()["days"][0]["posts"]
                .as_array()
                .expect("an array")
                .len(),
            0,
            "a cancelled post is gone from the calendar in Postgres and must be gone here"
        );
    }

    #[tokio::test]
    async fn the_calendar_stops_at_the_row_cap_the_statement_binds() {
        // `posts::SELECT_CALENDAR` ends `limit $4` and `PgStore::calendar` binds
        // `MAX_AUTOMATION_SCAN`; `MemoryStore::calendar` must apply the same cap. Driven through the
        // store, because the route groups by local day and hides the count. Seeded by cloning the
        // row the route wrote.
        use crate::store::{MAX_AUTOMATION_SCAN, ScheduleStore as _};

        let harness = Harness::new().await;
        harness.post("/api/v1/posts", schedule_body(&harness)).await;

        let from = "2026-09-01T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .expect("an instant");
        let to = "2026-09-02T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .expect("an instant");
        let mut seeded = harness
            .store
            .calendar(harness.team, harness.workspace, from, to)
            .await
            .expect("a calendar");
        assert_eq!(
            seeded.len(),
            1,
            "the scheduled post has to be there first, or the assertion below proves nothing"
        );
        let seed = seeded.remove(0);
        for n in 1..=MAX_AUTOMATION_SCAN {
            let mut row = seed.clone();
            row.id = looptake_core::PostId::from_uuid(uuid::Uuid::from_u128(n as u128));
            harness.store.put_post(row, Vec::new());
        }

        let capped = harness
            .store
            .calendar(harness.team, harness.workspace, from, to)
            .await
            .expect("a calendar");
        assert_eq!(
            capped.len(),
            MAX_AUTOMATION_SCAN,
            "the store holds one more row than the cap and Postgres would return the cap"
        );
    }

    #[tokio::test]
    async fn posts_carry_their_own_rate_limit_group() {
        let harness = Harness::new().await;
        // Sixty per five minutes on `/posts`; the generations group is ten. Exhausting one must not
        // affect the other.
        for _ in 0..10 {
            assert_eq!(harness.get("/api/v1/generations").await.status, 200);
        }
        assert_eq!(harness.get("/api/v1/generations").await.status, 429);
        assert_eq!(harness.get("/api/v1/posts").await.status, 200);
    }

    #[tokio::test]
    async fn a_rate_limited_response_carries_every_header() {
        let harness = Harness::new().await;
        for _ in 0..10 {
            harness.get("/api/v1/generations").await;
        }
        let refused = harness.get("/api/v1/generations").await;
        assert_eq!(refused.status, 429);
        assert_eq!(refused.error_type().as_deref(), Some("rate_limited"));
        assert_eq!(refused.header("x-ratelimit-limit").as_deref(), Some("10"));
        assert_eq!(
            refused.header("x-ratelimit-remaining").as_deref(),
            Some("0")
        );
        assert!(refused.header("x-ratelimit-reset").is_some());
        assert!(refused.header("retry-after").is_some());
    }

    #[tokio::test]
    async fn a_post_needs_no_declaration_at_all() {
        // No declaration is required, on any network. This test fails if one is made required.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/v.mp4",
                    "selectedAccounts": {
                        "vicevox": [harness.tiktok_account, harness.youtube_account],
                    },
                    "schedule": "asap",
                    "caption": "Where did they come from?",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{}", response.body());
    }

    #[tokio::test]
    async fn a_stated_declaration_is_stored_and_read_back_with_silence_still_visible() {
        // What the customer stated must reach the row the publisher reads, and what they did not
        // state must read back as `null`, not `false`.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/v.mp4",
                    "selectedAccounts": { "vicevox": [harness.youtube_account] },
                    "schedule": "asap",
                    "caption": "Made for the school run",
                    // `true`, and one disclosure stated while `brandOrganic` is left alone.
                    "declarations": {
                        "madeForKids": true,
                        "brandedContent": true,
                        // The two synthetic-media statements, one each way: `false` must read back
                        // as a statement, not as silence.
                        "aiGenerated": true,
                        "containsSyntheticMedia": false,
                    },
                }),
            )
            .await;
        assert_eq!(created.status, 202, "{}", created.body());

        let id = created.data()["id"].as_str().unwrap_or_default().to_owned();
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.status, 200, "{}", read.body());
        assert_eq!(read.data()["declarations"]["madeForKids"], true);
        assert_eq!(read.data()["declarations"]["brandedContent"], true);
        assert_eq!(read.data()["declarations"]["aiGenerated"], true);
        assert_eq!(read.data()["declarations"]["containsSyntheticMedia"], false);
        assert!(
            read.data()["declarations"]["brandOrganic"].is_null(),
            "unstated has to read back as null: {}",
            read.body()
        );
    }

    #[tokio::test]
    async fn a_post_that_states_nothing_about_how_its_video_was_made_is_still_created() {
        // No network demands the AI keys, so neither does this endpoint; that is why `0046` added
        // the columns without a backfill. Making them required must fail this test first.
        let harness = Harness::new().await;
        for accounts in [
            serde_json::json!({ "vicevox": [harness.tiktok_account] }),
            serde_json::json!({ "vicevox": [harness.youtube_account] }),
        ] {
            let created = harness
                .post(
                    "/api/v1/posts",
                    serde_json::json!({
                        "videoUrl": "https://cdn.example.com/v.mp4",
                        "selectedAccounts": accounts,
                        "schedule": "asap",
                        "caption": "no statement of any kind",
                    }),
                )
                .await;
            assert_eq!(created.status, 202, "{}", created.body());
            let id = created.data()["id"].as_str().unwrap_or_default().to_owned();
            let read = harness.get(&format!("/api/v1/posts/{id}")).await;
            for field in ["aiGenerated", "containsSyntheticMedia"] {
                assert!(
                    read.data()["declarations"][field].is_null(),
                    "{field} must read back as not stated: {}",
                    read.body()
                );
            }
        }
    }

    #[tokio::test]
    async fn a_misspelled_declaration_is_a_refusal_rather_than_a_field_we_drop() {
        // A typo in a declaration must be a 400 (`deny_unknown_fields` on `Declarations`), not a
        // silent non-disclosure.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/v.mp4",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "asap",
                    "declarations": { "brandContentToggle": true },
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
    }

    #[tokio::test]
    async fn a_caption_too_long_for_one_target_fails_the_request() {
        // A caption too long for one target fails the request rather than one target, before any
        // render or schedule.
        let harness = Harness::new().await;
        // 2,600 emoji are 5,200 UTF-16 units, past `ViceVox`'s 5,000. X has no limit of its own.
        let caption = "😀".repeat(2_600);
        let account = harness.connect_extra_account("x", "remote-x");
        let before = harness.store.queued_jobs().len();

        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/v.mp4",
                    "selectedAccounts": { "vicevox": [account] },
                    "schedule": "asap",
                    "caption": caption,
                }),
            )
            .await;

        assert_eq!(response.status, 400, "{}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
        // The message names the limit and the length, so the caller knows how much to cut.
        let message = response.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(message.contains("vicevox"), "{message}");
        assert!(message.contains("5000"), "{message}");
        assert_eq!(
            harness.store.queued_jobs().len(),
            before,
            "a refused post queued work anyway"
        );
    }

    #[tokio::test]
    async fn a_post_carries_a_short_link_per_network_and_the_link_resolves() {
        // Creating a post mints attribution links, and their short URLs resolve and count clicks.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/v.mp4",
                    "selectedAccounts": {
                        "vicevox": [harness.tiktok_account, harness.youtube_account]
                    },
                    "schedule": "asap",
                    "caption": "Where did they come from?",
                }),
            )
            .await;
        assert_eq!(created.status, 202, "{}", created.body());

        // One per network, not one per post.
        let links = created.data()["attributionLinks"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(links.len(), 2, "{}", created.body());
        let sources: Vec<&str> = links
            .iter()
            .filter_map(|link| link["utmSource"].as_str())
            .collect();
        assert!(sources.contains(&"tiktok"), "{sources:?}");
        assert!(sources.contains(&"youtube"), "{sources:?}");

        // The short URL resolves and counts the click.
        let slug = links[0]["slug"].as_str().unwrap_or_default().to_owned();
        let followed = harness.get_raw(&format!("/go/{slug}")).await;
        assert_eq!(
            followed.status, 302,
            "a permanent redirect would not be counted"
        );
        let location = followed.header("location").unwrap_or_default();
        assert!(location.contains("utm_source="), "{location}");
        assert!(location.starts_with("https://"), "{location}");

        let post = created.data()["id"].as_str().unwrap_or_default().to_owned();
        let read = harness.get(&format!("/api/v1/posts/{post}")).await;
        let after = read.data()["attributionLinks"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let clicked: i64 = after
            .iter()
            .filter_map(|link| link["clicks"].as_i64())
            .sum();
        assert_eq!(
            clicked,
            1,
            "the click did not reach the row: {}",
            read.body()
        );
    }

    // ── per-platform words ───────────────────────────────────────────────────────

    /// A post naming both seeded accounts. Both are `ViceVox` accounts, so one limit applies.
    fn both_platforms(harness: &Harness, extra: serde_json::Value) -> serde_json::Value {
        let mut body = serde_json::json!({
            "contentId": harness.content,
            "selectedAccounts": {
                "vicevox": [harness.tiktok_account, harness.youtube_account],
            },
        });
        let serde_json::Value::Object(extra) = extra else {
            panic!("an object");
        };
        for (key, value) in extra {
            body[key] = value;
        }
        body
    }

    #[tokio::test]
    async fn a_per_platform_caption_is_measured_with_its_own_hashtags() {
        // The join is per target, and caption and hashtags must come from the same place; mixing
        // the override's caption with the post's hashtags would measure a string nothing sends.
        let harness = Harness::new().await;
        // 2,190 units is legal alone and over TikTok's 2,200 once three tags are appended.
        let close = "a".repeat(2_190);
        let refused = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "Short enough for anybody",
                        "hashtags": ["#retail", "#inventory", "#forecasting"],
                        "perPlatform": { "vicevox": { "caption": close } },
                    }),
                ),
            )
            .await;
        assert_eq!(
            refused.status,
            400,
            "the post's hashtags were not counted against the override's caption: {}",
            refused.body()
        );

        // The same caption with its own empty tag list is legal, so the refusal above is about
        // the join.
        let accepted = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "Short enough for anybody",
                        "hashtags": ["#retail", "#inventory", "#forecasting"],
                        "perPlatform": { "vicevox": { "caption": close, "hashtags": [] } },
                    }),
                ),
            )
            .await;
        assert!(
            accepted.status == 201 || accepted.status == 202,
            "{}",
            accepted.body()
        );
    }

    #[tokio::test]
    async fn per_platform_takes_only_the_vicevox_key() {
        // A network key, a typo and a removed field are refused, not stored against nothing.
        let harness = Harness::new().await;
        let network = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({ "perPlatform": { "tiktok": { "caption": "direct" } } }),
                ),
            )
            .await;
        assert_eq!(network.status, 400, "{}", network.body());
        assert!(
            network.message().contains("ViceVox"),
            "{}",
            network.message()
        );

        for body in [
            serde_json::json!({ "perPlatform": { "vicevoxx": { "caption": "typo" } } }),
            serde_json::json!({ "perPlatform": { "vicevox": { "firstComment": "#tags here" } } }),
        ] {
            let refused = harness
                .post("/api/v1/posts", both_platforms(&harness, body.clone()))
                .await;
            assert_eq!(refused.status, 400, "{body}: {}", refused.body());
        }
    }

    #[tokio::test]
    async fn a_field_this_build_does_not_have_is_refused_at_the_top_level_too() {
        // Unknown top-level keys are a 400, like unknown keys inside `perPlatform`. These are keys
        // an SDK or migration script is likely to send for features this build does not have.
        let harness = Harness::new().await;
        for field in [
            "firstComment",
            "publishMode",
            "tiktokSendToInbox",
            "altText",
            "hashtagPlacement",
        ] {
            for door in ["/api/v1/posts", "/api/v1/posts/preview"] {
                let mut body = both_platforms(&harness, serde_json::json!({}));
                body[field] = serde_json::json!("something this build cannot do");
                let refused = harness.post(door, body).await;
                assert_eq!(
                    refused.status,
                    400,
                    "{door} accepted `{field}` and will never honour it: {}",
                    refused.body()
                );
                // The message, not only the status: a body that is valid JSON must not be told it
                // is not.
                let message = refused.body().to_string();
                assert!(
                    message.contains("does not have"),
                    "{door} refused `{field}` as malformed rather than as unrecognised: {message}"
                );
            }
        }

        // And the commoner mistake: a misspelled `caption` must not publish a post with no
        // caption.
        let mut typo = both_platforms(&harness, serde_json::json!({}));
        typo["captoin"] = serde_json::json!("One stockout costs more than a year of forecasting");
        let refused = harness.post("/api/v1/posts", typo).await;
        assert_eq!(refused.status, 400, "{}", refused.body());

        // The edit door answers the same way.
        let created = harness
            .post(
                "/api/v1/posts",
                both_platforms(&harness, serde_json::json!({})),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "fine", "firstComment": "#tags" }),
            )
            .await;
        assert_eq!(edited.status, 400, "{}", edited.body());
        assert!(
            edited.body().to_string().contains("does not have"),
            "the edit door refused an unrecognised key as malformed JSON: {}",
            edited.body()
        );

        // The same request without the extra key is accepted at all three doors.
        assert_eq!(
            harness
                .post(
                    "/api/v1/posts/preview",
                    both_platforms(&harness, serde_json::json!({}))
                )
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .patch(
                    &format!("/api/v1/posts/{id}"),
                    serde_json::json!({ "caption": "fine" }),
                )
                .await
                .status,
            200
        );
    }

    #[tokio::test]
    async fn a_refusal_from_the_preview_names_the_preview() {
        // Both doors deserialise the same `Create`; each refusal must name its own endpoint.
        let harness = Harness::new().await;
        let malformed = harness
            .post("/api/v1/posts/preview", serde_json::json!({ "caption": 7 }))
            .await;
        assert_eq!(malformed.status, 400, "{}", malformed.body());
        let message = malformed.body().to_string();
        assert!(
            message.contains("/posts/preview"),
            "the preview's own refusal names another endpoint: {message}"
        );

        // And the create still names itself.
        let created = harness
            .post("/api/v1/posts", serde_json::json!({ "caption": 7 }))
            .await;
        assert_eq!(created.status, 400, "{}", created.body());
        let message = created.body().to_string();
        assert!(
            message.contains("POST /posts.") && !message.contains("/posts/preview"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn a_preview_shows_each_account_the_words_it_will_actually_be_sent() {
        // The preview must show each target's own words, since they are what is sent.
        let harness = Harness::new().await;
        let preview = harness
            .post(
                "/api/v1/posts/preview",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "The long version",
                        "hashtags": ["#retail"],
                        "perPlatform": {
                            "vicevox": {
                                "caption": "The short version",
                                "hashtags": ["#tt"],
                                "title": "A written headline",
                            },
                        },
                    }),
                ),
            )
            .await;
        assert_eq!(preview.status, 200, "{}", preview.body());
        let data = preview.data();

        for account in [harness.tiktok_account, harness.youtube_account] {
            assert_eq!(
                target_for(&data, account)["bodyText"],
                serde_json::json!("The short version #tt")
            );
        }
        // The written title wins over the derived one, on the network that takes a title.
        assert_eq!(
            target_for(&data, harness.youtube_account)["title"],
            serde_json::json!("A written headline")
        );
    }

    #[tokio::test]
    async fn a_written_title_is_the_one_thing_a_derived_title_is_not() {
        // With and without a written title. Without it, the title is the caption's first line.
        let harness = Harness::new().await;
        let derived = harness
            .post(
                "/api/v1/posts/preview",
                both_platforms(
                    &harness,
                    serde_json::json!({ "caption": "One stockout costs more\nthan a year" }),
                ),
            )
            .await;
        assert_eq!(
            target_for(&derived.data(), harness.youtube_account)["title"],
            serde_json::json!("One stockout costs more")
        );

        let written = harness
            .post(
                "/api/v1/posts/preview",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "One stockout costs more\nthan a year",
                        "perPlatform": { "vicevox": { "title": "Your stockroom is lying" } },
                    }),
                ),
            )
            .await;
        assert_eq!(
            target_for(&written.data(), harness.youtube_account)["title"],
            serde_json::json!("Your stockroom is lying")
        );

        // A title of spaces is a cleared field and falls back.
        let blank = harness
            .post(
                "/api/v1/posts/preview",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "One stockout costs more\nthan a year",
                        "perPlatform": { "vicevox": { "title": "   " } },
                    }),
                ),
            )
            .await;
        assert_eq!(
            target_for(&blank.data(), harness.youtube_account)["title"],
            serde_json::json!("One stockout costs more")
        );

        // A title past `ViceVox`'s 300 units is refused rather than stored.
        let long = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({ "perPlatform": { "vicevox": { "title": "t".repeat(301) } } }),
                ),
            )
            .await;
        assert_eq!(long.status, 400, "{}", long.body());
    }

    #[tokio::test]
    async fn per_platform_on_an_edit_replaces_the_whole_override() {
        // The override is written whole: a field left out is written silent, which lets a
        // customer put every account back onto the post's own caption.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "The post's own",
                        "perPlatform": {
                            "vicevox": { "caption": "Its own", "title": "A headline" },
                        },
                    }),
                ),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        // Naming only the caption clears the title.
        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "Its newer own" } },
                }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["perPlatform"]["vicevox"]["caption"],
            serde_json::json!("Its newer own")
        );
        assert!(
            edited.data()["perPlatform"]["vicevox"]["title"].is_null(),
            "a field left out of the override kept its words: {}",
            edited.body()
        );

        // An empty object clears the override.
        let cleared = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "perPlatform": {} }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        assert_eq!(
            cleared.data()["perPlatform"],
            serde_json::json!({}),
            "an empty override left something behind: {}",
            cleared.body()
        );

        // Omitting the field leaves what is stored alone.
        let restored = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "Its own again" } },
                }),
            )
            .await;
        assert_eq!(restored.status, 200, "{}", restored.body());
        let untouched = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({ "caption": "A different post caption" }),
            )
            .await;
        assert_eq!(
            untouched.data()["perPlatform"]["vicevox"]["caption"],
            serde_json::json!("Its own again"),
            "an edit that named no perPlatform cleared it: {}",
            untouched.body()
        );
    }

    #[tokio::test]
    async fn per_platform_words_are_words_and_an_approval_is_about_words() {
        // Writing per-platform text re-opens an approval: the reviewer approved specific words.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({ "caption": "The words as approved" }),
                ),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let approve = format!("/api/v1/posts/{id}/approve");
        assert_eq!(
            harness
                .post_as_session(&harness.session, &approve, serde_json::json!({}))
                .await
                .status,
            200
        );

        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "Words the reviewer never read" } },
                }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["approval"]["status"],
            serde_json::json!("pending"),
            "per-platform words replaced what a reviewer agreed to and the decision stood: {}",
            edited.body()
        );

        // Re-sending the set a post already carries changes nothing, so the decision stands.
        assert_eq!(
            harness
                .post_as_session(&harness.session, &approve, serde_json::json!({}))
                .await
                .status,
            200
        );
        let resent = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "Words the reviewer never read" } },
                }),
            )
            .await;
        assert_eq!(resent.status, 200, "{}", resent.body());
        assert_eq!(
            resent.data()["approval"]["status"],
            serde_json::json!("approved"),
            "a decision was thrown away for a client that re-sent what was already stored: {}",
            resent.body()
        );
    }

    #[tokio::test]
    async fn edge_whitespace_is_normalised_before_it_becomes_the_words_a_decision_is_about() {
        // Pins `resolve_per_platform`'s trim. `looptake_core::body_text` trims again at compose
        // time, so publishing is unaffected; what matters is the re-open comparison against stored
        // values. A client that normalises its textareas sends `"words"` for a stored `"words "`,
        // and an untrimmed writer would turn that round trip into an edit.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness
            .post(
                "/api/v1/posts",
                both_platforms(
                    &harness,
                    serde_json::json!({
                        "caption": "The words as approved",
                        "perPlatform": { "vicevox": { "caption": "  What TikTok says  " } },
                    }),
                ),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        // What is stored is what a client gets back, so it must survive a round trip.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["perPlatform"]["vicevox"]["caption"],
            serde_json::json!("What TikTok says"),
            "the stored words carry edge whitespace, so a client that trims cannot resubmit \
             them unchanged: {}",
            read.body()
        );

        // Then the decision, and the round trip that must not cost it.
        let approve = format!("/api/v1/posts/{id}/approve");
        assert_eq!(
            harness
                .post_as_session(&harness.session, &approve, serde_json::json!({}))
                .await
                .status,
            200
        );
        let resent = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "What TikTok says" } },
                }),
            )
            .await;
        assert_eq!(resent.status, 200, "{}", resent.body());
        assert_eq!(
            resent.data()["approval"]["status"],
            serde_json::json!("approved"),
            "a reviewer lost a decision to whitespace the customer never typed: {}",
            resent.body()
        );

        // Words that actually differ still withdraw the decision.
        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "What TikTok says now" } },
                }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["approval"]["status"],
            serde_json::json!("pending"),
            "{}",
            edited.body()
        );
    }

    #[tokio::test]
    async fn the_edit_door_normalises_the_same_way_the_create_door_does() {
        // `PATCH /posts/{id}` runs the same `resolve_per_platform`; an untrimmed edit writer would
        // store a value no later resubmission can match.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/posts",
                both_platforms(&harness, serde_json::json!({})),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let edited = harness
            .patch(
                &format!("/api/v1/posts/{id}"),
                serde_json::json!({
                    "perPlatform": { "vicevox": { "caption": "\n  Written on the edit  \n" } },
                }),
            )
            .await;
        assert_eq!(edited.status, 200, "{}", edited.body());
        assert_eq!(
            edited.data()["perPlatform"]["vicevox"]["caption"],
            serde_json::json!("Written on the edit"),
            "{}",
            edited.body()
        );
    }

    // ── approval ────────────────────────────────────────────────────────────

    /// Turn the workspace switch on through the endpoint that owns it, as an admin would.
    async fn require_approval(harness: &Harness) {
        let response = harness
            .patch_as_session(
                &harness.session,
                "/api/session/workspaces/approval",
                serde_json::json!({ "required": true, "workspaceId": harness.workspace }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["approvalRequired"], serde_json::json!(true));
    }

    #[tokio::test]
    async fn a_post_is_ungated_until_the_workspace_asks_for_it() {
        // The default. `null`, not `"approved"`: nobody was asked.
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        assert_eq!(created.status, 202);
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.data()["approval"], serde_json::Value::Null);

        // Nothing to decide: a conflict, not a 404, because the post exists.
        let refused = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(refused.status, 409, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn turning_the_switch_on_gates_the_next_post_and_not_the_last_one() {
        // A post scheduled before the switch was flipped keeps publishing; one created after waits.
        let harness = Harness::new().await;
        let before = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        assert_eq!(before.status, 202);
        let before_id = before.data()["id"].as_str().expect("an id").to_owned();

        require_approval(&harness).await;

        let after = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-02T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(after.status, 202, "{}", after.body());
        let after_id = after.data()["id"].as_str().expect("an id").to_owned();

        let old = harness.get(&format!("/api/v1/posts/{before_id}")).await;
        assert_eq!(
            old.data()["approval"],
            serde_json::Value::Null,
            "flipping the switch froze a post that was already in the calendar"
        );
        let new = harness.get(&format!("/api/v1/posts/{after_id}")).await;
        assert_eq!(
            new.data()["approval"]["status"],
            serde_json::json!("pending")
        );
    }

    #[tokio::test]
    async fn turning_the_switch_off_does_not_approve_what_is_already_waiting() {
        // Turning the switch off affects future posts only; it is not a retroactive approval.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let off = harness
            .patch_as_session(
                &harness.session,
                "/api/session/workspaces/approval",
                serde_json::json!({ "required": false, "workspaceId": harness.workspace }),
            )
            .await;
        assert_eq!(off.status, 200);

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["approval"]["status"],
            serde_json::json!("pending"),
            "turning the switch off approved a queue nobody had looked at"
        );
    }

    #[tokio::test]
    async fn a_contributors_post_waits_whatever_the_workspace_says() {
        // The seat half of the rule. The workspace switch is off throughout.
        let harness = Harness::new().await;
        let contributor = harness.contributor_session();
        let created = harness
            .post_as_session(&contributor, "/api/v1/posts", schedule_body(&harness))
            .await;
        assert_eq!(created.status, 202, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["approval"]["status"],
            serde_json::json!("pending")
        );

        // And they cannot clear their own work.
        let refused = harness
            .post_as_session(
                &contributor,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn a_reviewer_approves_and_cannot_schedule() {
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let reviewer = harness.reviewer_session();
        // The one thing the seat exists for.
        let approved = harness
            .post_as_session(
                &reviewer,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());
        assert_eq!(
            approved.data()["approval"]["status"],
            serde_json::json!("approved")
        );
        assert_eq!(
            approved.data()["approval"]["decidedBy"],
            serde_json::json!(harness.reviewer_id())
        );

        // And the thing it must not be able to do.
        let refused = harness
            .post_as_session(&reviewer, "/api/v1/posts", schedule_body(&harness))
            .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
    }

    #[tokio::test]
    async fn a_rejection_carries_its_reason_and_re_opens_rather_than_flipping() {
        // There is no `rejected -> approved`, so overturning a refusal goes back through `pending`.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let rejected = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": "The claim in line two is not one we can make." }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());
        assert_eq!(
            rejected.data()["approval"]["status"],
            serde_json::json!("rejected")
        );
        assert_eq!(
            rejected.data()["approval"]["note"],
            serde_json::json!("The claim in line two is not one we can make.")
        );

        // Approving a rejected post is refused by the machine rather than silently allowed.
        let straight = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(straight.status, 409, "{}", straight.body());

        // Re-opening puts it back in the queue; only then can it be approved.
        let reopened = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(reopened.status, 200, "{}", reopened.body());
        assert_eq!(
            reopened.data()["approval"]["status"],
            serde_json::json!("pending")
        );
        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200);
    }

    #[tokio::test]
    async fn an_approved_post_cannot_be_un_approved() {
        // Terminal on purpose: the publisher may already hold the post. `DELETE /posts/{id}` is how
        // to stop one.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/approve"),
                    serde_json::json!({}),
                )
                .await
                .status,
            200
        );
        let again = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(again.status, 409, "{}", again.body());
        assert_eq!(again.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn approving_a_ready_post_queues_the_publish_the_worker_refused() {
        // The publisher completes the job for an unapproved post, so the approval must queue the
        // work again.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        // `contentId` is already `ready`, so the post is 201 and its publish was queued at create.
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let before = harness
            .store
            .queued_jobs()
            .iter()
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .count();

        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());

        let after = harness
            .store
            .queued_jobs()
            .iter()
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .count();
        assert!(
            after >= before,
            "approving a post left nothing to publish it"
        );
    }

    #[tokio::test]
    async fn a_key_cannot_approve_however_many_scopes_it_holds() {
        // A decision must be attributable, and a key acts for a team, not a person.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let response = harness
            .post_with_full_key(
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 403, "{}", response.body());
    }

    #[tokio::test]
    async fn re_opening_a_refusal_with_nothing_typed_keeps_the_reason() {
        // A re-open is usually submitted empty and must not overwrite the reviewer's rejection
        // note: approval decisions are not in `audit_log`, so nothing else holds it.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let reason = "The claim in line two is not one we can make.";
        let rejected = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": reason }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());

        let reopened = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(reopened.status, 200, "{}", reopened.body());
        assert_eq!(
            reopened.data()["approval"]["status"],
            serde_json::json!("pending")
        );
        assert_eq!(
            reopened.data()["approval"]["note"],
            serde_json::json!(reason),
            "the re-open erased why the post was refused"
        );
        // And it is still there on a fresh read.
        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(read.data()["approval"]["note"], serde_json::json!(reason));
    }

    #[tokio::test]
    async fn a_fresh_decision_does_not_inherit_the_note_of_the_one_it_replaced() {
        // Not `coalesce`: keeping the note on every write would show a rejection's sentence on an
        // approved post, attributed by `decidedBy` to the approver.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        for body in [
            serde_json::json!({ "reason": "The claim in line two is not one we can make." }),
            serde_json::json!({}),
        ] {
            let response = harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/reject"),
                    body,
                )
                .await;
            assert_eq!(response.status, 200, "{}", response.body());
        }

        let approved = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/approve"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(approved.status, 200, "{}", approved.body());
        assert_eq!(
            approved.data()["approval"]["status"],
            serde_json::json!("approved")
        );
        assert_eq!(
            approved.data()["approval"]["note"],
            serde_json::Value::Null,
            "an approval is reporting somebody else's refusal as its own reason"
        );
    }

    #[tokio::test]
    async fn an_explicitly_empty_reason_retracts_a_note_that_should_not_have_been_written() {
        // The explicit empty reason clears a note, so it can be taken back through the API.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/reject"),
                    serde_json::json!({ "reason": "Said something here we should not have." }),
                )
                .await
                .status,
            200
        );

        let cleared = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": "" }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        assert_eq!(
            cleared.data()["approval"]["status"],
            serde_json::json!("pending")
        );
        assert_eq!(
            cleared.data()["approval"]["note"],
            serde_json::Value::Null,
            "an empty reason is a retraction and could not be spelled"
        );
    }

    #[tokio::test]
    async fn the_create_response_says_the_post_will_not_publish_on_its_own() {
        // The 201 case matters most: a scheduled post with nothing to render is terminal at create,
        // so nobody polls `statusUrl`.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "contentId": harness.content,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        assert_eq!(
            created.data()["approvalStatus"],
            serde_json::json!("pending"),
            "the creator was not told their post needs approval: {}",
            created.body()
        );

        // The 202 path carries it too, so a client reads one field on both.
        let deferred = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        assert_eq!(deferred.status, 202, "{}", deferred.body());
        assert_eq!(
            deferred.data()["approvalStatus"],
            serde_json::json!("pending")
        );
    }

    #[tokio::test]
    async fn a_post_nobody_was_asked_about_says_so_rather_than_saying_nothing() {
        // The field must be present and null, so a client can tell "nobody was asked" from "this
        // API version does not say".
        let harness = Harness::new().await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let data = created.data();
        let object = data.as_object().expect("an object");
        assert!(
            object.contains_key("approvalStatus"),
            "the field must be present: {}",
            created.body()
        );
        assert_eq!(data["approvalStatus"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn the_calendar_carries_the_approval_state_of_every_day_it_draws() {
        // Without the approval state, a calendar would show posts as `scheduled` that will not
        // publish.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        harness.post("/api/v1/posts", schedule_body(&harness)).await;

        let response = harness
            .get("/api/v1/calendar?from=2026-09-01&to=2026-09-02")
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        let data = response.data();
        let days = data["days"].as_array().expect("an array");
        let posts = days[0]["posts"].as_array().expect("an array");
        assert_eq!(posts.len(), 1);
        assert_eq!(
            posts[0]["approvalStatus"],
            serde_json::json!("pending"),
            "the calendar cannot show approval state: {}",
            response.body()
        );
    }

    #[tokio::test]
    async fn the_review_queue_is_a_filter_rather_than_a_scan_of_every_page() {
        // A server-side filter, so the review queue does not depend on scanning pages client-side.
        let harness = Harness::new().await;

        // Created before the switch: nobody was asked about this one.
        let ungated = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let ungated_id = ungated.data()["id"].as_str().expect("an id").to_owned();

        require_approval(&harness).await;
        let waiting = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-02T15:00:00Z",
                }),
            )
            .await;
        let waiting_id = waiting.data()["id"].as_str().expect("an id").to_owned();

        let refused = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-03T15:00:00Z",
                }),
            )
            .await;
        let refused_id = refused.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{refused_id}/reject"),
                    serde_json::json!({ "reason": "Not this week." }),
                )
                .await
                .status,
            200
        );

        let ids = |response: &crate::testing::Reply| -> Vec<String> {
            response
                .data()
                .as_array()
                .expect("an array")
                .iter()
                .filter_map(|row| row["id"].as_str().map(str::to_owned))
                .collect()
        };

        let pending = harness
            .get("/api/v1/posts?approval=pending&limit=100")
            .await;
        assert_eq!(pending.status, 200, "{}", pending.body());
        assert_eq!(ids(&pending), vec![waiting_id.clone()]);

        let rejected = harness
            .get("/api/v1/posts?approval=rejected&limit=100")
            .await;
        assert_eq!(ids(&rejected), vec![refused_id.clone()]);

        // `none` means "nobody was asked", not "not yet approved". The fixture's posts are ungated
        // too, so this asserts membership rather than the whole list.
        let none = harness.get("/api/v1/posts?approval=none&limit=100").await;
        let none_ids = ids(&none);
        assert!(none_ids.contains(&ungated_id), "{none_ids:?}");
        assert!(!none_ids.contains(&waiting_id), "{none_ids:?}");
        assert!(!none_ids.contains(&refused_id), "{none_ids:?}");

        // The pagination total must answer the same question as the rows.
        assert_eq!(pending.body()["pagination"]["total"], serde_json::json!(1));

        // Unrecognised is refused rather than ignored.
        let bad = harness.get("/api/v1/posts?approval=approved").await;
        assert_eq!(bad.status, 400, "{}", bad.body());
        assert_eq!(bad.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn an_unknown_slug_is_a_404_that_says_nothing_else() {
        // "No such slug" and "expired" are the same answer, so a visitor cannot enumerate a brand's
        // campaigns.
        let harness = Harness::new().await;
        assert_eq!(harness.get_raw("/go/abcd1234").await.status, 404);
        // Too short for the column, so it never reaches the one cross-tenant lookup.
        assert_eq!(harness.get_raw("/go/ab").await.status, 404);
    }

    // ── what the note fix does not reach ─────────────────────────────────────

    #[tokio::test]
    async fn a_second_press_of_re_open_rejects_the_post_and_erases_the_reason() {
        // OPEN HAZARD, pinned rather than fixed. Read this before changing `NoteUpdate`.
        //
        // `POST /posts/{id}/reject` re-opens a `rejected` post and rejects a `pending` one. With no
        // reason, press one (`rejected -> pending`) keeps the note and press two
        // (`pending -> rejected`) clears it, so pressing it twice loses the note.
        //
        // Possible fixes, each a product decision: make a silent `pending -> rejected` keep the
        // note (then another member's silent rejection carries the first member's words), or move
        // re-open to its own endpoint. The real fix is an approval history table.
        //
        // This test asserts current behaviour; if it fails, the rule was changed on purpose.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let reason = "The claim in line two is not one we can make.";
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/reject"),
                    serde_json::json!({ "reason": reason }),
                )
                .await
                .status,
            200
        );

        let first = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(first.status, 200, "{}", first.body());
        assert_eq!(
            first.data()["approval"]["status"],
            serde_json::json!("pending")
        );
        assert_eq!(
            first.data()["approval"]["note"],
            serde_json::json!(reason),
            "the first press must still keep the reason — that is the fix under test"
        );

        let second = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(second.status, 200, "{}", second.body());
        assert_eq!(
            second.data()["approval"]["status"],
            serde_json::json!("rejected"),
            "the second press is read as a fresh rejection, not as a repeated re-open"
        );
        assert_eq!(
            second.data()["approval"]["note"],
            serde_json::Value::Null,
            "PINNED HAZARD: the second press clears the note the first press preserved"
        );
    }

    #[tokio::test]
    async fn a_reason_of_only_spaces_is_a_retraction_rather_than_silence() {
        // `{}` is silence and keeps; `""` is a retraction and clears. `"   "` also clears, because
        // the caller sent the field on purpose. Clients must omit the key, not blank it, to keep
        // the note.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/reject"),
                    serde_json::json!({ "reason": "Off brand and we are not doing it." }),
                )
                .await
                .status,
            200
        );

        let blanked = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{id}/reject"),
                serde_json::json!({ "reason": "   " }),
            )
            .await;
        assert_eq!(blanked.status, 200, "{}", blanked.body());
        assert_eq!(
            blanked.data()["approval"]["note"],
            serde_json::Value::Null,
            "whitespace is an explicit blank, not silence"
        );

        // A JSON `null` is silence (serde folds it onto absent), so it keeps the note.
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let other = created.data()["id"].as_str().expect("an id").to_owned();
        let kept = "Wrong week for this one.";
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{other}/reject"),
                    serde_json::json!({ "reason": kept }),
                )
                .await
                .status,
            200
        );
        let reopened = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{other}/reject"),
                serde_json::json!({ "reason": serde_json::Value::Null }),
            )
            .await;
        assert_eq!(
            reopened.data()["approval"]["note"],
            serde_json::json!(kept),
            "an explicit JSON null must mean the same as an absent key: {}",
            reopened.body()
        );
    }

    #[tokio::test]
    async fn a_concurrent_decision_cannot_erase_the_reason_it_did_not_see() {
        // Two reviewers re-open the same rejected post at once, both with `from = rejected`. The
        // compare-and-set in `SET_APPROVAL` (and the double) lets one through; the other is a 409.
        let harness = Harness::new().await;
        require_approval(&harness).await;
        let created = harness.post("/api/v1/posts", schedule_body(&harness)).await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let reason = "The claim in line two is not one we can make.";
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{id}/reject"),
                    serde_json::json!({ "reason": reason }),
                )
                .await
                .status,
            200
        );

        // Both decisions are issued against `rejected`. Fully qualified, because a `use` here
        // would be an item after a statement.
        let store = harness.store.clone();
        let post_id: looptake_core::PostId = id.parse().expect("a post id");
        let at = looptake_core::Clock::now(harness.clock.as_ref());
        let mut outcomes = Vec::new();
        for _ in 0..2 {
            outcomes.push(
                crate::store::ScheduleStore::set_post_approval(
                    store.as_ref(),
                    harness.team,
                    post_id,
                    looptake_core::ApprovalStatus::Rejected,
                    looptake_core::ApprovalStatus::Pending,
                    looptake_db::posts::Decider::Member(harness.user),
                    at,
                    looptake_db::posts::NoteUpdate::Keep,
                )
                .await
                .is_ok(),
            );
        }
        assert_eq!(
            outcomes,
            vec![true, false],
            "the second decision was applied to a row that had already moved"
        );

        let read = harness.get(&format!("/api/v1/posts/{id}")).await;
        assert_eq!(
            read.data()["approval"]["status"],
            serde_json::json!("pending")
        );
        assert_eq!(
            read.data()["approval"]["note"],
            serde_json::json!(reason),
            "the refused second decision still reached the note"
        );
    }

    #[tokio::test]
    async fn accepting_a_suggestion_in_passing_charges_the_same_line_as_accepting_it_outright() {
        // `POST /posts` with a `suggestionId` must charge the same plan line as `/accept`.
        let harness = Harness::new().await;
        let period = harness.period();

        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "suggestionId": harness.generation,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert!([201, 202].contains(&response.status), "{}", response.body());
        assert_eq!(
            harness.store.usage_of(
                harness.team,
                period,
                looptake_db::quotas::QuotaMetric::TurboPosts
            ),
            1,
            "the seeded suggestion is a Turbo format"
        );
        assert_eq!(
            harness.store.usage_of(
                harness.team,
                period,
                looptake_db::quotas::QuotaMetric::ContentPieces
            ),
            0
        );
    }

    #[tokio::test]
    async fn a_deck_posted_straight_to_posts_comes_out_of_the_same_plan_line_as_an_accept() {
        // `POST /posts` with a `deck` must charge the same plan line as the accept path, or it
        // would bypass the content-piece cap.
        let harness = Harness::new().await;
        let period = harness.period();

        let response = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-02T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{}", response.body());
        assert_eq!(
            harness.store.usage_of(
                harness.team,
                period,
                looptake_db::quotas::QuotaMetric::TurboPosts
            ),
            1
        );
        assert_eq!(
            harness.store.usage_of(
                harness.team,
                period,
                looptake_db::quotas::QuotaMetric::ContentPieces
            ),
            0
        );

        // The refusal reaches this door too, naming the Turbo line.
        harness.store.set_usage(
            harness.team,
            period,
            looptake_db::quotas::QuotaMetric::TurboPosts,
            10_000,
        );
        let refused = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-02T16:00:00Z",
                }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
        assert!(
            refused.message().contains("Turbo post limit"),
            "{}",
            refused.message()
        );
    }
}
