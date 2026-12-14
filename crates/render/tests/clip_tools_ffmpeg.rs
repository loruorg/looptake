//! The clip tools on real `ffmpeg`, read back with `ffprobe`. Each test makes its own short
//! fixture clips and skips, with a note, on a machine without `ffmpeg` and `ffprobe`.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::Command;

use looptake_core::clip_tools::{ClipEdit, Fit, Frame, Grade, SoundEdit, crop, join, speed, trim};
use looptake_render::clip_tools::{EditSource, clear_share};
use looptake_render::{ClipTool as _, FfmpegClipTool};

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

/// A scratch directory of its own per test, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("looptake-clip-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(args: &[&str]) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .expect("ffmpeg runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A test pattern of `seconds` at `size`, with a tone when `tone`.
fn fixture(dir: &Dir, name: &str, size: &str, seconds: u32, tone: bool) -> PathBuf {
    let path = dir.path(name);
    let video = format!("testsrc2=size={size}:rate=30:duration={seconds}");
    let mut args = vec!["-f", "lavfi", "-i", &video];
    let audio = format!("sine=frequency=440:sample_rate=44100:duration={seconds}");
    if tone {
        args.extend(["-f", "lavfi", "-i", &audio]);
    }
    let out = path.to_string_lossy().into_owned();
    args.extend([
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ]);
    if tone {
        args.extend(["-c:a", "aac"]);
    }
    args.push(&out);
    ffmpeg(&args);
    path
}

/// What `ffprobe` reads: the length in seconds, the first picture's size, and whether there is
/// a picture and a sound.
#[derive(Debug)]
struct Probe {
    seconds: f64,
    size: Option<(u64, u64)>,
    video: bool,
    audio: bool,
}

fn probe(path: &Path) -> Probe {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,width,height",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| streams.iter().find(|stream| stream["codec_type"] == kind);
    Probe {
        seconds: json["format"]["duration"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0),
        size: of("video")
            .and_then(|stream| Some((stream["width"].as_u64()?, stream["height"].as_u64()?))),
        video: of("video").is_some(),
        audio: of("audio").is_some(),
    }
}

fn tool(dir: &Dir) -> FfmpegClipTool {
    FfmpegClipTool::new("ffmpeg", &dir.0)
}

async fn run(dir: &Dir, edit: &ClipEdit, input: &Path, out: &str) -> Probe {
    let tool = tool(dir);
    let info = tool.inspect(input).await.expect("inspect");
    let output = dir.path(out);
    tool.edit(edit, &[EditSource::whole(input, info)], None, &output)
        .await
        .expect("the edit runs");
    probe(&output)
}

fn near(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 0.2
}

#[tokio::test]
async fn trim_reframe_and_sound_make_the_length_size_and_streams_asked_for() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("shape");
    let wide = fixture(&dir, "wide.mp4", "640x360", 4, true);

    let cut = run(&dir, &trim(1.0, 3.0, 4).expect("a cut"), &wide, "cut.mp4").await;
    assert!(near(cut.seconds, 2.0), "{cut:?}");
    assert!(
        cut.video && cut.audio && cut.size == Some((640, 360)),
        "{cut:?}"
    );

    for (frame, fit, size) in [
        (Frame::Vertical, crop(0.0).expect("a crop"), (1080, 1920)),
        (Frame::Square, Fit::Pad, (1080, 1080)),
        (Frame::Portrait, crop(1.0).expect("a crop"), (1080, 1350)),
        (Frame::Landscape, Fit::Pad, (1920, 1080)),
    ] {
        let made = run(&dir, &ClipEdit::Reframe { frame, fit }, &wide, "frame.mp4").await;
        assert_eq!(made.size, Some(size), "{frame:?} {fit:?}");
        assert!(made.audio && near(made.seconds, 4.0), "{made:?}");
    }

    let sound = run(
        &dir,
        &ClipEdit::Sound {
            edit: SoundEdit::Extract,
        },
        &wide,
        "sound.mp3",
    )
    .await;
    assert!(
        sound.audio && !sound.video && near(sound.seconds, 4.0),
        "{sound:?}"
    );
    let bytes = std::fs::read(dir.path("sound.mp3")).expect("the mp3");
    assert!(bytes.starts_with(b"ID3") || bytes.first() == Some(&0xFF));

    let muted = run(
        &dir,
        &ClipEdit::Sound {
            edit: SoundEdit::Remove,
        },
        &wide,
        "muted.mp4",
    )
    .await;
    assert!(
        muted.video && !muted.audio && near(muted.seconds, 4.0),
        "{muted:?}"
    );
}

#[tokio::test]
async fn speed_changes_the_length_and_keeps_the_sound() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("speed");
    let clip = fixture(&dir, "clip.mp4", "320x568", 4, true);
    let fast = run(&dir, &speed(2.0).expect("fast"), &clip, "fast.mp4").await;
    assert!(near(fast.seconds, 2.0) && fast.audio, "{fast:?}");
    let slow = run(&dir, &speed(0.5).expect("slow"), &clip, "slow.mp4").await;
    assert!(near(slow.seconds, 8.0) && slow.audio, "{slow:?}");
    assert_eq!(slow.size, Some((320, 568)));
    let silent = fixture(&dir, "silent.mp4", "320x568", 2, false);
    let quiet = run(&dir, &speed(1.5).expect("a speed"), &silent, "quiet.mp4").await;
    assert!(!quiet.audio && near(quiet.seconds, 1.33), "{quiet:?}");
}

#[tokio::test]
async fn every_grade_runs() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("grade");
    let clip = fixture(&dir, "clip.mp4", "320x568", 1, true);
    for grade in Grade::ALL {
        let made = run(&dir, &ClipEdit::Grade { grade }, &clip, "graded.mp4").await;
        assert_eq!(made.size, Some((320, 568)), "{grade:?}");
        assert!(made.audio && near(made.seconds, 1.0), "{grade:?} {made:?}");
    }
}

#[tokio::test]
async fn a_join_plays_every_clip_in_one_frame_with_the_track_under() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("join");
    let first = fixture(&dir, "first.mp4", "640x360", 3, true);
    let second = fixture(&dir, "second.mp4", "360x640", 2, false);
    let song = dir.path("song.mp3");
    let song_out = song.to_string_lossy().into_owned();
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=220:duration=8",
        "-c:a",
        "libmp3lame",
        &song_out,
    ]);
    let tool = tool(&dir);
    let sources = [
        EditSource::whole(&first, tool.inspect(&first).await.expect("inspect")),
        EditSource::whole(&second, tool.inspect(&second).await.expect("inspect")),
    ];
    let edit = join(
        vec!["a".to_owned(), "b".to_owned()],
        Some("c".to_owned()),
        false,
    )
    .expect("a join");
    for (track, out) in [(Some(song.as_path()), "joined.mp4"), (None, "plain.mp4")] {
        let output = dir.path(out);
        tool.edit(&edit, &sources, track, &output)
            .await
            .expect("the join runs");
        let made = probe(&output);
        assert_eq!(made.size, Some((640, 360)), "{made:?}");
        assert!(made.audio && near(made.seconds, 5.0), "{made:?}");
    }
}

#[tokio::test]
async fn a_cut_to_the_beat_ends_every_clip_on_a_beat_of_the_track() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("beat");
    // 120 BPM: a low kick on every beat from 0.25 s, a hat on every off-beat.
    let song = dir.path("song.mp3");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "aevalsrc='0.8*sin(2*PI*60*t)*exp(-30*mod(t-0.25,0.5))*gte(t,0.25)\
         +0.2*sin(2*PI*7000*t)*exp(-90*mod(t,0.5))':s=44100:d=14",
        "-c:a",
        "libmp3lame",
        &song.to_string_lossy(),
    ]);
    let tool = tool(&dir);
    let wav = dir.path("song.wav");
    tool.decode_audio(&song, None, &wav).await.expect("decoded");
    let (samples, rate) =
        looptake_render::beats::wav_samples(&std::fs::read(&wav).expect("the wav")).expect("pcm");
    let beats = looptake_render::beats::detect(&samples, rate).expect("beats");
    assert!((beats.bpm - 120.0).abs() < 2.0, "{}", beats.bpm);

    let clips = [
        fixture(&dir, "a.mp4", "360x640", 3, true),
        fixture(&dir, "b.mp4", "360x640", 4, false),
        fixture(&dir, "c.mp4", "360x640", 3, true),
    ];
    let mut infos = Vec::new();
    for clip in &clips {
        infos.push(tool.inspect(clip).await.expect("inspect"));
    }
    let lengths: Vec<u32> = infos
        .iter()
        .map(|info| info.duration_ms.unwrap_or(0))
        .collect();
    let cuts = looptake_render::beats::cut_lengths(&lengths, &beats.times_ms);
    let mut at = 0;
    for cut in &cuts {
        at += cut;
        assert!(
            beats.times_ms.iter().any(|beat| beat.abs_diff(at) <= 30),
            "a cut at {at} ms is not on a beat: {:?}",
            beats.times_ms
        );
    }
    let sources: Vec<EditSource<'_>> = clips
        .iter()
        .zip(&infos)
        .zip(&cuts)
        .map(|((path, info), cut)| EditSource {
            play_ms: Some(*cut),
            ..EditSource::whole(path, *info)
        })
        .collect();
    let edit = join(
        vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
        Some("song".to_owned()),
        true,
    )
    .expect("a join");
    let output = dir.path("cut.mp4");
    tool.edit(&edit, &sources, Some(&song), &output)
        .await
        .expect("the join runs");
    let made = probe(&output);
    assert!(
        made.audio && near(made.seconds, f64::from(at) / 1_000.0),
        "{made:?} against {at} ms"
    );
}

#[tokio::test]
async fn a_keyed_cutout_is_a_png_with_clear_pixels() {
    if !have_tools() {
        return;
    }
    let dir = Dir::new("key");
    let green = dir.path("green.png");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=0x00FF00:s=200x200",
        "-vf",
        "drawbox=x=50:y=50:w=100:h=100:color=red:t=fill",
        "-frames:v",
        "1",
        &green.to_string_lossy(),
    ]);
    let keyed = dir.path("keyed.png");
    tool(&dir).key_out(&green, &keyed).await.expect("keyed");
    let bytes = std::fs::read(&keyed).expect("the png");
    let share = clear_share(&bytes).expect("an alpha channel");
    // The red square is a quarter of the frame; the green around it goes clear.
    assert!((0.7..0.8).contains(&share), "{share}");
    assert_eq!(
        clear_share(&std::fs::read(&green).expect("the source")),
        None
    );
}

/// The RGB of one pixel of a picture, read back through `ffmpeg` as raw RGB.
fn rgb_at(picture: &Path, x: u32, y: u32) -> [u8; 3] {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(picture)
        .args([
            "-vf",
            &format!("crop=1:1:{x}:{y}"),
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .expect("ffmpeg runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    [output.stdout[0], output.stdout[1], output.stdout[2]]
}

#[tokio::test]
async fn the_mark_is_laid_over_a_video_and_a_still_and_keeps_their_shape() {
    use looptake_render::clip_tools::MarkedFile;
    if !have_tools() {
        return;
    }
    let dir = Dir::new("mark");
    let fonts = looptake_render::FontSet::embedded().expect("fonts");
    let mark = looptake_render::Mark::for_frame(&fonts, 360, 640).expect("a mark");
    let png = dir.path("mark.png");
    std::fs::write(&png, mark.png().expect("a png")).expect("the mark");
    let (x, y) = mark.position();
    let inside = (
        u32::try_from(x).expect("x") + 6,
        u32::try_from(y).expect("y") + 3,
    );

    let clip = fixture(&dir, "clip.mp4", "360x640", 2, true);
    let marked = dir.path("marked.mp4");
    tool(&dir)
        .mark(&clip, &png, (x, y), MarkedFile::Video, &marked)
        .await
        .expect("the video is marked");
    let made = probe(&marked);
    assert!(
        made.video && made.audio && made.size == Some((360, 640)) && near(made.seconds, 2.0),
        "{made:?}"
    );

    let white = dir.path("white.jpg");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=white:s=360x640",
        "-frames:v",
        "1",
        &white.to_string_lossy(),
    ]);
    let still = dir.path("marked.jpg");
    tool(&dir)
        .mark(&white, &png, (x, y), MarkedFile::Still, &still)
        .await
        .expect("the still is marked");
    assert_eq!(probe(&still).size, Some((360, 640)));
    let plate = rgb_at(&still, inside.0, inside.1);
    assert!(
        plate.iter().all(|c| *c < 200),
        "a dark plate, got {plate:?}"
    );
    assert!(
        rgb_at(&still, 10, 10).iter().all(|c| *c > 240),
        "the rest is untouched"
    );
}
