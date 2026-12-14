//! The render stage: the timeline drawn through the deck renderer, the sound mixed beside it,
//! and the files written: the MP4, the poster, the captions and the stems.

use bytes::Bytes;
use looptake_core::TeamId;
use looptake_core::production::{Output, Production, Stage, Status};
use looptake_db::jobs::Job;
use looptake_render::sequence::{self, AudioPlan};
use looptake_render::{AudioInput, AudioKind, RenderAssets, render_deck};
use looptake_storage::{ObjectKind, PutOptions, StorageKey};

use super::super::lab_audio::{Scratch, clip_error, write};
use super::{begin, give_up_or_retry, still, update};
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

pub(super) async fn render(
    context: &WorkerContext,
    job: &Job,
    team: TeamId,
    production: &Production,
) -> WorkerResult<Production> {
    let (production, Some(runs)) = begin(context, team, production, Stage::Render).await? else {
        return context.productions.production(team, production.id).await;
    };
    match draw(context, team, &production).await {
        Ok(output) => {
            update(context, team, production.id, |production| {
                if !still(production, Stage::Render, Status::Running, runs) {
                    return false;
                }
                production.output = Some(output.clone());
                let _ = production.stages.finish(Stage::Render);
                true
            })
            .await
        }
        Err(error) => {
            give_up_or_retry(
                context,
                job,
                team,
                production.id,
                Stage::Render,
                runs,
                error,
            )
            .await
        }
    }
}

/// A file of the render, in the bucket, and its URL.
pub(super) async fn put(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
    kind: ObjectKind,
    name: &str,
    bytes: Bytes,
    content_type: Option<&str>,
) -> WorkerResult<String> {
    let key = StorageKey::new(team, production.workspace_id, kind, production.id, name)?;
    let mut options = PutOptions::for_key(&key);
    if let Some(content_type) = content_type {
        options = options.with_content_type(content_type)?;
    }
    context.objects.put(&key, bytes, &options).await?;
    super::super::render::reachable_url(context, &key).await
}

/// Draw the timeline: the sound mixed beside the deck, then the frames.
async fn draw(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
) -> WorkerResult<Output> {
    let timeline = production
        .timeline
        .as_ref()
        .ok_or_else(|| WorkerError::payload("There is no edit to render. Run the edit first."))?;
    let deck = sequence::compile(timeline).map_err(WorkerError::payload)?;
    let plan = AudioPlan::of(timeline);
    let hash = sequence::content_hash(&deck, &plan);
    let words = sequence::captions(timeline).map_err(WorkerError::payload)?;
    let scratch = Scratch::new(context).await?;
    let (audio, tracks) = mix(context, &scratch, &plan).await?;
    let mut assets = RenderAssets::new(context.fonts.as_ref(), context.media.as_ref())
        .with_footage(context.footage.as_ref())
        .with_captions(&words)
        .marked(super::super::mark::applies(context, team).await?);
    if let Some(audio) = audio {
        assets = assets.with_audio(audio);
    }
    let output = render_deck(&deck, &assets, context.encoder.as_ref()).await?;
    // A clean render of the same edit never shares a URL with a marked one.
    let stem = if output.marked {
        format!("{hash}-marked")
    } else {
        hash.clone()
    };
    let video_url = put(
        context,
        team,
        production,
        ObjectKind::Render,
        &format!("{stem}.mp4"),
        Bytes::from(output.video.bytes.clone()),
        Some(output.video.content_type),
    )
    .await?;
    let poster_url = put(
        context,
        team,
        production,
        ObjectKind::Thumbnail,
        &format!("{stem}.png"),
        Bytes::from(output.poster.bytes.clone()),
        None,
    )
    .await?;
    let (srt_url, vtt_url) = if timeline.voice.is_empty() {
        (None, None)
    } else {
        let srt = put(
            context,
            team,
            production,
            ObjectKind::Render,
            &format!("{hash}.srt"),
            Bytes::from(sequence::srt(timeline)),
            Some("text/plain"),
        )
        .await?;
        let vtt = put(
            context,
            team,
            production,
            ObjectKind::Render,
            &format!("{hash}.vtt"),
            Bytes::from(sequence::vtt(timeline)),
            Some("text/vtt"),
        )
        .await?;
        (Some(srt), Some(vtt))
    };
    let mut stems = Vec::with_capacity(tracks.len());
    for (track, path) in tracks {
        let bytes = super::super::lab_audio::read(&path).await?;
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("wav");
        let url = put(
            context,
            team,
            production,
            ObjectKind::Render,
            &format!("{hash}-{track}.{extension}"),
            bytes,
            None,
        )
        .await?;
        stems.push(looptake_core::production::Stem {
            track: track.to_owned(),
            url,
        });
    }
    Ok(Output {
        video_url,
        poster_url: Some(poster_url),
        duration_ms: output.video.duration_ms,
        content_hash: hash,
        srt_url,
        vtt_url,
        stems,
    })
}

/// The sound of the render: the voice clips laid at their times, the music looped and ducked
/// under them, and each track on its own as a stem. `None` for a silent timeline.
async fn mix(
    context: &WorkerContext,
    scratch: &Scratch,
    plan: &AudioPlan,
) -> WorkerResult<(Option<AudioInput>, Vec<(&'static str, std::path::PathBuf)>)> {
    if plan.is_silent() {
        return Ok((None, Vec::new()));
    }
    let mut pieces = Vec::with_capacity(plan.voice.len());
    for (index, (url, at_ms)) in plan.voice.iter().enumerate() {
        let fetched = context.remote_media.fetch_sound(url).await?;
        let path = scratch.path(&format!("line-{index}.audio"));
        write(&path, &fetched.bytes).await?;
        pieces.push((path, *at_ms));
    }
    for (index, (sound, at_ms)) in plan.sfx.iter().enumerate() {
        let path = scratch.path(&format!("sfx-{index}-{}.wav", sound.name()));
        write(&path, &looptake_render::sfx::synth::wav(*sound)).await?;
        pieces.push((path, *at_ms));
    }
    let voice = if pieces.is_empty() {
        None
    } else {
        let path = scratch.path("voice.wav");
        context
            .clipper
            .lay_track(&pieces, plan.duration_ms, None, &path)
            .await
            .map_err(clip_error)?;
        Some(path)
    };
    let mut stems: Vec<(&'static str, std::path::PathBuf)> =
        voice.iter().map(|path| ("voice", path.clone())).collect();
    let Some(music_url) = &plan.music else {
        return Ok((
            voice.map(|path| AudioInput::new(path, AudioKind::Tts)),
            stems,
        ));
    };
    let fetched = context.remote_media.fetch_sound(music_url).await?;
    let music = scratch.path("music.mp3");
    write(&music, &fetched.bytes).await?;
    stems.push(("music", music.clone()));
    let mixed = scratch.path("mix.wav");
    context
        .clipper
        .mix_music(voice.as_deref(), &music, plan.duration_ms, &mixed)
        .await
        .map_err(clip_error)?;
    Ok((Some(AudioInput::new(mixed, AudioKind::Mix)), stems))
}
