//! Join clips cut on the beat of a track, then grade the result, on this machine.
//!
//! The path a Lab join with `onBeat` and a grade step take on the worker ([`beats::detect`],
//! [`beats::cut_lengths`], then [`FfmpegClipTool::edit`]), with no database, queue or storage.
//! For showcase videos, and for hearing a change to the beat finder before it ships. Needs
//! `ffmpeg` on `PATH`.
//!
//! ```sh
//! cargo run --release -p looptake-render --example beat_cut -- \
//!     --track song.mp3 --grade film --out /tmp/cut.mp4 one.mp4 two.mp4 three.mp4
//! ```
//!
//! - `--track FILE`: the music the clips are cut to and mixed over.
//! - `--grade NAME`: a colour preset for the joined clip (`film`, `warm`, `vhs`, …). Optional.
//! - `--out FILE`: the MP4.
//! - The clips, 2 to 10, in the order they play.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use looptake_core::clip_tools::{ClipEdit, Grade, join};
use looptake_render::beats;
use looptake_render::clip_tools::EditSource;
use looptake_render::{ClipTool as _, FfmpegClipTool};

const USAGE: &str = "usage: beat_cut --track FILE [--grade NAME] --out FILE CLIP CLIP [CLIP]...";

struct Args {
    track: PathBuf,
    grade: Option<Grade>,
    out: PathBuf,
    clips: Vec<PathBuf>,
}

fn args() -> Result<Args, String> {
    let mut track = None;
    let mut grade = None;
    let mut out = None;
    let mut clips = Vec::new();
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        let mut value = || given.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--track" => track = Some(PathBuf::from(value()?)),
            "--grade" => {
                let name = value()?;
                grade = Some(Grade::parse(&name).ok_or(format!("no grade `{name}`"))?);
            }
            "--out" => out = Some(PathBuf::from(value()?)),
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            clip => clips.push(PathBuf::from(clip)),
        }
    }
    Ok(Args {
        track: track.ok_or("--track is required")?,
        grade,
        out: out.ok_or("--out is required")?,
        clips,
    })
}

fn named(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

async fn run(args: Args) -> Result<(), String> {
    let work = std::env::temp_dir().join(format!("looptake-beat-cut-{}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let tool = FfmpegClipTool::new("ffmpeg", &work);

    let mut infos = Vec::with_capacity(args.clips.len());
    for clip in &args.clips {
        infos.push(
            tool.inspect(clip)
                .await
                .map_err(|error| format!("{}: {error}", named(clip)))?,
        );
    }
    let wav = work.join("track.wav");
    tool.decode_audio(&args.track, None, &wav)
        .await
        .map_err(|error| error.to_string())?;
    let bytes = std::fs::read(&wav).map_err(|error| error.to_string())?;
    let found =
        beats::wav_samples(&bytes).and_then(|(samples, rate)| beats::detect(&samples, rate));
    let lengths: Vec<u32> = infos
        .iter()
        .map(|info| info.duration_ms.unwrap_or(0))
        .collect();
    let cuts = if let Some(found) = &found {
        eprintln!("{:.1} BPM, {} beats", found.bpm, found.times_ms.len());
        beats::cut_lengths(&lengths, &found.times_ms)
    } else {
        eprintln!("no steady beat: the clips play whole");
        lengths.clone()
    };
    for ((clip, length), cut) in args.clips.iter().zip(&lengths).zip(&cuts) {
        eprintln!("{}: {length} ms, plays {cut} ms", named(clip));
    }

    let edit = join(
        args.clips.iter().map(|clip| named(clip)).collect(),
        Some(named(&args.track)),
        true,
    )
    .map_err(|error| error.to_string())?;
    let sources: Vec<EditSource<'_>> = args
        .clips
        .iter()
        .zip(&infos)
        .zip(&cuts)
        .map(|((path, info), cut)| EditSource {
            play_ms: found.as_ref().map(|_| *cut),
            ..EditSource::whole(path, *info)
        })
        .collect();
    let joined = if args.grade.is_some() {
        work.join("joined.mp4")
    } else {
        args.out.clone()
    };
    tool.edit(&edit, &sources, Some(&args.track), &joined)
        .await
        .map_err(|error| error.to_string())?;
    if let Some(grade) = args.grade {
        let info = tool
            .inspect(&joined)
            .await
            .map_err(|error| error.to_string())?;
        tool.edit(
            &ClipEdit::Grade { grade },
            &[EditSource::whole(&joined, info)],
            None,
            &args.out,
        )
        .await
        .map_err(|error| error.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&work);
    eprintln!("wrote {}", named(&args.out));
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = match args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
