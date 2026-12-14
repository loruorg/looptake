//! Word-level speech timings: the contract between the synthesiser and the renderer.
//!
//! Produced by `crates/providers`, consumed by `crates/render`, and stored so a re-render needs no
//! new synthesis. Defined once here; grouping words into cues happens only in `crates/render`.
//! Times are `u32` milliseconds, not floats, so frame comparisons (`frame * 1000 / fps`) are exact
//! on every machine, as output is cached by deck content hash.

/// One spoken word and when it is spoken.
///
/// The times are milliseconds from the start of the clip, and `end_ms` is exclusive.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordTiming {
    /// The word as it should appear on screen, punctuation included.
    ///
    /// Captions are drawn from this verbatim, and [`Self::ends_sentence`] needs the punctuation.
    pub text: String,
    /// Start, in milliseconds from the beginning of the audio.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
}

impl WordTiming {
    /// Build a timing.
    #[must_use]
    pub fn new(text: impl Into<String>, start_ms: u32, end_ms: u32) -> Self {
        Self {
            text: text.into(),
            start_ms,
            end_ms,
        }
    }

    /// How long the word is held.
    #[must_use]
    pub const fn duration_ms(&self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    /// Whether this word ends a sentence, and therefore a cue.
    ///
    /// Closing quotes, apostrophes and brackets are trimmed first, so `"stop."` counts.
    #[must_use]
    pub fn ends_sentence(&self) -> bool {
        let trimmed = self.text.trim_end_matches(['"', '\'', ')']);
        trimmed.ends_with(['.', '!', '?', '\u{2026}'])
    }

    /// Whether this word ends a clause.
    ///
    /// A weaker break than [`Self::ends_sentence`], taken only when the cue is already long enough.
    #[must_use]
    pub fn ends_clause(&self) -> bool {
        let trimmed = self.text.trim_end_matches(['"', '\'', ')']);
        trimmed.ends_with([',', ';', ':', '\u{2014}'])
    }
}

/// Why a word list cannot be used.
///
/// Each variant is a provider contract break, so none is repaired here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimingError {
    /// A word carries no text. A blank caption cue is a blank plate on screen.
    #[error("word {index} has no text")]
    EmptyWord {
        /// Position in the supplied list.
        index: usize,
    },

    /// The timings go backwards.
    ///
    /// An error, not a silent sort: word order is meaning.
    #[error("word {index} starts at {start_ms} ms, before word {} ends at {previous_end_ms} ms", index.saturating_sub(1))]
    OutOfOrder {
        /// Position in the supplied list.
        index: usize,
        /// Where the previous word ended.
        previous_end_ms: u32,
        /// Where this word starts.
        start_ms: u32,
    },

    /// A word ends before it starts.
    ///
    /// A zero or negative duration divides by zero in the renderer's karaoke interpolation.
    #[error("word {index} ends at {end_ms} ms, at or before its {start_ms} ms start")]
    NegativeDuration {
        /// Position in the supplied list.
        index: usize,
        /// Declared start.
        start_ms: u32,
        /// Declared end.
        end_ms: u32,
    },

    /// A word is spoken after the clip has finished.
    ///
    /// Such a caption never appears, and the render does not notice.
    #[error("word {index} ends at {end_ms} ms, after the {duration_ms} ms clip does")]
    PastEnd {
        /// Position in the supplied list.
        index: usize,
        /// Where this word ends.
        end_ms: u32,
        /// How long the clip is.
        duration_ms: u32,
    },
}

/// Check a word list is monotonic, non-overlapping and non-empty per word.
///
/// `duration_ms` of `None` skips the past-the-end check (e.g. a stored track with no clip length).
///
/// # Errors
///
/// The first violation, in list order.
pub fn validate_timings(words: &[WordTiming], duration_ms: Option<u32>) -> Result<(), TimingError> {
    let mut previous_end = 0_u32;
    for (index, word) in words.iter().enumerate() {
        if word.text.trim().is_empty() {
            return Err(TimingError::EmptyWord { index });
        }
        if word.end_ms <= word.start_ms {
            return Err(TimingError::NegativeDuration {
                index,
                start_ms: word.start_ms,
                end_ms: word.end_ms,
            });
        }
        if index > 0 && word.start_ms < previous_end {
            return Err(TimingError::OutOfOrder {
                index,
                previous_end_ms: previous_end,
                start_ms: word.start_ms,
            });
        }
        if let Some(clip) = duration_ms
            && word.end_ms > clip
        {
            return Err(TimingError::PastEnd {
                index,
                end_ms: word.end_ms,
                duration_ms: clip,
            });
        }
        previous_end = word.end_ms;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Vec<WordTiming> {
        vec![
            WordTiming::new("marketing", 0, 400),
            WordTiming::new("that", 400, 600),
            WordTiming::new("ships.", 600, 1_000),
        ]
    }

    #[test]
    fn a_sentence_end_survives_a_closing_quote() {
        // A naive `ends_with('.')` would miss this and merge the next sentence into the cue.
        assert!(WordTiming::new("stop.\"", 0, 1).ends_sentence());
        assert!(WordTiming::new("really?)", 0, 1).ends_sentence());
        assert!(WordTiming::new("wait\u{2026}", 0, 1).ends_sentence());
        assert!(
            !WordTiming::new("looptake.com", 0, 1).ends_sentence(),
            "a domain is not a full stop"
        );
        assert!(!WordTiming::new("ships", 0, 1).ends_sentence());
    }

    #[test]
    fn a_clause_break_is_distinct_from_a_sentence_break() {
        // Two break strengths: a clause break is taken only when the cue is already long.
        let comma = WordTiming::new("first,", 0, 1);
        assert!(comma.ends_clause());
        assert!(!comma.ends_sentence());
        assert!(WordTiming::new("so\u{2014}", 0, 1).ends_clause());
    }

    #[test]
    fn timings_that_go_backwards_are_refused_rather_than_sorted() {
        // Word order is meaning; sorting would caption a sentence the customer never wrote.
        let mut back = words();
        back[2].start_ms = 100;
        assert_eq!(
            validate_timings(&back, None),
            Err(TimingError::OutOfOrder {
                index: 2,
                previous_end_ms: 600,
                start_ms: 100
            })
        );
    }

    #[test]
    fn a_zero_length_word_is_refused_because_it_divides_by_zero_downstream() {
        let mut flat = words();
        flat[1].end_ms = flat[1].start_ms;
        assert!(matches!(
            validate_timings(&flat, None),
            Err(TimingError::NegativeDuration { index: 1, .. })
        ));
    }

    #[test]
    fn a_word_after_the_end_of_the_clip_is_refused_only_when_the_length_is_known() {
        // A stored track has no clip length, so the past-the-end check is conditional.
        assert!(validate_timings(&words(), Some(1_000)).is_ok());
        assert_eq!(
            validate_timings(&words(), Some(800)),
            Err(TimingError::PastEnd {
                index: 2,
                end_ms: 1_000,
                duration_ms: 800
            })
        );
        assert!(validate_timings(&words(), None).is_ok());
    }

    #[test]
    fn an_empty_word_is_refused_before_it_becomes_a_blank_plate_on_screen() {
        let blank = vec![WordTiming::new("  ", 0, 100)];
        assert_eq!(
            validate_timings(&blank, None),
            Err(TimingError::EmptyWord { index: 0 })
        );
    }

    #[test]
    fn the_wire_form_is_camel_case_because_it_crosses_the_api_boundary() {
        // Returned by `GET /content/{id}`; the public API is camelCase throughout.
        let json = serde_json::to_string(&WordTiming::new("ships.", 600, 1_000)).expect("json");
        assert_eq!(json, r#"{"text":"ships.","startMs":600,"endMs":1000}"#);
        let back: WordTiming = serde_json::from_str(&json).expect("round trip");
        assert_eq!(back.duration_ms(), 400);
    }
}
