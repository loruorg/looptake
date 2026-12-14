//! The free tools: audio extraction, a UGC preview, and the stat-video maker.
//!
//! These promise a result with no account, so they are not on `/api/v1` and are rate limited per
//! IP. They never use a plan or leak more than the request did. Audio extraction touches no
//! tenant; the UGC preview and stat-video maker need a session, and their 401 sends a visitor to
//! sign-up. The stat-video maker runs a model, so it also waits for a verified owner, as `Paid`
//! does.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{ContentId, Format, UsageKind};

use crate::envelope::{accepted, created, ok};
use crate::error::ApiError;
use crate::extract::{Body, ClientIp, Id, SessionAuth};
use crate::ports::ExtractError;
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::{Reservation, StudioReservation};

/// How long a free render may run, in seconds. Mirrors `FREE_UGC_SECONDS` in
/// `apps/web/src/data/tools.ts`, which the page prints and the island enforces.
const FREE_UGC_SECONDS: u32 = 15;
/// Words per minute the island estimates with, used here to refuse a script that cannot fit.
const SPEAKING_RATE_WPM: usize = 150;
/// The word cap that fits [`FREE_UGC_SECONDS`]. Derived, never typed, exactly as the island
/// derives it.
const FREE_UGC_WORD_CAP: usize = (SPEAKING_RATE_WPM * FREE_UGC_SECONDS as usize) / 60;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRequest {
    pub url: Option<String>,
    pub platform: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UgcRequest {
    pub script: Option<String>,
    pub duration: Option<u32>,
    pub language: Option<String>,
    pub caption_overlay: Option<bool>,
    pub mode: Option<String>,
    pub gender: Option<String>,
    pub age: Option<i32>,
    pub appearance: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatRequest {
    pub count: Option<usize>,
    pub format: Option<String>,
    pub prompt: Option<String>,
}

/// `POST /tools/audio-extract` — unauthenticated, per-IP.
pub async fn audio_extract(
    State(state): State<AppState>,
    ClientIp(address): ClientIp,
    Body(body): Body<AudioRequest>,
) -> Result<Response, ApiError> {
    let platform = common::network(Some(body.platform.as_deref().unwrap_or_default()))?.ok_or(
        ApiError::Invalid("`platform` must be tiktok, instagram or youtube."),
    )?;
    let url = common::web_url(body.url.as_deref().unwrap_or_default(), "url")?;

    match state.extractor.extract(&url, platform).await {
        Ok(audio) => Ok(ok(serde_json::json!({
            "audioUrl": audio.audio_url,
            "filename": audio.filename,
            "durationMs": audio.duration_ms,
            "bytes": audio.bytes,
            "expiresInSeconds": audio.expires_in_seconds,
            "title": audio.title,
        }))),
        // Three refusals a visitor can act on, and one that is ours. The address is logged with
        // the failure so a burst from one source is visible; it is never in the response.
        Err(ExtractError::Unsupported) => Err(ApiError::Invalid(
            "That link is not one this tool can read. Paste a public post URL.",
        )),
        Err(ExtractError::NoAudio) => Err(ApiError::Invalid("That post has no audio to extract.")),
        Err(ExtractError::Failed) => {
            tracing::warn!(address = %address, "an audio extraction failed");
            Err(ApiError::Internal)
        }
    }
}

/// `POST /tools/ugc-preview` — 202 and a content id to poll.
///
/// Free: the reservation is zero, and the row records that.
pub async fn ugc_preview(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<UgcRequest>,
) -> Result<Response, ApiError> {
    let script = common::required_text(
        body.script.as_deref(),
        4_000,
        "`script` is required. One sentence is enough.",
        "`script` is too long for a free render.",
    )?;
    // The island's cap, in words, because words decide how long a read takes.
    if script.split_whitespace().count() > FREE_UGC_WORD_CAP {
        return Err(ApiError::Invalid(
            "A free render stops at 15 seconds, which is about 37 words.",
        ));
    }

    let workspace = common::workspace(&state, &auth, None).await?;
    let content_id = ContentId::generate(state.entropy.as_ref());
    let studio_id = looptake_core::uuid_v4(state.entropy.as_ref());
    let (_, terms) = common::terms(&state, auth.team).await?;

    let content = state
        .store
        .start_studio(
            auth.team,
            StudioReservation {
                workspace_id: workspace.id,
                content_id,
                format: Format::Ugc,
                studio_id,
                kind: looptake_db::content::StudioKind::TalkingHead,
                request: serde_json::json!({
                    "script": script,
                    "duration": body.duration.unwrap_or(FREE_UGC_SECONDS).min(FREE_UGC_SECONDS),
                    "language": body.language.unwrap_or_else(|| "en".to_owned()),
                    "captionOverlay": body.caption_overlay.unwrap_or(true),
                    "mode": body.mode.unwrap_or_else(|| "ugc".to_owned()),
                    "gender": body.gender,
                    "age": body.age,
                    "appearance": body.appearance,
                    // Every free render carries the watermark the page says it carries.
                    "watermark": true,
                    "free": true,
                }),
                influencer_id: None,
                name: Some("Free UGC preview".to_owned()),
                reservation: Reservation {
                    entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
                    kind: UsageKind::StudioRender,
                    // Zero: a free tool must never reserve.
                    lane: looptake_core::Lane::Metered,
                    micros: 0,
                    terms,
                    ref_id: content_id.as_uuid(),
                    ref_kind: "content",
                },
                job: crate::jobs::studio_render(
                    looptake_core::JobId::generate(state.entropy.as_ref()),
                    workspace.id,
                    content_id,
                    // Nothing to give back, but the block is written so the row leaves `rendering`.
                    studio_id,
                ),
            },
        )
        .await?;

    Ok(accepted(serde_json::json!({
        "id": content.id,
        "contentId": content.id,
        "renderStatus": content.render_status.as_str(),
    })))
}

/// `GET /tools/ugc-preview/{id}` — the poll the island runs.
pub async fn ugc_status(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<ContentId>,
) -> Result<Response, ApiError> {
    let content = state.store.content(auth.team, id).await?;
    Ok(ok(view::content(&content)))
}

/// `POST /tools/stat-video` — a suggestion in the `statvideo` format.
///
/// The generation pipeline with the format pinned, including the brand context.
pub async fn stat_video(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<StatRequest>,
) -> Result<Response, ApiError> {
    crate::extract::require_verified_owner(&state, auth.team).await?;
    let count = body.count.unwrap_or(1).clamp(1, 3);
    let prompt = common::required_text(
        body.prompt.as_deref(),
        2_000,
        "`prompt` is required.",
        "`prompt` is too long.",
    )?;
    // Pinned: honouring `format` here would allow a free Studio render.
    if body
        .format
        .as_deref()
        .is_some_and(|value| value != Format::StatVideo.as_str())
    {
        return Err(ApiError::Invalid("This tool only makes stat videos."));
    }

    let workspace = common::workspace(&state, &auth, None).await?;
    let brand = state
        .store
        .brand_context(auth.team, workspace.id)
        .await?
        .ok_or(ApiError::Conflict(
            "This workspace has no brand context yet. Add your website first.",
        ))?;

    common::require_usage(&state, auth.team).await?;
    let suggestions = state
        .suggester
        .suggest(crate::ports::SuggestBrief {
            count,
            format: Some(Format::StatVideo),
            brand: &brand.context,
            prompt: Some(&prompt),
            platforms: &[],
        })
        .await?;
    common::record_language_model(
        &state,
        auth.team,
        "tools.stat_video",
        suggestions.receipt_usd,
        suggestions.calls,
    )
    .await;

    let batch: Vec<_> = suggestions
        .value
        .iter()
        .map(|suggestion| looptake_db::generations::NewGeneration {
            id: looptake_core::GenerationId::generate(state.entropy.as_ref()),
            workspace_id: workspace.id,
            format: suggestion.format,
            caption: suggestion.caption.clone(),
            post_caption: suggestion.post_caption.clone(),
            hashtags: suggestion.hashtags.clone(),
            why: Some(suggestion.why.clone()),
            angle: Some(suggestion.angle.clone()),
            deck: Some(suggestion.deck.clone()),
            automation_id: None,
            influencer_id: None,
            remix_source_id: None,
            score: Some(i32::from(suggestion.total_score())),
            review: Some(suggestion.review.clone()),
        })
        .collect();

    let rows = state.store.create_generations(auth.team, batch).await?;
    Ok(created(serde_json::json!({
        "generations": rows.iter().map(view::generation_created).collect::<Vec<_>>(),
    })))
}

#[cfg(test)]
mod tests {
    use super::FREE_UGC_WORD_CAP;
    use crate::testing::Harness;

    #[test]
    fn the_word_cap_matches_the_number_the_page_prints() {
        // `apps/web/src/data/tools.ts` derives 37 from the same two constants.
        assert_eq!(FREE_UGC_WORD_CAP, 37);
    }

    #[tokio::test]
    async fn audio_extraction_needs_no_account() {
        let harness = Harness::new().await;
        let response = harness
            .post_anonymous(
                "/api/session/tools/audio-extract",
                serde_json::json!({ "url": "https://www.tiktok.com/@a/video/1", "platform": "tiktok" }),
            )
            .await;
        assert_eq!(response.status, 200);

        // Every field `AudioExtract.tsx` parses, or the page shows "Looptake answered without a
        // file" on a request that worked.
        let data = response.data();
        assert!(
            data["audioUrl"]
                .as_str()
                .is_some_and(|url| url.starts_with("https://"))
        );
        assert!(data["filename"].is_string());
        assert!(data["durationMs"].is_number());
        assert!(data["bytes"].is_number());
        assert!(data["expiresInSeconds"].is_number());
    }

    #[tokio::test]
    async fn an_unusable_link_is_named_rather_than_five_hundred() {
        let harness = Harness::new().await;
        for body in [
            serde_json::json!({ "url": "not a url", "platform": "tiktok" }),
            serde_json::json!({ "url": "https://www.tiktok.com/@a/video/1", "platform": "vimeo" }),
            // `ViceVox` posts to the networks; it is not one the audio is read from.
            serde_json::json!({ "url": "https://www.tiktok.com/@a/video/1", "platform": "vicevox" }),
            serde_json::json!({ "url": "https://www.tiktok.com/@a/video/1" }),
        ] {
            let response = harness
                .post_anonymous("/api/session/tools/audio-extract", body)
                .await;
            assert_eq!(response.status, 400);
        }
    }

    #[tokio::test]
    async fn the_tools_are_limited_per_address() {
        let harness = Harness::new().await;
        let body =
            serde_json::json!({ "url": "https://www.tiktok.com/@a/video/1", "platform": "tiktok" });
        for _ in 0..20 {
            let response = harness
                .post_from_ip(
                    "203.0.113.7",
                    "/api/session/tools/audio-extract",
                    body.clone(),
                )
                .await;
            assert_eq!(response.status, 200);
        }
        let refused = harness
            .post_from_ip(
                "203.0.113.7",
                "/api/session/tools/audio-extract",
                body.clone(),
            )
            .await;
        assert_eq!(refused.status, 429);

        // A different address has its own allowance: the bucket is the visitor, not the tool.
        let other = harness
            .post_from_ip("203.0.113.8", "/api/session/tools/audio-extract", body)
            .await;
        assert_eq!(other.status, 200);
    }

    #[tokio::test]
    async fn a_free_render_costs_nothing_and_can_be_polled() {
        let harness = Harness::new().await;
        let before = harness.store.usage_rows().len();

        let accepted = harness
            .post_as_session(
                &harness.session,
                "/api/session/tools/ugc-preview",
                serde_json::json!({ "script": "I stopped guessing my reorder point." }),
            )
            .await;
        assert_eq!(accepted.status, 202);
        let id = accepted.data()["contentId"]
            .as_str()
            .expect("an id")
            .to_owned();

        // Free means free: the ledger did not move.
        assert_eq!(harness.store.usage_rows().len(), before);

        let polled = harness
            .get_as_session(
                &harness.session,
                &format!("/api/session/tools/ugc-preview/{id}"),
            )
            .await;
        assert_eq!(polled.status, 200);
        assert_eq!(polled.data()["renderStatus"], serde_json::json!("pending"));
    }

    #[tokio::test]
    async fn a_script_over_the_free_cap_is_refused_with_the_pages_own_number() {
        let harness = Harness::new().await;
        let long = "word ".repeat(FREE_UGC_WORD_CAP + 5);
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/tools/ugc-preview",
                serde_json::json!({ "script": long }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert!(response.message().contains("15 seconds"));
    }

    #[tokio::test]
    async fn the_stat_video_tool_returns_a_suggestion_the_island_can_read() {
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/tools/stat-video",
                serde_json::json!({
                    "count": 1,
                    "format": "statvideo",
                    "prompt": "A stat video. The number on screen is 12,480.",
                }),
            )
            .await;
        assert_eq!(response.status, 201);

        // `StatVideoMaker.tsx` reads `data.generations[0].id`.
        let data = response.data();
        assert!(
            data["generations"][0]["id"].is_string(),
            "the island reads generations[0].id"
        );
        assert_eq!(
            data["generations"][0]["format"],
            serde_json::json!("statvideo")
        );
    }

    #[tokio::test]
    async fn the_stat_tool_will_not_make_a_paid_format() {
        let harness = Harness::new().await;
        let response = harness
            .post_as_session(
                &harness.session,
                "/api/session/tools/stat-video",
                serde_json::json!({ "format": "talkinghead", "prompt": "A free talking head." }),
            )
            .await;
        assert_eq!(response.status, 400);
    }
}
