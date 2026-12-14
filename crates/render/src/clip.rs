//! Long video to shorts: the `ffmpeg` commands that pull the audio, cut a moment, reframe it to
//! 9:16 over a blurred fill and burn word-timed captions.
//!
//! The argv builders are pure so tests check them without running `ffmpeg`.

use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use looptake_core::BrandKit;
use looptake_core::clip_tools::ClipEdit;
use looptake_core::deck::{CaptionStyle, FontFamily};
use looptake_core::speech::WordTiming;

use crate::captions::CaptionScript;
use crate::clip_tools::EditSource;
use crate::dub::Fit;
use crate::loudness;

/// Output frame.
pub const CLIP_WIDTH: u32 = 1080;
pub const CLIP_HEIGHT: u32 = 1920;

/// Why a clip step failed.
#[derive(Debug, thiserror::Error)]
pub enum ClipError {
    #[error("`{binary}` could not be started: {reason}")]
    Spawn { binary: String, reason: String },
    #[error("ffmpeg refused the input: {stderr}")]
    Failed { stderr: String },
    #[error("{what}: {reason}")]
    Io { what: &'static str, reason: String },
}

/// One cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutSpec {
    pub input: PathBuf,
    pub output: PathBuf,
    pub start_ms: u32,
    pub end_ms: u32,
    /// An `.ass` file to burn in.
    pub captions: Option<PathBuf>,
    /// Where the caption fonts are.
    pub fonts_dir: Option<PathBuf>,
}

fn seconds(ms: u32) -> String {
    format!("{}.{:03}", ms / 1_000, ms % 1_000)
}

/// Quote a path for a filter argument.
pub(crate) fn filter_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        match ch {
            '\'' => out.push_str("'\\''"),
            ':' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Mono 16 kHz MP3 at 32 kbps: small enough to send an hour to a model.
#[must_use]
pub fn audio_argv(input: &Path, output: &Path) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "16000".into(),
        "-c:a".into(),
        "libmp3lame".into(),
        "-b:a".into(),
        "32k".into(),
        output.to_string_lossy().into_owned(),
    ]
}

/// 9:16 from any shape: the centre, cropped to at most 4:5, over a blurred fill of the same frame.
/// A vertical source fills the frame with no visible fill.
#[must_use]
pub fn reframe_filter(captions: Option<&Path>, fonts_dir: Option<&Path>) -> String {
    let (w, h) = (CLIP_WIDTH, CLIP_HEIGHT);
    let mut filter = format!(
        "[0:v]split=2[bg][fg];\
         [bg]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=24:2,\
         eq=brightness=-0.08[fill];\
         [fg]crop='min(iw,ih*4/5)':ih,scale={w}:{h}:force_original_aspect_ratio=decrease[main];\
         [fill][main]overlay=(W-w)/2:(H-h)/2,setsar=1,format=yuv420p"
    );
    if let Some(captions) = captions {
        let _ = write!(filter, ",subtitles={}", filter_path(captions));
        if let Some(fonts) = fonts_dir {
            let _ = write!(filter, ":fontsdir={}", filter_path(fonts));
        }
    }
    filter.push_str("[v]");
    filter
}

/// Cut `[start, end)`, reframe, burn captions, encode H.264 and AAC.
#[must_use]
pub fn cut_argv(spec: &CutSpec) -> Vec<String> {
    let duration = spec.end_ms.saturating_sub(spec.start_ms).max(1);
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-ss".into(),
        seconds(spec.start_ms),
        "-i".into(),
        spec.input.to_string_lossy().into_owned(),
        "-t".into(),
        seconds(duration),
        "-filter_complex".into(),
        reframe_filter(spec.captions.as_deref(), spec.fonts_dir.as_deref()),
        "-map".into(),
        "[v]".into(),
        "-map".into(),
        "0:a?".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "21".into(),
        "-r".into(),
        "30".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "128k".into(),
        "-movflags".into(),
        "+faststart".into(),
        spec.output.to_string_lossy().into_owned(),
    ]
}

/// One PNG frame at `at_ms`.
#[must_use]
pub fn poster_argv(input: &Path, output: &Path, at_ms: u32) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-ss".into(),
        seconds(at_ms),
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-frames:v".into(),
        "1".into(),
        output.to_string_lossy().into_owned(),
    ]
}

/// The input length from ffmpeg's banner: `Duration: 01:02:03.45`.
#[must_use]
pub fn parse_duration(stderr: &str) -> Option<u32> {
    let rest = stderr.split("Duration: ").nth(1)?;
    let stamp = rest.split([',', ' ', '\n']).next()?;
    let mut parts = stamp.split(':');
    let hours: u32 = parts.next()?.parse().ok()?;
    let minutes: u32 = parts.next()?.parse().ok()?;
    let secs = parts.next()?;
    let (whole, frac) = secs.split_once('.').unwrap_or((secs, "0"));
    let whole: u32 = whole.parse().ok()?;
    let frac: String = frac.chars().chain("000".chars()).take(3).collect();
    let millis: u32 = frac.parse().ok()?;
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(whole.checked_mul(1_000)?)?
        .checked_add(millis)
}

/// What a clip holds, from `ffmpeg`'s description of its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClipInfo {
    pub duration_ms: Option<u32>,
    /// Whether it has a sound track.
    pub has_audio: bool,
    /// The picture's size as it plays, after any rotation.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// Read the input without writing anything: `ffmpeg` describes it on stderr.
#[must_use]
pub fn inspect_argv(input: &Path) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-t".into(),
        "0".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]
}

/// The input's length, sound and frame from `ffmpeg`'s description of input 0. Cover art is not
/// a picture, and a rotated clip plays with its sides swapped.
#[must_use]
pub fn parse_streams(stderr: &str) -> ClipInfo {
    let input = stderr
        .split("Stream mapping:")
        .next()
        .unwrap_or(stderr)
        .split("Output #0")
        .next()
        .unwrap_or(stderr);
    let mut info = ClipInfo {
        duration_ms: parse_duration(input),
        ..ClipInfo::default()
    };
    let mut rotated = false;
    for line in input.lines() {
        let line = line.trim();
        if line.contains("rotation of -90") || line.contains("rotation of 90") {
            rotated = true;
        }
        if !line.starts_with("Stream #0:") {
            continue;
        }
        if line.contains(": Audio:") {
            info.has_audio = true;
        } else if line.contains(": Video:")
            && !line.contains("attached pic")
            && info.width.is_none()
        {
            let size = line.split(',').find_map(|part| {
                let token = part.split_whitespace().next()?;
                let (width, height) = token.split_once('x')?;
                Some((width.parse::<u32>().ok()?, height.parse::<u32>().ok()?))
            });
            if let Some((width, height)) = size.filter(|(width, height)| *width > 0 && *height > 0)
            {
                info.width = Some(width);
                info.height = Some(height);
            }
        }
    }
    if rotated {
        std::mem::swap(&mut info.width, &mut info.height);
    }
    info
}

/// `video` with no sound: the picture copied as is.
#[must_use]
pub fn mute_argv(video: &Path, output: &Path) -> Vec<String> {
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-i"]
        .map(String::from)
        .to_vec();
    argv.push(video.to_string_lossy().into_owned());
    argv.extend(
        [
            "-map",
            "0:v:0",
            "-c:v",
            "copy",
            "-an",
            "-movflags",
            "+faststart",
        ]
        .map(String::from),
    );
    argv.push(output.to_string_lossy().into_owned());
    argv
}

/// `video` with `subtitles` (an `.ass` file) burned in by libass, its sound kept.
#[must_use]
pub fn burn_argv(
    video: &Path,
    subtitles: &Path,
    fonts_dir: Option<&Path>,
    output: &Path,
) -> Vec<String> {
    let mut filter = format!("subtitles={}", filter_path(subtitles));
    if let Some(fonts) = fonts_dir {
        let _ = write!(filter, ":fontsdir={}", filter_path(fonts));
    }
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-i"]
        .map(String::from)
        .to_vec();
    argv.push(video.to_string_lossy().into_owned());
    argv.extend(["-map", "0:v:0", "-map", "0:a:0?", "-vf"].map(String::from));
    argv.push(filter);
    argv.extend(
        [
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-movflags",
            "+faststart",
        ]
        .map(String::from),
    );
    argv.push(output.to_string_lossy().into_owned());
    argv
}

/// How burned captions look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipCaptionStyle {
    pub font: &'static str,
    pub size: u32,
    pub fill: String,
    pub stroke: String,
    pub highlight: String,
    /// Normalised baseline, 0 top to 1 bottom.
    pub position_permille: u32,
    pub preset: CaptionStyle,
}

impl Default for ClipCaptionStyle {
    fn default() -> Self {
        Self {
            font: font_name(FontFamily::Display),
            size: 78,
            fill: "#ffffff".to_owned(),
            stroke: "#000000".to_owned(),
            highlight: "#ffd400".to_owned(),
            position_permille: 780,
            preset: CaptionStyle::Karaoke,
        }
    }
}

impl ClipCaptionStyle {
    /// The brand kit's caption look, when there is a kit.
    #[must_use]
    pub fn from_kit(kit: Option<&BrandKit>) -> Self {
        let mut style = Self::default();
        let Some(kit) = kit else {
            return style;
        };
        style.font = font_name(kit.font);
        style.preset = kit.captions.preset;
        if let Some(fill) = kit.captions.fill.clone().or_else(|| kit.text_color.clone()) {
            style.fill = fill;
        }
        if let Some(stroke) = kit.captions.stroke.clone() {
            style.stroke = stroke;
        }
        if let Some(highlight) = kit
            .captions
            .highlight
            .clone()
            .or_else(|| kit.primary_color.clone())
        {
            style.highlight = highlight;
        }
        // Rounded to whole permille; the inputs are three fixed values.
        style.position_permille = match kit.captions.placement {
            looptake_core::CaptionPlacement::Top => 200,
            looptake_core::CaptionPlacement::Middle => 500,
            looptake_core::CaptionPlacement::Bottom => 780,
        };
        style
    }
}

/// The family name inside each embedded font file.
#[must_use]
pub const fn font_name(family: FontFamily) -> &'static str {
    match family {
        FontFamily::Display => "Bricolage Grotesque 96pt ExtraBold",
        FontFamily::Body => "Instrument Sans",
        FontFamily::Mono => "JetBrains Mono",
    }
}

/// `#rrggbb` to ASS `&H00bbggrr`.
fn ass_colour(hex: &str) -> String {
    let hex = hex.trim_start_matches('#');
    if hex.len() < 6 || !hex.is_ascii() {
        return "&H00FFFFFF".to_owned();
    }
    format!(
        "&H00{}{}{}",
        hex[4..6].to_ascii_uppercase(),
        hex[2..4].to_ascii_uppercase(),
        hex[0..2].to_ascii_uppercase()
    )
}

pub(crate) fn ass_time(ms: u32) -> String {
    let cs = ms / 10;
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360_000,
        (cs / 6_000) % 60,
        (cs / 100) % 60,
        cs % 100
    )
}

fn ass_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('{', "(")
        .replace('}', ")")
}

/// An ASS subtitle file for one clip. Words are relative to the clip's start. Karaoke writes one
/// event per word with the spoken word in the highlight colour; block writes one per cue.
#[must_use]
pub fn ass_captions(words: Vec<WordTiming>, style: &ClipCaptionStyle) -> Option<String> {
    let script = CaptionScript::new(words).ok()?;
    if script.is_empty() {
        return None;
    }
    let cues = script.cues(style.preset);
    let margin = CLIP_HEIGHT.saturating_sub(CLIP_HEIGHT * style.position_permille / 1_000);
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {CLIP_WIDTH}\nPlayResY: {CLIP_HEIGHT}\n\
         WrapStyle: 2\nScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Caption,{font},{size},{fill},{fill},{stroke},&H80000000,1,0,0,0,100,100,0,0,1,6,0,2,80,80,{margin},1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        font = style.font,
        size = style.size,
        fill = ass_colour(&style.fill),
        stroke = ass_colour(&style.stroke),
    );
    let highlight = ass_colour(&style.highlight);
    for cue in &cues {
        if style.preset == CaptionStyle::Block {
            let text = cue
                .lines
                .iter()
                .map(|line| ass_text(&line.text))
                .collect::<Vec<_>>()
                .join("\\N");
            let _ = writeln!(
                out,
                "Dialogue: 0,{},{},Caption,,0,0,0,,{text}",
                ass_time(cue.start_ms),
                ass_time(cue.end_ms)
            );
            continue;
        }
        let words: Vec<_> = cue.words().collect();
        for (index, active) in words.iter().enumerate() {
            let start = if index == 0 {
                cue.start_ms
            } else {
                active.start_ms
            };
            let end = words
                .get(index + 1)
                .map_or(cue.end_ms, |next| next.start_ms)
                .max(start + 1);
            let mut seen = 0;
            let text = cue
                .lines
                .iter()
                .map(|line| {
                    line.words
                        .iter()
                        .map(|word| {
                            let lit = seen == index;
                            seen += 1;
                            if lit {
                                format!("{{\\c{highlight}}}{}{{\\r}}", ass_text(&word.text))
                            } else {
                                ass_text(&word.text)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("\\N");
            let _ = writeln!(
                out,
                "Dialogue: 0,{},{},Caption,,0,0,0,,{text}",
                ass_time(start),
                ass_time(end)
            );
        }
    }
    Some(out)
}

/// Runs the clip commands.
#[async_trait]
pub trait ClipTool: Send + Sync + fmt::Debug {
    /// Write the audio track to `output` and return the input's length in ms.
    async fn extract_audio(&self, input: &Path, output: &Path) -> Result<u32, ClipError>;
    async fn cut(&self, spec: &CutSpec) -> Result<(), ClipError>;
    async fn poster(&self, input: &Path, output: &Path, at_ms: u32) -> Result<(), ClipError>;
    /// A directory holding the caption fonts.
    async fn fonts_dir(&self) -> Option<PathBuf>;
    /// Write a WAV of `duration_ms`: the music looped and ducked under the voice levelled to
    /// dialog loudness, or the music alone at a softer level when there is no voice. Mux a mix
    /// with a voice as [`crate::AudioKind::Mix`], so the encoder does not level it again.
    async fn mix_music(
        &self,
        voice: Option<&Path>,
        music: &Path,
        duration_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError>;
    /// Decode any audio to a mono WAV and return its length in ms. `pcm_rate` reads the input as
    /// raw 16-bit mono PCM at that rate. See [`crate::dub::decode_argv`].
    async fn decode_audio(
        &self,
        input: &Path,
        pcm_rate: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError>;
    /// `[start, end)` of the input's sound as a mono WAV.
    async fn slice_audio(
        &self,
        input: &Path,
        start_ms: u32,
        end_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError>;
    /// A decoded segment fitted to its slot. See [`crate::dub::fit`].
    async fn fit_audio(&self, input: &Path, plan: Fit, output: &Path) -> Result<(), ClipError>;
    /// One track of `duration_ms`: each piece at its start, over `bed` at the given dB.
    async fn lay_track(
        &self,
        pieces: &[(PathBuf, u32)],
        duration_ms: u32,
        bed: Option<(&Path, f64)>,
        output: &Path,
    ) -> Result<(), ClipError>;
    /// A track as an MP3.
    async fn encode_mp3(&self, input: &Path, output: &Path) -> Result<(), ClipError>;
    /// `video` with its sound replaced by `audio`, and `subtitles` (an `.ass` file) burned in.
    async fn replace_audio(
        &self,
        video: &Path,
        audio: &Path,
        subtitles: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError>;
    /// What a clip holds: its length, whether it has sound, and its frame.
    async fn inspect(&self, input: &Path) -> Result<ClipInfo, ClipError>;
    /// `video` with `subtitles` (an `.ass` file) burned in, its sound kept.
    async fn burn(&self, video: &Path, subtitles: &Path, output: &Path) -> Result<(), ClipError>;
    /// `video` with its sound removed.
    async fn mute(&self, video: &Path, output: &Path) -> Result<(), ClipError>;
    /// A clip tool's edit of `sources`, with a join's `track`. See
    /// [`crate::clip_tools::edit_argv`].
    async fn edit(
        &self,
        edit: &ClipEdit,
        sources: &[EditSource<'_>],
        track: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError>;
    /// A cutout's flat key colour made transparent, as a PNG. See [`crate::clip_tools::key_argv`].
    async fn key_out(&self, input: &Path, output: &Path) -> Result<(), ClipError>;
    /// Write the frame a re-sync animates to `output`, a JPEG, and return its time: `at_ms` when
    /// given, else the one [`crate::frames::pick`] chooses.
    async fn pick_frame(
        &self,
        input: &Path,
        at_ms: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError>;
    /// `input` with the mark (a PNG at `mark`) laid over it at `at`. See
    /// [`crate::clip_tools::mark_argv`].
    async fn mark(
        &self,
        input: &Path,
        mark: &Path,
        at: (i32, i32),
        file: crate::clip_tools::MarkedFile,
        output: &Path,
    ) -> Result<(), ClipError>;
}

/// `ffmpeg` arguments for [`ClipTool::mix_music`].
///
/// The voice is levelled to [`loudness::DIALOG`] before the music goes under it, so the bed sits
/// at the same distance below any speech model's output. No limiter: the encoder adds the one
/// [`loudness::CEILING`] the output gets, so the mix is written as 32-bit float to keep peaks
/// above 0 dBFS for it rather than clipping them here.
#[must_use]
pub fn mix_argv(
    voice: Option<&Path>,
    music: &Path,
    duration_ms: u32,
    output: &Path,
) -> Vec<String> {
    let seconds = format!("{}.{:03}", duration_ms / 1_000, duration_ms % 1_000);
    let fade_at = format!(
        "{:.3}",
        f64::from(duration_ms.saturating_sub(800)) / 1_000.0
    );
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-y"]
        .map(String::from)
        .to_vec();
    let filter = if let Some(voice) = voice {
        argv.extend(["-i".to_owned(), voice.to_string_lossy().into_owned()]);
        argv.extend(["-stream_loop", "-1", "-i"].map(String::from));
        argv.push(music.to_string_lossy().into_owned());
        format!(
            "[1:a]volume={},afade=t=in:d=0.4,afade=t=out:st={fade_at}:d=0.8[m];\
             [0:a]{},apad[v];[v][m]amix=inputs=2:duration=longest:normalize=0[a]",
            loudness::MUSIC_UNDER_VOICE,
            loudness::DIALOG,
        )
    } else {
        argv.extend(["-stream_loop", "-1", "-i"].map(String::from));
        argv.push(music.to_string_lossy().into_owned());
        format!(
            "[0:a]volume={},afade=t=in:d=0.4,afade=t=out:st={fade_at}:d=0.8[a]",
            loudness::MUSIC_ALONE
        )
    };
    argv.extend(["-filter_complex".to_owned(), filter]);
    argv.extend(["-map", "[a]", "-t"].map(String::from));
    argv.push(seconds);
    argv.extend(["-ar", "48000", "-ac", "2", "-c:a", "pcm_f32le"].map(String::from));
    argv.push(output.to_string_lossy().into_owned());
    argv
}

/// The real tool: `ffmpeg` on the path or at `binary`.
#[derive(Debug, Clone)]
pub struct FfmpegClipTool {
    binary: PathBuf,
    work_dir: PathBuf,
}

impl FfmpegClipTool {
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>, work_dir: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            work_dir: work_dir.into(),
        }
    }

    async fn run(&self, argv: &[String]) -> Result<String, ClipError> {
        let output = tokio::process::Command::new(&self.binary)
            .args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|error| ClipError::Spawn {
                binary: self.binary.to_string_lossy().into_owned(),
                reason: error.to_string(),
            })?;
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() {
            Ok(stderr)
        } else {
            let tail: String = stderr
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ");
            Err(ClipError::Failed { stderr: tail })
        }
    }
}

#[async_trait]
impl ClipTool for FfmpegClipTool {
    async fn extract_audio(&self, input: &Path, output: &Path) -> Result<u32, ClipError> {
        let stderr = self.run(&audio_argv(input, output)).await?;
        parse_duration(&stderr).ok_or_else(|| ClipError::Failed {
            stderr: "the source has no readable duration".to_owned(),
        })
    }

    async fn cut(&self, spec: &CutSpec) -> Result<(), ClipError> {
        self.run(&cut_argv(spec)).await.map(|_| ())
    }

    async fn poster(&self, input: &Path, output: &Path, at_ms: u32) -> Result<(), ClipError> {
        self.run(&poster_argv(input, output, at_ms))
            .await
            .map(|_| ())
    }

    async fn fonts_dir(&self) -> Option<PathBuf> {
        let dir = self.work_dir.join("looptake-fonts");
        if tokio::fs::create_dir_all(&dir).await.is_err() {
            return None;
        }
        for (name, bytes) in crate::fonts::embedded_files() {
            let path = dir.join(name);
            if !tokio::fs::try_exists(&path).await.unwrap_or(false)
                && tokio::fs::write(&path, bytes).await.is_err()
            {
                return None;
            }
        }
        Some(dir)
    }

    async fn mix_music(
        &self,
        voice: Option<&Path>,
        music: &Path,
        duration_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.run(&mix_argv(voice, music, duration_ms, output))
            .await
            .map(|_| ())
    }

    async fn decode_audio(
        &self,
        input: &Path,
        pcm_rate: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError> {
        self.run(&crate::dub::decode_argv(input, pcm_rate, output))
            .await?;
        let bytes = tokio::fs::read(output)
            .await
            .map_err(|error| ClipError::Io {
                what: "reading decoded audio",
                reason: error.to_string(),
            })?;
        crate::dub::wav_ms(&bytes).ok_or_else(|| ClipError::Failed {
            stderr: "the decoded audio is not a WAV".to_owned(),
        })
    }

    async fn slice_audio(
        &self,
        input: &Path,
        start_ms: u32,
        end_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.run(&crate::dub::slice_argv(input, start_ms, end_ms, output))
            .await
            .map(|_| ())
    }

    async fn fit_audio(&self, input: &Path, plan: Fit, output: &Path) -> Result<(), ClipError> {
        self.run(&crate::dub::fit_argv(input, plan, output))
            .await
            .map(|_| ())
    }

    async fn lay_track(
        &self,
        pieces: &[(PathBuf, u32)],
        duration_ms: u32,
        bed: Option<(&Path, f64)>,
        output: &Path,
    ) -> Result<(), ClipError> {
        let pieces: Vec<(&Path, u32)> = pieces
            .iter()
            .map(|(path, start)| (path.as_path(), *start))
            .collect();
        self.run(&crate::dub::lay_argv(&pieces, duration_ms, bed, output))
            .await
            .map(|_| ())
    }

    async fn encode_mp3(&self, input: &Path, output: &Path) -> Result<(), ClipError> {
        self.run(&crate::dub::mp3_argv(input, output))
            .await
            .map(|_| ())
    }

    async fn replace_audio(
        &self,
        video: &Path,
        audio: &Path,
        subtitles: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError> {
        let fonts = if subtitles.is_some() {
            self.fonts_dir().await
        } else {
            None
        };
        self.run(&crate::dub::mux_argv(
            video,
            audio,
            subtitles,
            fonts.as_deref(),
            output,
        ))
        .await
        .map(|_| ())
    }
    async fn inspect(&self, input: &Path) -> Result<ClipInfo, ClipError> {
        self.run(&inspect_argv(input))
            .await
            .map(|stderr| parse_streams(&stderr))
    }

    async fn burn(&self, video: &Path, subtitles: &Path, output: &Path) -> Result<(), ClipError> {
        let fonts = self.fonts_dir().await;
        self.run(&burn_argv(video, subtitles, fonts.as_deref(), output))
            .await
            .map(|_| ())
    }

    async fn mute(&self, video: &Path, output: &Path) -> Result<(), ClipError> {
        self.run(&mute_argv(video, output)).await.map(|_| ())
    }

    async fn edit(
        &self,
        edit: &ClipEdit,
        sources: &[EditSource<'_>],
        track: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError> {
        let argv = crate::clip_tools::edit_argv(edit, sources, track, output).map_err(|error| {
            ClipError::Failed {
                stderr: error.to_string(),
            }
        })?;
        self.run(&argv).await.map(|_| ())
    }

    async fn key_out(&self, input: &Path, output: &Path) -> Result<(), ClipError> {
        self.run(&crate::clip_tools::key_argv(input, output))
            .await
            .map(|_| ())
    }

    async fn pick_frame(
        &self,
        input: &Path,
        at_ms: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError> {
        let at_ms = if let Some(at_ms) = at_ms {
            at_ms
        } else {
            let stderr = self.run(&crate::frames::score_argv(input)).await?;
            crate::frames::pick(&crate::frames::parse_scores(&stderr)).unwrap_or(0)
        };
        self.run(&crate::frames::still_argv(input, at_ms, output))
            .await?;
        Ok(at_ms)
    }

    async fn mark(
        &self,
        input: &Path,
        mark: &Path,
        at: (i32, i32),
        file: crate::clip_tools::MarkedFile,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.run(&crate::clip_tools::mark_argv(input, mark, at, file, output))
            .await
            .map(|_| ())
    }
}

/// Writes placeholder files and records what it was asked, for tests.
#[derive(Debug, Default)]
pub struct FakeClipTool {
    pub duration_ms: u32,
    cuts: parking_lot::Mutex<Vec<CutSpec>>,
    /// Every step asked of it, in order: `decode`, `slice`, `fit 1.10 2000`, `lay 3`, `mp3`,
    /// `mux`, `mux+subtitles`, `inspect`, `burn`, `mute`, `edit trim` (`edit join+track`), `key`,
    /// `frame 4000` or `mark 700,1800`.
    steps: parking_lot::Mutex<Vec<String>>,
    /// What [`ClipTool::inspect`] answers. `None` answers a 1080x1920 clip of
    /// [`Self::duration_ms`] with sound.
    info: parking_lot::Mutex<Option<ClipInfo>>,
    /// The subtitle files it burned, as text.
    burned: parking_lot::Mutex<Vec<String>>,
}

impl FakeClipTool {
    #[must_use]
    pub fn new(duration_ms: u32) -> Self {
        Self {
            duration_ms,
            cuts: parking_lot::Mutex::new(Vec::new()),
            steps: parking_lot::Mutex::new(Vec::new()),
            info: parking_lot::Mutex::new(None),
            burned: parking_lot::Mutex::new(Vec::new()),
        }
    }

    /// Answer [`ClipTool::inspect`] with `info` from now on.
    pub fn set_info(&self, info: ClipInfo) {
        *self.info.lock() = Some(info);
    }

    /// The subtitle files burned, in order.
    #[must_use]
    pub fn burned(&self) -> Vec<String> {
        self.burned.lock().clone()
    }

    #[must_use]
    pub fn cuts(&self) -> Vec<CutSpec> {
        self.cuts.lock().clone()
    }

    /// The audio steps, in order.
    #[must_use]
    pub fn steps(&self) -> Vec<String> {
        self.steps.lock().clone()
    }

    fn step(&self, step: String) {
        self.steps.lock().push(step);
    }
}

/// A short silent WAV, for the fake's audio outputs.
const FAKE_WAV: &[u8] =
    b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\xc0\x5d\0\0\x80\xbb\0\0\x02\0\x10\0data\0\0\0\0";

async fn write(path: &Path, bytes: &[u8]) -> Result<(), ClipError> {
    tokio::fs::write(path, bytes)
        .await
        .map_err(|error| ClipError::Io {
            what: "writing a clip file",
            reason: error.to_string(),
        })
}

#[async_trait]
impl ClipTool for FakeClipTool {
    async fn extract_audio(&self, _input: &Path, output: &Path) -> Result<u32, ClipError> {
        write(output, b"ID3fake").await?;
        Ok(self.duration_ms)
    }

    async fn cut(&self, spec: &CutSpec) -> Result<(), ClipError> {
        self.cuts.lock().push(spec.clone());
        // An ftyp box, so a sniffer reads it as MP4.
        write(&spec.output, b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2").await
    }

    async fn poster(&self, _input: &Path, output: &Path, _at_ms: u32) -> Result<(), ClipError> {
        write(output, b"\x89PNG\r\n\x1a\n").await
    }

    async fn fonts_dir(&self) -> Option<PathBuf> {
        None
    }

    async fn mix_music(
        &self,
        _voice: Option<&Path>,
        _music: &Path,
        _duration_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError> {
        write(output, b"RIFF\0\0\0\0WAVE").await
    }

    /// Every decoded piece lasts [`Self::duration_ms`].
    async fn decode_audio(
        &self,
        _input: &Path,
        pcm_rate: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError> {
        self.step(if pcm_rate.is_some() {
            "decode pcm".to_owned()
        } else {
            "decode".to_owned()
        });
        write(output, FAKE_WAV).await?;
        Ok(self.duration_ms)
    }

    async fn slice_audio(
        &self,
        _input: &Path,
        start_ms: u32,
        end_ms: u32,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.step(format!("slice {start_ms}-{end_ms}"));
        write(output, FAKE_WAV).await
    }

    async fn fit_audio(&self, _input: &Path, plan: Fit, output: &Path) -> Result<(), ClipError> {
        self.step(format!("fit {:.2} {}", plan.tempo, plan.out_ms));
        write(output, FAKE_WAV).await
    }

    async fn lay_track(
        &self,
        pieces: &[(PathBuf, u32)],
        _duration_ms: u32,
        bed: Option<(&Path, f64)>,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.step(format!(
            "lay {}{}",
            pieces.len(),
            if bed.is_some() {
                " over the original"
            } else {
                ""
            }
        ));
        write(output, FAKE_WAV).await
    }

    async fn encode_mp3(&self, _input: &Path, output: &Path) -> Result<(), ClipError> {
        self.step("mp3".to_owned());
        write(output, b"ID3\x04\0fake-mp3").await
    }

    async fn replace_audio(
        &self,
        _video: &Path,
        _audio: &Path,
        subtitles: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.step(if subtitles.is_some() {
            "mux+subtitles".to_owned()
        } else {
            "mux".to_owned()
        });
        write(output, b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2").await
    }
    async fn inspect(&self, _input: &Path) -> Result<ClipInfo, ClipError> {
        self.step("inspect".to_owned());
        Ok(self.info.lock().unwrap_or(ClipInfo {
            duration_ms: Some(self.duration_ms),
            has_audio: true,
            width: Some(CLIP_WIDTH),
            height: Some(CLIP_HEIGHT),
        }))
    }

    async fn burn(&self, _video: &Path, subtitles: &Path, output: &Path) -> Result<(), ClipError> {
        self.step("burn".to_owned());
        let ass = tokio::fs::read_to_string(subtitles)
            .await
            .map_err(|error| ClipError::Io {
                what: "reading the subtitles",
                reason: error.to_string(),
            })?;
        self.burned.lock().push(ass);
        write(output, b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2").await
    }

    async fn mute(&self, _video: &Path, output: &Path) -> Result<(), ClipError> {
        self.step("mute".to_owned());
        write(output, b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2").await
    }

    /// Checks the edit as the real tool does, then writes an MP3 for an extract and an MP4 for
    /// the rest.
    async fn edit(
        &self,
        edit: &ClipEdit,
        sources: &[EditSource<'_>],
        track: Option<&Path>,
        output: &Path,
    ) -> Result<(), ClipError> {
        crate::clip_tools::edit_argv(edit, sources, track, output).map_err(|error| {
            ClipError::Failed {
                stderr: error.to_string(),
            }
        })?;
        let tool = serde_json::to_value(edit)
            .ok()
            .and_then(|value| value["tool"].as_str().map(str::to_owned))
            .unwrap_or_default();
        self.step(format!(
            "edit {tool}{}",
            if track.is_some() { "+track" } else { "" }
        ));
        if edit.makes_audio() {
            write(output, b"ID3\x04\0fake-mp3").await
        } else {
            write(output, b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2").await
        }
    }

    async fn key_out(&self, input: &Path, output: &Path) -> Result<(), ClipError> {
        self.step("key".to_owned());
        let bytes = tokio::fs::read(input)
            .await
            .map_err(|error| ClipError::Io {
                what: "reading the picture to key",
                reason: error.to_string(),
            })?;
        write(output, &bytes).await
    }

    /// Picks the middle of the clip [`ClipTool::inspect`] describes unless told the time.
    async fn pick_frame(
        &self,
        _input: &Path,
        at_ms: Option<u32>,
        output: &Path,
    ) -> Result<u32, ClipError> {
        let length = self
            .info
            .lock()
            .and_then(|info| info.duration_ms)
            .unwrap_or(self.duration_ms);
        let at_ms = at_ms.unwrap_or(length / 2);
        self.step(format!("frame {at_ms}"));
        // A JPEG's start of image, so a sniffer reads it as one.
        write(output, b"\xFF\xD8\xFF\xE0\0\x10JFIF\0").await?;
        Ok(at_ms)
    }

    /// Copies the input, so a sniffer reads the output as what came in.
    async fn mark(
        &self,
        input: &Path,
        _mark: &Path,
        at: (i32, i32),
        _file: crate::clip_tools::MarkedFile,
        output: &Path,
    ) -> Result<(), ClipError> {
        self.step(format!("mark {},{}", at.0, at.1));
        let bytes = tokio::fs::read(input)
            .await
            .map_err(|error| ClipError::Io {
                what: "reading the file to mark",
                reason: error.to_string(),
            })?;
        write(output, &bytes).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(captions: bool) -> CutSpec {
        CutSpec {
            input: PathBuf::from("/tmp/src.mp4"),
            output: PathBuf::from("/tmp/out.mp4"),
            start_ms: 61_250,
            end_ms: 95_000,
            captions: captions.then(|| PathBuf::from("/tmp/c:1.ass")),
            fonts_dir: captions.then(|| PathBuf::from("/tmp/fonts")),
        }
    }

    #[test]
    fn music_loops_ducks_under_the_voice_and_stops_with_the_video() {
        let argv = mix_argv(
            Some(Path::new("/v.wav")),
            Path::new("/m.mp3"),
            14_300,
            Path::new("/o.wav"),
        );
        assert!(argv.windows(2).any(|w| w == ["-stream_loop", "-1"]));
        assert!(argv.windows(2).any(|w| w == ["-t", "14.300"]));
        let filter = &argv[argv
            .iter()
            .position(|a| a == "-filter_complex")
            .map_or(0, |i| i + 1)];
        assert_eq!(
            filter,
            "[1:a]volume=0.07,afade=t=in:d=0.4,afade=t=out:st=13.500:d=0.8[m];\
             [0:a]loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000,apad[v];\
             [v][m]amix=inputs=2:duration=longest:normalize=0[a]"
        );
        assert!(
            !filter.contains("alimiter"),
            "the encoder limits the output once; a second limiter here would pump twice"
        );
        assert!(
            argv.windows(2).any(|w| w == ["-c:a", "pcm_f32le"]),
            "float, so the peaks the encoder's limiter catches are not clipped first"
        );
        let alone = mix_argv(None, Path::new("/m.mp3"), 9_000, Path::new("/o.wav"));
        assert!(
            !alone
                .iter()
                .any(|a| a.contains("amix") || a.contains("loudnorm"))
        );
        assert!(alone.iter().any(|a| a.starts_with("[0:a]volume=0.55,")));
    }

    #[test]
    fn the_audio_command_is_small_mono_mp3() {
        let argv = audio_argv(Path::new("/in.mov"), Path::new("/out.mp3"));
        assert_eq!(argv[3..5], ["-i".to_owned(), "/in.mov".to_owned()]);
        assert!(argv.windows(2).any(|w| w == ["-ac", "1"]));
        assert!(argv.windows(2).any(|w| w == ["-c:a", "libmp3lame"]));
        assert_eq!(argv.last().map(String::as_str), Some("/out.mp3"));
    }

    #[test]
    fn a_cut_seeks_trims_and_maps_the_filtered_video() {
        let argv = cut_argv(&spec(false));
        assert!(argv.windows(2).any(|w| w == ["-ss", "61.250"]));
        assert!(argv.windows(2).any(|w| w == ["-t", "33.750"]));
        assert!(argv.windows(2).any(|w| w == ["-map", "[v]"]));
        assert!(argv.windows(2).any(|w| w == ["-map", "0:a?"]));
        let ss = argv.iter().position(|a| a == "-ss");
        let input = argv.iter().position(|a| a == "-i");
        assert!(ss < input, "seek before the input is a fast seek");
        let filter = &argv[argv
            .iter()
            .position(|a| a == "-filter_complex")
            .map_or(0, |i| i + 1)];
        assert!(filter.contains("boxblur"));
        assert!(filter.contains("crop='min(iw,ih*4/5)':ih"));
        assert!(filter.contains("overlay=(W-w)/2:(H-h)/2"));
        assert!(!filter.contains("subtitles"));
        assert!(filter.ends_with("[v]"));
    }

    #[test]
    fn captions_are_burned_with_escaped_paths() {
        let argv = cut_argv(&spec(true));
        let filter = &argv[argv
            .iter()
            .position(|a| a == "-filter_complex")
            .map_or(0, |i| i + 1)];
        assert!(
            filter.contains("subtitles='/tmp/c\\:1.ass':fontsdir='/tmp/fonts'[v]"),
            "{filter}"
        );
    }

    #[test]
    fn streams_are_read_from_the_input_description_only() {
        let stderr = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Duration: 00:00:08.00, start: 0.000000, bitrate: 1374 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, progressive), 720x1280, 1271 kb/s, 24 fps (default)\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 96 kb/s (default)\nStream mapping:\n  Stream #0:0 -> #0:0\nOutput #0, null, to 'pipe:':\n  Stream #0:0(und): Video: wrapped_avframe, 1x1\n";
        assert_eq!(
            parse_streams(stderr),
            ClipInfo {
                duration_ms: Some(8_000),
                has_audio: true,
                width: Some(720),
                height: Some(1280),
            }
        );
        let silent = "  Duration: 00:00:05.04, start: 0\n  Stream #0:0(und): Video: h264 (avc1 / 0x31637661), yuv420p, 1920x1080 [SAR 1:1 DAR 16:9], 24 fps\n    Side data:\n      displaymatrix: rotation of -90.00 degrees\nStream mapping:\n  Stream #0:1 -> #0:1 Audio: pcm\n";
        let info = parse_streams(silent);
        assert!(!info.has_audio, "only the input's streams count");
        assert_eq!(
            (info.width, info.height),
            (Some(1080), Some(1920)),
            "rotated"
        );
        let cover = "  Stream #0:0: Audio: mp3, 44100 Hz\n  Stream #0:1: Video: mjpeg, yuvj420p, 600x600, (attached pic)\n";
        assert_eq!(parse_streams(cover).width, None);
        let argv = inspect_argv(Path::new("/tmp/a.mp4"));
        assert!(argv.ends_with(&["-t", "0", "-f", "null", "-"].map(String::from)));
    }

    #[test]
    fn a_burn_keeps_the_sound_and_loads_our_fonts() {
        let argv = burn_argv(
            Path::new("/tmp/in.mp4"),
            Path::new("/tmp/c:1.ass"),
            Some(Path::new("/tmp/fonts")),
            Path::new("/tmp/out.mp4"),
        );
        assert!(argv.windows(2).any(|w| w == ["-map", "0:a:0?"]));
        assert!(
            argv.iter()
                .any(|arg| arg == "subtitles='/tmp/c\\:1.ass':fontsdir='/tmp/fonts'"),
            "{argv:?}"
        );
        assert!(argv.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert_eq!(argv.last().map(String::as_str), Some("/tmp/out.mp4"));
        let muted = mute_argv(Path::new("/tmp/in.mp4"), Path::new("/tmp/out.mp4"));
        assert!(muted.contains(&"-an".to_owned()));
        assert!(muted.windows(2).any(|w| w == ["-c:v", "copy"]));
    }

    #[test]
    fn durations_parse_from_the_banner() {
        let stderr = "Input #0, mov,mp4, from 'a.mp4':\n  Duration: 01:02:03.45, start: 0.000000, bitrate: 1 kb/s\n";
        assert_eq!(parse_duration(stderr), Some(3_723_450));
        assert_eq!(parse_duration("  Duration: 00:00:09.5,"), Some(9_500));
        assert_eq!(parse_duration("Duration: N/A, bitrate"), None);
        assert_eq!(parse_duration("nothing"), None);
    }

    #[test]
    fn karaoke_captions_light_one_word_at_a_time() {
        let words = vec![
            WordTiming::new("Stop", 0, 300),
            WordTiming::new("doing", 300, 600),
            WordTiming::new("this.", 600, 1_000),
        ];
        let style = ClipCaptionStyle {
            highlight: "#ff0066".to_owned(),
            ..ClipCaptionStyle::default()
        };
        let ass = ass_captions(words, &style).expect("captions");
        assert!(ass.contains("PlayResY: 1920"));
        assert!(ass.contains("Style: Caption,Bricolage Grotesque 96pt ExtraBold,78,&H00FFFFFF"));
        let events: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue")).collect();
        assert_eq!(events.len(), 3);
        assert!(events[0].contains("{\\c&H006600FF}Stop{\\r} doing this."));
        assert!(events[1].starts_with("Dialogue: 0,0:00:00.30,0:00:00.60"));
        assert!(events[2].contains("{\\c&H006600FF}this.{\\r}"));
    }

    #[test]
    fn the_kit_sets_font_colour_and_placement() {
        let mut kit = BrandKit {
            font: FontFamily::Body,
            ..BrandKit::default()
        };
        kit.captions.preset = CaptionStyle::Block;
        kit.captions.highlight = Some("#00ff00".to_owned());
        kit.captions.placement = looptake_core::CaptionPlacement::Top;
        let style = ClipCaptionStyle::from_kit(Some(&kit));
        assert_eq!(style.font, "Instrument Sans");
        assert_eq!(style.position_permille, 200);
        let ass = ass_captions(
            vec![
                WordTiming::new("Hello", 0, 400),
                WordTiming::new("there", 400, 900),
            ],
            &style,
        )
        .expect("captions");
        let events: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue")).collect();
        assert_eq!(events.len(), 1, "block is one event per cue");
        assert!(events[0].ends_with("Hello there"));
        assert!(ass.contains(",1536,1\n"), "top placement margin");
        assert!(ass_captions(Vec::new(), &style).is_none());
    }
}
