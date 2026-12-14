//! The quality gate after a render: what was measured, what it means, and what to fix.
//!
//! The worker measures the file (probe, black, frozen and silent stretches, loudness and peak)
//! and asks a vision model about sampled frames. [`assess`] turns the measurements and the
//! timeline into checks; [`fixes`] turns failed checks into a fix list. Both are pure.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::edit::Timeline;

/// Integrated loudness a delivery should land near, in LUFS.
pub const TARGET_LUFS: f64 = -16.0;

/// How far from [`TARGET_LUFS`] still passes.
pub const LUFS_TOLERANCE: f64 = 3.0;

/// The highest true peak that passes, in dBTP.
pub const MAX_TRUE_PEAK: f64 = -1.0;

/// The longest black or frozen stretch that passes, in milliseconds.
pub const MAX_DEAD_MS: u32 = 1_000;

/// The longest silence that passes when the timeline has a voice or music, in milliseconds.
pub const MAX_SILENCE_MS: u32 = 2_500;

/// What the worker measured on the rendered file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measurements {
    pub duration_ms: u32,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
    /// Black stretches, `[start, end)` in milliseconds.
    #[serde(default)]
    pub black: Vec<(u32, u32)>,
    #[serde(default)]
    pub frozen: Vec<(u32, u32)>,
    #[serde(default)]
    pub silent: Vec<(u32, u32)>,
    /// Integrated loudness, when there is audio.
    #[serde(default)]
    pub lufs: Option<f64>,
    #[serde(default)]
    pub true_peak: Option<f64>,
}

/// What one check looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckKind {
    /// The file opens and has the planned length and shape.
    Probe,
    Black,
    Frozen,
    Silence,
    Loudness,
    Clipping,
    /// Captions were asked for and there are words to burn in.
    Captions,
    /// Too many stills, or cuts of the same length: it reads as a slideshow.
    Variety,
    /// Broken hands, faces or bodies in a sampled frame.
    Anatomy,
    /// Garbled letters in a sampled frame.
    Text,
    /// A cast member looks different from one shot to the next.
    Drift,
}

/// One check and its result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub kind: CheckKind,
    pub passed: bool,
    /// What was found, in a sentence.
    pub detail: String,
    /// The shot it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<Uuid>,
    /// Where in the render, from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u32>,
}

impl Check {
    fn new(kind: CheckKind, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            kind,
            passed,
            detail: detail.into(),
            shot: None,
            at_ms: None,
        }
    }
}

/// What to do about a failed check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FixAction {
    /// Make the shot again.
    Retake,
    /// Trim the dead part out of the shot.
    Trim,
    /// Level the mix again.
    Level,
    /// Change the edit: vary the cut lengths or add motion.
    Recut,
}

/// One fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fix {
    pub action: FixAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<Uuid>,
    pub reason: String,
}

/// The review of one render.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub checks: Vec<Check>,
    pub fixes: Vec<Fix>,
    /// Shots already made again once because of a check. A shot is re-made at most once.
    #[serde(default)]
    pub retaken: Vec<Uuid>,
}

impl Report {
    /// Every check passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }
}

/// The shot playing at `at_ms`.
#[must_use]
pub fn shot_at(timeline: &Timeline, at_ms: u32) -> Option<Uuid> {
    let starts = timeline.starts_ms();
    timeline
        .clips
        .iter()
        .zip(starts)
        .rev()
        .find(|(_, start)| *start <= at_ms)
        .map(|(clip, _)| clip.shot)
}

fn longest(spans: &[(u32, u32)]) -> Option<(u32, u32)> {
    spans
        .iter()
        .copied()
        .max_by_key(|(start, end)| end.saturating_sub(*start))
}

/// Too many stills, or nearly every cut the same length.
///
/// A slideshow risk when more than a third of the clips are stills, or when four or more cuts
/// are all within 10% of their mean length.
#[must_use]
pub fn variety(timeline: &Timeline) -> Check {
    let clips = &timeline.clips;
    let stills = clips.iter().filter(|clip| clip.still).count();
    if clips.len() >= 3 && stills * 3 > clips.len() {
        return Check::new(
            CheckKind::Variety,
            false,
            format!(
                "{stills} of {} shots are stills. It will read as a slideshow.",
                clips.len()
            ),
        );
    }
    let lengths: Vec<u64> = clips
        .iter()
        .map(|clip| u64::from(clip.length_ms()))
        .collect();
    if lengths.len() >= 4 {
        let mean = lengths.iter().sum::<u64>() / lengths.len() as u64;
        let tenth = mean / 10;
        if lengths.iter().all(|length| length.abs_diff(mean) <= tenth) {
            return Check::new(
                CheckKind::Variety,
                false,
                "Every cut is about the same length. Vary the pace.",
            );
        }
    }
    Check::new(CheckKind::Variety, true, "The cuts vary in length.")
}

/// The checks the measurements and the timeline give.
#[must_use]
pub fn assess(measured: &Measurements, timeline: &Timeline) -> Vec<Check> {
    let planned = timeline.duration_ms();
    let mut checks = Vec::new();
    let off = measured.duration_ms.abs_diff(planned);
    checks.push(Check::new(
        CheckKind::Probe,
        measured.width > 0 && measured.height > 0 && off <= 500,
        if measured.width == 0 {
            "The file has no video stream.".to_owned()
        } else {
            format!(
                "{}x{}, {:.1} s (planned {:.1} s).",
                measured.width,
                measured.height,
                f64::from(measured.duration_ms) / 1_000.0,
                f64::from(planned) / 1_000.0
            )
        },
    ));
    for (kind, spans, what) in [
        (CheckKind::Black, &measured.black, "black"),
        (CheckKind::Frozen, &measured.frozen, "frozen"),
    ] {
        let check = match longest(spans) {
            Some((start, end)) if end.saturating_sub(start) > MAX_DEAD_MS => {
                let mut check = Check::new(
                    kind,
                    false,
                    format!(
                        "{:.1} s of {what} picture.",
                        f64::from(end - start) / 1_000.0
                    ),
                );
                check.at_ms = Some(start);
                check.shot = shot_at(timeline, start);
                check
            }
            _ => Check::new(kind, true, format!("No {what} picture.")),
        };
        checks.push(check);
    }
    let sound_planned = !timeline.voice.is_empty() || timeline.music.is_some();
    let silence = longest(&measured.silent)
        .filter(|(start, end)| sound_planned && end.saturating_sub(*start) > MAX_SILENCE_MS);
    checks.push(match silence {
        Some((start, end)) => {
            let mut check = Check::new(
                CheckKind::Silence,
                false,
                format!("{:.1} s of silence.", f64::from(end - start) / 1_000.0),
            );
            check.at_ms = Some(start);
            check
        }
        None if sound_planned && !measured.has_audio => {
            Check::new(CheckKind::Silence, false, "The file has no sound.")
        }
        None => Check::new(CheckKind::Silence, true, "No long silence."),
    });
    if let Some(lufs) = measured.lufs.filter(|_| measured.has_audio) {
        checks.push(Check::new(
            CheckKind::Loudness,
            (lufs - TARGET_LUFS).abs() <= LUFS_TOLERANCE,
            format!("{lufs:.1} LUFS (target {TARGET_LUFS:.0})."),
        ));
    }
    if let Some(peak) = measured.true_peak.filter(|_| measured.has_audio) {
        checks.push(Check::new(
            CheckKind::Clipping,
            peak <= MAX_TRUE_PEAK,
            format!("True peak {peak:.1} dBTP."),
        ));
    }
    if timeline.captions.enabled {
        let words = timeline.words().len();
        checks.push(Check::new(
            CheckKind::Captions,
            words > 0,
            if words > 0 {
                format!("{words} words captioned.")
            } else {
                "Captions are on, but nothing is said.".to_owned()
            },
        ));
    }
    checks.push(variety(timeline));
    checks
}

/// The fixes the failed checks ask for.
#[must_use]
pub fn fixes(checks: &[Check]) -> Vec<Fix> {
    checks
        .iter()
        .filter(|check| !check.passed)
        .filter_map(|check| {
            let action = match check.kind {
                CheckKind::Anatomy | CheckKind::Text | CheckKind::Drift => FixAction::Retake,
                CheckKind::Black | CheckKind::Frozen if check.shot.is_some() => FixAction::Retake,
                CheckKind::Black | CheckKind::Frozen => FixAction::Trim,
                CheckKind::Loudness | CheckKind::Clipping | CheckKind::Silence => FixAction::Level,
                CheckKind::Variety => FixAction::Recut,
                CheckKind::Probe | CheckKind::Captions => return None,
            };
            Some(Fix {
                action,
                shot: check.shot,
                reason: check.detail.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::production::Aspect;
    use crate::production::edit::{CaptionTrack, Clip, Transition};

    fn clip(shot: u128, ms: u32, still: bool) -> Clip {
        Clip {
            shot: Uuid::from_u128(shot),
            src: "https://cdn/a.mp4".to_owned(),
            in_ms: 0,
            out_ms: ms,
            speed: 100,
            hold_ms: 0,
            transition: Transition::default(),
            still,
        }
    }

    fn timeline(clips: Vec<Clip>) -> Timeline {
        Timeline {
            aspect: Aspect::R9x16,
            clips,
            captions: CaptionTrack {
                enabled: false,
                ..CaptionTrack::default()
            },
            overlays: Vec::new(),
            voice: Vec::new(),
            music: None,
            sfx: Vec::new(),
        }
    }

    #[test]
    fn same_length_cuts_and_many_stills_are_a_slideshow_risk() {
        let even = timeline((1..=5).map(|shot| clip(shot, 3_000, false)).collect());
        assert!(!variety(&even).passed);
        let stills = timeline(vec![
            clip(1, 2_000, true),
            clip(2, 4_000, true),
            clip(3, 3_000, false),
        ]);
        assert!(!variety(&stills).passed);
        let varied = timeline(vec![
            clip(1, 2_000, false),
            clip(2, 4_500, false),
            clip(3, 3_000, false),
            clip(4, 1_500, false),
        ]);
        assert!(variety(&varied).passed);
    }

    #[test]
    fn a_long_black_stretch_names_its_shot_and_asks_for_a_retake() {
        let line = timeline(vec![clip(1, 2_000, false), clip(2, 4_500, false)]);
        let measured = Measurements {
            duration_ms: 6_500,
            width: 1080,
            height: 1920,
            has_audio: false,
            black: vec![(3_000, 4_600)],
            ..Measurements::default()
        };
        let checks = assess(&measured, &line);
        let black = checks
            .iter()
            .find(|check| check.kind == CheckKind::Black)
            .expect("a black check");
        assert!(!black.passed);
        assert_eq!(black.shot, Some(Uuid::from_u128(2)));
        assert!(
            checks
                .iter()
                .find(|check| check.kind == CheckKind::Probe)
                .is_some_and(|check| check.passed)
        );
        assert_eq!(
            fixes(&checks),
            vec![Fix {
                action: FixAction::Retake,
                shot: Some(Uuid::from_u128(2)),
                reason: "1.6 s of black picture.".to_owned(),
            }]
        );
    }
}
