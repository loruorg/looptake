//! The Lab's clip tools as `ffmpeg` commands: trim, reframe, sound, speed, colour presets and
//! joins, and the key that turns a cutout's flat green into transparency.
//!
//! Every clip comes out as H.264 and AAC in an MP4 with `+faststart`, so a browser plays it; an
//! extracted sound comes out as an MP3. The argv builders are pure; the tests at the end run them
//! on real `ffmpeg` when it is on the path.

use std::fmt::Write as _;
use std::path::Path;

use looptake_core::clip_tools::{ClipEdit, Fit, Frame, Grade, SoundEdit};

use crate::clip::ClipInfo;

/// A join's frame rate.
pub const JOIN_FPS: u32 = 30;

/// How loud a join's track plays under clips that have sound.
pub const TRACK_UNDER: &str = "0.5";

/// How long a join's track fades out over its last clip's end, in ms, so it never stops dead.
pub const TRACK_FADE_MS: u32 = 500;

/// The longest side of a join's frame, and the shortest.
const JOIN_LONG: u32 = 1920;
const JOIN_SHORT: u32 = 1080;

/// How close to [`looptake_core::image_tools::KEY_COLOUR`] a pixel must be to go clear, and how
/// wide the soft edge around it is, as `colorkey` reads them.
const KEY_SIMILARITY: &str = "0.3";
const KEY_BLEND: &str = "0.1";

/// One clip a tool reads: where it is and what it holds.
#[derive(Debug, Clone, Copy)]
pub struct EditSource<'a> {
    pub path: &'a Path,
    pub info: ClipInfo,
    /// How much of the clip a join plays, from its start, in ms: a cut to the beat sets it from
    /// [`crate::beats::cut_lengths`]. All of it when `None`.
    pub play_ms: Option<u32>,
}

impl<'a> EditSource<'a> {
    /// The whole clip at `path`.
    #[must_use]
    pub const fn whole(path: &'a Path, info: ClipInfo) -> Self {
        Self {
            path,
            info,
            play_ms: None,
        }
    }
}

/// Why an edit cannot be built from its sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("the source has no sound")]
    NoSound,
    #[error("the edit got the wrong number of clips")]
    Sources,
}

fn arg(value: &str) -> String {
    value.to_owned()
}

fn path(value: &Path) -> String {
    value.to_string_lossy().into_owned()
}

fn seconds(ms: u32) -> String {
    format!("{}.{:03}", ms / 1_000, ms % 1_000)
}

fn head() -> Vec<String> {
    ["-hide_banner", "-nostdin", "-y"].map(arg).to_vec()
}

/// H.264 at the quality the caption burn uses, AAC when there is sound, and the output.
fn encode(argv: &mut Vec<String>, sound: bool, output: &Path) {
    argv.extend(
        [
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
        ]
        .map(arg),
    );
    if sound {
        argv.extend(["-c:a", "aac", "-b:a", "160k", "-ar", "48000"].map(arg));
    } else {
        argv.push(arg("-an"));
    }
    argv.extend(["-movflags", "+faststart"].map(arg));
    argv.push(path(output));
}

/// The filter chain of a colour preset.
#[must_use]
pub const fn grade_filter(grade: Grade) -> &'static str {
    match grade {
        Grade::Warm => "colorbalance=rs=0.08:gs=0.02:bs=-0.08:rm=0.06:bm=-0.06,eq=saturation=1.08",
        Grade::Cool => "colorbalance=rs=-0.06:bs=0.08:rm=-0.05:bm=0.07,eq=saturation=0.95",
        Grade::Mono => "hue=s=0,eq=contrast=1.05",
        Grade::Noir => "hue=s=0,eq=contrast=1.35:brightness=-0.03,vignette=PI/4",
        Grade::Faded => {
            "curves=all='0/0.08 0.5/0.5 1/0.92',eq=saturation=0.8,colorbalance=rs=0.03:bs=-0.02"
        }
        Grade::Contrast => "eq=contrast=1.3:saturation=1.12",
        Grade::Vivid => "eq=saturation=1.45:contrast=1.08",
        Grade::Vhs => {
            "gblur=sigma=0.6,chromashift=cbh=3:crh=-3,eq=saturation=1.25:contrast=1.1,\
             noise=alls=10:allf=t+u"
        }
        Grade::Film => {
            "curves=all='0/0.05 0.5/0.48 1/0.95',\
             colorbalance=rs=0.04:gs=0.01:bs=-0.04:rh=0.02:bh=-0.03,\
             eq=saturation=0.9:contrast=1.03,gblur=sigma=0.7,noise=c0s=9:c0f=t+u,vignette=PI/5"
        }
    }
}

/// A frame cut out of the source at `position` across it, scaled to `frame`.
fn crop_filter(frame: Frame, position: f64) -> String {
    let (width, height) = frame.size();
    let (rw, rh) = match frame {
        Frame::Vertical => (9, 16),
        Frame::Square => (1, 1),
        Frame::Portrait => (4, 5),
        Frame::Landscape => (16, 9),
    };
    format!(
        "crop=w='min(iw,ih*{rw}/{rh})':h='min(ih,iw*{rh}/{rw})':x='(iw-ow)*{position}':y='(ih-oh)/2',\
         scale={width}:{height},setsar=1"
    )
}

/// The whole source in `frame`, over a blurred, darkened copy that fills it.
fn pad_filter(frame: Frame) -> String {
    let (w, h) = frame.size();
    format!(
        "[0:v]split=2[bg][fg];\
         [bg]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=24:2,\
         eq=brightness=-0.08[fill];\
         [fg]scale={w}:{h}:force_original_aspect_ratio=decrease[main];\
         [fill][main]overlay=(W-w)/2:(H-h)/2,setsar=1[v]"
    )
}

/// The frame a join plays in: the first clip's shape, at most 1920 on its long side and 1080 on
/// its short side, in even pixels. 1080x1920 when its size is unknown.
#[must_use]
pub fn join_size(first: &ClipInfo) -> (u32, u32) {
    let (Some(width), Some(height)) = (first.width, first.height) else {
        return (JOIN_SHORT, JOIN_LONG);
    };
    let (max_w, max_h) = if width >= height {
        (JOIN_LONG, JOIN_SHORT)
    } else {
        (JOIN_SHORT, JOIN_LONG)
    };
    let scale = (f64::from(max_w) / f64::from(width))
        .min(f64::from(max_h) / f64::from(height))
        .min(1.0);
    let even = |side: u32| {
        // At most the side itself, so it fits a u32.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive side scaled by at most 1"
        )]
        let scaled = (f64::from(side) * scale).round() as u32;
        (scaled / 2 * 2).max(2)
    };
    (even(width), even(height))
}

/// The join filter: each clip fitted to one frame and rate and cut to what it plays, with its
/// sound (silence when it has none, padded or cut to the same length), played in order, and
/// `track` mixed under, fading out at the end.
fn join_filter(sources: &[EditSource<'_>], track: bool) -> String {
    let first = sources.first().map_or_default(|source| source.info);
    let (w, h) = join_size(&first);
    let any_sound = sources.iter().any(|source| source.info.has_audio);
    let mut filter = String::new();
    let mut parts = String::new();
    let mut total_ms = 0_u32;
    for (index, source) in sources.iter().enumerate() {
        let play_ms = source.play_ms.or(source.info.duration_ms).unwrap_or(1_000);
        total_ms = total_ms.saturating_add(play_ms);
        let length = seconds(play_ms);
        let cut = if source.play_ms.is_some() {
            format!("trim=end={length},setpts=PTS-STARTPTS,")
        } else {
            String::new()
        };
        let _ = write!(
            filter,
            "[{index}:v]{cut}scale={w}:{h}:force_original_aspect_ratio=decrease,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,fps={JOIN_FPS},format=yuv420p[v{index}];"
        );
        if source.info.has_audio {
            let _ = write!(
                filter,
                "[{index}:a]aformat=sample_rates=48000:channel_layouts=stereo,\
                 apad=whole_dur={length},atrim=end={length}[a{index}];"
            );
        } else {
            let _ = write!(
                filter,
                "anullsrc=r=48000:cl=stereo,atrim=end={length}[a{index}];"
            );
        }
        let _ = write!(parts, "[v{index}][a{index}]");
    }
    let n = sources.len();
    let _ = write!(filter, "{parts}concat=n={n}:v=1:a=1[v][joined]");
    if track {
        let level = if any_sound { TRACK_UNDER } else { "1" };
        let fade_from = seconds(total_ms.saturating_sub(TRACK_FADE_MS));
        let fade = seconds(TRACK_FADE_MS);
        let _ = write!(
            filter,
            ";[{n}:a]aformat=sample_rates=48000:channel_layouts=stereo,volume={level},\
             afade=t=out:st={fade_from}:d={fade}[track];\
             [joined][track]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]"
        );
    } else {
        filter.push_str(";[joined]anull[a]");
    }
    filter
}

/// The `ffmpeg` arguments for `edit` on `sources` (one clip, or a join's clips in order), with a
/// join's `track`, written to `output`.
///
/// # Errors
///
/// [`EditError::NoSound`] for a sound extract of a silent clip, and [`EditError::Sources`] when
/// the clips do not match the edit.
pub fn edit_argv(
    edit: &ClipEdit,
    sources: &[EditSource<'_>],
    track: Option<&Path>,
    output: &Path,
) -> Result<Vec<String>, EditError> {
    let mut argv = head();
    if let ClipEdit::Join { clips, .. } = edit {
        if sources.len() != clips.len() || sources.is_empty() {
            return Err(EditError::Sources);
        }
        for source in sources {
            argv.extend([arg("-i"), path(source.path)]);
        }
        if let Some(track) = track {
            argv.extend([arg("-i"), path(track)]);
        }
        argv.extend([
            arg("-filter_complex"),
            join_filter(sources, track.is_some()),
        ]);
        argv.extend(["-map", "[v]", "-map", "[a]"].map(arg));
        encode(&mut argv, true, output);
        return Ok(argv);
    }
    let [source] = sources else {
        return Err(EditError::Sources);
    };
    let sound = source.info.has_audio;
    let keep_sound = || ["-map", "0:v:0", "-map", "0:a:0?"].map(arg);
    match edit {
        ClipEdit::Trim { start_ms, end_ms } => {
            argv.extend([arg("-ss"), seconds(*start_ms), arg("-i"), path(source.path)]);
            argv.extend([arg("-t"), seconds(end_ms.saturating_sub(*start_ms))]);
            argv.extend(keep_sound());
            encode(&mut argv, sound, output);
        }
        ClipEdit::Reframe { frame, fit } => {
            argv.extend([arg("-i"), path(source.path)]);
            match fit {
                Fit::Crop { position } => {
                    argv.extend([arg("-vf"), crop_filter(*frame, *position)]);
                    argv.extend(keep_sound());
                }
                Fit::Pad => {
                    argv.extend([arg("-filter_complex"), pad_filter(*frame)]);
                    argv.extend(["-map", "[v]", "-map", "0:a:0?"].map(arg));
                }
            }
            encode(&mut argv, sound, output);
        }
        ClipEdit::Sound {
            edit: SoundEdit::Extract,
        } => {
            if !sound {
                return Err(EditError::NoSound);
            }
            argv.extend([arg("-i"), path(source.path)]);
            argv.extend(
                [
                    "-map",
                    "0:a:0",
                    "-vn",
                    "-c:a",
                    "libmp3lame",
                    "-b:a",
                    "192k",
                    "-ar",
                    "44100",
                ]
                .map(arg),
            );
            argv.push(path(output));
        }
        ClipEdit::Sound {
            edit: SoundEdit::Remove,
        } => {
            argv.extend([arg("-i"), path(source.path)]);
            argv.extend(["-map", "0:v:0"].map(arg));
            encode(&mut argv, false, output);
        }
        ClipEdit::Speed { factor } => {
            argv.extend([arg("-i"), path(source.path)]);
            let mut filter = format!("[0:v]setpts=PTS/{factor},fps={JOIN_FPS}[v]");
            if sound {
                let _ = write!(filter, ";[0:a]atempo={factor}[a]");
            }
            argv.extend([arg("-filter_complex"), filter, arg("-map"), arg("[v]")]);
            if sound {
                argv.extend(["-map", "[a]"].map(arg));
            }
            encode(&mut argv, sound, output);
        }
        ClipEdit::Grade { grade } => {
            argv.extend([arg("-i"), path(source.path)]);
            argv.extend([arg("-vf"), format!("{},setsar=1", grade_filter(*grade))]);
            argv.extend(keep_sound());
            encode(&mut argv, sound, output);
        }
        ClipEdit::Join { .. } => return Err(EditError::Sources),
    }
    Ok(argv)
}

/// A picture with its flat key colour made transparent and the green spill on its edges taken
/// out, as an RGBA PNG.
#[must_use]
pub fn key_argv(input: &Path, output: &Path) -> Vec<String> {
    let colour = looptake_core::image_tools::KEY_COLOUR.trim_start_matches('#');
    let mut argv = head();
    argv.extend([arg("-i"), path(input)]);
    argv.extend([
        arg("-vf"),
        format!("colorkey=0x{colour}:{KEY_SIMILARITY}:{KEY_BLEND},despill=type=green,format=rgba"),
    ]);
    argv.extend(["-frames:v", "1", "-c:v", "png"].map(arg));
    argv.push(path(output));
    argv
}

/// What [`mark_argv`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkedFile {
    /// H.264 and AAC in an MP4, the sound kept when there is any.
    Video,
    /// One frame, in the format the output's extension names. Alpha is kept.
    Still,
}

/// `input` with the mark (a PNG at `mark`, see [`crate::mark`]) laid over it at `at`.
#[must_use]
pub fn mark_argv(
    input: &Path,
    mark: &Path,
    at: (i32, i32),
    file: MarkedFile,
    output: &Path,
) -> Vec<String> {
    let (x, y) = at;
    let mut argv = head();
    argv.extend([arg("-i"), path(input), arg("-i"), path(mark)]);
    argv.extend([
        arg("-filter_complex"),
        format!("[0:v][1:v]overlay={x}:{y}:format=auto[v]"),
        arg("-map"),
        arg("[v]"),
    ]);
    match file {
        MarkedFile::Video => {
            argv.extend(["-map", "0:a?"].map(arg));
            encode(&mut argv, true, output);
        }
        MarkedFile::Still => {
            argv.extend(["-frames:v", "1", "-update", "1", "-q:v", "2"].map(arg));
            argv.push(path(output));
        }
    }
    argv
}

/// The share of a PNG's pixels that are clear (alpha under a quarter), or `None` when the bytes
/// are not a PNG with an alpha channel or a transparent colour.
#[must_use]
pub fn clear_share(png_bytes: &[u8]) -> Option<f64> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::GrayscaleAlpha => 2,
        _ => return None,
    };
    let pixels = buffer
        .get(..info.line_size * info.height as usize)?
        .chunks_exact(info.line_size)
        .flat_map(|row| {
            row.get(..info.width as usize * channels)
                .unwrap_or_default()
                .chunks_exact(channels)
        });
    let (mut clear, mut total) = (0_u64, 0_u64);
    for pixel in pixels {
        total += 1;
        if pixel.last().is_some_and(|alpha| *alpha < 64) {
            clear += 1;
        }
    }
    // Pixel counts of a real image fit an f64 exactly.
    #[expect(
        clippy::cast_precision_loss,
        reason = "pixel counts are far below 2^52"
    )]
    let share = (total > 0).then_some(clear as f64 / total as f64);
    share
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use looptake_core::clip_tools::{crop, join, speed, trim};

    use super::*;

    fn clip(seconds: u32, width: u32, height: u32, has_audio: bool) -> ClipInfo {
        ClipInfo {
            duration_ms: Some(seconds * 1_000),
            has_audio,
            width: Some(width),
            height: Some(height),
        }
    }

    fn argv(edit: &ClipEdit, info: ClipInfo) -> Vec<String> {
        let input = PathBuf::from("/tmp/in.mp4");
        edit_argv(
            edit,
            &[EditSource::whole(&input, info)],
            None,
            Path::new("/tmp/out.mp4"),
        )
        .expect("an edit")
    }

    fn after<'a>(argv: &'a [String], flag: &str) -> &'a str {
        let at = argv.iter().position(|arg| arg == flag).expect(flag);
        &argv[at + 1]
    }

    #[test]
    fn a_trim_seeks_then_keeps_the_length() {
        let edit = trim(1.25, 4.0, 10).expect("a cut");
        let argv = argv(&edit, clip(10, 1080, 1920, true));
        assert_eq!(after(&argv, "-ss"), "1.250");
        assert_eq!(after(&argv, "-t"), "2.750");
        assert!(argv.iter().position(|a| a == "-ss") < argv.iter().position(|a| a == "-i"));
        assert_eq!(after(&argv, "-c:a"), "aac");
        assert_eq!(argv.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn a_crop_sits_where_asked_and_a_pad_blurs_the_fill() {
        let edit = ClipEdit::Reframe {
            frame: Frame::Vertical,
            fit: crop(0.25).expect("in range"),
        };
        let vf = after(&argv(&edit, clip(5, 1920, 1080, false)), "-vf").to_owned();
        assert!(vf.contains("w='min(iw,ih*9/16)'"), "{vf}");
        assert!(vf.contains("x='(iw-ow)*0.25'"), "{vf}");
        assert!(vf.contains("scale=1080:1920"), "{vf}");
        let pad = ClipEdit::Reframe {
            frame: Frame::Landscape,
            fit: Fit::Pad,
        };
        let silent = argv(&pad, clip(5, 1080, 1920, false));
        assert!(after(&silent, "-filter_complex").contains("boxblur"));
        assert!(silent.contains(&"-an".to_owned()), "no sound to encode");
    }

    #[test]
    fn sound_is_extracted_as_mp3_and_refused_from_a_silent_clip() {
        let extract = ClipEdit::Sound {
            edit: SoundEdit::Extract,
        };
        let out = argv(&extract, clip(5, 1080, 1920, true));
        assert_eq!(after(&out, "-c:a"), "libmp3lame");
        let input = PathBuf::from("/tmp/in.mp4");
        assert_eq!(
            edit_argv(
                &extract,
                &[EditSource::whole(&input, clip(5, 1080, 1920, false))],
                None,
                Path::new("/tmp/out.mp3"),
            ),
            Err(EditError::NoSound)
        );
        let muted = argv(
            &ClipEdit::Sound {
                edit: SoundEdit::Remove,
            },
            clip(5, 1080, 1920, true),
        );
        assert!(muted.contains(&"-an".to_owned()));
    }

    #[test]
    fn speed_retimes_the_picture_and_keeps_the_pitch() {
        let filter = after(
            &argv(&speed(1.5).expect("a speed"), clip(6, 1080, 1920, true)),
            "-filter_complex",
        )
        .to_owned();
        assert!(filter.contains("setpts=PTS/1.5"), "{filter}");
        assert!(filter.contains("atempo=1.5"), "{filter}");
        let silent = after(
            &argv(&speed(0.5).expect("a speed"), clip(6, 1080, 1920, false)),
            "-filter_complex",
        )
        .to_owned();
        assert!(!silent.contains("atempo"), "{silent}");
    }

    #[test]
    fn every_grade_has_a_chain() {
        for grade in Grade::ALL {
            let vf = after(
                &argv(&ClipEdit::Grade { grade }, clip(3, 720, 1280, true)),
                "-vf",
            )
            .to_owned();
            assert!(vf.starts_with(grade_filter(grade)), "{vf}");
        }
    }

    #[test]
    fn a_join_fits_every_clip_to_the_first_and_fills_silence() {
        let edit = join(
            vec![
                "https://a.test/1.mp4".to_owned(),
                "https://a.test/2.mp4".to_owned(),
            ],
            Some("https://a.test/song.mp3".to_owned()),
            false,
        )
        .expect("a join");
        let (one, two, song) = (
            PathBuf::from("/tmp/1.mp4"),
            PathBuf::from("/tmp/2.mp4"),
            PathBuf::from("/tmp/song.mp3"),
        );
        let argv = edit_argv(
            &edit,
            &[
                EditSource::whole(&one, clip(3, 720, 1280, true)),
                EditSource::whole(&two, clip(2, 1920, 1080, false)),
            ],
            Some(&song),
            Path::new("/tmp/out.mp4"),
        )
        .expect("a join");
        assert_eq!(argv.iter().filter(|arg| *arg == "-i").count(), 3);
        let filter = after(&argv, "-filter_complex");
        assert!(filter.contains("[1:v]scale=720:1280"), "{filter}");
        assert!(
            filter.contains("anullsrc=r=48000:cl=stereo,atrim=end=2.000[a1]"),
            "{filter}"
        );
        assert!(filter.contains("concat=n=2:v=1:a=1"), "{filter}");
        assert!(filter.contains("[2:a]aformat"), "{filter}");
        assert!(
            filter.contains(&format!(
                "volume={TRACK_UNDER},afade=t=out:st=4.500:d=0.500"
            )),
            "{filter}"
        );
        assert!(!filter.contains(":v]trim"), "whole clips: {filter}");
        assert_eq!(join_size(&clip(1, 3840, 2160, true)), (1920, 1080));
        assert_eq!(join_size(&clip(1, 721, 1281, true)), (720, 1280));
        assert_eq!(join_size(&ClipInfo::default()), (1080, 1920));
        assert_eq!(
            edit_argv(&edit, &[], None, Path::new("/tmp/out.mp4")),
            Err(EditError::Sources)
        );
    }

    #[test]
    fn a_cut_to_the_beat_plays_each_clip_to_its_cut() {
        let edit = join(
            vec!["https://a.test/1.mp4".to_owned(); 2],
            Some("https://a.test/song.mp3".to_owned()),
            true,
        )
        .expect("a join");
        let (one, two, song) = (
            PathBuf::from("/tmp/1.mp4"),
            PathBuf::from("/tmp/2.mp4"),
            PathBuf::from("/tmp/song.mp3"),
        );
        let argv = edit_argv(
            &edit,
            &[
                EditSource {
                    play_ms: Some(2_250),
                    ..EditSource::whole(&one, clip(3, 1080, 1920, true))
                },
                EditSource {
                    play_ms: Some(1_500),
                    ..EditSource::whole(&two, clip(2, 1080, 1920, false))
                },
            ],
            Some(&song),
            Path::new("/tmp/out.mp4"),
        )
        .expect("a join");
        let filter = after(&argv, "-filter_complex");
        assert!(
            filter.contains("[0:v]trim=end=2.250,setpts=PTS-STARTPTS,scale"),
            "{filter}"
        );
        assert!(
            filter.contains("apad=whole_dur=2.250,atrim=end=2.250[a0]"),
            "{filter}"
        );
        assert!(
            filter.contains("anullsrc=r=48000:cl=stereo,atrim=end=1.500[a1]"),
            "{filter}"
        );
        assert!(filter.contains("afade=t=out:st=3.250:d=0.500"), "{filter}");
    }

    #[test]
    fn the_key_takes_out_the_green() {
        let argv = key_argv(Path::new("/tmp/in.png"), Path::new("/tmp/out.png"));
        assert!(after(&argv, "-vf").starts_with("colorkey=0x00FF00:"));
        assert!(after(&argv, "-vf").ends_with("format=rgba"));
    }

    #[test]
    fn the_mark_lies_over_the_picture_and_a_video_keeps_its_sound() {
        let (input, mark) = (Path::new("/tmp/in.mp4"), Path::new("/tmp/mark.png"));
        let video = mark_argv(
            input,
            mark,
            (700, 1800),
            MarkedFile::Video,
            Path::new("/tmp/out.mp4"),
        );
        assert_eq!(
            after(&video, "-filter_complex"),
            "[0:v][1:v]overlay=700:1800:format=auto[v]"
        );
        assert!(video.windows(2).any(|pair| pair == ["-map", "0:a?"]));
        assert_eq!(after(&video, "-c:a"), "aac");
        let still = mark_argv(
            input,
            mark,
            (1, 2),
            MarkedFile::Still,
            Path::new("/tmp/out.png"),
        );
        assert_eq!(after(&still, "-frames:v"), "1");
        assert!(!still.iter().any(|arg| arg == "0:a?"));
    }

    #[test]
    fn a_clear_share_needs_an_alpha_channel() {
        let encode = |color: png::ColorType, pixels: &[u8], width: u32| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, width, 1);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .and_then(|mut writer| writer.write_image_data(pixels))
                .expect("a png");
            out
        };
        let half = encode(png::ColorType::Rgba, &[0, 0, 0, 0, 9, 9, 9, 255], 2);
        assert_eq!(clear_share(&half), Some(0.5));
        let opaque = encode(png::ColorType::Rgb, &[1, 2, 3], 1);
        assert_eq!(clear_share(&opaque), None);
        assert_eq!(clear_share(b"\xff\xd8\xffjpeg"), None);
    }
}
