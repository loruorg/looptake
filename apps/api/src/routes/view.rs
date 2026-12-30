//! Rows as the API publishes them.
//!
//! One function per shape, matching the example response `api-spec.ts` carries for that endpoint
//! field for field. In one module because several shapes appear on more than one endpoint. List and
//! detail shapes of the same row are separate functions, not one with a flag, because the
//! difference is published.

use serde_json::{Value, json};

/// `GET /workspaces` — one entry per brand, archived ones included.
///
/// `archivedAt` is `null` on every workspace that still accepts work, and an instant on the ones
/// that do not. On the list shape too, so a switcher or restore screen can tell archived rows
/// apart.
#[must_use]
pub fn workspace(
    row: &looptake_db::workspaces::Workspace,
    brand_refreshed_at: Option<&str>,
) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "websiteUrl": row.website_url,
        "logoUrl": row.logo_url,
        "isDefault": row.is_default,
        "archivedAt": row.archived_at.map(stamp),
        "approvalRequired": row.approval_required,
        "brandRefreshedAt": brand_refreshed_at,
        "createdAt": stamp(row.created_at),
    })
}

/// `GET /workspaces/{id}` — the workspace and the brand context every generation is written from.
///
/// Carries `archivedAt` too: a key pinned to an archived workspace still reads 200 here, and the
/// caller must be able to see the archive.
#[must_use]
pub fn workspace_detail(
    row: &looptake_db::workspaces::Workspace,
    brand: Option<&looptake_db::brand::StoredBrandContext>,
) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "websiteUrl": row.website_url,
        "isDefault": row.is_default,
        "archivedAt": row.archived_at.map(stamp),
        "brandContext": brand.map(brand_context),
    })
}

/// `POST /workspaces/{id}/archive`, `…/restore` and `…/default` — the row and what changed with it.
///
/// One shape for the three lifecycle calls. The two counts are what archiving stopped (see
/// [`crate::store::WithheldWork`]); both are zero on calls that stop nothing.
#[must_use]
pub fn workspace_lifecycle(
    row: &looptake_db::workspaces::Workspace,
    withheld: crate::store::WithheldWork,
) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "isDefault": row.is_default,
        "archivedAt": row.archived_at.map(stamp),
        "withheldPosts": withheld.scheduled_posts,
        "withheldAutomations": withheld.launched_automations,
    })
}

/// The brand context, with the source URL each claim was read from.
#[must_use]
pub fn brand_context(stored: &looptake_db::brand::StoredBrandContext) -> Value {
    let context = &stored.context;
    json!({
        "identity": context.identity,
        "audience": context.audience,
        "tone": context.tone,
        "valueProps": context.value_props,
        "contentAngles": context
            .content_angles
            .iter()
            .map(|angle| angle.title.clone())
            .collect::<Vec<_>>(),
        "keywords": context.keywords,
        "competitors": context.competitors,
        // An array, in the order the renderer reads them: ground, ink, signal.
        "palette": [
            context.palette.bg.clone(),
            context.palette.fg.clone(),
            context.palette.accent.clone(),
        ],
        "logoUrl": context.logo_url,
        "sourceUrl": context.source_url,
        "refreshedAt": stamp(context.refreshed_at),
    })
}

/// `GET /accounts` — a connected `ViceVox` account, its network and whether it can publish.
#[must_use]
pub fn account(row: &looptake_db::accounts::SocialAccount) -> Value {
    json!({
        "id": row.id,
        "platform": looptake_core::Platform::ViceVox.as_str(),
        "handle": row.handle,
        "vicevoxPlatform": row.vicevox_platform,
        "displayName": row.display_name,
        "avatarUrl": row.avatar_url,
        "ownerType": row.owner_type.as_str(),
        "influencerId": row.influencer_id,
        "status": row.status.as_str(),
        // Why Looptake stopped publishing to it, such as `ViceVox` refusing the key. Cleared on
        // connect.
        "lastError": row.last_error,
    })
}

/// `POST /generations` — the batch the model just wrote.
#[must_use]
pub fn generation_created(row: &looptake_db::generations::Generation) -> Value {
    json!({
        "id": row.id,
        "workspaceId": row.workspace_id,
        "format": row.format.as_str(),
        "caption": row.caption,
        "postCaption": row.post_caption,
        "hashtags": row.hashtags,
        "why": row.why,
        "angle": row.angle,
        "score": row.score,
        "status": row.status.as_str(),
        "review": row.review,
        "createdAt": stamp(row.created_at),
    })
}

/// The brand-safety verdict alone, for the shapes that carry no findings.
///
/// A list row shows whether a suggestion can be accepted; the findings are on the detail shape, so
/// a review-queue page stays small.
fn verdict(row: &looptake_db::generations::Generation) -> Value {
    row.review
        .as_ref()
        .map_or(Value::Null, |review| Value::from(review.verdict().as_str()))
}

/// `GET /generations` — the list shape, which omits the deck and the rationale.
#[must_use]
pub fn generation_row(row: &looptake_db::generations::Generation) -> Value {
    json!({
        "id": row.id,
        "format": row.format.as_str(),
        "caption": row.caption,
        "hashtags": row.hashtags,
        "score": row.score,
        "status": row.status.as_str(),
        "reviewVerdict": verdict(row),
        "automationId": row.automation_id,
        "createdAt": stamp(row.created_at),
    })
}

/// `GET /generations/{id}` — everything, including the deck.
#[must_use]
pub fn generation_detail(row: &looptake_db::generations::Generation) -> Value {
    json!({
        "id": row.id,
        "workspaceId": row.workspace_id,
        "format": row.format.as_str(),
        "caption": row.caption,
        "postCaption": row.post_caption,
        "hashtags": row.hashtags,
        "why": row.why,
        "angle": row.angle,
        "score": row.score,
        "status": row.status.as_str(),
        "remixSource": row.remix_source_id,
        "influencerId": row.influencer_id,
        "automationId": row.automation_id,
        "deck": row.deck,
        // The whole review, findings included. Only this shape carries them, so the review screen
        // can show why a suggestion was withheld.
        "review": row.review,
        "createdAt": stamp(row.created_at),
    })
}

/// `POST /generations/{id}/variants` — one arm of an A/B test.
#[must_use]
pub fn variant(row: &looptake_db::generations::Generation) -> Value {
    json!({
        "id": row.id,
        "remixSource": row.remix_source_id,
        "caption": row.caption,
        "score": row.score,
        "status": row.status.as_str(),
        "reviewVerdict": verdict(row),
    })
}

/// `GET /posts` — the list shape, with one target row per account.
///
/// `accounts` holds the targets' accounts, for their networks.
#[must_use]
pub fn post_row(
    row: &looptake_db::posts::Post,
    targets: &[looptake_db::posts::PostTarget],
    accounts: &[looptake_db::accounts::SocialAccount],
    thumbnail: Option<&str>,
) -> Value {
    json!({
        "id": row.id,
        "contentId": row.content_id,
        "caption": row.caption,
        "thumbnailUrl": thumbnail,
        "status": row.status.as_str(),
        "renderStatus": row.render_status.as_str(),
        "schedule": row.schedule_kind.as_str(),
        "scheduledTime": row.scheduled_time.map(stamp),
        "timezone": row.timezone,
        "ownerType": row.owner_type.as_str(),
        // On the listing too, so `GET /posts?influencerId=` can list the posts under a withdrawn
        // likeness without a request per row (see `looptake_core::consent`). `null` beside
        // `"ownerType": "influencer"` is real: the persona was deleted (`on delete set null`). Read
        // the pair.
        "influencerId": row.influencer_id,
        "automationId": row.automation_id,
        // The verdict alone on a listing, the whole record on the detail. `null` means no approval
        // was demanded; it is not a refusal.
        "approvalStatus": row.approval_status.map(looptake_core::ApprovalStatus::as_str),
        "targets": targets
            .iter()
            .map(|target| target_summary(
                target,
                account_of(accounts, target.account_id).map(|account| account.vicevox_platform.as_str()),
            ))
            .collect::<Vec<_>>(),
    })
}

/// One row on an external reviewer's page.
///
/// The narrowest projection here, checked on two axes. Breadth: only what a stakeholder with no
/// account needs to decide (caption, schedule, render status, decision); no handles, analytics,
/// links, automation id or team. Provenance: `approval_note` can hold a member's internal note, so
/// it is shown only when this link's reviewer wrote it (no `approval_decided_by` and still on this
/// batch). The check errs shut.
#[must_use]
pub fn review_item(row: &looptake_db::posts::Post, batch: uuid::Uuid) -> Value {
    let reviewers_own_words =
        row.approval_decided_by.is_none() && row.approval_batch_id == Some(batch);
    json!({
        "id": row.id,
        "caption": row.caption,
        "hashtags": row.hashtags,
        "scheduledTime": row.scheduled_time.map(stamp),
        "timezone": row.timezone,
        "renderStatus": row.render_status.as_str(),
        "approvalStatus": row.approval_status.map(looptake_core::ApprovalStatus::as_str),
        "decidedAt": row.approval_decided_at.map(stamp),
        "note": reviewers_own_words.then(|| row.approval_note.clone()).flatten(),
    })
}

/// The approval record, on `GET /posts/{id}` and as the body of a decision.
///
/// Nested, so `approval: null` says "nobody was asked" in one place.
#[must_use]
pub fn approval(row: &looptake_db::posts::Post) -> Value {
    json!({
        "id": row.id,
        "status": row.status.as_str(),
        "approval": approval_block(row),
    })
}

/// The approval half of a post, or `null` when none was demanded.
#[must_use]
pub fn approval_block(row: &looptake_db::posts::Post) -> Value {
    match row.approval_status {
        None => Value::Null,
        Some(status) => json!({
            "status": status.as_str(),
            "decidedAt": row.approval_decided_at.map(stamp),
            // The user id when a member decided, absent when an external reviewer did; then `note`
            // carries the link's label.
            "decidedBy": row.approval_decided_by,
            "note": row.approval_note,
            "reviewLinkId": row.approval_batch_id,
        }),
    }
}

/// The account a target publishes to, out of the accounts read for a set of targets.
#[must_use]
pub fn account_of(
    accounts: &[looptake_db::accounts::SocialAccount],
    id: looptake_core::AccountId,
) -> Option<&looptake_db::accounts::SocialAccount> {
    accounts.iter().find(|account| account.id == id)
}

/// The compact target shape, on a listing, a create and the calendar, with its account's
/// network.
#[must_use]
pub fn target_summary(row: &looptake_db::posts::PostTarget, network: Option<&str>) -> Value {
    json!({
        "accountId": row.account_id,
        "platform": looptake_core::Platform::ViceVox.as_str(),
        "vicevoxPlatform": network,
        "status": row.status.as_str(),
    })
}

/// One target of `POST /posts/preview`: what `ViceVox` will receive for this account.
///
/// A field `ViceVox` does not send to the account's network is `null`, and a declaration it does
/// not send is left out; `looptake_providers::social::vicevox::sends` decides both, as it does for
/// the post. `refusal` is `validate_composed`, the publisher's own pre-flight minus the file check.
#[must_use]
pub fn publish_preview(
    target: &looptake_db::posts::NewPostTarget,
    request: &looptake_providers::PublishRequest,
) -> Value {
    use looptake_core::Declarations as D;
    use looptake_providers::social::vicevox::{Field, sends};

    let network = request.network.as_str();
    let sent = |field| sends(network, field);
    let declarations = request.declarations;
    let stated = [
        (
            Field::MadeForKids,
            D::MADE_FOR_KIDS,
            declarations.made_for_kids,
        ),
        (
            Field::PaidPartnership,
            D::BRANDED_CONTENT,
            declarations.branded_content,
        ),
        (
            Field::OwnBrand,
            D::BRAND_ORGANIC,
            declarations.brand_organic,
        ),
        (
            Field::AiGenerated,
            D::AI_GENERATED,
            declarations.ai_generated,
        ),
        (
            Field::SyntheticMedia,
            D::CONTAINS_SYNTHETIC_MEDIA,
            declarations.contains_synthetic_media,
        ),
    ];
    json!({
        "accountId": target.account_id,
        "platform": looptake_core::Platform::ViceVox.as_str(),
        "vicevoxPlatform": network,
        "bodyText": request.body_text(),
        "title": request.title.as_ref().filter(|_| sent(Field::Title)),
        "privacy": request.privacy.as_str(),
        "destination": request.destination,
        "interaction": sent(Field::Interaction).then(|| json!({
            "disableComment": request.interaction.disable_comment,
            "disableDuet": request.interaction.disable_duet,
            "disableStitch": request.interaction.disable_stitch,
        })),
        // Each declaration the network takes, with the value the caller stated, or `null` for
        // "you said nothing", which is sent as nothing rather than as `false`.
        "declarations": stated
            .iter()
            .filter(|(field, _, _)| sent(*field))
            .map(|(_, path, value)| json!({ "field": path, "stated": value }))
            .collect::<Vec<_>>(),
        // The frame given as the cover, in milliseconds: the poster of a video Looptake made.
        // `null` for an upload.
        "coverMs": request.cover_timestamp_ms.filter(|_| sent(Field::Cover)),
        "refusal": request
            .validate_composed()
            .err()
            .map(|error| json!({ "message": error.to_string() })),
    })
}

/// `GET /posts/{id}` — per-account results and the analytics that came back.
///
/// `accounts` holds the targets' accounts, for their networks and handles.
#[must_use]
pub fn post_detail(
    row: &looptake_db::posts::PostWithTargets,
    accounts: &[looptake_db::accounts::SocialAccount],
) -> Value {
    json!({
        "id": row.post.id,
        "contentId": row.post.content_id,
        "status": row.post.status.as_str(),
        "renderStatus": row.post.render_status.as_str(),
        "caption": row.post.caption,
        "hashtags": row.post.hashtags,
        "schedule": row.post.schedule_kind.as_str(),
        "scheduledTime": row.post.scheduled_time.map(stamp),
        "timezone": row.post.timezone,
        "ownerType": row.post.owner_type.as_str(),
        "influencerId": row.post.influencer_id,
        "automationId": row.post.automation_id,
        "publishedAt": row.post.published_at.map(stamp),
        // On the detail only. `null` inside it is serialised, so "I said no" and "nobody said
        // anything" stay distinct.
        "declarations": row.post.declarations,
        // The `vicevox` words; empty when none were written. Same shape as the `perPlatform`
        // request field.
        "perPlatform": per_platform(&row.targets),
        "approval": approval_block(&row.post),
        "targets": row
            .targets
            .iter()
            .map(|target| target_detail(target, account_of(accounts, target.account_id)))
            .collect::<Vec<_>>(),
    })
}

/// The `perPlatform` words of a post, in the shape a request writes them: `{"vicevox": {...}}`,
/// or `{}` when none were written.
///
/// `PATCH /posts/{id}` writes one override to every target, so the first target's is the post's.
/// The shape is what `POST /posts` and `PATCH /posts/{id}` take, so it round-trips.
#[must_use]
pub fn per_platform(targets: &[looptake_db::posts::PostTarget]) -> Value {
    let mut written = serde_json::Map::new();
    if let Some(target) = targets
        .iter()
        .find(|target| !target.copy.inherits_everything())
    {
        written.insert(
            looptake_core::Platform::ViceVox.as_str().to_owned(),
            serde_json::to_value(&target.copy).unwrap_or(Value::Null),
        );
    }
    Value::Object(written)
}

/// One target with its account's network and handle, its own status, platform id, URL, error
/// and analytics snapshot.
#[must_use]
pub fn target_detail(
    row: &looptake_db::posts::PostTarget,
    account: Option<&looptake_db::accounts::SocialAccount>,
) -> Value {
    json!({
        "accountId": row.account_id,
        "platform": looptake_core::Platform::ViceVox.as_str(),
        "vicevoxPlatform": account.map(|account| &account.vicevox_platform),
        "accountHandle": account.map(|account| &account.handle),
        "status": row.status.as_str(),
        "platformPostId": row.platform_post_id,
        "postUrl": row.post_url,
        "error": row.last_error,
        // Absent rather than zeroed until a snapshot exists: zero views and "not measured yet"
        // are different readings, and a dashboard cannot tell them apart from a number alone.
        "analytics": row.analytics_fetched_at.map(|fetched| json!({
            "views": row.views,
            "likes": row.likes,
            "comments": row.comments,
            "shares": row.shares,
            "saves": row.saves,
            "fetchedAt": stamp(fetched),
        })),
    })
}

/// `GET /automations` — the list shape.
#[must_use]
pub fn automation_row(row: &looptake_db::automations::Automation, post_count: i64) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "status": row.status.as_str(),
        "cadence": row.cadence,
        "postCount": post_count,
        "createdAt": stamp(row.created_at),
    })
}

/// `GET /automations/{id}` — settings, targets and the counts the list shape leaves out.
#[must_use]
pub fn automation_detail(
    row: &looptake_db::automations::Automation,
    posts: &[looptake_db::posts::Post],
) -> Value {
    let count = |wanted: looptake_core::PostStatus| {
        posts.iter().filter(|post| post.status == wanted).count()
    };
    json!({
        "id": row.id,
        "name": row.name,
        "status": row.status.as_str(),
        "cadence": row.cadence,
        "selectedAccounts": row.selected_accounts,
        "settings": row.settings,
        "ownerType": row.owner_type.as_str(),
        "influencerId": row.influencer_id,
        "tiktokOptions": row.tiktok_options,
        // The editor needs them: `PATCH /automations/{id}` replaces the declarations object whole,
        // and an editor that never saw `null` could re-send `madeForKids: false` in the customer's
        // name.
        "declarations": row.declarations,
        // Non-null exactly while the run is held (enforced by a check constraint), so a screen can
        // say how long it has been held.
        "pausedAt": row.paused_at.map(stamp),
        "counts": {
            "generated": posts.len(),
            "scheduled": count(looptake_core::PostStatus::Scheduled),
            "posted": count(looptake_core::PostStatus::Posted),
            "failed": count(looptake_core::PostStatus::Failed),
        },
    })
}

/// `GET /automations/{id}/posts` — the review queue while the run is in `review`.
#[must_use]
pub fn automation_post(
    row: &looptake_db::posts::Post,
    format: Option<looptake_core::Format>,
) -> Value {
    json!({
        "id": row.id,
        "status": row.status.as_str(),
        "format": format.map(looptake_core::Format::as_str),
        "scheduledTime": row.scheduled_time.map(stamp),
        "caption": row.caption,
        // The automation's review queue is where slots are triaged, so it carries the badge too.
        "approvalStatus": row.approval_status.map(looptake_core::ApprovalStatus::as_str),
    })
}

/// `GET /influencers` and `GET /influencers/{id}`.
#[must_use]
pub fn influencer(row: &looptake_db::influencers::Influencer) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "imageUrl": row.image_url,
        "description": row.description,
        "niche": row.niche,
        "gender": row.gender,
        "age": row.age,
        "ethnicity": row.ethnicity,
        "tags": row.tags,
        "voiceId": row.voice_id,
        "status": row.status.as_str(),
        // Both the state and what it permits. `null` means unrecorded (created before consent was
        // recorded), and unrecorded still renders; only a recorded withdrawal or refusal stops it.
        "consentStatus": row.consent_status.map(looptake_core::ConsentStatus::as_str),
        "consentPermitsRender": looptake_core::consent::permits_new_render(row.consent_status),
        "previewVideoUrl": row.preview_video_url,
        "error": row.last_error,
        "createdAt": stamp(row.created_at),
    })
}

/// One recorded consent decision, as `GET /influencers/{id}` and
/// `POST /influencers/{id}/consent` return it.
///
/// The artefact is published as a key, a size and a digest, never as a URL: it is a signed release
/// naming a private individual with no public addressability. The digest proves the stored document
/// is the one lodged.
#[must_use]
pub fn consent_record(row: &looptake_db::influencers::consent::ConsentRecord) -> Value {
    json!({
        "id": row.id,
        "action": row.action.as_str(),
        "subject": row.subject_kind.as_str(),
        "subjectName": row.subject_name,
        "statement": row.statement,
        "artefact": row.artefact_key.as_ref().map(|key| json!({
            "key": key,
            "kind": row.artefact_kind.map(looptake_core::ArtefactKind::as_str),
            "bytes": row.artefact_bytes,
            "sha256": row.artefact_sha256,
        })),
        "attestedBy": {
            "type": row.actor_type.as_str(),
            "id": row.actor_id,
            // The label captured at the time, so it can name an account that no longer exists.
            "label": row.actor_label,
        },
        "recordedAt": stamp(row.created_at),
    })
}

/// One row of the audit log, for `GET /api/session/audit`.
///
/// `ipAddress` and `userAgent` are published, which is why the audit reads are on the first-party
/// surface and not in `/api/v1`. The actor is nested because `system` has no id and no label.
#[must_use]
pub fn audit_entry(row: &looptake_db::audit::AuditEntry) -> Value {
    json!({
        "id": row.id,
        "action": row.action,
        "workspaceId": row.workspace_id,
        "actor": {
            "type": row.actor_type.as_str(),
            "id": row.actor_id,
            // Copied in at the time, so it still answers after the user row is renamed or deleted.
            "label": row.actor_label,
        },
        "target": row.target_type.as_ref().map(|kind| json!({
            "type": kind,
            "id": row.target_id,
        })),
        "metadata": row.metadata,
        "ipAddress": row.ip_address,
        "userAgent": row.user_agent,
        "recordedAt": stamp(row.created_at),
    })
}

/// `GET /influencers/{id}/videos` and `GET /videos/{id}`.
#[must_use]
pub fn video(row: &looptake_db::influencers::InfluencerVideo, with_script: bool) -> Value {
    let mut value = json!({
        "id": row.id,
        "influencerId": row.influencer_id,
        "status": row.status.as_str(),
        "language": row.language,
        "durationS": row.duration_s,
        "mode": row.mode,
        "videoUrl": row.video_url,
        "thumbnailUrl": row.thumbnail_url,
        "createdAt": stamp(row.created_at),
    });
    if with_script && let Some(object) = value.as_object_mut() {
        object.insert("script".to_owned(), json!(row.script));
    }
    value
}

/// One attribution link, with the short URL a caption carries.
///
/// The short URL is `public_url` + slug, built by the caller rather than stored, so a domain move
/// does not rewrite a table.
#[must_use]
pub fn attribution_link(
    row: &looptake_db::posts::links::AttributionLink,
    short_url: &str,
) -> Value {
    json!({
        "id": row.id,
        "slug": row.slug,
        "url": short_url,
        "targetUrl": row.target_url,
        "utmSource": row.utm_source,
        "utmMedium": row.utm_medium,
        "utmCampaign": row.utm_campaign,
        "clicks": row.clicks,
        "lastClickAt": row.last_click_at.map(stamp),
        "createdAt": stamp(row.created_at),
    })
}

/// `GET /assets` and `POST /assets`.
#[must_use]
pub fn asset(row: &looptake_db::assets::Asset) -> Value {
    json!({
        "id": row.id,
        "kind": row.kind.as_str(),
        "source": row.source.as_str(),
        "category": row.category,
        "name": row.name,
        "url": row.url,
        "bytes": row.bytes,
        "width": row.width,
        "height": row.height,
        "durationMs": row.duration_ms,
        "liked": row.liked,
        "turboEnabled": row.turbo_enabled,
        "labItemId": row.lab_item_id,
        "createdAt": stamp(row.created_at),
    })
}

/// `GET /content/{id}` — the endpoint every studio job is polled on.
#[must_use]
pub fn content(row: &looptake_db::content::Content) -> Value {
    json!({
        "id": row.id,
        "generationId": row.generation_id,
        "format": row.format.as_str(),
        "renderStatus": row.render_status.as_str(),
        "media": row.media.iter().map(|item| json!({
            "kind": item.kind,
            "url": item.url,
            "width": item.width,
            "height": item.height,
            "durationMs": item.duration_ms,
        })).collect::<Vec<_>>(),
        "error": row.last_error,
    })
}

/// Credits or a provider cost, as the mode shows usage: credits in the cloud, USD with billing
/// off.
#[must_use]
pub fn usage_amount(allowance: &looptake_core::Allowance, micros: i64) -> Value {
    match allowance.budget() {
        Some(_) => json!({ "credits": looptake_core::credits_for(micros) }),
        None => json!({ "costUsd": looptake_core::usd_of(micros) }),
    }
}

/// One row of the usage ledger.
#[must_use]
pub fn usage_entry(
    allowance: &looptake_core::Allowance,
    row: &looptake_db::usage::UsageEntry,
) -> Value {
    let mut out = json!({
        "id": row.id,
        "type": row.entry_type.as_str(),
        "kind": row.kind.map(looptake_core::UsageKind::as_str),
        "lane": row.lane.as_str(),
        "model": row.model,
        "workspaceId": row.workspace_id,
        "refId": row.ref_id,
        "refKind": row.ref_kind,
        "periodStart": stamp(row.period_start),
        "note": row.note,
        "createdAt": stamp(row.created_at),
    });
    if let (Value::Object(out), Value::Object(amount)) =
        (&mut out, usage_amount(allowance, row.micros))
    {
        out.extend(amount);
    }
    out
}

/// The plan, the period and the meter: `GET /usage`, the billing screen and `GET /me` share it.
///
/// In the cloud the meter is credits: used, total and left. With billing off there is no plan, and
/// the period's provider cost is shown in USD.
#[must_use]
pub fn usage_summary(
    allowance: &looptake_core::Allowance,
    reading: &looptake_db::usage::Reading,
) -> Value {
    let plan = match allowance {
        looptake_core::Allowance::Unlimited { .. } => Value::Null,
        looptake_core::Allowance::Plan(entitlement) => json!({
            "id": entitlement.plan.as_str(),
            "name": entitlement.plan.plan().name,
            "interval": entitlement.interval.map(looptake_core::Interval::as_str),
            "seats": entitlement.seats,
            "status": entitlement.status.map_or("free", looptake_core::SubscriptionStatus::as_str),
            "graceEndsAt": entitlement.grace_ends_at.map(stamp),
            "managedByStripe": entitlement.managed_by_stripe,
            "prepaidUntil": entitlement.prepaid_until.map(stamp),
            "features": entitlement.plan.plan().features,
        }),
    };
    json!({
        "billing": if allowance.plan().is_some() { "plans" } else { "off" },
        "plan": plan,
        "period": { "start": stamp(reading.period.start), "end": stamp(reading.period.end) },
        "balance": reading.meter.credits(),
        "costUsd": reading.meter.budget.is_none().then(|| looptake_core::usd_of(reading.meter.used)),
        "parallelJobs": allowance.parallel_jobs(),
        "seats": allowance.seats(),
    })
}

/// The `usage.threshold` webhook body.
#[must_use]
pub fn threshold_payload(
    allowance: &looptake_core::Allowance,
    threshold: u8,
    meter: looptake_core::Meter,
) -> Value {
    json!({
        "threshold": threshold,
        "balance": meter.credits(),
        "plan": allowance.plan().map(looptake_core::PlanId::as_str),
        "periodStart": stamp(allowance.period().start),
        "periodEnd": stamp(allowance.period().end),
    })
}

/// `GET /trends`.
#[must_use]
pub fn trend(row: &looptake_db::trends::Observation) -> Value {
    json!({
        "id": row.trend.id,
        "platform": row.trend.platform.as_str(),
        "kind": row.trend.kind.as_str(),
        "title": row.trend.title,
        // The metric is a number and a unit, and the unit is a property of the kind.
        "metric": format!("{} {}", row.trend.metric, row.trend.kind.metric_label()),
        "observedAt": stamp(row.trend.observed_at),
    })
}

/// `GET /webhooks` — the signing secret is never in this shape.
///
/// `deliveries` is the recent history, so an integration can see what was sent and what its server
/// answered. `status` tells an endpoint the customer switched off from one we disabled.
#[must_use]
pub fn webhook(
    row: &looptake_db::webhooks::Webhook,
    secret_last4: Option<&str>,
    deliveries: &[looptake_db::webhooks::Delivery],
) -> Value {
    json!({
        "id": row.id,
        "url": row.url,
        "events": row.events,
        "workspaceId": row.workspace_id,
        "secretLast4": secret_last4,
        "status": webhook_status(row),
        "failureCount": row.failure_count,
        "disabledAt": row.disabled_at.map(stamp),
        "disabledReason": row.disabled_reason,
        "lastDeliveryAt": row.last_delivery_at.map(stamp),
        "createdAt": stamp(row.created_at),
        "deliveries": deliveries.iter().map(delivery).collect::<Vec<_>>(),
    })
}

/// Three states, not two: a customer's own switch and our disablement are different facts.
fn webhook_status(row: &looptake_db::webhooks::Webhook) -> &'static str {
    if row.disabled_at.is_some() {
        "disabled"
    } else if row.active {
        "active"
    } else {
        "paused"
    }
}

/// One delivery, with every attempt behind it.
///
/// The attempt log rather than the last response alone, so a later failure does not hide an earlier
/// one.
#[must_use]
pub fn delivery(row: &looptake_db::webhooks::Delivery) -> Value {
    json!({
        "id": row.id,
        "event": row.event,
        "status": row.status.as_str(),
        "attempts": row.attempts,
        "responseStatus": row.response_status,
        "error": row.last_error,
        "nextAttemptAt": row.next_attempt_at.map(stamp),
        "deliveredAt": row.delivered_at.map(stamp),
        "createdAt": stamp(row.created_at),
        "attemptLog": row.attempt_log.iter().map(|attempt| json!({
            "at": stamp(attempt.at),
            "status": attempt.status,
            "latencyMs": attempt.latency_ms,
            "error": attempt.error,
        })).collect::<Vec<_>>(),
    })
}

/// `GET /analytics/overview` — one window's totals.
#[must_use]
pub fn totals(row: &looptake_db::analytics::Totals, followers: i64) -> Value {
    json!({
        "views": row.views,
        "likes": row.likes,
        "comments": row.comments,
        "shares": row.shares,
        "saves": row.saves,
        "followers": followers,
        "clicks": row.clicks,
    })
}

/// `GET /analytics/posts` — one row per post per account. `platform` is the account's network.
#[must_use]
pub fn performance(row: &looptake_db::analytics::PostPerformance) -> Value {
    json!({
        "postId": row.post_id,
        "caption": row.caption,
        "platform": row.network,
        "format": row.format.map(looptake_core::Format::as_str),
        "angle": row.angle,
        "publishedAt": row.published_at.map(stamp),
        "views": row.views,
        "likes": row.likes,
        "comments": row.comments,
        "shares": row.shares,
        "saves": row.saves,
        "clicks": row.clicks,
        // Clicks are counted by `GET /go/{slug}`. Signups happen on the customer's site, which this
        // schema cannot see, so `null`: "not measured" is not zero.
        "signups": Value::Null,
    })
}

/// RFC 3339 with a `Z`, which is what every example in `api-spec.ts` prints.
///
/// Not `to_rfc3339()`, which renders `+00:00` and does not match the published examples.
#[must_use]
pub fn stamp(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// RFC 3339 with a `Z` and Postgres's own microsecond resolution, for a **bound**.
///
/// [`stamp`] truncates to the second, which is right for events but wrong for a bound: the last
/// microsecond of a day would render as `23:59:59Z`, narrower than the queried interval. Six digits
/// always, so lexicographic and time comparison agree.
#[must_use]
pub fn stamp_micros(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

/// Whether a render status means "stop polling". Used by the two endpoints that say so in prose.
#[must_use]
pub fn is_terminal_render(status: looptake_core::RenderStatus) -> bool {
    status.is_terminal()
}

/// The payload members a job's shape carries out to a screen: the ids, and nothing else.
///
/// A job's `payload` can hold captions, prompts, storage keys, signed URLs and webhook bodies, so
/// it is never serialised whole. The filter is structural, not an allow-list that goes stale: only
/// top-level members named `…Id` whose value parses as a UUID. A payload naming its subject without
/// the `Id` suffix contributes nothing, which errs toward showing less.
fn payload_refs(payload: &Value) -> Value {
    let Some(members) = payload.as_object() else {
        return json!({});
    };
    let mut refs = serde_json::Map::new();
    for (name, value) in members {
        if !name.ends_with("Id") {
            continue;
        }
        if let Some(text) = value.as_str()
            && uuid::Uuid::parse_str(text).is_ok()
        {
            refs.insert(name.clone(), json!(text));
        }
    }
    Value::Object(refs)
}

/// `GET /api/session/jobs` and `GET /api/session/jobs/{id}` — one row of the team's own queue.
///
/// One shape for list and detail: both read the same columns. `payload` is filtered by
/// [`payload_refs`]; `result` (worker-internal) and `lockedBy` (our infrastructure) are omitted.
/// `lastError` is included unredacted: it is the reason to open the screen, and it is where a
/// reclaimed lease (`lease expired; worker presumed dead`) is told apart from a worker failure.
#[must_use]
pub fn job(row: &looptake_db::jobs::Job) -> Value {
    json!({
        "id": row.id,
        "kind": row.kind,
        "status": row.status.as_str(),
        "workspaceId": row.workspace_id,
        "attempts": row.attempts,
        "maxAttempts": row.max_attempts,
        "runAt": stamp(row.run_at),
        "createdAt": stamp(row.created_at),
        "finishedAt": row.finished_at.map(stamp),
        "lastError": row.last_error,
        "refs": payload_refs(&row.payload),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_matches_the_published_examples() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-08-12T11:05:02Z")
            .expect("instant")
            .with_timezone(&chrono::Utc);
        assert_eq!(stamp(at), "2026-08-12T11:05:02Z");
        // `to_rfc3339` would produce `+00:00`, which every example in `api-spec.ts` disagrees with.
        assert!(!stamp(at).contains("+00:00"));
    }
}
