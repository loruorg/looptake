//! `/generations` — suggestions, the thing every other endpoint is downstream of.
//!
//! `POST /generations` is synchronous: the response carries the finished suggestions. Generating
//! uses little of the plan, so a tight rate limit is the main bound on model spend.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{ContentId, GenerationId, GenerationStatus, WorkspaceId};
use looptake_db::quotas::QuotaMetric;

use crate::envelope::{Envelope, created, ok, paged};
use crate::error::ApiError;
use crate::extract::{Body, Id, Paid, Query, Scoped};
use crate::ports::{SuggestBrief, VariantBrief};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;

/// The published bounds on a batch, matching `looptake_agent::MAX_BATCH`.
const MIN_COUNT: usize = 1;
const MAX_COUNT: usize = 10;
/// The published bounds on a variant set.
const MIN_VARIANTS: usize = 2;
const MAX_VARIANTS: usize = 5;
/// The longest steer a caller may send. Long enough for a paragraph about a launch.
const MAX_PROMPT: usize = 2_000;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub count: Option<usize>,
    pub format: Option<String>,
    pub prompt: Option<String>,
    pub influencer_id: Option<looptake_core::InfluencerId>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub status: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    // Not flattened: `serde_urlencoded` cannot deserialise a flattened struct, and a flattened
    // field silently fails the whole query.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variants {
    pub count: Option<usize>,
}

/// `POST /generations` — 201 with the finished batch.
pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let count = body.count.unwrap_or(3);
    if !(MIN_COUNT..=MAX_COUNT).contains(&count) {
        return Err(ApiError::Invalid("`count` must be between 1 and 10."));
    }
    let format = common::format(body.format.as_deref())?;
    if let Some(prompt) = body.prompt.as_deref()
        && prompt.chars().count() > MAX_PROMPT
    {
        return Err(ApiError::Invalid("`prompt` is too long."));
    }

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let stored = state.store.brand_context(auth.team, workspace.id).await?;
    // Without a brand profile the prompt is the brief. Without either there is nothing to write
    // from.
    let prompt_only = match (&stored, body.prompt.as_deref().map(str::trim)) {
        (Some(_), _) => None,
        (None, Some(prompt)) if !prompt.is_empty() => Some(prompt.to_owned()),
        (None, _) => {
            return Err(ApiError::Conflict(
                "This workspace has no brand context yet. Send a `prompt` or run POST /brand/analyze first.",
            ));
        }
    };

    // The writer is a language model, billed at its receipt: nothing to pay with is a 402 before
    // any quota moves.
    common::require_usage(&state, auth.team).await?;

    // `count` units are taken before the model call, so concurrent batches cannot all pass the
    // check.
    let ticket = common::consume(
        &state,
        auth.team,
        QuotaMetric::Generations,
        u32::try_from(count).unwrap_or(u32::MAX),
        // Generating is unlimited on every plan; this counter only makes a runaway script
        // visible. See `QuotaMetric::ceiling`, which `GET /me` also publishes.
        QuotaMetric::Generations.ceiling(&looptake_core::LIMITS),
        "The team's monthly generation limit has been reached.",
    )
    .await?;

    // One `Result`, so any failure after the take above (most likely the model call) reaches the
    // settle below and no unit is spent on a batch that does not exist.
    let produced = async {
        let brand = match (&stored, &prompt_only) {
            (Some(stored), _) => stored.context.clone(),
            (None, Some(prompt)) => {
                let brand = state.suggester.prompt_brand(prompt, workspace.id).await?;
                common::record_language_model(
                    &state,
                    auth.team,
                    "generations.brand",
                    brand.receipt_usd,
                    brand.calls,
                )
                .await;
                brand.value
            }
            (None, None) => {
                return Err(ApiError::Conflict(
                    "This workspace has no brand context yet.",
                ));
            }
        };
        let suggestions = state
            .suggester
            .suggest(SuggestBrief {
                count,
                format,
                brand: &brand,
                prompt: body.prompt.as_deref(),
                // Every platform: no target is chosen yet, so the tightest caption limits apply.
                platforms: &[],
            })
            .await?;
        common::record_language_model(
            &state,
            auth.team,
            "generations",
            suggestions.receipt_usd,
            suggestions.calls,
        )
        .await;

        let batch: Vec<_> = suggestions
            .value
            .iter()
            .map(|suggestion| looptake_db::generations::NewGeneration {
                id: GenerationId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                format: suggestion.format,
                caption: suggestion.caption.clone(),
                post_caption: suggestion.post_caption.clone(),
                hashtags: suggestion.hashtags.clone(),
                why: Some(suggestion.why.clone()),
                angle: Some(suggestion.angle.clone()),
                deck: Some(suggestion.deck.clone()),
                automation_id: None,
                influencer_id: body.influencer_id,
                remix_source_id: None,
                score: Some(i32::from(suggestion.total_score())),
                // Stored, not recomputed at accept: the model half of the gate cannot be re-run
                // from a row.
                review: Some(suggestion.review.clone()),
            })
            .collect();

        state
            .store
            .create_generations(auth.team, batch)
            .await
            .map_err(ApiError::from)
    }
    .await;
    let rows = common::settle(ticket, &state, auth.team, produced).await?;

    Ok(created(
        rows.iter()
            .map(view::generation_created)
            .collect::<Vec<_>>(),
    ))
}

/// `GET /generations` — automation-owned suggestions are excluded by the store.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let status = filter
        .status
        .as_deref()
        .map(|raw| {
            raw.parse::<GenerationStatus>().map_err(|_| {
                ApiError::Invalid("`status` must be pending, accepted, scheduled or discarded.")
            })
        })
        .transpose()?;
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let page = state
        .store
        .generations(
            auth.team,
            workspace.id,
            status,
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;
    Ok(Envelope::respond(
        paged(page, |row| view::generation_row(&row)),
        axum::http::StatusCode::OK,
    ))
}

/// `GET /generations/{id}` — adds the rationale and the deck.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<GenerationId>,
) -> Result<Response, ApiError> {
    let row = state.store.generation(auth.team, id).await?;
    Ok(ok(view::generation_detail(&row)))
}

/// `POST /generations/{id}/accept` — 201 with the content id.
pub async fn accept(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<GenerationId>,
) -> Result<Response, ApiError> {
    let generation = state.store.generation(auth.team, id).await?;
    // Before the quota is taken, so an unacceptable suggestion costs nothing.
    common::accepted_or_withheld(&generation)?;

    // Accepting counts against the saved-post quota; generating did not. The format decides which
    // plan line (see `common::consume_saved_post`). Only the first accept counts: a repeat returns
    // the same content id.
    let ticket = if generation.content_id.is_some() {
        None
    } else {
        Some(
            common::consume_saved_post(
                &state,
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
        Some(ticket) => common::settle(ticket, &state, auth.team, accepted).await?,
        None => accepted?,
    };

    // A Turbo format renders from its deck with no AI spend, so the render can start now. A
    // Studio format's render is started by the studio endpoint that reserved its usage.
    if content.deck.is_some() && content.render_status == looptake_core::RenderStatus::Pending {
        let job = crate::jobs::content_render(
            looptake_core::JobId::generate(state.entropy.as_ref()),
            content.workspace_id,
            content.id,
            // Accepting is not scheduling: `POST /posts` queues its own render with the post.
            None,
            None,
            false,
            None,
        );
        let job = crate::jobs::with_limits(job);
        state.store.enqueue(auth.team, job).await?;
    }

    Ok(created(serde_json::json!({
        "contentId": content.id,
        "generationId": generation.id,
        "format": content.format.as_str(),
        "renderStatus": content.render_status.as_str(),
    })))
}

/// `POST /generations/{id}/variants` — 201 with one suggestion per arm.
pub async fn variants(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Id(id): Id<GenerationId>,
    Body(body): Body<Variants>,
) -> Result<Response, ApiError> {
    let count = body.count.unwrap_or(3);
    if !(MIN_VARIANTS..=MAX_VARIANTS).contains(&count) {
        return Err(ApiError::Invalid("`count` must be between 2 and 5."));
    }

    let source = state.store.generation(auth.team, id).await?;
    let deck = source.deck.clone().ok_or(ApiError::Conflict(
        "That suggestion has no deck, so there is no hook to rewrite.",
    ))?;
    let brand = state
        .store
        .brand_context(auth.team, source.workspace_id)
        .await?
        .ok_or(ApiError::Conflict(
            "This workspace has no brand context yet. Run POST /brand/analyze first.",
        ))?;

    common::require_usage(&state, auth.team).await?;
    let written = state
        .suggester
        .variants(VariantBrief {
            count,
            brand: &brand.context,
            format: source.format,
            caption: &source.caption,
            post_caption: &source.post_caption,
            hashtags: &source.hashtags,
            angle: source.angle.as_deref(),
            deck: &deck,
        })
        .await?;
    common::record_language_model(
        &state,
        auth.team,
        "generations.variants",
        written.receipt_usd,
        written.calls,
    )
    .await;

    let batch: Vec<_> = written
        .value
        .iter()
        .map(|variant| looptake_db::generations::NewGeneration {
            id: GenerationId::generate(state.entropy.as_ref()),
            workspace_id: source.workspace_id,
            format: source.format,
            caption: variant.caption.clone(),
            // Everything except the hook is carried over, so the test is an A/B on the hook alone.
            post_caption: source.post_caption.clone(),
            hashtags: source.hashtags.clone(),
            why: Some(variant.tests.clone()),
            angle: source.angle.clone(),
            deck: Some(variant.deck.clone()),
            automation_id: source.automation_id,
            influencer_id: source.influencer_id,
            remix_source_id: Some(source.id),
            score: Some(i32::from(variant.score.total)),
            review: Some(variant.review.clone()),
        })
        .collect();

    let rows = state.store.create_generations(auth.team, batch).await?;
    Ok(created(rows.iter().map(view::variant).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn a_batch_is_written_synchronously_and_stored() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 2, "format": "walloftext" }),
            )
            .await;
        assert_eq!(response.status, 201);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["format"], serde_json::json!("walloftext"));
        assert_eq!(rows[0]["status"], serde_json::json!("pending"));
        assert!(rows[0]["score"].is_number());
        // The list shape omits the deck; it is returned in full by the detail endpoint.
        assert!(rows[0].get("deck").is_none());

        let listed = harness.get("/api/v1/generations?status=pending").await;
        assert_eq!(
            listed.body()["pagination"]["total"],
            serde_json::json!(3),
            "two new suggestions plus the seeded one"
        );
    }

    /// A harness whose pipeline withholds everything it writes.
    async fn withholding() -> Harness {
        Harness::new().await.with_suggester(std::sync::Arc::new(
            crate::ports::FakeSuggester::withholding(looptake_core::SafetyRule::Impersonation),
        ))
    }

    #[tokio::test]
    async fn a_withheld_suggestion_is_returned_with_its_reason_rather_than_hidden() {
        // The gate does not shorten the batch: withheld suggestions are returned with a reason.
        let harness = withholding().await;
        let response = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 2, "format": "walloftext" }),
            )
            .await;
        assert_eq!(response.status, 201);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows.len(), 2, "the gate marks, it does not delete");
        assert_eq!(rows[0]["review"]["verdict"], serde_json::json!("withheld"));
        let finding = &rows[0]["review"]["findings"][0];
        assert_eq!(finding["rule"], serde_json::json!("impersonation"));
        assert!(finding["quote"].is_string(), "a block needs a phrase on it");

        // The detail shape carries the whole review.
        let id = rows[0]["id"].as_str().expect("an id");
        let detail = harness.get(&format!("/api/v1/generations/{id}")).await;
        assert_eq!(
            detail.data()["review"]["findings"][0]["detail"]
                .as_str()
                .map(str::is_empty),
            Some(false)
        );

        // The list shape carries the verdict alone.
        let listed = harness.get("/api/v1/generations?status=pending").await;
        let listed = listed.data();
        let row = listed
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == serde_json::json!(id)))
            .expect("the suggestion is in the queue");
        assert_eq!(row["reviewVerdict"], serde_json::json!("withheld"));
        assert!(row.get("review").is_none());
    }

    #[tokio::test]
    async fn a_withheld_suggestion_cannot_be_accepted_and_costs_no_quota_to_find_out() {
        let harness = withholding().await;
        let created = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 1, "format": "walloftext" }),
            )
            .await;
        let id = created.data()[0]["id"].as_str().expect("an id").to_owned();

        let accepted = harness
            .post_empty(&format!("/api/v1/generations/{id}/accept"))
            .await;
        assert_eq!(accepted.status, 409, "{:?}", accepted.body());
        let error = &accepted.body()["error"];
        assert_eq!(error["type"], serde_json::json!("conflict"));
        // The message names the rule and echoes none of the copy: the body is a function of the
        // error kind.
        let message = error["message"].as_str().unwrap_or_default();
        assert!(message.contains("brand-safety review"), "{message}");
        assert!(!message.contains("Hook number"), "{message}");

        // The other accept path refuses it too.
        let posted = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "suggestionId": id,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account.to_string()] },
                }),
            )
            .await;
        assert_eq!(posted.status, 409, "{:?}", posted.body());
    }

    #[tokio::test]
    async fn a_caller_that_never_ran_the_pre_flight_is_still_refused_where_the_accept_happens() {
        // The rule is on `generations::accept` itself, so a caller that skips the pre-check (such
        // as `schedule_post` in `apps/worker`) still cannot accept withheld copy.
        use crate::store::ContentStore as _;

        let harness = withholding().await;
        let created = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 1, "format": "walloftext" }),
            )
            .await;
        let id: looptake_core::GenerationId = created.data()[0]["id"]
            .as_str()
            .expect("an id")
            .parse()
            .expect("a generation id");

        let error = harness
            .store
            .accept_generation(
                harness.team,
                id,
                looptake_core::ContentId::from_uuid(uuid::Uuid::from_u128(0x9f0)),
            )
            .await
            .expect_err("the store refuses a withheld suggestion with no help from the route");
        assert!(
            matches!(
                error,
                looptake_db::DbError::Withheld {
                    rule: looptake_core::SafetyRule::Impersonation
                }
            ),
            "{error:?}"
        );

        // The caller gets the rule's own refusal, not a generic conflict.
        let rendered = crate::error::ApiError::from(error).render();
        assert_eq!(rendered.kind.status(), 409);
        assert_eq!(
            rendered.message,
            looptake_core::SafetyRule::Impersonation.refusal(),
            "a forgotten pre-flight must not degrade the message"
        );

        // Nothing was written on the way to being refused.
        let listed = harness.get("/api/v1/generations?status=accepted").await;
        assert_eq!(
            listed.body()["pagination"]["total"],
            serde_json::json!(0),
            "the refusal left no accepted row behind"
        );
    }

    #[tokio::test]
    async fn a_reviewed_suggestion_that_passed_accepts_as_before() {
        // The gate must not fire on ordinary copy.
        let harness = Harness::new().await;
        let created = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 1, "format": "walloftext" }),
            )
            .await;
        let row = &created.data()[0];
        assert_eq!(row["review"]["verdict"], serde_json::json!("pass"));
        let id = row["id"].as_str().expect("an id").to_owned();
        let accepted = harness
            .post_empty(&format!("/api/v1/generations/{id}/accept"))
            .await;
        assert_eq!(accepted.status, 201);
    }

    #[tokio::test]
    async fn a_count_outside_the_published_bounds_is_refused() {
        let harness = Harness::new().await;
        for count in [0, 11] {
            let response = harness
                .post("/api/v1/generations", serde_json::json!({ "count": count }))
                .await;
            assert_eq!(response.status, 400, "count {count}");
        }
    }

    #[tokio::test]
    async fn the_detail_shape_carries_the_deck_and_the_rationale() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/generations/{}", harness.generation))
            .await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert!(data["deck"]["slides"].is_array());
        assert!(data["why"].is_string());
        assert_eq!(data["format"], serde_json::json!("walloftext"));
    }

    #[tokio::test]
    async fn accepting_twice_returns_the_same_content_id() {
        let harness = Harness::new().await;
        let first = harness
            .post_empty(&format!(
                "/api/v1/generations/{}/accept",
                harness.generation
            ))
            .await;
        assert_eq!(first.status, 201);
        let content_id = first.data()["contentId"]
            .as_str()
            .expect("an id")
            .to_owned();

        let second = harness
            .post_empty(&format!(
                "/api/v1/generations/{}/accept",
                harness.generation
            ))
            .await;
        assert_eq!(second.status, 201);
        assert_eq!(
            second.data()["contentId"].as_str(),
            Some(content_id.as_str()),
            "a second accept must not make a second piece"
        );
    }

    #[tokio::test]
    async fn accepting_a_turbo_suggestion_queues_its_render() {
        let harness = Harness::new().await;
        harness
            .post_empty(&format!(
                "/api/v1/generations/{}/accept",
                harness.generation
            ))
            .await;
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::CONTENT_RENDER)
        );
    }

    #[tokio::test]
    async fn variants_keep_everything_except_the_hook() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                &format!("/api/v1/generations/{}/variants", harness.generation),
                serde_json::json!({ "count": 2 }),
            )
            .await;
        assert_eq!(response.status, 201);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(
                row["remixSource"],
                serde_json::json!(harness.generation),
                "every arm names the suggestion it varies"
            );
            assert!(row["score"].is_number());
        }

        // A variant count outside 2..=5 is refused.
        let refused = harness
            .post(
                &format!("/api/v1/generations/{}/variants", harness.generation),
                serde_json::json!({ "count": 9 }),
            )
            .await;
        assert_eq!(refused.status, 400);
    }

    #[tokio::test]
    async fn generating_without_a_brand_context_is_a_conflict() {
        let harness = Harness::new().await;
        // The second workspace has no brand context: nothing has crawled it yet.
        let response = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "workspaceId": harness.bare_workspace }),
            )
            .await;
        assert_eq!(response.status, 409);
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
    }

    #[tokio::test]
    async fn a_prompt_is_enough_without_a_brand_context() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({
                    "workspaceId": harness.bare_workspace,
                    "prompt": "Why cold brew beats iced coffee",
                    "count": 1,
                    "format": "walloftext",
                }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());
        assert_eq!(response.data().as_array().map(Vec::len), Some(1));
    }

    #[tokio::test]
    async fn writing_needs_the_write_scope_and_reading_needs_the_read_one() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::GenerationsRead]);
        assert_eq!(
            harness
                .post_as(&reader, "/api/v1/generations", serde_json::json!({}))
                .await
                .status,
            403
        );
        assert_eq!(
            harness.get_as(&reader, "/api/v1/generations").await.status,
            200
        );
    }

    // ── the two saved-post plan lines ────────────────────────────────────────
    //
    // `/pricing` publishes "Turbo posts per month" and "Content pieces per month" as two rows.
    // Both refuse with the same 429, so these tests read `MemoryStore::usage_of` to check which
    // counter an accept moved.

    use looptake_core::{Clock as _, Format, GenerationStatus, SafetyReview, SeededEntropy};
    use looptake_db::quotas::QuotaMetric;

    /// A distinct seed per call, so two suggestions of the same format are two rows.
    ///
    /// Seeded entropy is deterministic: a repeated id would make the second accept a no-op that
    /// takes no quota.
    static NEXT_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0xA11CE);

    /// Seed one pending suggestion of `format`, ready to accept.
    fn suggestion(harness: &Harness, format: Format) -> looptake_core::GenerationId {
        let seed = NEXT_SEED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = looptake_core::GenerationId::generate(&SeededEntropy::for_tests(seed));
        let now = harness.clock.now();
        harness
            .store
            .put_generation(looptake_db::generations::Generation {
                id,
                workspace_id: harness.workspace,
                format,
                caption: "One stockout costs more than a year of forecasting".to_owned(),
                post_caption: "The maths nobody runs before they run out.".to_owned(),
                hashtags: Vec::new(),
                why: None,
                angle: None,
                // A Turbo suggestion carries its deck; a Studio one does not.
                deck: format.is_turbo().then(crate::testing::sample_deck),
                status: GenerationStatus::Pending,
                automation_id: None,
                influencer_id: None,
                remix_source_id: None,
                score: Some(70),
                review: Some(SafetyReview::passed()),
                content_id: None,
                created_at: now,
                updated_at: now,
            });
        id
    }

    #[tokio::test]
    async fn a_turbo_accept_and_a_studio_accept_come_out_of_different_plan_lines() {
        let harness = Harness::new().await;
        let period = harness.period();

        let turbo = suggestion(&harness, Format::WallOfText);
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/generations/{turbo}/accept"))
                .await
                .status,
            201
        );
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::TurboPosts),
            1
        );
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::ContentPieces),
            0,
            "a Turbo post must not also spend a content piece: charged to both, Starter's \
             published 100 would really be 30 and Pro's `unlimited` would really be 250"
        );

        let studio = suggestion(&harness, Format::TalkingHead);
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/generations/{studio}/accept"))
                .await
                .status,
            201
        );
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::ContentPieces),
            1
        );
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::TurboPosts),
            1,
            "and the Turbo counter must not move for a format that renders from no deck"
        );
    }

    #[tokio::test]
    async fn the_turbo_line_sells_its_last_post_and_refuses_the_one_after_it() {
        // Every team publishes 10,000. `Quota::allows` is `used < limit`, so the 10,000th is the
        // last.
        let harness = Harness::new().await;
        let period = harness.period();

        harness
            .store
            .set_usage(harness.team, period, QuotaMetric::TurboPosts, 9_999);
        let last = suggestion(&harness, Format::WallOfText);
        let sold = harness
            .post_empty(&format!("/api/v1/generations/{last}/accept"))
            .await;
        assert_eq!(sold.status, 201, "{:?}", sold.body());
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::TurboPosts),
            10_000
        );

        let over = suggestion(&harness, Format::Slideshow);
        let refused = harness
            .post_empty(&format!("/api/v1/generations/{over}/accept"))
            .await;
        assert_eq!(refused.status, 429, "{:?}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("quota_exceeded"));
        // The message must name the line that refused.
        assert!(
            refused.message().contains("Turbo post limit"),
            "{}",
            refused.message()
        );
        assert_eq!(
            harness
                .store
                .usage_of(harness.team, period, QuotaMetric::TurboPosts),
            10_000,
            "a refused accept must not have taken the unit it was refused"
        );
    }

    #[tokio::test]
    async fn the_two_lines_refuse_independently_at_the_boundary() {
        // A team out of content pieces but inside its Turbo allowance.
        let harness = Harness::new().await;
        let period = harness.period();
        harness
            .store
            .set_usage(harness.team, period, QuotaMetric::ContentPieces, 10_000);

        let studio = suggestion(&harness, Format::TalkingHead);
        let refused = harness
            .post_empty(&format!("/api/v1/generations/{studio}/accept"))
            .await;
        assert_eq!(refused.status, 429, "{:?}", refused.body());
        assert!(
            refused.message().contains("content limit"),
            "{}",
            refused.message()
        );

        let turbo = suggestion(&harness, Format::WallOfText);
        let allowed = harness
            .post_empty(&format!("/api/v1/generations/{turbo}/accept"))
            .await;
        assert_eq!(
            allowed.status,
            201,
            "the Turbo allowance is untouched by the content-piece one: {:?}",
            allowed.body()
        );
    }

    #[tokio::test]
    async fn the_generation_guard_rail_sits_above_the_wider_of_the_two_saved_post_lines() {
        // The generation guard rail must sit above the Turbo ceiling, or a customer could not
        // generate enough to use their allowance.
        let harness = Harness::new().await;
        harness
            .store
            .set_usage(harness.team, harness.period(), QuotaMetric::Generations, 30);

        let response = harness
            .post(
                "/api/v1/generations",
                serde_json::json!({ "count": 1, "format": "walloftext" }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());
    }
}
