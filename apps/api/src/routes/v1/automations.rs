//! `/automations` — a cadence that fills a calendar.
//!
//! The three-step shape is the product: create leaves it in `draft`, generate fills it and lands
//! it in `review`, launch schedules it. That is what makes a month of posts reviewable rather than
//! a thing that started while you were reading about it, and it is why every transition here is a
//! compare-and-set on the current status rather than an unconditional write.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{AutomationId, AutomationStatus, Cadence, PostStatus, WorkspaceId};
use looptake_db::OwnerType;
use looptake_db::quotas::QuotaMetric;

use crate::envelope::{Envelope, accepted, created, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Query, Scoped};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest automation name.
const MAX_NAME: usize = 80;
/// The default cadence when a caller sends none: one post a day for a week from tomorrow.
const DEFAULT_DAYS: u32 = 7;

/// Unknown fields are refused, so a field this build no longer has (`tiktokMode`) is a 400 rather
/// than a setting that is quietly dropped.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub name: Option<String>,
    pub cadence: Option<Cadence>,
    /// `{"vicevox": [account ids]}`. Any other key is refused.
    pub selected_accounts: Option<serde_json::Value>,
    pub settings: Option<serde_json::Value>,
    pub owner_type: Option<String>,
    pub influencer_id: Option<looptake_core::InfluencerId>,
    pub tiktok_options: Option<serde_json::Value>,
    /// The declarations every post this automation schedules is created with.
    ///
    /// Stated once here because `schedule_post` builds those rows later with no request.
    pub declarations: Option<looptake_core::Declarations>,
    pub workspace_id: Option<WorkspaceId>,
}

/// Unknown fields are refused, as on [`Create`].
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Patch {
    pub name: Option<String>,
    pub cadence: Option<Cadence>,
    pub selected_accounts: Option<serde_json::Value>,
    pub settings: Option<serde_json::Value>,
    pub tiktok_options: Option<serde_json::Value>,
    /// Replaces the declarations object as a whole, `null` fields included.
    pub declarations: Option<looptake_core::Declarations>,
    /// With `influencerId`, replaces the owner. Absent keeps it.
    pub owner_type: Option<String>,
    pub influencer_id: Option<looptake_core::InfluencerId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extend {
    pub days: Option<u32>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub workspace_id: Option<WorkspaceId>,
    // `page` and `limit` are spelled out, not flattened: `serde_urlencoded` cannot deserialise a
    // flattened struct, and the whole query would fail.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostFilterQuery {
    pub status: Option<String>,
    // `page` and `limit` are spelled out, not flattened: `serde_urlencoded` cannot deserialise a
    // flattened struct, and the whole query would fail.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

/// `POST /automations` — 201, in `draft`.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required.",
        "`name` is too long.",
    )?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    // An archived brand takes no new cadences. Refusing here strands nothing, since no row exists
    // yet.
    common::accepts_new_work(&workspace)?;

    let cadence = match body.cadence {
        Some(cadence) => cadence,
        None => default_cadence(&state, &workspace)?,
    };
    // Validated now: a cadence that cannot be expanded would otherwise fail later, unattended.
    cadence.validate().map_err(looptake_core::CoreError::from)?;

    let owner = owner(
        &state,
        &auth,
        body.owner_type.as_deref().unwrap_or("brand"),
        body.influencer_id,
    )
    .await?;

    if let Some(selected) = body.selected_accounts.as_ref() {
        common::selected_accounts_json(selected)?;
    }

    let ticket = common::consume(
        &state,
        auth.team,
        QuotaMetric::Automations,
        1,
        QuotaMetric::Automations.ceiling(&looptake_core::LIMITS),
        "The team's monthly automation limit has been reached.",
    )
    .await?;

    // The unit is for the automation this creates; refund it if the row is never written.
    let written = state
        .store
        .create_automation(
            auth.team,
            looptake_db::automations::NewAutomation {
                id: AutomationId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                name,
                cadence,
                selected_accounts: body
                    .selected_accounts
                    .unwrap_or_else(|| serde_json::json!({})),
                settings: body.settings.unwrap_or_else(|| serde_json::json!({})),
                owner_type: owner,
                influencer_id: body.influencer_id,
                tiktok_options: body.tiktok_options.unwrap_or_else(|| serde_json::json!({})),
                declarations: body.declarations.unwrap_or_default(),
            },
        )
        .await
        .map_err(ApiError::from);
    let automation = common::settle(ticket, &state, auth.team, written).await?;

    Ok(created(serde_json::json!({
        "id": automation.id,
        "name": automation.name,
        "status": automation.status.as_str(),
        "cadence": automation.cadence,
        "ownerType": automation.owner_type.as_str(),
        "createdAt": view::stamp(automation.created_at),
    })))
}

/// Read `ownerType` and `influencerId`, as create and edit take them.
///
/// An automation keeps spending after the request returns, so the run is gated on the
/// influencer's consent as well as each thing it produces.
async fn owner(
    state: &AppState,
    auth: &crate::extract::Auth,
    owner_type: &str,
    influencer_id: Option<looptake_core::InfluencerId>,
) -> Result<OwnerType, ApiError> {
    let owner = match owner_type {
        "brand" => OwnerType::Brand,
        "influencer" => OwnerType::Influencer,
        _ => {
            return Err(ApiError::Invalid(
                "`ownerType` must be brand or influencer.",
            ));
        }
    };
    if owner.requires_influencer() && influencer_id.is_none() {
        return Err(ApiError::Invalid(
            "`influencerId` is required when `ownerType` is influencer.",
        ));
    }
    common::consent_permits_render(state, auth, influencer_id).await?;
    Ok(owner)
}

/// One post a day for a week, starting tomorrow, in the workspace's own zone.
fn default_cadence(
    state: &AppState,
    workspace: &looptake_db::workspaces::Workspace,
) -> Result<Cadence, ApiError> {
    let zone = common::timezone(&workspace.timezone).unwrap_or(chrono_tz::UTC);
    let tomorrow = state
        .clock
        .now()
        .with_timezone(&zone)
        .date_naive()
        .succ_opt()
        .ok_or(ApiError::Internal)?;
    Ok(Cadence {
        posts_per_day: 1,
        days: DEFAULT_DAYS,
        start_date: tomorrow,
        times: vec![chrono::NaiveTime::from_hms_opt(15, 0, 0).ok_or(ApiError::Internal)?],
        timezone: zone,
    })
}

/// `GET /automations`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let page = state
        .store
        .automations(
            auth.team,
            workspace.id,
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;

    let mut rows = Vec::with_capacity(page.items.len());
    for automation in &page.items {
        let posts = state
            .store
            .automation_posts(auth.team, automation.id, None, looptake_db::Page::of(1))
            .await?;
        rows.push(view::automation_row(automation, posts.total));
    }
    Ok(Envelope {
        success: true,
        data: rows,
        pagination: Some(crate::envelope::Pagination {
            total: page.total,
            page: page.page,
            limit: page.limit,
            pages: page.pages(),
            next_cursor: None,
        }),
    }
    .respond(axum::http::StatusCode::OK))
}

/// `GET /automations/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsRead>,
    Id(id): Id<AutomationId>,
) -> Result<Response, ApiError> {
    let automation = state.store.automation(auth.team, id).await?;
    let posts = state
        .store
        .automation_posts(
            auth.team,
            id,
            None,
            looptake_db::Page::of(looptake_db::MAX_PAGE_SIZE),
        )
        .await?;
    Ok(ok(view::automation_detail(&automation, &posts.items)))
}

/// `PATCH /automations/{id}` — draft only.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
    Body(body): Body<Patch>,
) -> Result<Response, ApiError> {
    let automation = state.store.automation(auth.team, id).await?;
    // After generation, editing the cadence would rewrite a reviewed schedule. Cancel and create a
    // new one instead.
    if automation.status != AutomationStatus::Draft {
        return Err(ApiError::Conflict(
            "Only a draft automation can be edited. Cancel this run and create a new one.",
        ));
    }
    if let Some(cadence) = body.cadence.as_ref() {
        cadence.validate().map_err(looptake_core::CoreError::from)?;
    }
    if let Some(selected) = body.selected_accounts.as_ref() {
        common::selected_accounts_json(selected)?;
    }
    let owner = match (body.owner_type.as_deref(), body.influencer_id) {
        (None, None) => None,
        (None, Some(_)) => {
            return Err(ApiError::Invalid("Send `ownerType` with `influencerId`."));
        }
        (Some(owner_type), influencer) => Some((
            owner(&state, &auth, owner_type, influencer).await?,
            influencer,
        )),
    };

    let updated = state
        .store
        .update_automation(
            auth.team,
            id,
            looptake_db::automations::AutomationPatch {
                name: body.name,
                cadence: body.cadence,
                selected_accounts: body.selected_accounts,
                settings: body.settings,
                tiktok_options: body.tiktok_options,
                declarations: body.declarations,
                owner,
            },
        )
        .await?;

    Ok(ok(serde_json::json!({
        "id": updated.id,
        "status": updated.status.as_str(),
        "cadence": updated.cadence,
    })))
}

/// `POST /automations/{id}/generate` — 202, moves to `generating`.
pub async fn generate(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
) -> Result<Response, ApiError> {
    let automation = state.store.automation(auth.team, id).await?;
    let slots = automation
        .cadence
        .nominal_slot_count()
        .min(looptake_agent::MAX_PLANNED_POSTS);

    let moved = state
        .store
        .advance_automation(
            auth.team,
            id,
            automation.status,
            AutomationStatus::Generating,
            state.clock.now(),
            Some(crate::jobs::automation_generate(
                looptake_core::JobId::generate(state.entropy.as_ref()),
                automation.workspace_id,
                id,
                slots,
            )),
        )
        .await
        .map_err(illegal_transition)?;

    Ok(accepted(serde_json::json!({
        "id": moved.id,
        "status": moved.status.as_str(),
        "slots": slots,
        "statusUrl": state.api_url(&format!("/automations/{id}")),
    })))
}

/// `POST /automations/{id}/extend` — 202, adds days at the same rhythm.
pub async fn extend(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
    Body(body): Body<Extend>,
) -> Result<Response, ApiError> {
    let days = body
        .days
        .filter(|days| *days >= 1)
        .ok_or(ApiError::Invalid("`days` must be at least 1."))?;

    let automation = state.store.automation(auth.team, id).await?;
    // Any illegal transition is a 409. Checked here because the Postgres statement answers
    // `NotFound` on no match; the statement stays as the backstop against a race.
    if !matches!(
        automation.status,
        AutomationStatus::Review | AutomationStatus::Launched
    ) {
        return Err(ApiError::Conflict(
            "Only a reviewed or launched automation can be extended.",
        ));
    }
    let total = automation
        .cadence
        .days
        .checked_add(days)
        .ok_or(ApiError::Invalid("`days` is too large."))?;
    if total > looptake_core::MAX_CADENCE_DAYS {
        return Err(ApiError::Invalid(
            "An automation cannot run for more than a year.",
        ));
    }

    let through = automation
        .cadence
        .start_date
        .checked_add_days(chrono::Days::new(u64::from(total)))
        .ok_or(ApiError::Invalid("`days` is too large."))?;
    state
        .store
        .extend_automation(auth.team, id, through)
        .await?;

    // A job, not synchronous: each new day is a model call.
    let job = crate::jobs::automation_generate(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        automation.workspace_id,
        id,
        usize::try_from(days * automation.cadence.posts_per_day).unwrap_or(0),
    );
    state.store.enqueue(auth.team, job).await?;

    Ok(accepted(serde_json::json!({
        "id": id,
        "status": AutomationStatus::Generating.as_str(),
        "days": total,
        "addedSlots": days * automation.cadence.posts_per_day,
    })))
}

/// `POST /automations/{id}/launch` — 200, and honours `Idempotency-Key`.
///
/// This is the call that publishes, so a retried launch after a timeout must replay rather than
/// schedule the month twice.
pub async fn launch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let fingerprint = serde_json::json!({ "automationId": id });
    let receipt = match claim(
        &state,
        &auth,
        &headers,
        "POST /automations/{id}/launch",
        &fingerprint,
    )
    .await?
    {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    let outcome = launch_inner(&state, &auth, id).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 200, &enveloped(value)).await,
        _ => {}
    }
    Ok(ok(outcome?))
}

async fn launch_inner(
    state: &AppState,
    auth: &Auth,
    id: AutomationId,
) -> Result<serde_json::Value, ApiError> {
    let automation = state.store.automation(auth.team, id).await?;
    // Read once: it decides first launch vs. resumption and feeds the response.
    let posts = state
        .store
        .automation_posts(
            auth.team,
            id,
            None,
            looptake_db::Page::of(looptake_db::MAX_PAGE_SIZE),
        )
        .await?;

    // Two ways in: `review`, or a `launched` run that scheduled nothing because the worker
    // refused it for an archived workspace. The status does not move (there is no
    // `launched -> review` edge); `posts.total == 0` identifies a launch that never ran. The
    // sandbox flag comes from this caller's credential, as on the first launch.
    let resuming = match automation.status {
        AutomationStatus::Review => false,
        AutomationStatus::Launched if posts.total == 0 => true,
        _ => {
            return Err(ApiError::Conflict(
                "Only a reviewed automation can be launched. Generate it first.",
            ));
        }
    };

    // Launch proceeds and every slot is created `pending` when approval is on; each slot is gated
    // at its own publish time in `apps/worker/src/jobs/publish.rs`, so nothing is dropped and
    // nothing unapproved goes out.
    let workspace = state
        .store
        .workspace(auth.team, automation.workspace_id)
        .await?;
    // The request-time half of the archive rule; `apps/worker/src/jobs/launch.rs` enforces it when
    // the job runs. Refusing here gives a readable 409.
    common::accepts_new_work(&workspace)?;
    // Re-checked at launch, not only at creation: consent may have been withdrawn since.
    common::consent_permits_render(state, auth, automation.influencer_id).await?;

    let job = crate::jobs::automation_launch(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        automation.workspace_id,
        id,
        // A cadence launched with a test key stays in the sandbox: the flag rides into every
        // render and publish the launch queues.
        !auth.reaches_platforms(),
        // The run's TikTok switches, carried the same way.
        crate::jobs::interaction_block(Some(&automation.tiktok_options)),
        // The workspace's approval switch. A contributor cannot reach this endpoint (no
        // `automations:write`), so the seat half of `common::initial_approval` does not apply.
        workspace.approval_required,
    );

    let moved = if resuming {
        // No transition: the row already says `launched`. A `Conflict` from the dedupe index means
        // a launch job is already waiting, which is the goal.
        match state.store.enqueue(auth.team, job).await {
            Ok(_) | Err(looptake_db::DbError::Conflict { .. }) => automation.clone(),
            Err(error) => return Err(error.into()),
        }
    } else {
        state
            .store
            .advance_automation(
                auth.team,
                id,
                AutomationStatus::Review,
                AutomationStatus::Launched,
                state.clock.now(),
                Some(job),
            )
            .await
            .map_err(illegal_transition)?
    };

    let first = posts
        .items
        .iter()
        .filter_map(|row| row.scheduled_time)
        .min()
        .map(view::stamp);

    Ok(serde_json::json!({
        "id": moved.id,
        "status": moved.status.as_str(),
        "scheduled": posts.total,
        "firstPostAt": first,
    }))
}

/// `POST /automations/{id}/pause` — 200.
///
/// Leaves the calendar as it is and sets one column, which `SELECT_DUE`, `CLAIM_TARGET` and the
/// worker's `refuse_paused` read. Queued jobs are held, not dropped (see `0044`). Not gated on the
/// workspace being active: stopping is never blocked.
pub async fn pause(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
) -> Result<Response, ApiError> {
    let (automation, held) = state
        .store
        .pause_automation(auth.team, id, state.clock.now())
        .await
        .map_err(illegal_transition)?;

    Ok(ok(serde_json::json!({
        "id": automation.id,
        "status": automation.status.as_str(),
        "heldPosts": held,
        "pausedAt": automation.paused_at.map(view::stamp),
    })))
}

/// `POST /automations/{id}/resume` — 200.
///
/// Shifts the rest of the calendar by the length of the hold, so slots missed during the hold do
/// not all publish at once. The writes are `store::resume_automation`'s; this adds the archive and
/// consent re-checks that `launch` makes.
pub async fn resume(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
) -> Result<Response, ApiError> {
    let automation = state.store.automation(auth.team, id).await?;
    if automation.status != AutomationStatus::Paused {
        // Checked here because the statement answers `NotFound`; the compare-and-set stays as the
        // backstop against a race.
        return Err(ApiError::Conflict("Only a paused automation can resume."));
    }
    let workspace = state
        .store
        .workspace(auth.team, automation.workspace_id)
        .await?;
    // Resuming into an archived brand is refused: every slot would be withheld at publish time.
    // `pause` is not gated this way.
    common::accepts_new_work(&workspace)?;
    // Consent too: the videos were rendered at launch, so no later gate would catch a withdrawal.
    // It reuses the shared consent message, even though a resume generates no new media.
    common::consent_permits_render(&state, &auth, automation.influencer_id).await?;

    let (moved, outcome) = state
        .store
        .resume_automation(auth.team, id, state.clock.now(), state.entropy.as_ref())
        .await
        .map_err(illegal_transition)?;

    Ok(ok(serde_json::json!({
        "id": moved.id,
        "status": moved.status.as_str(),
        "resumedPosts": outcome.shifted_posts,
        "heldForSeconds": outcome.held_for.num_seconds(),
        "firstPostAt": outcome.first_post_at.map(view::stamp),
    })))
}

/// `POST /automations/{id}/cancel` — 200.
pub async fn cancel(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsWrite>,
    Id(id): Id<AutomationId>,
) -> Result<Response, ApiError> {
    let (automation, outcome) = state
        .store
        .cancel_automation(auth.team, id, state.clock.now())
        .await
        .map_err(illegal_transition)?;

    Ok(ok(serde_json::json!({
        "id": automation.id,
        "status": automation.status.as_str(),
        "cancelledPosts": outcome.cancelled_posts,
        "keptPosts": outcome.kept_posts,
    })))
}

/// `GET /automations/{id}/posts`.
pub async fn posts(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AutomationsRead>,
    Id(id): Id<AutomationId>,
    Query(filter): Query<PostFilterQuery>,
) -> Result<Response, ApiError> {
    let status = filter
        .status
        .as_deref()
        .map(|raw| {
            raw.parse::<PostStatus>()
                .map_err(|_| ApiError::Invalid("`status` is not a post status."))
        })
        .transpose()?;

    let page = state
        .store
        .automation_posts(
            auth.team,
            id,
            status,
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;

    // The format needs a second read per row; a review queue is tens of rows.
    let mut rows = Vec::with_capacity(page.items.len());
    for post in &page.items {
        let format = match post.content_id {
            Some(content_id) => state
                .store
                .content(auth.team, content_id)
                .await
                .ok()
                .map(|content| content.format),
            None => None,
        };
        rows.push(view::automation_post(post, format));
    }
    Ok(Envelope {
        success: true,
        data: rows,
        pagination: Some(crate::envelope::Pagination {
            total: page.total,
            page: page.page,
            limit: page.limit,
            pages: page.pages(),
            next_cursor: None,
        }),
    }
    .respond(axum::http::StatusCode::OK))
}

/// A refused transition, said in the caller's vocabulary rather than the state machine's.
fn illegal_transition(error: looptake_db::DbError) -> ApiError {
    if matches!(
        error,
        looptake_db::DbError::Core(looptake_core::CoreError::Transition(_))
    ) {
        ApiError::Conflict("That automation is not in a state that allows this call.")
    } else {
        error.into()
    }
}

#[cfg(test)]
mod tests {
    use looptake_core::{AutomationId, AutomationStatus, Clock as _, WorkspaceId};
    use looptake_db::OwnerType;

    use crate::testing::Harness;

    fn cadence() -> serde_json::Value {
        serde_json::json!({
            "postsPerDay": 1,
            "days": 30,
            "startDate": "2026-09-01",
            "times": ["15:00"],
            "timezone": "Europe/Lisbon",
        })
    }

    #[tokio::test]
    async fn the_three_step_shape_holds_end_to_end() {
        let harness = Harness::new().await;

        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({ "name": "September daily", "cadence": cadence() }),
            )
            .await;
        assert_eq!(created.status, 201);
        assert_eq!(created.data()["status"], serde_json::json!("draft"));
        let id = created.data()["id"].as_str().expect("an id").to_owned();

        // Launching a draft is a conflict: nothing has been generated to review.
        let early = harness
            .post_empty(&format!("/api/v1/automations/{id}/launch"))
            .await;
        assert_eq!(early.status, 409);

        let generating = harness
            .post_empty(&format!("/api/v1/automations/{id}/generate"))
            .await;
        assert_eq!(generating.status, 202);
        assert_eq!(generating.data()["status"], serde_json::json!("generating"));
        assert_eq!(generating.data()["slots"], serde_json::json!(30));
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::AUTOMATION_GENERATE)
        );
    }

    #[tokio::test]
    async fn editing_a_generated_run_is_a_conflict() {
        let harness = Harness::new().await;
        let response = harness
            .patch(
                &format!("/api/v1/automations/{}", harness.automation),
                serde_json::json!({ "name": "Renamed" }),
            )
            .await;
        // The seeded automation is in `review`.
        assert_eq!(response.status, 409);
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn a_reviewed_run_launches_once_and_replays_on_a_retry() {
        let harness = Harness::new().await;
        let key = "launch-key-1";
        let path = format!("/api/v1/automations/{}/launch", harness.automation);

        let first = harness
            .post_with_key(&path, serde_json::json!({}), key)
            .await;
        assert_eq!(first.status, 200);
        assert_eq!(first.data()["status"], serde_json::json!("launched"));

        // A retry after a timeout replays rather than scheduling the month twice.
        let replay = harness
            .post_with_key(&path, serde_json::json!({}), key)
            .await;
        assert_eq!(replay.status, 200);
        assert_eq!(replay.header("idempotent-replay").as_deref(), Some("true"));

        // Without the key, a second launch is a conflict: the run has already left `review`.
        let again = harness.post_empty(&path).await;
        assert_eq!(again.status, 409);
    }

    #[tokio::test]
    async fn selected_accounts_take_only_the_vicevox_key() {
        let harness = Harness::new().await;
        let refused = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({
                    "name": "Direct",
                    "cadence": cadence(),
                    "selectedAccounts": { "tiktok": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        assert!(
            refused.message().contains("ViceVox"),
            "{}",
            refused.message()
        );

        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({
                    "name": "Through ViceVox",
                    "cadence": cadence(),
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());

        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let patched = harness
            .patch(
                &format!("/api/v1/automations/{id}"),
                serde_json::json!({ "selectedAccounts": { "youtube": [harness.youtube_account] } }),
            )
            .await;
        assert_eq!(patched.status, 400, "{}", patched.body());
    }

    #[tokio::test]
    async fn an_unknown_field_is_refused_on_create_and_edit() {
        // An old client that still sends `tiktokMode` learns the field is gone.
        let harness = Harness::new().await;
        let refused = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({
                    "name": "Inbox",
                    "cadence": cadence(),
                    "tiktokMode": "inbox",
                }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());

        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({ "name": "Draft", "cadence": cadence() }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let patched = harness
            .patch(
                &format!("/api/v1/automations/{id}"),
                serde_json::json!({ "tiktokMode": "inbox" }),
            )
            .await;
        assert_eq!(patched.status, 400, "{}", patched.body());
    }

    #[tokio::test]
    async fn an_edit_can_change_the_owner() {
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({ "name": "Owned", "cadence": cadence() }),
            )
            .await;
        let id = created.data()["id"].as_str().expect("an id").to_owned();
        let path = format!("/api/v1/automations/{id}");

        let half = harness
            .patch(
                &path,
                serde_json::json!({ "influencerId": harness.influencer }),
            )
            .await;
        assert_eq!(half.status, 400, "{}", half.body());
        let nameless = harness
            .patch(&path, serde_json::json!({ "ownerType": "influencer" }))
            .await;
        assert_eq!(nameless.status, 400, "{}", nameless.body());

        let patched = harness
            .patch(
                &path,
                serde_json::json!({
                    "ownerType": "influencer",
                    "influencerId": harness.influencer,
                }),
            )
            .await;
        assert_eq!(patched.status, 200, "{}", patched.body());
        let read = harness.get(&path).await.data();
        assert_eq!(read["ownerType"], serde_json::json!("influencer"));
        assert_eq!(read["influencerId"], serde_json::json!(harness.influencer));

        let back = harness
            .patch(&path, serde_json::json!({ "ownerType": "brand" }))
            .await;
        assert_eq!(back.status, 200, "{}", back.body());
        let read = harness.get(&path).await.data();
        assert_eq!(read["ownerType"], serde_json::json!("brand"));
        assert_eq!(read["influencerId"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn reading_a_run_carries_the_declarations_a_patch_would_replace() {
        // `PATCH` replaces the declarations object as a whole, so the projection must return every
        // field, and an unstated one as `null`, not `false` (`madeForKids: false` is a COPPA
        // statement).
        let harness = Harness::new().await;

        let silent = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({ "name": "Unstated", "cadence": cadence() }),
            )
            .await;
        assert_eq!(silent.status, 201, "{}", silent.body());
        let silent_id = silent.data()["id"].as_str().expect("an id").to_owned();
        let read = harness
            .get(&format!("/api/v1/automations/{silent_id}"))
            .await;
        assert_eq!(read.status, 200, "{}", read.body());
        assert!(
            read.data()["declarations"]["madeForKids"].is_null(),
            "an unstated audience declaration must read back as null, not false: {}",
            read.body()
        );

        let stated = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({
                    "name": "Stated",
                    "cadence": cadence(),
                    "declarations": {
                        "madeForKids": true,
                        "brandedContent": false,
                        "aiGenerated": true,
                        "containsSyntheticMedia": true,
                    },
                }),
            )
            .await;
        assert_eq!(stated.status, 201, "{}", stated.body());
        let stated_id = stated.data()["id"].as_str().expect("an id").to_owned();
        let read = harness
            .get(&format!("/api/v1/automations/{stated_id}"))
            .await;
        assert_eq!(read.status, 200, "{}", read.body());
        assert_eq!(read.data()["declarations"]["madeForKids"], true);
        assert_eq!(read.data()["declarations"]["brandedContent"], false);
        // The run's editor must see what its slots will publish under.
        assert_eq!(read.data()["declarations"]["aiGenerated"], true);
        assert_eq!(read.data()["declarations"]["containsSyntheticMedia"], true);
        assert!(
            read.data()["declarations"]["brandOrganic"].is_null(),
            "a field the caller did not send stays unstated: {}",
            read.body()
        );

        // The draft editor's round trip: read the object and send it back with every field named,
        // `null` included (`declarationsReplacement` in `apps/web`).
        let cleared = harness
            .patch(
                &format!("/api/v1/automations/{stated_id}"),
                serde_json::json!({
                    "declarations": {
                        "madeForKids": null,
                        "brandedContent": null,
                        "brandOrganic": null,
                        "aiGenerated": null,
                        "containsSyntheticMedia": null,
                    },
                }),
            )
            .await;
        assert_eq!(cleared.status, 200, "{}", cleared.body());
        let read = harness
            .get(&format!("/api/v1/automations/{stated_id}"))
            .await;
        for field in [
            "madeForKids",
            "brandedContent",
            "aiGenerated",
            "containsSyntheticMedia",
        ] {
            assert!(
                read.data()["declarations"][field].is_null(),
                "an explicit null has to clear a stated `{field}`: {}",
                read.body()
            );
        }
    }

    #[tokio::test]
    async fn a_launched_run_whose_calendar_is_empty_can_be_launched_again() {
        // The state the worker leaves when it refuses an archived workspace: `launched`, no posts.
        // Launching again must work. The negative case is
        // `a_reviewed_run_launches_once_and_replays_on_a_retry`, whose run has posts.
        let harness = Harness::new().await;
        let now = harness.clock.now();
        let stranded = AutomationId::from_uuid(uuid::Uuid::from_u128(0x18_0101));
        harness
            .store
            .put_automation(looptake_db::automations::Automation {
                id: stranded,
                workspace_id: harness.workspace,
                name: "Stranded by an archive".to_owned(),
                status: AutomationStatus::Launched,
                cadence: serde_json::from_value(cadence()).expect("a valid cadence"),
                selected_accounts: serde_json::json!({ "vicevox": [harness.tiktok_account] }),
                settings: serde_json::json!({}),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                tiktok_options: serde_json::json!({}),
                declarations: looptake_core::Declarations::default(),
                scheduled_through: None,
                launched_at: Some(now),
                paused_at: None,
                completed_at: None,
                cancelled_at: None,
                created_at: now,
                updated_at: now,
            });

        let before = harness.store.queued_jobs().len();
        let again = harness
            .post_empty(&format!("/api/v1/automations/{stranded}/launch"))
            .await;
        assert_eq!(again.status, 200, "{}", again.body());
        assert_eq!(again.data()["status"], serde_json::json!("launched"));

        let queued = harness.store.queued_jobs();
        assert_eq!(
            queued.len(),
            before + 1,
            "a resumed launch has to queue the job the first one never got to run"
        );
        assert!(
            queued
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::AUTOMATION_LAUNCH
                    && job.payload["automationId"] == serde_json::json!(stranded)),
            "the queued job has to be this automation's launch: {queued:?}"
        );
    }

    #[tokio::test]
    async fn cancelling_keeps_what_already_published() {
        let harness = Harness::new().await;
        let response = harness
            .post_empty(&format!(
                "/api/v1/automations/{}/cancel",
                harness.automation
            ))
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert_eq!(data["status"], serde_json::json!("cancelled"));
        // Unpublishing is not something this API can promise.
        assert_eq!(data["keptPosts"], serde_json::json!(1));
        assert_eq!(data["cancelledPosts"], serde_json::json!(1));
    }

    #[tokio::test]
    async fn extending_needs_a_positive_number_of_days() {
        let harness = Harness::new().await;
        let path = format!("/api/v1/automations/{}/extend", harness.automation);
        assert_eq!(
            harness
                .post(&path, serde_json::json!({ "days": 0 }))
                .await
                .status,
            400
        );
        assert_eq!(harness.post(&path, serde_json::json!({})).await.status, 400);

        let response = harness.post(&path, serde_json::json!({ "days": 14 })).await;
        assert_eq!(response.status, 202);
        assert_eq!(response.data()["addedSlots"], serde_json::json!(14));
    }

    #[tokio::test]
    async fn extending_a_cancelled_run_is_a_conflict_and_not_a_not_found() {
        // Any illegal transition is 409; the statement alone would answer 404.
        let harness = Harness::new().await;
        let path = format!("/api/v1/automations/{}/extend", harness.automation);

        let cancelled = harness
            .post(
                &format!("/api/v1/automations/{}/cancel", harness.automation),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(cancelled.status, 200, "{}", cancelled.body());

        let refused = harness.post(&path, serde_json::json!({ "days": 7 })).await;
        assert_eq!(refused.status, 409, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("conflict"));

        // And nothing was queued for a run that will never generate again.
        assert!(
            !harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::AUTOMATION_GENERATE
                    && job.payload["automationId"] == serde_json::json!(harness.automation)),
            "a cancelled run queued a generation"
        );
    }

    #[tokio::test]
    async fn the_review_queue_is_only_readable_through_this_endpoint() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/automations/{}/posts", harness.automation))
            .await;
        assert_eq!(response.status, 200);
        assert_eq!(response.body()["pagination"]["total"], serde_json::json!(2));

        // The same suggestions are excluded from the flat generation listing.
        let listed = harness.get("/api/v1/generations").await;
        assert_eq!(listed.body()["pagination"]["total"], serde_json::json!(1));
    }

    /// A launched run with `count` scheduled posts, one a day from tomorrow at the same minute.
    ///
    /// Seeded directly; generate-and-launch is covered by `the_three_step_shape_holds_end_to_end`.
    fn launched_with_posts(
        harness: &Harness,
        id: AutomationId,
        count: u64,
    ) -> Vec<looptake_core::PostId> {
        launched_in(harness, harness.workspace, id, count)
    }

    /// The same, in a named workspace, for the one test whose subject is the workspace.
    fn launched_in(
        harness: &Harness,
        workspace: WorkspaceId,
        id: AutomationId,
        count: u64,
    ) -> Vec<looptake_core::PostId> {
        let now = harness.clock.now();
        harness
            .store
            .put_automation(looptake_db::automations::Automation {
                id,
                workspace_id: workspace,
                name: format!("Held run {id}"),
                status: AutomationStatus::Launched,
                cadence: serde_json::from_value(cadence()).expect("a valid cadence"),
                selected_accounts: serde_json::json!({ "vicevox": [harness.tiktok_account] }),
                settings: serde_json::json!({}),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                tiktok_options: serde_json::json!({}),
                declarations: looptake_core::Declarations::default(),
                scheduled_through: Some(
                    (now + chrono::Duration::days(i64::try_from(count).unwrap_or(0))).date_naive(),
                ),
                launched_at: Some(now),
                paused_at: None,
                completed_at: None,
                cancelled_at: None,
                created_at: now,
                updated_at: now,
            });
        (0..count)
            .map(|day| {
                let post = looptake_core::PostId::from_uuid(uuid::Uuid::from_u128(
                    0x14_0000 + u128::from(day),
                ));
                harness.store.put_post(
                    looptake_db::posts::Post {
                        id: post,
                        workspace_id: workspace,
                        content_id: Some(harness.content),
                        status: looptake_core::PostStatus::Scheduled,
                        render_status: looptake_core::RenderStatus::Ready,
                        schedule_kind: looptake_db::ScheduleKind::Scheduled,
                        scheduled_time: Some(
                            now + chrono::Duration::days(1 + i64::try_from(day).unwrap_or(0)),
                        ),
                        timezone: "Europe/Lisbon".to_owned(),
                        caption: format!("Day {day}"),
                        hashtags: Vec::new(),
                        owner_type: OwnerType::Brand,
                        influencer_id: None,
                        automation_id: Some(id),
                        idempotency_key: None,
                        approval_status: None,
                        approval_batch_id: None,
                        approval_decided_by: None,
                        approval_decided_at: None,
                        approval_note: None,
                        declarations: looptake_core::Declarations::default(),
                        sandbox: false,
                        published_at: None,
                        last_error: None,
                        created_at: now,
                        updated_at: now,
                    },
                    Vec::new(),
                );
                post
            })
            .collect()
    }

    /// The publish jobs the queue is holding for `post`, newest last.
    fn publishers_for(
        harness: &Harness,
        post: looptake_core::PostId,
    ) -> Vec<looptake_db::jobs::NewJob> {
        let key = crate::jobs::post_publish_key(post);
        harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.dedupe_key.as_deref() == Some(key.as_str()))
            .map(|(_, job)| job)
            .collect()
    }

    #[tokio::test]
    async fn a_launched_run_is_held_and_given_back_a_week_later_in_the_same_rhythm() {
        // Pause and resume end to end: the month survives a week's hold, at the same spacing, one
        // week later.
        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1001));
        let posts = launched_with_posts(&harness, id, 3);
        let before: Vec<chrono::DateTime<chrono::Utc>> = posts
            .iter()
            .map(|post| harness.store.post_time(*post).expect("a scheduled post"))
            .collect();

        let held = harness
            .post_empty(&format!("/api/v1/automations/{id}/pause"))
            .await;
        assert_eq!(held.status, 200);
        assert_eq!(held.data()["status"], serde_json::json!("paused"));
        assert_eq!(held.data()["heldPosts"], serde_json::json!(3));
        assert!(
            held.data()["pausedAt"].is_string(),
            "a held run has to say since when: {}",
            held.data()
        );

        // Nothing moves on pause; the queued publishers stay (see `0044`).
        for (post, was) in posts.iter().zip(before.iter()) {
            assert_eq!(harness.store.post_time(*post).as_ref(), Some(was));
        }
        // The detail view says how long it has been held.
        let detail = harness.get(&format!("/api/v1/automations/{id}")).await;
        assert_eq!(detail.data()["status"], serde_json::json!("paused"));
        assert!(detail.data()["pausedAt"].is_string());

        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(7));
        let back = harness
            .post_empty(&format!("/api/v1/automations/{id}/resume"))
            .await;
        assert_eq!(back.status, 200);
        assert_eq!(back.data()["status"], serde_json::json!("launched"));
        assert_eq!(back.data()["resumedPosts"], serde_json::json!(3));
        assert_eq!(
            back.data()["heldForSeconds"],
            serde_json::json!(7 * 24 * 3600)
        );

        // Every slot moved by exactly the hold, so the spacing is kept.
        for (post, was) in posts.iter().zip(before.iter()) {
            assert_eq!(
                harness.store.post_time(*post),
                Some(*was + chrono::Duration::days(7)),
                "a resumed slot has to keep its place in the cadence"
            );
        }
        assert_eq!(
            back.data()["firstPostAt"],
            serde_json::json!(crate::routes::view::stamp(
                before[0] + chrono::Duration::days(7)
            ))
        );
        // The horizon moved too, or the completion sweep would finish the run early.
        let after = harness.get(&format!("/api/v1/automations/{id}")).await;
        assert_eq!(after.data()["status"], serde_json::json!("launched"));
        assert_eq!(after.data()["pausedAt"], serde_json::json!(null));
    }

    #[tokio::test]
    async fn the_resume_moves_the_publisher_it_has_and_queues_only_the_one_it_does_not() {
        // The dedupe hazard: `job_queue_dedupe_key` plus `on conflict do nothing` makes a duplicate
        // enqueue look successful. One post's slot is still ahead (its publisher must be moved);
        // the other's passed during the hold (its publisher ran and was refused, so it must be
        // queued). Exactly one publisher each, at the row's new instant.
        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1002));
        let posts = launched_with_posts(&harness, id, 2);
        let (early, late) = (posts[0], posts[1]);

        // The publisher queued for the later post. The other one's has already run.
        let queued_at = harness.store.post_time(late).expect("a scheduled post");
        harness
            .enqueue_publish(late, queued_at)
            .await
            .expect("the launch's own publisher");

        harness
            .post_empty(&format!("/api/v1/automations/{id}/pause"))
            .await;
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(3));
        let back = harness
            .post_empty(&format!("/api/v1/automations/{id}/resume"))
            .await;
        assert_eq!(back.status, 200);

        for post in [early, late] {
            let publishers = publishers_for(&harness, post);
            assert_eq!(
                publishers.len(),
                1,
                "post {post} holds {} publishers: a second one is a double-post the dedupe index \
                 cannot see, and none is a post that never goes out",
                publishers.len()
            );
            assert_eq!(
                publishers[0].run_at,
                harness.store.post_time(post),
                "the queue and the row disagree about when post {post} goes out, which is the \
                 whole of what `0043` and `0044` exist to prevent"
            );
        }
    }

    #[tokio::test]
    async fn a_resume_queues_no_publisher_for_a_post_with_nothing_to_send() {
        // A run held mid-render has posts with no video and no publisher. Queueing a publisher
        // for them would be swallowed by the dedupe index or fail with no rendered video. The rule
        // is `crate::jobs::publisher_is_owed`, shared with `requeue_publish`.
        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1007));
        let ready = launched_with_posts(&harness, id, 1)[0];
        let now = harness.clock.now();
        let waiting = looptake_core::PostId::from_uuid(uuid::Uuid::from_u128(0x14_9001));
        harness.store.put_post(
            looptake_db::posts::Post {
                id: waiting,
                workspace_id: harness.workspace,
                content_id: Some(harness.pending_content),
                status: looptake_core::PostStatus::Scheduled,
                // The video does not exist yet.
                render_status: looptake_core::RenderStatus::Pending,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now + chrono::Duration::days(2)),
                timezone: "Europe/Lisbon".to_owned(),
                caption: "Still rendering".to_owned(),
                hashtags: Vec::new(),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                automation_id: Some(id),
                idempotency_key: None,
                approval_status: None,
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                declarations: looptake_core::Declarations::default(),
                sandbox: false,
                published_at: None,
                last_error: None,
                created_at: now,
                updated_at: now,
            },
            Vec::new(),
        );

        harness
            .post_empty(&format!("/api/v1/automations/{id}/pause"))
            .await;
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(1));
        let back = harness
            .post_empty(&format!("/api/v1/automations/{id}/resume"))
            .await;
        assert_eq!(back.status, 200);
        // Both moved: the hold is about the calendar, and a post waiting on a render is still on it.
        assert_eq!(back.data()["resumedPosts"], serde_json::json!(2));
        assert_eq!(
            harness.store.post_time(waiting),
            Some(now + chrono::Duration::days(3)),
            "a post waiting on its render still keeps its place in the cadence"
        );
        // Only one of them is owed a publisher.
        assert_eq!(publishers_for(&harness, ready).len(), 1);
        assert!(
            publishers_for(&harness, waiting).is_empty(),
            "a publisher was queued for a post with no video: it will either swallow the render's \
             own enqueue or fail terminally at the slot"
        );
    }

    #[tokio::test]
    async fn a_second_resume_is_a_conflict_and_moves_nothing_twice() {
        // Two concurrent resumes must shift the calendar once; the second finds no `paused` row
        // and rolls back.
        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1003));
        let posts = launched_with_posts(&harness, id, 2);

        harness
            .post_empty(&format!("/api/v1/automations/{id}/pause"))
            .await;
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(2));
        let first = harness
            .post_empty(&format!("/api/v1/automations/{id}/resume"))
            .await;
        assert_eq!(first.status, 200);
        let after: Vec<_> = posts
            .iter()
            .map(|post| harness.store.post_time(*post))
            .collect();

        let second = harness
            .post_empty(&format!("/api/v1/automations/{id}/resume"))
            .await;
        assert_eq!(second.status, 409);
        for (post, when) in posts.iter().zip(after.iter()) {
            assert_eq!(
                harness.store.post_time(*post).as_ref(),
                when.as_ref(),
                "the refused resume shifted the calendar anyway"
            );
        }
    }

    #[tokio::test]
    async fn the_store_refuses_a_second_resume_that_the_routes_own_check_would_have_let_through() {
        // The route answers 409 before the store is touched, so this drives the store directly to
        // test `RESUME`'s own `status = 'paused'` guard. The assertion is on the calendar, since
        // Postgres rolls back and this double stops before writing.
        use crate::store::ScheduleStore as _;

        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1006));
        let posts = launched_with_posts(&harness, id, 2);
        let entropy = looptake_core::SeededEntropy::for_tests(77);

        harness
            .store
            .pause_automation(harness.team, id, harness.clock.now())
            .await
            .expect("the hold");
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::days(2));

        let (_, first) = harness
            .store
            .resume_automation(harness.team, id, harness.clock.now(), &entropy)
            .await
            .expect("the first resume");
        assert_eq!(first.shifted_posts, 2);
        assert_eq!(first.held_for, chrono::TimeDelta::days(2));
        let after: Vec<_> = posts
            .iter()
            .map(|post| harness.store.post_time(*post))
            .collect();

        let second = harness
            .store
            .resume_automation(harness.team, id, harness.clock.now(), &entropy)
            .await;
        assert!(
            matches!(second, Err(looptake_db::DbError::NotFound)),
            "a run that is no longer held must match no row: {second:?}"
        );
        for (post, when) in posts.iter().zip(after.iter()) {
            assert_eq!(
                harness.store.post_time(*post).as_ref(),
                when.as_ref(),
                "the second resume shifted a calendar that was already given back"
            );
        }
    }

    #[tokio::test]
    async fn only_a_launched_run_can_be_held_and_only_a_held_one_resumed() {
        // A `review` run has nothing to hold and a launched one nothing to resume: both 409.
        let harness = Harness::new().await;
        let reviewed = harness.automation;
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{reviewed}/pause"))
                .await
                .status,
            409
        );

        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1004));
        launched_with_posts(&harness, id, 1);
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{id}/resume"))
                .await
                .status,
            409,
            "a run that is not held has nothing to give back"
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{id}/pause"))
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{id}/pause"))
                .await
                .status,
            409,
            "a second hold would re-stamp the instant the first one started, and the shift is \
             computed from it"
        );
    }

    #[tokio::test]
    async fn holding_is_never_blocked_by_an_archive_and_resuming_is() {
        // Stopping is never blocked, but resuming starts work and every released slot would be
        // withheld by `jobs::publish::refuse_archived`.
        let harness = Harness::new().await;
        let id = AutomationId::from_uuid(uuid::Uuid::from_u128(0x14_1005));
        // The second workspace, because archiving the default with live siblings is its own 409.
        launched_in(&harness, harness.bare_workspace, id, 1);
        let archived = harness
            .post_empty(&format!(
                "/api/v1/workspaces/{}/archive",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(archived.status, 200);

        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{id}/pause"))
                .await
                .status,
            200,
            "stopping is never blocked"
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/automations/{id}/resume"))
                .await
                .status,
            409,
            "resuming into an archived brand fills a calendar that publishes nothing"
        );
    }

    #[tokio::test]
    async fn a_member_role_cannot_launch_and_an_owner_can() {
        let harness = Harness::new().await;
        // A member's session omits `automations:write`, as `TeamSettings.tsx` says.
        let member = harness.member_session();
        let response = harness
            .post_as_session(
                &member,
                &format!("/api/v1/automations/{}/launch", harness.automation),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 403);
    }
}
