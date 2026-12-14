//! Captions a Caption run burns into a clip: the lines a person can edit, and the look they take.
//!
//! A line is what one caption shows, with the time it is on screen and, when the transcript gave
//! them, the time of each word. A line whose text was edited carries no words; its words are spread
//! over the line by length, so the styles that light one word at a time still follow the speech.

use crate::brand_kit::CaptionPlacement;
use crate::speech::WordTiming;

/// The most lines one Caption run burns.
pub const MAX_LINES: usize = 600;
/// The longest line, in characters.
pub const MAX_LINE_CHARS: usize = 200;
/// The most words one line carries.
pub const MAX_LINE_WORDS: usize = 60;

/// How burned captions move and look.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleStyle {
    /// The whole line, the spoken word in the accent colour.
    #[default]
    Highlight,
    /// Words appear one at a time, each with a small pop.
    Pop,
    /// The line rises in, the spoken word grows and settles.
    Bounce,
    /// Letters appear one at a time, in a monospaced face.
    Typewriter,
    /// Bold text with a heavy outline.
    Outline,
    /// Text on a solid box.
    Box,
    /// Dark text on a soft, translucent light panel.
    Glass,
    /// Letters shade from the text colour to the accent colour.
    Gradient,
    /// Text with a coloured glow.
    Neon,
    /// Small, plain text with a soft shadow.
    Minimal,
}

impl SubtitleStyle {
    pub const ALL: [Self; 10] = [
        Self::Highlight,
        Self::Pop,
        Self::Bounce,
        Self::Typewriter,
        Self::Outline,
        Self::Box,
        Self::Glass,
        Self::Gradient,
        Self::Neon,
        Self::Minimal,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Highlight => "highlight",
            Self::Pop => "pop",
            Self::Bounce => "bounce",
            Self::Typewriter => "typewriter",
            Self::Outline => "outline",
            Self::Box => "box",
            Self::Glass => "glass",
            Self::Gradient => "gradient",
            Self::Neon => "neon",
            Self::Minimal => "minimal",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.as_str() == value)
    }

    /// The text and accent colours the style starts with.
    #[must_use]
    pub const fn colours(self) -> (&'static str, &'static str) {
        match self {
            Self::Highlight | Self::Bounce => ("#ffffff", "#ffd400"),
            Self::Pop => ("#ffffff", "#ff4fa3"),
            Self::Typewriter | Self::Outline | Self::Minimal => ("#ffffff", "#000000"),
            Self::Box => ("#ffffff", "#111111"),
            Self::Glass => ("#111111", "#ffffff"),
            Self::Gradient => ("#ffe259", "#ff4fa3"),
            Self::Neon => ("#ffffff", "#2ee6ff"),
        }
    }
}

/// How large burned captions are: `s`, `m` or `l`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SubtitleSize {
    #[serde(rename = "s")]
    Small,
    #[default]
    #[serde(rename = "m")]
    Medium,
    #[serde(rename = "l")]
    Large,
}

impl SubtitleSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "s",
            Self::Medium => "m",
            Self::Large => "l",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.as_str() == value)
    }

    /// The font size, in thousandths of the frame's shorter side.
    #[must_use]
    pub const fn permille(self) -> u32 {
        match self {
            Self::Small => 48,
            Self::Medium => 64,
            Self::Large => 84,
        }
    }
}

/// The look of one Caption run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleLook {
    pub style: SubtitleStyle,
    pub position: CaptionPlacement,
    pub size: SubtitleSize,
    /// The text colour, `#rrggbb`.
    pub color: String,
    /// The second colour: the spoken word, the box, the glow or the gradient's end. `#rrggbb`.
    pub accent: String,
}

impl SubtitleLook {
    /// A style at its own colours, at the bottom, medium size.
    #[must_use]
    pub fn of(style: SubtitleStyle) -> Self {
        let (color, accent) = style.colours();
        Self {
            style,
            position: CaptionPlacement::Bottom,
            size: SubtitleSize::Medium,
            color: color.to_owned(),
            accent: accent.to_owned(),
        }
    }
}

impl Default for SubtitleLook {
    fn default() -> Self {
        Self::of(SubtitleStyle::default())
    }
}

/// Whether `value` is a `#rrggbb` colour.
#[must_use]
pub fn is_hex_colour(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// One caption: its text, when it shows, and the words' times when they are known.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleLine {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTiming>,
}

impl SubtitleLine {
    /// The words this line shows, timed: its own when they still spell its text and fit inside
    /// it, else spread over the line by length.
    #[must_use]
    pub fn timed_words(&self) -> Vec<WordTiming> {
        let said: Vec<&str> = self.text.split_whitespace().collect();
        let fits = !self.words.is_empty()
            && self.words.len() == said.len()
            && self
                .words
                .iter()
                .zip(&said)
                .all(|(word, text)| word.text.trim() == *text)
            && self
                .words
                .windows(2)
                .all(|pair| pair[0].end_ms <= pair[1].start_ms)
            && self.words.iter().all(|word| {
                word.start_ms >= self.start_ms
                    && word.end_ms <= self.end_ms
                    && word.end_ms > word.start_ms
            });
        if fits {
            return self
                .words
                .iter()
                .map(|word| WordTiming::new(word.text.trim(), word.start_ms, word.end_ms))
                .collect();
        }
        spread_words(
            &self.text,
            self.start_ms,
            self.end_ms.saturating_sub(self.start_ms),
        )
    }
}

/// One word of a line as the API takes and gives it: times in seconds.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireWord {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// One line as the API takes and gives it: times in seconds, words optional.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<WireWord>>,
}

/// Why a caller's lines were refused, in words a caller can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    #[error("`lines` takes 1 to 600 lines.")]
    Count,
    #[error("Each line needs `text`, at most 200 characters.")]
    Text,
    #[error("A line has at most 60 `words`, each with text.")]
    Words,
    #[error("Line times are seconds from 0 to the clip's end, with `end` after `start`.")]
    Time,
    #[error("Lines must be in order, each starting at or after the end of the one before.")]
    Order,
}

/// Seconds to whole milliseconds, for a time from 0 to `max_ms`.
fn to_ms(seconds: f64, max_ms: u32) -> Option<u32> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let ms = (seconds * 1_000.0).round();
    // Finite, non-negative and checked against a `u32` bound first.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (ms <= f64::from(max_ms)).then_some(ms as u32)
}

/// Whole milliseconds to seconds, as the wire gives them.
#[must_use]
pub fn to_seconds(ms: u32) -> f64 {
    f64::from(ms) / 1_000.0
}

impl SubtitleLine {
    /// The line as the API gives it.
    #[must_use]
    pub fn wire(&self) -> WireLine {
        WireLine {
            start: to_seconds(self.start_ms),
            end: to_seconds(self.end_ms),
            text: self.text.clone(),
            words: (!self.words.is_empty()).then(|| {
                self.words
                    .iter()
                    .map(|word| WireWord {
                        text: word.text.clone(),
                        start: to_seconds(word.start_ms),
                        end: to_seconds(word.end_ms),
                    })
                    .collect()
            }),
        }
    }
}

/// A caller's lines, checked: text trimmed and bounded, times inside `max_ms`, in order and not
/// overlapping. A word whose times do not fit is kept: [`SubtitleLine::timed_words`] spreads the
/// line's words instead.
///
/// # Errors
///
/// The first [`LineError`].
pub fn lines_of(wire: &[WireLine], max_ms: u32) -> Result<Vec<SubtitleLine>, LineError> {
    if wire.is_empty() || wire.len() > MAX_LINES {
        return Err(LineError::Count);
    }
    let mut lines: Vec<SubtitleLine> = Vec::with_capacity(wire.len());
    for line in wire {
        let text = line.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || text.chars().count() > MAX_LINE_CHARS {
            return Err(LineError::Text);
        }
        let (Some(start_ms), Some(end_ms)) = (to_ms(line.start, max_ms), to_ms(line.end, max_ms))
        else {
            return Err(LineError::Time);
        };
        if end_ms <= start_ms {
            return Err(LineError::Time);
        }
        if lines.last().is_some_and(|last| start_ms < last.end_ms) {
            return Err(LineError::Order);
        }
        let given = line.words.as_deref().unwrap_or_default();
        if given.len() > MAX_LINE_WORDS {
            return Err(LineError::Words);
        }
        let mut words = Vec::with_capacity(given.len());
        for word in given {
            let said = word.text.trim();
            if said.is_empty() || said.chars().count() > MAX_LINE_CHARS {
                return Err(LineError::Words);
            }
            let (Some(start), Some(end)) = (to_ms(word.start, max_ms), to_ms(word.end, max_ms))
            else {
                return Err(LineError::Time);
            };
            words.push(WordTiming::new(said, start, end));
        }
        lines.push(SubtitleLine {
            start_ms,
            end_ms,
            text,
            words,
        });
    }
    Ok(lines)
}

/// Timed words for `text` said from `start_ms` for `span_ms`, each word's share of the span in
/// proportion to its length.
#[must_use]
pub fn spread_words(text: &str, start_ms: u32, span_ms: u32) -> Vec<WordTiming> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let total: usize = words.iter().map(|word| word.chars().count()).sum();
    if total == 0 {
        return Vec::new();
    }
    let total = u64::try_from(total).unwrap_or(u64::MAX);
    let mut seen = 0_u64;
    let at = |chars: u64| {
        let offset = u64::from(span_ms) * chars / total;
        start_ms.saturating_add(u32::try_from(offset).unwrap_or(span_ms))
    };
    words
        .into_iter()
        .map(|word| {
            let begin = at(seen);
            seen += u64::try_from(word.chars().count()).unwrap_or(0);
            WordTiming::new(word, begin, at(seen).max(begin + 1))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_and_sizes_round_trip() {
        for style in SubtitleStyle::ALL {
            assert_eq!(SubtitleStyle::parse(style.as_str()), Some(style));
            let (color, accent) = style.colours();
            assert!(is_hex_colour(color) && is_hex_colour(accent), "{style:?}");
        }
        for size in SubtitleSize::ALL {
            assert_eq!(SubtitleSize::parse(size.as_str()), Some(size));
        }
        assert!(SubtitleStyle::parse("karaoke").is_none());
        let look: SubtitleLook = serde_json::from_value(serde_json::json!({
            "style": "neon", "position": "top", "size": "l",
            "color": "#ffffff", "accent": "#2ee6ff"
        }))
        .expect("a look");
        assert_eq!(look.style, SubtitleStyle::Neon);
        assert_eq!(look.size, SubtitleSize::Large);
        assert_eq!(
            serde_json::to_value(SubtitleLook::default()).expect("serialise")["size"],
            "m"
        );
        assert!(is_hex_colour("#A0b1c2"));
        assert!(!is_hex_colour("#fff") && !is_hex_colour("ffffff0") && !is_hex_colour("#ggg000"));
    }

    #[test]
    fn a_line_keeps_its_words_until_its_text_changes() {
        let line = SubtitleLine {
            start_ms: 1_000,
            end_ms: 2_000,
            text: "Hola a todos".to_owned(),
            words: vec![
                WordTiming::new(" Hola", 1_000, 1_300),
                WordTiming::new("a", 1_400, 1_500),
                WordTiming::new("todos", 1_600, 1_900),
            ],
        };
        let kept = line.timed_words();
        assert_eq!(kept[0], WordTiming::new("Hola", 1_000, 1_300), "trimmed");
        assert_eq!(kept[2].end_ms, 1_900);

        let edited = SubtitleLine {
            text: "Hola a todas".to_owned(),
            ..line
        };
        let spread = edited.timed_words();
        assert_eq!(spread[0].start_ms, 1_000);
        assert_eq!(spread[1].start_ms, 1_400, "four of ten characters in");
        assert_eq!(spread[2].end_ms, 2_000);
        assert!(spread_words("  ", 0, 1_000).is_empty());
    }

    fn wire(start: f64, end: f64, text: &str) -> WireLine {
        WireLine {
            start,
            end,
            text: text.to_owned(),
            words: None,
        }
    }

    #[test]
    fn lines_are_checked_trimmed_and_read_in_milliseconds() {
        let mut first = wire(0.2, 1.25, "  Hello   there. ");
        first.words = Some(vec![
            WireWord {
                text: " Hello".to_owned(),
                start: 0.2,
                end: 0.6,
            },
            WireWord {
                text: "there.".to_owned(),
                start: 0.6,
                end: 1.2,
            },
        ]);
        let lines = lines_of(&[first, wire(1.25, 3.0, "Next.")], 10_000).expect("valid");
        assert_eq!(lines[0].text, "Hello there.");
        assert_eq!((lines[0].start_ms, lines[0].end_ms), (200, 1_250));
        assert_eq!(lines[0].words[0], WordTiming::new("Hello", 200, 600));
        assert_eq!(lines[1].wire(), wire(1.25, 3.0, "Next."));
        assert_eq!(lines[0].wire().words.map(|words| words.len()), Some(2));

        assert_eq!(lines_of(&[], 10_000), Err(LineError::Count));
        assert_eq!(
            lines_of(&[wire(0.0, 1.0, "  ")], 10_000),
            Err(LineError::Text)
        );
        assert_eq!(
            lines_of(&[wire(1.0, 1.0, "x")], 10_000),
            Err(LineError::Time)
        );
        assert_eq!(
            lines_of(&[wire(-1.0, 1.0, "x")], 10_000),
            Err(LineError::Time)
        );
        assert_eq!(
            lines_of(&[wire(0.0, 11.0, "x")], 10_000),
            Err(LineError::Time)
        );
        assert_eq!(
            lines_of(&[wire(0.0, f64::NAN, "x")], 10_000),
            Err(LineError::Time)
        );
        assert_eq!(
            lines_of(&[wire(0.0, 2.0, "a"), wire(1.5, 3.0, "b")], 10_000),
            Err(LineError::Order)
        );
        let long = "x".repeat(MAX_LINE_CHARS + 1);
        assert_eq!(
            lines_of(&[wire(0.0, 1.0, &long)], 10_000),
            Err(LineError::Text)
        );
    }
}
