//! Clip media: a video's frames, decoded by `ffmpeg` to raw RGBA at the frame's size and rate.
//!
//! A clip is a stream read in frame order with one frame held, never the whole clip: `ffmpeg`
//! seeks to the trim, resamples to the deck's rate (`fps`), scales (cover crops, contain pads with
//! transparent pixels) and writes `rgba` to a pipe. A frame earlier than the one held restarts the
//! stream at the trim and reads forward, so a frame's pixels never depend on the order frames
//! were asked for. The same clip file and the same `ffmpeg` build give the same bytes: the scaler
//! runs `bitexact` on one filter thread, and blending is integer maths.
//!
//! A clip that cannot be decoded draws nothing and is reported, like a missing image.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

use looptake_core::deck::Fit;
use parking_lot::Mutex;
use tiny_skia::Pixmap;

use crate::color::Rgba;

/// The scaler settings every clip frame is made with: `bitexact` so the SIMD path a CPU takes does
/// not change a pixel, and full chroma so a hard colour edge in 4:2:0 footage is not smeared.
pub const SCALER_FLAGS: &str = "bicubic+accurate_rnd+full_chroma_int+bitexact";

/// What to decode, and at what size and rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FootageRequest<'a> {
    /// The clip file.
    pub path: &'a Path,
    /// Where in the clip the first frame is taken.
    pub trim_ms: u32,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// The deck's rate. The clip is resampled to it, so one deck frame is one clip frame.
    pub fps: u32,
    /// Cover crops to the frame; contain fits inside it and leaves the rest transparent.
    pub fit: Fit,
}

impl FootageRequest<'_> {
    /// Bytes in one frame.
    #[must_use]
    pub fn frame_bytes(&self) -> usize {
        usize::try_from(u64::from(self.width) * u64::from(self.height) * 4).unwrap_or(usize::MAX)
    }
}

/// Why a clip's frames could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FootageError {
    /// This render has no decoder, so clips are not drawn.
    #[error("clips are not drawn: this render has no clip decoder")]
    Unavailable,
    /// The decoder could not be started.
    #[error("`{binary}` could not be started: {reason}")]
    Spawn {
        /// The binary.
        binary: String,
        /// What the operating system said.
        reason: String,
    },
    /// The decoder stopped with an error.
    #[error("the clip could not be decoded: {reason}")]
    Failed {
        /// The tail of what the decoder said.
        reason: String,
    },
    /// The clip ends before the trim, so there is nothing to show.
    #[error("the clip has no frames after {trim_ms} ms")]
    Empty {
        /// The trim asked for.
        trim_ms: u32,
    },
}

/// Starts clip streams.
pub trait FootageDecoder: Send + Sync {
    /// Start decoding a clip at its trim.
    ///
    /// # Errors
    ///
    /// [`FootageError`] when the decoder cannot be started.
    fn open(&self, request: &FootageRequest<'_>) -> Result<Box<dyn FootageStream>, FootageError>;
}

/// One clip, frame after frame.
pub trait FootageStream: Send {
    /// Read the next frame into `out`: straight RGBA, [`FootageRequest::frame_bytes`] long.
    ///
    /// `Ok(false)` after the last frame, with `out` left as it was, so the held frame survives.
    ///
    /// # Errors
    ///
    /// [`FootageError::Failed`] when the stream breaks.
    fn read_frame(&mut self, out: &mut [u8]) -> Result<bool, FootageError>;
}

/// No decoder: every clip is reported and drawn as nothing. The default, so a caller that never
/// asked for clips does not start processes.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFootage;

impl FootageDecoder for NoFootage {
    fn open(&self, _request: &FootageRequest<'_>) -> Result<Box<dyn FootageStream>, FootageError> {
        Err(FootageError::Unavailable)
    }
}

/// The shared [`NoFootage`].
pub static NO_FOOTAGE: NoFootage = NoFootage;

/// `ffmpeg` as the decoder.
#[derive(Debug, Clone)]
pub struct FfmpegFootage {
    binary: PathBuf,
}

impl FfmpegFootage {
    /// A decoder running `binary`.
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }
}

/// The filter chain for one request: resample, scale and fit, then RGBA.
#[must_use]
pub fn footage_filter(request: &FootageRequest<'_>) -> String {
    let (w, h, fps) = (request.width, request.height, request.fps);
    match request.fit {
        Fit::Cover => format!(
            "fps={fps},scale={w}:{h}:force_original_aspect_ratio=increase:flags={SCALER_FLAGS},\
             crop={w}:{h},format=rgba"
        ),
        // Transparent padding, so the background shows around the clip as it does around a still.
        Fit::Contain => format!(
            "fps={fps},scale={w}:{h}:force_original_aspect_ratio=decrease:flags={SCALER_FLAGS},\
             format=rgba,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black@0"
        ),
    }
}

/// The `ffmpeg` arguments that write a request's frames to stdout. Pure, so tests check it.
#[must_use]
pub fn footage_argv(request: &FootageRequest<'_>) -> Vec<String> {
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-loglevel", "error"]
        .map(String::from)
        .to_vec();
    if request.trim_ms > 0 {
        // Before `-i`: a seek in the input, decoded up to the instant, so the first frame is the
        // one at the trim and not the keyframe before it.
        argv.push("-ss".to_owned());
        argv.push(format!(
            "{}.{:03}",
            request.trim_ms / 1_000,
            request.trim_ms % 1_000
        ));
    }
    argv.push("-i".to_owned());
    argv.push(request.path.to_string_lossy().into_owned());
    argv.extend(
        [
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-filter_threads",
            "1",
            "-sws_flags",
            SCALER_FLAGS,
            "-vf",
        ]
        .map(String::from),
    );
    argv.push(footage_filter(request));
    argv.extend(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"].map(String::from));
    argv
}

impl FootageDecoder for FfmpegFootage {
    fn open(&self, request: &FootageRequest<'_>) -> Result<Box<dyn FootageStream>, FootageError> {
        let mut child = Command::new(&self.binary)
            .args(footage_argv(request))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| FootageError::Spawn {
                binary: self.binary.to_string_lossy().into_owned(),
                reason: err.to_string(),
            })?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(FootageError::Failed {
                reason: "the output pipe was not created".to_owned(),
            });
        };
        // Drained on its own thread: a decoder that logs an error per frame would otherwise fill
        // the pipe and stop writing frames.
        let stderr = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                tail(&String::from_utf8_lossy(&buf), 600)
            })
        });
        Ok(Box::new(FfmpegStream {
            child,
            stdout,
            stderr,
        }))
    }
}

/// A running `ffmpeg`. Killed when dropped, so a clip that is not played to its end does not
/// leave a process behind.
struct FfmpegStream {
    child: Child,
    stdout: ChildStdout,
    stderr: Option<JoinHandle<String>>,
}

impl FfmpegStream {
    fn failure(&mut self, fallback: &str) -> FootageError {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let said = self
            .stderr
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        FootageError::Failed {
            reason: if said.trim().is_empty() {
                fallback.to_owned()
            } else {
                said.trim().to_owned()
            },
        }
    }
}

impl FootageStream for FfmpegStream {
    fn read_frame(&mut self, out: &mut [u8]) -> Result<bool, FootageError> {
        let mut filled = 0;
        while filled < out.len() {
            match self.stdout.read(&mut out[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(self.failure(&err.to_string())),
            }
        }
        if filled == out.len() {
            return Ok(true);
        }
        if filled > 0 {
            return Err(self.failure("the stream ended inside a frame"));
        }
        match self.child.wait() {
            Ok(status) if status.success() => Ok(false),
            Ok(status) => Err(self.failure(&format!("ffmpeg exited with {status}"))),
            Err(err) => Err(self.failure(&err.to_string())),
        }
    }
}

impl Drop for FfmpegStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

/// The last `n` characters of `s`.
fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

/// A decoder for tests: `frames` solid frames, each a colour of its index, so a test can tell
/// which frame was drawn. Counts how many streams it started.
#[derive(Debug, Default)]
pub struct FakeFootage {
    frames: u32,
    opened: AtomicU32,
}

impl FakeFootage {
    /// A clip `frames` long.
    #[must_use]
    pub fn new(frames: u32) -> Self {
        Self {
            frames,
            opened: AtomicU32::new(0),
        }
    }

    /// How many streams were started.
    #[must_use]
    pub fn opened(&self) -> u32 {
        self.opened.load(Ordering::Relaxed)
    }

    /// The colour of frame `index` of a clip trimmed at `trim_ms`: red counts frames, green
    /// counts trim steps of 100 ms.
    #[must_use]
    pub fn colour(index: u32, trim_ms: u32) -> Rgba {
        #[allow(clippy::cast_possible_truncation)] // Reduced below 256 first.
        Rgba::new((index % 256) as u8, ((trim_ms / 100) % 256) as u8, 200, 255)
    }
}

impl FootageDecoder for FakeFootage {
    fn open(&self, request: &FootageRequest<'_>) -> Result<Box<dyn FootageStream>, FootageError> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeStream {
            frames: self.frames,
            next: 0,
            trim_ms: request.trim_ms,
        }))
    }
}

struct FakeStream {
    frames: u32,
    next: u32,
    trim_ms: u32,
}

impl FootageStream for FakeStream {
    fn read_frame(&mut self, out: &mut [u8]) -> Result<bool, FootageError> {
        if self.next >= self.frames {
            return Ok(false);
        }
        let c = FakeFootage::colour(self.next, self.trim_ms);
        for px in out.as_chunks_mut::<4>().0 {
            *px = [c.r, c.g, c.b, c.a];
        }
        self.next += 1;
        Ok(true)
    }
}

/// What a clip does when asked for a frame past its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overrun {
    /// Show its last frame. Slide media.
    Hold,
    /// Start again from the trim. A background.
    Loop,
}

/// Which stream a frame comes from: the same file at another trim or fit is another stream.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct StreamKey {
    src: String,
    trim_ms: u32,
    contain: bool,
}

/// One stream and the frame it holds.
struct Player {
    stream: Option<Box<dyn FootageStream>>,
    /// The frame last read, premultiplied, and its index.
    held: Option<(u32, Pixmap)>,
    /// The index the stream yields next.
    next: u32,
    /// The clip's length in frames, once its end has been read.
    length: Option<u32>,
    /// Set after a failure, so a broken clip is not restarted on every frame.
    broken: bool,
}

/// One clip frame to show.
#[derive(Debug, Clone, Copy)]
pub struct ClipFrame<'a> {
    /// The deck source, for the warning when it fails.
    pub src: &'a str,
    /// The file the source was saved to.
    pub path: &'a Path,
    /// Where playback starts in the clip.
    pub trim_ms: u32,
    /// How it is fitted.
    pub fit: Fit,
    /// Which frame, counted from the trim at the deck's rate.
    pub index: u32,
    /// What happens past the clip's end.
    pub overrun: Overrun,
}

/// Every clip stream of one render. Frames are asked for under a lock, since the renderer draws
/// through `&self`.
pub struct Footage<'a> {
    decoder: &'a dyn FootageDecoder,
    width: u32,
    height: u32,
    fps: u32,
    players: Mutex<BTreeMap<StreamKey, Player>>,
    problems: Mutex<BTreeMap<String, FootageError>>,
}

impl std::fmt::Debug for Footage<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Footage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("fps", &self.fps)
            .field("streams", &self.players.lock().len())
            .finish_non_exhaustive()
    }
}

impl<'a> Footage<'a> {
    /// Clips decoded by `decoder` at `width` x `height` and `fps`.
    #[must_use]
    pub fn new(decoder: &'a dyn FootageDecoder, width: u32, height: u32, fps: u32) -> Self {
        Self {
            decoder,
            width,
            height,
            fps,
            players: Mutex::new(BTreeMap::new()),
            problems: Mutex::new(BTreeMap::new()),
        }
    }

    /// Call `draw` with the frame `clip` asks for, premultiplied and frame-sized. Nothing is drawn
    /// when the clip cannot be decoded; the problem is kept for [`Footage::warnings`].
    pub fn with_frame(&self, clip: &ClipFrame<'_>, draw: impl FnOnce(&Pixmap)) {
        let key = StreamKey {
            src: clip.src.to_owned(),
            trim_ms: clip.trim_ms,
            contain: matches!(clip.fit, Fit::Contain),
        };
        let mut players = self.players.lock();
        let player = players.entry(key).or_insert_with(|| Player {
            stream: None,
            held: None,
            next: 0,
            length: None,
            broken: false,
        });
        if player.broken {
            return;
        }
        match self.advance(player, clip) {
            Ok(()) => {
                if let Some((_, pixmap)) = &player.held {
                    draw(pixmap);
                }
            }
            Err(err) => {
                player.broken = true;
                player.stream = None;
                player.held = None;
                self.problems.lock().insert(clip.src.to_owned(), err);
            }
        }
    }

    /// One line per clip that could not be drawn, in source order.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        self.problems
            .lock()
            .iter()
            .map(|(src, err)| format!("`{src}`: {err}"))
            .collect()
    }

    /// Read forward until the frame `clip` asks for is held.
    fn advance(&self, player: &mut Player, clip: &ClipFrame<'_>) -> Result<(), FootageError> {
        let request = FootageRequest {
            path: clip.path,
            trim_ms: clip.trim_ms,
            width: self.width,
            height: self.height,
            fps: self.fps,
            fit: clip.fit,
        };
        loop {
            let target = match (clip.overrun, player.length) {
                (Overrun::Hold, Some(length)) => clip.index.min(length.saturating_sub(1)),
                (Overrun::Loop, Some(length)) => clip.index % length.max(1),
                (_, None) => clip.index,
            };
            if player.held.as_ref().is_some_and(|(at, _)| *at == target) {
                return Ok(());
            }
            if target < player.next {
                // Behind the stream: start again at the trim and read forward, never a seek to the
                // frame, so the pixels are the ones a straight read gives.
                player.stream = None;
                player.next = 0;
            }
            if player.stream.is_none() {
                player.stream = Some(self.decoder.open(&request)?);
            }
            let Some(stream) = player.stream.as_mut() else {
                return Ok(());
            };
            let mut pixmap = match player.held.take() {
                Some((_, pixmap)) => pixmap,
                None => Pixmap::new(self.width, self.height).ok_or(FootageError::Failed {
                    reason: "a frame buffer could not be allocated".to_owned(),
                })?,
            };
            let more = stream.read_frame(pixmap.data_mut());
            match more {
                Ok(true) => {
                    premultiply(pixmap.data_mut());
                    player.held = Some((player.next, pixmap));
                    player.next += 1;
                }
                Ok(false) => {
                    player.stream = None;
                    if player.next == 0 {
                        return Err(FootageError::Empty {
                            trim_ms: clip.trim_ms,
                        });
                    }
                    // The buffer still holds the last frame read.
                    player.held = Some((player.next - 1, pixmap));
                    player.length = Some(player.next);
                }
                Err(err) => return Err(err),
            }
        }
    }
}

/// Straight RGBA to premultiplied, in place, rounded.
fn premultiply(data: &mut [u8]) {
    for px in data.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 255 {
            continue;
        }
        for c in &mut px[..3] {
            #[allow(clippy::cast_possible_truncation)] // At most 255.
            {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
}

/// Lay a frame-sized clip frame over `target`, with `scrim` percent of `ground` over the footage.
///
/// Integer source-over on premultiplied pixels, so the result is the same on every machine. The
/// scrim darkens only the clip's own pixels: a contained clip's letterbox stays the background.
pub fn draw_clip_frame(target: &mut Pixmap, frame: &Pixmap, ground: Rgba, scrim: u8) {
    if target.width() != frame.width() || target.height() != frame.height() {
        return;
    }
    let s = (u32::from(scrim.min(100)) * 255 + 50) / 100;
    let keep = 255 - s;
    let ground = [
        u32::from(ground.r),
        u32::from(ground.g),
        u32::from(ground.b),
    ];
    let source = frame.data().as_chunks::<4>().0;
    for (dst, src) in target
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(source)
    {
        let a = u32::from(src[3]);
        if a == 0 {
            continue;
        }
        let mut px = [0, 0, 0, a];
        for ((out, &channel), &g) in px.iter_mut().zip(&src[..3]).zip(&ground) {
            // The ground premultiplied by the clip's alpha, so a soft edge darkens in proportion.
            let g = (g * a + 127) / 255;
            *out = (u32::from(channel) * keep + g * s + 127) / 255;
        }
        let inverse = 255 - a;
        for (d, p) in dst.iter_mut().zip(px) {
            #[allow(clippy::cast_possible_truncation)] // Premultiplied: at most 255.
            {
                *d = (p + (u32::from(*d) * inverse + 127) / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(fit: Fit, trim_ms: u32) -> FootageRequest<'static> {
        FootageRequest {
            path: Path::new("/tmp/clip.mp4"),
            trim_ms,
            width: 1080,
            height: 1920,
            fps: 30,
            fit,
        }
    }

    #[test]
    fn the_command_seeks_resamples_fits_and_writes_raw_rgba() {
        let argv = footage_argv(&request(Fit::Cover, 1_500)).join(" ");
        assert!(
            argv.starts_with("-hide_banner -nostdin -loglevel error -ss 1.500 -i /tmp/clip.mp4")
        );
        assert!(
            argv.contains("fps=30,scale=1080:1920:force_original_aspect_ratio=increase"),
            "{argv}"
        );
        assert!(argv.contains("crop=1080:1920,format=rgba"), "{argv}");
        assert!(
            argv.contains("-filter_threads 1"),
            "one thread, one result: {argv}"
        );
        assert!(argv.contains("bitexact"), "{argv}");
        assert!(argv.ends_with("-f rawvideo -pix_fmt rgba pipe:1"), "{argv}");

        let contain = footage_argv(&request(Fit::Contain, 0)).join(" ");
        assert!(!contain.contains("-ss"), "no trim, no seek: {contain}");
        assert!(
            contain.contains("force_original_aspect_ratio=decrease") && contain.contains("black@0"),
            "{contain}"
        );
    }

    fn frame(footage: &Footage<'_>, index: u32, overrun: Overrun) -> u8 {
        let mut red = None;
        footage.with_frame(
            &ClipFrame {
                src: "c.mp4",
                path: Path::new("c.mp4"),
                trim_ms: 0,
                fit: Fit::Cover,
                index,
                overrun,
            },
            |pixmap| red = pixmap.pixel(0, 0).map(tiny_skia::PremultipliedColorU8::red),
        );
        red.unwrap_or(255)
    }

    #[test]
    fn frames_in_order_read_one_stream_and_a_held_clip_keeps_its_last_frame() {
        let decoder = FakeFootage::new(10);
        let footage = Footage::new(&decoder, 4, 4, 30);
        let reds: Vec<u8> = (0..14).map(|n| frame(&footage, n, Overrun::Hold)).collect();
        assert_eq!(reds, vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9, 9, 9]);
        assert_eq!(decoder.opened(), 1, "one stream, read once");
    }

    #[test]
    fn an_earlier_frame_restarts_the_stream_and_gives_the_same_pixels() {
        // The poster is drawn after the encode, from a stream that has already passed it.
        let decoder = FakeFootage::new(10);
        let footage = Footage::new(&decoder, 4, 4, 30);
        let first = frame(&footage, 3, Overrun::Hold);
        let _ = frame(&footage, 8, Overrun::Hold);
        assert_eq!(frame(&footage, 3, Overrun::Hold), first);
        assert_eq!(decoder.opened(), 2);
    }

    #[test]
    fn a_looped_clip_starts_again_from_its_trim() {
        let decoder = FakeFootage::new(4);
        let footage = Footage::new(&decoder, 4, 4, 30);
        let reds: Vec<u8> = (0..10).map(|n| frame(&footage, n, Overrun::Loop)).collect();
        assert_eq!(reds, vec![0, 1, 2, 3, 0, 1, 2, 3, 0, 1]);
    }

    #[test]
    fn a_clip_with_no_frames_is_reported_once_and_draws_nothing() {
        let decoder = FakeFootage::new(0);
        let footage = Footage::new(&decoder, 4, 4, 30);
        assert_eq!(frame(&footage, 0, Overrun::Hold), 255, "nothing drawn");
        assert_eq!(frame(&footage, 1, Overrun::Hold), 255);
        assert_eq!(
            decoder.opened(),
            1,
            "a broken clip is not restarted every frame"
        );
        assert_eq!(
            footage.warnings(),
            vec!["`c.mp4`: the clip has no frames after 0 ms".to_owned()]
        );

        let none = Footage::new(&NO_FOOTAGE, 4, 4, 30);
        assert_eq!(frame(&none, 0, Overrun::Hold), 255);
        assert!(none.warnings()[0].contains("no clip decoder"));
    }

    #[test]
    fn a_scrim_darkens_the_footage_toward_the_ground_and_spares_the_letterbox() {
        let mut target = Pixmap::new(2, 1).expect("pixmap");
        target.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        let mut frame = Pixmap::new(2, 1).expect("pixmap");
        frame.data_mut()[..4].copy_from_slice(&[200, 200, 200, 255]);
        // The second pixel stays transparent: a contained clip's padding.
        draw_clip_frame(&mut target, &frame, Rgba::new(0, 0, 0, 255), 40);
        let left = target.pixel(0, 0).expect("in range");
        let right = target.pixel(1, 0).expect("in range");
        assert_eq!((left.red(), left.alpha()), (120, 255), "60% of 200");
        assert_eq!(
            (right.blue(), right.alpha()),
            (255, 255),
            "the background shows"
        );

        let mut plain = Pixmap::new(2, 1).expect("pixmap");
        draw_clip_frame(&mut plain, &frame, Rgba::new(0, 0, 0, 255), 0);
        assert_eq!(
            plain.pixel(0, 0).map(tiny_skia::PremultipliedColorU8::red),
            Some(200),
            "as shot"
        );
    }

    #[test]
    fn premultiplying_rounds_and_leaves_opaque_pixels_alone() {
        let mut data = [255, 128, 0, 128, 10, 20, 30, 255, 99, 99, 99, 0];
        premultiply(&mut data);
        assert_eq!(data, [128, 64, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }
}
