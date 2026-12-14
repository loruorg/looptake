//! The house loudness on real `ffmpeg`: what a render's soundtrack measures after the mix and
//! the encode. Skips, with a note, on a machine without `ffmpeg`.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::Command;

use looptake_render::sfx::{Cue, Sound};
use looptake_render::{
    AudioInput, AudioKind, ClipTool as _, EncodeOptions, Encoder as _, FfmpegClipTool,
    FfmpegEncoder, FrameError, FrameSource, FrameSpec,
};

fn have_ffmpeg() -> bool {
    let found = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !found {
        eprintln!("skipped: ffmpeg is not on the path");
    }
    found
}

/// A scratch directory of its own per test, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("looptake-loudness-{name}-{}", std::process::id()));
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

/// Write `expr` (an `aevalsrc` expression) as a WAV.
fn tone(dir: &Dir, name: &str, expr: &str, rate: u32, seconds: u32, channels: &str) -> PathBuf {
    let path = dir.path(name);
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!("aevalsrc={expr}:s={rate}:d={seconds}"))
        .args(["-ac", channels])
        .arg(&path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    path
}

/// A quiet, speech-like voice: a tone that comes and goes three times a second, about −40 LUFS.
fn quiet_voice(dir: &Dir) -> PathBuf {
    tone(
        dir,
        "voice.wav",
        "0.02*sin(2*PI*220*t)*(0.55+0.45*sin(2*PI*3*t))",
        24_000,
        6,
        "1",
    )
}

/// Six seconds of digital silence, for a mix with nothing spoken over the music.
fn silence(dir: &Dir) -> PathBuf {
    tone(dir, "silence.wav", "0", 24_000, 6, "1")
}

/// A music bed mastered hot: a near-full-scale tone, about −4 LUFS.
fn loud_music(dir: &Dir) -> PathBuf {
    tone(dir, "music.wav", "0.9*sin(2*PI*330*t)", 44_100, 3, "2")
}

/// Black frames, so the encode is quick and the audio is all there is to measure.
struct Black(FrameSpec, u32);

impl FrameSource for Black {
    fn spec(&self) -> FrameSpec {
        self.0
    }

    fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool, FrameError> {
        if self.1 >= self.0.frame_count {
            return Ok(false);
        }
        self.1 += 1;
        out.clear();
        out.resize(self.0.frame_bytes(), 0);
        for alpha in out.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        Ok(true)
    }
}

/// Encode six seconds of black over `audio` and return the MP4.
async fn encode(dir: &Dir, audio: &AudioInput) -> PathBuf {
    encode_with(dir, Some(audio), Vec::new(), "out.mp4").await
}

/// Encode six seconds of black over `audio` with `cues` mixed in, as `name`.
async fn encode_with(dir: &Dir, audio: Option<&AudioInput>, cues: Vec<Cue>, name: &str) -> PathBuf {
    let spec = FrameSpec {
        width: 64,
        height: 64,
        fps: 30,
        frame_count: 180,
    };
    let encoder = FfmpegEncoder::with_work_dir(&dir.0);
    let video = encoder
        .encode(
            &mut Black(spec, 0),
            audio,
            &EncodeOptions::new(spec, "loudness").with_sfx(cues),
        )
        .await
        .expect("encode");
    let path = dir.path(name);
    std::fs::write(&path, &video.bytes).expect("write the mp4");
    path
}

/// Integrated loudness (LUFS) and sample peak (dBFS), as `ebur128` reports them.
fn measure(path: &Path) -> (f64, f64) {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", "ebur128=peak=sample", "-f", "null", "-"])
        .output()
        .expect("ffmpeg runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let summary = stderr.rsplit("Summary:").next().unwrap_or_default();
    let value = |key: &str| -> f64 {
        summary
            .lines()
            .find_map(|line| line.trim().strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no `{key}` in the ebur128 summary: {summary}"))
    };
    (value("I:"), value("Peak:"))
}

#[tokio::test]
async fn narration_alone_lands_at_dialog_level_under_the_ceiling() {
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("tts");
    let voice = quiet_voice(&dir);
    let out = encode(&dir, &AudioInput::new(&voice, AudioKind::Tts)).await;
    let (integrated, peak) = measure(&out);
    assert!(
        (-18.0..=-14.0).contains(&integrated),
        "{integrated} LUFS is not dialog level"
    );
    assert!(peak <= -0.9, "{peak} dBFS is over the ceiling");
}

#[tokio::test]
async fn music_under_a_voice_stays_under_it_and_the_mix_is_limited_once() {
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("mix");
    let voice = quiet_voice(&dir);
    let music = loud_music(&dir);
    let mixed = dir.path("mixed.wav");
    FfmpegClipTool::new("ffmpeg", &dir.0)
        .mix_music(Some(&voice), &music, 6_000, &mixed)
        .await
        .expect("mix");
    let out = encode(&dir, &AudioInput::new(&mixed, AudioKind::Mix)).await;
    let (integrated, peak) = measure(&out);
    assert!(
        (-18.0..=-13.0).contains(&integrated),
        "{integrated} LUFS: the voice should carry the mix at dialog level"
    );
    assert!(peak <= -0.9, "{peak} dBFS is over the ceiling");

    // The same bed with nothing said over it: what the music alone contributes to the mix.
    let bed = dir.path("bed.wav");
    FfmpegClipTool::new("ffmpeg", &dir.0)
        .mix_music(Some(&silence(&dir)), &music, 6_000, &bed)
        .await
        .expect("mix over silence");
    let (under, _) = measure(&bed);
    assert!(
        under < integrated - 9.0,
        "the music ({under} LUFS) must sit well under the voice ({integrated} LUFS)"
    );
}

#[tokio::test]
async fn the_deck_gain_reaches_the_output() {
    // ffmpeg keeps only the last `-af` per stream, so a gain passed in its own option was lost.
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("gain");
    let music = loud_music(&dir);
    let unity = encode(&dir, &AudioInput::new(&music, AudioKind::Track)).await;
    let (at_unity, _) = measure(&unity);
    let ducked = encode(
        &dir,
        &AudioInput::new(&music, AudioKind::Track).with_gain_db(-12.0),
    )
    .await;
    let (at_minus_12, _) = measure(&ducked);
    assert!(
        at_unity - at_minus_12 > 9.0,
        "-12 dB moved the output from {at_unity} to {at_minus_12} LUFS"
    );
}

/// The audio stream's length in seconds, as `ffprobe` reads it.
fn audio_seconds(path: &Path) -> f64 {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries"])
        .args([
            "stream=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .expect("ffprobe runs");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("no audio stream in {}", path.display()))
}

/// A busy six seconds: every sound, as a composed deck spaces them.
fn busy_cues() -> Vec<Cue> {
    [
        (0, Sound::Impact),
        (1_200, Sound::Whoosh),
        (1_900, Sound::Pop),
        (2_500, Sound::Tick),
        (3_100, Sound::Tick),
        (3_800, Sound::Whoosh),
        (4_400, Sound::Pop),
        (5_200, Sound::Ding),
    ]
    .into_iter()
    .map(|(at_ms, sound)| Cue { at_ms, sound })
    .collect()
}

#[tokio::test]
async fn sound_effects_sit_under_the_voice_and_leave_its_loudness_where_it_was() {
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("sfx");
    let voice = AudioInput::new(quiet_voice(&dir), AudioKind::Tts);
    let plain = encode_with(&dir, Some(&voice), Vec::new(), "plain.mp4").await;
    let with = encode_with(&dir, Some(&voice), busy_cues(), "sfx.mp4").await;
    let (before, _) = measure(&plain);
    let (after, peak) = measure(&with);
    eprintln!("voice alone {before} LUFS; with sound effects {after} LUFS, peak {peak} dBFS");
    assert!(
        (-18.0..=-14.0).contains(&after),
        "{after} LUFS: the voice is no longer at dialog level"
    );
    assert!(
        (after - before).abs() <= 1.0,
        "the effects moved the loudness from {before} to {after} LUFS"
    );
    assert!(peak <= -0.9, "{peak} dBFS is over the ceiling");
    let seconds = audio_seconds(&with);
    assert!((seconds - 6.0).abs() < 0.1, "the audio is {seconds} s long");
}

#[tokio::test]
async fn sound_effects_with_no_voice_still_make_a_soundtrack() {
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("sfx-alone");
    let out = encode_with(&dir, None, busy_cues(), "alone.mp4").await;
    let (integrated, peak) = measure(&out);
    eprintln!("sound effects alone: {integrated} LUFS, peak {peak} dBFS");
    assert!(integrated > -50.0, "{integrated} LUFS is silence");
    assert!(
        integrated < -20.0,
        "{integrated} LUFS: alone, the effects are still quieter than a voice"
    );
    assert!(peak <= -0.9, "{peak} dBFS is over the ceiling");
    let seconds = audio_seconds(&out);
    assert!((seconds - 6.0).abs() < 0.1, "the audio is {seconds} s long");
}

#[tokio::test]
async fn sound_effects_over_a_music_mix_keep_it_under_the_ceiling() {
    // A stereo mix at 44.1 kHz under mono 48 kHz effects: the graph has to agree on a format.
    if !have_ffmpeg() {
        return;
    }
    let dir = Dir::new("sfx-mix");
    let mixed = dir.path("mixed.wav");
    FfmpegClipTool::new("ffmpeg", &dir.0)
        .mix_music(Some(&quiet_voice(&dir)), &loud_music(&dir), 6_000, &mixed)
        .await
        .expect("mix");
    let mix = AudioInput::new(&mixed, AudioKind::Mix);
    let (before, _) = measure(&encode_with(&dir, Some(&mix), Vec::new(), "plain.mp4").await);
    let out = encode_with(&dir, Some(&mix), busy_cues(), "sfx.mp4").await;
    let (after, peak) = measure(&out);
    eprintln!("music mix {before} LUFS; with sound effects {after} LUFS, peak {peak} dBFS");
    assert!((after - before).abs() <= 1.0, "{before} -> {after} LUFS");
    assert!(peak <= -0.9, "{peak} dBFS is over the ceiling");
}
