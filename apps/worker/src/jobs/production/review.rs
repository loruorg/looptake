//! The review stage: the render measured, one frame of each shot looked at by a vision model,
//! the checks and their fixes, one automatic re-shoot of a shot a check failed, and the episode
//! remembered in its series.

use bytes::Bytes;
use looptake_core::TeamId;
use looptake_core::production::take::Purpose;
use looptake_core::production::{Output, Production, Stage, Status, qa};
use looptake_storage::ObjectKind;
use uuid::Uuid;

use super::super::lab_audio::Scratch;
use super::render::put;
use super::{begin, still, update};
use crate::context::WorkerContext;
use crate::error::WorkerResult;

/// What the render measures: its length, frame and sound from the file itself, and one frame of
/// each shot, stored for the vision look. A render that cannot be read is measured as planned,
/// and the probe check says so.
async fn measure(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
    timeline: &looptake_core::production::edit::Timeline,
    output: &Output,
) -> (qa::Measurements, Vec<(Uuid, String)>, Option<String>) {
    let planned = qa::Measurements {
        duration_ms: output.duration_ms,
        width: 1,
        height: 1,
        has_audio: !timeline.voice.is_empty() || timeline.music.is_some(),
        ..qa::Measurements::default()
    };
    let Ok(scratch) = Scratch::new(context).await else {
        return (planned, Vec::new(), Some("no scratch space".to_owned()));
    };
    let (path, info) =
        match super::super::lab_tools::fetch_clip(context, &scratch, &output.video_url, "render")
            .await
        {
            Ok(found) => found,
            Err(error) => return (planned, Vec::new(), Some(error.to_string())),
        };
    let measured = qa::Measurements {
        duration_ms: info.duration_ms.unwrap_or(output.duration_ms),
        width: info.width.unwrap_or(0),
        height: info.height.unwrap_or(0),
        has_audio: info.has_audio,
        ..qa::Measurements::default()
    };
    let mut frames = Vec::new();
    for (clip, start) in timeline.clips.iter().zip(timeline.starts_ms()) {
        let at = start + clip.length_ms() / 2;
        let picture = scratch.path(&format!("frame-{at}.jpg"));
        if context
            .clipper
            .pick_frame(&path, Some(at), &picture)
            .await
            .is_err()
        {
            continue;
        }
        let Ok(bytes) = tokio::fs::read(&picture).await else {
            continue;
        };
        let name = format!("{}-{at}.jpg", output.content_hash);
        if let Ok(url) = put(
            context,
            team,
            production,
            ObjectKind::Thumbnail,
            &name,
            Bytes::from(bytes),
            Some("image/jpeg"),
        )
        .await
        {
            frames.push((clip.shot, url));
        }
    }
    (measured, frames, None)
}

pub(super) async fn review(
    context: &WorkerContext,
    team: TeamId,
    production: &Production,
) -> WorkerResult<Production> {
    let (production, Some(runs)) = begin(context, team, production, Stage::Review).await? else {
        return context.productions.production(team, production.id).await;
    };
    let (Some(timeline), Some(output)) = (&production.timeline, &production.output) else {
        return update(context, team, production.id, |production| {
            production
                .stages
                .fail(Stage::Review, "There is no render to review.");
            true
        })
        .await;
    };
    let (measured, frames, unread) = measure(context, team, &production, timeline, output).await;
    let mut checks = qa::assess(&measured, timeline);
    if let Some(reason) = unread {
        tracing::warn!(production = %production.id, %reason, "the render could not be measured");
    }
    let prompt = looptake_agent::director::review::ReviewPrompt {
        production: &production,
        frames: &frames,
    };
    match looptake_agent::director::review::look(context.chat.as_ref(), &prompt).await {
        Ok(found) => checks.extend(found),
        // The look is a second opinion: without it the file checks still stand.
        Err(error) => {
            tracing::warn!(production = %production.id, %error, "the frames were not looked at");
        }
    }
    let fixes = qa::fixes(&checks);
    let mint = || context.uuid();
    let saved = update(context, team, production.id, |production| {
        if !still(production, Stage::Review, Status::Running, runs) {
            return false;
        }
        let mut retaken = production
            .review
            .as_ref()
            .map_or_else(Vec::new, |report| report.retaken.clone());
        // A shot a check failed is made again once, from the same frame.
        let again: Vec<Uuid> = fixes
            .iter()
            .filter(|fix| fix.action == qa::FixAction::Retake)
            .filter_map(|fix| fix.shot)
            .filter(|shot| !retaken.contains(shot))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        production.review = Some(qa::Report {
            checks: checks.clone(),
            fixes: fixes.clone(),
            retaken: retaken.clone(),
        });
        let _ = production.stages.finish(Stage::Review);
        if again.is_empty() || production.stages.get(Stage::Review).status != Status::Done {
            return true;
        }
        let mut made = false;
        for shot in &again {
            if let Some(board) = production.storyboard.as_mut()
                && let Some(found) = board.shots.iter_mut().find(|known| known.id == *shot)
            {
                found.take = None;
            }
            made |= production
                .retake(*shot, Purpose::Video, None, &mint)
                .is_ok();
        }
        if made && production.stages.run(Stage::Shots, None).is_ok() {
            retaken.extend(again);
            if let Some(report) = production.review.as_mut() {
                report.retaken = retaken;
            }
        }
        true
    })
    .await?;
    if saved.stages.get(Stage::Review).status == Status::Done
        && let (Some(series), Some(number), Some(script)) =
            (saved.series_id, saved.episode, &saved.script)
    {
        let summary: String = std::iter::once(script.logline.as_str())
            .chain(script.scenes.iter().map(|scene| scene.summary.as_str()))
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(600)
            .collect();
        context
            .productions
            .remember_episode(
                team,
                series,
                looptake_core::production::series::EpisodeNote {
                    production: saved.id,
                    number,
                    title: saved.title.clone(),
                    summary,
                },
            )
            .await?;
    }
    Ok(saved)
}
