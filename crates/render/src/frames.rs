//! The frame of a clip a re-sync animates, picked with ffmpeg filters alone.
//!
//! Two frames a second are sampled, scaled to a short side of [`SAMPLE_SIZE`] and cropped to the
//! face box: the middle three fifths across and the band from 5% to 55% down, where a talking head
//! sits. In that box `blurdetect` measures the blur, and a skin-tone mask (the YCbCr chroma range
//! skin falls in, whatever its shade) averaged by `signalstats` measures how much of it is
//! face-coloured. The pick is the sharpest frame whose face-coloured share is at least
//! [`SKIN_SHARE`] of the largest. No face model runs: a clip with no face-coloured box anywhere
//! gets its sharpest frame.

use std::path::Path;

/// Frames sampled per second of the clip.
pub const SAMPLES_PER_SECOND: u32 = 2;

/// The short side of a sampled frame, in pixels.
pub const SAMPLE_SIZE: u32 = 320;

/// A frame is a candidate when its face-coloured share is at least this part of the largest.
pub const SKIN_SHARE: f64 = 0.85;

/// Below this face-coloured share of the box, no frame counts as showing a face.
pub const MIN_SKIN: f64 = 0.05;

/// One sampled frame: when, how blurred (`blurdetect`, lower is sharper) and what share of the
/// face box is face-coloured, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameScore {
    pub at_ms: u32,
    pub blur: f64,
    pub skin: f64,
}

/// The filters that score each sampled frame. See the module docs.
#[must_use]
pub fn score_filter() -> String {
    format!(
        "fps={SAMPLES_PER_SECOND},\
         scale=w='if(gt(iw,ih),-2,{SAMPLE_SIZE})':h='if(gt(iw,ih),{SAMPLE_SIZE},-2)',\
         crop=iw*0.6:ih*0.5:iw*0.2:ih*0.05,blurdetect,format=yuv444p,\
         geq=lum='if(between(cb(X,Y),85,125)*between(cr(X,Y),135,165),255,0)':cb=128:cr=128,\
         signalstats,metadata=mode=print"
    )
}

/// `ffmpeg` arguments that print a [`FrameScore`] for each sampled frame of `input`.
#[must_use]
pub fn score_argv(input: &Path) -> Vec<String> {
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-nostats", "-i"]
        .map(String::from)
        .to_vec();
    argv.push(input.to_string_lossy().into_owned());
    argv.extend(["-an".to_owned(), "-vf".to_owned(), score_filter()]);
    argv.extend(["-f", "null", "-"].map(String::from));
    argv
}

/// The scores `metadata=mode=print` logged, one per frame. A blur that is not a number (a flat
/// frame) reads as the worst.
#[must_use]
pub fn parse_scores(stderr: &str) -> Vec<FrameScore> {
    let value = |line: &str, key: &str| -> Option<f64> {
        let rest = line.split(key).nth(1)?;
        rest.split_whitespace().next()?.parse().ok()
    };
    let mut scores: Vec<FrameScore> = Vec::new();
    for line in stderr.lines() {
        if let Some(at) = value(line, "pts_time:") {
            // Seconds of a clip under two minutes: far inside `u32` milliseconds.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let at_ms = (at.max(0.0) * 1_000.0).round() as u32;
            scores.push(FrameScore {
                at_ms,
                blur: f64::INFINITY,
                skin: 0.0,
            });
        } else if let Some(last) = scores.last_mut() {
            if let Some(blur) = value(line, "lavfi.blur=") {
                last.blur = if blur.is_finite() {
                    blur
                } else {
                    f64::INFINITY
                };
            } else if let Some(average) = value(line, "lavfi.signalstats.YAVG=") {
                last.skin = (average / 255.0).clamp(0.0, 1.0);
            }
        }
    }
    scores
}

/// The time of the frame to animate: the sharpest of those with the most face-coloured box, or
/// the sharpest of all when none shows a face. The earlier frame wins a tie. `None` with no
/// frames.
#[must_use]
pub fn pick(scores: &[FrameScore]) -> Option<u32> {
    let most = scores.iter().map(|score| score.skin).fold(0.0, f64::max);
    let floor = if most >= MIN_SKIN {
        most * SKIN_SHARE
    } else {
        0.0
    };
    scores
        .iter()
        .filter(|score| score.skin >= floor)
        .min_by(|a, b| a.blur.total_cmp(&b.blur).then(a.at_ms.cmp(&b.at_ms)))
        .map(|score| score.at_ms)
}

/// `ffmpeg` arguments that write the frame at `at_ms` of `input` to `output`, a JPEG at high
/// quality.
#[must_use]
pub fn still_argv(input: &Path, at_ms: u32, output: &Path) -> Vec<String> {
    let mut argv: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-ss"]
        .map(String::from)
        .to_vec();
    argv.push(format!("{}.{:03}", at_ms / 1_000, at_ms % 1_000));
    argv.extend(["-i".to_owned(), input.to_string_lossy().into_owned()]);
    argv.extend(["-frames:v", "1", "-q:v", "2"].map(String::from));
    argv.push(output.to_string_lossy().into_owned());
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = "\
[Parsed_metadata_8 @ 0x9c] frame:0    pts:0       pts_time:0
[Parsed_metadata_8 @ 0x9c] lavfi.blur=6.834496
[Parsed_metadata_8 @ 0x9c] lavfi.signalstats.YMIN=0
[Parsed_metadata_8 @ 0x9c] lavfi.signalstats.YAVG=102
[Parsed_metadata_8 @ 0x9c] frame:1    pts:1       pts_time:0.5
[Parsed_metadata_8 @ 0x9c] lavfi.blur=6.1
[Parsed_metadata_8 @ 0x9c] lavfi.signalstats.YAVG=96.9
[Parsed_metadata_8 @ 0x9c] frame:2    pts:2       pts_time:1
[Parsed_metadata_8 @ 0x9c] lavfi.blur=4.2
[Parsed_metadata_8 @ 0x9c] lavfi.signalstats.YAVG=51
[Parsed_metadata_8 @ 0x9c] frame:3    pts:3       pts_time:1.5
[Parsed_metadata_8 @ 0x9c] lavfi.blur=nan
[Parsed_metadata_8 @ 0x9c] lavfi.signalstats.YAVG=0
";

    #[test]
    fn each_printed_frame_is_scored() {
        let scores = parse_scores(PRINTED);
        assert_eq!(scores.len(), 4);
        assert_eq!(scores[1].at_ms, 500);
        assert!((scores[0].skin - 0.4).abs() < 1e-9);
        assert!((scores[1].blur - 6.1).abs() < 1e-9);
        assert!(
            scores[3].blur.is_infinite(),
            "a flat frame reads as the worst"
        );
        assert!(parse_scores("Duration: 00:00:08.00\n").is_empty());
    }

    #[test]
    fn the_pick_is_the_sharpest_frame_with_the_most_face() {
        let scores = parse_scores(PRINTED);
        // 0.5 s has 95% of the most face and is sharper than 0 s; 1 s is sharper still but shows
        // half the face.
        assert_eq!(pick(&scores), Some(500));
        let faceless: Vec<FrameScore> = scores
            .iter()
            .map(|score| FrameScore {
                skin: 0.01,
                ..*score
            })
            .collect();
        assert_eq!(pick(&faceless), Some(1_000), "no face: the sharpest");
        let tie = [
            FrameScore {
                at_ms: 900,
                blur: 5.0,
                skin: 0.5,
            },
            FrameScore {
                at_ms: 300,
                blur: 5.0,
                skin: 0.5,
            },
        ];
        assert_eq!(pick(&tie), Some(300), "the earlier frame");
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn the_still_is_one_high_quality_frame_at_the_time() {
        let argv = still_argv(Path::new("in.mp4"), 2_500, Path::new("frame.jpg"));
        assert_eq!(
            argv.join(" "),
            "-hide_banner -nostdin -y -ss 2.500 -i in.mp4 -frames:v 1 -q:v 2 frame.jpg"
        );
        let score = score_argv(Path::new("in.mp4")).join(" ");
        assert!(
            score.contains("fps=2,") && score.contains("blurdetect"),
            "{score}"
        );
        assert!(score.ends_with("metadata=mode=print -f null -"), "{score}");
    }
}
