//! New speech over an old clip: the `ffmpeg` commands voice change and dubbing run.
//!
//! Every spoken segment is decoded to a WAV, so its length is read from the file rather than an
//! MP3 estimate; fitted to the time the original speaker took, with the tempo held within
//! [`MIN_TEMPO`] to [`MAX_TEMPO`]; laid on one track at its start; and muxed over the clip. A dub
//! keeps the original under the new voice at [`BED_DB`], so music and ambience stay.
//!
//! The argv builders and the fit plan are pure, so tests check them without running `ffmpeg`.

use std::fmt::Write as _;
use std::path::Path;

use looptake_core::deck::CaptionStyle;
use looptake_core::speech::WordTiming;

use crate::captions::CaptionScript;
use crate::loudness;

/// The slowest a segment is played, so a short line fills more of its slot.
pub const MIN_TEMPO: f64 = 0.85;
/// The fastest a segment is played, so a long line fits its slot.
pub const MAX_TEMPO: f64 = 1.25;
/// The original track's level under a dub, in dB.
pub const BED_DB: f64 = -18.0;
/// The sample rate every decoded segment is written at.
pub const SPEECH_RATE: u32 = 24_000;

/// How one segment is fitted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The tempo to play the new speech at: above 1 is faster.
    pub tempo: f64,
    /// Milliseconds the fitted segment lasts: padded with silence or trimmed to this.
    pub out_ms: u32,
}

/// Fit `spoken_ms` of new speech to a segment the original said in `span_ms`, with `room_ms`
/// before the next segment starts (at least `span_ms`).
///
/// The tempo aims at the span and stays within [`MIN_TEMPO`] and [`MAX_TEMPO`]. Speech that
/// would still overrun the span may run on into the silence after it; only speech that overruns
/// the room even at [`MAX_TEMPO`] is trimmed.
#[must_use]
pub fn fit(spoken_ms: u32, span_ms: u32, room_ms: u32) -> Fit {
    let span = span_ms.max(1);
    let room = room_ms.max(span);
    let tempo = (f64::from(spoken_ms) / f64::from(span)).clamp(MIN_TEMPO, MAX_TEMPO);
    let played = f64::from(spoken_ms) / tempo;
    let out = played.ceil().max(f64::from(span)).min(f64::from(room));
    // `out` lies between `span` and `room`, both `u32`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let out_ms = out as u32;
    Fit { tempo, out_ms }
}

fn seconds(ms: u32) -> String {
    format!("{}.{:03}", ms / 1_000, ms % 1_000)
}

fn path(value: &Path) -> String {
    value.to_string_lossy().into_owned()
}

fn head() -> Vec<String> {
    ["-hide_banner", "-nostdin", "-y"]
        .map(String::from)
        .to_vec()
}

/// Any audio to a mono 16-bit WAV at [`SPEECH_RATE`]. `pcm_rate` reads the input as headerless
/// 16-bit little-endian mono at that rate, which is what a speech model's `pcm` format is.
#[must_use]
pub fn decode_argv(input: &Path, pcm_rate: Option<u32>, output: &Path) -> Vec<String> {
    let mut argv = head();
    if let Some(rate) = pcm_rate {
        argv.extend(["-f", "s16le", "-ar"].map(String::from));
        argv.push(rate.to_string());
        argv.extend(["-ac", "1"].map(String::from));
    }
    argv.extend(["-i".to_owned(), path(input)]);
    argv.extend(["-vn", "-map_metadata", "-1", "-ac", "1", "-ar"].map(String::from));
    argv.push(SPEECH_RATE.to_string());
    argv.extend(["-c:a", "pcm_s16le", "-fflags", "+bitexact"].map(String::from));
    argv.push(path(output));
    argv
}

/// `[start, end)` of the input's sound as a mono WAV: the clean slice a voice is cloned from.
#[must_use]
pub fn slice_argv(input: &Path, start_ms: u32, end_ms: u32, output: &Path) -> Vec<String> {
    let mut argv = head();
    argv.extend([
        "-ss".to_owned(),
        seconds(start_ms),
        "-i".to_owned(),
        path(input),
    ]);
    argv.extend([
        "-t".to_owned(),
        seconds(end_ms.saturating_sub(start_ms).max(1)),
    ]);
    argv.extend(["-vn", "-ac", "1", "-ar"].map(String::from));
    argv.push(SPEECH_RATE.to_string());
    argv.extend(["-c:a", "pcm_s16le"].map(String::from));
    argv.push(path(output));
    argv
}

/// A decoded segment at `fit.tempo`, then padded or trimmed to `fit.out_ms`.
#[must_use]
pub fn fit_argv(input: &Path, plan: Fit, output: &Path) -> Vec<String> {
    let mut argv = head();
    argv.extend(["-i".to_owned(), path(input)]);
    argv.extend([
        "-af".to_owned(),
        format!("atempo={:.4},apad", plan.tempo),
        "-t".to_owned(),
        seconds(plan.out_ms),
    ]);
    argv.extend(["-ac", "1", "-ar"].map(String::from));
    argv.push(SPEECH_RATE.to_string());
    argv.extend(["-c:a", "pcm_s16le"].map(String::from));
    argv.push(path(output));
    argv
}

/// One track `duration_ms` long: each piece delayed to its start and mixed, over `bed` (the
/// original sound) at `bed_db` when there is one. Written as a 48 kHz stereo WAV.
///
/// The new voice is levelled to [`loudness::DIALOG`] as one bus, not piece by piece, so short
/// lines and long ones end at the same loudness. The track is the finished output (stored as the
/// take and muxed over the clip as is), so it ends in the one [`loudness::CEILING`].
#[must_use]
pub fn lay_argv(
    pieces: &[(&Path, u32)],
    duration_ms: u32,
    bed: Option<(&Path, f64)>,
    output: &Path,
) -> Vec<String> {
    let mut argv = head();
    // A silent base fixes the length even when no piece reaches the end.
    argv.extend(["-f", "lavfi", "-t"].map(String::from));
    argv.push(seconds(duration_ms));
    argv.extend(["-i", "anullsrc=r=48000:cl=stereo"].map(String::from));
    for (piece, _) in pieces {
        argv.extend(["-i".to_owned(), path(piece)]);
    }
    if let Some((bed, _)) = bed {
        argv.extend(["-i".to_owned(), path(bed)]);
    }
    let mut filter = String::new();
    let mut voice = vec!["[0:a]".to_owned()];
    for (index, (_, start_ms)) in pieces.iter().enumerate() {
        let input = index + 1;
        let _ = write!(
            filter,
            "[{input}:a]aresample=48000,aformat=channel_layouts=stereo,adelay={start_ms}:all=1[p{input}];"
        );
        voice.push(format!("[p{input}]"));
    }
    let _ = write!(
        filter,
        "{}amix=inputs={}:duration=first:normalize=0,{}",
        voice.concat(),
        voice.len(),
        loudness::DIALOG
    );
    if let Some((_, db)) = bed {
        let input = pieces.len() + 1;
        let _ = write!(
            filter,
            "[voice];[{input}:a]aresample=48000,aformat=channel_layouts=stereo,volume={db:.1}dB[bed];\
             [voice][bed]amix=inputs=2:duration=first:normalize=0"
        );
    }
    let _ = write!(filter, ",{}[a]", loudness::CEILING);
    argv.extend(["-filter_complex".to_owned(), filter]);
    argv.extend(["-map", "[a]", "-t"].map(String::from));
    argv.push(seconds(duration_ms));
    argv.extend(["-ar", "48000", "-ac", "2", "-c:a", "pcm_s16le"].map(String::from));
    argv.push(path(output));
    argv
}

/// A track as a 128 kbps MP3: what an audio take is stored as.
#[must_use]
pub fn mp3_argv(input: &Path, output: &Path) -> Vec<String> {
    let mut argv = head();
    argv.extend(["-i".to_owned(), path(input)]);
    argv.extend(["-vn", "-c:a", "libmp3lame", "-b:a", "128k"].map(String::from));
    argv.push(path(output));
    argv
}

/// `video` with its sound replaced by `audio`. The picture is copied as is, unless subtitles are
/// burned, which re-encodes it.
#[must_use]
pub fn mux_argv(
    video: &Path,
    audio: &Path,
    subtitles: Option<&Path>,
    fonts_dir: Option<&Path>,
    output: &Path,
) -> Vec<String> {
    let mut argv = head();
    argv.extend(["-i".to_owned(), path(video), "-i".to_owned(), path(audio)]);
    argv.extend(["-map", "0:v:0", "-map", "1:a:0"].map(String::from));
    if let Some(subtitles) = subtitles {
        let mut filter = format!("subtitles={}", crate::clip::filter_path(subtitles));
        if let Some(fonts) = fonts_dir {
            let _ = write!(filter, ":fontsdir={}", crate::clip::filter_path(fonts));
        }
        argv.extend(["-vf".to_owned(), filter]);
        argv.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "21"].map(String::from));
        argv.extend(["-pix_fmt", "yuv420p"].map(String::from));
    } else {
        argv.extend(["-c:v", "copy"].map(String::from));
    }
    argv.extend(
        [
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-shortest",
            "-movflags",
            "+faststart",
        ]
        .map(String::from),
    );
    argv.push(path(output));
    argv
}

/// Milliseconds of sound in a 16-bit PCM WAV, read from its `fmt ` and `data` chunks.
#[must_use]
pub fn wav_ms(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut byte_rate: Option<u32> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?);
        let body = at + 8;
        if id == b"fmt " && body + 12 <= bytes.len() {
            byte_rate = Some(u32::from_le_bytes(
                bytes[body + 8..body + 12].try_into().ok()?,
            ));
        }
        if id == b"data" {
            // ffmpeg writing to a pipe leaves the size unset; the file's length is the truth.
            let available = u32::try_from(bytes.len() - body).unwrap_or(u32::MAX);
            let size = if size == 0 || size == u32::MAX {
                available
            } else {
                size.min(available)
            };
            let rate = byte_rate.filter(|rate| *rate > 0)?;
            return u32::try_from(u64::from(size) * 1_000 / u64::from(rate)).ok();
        }
        at = body + usize::try_from(size).ok()? + usize::try_from(size % 2).ok()?;
    }
    None
}

/// One subtitle cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
}

/// Subtitle cues from timed words, split into short lines by the caption renderer's own rules
/// ([`CaptionScript`] with block cues). Lines of one cue are joined by a newline.
#[must_use]
pub fn cues_from_words(words: Vec<WordTiming>) -> Vec<Cue> {
    let Ok(script) = CaptionScript::new(words) else {
        return Vec::new();
    };
    script
        .cues(CaptionStyle::Block)
        .into_iter()
        .map(|cue| Cue {
            start_ms: cue.start_ms,
            end_ms: cue.end_ms,
            text: cue
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        })
        .collect()
}

/// An ASS subtitle file for a `width` x `height` clip: white bold text with a dark outline,
/// centred near the bottom, in the caption font. Sized to the frame, so it reads the same on a
/// vertical and a wide clip.
#[must_use]
pub fn subtitles_ass(cues: &[Cue], width: u32, height: u32) -> Option<String> {
    if cues.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let short = width.min(height);
    let size = (short * 6 / 100).max(16);
    let outline = (size / 14).max(2);
    let margin = height * 8 / 100;
    let side = width * 6 / 100;
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {width}\nPlayResY: {height}\nWrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Sub,{font},{size},&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,1,0,0,0,100,100,0,0,1,{outline},0,2,{side},{side},{margin},1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        font = crate::clip::font_name(looptake_core::deck::FontFamily::Body),
    );
    for cue in cues {
        let text = cue
            .text
            .replace('\\', "\\\\")
            .replace('{', "(")
            .replace('}', ")")
            .replace('\n', "\\N");
        let _ = writeln!(
            out,
            "Dialogue: 0,{},{},Sub,,0,0,0,,{}",
            crate::clip::ass_time(cue.start_ms),
            crate::clip::ass_time(cue.end_ms.max(cue.start_ms + 1)),
            text.trim()
        );
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_short_line_slows_and_pads_and_a_long_one_speeds_up() {
        // Half a second short of a two-second span: slowed to 0.85, then padded to the span.
        let short = fit(1_500, 2_000, 2_400);
        assert!((short.tempo - MIN_TEMPO).abs() < 1e-9);
        assert_eq!(short.out_ms, 2_000);
        // Ten percent long: sped up just enough.
        let close = fit(2_200, 2_000, 2_000);
        assert!((close.tempo - 1.1).abs() < 1e-9);
        assert_eq!(close.out_ms, 2_000);
        // Far too long: capped at 1.25, runs into the gap, then trimmed at the next segment.
        let long = fit(4_000, 2_000, 2_800);
        assert!((long.tempo - MAX_TEMPO).abs() < 1e-9);
        assert_eq!(
            long.out_ms, 2_800,
            "3200 ms at 1.25 does not fit 2800 of room"
        );
        let roomy = fit(3_000, 2_000, 5_000);
        assert_eq!(roomy.out_ms, 2_400, "3000 ms at 1.25 runs on into the gap");
    }

    #[test]
    fn a_wav_length_comes_from_its_chunks() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&24_000_u32.to_le_bytes());
        wav.extend_from_slice(&48_000_u32.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&4_u32.to_le_bytes());
        wav.extend_from_slice(b"INFO");
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&72_000_u32.to_le_bytes());
        wav.resize(wav.len() + 72_000, 0);
        assert_eq!(wav_ms(&wav), Some(1_500));
        assert_eq!(wav_ms(b"ID3not a wav"), None);
    }

    #[test]
    fn the_track_delays_each_piece_and_ducks_the_original() {
        let a = PathBuf::from("/tmp/a.wav");
        let b = PathBuf::from("/tmp/b.wav");
        let argv = lay_argv(
            &[(a.as_path(), 0), (b.as_path(), 2_500)],
            8_000,
            Some((Path::new("/tmp/source.mp4"), BED_DB)),
            Path::new("/tmp/track.wav"),
        );
        let filter = argv
            .iter()
            .skip_while(|arg| *arg != "-filter_complex")
            .nth(1)
            .expect("a filter");
        assert!(
            filter.contains(
                "[2:a]aresample=48000,aformat=channel_layouts=stereo,adelay=2500:all=1[p2]"
            )
        );
        assert!(filter.contains("volume=-18.0dB[bed]"), "{filter}");
        assert!(
            filter.ends_with(
                "[0:a][p1][p2]amix=inputs=3:duration=first:normalize=0,\
                 loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000[voice];\
                 [3:a]aresample=48000,aformat=channel_layouts=stereo,volume=-18.0dB[bed];\
                 [voice][bed]amix=inputs=2:duration=first:normalize=0,\
                 alimiter=limit=0.891:level=false[a]"
            ),
            "the voice is levelled as one bus, the bed is not, and one limiter ends the track: \
             {filter}"
        );
        assert!(argv.windows(2).any(|w| w[0] == "-t" && w[1] == "8.000"));
        let quiet = lay_argv(&[(a.as_path(), 0)], 1_000, None, Path::new("/tmp/t.wav"));
        assert!(!quiet.iter().any(|arg| arg.contains("[bed]")));
        assert!(quiet.iter().any(|arg| arg
            == "[1:a]aresample=48000,aformat=channel_layouts=stereo,adelay=0:all=1[p1];\
                [0:a][p1]amix=inputs=2:duration=first:normalize=0,\
                loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000,\
                alimiter=limit=0.891:level=false[a]"));
    }

    #[test]
    fn a_fit_changes_tempo_then_pads_to_the_slot() {
        let argv = fit_argv(
            Path::new("/tmp/in.wav"),
            Fit {
                tempo: 1.1,
                out_ms: 2_000,
            },
            Path::new("/tmp/out.wav"),
        );
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "-af" && w[1] == "atempo=1.1000,apad")
        );
        assert!(argv.windows(2).any(|w| w[0] == "-t" && w[1] == "2.000"));
    }

    #[test]
    fn pcm_is_read_raw_and_everything_decodes_to_mono_wav() {
        let argv = decode_argv(
            Path::new("/tmp/a.pcm"),
            Some(24_000),
            Path::new("/tmp/a.wav"),
        );
        let input = argv.iter().position(|arg| arg == "-i").expect("-i");
        assert_eq!(
            argv[input - 6..input],
            ["-f", "s16le", "-ar", "24000", "-ac", "1"]
        );
        assert!(argv.ends_with(&["/tmp/a.wav".to_owned()]));
        let mp3 = decode_argv(Path::new("/tmp/a.mp3"), None, Path::new("/tmp/a.wav"));
        assert!(!mp3.iter().any(|arg| arg == "s16le"));
    }

    #[test]
    fn a_mux_copies_the_picture_unless_subtitles_are_burned() {
        let plain = mux_argv(
            Path::new("/tmp/v.mp4"),
            Path::new("/tmp/t.wav"),
            None,
            None,
            Path::new("/tmp/o.mp4"),
        );
        assert!(plain.windows(2).any(|w| w[0] == "-c:v" && w[1] == "copy"));
        let burned = mux_argv(
            Path::new("/tmp/v.mp4"),
            Path::new("/tmp/t.wav"),
            Some(Path::new("/tmp/s.ass")),
            Some(Path::new("/tmp/fonts")),
            Path::new("/tmp/o.mp4"),
        );
        assert!(
            burned
                .iter()
                .any(|arg| arg == "subtitles='/tmp/s.ass':fontsdir='/tmp/fonts'")
        );
        assert!(
            burned
                .windows(2)
                .any(|w| w[0] == "-c:v" && w[1] == "libx264")
        );
    }

    #[test]
    fn subtitles_are_sized_to_the_frame_and_escaped() {
        let cues = [Cue {
            start_ms: 1_200,
            end_ms: 2_500,
            text: "Hola {mundo}".to_owned(),
        }];
        let wide = subtitles_ass(&cues, 1920, 1080).expect("a file");
        assert!(wide.contains("PlayResX: 1920\nPlayResY: 1080"));
        assert!(wide.contains("Dialogue: 0,0:00:01.20,0:00:02.50,Sub,,0,0,0,,Hola (mundo)"));
        assert!(subtitles_ass(&[], 1920, 1080).is_none());
        let two = subtitles_ass(
            &[Cue {
                start_ms: 0,
                end_ms: 900,
                text: "una\ndos".to_owned(),
            }],
            1080,
            1920,
        )
        .expect("a file");
        assert!(two.contains(",,una\\Ndos\n"), "{two}");
    }

    #[test]
    fn words_become_block_cues() {
        let words = vec![
            WordTiming::new("Hola", 0, 400),
            WordTiming::new("a", 450, 500),
            WordTiming::new("todos.", 550, 1_000),
        ];
        let cues = cues_from_words(words);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 0);
        assert!(cues[0].text.contains("Hola"));
        assert!(cues_from_words(Vec::new()).is_empty());
    }
}
