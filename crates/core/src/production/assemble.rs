//! The first cut: a timeline built from the chosen takes.
//!
//! Shots play in storyboard order, each for its planned length or its take's, whichever is
//! shorter. A shot whose video is not made yet shows its first frame as a still. Lines are placed
//! on the shot they belong to, one after another, never on top of each other; when the voice runs
//! past the last shot, the last shot holds. The template sets the transitions, the title card, the
//! captions and the music level.

use super::edit::{
    CaptionTrack, Clip, MAX_HOLD_MS, MusicBed, Overlay, OverlayKind, SfxClip, Timeline, Transition,
    TransitionKind, VoiceClip,
};
use super::take::Take;
use super::{Production, ProductionError};

/// Gap before a shot's first line, and between two lines, in milliseconds.
const LINE_GAP_MS: u32 = 200;

/// Room after the last line before the end, in milliseconds.
const TAIL_MS: u32 = 500;

/// Length of a transition that is not a cut, in milliseconds.
const TRANSITION_MS: u32 = 300;

/// The longest title card, in milliseconds.
const TITLE_MS: u32 = 2_500;

fn whole_ms(seconds: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a measured length, clamped to a day first"
    )]
    let ms = (seconds * 1_000.0).round().clamp(0.0, 86_400_000.0) as u32;
    ms
}

impl Production {
    /// Build the timeline from the chosen takes.
    ///
    /// # Errors
    ///
    /// [`ProductionError::Missing`] without a storyboard, and [`ProductionError::NoTake`] for a
    /// shot with neither a video nor a frame.
    pub fn assemble(&self) -> Result<Timeline, ProductionError> {
        let template = self.template()?;
        let board = self
            .storyboard
            .as_ref()
            .ok_or(ProductionError::Missing("storyboard"))?;
        let chosen = |id: Option<uuid::Uuid>| {
            id.and_then(|id| self.take(id))
                .filter(|t| t.url().is_some())
        };
        let mut clips = Vec::with_capacity(board.shots.len());
        for (index, shot) in board.shots.iter().enumerate() {
            let planned = shot.seconds.saturating_mul(1_000);
            let (take, still): (&Take, bool) = match (chosen(shot.take), chosen(shot.frame)) {
                (Some(video), _) => (video, false),
                (None, Some(frame)) => (frame, true),
                (None, None) => return Err(ProductionError::NoTake(index + 1)),
            };
            let out_ms = if still {
                planned
            } else {
                take.seconds()
                    .map_or(planned, |seconds| whole_ms(seconds).min(planned))
                    .max(1)
            };
            let next_scene = board.shots.get(index + 1).map(|next| next.scene);
            let kind = match next_scene {
                None => TransitionKind::Cut,
                Some(scene) if scene != shot.scene => template.transitions.scene,
                Some(_) => template.transitions.shot,
            };
            clips.push(Clip {
                shot: shot.id,
                src: take.url().unwrap_or_default().to_owned(),
                in_ms: 0,
                out_ms,
                speed: 100,
                hold_ms: 0,
                transition: Transition {
                    kind,
                    ms: if kind == TransitionKind::Cut {
                        0
                    } else {
                        TRANSITION_MS
                    },
                },
                still,
            });
        }
        // A transition never takes more than half of either clip.
        for index in 0..clips.len().saturating_sub(1) {
            let room = clips[index].length_ms().min(clips[index + 1].length_ms()) / 2;
            let transition = &mut clips[index].transition;
            if transition.kind != TransitionKind::Cut && transition.ms > room {
                *transition = if room >= 100 {
                    Transition {
                        kind: transition.kind,
                        ms: room,
                    }
                } else {
                    Transition::default()
                };
            }
        }
        let mut timeline = Timeline {
            aspect: self.settings.aspect,
            clips,
            captions: CaptionTrack {
                enabled: self.settings.captions,
                style: template.captions.style,
            },
            overlays: Vec::new(),
            voice: Vec::new(),
            music: None,
            sfx: Vec::new(),
        };
        let starts = timeline.starts_ms();
        if let (Some(script), Some(sound)) = (&self.script, &self.sound) {
            let mut last_end = 0_u32;
            for (shot, start) in board.shots.iter().zip(&starts) {
                let mut cursor = start.saturating_add(LINE_GAP_MS).max(last_end);
                for line_id in &shot.lines {
                    let Some(line) = script.line(*line_id) else {
                        continue;
                    };
                    let Some(take) = sound
                        .lines
                        .get(line_id)
                        .and_then(|id| self.take(*id))
                        .filter(|take| take.url().is_some())
                    else {
                        continue;
                    };
                    let ms = take.seconds().map_or(0, whole_ms).max(1);
                    timeline.voice.push(VoiceClip {
                        line: line.id,
                        src: take.url().unwrap_or_default().to_owned(),
                        at_ms: cursor,
                        ms,
                        text: line.text.trim().to_owned(),
                        gain_db: 0.0,
                    });
                    last_end = cursor.saturating_add(ms);
                    cursor = last_end.saturating_add(LINE_GAP_MS);
                }
            }
            let wanted = last_end.saturating_add(TAIL_MS);
            let duration = timeline.duration_ms();
            if wanted > duration
                && let Some(last) = timeline.clips.last_mut()
            {
                last.hold_ms = (wanted - duration).min(MAX_HOLD_MS);
            }
            if let Some(music) = &sound.music
                && let Some(take) = music.take.and_then(|id| self.take(id)).and_then(Take::url)
            {
                timeline.music = Some(MusicBed {
                    src: take.to_owned(),
                    gain_db: template.music.gain_db,
                    duck_db: template.music.duck_db,
                });
            }
            for cue in &sound.sfx {
                if let Some(start) = board
                    .shots
                    .iter()
                    .position(|shot| shot.id == cue.shot)
                    .and_then(|index| starts.get(index))
                {
                    timeline.sfx.push(SfxClip {
                        cue: cue.cue.clone(),
                        at_ms: start.saturating_add(cue.offset_ms),
                        gain_db: 0.0,
                    });
                }
            }
        }
        if template.title_card
            && let Some(first) = timeline.clips.first()
        {
            let ms = TITLE_MS.min(first.length_ms());
            if ms >= 500 {
                timeline.overlays.push(Overlay {
                    kind: OverlayKind::Title,
                    text: self
                        .title
                        .chars()
                        .take(super::edit::MAX_OVERLAY_CHARS)
                        .collect(),
                    detail: self.episode.map(|number| format!("Episode {number}")),
                    at_ms: 0,
                    ms,
                });
            }
        }
        let duration = timeline.duration_ms();
        timeline.sfx.retain(|cue| cue.at_ms < duration);
        timeline.voice.retain(|clip| clip.at_ms < duration);
        // A line longer than what is left is cut at the end, captions with it.
        for clip in &mut timeline.voice {
            clip.ms = clip.ms.min(duration - clip.at_ms);
        }
        timeline.check()?;
        Ok(timeline)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use uuid::Uuid;

    use super::*;
    use crate::chain::{StepResult, StepState};
    use crate::production::fixtures::production;
    use crate::production::script::{Line, Scene, Script};
    use crate::production::sound::Sound;
    use crate::production::storyboard::{Shot, Storyboard};
    use crate::production::take::{Purpose, TakeSpec};

    fn made(owner: u128, id: u128, purpose: Purpose, url: &str, seconds: f64) -> Take {
        let model = match purpose {
            Purpose::Sheet | Purpose::Frame => "google/gemini-nano-banana-2.1",
            Purpose::Video => "kwaivgi/kling-v3.0-std",
            Purpose::Voice => "elevenlabs/eleven-v4",
            Purpose::Music => "google/lyria-3-clip-preview",
        };
        let mut take = Take::new(
            Uuid::from_u128(id),
            Uuid::from_u128(owner),
            &TakeSpec::new(purpose, model, "x"),
        )
        .expect("take");
        take.state = StepState::Succeeded;
        take.result = Some(StepResult {
            url: url.to_owned(),
            kind: purpose.output(),
            seconds: Some(seconds),
        });
        take
    }

    fn shot(id: u128, scene: u128, lines: &[u128], frame: u128, video: Option<u128>) -> Shot {
        Shot {
            id: Uuid::from_u128(id),
            scene: Uuid::from_u128(scene),
            description: "d".to_owned(),
            camera: None,
            seconds: 4,
            cast: Vec::new(),
            lines: lines.iter().map(|line| Uuid::from_u128(*line)).collect(),
            frame_prompt: "f".to_owned(),
            video_prompt: "v".to_owned(),
            image_model: "google/gemini-nano-banana-2.1".to_owned(),
            video_model: "kwaivgi/kling-v3.0-std".to_owned(),
            frame: Some(Uuid::from_u128(frame)),
            take: video.map(Uuid::from_u128),
        }
    }

    #[test]
    fn the_first_cut_places_lines_on_their_shots_and_holds_for_the_voice() {
        let mut production = production();
        let line = |id: u128, text: &str| Line {
            id: Uuid::from_u128(id),
            speaker: None,
            text: text.to_owned(),
            direction: None,
        };
        production.script = Some(Script {
            logline: "l".to_owned(),
            scenes: vec![
                Scene {
                    id: Uuid::from_u128(1),
                    heading: "h".to_owned(),
                    summary: String::new(),
                    beats: Vec::new(),
                    lines: vec![line(0x31, "Whose is this?")],
                },
                Scene {
                    id: Uuid::from_u128(2),
                    heading: "h".to_owned(),
                    summary: String::new(),
                    beats: Vec::new(),
                    lines: vec![line(0x32, "She never found out.")],
                },
            ],
        });
        production.storyboard = Some(Storyboard {
            shots: vec![
                shot(0x10, 1, &[0x31], 0x40, Some(0x50)),
                shot(0x11, 2, &[0x32], 0x41, None),
            ],
        });
        let mut sound = Sound::default();
        sound
            .lines
            .insert(Uuid::from_u128(0x31), Uuid::from_u128(0x60));
        sound
            .lines
            .insert(Uuid::from_u128(0x32), Uuid::from_u128(0x61));
        production.sound = Some(sound);
        production.takes = vec![
            made(0x10, 0x40, Purpose::Frame, "https://cdn/f1.png", 0.0),
            made(0x11, 0x41, Purpose::Frame, "https://cdn/f2.png", 0.0),
            made(0x10, 0x50, Purpose::Video, "https://cdn/v1.mp4", 3.5),
            made(0x31, 0x60, Purpose::Voice, "https://cdn/l1.mp3", 1.2),
            made(0x32, 0x61, Purpose::Voice, "https://cdn/l2.mp3", 4.6),
        ];
        let timeline = production.assemble().expect("a cut");
        assert_eq!(timeline.clips.len(), 2);
        assert_eq!(
            timeline.clips[0].out_ms, 3_500,
            "the take is shorter than planned"
        );
        assert!(!timeline.clips[0].still);
        assert!(timeline.clips[1].still, "no video yet: the frame shows");
        // Micro-drama fades between scenes.
        assert_eq!(timeline.clips[0].transition.kind, TransitionKind::Fade);
        assert_eq!(
            timeline
                .voice
                .iter()
                .map(|clip| (clip.at_ms, clip.ms))
                .collect::<Vec<_>>(),
            vec![(200, 1_200), (3_700, 4_600)]
        );
        // 3.7 s + 4.6 s + 0.5 s = 8.8 s, so the last shot holds 1.3 s past its 4 s.
        assert_eq!(timeline.clips[1].hold_ms, 1_300);
        assert_eq!(timeline.duration_ms(), 8_800);
        assert!(timeline.captions.enabled);
        assert_eq!(timeline.check(), Ok(()));

        production
            .takes
            .retain(|take| take.id != Uuid::from_u128(0x41));
        assert_eq!(production.assemble(), Err(ProductionError::NoTake(2)));
    }
}
