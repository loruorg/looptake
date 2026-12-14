//! The edit: a multi-track timeline the renderer turns into a video.
//!
//! Tracks: video (shots in order, each trimmed, sped and held, with a transition into the next),
//! captions (from the voice clips' words), overlays (title cards and lower thirds), voice, music
//! (ducked under the voice) and sound effects. Every time is whole milliseconds, so a timeline
//! hashes the same on any machine and a render is cached by it.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::deck::{CaptionStyle, MAX_DECK_DURATION_MS};
use crate::speech::WordTiming;

use super::Aspect;

/// The most clips on the video track.
pub const MAX_CLIPS: usize = 120;

/// The most overlays.
pub const MAX_OVERLAYS: usize = 20;

/// The most voice clips.
pub const MAX_VOICE: usize = 400;

/// Speed bounds, in percent of real time.
pub const SPEED: std::ops::RangeInclusive<u32> = 25..=400;

/// The longest a clip holds its last frame.
pub const MAX_HOLD_MS: u32 = 10_000;

/// Transition length bounds for anything but a cut.
pub const TRANSITION_MS: std::ops::RangeInclusive<u32> = 100..=2_000;

/// The longest overlay text, in characters.
pub const MAX_OVERLAY_CHARS: usize = 80;

/// Frames per second of every production render.
pub const FPS: u32 = 30;

/// The multi-track edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub aspect: Aspect,
    /// The video track, in order.
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub captions: CaptionTrack,
    #[serde(default)]
    pub overlays: Vec<Overlay>,
    #[serde(default)]
    pub voice: Vec<VoiceClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<MusicBed>,
    #[serde(default)]
    pub sfx: Vec<SfxClip>,
}

/// One shot on the video track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub shot: Uuid,
    /// The take's file: a video, or a picture when [`Self::still`].
    pub src: String,
    /// Where it starts in the source.
    #[serde(default)]
    pub in_ms: u32,
    /// Where it ends in the source, exclusive. For a still, how long it shows.
    pub out_ms: u32,
    /// Playback speed in percent of real time.
    #[serde(default = "real_time")]
    pub speed: u32,
    /// How long it holds its last frame after it ends.
    #[serde(default)]
    pub hold_ms: u32,
    /// Into the next clip. The last clip's is a cut.
    #[serde(default)]
    pub transition: Transition,
    /// A picture rather than a video: the shot has a frame and no video take yet.
    #[serde(default)]
    pub still: bool,
}

const fn real_time() -> u32 {
    100
}

impl Clip {
    /// How long it plays on the timeline.
    #[must_use]
    pub fn length_ms(&self) -> u32 {
        let source = u64::from(self.out_ms.saturating_sub(self.in_ms));
        let played = source * 100 / u64::from(self.speed.max(1));
        u32::try_from(played)
            .unwrap_or(u32::MAX)
            .saturating_add(self.hold_ms)
    }
}

/// A transition into the next clip. It plays over the first `ms` of the next clip, so clip
/// lengths stay exact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub ms: u32,
}

/// How one clip becomes the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransitionKind {
    #[default]
    Cut,
    /// A dissolve through black.
    Fade,
    /// A fast push with motion blur.
    Whip,
    /// A cross dissolve between matching frames.
    Match,
}

/// Burned-in captions from the voice clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionTrack {
    pub enabled: bool,
    #[serde(default)]
    pub style: CaptionStyle,
}

impl Default for CaptionTrack {
    fn default() -> Self {
        Self {
            enabled: true,
            style: CaptionStyle::Karaoke,
        }
    }
}

/// Text over the picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overlay {
    pub kind: OverlayKind,
    pub text: String,
    /// A second line: a lower third's role, a title's subtitle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at_ms: u32,
    pub ms: u32,
}

/// Where an overlay sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayKind {
    /// Large, in the middle.
    Title,
    /// Small, low on the left.
    LowerThird,
}

/// One line's voice take, placed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceClip {
    pub line: Uuid,
    pub src: String,
    pub at_ms: u32,
    /// Its measured length.
    pub ms: u32,
    /// What it says, for the captions.
    pub text: String,
    #[serde(default)]
    pub gain_db: f64,
}

/// The music bed: looped to the end, and ducked while a voice speaks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicBed {
    pub src: String,
    /// Its level under no voice.
    pub gain_db: f64,
    /// How far it drops while a voice speaks.
    pub duck_db: f64,
}

/// One sound effect from the renderer's kit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SfxClip {
    pub cue: String,
    pub at_ms: u32,
    #[serde(default)]
    pub gain_db: f64,
}

/// Why a timeline cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimelineError {
    #[error("The video track has 1 to 120 clips.")]
    Clips,
    #[error("Clip {0} has no file, ends before it starts, or holds longer than 10 seconds.")]
    Trim(usize),
    #[error("Clip {0} plays at less than 25% or more than 400% speed.")]
    Speed(usize),
    #[error(
        "The transition after clip {0} is shorter than 100 ms, longer than 2 s, or longer than half a clip next to it."
    )]
    Transition(usize),
    #[error("The last clip ends on a cut.")]
    LastTransition,
    #[error("The timeline is longer than 10 minutes.")]
    TooLong,
    #[error("Overlay {0} is empty, too long, shorter than half a second, or past the end.")]
    Overlay(usize),
    #[error("There are more than 20 overlays, 400 voice clips or 60 sound effects.")]
    Count,
    #[error("Voice clip {0} has no file or starts past the end.")]
    Voice(usize),
    #[error("The music is louder than +6 dB, quieter than -40 dB, or ducks more than 30 dB.")]
    Music,
    #[error("Sound effect {0} is past the end, or louder than +6 dB.")]
    Sfx(usize),
}

fn level_in(gain: f64, low: f64, high: f64) -> bool {
    gain.is_finite() && (low..=high).contains(&gain)
}

impl Timeline {
    /// How long it plays.
    #[must_use]
    pub fn duration_ms(&self) -> u32 {
        self.clips
            .iter()
            .fold(0_u32, |sum, clip| sum.saturating_add(clip.length_ms()))
    }

    /// Where each clip starts on the timeline.
    #[must_use]
    pub fn starts_ms(&self) -> Vec<u32> {
        let mut at = 0_u32;
        self.clips
            .iter()
            .map(|clip| {
                let start = at;
                at = at.saturating_add(clip.length_ms());
                start
            })
            .collect()
    }

    /// Check every track.
    ///
    /// # Errors
    ///
    /// [`TimelineError`] naming the first clip, overlay or cue that is wrong.
    pub fn check(&self) -> Result<(), TimelineError> {
        if self.clips.is_empty() || self.clips.len() > MAX_CLIPS {
            return Err(TimelineError::Clips);
        }
        if self.overlays.len() > MAX_OVERLAYS
            || self.voice.len() > MAX_VOICE
            || self.sfx.len() > super::sound::MAX_SFX
        {
            return Err(TimelineError::Count);
        }
        for (index, clip) in self.clips.iter().enumerate() {
            let number = index + 1;
            if clip.src.trim().is_empty() || clip.out_ms <= clip.in_ms || clip.hold_ms > MAX_HOLD_MS
            {
                return Err(TimelineError::Trim(number));
            }
            if !SPEED.contains(&clip.speed) {
                return Err(TimelineError::Speed(number));
            }
            if clip.transition.kind == TransitionKind::Cut {
                continue;
            }
            let Some(next) = self.clips.get(index + 1) else {
                return Err(TimelineError::LastTransition);
            };
            let room = clip.length_ms().min(next.length_ms()) / 2;
            if !TRANSITION_MS.contains(&clip.transition.ms) || clip.transition.ms > room {
                return Err(TimelineError::Transition(number));
            }
        }
        let duration = self.duration_ms();
        if duration > MAX_DECK_DURATION_MS {
            return Err(TimelineError::TooLong);
        }
        for (index, overlay) in self.overlays.iter().enumerate() {
            let text_ok = !overlay.text.trim().is_empty()
                && overlay.text.chars().count() <= MAX_OVERLAY_CHARS
                && overlay
                    .detail
                    .as_deref()
                    .is_none_or(|detail| detail.chars().count() <= MAX_OVERLAY_CHARS);
            if !text_ok || overlay.ms < 500 || overlay.at_ms.saturating_add(overlay.ms) > duration {
                return Err(TimelineError::Overlay(index + 1));
            }
        }
        for (index, voice) in self.voice.iter().enumerate() {
            if voice.src.trim().is_empty()
                || voice.ms == 0
                || voice.at_ms >= duration
                || !level_in(voice.gain_db, -30.0, 12.0)
            {
                return Err(TimelineError::Voice(index + 1));
            }
        }
        if let Some(music) = &self.music
            && (music.src.trim().is_empty()
                || !level_in(music.gain_db, -40.0, 6.0)
                || !level_in(music.duck_db, 0.0, 30.0))
        {
            return Err(TimelineError::Music);
        }
        for (index, sfx) in self.sfx.iter().enumerate() {
            if sfx.at_ms >= duration || !level_in(sfx.gain_db, -30.0, 6.0) {
                return Err(TimelineError::Sfx(index + 1));
            }
        }
        Ok(())
    }

    /// The captions' words: each voice clip's words spread over its length by their share of the
    /// characters, from the clip's place on the timeline. Clips are read in time order, and a word
    /// never starts before the last one ended.
    #[must_use]
    pub fn words(&self) -> Vec<WordTiming> {
        let mut clips: Vec<&VoiceClip> = self.voice.iter().collect();
        clips.sort_by_key(|clip| clip.at_ms);
        let mut words = Vec::new();
        let mut floor = 0_u32;
        for clip in clips {
            let said: Vec<&str> = clip.text.split_whitespace().collect();
            let total: u64 = said.iter().map(|word| word.chars().count() as u64).sum();
            if total == 0 {
                continue;
            }
            let mut spent = 0_u64;
            for word in said {
                let share = word.chars().count() as u64;
                let from = u64::from(clip.ms) * spent / total;
                spent += share;
                let to = u64::from(clip.ms) * spent / total;
                let start = clip
                    .at_ms
                    .saturating_add(u32::try_from(from).unwrap_or(u32::MAX))
                    .max(floor);
                let end = clip
                    .at_ms
                    .saturating_add(u32::try_from(to).unwrap_or(u32::MAX))
                    .max(start + 1);
                floor = end;
                words.push(WordTiming::new(word, start, end));
            }
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    pub(crate) fn clip(shot: u128, ms: u32) -> Clip {
        Clip {
            shot: Uuid::from_u128(shot),
            src: format!("https://cdn/{shot}.mp4"),
            in_ms: 0,
            out_ms: ms,
            speed: 100,
            hold_ms: 0,
            transition: Transition::default(),
            still: false,
        }
    }

    fn timeline() -> Timeline {
        Timeline {
            aspect: Aspect::R9x16,
            clips: vec![clip(1, 4_000), clip(2, 3_000)],
            captions: CaptionTrack::default(),
            overlays: Vec::new(),
            voice: Vec::new(),
            music: None,
            sfx: Vec::new(),
        }
    }

    #[test]
    fn length_counts_trim_speed_and_hold() {
        let mut fast = clip(1, 4_000);
        fast.in_ms = 1_000;
        fast.speed = 200;
        fast.hold_ms = 500;
        assert_eq!(fast.length_ms(), 2_000);
        let mut line = timeline();
        line.clips[0] = fast;
        assert_eq!(line.duration_ms(), 5_000);
        assert_eq!(line.starts_ms(), vec![0, 2_000]);
    }

    #[test]
    fn check_refuses_a_transition_that_does_not_fit() {
        let mut line = timeline();
        assert_eq!(line.check(), Ok(()));
        line.clips[0].transition = Transition {
            kind: TransitionKind::Fade,
            ms: 1_600,
        };
        assert_eq!(line.check(), Err(TimelineError::Transition(1)));
        line.clips[0].transition.ms = 400;
        assert_eq!(line.check(), Ok(()));
        line.clips[1].transition = Transition {
            kind: TransitionKind::Whip,
            ms: 200,
        };
        assert_eq!(line.check(), Err(TimelineError::LastTransition));
        line.clips[1].transition = Transition::default();
        line.clips[1].speed = 10;
        assert_eq!(line.check(), Err(TimelineError::Speed(2)));
        line.clips[1].speed = 100;
        line.overlays.push(Overlay {
            kind: OverlayKind::Title,
            text: "Episode 1".to_owned(),
            detail: None,
            at_ms: 6_800,
            ms: 500,
        });
        assert_eq!(line.check(), Err(TimelineError::Overlay(1)));
        line.overlays[0].at_ms = 0;
        line.music = Some(MusicBed {
            src: "https://cdn/m.mp3".to_owned(),
            gain_db: -14.0,
            duck_db: 40.0,
        });
        assert_eq!(line.check(), Err(TimelineError::Music));
    }

    #[test]
    fn words_spread_over_each_voice_clip_in_time_order() {
        let mut line = timeline();
        line.voice = vec![
            VoiceClip {
                line: Uuid::from_u128(2),
                src: "https://cdn/b.mp3".to_owned(),
                at_ms: 3_000,
                ms: 1_000,
                text: "Go.".to_owned(),
                gain_db: 0.0,
            },
            VoiceClip {
                line: Uuid::from_u128(1),
                src: "https://cdn/a.mp3".to_owned(),
                at_ms: 0,
                ms: 1_200,
                text: "Who is it?".to_owned(),
                gain_db: 0.0,
            },
        ];
        let words: Vec<(String, u32, u32)> = line
            .words()
            .into_iter()
            .map(|word| (word.text, word.start_ms, word.end_ms))
            .collect();
        assert_eq!(
            words,
            vec![
                ("Who".to_owned(), 0, 450),
                ("is".to_owned(), 450, 750),
                ("it?".to_owned(), 750, 1_200),
                ("Go.".to_owned(), 3_000, 4_000),
            ]
        );
        assert!(crate::speech::validate_timings(&line.words(), None).is_ok());
    }
}
