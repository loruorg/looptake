//! A Caption run's burned subtitles: transcript words cut into lines, and the ASS file libass
//! draws them from in one of the ten looks of [`SubtitleStyle`].
//!
//! The file is sized to the clip (`PlayResX` and `PlayResY` are its frame), so a look reads the
//! same on a vertical and a wide clip. Lines are broken into rows here, by a character budget
//! from the frame width and the font size, and every event is placed with `\pos`, so libass never
//! wraps or moves a line on its own. The styles that follow the speech (highlight, pop, bounce)
//! write one event per spoken word; typewriter reveals letters with karaoke tags; the rest write
//! one event per line.
//!
//! Pure: the worker writes the file and [`crate::clip::ClipTool::burn`] runs `ffmpeg`.

use std::fmt::Write as _;

use looptake_core::CaptionPlacement;
use looptake_core::deck::{CaptionStyle, FontFamily};
use looptake_core::speech::WordTiming;
use looptake_core::subtitles::{SubtitleLine, SubtitleLook, SubtitleStyle};

use crate::captions::{CaptionScript, CueLimits};
use crate::clip::{ass_time, font_name};

/// The share of the frame width a row may fill.
const ROW_WIDTH_PERMILLE: u32 = 860;

/// The average advance of a caption glyph, in thousandths of the font size.
const GLYPH_PERMILLE: u32 = 580;

/// The fewest and most characters a row holds, whatever the frame.
const MIN_ROW_CHARS: usize = 8;
const MAX_ROW_CHARS: usize = 42;

/// Caption lines from a transcript's words: one line per cue, cut by the caption renderer's
/// karaoke limits, so a line is short enough to light one word at a time. Words out of order
/// start where the one before ends; a word left with no length is dropped.
#[must_use]
pub fn lines_from_words(words: Vec<WordTiming>) -> Vec<SubtitleLine> {
    let mut ordered: Vec<WordTiming> = Vec::with_capacity(words.len());
    for word in words {
        let text = word.text.trim();
        let start = ordered
            .last()
            .map_or(word.start_ms, |last| word.start_ms.max(last.end_ms));
        if !text.is_empty() && word.end_ms > start {
            ordered.push(WordTiming::new(text, start, word.end_ms));
        }
    }
    let Ok(script) = CaptionScript::new(ordered) else {
        return Vec::new();
    };
    script
        .cues_with(CueLimits::for_style(CaptionStyle::Karaoke))
        .into_iter()
        .map(|cue| {
            let words: Vec<WordTiming> = cue
                .words()
                .map(|word| WordTiming::new(word.text.clone(), word.start_ms, word.end_ms))
                .collect();
            SubtitleLine {
                start_ms: cue.start_ms,
                end_ms: cue.end_ms,
                text: words
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                words,
            }
        })
        .collect()
}

/// `#rrggbb` to the ASS colour `&HAABBGGRR` at `alpha` (0 opaque, 255 clear).
fn colour(hex: &str, alpha: u8) -> String {
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return format!("&H{alpha:02X}FFFFFF");
    }
    format!(
        "&H{alpha:02X}{}{}{}",
        hex[4..6].to_ascii_uppercase(),
        hex[2..4].to_ascii_uppercase(),
        hex[0..2].to_ascii_uppercase()
    )
}

/// `#rrggbb` as an override colour: `&HBBGGRR&`.
fn tag_colour(hex: &str) -> String {
    let full = colour(hex, 0);
    format!("&H{}&", &full[4..])
}

/// `#rrggbb` to its three channels.
fn channels(hex: &str) -> [u8; 3] {
    let hex = hex.trim_start_matches('#');
    let channel = |at: usize| {
        hex.get(at..at + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .unwrap_or(255)
    };
    [channel(0), channel(2), channel(4)]
}

/// The colour `step` of `steps` along the way from `from` to `to`, as `#rrggbb`.
fn blend(from: &str, to: &str, step: usize, steps: usize) -> String {
    let (a, b) = (channels(from), channels(to));
    let span = steps.max(1);
    let mut out = String::from("#");
    for (x, y) in a.into_iter().zip(b) {
        let value =
            (usize::from(x) * (span - step.min(span)) + usize::from(y) * step.min(span)) / span;
        let _ = write!(out, "{value:02x}");
    }
    out
}

/// Text safe inside an ASS event: no override blocks, no escapes, no line breaks.
fn plain(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '{' => '(',
            '}' => ')',
            '\\' => '/',
            '\n' | '\r' | '\t' => ' ',
            other => other,
        })
        .collect()
}

/// Where and how large a look draws, for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frame {
    width: u32,
    height: u32,
    /// The font size, in pixels of the frame.
    size: u32,
    /// The `\an` alignment and the point it pins.
    align: u8,
    x: u32,
    y: u32,
    /// The most characters a row holds.
    row_chars: usize,
}

impl Frame {
    fn of(look: &SubtitleLook, width: u32, height: u32) -> Self {
        let short = width.min(height);
        let scale = match look.style {
            SubtitleStyle::Minimal => 75,
            SubtitleStyle::Typewriter => 85,
            _ => 100,
        };
        let size = (short * look.size.permille() / 1_000 * scale / 100).max(12);
        let tall = height > width;
        let (align, y) = match look.position {
            CaptionPlacement::Top => (8, height * if tall { 14 } else { 8 } / 100),
            CaptionPlacement::Middle => (5, height / 2),
            CaptionPlacement::Bottom => (2, height * if tall { 78 } else { 90 } / 100),
        };
        let room = width * ROW_WIDTH_PERMILLE / 1_000;
        let glyph = (size * GLYPH_PERMILLE / 1_000).max(1);
        let row_chars = usize::try_from(room / glyph)
            .unwrap_or(MAX_ROW_CHARS)
            .clamp(MIN_ROW_CHARS, MAX_ROW_CHARS);
        Self {
            width,
            height,
            size,
            align,
            x: width / 2,
            y,
            row_chars,
        }
    }

    /// `\anN\pos(x,y)`.
    fn pin(&self) -> String {
        format!("\\an{}\\pos({},{})", self.align, self.x, self.y)
    }
}

/// The words of a line in rows of at most `row_chars` characters, as word indices. A word
/// longer than a row gets a row of its own.
fn rows(words: &[WordTiming], row_chars: usize) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut width = 0_usize;
    for (index, word) in words.iter().enumerate() {
        let length = word.text.chars().count();
        match rows.last_mut() {
            Some(row) if width + 1 + length <= row_chars => {
                row.push(index);
                width += 1 + length;
            }
            _ => {
                rows.push(vec![index]);
                width = length;
            }
        }
    }
    rows
}

/// The rows joined, each word drawn by `draw(index, word)`.
fn compose(
    words: &[WordTiming],
    rows: &[Vec<usize>],
    mut draw: impl FnMut(usize, &str) -> String,
) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|index| draw(*index, &plain(&words[*index].text)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\\N")
}

/// The `[V4+ Styles]` line for a look: font, size, colours and border.
fn style_line(look: &SubtitleLook, frame: &Frame) -> String {
    let size = frame.size;
    let outline = (size / 14).max(2);
    let display = font_name(FontFamily::Display);
    let body = font_name(FontFamily::Body);
    let mono = font_name(FontFamily::Mono);
    let black = colour("#000000", 0);
    let shade = colour("#000000", 0x80);
    let text = colour(&look.color, 0);
    // Font, primary, secondary, outline, back, bold, border style, outline, shadow.
    let (font, primary, secondary, edge, back, bold, border, width, shadow) = match look.style {
        SubtitleStyle::Highlight | SubtitleStyle::Pop | SubtitleStyle::Bounce => (
            display,
            text.clone(),
            text,
            black,
            shade,
            1,
            1,
            outline * 4 / 3,
            2,
        ),
        SubtitleStyle::Typewriter => (
            mono,
            text,
            colour(&look.color, 0xFF),
            colour(&look.accent, 0),
            shade,
            1,
            1,
            outline,
            0,
        ),
        SubtitleStyle::Outline => (
            display,
            text.clone(),
            text,
            colour(&look.accent, 0),
            shade,
            1,
            1,
            (size / 7).max(3),
            0,
        ),
        SubtitleStyle::Box => (
            display,
            text.clone(),
            text,
            colour(&look.accent, 0),
            colour(&look.accent, 0),
            1,
            3,
            (size / 4).max(4),
            0,
        ),
        SubtitleStyle::Glass => (
            body,
            text.clone(),
            text,
            colour(&look.accent, 0x50),
            colour(&look.accent, 0xFF),
            1,
            3,
            (size * 3 / 10).max(4),
            0,
        ),
        SubtitleStyle::Gradient => (
            display,
            text.clone(),
            text,
            colour("#000000", 0x30),
            shade,
            1,
            1,
            (outline * 3 / 4).max(1),
            2,
        ),
        SubtitleStyle::Neon => (
            display,
            text.clone(),
            text,
            colour(&look.accent, 0),
            shade,
            1,
            1,
            (outline / 2).max(1),
            0,
        ),
        SubtitleStyle::Minimal => (
            body,
            text.clone(),
            text,
            black,
            colour(&look.accent, 0x60),
            0,
            1,
            0,
            (size / 24).max(1),
        ),
    };
    format!(
        "Style: Cap,{font},{size},{primary},{secondary},{edge},{back},{bold},0,0,0,100,100,0,0,\
         {border},{width},{shadow},{align},0,0,0,1",
        align = frame.align,
    )
}

/// The events of one line in `look`.
#[allow(clippy::too_many_lines)]
fn events(line: &SubtitleLine, look: &SubtitleLook, frame: &Frame, out: &mut String) {
    let words = line.timed_words();
    if words.is_empty() {
        return;
    }
    let rows = rows(&words, frame.row_chars);
    let pin = frame.pin();
    let colour_tag = tag_colour(&look.color);
    let accent_tag = tag_colour(&look.accent);
    let mut event = |layer: u8, start: u32, end: u32, text: &str| {
        let _ = writeln!(
            out,
            "Dialogue: {layer},{},{},Cap,,0,0,0,,{text}",
            ass_time(start),
            ass_time(end.max(start + 10))
        );
    };
    match look.style {
        SubtitleStyle::Highlight | SubtitleStyle::Pop | SubtitleStyle::Bounce => {
            let rise = frame.size / 2;
            for (active, word) in words.iter().enumerate() {
                let start = if active == 0 {
                    line.start_ms
                } else {
                    word.start_ms
                };
                let end = words
                    .get(active + 1)
                    .map_or(line.end_ms, |next| next.start_ms);
                let body = compose(&words, &rows, |index, text| {
                    if index == active {
                        match look.style {
                            SubtitleStyle::Pop => format!(
                                "{{\\c{accent_tag}\\fscx70\\fscy70\\t(0,120,\\fscx100\\fscy100)}}\
                                 {text}{{\\c{colour_tag}\\fscx100\\fscy100}}"
                            ),
                            SubtitleStyle::Bounce => format!(
                                "{{\\c{accent_tag}\\t(0,90,\\fscx118\\fscy118)\
                                 \\t(90,220,\\fscx108\\fscy108)}}{text}\
                                 {{\\c{colour_tag}\\fscx100\\fscy100}}"
                            ),
                            _ => format!("{{\\c{accent_tag}}}{text}{{\\c{colour_tag}}}"),
                        }
                    } else if index > active && look.style == SubtitleStyle::Pop {
                        // Unsaid words keep their place, so the row does not shift as it fills.
                        format!("{{\\alpha&HFF&}}{text}{{\\alpha&H00&}}")
                    } else {
                        text.to_owned()
                    }
                });
                let place = if active == 0 && look.style == SubtitleStyle::Bounce {
                    format!(
                        "\\an{}\\move({x},{},{x},{},0,160)\\fad(120,0)",
                        frame.align,
                        frame.y + rise,
                        frame.y,
                        x = frame.x,
                    )
                } else {
                    pin.clone()
                };
                event(0, start, end, &format!("{{{place}}}{body}"));
            }
        }
        SubtitleStyle::Typewriter => {
            // Each word's letters are typed over the time it is said; the pause before a word
            // is spent on the space in front of it. Times are centiseconds from the line's start.
            let at = |ms: u32| ms.saturating_sub(line.start_ms) / 10;
            let mut typed = 0_u32;
            let mut body = String::new();
            let first = at(words[0].start_ms);
            if first > 0 {
                let _ = write!(body, "{{\\k{first}}}");
                typed = first;
            }
            for (row_index, row) in rows.iter().enumerate() {
                if row_index > 0 {
                    body.push_str("\\N");
                }
                for (position, index) in row.iter().enumerate() {
                    let word = &words[*index];
                    let letters: Vec<char> = plain(&word.text).chars().collect();
                    if position > 0 || row_index > 0 {
                        let gap = at(word.start_ms).saturating_sub(typed);
                        typed += gap;
                        if position > 0 {
                            let _ = write!(body, "{{\\ko{gap}}} ");
                        } else if gap > 0 {
                            let _ = write!(body, "{{\\k{gap}}}");
                        }
                    }
                    let begin = at(word.start_ms).max(typed);
                    let span = at(word.end_ms).saturating_sub(begin);
                    let count = u32::try_from(letters.len()).unwrap_or(1).max(1);
                    for (n, letter) in letters.iter().enumerate() {
                        let n = u32::try_from(n).unwrap_or(0) + 1;
                        let due = begin + span * n / count;
                        let step = due.saturating_sub(typed);
                        typed += step;
                        let _ = write!(body, "{{\\ko{step}}}{letter}");
                    }
                }
            }
            event(0, line.start_ms, line.end_ms, &format!("{{{pin}}}{body}"));
        }
        SubtitleStyle::Gradient => {
            let letters: usize = rows
                .iter()
                .flatten()
                .map(|index| words[*index].text.chars().count())
                .sum();
            let mut seen = 0_usize;
            let body = compose(&words, &rows, |_, text| {
                let mut shaded = String::new();
                for letter in text.chars() {
                    let shade = blend(&look.color, &look.accent, seen, letters.saturating_sub(1));
                    seen += 1;
                    let _ = write!(shaded, "{{\\c{}}}{letter}", tag_colour(&shade));
                }
                shaded
            });
            event(
                0,
                line.start_ms,
                line.end_ms,
                &format!("{{{pin}\\fad(80,60)}}{body}"),
            );
        }
        SubtitleStyle::Neon => {
            let body = compose(&words, &rows, |_, text| text.to_owned());
            let glow = (frame.size / 6).max(3);
            let blur = (frame.size / 8).max(2);
            event(
                0,
                line.start_ms,
                line.end_ms,
                &format!(
                    "{{{pin}\\fad(80,60)\\bord{glow}\\blur{blur}\\3c{accent_tag}\\c{accent_tag}\
                     \\1a&H60&}}{body}"
                ),
            );
            event(
                1,
                line.start_ms,
                line.end_ms,
                &format!("{{{pin}\\fad(80,60)\\blur1}}{body}"),
            );
        }
        SubtitleStyle::Outline
        | SubtitleStyle::Box
        | SubtitleStyle::Glass
        | SubtitleStyle::Minimal => {
            let body = compose(&words, &rows, |_, text| text.to_owned());
            event(
                0,
                line.start_ms,
                line.end_ms,
                &format!("{{{pin}\\fad(80,60)}}{body}"),
            );
        }
    }
}

/// The ASS file that burns `lines` into a `width` x `height` clip in `look`. `None` with nothing
/// to burn.
#[must_use]
pub fn styled_ass(
    lines: &[SubtitleLine],
    look: &SubtitleLook,
    width: u32,
    height: u32,
) -> Option<String> {
    if lines.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let frame = Frame::of(look, width, height);
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nWrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n{}\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        frame.width,
        frame.height,
        style_line(look, &frame),
    );
    for line in lines {
        events(line, look, &frame, &mut out);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::subtitles::SubtitleSize;

    fn line() -> SubtitleLine {
        SubtitleLine {
            start_ms: 1_000,
            end_ms: 2_400,
            text: "Stop doing this.".to_owned(),
            words: vec![
                WordTiming::new("Stop", 1_000, 1_300),
                WordTiming::new("doing", 1_350, 1_700),
                WordTiming::new("this.", 1_800, 2_200),
            ],
        }
    }

    fn dialogue(ass: &str) -> Vec<&str> {
        ass.lines()
            .filter(|line| line.starts_with("Dialogue"))
            .collect()
    }

    #[test]
    fn transcript_words_become_short_ordered_lines() {
        let words = vec![
            WordTiming::new(" Okay,", 0, 400),
            WordTiming::new("so", 300, 600),
            WordTiming::new(" ", 600, 700),
            WordTiming::new("here's", 700, 1_000),
            WordTiming::new("the", 1_000, 1_100),
            WordTiming::new("plan.", 1_100, 1_500),
            WordTiming::new("First", 2_500, 2_900),
            WordTiming::new("we", 2_900, 3_000),
            WordTiming::new("ship.", 3_000, 3_400),
        ];
        let lines = lines_from_words(words);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].text, "Okay, so here's the plan.");
        assert_eq!(lines[0].words[1], WordTiming::new("so", 400, 600));
        assert_eq!(lines[1].text, "First we ship.");
        assert!(lines[0].end_ms <= lines[1].start_ms);
        for line in &lines {
            assert_eq!(line.timed_words(), line.words, "the words fit their line");
        }
        assert!(lines_from_words(Vec::new()).is_empty());
    }

    #[test]
    fn every_style_writes_a_file_sized_to_the_clip() {
        for style in SubtitleStyle::ALL {
            let look = SubtitleLook::of(style);
            let ass = styled_ass(&[line()], &look, 720, 1280).expect("a file");
            assert!(ass.contains("PlayResX: 720\nPlayResY: 1280"), "{style:?}");
            assert!(!dialogue(&ass).is_empty(), "{style:?}");
            assert!(
                ass.contains("\\pos(360,998)") || ass.contains("\\move("),
                "{style:?}"
            );
        }
        assert!(styled_ass(&[], &SubtitleLook::default(), 720, 1280).is_none());
        assert!(styled_ass(&[line()], &SubtitleLook::default(), 0, 1280).is_none());
    }

    #[test]
    fn highlight_lights_each_word_in_the_accent_as_it_is_said() {
        let mut look = SubtitleLook::of(SubtitleStyle::Highlight);
        look.accent = "#ff0066".to_owned();
        let ass = styled_ass(&[line()], &look, 1080, 1920).expect("a file");
        let events = dialogue(&ass);
        assert_eq!(events.len(), 3);
        assert!(events[0].starts_with("Dialogue: 0,0:00:01.00,0:00:01.35,Cap"));
        assert!(events[0].contains("{\\c&H6600FF&}Stop{\\c&HFFFFFF&} doing this."));
        assert!(events[2].contains("doing {\\c&H6600FF&}this."));
        assert!(
            events[2].contains(",0:00:01.80,0:00:02.40,"),
            "held to the line's end"
        );
        assert!(ass.contains("Style: Cap,Bricolage Grotesque 96pt ExtraBold,69,&H00FFFFFF"));
    }

    #[test]
    fn pop_hides_the_words_still_to_come_and_bounce_rises_in() {
        let pop = styled_ass(&[line()], &SubtitleLook::of(SubtitleStyle::Pop), 720, 1280)
            .expect("a file");
        let events = dialogue(&pop);
        assert!(events[0].contains("{\\alpha&HFF&}doing{\\alpha&H00&}"));
        assert!(events[0].contains("\\fscx70\\fscy70\\t(0,120,\\fscx100\\fscy100)"));
        assert!(
            !events[2].contains("alpha&HFF&"),
            "every word is out by the last"
        );
        let bounce = styled_ass(
            &[line()],
            &SubtitleLook::of(SubtitleStyle::Bounce),
            720,
            1280,
        )
        .expect("a file");
        let events = dialogue(&bounce);
        assert!(
            events[0].contains("\\move(360,1021,360,998,0,160)"),
            "{}",
            events[0]
        );
        assert!(events[1].contains("\\pos(360,998)"));
    }

    #[test]
    fn typewriter_types_each_letter_while_its_word_is_said() {
        let look = SubtitleLook::of(SubtitleStyle::Typewriter);
        let ass = styled_ass(&[line()], &look, 720, 1280).expect("a file");
        let events = dialogue(&ass);
        assert_eq!(events.len(), 1);
        assert!(ass.contains("Style: Cap,JetBrains Mono,"));
        assert!(
            ass.contains(",&H00FFFFFF,&HFFFFFFFF,"),
            "unrevealed letters are clear"
        );
        // "Stop" is said from 0 to 30 cs: a letter every 7 or 8.
        assert!(
            events[0].contains("{\\ko7}S{\\ko8}t{\\ko7}o{\\ko8}p{\\ko5} {\\ko7}d"),
            "{}",
            events[0]
        );
        let total: u32 = events[0]
            .split("\\ko")
            .skip(1)
            .filter_map(|part| part.split('}').next()?.parse::<u32>().ok())
            .sum();
        assert_eq!(total, 120, "the last letter lands as the last word ends");
    }

    #[test]
    fn the_static_looks_set_their_border_and_colours() {
        let mut boxed = SubtitleLook::of(SubtitleStyle::Box);
        boxed.accent = "#112233".to_owned();
        let ass = styled_ass(&[line()], &boxed, 720, 1280).expect("a file");
        assert!(
            ass.contains(",&H00332211,&H00332211,1,0,0,0,100,100,0,0,3,"),
            "{ass}"
        );
        let neon = styled_ass(&[line()], &SubtitleLook::of(SubtitleStyle::Neon), 720, 1280)
            .expect("a file");
        let events = dialogue(&neon);
        assert_eq!(events.len(), 2, "a glow under the crisp text");
        assert!(events[0].starts_with("Dialogue: 0,") && events[1].starts_with("Dialogue: 1,"));
        assert!(events[0].contains("\\blur5\\3c&HFFE62E&"));
        let mut gradient = SubtitleLook::of(SubtitleStyle::Gradient);
        gradient.color = "#000000".to_owned();
        gradient.accent = "#ffffff".to_owned();
        let ass = styled_ass(&[line()], &gradient, 720, 1280).expect("a file");
        let event = dialogue(&ass)[0];
        assert!(event.contains("{\\c&H000000&}S"), "{event}");
        assert!(event.contains("{\\c&HFFFFFF&}."), "{event}");
        let mut top = SubtitleLook::of(SubtitleStyle::Minimal);
        top.position = CaptionPlacement::Top;
        top.size = SubtitleSize::Small;
        let ass = styled_ass(&[line()], &top, 1920, 1080).expect("a file");
        assert!(ass.contains("Style: Cap,Instrument Sans,38,"), "{ass}");
        assert!(dialogue(&ass)[0].contains("\\an8\\pos(960,86)"));
    }

    #[test]
    fn long_lines_break_into_rows_and_text_cannot_inject_tags() {
        let line = SubtitleLine {
            start_ms: 0,
            end_ms: 3_000,
            text: "This {\\b1} line is long enough that it takes three rows on a phone".to_owned(),
            words: Vec::new(),
        };
        let ass = styled_ass(
            &[line],
            &SubtitleLook::of(SubtitleStyle::Outline),
            720,
            1280,
        )
        .expect("a file");
        let event = dialogue(&ass)[0];
        assert!(event.contains("(/b1)"), "{event}");
        assert_eq!(event.matches("\\N").count(), 2, "{event}");
    }
}
