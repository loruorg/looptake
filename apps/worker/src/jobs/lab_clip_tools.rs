//! The Lab's clip tools: trim, reframe, sound, speed, colour presets and joins, run with `ffmpeg`
//! on this worker. No model is called, so the item has no receipt and is charged nothing.
//!
//! The run's `edit` says what to do (see [`looptake_core::clip_tools::ClipEdit`]). The source, or
//! a join's clips in order, are fetched and checked against the length the run was quoted for;
//! a join's track is fetched too. A cut to the beat reads the track's beats and ends each clip
//! on one; a track with no steady pulse is joined as it is. The result is a clip, or an MP3 for
//! a sound extract.

use std::path::{Path, PathBuf};

use looptake_core::TeamId;
use looptake_core::clip_tools::{ClipEdit, SoundEdit};
use looptake_db::lab::{LabItem, LabRun};
use looptake_providers::AudioType;
use looptake_render::beats;
use looptake_render::clip_tools::EditSource;
use looptake_render::{ClipError, ClipInfo};

use super::lab_audio::{SOURCE_SLACK_MS, Scratch, read, store_audio, text, write};
use super::lab_item::{Produced, store};
use super::lab_tools::fetch_clip;
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

#[allow(clippy::needless_pass_by_value)]
fn edit_error(error: ClipError) -> WorkerError {
    WorkerError::payload(format!("ffmpeg: {error}"))
}

/// The run's edit, as the API stored it.
fn edit_of(run: &LabRun) -> WorkerResult<ClipEdit> {
    serde_json::from_value(run.params["edit"].clone())
        .map_err(|_| WorkerError::payload("this run has no clip edit"))
}

/// Make one clip tool item.
pub(super) async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
) -> WorkerResult<Produced> {
    let edit = edit_of(run)?;
    let urls = match &edit {
        ClipEdit::Join { clips, .. } => clips.clone(),
        _ => vec![
            text(run, "sourceVideoUrl")
                .ok_or_else(|| WorkerError::payload("this run has no source clip"))?,
        ],
    };
    let scratch = Scratch::new(context).await?;
    let mut fetched = Vec::with_capacity(urls.len());
    for (index, url) in urls.iter().enumerate() {
        fetched.push(fetch_clip(context, &scratch, url, &format!("clip-{index}")).await?);
    }
    let quoted = u32::try_from(run.params["seconds"].as_u64().unwrap_or(1)).unwrap_or(u32::MAX);
    let total_ms: u32 = fetched
        .iter()
        .map(|(_, info)| info.duration_ms.unwrap_or(0))
        .fold(0, u32::saturating_add);
    if total_ms > quoted.saturating_mul(1_000).saturating_add(SOURCE_SLACK_MS) {
        return Err(WorkerError::payload(format!(
            "the source is {} seconds long and this run was sent {quoted}; run it again with \
             `seconds` set to the source's length",
            total_ms.div_ceil(1_000)
        )));
    }
    let silent = fetched.iter().all(|(_, info)| !info.has_audio);
    if silent
        && edit
            == (ClipEdit::Sound {
                edit: SoundEdit::Extract,
            })
    {
        return Err(WorkerError::payload("the source has no sound to extract"));
    }

    let track = match &edit {
        ClipEdit::Join {
            track: Some(url), ..
        } => {
            let sound = context.remote_media.fetch_sound(url).await?;
            let ext = AudioType::sniff(&sound.bytes).map_or("mp4", AudioType::extension);
            let path = scratch.path(&format!("track.{ext}"));
            write(&path, &sound.bytes).await?;
            Some(path)
        }
        _ => None,
    };

    let cuts = match (&edit, &track) {
        (ClipEdit::Join { on_beat: true, .. }, Some(track)) => {
            beat_cuts(context, &scratch, track, &fetched).await?
        }
        _ => None,
    };
    let sources: Vec<EditSource<'_>> = fetched
        .iter()
        .enumerate()
        .map(|(index, (path, info))| EditSource {
            play_ms: cuts.as_ref().and_then(|cuts| cuts.get(index).copied()),
            ..EditSource::whole(path, *info)
        })
        .collect();
    let output = scratch.path(if edit.makes_audio() {
        "edited.mp3"
    } else {
        "edited.mp4"
    });
    context
        .clipper
        .edit(&edit, &sources, track.as_deref(), &output)
        .await
        .map_err(edit_error)?;
    let bytes = read(&output).await?;
    let stored = if edit.makes_audio() {
        store_audio(context, team, run, item, bytes, total_ms).await?
    } else {
        store(context, team, run.workspace_id, item.id, bytes, true).await?
    };
    Ok(Produced {
        outputs: vec![stored],
        cost_usd: Some(0.0),
        transcript: None,
        team_owned: false,
    })
}

/// How long each clip plays so every cut lands on a beat of `track`, or `None` when the track
/// has no steady pulse to cut to or a clip's length is unknown.
async fn beat_cuts(
    context: &WorkerContext,
    scratch: &Scratch,
    track: &Path,
    clips: &[(PathBuf, ClipInfo)],
) -> WorkerResult<Option<Vec<u32>>> {
    let Some(lengths) = clips
        .iter()
        .map(|(_, info)| info.duration_ms)
        .collect::<Option<Vec<u32>>>()
    else {
        tracing::warn!("a join clip has no known length; joining the clips whole");
        return Ok(None);
    };
    let wav = scratch.path("track-beats.wav");
    context
        .clipper
        .decode_audio(track, None, &wav)
        .await
        .map_err(edit_error)?;
    let bytes = read(&wav).await?;
    let Some(found) =
        beats::wav_samples(&bytes).and_then(|(samples, rate)| beats::detect(&samples, rate))
    else {
        tracing::warn!("the join's track has no steady beat; joining it as it is");
        return Ok(None);
    };
    Ok(Some(beats::cut_lengths(&lengths, &found.times_ms)))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;

    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::jobs::lab_item::run as run_item;
    use crate::ports::LabJob;
    use looptake_core::LabKind;
    use looptake_core::clip_tools::{CLIP_TOOL_MODEL, Fit, Frame, Grade, speed, trim};
    use looptake_db::lab::{ItemStatus, NewLabItem, NewLabRun};
    use looptake_providers::lab::FAKE_MP4;
    use looptake_render::ClipInfo;
    use serde_json::{Value, json};
    use uuid::Uuid;

    const CLIP: &str = "https://cdn.looptake.com/in/clip.mp4";
    const SECOND: &str = "https://cdn.looptake.com/in/second.mp4";
    const SONG: &str = "https://cdn.looptake.com/in/song.mp3";

    /// One clip tool run of `kind` with its one free item.
    fn seed(h: &Harness, kind: LabKind, edit: &ClipEdit, mut params: Value) -> Uuid {
        params["edit"] = serde_json::to_value(edit).expect("an edit");
        let run = NewLabRun {
            id: Uuid::from_u128(900),
            workspace_id: workspace(),
            kind,
            prompt: "Trim the clip.".to_owned(),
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
                model: CLIP_TOOL_MODEL.to_owned(),
                tier: "*".to_owned(),
                seed: None,
                quote_micros: 0,
                reserved_micros: 0,
                lane: looptake_core::Lane::Metered,
                params: json!({}),
            },
            h.now(),
        );
        let id = item.id;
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

    #[tokio::test]
    async fn a_trim_runs_ffmpeg_alone_and_charges_nothing() {
        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        let edit = trim(1.0, 3.0, 10).expect("a cut");
        let id = seed(
            &h,
            LabKind::Trim,
            &edit,
            json!({ "sourceVideoUrl": CLIP, "seconds": 150 }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("trimmed");
        assert_eq!(result["costMicros"], 0);
        assert_eq!(result["providerUsd"], 0.0);
        assert_eq!(h.lab.submitted(), 0);
        assert!(h.lab.requests().is_empty(), "no model");
        assert_eq!(h.clipper.steps(), ["inspect", "edit trim"]);
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Succeeded);
        assert_eq!(row.outputs[0]["kind"], "video");
    }

    #[tokio::test]
    async fn a_sound_extract_is_an_mp3_and_a_silent_clip_is_refused() {
        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        let extract = ClipEdit::Sound {
            edit: SoundEdit::Extract,
        };
        let id = seed(
            &h,
            LabKind::Sound,
            &extract,
            json!({ "sourceVideoUrl": CLIP, "seconds": 150 }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("extracted");
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "audio");
        assert_eq!(row.outputs[0]["seconds"], 150);

        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.clipper.set_info(ClipInfo {
            duration_ms: Some(5_000),
            has_audio: false,
            width: Some(720),
            height: Some(1280),
        });
        let id = seed(
            &h,
            LabKind::Sound,
            &extract,
            json!({ "sourceVideoUrl": CLIP, "seconds": 5 }),
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("silent");
        assert!(error.to_string().contains("no sound"), "{error}");
        assert_eq!(
            h.store.lab_item_row(id).expect("row").status,
            ItemStatus::Failed
        );
    }

    #[tokio::test]
    async fn a_join_fetches_every_clip_and_the_track_and_checks_their_total_length() {
        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.remote_media.insert(SECOND, FAKE_MP4);
        h.remote_media.insert(SONG, b"ID3\x04\0fake-song");
        let edit = looptake_core::clip_tools::join(
            vec![CLIP.to_owned(), SECOND.to_owned()],
            Some(SONG.to_owned()),
            false,
        )
        .expect("a join");
        // Two clips of 150 seconds each are 300.
        let id = seed(&h, LabKind::Join, &edit, json!({ "seconds": 300 }));
        run_item(&h.context, &lab_job(id)).await.expect("joined");
        assert_eq!(h.clipper.steps(), ["inspect", "inspect", "edit join+track"]);
        assert_eq!(h.remote_media.fetched(), [CLIP, SECOND, SONG]);

        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.remote_media.insert(SECOND, FAKE_MP4);
        let edit =
            looptake_core::clip_tools::join(vec![CLIP.to_owned(), SECOND.to_owned()], None, false)
                .expect("a join");
        let id = seed(&h, LabKind::Join, &edit, json!({ "seconds": 200 }));
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("too long");
        assert!(error.to_string().contains("300 seconds"), "{error}");
        assert!(
            !h.clipper
                .steps()
                .iter()
                .any(|step| step.starts_with("edit"))
        );
    }

    #[tokio::test]
    async fn a_cut_to_the_beat_reads_the_track_first_and_joins_without_a_pulse() {
        let h = Harness::new();
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.remote_media.insert(SECOND, FAKE_MP4);
        h.remote_media.insert(SONG, b"ID3\x04\0fake-song");
        let edit = looptake_core::clip_tools::join(
            vec![CLIP.to_owned(), SECOND.to_owned()],
            Some(SONG.to_owned()),
            true,
        )
        .expect("a join");
        let id = seed(&h, LabKind::Join, &edit, json!({ "seconds": 300 }));
        run_item(&h.context, &lab_job(id)).await.expect("joined");
        // The fake decodes to a WAV too short for a tempo, so the clips play whole.
        assert_eq!(
            h.clipper.steps(),
            ["inspect", "inspect", "decode", "edit join+track"]
        );
    }

    // ── on real ffmpeg ──────────────────────────────────────────────────────

    fn have_tools() -> bool {
        let runs = |binary: &str| {
            Command::new(binary)
                .arg("-version")
                .output()
                .is_ok_and(|output| output.status.success())
        };
        let found = runs("ffmpeg") && runs("ffprobe");
        if !found {
            eprintln!("skipped: ffmpeg and ffprobe are not on the path");
        }
        found
    }

    /// A test pattern `size` and `seconds` long, with a tone when `tone`, as MP4 bytes.
    fn fixture(dir: &Path, size: &str, seconds: u32, tone: bool) -> Vec<u8> {
        let out = dir.join(format!("{size}-{seconds}-{tone}.mp4"));
        let mut command = Command::new("ffmpeg");
        command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg(format!("testsrc2=size={size}:rate=30:duration={seconds}"));
        if tone {
            command
                .args(["-f", "lavfi", "-i"])
                .arg(format!("sine=frequency=440:duration={seconds}"));
        }
        command.args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ]);
        if tone {
            command.args(["-c:a", "aac"]);
        }
        let output = command.arg(&out).output().expect("ffmpeg runs");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::read(out).expect("the fixture")
    }

    /// `(seconds, width, height, has video, has audio)` as `ffprobe` reads the bytes.
    fn probe(dir: &Path, bytes: &[u8]) -> (f64, Option<u64>, Option<u64>, bool, bool) {
        let path = dir.join("probe.bin");
        std::fs::write(&path, bytes).expect("written");
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type,width,height",
                "-of",
                "json",
            ])
            .arg(&path)
            .output()
            .expect("ffprobe runs");
        let json: Value = serde_json::from_slice(&output.stdout).expect("json");
        let streams = json["streams"].as_array().cloned().unwrap_or_default();
        let video = streams
            .iter()
            .find(|stream| stream["codec_type"] == "video");
        (
            json["format"]["duration"]
                .as_str()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0.0),
            video.and_then(|stream| stream["width"].as_u64()),
            video.and_then(|stream| stream["height"].as_u64()),
            video.is_some(),
            streams.iter().any(|stream| stream["codec_type"] == "audio"),
        )
    }

    /// Run one item of `kind` on real ffmpeg and read back what it stored.
    async fn real(
        kind: LabKind,
        edit: &ClipEdit,
        clips: &[(&str, Vec<u8>)],
        params: Value,
    ) -> Vec<u8> {
        let mut h = Harness::new();
        let work = std::env::temp_dir().join(format!("looptake-clip-job-{}", std::process::id()));
        h.context.clipper = Arc::new(looptake_render::FfmpegClipTool::new("ffmpeg", &work));
        for (url, bytes) in clips {
            h.remote_media.insert(url, bytes.clone());
        }
        let id = seed(&h, kind, edit, params);
        run_item(&h.context, &lab_job(id))
            .await
            .expect("the item runs");
        let row = h.store.lab_item_row(id).expect("row");
        let url = row.outputs[0]["url"].as_str().expect("a url").to_owned();
        h.objects
            .resolve_presigned(&url::Url::parse(&url).expect("a url"))
            .expect("the output in the bucket")
            .to_vec()
    }

    #[tokio::test]
    async fn clip_jobs_on_real_ffmpeg_make_the_length_size_and_sound_asked_for() {
        if !have_tools() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("looptake-clip-fixtures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a dir");
        let wide = fixture(&dir, "640x360", 4, true);
        let tall = fixture(&dir, "360x640", 2, false);
        let source = json!({ "sourceVideoUrl": CLIP, "seconds": 4 });

        let cut = real(
            LabKind::Trim,
            &trim(0.5, 2.5, 4).expect("a cut"),
            &[(CLIP, wide.clone())],
            source.clone(),
        )
        .await;
        let (seconds, width, height, _, audio) = probe(&dir, &cut);
        assert!((seconds - 2.0).abs() < 0.2 && audio, "{seconds}");
        assert_eq!((width, height), (Some(640), Some(360)));

        let framed = real(
            LabKind::Reframe,
            &ClipEdit::Reframe {
                frame: Frame::Vertical,
                fit: Fit::Pad,
            },
            &[(CLIP, wide.clone())],
            source.clone(),
        )
        .await;
        let (_, width, height, _, audio) = probe(&dir, &framed);
        assert_eq!((width, height), (Some(1080), Some(1920)));
        assert!(audio);

        let fast = real(
            LabKind::Speed,
            &speed(2.0).expect("fast"),
            &[(CLIP, wide.clone())],
            source.clone(),
        )
        .await;
        let (seconds, ..) = probe(&dir, &fast);
        assert!((seconds - 2.0).abs() < 0.2, "{seconds}");

        let graded = real(
            LabKind::Grade,
            &ClipEdit::Grade { grade: Grade::Vhs },
            &[(CLIP, wide.clone())],
            source.clone(),
        )
        .await;
        let (seconds, width, ..) = probe(&dir, &graded);
        assert!(
            (seconds - 4.0).abs() < 0.2 && width == Some(640),
            "{seconds}"
        );

        let mp3 = real(
            LabKind::Sound,
            &ClipEdit::Sound {
                edit: SoundEdit::Extract,
            },
            &[(CLIP, wide.clone())],
            source.clone(),
        )
        .await;
        assert_eq!(AudioType::sniff(&mp3), Some(AudioType::Mp3));
        let (_, _, _, video, audio) = probe(&dir, &mp3);
        assert!(audio && !video);

        let muted = real(
            LabKind::Sound,
            &ClipEdit::Sound {
                edit: SoundEdit::Remove,
            },
            &[(CLIP, wide.clone())],
            source,
        )
        .await;
        let (_, _, _, video, audio) = probe(&dir, &muted);
        assert!(video && !audio);

        let joined = real(
            LabKind::Join,
            &looptake_core::clip_tools::join(vec![CLIP.to_owned(), SECOND.to_owned()], None, false)
                .expect("a join"),
            &[(CLIP, wide), (SECOND, tall)],
            json!({ "seconds": 6 }),
        )
        .await;
        let (seconds, width, height, _, audio) = probe(&dir, &joined);
        assert!((seconds - 6.0).abs() < 0.2 && audio, "{seconds}");
        assert_eq!((width, height), (Some(640), Some(360)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
