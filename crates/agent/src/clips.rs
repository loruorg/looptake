//! Long video to shorts: the agent reads a timed transcript and picks the best self-contained
//! moments; [`select_moments`] turns its picks into clean, non-overlapping cuts.

use std::fmt::Write as _;

use looptake_core::ChatTask;
use looptake_core::speech::WordTiming;
use looptake_providers::{ChatProvider, TranscriptSegment, estimate_word_timings};
use serde_json::Value;

use crate::error::AgentError;
use crate::hooks::score;
use crate::prompt::{Prompt, ask, object, text};

pub const MAX_CLIPS: usize = 10;
pub const MIN_CLIP_MS: u32 = 15_000;
pub const MAX_CLIP_MS: u32 = 60_000;
/// The transcript the prompt carries is cut here, about two hours of speech.
const MAX_TRANSCRIPT_CHARS: usize = 120_000;

/// One moment worth cutting.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub title: String,
    pub hook: String,
    pub hook_strength: u8,
    pub payoff: u8,
    pub reason: String,
    pub viral_score: u8,
}

impl Moment {
    #[must_use]
    pub const fn duration_ms(&self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireMoment {
    pub start: f64,
    pub end: f64,
    pub title: String,
    pub hook: String,
    pub hook_strength: i64,
    pub payoff: i64,
    pub reason: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct WireMoments {
    pub moments: Vec<WireMoment>,
}

/// Pick moments from a transcript.
#[derive(Debug, Clone)]
pub struct MomentsPrompt<'a> {
    pub segments: &'a [TranscriptSegment],
    pub count: usize,
    pub max_ms: u32,
    pub language: &'a str,
}

fn stamp(ms: u32) -> String {
    format!("{}.{}", ms / 1_000, (ms % 1_000) / 100)
}

impl Prompt for MomentsPrompt<'_> {
    type Output = WireMoments;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "clip_moments_v1";

    fn schema(&self) -> Value {
        let moment = object(vec![
            (
                "start",
                serde_json::json!({"type": "number", "description": "Start, in seconds."}),
            ),
            (
                "end",
                serde_json::json!({"type": "number", "description": "End, in seconds."}),
            ),
            ("title", text("A short title for the clip.")),
            (
                "hook",
                text("The on-screen hook for the first two seconds."),
            ),
            (
                "hookStrength",
                crate::prompt::integer("How hard the opening grabs, 0-100.", 0, 100),
            ),
            (
                "payoff",
                crate::prompt::integer("How well it pays off on its own, 0-100.", 0, 100),
            ),
            ("reason", text("Why this moment works, in one sentence.")),
        ]);
        object(vec![(
            "moments",
            serde_json::json!({"type": "array", "items": moment, "minItems": 1,
                               "maxItems": (self.count * 2).min(20)}),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You cut long videos into short clips for TikTok, Reels and Shorts. Pick the {count} \
             best moments from the timed transcript, plus up to {count} spares.\n\nRULES\n- Each \
             moment is self-contained: it makes sense with no context and ends on a payoff.\n- \
             Each runs {min} to {max} seconds. Start on the first word of a strong line, never \
             mid-sentence.\n- Moments must not overlap.\n- Prefer a bold claim, a surprise, a \
             story turn or a clear tip in the first seconds.\n- Use the timestamps given. Never \
             invent words that are not in the transcript.\n- Write titles and hooks in language \
             `{language}`.",
            count = self.count,
            min = MIN_CLIP_MS / 1_000,
            max = self.max_ms / 1_000,
            language = self.language,
        )
    }

    fn user(&self) -> String {
        let mut out = String::from("TRANSCRIPT\n");
        for segment in self.segments {
            if out.len() > MAX_TRANSCRIPT_CHARS {
                out.push_str("[transcript cut]\n");
                break;
            }
            let _ = writeln!(
                out,
                "[{}-{}] {}",
                stamp(segment.start_ms),
                stamp(segment.end_ms),
                segment.text
            );
        }
        out
    }
}

fn to_ms(seconds: f64) -> Option<u32> {
    if !seconds.is_finite() || !(0.0..=86_400.0).contains(&seconds) {
        return None;
    }
    // Bounded above, so the cast is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1_000.0).round() as u32;
    Some(ms)
}

fn percent(value: i64) -> u8 {
    u8::try_from(value.clamp(0, 100)).unwrap_or(0)
}

/// 0-100: mostly the hook, then the payoff, then how short it is.
#[must_use]
pub fn clip_viral_score(hook_strength: u8, payoff: u8, duration_ms: u32) -> u8 {
    let fit: u32 = match duration_ms {
        ..=35_000 => 100,
        35_001..=50_000 => 85,
        _ => 70,
    };
    let weighted =
        u32::from(hook_strength.min(100)) * 55 + u32::from(payoff.min(100)) * 35 + fit * 10;
    u8::try_from((weighted + 50) / 100).unwrap_or(100)
}

/// Snap `[start, end)` to segment edges and fit it to `[min, max]`. `None` when no fit exists.
fn fit_window(
    segments: &[TranscriptSegment],
    start: u32,
    end: u32,
    min_ms: u32,
    max_ms: u32,
    duration_ms: u32,
) -> Option<(u32, u32)> {
    if segments.is_empty() || end <= start {
        return None;
    }
    // First segment that has not ended by `start`, and the last that has begun before `end`.
    let first = segments.iter().position(|s| s.end_ms > start)?;
    let mut last = segments
        .iter()
        .rposition(|s| s.start_ms < end)
        .filter(|last| *last >= first)
        .unwrap_or(first);
    let begin = segments[first].start_ms;
    let span = |last: usize| segments[last].end_ms.saturating_sub(begin);
    while span(last) < min_ms && last + 1 < segments.len() {
        last += 1;
    }
    while span(last) > max_ms && last > first {
        last -= 1;
    }
    let mut stop = segments[last].end_ms.min(duration_ms.max(1));
    if stop.saturating_sub(begin) > max_ms {
        stop = begin + max_ms;
    }
    let length = stop.saturating_sub(begin);
    let whole = duration_ms > 0 && duration_ms < min_ms;
    (length >= min_ms || (whole && length > 0)).then_some((begin, stop))
}

/// Turn the model's picks into at most `count` clean cuts, best first.
#[must_use]
pub fn select_moments(
    picks: Vec<WireMoment>,
    segments: &[TranscriptSegment],
    count: usize,
    max_ms: u32,
    duration_ms: u32,
) -> Vec<Moment> {
    let max_ms = max_ms.clamp(MIN_CLIP_MS, MAX_CLIP_MS);
    let mut candidates: Vec<Moment> = picks
        .into_iter()
        .filter_map(|pick| {
            let (start, end) = (to_ms(pick.start)?, to_ms(pick.end)?);
            let (start_ms, end_ms) =
                fit_window(segments, start, end, MIN_CLIP_MS, max_ms, duration_ms)?;
            let hook_strength = percent(pick.hook_strength);
            let payoff = percent(pick.payoff);
            let clean = |v: &str| v.split_whitespace().collect::<Vec<_>>().join(" ");
            Some(Moment {
                start_ms,
                end_ms,
                title: clean(&pick.title),
                hook: clean(&pick.hook),
                hook_strength,
                payoff,
                reason: clean(&pick.reason),
                viral_score: clip_viral_score(hook_strength, payoff, end_ms - start_ms),
            })
        })
        .collect();
    candidates.sort_by_key(|m| (std::cmp::Reverse(m.viral_score), m.start_ms));
    let mut chosen: Vec<Moment> = Vec::new();
    for moment in candidates {
        if chosen.len() >= count.min(MAX_CLIPS) {
            break;
        }
        if chosen
            .iter()
            .all(|c| moment.end_ms <= c.start_ms || moment.start_ms >= c.end_ms)
        {
            chosen.push(moment);
        }
    }
    chosen
}

/// When the model gives nothing usable: back-to-back windows, ranked by how their first line
/// scores as a hook.
#[must_use]
pub fn fallback_moments(
    segments: &[TranscriptSegment],
    count: usize,
    max_ms: u32,
    duration_ms: u32,
) -> Vec<Moment> {
    let max_ms = max_ms.clamp(MIN_CLIP_MS, MAX_CLIP_MS);
    let mut picks = Vec::new();
    let mut index = 0;
    while index < segments.len() {
        let start = segments[index].start_ms;
        let Some((start_ms, end_ms)) = fit_window(
            segments,
            start,
            start + max_ms,
            MIN_CLIP_MS,
            max_ms,
            duration_ms,
        ) else {
            break;
        };
        let opening = segments[index].text.clone();
        let hook_strength = score(&opening).total;
        picks.push(Moment {
            start_ms,
            end_ms,
            title: opening.chars().take(60).collect(),
            hook: opening.chars().take(80).collect(),
            hook_strength,
            payoff: 50,
            reason: "Picked by its opening line.".to_owned(),
            viral_score: clip_viral_score(hook_strength, 50, end_ms - start_ms),
        });
        index = segments
            .iter()
            .position(|s| s.start_ms >= end_ms)
            .unwrap_or(segments.len());
    }
    picks.sort_by_key(|m| (std::cmp::Reverse(m.viral_score), m.start_ms));
    picks.truncate(count.min(MAX_CLIPS));
    picks
}

/// Pick moments: the model first, the fallback when it gives nothing usable.
///
/// # Errors
///
/// [`AgentError`] from the model call.
pub async fn pick_moments(
    chat: &dyn ChatProvider,
    segments: &[TranscriptSegment],
    count: usize,
    max_ms: u32,
    duration_ms: u32,
    language: &str,
) -> Result<Vec<Moment>, AgentError> {
    let prompt = MomentsPrompt {
        segments,
        count,
        max_ms,
        language,
    };
    let wire = ask(chat, &prompt).await?;
    let mut moments = select_moments(wire.moments, segments, count, max_ms, duration_ms);
    if moments.is_empty() {
        moments = fallback_moments(segments, count, max_ms, duration_ms);
    }
    Ok(moments)
}

/// Word timings inside `[start, end)`, relative to `start`, for captions.
#[must_use]
pub fn words_in(segments: &[TranscriptSegment], start_ms: u32, end_ms: u32) -> Vec<WordTiming> {
    let mut out = Vec::new();
    for segment in segments
        .iter()
        .filter(|s| s.end_ms > start_ms && s.start_ms < end_ms)
    {
        let span = segment.end_ms.saturating_sub(segment.start_ms);
        for word in estimate_word_timings(&segment.text, span) {
            let at = segment.start_ms + word.start_ms;
            let until = (segment.start_ms + word.end_ms).min(end_ms);
            if at < start_ms || at >= end_ms || until <= at {
                continue;
            }
            out.push(WordTiming::new(word.text, at - start_ms, until - start_ms));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_providers::FakeChatProvider;

    /// Twenty 5-second sentences: 0-100 s.
    fn segments() -> Vec<TranscriptSegment> {
        (0..20)
            .map(|i| TranscriptSegment {
                start_ms: i * 5_000,
                end_ms: i * 5_000 + 5_000,
                text: format!("Sentence number {i} says something."),
            })
            .collect()
    }

    fn pick(start: f64, end: f64, hook: i64, payoff: i64) -> WireMoment {
        WireMoment {
            start,
            end,
            title: "  A   title ".to_owned(),
            hook: "Stop doing this".to_owned(),
            hook_strength: hook,
            payoff,
            reason: "It lands.".to_owned(),
        }
    }

    #[test]
    fn picks_snap_to_sentences_and_fit_the_bounds() {
        let chosen = select_moments(
            vec![
                pick(7.2, 31.0, 80, 70),
                pick(50.0, 54.0, 60, 60),
                pick(70.0, 200.0, 50, 50),
            ],
            &segments(),
            5,
            30_000,
            100_000,
        );
        assert_eq!(chosen.len(), 3);
        let first = chosen
            .iter()
            .find(|m| m.hook_strength == 80)
            .expect("first");
        assert_eq!(
            (first.start_ms, first.end_ms),
            (5_000, 35_000),
            "snapped to sentences"
        );
        assert_eq!(first.title, "A title");
        let short = chosen.iter().find(|m| m.start_ms == 50_000).expect("short");
        assert_eq!(
            short.duration_ms(),
            15_000,
            "a 4 s pick grows to the minimum"
        );
        let long = chosen.iter().find(|m| m.start_ms == 70_000).expect("long");
        assert!(long.duration_ms() <= 30_000);
    }

    #[test]
    fn overlaps_lose_to_the_better_moment_and_count_is_honoured() {
        let chosen = select_moments(
            vec![
                pick(0.0, 20.0, 40, 40),
                pick(10.0, 30.0, 90, 90),
                pick(40.0, 60.0, 70, 70),
                pick(70.0, 90.0, 60, 60),
            ],
            &segments(),
            2,
            60_000,
            100_000,
        );
        assert_eq!(chosen.len(), 2);
        assert_eq!(chosen[0].start_ms, 10_000, "best first");
        assert_eq!(chosen[1].start_ms, 40_000);
        assert!(chosen[0].viral_score >= chosen[1].viral_score);
    }

    #[test]
    fn nonsense_picks_are_dropped() {
        let chosen = select_moments(
            vec![
                pick(-1.0, 5.0, 90, 90),
                pick(f64::NAN, 9.0, 90, 90),
                pick(30.0, 10.0, 90, 90),
            ],
            &segments(),
            3,
            60_000,
            100_000,
        );
        assert!(chosen.is_empty());
    }

    #[test]
    fn a_short_source_is_one_whole_clip() {
        let segments = vec![TranscriptSegment {
            start_ms: 0,
            end_ms: 9_000,
            text: "Short.".to_owned(),
        }];
        let chosen = select_moments(vec![pick(0.0, 9.0, 50, 50)], &segments, 1, 60_000, 9_000);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].end_ms, 9_000);
    }

    #[test]
    fn the_fallback_tiles_the_transcript() {
        let moments = fallback_moments(&segments(), 3, 30_000, 100_000);
        assert_eq!(moments.len(), 3);
        for pair in moments.windows(2) {
            assert!(pair[0].end_ms <= pair[1].start_ms || pair[1].end_ms <= pair[0].start_ms);
        }
    }

    #[test]
    fn scores_favour_hook_then_payoff_then_short() {
        assert!(clip_viral_score(90, 50, 20_000) > clip_viral_score(50, 90, 20_000));
        assert!(clip_viral_score(70, 70, 20_000) > clip_viral_score(70, 70, 55_000));
        assert_eq!(clip_viral_score(100, 100, 15_000), 100);
    }

    #[test]
    fn words_are_relative_to_the_clip() {
        let words = words_in(&segments(), 5_000, 15_000);
        assert!(!words.is_empty());
        assert_eq!(words[0].text, "Sentence");
        assert_eq!(words[0].start_ms, 0);
        assert!(words.iter().all(|w| w.end_ms <= 10_000));
    }

    #[tokio::test]
    async fn the_model_is_asked_and_its_picks_are_used() {
        let chat = FakeChatProvider::new();
        chat.push_json(
            ChatTask::ScriptWriting,
            serde_json::json!({"moments": [{
                "start": 20, "end": 41, "title": "Tip", "hook": "Nobody tells you this",
                "hookStrength": 85, "payoff": 75, "reason": "Clear tip."
            }]}),
        );
        let moments = pick_moments(&chat, &segments(), 1, 60_000, 100_000, "en")
            .await
            .expect("moments");
        assert_eq!(moments.len(), 1);
        assert_eq!(moments[0].start_ms, 20_000);
        let call = chat.call_for(ChatTask::ScriptWriting).expect("call");
        assert_eq!(call.schema.as_deref(), Some("clip_moments_v1"));
        let said: String = call.messages.iter().map(|m| m.content.as_str()).collect();
        assert!(said.contains("[5.0-10.0] Sentence number 1"));
    }
}
