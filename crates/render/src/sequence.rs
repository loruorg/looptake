//! A production's timeline as a deck, so it renders through [`crate::render_deck`]: the same
//! frames on any machine, cached by hash.
//!
//! Each clip is one or more slides showing its take; a clip is split where an overlay starts or
//! ends, and the deck plays a clip on across the slides that show it. Transitions map onto the
//! deck's: a fade and a match cut dissolve, a whip pushes. Overlays are text boxes. Captions are
//! burned from [`Timeline::words`]. The sound is mixed beside the deck ([`AudioPlan`]): the voice
//! clips and the kit's sound effects laid at their times, then the music looped and ducked under
//! them.

use looptake_core::deck::{
    Align, CaptionStyle, Captions, Deck, Enter, EnterKind, Exit, ExitKind, Fit, FontFamily, Media,
    Motion, Ratio, Rect, Slide, TextBox, TextStyle, Transition, TransitionKind,
};
use looptake_core::production::Aspect;
use looptake_core::production::edit::{Clip, OverlayKind, Timeline, TransitionKind as Cut};

use crate::captions::CaptionScript;
use crate::sfx::Sound;

/// Frames per second of a production render.
pub const FPS: u32 = looptake_core::production::edit::FPS;

/// Why a timeline cannot be drawn.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SequenceError {
    #[error(transparent)]
    Timeline(#[from] looptake_core::production::edit::TimelineError),
    #[error(transparent)]
    Deck(#[from] looptake_core::deck::DeckError),
    #[error(transparent)]
    Captions(#[from] looptake_core::speech::TimingError),
    #[error("Clip {0} plays at a speed other than 100%. Speed changes are not drawn yet.")]
    Speed(usize),
    #[error("4:5 is not drawn yet. Render at 9:16, 1:1 or 16:9.")]
    Aspect,
}

/// The deck's frame for a production's aspect.
///
/// # Errors
///
/// [`SequenceError::Aspect`] for 4:5.
pub const fn ratio_of(aspect: Aspect) -> Result<Ratio, SequenceError> {
    match aspect {
        Aspect::R9x16 => Ok(Ratio::R9x16),
        Aspect::R16x9 => Ok(Ratio::R16x9),
        Aspect::R1x1 => Ok(Ratio::R1x1),
        Aspect::R4x5 => Err(SequenceError::Aspect),
    }
}

const fn transition_of(clip: &Clip) -> Transition {
    let kind = match clip.transition.kind {
        Cut::Cut => TransitionKind::Cut,
        Cut::Fade | Cut::Match => TransitionKind::Fade,
        Cut::Whip => TransitionKind::Slide,
    };
    Transition {
        kind,
        dur_ms: if matches!(kind, TransitionKind::Cut) {
            200
        } else {
            clip.transition.ms
        },
    }
}

fn media_of(clip: &Clip) -> Media {
    if clip.still {
        Media::Image {
            src: clip.src.clone(),
            fit: Fit::Cover,
            motion: Motion::PushIn,
        }
    } else {
        Media::Clip {
            src: clip.src.clone(),
            fit: Fit::Cover,
            trim_ms: clip.in_ms,
            scrim: 0,
        }
    }
}

fn overlay_box(index: usize, kind: OverlayKind, text: &str, detail: Option<&str>) -> TextBox {
    let (rect, style) = match kind {
        OverlayKind::Title => (
            Rect {
                x: 0.08,
                y: 0.38,
                w: 0.84,
                h: 0.24,
            },
            TextStyle::default(),
        ),
        OverlayKind::LowerThird => (
            Rect {
                x: 0.06,
                y: 0.66,
                w: 0.7,
                h: 0.1,
            },
            TextStyle {
                font: FontFamily::Body,
                size_pt: 34.0,
                weight: 700,
                line_height: 1.15,
                align: Align::Left,
                color: "#ffffff".to_owned(),
                stroke: None,
                stroke_width: 0.0,
                background: Some("#000000b3".to_owned()),
                pad_px: 18.0,
                radius_px: 10.0,
                ..TextStyle::default()
            },
        ),
    };
    let text = match detail {
        Some(detail) => format!("{text}\n{detail}"),
        None => text.to_owned(),
    };
    TextBox {
        id: format!("overlay-{index}"),
        text,
        rect,
        style,
        enter: Enter {
            kind: EnterKind::Fade,
            dur_ms: 240,
            at_ms: 0,
        },
        exit: Exit {
            kind: ExitKind::Fade,
            dur_ms: 200,
        },
    }
}

/// The timeline as a deck.
///
/// # Errors
///
/// [`SequenceError`] for a timeline that does not check, a speed change or a 4:5 frame.
pub fn compile(timeline: &Timeline) -> Result<Deck, SequenceError> {
    timeline.check()?;
    if let Some(index) = timeline.clips.iter().position(|clip| clip.speed != 100) {
        return Err(SequenceError::Speed(index + 1));
    }
    let ratio = ratio_of(timeline.aspect)?;
    let duration = timeline.duration_ms();
    let starts = timeline.starts_ms();
    let mut slides = Vec::new();
    for (index, (clip, start)) in timeline.clips.iter().zip(&starts).enumerate() {
        let end = start + clip.length_ms();
        // Where this clip is cut into slides: its own edges and every overlay edge inside it.
        let mut cuts: Vec<u32> = vec![*start, end];
        for overlay in &timeline.overlays {
            for edge in [overlay.at_ms, overlay.at_ms + overlay.ms] {
                if edge > *start && edge < end {
                    cuts.push(edge);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let boxes = timeline
                .overlays
                .iter()
                .enumerate()
                .filter(|(_, overlay)| overlay.at_ms <= from && overlay.at_ms + overlay.ms >= to)
                .map(|(at, overlay)| {
                    overlay_box(at, overlay.kind, &overlay.text, overlay.detail.as_deref())
                })
                .collect();
            slides.push(Slide {
                start_ms: from,
                end_ms: to,
                media: media_of(clip),
                boxes,
                transition: if to == end && index + 1 < timeline.clips.len() {
                    transition_of(clip)
                } else {
                    Transition::default()
                },
            });
        }
    }
    let mut deck = Deck::new(ratio, duration, FPS);
    deck.slides = slides;
    deck.captions = Captions {
        enabled: timeline.captions.enabled && !timeline.voice.is_empty(),
        style: timeline.captions.style,
        ..Captions::default()
    };
    deck.validate()?;
    Ok(deck)
}

/// The burned-in captions' words.
///
/// # Errors
///
/// [`SequenceError::Captions`] when the words' times do not hold, which [`Timeline::words`]
/// never makes.
pub fn captions(timeline: &Timeline) -> Result<CaptionScript, SequenceError> {
    Ok(CaptionScript::new(timeline.words())?)
}

/// How the sound is mixed: every voice clip at its time, and the music bed under them.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPlan {
    pub duration_ms: u32,
    /// Each voice clip's file and where it starts.
    pub voice: Vec<(String, u32)>,
    pub music: Option<String>,
    /// Each sound effect of the house kit and where it plays. A cue the kit does not have is
    /// left out.
    pub sfx: Vec<(Sound, u32)>,
}

impl AudioPlan {
    /// The plan for a timeline.
    #[must_use]
    pub fn of(timeline: &Timeline) -> Self {
        Self {
            duration_ms: timeline.duration_ms(),
            voice: timeline
                .voice
                .iter()
                .map(|clip| (clip.src.clone(), clip.at_ms))
                .collect(),
            music: timeline.music.as_ref().map(|music| music.src.clone()),
            sfx: timeline
                .sfx
                .iter()
                .filter_map(|cue| {
                    let sound = Sound::ALL
                        .into_iter()
                        .find(|sound| sound.name() == cue.cue)?;
                    Some((sound, cue.at_ms))
                })
                .collect(),
        }
    }

    /// No voice, no music and no sound effect.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.voice.is_empty() && self.music.is_none() && self.sfx.is_empty()
    }
}

/// The render's cache key: the deck's hash and the sound plan's, together.
#[must_use]
pub fn content_hash(deck: &Deck, plan: &AudioPlan) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(deck.content_hash().as_bytes());
    hasher.update(serde_json::to_string(plan).unwrap_or_default().as_bytes());
    hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut out, byte| {
            use std::fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `SubRip` text of the captions.
#[must_use]
pub fn srt(timeline: &Timeline) -> String {
    cues(timeline)
        .iter()
        .enumerate()
        .map(|(index, (start, end, text))| {
            format!(
                "{}\n{} --> {}\n{text}\n",
                index + 1,
                stamp(*start, ','),
                stamp(*end, ',')
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `WebVTT` text of the captions.
#[must_use]
pub fn vtt(timeline: &Timeline) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("WEBVTT\n\n");
    for (start, end, text) in cues(timeline) {
        let _ = write!(
            out,
            "{} --> {}\n{text}\n\n",
            stamp(start, '.'),
            stamp(end, '.')
        );
    }
    out
}

/// One cue per voice clip: what it says, from its first word to its last.
fn cues(timeline: &Timeline) -> Vec<(u32, u32, String)> {
    let mut clips: Vec<_> = timeline.voice.iter().collect();
    clips.sort_by_key(|clip| clip.at_ms);
    clips
        .into_iter()
        .map(|clip| (clip.at_ms, clip.at_ms + clip.ms, clip.text.clone()))
        .collect()
}

fn stamp(ms: u32, separator: char) -> String {
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000
    )
}

/// The caption style's wire name, for a report.
#[must_use]
pub const fn caption_style(style: CaptionStyle) -> &'static str {
    match style {
        CaptionStyle::Karaoke => "karaoke",
        CaptionStyle::Block => "block",
    }
}

#[cfg(test)]
mod tests {
    use looptake_core::production::edit::{
        CaptionTrack, MusicBed, Overlay, TransitionKind as Kind, VoiceClip,
    };
    use pretty_assertions::assert_eq;
    use uuid::Uuid;

    use super::*;
    use crate::timeline::FramePlan;

    fn clip(shot: u128, ms: u32, kind: Kind, still: bool) -> Clip {
        Clip {
            shot: Uuid::from_u128(shot),
            src: format!(
                "https://cdn.looptake.com/{shot}.{}",
                if still { "png" } else { "mp4" }
            ),
            in_ms: 500,
            out_ms: 500 + ms,
            speed: 100,
            hold_ms: 0,
            transition: looptake_core::production::edit::Transition {
                kind,
                ms: if kind == Kind::Cut { 0 } else { 400 },
            },
            still,
        }
    }

    fn timeline() -> Timeline {
        Timeline {
            aspect: Aspect::R9x16,
            clips: vec![
                clip(1, 3_000, Kind::Fade, false),
                clip(2, 2_000, Kind::Whip, true),
                clip(3, 2_500, Kind::Cut, false),
            ],
            captions: CaptionTrack::default(),
            overlays: vec![Overlay {
                kind: OverlayKind::Title,
                text: "The note".to_owned(),
                detail: Some("Episode 1".to_owned()),
                at_ms: 0,
                ms: 2_000,
            }],
            voice: vec![VoiceClip {
                line: Uuid::from_u128(9),
                src: "https://cdn.looptake.com/l.mp3".to_owned(),
                at_ms: 200,
                ms: 1_000,
                text: "Whose is this?".to_owned(),
                gain_db: 0.0,
            }],
            music: Some(MusicBed {
                src: "https://cdn.looptake.com/m.mp3".to_owned(),
                gain_db: -16.0,
                duck_db: 10.0,
            }),
            sfx: Vec::new(),
        }
    }

    #[test]
    fn clips_become_slides_split_at_overlay_edges() {
        let deck = compile(&timeline()).expect("a deck");
        assert_eq!(deck.duration_ms, 7_500);
        assert!(deck.validate().is_ok());
        let spans: Vec<(u32, u32, usize)> = deck
            .slides
            .iter()
            .map(|slide| (slide.start_ms, slide.end_ms, slide.boxes.len()))
            .collect();
        assert_eq!(
            spans,
            vec![
                (0, 2_000, 1),
                (2_000, 3_000, 0),
                (3_000, 5_000, 0),
                (5_000, 7_500, 0)
            ]
        );
        // The split clip shows the same media on both slides, so it plays on across the edge.
        assert_eq!(deck.slides[0].media, deck.slides[1].media);
        assert!(matches!(
            deck.slides[0].media,
            Media::Clip { trim_ms: 500, .. }
        ));
        assert_eq!(deck.slides[0].transition.kind, TransitionKind::Cut);
        assert_eq!(deck.slides[1].transition.kind, TransitionKind::Fade);
        assert_eq!(deck.slides[1].transition.dur_ms, 400);
        assert!(matches!(deck.slides[2].media, Media::Image { .. }));
        assert_eq!(
            deck.slides[2].transition.kind,
            TransitionKind::Slide,
            "a whip pushes"
        );
        assert_eq!(deck.slides[0].boxes[0].text, "The note\nEpisode 1");
        assert!(deck.captions.enabled);
    }

    #[test]
    fn the_hash_follows_the_trims_and_the_sound() {
        let line = timeline();
        let deck = compile(&line).expect("a deck");
        let plan = AudioPlan::of(&line);
        assert_eq!(
            content_hash(&deck, &plan),
            content_hash(&compile(&line).expect("deck"), &plan)
        );
        let mut trimmed = line.clone();
        trimmed.clips[0].in_ms = 600;
        let other = compile(&trimmed).expect("a deck");
        assert_ne!(content_hash(&deck, &plan), content_hash(&other, &plan));
        let mut quiet = line;
        quiet.music = None;
        assert_ne!(
            content_hash(&deck, &plan),
            content_hash(&deck, &AudioPlan::of(&quiet))
        );
    }

    #[test]
    fn a_fade_is_half_way_through_at_its_middle_frame() {
        let deck = compile(&timeline()).expect("a deck");
        let plan = FramePlan::new(&deck).expect("a plan");
        // The fade from clip 1 plays over the first 400 ms of clip 2, from 3 s.
        let frame = plan.frame((3_200 * FPS) / 1_000);
        let incoming = frame
            .layers
            .iter()
            .find(|layer| layer.slide == 2)
            .expect("clip 2");
        assert!((100..=160).contains(&incoming.alpha), "{}", incoming.alpha);
    }

    #[test]
    fn speed_and_four_by_five_are_refused_and_subtitles_read_the_voice() {
        let mut fast = timeline();
        fast.clips[1].speed = 200;
        assert_eq!(compile(&fast), Err(SequenceError::Speed(2)));
        let mut square = timeline();
        square.aspect = Aspect::R4x5;
        assert_eq!(compile(&square), Err(SequenceError::Aspect));
        assert_eq!(
            srt(&timeline()),
            "1\n00:00:00,200 --> 00:00:01,200\nWhose is this?\n"
        );
        assert_eq!(
            vtt(&timeline()),
            "WEBVTT\n\n00:00:00.200 --> 00:00:01.200\nWhose is this?\n\n"
        );
        assert_eq!(captions(&timeline()).expect("words").words().len(), 3);
    }
    #[test]
    fn the_sound_plan_keeps_the_kit_cues_it_knows() {
        use looptake_core::production::edit::SfxClip;
        let mut line = timeline();
        line.sfx = vec![
            SfxClip {
                cue: "whoosh".to_owned(),
                at_ms: 3_000,
                gain_db: 0.0,
            },
            SfxClip {
                cue: "trumpet".to_owned(),
                at_ms: 4_000,
                gain_db: 0.0,
            },
        ];
        let plan = AudioPlan::of(&line);
        assert_eq!(plan.sfx, vec![(Sound::Whoosh, 3_000)]);
        let quiet = AudioPlan::of(&Timeline {
            voice: Vec::new(),
            music: None,
            sfx: Vec::new(),
            ..line
        });
        assert!(quiet.is_silent());
    }
}
