//! Fitting a composed deck to its voice-over.
//!
//! Each slide starts just before the spoken word that names it, each delayed box enters on its own
//! word, and the deck ends a moment after the last word. Times come from the synthesiser's word
//! timings, never from a reading rate, so no drift builds up across the deck.
//!
//! A slide's new content is what enters on it: boxes with an entrance or a delay. Boxes that share
//! a delay form one group; the group at delay zero is the slide's key visual and stays on the
//! slide edge, and a delayed group (a body line, a ranked row) moves to its own word. Groups on one
//! slide are searched independently, so rows of a ranking enter in the order they are spoken,
//! whatever order the deck lists them in. Slides are searched in order, each after the words the
//! previous one matched, so a word the hook already used is not matched again.
//!
//! Where a slide's words cannot be found, its edge is interpolated between the slides that were;
//! where none can, the deck is stretched to the voice ([`fit_deck`]).

use looptake_core::deck::{Deck, Enter, EnterKind, Slide};
use looptake_core::speech::WordTiming;

use super::ENTER_STAT;

/// How long before its word a visual lands. The eye is a little ahead of the ear.
pub const LEAD_MS: u32 = 120;

/// How long the deck runs past the last word, so the last word is not cut off.
pub const TAIL_MS: u32 = 400;

/// How long the deck runs past the voice when there are no word timings to anchor to.
pub const UNTIMED_TAIL_MS: u32 = 600;

/// Shortest slide anchoring produces. A slide edge closer than this to the previous one is
/// treated as not found, since two edges that close are one beat matched twice.
const MIN_BEAT_MS: u32 = 600;

/// A match this many words into its sentence moves the slide edge back to the sentence start, so
/// the beat starts with the sentence ("Step two, press in two drops") and the match itself lands
/// just after.
const SNAP_WORDS: usize = 5;

/// A delay shorter than this is no delay: the box enters with its slide.
const MIN_DELAY_MS: u32 = 200;

/// A delayed box must stay on screen at least this long, or its match is treated as wrong.
const MIN_SHOWN_MS: u32 = 400;

/// How many unmatched content words a match may span beyond its own length.
const SLACK: usize = 4;

/// The hook must be matched within this many opening sentences, or the match is a coincidence.
const HOOK_SENTENCES: usize = 2;

/// Shortest count worth watching. Below this the figure pops instead.
const COUNT_MIN_MS: u32 = 1_200;

/// Longest count. A count that runs longer than this reads as slow, not as building up.
const COUNT_MAX_MS: u32 = 2_400;

/// The hold a count needs after it lands when its figure is not found in the voice.
const COUNT_HOLD_MS: u32 = 800;

/// How a deck was fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitted {
    /// Slide edges and delays come from the spoken words. `anchored` of the `slides` were found;
    /// the others were interpolated between them.
    Speech {
        /// Slides whose edge is on a spoken word, the first slide included.
        anchored: usize,
        /// Slides in the deck.
        slides: usize,
    },
    /// No slide after the first was found: the deck was stretched to the voice's length.
    Proportional,
}

/// Fit a composed deck to the voice-over whose words are `words`.
///
/// `speech_ms` is the length of the audio, used only when `words` is empty. The deck is left
/// valid: a result that would not validate falls back to [`fit_deck`].
pub fn anchor_to_speech(deck: &mut Deck, words: &[WordTiming], speech_ms: u32) -> Fitted {
    let Some(last) = words.last() else {
        fit_deck(deck, speech_ms.saturating_add(UNTIMED_TAIL_MS));
        return Fitted::Proportional;
    };
    let end_ms = last.end_ms.saturating_add(TAIL_MS);
    let mut anchored = deck.clone();
    match anchor(&mut anchored, words, end_ms) {
        Some(fitted) if anchored.validate().is_ok() => {
            *deck = anchored;
            fitted
        }
        _ => {
            fit_deck(deck, end_ms);
            Fitted::Proportional
        }
    }
}

/// Stretch or squeeze a deck to `duration_ms`, slide edges and box delays alike. Leaves it alone
/// when the result would not validate.
pub fn fit_deck(deck: &mut Deck, duration_ms: u32) {
    let from = deck.duration_ms;
    if from == 0 || duration_ms == 0 || from == duration_ms {
        return;
    }
    let scale = |t: u32| -> u32 {
        u32::try_from(u64::from(t) * u64::from(duration_ms) / u64::from(from)).unwrap_or(u32::MAX)
    };
    let mut fitted = deck.clone();
    fitted.duration_ms = duration_ms;
    for slide in &mut fitted.slides {
        slide.start_ms = scale(slide.start_ms);
        slide.end_ms = scale(slide.end_ms);
        for text_box in &mut slide.boxes {
            text_box.enter.at_ms = scale(text_box.enter.at_ms);
        }
    }
    if let Some(last) = fitted.slides.last_mut() {
        last.end_ms = duration_ms;
    }
    if fitted.validate().is_ok() {
        *deck = fitted;
    }
}

/// One group of boxes that enter together, and where its words were heard.
#[derive(Debug)]
struct Group {
    /// The delay the composer gave it.
    at_ms: u32,
    /// Indices into the slide's boxes.
    boxes: Vec<usize>,
    hit: Option<Hit>,
}

/// Anchor `deck` in place, or `None` when nothing after the first slide could be found.
fn anchor(deck: &mut Deck, words: &[WordTiming], end_ms: u32) -> Option<Fitted> {
    let heard = hear(words);
    let sentence_of = sentence_starts(words);
    let hook_until = hook_limit(&heard, words);

    let mut cursor = 0;
    // The first word no earlier slide has matched: a sentence that starts before it belongs to
    // the previous beat, so a slide edge never snaps back into it.
    let mut claimed_word = 0;
    let mut edges: Vec<Option<u32>> = Vec::with_capacity(deck.slides.len());
    let mut groups: Vec<Vec<Group>> = Vec::with_capacity(deck.slides.len());
    let mut previous_edge: u32 = 0;
    for (index, slide) in deck.slides.iter().enumerate() {
        let until = if index == 0 { hook_until } else { heard.len() };
        let mut slide_groups = entering_groups(slide);
        for group in &mut slide_groups {
            let texts: Vec<&str> = group
                .boxes
                .iter()
                .filter_map(|&b| slide.boxes.get(b).map(|text_box| text_box.text.as_str()))
                .collect();
            group.hit = find(&heard, &targets(&texts), cursor, until);
        }
        let edge = if index == 0 {
            Some(0)
        } else {
            let bounds = Bounds {
                claimed_word,
                earliest: previous_edge.saturating_add(MIN_BEAT_MS),
                latest: end_ms.saturating_sub(MIN_BEAT_MS),
            };
            slide_groups
                .iter()
                .filter_map(|g| g.hit.as_ref().map(|hit| heard[hit.first].word))
                .min()
                .and_then(|word| edge_for(word, words, &sentence_of, &bounds))
        };
        if let Some(next) = slide_groups
            .iter()
            .filter_map(|g| g.hit.as_ref().map(|hit| hit.last + 1))
            .max()
        {
            cursor = next;
            claimed_word = heard[next - 1].last_word + 1;
        }
        if let Some(edge) = edge {
            previous_edge = edge;
        }
        edges.push(edge);
        groups.push(slide_groups);
    }

    let found = edges.iter().skip(1).filter(|edge| edge.is_some()).count();
    if found == 0 && deck.slides.len() > 1 {
        return None;
    }
    let original: Vec<(u32, u32)> = deck
        .slides
        .iter()
        .map(|slide| (slide.start_ms, slide.end_ms))
        .collect();
    let edges = interpolate(&edges, &original, end_ms);

    for (index, slide) in deck.slides.iter_mut().enumerate() {
        let start = edges[index];
        let end = edges.get(index + 1).copied().unwrap_or(end_ms);
        let (old_start, old_end) = original[index];
        let old_len = old_end.saturating_sub(old_start).max(1);
        let new_len = end.saturating_sub(start);
        for group in &groups[index] {
            let heard_at = group
                .hit
                .as_ref()
                .map(|hit| words[heard[hit.first].word].start_ms);
            let delay = if group.at_ms == 0 {
                0
            } else {
                heard_at
                    .map(|ms| ms.saturating_sub(LEAD_MS).saturating_sub(start))
                    .filter(|delay| delay.saturating_add(MIN_SHOWN_MS) <= new_len)
                    .map_or_else(
                        || proportional(group.at_ms, new_len, old_len),
                        |delay| if delay < MIN_DELAY_MS { 0 } else { delay },
                    )
            };
            for &b in &group.boxes {
                let Some(text_box) = slide.boxes.get_mut(b) else {
                    continue;
                };
                text_box.enter.at_ms = delay;
                if text_box.enter.kind == EnterKind::Count {
                    let lands = group
                        .hit
                        .as_ref()
                        .and_then(|hit| hit.number)
                        .map(|q| words[heard[q].last_word].end_ms);
                    let from = start.saturating_add(delay);
                    let available = lands.map_or_else(
                        || new_len.saturating_sub(delay).saturating_sub(COUNT_HOLD_MS),
                        |ms| ms.saturating_sub(from),
                    );
                    text_box.enter = if available >= COUNT_MIN_MS {
                        Enter {
                            dur_ms: available.min(COUNT_MAX_MS),
                            ..text_box.enter
                        }
                    } else {
                        ENTER_STAT.at(delay)
                    };
                }
            }
        }
        slide.start_ms = start;
        slide.end_ms = end;
    }
    deck.duration_ms = end_ms;
    Some(Fitted::Speech {
        anchored: found + 1,
        slides: deck.slides.len(),
    })
}

/// A delay scaled with its slide.
fn proportional(at_ms: u32, new_len: u32, old_len: u32) -> u32 {
    u32::try_from(u64::from(at_ms) * u64::from(new_len) / u64::from(old_len.max(1)))
        .unwrap_or(u32::MAX)
}

/// Where a slide edge may go.
struct Bounds {
    /// The first word earlier slides have not matched.
    claimed_word: usize,
    /// No earlier than a beat after the previous edge.
    earliest: u32,
    /// No later than a beat before the end.
    latest: u32,
}

/// The slide edge for a match on word `word`, or `None` when it would leave the previous slide or
/// this one shorter than a beat.
fn edge_for(
    word: usize,
    words: &[WordTiming],
    sentence_of: &[usize],
    bounds: &Bounds,
) -> Option<u32> {
    let at = |w: usize| words[w].start_ms.saturating_sub(LEAD_MS);
    let sentence = sentence_of.get(word).copied().unwrap_or(word);
    let snapped = (word - sentence <= SNAP_WORDS && sentence >= bounds.claimed_word)
        .then(|| at(sentence))
        .filter(|edge| *edge >= bounds.earliest);
    snapped
        .or_else(|| Some(at(word)).filter(|edge| *edge >= bounds.earliest))
        .filter(|edge| *edge <= bounds.latest)
}

/// Fill in the edges that were not found, keeping each run's original proportions between the
/// found edges either side of it (or the deck's new end).
fn interpolate(edges: &[Option<u32>], original: &[(u32, u32)], end_ms: u32) -> Vec<u32> {
    let old_end = original.last().map_or(0, |(_, end)| *end);
    let mut out = Vec::with_capacity(edges.len());
    let mut index = 0;
    while index < edges.len() {
        if let Some(edge) = edges[index] {
            out.push(edge);
            index += 1;
            continue;
        }
        // A run of missing edges, between the found edge before it and the next found one (or
        // the end of the deck). The first edge is always found (it is zero), so a run always has
        // an edge before it.
        let before = index.saturating_sub(1);
        let next = (index..edges.len()).find(|&i| edges[i].is_some());
        let (to_new, to_old) = next.map_or((end_ms, old_end), |i| {
            (edges[i].unwrap_or(end_ms), original[i].0)
        });
        let from_new = out.get(before).copied().unwrap_or(0);
        let from_old = original.get(before).map_or(0, |(start, _)| *start);
        let span_old = u64::from(to_old.saturating_sub(from_old).max(1));
        let span_new = u64::from(to_new.saturating_sub(from_new));
        let run = next.unwrap_or(edges.len()) - index;
        for (start, _) in original.iter().skip(index).take(run) {
            let into = u64::from(start.saturating_sub(from_old));
            let offset = u32::try_from(into * span_new / span_old).unwrap_or(u32::MAX);
            out.push(from_new.saturating_add(offset));
        }
        index = next.unwrap_or(edges.len());
    }
    out
}

/// The boxes that arrive on a slide, grouped by delay, in order of delay.
fn entering_groups(slide: &Slide) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (index, text_box) in slide.boxes.iter().enumerate() {
        let enter = text_box.enter;
        if enter.kind == EnterKind::None && enter.at_ms == 0 {
            continue;
        }
        match groups.iter_mut().find(|g| g.at_ms == enter.at_ms) {
            Some(group) => group.boxes.push(index),
            None => groups.push(Group {
                at_ms: enter.at_ms,
                boxes: vec![index],
                hit: None,
            }),
        }
    }
    groups.sort_by_key(|g| g.at_ms);
    groups
}

/// For each word, the index of the first word of its sentence.
fn sentence_starts(words: &[WordTiming]) -> Vec<usize> {
    let mut out = Vec::with_capacity(words.len());
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        out.push(start);
        if word.ends_sentence() {
            start = index + 1;
        }
    }
    out
}

/// One past the last heard token of the opening [`HOOK_SENTENCES`] sentences.
fn hook_limit(heard: &[Heard], words: &[WordTiming]) -> usize {
    let mut sentences = 0;
    let mut last_word = words.len();
    for (index, word) in words.iter().enumerate() {
        if word.ends_sentence() {
            sentences += 1;
            if sentences == HOOK_SENTENCES {
                last_word = index;
                break;
            }
        }
    }
    heard
        .iter()
        .position(|h| h.word > last_word)
        .unwrap_or(heard.len())
}

// ---------------------------------------------------------------------------------------------
// Words
// ---------------------------------------------------------------------------------------------

/// A normalised word: a number, or a lower-case, singular content word.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A number, in canonical decimal: `120`, `4.8`. Spelled-out numbers are read into digits.
    Number(String),
    /// Anything else, after synonyms and a plural `s` are folded.
    Word(String),
}

impl Token {
    /// Whether two tokens name the same thing. Words match on a shared prefix of five or more
    /// letters, so `knit` and `knitted` match and `ice` and `iced` do not.
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::Word(a), Self::Word(b)) => {
                let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
                short == long || (short.len() >= 4 && long.len() >= 5 && long.starts_with(short))
            }
            _ => false,
        }
    }
}

/// A content token in the voice-over.
#[derive(Debug, Clone)]
struct Heard {
    token: Token,
    /// The word it starts on.
    word: usize,
    /// The word it ends on: a spelled-out number spans several.
    last_word: usize,
}

/// Every content token in the voice-over, in order.
fn hear(words: &[WordTiming]) -> Vec<Heard> {
    let pieces: Vec<Piece> = words
        .iter()
        .enumerate()
        .flat_map(|(index, word)| {
            let raw = pieces(&word.text);
            let count = raw.len();
            let breaks = word.ends_sentence() || word.ends_clause();
            raw.into_iter().enumerate().map(move |(i, text)| Piece {
                text,
                word: index,
                breaks: breaks && i + 1 == count,
            })
        })
        .collect();
    tokens(&pieces)
        .into_iter()
        .filter(|(token, _, _)| !is_stop(token))
        .map(|(token, word, last_word)| Heard {
            token,
            word,
            last_word,
        })
        .collect()
}

/// One piece of a word, and whether punctuation ends the phrase after it.
struct Piece {
    text: String,
    word: usize,
    breaks: bool,
}

/// The tokens a group of box texts is matched on.
///
/// A box that is only a position (`01 / 04`, `3`) is a progress marker, not something the voice
/// names, so it is left out, as are single letters (tier badges).
fn targets(texts: &[&str]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for text in texts.iter().filter(|text| !is_marker(text)) {
        let pieces: Vec<Piece> = pieces(text)
            .into_iter()
            .map(|text| Piece {
                text,
                word: 0,
                breaks: false,
            })
            .collect();
        for (token, _, _) in tokens(&pieces) {
            let letter = matches!(&token, Token::Word(w) if w.chars().count() == 1);
            if !letter && !is_stop(&token) && !out.contains(&token) {
                out.push(token);
            }
        }
    }
    out
}

/// Whether a box only says where in a sequence it is: one- or two-digit numbers and slashes.
fn is_marker(text: &str) -> bool {
    let mut digits = 0;
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits += 1;
            if digits > 2 {
                return false;
            }
        } else if c == '/' || c.is_whitespace() {
            digits = 0;
        } else {
            return false;
        }
    }
    text.chars().any(|c| c.is_ascii_digit())
}

/// The raw pieces of one word: letter runs, digit runs and the symbols that stand for words.
///
/// Dots and apostrophes inside a letter run are dropped (`p.m.` is `pm`, `it's` is `its`); a dot
/// or comma between digits is kept as a decimal mark or dropped as a separator; `:` splits.
fn pieces(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut digits = false;
    for (index, &c) in chars.iter().enumerate() {
        let next = chars.get(index + 1).copied();
        let inside = !current.is_empty();
        let next_letter = next.is_some_and(char::is_alphabetic);
        let next_digit = next.is_some_and(|n| n.is_ascii_digit());
        if c.is_alphabetic() || c.is_ascii_digit() {
            let digit = c.is_ascii_digit();
            if inside && digit != digits {
                out.push(std::mem::take(&mut current));
            }
            digits = digit;
            current.push(c);
            continue;
        }
        let keep = match c {
            '.' | '\'' | '\u{2019}' if inside && !digits && next_letter => Some(None),
            '.' if inside && digits && next_digit => Some(Some('.')),
            ',' if inside && digits && next_digit => Some(None),
            _ => None,
        };
        match keep {
            Some(Some(mark)) => current.push(mark),
            Some(None) => {}
            None => {
                if inside {
                    out.push(std::mem::take(&mut current));
                }
                if matches!(c, '%' | '$') {
                    out.push(c.to_string());
                }
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Fold pieces into tokens, reading spelled-out numbers into one number each.
///
/// Each token carries the index of its first and last word.
fn tokens(pieces: &[Piece]) -> Vec<(Token, usize, usize)> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < pieces.len() {
        if let Some((value, used)) = spelled_number(&pieces[index..]) {
            let first = pieces[index].word;
            let last = pieces[index + used - 1].word;
            out.push((Token::Number(value.to_string()), first, last));
            index += used;
            continue;
        }
        let piece = &pieces[index];
        let token = if piece.text.starts_with(|c: char| c.is_ascii_digit()) {
            Token::Number(canonical_number(&piece.text))
        } else {
            Token::Word(fold(&piece.text))
        };
        out.push((token, piece.word, piece.word));
        index += 1;
    }
    out
}

/// A decimal with leading zeros and a trailing zero fraction removed: `01` is `1`, `4.50` is `4.5`.
fn canonical_number(digits: &str) -> String {
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    }
}

/// A spelled-out number at the start of `pieces`, and how many pieces it used.
///
/// `a hundred and twenty` is 120 over four pieces. `and` is only part of a number between two
/// number words, `a` only before a scale, and punctuation ends a number, so `one, two` is two.
fn spelled_number(pieces: &[Piece]) -> Option<(u64, usize)> {
    let text = |i: usize| pieces.get(i).map(|p| p.text.as_str());
    let mut total: u64 = 0;
    let mut current: u64 = 0;
    // The last small number read, if the last word was one: `twenty` takes a unit after it,
    // `two` takes nothing.
    let mut after: Option<u64> = None;
    let mut used = 0;
    let mut i = 0;
    while let Some(piece) = text(i) {
        if let Some(value) = small_number(piece) {
            match after {
                Some(previous) if previous < 20 || previous % 10 != 0 || value >= 10 => break,
                _ => {}
            }
            current = current.saturating_add(value);
            after = Some(value);
        } else if piece == "hundred" {
            current = current.max(1).saturating_mul(100);
            after = None;
        } else if let Some(scale) = scale_number(piece) {
            total = total.saturating_add(current.max(1).saturating_mul(scale));
            current = 0;
            after = None;
        } else if piece == "a" && used == 0 && text(i + 1).is_some_and(is_scale) {
            current = 1;
            i += 1;
            continue;
        } else if piece == "and"
            && used > 0
            && !pieces[i - 1].breaks
            && text(i + 1).is_some_and(|next| small_number(next).is_some())
        {
            i += 1;
            continue;
        } else {
            break;
        }
        i += 1;
        used = i;
        if pieces[i - 1].breaks {
            break;
        }
    }
    (used > 0).then_some((total.saturating_add(current), used))
}

fn is_scale(piece: &str) -> bool {
    piece == "hundred" || scale_number(piece).is_some()
}

fn scale_number(piece: &str) -> Option<u64> {
    match piece {
        "thousand" => Some(1_000),
        "million" => Some(1_000_000),
        "billion" => Some(1_000_000_000),
        _ => None,
    }
}

fn small_number(piece: &str) -> Option<u64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    // Ordinals read as their number, except `second`, which is far more often a unit of time.
    const ORDINALS: [(&str, u64); 9] = [
        ("first", 1),
        ("third", 3),
        ("fourth", 4),
        ("fifth", 5),
        ("sixth", 6),
        ("seventh", 7),
        ("eighth", 8),
        ("ninth", 9),
        ("tenth", 10),
    ];
    if let Some(i) = ONES.iter().position(|w| *w == piece) {
        return u64::try_from(i).ok();
    }
    if let Some(i) = TENS.iter().position(|w| *w == piece) {
        return u64::try_from(i * 10 + 20).ok();
    }
    ORDINALS
        .iter()
        .find(|(w, _)| *w == piece)
        .map(|(_, value)| *value)
}

/// A word with its synonyms and plural folded: `milligrams` is `mg`, `steps` is `step`.
///
/// Units fold to names of two letters or more, so a lone letter (a tier badge) stays a letter.
fn fold(piece: &str) -> String {
    let unit = match piece {
        "%" | "percent" => "percent",
        "$" | "dollar" | "dollars" | "bucks" | "usd" => "dollar",
        "mg" | "milligram" | "milligrams" => "mg",
        "g" | "gram" | "grams" => "gram",
        "kg" | "kilogram" | "kilograms" | "kilo" | "kilos" => "kg",
        "ml" | "millilitre" | "millilitres" | "milliliter" | "milliliters" => "ml",
        "min" | "mins" | "minute" | "minutes" => "min",
        "h" | "hr" | "hrs" | "hour" | "hours" => "hour",
        "x" | "times" => "times",
        "k" | "thousand" => "thousand",
        "m" | "million" => "million",
        "b" | "bn" | "billion" => "billion",
        _ => "",
    };
    if !unit.is_empty() {
        return unit.to_owned();
    }
    if is_stop_word(piece) {
        return piece.to_owned();
    }
    match piece.strip_suffix('s') {
        Some(stem) if piece.chars().count() > 3 && !stem.ends_with('s') => stem.to_owned(),
        _ => piece.to_owned(),
    }
}

fn is_stop(token: &Token) -> bool {
    matches!(token, Token::Word(word) if is_stop_word(word))
}

/// Words that carry no content of their own, so a match on them is a coincidence. Sorted, for
/// the binary search.
const STOP_WORDS: &[&str] = &[
    "a", "about", "all", "also", "am", "an", "and", "are", "as", "at", "be", "been", "but", "by",
    "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "he", "her", "here",
    "him", "his", "how", "i", "if", "in", "into", "is", "it", "its", "just", "me", "mine", "my",
    "no", "not", "of", "off", "on", "onto", "or", "our", "out", "over", "she", "so", "than",
    "that", "the", "their", "them", "then", "there", "these", "they", "this", "those", "to", "too",
    "up", "us", "very", "was", "we", "were", "what", "when", "where", "which", "who", "why",
    "will", "with", "you", "your",
];

fn is_stop_word(word: &str) -> bool {
    STOP_WORDS.binary_search(&word).is_ok()
}

// ---------------------------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------------------------

/// Where a group's words were heard.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hit {
    /// The first matched heard token.
    first: usize,
    /// The last matched heard token.
    last: usize,
    /// The heard token that matched the group's first number, for a count to land on.
    number: Option<usize>,
}

/// The best match for `targets` in `heard[from..until]`.
///
/// The earliest start that matches enough of the targets wins, then the tightest match that
/// starts inside it: in "step two, press in two drops", `Two drops` lands on the second `two`.
fn find(heard: &[Heard], targets: &[Token], from: usize, until: usize) -> Option<Hit> {
    if targets.is_empty() {
        return None;
    }
    let until = until.min(heard.len());
    let need = if targets.len() <= 2 {
        1
    } else {
        targets.len().div_ceil(2)
    };
    let first = (from..until)
        .filter_map(|p| window(heard, targets, p, until))
        .find(|w| w.score >= need)?;
    (first.hit.first..=first.hit.last)
        .filter_map(|p| window(heard, targets, p, until))
        .filter(|w| w.score >= need)
        .max_by(|a, b| {
            a.score
                .cmp(&b.score)
                .then(b.span().cmp(&a.span()))
                .then(b.hit.first.cmp(&a.hit.first))
        })
        .map(|w| w.hit)
}

/// A match starting exactly at `start`.
struct Window {
    score: usize,
    hit: Hit,
}

impl Window {
    const fn span(&self) -> usize {
        self.hit.last - self.hit.first
    }
}

fn window(heard: &[Heard], targets: &[Token], start: usize, until: usize) -> Option<Window> {
    let at = heard.get(start)?;
    if !targets.iter().any(|t| t.matches(&at.token)) {
        return None;
    }
    let end = until.min(start + targets.len() + SLACK);
    let mut score = 0;
    let mut last = start;
    let mut number = None;
    for target in targets {
        let Some(q) = (start..end).find(|&q| target.matches(&heard[q].token)) else {
            continue;
        };
        score += 1;
        last = last.max(q);
        if number.is_none() && matches!(target, Token::Number(_)) {
            number = Some(q);
        }
    }
    Some(Window {
        score,
        hit: Hit {
            first: start,
            last,
            number,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words from `"text|start|end"` triples separated by spaces.
    pub(crate) fn spoken(spec: &str) -> Vec<WordTiming> {
        spec.split_whitespace()
            .map(|triple| {
                let mut parts = triple.split('|');
                let text = parts.next().unwrap_or_default();
                let start = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let end = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                WordTiming::new(text, start, end)
            })
            .collect()
    }

    fn token_list(text: &str) -> Vec<Token> {
        hear(&spoken_text(text))
            .into_iter()
            .map(|heard| heard.token)
            .collect()
    }

    /// Words at made-up times, for tests that only care about the text.
    fn spoken_text(text: &str) -> Vec<WordTiming> {
        text.split_whitespace()
            .zip(0..)
            .map(|(word, i)| WordTiming::new(word, i * 100, i * 100 + 90))
            .collect()
    }

    fn n(s: &str) -> Token {
        Token::Number(s.to_owned())
    }

    fn w(s: &str) -> Token {
        Token::Word(s.to_owned())
    }

    #[test]
    fn the_stop_list_is_sorted_because_it_is_binary_searched() {
        assert!(STOP_WORDS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(is_stop_word("the") && is_stop_word("your") && is_stop_word("a"));
        assert!(!is_stop_word("sugar"));
    }

    #[test]
    fn spelled_out_numbers_read_as_the_digits_on_screen() {
        assert_eq!(
            token_list("a hundred and twenty milligrams"),
            vec![n("120"), w("mg")]
        );
        assert_eq!(
            token_list("two hundred and twelve grams."),
            vec![n("212"), w("gram")]
        );
        assert_eq!(token_list("120 mg"), vec![n("120"), w("mg")]);
        assert_eq!(token_list("1,284,000"), vec![n("1284000")]);
        assert_eq!(
            token_list("one million two hundred eighty-four thousand"),
            vec![n("1284000")]
        );
        assert_eq!(token_list("01 / 04"), vec![n("1"), n("4")]);
        assert_eq!(token_list("4.80"), vec![n("4.8")]);
        assert_eq!(token_list("312%"), vec![n("312"), w("percent")]);
        assert_eq!(token_list("312 percent"), vec![n("312"), w("percent")]);
        assert_eq!(token_list("3:00 PM."), vec![n("3"), n("0"), w("pm")]);
        assert_eq!(token_list("3 p.m."), vec![n("3"), w("pm")]);
        // `and` between two plain words is not part of a number.
        assert_eq!(token_list("salt and pepper"), vec![w("salt"), w("pepper")]);
        assert_eq!(token_list("the first step"), vec![n("1"), w("step")]);
        // Punctuation ends a number: a count is not a sum.
        assert_eq!(token_list("one, two, three"), vec![n("1"), n("2"), n("3")]);
        assert_eq!(token_list("two three"), vec![n("2"), n("3")]);
    }

    #[test]
    fn a_progress_marker_and_a_tier_letter_are_not_what_the_voice_names() {
        assert_eq!(
            targets(&["01 / 04", "212 grams"]),
            vec![n("212"), w("gram")]
        );
        assert_eq!(
            targets(&["C", "Instant over ice"]),
            vec![w("instant"), w("ice")]
        );
        assert!(targets(&["02 / 03"]).is_empty());
        assert_eq!(targets(&["120 mg"]), vec![n("120"), w("mg")]);
    }

    #[test]
    fn a_match_prefers_the_tight_occurrence_over_an_earlier_loose_one() {
        let words = spoken(
            "Step|0|100 two,|100|200 press|200|300 in|300|400 two|400|500 drops|500|600 of|600|700 vitamin|700|800 C|800|900 serum.|900|1000",
        );
        let heard = hear(&words);
        let hit = find(
            &heard,
            &targets(&["Two drops of vitamin C"]),
            0,
            heard.len(),
        )
        .expect("found");
        assert_eq!(words[heard[hit.first].word].text, "two");
    }

    #[test]
    fn one_matching_word_in_three_is_not_a_match() {
        let words = spoken(
            "Tap|0|100 the|100|200 link|200|300 to|300|400 get|400|500 a|500|600 pair|600|700",
        );
        let heard = hear(&words);
        assert_eq!(
            find(
                &heard,
                &targets(&["The lightest pair we have made"]),
                0,
                heard.len()
            ),
            None
        );
    }

    // ---- whole decks, with voice-overs as the synthesiser timed them -------------------------

    use crate::compose::{Composition, Options, Theme, listicle, ranking, slideshow, statvideo};

    const GLASS_SKIN: &str = "Glass|100|400 skin|460|680 takes|780|1000 three|1080|1280 steps|1400|1740 and|1820|1940 two|2080|2220 minutes.|2300|2740 Step|3220|3400 one,|3520|3720 rinse|4180|4420 with|4460|4580 lukewarm|4700|5120 water|5180|5480 because|5700|5980 hot|6060|6280 water|6320|6560 dries|6680|6920 your|6940|7080 skin|7160|7320 out.|7420|7640 Step|8140|8360 two,|8420|8660 press|9060|9280 in|9320|9500 two|9580|9740 drops|9820|10180 of|10240|10320 vitamin|10360|10700 C|10800|10940 serum.|11040|11400 Step|11960|12120 three,|12200|12480 sunscreen|13020|13460 goes|13540|13720 on|13780|13920 last|13980|14400 every|14780|15000 morning.|15100|15440 Follow|15900|16140 for|16180|16280 the|16300|16360 night|16400|16540 routine|16560|16940";

    const COLD_BREW: &str = "I|140|220 ranked|260|480 four|700|880 ways|980|1260 to|1300|1360 make|1420|1600 cold|1660|1860 brew|1940|2120 by|2580|2720 taste.|2780|3120 Instant|3680|4000 coffee|4100|4360 over|4420|4620 ice|4720|4940 is|5100|5300 C|5380|5560 tier|5660|5900 because|6160|6340 it|6380|6500 tastes|6560|6960 thin.|7060|7400 Cold|7920|8140 brew|8200|8400 bags|8440|8720 are|8840|9040 B|9080|9220 tier.|9320|9580 They|10000|10080 are|10120|10260 easy,|10340|10680 but|10940|11220 a|11300|11340 little|11380|11600 weak.|11640|11880 Japanese|12460|12900 iced|12980|13140 coffee|13220|13500 is|13660|13860 A|13960|14120 tier,|14160|14400 and|14760|15040 it|15080|15140 is|15180|15320 ready|15400|15620 in|15660|15740 four|15940|16100 minutes.|16180|16500 The|17060|17120 winner|17240|17640 is|17700|17780 a|17840|17940 coarse|18020|18260 grind|18340|18680 steeped|19000|19260 overnight|19460|19860 in|19900|19960 the|20000|20080 fridge.|20120|20400 Comment|20900|21160 where|21180|21340 yours|21380|21600 goes.|21640|21940";

    /// As the transcriber heard it: `3:00` and `PM.` rather than what the script said.
    const VOLT: &str = "One|120|260 can|380|560 of|600|680 Volt|780|1040 has|1140|1280 120|1540|2260 milligrams|2300|2760 of|2800|2900 caffeine,|2960|3480 and|3900|4000 all|4240|4360 of|4400|4460 it|4500|4600 comes|4660|4860 from|4880|5040 green|5060|5300 tea.|5360|5620 There|6160|6260 is|6280|6460 no|6540|6680 sugar|6820|7080 in|7140|7220 it,|7260|7320 so|7600|7700 there|7740|7840 is|7880|8039 no|8119|8320 crash|8360|8680 at|8720|8820 3:00|8980|9060 PM.|9080|9420 Grab|10000|10200 a|10240|10300 can|10360|10580 at|10600|10680 the|10720|10820 link|10860|11020 in|11060|11180 bio|11220|11540";

    const AERO: &str = "This|120|240 is|300|420 the|460|520 Aero|700|960 2,|1140|1420 and|1740|1820 it|1860|1920 weighs|1960|2260 two|2340|2520 hundred|2560|2800 and|2840|2920 twelve|3040|3360 grams.|3460|3960 The|4500|4620 foam|4680|4920 gives|4960|5160 back|5180|5340 more|5480|5720 energy|5760|6080 on|6120|6340 every|6420|6620 step.|6780|7080 The|7560|7640 upper|7720|7940 is|8000|8200 one|8260|8420 knitted|8480|8800 piece|8840|9140 with|9180|9360 no|9480|9620 seams.|9780|10200 It|10640|10720 ships|10760|10940 on|10980|11100 Friday.|11120|11480 Tap|11940|12120 the|12160|12220 link|12260|12440 to|12480|12560 get|12580|12660 a|12700|12760 pair|12800|13020";

    fn composed(composition: &Composition) -> Deck {
        composition
            .compose(
                &Theme::looptake(),
                &Options::for_format(composition.format()),
            )
            .expect("compose")
    }

    fn anchored(composition: &Composition, voice: &str) -> (Deck, Fitted) {
        let mut deck = composed(composition);
        let fitted = anchor_to_speech(&mut deck, &spoken(voice), 0);
        deck.validate().expect("an anchored deck is valid");
        (deck, fitted)
    }

    fn starts(deck: &Deck) -> Vec<u32> {
        deck.slides.iter().map(|slide| slide.start_ms).collect()
    }

    fn delay(deck: &Deck, slide: usize, id: &str) -> u32 {
        deck.slides[slide]
            .boxes
            .iter()
            .find(|b| b.id == id)
            .map_or(u32::MAX, |b| b.enter.at_ms)
    }

    #[test]
    fn each_step_of_a_listicle_starts_on_its_sentence_and_its_item_lands_on_its_words() {
        let composition = Composition::Listicle(listicle::Input::new(
            "3 steps to glass skin in 2 minutes",
            [
                "Rinse with lukewarm water".to_owned(),
                "Two drops of vitamin C".to_owned(),
                "Sunscreen last, every morning".to_owned(),
            ],
        ));
        let (deck, fitted) = anchored(&composition, GLASS_SKIN);
        assert_eq!(
            fitted,
            Fitted::Speech {
                anchored: 4,
                slides: 4
            }
        );
        // "Step one", "Step two", "Step three", less the lead; the hook's "three" and "two" are
        // not mistaken for the steps.
        assert_eq!(starts(&deck), vec![0, 3100, 8020, 11840]);
        assert_eq!(deck.duration_ms, 16940 + TAIL_MS);
        // The numeral is there from the edge; the item waits for "rinse", "two drops", "sunscreen".
        assert_eq!(delay(&deck, 1, "badge-0"), 0);
        assert_eq!(delay(&deck, 1, "item-0"), 4180 - LEAD_MS - 3100);
        assert_eq!(delay(&deck, 2, "item-1"), 9580 - LEAD_MS - 8020);
        assert_eq!(delay(&deck, 3, "item-2"), 13020 - LEAD_MS - 11840);
    }

    #[test]
    fn the_end_beat_lands_on_the_call_to_action_the_voice_says_last() {
        // "Follow for the night routine" at 15900 ms: the end beat starts on it, not on the
        // "Sunscreen" step's tail, and holds to the deck's end.
        let composition = Composition::Listicle(listicle::Input::new(
            "3 steps to glass skin in 2 minutes",
            [
                "Rinse with lukewarm water".to_owned(),
                "Two drops of vitamin C".to_owned(),
                "Sunscreen last, every morning".to_owned(),
            ],
        ))
        .with_cta("Follow for the night routine");
        let (deck, fitted) = anchored(&composition, GLASS_SKIN);
        assert_eq!(
            fitted,
            Fitted::Speech {
                anchored: 5,
                slides: 5
            }
        );
        assert_eq!(starts(&deck), vec![0, 3100, 8020, 11840, 15900 - LEAD_MS]);
        let end = deck.slides.last().expect("slides");
        assert_eq!(end.end_ms, 16940 + TAIL_MS);
        assert_eq!(delay(&deck, 4, crate::compose::CTA_BOX_ID), 0);

        // The same voice with a different call to action on screen: the beat is not found, and
        // falls back between the last step and the end.
        let unsaid = Composition::Listicle(listicle::Input::new(
            "3 steps to glass skin in 2 minutes",
            [
                "Rinse with lukewarm water".to_owned(),
                "Two drops of vitamin C".to_owned(),
                "Sunscreen last, every morning".to_owned(),
            ],
        ))
        .with_cta("Shop the serum");
        let (deck, fitted) = anchored(&unsaid, GLASS_SKIN);
        assert_eq!(
            fitted,
            Fitted::Speech {
                anchored: 4,
                slides: 5
            }
        );
        assert!(deck.slides[4].start_ms > 11840, "{:?}", starts(&deck));
    }

    #[test]
    fn a_ranking_reveals_its_rows_in_the_order_the_voice_counts_them() {
        // The voice counts up from C; the board keeps S at the top.
        let composition = Composition::Ranking(ranking::Input::new(
            "4 ways to make cold brew, ranked",
            [
                ranking::Row::new("S", "Coarse grind, overnight"),
                ranking::Row::new("A", "Japanese iced"),
                ranking::Row::new("B", "Cold brew bags"),
                ranking::Row::new("C", "Instant over ice"),
            ],
        ));
        let (deck, _) = anchored(&composition, COLD_BREW);
        assert_eq!(starts(&deck), vec![0, 3680 - LEAD_MS]);
        let board = 3680 - LEAD_MS;
        assert_eq!(delay(&deck, 1, "row-3"), 0, "C, with the board");
        assert_eq!(delay(&deck, 1, "row-2"), 7920 - LEAD_MS - board);
        assert_eq!(delay(&deck, 1, "row-1"), 12460 - LEAD_MS - board);
        assert_eq!(delay(&deck, 1, "row-0"), 18020 - LEAD_MS - board);
        for index in 0..4 {
            assert_eq!(
                delay(&deck, 1, &format!("tier-{index}")),
                delay(&deck, 1, &format!("row-{index}"))
            );
        }
        assert_eq!(delay(&deck, 1, "slot-0"), 0);
    }

    #[test]
    fn a_stat_counts_up_onto_its_spoken_figure_and_the_takeaway_lands_line_by_line() {
        let composition = Composition::StatVideo(
            statvideo::Input::new("120 mg", "of caffeine, all from green tea")
                .with_takeaway("No sugar. No 3 p.m. crash."),
        );
        let (deck, _) = anchored(&composition, VOLT);
        assert_eq!(starts(&deck), vec![0, 6160 - LEAD_MS]);
        let figure = &deck.slides[0].boxes[0];
        assert_eq!(figure.enter.kind, EnterKind::Count);
        assert_eq!(
            figure.enter.dur_ms, 2260,
            "the count lands as `120` is said"
        );
        assert_eq!(delay(&deck, 0, "label"), 2960 - LEAD_MS);
        assert_eq!(delay(&deck, 1, "takeaway"), 0);
        assert_eq!(
            delay(&deck, 1, "takeaway-1"),
            8360 - LEAD_MS - (6160 - LEAD_MS),
            "on `crash`, whatever the transcriber made of 3 p.m."
        );
        assert_eq!(deck.duration_ms, 11540 + TAIL_MS);
    }

    #[test]
    fn a_figure_spoken_too_soon_to_count_pops_instead() {
        let composition = Composition::StatVideo(statvideo::Input::new("120 mg", "of caffeine"));
        let mut deck = composed(&composition);
        anchor_to_speech(
            &mut deck,
            &spoken("120|100|500 milligrams|520|900 of|900|1000 caffeine.|1000|1500"),
            0,
        );
        assert_eq!(deck.slides[0].boxes[0].enter.kind, EnterKind::Pop);
    }

    #[test]
    fn a_slideshow_card_starts_on_its_sentence_even_when_its_title_is_spelled_out() {
        let composition = Composition::Slideshow(slideshow::Input::new(
            "Meet the Aero 2",
            [
                slideshow::Card::new("212 grams", "The lightest pair we have made"),
                slideshow::Card::new("More return", "The foam gives back energy on every step"),
                slideshow::Card::new("One knitted piece", "An upper with no seams"),
                slideshow::Card::new("Ships Friday", "Tap the link to get a pair"),
            ],
        ));
        let (deck, fitted) = anchored(&composition, AERO);
        assert_eq!(
            fitted,
            Fitted::Speech {
                anchored: 5,
                slides: 5
            }
        );
        // "two hundred and twelve" is 212; the other three start with their sentences.
        assert_eq!(starts(&deck), vec![0, 2220, 4380, 7440, 10520]);
        assert_eq!(
            delay(&deck, 4, "body-3"),
            11940 - LEAD_MS - 10520,
            "on `Tap`"
        );
        assert_eq!(delay(&deck, 1, "title-0"), 0);
        assert_eq!(deck.duration_ms, 13020 + TAIL_MS);
    }

    #[test]
    fn a_voice_that_says_none_of_the_deck_stretches_it_instead() {
        let composition = Composition::Listicle(listicle::Input::new(
            "Three habits",
            ["Sleep".to_owned(), "Water".to_owned(), "Walks".to_owned()],
        ));
        let mut deck = composed(&composition);
        let before = deck.clone();
        let fitted = anchor_to_speech(
            &mut deck,
            &spoken("Completely|0|400 different|400|900 words|900|1300 here.|1300|9000"),
            0,
        );
        assert_eq!(fitted, Fitted::Proportional);
        assert_eq!(deck.duration_ms, 9000 + TAIL_MS);
        assert_eq!(deck.slides.len(), before.slides.len());
        deck.validate().expect("valid");
    }

    #[test]
    fn without_word_timings_the_deck_is_stretched_to_the_audio() {
        let composition = Composition::Listicle(listicle::Input::new(
            "Three habits",
            ["Sleep".to_owned(), "Water".to_owned(), "Walks".to_owned()],
        ));
        let mut deck = composed(&composition);
        assert_eq!(
            anchor_to_speech(&mut deck, &[], 20_000),
            Fitted::Proportional
        );
        assert_eq!(deck.duration_ms, 20_000 + UNTIMED_TAIL_MS);
    }

    #[test]
    fn anchoring_is_a_pure_function_of_the_deck_and_the_words() {
        let composition = Composition::Listicle(listicle::Input::new(
            "3 steps to glass skin in 2 minutes",
            [
                "Rinse with lukewarm water".to_owned(),
                "Two drops of vitamin C".to_owned(),
                "Sunscreen last, every morning".to_owned(),
            ],
        ));
        let (a, _) = anchored(&composition, GLASS_SKIN);
        let (b, _) = anchored(&composition, GLASS_SKIN);
        assert_eq!(a.content_hash(), b.content_hash());
    }

    #[test]
    fn a_deck_is_stretched_to_a_length_with_its_delays() {
        let composition = Composition::Slideshow(slideshow::Input::new(
            "Cold brew tonight",
            [
                slideshow::Card::new("Grind", "Use a coarse grind."),
                slideshow::Card::new("Steep", "Steep it twelve hours."),
                slideshow::Card::new("Strain", "Strain and pour over ice."),
            ],
        ));
        let mut deck = composed(&composition);
        let from = deck.duration_ms;
        let body_at = delay(&deck, 1, "body-0");
        fit_deck(&mut deck, from * 2);
        assert_eq!(deck.duration_ms, from * 2);
        assert_eq!(deck.slides.last().map(|s| s.end_ms), Some(from * 2));
        assert_eq!(delay(&deck, 1, "body-0"), body_at * 2);
        deck.validate().expect("still valid");
    }
}
