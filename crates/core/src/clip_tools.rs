//! The Lab's clip tools: edits that run only `ffmpeg` on our own workers. They call no model, so
//! they cost nothing and are rate limited per team instead.
//!
//! A [`ClipEdit`] is what one run asks for, checked here so the API, the worker and the render
//! crate read one shape. `looptake_render::clip_tools` turns it into an `ffmpeg` command.

/// The longest source a clip tool works on, in seconds. For a join, the clips together.
pub const MAX_CLIP_TOOL_SECONDS: u32 = 300;

/// What a clip tool item names as its model: no catalog model runs.
pub const CLIP_TOOL_MODEL: &str = "looptake/ffmpeg";

/// The shortest cut a trim makes, in milliseconds.
pub const MIN_TRIM_MS: u32 = 500;

/// The slowest and fastest a speed change plays.
pub const SPEED_RANGE: std::ops::RangeInclusive<f64> = 0.5..=2.0;

/// How many clips a join takes.
pub const JOIN_CLIPS: std::ops::RangeInclusive<usize> = 2..=10;

/// A frame a reframe makes, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Frame {
    #[serde(rename = "9:16")]
    Vertical,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "4:5")]
    Portrait,
    #[serde(rename = "16:9")]
    Landscape,
}

impl Frame {
    pub const ALL: [Self; 4] = [
        Self::Vertical,
        Self::Square,
        Self::Portrait,
        Self::Landscape,
    ];

    /// The wire string, a ratio.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vertical => "9:16",
            Self::Square => "1:1",
            Self::Portrait => "4:5",
            Self::Landscape => "16:9",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|frame| frame.as_str() == value)
    }

    /// The output size in pixels, width then height.
    #[must_use]
    pub const fn size(self) -> (u32, u32) {
        match self {
            Self::Vertical => (1080, 1920),
            Self::Square => (1080, 1080),
            Self::Portrait => (1080, 1350),
            Self::Landscape => (1920, 1080),
        }
    }
}

/// How a reframe fills its frame.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "fit", rename_all = "lowercase")]
pub enum Fit {
    /// Cut the frame out of the source. `position` is where across the source it sits: 0 the left
    /// edge, 1 the right.
    Crop { position: f64 },
    /// The whole source, centred over a blurred copy of itself.
    Pad,
}

/// What a sound edit does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoundEdit {
    /// The sound alone, as an MP3.
    Extract,
    /// The clip with no sound.
    Remove,
}

impl SoundEdit {
    pub const ALL: [Self; 2] = [Self::Extract, Self::Remove];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Extract => "extract",
            Self::Remove => "remove",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|edit| edit.as_str() == value)
    }
}

/// A colour preset. `looptake_render::clip_tools::grade_filter` holds each one's filter chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Warm,
    Cool,
    Mono,
    Noir,
    Faded,
    Contrast,
    Vivid,
    Vhs,
    /// Film grain, a little softness, lifted blacks and a warm cast: takes the clean, plastic
    /// sheen off a generated clip.
    Film,
}

impl Grade {
    pub const ALL: [Self; 9] = [
        Self::Warm,
        Self::Cool,
        Self::Mono,
        Self::Noir,
        Self::Faded,
        Self::Contrast,
        Self::Vivid,
        Self::Vhs,
        Self::Film,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warm => "warm",
            Self::Cool => "cool",
            Self::Mono => "mono",
            Self::Noir => "noir",
            Self::Faded => "faded",
            Self::Contrast => "contrast",
            Self::Vivid => "vivid",
            Self::Vhs => "vhs",
            Self::Film => "film",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|grade| grade.as_str() == value)
    }
}

/// One clip tool run: what it does to its source. A join's clips and track are URLs, fetched by
/// the worker in this order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "tool", rename_all = "lowercase")]
pub enum ClipEdit {
    Trim {
        start_ms: u32,
        end_ms: u32,
    },
    Reframe {
        frame: Frame,
        #[serde(flatten)]
        fit: Fit,
    },
    Sound {
        edit: SoundEdit,
    },
    /// Played `factor` times as fast, the sound at its own pitch.
    Speed {
        factor: f64,
    },
    Grade {
        grade: Grade,
    },
    /// Clips played in order with `track` under them. With `on_beat`, each clip ends on the
    /// last beat of the track it reaches, so every cut lands on the music.
    Join {
        clips: Vec<String>,
        track: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        on_beat: bool,
    },
}

/// Seconds as a person writes them: `1.25 s`, `4 s`.
fn said(ms: u32) -> String {
    let text = format!("{}.{:03}", ms / 1_000, ms % 1_000);
    format!("{} s", text.trim_end_matches('0').trim_end_matches('.'))
}

impl ClipEdit {
    /// What the edit does, in a line: the run's prompt, and the name its output takes in the
    /// asset library.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Trim { start_ms, end_ms } => {
                format!("Trim from {} to {}.", said(*start_ms), said(*end_ms))
            }
            Self::Reframe {
                frame,
                fit: Fit::Crop { .. },
            } => format!("Reframe to {}, cropped.", frame.as_str()),
            Self::Reframe {
                frame,
                fit: Fit::Pad,
            } => format!("Reframe to {} over a blurred fill.", frame.as_str()),
            Self::Sound {
                edit: SoundEdit::Extract,
            } => "Extract the sound.".to_owned(),
            Self::Sound {
                edit: SoundEdit::Remove,
            } => "Remove the sound.".to_owned(),
            Self::Speed { factor } => format!("Play at {factor}x."),
            Self::Grade { grade } => format!("Colour look: {}.", grade.as_str()),
            Self::Join {
                clips, track: None, ..
            } => format!("Join {} clips.", clips.len()),
            Self::Join {
                clips,
                track: Some(_),
                on_beat: false,
            } => format!("Join {} clips over a track.", clips.len()),
            Self::Join {
                clips,
                track: Some(_),
                on_beat: true,
            } => format!("Join {} clips cut to the beat of a track.", clips.len()),
        }
    }

    /// Whether the output is a recording rather than a clip.
    #[must_use]
    pub const fn makes_audio(&self) -> bool {
        matches!(
            self,
            Self::Sound {
                edit: SoundEdit::Extract
            }
        )
    }
}

/// Why a clip edit's fields do not make an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClipEditError {
    #[error("the cut must start at 0 or later and end after it starts, within the source")]
    Cut,
    #[error("the cut is shorter than half a second")]
    ShortCut,
    #[error("the crop position must be from 0 to 1")]
    Position,
    #[error("the speed must be from 0.5 to 2")]
    Speed,
    #[error("a join takes 2 to 10 clips")]
    Clips,
    #[error("a cut to the beat needs a track")]
    BeatTrack,
}

/// Milliseconds of a time in seconds, `None` when it is not a finite time from 0.
fn ms_of(seconds: f64) -> Option<u32> {
    (seconds.is_finite() && seconds >= 0.0 && seconds <= f64::from(u32::MAX) / 1_000.0).then(|| {
        // In range by the check above.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked to be a non-negative u32 count of milliseconds"
        )]
        let ms = (seconds * 1_000.0).round() as u32;
        ms
    })
}

/// A trim of `[start, end)` seconds of a source `source_seconds` long.
///
/// # Errors
///
/// [`ClipEditError::Cut`] for a cut outside the source or ending before it starts, and
/// [`ClipEditError::ShortCut`] for one under [`MIN_TRIM_MS`].
pub fn trim(start: f64, end: f64, source_seconds: u32) -> Result<ClipEdit, ClipEditError> {
    let (Some(start_ms), Some(end_ms)) = (ms_of(start), ms_of(end)) else {
        return Err(ClipEditError::Cut);
    };
    if end_ms <= start_ms || end_ms > source_seconds.saturating_mul(1_000) {
        return Err(ClipEditError::Cut);
    }
    if end_ms - start_ms < MIN_TRIM_MS {
        return Err(ClipEditError::ShortCut);
    }
    Ok(ClipEdit::Trim { start_ms, end_ms })
}

/// A crop at `position` across the source.
///
/// # Errors
///
/// [`ClipEditError::Position`] outside 0 to 1.
pub fn crop(position: f64) -> Result<Fit, ClipEditError> {
    if (0.0..=1.0).contains(&position) {
        Ok(Fit::Crop {
            position: (position * 1_000.0).round() / 1_000.0,
        })
    } else {
        Err(ClipEditError::Position)
    }
}

/// A speed change, to two decimals.
///
/// # Errors
///
/// [`ClipEditError::Speed`] outside [`SPEED_RANGE`].
pub fn speed(factor: f64) -> Result<ClipEdit, ClipEditError> {
    let factor = (factor * 100.0).round() / 100.0;
    if SPEED_RANGE.contains(&factor) {
        Ok(ClipEdit::Speed { factor })
    } else {
        Err(ClipEditError::Speed)
    }
}

/// A join of `clips` in order, with `track` mixed under them, each clip ended on a beat of the
/// track when `on_beat`.
///
/// # Errors
///
/// [`ClipEditError::Clips`] for fewer than 2 or more than 10 clips, and
/// [`ClipEditError::BeatTrack`] for a cut to the beat with no track.
pub fn join(
    clips: Vec<String>,
    track: Option<String>,
    on_beat: bool,
) -> Result<ClipEdit, ClipEditError> {
    if !JOIN_CLIPS.contains(&clips.len()) {
        return Err(ClipEditError::Clips);
    }
    if on_beat && track.is_none() {
        return Err(ClipEditError::BeatTrack);
    }
    Ok(ClipEdit::Join {
        clips,
        track,
        on_beat,
    })
}

/// Seconds a speed change makes of `seconds` of source, rounded up.
#[must_use]
pub fn sped_seconds(seconds: u32, factor: f64) -> u32 {
    if factor <= 0.0 {
        return seconds;
    }
    let out = (f64::from(seconds) / factor).ceil();
    // A source of at most u32::MAX seconds at 0.5x is still a finite, non-negative number.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to u32 below"
    )]
    let out = out.clamp(0.0, f64::from(u32::MAX)) as u32;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_strings_round_trip() {
        for frame in Frame::ALL {
            assert_eq!(Frame::parse(frame.as_str()), Some(frame));
            assert_eq!(
                serde_json::to_string(&frame).expect("serialise"),
                format!("\"{}\"", frame.as_str())
            );
        }
        for grade in Grade::ALL {
            assert_eq!(Grade::parse(grade.as_str()), Some(grade));
            assert_eq!(
                serde_json::to_string(&grade).expect("serialise"),
                format!("\"{}\"", grade.as_str())
            );
        }
        for edit in SoundEdit::ALL {
            assert_eq!(SoundEdit::parse(edit.as_str()), Some(edit));
        }
        assert!(Frame::parse("4:3").is_none() && Grade::parse("sepia").is_none());
        assert_eq!(Frame::Portrait.size(), (1080, 1350));
    }

    #[test]
    fn an_edit_is_stored_as_a_tagged_object_and_read_back() {
        let edit = ClipEdit::Reframe {
            frame: Frame::Square,
            fit: crop(0.25).expect("in range"),
        };
        let stored = serde_json::to_value(&edit).expect("serialise");
        assert_eq!(
            stored,
            serde_json::json!({ "tool": "reframe", "frame": "1:1", "fit": "crop", "position": 0.25 })
        );
        assert_eq!(
            serde_json::from_value::<ClipEdit>(stored).expect("read"),
            edit
        );
        let pad = serde_json::to_value(ClipEdit::Reframe {
            frame: Frame::Vertical,
            fit: Fit::Pad,
        })
        .expect("serialise");
        assert_eq!(
            pad,
            serde_json::json!({ "tool": "reframe", "frame": "9:16", "fit": "pad" })
        );
        let sound = ClipEdit::Sound {
            edit: SoundEdit::Extract,
        };
        assert!(sound.makes_audio());
        assert!(
            !ClipEdit::Sound {
                edit: SoundEdit::Remove
            }
            .makes_audio()
        );
    }

    #[test]
    fn a_trim_stays_inside_its_source_and_lasts_half_a_second() {
        assert_eq!(
            trim(1.25, 4.5, 10),
            Ok(ClipEdit::Trim {
                start_ms: 1_250,
                end_ms: 4_500
            })
        );
        assert_eq!(trim(4.0, 4.0, 10), Err(ClipEditError::Cut));
        assert_eq!(trim(-1.0, 4.0, 10), Err(ClipEditError::Cut));
        assert_eq!(trim(1.0, 10.5, 10), Err(ClipEditError::Cut));
        assert_eq!(trim(f64::NAN, 2.0, 10), Err(ClipEditError::Cut));
        assert_eq!(trim(1.0, 1.4, 10), Err(ClipEditError::ShortCut));
        assert!(trim(0.0, 10.0, 10).is_ok());
    }

    #[test]
    fn speed_position_and_clip_count_are_bounded() {
        assert_eq!(speed(1.504), Ok(ClipEdit::Speed { factor: 1.5 }));
        assert_eq!(speed(0.49), Err(ClipEditError::Speed));
        assert_eq!(speed(2.01), Err(ClipEditError::Speed));
        assert!(speed(0.5).is_ok() && speed(2.0).is_ok());
        assert_eq!(crop(1.2), Err(ClipEditError::Position));
        assert_eq!(crop(0.0), Ok(Fit::Crop { position: 0.0 }));
        let one = vec!["https://a.test/1.mp4".to_owned()];
        assert_eq!(join(one.clone(), None, false), Err(ClipEditError::Clips));
        assert_eq!(
            join(vec![one[0].clone(); 11], None, false),
            Err(ClipEditError::Clips)
        );
        assert!(join(vec![one[0].clone(); 2], None, false).is_ok());
        assert_eq!(
            join(vec![one[0].clone(); 2], None, true),
            Err(ClipEditError::BeatTrack)
        );
        assert_eq!(sped_seconds(10, 0.5), 20);
        assert_eq!(
            trim(1.25, 4.0, 10).expect("a cut").describe(),
            "Trim from 1.25 s to 4 s."
        );
        assert_eq!(speed(1.5).expect("a speed").describe(), "Play at 1.5x.");
        assert_eq!(
            join(vec![one[0].clone(); 3], Some("t".to_owned()), false)
                .expect("a join")
                .describe(),
            "Join 3 clips over a track."
        );
        let on_beat = join(vec![one[0].clone(); 3], Some("t".to_owned()), true).expect("a join");
        assert_eq!(
            on_beat.describe(),
            "Join 3 clips cut to the beat of a track."
        );
        let stored = serde_json::to_value(&on_beat).expect("json");
        assert_eq!(stored["on_beat"], true);
        let plain = join(vec![one[0].clone(); 2], None, false).expect("a join");
        let stored = serde_json::to_value(&plain).expect("json");
        assert!(
            stored.get("on_beat").is_none(),
            "a plain join stores as before"
        );
        assert_eq!(
            serde_json::from_value::<ClipEdit>(stored).expect("an edit"),
            plain
        );
        assert_eq!(
            ClipEdit::Reframe {
                frame: Frame::Square,
                fit: Fit::Pad
            }
            .describe(),
            "Reframe to 1:1 over a blurred fill."
        );
        assert_eq!(sped_seconds(10, 1.5), 7);
    }
}
