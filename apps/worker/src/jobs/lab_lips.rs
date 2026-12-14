//! The Lab's lip-syncs: a portrait, or one frame of a clip, animated to speech.
//!
//! A lip-sync item animates the caller's portrait to a recording, or to a script a speech model
//! says first. A re-sync item takes one frame of its clip (at the caller's time, or the frame
//! [`looptake_render::frames`] picks) and animates it the same way: the head and face move, and the
//! body and background are that frame's. A dub that re-syncs lips animates each dubbed voice track
//! and lays the full track (with the original underneath) and its subtitles back on the result.
//! Before the model job, what the item made first (the frame, the take, their receipts) is noted
//! in its `params`, so a retry that polls the job finishes it without paying for them again. Each
//! item is billed at the sum of its receipts.

use std::path::Path;

use bytes::Bytes;
use looptake_core::TeamId;
use looptake_core::catalog::{Catalog, CatalogModel, DEFAULT_AVATAR_MODEL, ModelKind};
use looptake_core::lab::{
    DEFAULT_SPEECH_MODEL, LabKind, RESYNC_PROMPT, lipsync_usd, nearest_ratio, resync_dub_usd,
};
use looptake_db::lab::{LabItem, LabRun};
use looptake_providers::{LabReference, LabRequest, ReferenceKind, SpeechCall};
use looptake_render::ClipInfo;
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde_json::Value;

use super::lab_audio::{
    Charge, Scratch, clip_error, read, speech_quote, store_audio, text, to_mp3, total, write,
};
use super::lab_item::{Produced, store, video_job};
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// A chosen frame stays this far inside the clip's end, in milliseconds, so there is a frame to
/// take.
const FRAME_MARGIN_MS: u32 = 100;

/// Where a dub that re-syncs lips keeps its subtitles while the model works, as text.
const SUBTITLES_FILE: &str = "lips-subtitles.txt";

/// What an item noted before its model job: see the module docs. `frameSeconds` and `frameUrl`
/// tell the caller which frame a re-sync animated.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_url: Option<String>,
    /// The sound the item made first, as an output: a script's take, or a dub's track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Value>,
    /// The receipts so far, in USD.
    #[serde(default)]
    pub steps_usd: f64,
}

impl Note {
    /// What the item noted, once its model job was submitted. `None` before.
    #[must_use]
    pub fn of(item: &LabItem) -> Option<Self> {
        item.provider_job_id.as_ref()?;
        serde_json::from_value(item.params.clone()).ok()
    }

    fn audio_url(&self) -> Option<String> {
        self.audio.as_ref()?["url"].as_str().map(str::to_owned)
    }
}

/// Make one lip-sync or re-sync item.
pub(super) async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    match run.kind {
        LabKind::Lipsync if text(run, "script").is_none() => {
            recording(context, team, run, item).await
        }
        LabKind::Lipsync | LabKind::Resync => spoken(context, team, run, item, model).await,
        other => Err(WorkerError::payload(format!(
            "a {other} item is not a lip-sync item"
        ))),
    }
}

/// A lip-sync of the caller's portrait and recording: one model job.
async fn recording(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
) -> WorkerResult<Produced> {
    let request = super::lab_item::request_for(run, item);
    let (clips, cost_usd, team_owned) = video_job(context, team, item, &request).await?;
    let mut outputs = Vec::with_capacity(clips.len());
    for bytes in clips {
        outputs.push(store(context, team, run.workspace_id, item.id, bytes, true).await?);
    }
    Ok(Produced {
        outputs,
        cost_usd,
        transcript: None,
        team_owned,
    })
}

/// The request that animates `image` to the sound at `audio` with `model`.
#[must_use]
pub fn lips_request(
    model: &CatalogModel,
    prompt: &str,
    tier: &str,
    aspect_ratio: Option<String>,
    image: &str,
    audio: &str,
) -> LabRequest {
    LabRequest {
        model: model.id.clone(),
        prompt: prompt.to_owned(),
        tier: Some(tier.to_owned()),
        aspect_ratio,
        references: vec![
            LabReference::image(image),
            LabReference {
                kind: ReferenceKind::Audio,
                url: audio.to_owned(),
            },
        ],
        ..LabRequest::default()
    }
}

/// A lip-sync with a script, or a re-sync: the speech and the picture first, then the model job.
async fn spoken(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let (note, request) = match Note::of(item) {
        // A retry polls the job it already submitted; the request is not sent again.
        Some(note) => (note, LabRequest::default()),
        None => prepare(context, team, run, item, model).await?,
    };
    let made = animate(context, team, item, &request, &note).await?;
    let clip = store(context, team, run.workspace_id, item.id, made.bytes, true).await?;
    let seconds = note
        .audio
        .as_ref()
        .and_then(|audio| audio["seconds"].as_u64())
        .or_else(|| run.params["audioSeconds"].as_u64())
        .or_else(|| run.params["seconds"].as_u64())
        .and_then(|seconds| u32::try_from(seconds).ok())
        .unwrap_or(1);
    let cost_usd = note.steps_usd
        + made
            .cost_usd
            .unwrap_or_else(|| lipsync_usd(model, &item.tier, seconds));
    let mut outputs = vec![clip];
    outputs.extend(note.audio);
    Ok(Produced {
        outputs,
        cost_usd: Some(cost_usd),
        transcript: None,
        team_owned: false,
    })
}

/// The first steps of [`spoken`]: a re-sync's frame, the script's take, and the request.
async fn prepare(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<(Note, LabRequest)> {
    let scratch = Scratch::new(context).await?;
    let mut note = Note::default();
    let (image, aspect_ratio) = if run.kind == LabKind::Resync {
        let (source, _, info) = super::lab_tools::source_clip(context, &scratch, run).await?;
        let at_ms = run.params["frameSeconds"].as_f64().map(seconds_to_ms);
        let (at, url) = frame_of(context, team, run, item, &scratch, &source, &info, at_ms).await?;
        note.frame_seconds = Some(at);
        note.frame_url = Some(url.clone());
        (url, ratio_of(model, &info))
    } else {
        let portrait = text(run, "firstFrame")
            .ok_or_else(|| WorkerError::payload("a lip-sync needs a portrait"))?;
        (portrait, text(run, "aspectRatio"))
    };
    if text(run, "script").is_some() {
        let (take, usd) = speak_script(context, team, run, item, &scratch).await?;
        note.audio = Some(take);
        note.steps_usd = usd;
    }
    let audio = note
        .audio_url()
        .or_else(|| text(run, "audioUrl"))
        .ok_or_else(|| WorkerError::payload("this run has no speech to lip-sync"))?;
    let request = lips_request(model, &run.prompt, &item.tier, aspect_ratio, &image, &audio);
    Ok((note, request))
}

/// Seconds as whole milliseconds, held at zero or more.
fn seconds_to_ms(seconds: f64) -> u32 {
    // A time inside a clip of at most two minutes.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1_000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32;
    ms
}

/// The ratio `model` makes that is closest to the clip's frame.
fn ratio_of(model: &CatalogModel, info: &ClipInfo) -> Option<String> {
    info.width
        .zip(info.height)
        .and_then(|(width, height)| nearest_ratio(width, height, &model.aspect_ratios))
        .map(str::to_owned)
}

/// The frame a re-sync animates: at `at_ms` (held inside the clip) or the one picked, stored in
/// our bucket. Its time in seconds and its URL.
#[allow(clippy::too_many_arguments)]
async fn frame_of(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    scratch: &Scratch,
    source: &Path,
    info: &ClipInfo,
    at_ms: Option<u32>,
) -> WorkerResult<(f64, String)> {
    let at_ms = at_ms.map(|at| {
        info.duration_ms
            .map_or(at, |ms| at.min(ms.saturating_sub(FRAME_MARGIN_MS)))
    });
    let path = scratch.path("frame.jpg");
    let chosen = context
        .clipper
        .pick_frame(source, at_ms, &path)
        .await
        .map_err(clip_error)?;
    let frame = store(
        context,
        team,
        run.workspace_id,
        item.id,
        read(&path).await?,
        false,
    )
    .await?;
    let url = frame["url"]
        .as_str()
        .ok_or_else(|| WorkerError::payload("the frame was stored without a URL"))?;
    Ok((f64::from(chosen) / 1_000.0, url.to_owned()))
}

/// The run's script said by its speech model in its voice, stored as an MP3 output, and the
/// receipt in USD.
async fn speak_script(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    scratch: &Scratch,
) -> WorkerResult<(Value, f64)> {
    let script =
        text(run, "script").ok_or_else(|| WorkerError::payload("this run has no script"))?;
    let speech = Catalog::get()
        .model(
            text(run, "speechModel")
                .as_deref()
                .unwrap_or(DEFAULT_SPEECH_MODEL),
        )
        .filter(|model| model.kind == ModelKind::Speech)
        .ok_or_else(|| WorkerError::payload("the script's speech model is not in the catalog"))?;
    let audio = context
        .lab_models
        .speak(&SpeechCall {
            model: speech.id.clone(),
            text: script.clone(),
            voice: text(run, "voice").or_else(|| speech.default_voice().map(str::to_owned)),
            instructions: None,
            turns: Vec::new(),
            sample: None,
            language: None,
            words: false,
        })
        .await?;
    let charge = Charge::of_audio(&audio, speech_quote(speech, &script));
    let (mp3, duration_ms) = to_mp3(context, scratch, "script", &audio).await?;
    let take = store_audio(context, team, run, item, mp3, duration_ms).await?;
    Ok((take, total(context, &[charge]).await))
}

/// A finished model job: the clip's bytes and the job's receipt.
struct Made {
    bytes: Bytes,
    cost_usd: Option<f64>,
}

/// Note what came first, then run the model job, or poll the one a retry already submitted.
async fn animate(
    context: &WorkerContext,
    team: TeamId,
    item: &LabItem,
    request: &LabRequest,
    note: &Note,
) -> WorkerResult<Made> {
    if item.provider_job_id.is_none() {
        let noted = serde_json::to_value(note)
            .map_err(|error| WorkerError::payload(format!("lab note: {error}")))?;
        context.lab.note_lab_item(team, item.id, &noted).await?;
    }
    let (clips, cost_usd, _) = video_job(context, team, item, request).await?;
    let bytes = clips
        .into_iter()
        .next()
        .ok_or_else(|| WorkerError::payload("the provider returned no clip"))?;
    Ok(Made { bytes, cost_usd })
}

/// A dubbed clip, ready for its lips.
pub(super) struct Dubbed<'a> {
    /// The source clip.
    pub source: &'a Path,
    /// The dubbed voice alone: what the lips follow.
    pub voice: &'a Path,
    /// The full track, the voice over the original, as an MP3.
    pub track: &'a Path,
    /// The track as the item's audio output.
    pub audio: &'a Value,
    /// Subtitles to burn in, an `.ass` file.
    pub subtitles: Option<&'a Path>,
    /// The dub's receipts, in USD.
    pub steps_usd: f64,
}

/// A dub item's clip with its lips re-synced to the dubbed voice, and the item's whole bill in
/// USD.
pub(super) async fn resync_dub(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    scratch: &Scratch,
    dubbed: Dubbed<'_>,
) -> WorkerResult<(Value, f64)> {
    let model = Catalog::get()
        .model(DEFAULT_AVATAR_MODEL)
        .ok_or_else(|| WorkerError::payload("the lip-sync model is not in the catalog"))?;
    let info = context
        .clipper
        .inspect(dubbed.source)
        .await
        .map_err(clip_error)?;
    let (at, frame) = frame_of(
        context,
        team,
        run,
        item,
        scratch,
        dubbed.source,
        &info,
        None,
    )
    .await?;
    let voice_mp3 = scratch.path("voice.mp3");
    context
        .clipper
        .encode_mp3(dubbed.voice, &voice_mp3)
        .await
        .map_err(clip_error)?;
    let voice_ms = info.duration_ms.unwrap_or(1_000);
    let voice = store_audio(context, team, run, item, read(&voice_mp3).await?, voice_ms).await?;
    let voice_url = voice["url"]
        .as_str()
        .ok_or_else(|| WorkerError::payload("the voice track was stored without a URL"))?;
    if let Some(subtitles) = dubbed.subtitles {
        let key = item_key(team, run, item, SUBTITLES_FILE)?;
        let options = PutOptions::for_key(&key);
        context
            .objects
            .put(&key, read(subtitles).await?, &options)
            .await?;
    }
    let note = Note {
        frame_seconds: Some(at),
        frame_url: Some(frame.clone()),
        audio: Some(dubbed.audio.clone()),
        steps_usd: dubbed.steps_usd,
    };
    let request = lips_request(
        model,
        RESYNC_PROMPT,
        model.default_tier(),
        ratio_of(model, &info),
        &frame,
        voice_url,
    );
    let made = animate(context, team, item, &request, &note).await?;
    let clip = lay_dub(
        context,
        team,
        run,
        item,
        scratch,
        made.bytes,
        dubbed.track,
        dubbed.subtitles,
    )
    .await?;
    Ok((
        clip,
        note.steps_usd + made.cost_usd.unwrap_or_else(|| dub_lips_usd(run)),
    ))
}

/// The provider's price for the lips of a dub item, standing in when the job has no receipt.
fn dub_lips_usd(run: &LabRun) -> f64 {
    let seconds = run.params["seconds"]
        .as_u64()
        .and_then(|seconds| u32::try_from(seconds).ok())
        .unwrap_or(1);
    resync_dub_usd(seconds)
}

/// The re-synced clip with the dub's full track and subtitles, stored as the item's clip.
#[allow(clippy::too_many_arguments)]
async fn lay_dub(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    scratch: &Scratch,
    made: Bytes,
    track: &Path,
    subtitles: Option<&Path>,
) -> WorkerResult<Value> {
    let raw = scratch.path("lips.mp4");
    write(&raw, &made).await?;
    let clip = scratch.path("lips-dubbed.mp4");
    context
        .clipper
        .replace_audio(&raw, track, subtitles, &clip)
        .await
        .map_err(clip_error)?;
    store(
        context,
        team,
        run.workspace_id,
        item.id,
        read(&clip).await?,
        true,
    )
    .await
}

/// A retried dub item whose lips were already submitted: poll the job, then lay the noted track
/// and subtitles from our bucket on the clip.
pub(super) async fn finish_dub(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
) -> WorkerResult<Produced> {
    let note = Note::of(item)
        .ok_or_else(|| WorkerError::payload("this dub item noted nothing before its lips"))?;
    let audio = note
        .audio
        .clone()
        .ok_or_else(|| WorkerError::payload("this dub item noted no track"))?;
    let scratch = Scratch::new(context).await?;
    let made = animate(context, team, item, &LabRequest::default(), &note).await?;
    let name = note
        .audio_url()
        .as_deref()
        .and_then(stored_name)
        .ok_or_else(|| WorkerError::payload("the noted track has no file name"))?;
    let track = scratch.path("track.mp3");
    write(
        &track,
        &context
            .objects
            .get(&item_key(team, run, item, &name)?)
            .await?,
    )
    .await?;
    let subtitles = if run.params["subtitles"] == true {
        let path = scratch.path("subtitles.ass");
        let key = item_key(team, run, item, SUBTITLES_FILE)?;
        write(&path, &context.objects.get(&key).await?).await?;
        Some(path)
    } else {
        None
    };
    let clip = lay_dub(
        context,
        team,
        run,
        item,
        &scratch,
        made.bytes,
        &track,
        subtitles.as_deref(),
    )
    .await?;
    Ok(Produced {
        outputs: vec![clip, audio],
        cost_usd: Some(note.steps_usd + made.cost_usd.unwrap_or_else(|| dub_lips_usd(run))),
        transcript: None,
        team_owned: false,
    })
}

/// The key of a file the item stored in our bucket.
fn item_key(team: TeamId, run: &LabRun, item: &LabItem, name: &str) -> WorkerResult<StorageKey> {
    Ok(StorageKey::new(
        team,
        run.workspace_id,
        ObjectKind::Render,
        item.id,
        name,
    )?)
}

/// The file name at the end of a URL to our bucket, without its query.
#[must_use]
pub fn stored_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::jobs::lab_item::run as run_item;
    use crate::ports::LabJob;
    use looptake_db::lab::{ItemStatus, NewLabItem, NewLabRun};
    use looptake_providers::lab::FAKE_MP4;
    use serde_json::json;
    use uuid::Uuid;

    const CLIP: &str = "https://cdn.looptake.com/in/talk.mp4";
    const PORTRAIT: &str = "https://cdn.looptake.com/in/mara.png";
    const RECORDING: &str = "https://cdn.looptake.com/in/line.mp3";
    const AVATAR: &str = "heygen/avatar-iv";

    /// One run of `kind` with one item on `model` at `tier`, queued; 100 micro-USD quoted, 150 held.
    fn seed(
        h: &Harness,
        kind: LabKind,
        model: &str,
        tier: &str,
        params: Value,
        item_params: Value,
    ) -> Uuid {
        let run = NewLabRun {
            id: Uuid::from_u128(900),
            workspace_id: workspace(),
            kind,
            prompt: "Talk to the camera.".to_owned(),
            draft: false,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params,
        }
        .row(h.now());
        let item = LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(901),
                run_id: run.id,
                model: model.to_owned(),
                tier: tier.to_owned(),
                seed: None,
                quote_micros: 100,
                reserved_micros: 150,
                lane: looptake_core::Lane::Metered,
                params: item_params,
            },
            h.now(),
        );
        let id = item.id;
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.store.seed_lab_item(team(), LabJob { run, item });
        id
    }

    fn lab_job(id: Uuid) -> looptake_db::jobs::Job {
        job(
            JobKind::LabItem,
            Some(team()),
            json!({ "labItemId": id, "release": { "kind": "lab_item", "refId": id } }),
        )
    }

    /// An eight-second vertical clip with sound.
    fn vertical(h: &Harness) {
        h.clipper.set_info(ClipInfo {
            duration_ms: Some(8_000),
            has_audio: true,
            width: Some(720),
            height: Some(1280),
        });
    }

    /// The item as if its job had stopped after the model job was submitted: running, unbilled.
    fn retried(h: &Harness, id: Uuid) {
        h.store.with_lab_item_mut(id, |item| {
            item.status = ItemStatus::Running;
            item.outputs = json!([]);
            item.cost_micros = None;
            item.provider_usd = None;
            item.finished_at = None;
        });
    }

    fn kinds(references: &[LabReference]) -> Vec<ReferenceKind> {
        references.iter().map(|reference| reference.kind).collect()
    }

    #[tokio::test]
    async fn a_resync_speaks_the_script_then_animates_the_frame_it_picked() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        vertical(&h);
        let id = seed(
            &h,
            LabKind::Resync,
            AVATAR,
            "720p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 8, "script": "Three drops a night.",
                "speechModel": "elevenlabs/eleven-v4", "voice": "sarah"
            }),
            json!({}),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("re-synced");
        // The take and the lips, $0.01 each, plus 20%.
        assert_eq!(result["costMicros"], 20_000);
        let spoken = h.lab.speech_calls();
        assert_eq!(spoken.len(), 1);
        assert_eq!(spoken[0].text, "Three drops a night.");
        assert_eq!(spoken[0].model, "elevenlabs/eleven-v4");
        assert_eq!(spoken[0].voice.as_deref(), Some("sarah"));
        assert!(h.clipper.steps().contains(&"frame 4000".to_owned()));
        let sent = h.lab.requests();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].model, AVATAR);
        assert_eq!(
            sent[0].aspect_ratio.as_deref(),
            Some("9:16"),
            "the clip's shape"
        );
        assert_eq!(
            kinds(&sent[0].references),
            [ReferenceKind::Image, ReferenceKind::Audio]
        );
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Succeeded);
        assert_eq!(row.outputs[0]["kind"], "video");
        assert_eq!(row.outputs[1]["kind"], "audio", "the take");
        assert_eq!(row.params["frameSeconds"], json!(4.0));
        let frame = row.params["frameUrl"].as_str().expect("the frame");
        assert!(frame.contains(".jpg"), "{frame}");
        assert_eq!(sent[0].references[0].url, frame);
        assert_eq!(
            sent[0].references[1].url,
            row.outputs[1]["url"].as_str().expect("the take's url")
        );
    }

    #[tokio::test]
    async fn a_resync_at_a_time_past_the_clip_animates_its_last_frame_to_the_recording() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        vertical(&h);
        let id = seed(
            &h,
            LabKind::Resync,
            AVATAR,
            "720p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 8, "audioUrl": RECORDING,
                "audioSeconds": 6, "frameSeconds": 9.5
            }),
            json!({}),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("re-synced");
        assert_eq!(result["costMicros"], 10_000);
        assert!(h.lab.speech_calls().is_empty());
        assert!(h.clipper.steps().contains(&"frame 7900".to_owned()));
        assert_eq!(h.lab.requests()[0].references[1].url, RECORDING);
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs.as_array().map(Vec::len), Some(1));
        assert_eq!(row.params["frameSeconds"], json!(7.9));
    }

    #[tokio::test]
    async fn a_retried_resync_polls_its_job_without_speaking_or_picking_again() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        vertical(&h);
        let id = seed(
            &h,
            LabKind::Resync,
            AVATAR,
            "720p",
            json!({ "sourceVideoUrl": CLIP, "seconds": 8, "script": "Three drops a night." }),
            json!({}),
        );
        run_item(&h.context, &lab_job(id)).await.expect("re-synced");
        let steps = h.clipper.steps().len();
        retried(&h, id);
        let result = run_item(&h.context, &lab_job(id)).await.expect("finished");
        assert_eq!(
            result["costMicros"], 20_000,
            "the noted take is still billed"
        );
        assert_eq!(h.lab.speech_calls().len(), 1, "spoken once");
        assert_eq!(h.lab.submitted(), 1, "submitted once");
        assert_eq!(h.clipper.steps().len(), steps, "no frame picked again");
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs.as_array().map(Vec::len), Some(2));
        assert_eq!(
            h.lab.speech_calls()[0].voice.as_deref(),
            Some("george"),
            "the speech model's first voice"
        );
    }

    #[tokio::test]
    async fn a_lipsync_with_a_script_speaks_it_and_sends_the_take_with_the_portrait() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        let id = seed(
            &h,
            LabKind::Lipsync,
            AVATAR,
            "720p",
            json!({
                "firstFrame": PORTRAIT, "aspectRatio": "1:1", "script": "Hot for twelve hours.",
                "speechModel": "heygen/heygen-voice-1", "voice": "tabitha"
            }),
            json!({}),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("talking");
        assert_eq!(result["costMicros"], 20_000);
        assert!(
            !h.clipper
                .steps()
                .iter()
                .any(|step| step.starts_with("frame"))
        );
        let sent = &h.lab.requests()[0];
        assert_eq!(sent.references[0].url, PORTRAIT);
        assert_eq!(sent.references[1].kind, ReferenceKind::Audio);
        assert_eq!(sent.aspect_ratio.as_deref(), Some("1:1"));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[1]["kind"], "audio");
        assert!(
            row.params.get("frameUrl").is_none(),
            "a portrait, not a frame"
        );
    }

    #[tokio::test]
    async fn a_lipsync_of_a_recording_is_one_job_on_the_callers_files() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.1));
        let id = seed(
            &h,
            LabKind::Lipsync,
            AVATAR,
            "720p",
            json!({ "firstFrame": PORTRAIT, "audioUrl": RECORDING, "seconds": 6 }),
            json!({}),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("talking");
        assert_eq!(result["costMicros"], 100_000);
        let sent = &h.lab.requests()[0];
        assert_eq!(
            (
                sent.references[0].url.as_str(),
                sent.references[1].url.as_str()
            ),
            (PORTRAIT, RECORDING)
        );
        assert!(h.lab.speech_calls().is_empty());
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs.as_array().map(Vec::len), Some(1));
        assert_eq!(row.params, json!({}), "nothing to note");
    }

    #[tokio::test]
    async fn a_dub_that_resyncs_lips_animates_the_voice_and_lays_the_full_track_back() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.01));
        let id = seed(
            &h,
            LabKind::Dub,
            "hexgrad/kokoro-82m",
            "*",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 150, "languages": ["fr-FR"],
                "subtitles": true, "resyncLips": true
            }),
            json!({ "language": "fr-FR", "voice": "ff_siwis" }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("dubbed");
        // The transcript, the translation, two lines and the lips, $0.01 each, plus 20%.
        assert_eq!(result["costMicros"], 50_000);
        let steps = h.clipper.steps();
        assert!(
            steps.contains(&"lay 2 over the original".to_owned()),
            "{steps:?}"
        );
        assert!(
            steps.contains(&"lay 2".to_owned()),
            "the voice alone: {steps:?}"
        );
        assert!(steps.contains(&"frame 75000".to_owned()), "{steps:?}");
        assert_eq!(steps.last().map(String::as_str), Some("mux+subtitles"));
        let sent = h.lab.requests();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].model, AVATAR);
        assert_eq!(sent[0].prompt, RESYNC_PROMPT);
        assert_eq!(sent[0].tier.as_deref(), Some("720p"));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "video");
        assert_eq!(row.outputs[1]["kind"], "audio");
        assert_eq!(
            row.params["language"], "fr-FR",
            "the item's own params stay"
        );
        assert_eq!(row.params["audio"], row.outputs[1], "the track is noted");

        retried(&h, id);
        let again = run_item(&h.context, &lab_job(id)).await.expect("finished");
        assert_eq!(again["costMicros"], 50_000);
        assert_eq!(h.lab.transcriptions().len(), 1, "not heard again");
        assert_eq!(h.lab.speech_calls().len(), 2, "not spoken again");
        assert_eq!(h.lab.submitted(), 1);
        assert_eq!(
            h.clipper.steps().last().map(String::as_str),
            Some("mux+subtitles")
        );
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs.as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn a_stored_name_is_the_last_segment_of_the_url() {
        assert_eq!(
            stored_name("https://media.looptake.com/t/w/render/i/ab12.mp3").as_deref(),
            Some("ab12.mp3")
        );
        assert_eq!(
            stored_name("http://127.0.0.1:9000/b/ab12.mp3?X-Amz-Signature=x").as_deref(),
            Some("ab12.mp3")
        );
        assert_eq!(stored_name("https://media.looptake.com/"), None);
    }
}
