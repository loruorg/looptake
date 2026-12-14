//! Render an AI presenter's preview, and the talking-head videos they appear in.
//!
//! Both kinds are already held: the API reserves usage when it creates the row and puts a
//! `refund` block on the payload, which [`crate::runtime`] reads when it buries the job. The
//! provider job id is written before any poll, so a reclaim polls instead of paying again. The
//! preview chooses the voice, deterministically ([`choose_voice`]).

use looptake_core::{InfluencerId, Ratio, UsageKind, VideoId};
use looptake_db::jobs::Job;
use looptake_providers::video::VideoOutputKind;
use looptake_providers::{ProviderError, ProviderJobId, VideoJobSpec, VideoOutput, Voice};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{ReadyVideo, RenderClaim};

/// How long a preview clip is, in seconds.
///
/// The preview has a flat price, so this is a product choice, not a billing one.
pub const PREVIEW_DURATION_S: u32 = 6;

/// What a preview job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPayload {
    /// The influencer whose preview this is.
    pub influencer_id: InfluencerId,
}

/// What a video job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPayload {
    /// The influencer speaking.
    pub influencer_id: InfluencerId,
    /// The video row this fills.
    pub video_id: VideoId,
}

/// Render one influencer preview.
///
/// # Errors
///
/// [`WorkerError`]. A provider that refused the reference image is terminal and refunds; one that
/// throttled us is retriable and the reservation stands.
pub async fn run_preview(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: PreviewPayload = payload(job)?;
    let id = input.influencer_id;

    match context.influencers.begin_preview(team, id).await? {
        RenderClaim::Proceed => {}
        RenderClaim::AlreadyReady => {
            return Err(WorkerError::skipped("this preview already rendered"));
        }
        RenderClaim::AlreadyFailed => {
            // Re-running would produce a preview for a character the customer has already been
            // refunded for, which is a free render minted by a reclaim.
            return Err(WorkerError::skipped(
                "this preview is already recorded as failed",
            ));
        }
    }

    // Read *after* the claim: an earlier read could miss an id a concurrent worker just submitted,
    // and this attempt would pay for a second render and overwrite the winner's output.
    let influencer = context.influencers.influencer(team, id).await?;

    // The voice is chosen before the clip is submitted, because the clip is spoken in it. If the
    // catalogue does not answer, fall back to the row's voice or the provider's default.
    let voice = choose_voice(context, influencer.gender.as_deref(), "en").await;
    let voice_id = voice.or_else(|| influencer.voice_id.clone());

    let provider = context.video.name();
    let job_id = if let Some(existing) = influencer.provider_job_id.as_deref() {
        ProviderJobId::new(existing)
    } else {
        let spec = VideoJobSpec::TalkingHead {
            image_url: influencer.image_url.clone(),
            script: preview_script(&influencer.name, influencer.description.as_deref()),
            voice_id: voice_id.clone().unwrap_or_else(|| "default".to_owned()),
            language: "en".to_owned(),
            // An influencer is a presenter on their own; there is no format here that puts
            // anything behind them.
            background_url: None,
            duration_s: PREVIEW_DURATION_S,
        };
        spec.validate()?;
        let submitted = context.video.submit(&spec).await?;
        context
            .influencers
            .record_preview_submission(team, id, provider, submitted.as_str())
            .await?;
        submitted
    };

    let outputs = match poll_until_terminal(context, &job_id).await {
        Ok(outputs) => outputs,
        Err(error) => {
            if !error.is_retriable() {
                // The provider refused the reference image. Recorded on the row so the customer
                // reads why; the runtime's release path frees the usage.
                context
                    .influencers
                    .fail_preview(
                        team,
                        id,
                        &crate::jobs::release::truncate(&error.to_string()),
                    )
                    .await?;
            }
            return Err(error);
        }
    };

    let video = primary_video(&outputs)?;
    context
        .influencers
        .finish_preview(team, id, &video.url, voice_id.as_deref())
        .await?;

    Ok(serde_json::json!({
        "influencerId": id,
        "provider": provider,
        "providerJobId": job_id.as_str(),
        "previewVideoUrl": video.url,
        "voiceId": voice_id,
    }))
}

/// Render one talking-head video.
///
/// # Errors
///
/// [`WorkerError`], with the same split as [`run_preview`].
pub async fn run_video(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: VideoPayload = payload(job)?;
    let id = input.video_id;

    let video = context.influencers.video(team, id).await?;
    if video.influencer_id != input.influencer_id {
        // The job and the row disagree about who is speaking. Terminal: acting on either would
        // render one customer's script in another character's face.
        return Err(WorkerError::payload(
            "the video row and the job name different influencers",
        ));
    }
    match context.influencers.begin_video(team, id).await? {
        RenderClaim::Proceed => {}
        RenderClaim::AlreadyReady => {
            return Err(WorkerError::skipped("this video already rendered"));
        }
        RenderClaim::AlreadyFailed => {
            return Err(WorkerError::skipped(
                "this video is already recorded as failed",
            ));
        }
    }

    // Both rows re-read *after* the claim, as in [`run_preview`]. The read above only checks that
    // this job is about this row, so a mismatched row is never left `processing`.
    let video = context.influencers.video(team, id).await?;
    let influencer = context
        .influencers
        .influencer(team, video.influencer_id)
        .await?;

    let provider = context.video.name();
    let job_id = if let Some(existing) = video.provider_job_id.as_deref() {
        ProviderJobId::new(existing)
    } else {
        let requested = u32::try_from(video.duration_s.max(1)).unwrap_or(u32::MAX);
        let spec = VideoJobSpec::TalkingHead {
            image_url: influencer.image_url.clone(),
            script: video.script.clone(),
            voice_id: influencer
                .voice_id
                .clone()
                .unwrap_or_else(|| "default".to_owned()),
            language: video.language.clone(),
            // As above: an influencer video is the presenter and nothing else.
            background_url: None,
            duration_s: requested,
        };
        spec.validate()?;
        let submitted = context.video.submit(&spec).await?;
        context
            .influencers
            .record_video_submission(team, id, provider, submitted.as_str())
            .await?;
        submitted
    };

    let outputs = match poll_until_terminal(context, &job_id).await {
        Ok(outputs) => outputs,
        Err(error) => {
            if !error.is_retriable() {
                context
                    .influencers
                    .fail_video(
                        team,
                        id,
                        &crate::jobs::release::truncate(&error.to_string()),
                    )
                    .await?;
            }
            return Err(error);
        }
    };

    let ready = ready_video(&outputs, video.duration_s)?;
    context.influencers.finish_video(team, id, &ready).await?;

    Ok(serde_json::json!({
        "videoId": id,
        "influencerId": video.influencer_id,
        "provider": provider,
        "providerJobId": job_id.as_str(),
        "videoUrl": ready.video_url,
        "durationS": ready.duration_s,
        "usedMicros": ready.usage_micros,
    }))
}

/// Poll the provider until the job is terminal, or until the poll budget runs out.
///
/// The budget exists because polling holds a lease. A provider still rendering after the budget is
/// not stuck; the job id is on the row, so the retry resumes from it.
async fn poll_until_terminal(
    context: &WorkerContext,
    id: &ProviderJobId,
) -> WorkerResult<Vec<VideoOutput>> {
    let mut polls = 0_u32;
    loop {
        if polls >= context.config.publish_poll_limit() {
            return Err(WorkerError::deferred(
                format!("{} is still rendering this job", context.video.name()),
                context.publish_backoff.cap(),
            ));
        }
        polls += 1;
        context
            .sleeper
            .sleep(context.publish_backoff.delay(
                i32::try_from(polls).unwrap_or(i32::MAX),
                context.entropy.as_ref(),
            ))
            .await;

        let state = context.video.poll(id).await?;
        if state.is_terminal() {
            // `into_outputs` turns a failed provider job into a terminal `ProviderError`, and so
            // into a refund, in one place.
            return Ok(state.into_outputs()?);
        }
    }
}

/// The video among a finished job's outputs.
fn primary_video(outputs: &[VideoOutput]) -> WorkerResult<&VideoOutput> {
    outputs
        .iter()
        .find(|output| output.kind == VideoOutputKind::Video)
        .ok_or_else(|| {
            WorkerError::Provider(ProviderError::Malformed {
                provider: "video",
                detail: "a finished influencer render returned no video".to_owned(),
            })
        })
}

/// What the video row records for a finished render.
///
/// Billing is per second of delivered video, so the provider's duration wins when it reports one;
/// `requested_s` is the fallback.
fn ready_video(outputs: &[VideoOutput], requested_s: i32) -> WorkerResult<ReadyVideo> {
    let video = primary_video(outputs)?;
    let thumbnail = outputs
        .iter()
        .find(|output| output.kind == VideoOutputKind::Thumbnail)
        .map(|output| output.url.clone());

    // Rounded *up*: a 10.4-second clip is eleven seconds of delivered video, and the ledger must
    // reconcile with the rows.
    let delivered_s = video
        .duration_ms
        .map(|ms| i32::try_from(ms.div_ceil(1_000)).unwrap_or(i32::MAX))
        .filter(|seconds| *seconds > 0)
        .unwrap_or(requested_s)
        .max(1);

    Ok(ReadyVideo {
        video_url: video.url.clone(),
        thumbnail_url: thumbnail,
        duration_s: delivered_s,
        // Computed from the delivered duration through the same `UsageKind` the reservation used,
        // so the price exists once.
        usage_micros: UsageKind::InfluencerVideoPerSecond
            .cost(u32::try_from(delivered_s).unwrap_or(u32::MAX)),
    })
}

/// The line a preview clip speaks.
///
/// The character's own name and description, so the preview shows the presenter that was described.
fn preview_script(name: &str, description: Option<&str>) -> String {
    match description.map(str::trim).filter(|value| !value.is_empty()) {
        Some(about) => format!("Hi, I'm {name}. {about}"),
        None => format!("Hi, I'm {name}. Here's what I sound like."),
    }
}

/// Pick a voice for a new character.
///
/// Deterministic: the catalogue is sorted by id first, so a reclaim picks the same voice. Returns
/// `None` if the provider does not answer. Gender matches a voice's free-text tags; language is a
/// prefix match, so `en` selects `en-US`.
async fn choose_voice(
    context: &WorkerContext,
    gender: Option<&str>,
    language: &str,
) -> Option<String> {
    let mut voices = match context.speech.voices().await {
        Ok(voices) => voices,
        Err(error) => {
            tracing::warn!(%error, "the voice catalogue could not be read; the preview will use the provider default");
            return None;
        }
    };
    voices.sort_by(|a, b| a.id.cmp(&b.id));

    let wanted = gender
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase);
    let language = language.to_lowercase();

    let speaks = |voice: &Voice| {
        let tag = voice.language.to_lowercase();
        tag.split(['-', '_']).next().unwrap_or(&tag)
            == language.split(['-', '_']).next().unwrap_or(&language)
    };
    let matches_gender = |voice: &Voice| match wanted.as_deref() {
        Some(want) => voice.tags.iter().any(|tag| tag.to_lowercase() == want),
        None => false,
    };

    // Both, then language alone, then anything. A presenter described as female must not get a
    // male voice while a female one exists in another language.
    voices
        .iter()
        .find(|voice| speaks(voice) && matches_gender(voice))
        .or_else(|| voices.iter().find(|voice| speaks(voice)))
        .or_else(|| voices.first())
        .map(|voice| voice.id.clone())
}

/// The aspect ratio an influencer clip is rendered at.
///
/// Every format here is 9:16 except `grid2x2`, and a talking head is never that one.
pub const INFLUENCER_RATIO: Ratio = Ratio::R9x16;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::ports::{InfluencerSubject, VideoSubject};
    use looptake_core::VideoStatus;
    use looptake_providers::SpeechProvider as _;

    fn influencer_id(n: u128) -> InfluencerId {
        InfluencerId::from_uuid(uuid::Uuid::from_u128(0x9000 + n))
    }

    fn video_id(n: u128) -> VideoId {
        VideoId::from_uuid(uuid::Uuid::from_u128(0xa000 + n))
    }

    fn seed_influencer(h: &Harness, id: InfluencerId, gender: Option<&str>) {
        h.store.seed_influencer(
            team(),
            InfluencerSubject {
                id,
                workspace_id: workspace(),
                name: "Mara".to_owned(),
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                description: Some("Shop owner turned operations nerd.".to_owned()),
                gender: gender.map(ToOwned::to_owned),
                age: Some(34),
                ethnicity: None,
                voice_id: None,
                status: VideoStatus::Queued,
                provider_job_id: None,
            },
        );
    }

    fn preview_job(id: InfluencerId) -> Job {
        job(
            JobKind::InfluencerPreview,
            Some(team()),
            serde_json::json!({ "influencerId": id }),
        )
    }

    fn video_job(influencer: InfluencerId, video: VideoId) -> Job {
        job(
            JobKind::InfluencerVideo,
            Some(team()),
            serde_json::json!({ "influencerId": influencer, "videoId": video }),
        )
    }

    #[tokio::test]
    async fn a_preview_renders_and_lands_on_the_row_with_a_voice() {
        // `POST /influencers` uses the plan, so the preview must actually render.
        let h = Harness::new();
        let id = influencer_id(1);
        seed_influencer(&h, id, Some("female"));

        let result = run_preview(&h.context, &preview_job(id))
            .await
            .expect("the preview renders");
        assert!(
            result["previewVideoUrl"]
                .as_str()
                .is_some_and(|url| !url.is_empty())
        );

        let row = h.store.influencer_row(id).expect("the influencer row");
        assert_eq!(row.subject.status, VideoStatus::Ready);
        assert!(row.preview_video_url.is_some());
        // The character acquired a voice, which is what every later video is spoken in.
        assert!(
            row.subject.voice_id.is_some(),
            "the preview is where a character acquires its voice"
        );
    }

    #[tokio::test]
    async fn a_provider_that_refuses_the_face_fails_terminally_so_the_usage_is_released() {
        // Terminal, so the runtime buries it at once and queues the refund instead of backing off.
        let h = Harness::new();
        let id = influencer_id(2);
        seed_influencer(&h, id, None);
        h.video.push_submit_error(ProviderError::ContentRefused {
            provider: "video",
            reason: "the reference image was rejected".to_owned(),
        });

        let error = run_preview(&h.context, &preview_job(id))
            .await
            .expect_err("the provider refused");
        assert!(!error.is_retriable(), "{error:?}");
        assert!(error.releases_usage(), "{error:?}");
    }

    #[tokio::test]
    async fn a_reclaimed_preview_polls_rather_than_submitting_a_second_render() {
        let h = Harness::new();
        let id = influencer_id(3);
        seed_influencer(&h, id, None);

        run_preview(&h.context, &preview_job(id))
            .await
            .expect("first");
        assert_eq!(h.video.job_count(), 1);

        let error = run_preview(&h.context, &preview_job(id))
            .await
            .expect_err("already finished");
        assert!(error.completes_job(), "{error:?}");
        assert_eq!(h.video.job_count(), 1, "a second render was submitted");
    }

    #[tokio::test]
    async fn a_video_is_billed_for_the_delivered_duration_not_the_requested_one() {
        // Usage is counted per second of finished video, so `ready` must carry the real length.
        let h = Harness::new();
        let influencer = influencer_id(4);
        let video = video_id(4);
        seed_influencer(&h, influencer, Some("female"));
        h.store.seed_video(
            team(),
            VideoSubject {
                id: video,
                workspace_id: workspace(),
                influencer_id: influencer,
                script: "A stockout does not cost you one sale.".to_owned(),
                language: "en".to_owned(),
                duration_s: 12,
                status: VideoStatus::Queued,
                usage_micros: UsageKind::InfluencerVideoPerSecond.cost(12),
                provider_job_id: None,
            },
        );

        let result = run_video(&h.context, &video_job(influencer, video))
            .await
            .expect("the video renders");
        let row = h.store.video_row(video).expect("the video row");
        assert_eq!(row.subject.status, VideoStatus::Ready);
        assert!(row.video_url.is_some());
        // Whatever the provider delivered, the charge is per second of it.
        let delivered = row.subject.duration_s;
        assert_eq!(
            row.subject.usage_micros,
            UsageKind::InfluencerVideoPerSecond.cost(u32::try_from(delivered).unwrap_or(0)),
            "the charge and the delivered duration disagree"
        );
        assert_eq!(result["durationS"], serde_json::json!(delivered));
    }

    #[tokio::test]
    async fn a_submission_that_landed_during_the_claim_is_polled_rather_than_paid_for_twice() {
        // The concurrent case: a worker that submitted between this attempt's first read and its
        // claim left an id this attempt must see, or it pays the per-second provider twice and
        // overwrites the winner's output.
        use looptake_providers::VideoProvider as _;

        let h = Harness::new();
        let influencer = influencer_id(7);
        let video = video_id(7);
        seed_influencer(&h, influencer, Some("female"));
        h.store.seed_video(
            team(),
            VideoSubject {
                id: video,
                workspace_id: workspace(),
                influencer_id: influencer,
                script: "A stockout does not cost you one sale.".to_owned(),
                language: "en".to_owned(),
                duration_s: 20,
                status: VideoStatus::Queued,
                usage_micros: UsageKind::InfluencerVideoPerSecond.cost(20),
                provider_job_id: None,
            },
        );

        // The other worker's render: really submitted, so the id names a job the provider has.
        let winner = h
            .video
            .submit(&VideoJobSpec::TalkingHead {
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                script: "A stockout does not cost you one sale.".to_owned(),
                voice_id: "default".to_owned(),
                language: "en".to_owned(),
                background_url: None,
                duration_s: 20,
            })
            .await
            .expect("the other worker submitted");
        assert_eq!(h.video.job_count(), 1);
        h.store.submit_between_read_and_claim(winner.as_str());

        let result = run_video(&h.context, &video_job(influencer, video))
            .await
            .expect("the video finishes");

        assert_eq!(
            h.video.job_count(),
            1,
            "a talking head was bought twice at the provider"
        );
        assert_eq!(
            result["providerJobId"],
            serde_json::json!(winner.as_str()),
            "the row's id is the one to poll, not this attempt's own"
        );
        let row = h.store.video_row(video).expect("the video row");
        assert_eq!(row.subject.status, VideoStatus::Ready);
    }

    #[tokio::test]
    async fn a_preview_submitted_during_the_claim_is_polled_rather_than_paid_for_twice() {
        // The same window on the preview: a second render at the provider either way.
        use looptake_providers::VideoProvider as _;

        let h = Harness::new();
        let id = influencer_id(8);
        seed_influencer(&h, id, None);

        let winner = h
            .video
            .submit(&VideoJobSpec::TalkingHead {
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                script: "Hi, I'm Mara.".to_owned(),
                voice_id: "default".to_owned(),
                language: "en".to_owned(),
                background_url: None,
                duration_s: PREVIEW_DURATION_S,
            })
            .await
            .expect("the other worker submitted");
        h.store.submit_between_read_and_claim(winner.as_str());

        let result = run_preview(&h.context, &preview_job(id))
            .await
            .expect("the preview finishes");

        assert_eq!(h.video.job_count(), 1, "a second preview was submitted");
        assert_eq!(result["providerJobId"], serde_json::json!(winner.as_str()));
    }

    #[tokio::test]
    async fn a_video_whose_job_names_another_influencer_is_terminal() {
        // Acting on either would render one customer's script in another character's face.
        let h = Harness::new();
        let influencer = influencer_id(5);
        let other = influencer_id(6);
        let video = video_id(5);
        seed_influencer(&h, influencer, None);
        seed_influencer(&h, other, None);
        h.store.seed_video(
            team(),
            VideoSubject {
                id: video,
                workspace_id: workspace(),
                influencer_id: influencer,
                script: "Hello.".to_owned(),
                language: "en".to_owned(),
                duration_s: 10,
                status: VideoStatus::Queued,
                usage_micros: 50,
                provider_job_id: None,
            },
        );

        let error = run_video(&h.context, &video_job(other, video))
            .await
            .expect_err("the rows disagree");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_female_presenter_is_not_given_a_male_voice() {
        // The match is on free-text tags. A wrong match produces a paid-for video in the wrong voice.
        let h = Harness::new();
        let voices = h.speech.voices().await.expect("the catalogue");
        let chosen = choose_voice(&h.context, Some("male"), "en")
            .await
            .expect("a voice");
        let voice = voices
            .iter()
            .find(|voice| voice.id == chosen)
            .expect("the chosen voice is in the catalogue");
        assert!(
            voice.tags.iter().any(|tag| tag == "male"),
            "{voice:?} was chosen for a male presenter"
        );
    }

    #[tokio::test]
    async fn the_voice_choice_is_the_same_on_every_attempt() {
        // A reclaim that picked a different voice would give one presenter two voices.
        let h = Harness::new();
        let first = choose_voice(&h.context, Some("female"), "en").await;
        let second = choose_voice(&h.context, Some("female"), "en").await;
        assert_eq!(first, second);
        assert!(first.is_some());
    }

    #[test]
    fn a_provider_that_reports_no_duration_is_billed_for_what_was_reserved() {
        // Not for zero. A zero-second video is a free render, and a customer who received one
        // would have been charged for it at creation and refunded for nothing.
        let ready = ready_video(
            &[VideoOutput {
                kind: VideoOutputKind::Video,
                url: "https://cdn.example/clip.mp4".to_owned(),
                duration_ms: None,
            }],
            12,
        )
        .expect("a ready video");
        assert_eq!(ready.duration_s, 12);
        assert_eq!(
            ready.usage_micros,
            UsageKind::InfluencerVideoPerSecond.cost(12)
        );
    }

    #[test]
    fn a_partial_second_is_billed_as_a_whole_one() {
        // 10.4 seconds is eleven seconds of delivered video.
        let ready = ready_video(
            &[VideoOutput {
                kind: VideoOutputKind::Video,
                url: "https://cdn.example/clip.mp4".to_owned(),
                duration_ms: Some(10_400),
            }],
            10,
        )
        .expect("a ready video");
        assert_eq!(ready.duration_s, 11);
    }

    #[test]
    fn an_output_set_with_no_video_is_a_provider_fault() {
        let error = ready_video(
            &[VideoOutput {
                kind: VideoOutputKind::Thumbnail,
                url: "https://cdn.example/poster.png".to_owned(),
                duration_ms: None,
            }],
            10,
        )
        .expect_err("no video");
        assert!(matches!(error, WorkerError::Provider(_)), "{error:?}");
    }

    #[test]
    fn the_preview_line_names_the_character() {
        assert!(preview_script("Mara", Some("Shop owner.")).starts_with("Hi, I'm Mara."));
        assert!(preview_script("Mara", Some("   ")).contains("what I sound like"));
    }
}
