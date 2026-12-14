//! Long video to shorts, run as a `video.create` job on a `clip` creation.
//!
//! Stages: ingest (fetch the media), transcribe (audio to timed text), select (the agent picks
//! moments), cut (ffmpeg cuts, reframes to 9:16 and burns captions). Each clip is a content row
//! with a viral score. Usage is per started minute of source; what is not used is released.

use std::path::{Path, PathBuf};

use bytes::Bytes;
use looptake_agent::clips::{MAX_CLIP_MS, Moment, pick_moments, words_in};
use looptake_core::{ContentId, Format, GenerationId, TeamId, UsageKind};
use looptake_db::content::MediaAsset;
use looptake_db::creations::Creation;
use looptake_providers::{TranscribeRequest, TranscriptSegment};
use looptake_render::{ClipCaptionStyle, ClipError, CutSpec, ass_captions};
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde_json::{Value, json};

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::ports::{ReadyRender, RenderClaim, Settlement, UsageSubject};

/// Billing minutes for a source of `duration_ms`: every started minute.
#[must_use]
pub fn minutes_for(duration_ms: u32) -> u32 {
    duration_ms.div_ceil(60_000).max(1)
}

#[allow(clippy::needless_pass_by_value)]
fn clip_error(error: ClipError) -> WorkerError {
    WorkerError::payload(format!("clip: {error}"))
}

/// Keeps two jobs' scratch directories apart when ids repeat (seeded test entropy).
static SCRATCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A scratch directory removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn stage(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    stage: &str,
    progress: i32,
) -> WorkerResult<()> {
    stage.clone_into(&mut row.stage);
    row.progress = row.progress.max(progress);
    *row = context.creations.save_creation(team, row).await?;
    Ok(())
}

fn source_url(row: &Creation) -> WorkerResult<String> {
    row.source
        .as_ref()
        .and_then(|s| s["mediaUrl"].as_str())
        .map(ToOwned::to_owned)
        .ok_or_else(|| WorkerError::payload("a clip creation has no media URL"))
}

fn transcript_of(row: &Creation) -> Option<(Vec<TranscriptSegment>, u32)> {
    let brief = row.brief.as_ref()?;
    let segments = serde_json::from_value(brief["transcript"].clone()).ok()?;
    let duration = u32::try_from(brief["durationMs"].as_u64()?).ok()?;
    Some((segments, duration))
}

pub async fn make(context: &WorkerContext, team: TeamId, mut row: Creation) -> WorkerResult<Value> {
    "running".clone_into(&mut row.status);
    let n = SCRATCH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "looptake-clip-{}-{}-{n}",
        context.uuid(),
        std::process::id()
    ));
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| WorkerError::payload(format!("clip scratch dir: {e}")))?;
    let scratch = Scratch(dir);

    // Ingest. The source is fetched again on a retry; nothing is charged until the end.
    stage(context, team, &mut row, "ingest", 5).await?;
    let fetched = context.remote_media.fetch(&source_url(&row)?).await?;
    if !fetched.media_type.is_video() {
        return Err(WorkerError::payload("the media is not a video"));
    }
    let input = scratch
        .0
        .join(format!("source.{}", fetched.media_type.extension()));
    write(&input, &fetched.bytes).await?;
    drop(fetched);

    let (segments, duration_ms) = if let Some(found) = transcript_of(&row) {
        found
    } else {
        let audio = scratch.0.join("audio.mp3");
        let duration_ms = context
            .clipper
            .extract_audio(&input, &audio)
            .await
            .map_err(clip_error)?;
        let needed = UsageKind::ClipMinute.cost(minutes_for(duration_ms));
        if needed > row.reserved_micros {
            return Err(WorkerError::payload(format!(
                "this video is {} minutes and needs {needed} micro-USD of usage; {} were reserved",
                minutes_for(duration_ms),
                row.reserved_micros
            )));
        }
        stage(context, team, &mut row, "transcribe", 15).await?;
        let bytes = tokio::fs::read(&audio)
            .await
            .map_err(|e| WorkerError::payload(format!("clip audio: {e}")))?;
        let transcript = context
            .transcriber
            .transcribe(&TranscribeRequest {
                audio: bytes,
                format: "mp3".to_owned(),
                language: Some(row.language.clone()).filter(|l| l != "auto"),
                duration_ms,
            })
            .await?;
        row.brief = Some(json!({
            "transcript": transcript.segments,
            "durationMs": duration_ms,
            "language": transcript.language,
        }));
        if let Some(source) = row.source.as_mut() {
            source["durationMs"] = json!(duration_ms);
        }
        stage(context, team, &mut row, "select", 35).await?;
        (transcript.segments, duration_ms)
    };

    if row.outputs.as_array().is_none_or(Vec::is_empty) {
        select_and_record(context, team, &mut row, &segments, duration_ms).await?;
    }

    // Cut.
    let style = ClipCaptionStyle::from_kit(
        context
            .brand_kits
            .brand_kit(team, row.workspace_id)
            .await?
            .as_ref(),
    );
    let fonts = context.clipper.fonts_dir().await;
    let outputs: Vec<Value> = row.outputs.as_array().cloned().unwrap_or_default();
    let share = 55 / i32::try_from(outputs.len().max(1)).unwrap_or(1);
    let mut done = Vec::with_capacity(outputs.len());
    for (index, output) in outputs.iter().enumerate() {
        let progress = 40 + share * i32::try_from(index).unwrap_or(0);
        stage(context, team, &mut row, "cut", progress).await?;
        let finished = cut_one(
            context,
            team,
            &row,
            output.clone(),
            &segments,
            &input,
            &scratch.0,
            &style,
            fonts.as_deref(),
        )
        .await?;
        done.push(finished);
        row.outputs = Value::Array(
            done.iter()
                .cloned()
                .chain(outputs.iter().skip(done.len()).cloned())
                .collect(),
        );
        row = context.creations.save_creation(team, &row).await?;
    }

    let spent = UsageKind::ClipMinute
        .cost(minutes_for(duration_ms))
        .min(row.reserved_micros);
    let unused = row.reserved_micros - spent;
    let mut refunded = 0;
    if unused > 0 {
        let request = Settlement {
            entry_id: context.uuid(),
            total: spent,
            subject: UsageSubject::Creation,
            ref_id: row.id,
            note: Some("Minutes of source this clip run did not use".to_owned()),
        };
        refunded = context.usage.settle(team, &request).await?.released();
    }
    row.usage_micros = spent;
    "ready".clone_into(&mut row.status);
    "done".clone_into(&mut row.stage);
    row.progress = 100;
    row.error = None;
    row = context.creations.save_creation(team, &row).await?;

    super::webhook::emit(
        context,
        team,
        row.workspace_id,
        "video.ready",
        row.id,
        json!({ "videoId": row.id, "outputs": row.outputs, "viralScore": row.viral_score }),
    )
    .await;

    Ok(json!({
        "creationId": row.id,
        "clips": row.outputs.as_array().map_or(0, Vec::len),
        "usedMicros": spent,
        "releasedMicros": refunded,
    }))
}

async fn write(path: &Path, bytes: &[u8]) -> WorkerResult<()> {
    tokio::fs::write(path, bytes)
        .await
        .map_err(|e| WorkerError::payload(format!("clip file: {e}")))
}

async fn select_and_record(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    segments: &[TranscriptSegment],
    duration_ms: u32,
) -> WorkerResult<()> {
    let count = usize::try_from(row.count).unwrap_or(1);
    let max_ms = u32::try_from(row.length_s)
        .unwrap_or(60)
        .saturating_mul(1_000)
        .min(MAX_CLIP_MS);
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let moments = pick_moments(&meter, segments, count, max_ms, duration_ms, &row.language).await;
    crate::jobs::record_language_model(context, team, row.workspace_id, "clips.moments", &meter)
        .await;
    let moments: Vec<Moment> = moments?;
    if moments.is_empty() {
        return Err(WorkerError::payload(
            "no moment of 15 seconds or more was found in this video",
        ));
    }
    let ids: Vec<GenerationId> = moments
        .iter()
        .map(|_| GenerationId::from_uuid(context.uuid()))
        .collect();
    let news: Vec<looptake_db::generations::NewGeneration> = moments
        .iter()
        .zip(&ids)
        .map(|(moment, id)| looptake_db::generations::NewGeneration {
            id: *id,
            workspace_id: row.workspace_id,
            format: Format::Ugc,
            caption: moment.hook.clone(),
            post_caption: moment.title.clone(),
            hashtags: Vec::new(),
            why: Some(moment.reason.clone()),
            angle: None,
            deck: None,
            automation_id: None,
            influencer_id: None,
            remix_source_id: None,
            score: Some(i32::from(moment.viral_score)),
            review: None,
        })
        .collect();
    let pairs: Vec<(GenerationId, ContentId)> = ids
        .iter()
        .map(|id| (*id, ContentId::from_uuid(context.uuid())))
        .collect();
    let contents = context
        .creations
        .record_creation(team, &news, &pairs)
        .await?;
    row.chosen_format = Some("clip".to_owned());
    row.viral_score = moments.first().map(|m| i32::from(m.viral_score));
    row.hooks = Value::Array(
        moments
            .iter()
            .zip(&ids)
            .map(|(m, id)| {
                json!({
                    "generationId": id,
                    "text": m.hook,
                    "score": m.hook_strength,
                    "viralScore": m.viral_score,
                    "chosen": true,
                    "withheld": false,
                })
            })
            .collect(),
    );
    row.outputs = Value::Array(
        moments
            .iter()
            .zip(&ids)
            .zip(&contents)
            .map(|((m, id), content)| {
                json!({
                    "contentId": content.id,
                    "generationId": id,
                    "hook": m.hook,
                    "title": m.title,
                    "postCaption": m.title,
                    "reason": m.reason,
                    "startMs": m.start_ms,
                    "endMs": m.end_ms,
                    "viralScore": m.viral_score,
                    "previewUrl": null,
                    "thumbnailUrl": null,
                    "durationMs": null,
                })
            })
            .collect(),
    );
    stage(context, team, row, "cut", 40).await
}

#[allow(clippy::too_many_arguments)]
async fn cut_one(
    context: &WorkerContext,
    team: TeamId,
    row: &Creation,
    mut output: Value,
    segments: &[TranscriptSegment],
    input: &Path,
    dir: &Path,
    style: &ClipCaptionStyle,
    fonts: Option<&Path>,
) -> WorkerResult<Value> {
    if output["previewUrl"].is_string() {
        return Ok(output);
    }
    let content_id: ContentId = serde_json::from_value(output["contentId"].clone())
        .map_err(|_| WorkerError::payload("a clip has no content id"))?;
    let start_ms = u32::try_from(output["startMs"].as_u64().unwrap_or(0)).unwrap_or(0);
    let end_ms = u32::try_from(output["endMs"].as_u64().unwrap_or(0)).unwrap_or(0);
    let content = context.content.load(team, content_id).await?;
    if context.content.begin_render(team, content_id).await? != RenderClaim::Proceed {
        let content = context.content.load(team, content_id).await?;
        output["previewUrl"] = json!(content.output_url);
        output["thumbnailUrl"] = json!(content.thumbnail_url);
        output["durationMs"] = json!(content.duration_ms);
        return Ok(output);
    }

    let stem = content_id.as_uuid().to_string();
    let captions = match ass_captions(words_in(segments, start_ms, end_ms), style) {
        Some(ass) => {
            let path = dir.join(format!("{stem}.ass"));
            write(&path, ass.as_bytes()).await?;
            Some(path)
        }
        None => None,
    };
    let video = dir.join(format!("{stem}.mp4"));
    let poster = dir.join(format!("{stem}.png"));
    let spec = CutSpec {
        input: input.to_path_buf(),
        output: video.clone(),
        start_ms,
        end_ms,
        captions,
        fonts_dir: fonts.map(Path::to_path_buf),
    };
    let duration = end_ms.saturating_sub(start_ms);
    let cut = async {
        context.clipper.cut(&spec).await?;
        context.clipper.poster(&video, &poster, duration / 3).await
    }
    .await;
    if let Err(error) = cut {
        let _ = context
            .content
            .fail_render(team, content_id, &error.to_string())
            .await;
        return Err(clip_error(error));
    }
    let mut video_bytes = tokio::fs::read(&video)
        .await
        .map(Bytes::from)
        .map_err(|e| WorkerError::payload(format!("clip output: {e}")))?;
    let mut poster_bytes = Bytes::from(tokio::fs::read(&poster).await.unwrap_or_default());
    if super::mark::applies(context, team).await? {
        video_bytes = super::mark::stamp(context, video_bytes).await?;
        if !poster_bytes.is_empty() {
            poster_bytes = super::mark::stamp(context, poster_bytes).await?;
        }
    }

    let video_key = StorageKey::new(
        team,
        row.workspace_id,
        ObjectKind::Render,
        content.id.as_uuid(),
        &format!("clip-{stem}.mp4"),
    )?;
    let options = PutOptions::for_key(&video_key).with_content_type("video/mp4")?;
    context
        .objects
        .put(&video_key, video_bytes, &options)
        .await?;
    let video_url = super::render::reachable_url(context, &video_key).await?;
    let mut media = vec![MediaAsset {
        kind: "video".to_owned(),
        url: video_url.clone(),
        width: Some(looptake_render::clip::CLIP_WIDTH),
        height: Some(looptake_render::clip::CLIP_HEIGHT),
        duration_ms: Some(duration),
        frame_ms: None,
    }];
    let mut thumbnail_url = None;
    if !poster_bytes.is_empty() {
        let poster_key = super::render::poster_key(&video_key)?;
        context
            .objects
            .put(&poster_key, poster_bytes, &PutOptions::for_key(&poster_key))
            .await?;
        let url = super::render::reachable_url(context, &poster_key).await?;
        media.push(MediaAsset {
            kind: "image".to_owned(),
            url: url.clone(),
            width: Some(looptake_render::clip::CLIP_WIDTH),
            height: Some(looptake_render::clip::CLIP_HEIGHT),
            duration_ms: None,
            // Where the poster was cut, so publish sends it as the cover.
            frame_ms: Some(duration / 3),
        });
        thumbnail_url = Some(url);
    }
    let ready = ReadyRender {
        media,
        output_url: video_url.clone(),
        thumbnail_url: thumbnail_url.clone(),
        storage_key: video_key.to_path(),
        duration_ms: Some(i32::try_from(duration).unwrap_or(i32::MAX)),
        at: context.now(),
    };
    context
        .content
        .finish_render(team, content_id, &ready)
        .await?;
    output["previewUrl"] = json!(video_url);
    output["thumbnailUrl"] = json!(thumbnail_url);
    output["durationMs"] = json!(duration);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use looptake_core::ChatTask;
    use looptake_providers::Transcript;
    use uuid::Uuid;

    const URL: &str = "https://cdn.example.com/talk.mp4";

    fn mp4() -> Vec<u8> {
        b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2\0\0\0\x08free".to_vec()
    }

    fn seeded(h: &Harness, reserved: i64) -> Uuid {
        let id = Uuid::from_u128(91);
        let mut new = looptake_db::creations::NewCreation::prompt(
            id,
            workspace(),
            "Clips from talk.mp4".to_owned(),
            60,
            2,
        );
        new.kind = looptake_db::creations::KIND_CLIP.to_owned();
        new.source = Some(json!({ "mediaUrl": URL }));
        new.reserved_micros = reserved;
        h.store
            .seed_creation(team(), Creation::queued(&new, h.now()));
        // What the API reserved when it accepted the request, which the settle releases from.
        h.store.reserve_usage(
            team(),
            &looptake_db::usage::NewUsage::new(
                Uuid::from_u128(92),
                looptake_core::UsageKind::ClipMinute,
                looptake_core::Lane::Metered,
                reserved,
                Some(id),
                looptake_db::creations::REF_KIND,
            ),
        );
        h.remote_media.insert(URL, mp4());
        h.transcriber.push(Ok(Transcript {
            segments: (0..30)
                .map(|i| TranscriptSegment {
                    start_ms: i * 5_000,
                    end_ms: i * 5_000 + 5_000,
                    text: format!("Line {i} of the talk is here."),
                })
                .collect(),
            language: Some("en".to_owned()),
            model: "test".to_owned(),
        }));
        h.chat.push_json(
            ChatTask::ScriptWriting,
            json!({"moments": [
                {"start": 10, "end": 40, "title": "One", "hook": "Nobody tells you this",
                 "hookStrength": 90, "payoff": 80, "reason": "Tip."},
                {"start": 60, "end": 90, "title": "Two", "hook": "Stop doing this",
                 "hookStrength": 70, "payoff": 70, "reason": "Turn."}
            ]}),
        );
        id
    }

    #[test]
    fn minutes_are_rounded_up() {
        assert_eq!(minutes_for(1), 1);
        assert_eq!(minutes_for(60_000), 1);
        assert_eq!(minutes_for(60_001), 2);
    }

    #[tokio::test]
    async fn a_long_video_becomes_scored_clips() {
        let h = Harness::new();
        let id = seeded(&h, 380_000);
        let result = crate::jobs::creation::run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("clips are made");
        assert_eq!(result["clips"], 2);
        assert_eq!(
            result["usedMicros"], 115_002,
            "150 s is three started minutes"
        );
        assert_eq!(result["releasedMicros"], 264_998);

        let row = h.store.creation_row(id).expect("row");
        assert_eq!(row.status, "ready");
        assert_eq!(row.outputs[0]["startMs"], 10_000);
        assert!(row.outputs[0]["previewUrl"].is_string());
        assert!(row.viral_score.is_some_and(|v| v > 0));
        let cuts = h.clipper.cuts();
        assert_eq!(cuts.len(), 2);
        assert_eq!((cuts[0].start_ms, cuts[0].end_ms), (10_000, 40_000));
        assert!(cuts[0].captions.is_some(), "captions are burned");
    }

    #[tokio::test]
    async fn a_source_longer_than_the_reservation_fails() {
        let h = Harness::new();
        let id = seeded(&h, 76_668);
        let error = crate::jobs::creation::run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect_err("over the reservation");
        assert!(
            error.to_string().contains("needs 115002 micro-USD"),
            "{error}"
        );
        assert_eq!(
            h.store.creation_row(id).map(|r| r.status),
            Some("failed".to_owned())
        );
    }
}
