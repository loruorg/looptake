//! `POST /videos` and `GET /videos/{id}`: one sentence in, finished videos out.
//!
//! No brand profile is needed. The work runs in `video.create`; this handler validates, reserves
//! usage for AI media and queues it.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_agent::broll::MAX_CUTAWAYS;
use looptake_agent::{MAX_PROMPT_CHARS, MAX_VIDEOS, PROMPT_FORMATS, VideoLength};
use looptake_core::{Format, UsageKind};
use looptake_db::quotas::QuotaMetric;
use serde_json::{Value, json};

use crate::envelope::{accepted, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common;
use crate::state::AppState;
use crate::store::{CreationReservation, Reservation};

/// The stages a clip run reports, in order.
pub const CLIP_STAGES: [&str; 4] = ["ingest", "transcribe", "select", "cut"];

/// The stages a scene edit reports, in order.
pub const EDIT_STAGES: [&str; 5] = ["visuals", "voice", "captions", "music", "render"];

/// The stages a creation reports, in order.
pub const STAGES: [&str; 7] = [
    "hook", "script", "visuals", "voice", "captions", "music", "render",
];

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub prompt: Option<String>,
    pub length: Option<String>,
    pub format: Option<String>,
    pub language: Option<String>,
    pub voice: Option<String>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
    pub count: Option<usize>,
    pub broll: Option<u8>,
}

/// What one video uses, in micro-USD: a still and a music track unless the customer picked pure
/// text, plus the voice.
#[must_use]
pub fn micros_per_video(format: Option<Format>, length: VideoLength, voice: bool) -> i64 {
    micros_with_music(format, length, voice, true)
}

/// As [`micros_per_video`], with the music track optional.
#[must_use]
pub fn micros_with_music(
    format: Option<Format>,
    length: VideoLength,
    voice: bool,
    music: bool,
) -> i64 {
    let still = if format == Some(Format::WallOfText) {
        0
    } else {
        UsageKind::Image.cost(1) + if music { UsageKind::Music.cost(1) } else { 0 }
    };
    let speech = if voice {
        UsageKind::TtsPer15s.cost(UsageKind::tts_units_for_seconds(length.seconds()))
    } else {
        0
    };
    still + speech
}

pub(crate) fn prompt_format(raw: Option<&str>) -> Result<Option<Format>, ApiError> {
    let raw = raw.map(str::trim).filter(|value| !value.is_empty());
    if raw.is_none_or(|value| value.eq_ignore_ascii_case("auto")) {
        return Ok(None);
    }
    let format = common::format(raw)?;
    match format {
        Some(format) if PROMPT_FORMATS.contains(&format) => Ok(Some(format)),
        _ => Err(ApiError::Invalid(
            "`format` must be auto or a deck format. Studio formats use POST /content/{kind}.",
        )),
    }
}

/// Why a `broll` count is refused when it is out of range. Shared, so a bulk row says what
/// `POST /videos` says.
pub(crate) const BROLL_RANGE: &str = "`broll` must be 0, 1 or 2.";

/// The B-roll cutaways a request asks for: none to [`MAX_CUTAWAYS`], and only with a voice, since
/// each cutaway plays under a spoken sentence. The error is the API's sentence, so a bulk row can
/// report it as a row problem and a single request as a 400.
pub(crate) fn broll(raw: Option<u8>, voice: bool) -> Result<u8, &'static str> {
    let wanted = raw.unwrap_or(0);
    if usize::from(wanted) > MAX_CUTAWAYS {
        return Err(BROLL_RANGE);
    }
    if wanted > 0 && !voice {
        return Err("`broll` needs a `voice`: each cutaway plays under a spoken sentence.");
    }
    Ok(wanted)
}

pub(crate) fn voice(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if raw.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if raw.chars().count() > 64
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
    {
        return Err(ApiError::Invalid("`voice` is not a valid voice id."));
    }
    Ok(Some(raw.to_owned()))
}

pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let fingerprint = serde_json::to_value(&body).unwrap_or(Value::Null);
    let receipt = match claim(&state, &auth, &headers, "POST /videos", &fingerprint).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, body).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

async fn start(state: &AppState, auth: &Auth, body: Create) -> Result<Value, ApiError> {
    let prompt = body
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty())
        .ok_or(ApiError::Invalid("`prompt` is required."))?
        .to_owned();
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(ApiError::Invalid(
            "`prompt` must be 600 characters or fewer.",
        ));
    }
    let length = match body.length.as_deref() {
        None => VideoLength::S30,
        Some(raw) => {
            VideoLength::parse(raw).ok_or(ApiError::Invalid("`length` must be 15s, 30s or 60s."))?
        }
    };
    let count = body.count.unwrap_or(1);
    if !(1..=MAX_VIDEOS).contains(&count) {
        return Err(ApiError::Invalid("`count` must be between 1 and 4."));
    }
    let format = prompt_format(body.format.as_deref())?;
    let language = common::language(body.language.as_deref())?.unwrap_or_else(|| "en".to_owned());
    let voice = voice(body.voice.as_deref())?;
    let broll = broll(body.broll, voice.is_some()).map_err(ApiError::Invalid)?;

    let creation = looptake_db::creations::NewCreation {
        format: format.map(|format| format.as_str().to_owned()),
        language,
        voice,
        ..looptake_db::creations::NewCreation::prompt(
            uuid::Uuid::nil(),
            looptake_core::WorkspaceId::nil(),
            prompt,
            i32::try_from(length.seconds()).unwrap_or(30),
            i32::try_from(count).unwrap_or(1),
        )
    }
    .with_broll(broll);
    launch(state, auth, body.workspace_id, creation).await
}

/// Usage for a deck creation, and whether its AI media fits what is left of the period. Stills are
/// optional: a team that cannot cover them still gets its video, without them.
pub(crate) async fn deck_micros(
    state: &AppState,
    auth: &Auth,
    creation: &looptake_db::creations::NewCreation,
    music: bool,
) -> Result<(i64, bool), ApiError> {
    let format = creation
        .format
        .as_deref()
        .and_then(|raw| raw.parse::<Format>().ok());
    let length = VideoLength::from_seconds(creation.length_s);
    let units = i64::from(creation.count.max(1));
    let cutaways = UsageKind::Broll.cost(u32::from(creation.broll()));
    let micros =
        units * (micros_with_music(format, length, creation.voice.is_some(), music) + cutaways);
    if micros > 0 && creation.voice.is_none() {
        let (_, terms) = common::terms(state, auth.team).await?;
        let reading = state.store.usage_reading(auth.team, &terms).await?;
        if !reading.meter.fits(micros) {
            return Ok((0, false));
        }
    }
    Ok((micros, true))
}

/// The spend kind a deck creation's reservation is filed under.
fn deck_kind(creation: &looptake_db::creations::NewCreation) -> UsageKind {
    if creation.format.as_deref() == Some(Format::WallOfText.as_str()) || !creation.media_allowed {
        UsageKind::TtsPer15s
    } else {
        UsageKind::Image
    }
}

/// Reserve, create and queue one deck creation (prompt or remix).
pub(crate) async fn launch(
    state: &AppState,
    auth: &Auth,
    workspace_id: Option<looptake_core::WorkspaceId>,
    creation: looptake_db::creations::NewCreation,
) -> Result<Value, ApiError> {
    launch_with(state, auth, workspace_id, creation, true).await
}

/// As [`launch`], with the music track optional.
pub(crate) async fn launch_with(
    state: &AppState,
    auth: &Auth,
    workspace_id: Option<looptake_core::WorkspaceId>,
    mut creation: looptake_db::creations::NewCreation,
    music: bool,
) -> Result<Value, ApiError> {
    let workspace = common::workspace(state, auth, workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    creation.workspace_id = workspace.id;
    let (micros, media_allowed) = deck_micros(state, auth, &creation, music).await?;
    creation.media_allowed = media_allowed;
    let kind = deck_kind(&creation);
    reserve_and_start(state, auth, creation, micros, kind).await
}

/// Quota, reservation, row and job.
pub(crate) async fn reserve_and_start(
    state: &AppState,
    auth: &Auth,
    mut creation: looptake_db::creations::NewCreation,
    micros: i64,
    kind: UsageKind,
) -> Result<Value, ApiError> {
    let ticket = common::consume(
        state,
        auth.team,
        QuotaMetric::Generations,
        u32::try_from(creation.count.max(1)).unwrap_or(u32::MAX),
        QuotaMetric::Generations.ceiling(&looptake_core::LIMITS),
        "The team's monthly generation limit has been reached.",
    )
    .await?;

    let id = looptake_core::uuid_v4(state.entropy.as_ref());
    creation.id = id;
    creation.reserved_micros = micros;
    let (_, terms) = common::terms(state, auth.team).await?;
    let workspace = creation.workspace_id;
    let row = common::settle(
        ticket,
        state,
        auth.team,
        state
            .store
            .start_creation(auth.team, reservation(state, creation, micros, kind, terms))
            .await
            .map_err(ApiError::from),
    )
    .await?;
    if micros > 0 {
        common::notify_usage(state, auth.team, workspace).await;
    }
    Ok(view(state, &row))
}

/// The reservation, row and job for one creation whose id and workspace are set.
pub(crate) fn reservation(
    state: &AppState,
    creation: looptake_db::creations::NewCreation,
    micros: i64,
    kind: UsageKind,
    terms: looptake_db::usage::Terms,
) -> CreationReservation {
    let id = creation.id;
    let workspace = creation.workspace_id;
    CreationReservation {
        reservation: (micros > 0).then(|| Reservation {
            entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
            kind,
            lane: looptake_core::Lane::Metered,
            micros,
            terms,
            ref_id: id,
            ref_kind: crate::jobs::RELEASE_CREATION,
        }),
        creation,
        job: crate::jobs::video_create(
            looptake_core::JobId::generate(state.entropy.as_ref()),
            workspace,
            id,
        ),
    }
}

/// `GET /videos/{id}`: a prompt-first video, or an influencer video with the same path.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Auth,
    Id(id): Id<uuid::Uuid>,
) -> Result<Response, ApiError> {
    if auth.require(looptake_core::Scope::GenerationsRead).is_ok() {
        match state.store.creation(auth.team, id).await {
            Ok(row) => return Ok(ok(view(&state, &row))),
            Err(looptake_db::DbError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
    }
    auth.require(looptake_core::Scope::InfluencersRead)?;
    let row = state
        .store
        .video(auth.team, looptake_core::VideoId::from_uuid(id))
        .await?;
    Ok(ok(crate::routes::view::video(&row, true)))
}

/// The public shape.
#[must_use]
pub fn view(state: &AppState, row: &looptake_db::creations::Creation) -> Value {
    json!({
        "id": row.id,
        "workspaceId": row.workspace_id,
        "prompt": row.prompt,
        "length": VideoLength::from_seconds(row.length_s).as_str(),
        "format": row.format,
        "chosenFormat": row.chosen_format,
        "language": row.language,
        "voice": row.voice,
        "count": row.count,
        "kind": row.kind,
        "source": row.source,
        "batchId": row.batch_id,
        "status": row.status,
        "stage": row.stage,
        "stages": match row.kind.as_str() {
            looptake_db::creations::KIND_CLIP => &CLIP_STAGES[..],
            looptake_db::creations::KIND_EDIT => &EDIT_STAGES[..],
            _ => &STAGES[..],
        },
        "progress": row.progress,
        "viralScore": row.viral_score,
        "brief": if row.kind == looptake_db::creations::KIND_CLIP { Value::Null } else { row.brief.clone().unwrap_or(Value::Null) },
        "hooks": row.hooks,
        "outputs": row.outputs,
        "mediaIncluded": row.media_allowed,
        "refunded": row.refunded_at.is_some(),
        "error": row.error,
        "statusUrl": state.api_url(&format!("/videos/{}", row.id)),
        "createdAt": row.created_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "updatedAt": row.updated_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    })
}

#[cfg(test)]
mod tests {
    use super::micros_per_video;
    use crate::testing::Harness;
    use looptake_agent::VideoLength;
    use looptake_core::Format;

    #[test]
    fn text_formats_are_free_and_media_is_charged() {
        assert_eq!(
            micros_per_video(Some(Format::WallOfText), VideoLength::S60, false),
            0
        );
        assert_eq!(
            micros_per_video(Some(Format::Slideshow), VideoLength::S15, false),
            73_920 + 76_667,
            "a still and a music track"
        );
        assert_eq!(
            micros_per_video(None, VideoLength::S60, true),
            73_920 + 76_667 + 4 * 38_334
        );
        assert_eq!(
            micros_per_video(Some(Format::WallOfText), VideoLength::S30, true),
            2 * 38_334
        );
    }

    #[tokio::test]
    async fn a_workspace_with_no_brand_can_make_a_video() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos",
                serde_json::json!({
                    "workspaceId": harness.bare_workspace,
                    "prompt": "Show how to make cold brew at home with a jar",
                    "length": "15s",
                    "format": "walloftext",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let data = response.data();
        assert_eq!(data["status"], "queued");
        assert_eq!(data["stage"], "hook");
        assert_eq!(data["length"], "15s");
        assert!(
            harness.store.usage_book(harness.team).rows.is_empty(),
            "pure text uses nothing"
        );
        let id = data["id"].as_str().expect("an id").to_owned();
        assert!(
            data["statusUrl"]
                .as_str()
                .is_some_and(|url| url.ends_with(&id))
        );

        let jobs: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::VIDEO_CREATE)
            .collect();
        assert_eq!(jobs.len(), 1, "the work is queued");
        assert_eq!(jobs[0].1.payload["creationId"], serde_json::json!(id));

        let fetched = harness.get(&format!("/api/v1/videos/{id}")).await;
        assert_eq!(fetched.status, 200);
        assert_eq!(
            fetched.data()["prompt"],
            "Show how to make cold brew at home with a jar"
        );
        assert_eq!(fetched.data()["stages"][0], "hook");
    }

    #[tokio::test]
    async fn auto_reserves_a_still_music_and_a_voice() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos",
                serde_json::json!({
                    "workspaceId": harness.bare_workspace,
                    "prompt": "Three mistakes new runners make",
                    "voice": "nova",
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        assert_eq!(
            harness
                .store
                .usage_book(harness.team)
                .rows
                .last()
                .map(|row| row.micros),
            Some(looptake_core::charge_micros(73_920 + 76_667 + 2 * 38_334))
        );
        assert_eq!(response.data()["format"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn broll_reserves_its_cutaways_and_rides_on_the_row() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos",
                serde_json::json!({
                    "workspaceId": harness.bare_workspace,
                    "prompt": "Three mistakes new runners make",
                    "voice": "nova",
                    "length": "15s",
                    "broll": 2,
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let broll = looptake_core::UsageKind::Broll.cost(1);
        assert_eq!(broll, 129_600, "seedance-1-5-pro, 5 s at 720p");
        assert_eq!(
            harness
                .store
                .usage_book(harness.team)
                .rows
                .last()
                .map(|row| row.micros),
            Some(looptake_core::charge_micros(
                73_920 + 76_667 + 38_334 + 2 * broll
            ))
        );
        assert_eq!(response.data()["source"]["broll"], 2);
    }

    #[tokio::test]
    async fn bad_input_is_refused() {
        let harness = Harness::new().await;
        for (body, needle) in [
            (serde_json::json!({}), "`prompt` is required"),
            (
                serde_json::json!({"prompt": "x".repeat(601)}),
                "600 characters",
            ),
            (
                serde_json::json!({"prompt": "x", "length": "45s"}),
                "`length`",
            ),
            (serde_json::json!({"prompt": "x", "count": 5}), "`count`"),
            (
                serde_json::json!({"prompt": "x", "format": "talkinghead"}),
                "Studio formats",
            ),
            (
                serde_json::json!({"prompt": "x", "voice": "a b"}),
                "`voice`",
            ),
            (
                serde_json::json!({"prompt": "x", "voice": "nova", "broll": 3}),
                "`broll` must be",
            ),
            (
                serde_json::json!({"prompt": "x", "broll": 1}),
                "`broll` needs a `voice`",
            ),
        ] {
            let response = harness.post("/api/v1/videos", body).await;
            assert_eq!(response.status, 400, "{:?}", response.body());
            let message = response.body()["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            assert!(message.contains(needle), "{message}");
        }
    }
}
