//! Encoding finished frames into a file, behind the [`Encoder`] trait.
//!
//! [`FfmpegEncoder`] runs ffmpeg; [`NullEncoder`] hashes the frames, so the crate tests without
//! ffmpeg. The encoding policy is the pure [`ffmpeg_argv`], unit-tested. Frames are pulled one at
//! a time ([`FrameSource`]) to keep peak memory at one frame. Output goes to a temp file named by
//! content hash, because `+faststart` needs a seekable output.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use tokio::io::AsyncWriteExt as _;

use crate::sfx::{Cue, Sound};

/// Constant Rate Factor the video is encoded at.
///
/// One step better than x264's default 23: platforms re-encode, so this file is a source.
pub const DEFAULT_CRF: u8 = 20;

/// Audio bitrate, in kbps.
///
/// Transparent for speech and music at the bitrate platforms re-encode to.
pub const DEFAULT_AUDIO_KBPS: u32 = 128;

/// Audio sample rate handed to the encoder.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// Keyframe interval in seconds.
///
/// Platform ingest recommendation; keeps scrubbing in their editors fine-grained.
pub const KEYFRAME_SECONDS: u32 = 2;

/// Bytes per pixel in the raw frames handed to the encoder.
pub const BYTES_PER_PIXEL: usize = 4;

/// Width, height, rate and length of a rendered sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameSpec {
    /// Frame width in pixels. Always even: 4:2:0 chroma cannot represent an odd dimension.
    pub width: u32,
    /// Frame height in pixels. Always even, for the same reason.
    pub height: u32,
    /// Frames per second.
    pub fps: u32,
    /// How many frames there are.
    pub frame_count: u32,
}

impl FrameSpec {
    /// Bytes in one frame.
    #[must_use]
    pub const fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * BYTES_PER_PIXEL
    }

    /// Length in milliseconds, rounded down.
    // Cannot lose bits: at most ten minutes at 60 fps. A const fn, so no `u32::try_from`.
    #[allow(clippy::cast_possible_truncation)]
    #[must_use]
    pub const fn duration_ms(&self) -> u32 {
        if self.fps == 0 {
            return 0;
        }
        ((self.frame_count as u64 * 1_000) / self.fps as u64) as u32
    }

    /// The `-video_size` argument.
    #[must_use]
    pub fn size_arg(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }

    /// Whether these dimensions can be encoded as 4:2:0 at all.
    #[must_use]
    pub const fn is_encodable(&self) -> bool {
        self.width >= 2
            && self.height >= 2
            && self.width.is_multiple_of(2)
            && self.height.is_multiple_of(2)
            && self.fps > 0
            && self.frame_count > 0
    }
}

/// x264's speed/compression trade-off.
///
/// Default `medium`, not `veryfast`: about 15% smaller files, and renders are background jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// For previews, where the file is thrown away in ninety seconds.
    Veryfast,
    /// For previews that still have to look like the final piece.
    Faster,
    /// The default.
    #[default]
    Medium,
    /// For a piece a customer is paying per-render for.
    Slow,
}

impl Preset {
    /// The x264 name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Medium => "medium",
            Self::Slow => "slow",
        }
    }
}

/// What an audio file holds, which decides how the encoder levels it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioKind {
    /// Music or effects. Muxed at its own level.
    Track,
    /// Synthesised narration, as the speech model returned it. Levelled to
    /// [`crate::loudness::DIALOG`] first.
    Tts,
    /// Narration already levelled and mixed with music ([`crate::ClipTool::mix_music`]).
    ///
    /// Not levelled again: `loudnorm` over the mix would raise the music with the voice.
    Mix,
}

/// The audio to mux, as a file on disk.
///
/// A path, not a URL, so ffmpeg never opens the network itself; the caller downloads it through
/// the storage layer with its size and redirect rules.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioInput {
    /// Local file.
    pub path: PathBuf,
    /// Gain in decibels, from the deck.
    pub gain_db: f64,
    /// Which deck audio kind this is.
    pub kind: AudioKind,
}

impl AudioInput {
    /// A track at unity gain.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, kind: AudioKind) -> Self {
        Self {
            path: path.into(),
            gain_db: 0.0,
            kind,
        }
    }

    /// Set the gain.
    #[must_use]
    pub fn with_gain_db(mut self, gain_db: f64) -> Self {
        self.gain_db = gain_db;
        self
    }

    /// The `volume` filter argument, or `None` at unity gain.
    ///
    /// Always one decimal place, so the argv is reproducible.
    #[must_use]
    pub fn volume_filter(&self) -> Option<String> {
        if !self.gain_db.is_finite() || self.gain_db.abs() < 0.05 {
            return None;
        }
        Some(format!("volume={:.1}dB", self.gain_db))
    }

    /// The one `-af` chain the encoder runs: level, gain, ceiling, then pad.
    ///
    /// One chain, because ffmpeg keeps only the last `-af` given for a stream. The deck's gain
    /// comes after the levelling, so it stays a gain relative to dialog level and `loudnorm` does
    /// not cancel it. `apad` is last so the padding is silence, not limited noise.
    #[must_use]
    pub fn filter_chain(&self) -> String {
        let mut chain = self.level_chain();
        chain.push(crate::loudness::CEILING.to_owned());
        chain.push("apad".to_owned());
        chain.join(",")
    }

    /// The levelling and the gain: [`Self::filter_chain`] up to the ceiling, which a mix with
    /// sound effects applies after the effects are in.
    fn level_chain(&self) -> Vec<String> {
        let mut chain: Vec<String> = Vec::with_capacity(4);
        if self.kind == AudioKind::Tts {
            chain.push(crate::loudness::DIALOG.to_owned());
        }
        chain.extend(self.volume_filter());
        chain
    }

    /// What the manifest records about this input.
    #[must_use]
    pub fn summary(&self) -> AudioSummary {
        AudioSummary {
            path: self.path.to_string_lossy().into_owned(),
            gain_db: self.gain_db,
            kind: self.kind,
        }
    }
}

/// The audio description a [`NullEncoder`] manifest carries.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSummary {
    /// The file that would have been muxed.
    pub path: String,
    /// The gain that would have been applied.
    pub gain_db: f64,
    /// Which deck audio kind it is.
    pub kind: AudioKind,
}

/// Everything the encoder needs that is not a frame.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncodeOptions {
    /// Dimensions, rate and length.
    pub spec: FrameSpec,
    /// x264 CRF.
    pub crf: u8,
    /// x264 preset.
    pub preset: Preset,
    /// AAC bitrate in kbps.
    pub audio_kbps: u32,
    /// The deck's content hash, used to name the output file and recorded in the manifest.
    pub content_hash: String,
    /// Sound effects to mix under the audio, in time order ([`crate::sfx::cue_map`]).
    ///
    /// Empty for a deck without them, which keeps the command line it always had.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sfx: Vec<Cue>,
}

impl EncodeOptions {
    /// House defaults for a deck.
    #[must_use]
    pub fn new(spec: FrameSpec, content_hash: impl Into<String>) -> Self {
        Self {
            spec,
            crf: DEFAULT_CRF,
            preset: Preset::default(),
            audio_kbps: DEFAULT_AUDIO_KBPS,
            content_hash: content_hash.into(),
            sfx: Vec::new(),
        }
    }

    /// Mix these sound effects in.
    #[must_use]
    pub fn with_sfx(mut self, cues: Vec<Cue>) -> Self {
        self.sfx = cues;
        self
    }

    /// Trade quality for speed, for a preview.
    #[must_use]
    pub const fn preview(mut self) -> Self {
        self.preset = Preset::Veryfast;
        self.crf = 26;
        self
    }

    /// The keyframe interval in frames.
    #[must_use]
    pub const fn keyframe_interval(&self) -> u32 {
        let g = self.spec.fps * KEYFRAME_SECONDS;
        if g == 0 { 1 } else { g }
    }

    /// The file name the encoder writes to.
    ///
    /// From the content hash, so racing workers write the same name and no temp files pile up.
    #[must_use]
    pub fn output_name(&self) -> String {
        let stem: String = self
            .content_hash
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(64)
            .collect();
        if stem.is_empty() {
            "render.mp4".to_owned()
        } else {
            format!("{stem}.mp4")
        }
    }
}

/// Something went wrong producing a frame.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("frame {index} could not be produced: {reason}")]
pub struct FrameError {
    /// Which frame.
    pub index: u32,
    /// Why.
    pub reason: String,
}

/// A sequence of finished frames, pulled one at a time.
///
/// `next_frame` writes straight-alpha RGBA into `out`, resizing as needed, and returns `false` when
/// done. A caller-owned buffer keeps peak memory at one frame.
pub trait FrameSource: Send {
    /// Dimensions, rate and length of the sequence.
    fn spec(&self) -> FrameSpec;

    /// Produce the next frame, or report that there is none.
    ///
    /// # Errors
    ///
    /// [`FrameError`] when a frame cannot be composed. The encode is abandoned and retried.
    fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool, FrameError>;
}

/// Why an encode failed.
#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    /// The frame specification cannot be encoded as H.264.
    #[error("{reason}")]
    InvalidSpec {
        /// What is wrong with it.
        reason: String,
    },

    /// The encoder binary could not be started. Almost always "ffmpeg is not installed".
    #[error("could not start `{binary}`: {reason}")]
    Spawn {
        /// The binary we tried to run.
        binary: String,
        /// What the operating system said.
        reason: String,
    },

    /// The frame source failed part way through.
    #[error(transparent)]
    Frames(#[from] FrameError),

    /// The frame source produced a different number of frames than the spec promised.
    ///
    /// See [`check_frame_bytes`].
    #[error("the frame source produced {produced} frames; the spec declares {expected}")]
    FrameCount {
        /// What [`FrameSpec::frame_count`] promised.
        expected: u32,
        /// What actually arrived.
        produced: u32,
    },

    /// The encoder ran and exited non-zero.
    #[error("ffmpeg exited with {status}: {stderr}")]
    Failed {
        /// The exit status, as reported.
        status: String,
        /// The tail of its stderr.
        stderr: String,
    },

    /// The process ran but produced nothing at the output path.
    #[error("ffmpeg reported success but wrote no file at {path}")]
    NoOutput {
        /// Where the file was expected.
        path: String,
    },

    /// Reading, writing or removing a file failed.
    #[error("{what} failed: {reason}")]
    Io {
        /// Which operation.
        what: &'static str,
        /// What the operating system said.
        reason: String,
    },

    /// The manifest could not be serialised. Structurally impossible; kept so the encoder has no
    /// `unwrap` on its return path.
    #[error("the encode manifest could not be serialised: {reason}")]
    Manifest {
        /// What serde said.
        reason: String,
    },
}

/// A finished encode.
pub struct EncodedVideo {
    /// The file. From [`NullEncoder`] this is the JSON manifest instead.
    pub bytes: Vec<u8>,
    /// What `bytes` is.
    pub content_type: &'static str,
    /// What was encoded.
    pub spec: FrameSpec,
    /// Length in milliseconds.
    pub duration_ms: u32,
    /// The exact command line used, or the one that would have been used.
    pub argv: Vec<String>,
    /// Present only from [`NullEncoder`].
    pub manifest: Option<EncodeManifest>,
}

// The byte buffer is a whole MP4; printing it would flood any log that touched a `RenderOutput`.
impl std::fmt::Debug for EncodedVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodedVideo")
            .field("bytes", &self.bytes.len())
            .field("content_type", &self.content_type)
            .field("spec", &self.spec)
            .field("duration_ms", &self.duration_ms)
            .field("argv", &self.argv)
            .field("manifest", &self.manifest)
            .finish()
    }
}

/// What a [`NullEncoder`] would have encoded.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncodeManifest {
    /// The deck's content hash.
    pub content_hash: String,
    /// The command line that would have run.
    pub argv: Vec<String>,
    /// Dimensions, rate and length.
    pub spec: FrameSpec,
    /// The audio that would have been muxed.
    pub audio: Option<AudioSummary>,
    /// The sound effects that would have been mixed in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sfx: Vec<Cue>,
    /// Total raw bytes pulled from the frame source.
    pub raw_bytes: u64,
    /// SHA-256 over every frame in order, lowercase hex.
    ///
    /// What the determinism tests compare.
    pub frames_sha256: String,
    /// SHA-256 of each frame, when the encoder was asked to keep them.
    ///
    /// Locate where two renders first differ.
    pub frame_hashes: Vec<String>,
}

/// Builds the exact `ffmpeg` command line this product encodes with.
///
/// Pure, so [`NullEncoder`] reports the same argv and the policy is testable:
///
/// - raw RGBA on stdin; `high` profile and `yuv420p` (the only layout every mobile decoder plays);
/// - `+faststart` (index at the front); `+bitexact` (no version tags, so identical bytes per deck);
/// - explicit `-frames:v` (a short stdin fails); `apad` + `-shortest` (audio never changes the
///   video's length);
/// - one `-af` chain per [`AudioInput::filter_chain`], ending in the house ceiling;
/// - with sound effects, a `-filter_complex` graph instead ([`sfx_graph`]), each kit sound an
///   input read from next to `output` ([`sfx_path`]).
#[must_use]
pub fn ffmpeg_argv(
    binary: &str,
    audio: Option<&AudioInput>,
    opts: &EncodeOptions,
    output: &Path,
) -> Vec<String> {
    let mut argv: Vec<String> = Vec::with_capacity(64);
    let mut push = |s: &str| argv.push(s.to_owned());

    push(binary);
    push("-hide_banner");
    push("-nostdin");
    push("-loglevel");
    push("error");
    push("-y");
    push("-fflags");
    push("+bitexact");

    // ---- input 0: raw frames on stdin ----
    push("-f");
    push("rawvideo");
    push("-pixel_format");
    push("rgba");
    push("-video_size");
    push(&opts.spec.size_arg());
    push("-framerate");
    push(&opts.spec.fps.to_string());
    push("-i");
    push("pipe:0");

    // ---- input 1: audio, if any ----
    if let Some(audio) = audio {
        push("-i");
        push(&audio.path.to_string_lossy());
    }

    // ---- then one input per sound effect the cues use ----
    let sounds = sfx_sounds(&opts.sfx);
    for sound in &sounds {
        push("-i");
        push(&sfx_path(output, *sound).to_string_lossy());
    }
    if !opts.sfx.is_empty() {
        push("-filter_complex");
        push(&sfx_graph(audio, &opts.sfx));
    }

    push("-map");
    push("0:v:0");
    if !opts.sfx.is_empty() {
        push("-map");
        push("[aout]");
    } else if audio.is_some() {
        push("-map");
        push("1:a:0");
    }

    // ---- video ----
    push("-frames:v");
    push(&opts.spec.frame_count.to_string());
    push("-c:v");
    push("libx264");
    push("-profile:v");
    push("high");
    push("-level");
    push("4.0");
    push("-preset");
    push(opts.preset.as_str());
    push("-crf");
    push(&opts.crf.to_string());
    push("-pix_fmt");
    push("yuv420p");
    push("-g");
    push(&opts.keyframe_interval().to_string());
    push("-keyint_min");
    push(&opts.spec.fps.to_string());
    push("-sc_threshold");
    push("0");
    push("-color_primaries");
    push("bt709");
    push("-color_trc");
    push("bt709");
    push("-colorspace");
    push("bt709");
    push("-flags:v");
    push("+bitexact");

    // ---- audio ----
    if audio.is_some() || !opts.sfx.is_empty() {
        push("-c:a");
        push("aac");
        push("-b:a");
        push(&format!("{}k", opts.audio_kbps));
        push("-ar");
        push(&AUDIO_SAMPLE_RATE.to_string());
        push("-ac");
        push("2");
        push("-flags:a");
        push("+bitexact");
        // The chain ends in `apad`, and `-shortest` cuts long audio at the video's end: the frame
        // count decides the length either way. With sound effects the graph above does the same.
        if let (Some(audio), true) = (audio, opts.sfx.is_empty()) {
            push("-af");
            push(&audio.filter_chain());
        }
        push("-shortest");
    } else {
        push("-an");
    }

    // ---- container ----
    push("-movflags");
    push("+faststart");
    push("-f");
    push("mp4");
    push(&output.to_string_lossy());
    argv
}

/// The kit sounds `cues` use, once each, in [`Sound::ALL`] order: the order of their inputs.
fn sfx_sounds(cues: &[Cue]) -> Vec<Sound> {
    Sound::ALL
        .into_iter()
        .filter(|sound| cues.iter().any(|cue| cue.sound == *sound))
        .collect()
}

/// Where the encoder puts a kit sound for ffmpeg to read: next to the output, under its
/// content-named file name ([`Sound::file_name`]).
#[must_use]
pub fn sfx_path(output: &Path, sound: Sound) -> PathBuf {
    output.with_file_name(sound.file_name())
}

/// The `-filter_complex` graph that mixes sound effects under the audio, ending in `[aout]`.
///
/// The audio is levelled as [`AudioInput::filter_chain`] levels it. Each kit sound is split once
/// per cue, delayed to its instant (`adelay`) and set to its gain ([`Sound::gain`]). `amix` with
/// `normalize=0` sums them without scaling the voice down by the input count, and
/// `duration=longest` keeps an effect after the last word. Then the one house ceiling and `apad`,
/// as without effects. With no audio, the effects alone are the soundtrack.
///
/// Inputs are numbered as [`ffmpeg_argv`] adds them: 0 is the video, then the audio, then one per
/// sound in [`Sound::ALL`] order.
#[must_use]
pub fn sfx_graph(audio: Option<&AudioInput>, cues: &[Cue]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut mix: Vec<String> = Vec::new();
    if let Some(audio) = audio {
        let chain = audio.level_chain();
        if chain.is_empty() {
            mix.push("[1:a]".to_owned());
        } else {
            parts.push(format!("[1:a]{}[voice]", chain.join(",")));
            mix.push("[voice]".to_owned());
        }
    }

    // Each sound's input split into one stream per cue, in cue order.
    let first = usize::from(audio.is_some()) + 1;
    let mut sources: Vec<String> = vec![String::new(); cues.len()];
    for (offset, sound) in sfx_sounds(cues).into_iter().enumerate() {
        let input = format!("[{}:a]", first + offset);
        let uses: Vec<usize> = (0..cues.len())
            .filter(|&i| cues[i].sound == sound)
            .collect();
        if let [only] = uses.as_slice() {
            sources[*only].clone_from(&input);
            continue;
        }
        let labels: Vec<String> = (0..uses.len())
            .map(|n| format!("[{}{n}]", sound.name()))
            .collect();
        parts.push(format!("{input}asplit={}{}", uses.len(), labels.concat()));
        for (cue, label) in uses.into_iter().zip(labels) {
            sources[cue] = label;
        }
    }
    for (i, (cue, source)) in cues.iter().zip(&sources).enumerate() {
        parts.push(format!(
            "{source}adelay=delays={}:all=1,volume={}[c{i}]",
            cue.at_ms,
            cue.sound.gain()
        ));
        mix.push(format!("[c{i}]"));
    }

    let tail = format!("{},apad[aout]", crate::loudness::CEILING);
    if mix.len() == 1 {
        parts.push(format!("{}{tail}", mix.concat()));
    } else {
        parts.push(format!(
            "{}amix=inputs={}:duration=longest:normalize=0,{tail}",
            mix.concat(),
            mix.len()
        ));
    }
    parts.join(";")
}

/// Put a kit sound where the command line expects it.
///
/// Skipped when the file is already there at its length: the name is the bytes' hash, so another
/// render wrote it. Otherwise written under a private name and renamed into place, so a render
/// running beside this one never reads half a file. Left behind afterwards for the next render.
async fn place_sound(path: &Path, bytes: &[u8]) -> Result<(), EncodeError> {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Ok(meta) = tokio::fs::metadata(path).await
        && meta.len() == bytes.len() as u64
    {
        return Ok(());
    }
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = path.with_extension(format!("{}-{n}.partial", std::process::id()));
    let io = |what: &'static str| {
        move |err: std::io::Error| EncodeError::Io {
            what,
            reason: err.to_string(),
        }
    };
    tokio::fs::write(&partial, bytes)
        .await
        .map_err(io("writing a sound effect"))?;
    tokio::fs::rename(&partial, path)
        .await
        .map_err(io("placing a sound effect"))
}

/// Encodes a frame sequence into a file.
#[async_trait]
pub trait Encoder: Send + Sync {
    /// Consume every frame and produce a video.
    ///
    /// # Errors
    ///
    /// [`EncodeError`]: a missing binary, a refused input, or a frame that could not be drawn.
    async fn encode(
        &self,
        frames: &mut dyn FrameSource,
        audio: Option<&AudioInput>,
        opts: &EncodeOptions,
    ) -> Result<EncodedVideo, EncodeError>;
}

/// The real encoder: writes raw frames to `ffmpeg` on stdin and reads the muxed file back.
#[derive(Debug, Clone)]
pub struct FfmpegEncoder {
    binary: PathBuf,
    work_dir: PathBuf,
    keep_output: bool,
}

impl FfmpegEncoder {
    /// An encoder that runs `binary` and writes its intermediate file under `work_dir`.
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>, work_dir: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            work_dir: work_dir.into(),
            keep_output: false,
        }
    }

    /// `ffmpeg` from `PATH`, writing into the given directory.
    #[must_use]
    pub fn with_work_dir(work_dir: impl Into<PathBuf>) -> Self {
        Self::new("ffmpeg", work_dir)
    }

    /// Leave the encoded file on disk instead of removing it after it is read.
    ///
    /// For debugging: the uploaded bytes are the only record of the output.
    #[must_use]
    pub const fn keeping_output(mut self) -> Self {
        self.keep_output = true;
        self
    }

    /// Where this encoder would write the output for these options.
    #[must_use]
    pub fn output_path(&self, opts: &EncodeOptions) -> PathBuf {
        self.work_dir.join(opts.output_name())
    }

    /// The command line this encoder would run.
    #[must_use]
    pub fn argv(&self, audio: Option<&AudioInput>, opts: &EncodeOptions) -> Vec<String> {
        ffmpeg_argv(
            &self.binary.to_string_lossy(),
            audio,
            opts,
            &self.output_path(opts),
        )
    }
}

#[async_trait]
impl Encoder for FfmpegEncoder {
    async fn encode(
        &self,
        frames: &mut dyn FrameSource,
        audio: Option<&AudioInput>,
        opts: &EncodeOptions,
    ) -> Result<EncodedVideo, EncodeError> {
        check_spec(&opts.spec)?;
        let output = self.output_path(opts);
        let argv = self.argv(audio, opts);

        tokio::fs::create_dir_all(&self.work_dir)
            .await
            .map_err(|err| EncodeError::Io {
                what: "creating the work directory",
                reason: err.to_string(),
            })?;
        for sound in sfx_sounds(&opts.sfx) {
            place_sound(&sfx_path(&output, sound), sound.wav()).await?;
        }

        let mut command = tokio::process::Command::new(&self.binary);
        command
            .args(argv.iter().skip(1))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = command.spawn().map_err(|err| EncodeError::Spawn {
            binary: self.binary.to_string_lossy().into_owned(),
            reason: err.to_string(),
        })?;

        // Drain stderr on its own task, or a full pipe deadlocks while we write frames.
        let stderr_task = child.stderr.take().map(|stderr| {
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt as _;
                let mut buf = Vec::new();
                let mut reader = stderr;
                let _ = reader.read_to_end(&mut buf).await;
                buf
            })
        });

        let write_result = {
            let Some(mut stdin) = child.stdin.take() else {
                return Err(EncodeError::Io {
                    what: "opening ffmpeg's stdin",
                    reason: "the pipe was not created".to_owned(),
                });
            };
            let mut buffer = Vec::with_capacity(opts.spec.frame_bytes());
            let mut written = 0u32;
            let mut result = Ok(());
            loop {
                match frames.next_frame(&mut buffer) {
                    Ok(false) => break,
                    Ok(true) => {}
                    Err(err) => {
                        result = Err(EncodeError::Frames(err));
                        break;
                    }
                }
                // Check before writing: raw video has no framing. See `check_frame_bytes`.
                if let Err(err) = check_frame_bytes(&opts.spec, written, buffer.len()) {
                    result = Err(err);
                    break;
                }
                if let Err(err) = stdin.write_all(&buffer).await {
                    // A broken pipe means ffmpeg exited; report its stderr, not the write error.
                    if err.kind() != std::io::ErrorKind::BrokenPipe {
                        result = Err(EncodeError::Io {
                            what: "writing a frame to ffmpeg",
                            reason: err.to_string(),
                        });
                    }
                    break;
                }
                written = written.saturating_add(1);
            }
            let _ = stdin.flush().await;
            drop(stdin);
            if result.is_ok() {
                // `-frames:v` also catches this; checking here gives the same error as `NullEncoder`.
                result = check_frame_count(&opts.spec, written);
            }
            result
        };

        let status = child.wait().await.map_err(|err| EncodeError::Io {
            what: "waiting for ffmpeg",
            reason: err.to_string(),
        })?;
        let stderr = match stderr_task {
            Some(task) => task.await.unwrap_or_default(),
            None => Vec::new(),
        };
        write_result?;

        if !status.success() {
            return Err(EncodeError::Failed {
                status: status.to_string(),
                stderr: tail(&String::from_utf8_lossy(&stderr), 2_000),
            });
        }

        let bytes = tokio::fs::read(&output).await.map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                EncodeError::NoOutput {
                    path: output.to_string_lossy().into_owned(),
                }
            } else {
                EncodeError::Io {
                    what: "reading the encoded file",
                    reason: err.to_string(),
                }
            }
        })?;
        if !self.keep_output {
            let _ = tokio::fs::remove_file(&output).await;
        }

        Ok(EncodedVideo {
            bytes,
            content_type: "video/mp4",
            spec: opts.spec,
            duration_ms: opts.spec.duration_ms(),
            argv,
            manifest: None,
        })
    }
}

/// An encoder that draws every frame and encodes none of them.
///
/// Composes every frame, so tests without ffmpeg still catch panics and wrong sizes, and returns
/// a manifest with a SHA-256 over the frame sequence for determinism checks.
#[derive(Debug, Clone)]
pub struct NullEncoder {
    binary: String,
    per_frame_hashes: bool,
}

impl Default for NullEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl NullEncoder {
    /// A null encoder that records a hash per frame.
    #[must_use]
    pub fn new() -> Self {
        Self {
            binary: "ffmpeg".to_owned(),
            per_frame_hashes: true,
        }
    }

    /// Record only the sequence hash.
    ///
    /// A ten-minute deck would otherwise carry 18,000 per-frame hashes.
    #[must_use]
    pub fn without_frame_hashes(mut self) -> Self {
        self.per_frame_hashes = false;
        self
    }

    /// Report a different binary name in the manifest's argv.
    #[must_use]
    pub fn reporting_binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }
}

#[async_trait]
impl Encoder for NullEncoder {
    async fn encode(
        &self,
        frames: &mut dyn FrameSource,
        audio: Option<&AudioInput>,
        opts: &EncodeOptions,
    ) -> Result<EncodedVideo, EncodeError> {
        // `Digest` provides `new`, `update` and `finalize`.
        use sha2::Digest as _;

        check_spec(&opts.spec)?;
        let argv = ffmpeg_argv(&self.binary, audio, opts, Path::new(&opts.output_name()));

        let mut buffer = Vec::with_capacity(opts.spec.frame_bytes());
        let mut all = sha2::Sha256::new();
        let mut frame_hashes = Vec::new();
        let mut raw_bytes = 0u64;
        let mut produced = 0u32;
        while frames.next_frame(&mut buffer)? {
            // Checked, not assumed: see `check_frame_bytes`. Without this the encoder every test
            // in this crate runs against accepts a sequence the real one would refuse.
            check_frame_bytes(&opts.spec, produced, buffer.len())?;
            produced = produced.saturating_add(1);
            all.update(&buffer);
            raw_bytes = raw_bytes.saturating_add(buffer.len() as u64);
            if self.per_frame_hashes {
                frame_hashes.push(crate::sha256_hex(&buffer));
            }
        }
        check_frame_count(&opts.spec, produced)?;

        let manifest = EncodeManifest {
            content_hash: opts.content_hash.clone(),
            argv: argv.clone(),
            spec: opts.spec,
            audio: audio.map(AudioInput::summary),
            sfx: opts.sfx.clone(),
            raw_bytes,
            frames_sha256: crate::hex(&all.finalize()),
            frame_hashes,
        };
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| EncodeError::Manifest {
            reason: err.to_string(),
        })?;

        Ok(EncodedVideo {
            bytes,
            content_type: "application/json",
            spec: opts.spec,
            duration_ms: opts.spec.duration_ms(),
            argv,
            manifest: Some(manifest),
        })
    }
}

/// Check that a frame is the size the spec promised.
///
/// Raw video on a pipe has no framing, so one wrong-length frame shifts every later frame. Both
/// encoders check, so the test double rejects what ffmpeg would.
fn check_frame_bytes(spec: &FrameSpec, index: u32, len: usize) -> Result<(), EncodeError> {
    let expected = spec.frame_bytes();
    if len == expected {
        return Ok(());
    }
    Err(EncodeError::Frames(FrameError {
        index,
        reason: format!(
            "the frame is {len} bytes; {}x{} RGBA is {expected}",
            spec.width, spec.height
        ),
    }))
}

/// Check that the sequence was as long as the spec promised.
///
/// ffmpeg fails a truncated stdin via `-frames:v`; this makes [`NullEncoder`] agree.
const fn check_frame_count(spec: &FrameSpec, produced: u32) -> Result<(), EncodeError> {
    if produced == spec.frame_count {
        return Ok(());
    }
    Err(EncodeError::FrameCount {
        expected: spec.frame_count,
        produced,
    })
}

fn check_spec(spec: &FrameSpec) -> Result<(), EncodeError> {
    if spec.is_encodable() {
        return Ok(());
    }
    Err(EncodeError::InvalidSpec {
        reason: format!(
            "{}x{} at {} fps for {} frames cannot be encoded as 4:2:0 H.264 (dimensions must be even and non-zero)",
            spec.width, spec.height, spec.fps, spec.frame_count
        ),
    })
}

/// The last `n` characters of a string, on a character boundary.
fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame source of solid colours, so a test can drive an encoder without a renderer.
    struct Solid {
        spec: FrameSpec,
        produced: u32,
        seed: u8,
    }

    impl Solid {
        fn new(width: u32, height: u32, fps: u32, frame_count: u32, seed: u8) -> Self {
            Self {
                spec: FrameSpec {
                    width,
                    height,
                    fps,
                    frame_count,
                },
                produced: 0,
                seed,
            }
        }
    }

    impl FrameSource for Solid {
        fn spec(&self) -> FrameSpec {
            self.spec
        }

        fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool, FrameError> {
            if self.produced >= self.spec.frame_count {
                return Ok(false);
            }
            out.clear();
            #[allow(clippy::cast_possible_truncation)]
            let value = self.seed.wrapping_add(self.produced as u8);
            out.resize(self.spec.frame_bytes(), value);
            self.produced += 1;
            Ok(true)
        }
    }

    struct Failing;

    impl FrameSource for Failing {
        fn spec(&self) -> FrameSpec {
            FrameSpec {
                width: 2,
                height: 2,
                fps: 30,
                frame_count: 4,
            }
        }

        fn next_frame(&mut self, _out: &mut Vec<u8>) -> Result<bool, FrameError> {
            Err(FrameError {
                index: 0,
                reason: "the media cache was empty".to_owned(),
            })
        }
    }

    fn options() -> EncodeOptions {
        EncodeOptions::new(
            FrameSpec {
                width: 1080,
                height: 1920,
                fps: 30,
                frame_count: 240,
            },
            "a".repeat(64),
        )
    }

    fn argv_of(audio: Option<&AudioInput>) -> Vec<String> {
        ffmpeg_argv("ffmpeg", audio, &options(), Path::new("/tmp/out.mp4"))
    }

    fn value_after(argv: &[String], flag: &str) -> Option<String> {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    }

    #[test]
    fn the_argv_carries_every_delivery_decision_the_platforms_require() {
        // Each of these fails silently downstream (upload rejected, green playback), so assert them.
        let argv = argv_of(None);
        assert_eq!(value_after(&argv, "-c:v").as_deref(), Some("libx264"));
        assert_eq!(value_after(&argv, "-profile:v").as_deref(), Some("high"));
        assert_eq!(value_after(&argv, "-pix_fmt").as_deref(), Some("yuv420p"));
        assert_eq!(value_after(&argv, "-crf").as_deref(), Some("20"));
        assert_eq!(
            value_after(&argv, "-movflags").as_deref(),
            Some("+faststart")
        );
        assert_eq!(value_after(&argv, "-preset").as_deref(), Some("medium"));
        assert_eq!(
            value_after(&argv, "-f").as_deref(),
            Some("rawvideo"),
            "the first -f is the input"
        );
        assert!(
            argv.contains(&"-an".to_owned()),
            "a silent deck must mux no audio track"
        );
        assert_eq!(argv.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn the_raw_input_description_matches_what_the_renderer_writes() {
        // A mismatch reads frames at the wrong stride; nothing fails.
        let argv = argv_of(None);
        assert_eq!(value_after(&argv, "-pixel_format").as_deref(), Some("rgba"));
        assert_eq!(
            value_after(&argv, "-video_size").as_deref(),
            Some("1080x1920")
        );
        assert_eq!(value_after(&argv, "-framerate").as_deref(), Some("30"));
        assert_eq!(value_after(&argv, "-i").as_deref(), Some("pipe:0"));
        assert_eq!(value_after(&argv, "-frames:v").as_deref(), Some("240"));
    }

    #[test]
    fn audio_is_mapped_gained_and_bounded_by_the_video() {
        let audio = AudioInput::new("/var/tmp/track.m4a", AudioKind::Track).with_gain_db(-6.0);
        let argv = argv_of(Some(&audio));
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "-i" && w[1] == "/var/tmp/track.m4a")
        );
        assert!(argv.windows(2).any(|w| w[0] == "-map" && w[1] == "1:a:0"));
        assert_eq!(
            value_after(&argv, "-af").as_deref(),
            Some("volume=-6.0dB,alimiter=limit=0.891:level=false,apad")
        );
        assert_eq!(
            argv.iter()
                .filter(|a| matches!(a.as_str(), "-af" | "-filter:a"))
                .count(),
            1,
            "ffmpeg keeps only the last audio filter option, so there must be one"
        );
        assert_eq!(value_after(&argv, "-c:a").as_deref(), Some("aac"));
        assert_eq!(value_after(&argv, "-b:a").as_deref(), Some("128k"));
        assert_eq!(value_after(&argv, "-ar").as_deref(), Some("48000"));
        assert!(
            argv.contains(&"-shortest".to_owned()),
            "a long music bed must not extend the video"
        );
        assert!(!argv.contains(&"-an".to_owned()));
    }

    #[test]
    fn narration_is_levelled_before_its_gain_and_a_mix_is_not_levelled_again() {
        let level = "loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000";
        let ceiling = "alimiter=limit=0.891:level=false";
        let voice = AudioInput::new("v.wav", AudioKind::Tts).with_gain_db(-3.0);
        assert_eq!(
            voice.filter_chain(),
            format!("{level},volume=-3.0dB,{ceiling},apad")
        );
        let mix = AudioInput::new("m.wav", AudioKind::Mix);
        assert_eq!(mix.filter_chain(), format!("{ceiling},apad"));
        let music = AudioInput::new("t.wav", AudioKind::Track);
        assert_eq!(music.filter_chain(), format!("{ceiling},apad"));
    }

    fn cue(at_ms: u32, sound: Sound) -> Cue {
        Cue { at_ms, sound }
    }

    fn argv_with_sfx(audio: Option<&AudioInput>, cues: Vec<Cue>) -> Vec<String> {
        let opts = options().with_sfx(cues);
        ffmpeg_argv("ffmpeg", audio, &opts, Path::new("/tmp/out.mp4"))
    }

    #[test]
    fn sound_effects_are_delayed_gained_and_mixed_under_the_voice_before_the_one_ceiling() {
        let voice = AudioInput::new("/tmp/v.wav", AudioKind::Tts).with_gain_db(-3.0);
        let cues = vec![
            cue(0, Sound::Impact),
            cue(2_000, Sound::Whoosh),
            cue(3_200, Sound::Pop),
            cue(4_500, Sound::Whoosh),
        ];
        let argv = argv_with_sfx(Some(&voice), cues);
        assert_eq!(
            value_after(&argv, "-filter_complex").as_deref(),
            Some(
                "[1:a]loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000,volume=-3.0dB[voice];\
                 [3:a]asplit=2[whoosh0][whoosh1];\
                 [2:a]adelay=delays=0:all=1,volume=0.4[c0];\
                 [whoosh0]adelay=delays=2000:all=1,volume=0.35[c1];\
                 [4:a]adelay=delays=3200:all=1,volume=0.28[c2];\
                 [whoosh1]adelay=delays=4500:all=1,volume=0.35[c3];\
                 [voice][c0][c1][c2][c3]amix=inputs=5:duration=longest:normalize=0,\
                 alimiter=limit=0.891:level=false,apad[aout]"
            )
        );
        // Inputs in the order the graph numbers them: video, voice, then each sound once.
        let inputs: Vec<&str> = argv
            .windows(2)
            .filter(|w| w[0] == "-i")
            .map(|w| w[1].as_str())
            .collect();
        assert_eq!(inputs.len(), 5, "{inputs:?}");
        assert_eq!(&inputs[..2], &["pipe:0", "/tmp/v.wav"]);
        for (input, sound) in inputs[2..]
            .iter()
            .zip([Sound::Impact, Sound::Whoosh, Sound::Pop])
        {
            assert_eq!(*input, format!("/tmp/{}", sound.file_name()));
        }
        assert_eq!(value_after(&argv, "-map").as_deref(), Some("0:v:0"));
        assert!(argv.windows(2).any(|w| w[0] == "-map" && w[1] == "[aout]"));
        assert!(
            !argv.contains(&"-af".to_owned()),
            "one audio filter, not two"
        );
        assert!(!argv.contains(&"-an".to_owned()));
        assert!(argv.contains(&"-shortest".to_owned()));
        assert_eq!(
            argv.iter()
                .map(|a| a.matches("alimiter").count())
                .sum::<usize>(),
            1,
            "two limiters in a row pump twice on every peak"
        );
    }

    #[test]
    fn sound_effects_with_no_voice_are_the_soundtrack() {
        // A deck with effects and no narration still has sound.
        let argv = argv_with_sfx(None, vec![cue(500, Sound::Pop)]);
        assert_eq!(
            value_after(&argv, "-filter_complex").as_deref(),
            Some(
                "[1:a]adelay=delays=500:all=1,volume=0.28[c0];\
                 [c0]alimiter=limit=0.891:level=false,apad[aout]"
            )
        );
        assert_eq!(value_after(&argv, "-c:a").as_deref(), Some("aac"));
        assert!(!argv.contains(&"-an".to_owned()));

        let argv = argv_with_sfx(None, vec![cue(0, Sound::Tick), cue(400, Sound::Tick)]);
        assert_eq!(
            value_after(&argv, "-filter_complex").as_deref(),
            Some(
                "[1:a]asplit=2[tick0][tick1];\
                 [tick0]adelay=delays=0:all=1,volume=0.2[c0];\
                 [tick1]adelay=delays=400:all=1,volume=0.2[c1];\
                 [c0][c1]amix=inputs=2:duration=longest:normalize=0,\
                 alimiter=limit=0.891:level=false,apad[aout]"
            )
        );
    }

    #[test]
    fn a_mix_under_sound_effects_is_not_levelled_again() {
        let mix = AudioInput::new("/tmp/m.wav", AudioKind::Mix);
        let argv = argv_with_sfx(Some(&mix), vec![cue(900, Sound::Ding)]);
        assert_eq!(
            value_after(&argv, "-filter_complex").as_deref(),
            Some(
                "[2:a]adelay=delays=900:all=1,volume=0.35[c0];\
                 [1:a][c0]amix=inputs=2:duration=longest:normalize=0,\
                 alimiter=limit=0.891:level=false,apad[aout]"
            )
        );
    }

    #[test]
    fn no_cues_is_the_command_line_from_before_sound_effects() {
        // Renders are cached by deck hash; a deck without effects must encode as it always did.
        let voice = AudioInput::new("/tmp/v.wav", AudioKind::Tts);
        assert_eq!(
            argv_with_sfx(Some(&voice), Vec::new()),
            argv_of(Some(&voice))
        );
        assert!(!argv_of(Some(&voice)).contains(&"-filter_complex".to_owned()));
        let encoded = serde_json::to_value(options()).expect("encode");
        assert!(encoded.get("sfx").is_none(), "{encoded}");
    }

    #[tokio::test]
    async fn the_encoder_puts_the_kit_next_to_its_output_before_ffmpeg_starts() {
        let dir = std::env::temp_dir().join(format!("looptake-sfx-place-{}", std::process::id()));
        let encoder = FfmpegEncoder::new("/nonexistent/looptake-ffmpeg", &dir);
        let spec = FrameSpec {
            width: 4,
            height: 4,
            fps: 30,
            frame_count: 2,
        };
        let opts = EncodeOptions::new(spec, "h").with_sfx(vec![cue(0, Sound::Tick)]);
        let err = encoder
            .encode(&mut Solid::new(4, 4, 30, 2, 0), None, &opts)
            .await
            .expect_err("there is no ffmpeg here");
        assert!(matches!(err, EncodeError::Spawn { .. }), "{err}");
        let placed = std::fs::read(dir.join(Sound::Tick.file_name())).expect("the tick is there");
        assert_eq!(placed, Sound::Tick.wav());
        // A second render finds it and leaves it.
        place_sound(&dir.join(Sound::Tick.file_name()), Sound::Tick.wav())
            .await
            .expect("already there");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .expect("the work dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec![Sound::Tick.file_name()],
            "no partial file is left"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unity_gain_adds_no_volume_filter() {
        // An identity `volume` is one more argument to get wrong, and the manifest would show a
        // gain that does nothing.
        let audio = AudioInput::new("/var/tmp/track.m4a", AudioKind::Tts);
        assert_eq!(audio.volume_filter(), None);
        let chain = value_after(&argv_of(Some(&audio)), "-af").unwrap_or_default();
        assert!(!chain.contains("volume"), "{chain}");
        assert_eq!(
            AudioInput::new("x", AudioKind::Tts)
                .with_gain_db(-6.0)
                .volume_filter()
                .as_deref(),
            Some("volume=-6.0dB")
        );
        assert_eq!(
            AudioInput::new("x", AudioKind::Tts)
                .with_gain_db(f64::NAN)
                .volume_filter(),
            None,
            "a NaN gain must not reach the command line"
        );
    }

    #[test]
    fn the_encode_is_asked_to_be_bit_exact() {
        // Without this the container carries ffmpeg's version string, so the same deck encodes to
        // different bytes on two workers and the content-addressed store keeps a copy per worker.
        let argv = argv_of(None);
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "-fflags" && w[1] == "+bitexact")
        );
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "-flags:v" && w[1] == "+bitexact")
        );
    }

    #[test]
    fn keyframes_land_every_two_seconds_at_any_frame_rate() {
        for (fps, expected) in [(24u32, "48"), (30, "60"), (60, "120")] {
            let opts = EncodeOptions::new(
                FrameSpec {
                    width: 1080,
                    height: 1920,
                    fps,
                    frame_count: 100,
                },
                "hash",
            );
            let argv = ffmpeg_argv("ffmpeg", None, &opts, Path::new("out.mp4"));
            assert_eq!(
                value_after(&argv, "-g").as_deref(),
                Some(expected),
                "at {fps} fps"
            );
        }
    }

    #[test]
    fn the_output_file_is_named_after_the_deck_so_two_workers_cannot_collide() {
        let opts = options();
        assert_eq!(opts.output_name(), format!("{}.mp4", "a".repeat(64)));
        // A hash that is somehow not hex must not become a path fragment.
        let hostile = EncodeOptions::new(opts.spec, "../../etc/passwd");
        assert_eq!(hostile.output_name(), "etcpasswd.mp4");
        assert!(!hostile.output_name().contains('/'));
        assert_eq!(
            EncodeOptions::new(opts.spec, "///").output_name(),
            "render.mp4"
        );
    }

    #[tokio::test]
    async fn the_null_encoder_returns_a_manifest_of_what_it_would_have_done() {
        let mut frames = Solid::new(16, 32, 30, 5, 7);
        let audio = AudioInput::new("/tmp/a.m4a", AudioKind::Tts).with_gain_db(-3.0);
        let opts = EncodeOptions::new(frames.spec(), "deadbeef");
        let out = NullEncoder::new()
            .encode(&mut frames, Some(&audio), &opts)
            .await
            .expect("encode");

        let manifest = out
            .manifest
            .as_ref()
            .expect("the null encoder always reports one");
        assert_eq!(manifest.spec.frame_count, 5);
        assert_eq!(manifest.frame_hashes.len(), 5);
        assert_eq!(manifest.raw_bytes, 5 * 16 * 32 * 4);
        assert_eq!(manifest.audio.as_ref().map(|a| a.gain_db), Some(-3.0));
        assert!(manifest.argv.contains(&"libx264".to_owned()));
        assert_eq!(out.content_type, "application/json");
        assert_eq!(out.duration_ms, 166);

        // The manifest is the artefact, so it has to be readable back.
        let parsed: EncodeManifest = serde_json::from_slice(&out.bytes).expect("parse");
        assert_eq!(parsed, *manifest);
    }

    #[tokio::test]
    async fn identical_frames_hash_identically_and_a_changed_frame_does_not() {
        // This is the mechanism the whole crate's determinism claim is checked with, so it gets
        // its own test at the level where it is cheap.
        let opts = EncodeOptions::new(
            FrameSpec {
                width: 8,
                height: 8,
                fps: 30,
                frame_count: 3,
            },
            "h",
        );
        let encoder = NullEncoder::new();

        let a = encoder
            .encode(&mut Solid::new(8, 8, 30, 3, 1), None, &opts)
            .await
            .expect("a");
        let b = encoder
            .encode(&mut Solid::new(8, 8, 30, 3, 1), None, &opts)
            .await
            .expect("b");
        let c = encoder
            .encode(&mut Solid::new(8, 8, 30, 3, 2), None, &opts)
            .await
            .expect("c");

        let hash = |v: &EncodedVideo| v.manifest.as_ref().map(|m| m.frames_sha256.clone());
        assert_eq!(hash(&a), hash(&b));
        assert_ne!(hash(&a), hash(&c));
        assert_eq!(hash(&a).map(|h| h.len()), Some(64));
    }

    #[tokio::test]
    async fn a_frame_that_cannot_be_drawn_fails_the_encode_rather_than_shortening_the_video() {
        // Half a video is not a deliverable: it uploads, it plays, and it stops mid-sentence.
        let opts = EncodeOptions::new(Failing.spec(), "h");
        let err = NullEncoder::new()
            .encode(&mut Failing, None, &opts)
            .await
            .expect_err("must not succeed");
        assert!(matches!(err, EncodeError::Frames(_)), "{err}");
    }

    #[tokio::test]
    async fn a_source_that_stops_early_is_refused_rather_than_hashed() {
        // Three short frames against a 240-frame spec must fail, as `-frames:v` would in ffmpeg.
        let spec = FrameSpec {
            width: 1080,
            height: 1920,
            fps: 30,
            frame_count: 240,
        };
        let opts = EncodeOptions::new(spec, "h");
        let mut short = Solid::new(1080, 1920, 30, 3, 0);
        let err = NullEncoder::new()
            .encode(&mut short, None, &opts)
            .await
            .expect_err("a short sequence is not a video");
        match err {
            EncodeError::FrameCount { expected, produced } => {
                assert_eq!((expected, produced), (240, 3));
            }
            other => panic!("expected FrameCount, got {other}"),
        }
    }

    #[tokio::test]
    async fn a_frame_of_the_wrong_size_is_refused_at_the_frame_it_happened_on() {
        // One short frame would silently shift every later frame.
        struct Ragged {
            spec: FrameSpec,
            produced: u32,
        }
        impl FrameSource for Ragged {
            fn spec(&self) -> FrameSpec {
                self.spec
            }
            fn next_frame(&mut self, out: &mut Vec<u8>) -> Result<bool, FrameError> {
                if self.produced >= self.spec.frame_count {
                    return Ok(false);
                }
                out.clear();
                // The third frame is one pixel short. Everything downstream of it is offset.
                let bytes = if self.produced == 2 {
                    self.spec.frame_bytes() - BYTES_PER_PIXEL
                } else {
                    self.spec.frame_bytes()
                };
                out.resize(bytes, 9);
                self.produced += 1;
                Ok(true)
            }
        }

        let spec = FrameSpec {
            width: 16,
            height: 32,
            fps: 30,
            frame_count: 5,
        };
        let opts = EncodeOptions::new(spec, "h");
        let err = NullEncoder::new()
            .encode(&mut Ragged { spec, produced: 0 }, None, &opts)
            .await
            .expect_err("a short frame is not a frame");
        match err {
            EncodeError::Frames(FrameError { index, reason }) => {
                assert_eq!(index, 2, "the failure must name the frame it happened on");
                assert!(
                    reason.contains("2044") && reason.contains("2048"),
                    "{reason}"
                );
            }
            other => panic!("expected Frames, got {other}"),
        }
    }

    #[tokio::test]
    async fn an_odd_frame_size_is_refused_before_the_process_starts() {
        // 4:2:0 chroma cannot represent an odd dimension. ffmpeg's own fix-up is to crop a row,
        // which silently changes the composition the customer approved.
        let opts = EncodeOptions::new(
            FrameSpec {
                width: 1081,
                height: 1920,
                fps: 30,
                frame_count: 4,
            },
            "h",
        );
        let err = NullEncoder::new()
            .encode(&mut Solid::new(1081, 1920, 30, 4, 0), None, &opts)
            .await
            .expect_err("must refuse");
        assert!(matches!(err, EncodeError::InvalidSpec { .. }), "{err}");
    }

    #[tokio::test]
    async fn a_missing_ffmpeg_is_a_spawn_error_and_not_a_panic() {
        // This is the environment this repository builds in: there is no ffmpeg. The renderer must
        // still compile, still run, and still say something actionable.
        let encoder = FfmpegEncoder::new(
            "/nonexistent/looptake-ffmpeg",
            std::env::temp_dir().join("looptake-render-test"),
        );
        let opts = EncodeOptions::new(
            FrameSpec {
                width: 4,
                height: 4,
                fps: 30,
                frame_count: 2,
            },
            "h",
        );
        let err = encoder
            .encode(&mut Solid::new(4, 4, 30, 2, 0), None, &opts)
            .await
            .expect_err("there is no ffmpeg here");
        assert!(matches!(err, EncodeError::Spawn { .. }), "{err}");
    }

    #[test]
    fn the_ffmpeg_encoder_reports_the_command_it_would_run() {
        let encoder = FfmpegEncoder::new("/usr/bin/ffmpeg", "/var/tmp/renders");
        let opts = options();
        let argv = encoder.argv(None, &opts);
        assert_eq!(argv.first().map(String::as_str), Some("/usr/bin/ffmpeg"));
        assert_eq!(
            argv.last().map(String::as_str),
            Some(format!("/var/tmp/renders/{}", opts.output_name()).as_str())
        );
        assert_eq!(
            encoder.output_path(&opts),
            PathBuf::from("/var/tmp/renders").join(opts.output_name())
        );
    }

    #[test]
    fn a_frame_spec_knows_its_own_size_and_length() {
        let spec = FrameSpec {
            width: 1080,
            height: 1920,
            fps: 30,
            frame_count: 240,
        };
        assert_eq!(spec.frame_bytes(), 1080 * 1920 * 4);
        assert_eq!(spec.duration_ms(), 8_000);
        assert_eq!(spec.size_arg(), "1080x1920");
        assert!(spec.is_encodable());
        assert!(
            !FrameSpec {
                width: 0,
                height: 2,
                fps: 30,
                frame_count: 1
            }
            .is_encodable()
        );
    }
}
