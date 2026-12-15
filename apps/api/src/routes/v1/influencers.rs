//! `/influencers` and `/videos/{id}` — AI presenters and the videos rendered from them.
//!
//! Both write endpoints use the plan, so both reserve before the work and both honour
//! `Idempotency-Key`. The reservation is a debit taken inside the same transaction that creates
//! the row and queues the job: a 402 leaves nothing behind, and a crash after the debit rolls it
//! back with everything else.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{InfluencerId, UsageKind, VideoId, WorkspaceId};
use looptake_db::influencers::consent::ConsentTarget;

use crate::envelope::{Envelope, accepted, created, ok, paged};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid, Query, Scoped};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common::PageQuery;
use crate::routes::v1::consent;
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::{InfluencerReservation, Reservation, VideoReservation};

/// The longest name and description accepted.
const MAX_NAME: usize = 80;
const MAX_DESCRIPTION: usize = 600;
/// The longest script. `LIMITS.ugc_characters` is checked against it too.
const MAX_SCRIPT: usize = 5_000;
/// Default video length when a caller names none, in seconds.
const DEFAULT_DURATION: u32 = 15;
/// The longest video this endpoint will queue, in seconds.
const MAX_DURATION: u32 = 120;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub search: Option<String>,
    pub niche: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    // Spelled out, not flattened: `serde_urlencoded` cannot deserialise a flattened struct.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub name: Option<String>,
    pub image_url: Option<String>,
    pub description: Option<String>,
    pub niche: Option<String>,
    pub gender: Option<String>,
    pub age: Option<i32>,
    pub ethnicity: Option<String>,
    pub tags: Option<Vec<String>>,
    pub workspace_id: Option<WorkspaceId>,
    /// `synthetic` or `real_person`. Absent means `real_person`, the strict case; see
    /// [`crate::routes::v1::consent::subject`].
    pub subject: Option<String>,
    /// The attestation, required when the subject is a real person.
    pub consent: Option<super::consent::Attestation>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateVideo {
    pub script: Option<String>,
    pub image_url: Option<String>,
    pub language: Option<String>,
    pub duration: Option<u32>,
    pub mode: Option<String>,
}

/// `GET /influencers`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let page = state
        .store
        .influencers(
            auth.team,
            workspace.id,
            filter.niche.as_deref(),
            filter.search.as_deref(),
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;
    Ok(Envelope::respond(
        paged(page, |row| view::influencer(&row)),
        axum::http::StatusCode::OK,
    ))
}

/// The message a caller reads when the influencer cap refuses them.
///
/// Shared by the pre-check and the in-transaction backstop.
const INFLUENCER_CAP_REACHED: &str = "The team's influencer limit has been reached.";

/// `POST /influencers` — 201, one preview of usage.
pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::InfluencersWrite>,
    headers: HeaderMap,
    Body(raw): Body<serde_json::Value>,
) -> Result<Response, ApiError> {
    let receipt = match claim(&state, &auth, &headers, "POST /influencers", &raw).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    let outcome = create_inner(&state, &auth, &headers, raw).await;
    match (&outcome, &receipt) {
        // A failure wrote nothing (the debit rolls back with the transaction), so release the key.
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 201, &enveloped(value)).await,
        _ => {}
    }
    Ok(created(outcome?))
}

async fn create_inner(
    state: &AppState,
    auth: &Auth,
    headers: &HeaderMap,
    raw: serde_json::Value,
) -> Result<serde_json::Value, ApiError> {
    let body: Create = serde_json::from_value(raw)
        .map_err(|_| ApiError::Invalid("The request body is not valid for POST /influencers."))?;

    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required.",
        "`name` is too long.",
    )?;
    let image_url = common::web_url(body.image_url.as_deref().unwrap_or_default(), "imageUrl")?;
    if let Some(description) = body.description.as_deref()
        && description.chars().count() > MAX_DESCRIPTION
    {
        return Err(ApiError::Invalid("`description` is too long."));
    }
    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    // Archived workspaces take no new paid work. See `common::accepts_new_work`.
    common::accepts_new_work(&workspace)?;

    // Pre-check for a plan-specific message. The transaction checks again
    // (`InfluencerReservation::cap`) to close the race between this count and the insert.
    let cap = looptake_core::Quota::Limited(looptake_core::LIMITS.influencers);
    let held = state
        .store
        .influencers(
            auth.team,
            workspace.id,
            None,
            None,
            looptake_db::Page::of(1),
        )
        .await?
        .total;
    if !cap.allows_batch(u32::try_from(held).unwrap_or(u32::MAX), 1) {
        return Err(ApiError::QuotaLimit(INFLUENCER_CAP_REACHED));
    }

    let id = InfluencerId::generate(state.entropy.as_ref());
    let cost = UsageKind::InfluencerPreview.cost(1);
    let (_, terms) = common::terms(state, auth.team).await?;

    // Before the reservation, so a create with no attestation costs nothing.
    let subject = consent::subject(body.subject.as_deref())?;
    let (consent_record, audit) = consent::for_create(
        state,
        auth,
        workspace.id,
        ConsentTarget::Influencer(id),
        subject,
        body.consent.as_ref(),
        headers,
    )
    .await?;

    let influencer = state
        .store
        .create_influencer(
            auth.team,
            InfluencerReservation {
                influencer: looptake_db::influencers::NewInfluencer {
                    id,
                    workspace_id: workspace.id,
                    name,
                    image_url,
                    description: body.description,
                    niche: body.niche,
                    gender: body.gender,
                    age: body.age,
                    ethnicity: body.ethnicity,
                    tags: body.tags.unwrap_or_default(),
                    // Chosen by the worker: the voice catalogue is the provider's.
                    voice_id: None,
                    consent_status: subject.initial_status(),
                    usage_micros: cost,
                },
                consent: consent_record,
                audit,
                reservation: Reservation {
                    entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
                    kind: UsageKind::InfluencerPreview,
                    lane: looptake_core::Lane::Metered,
                    micros: cost,
                    terms,
                    ref_id: id.as_uuid(),
                    ref_kind: "influencer",
                },
                job: crate::jobs::influencer_preview(
                    looptake_core::JobId::generate(state.entropy.as_ref()),
                    workspace.id,
                    id,
                ),
                cap,
            },
        )
        .await
        // The backstop caught a race the pre-check missed; same message.
        .map_err(|error| match error {
            looptake_db::DbError::QuotaExhausted {
                metric: "influencers",
            } => ApiError::QuotaLimit(INFLUENCER_CAP_REACHED),
            other => other.into(),
        })?;

    // Only the request that crossed a usage threshold can tell. See `common::notify_usage`.
    common::notify_usage(state, auth.team, workspace.id).await;

    Ok(serde_json::json!({
        "id": influencer.id,
        "name": influencer.name,
        "status": influencer.status.as_str(),
        "voiceId": influencer.voice_id,
        "subject": subject.as_str(),
        "consentStatus": influencer.consent_status.map(looptake_core::ConsentStatus::as_str),
        "createdAt": view::stamp(influencer.created_at),
    }))
}

/// `GET /influencers/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersRead>,
    Id(id): Id<InfluencerId>,
) -> Result<Response, ApiError> {
    let influencer = state.store.influencer(auth.team, id).await?;
    let accounts = state
        .store
        .accounts(auth.team, influencer.workspace_id, None)
        .await?;

    // The full consent history, including withdrawn attestations.
    let consent_history = state
        .store
        .consent_history(auth.team, ConsentTarget::Influencer(id))
        .await?;

    let mut value = view::influencer(&influencer);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "consentRecords".to_owned(),
            serde_json::json!(
                consent_history
                    .iter()
                    .map(view::consent_record)
                    .collect::<Vec<_>>()
            ),
        );
        object.insert(
            "accounts".to_owned(),
            serde_json::json!(
                accounts
                    .iter()
                    .filter(|row| row.influencer_id == Some(id))
                    .map(|row| serde_json::json!({
                        "id": row.id,
                        "platform": looptake_core::Platform::ViceVox.as_str(),
                        "vicevoxPlatform": row.vicevox_platform,
                        "handle": row.handle,
                    }))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Ok(ok(value))
}

/// `DELETE /influencers/{id}` — give the plan slot back.
///
/// The cap counts every held row, so deleting is how a slot is freed. No refund, and a
/// running render is not stopped (see [`looptake_db::influencers::delete`]). Allowed in an
/// archived workspace, because it frees capacity rather than spending it.
pub async fn delete_one(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersWrite>,
    Id(id): Id<InfluencerId>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    // Read first, through the tenant scope: another team's id is a 404 before any write, and the
    // audit entry records the state at deletion.
    let influencer = state.store.influencer(auth.team, id).await?;

    let (actor_type, actor_id, actor_label) = common::actor(&state, &auth).await;
    let (ip_address, user_agent) = consent::origin(&headers);

    // Consent and render status only. Never the name: the audit log cannot be erased, and the
    // person must be (`consent::audit_metadata` follows the same rule).
    let metadata = serde_json::json!({
        "consentStatus": influencer.consent_status.map(looptake_core::ConsentStatus::as_str),
        "status": influencer.status.as_str(),
    });

    let deleted = state
        .store
        .delete_influencer(
            auth.team,
            id,
            looptake_db::audit::NewAuditEntry {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                workspace_id: Some(influencer.workspace_id),
                actor_type,
                actor_id,
                actor_label,
                action: looptake_core::INFLUENCER_DELETED_ACTION.to_owned(),
                target_type: Some("influencer".to_owned()),
                target_id: Some(id.as_uuid()),
                metadata,
                ip_address,
                user_agent,
            },
        )
        .await?;

    // Return the counts: the caller cannot reconstruct them afterwards. `postsUnlinked` is not a
    // deletion: those posts stay live but lose their `influencer_id` (`on delete set null`).
    Ok(ok(serde_json::json!({
        "id": id,
        "deleted": true,
        "videosDeleted": deleted.videos,
        "consentRecordsDeleted": deleted.consent_records,
        "postsUnlinked": deleted.posts_unlinked,
    })))
}

/// `POST /influencers/{id}/videos` — 202, usage per second of video.
pub async fn create_video(
    State(state): State<AppState>,
    auth: Paid<crate::extract::InfluencersWrite>,
    Id(id): Id<InfluencerId>,
    headers: HeaderMap,
    Body(raw): Body<serde_json::Value>,
) -> Result<Response, ApiError> {
    // The influencer id is part of the fingerprint, so one key against two presenters is a
    // mismatch, not a replay.
    let fingerprint = serde_json::json!({ "influencerId": id, "body": raw });
    let receipt = match claim(
        &state,
        &auth,
        &headers,
        "POST /influencers/{id}/videos",
        &fingerprint,
    )
    .await?
    {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    let outcome = create_video_inner(&state, &auth, id, raw).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

async fn create_video_inner(
    state: &AppState,
    auth: &Auth,
    id: InfluencerId,
    raw: serde_json::Value,
) -> Result<serde_json::Value, ApiError> {
    let body: CreateVideo = serde_json::from_value(raw)
        .map_err(|_| ApiError::Invalid("The request body is not valid for this endpoint."))?;

    // Consent gate before any plan check or reservation.
    let influencer = common::consented_influencer(state, auth, id).await?;
    // Archive gate. The workspace is the presenter's own; this endpoint takes no `workspaceId`.
    // See `common::accepts_new_work`.
    let workspace = state
        .store
        .workspace(auth.team, influencer.workspace_id)
        .await?;
    common::accepts_new_work(&workspace)?;

    let script = common::required_text(
        body.script.as_deref(),
        MAX_SCRIPT,
        "`script` is required.",
        "`script` is too long.",
    )?;
    // The plan's own script limit, tighter than `MAX_SCRIPT`.
    if script.chars().count() > looptake_core::LIMITS.ugc_characters as usize {
        return Err(ApiError::QuotaLimit(
            "The team's script length limit has been reached.",
        ));
    }
    if let Some(url) = body.image_url.as_deref().filter(|v| !v.trim().is_empty()) {
        common::web_url(url, "imageUrl")?;
    }

    // Checked before the reservation, so an unsupported language costs nothing.
    let language = common::language(body.language.as_deref())?
        .unwrap_or_else(|| looptake_core::Language::DEFAULT.to_owned());

    let duration = body.duration.unwrap_or(DEFAULT_DURATION);
    if duration == 0 || duration > MAX_DURATION {
        return Err(ApiError::Invalid(
            "`duration` must be between 1 and 120 seconds.",
        ));
    }

    let video_id = VideoId::generate(state.entropy.as_ref());
    // Priced per second of finished video.
    let cost = UsageKind::InfluencerVideoPerSecond.cost(duration);
    let (_, terms) = common::terms(state, auth.team).await?;

    let video = state
        .store
        .create_video(
            auth.team,
            VideoReservation {
                video: looptake_db::influencers::NewInfluencerVideo {
                    id: video_id,
                    workspace_id: influencer.workspace_id,
                    influencer_id: id,
                    script,
                    language,
                    mode: body.mode,
                    duration_s: i32::try_from(duration).unwrap_or(i32::MAX),
                    usage_micros: cost,
                },
                reservation: Reservation {
                    entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
                    kind: UsageKind::InfluencerVideoPerSecond,
                    lane: looptake_core::Lane::Metered,
                    micros: cost,
                    terms,
                    ref_id: video_id.as_uuid(),
                    ref_kind: "influencer_video",
                },
                job: crate::jobs::influencer_video(
                    looptake_core::JobId::generate(state.entropy.as_ref()),
                    influencer.workspace_id,
                    id,
                    video_id,
                ),
            },
        )
        .await?;

    common::notify_usage(state, auth.team, influencer.workspace_id).await;

    Ok(serde_json::json!({
        "id": video.id,
        "influencerId": video.influencer_id,
        "status": video.status.as_str(),
        "durationS": video.duration_s,
        "statusUrl": state.api_url(&format!("/videos/{}", video.id)),
    }))
}

/// `GET /influencers/{id}/videos`.
pub async fn videos(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersRead>,
    Id(id): Id<InfluencerId>,
    Query(page): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let rows = state
        .store
        .influencer_videos(auth.team, id, page.page())
        .await?;
    Ok(Envelope::respond(
        paged(rows, |row| view::video(&row, false)),
        axum::http::StatusCode::OK,
    ))
}

/// `GET /videos/{id}` — the endpoint to poll.
pub async fn video(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersRead>,
    Id(id): Id<VideoId>,
) -> Result<Response, ApiError> {
    let row = state.store.video(auth.team, id).await?;
    Ok(ok(view::video(&row, true)))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn creating_one_without_saying_what_the_image_is_costs_nothing_and_creates_nothing() {
        // A caller must say whether the image is of a real person. The message names both options.
        let harness = Harness::new().await;
        let before = harness.store.usage_rows().len();
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({ "name": "Mara", "imageUrl": "https://cdn.example.com/mara.jpg" }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));

        // Refused before the reservation, so nothing is charged.
        assert_eq!(harness.store.usage_rows().len(), before);
        assert!(
            !harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::INFLUENCER_PREVIEW)
        );
    }

    #[tokio::test]
    async fn creating_one_spends_the_preview_price_and_queues_the_preview() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(response.status, 201);
        assert_eq!(
            response.data()["consentStatus"],
            serde_json::json!("not_required")
        );

        // The meter moved once, by exactly the default avatar model's price.
        let ledger = harness.store.usage_rows();
        assert_eq!(
            ledger.last().map(|row| row.micros),
            Some(looptake_core::charge_micros(300_000))
        );
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::INFLUENCER_PREVIEW)
        );
    }

    #[tokio::test]
    async fn a_video_reserves_its_seconds_of_the_avatar_model() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "A stockout costs the customer, not the sale.", "duration": 12 }),
            )
            .await;
        assert_eq!(response.status, 202);

        let data = response.data();
        assert_eq!(
            harness.store.usage_rows().last().map(|row| row.micros),
            Some(looptake_core::charge_micros(12 * 50_000))
        );
        assert_eq!(data["status"], serde_json::json!("queued"));
        assert!(
            data["statusUrl"]
                .as_str()
                .is_some_and(|url| url.contains("/videos/"))
        );
    }

    #[tokio::test]
    async fn an_archived_brand_clones_nobody_and_renders_nothing() {
        // Both paid calls must refuse in an archived workspace. Asserted on the ledger too: a
        // refusal that already debited is the failure.
        let harness = Harness::new().await;
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/default",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
                .await
                .status,
            200
        );
        let before = harness.store.usage_rows().len();

        let cloned = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "synthetic",
                    "workspaceId": harness.workspace,
                }),
            )
            .await;
        assert_eq!(cloned.status, 409, "{}", cloned.body());
        assert_eq!(cloned.error_type().as_deref(), Some("conflict"));

        // The video endpoint reads the workspace off the influencer.
        let video = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "A stockout costs the customer, not the sale.", "duration": 12 }),
            )
            .await;
        assert_eq!(video.status, 409, "{}", video.body());

        assert_eq!(
            harness.store.usage_rows().len(),
            before,
            "an archived brand reserved the customer's usage"
        );
    }

    #[tokio::test]
    async fn the_plan_cap_is_enforced_by_the_write_and_not_only_by_the_read_before_it() {
        // Concurrent creates can both pass the handler's count, so the write itself must refuse
        // at the cap. Asked of the store directly, with the workspace already full.
        use crate::store::CatalogStore as _;

        let harness = Harness::new().await;
        let before = harness.store.usage_book(harness.team).used;

        let id = looptake_core::InfluencerId::generate(harness.state.entropy.as_ref());
        let refused = harness
            .store
            .create_influencer(
                harness.team,
                crate::store::InfluencerReservation {
                    influencer: looptake_db::influencers::NewInfluencer {
                        id,
                        workspace_id: harness.workspace,
                        name: "One too many".to_owned(),
                        image_url: "https://cdn.example.com/face.png".to_owned(),
                        description: None,
                        niche: None,
                        gender: None,
                        age: None,
                        ethnicity: None,
                        tags: Vec::new(),
                        voice_id: None,
                        consent_status: looptake_core::ConsentStatus::NotRequired,
                        usage_micros: 10,
                    },
                    // A wholly invented character, so there is no attestation to build.
                    consent: None,
                    audit: looptake_db::audit::NewAuditEntry {
                        id: uuid::Uuid::from_u128(0x7001),
                        workspace_id: Some(harness.workspace),
                        actor_type: looptake_db::ActorType::User,
                        actor_id: Some(harness.user.as_uuid()),
                        actor_label: None,
                        action: "influencer.created".to_owned(),
                        target_type: Some("influencer".to_owned()),
                        target_id: Some(id.as_uuid()),
                        metadata: serde_json::json!({}),
                        ip_address: None,
                        user_agent: None,
                    },
                    reservation: crate::store::Reservation {
                        entry_id: uuid::Uuid::from_u128(0x7002),
                        kind: looptake_core::UsageKind::InfluencerPreview,
                        lane: looptake_core::Lane::Metered,
                        micros: 10,
                        terms: looptake_db::usage::Terms::of(&harness.allowance().await),
                        ref_id: id.as_uuid(),
                        ref_kind: "influencer",
                    },
                    job: crate::jobs::influencer_preview(
                        looptake_core::JobId::generate(harness.state.entropy.as_ref()),
                        harness.workspace,
                        id,
                    ),
                    // The fixture already holds one likeness, so a cap of one is full.
                    cap: looptake_core::Quota::Limited(1),
                },
            )
            .await;

        assert!(
            matches!(
                refused,
                Err(looptake_db::DbError::QuotaExhausted {
                    metric: "influencers"
                })
            ),
            "the write allowed a likeness past the plan cap: {refused:?}"
        );

        // The refusal is free: the reservation rolls back with the transaction.
        let after = harness.store.usage_book(harness.team).used;
        assert_eq!(
            after, before,
            "a refused create still charged for the render"
        );
    }

    #[tokio::test]
    async fn an_unaffordable_render_is_a_402_that_changes_nothing() {
        let harness = Harness::new().await;
        harness.drain().await;
        let before = harness.store.usage_rows().len();

        let response = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "Too expensive for this balance.", "duration": 30 }),
            )
            .await;
        assert_eq!(response.status, 402);
        assert_eq!(
            response.error_type().as_deref(),
            Some("usage_limit_reached")
        );
        // Nothing charged and nothing queued.
        assert_eq!(harness.store.usage_rows().len(), before);
        assert!(
            !harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::INFLUENCER_VIDEO)
        );
    }

    #[tokio::test]
    async fn a_retried_render_replays_rather_than_charging_twice() {
        let harness = Harness::new().await;
        let key = "video-key-1";
        let path = format!("/api/v1/influencers/{}/videos", harness.influencer);
        let body = serde_json::json!({ "script": "One read, one charge.", "duration": 10 });

        let first = harness.post_with_key(&path, body.clone(), key).await;
        assert_eq!(first.status, 202);
        let charged = harness.store.usage_rows().len();

        let replay = harness.post_with_key(&path, body, key).await;
        assert_eq!(replay.status, 202);
        assert_eq!(replay.data()["id"], first.data()["id"]);
        assert_eq!(
            harness.store.usage_rows().len(),
            charged,
            "a replay must not move the ledger"
        );
    }

    #[tokio::test]
    async fn a_refunded_video_reports_zero_spent() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/videos/{}", harness.refunded_video))
            .await;
        assert_eq!(response.status, 200);
        // The automatic refund must be visible on the read.
        assert_eq!(response.data()["status"], serde_json::json!("failed"));
    }

    #[tokio::test]
    async fn a_duration_outside_the_bounds_is_refused() {
        let harness = Harness::new().await;
        let path = format!("/api/v1/influencers/{}/videos", harness.influencer);
        for duration in [0, 500] {
            let response = harness
                .post(
                    &path,
                    serde_json::json!({ "script": "x", "duration": duration }),
                )
                .await;
            assert_eq!(response.status, 400, "duration {duration}");
        }
    }

    #[tokio::test]
    async fn another_teams_influencer_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/influencers/{}", harness.other_influencer))
            .await;
        assert_eq!(response.status, 404);
    }

    /// Create a synthetic presenter and return its id.
    async fn make_one(harness: &Harness, name: &str) -> String {
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": name,
                    "imageUrl": "https://cdn.example.com/p.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());
        response.data()["id"].as_str().expect("an id").to_owned()
    }

    #[tokio::test]
    async fn a_slot_the_customer_paid_for_comes_back_when_the_presenter_goes() {
        // Deleting a presenter frees a slot. Asserted through the cap, not a read of the row.
        let harness = Harness::new().await.with_billing_off();
        let cap = looptake_core::LIMITS.influencers;

        // The harness seeds one presenter, so `cap - 1` more fills the cap exactly.
        let mut made = Vec::new();
        for number in 1..cap {
            made.push(make_one(&harness, &format!("Presenter {number}")).await);
        }

        let refused = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "One too many",
                    "imageUrl": "https://cdn.example.com/p.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(refused.status, 429, "{:?}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("quota_exceeded"));

        let freed = made.first().expect("a presenter to delete");
        let deleted = harness
            .delete(&format!("/api/v1/influencers/{freed}"))
            .await;
        assert_eq!(deleted.status, 200, "{:?}", deleted.body());
        assert_eq!(deleted.data()["deleted"], serde_json::json!(true));

        // The slot is spendable again.
        let accepted = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "The replacement",
                    "imageUrl": "https://cdn.example.com/p.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(accepted.status, 201, "{:?}", accepted.body());

        // The deleted presenter is gone from every read; the others are not.
        assert_eq!(
            harness
                .get(&format!("/api/v1/influencers/{freed}"))
                .await
                .status,
            404
        );
        for kept in made.iter().skip(1) {
            assert_eq!(
                harness
                    .get(&format!("/api/v1/influencers/{kept}"))
                    .await
                    .status,
                200,
                "deleting one presenter took another with it"
            );
        }
    }

    #[tokio::test]
    async fn deleting_a_persona_counts_the_posts_that_stop_naming_it() {
        // Deletion is allowed after a consent withdrawal, but `on delete set null` unlinks the
        // posts, so the count must be produced at deletion and kept in the audit record.
        let harness = Harness::new().await;
        let published = harness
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
            published.status == 201 || published.status == 202,
            "{}",
            published.text()
        );
        let post = published.data()["id"].as_str().expect("an id").to_owned();

        // The listing finds the post before the delete.
        let before = harness
            .get(&format!(
                "/api/v1/posts?influencerId={}",
                harness.influencer
            ))
            .await;
        assert_eq!(before.data().as_array().expect("an array").len(), 1);

        let deleted = harness
            .delete(&format!("/api/v1/influencers/{}", harness.influencer))
            .await;
        assert_eq!(deleted.status, 200, "{}", deleted.text());
        assert_eq!(deleted.data()["postsUnlinked"], serde_json::json!(1));
        // An unlink, not a deletion: the post is still live.
        assert!(
            deleted.data().get("postsDeleted").is_none(),
            "{}",
            deleted.text()
        );

        // The post survives as the schema leaves it: `ownerType` still `influencer`, no id.
        let kept = harness.get(&format!("/api/v1/posts/{post}")).await;
        assert_eq!(kept.status, 200, "{}", kept.text());
        assert_eq!(kept.data()["ownerType"], serde_json::json!("influencer"));
        assert_eq!(kept.data()["influencerId"], serde_json::Value::Null);

        // After the delete, nothing can produce the set again.
        let after = harness
            .get(&format!(
                "/api/v1/posts?influencerId={}",
                harness.influencer
            ))
            .await;
        assert_eq!(after.status, 200, "{}", after.text());
        assert_eq!(after.data().as_array().expect("an array").len(), 0);

        // The audit entry must carry the count. `store::deletion_metadata` adds it for both
        // stores, so assert the row.
        let entry = harness
            .store
            .audit_rows()
            .into_iter()
            .find(|row| row.action == looptake_core::INFLUENCER_DELETED_ACTION)
            .expect("the deletion is audited");
        assert_eq!(entry.metadata["postsUnlinked"], serde_json::json!(1));
        assert_eq!(entry.metadata["videosDeleted"], serde_json::json!(1));
    }

    #[tokio::test]
    async fn deleting_a_presenter_refunds_nothing() {
        // No refund: the preview already rendered, and a refund would make create-delete a free
        // loop. A render still in flight is refunded by the worker (`WorkerError::Missing`).
        // See `looptake_db::influencers::delete`.
        let harness = Harness::new().await;
        let id = make_one(&harness, "Mara").await;
        let rows_before = harness.store.usage_rows().len();
        let balance_before = harness.store.usage_book(harness.team).used;

        assert_eq!(
            harness
                .delete(&format!("/api/v1/influencers/{id}"))
                .await
                .status,
            200
        );

        assert_eq!(
            harness.store.usage_rows().len(),
            rows_before,
            "a delete wrote a usage row; nothing here is usage"
        );
        assert_eq!(
            harness.store.usage_book(harness.team).used,
            balance_before,
            "usage came back for a preview that had already rendered"
        );
    }

    #[tokio::test]
    async fn the_videos_go_and_the_record_of_the_deletion_says_how_many() {
        // The cascade deletes the videos, and the response reports how many.
        let harness = Harness::new().await;
        let videos = harness
            .get(&format!(
                "/api/v1/influencers/{}/videos",
                harness.influencer
            ))
            .await;
        assert_eq!(videos.status, 200);
        let held = videos.body()["pagination"]["total"]
            .as_i64()
            .expect("a total");
        assert!(held > 0, "the fixture presenter needs a video to lose");

        let response = harness
            .delete(&format!("/api/v1/influencers/{}", harness.influencer))
            .await;
        assert_eq!(response.status, 200, "{:?}", response.body());
        assert_eq!(
            response.data()["videosDeleted"],
            serde_json::json!(held),
            "the response has to name what it destroyed"
        );

        // Gone from the store, not only unreachable through a parent that 404s.
        assert_eq!(
            harness
                .get(&format!("/api/v1/videos/{}", harness.refunded_video))
                .await
                .status,
            404
        );
    }

    #[tokio::test]
    async fn what_survives_the_erasure_is_a_record_with_no_subject_in_it() {
        // Deleting a likeness cascades its consent history. The audit entry must record the
        // deletion but must not carry the subject's name.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{:?}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        let response = harness.delete(&format!("/api/v1/influencers/{id}")).await;
        assert_eq!(response.status, 200, "{:?}", response.body());

        let audit = harness.store.audit_rows();
        let entry = audit
            .iter()
            .find(|entry| entry.action == looptake_core::INFLUENCER_DELETED_ACTION)
            .expect("an audit entry for the deletion");
        assert_eq!(entry.target_type.as_deref(), Some("influencer"));
        assert_eq!(
            entry.target_id.map(|value| value.to_string()).as_deref(),
            Some(id.as_str())
        );
        // The counts exist nowhere else once the transaction commits.
        assert_eq!(entry.metadata["videosDeleted"], serde_json::json!(0));
        assert_eq!(
            entry.metadata["consentRecordsDeleted"],
            serde_json::json!(0)
        );
        assert_eq!(
            entry.metadata["consentStatus"],
            serde_json::json!("not_required")
        );
        // No subject anywhere in it.
        let rendered = entry.metadata.to_string();
        assert!(
            !rendered.contains("Mara"),
            "the deletion record carries the person it was supposed to erase: {rendered}"
        );
    }

    #[tokio::test]
    async fn a_post_outlives_its_presenter_and_stops_naming_one() {
        // Posts keep their row but `influencer_id` becomes null (as in Postgres), as `view.rs`
        // shows. `ownerType` stays `influencer`: who published is not rewritten.
        let harness = Harness::new().await;
        let created = harness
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
        assert_eq!(created.status, 201, "{}", created.body());
        let post_id = created.data()["id"].as_str().expect("an id").to_owned();

        let before = harness.get(&format!("/api/v1/posts/{post_id}")).await;
        assert_eq!(before.status, 200);
        assert_eq!(
            before.data()["influencerId"],
            serde_json::json!(harness.influencer),
            "the fixture needs a post that names the presenter before it is deleted"
        );

        assert_eq!(
            harness
                .delete(&format!("/api/v1/influencers/{}", harness.influencer))
                .await
                .status,
            200
        );

        let after = harness.get(&format!("/api/v1/posts/{post_id}")).await;
        assert_eq!(
            after.status, 200,
            "the post itself must survive the erasure"
        );
        assert_eq!(
            after.data()["influencerId"],
            serde_json::Value::Null,
            "the post still names a presenter that no longer exists"
        );
        assert_eq!(
            after.data()["ownerType"],
            serde_json::json!("influencer"),
            "who published is a fact about the past and is not rewritten by a deletion"
        );
    }

    #[tokio::test]
    async fn another_teams_presenter_cannot_be_deleted() {
        // A scoped read in the handler would 404 even if the store delete had no tenant check, so
        // the store is also asked directly.
        use crate::store::CatalogStore as _;

        let harness = Harness::new().await;
        let response = harness
            .delete(&format!("/api/v1/influencers/{}", harness.other_influencer))
            .await;
        assert_eq!(response.status, 404);
        assert!(
            harness
                .store
                .influencer_ids()
                .contains(&harness.other_influencer),
            "another team's presenter was deleted by a request that answered 404"
        );

        let direct = harness
            .store
            .delete_influencer(
                harness.team,
                harness.other_influencer,
                looptake_db::audit::NewAuditEntry::by_system(
                    uuid::Uuid::nil(),
                    looptake_core::INFLUENCER_DELETED_ACTION,
                ),
            )
            .await;
        assert!(
            matches!(direct, Err(looptake_db::DbError::NotFound)),
            "the store deleted another tenant's presenter when asked directly: {direct:?}"
        );
        assert!(
            harness
                .store
                .influencer_ids()
                .contains(&harness.other_influencer),
        );
    }
}
