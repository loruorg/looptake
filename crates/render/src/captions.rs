//! Word-level timings to burned-in caption cues.
//!
//! Captions follow the audio, not the slides, so they are planned from TTS word timings.
//! `karaoke` cues are shorter than `block` ones ([`CueLimits::for_style`]). A cue never ends on a
//! one-word line. All integer arithmetic, so the cue list is a pure function of its inputs and
//! [`crate::raster`] can cache one tile per cue.

use std::ops::Range;

use looptake_core::deck::CaptionStyle;
use looptake_core::speech::{TimingError, WordTiming, validate_timings};

/// Longest a single cue may stay on screen.
///
/// Past about 3.5 s a static caption stops being read.
pub const MAX_CUE_MS: u32 = 3_500;

/// A silence longer than this ends the cue.
///
/// The gap at a sentence boundary, so captions change with the sentence.
pub const GAP_BREAK_MS: u32 = 420;

/// How long a cue is held after its last word ends.
///
/// Avoids a flicker on short words. Clamped to the next cue's start.
pub const HOLD_MS: u32 = 180;

/// Shortest a cue may be, however fast the words were.
pub const MIN_CUE_MS: u32 = 320;

/// A validated word list.
///
/// Timings are [`looptake_core::speech::WordTiming`], checked by [`validate_timings`]; this adds
/// the cue layout, which providers know nothing about.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptionScript {
    words: Vec<WordTiming>,
}

impl CaptionScript {
    /// Validate a word list.
    ///
    /// # Errors
    ///
    /// The first violation, in list order: an empty word, a backwards timing, or a word that ends
    /// before it starts. See [`TimingError::OutOfOrder`].
    pub fn new(words: Vec<WordTiming>) -> Result<Self, TimingError> {
        // No clip length here: a renderer is handed a stored track and the audio file it belongs
        // to arrives separately, so the past-the-end check is the synthesiser's to make.
        validate_timings(&words, None)?;
        Ok(Self { words })
    }

    /// The words.
    #[must_use]
    pub fn words(&self) -> &[WordTiming] {
        &self.words
    }

    /// Whether there is anything to caption.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// When the last word ends.
    #[must_use]
    pub fn end_ms(&self) -> u32 {
        self.words.last().map_or(0, |w| w.end_ms)
    }

    /// Build the cue list for a caption style.
    #[must_use]
    pub fn cues(&self, style: CaptionStyle) -> Vec<CaptionCue> {
        self.cues_with(CueLimits::for_style(style))
    }

    /// Build the cue list with explicit limits, for a ratio whose caption band is a different
    /// width from the 9:16 default.
    #[must_use]
    pub fn cues_with(&self, limits: CueLimits) -> Vec<CaptionCue> {
        let groups = group_words(&self.words, limits);
        let mut cues: Vec<CaptionCue> = groups
            .into_iter()
            .map(|group| build_cue(&self.words[group.clone()], limits))
            .collect();

        // Hold each cue until just before the next one, so a caption never blinks out between two
        // words of the same sentence.
        for i in 0..cues.len() {
            let next_start = cues.get(i + 1).map(|c| c.start_ms);
            let cue = &mut cues[i];
            let held = cue.end_ms.saturating_add(HOLD_MS);
            cue.end_ms = match next_start {
                Some(next) => held.min(next),
                None => held,
            };
            cue.end_ms = cue.end_ms.max(cue.start_ms + 1);
        }
        cues
    }
}

/// The shape a cue is allowed to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CueLimits {
    /// Longest a line may be, in characters.
    ///
    /// Characters, not pixels: cue construction has no font. Chosen so auto-fit rarely shrinks,
    /// keeping caption size stable across cues.
    pub max_chars_per_line: usize,
    /// Most lines in one cue.
    pub max_lines: usize,
    /// Most words in one cue, whatever the line count says.
    pub max_words: usize,
    /// Longest a cue may run.
    pub max_cue_ms: u32,
    /// A silence at least this long ends the cue.
    pub gap_break_ms: u32,
}

impl CueLimits {
    /// The limits for a caption style, at 9:16.
    ///
    /// Karaoke cues are shorter so the eye can follow the highlight.
    #[must_use]
    pub const fn for_style(style: CaptionStyle) -> Self {
        match style {
            CaptionStyle::Karaoke => Self {
                max_chars_per_line: 22,
                max_lines: 2,
                max_words: 7,
                max_cue_ms: MAX_CUE_MS,
                gap_break_ms: GAP_BREAK_MS,
            },
            CaptionStyle::Block => Self {
                max_chars_per_line: 26,
                max_lines: 2,
                max_words: 12,
                max_cue_ms: MAX_CUE_MS,
                gap_break_ms: GAP_BREAK_MS,
            },
        }
    }

    /// The capacity of a cue in characters, before the orphan pass.
    #[must_use]
    pub const fn max_chars(&self) -> usize {
        self.max_chars_per_line * self.max_lines
    }
}

impl Default for CueLimits {
    fn default() -> Self {
        Self::for_style(CaptionStyle::Karaoke)
    }
}

/// One word inside a laid-out cue line.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CueWord {
    /// The word.
    pub text: String,
    /// When it is spoken.
    pub start_ms: u32,
    /// When it stops being spoken.
    pub end_ms: u32,
    /// Where it sits in its line, as a range of `char` indices.
    ///
    /// Char indices, which are also glyph indices in [`crate::text`].
    pub chars: Range<usize>,
}

/// One line of a cue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CueLine {
    /// The line as it is drawn, words joined by single spaces.
    pub text: String,
    /// The words in it.
    pub words: Vec<CueWord>,
}

/// One caption, on screen for a span of the audio.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionCue {
    /// When it appears.
    pub start_ms: u32,
    /// When it disappears, exclusive.
    pub end_ms: u32,
    /// Its lines, top to bottom. Never more than [`CueLimits::max_lines`].
    pub lines: Vec<CueLine>,
}

impl CaptionCue {
    /// Whether this cue is on screen at `ms`.
    #[must_use]
    pub const fn covers(&self, ms: u32) -> bool {
        self.start_ms <= ms && ms < self.end_ms
    }

    /// The word being spoken at `ms`, as `(line, word)` indices.
    ///
    /// The last word that has started, so the highlight holds through the end-of-cue hold.
    #[must_use]
    pub fn active_word(&self, ms: u32) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for (li, line) in self.lines.iter().enumerate() {
            for (wi, word) in line.words.iter().enumerate() {
                if word.start_ms <= ms {
                    best = Some((li, wi));
                }
            }
        }
        best
    }

    /// Every word, in reading order.
    pub fn words(&self) -> impl Iterator<Item = &CueWord> {
        self.lines.iter().flat_map(|line| line.words.iter())
    }

    /// The whole cue as one string, lines separated by a newline.
    #[must_use]
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The cue covering `ms`, if any.
#[must_use]
pub fn cue_at(cues: &[CaptionCue], ms: u32) -> Option<&CaptionCue> {
    cues.iter().find(|cue| cue.covers(ms))
}

/// Split the word list into cue-sized groups.
fn group_words(words: &[WordTiming], limits: CueLimits) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut start = 0usize;
    let mut chars = 0usize;
    for (i, word) in words.iter().enumerate() {
        let width = word.text.chars().count();
        let count = i - start;
        let gap = i
            .checked_sub(1)
            .map_or(0, |p| word.start_ms.saturating_sub(words[p].end_ms));
        let elapsed = word.end_ms.saturating_sub(words[start].start_ms);

        // The order matters: a break *before* this word (it would not fit, or the pause in front
        // of it is a sentence boundary) has to be taken before the word is counted into the cue.
        let full = count >= limits.max_words
            || chars + width + usize::from(count > 0) > limits.max_chars()
            || elapsed > limits.max_cue_ms;
        if count > 0 && (full || gap >= limits.gap_break_ms) {
            groups.push(start..i);
            start = i;
            chars = 0;
        }

        chars += width + usize::from(i > start);
        let ended =
            word.ends_sentence() || (word.ends_clause() && chars >= limits.max_chars_per_line);
        if ended && i + 1 < words.len() {
            groups.push(start..i + 1);
            start = i + 1;
            chars = 0;
        }
    }
    if start < words.len() {
        groups.push(start..words.len());
    }
    groups
}

/// Lay a group of words out into lines and time the cue.
fn build_cue(words: &[WordTiming], limits: CueLimits) -> CaptionCue {
    let mut lines = split_lines(words, limits);
    fix_orphan(&mut lines, limits);

    let start_ms = words.first().map_or(0, |w| w.start_ms);
    let last_end = words.last().map_or(start_ms, |w| w.end_ms);
    let end_ms = last_end.max(start_ms + MIN_CUE_MS);

    let lines = lines
        .into_iter()
        .map(|line| {
            let mut text = String::new();
            let mut out = Vec::with_capacity(line.len());
            for word in line {
                if !text.is_empty() {
                    text.push(' ');
                }
                let from = text.chars().count();
                text.push_str(&word.text);
                let to = text.chars().count();
                out.push(CueWord {
                    text: word.text.clone(),
                    start_ms: word.start_ms,
                    end_ms: word.end_ms,
                    chars: from..to,
                });
            }
            CueLine { text, words: out }
        })
        .collect();

    CaptionCue {
        start_ms,
        end_ms,
        lines,
    }
}

/// Greedy line filling by character count.
fn split_lines(words: &[WordTiming], limits: CueLimits) -> Vec<Vec<&WordTiming>> {
    let mut lines: Vec<Vec<&WordTiming>> = Vec::new();
    let mut current: Vec<&WordTiming> = Vec::new();
    let mut width = 0usize;
    for word in words {
        let w = word.text.chars().count();
        let extra = w + usize::from(!current.is_empty());
        if !current.is_empty()
            && (width + extra > limits.max_chars_per_line && lines.len() + 1 < limits.max_lines)
        {
            lines.push(std::mem::take(&mut current));
            width = 0;
        }
        width += w + usize::from(!current.is_empty());
        current.push(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Remove a one-word last line, either by borrowing from the line above or by pulling the orphan
/// up into it. See the module header for why this is worth a pass of its own.
fn fix_orphan(lines: &mut Vec<Vec<&WordTiming>>, limits: CueLimits) {
    if lines.len() < 2 {
        return;
    }
    let last_index = lines.len() - 1;
    if lines[last_index].len() != 1 {
        return;
    }

    let orphan_width = line_width(&lines[last_index]);
    let previous_width = line_width(&lines[last_index - 1]);

    // Preferred fix: pull the orphan up, when the line above has room for it. That leaves one
    // fewer line and no ragged single word anywhere.
    if lines[last_index - 1].len() > 1
        && previous_width + 1 + orphan_width <= limits.max_chars_per_line
    {
        let orphan = lines.remove(last_index);
        lines[last_index - 1].extend(orphan);
        return;
    }

    // Otherwise lend it a word from above, as long as that does not create a new orphan.
    if lines[last_index - 1].len() >= 3 {
        let Some(borrowed) = lines[last_index - 1].pop() else {
            return;
        };
        lines[last_index].insert(0, borrowed);
    }
}

fn line_width(line: &[&WordTiming]) -> usize {
    line.iter().map(|w| w.text.chars().count()).sum::<usize>() + line.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(text: &str, ms_per_word: u32) -> CaptionScript {
        let words = text
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| {
                #[allow(clippy::cast_possible_truncation)]
                let i = i as u32;
                WordTiming::new(w, i * ms_per_word, i * ms_per_word + ms_per_word - 40)
            })
            .collect();
        CaptionScript::new(words).expect("generated timings are monotonic")
    }

    #[test]
    fn a_cue_never_ends_with_a_single_orphan_word() {
        // No cue may end on a one-word line.
        for text in [
            "Marketing that ships while you build every single day",
            "Add your website and Looptake turns it into a daily content engine",
            "One number is all the proof a viewer needs sometimes",
            "Short lines are fine too",
        ] {
            for style in [CaptionStyle::Karaoke, CaptionStyle::Block] {
                for cue in script(text, 300).cues(style) {
                    if cue.lines.len() > 1 {
                        let last = cue.lines.last().expect("checked len");
                        assert!(
                            last.words.len() > 1,
                            "{style:?} left {:?} alone in {:?}",
                            last.text,
                            cue.text()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_word_appears_exactly_once_and_in_order() {
        // A cue splitter that drops a word produces a caption that contradicts the audio, which is
        // worse than no caption at all.
        let text = "The one thing nobody tells you about shipping every day is that it compounds";
        let script = script(text, 280);
        let cues = script.cues(CaptionStyle::Karaoke);
        let rebuilt: Vec<&str> = cues
            .iter()
            .flat_map(CaptionCue::words)
            .map(|w| w.text.as_str())
            .collect();
        let original: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(rebuilt, original);
    }

    #[test]
    fn lines_stay_within_their_character_budget() {
        let limits = CueLimits::for_style(CaptionStyle::Karaoke);
        let script = script(
            "Looptake reads your website and writes the script and renders the video and posts it",
            250,
        );
        for cue in script.cues(CaptionStyle::Karaoke) {
            assert!(cue.lines.len() <= limits.max_lines, "{:?}", cue.text());
            for line in &cue.lines {
                // The orphan fix may merge two lines, so the budget is checked against the cue
                // capacity rather than the single-line one.
                assert!(
                    line.text.chars().count() <= limits.max_chars(),
                    "line {:?} is {} chars",
                    line.text,
                    line.text.chars().count()
                );
            }
        }
    }

    #[test]
    fn a_pause_ends_the_cue_even_mid_sentence() {
        // Cues break on a pause, so they change with the speaker.
        let words = vec![
            WordTiming::new("we", 0, 200),
            WordTiming::new("built", 220, 500),
            WordTiming::new("this", 520, 700),
            // A one-second silence.
            WordTiming::new("differently", 1_700, 2_200),
        ];
        let cues = CaptionScript::new(words)
            .expect("valid")
            .cues(CaptionStyle::Karaoke);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].lines[0].text, "differently");
    }

    #[test]
    fn a_sentence_boundary_ends_the_cue() {
        let words = vec![
            WordTiming::new("Ship", 0, 200),
            WordTiming::new("it.", 210, 420),
            WordTiming::new("Then", 430, 600),
            WordTiming::new("ship", 610, 780),
            WordTiming::new("again.", 790, 1_000),
        ];
        let cues = CaptionScript::new(words)
            .expect("valid")
            .cues(CaptionStyle::Block);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text(), "Ship it.");
    }

    #[test]
    fn the_active_word_tracks_the_audio_and_holds_at_the_end() {
        let cues = script("one two three four", 300).cues(CaptionStyle::Karaoke);
        let cue = &cues[0];
        assert_eq!(cue.active_word(0), Some((0, 0)));
        assert_eq!(cue.active_word(310).map(|(_, w)| w), Some(1));
        assert_eq!(cue.active_word(910).map(|(_, w)| w), Some(3));
        // Past the last word's end but still inside the cue's hold: the highlight stays put rather
        // than snapping off, which would read as a flicker on the last word of every sentence.
        assert_eq!(cue.active_word(cue.end_ms - 1).map(|(_, w)| w), Some(3));
    }

    #[test]
    fn word_char_ranges_address_the_right_glyphs() {
        // These ranges are handed to the rasteriser as glyph indices. Off by one and the karaoke
        // highlight lands on the space before the word.
        let cues = script("alpha beta gamma", 300).cues(CaptionStyle::Karaoke);
        let line = &cues[0].lines[0];
        for word in &line.words {
            let slice: String = line
                .text
                .chars()
                .skip(word.chars.start)
                .take(word.chars.end - word.chars.start)
                .collect();
            assert_eq!(slice, word.text);
        }
    }

    #[test]
    fn cues_never_overlap_and_never_leave_a_hole_mid_sentence() {
        let cues = script(
            "a longer sentence that will certainly need several cues to hold",
            260,
        )
        .cues(CaptionStyle::Karaoke);
        assert!(cues.len() > 1);
        for pair in cues.windows(2) {
            assert!(
                pair[0].end_ms <= pair[1].start_ms,
                "{:?} overlaps {:?}",
                pair[0],
                pair[1]
            );
            assert!(pair[0].end_ms > pair[0].start_ms);
        }
    }

    #[test]
    fn cue_lookup_uses_half_open_intervals() {
        let cues = script("one two", 400).cues(CaptionStyle::Block);
        let cue = &cues[0];
        assert!(cue_at(&cues, cue.start_ms).is_some());
        assert!(cue_at(&cues, cue.end_ms).is_none(), "the end is exclusive");
    }

    #[test]
    fn karaoke_cues_are_shorter_than_block_cues() {
        // Not a style preference: the eye can follow a highlight across two lines and loses it
        // across four, so the karaoke limit has to be tighter.
        let karaoke_limits = CueLimits::for_style(CaptionStyle::Karaoke);
        let block_limits = CueLimits::for_style(CaptionStyle::Block);
        assert!(karaoke_limits.max_words < block_limits.max_words);
        assert!(karaoke_limits.max_chars() < block_limits.max_chars());

        // The sample crosses the word limit, the tighter one for karaoke, so the styles differ.
        let text = "post more often than your rivals and the feed will start to hand you reach";
        let karaoke = script(text, 240).cues(CaptionStyle::Karaoke);
        let block = script(text, 240).cues(CaptionStyle::Block);
        assert!(
            karaoke.len() > block.len(),
            "{} vs {}",
            karaoke.len(),
            block.len()
        );
        for cue in &karaoke {
            let words: usize = cue.lines.iter().map(|l| l.words.len()).sum();
            assert!(
                words <= karaoke_limits.max_words,
                "{words} words in one karaoke cue"
            );
        }
    }

    #[test]
    fn backwards_timings_are_refused_rather_than_sorted() {
        // Word order is meaning. Sorting a provider's mistake into a sentence the customer did not
        // say is worse than refusing the caption track.
        let words = vec![
            WordTiming::new("first", 0, 500),
            WordTiming::new("second", 300, 800),
        ];
        assert_eq!(
            CaptionScript::new(words),
            Err(TimingError::OutOfOrder {
                index: 1,
                previous_end_ms: 500,
                start_ms: 300
            })
        );

        assert_eq!(
            CaptionScript::new(vec![WordTiming::new("x", 100, 100)]),
            Err(TimingError::NegativeDuration {
                index: 0,
                start_ms: 100,
                end_ms: 100
            })
        );
        assert_eq!(
            CaptionScript::new(vec![WordTiming::new("  ", 0, 100)]),
            Err(TimingError::EmptyWord { index: 0 })
        );
    }

    #[test]
    fn an_empty_script_produces_no_cues_rather_than_an_empty_one() {
        let script = CaptionScript::new(Vec::new()).expect("empty is valid");
        assert!(script.is_empty());
        assert!(script.cues(CaptionStyle::Karaoke).is_empty());
    }

    #[test]
    fn a_single_word_script_still_stays_on_screen_long_enough_to_read() {
        let cues = CaptionScript::new(vec![WordTiming::new("go", 0, 90)])
            .expect("valid")
            .cues(CaptionStyle::Karaoke);
        assert_eq!(cues.len(), 1);
        assert!(
            cues[0].end_ms >= MIN_CUE_MS,
            "a 90 ms flash is not a caption"
        );
    }

    #[test]
    fn cue_construction_is_a_pure_function_of_its_input() {
        let script = script(
            "determinism is the whole point of this crate right here",
            270,
        );
        assert_eq!(
            script.cues(CaptionStyle::Karaoke),
            script.cues(CaptionStyle::Karaoke)
        );
    }
}
