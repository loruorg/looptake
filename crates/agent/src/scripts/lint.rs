//! The deterministic check every drafted script gets before it is kept, and its hard rules for the
//! short copy a viewer reads on screen or under a video ([`check_copy`]).
//!
//! Pure and integer-only, so a draft scores the same on every machine and the rewrite loop in
//! [`super::write_script`] can compare drafts. A hard finding costs [`HARD_COST`] points and a
//! soft one [`SOFT_COST`]. A draft passes at [`PASS_SCORE`] with no hard finding. Each rule raises
//! at most one finding, which names every place it fired, so the score counts kinds of mistake and
//! not repetitions of one.
//!
//! Nothing tells this module the script's language (the model writes in the brand's), so the text
//! decides which rules apply ([`Reading`]). Word and phrase lists fire on English only, the dash
//! and semicolon rules on the Latin alphabet only, and word counts only where spaces separate
//! words. A rule that cannot read a language stays silent rather than guess.

use looptake_core::BrandContext;

use super::{word_band, word_target};
use crate::error::clip;

/// The lowest score that passes, with no hard finding.
pub const PASS_SCORE: u8 = 90;

/// What one hard finding costs.
pub const HARD_COST: u8 = 15;

/// What one soft finding costs.
pub const SOFT_COST: u8 = 5;

/// The longest stretch of speech without a re-hook, in milliseconds. Converted to words at the
/// script's own delivery rate, so the prompt and the check agree on the number.
pub const REHOOK_GAP_MS: u32 = 8_000;

/// The longest first sentence a hook may have, in words. The same fourteen words
/// [`crate::prompt::HOUSE_STYLE`] allows any sentence on screen, and the hook is burned in.
pub const MAX_HOOK_WORDS: usize = 14;

/// The longest sentence a presenter can say in one breath, in words.
pub const MAX_SENTENCE_WORDS: usize = 32;

/// How many of a script's words, in percent, must be common English words before the English word
/// lists apply. English copy runs at 35 to 50 percent; Spanish, German or Dutch stay under 8.
const ENGLISH_SHARE_PERCENT: usize = 15;

/// How much of a sentence a finding quotes.
const QUOTE_CHARS: usize = 96;

// ---------------------------------------------------------------------------------------------
// The result.
// ---------------------------------------------------------------------------------------------

/// How much a finding costs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// An AI tell a viewer hears in one line. Always worth a rewrite.
    Hard,
    /// A pacing or structure problem. Two are tolerated.
    Soft,
}

impl Severity {
    /// The points it takes off.
    #[must_use]
    pub const fn cost(self) -> u8 {
        match self {
            Self::Hard => HARD_COST,
            Self::Soft => SOFT_COST,
        }
    }

    /// The word the rewrite prompt uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hard => "hard",
            Self::Soft => "soft",
        }
    }
}

/// Which rule a finding is from. Declared hard first, which is also the order findings are listed.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum LintKind {
    /// An em dash, or a spaced en dash used as one.
    EmDash,
    /// A semicolon.
    Semicolon,
    /// "It's not X, it's Y".
    ItsNotXItsY,
    /// "Not just X but Y".
    NotJustXButY,
    /// A filler line or a stage direction: "Here's the thing", "Let that sink in".
    Filler,
    /// An announced twist: "Spoiler:", "Plot twist:", "The best part?".
    FakeSuspense,
    /// A word on the ban list in [`crate::prompt::HOUSE_STYLE`].
    BannedWord,
    /// A metaphor used as a punchline: "a goldmine", "the secret sauce".
    MetaphorPunchline,
    /// More than one sentence of a single word.
    OneWordSentences,
    /// The script is outside its word target's tolerance.
    Length,
    /// The hook's first sentence is longer than [`MAX_HOOK_WORDS`].
    LongHook,
    /// The hook has no number and no named thing.
    FlatHook,
    /// A sentence longer than [`MAX_SENTENCE_WORDS`].
    LongSentence,
    /// More than one question between the hook and the call to action.
    BodyQuestions,
    /// A stretch longer than [`REHOOK_GAP_MS`] of speech with no re-hook.
    NoRehook,
    /// The call to action asks for nothing.
    NoCallToAction,
}

impl LintKind {
    /// What it costs.
    #[must_use]
    pub const fn severity(self) -> Severity {
        match self {
            Self::EmDash
            | Self::Semicolon
            | Self::ItsNotXItsY
            | Self::NotJustXButY
            | Self::Filler
            | Self::FakeSuspense
            | Self::BannedWord
            | Self::MetaphorPunchline
            | Self::OneWordSentences => Severity::Hard,
            Self::Length
            | Self::LongHook
            | Self::FlatHook
            | Self::LongSentence
            | Self::BodyQuestions
            | Self::NoRehook
            | Self::NoCallToAction => Severity::Soft,
        }
    }
}

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LintFinding {
    /// The rule.
    pub kind: LintKind,
    /// What is wrong and how to fix it, short enough for the rewrite prompt.
    pub message: String,
    /// The first sentence it fired on, clipped. Empty when the rule is about the whole script.
    pub quote: String,
}

impl LintFinding {
    fn new(kind: LintKind, message: String, quote: &str) -> Self {
        Self {
            kind,
            message,
            quote: clip(quote, QUOTE_CHARS),
        }
    }
}

/// The check of one script: a score out of 100 and what cost the points.
///
/// Constructed and deserialised only through [`Lint::new`], so the score and the findings cannot
/// disagree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", from = "LintWire")]
pub struct Lint {
    /// 100 less the cost of every finding, floored at zero. Serialised for readers, recomputed on
    /// the way in.
    score: u8,
    /// One per broken rule, hard first.
    findings: Vec<LintFinding>,
}

/// The stored shape, minus the derived score.
#[derive(Debug, serde::Deserialize)]
struct LintWire {
    findings: Vec<LintFinding>,
}

impl From<LintWire> for Lint {
    fn from(wire: LintWire) -> Self {
        Self::new(wire.findings)
    }
}

impl Lint {
    /// A check with these findings. Sorted by rule and kept to one per rule, so a stored check
    /// cannot cost more than the rules it broke.
    #[must_use]
    pub fn new(findings: Vec<LintFinding>) -> Self {
        let mut findings = findings;
        findings.sort_by_key(|finding| finding.kind);
        findings.dedup_by_key(|finding| finding.kind);
        let cost: u32 = findings
            .iter()
            .map(|finding| u32::from(finding.kind.severity().cost()))
            .sum();
        let score = u8::try_from(100_u32.saturating_sub(cost)).unwrap_or(0);
        Self { score, findings }
    }

    /// 0 to 100.
    #[must_use]
    pub const fn score(&self) -> u8 {
        self.score
    }

    /// Every broken rule, hard first.
    #[must_use]
    pub fn findings(&self) -> &[LintFinding] {
        &self.findings
    }

    /// How many findings are hard.
    #[must_use]
    pub fn hard_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.kind.severity() == Severity::Hard)
            .count()
    }

    /// Whether the script is good enough to keep without a rewrite.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.hard_count() == 0 && self.score >= PASS_SCORE
    }

    /// The findings as a rewrite prompt lists them, one per line, hard first:
    /// `- hard: <message> In: "<quote>"`.
    pub(crate) fn bullets(&self) -> String {
        self.findings
            .iter()
            .map(|finding| {
                let severity = finding.kind.severity().as_str();
                if finding.quote.is_empty() {
                    format!("- {severity}: {}", finding.message)
                } else {
                    format!(
                        "- {severity}: {} In: \"{}\"",
                        finding.message, finding.quote
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

// ---------------------------------------------------------------------------------------------
// The input.
// ---------------------------------------------------------------------------------------------

/// Where a beat sits in the script, which decides the rules it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The opening beat. Its first sentence is the hook proper, and it may ask a question.
    Hook,
    /// Everything between the hook and the call to action.
    Body,
    /// The closing ask. It may ask a question, and it has to ask for something.
    CallToAction,
}

/// One beat's text and its role, in delivery order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken<'a> {
    /// Where it sits.
    pub role: Role,
    /// What the presenter says.
    pub text: &'a str,
}

/// The words a brand uses about itself.
///
/// A banned word or a metaphor in this text is the brand's own vocabulary (a harness maker, a
/// landscaping firm), not an AI tell, so the check lets the script say it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnWords {
    /// [`fold`]ed, fenced with spaces.
    folded: String,
}

impl OwnWords {
    /// The brand's identity, audience, value props and keywords. Not its competitors, which never
    /// go on screen, and not its angles, which are model prose.
    #[must_use]
    pub fn of(brand: &BrandContext) -> Self {
        let mut text = format!("{} {}", brand.identity, brand.audience);
        for part in brand.value_props.iter().chain(&brand.keywords) {
            text.push(' ');
            text.push_str(part);
        }
        Self {
            folded: fold(&text),
        }
    }

    /// No exemptions.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// These words and the words of `text`. For the customer's own instruction, which is their
    /// vocabulary as much as the brand's site is.
    #[must_use]
    pub fn with(self, text: &str) -> Self {
        Self {
            folded: fold(&format!("{} {text}", self.folded)),
        }
    }

    fn uses(&self, phrase: &str) -> bool {
        has(&self.folded, phrase)
    }
}

// ---------------------------------------------------------------------------------------------
// Which rules a script gets.
// ---------------------------------------------------------------------------------------------

/// How the check reads a script, decided from its letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Every rule.
    English,
    /// Another language in the Latin alphabet: punctuation and word counts, no word lists.
    Latin,
    /// Words separated by spaces in another alphabet (Cyrillic, Greek, Arabic, Hangul). Word
    /// counts only: a Russian dash is grammar and a Greek semicolon is a question mark.
    Spaced,
    /// Han, kana, Thai and the like, where a space is not a word boundary. Only the question count.
    Unspaced,
}

impl Reading {
    fn of(text: &str) -> Self {
        let (mut latin, mut unspaced, mut letters) = (0_usize, 0_usize, 0_usize);
        for ch in text.chars().filter(|ch| ch.is_alphabetic()) {
            letters += 1;
            if is_latin(ch) {
                latin += 1;
            } else if is_unspaced(ch) {
                unspaced += 1;
            }
        }
        // One Han character is a word where a Latin word is five letters, so a quarter is a
        // majority of the words.
        if letters > 0 && unspaced * 4 >= letters {
            Self::Unspaced
        } else if latin * 2 < letters {
            Self::Spaced
        } else if english_share(text) >= ENGLISH_SHARE_PERCENT {
            Self::English
        } else {
            Self::Latin
        }
    }

    const fn lexical(self) -> bool {
        matches!(self, Self::English)
    }

    const fn punctuation(self) -> bool {
        matches!(self, Self::English | Self::Latin)
    }

    const fn counts_words(self) -> bool {
        !matches!(self, Self::Unspaced)
    }
}

fn is_latin(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || ('\u{c0}'..='\u{24f}').contains(&ch)
        || ('\u{1e00}'..='\u{1eff}').contains(&ch)
}

fn is_unspaced(ch: char) -> bool {
    [
        '\u{0e00}'..='\u{0eff}',   // Thai, Lao
        '\u{0f00}'..='\u{0fff}',   // Tibetan
        '\u{1000}'..='\u{109f}',   // Myanmar
        '\u{1780}'..='\u{17ff}',   // Khmer
        '\u{3040}'..='\u{30ff}',   // Hiragana, Katakana
        '\u{3400}'..='\u{4dbf}',   // Han extension A
        '\u{4e00}'..='\u{9fff}',   // Han
        '\u{f900}'..='\u{faff}',   // Han compatibility
        '\u{20000}'..='\u{2ffff}', // Han extensions
    ]
    .iter()
    .any(|range| range.contains(&ch))
}

/// Function words common in English and rare as words elsewhere. A few (`a`, `in`, `is`) are also
/// Spanish, German or Dutch, which the threshold allows for.
const ENGLISH_WORDS: &[&str] = &[
    "a", "about", "all", "an", "and", "are", "arent", "at", "be", "been", "but", "by", "can",
    "cant", "could", "do", "does", "doesnt", "dont", "for", "from", "has", "have", "how", "if",
    "in", "into", "is", "isnt", "it", "its", "just", "more", "my", "not", "of", "on", "or", "our",
    "should", "than", "that", "the", "their", "them", "then", "these", "they", "this", "those",
    "to", "was", "we", "were", "what", "when", "where", "which", "who", "why", "will", "with",
    "wont", "would", "you", "your", "youre", "yours",
];

fn english_share(text: &str) -> usize {
    let folded = fold(text);
    let words: Vec<&str> = folded.split_whitespace().collect();
    if words.is_empty() {
        return 0;
    }
    let hits = words
        .iter()
        .filter(|word| ENGLISH_WORDS.contains(word))
        .count();
    hits * 100 / words.len()
}

// ---------------------------------------------------------------------------------------------
// The word lists. Each entry is written as a person writes it and folded when matched.
// ---------------------------------------------------------------------------------------------

/// Banned words, each with the forms it is written in. The same list, in the same order, as the
/// ban list in [`crate::prompt::HOUSE_STYLE`]; a test keeps the two in step.
pub(crate) const BANNED: &[(&str, &[&str])] = &[
    ("delve", &["delve", "delves", "delved", "delving"]),
    ("unlock", &["unlock", "unlocks", "unlocked", "unlocking"]),
    (
        "unleash",
        &["unleash", "unleashes", "unleashed", "unleashing"],
    ),
    (
        "harness",
        &["harness", "harnesses", "harnessed", "harnessing"],
    ),
    (
        "leverage",
        &["leverage", "leverages", "leveraged", "leveraging"],
    ),
    ("seamless", &["seamless", "seamlessly"]),
    ("robust", &["robust"]),
    ("cutting-edge", &["cutting-edge"]),
    (
        "game-changer",
        &["game-changer", "game-changers", "gamechanger"],
    ),
    ("game-changing", &["game-changing"]),
    (
        "revolutionary",
        &[
            "revolutionary",
            "revolutionise",
            "revolutionize",
            "revolutionizes",
            "revolutionized",
        ],
    ),
    ("transformative", &["transformative"]),
    ("landscape", &["landscape", "landscapes"]),
    ("realm", &["realm", "realms"]),
    ("tapestry", &["tapestry"]),
    ("elevate", &["elevate", "elevates", "elevated", "elevating"]),
    (
        "empower",
        &["empower", "empowers", "empowered", "empowering"],
    ),
    (
        "supercharge",
        &[
            "supercharge",
            "supercharges",
            "supercharged",
            "supercharging",
        ],
    ),
    ("deep dive", &["deep dive", "deep dives", "deep-dive"]),
    ("next level", &["next level", "next-level"]),
    ("dive in", &["dive in", "dive into", "diving into"]),
    ("embark", &["embark", "embarks", "embarked", "embarking"]),
    ("testament", &["testament"]),
    ("unparalleled", &["unparalleled"]),
    (
        "skyrocket",
        &["skyrocket", "skyrockets", "skyrocketed", "skyrocketing"],
    ),
    ("effortless", &["effortless", "effortlessly"]),
    (
        "we are excited to announce",
        &["we are excited to announce", "we're excited to announce"],
    ),
];

/// Lines that fill time or direct the viewer instead of telling them something.
const FILLER: &[&str] = &[
    "here's the thing",
    "let that sink in",
    "read the fine print",
    "read the tiny print",
    "the truth is",
    "in today's world",
    "in today's fast-paced world",
    "in today's digital",
    "buckle up",
    "imagine this",
    "picture this",
    "it's worth noting",
    "it is worth noting",
    "at the end of the day",
    "whether you're a",
    "whether you are a",
    "without further ado",
    "make no mistake",
    "let's be honest",
    "let's face it",
    "needless to say",
    "hey guys",
    "so basically",
];

/// Phrases that announce a twist instead of showing it.
const SUSPENSE: &[&str] = &[
    "plot twist",
    "spoiler alert",
    "here's where it gets interesting",
    "this is where it gets interesting",
    "here's where it gets crazy",
    "this is where it gets crazy",
    "where it gets wild",
    "here's the kicker",
    "here's the twist",
    "but wait",
    "guess what",
];

/// What a teaser question asks about: "The best part?", "And the result?".
const TEASED: &[&str] = &[
    "best part",
    "worst part",
    "crazy part",
    "craziest part",
    "wild part",
    "catch",
    "kicker",
    "twist",
    "result",
    "secret",
    "answer",
    "problem",
    "reason",
    "payoff",
];

/// Metaphors that stand in for a fact.
const METAPHORS: &[&str] = &[
    "panic button",
    "goldmine",
    "gold mine",
    "secret sauce",
    "silver bullet",
    "magic bullet",
    "holy grail",
    "secret weapon",
    "cheat code",
    "rocket fuel",
    "on steroids",
    "superpower",
    "superpowers",
    "brain is wired",
    "brain is trained",
];

/// Words that restart attention: a turn, a tease, a time jump, a step in a sequence.
const REHOOK_CUES: &[&str] = &[
    "but",
    "now",
    "then",
    "turns out",
    "until",
    "instead",
    "except",
    "yet",
    "suddenly",
    "finally",
    "first",
    "second",
    "third",
    "next",
    "last",
    "later",
    "after",
    "ago",
    "which means",
    "here's how",
    "here's why",
    "the trick",
    "the reason",
    "watch",
    "look",
];

/// Words a call to action asks with.
const ASKS: &[&str] = &[
    "add",
    "apply",
    "ask",
    "bio",
    "book",
    "buy",
    "call",
    "check",
    "choose",
    "claim",
    "click",
    "comment",
    "contact",
    "dm",
    "download",
    "drop",
    "email",
    "find",
    "follow",
    "get",
    "go",
    "grab",
    "head",
    "install",
    "join",
    "link",
    "message",
    "open",
    "order",
    "paste",
    "pick",
    "read",
    "register",
    "reply",
    "save",
    "see",
    "send",
    "share",
    "shop",
    "sign up",
    "start",
    "subscribe",
    "swipe",
    "tap",
    "tell",
    "text",
    "try",
    "use",
    "visit",
    "vote",
    "watch",
];

/// Spelled numbers, which make a hook specific and restart attention like digits do.
const SPELLED: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "fifteen", "twenty", "thirty", "forty", "fifty", "sixty", "hundred", "thousand",
    "million", "billion", "dozen", "half", "twice",
];

/// Clause openers that make a negation conditional ("If it's not done by Friday, it's free").
const CONDITIONS: &[&str] = &[
    "if", "unless", "when", "whenever", "because", "since", "while", "although", "though",
    "whether", "even",
];

/// A denial: "it's not", "this isn't", "they aren't".
const DENIALS: &[&str] = &[
    "its not",
    "it is not",
    "isnt",
    "is not",
    "thats not",
    "that is not",
    "arent",
    "are not",
    "theyre not",
    "wasnt",
    "was not",
];

/// The affirmation that answers a denial: "it's Y", "they're Y".
const AFFIRMATIONS: &[&str] = &[
    "its", "it is", "this is", "thats", "that is", "theyre", "they are", "it was",
];

/// "Not just", "isn't only".
const NOT_JUST: &[&str] = &[
    "not just",
    "not only",
    "not merely",
    "not simply",
    "isnt just",
    "isnt only",
    "arent just",
    "arent only",
    "wasnt just",
];

/// Words before a full stop that do not end a sentence.
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "st", "vs", "etc", "inc", "ltd", "jr", "sr",
];

// ---------------------------------------------------------------------------------------------
// The check.
// ---------------------------------------------------------------------------------------------

/// Check a script. `spoken` is its beats in delivery order; `word_target` is the length it was
/// written to.
#[must_use]
pub fn check(spoken: &[Spoken<'_>], word_target: u32, own: &OwnWords) -> Lint {
    let whole: String = spoken
        .iter()
        .map(|beat| beat.text)
        .collect::<Vec<_>>()
        .join(" ");
    let reading = Reading::of(&whole);
    let lines: Vec<(Role, &str)> = spoken
        .iter()
        .flat_map(|beat| {
            sentences(beat.text)
                .into_iter()
                .map(move |line| (beat.role, line))
        })
        .collect();
    let texts: Vec<&str> = lines.iter().map(|(_, line)| *line).collect();
    let mut out = Vec::new();

    if reading.punctuation() {
        punctuation(&texts, &mut out);
    }
    if reading.lexical() {
        contrasts(&texts, &mut out);
        listed(&texts, own, &mut out);
        suspense(&texts, &mut out);
    }
    if reading.counts_words() {
        one_word(&texts, &mut out);
        counts(spoken, &lines, word_target, &mut out);
    }
    if reading.lexical() {
        flat_hook(spoken, &mut out);
        rehooks(&lines, &mut out);
        call_to_action(spoken, &mut out);
    }
    body_questions(&lines, &mut out);
    Lint::new(out)
}

fn punctuation(lines: &[&str], out: &mut Vec<LintFinding>) {
    if let Some(line) = first(lines, |line| {
        line.contains('\u{2014}') || line.contains(" \u{2013} ") || line.contains(" -- ")
    }) {
        out.push(LintFinding::new(
            LintKind::EmDash,
            "An em dash. Nobody says one out loud: use a full stop or \"and\".".to_owned(),
            line,
        ));
    }
    if let Some(line) = first(lines, |line| line.contains(';')) {
        out.push(LintFinding::new(
            LintKind::Semicolon,
            "A semicolon. Use a full stop or \"and\".".to_owned(),
            line,
        ));
    }
}

fn contrasts(lines: &[&str], out: &mut Vec<LintFinding>) {
    let pair = lines
        .windows(2)
        .find_map(|pair| about_pair(pair[0], pair[1]).then_some(pair[0]));
    if let Some(line) = first(lines, denies_then_affirms).or(pair) {
        out.push(LintFinding::new(
            LintKind::ItsNotXItsY,
            "\"It's not X, it's Y\". Say Y.".to_owned(),
            line,
        ));
    }
    if let Some(line) = first(lines, not_just_but) {
        out.push(LintFinding::new(
            LintKind::NotJustXButY,
            "\"Not just X but Y\". Say Y.".to_owned(),
            line,
        ));
    }
}

/// "It's not X, it's Y" inside one sentence: a clause that denies, then a later clause that opens
/// by affirming. A conditional denial ("if it's not done, it's free") is a plain line.
fn denies_then_affirms(line: &str) -> bool {
    let clauses: Vec<String> = line
        .split([',', ';', ':', '\u{2014}', '\u{2013}'])
        .map(fold)
        .collect();
    clauses.iter().enumerate().any(|(index, clause)| {
        let conditional = CONDITIONS
            .iter()
            .any(|word| clause.starts_with(&format!(" {word} ")));
        !conditional
            && DENIALS.iter().any(|denial| has(clause, denial))
            && clauses[index + 1..].iter().any(|later| affirms(later))
    })
}

fn affirms(clause: &str) -> bool {
    AFFIRMATIONS.iter().any(|lead| {
        clause.starts_with(&format!(" {lead} ")) && !clause.starts_with(&format!(" {lead} not "))
    })
}

/// "It's not about X. It's about Y." across two sentences. Only the `about` form: two sentences
/// that open "It's not hard" and "It's free" are two facts, not a contrast.
fn about_pair(this: &str, next: &str) -> bool {
    let (this, next) = (fold(this), fold(next));
    [
        "its not about",
        "it is not about",
        "it isnt about",
        "this is not about",
        "this isnt about",
        "thats not about",
    ]
    .iter()
    .any(|lead| this.starts_with(&format!(" {lead} ")))
        && ["its about", "it is about", "this is about", "thats about"]
            .iter()
            .any(|lead| next.starts_with(&format!(" {lead} ")))
}

fn not_just_but(line: &str) -> bool {
    let folded = fold(line);
    NOT_JUST.iter().any(|phrase| {
        folded
            .find(&format!(" {phrase} "))
            .is_some_and(|at| folded[at + phrase.len() + 1..].contains(" but "))
    })
}

fn listed(lines: &[&str], own: &OwnWords, out: &mut Vec<LintFinding>) {
    let banned: Vec<&str> = BANNED
        .iter()
        .filter(|(_, forms)| !forms.iter().any(|form| own.uses(form)))
        .flat_map(|(_, forms)| forms.iter().copied())
        .collect();
    let metaphors: Vec<&str> = METAPHORS
        .iter()
        .copied()
        .filter(|phrase| !own.uses(phrase))
        .collect();
    for (kind, phrases, message) in [
        (LintKind::Filler, FILLER, "Filler or a stage direction"),
        (LintKind::BannedWord, banned.as_slice(), "Banned words"),
        (
            LintKind::MetaphorPunchline,
            metaphors.as_slice(),
            "A metaphor in place of a fact",
        ),
    ] {
        let mut found: Vec<&str> = Vec::new();
        let mut quote = None;
        for &line in lines {
            let folded = fold(line);
            for phrase in phrases {
                if has(&folded, phrase) && !found.contains(phrase) {
                    found.push(phrase);
                    quote.get_or_insert(line);
                }
            }
        }
        if let Some(quote) = quote {
            let tail = match kind {
                LintKind::Filler => ". Cut it.",
                LintKind::MetaphorPunchline => ". Say the plain fact.",
                _ => ".",
            };
            out.push(LintFinding::new(
                kind,
                format!("{message}: {}{tail}", quoted(&found)),
                quote,
            ));
        }
    }
}

fn suspense(lines: &[&str], out: &mut Vec<LintFinding>) {
    let announced = |line: &str| {
        let folded = fold(line);
        SUSPENSE.iter().any(|phrase| has(&folded, phrase))
            || folded.starts_with(" spoiler ")
            || teaser(line, &folded)
    };
    if let Some(line) = first(lines, announced) {
        out.push(LintFinding::new(
            LintKind::FakeSuspense,
            "An announced twist. Show the twist instead.".to_owned(),
            line,
        ));
    }
}

/// "The best part?", "And the result?": a question of four words or fewer that only names what
/// comes next. "What's the catch?" is a real question and stays.
fn teaser(line: &str, folded: &str) -> bool {
    if !asks(line) || folded.split_whitespace().count() > 4 {
        return false;
    }
    let rest = ["and ", "but ", "so ", ""]
        .iter()
        .find_map(|lead| folded.strip_prefix(&format!(" {lead}the ")))
        .unwrap_or_default();
    TEASED
        .iter()
        .any(|thing| rest.starts_with(&format!("{thing} ")))
}

/// More than one sentence of a single word. A "sentence" with no letter or digit in it (an emoji
/// on its own line under a post) is not a word.
fn one_word(lines: &[&str], out: &mut Vec<LintFinding>) {
    let single: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| words(line) == 1 && line.chars().any(char::is_alphanumeric))
        .collect();
    if single.len() > 1 {
        out.push(LintFinding::new(
            LintKind::OneWordSentences,
            format!(
                "{} one-word sentences ({}). Keep one at most.",
                single.len(),
                quoted(&single)
            ),
            single[0],
        ));
    }
}

fn counts(spoken: &[Spoken<'_>], lines: &[(Role, &str)], target: u32, out: &mut Vec<LintFinding>) {
    let total: usize = spoken.iter().map(|beat| words(beat.text)).sum();
    let (low, high) = word_band(target);
    let total_u32 = u32::try_from(total).unwrap_or(u32::MAX);
    if !(low..=high).contains(&total_u32) {
        out.push(LintFinding::new(
            LintKind::Length,
            format!("{total} words against a target of {target}. Stay between {low} and {high}."),
            "",
        ));
    }

    let hook = lines
        .iter()
        .find(|(role, _)| *role == Role::Hook)
        .map(|(_, line)| *line);
    if let Some(hook) = hook.filter(|hook| words(hook) > MAX_HOOK_WORDS) {
        out.push(LintFinding::new(
            LintKind::LongHook,
            format!(
                "The hook's first sentence is {} words. Keep it to {MAX_HOOK_WORDS}.",
                words(hook)
            ),
            hook,
        ));
    }

    let long: Vec<&str> = lines
        .iter()
        .map(|(_, line)| *line)
        .filter(|line| words(line) > MAX_SENTENCE_WORDS)
        .collect();
    if let Some(line) = long.first() {
        out.push(LintFinding::new(
            LintKind::LongSentence,
            format!(
                "{} sentences over {MAX_SENTENCE_WORDS} words. Split them.",
                long.len()
            ),
            line,
        ));
    }
}

fn flat_hook(spoken: &[Spoken<'_>], out: &mut Vec<LintFinding>) {
    let Some(hook) = spoken.iter().find(|beat| beat.role == Role::Hook) else {
        return;
    };
    let specific = sentences(hook.text)
        .iter()
        .any(|line| has_number(line) || names_something(line));
    if !specific {
        out.push(LintFinding::new(
            LintKind::FlatHook,
            "The hook has no number and no named thing. Add a specific number, a name or a contrast."
                .to_owned(),
            hook.text,
        ));
    }
}

/// A capitalised word after the first of a sentence, or a word with a capital inside it (`TikTok`,
/// `AI`) anywhere. `I` and its contractions are not names.
fn names_something(line: &str) -> bool {
    line.split_whitespace()
        .map(|word| word.trim_matches(|ch: char| !ch.is_alphanumeric()))
        .enumerate()
        .any(|(index, word)| {
            let mut chars = word.chars();
            let Some(head) = chars.next() else {
                return false;
            };
            let inner_capital = chars.any(char::is_uppercase);
            let pronoun = ["i", "im", "ive", "ill", "id"].contains(&fold(word).trim());
            !pronoun && (inner_capital || (index > 0 && head.is_uppercase()))
        })
}

fn has_number(line: &str) -> bool {
    line.chars().any(|ch| ch.is_ascii_digit()) || {
        let folded = fold(line);
        SPELLED.iter().any(|word| has(&folded, word))
    }
}

fn rehooks(lines: &[(Role, &str)], out: &mut Vec<LintFinding>) {
    let limit = usize::try_from(word_target(REHOOK_GAP_MS)).unwrap_or(usize::MAX);
    let mut gap = 0_usize;
    let mut start: Option<&str> = None;
    let mut worst: (usize, &str) = (0, "");
    // The hook's first sentence is the first hook; the call to action ends the stretch.
    for &(_, line) in lines
        .iter()
        .skip(1)
        .take_while(|(role, _)| *role != Role::CallToAction)
    {
        let folded = fold(line);
        if has_number(line) || asks(line) || REHOOK_CUES.iter().any(|cue| has(&folded, cue)) {
            gap = 0;
            start = None;
            continue;
        }
        gap += words(line);
        let opened = *start.get_or_insert(line);
        if gap > worst.0 {
            worst = (gap, opened);
        }
    }
    if worst.0 > limit {
        out.push(LintFinding::new(
            LintKind::NoRehook,
            format!(
                "{} words with no re-hook. Add a number, a turn, a reveal, a time jump or a tease \
                 at least every {limit} words.",
                worst.0
            ),
            worst.1,
        ));
    }
}

fn call_to_action(spoken: &[Spoken<'_>], out: &mut Vec<LintFinding>) {
    let ctas: Vec<&str> = spoken
        .iter()
        .filter(|beat| beat.role == Role::CallToAction)
        .map(|beat| beat.text)
        .collect();
    let Some(quote) = ctas.first() else {
        // A shape without a call to action asks for nothing on purpose.
        return;
    };
    if !ctas.iter().any(|text| asks_for_something(text)) {
        out.push(LintFinding::new(
            LintKind::NoCallToAction,
            ASKS_FOR_NOTHING.to_owned(),
            quote,
        ));
    }
}

/// The finding for a call to action that asks for nothing, in a script and in short copy alike.
const ASKS_FOR_NOTHING: &str = "The call to action asks for nothing. Say the one thing to do.";

/// Whether a call to action asks the viewer for something: a question, or one of [`ASKS`].
fn asks_for_something(text: &str) -> bool {
    let folded = fold(text);
    sentences(text).iter().any(|line| asks(line)) || ASKS.iter().any(|word| has(&folded, word))
}

fn body_questions(lines: &[(Role, &str)], out: &mut Vec<LintFinding>) {
    let questions: Vec<&str> = lines
        .iter()
        .filter(|(role, line)| *role == Role::Body && asks(line))
        .map(|(_, line)| *line)
        .collect();
    if questions.len() > 1 {
        out.push(LintFinding::new(
            LintKind::BodyQuestions,
            format!(
                "{} questions after the hook. Only the hook asks: answer the rest as statements.",
                questions.len()
            ),
            questions[0],
        ));
    }
}

// ---------------------------------------------------------------------------------------------
// Short copy: hooks, beats and post captions.
// ---------------------------------------------------------------------------------------------

/// What a piece of short copy is, which decides whether the one-word rule reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// Copy written in sentences: a hook, a beat's sentence, a post caption.
    Sentences,
    /// A title of two to four words: a card title, a pane label, a tier entry. A one-word title is
    /// a heading, not a dramatic one-word sentence.
    Label,
    /// The action a piece closes on, in a few words. Read as a sentence, and it must ask for
    /// something ([`LintKind::NoCallToAction`]).
    CallToAction,
}

/// One piece of copy a viewer reads, in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown<'a> {
    /// What it is.
    pub field: Field,
    /// The words.
    pub text: &'a str,
}

/// The language a batch of short copy is checked in.
///
/// Read once from the whole batch and shared by every item and every rewrite of one. A six-word
/// hook is too short to tell English from Spanish, and a rewrite read on its own could escape the
/// word lists by dropping the common words the reading counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language(Reading);

impl Language {
    /// The language `text` is written in.
    #[must_use]
    pub fn of(text: &str) -> Self {
        Self(Reading::of(text))
    }
}

/// Check one item of short copy: a suggestion's hook, beats, call to action and post caption, or
/// one A/B arm.
///
/// The hard rules apply: they are the AI tells a viewer reads in one line. Of the soft rules, which
/// measure a spoken script, only [`LintKind::NoCallToAction`] does, on a [`Field::CallToAction`]:
/// an end card that asks for nothing wastes the last beat. Short copy has no word target
/// ([`LintKind::Length`]), is too short to need a re-hook ([`LintKind::NoRehook`]) or a breath
/// ([`LintKind::LongSentence`]), and has no beat structure to put a question in
/// ([`LintKind::BodyQuestions`]). [`crate::hooks::score`] already grades a hook's length and
/// specificity, so [`LintKind::LongHook`] and [`LintKind::FlatHook`] would count them twice.
#[must_use]
pub fn check_copy(shown: &[Shown<'_>], language: Language, own: &OwnWords) -> Lint {
    let Language(reading) = language;
    let lines: Vec<&str> = shown
        .iter()
        .flat_map(|piece| sentences(piece.text))
        .collect();
    let mut out = Vec::new();
    if reading.punctuation() {
        punctuation(&lines, &mut out);
    }
    if reading.lexical() {
        contrasts(&lines, &mut out);
        listed(&lines, own, &mut out);
        suspense(&lines, &mut out);
        if let Some(cta) = shown
            .iter()
            .find(|piece| piece.field == Field::CallToAction && !asks_for_something(piece.text))
        {
            out.push(LintFinding::new(
                LintKind::NoCallToAction,
                ASKS_FOR_NOTHING.to_owned(),
                cta.text,
            ));
        }
    }
    if reading.counts_words() {
        let prose: Vec<&str> = shown
            .iter()
            .filter(|piece| piece.field != Field::Label)
            .flat_map(|piece| sentences(piece.text))
            .collect();
        one_word(&prose, &mut out);
    }
    Lint::new(out)
}

// ---------------------------------------------------------------------------------------------
// Text helpers.
// ---------------------------------------------------------------------------------------------

/// The first line `test` holds for.
fn first<'a>(lines: &[&'a str], test: impl Fn(&str) -> bool) -> Option<&'a str> {
    lines.iter().copied().find(|line| test(line))
}

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Whether a sentence is a question, in any script that marks one.
fn asks(line: &str) -> bool {
    line.trim_end_matches(is_closer)
        .ends_with(['?', '\u{ff1f}', '\u{61f}'])
}

fn quoted(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("\"{item}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Lowercase words, single-spaced and fenced with a space at each end, so ` here's ` style
/// phrases match whole words only. Apostrophes are dropped (`it's` is `its`) and every other mark
/// is a space (`game-changer` is `game changer`).
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !matches!(ch, '\'' | '\u{2019}' | '\u{2bc}') && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// Whether fenced, folded text holds `phrase` as whole words. `phrase` is folded here, so lists
/// keep their apostrophes and hyphens.
fn has(folded: &str, phrase: &str) -> bool {
    let phrase = fold(phrase);
    !phrase.trim().is_empty() && folded.contains(&phrase)
}

fn is_closer(ch: char) -> bool {
    matches!(
        ch,
        '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}' | '\u{bb}' | '\u{300d}' | '\u{300f}'
    )
}

/// Split a beat into sentences. `.`, `!`, `?` and `…` end one when whitespace or the end follows,
/// so `3.5x` and `looptake.com` stay whole; the full-width marks end one wherever they are.
/// Closing quotes stay with the sentence they close, and `Dr.` or `U.S.` end nothing.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == '\n' {
            push(&mut out, &text[start..index]);
            start = index + ch.len_utf8();
            continue;
        }
        let wide = matches!(ch, '\u{3002}' | '\u{ff01}' | '\u{ff1f}');
        if !wide && !matches!(ch, '.' | '!' | '?' | '\u{2026}') {
            continue;
        }
        let mut end = index + ch.len_utf8();
        while let Some(&(next_index, next)) = chars.peek() {
            if !(is_closer(next) || matches!(next, '.' | '!' | '?' | '\u{2026}')) {
                break;
            }
            end = next_index + next.len_utf8();
            chars.next();
        }
        let boundary = wide || chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if boundary && !(ch == '.' && abbreviation(&text[start..index])) {
            push(&mut out, &text[start..end]);
            start = end;
        }
    }
    push(&mut out, &text[start..]);
    out
}

/// Whether the word before a full stop is an abbreviation or an initial, not a sentence's end.
fn abbreviation(before: &str) -> bool {
    let Some(word) = before.split_whitespace().last() else {
        return false;
    };
    let word = word.trim_start_matches(|ch: char| !ch.is_alphanumeric());
    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase);
    initial || word.contains('.') || ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

fn push<'a>(out: &mut Vec<&'a str>, candidate: &'a str) {
    let trimmed = candidate.trim();
    if !trimmed.is_empty() {
        out.push(trimmed);
    }
}

/// A talking-head script for 30 seconds that breaks no rule and states only figures the test brand
/// stands behind: the base the tests here and in [`super`] edit.
#[cfg(test)]
pub(crate) mod sample {
    /// The hook beat.
    pub(crate) const HOOK: &str =
        "Your website already holds 30 posts a month, and you have not filmed one.";
    /// The turn beat.
    pub(crate) const TURN: &str = "Most founders think marketing needs a free afternoon. But the \
                                   copy is done. It is sitting on your home page right now.";
    /// The payoff beat.
    pub(crate) const PAYOFF: &str = "Looptake reads that page once a day and turns it into 30 posts \
                                     a month. You never open a timeline. Setup takes under four \
                                     minutes from pasting a URL.";
    /// The call to action.
    pub(crate) const CTA: &str = "Paste your URL today and watch tomorrow's video write itself.";
    /// The word target of 30 seconds.
    pub(crate) const TARGET: u32 = 78;
}

#[cfg(test)]
mod tests {
    use super::sample::{CTA, HOOK, PAYOFF, TARGET, TURN};
    use super::*;

    fn script(hook: &str, turn: &str, payoff: &str, cta: &str) -> Lint {
        check(
            &[
                Spoken {
                    role: Role::Hook,
                    text: hook,
                },
                Spoken {
                    role: Role::Body,
                    text: turn,
                },
                Spoken {
                    role: Role::Body,
                    text: payoff,
                },
                Spoken {
                    role: Role::CallToAction,
                    text: cta,
                },
            ],
            TARGET,
            &OwnWords::none(),
        )
    }

    /// The base script with `line` appended to the payoff, which is where a tell would sit.
    fn with_line(line: &str) -> Lint {
        script(HOOK, TURN, &format!("{PAYOFF} {line}"), CTA)
    }

    fn kinds(lint: &Lint) -> Vec<LintKind> {
        lint.findings().iter().map(|finding| finding.kind).collect()
    }

    fn fires(lint: &Lint, kind: LintKind) -> bool {
        kinds(lint).contains(&kind)
    }

    #[test]
    fn the_base_script_passes_with_full_marks() {
        // Every test below edits this script, so it must be clean: a finding here would hide a
        // missing one there.
        let lint = script(HOOK, TURN, PAYOFF, CTA);
        assert_eq!(kinds(&lint), Vec::<LintKind>::new());
        assert_eq!(lint.score(), 100);
        assert!(lint.passes());
    }

    #[test]
    fn a_hard_finding_costs_fifteen_a_soft_one_five_and_the_score_stops_at_zero() {
        let finding = |kind| LintFinding::new(kind, String::new(), "");
        let lint = Lint::new(vec![finding(LintKind::EmDash), finding(LintKind::Length)]);
        assert_eq!(lint.score(), 80);
        assert!(!lint.passes(), "a hard finding fails at any score");

        let soft = Lint::new(vec![finding(LintKind::Length), finding(LintKind::LongHook)]);
        assert_eq!(soft.score(), 90);
        assert!(soft.passes(), "two soft findings still pass");

        let three = Lint::new(vec![
            finding(LintKind::Length),
            finding(LintKind::LongHook),
            finding(LintKind::FlatHook),
        ]);
        assert!(!three.passes(), "85 is under the bar");

        let every = Lint::new(
            [
                LintKind::EmDash,
                LintKind::Semicolon,
                LintKind::ItsNotXItsY,
                LintKind::NotJustXButY,
                LintKind::Filler,
                LintKind::FakeSuspense,
                LintKind::BannedWord,
                LintKind::Length,
            ]
            .into_iter()
            .map(finding)
            .collect(),
        );
        assert_eq!(every.score(), 0);
    }

    #[test]
    fn a_stored_check_is_one_finding_per_rule_and_its_score_is_recomputed() {
        // A stored score is a cache. Reading back a doctored one, or a list that repeats a rule,
        // must not change what the script is worth.
        let json = serde_json::json!({
            "score": 100,
            "findings": [
                {"kind": "semicolon", "message": "a", "quote": "x; y"},
                {"kind": "semicolon", "message": "b", "quote": "z; w"},
                {"kind": "noRehook", "message": "c", "quote": ""},
            ],
        });
        let lint: Lint = serde_json::from_value(json).expect("parse");
        assert_eq!(lint.score(), 80);
        assert_eq!(kinds(&lint), vec![LintKind::Semicolon, LintKind::NoRehook]);
        let round = serde_json::to_value(&lint).expect("serialise");
        assert_eq!(round["score"], 80);
        assert_eq!(round["findings"][1]["kind"], "noRehook");
    }

    #[test]
    fn an_em_dash_is_hard_and_a_hyphen_or_a_range_is_not() {
        assert!(fires(
            &with_line("It posts daily — even on weekends."),
            LintKind::EmDash
        ));
        assert!(fires(
            &with_line("It posts daily – even on weekends."),
            LintKind::EmDash
        ));
        assert!(fires(
            &with_line("It posts daily -- even on weekends."),
            LintKind::EmDash
        ));
        let plain = with_line("It is short-form, 3–5 days a week.");
        assert!(!fires(&plain, LintKind::EmDash), "{plain:?}");
        assert_eq!(
            with_line("x — y").findings()[0].quote,
            "x — y",
            "the quote is the sentence it fired on"
        );
    }

    #[test]
    fn a_semicolon_is_hard() {
        assert!(fires(
            &with_line("It posts daily; you rest."),
            LintKind::Semicolon
        ));
        assert!(!fires(
            &with_line("It posts daily, and you rest."),
            LintKind::Semicolon
        ));
    }

    #[test]
    fn its_not_x_its_y_is_hard_in_every_form_it_takes() {
        for line in [
            "It's not a tool, it's a team.",
            "It’s not about the edit, it’s about the habit.",
            "This isn't just a scheduler, it's your whole content team.",
            "Marketing isn't a task, it's a habit.",
            "They aren't ads, they're stories.",
            "That's not a bug, that's the product.",
        ] {
            assert!(fires(&with_line(line), LintKind::ItsNotXItsY), "{line}");
        }
        let pair = with_line("It's not about the camera. It's about the copy.");
        assert!(fires(&pair, LintKind::ItsNotXItsY), "{pair:?}");
    }

    #[test]
    fn a_plain_negation_is_not_its_not_x_its_y() {
        for line in [
            "It's not hard to set up.",
            "It's not hard to set up. It's free for the first week.",
            "It's not cheap, but it's worth it.",
            "If it's not live by Friday, it's free.",
            "It's not hard to set up, and it takes four minutes.",
            "Not bad, but pricey.",
        ] {
            let lint = with_line(line);
            assert!(!fires(&lint, LintKind::ItsNotXItsY), "{line}: {lint:?}");
        }
    }

    #[test]
    fn not_just_x_but_y_is_hard_and_not_x_but_y_is_not() {
        for line in [
            "It's not just faster but cheaper.",
            "Not only does it post, but it also replies.",
            "Looptake isn't just a scheduler, but a writer.",
        ] {
            assert!(fires(&with_line(line), LintKind::NotJustXButY), "{line}");
        }
        for line in [
            "Not bad, but pricey.",
            "It's not just you.",
            "You don't just post. You plan.",
        ] {
            let lint = with_line(line);
            assert!(!fires(&lint, LintKind::NotJustXButY), "{line}: {lint:?}");
        }
    }

    #[test]
    fn filler_and_stage_directions_are_hard() {
        for line in [
            "Here's the thing.",
            "Let that sink in.",
            "At the end of the day, you need posts.",
            "Imagine this: a feed that fills itself.",
            "The truth is, nobody reads captions.",
            "Whether you're a founder or a freelancer, this works.",
        ] {
            let lint = with_line(line);
            assert!(fires(&lint, LintKind::Filler), "{line}");
        }
        let lint = with_line("Here's the thing. Let that sink in.");
        let message = &lint.findings()[0].message;
        assert!(message.contains("\"here's the thing\""), "{message}");
        assert!(message.contains("\"let that sink in\""), "{message}");
        for line in [
            "Here is the tool.",
            "The truth comes out in week two.",
            "Imagine posting every day.",
        ] {
            assert!(!fires(&with_line(line), LintKind::Filler), "{line}");
        }
    }

    #[test]
    fn an_announced_twist_is_hard() {
        for line in [
            "Spoiler: it works.",
            "Plot twist: it was the caption.",
            "But here's where it gets interesting.",
            "The best part? It is free.",
            "And the result? 30 posts a month.",
            "Guess what? It posted itself.",
        ] {
            assert!(fires(&with_line(line), LintKind::FakeSuspense), "{line}");
        }
        for line in [
            "What's the catch? There is none.",
            "No spoilers here.",
            "The best part of the week is Friday.",
            "The result is 30 posts a month.",
        ] {
            let lint = with_line(line);
            assert!(!fires(&lint, LintKind::FakeSuspense), "{line}: {lint:?}");
        }
    }

    #[test]
    fn a_banned_word_is_hard_in_any_of_its_forms() {
        for line in [
            "It leverages your site.",
            "Unlock your feed.",
            "A seamless setup.",
            "It is a game-changer.",
            "A game changer for founders.",
            "Take your feed to the next level.",
            "Let's dive into the numbers.",
            "Supercharged posting.",
            "It empowers you to post.",
        ] {
            assert!(fires(&with_line(line), LintKind::BannedWord), "{line}");
        }
        // Whole words only.
        for line in [
            "Our realtor clients love it.",
            "The levers are simple.",
            "Harnessless dogs are not our market.",
        ] {
            assert!(!fires(&with_line(line), LintKind::BannedWord), "{line}");
        }
    }

    #[test]
    fn a_banned_word_the_brand_uses_about_itself_is_its_vocabulary() {
        // A harness maker has to be able to say "harness". The exemption is per term, so it does
        // not let the rest of the ban list through.
        let mut brand = crate::fixtures::brand();
        brand.identity = "Trailpaw makes no-pull dog harnesses for city walks.".to_owned();
        let own = OwnWords::of(&brand);
        let beats = |payoff: &str| {
            check(
                &[
                    Spoken {
                        role: Role::Hook,
                        text: HOOK,
                    },
                    Spoken {
                        role: Role::Body,
                        text: TURN,
                    },
                    Spoken {
                        role: Role::Body,
                        text: payoff,
                    },
                    Spoken {
                        role: Role::CallToAction,
                        text: CTA,
                    },
                ],
                TARGET,
                &own,
            )
        };
        assert!(!fires(
            &beats(&format!("{PAYOFF} The harness clips on.")),
            LintKind::BannedWord
        ));
        assert!(fires(
            &beats(&format!("{PAYOFF} The harness is seamless.")),
            LintKind::BannedWord
        ));
    }

    #[test]
    fn a_metaphor_punchline_is_hard() {
        for line in [
            "Your homepage is a goldmine.",
            "That is the secret sauce.",
            "It is a cheat code for founders.",
        ] {
            assert!(
                fires(&with_line(line), LintKind::MetaphorPunchline),
                "{line}"
            );
        }
        assert!(!fires(
            &with_line("The sauce is on the page."),
            LintKind::MetaphorPunchline
        ));
    }

    #[test]
    fn one_dramatic_one_word_sentence_is_allowed_and_two_are_not() {
        assert!(!fires(&with_line("Done."), LintKind::OneWordSentences));
        let two = with_line("Done. Posted.");
        assert!(fires(&two, LintKind::OneWordSentences), "{two:?}");
        // An abbreviation or an initial is not a sentence.
        let titles = with_line("Ask Dr. Lee or J. Park about it.");
        assert!(!fires(&titles, LintKind::OneWordSentences), "{titles:?}");
    }

    #[test]
    fn a_script_outside_its_tolerance_is_soft() {
        let short = script(HOOK, "Done today.", "It posts.", CTA);
        assert!(fires(&short, LintKind::Length), "{short:?}");
        assert_eq!(short.findings()[0].kind.severity(), Severity::Soft);
        let long = with_line(&"It posts every day for you. ".repeat(6));
        assert!(fires(&long, LintKind::Length), "{long:?}");
        assert!(!fires(&with_line("It posts every day."), LintKind::Length));
    }

    #[test]
    fn a_hook_whose_first_sentence_runs_long_is_soft() {
        let long = script(
            "Your website already holds 30 posts a month and every one of them is sitting there \
             unused today.",
            TURN,
            PAYOFF,
            CTA,
        );
        assert!(fires(&long, LintKind::LongHook), "{long:?}");
        // The first sentence is what is measured; a second line under it is the hook's twist.
        let two = script(
            "Your site holds 30 posts. You have filmed none of them.",
            TURN,
            PAYOFF,
            CTA,
        );
        assert!(!fires(&two, LintKind::LongHook), "{two:?}");
    }

    #[test]
    fn a_hook_with_no_number_and_no_name_is_soft() {
        let flat = script("Your website already wrote your posts.", TURN, PAYOFF, CTA);
        assert!(fires(&flat, LintKind::FlatHook), "{flat:?}");
        for hook in [
            "Your website already wrote three months of posts.",
            "Your website already wrote your TikTok posts.",
            "Founders, your website already wrote your posts for Looptake.",
            "AI wrote your posts.",
        ] {
            let lint = script(hook, TURN, PAYOFF, CTA);
            assert!(!fires(&lint, LintKind::FlatHook), "{hook}: {lint:?}");
        }
        // `I` is not a name.
        let pronoun = script("Yesterday I deleted my posts.", TURN, PAYOFF, CTA);
        assert!(fires(&pronoun, LintKind::FlatHook), "{pronoun:?}");
    }

    #[test]
    fn a_sentence_too_long_to_say_in_one_breath_is_soft() {
        let breathless = with_line(
            "You paste the address of your website and it reads every page and writes the hook \
             and the lines and the caption and posts them all to three platforms every single \
             morning while you sleep.",
        );
        assert!(fires(&breathless, LintKind::LongSentence), "{breathless:?}");
    }

    #[test]
    fn questions_belong_to_the_hook_and_the_call_to_action() {
        let asked = with_line("Why does this matter? Who has the time?");
        assert!(fires(&asked, LintKind::BodyQuestions), "{asked:?}");
        assert!(!fires(
            &with_line("Who has the time?"),
            LintKind::BodyQuestions
        ));
        let framed = script(
            "Why is your feed empty? 30 posts are on your site.",
            TURN,
            PAYOFF,
            "Where would you post first? Comment below.",
        );
        assert!(!fires(&framed, LintKind::BodyQuestions), "{framed:?}");
    }

    #[test]
    fn a_long_stretch_with_no_re_hook_is_soft_at_eight_seconds_of_speech() {
        // Eight seconds at the delivery rate is twenty words.
        assert_eq!(word_target(REHOOK_GAP_MS), 20);
        let flat = script(
            HOOK,
            "Most founders think marketing needs a free afternoon. They block a day for it. \
             They open the editor and stare at a blank timeline.",
            PAYOFF,
            CTA,
        );
        assert!(fires(&flat, LintKind::NoRehook), "{flat:?}");
        let finding = flat
            .findings()
            .iter()
            .find(|finding| finding.kind == LintKind::NoRehook)
            .expect("finding");
        assert!(finding.quote.starts_with("Most founders"), "{finding:?}");
        assert!(finding.message.contains("every 20 words"), "{finding:?}");
        // A number, a turn word or a question each reset the stretch.
        let turned = script(
            HOOK,
            "Most founders think marketing needs a free afternoon. They block a day for it. But \
             they open the editor and stare at a blank timeline.",
            PAYOFF,
            CTA,
        );
        assert!(!fires(&turned, LintKind::NoRehook), "{turned:?}");
    }

    #[test]
    fn a_call_to_action_that_asks_for_nothing_is_soft() {
        let slogan = script(HOOK, TURN, PAYOFF, "Marketing that ships while you build.");
        assert!(fires(&slogan, LintKind::NoCallToAction), "{slogan:?}");
        for cta in [
            "Comment SHIP and I will send you the setup.",
            "Which one would you rank first?",
            "Try it free for a week.",
        ] {
            let lint = script(HOOK, TURN, PAYOFF, cta);
            assert!(!fires(&lint, LintKind::NoCallToAction), "{cta}: {lint:?}");
        }
        // No call-to-action beat, no expectation.
        let none = check(
            &[Spoken {
                role: Role::Hook,
                text: HOOK,
            }],
            14,
            &OwnWords::none(),
        );
        assert!(!fires(&none, LintKind::NoCallToAction), "{none:?}");
    }

    #[test]
    fn the_language_of_a_script_is_read_from_its_letters() {
        assert_eq!(
            Reading::of(&format!("{HOOK} {TURN} {PAYOFF} {CTA}")),
            Reading::English
        );
        assert_eq!(
            Reading::of(
                "Tu web ya tiene 30 publicaciones al mes y todavía no has grabado ninguna. \
                 Looptake lee la página una vez al día."
            ),
            Reading::Latin
        );
        assert_eq!(
            Reading::of(
                "Deine Website hat schon 30 Beiträge im Monat, und du hast noch keinen gedreht. \
                 Das Setup dauert keine vier Minuten."
            ),
            Reading::Latin
        );
        assert_eq!(
            Reading::of("Je website heeft al 30 posts per maand en het is klaar voor gebruik."),
            Reading::Latin
        );
        assert_eq!(
            Reading::of("У вашего сайта уже есть 30 постов в месяц — и вы не сняли ни одного."),
            Reading::Spaced
        );
        assert_eq!(
            Reading::of("Η ιστοσελίδα σας έχει ήδη 30 αναρτήσεις; Δεν τις έχετε δει."),
            Reading::Spaced
        );
        assert_eq!(
            Reading::of("あなたのサイトにはもう月30本の投稿があります。TikTokで使えます。"),
            Reading::Unspaced
        );
    }

    #[test]
    fn english_word_rules_stay_silent_on_a_script_in_another_language() {
        // A Spanish script has none of the English cue words, names no thing in capitals and asks
        // with Spanish verbs, so every English word rule would fire on it.
        let spanish = check(
            &[
                Spoken {
                    role: Role::Hook,
                    text: "Tu web ya tiene treinta publicaciones al mes y no has grabado ninguna.",
                },
                Spoken {
                    role: Role::Body,
                    text: "Muchos fundadores creen que el marketing necesita una tarde libre. \
                           Pero el texto ya existe en tu página de inicio. Looptake lo lee \
                           una vez al día y lo convierte en vídeos cortos.",
                },
                Spoken {
                    role: Role::Body,
                    text: "No abres ningún editor. La configuración tarda menos de cuatro \
                           minutos desde que pegas la dirección de tu web.",
                },
                Spoken {
                    role: Role::CallToAction,
                    text: "Marketing que se publica mientras construyes.",
                },
            ],
            TARGET,
            &OwnWords::none(),
        );
        for kind in [
            LintKind::FlatHook,
            LintKind::NoRehook,
            LintKind::NoCallToAction,
            LintKind::BannedWord,
        ] {
            assert!(!fires(&spanish, kind), "{kind:?}: {spanish:?}");
        }
        // Punctuation and counts still apply in the Latin alphabet.
        let dashed = check(
            &[Spoken {
                role: Role::Hook,
                text: "Tu web ya escribe — sola — treinta vídeos; tú no.",
            }],
            12,
            &OwnWords::none(),
        );
        assert!(fires(&dashed, LintKind::EmDash), "{dashed:?}");
        assert!(fires(&dashed, LintKind::Semicolon), "{dashed:?}");
    }

    #[test]
    fn a_russian_dash_a_greek_question_mark_and_unspaced_text_are_not_findings() {
        let russian = check(
            &[Spoken {
                role: Role::Hook,
                text: "Ваш сайт — это 30 готовых постов в месяц.",
            }],
            8,
            &OwnWords::none(),
        );
        assert!(!fires(&russian, LintKind::EmDash), "{russian:?}");
        let greek = check(
            &[Spoken {
                role: Role::Hook,
                text: "Γιατί δεν δημοσιεύετε; Η σελίδα σας έχει 30 αναρτήσεις.",
            }],
            9,
            &OwnWords::none(),
        );
        assert!(!fires(&greek, LintKind::Semicolon), "{greek:?}");
        // Japanese has no spaces, so a whole sentence is one "word" to a whitespace count.
        let japanese = check(
            &[
                Spoken {
                    role: Role::Hook,
                    text: "あなたのサイトにはもう月30本の投稿があります。",
                },
                Spoken {
                    role: Role::Body,
                    text: "編集は不要です。毎日自動で投稿します。",
                },
                Spoken {
                    role: Role::CallToAction,
                    text: "今すぐURLを貼り付けてください。",
                },
            ],
            TARGET,
            &OwnWords::none(),
        );
        assert_eq!(kinds(&japanese), Vec::<LintKind>::new());
        // A question still counts in any script.
        let asked = check(
            &[
                Spoken {
                    role: Role::Hook,
                    text: "なぜ投稿しないのですか？",
                },
                Spoken {
                    role: Role::Body,
                    text: "時間がないですか？編集が難しいですか？",
                },
            ],
            TARGET,
            &OwnWords::none(),
        );
        assert!(fires(&asked, LintKind::BodyQuestions), "{asked:?}");
    }

    #[test]
    fn sentences_split_on_their_marks_and_not_inside_numbers_or_addresses() {
        assert_eq!(
            sentences("It is 3.5x faster. Visit looptake.com today! Really?"),
            vec!["It is 3.5x faster.", "Visit looptake.com today!", "Really?"]
        );
        assert_eq!(
            sentences("He said \"stop.\" Then he left... And came back."),
            vec!["He said \"stop.\"", "Then he left...", "And came back."]
        );
        assert_eq!(sentences("一つ目。二つ目！"), vec!["一つ目。", "二つ目！"]);
        assert_eq!(sentences("  "), Vec::<&str>::new());
    }

    #[test]
    fn every_banned_word_the_check_enforces_is_the_ban_list_the_prompt_states() {
        // The model is told one list and judged against another otherwise.
        let style = crate::prompt::HOUSE_STYLE;
        let start = style.find("Ban list:").expect("a ban list");
        let rest = &style[start..];
        let end = rest.find("\n- ").unwrap_or(rest.len());
        let stated: Vec<&str> = rest[..end].split('`').skip(1).step_by(2).collect();
        let enforced: Vec<&str> = BANNED.iter().map(|(term, _)| *term).collect();
        assert_eq!(stated, enforced);
    }

    /// English copy from a clean batch, the language the short-copy tests read in.
    const BATCH: &str = "Your homepage already wrote 30 days of video. Looptake reads it once a day \
                         and posts it for you.";

    fn sentence(text: &str) -> Shown<'_> {
        Shown {
            field: Field::Sentences,
            text,
        }
    }

    fn label(text: &str) -> Shown<'_> {
        Shown {
            field: Field::Label,
            text,
        }
    }

    fn copy(shown: &[Shown<'_>]) -> Lint {
        check_copy(shown, Language::of(BATCH), &OwnWords::none())
    }

    #[test]
    fn every_hard_rule_reads_a_hook_of_a_few_words() {
        for (hook, kind) in [
            ("Your site wrote it \u{2014} all of it", LintKind::EmDash),
            ("Your site wrote it; you post it", LintKind::Semicolon),
            ("It's not a tool, it's a habit", LintKind::ItsNotXItsY),
            ("Not just posts but a whole channel", LintKind::NotJustXButY),
            ("Here's the thing about your homepage", LintKind::Filler),
            ("The best part? It posts itself.", LintKind::FakeSuspense),
            ("Seamless posts from your homepage", LintKind::BannedWord),
            ("Your homepage is a goldmine", LintKind::MetaphorPunchline),
            (
                "Stop. Scrolling. Your site wrote 30 posts.",
                LintKind::OneWordSentences,
            ),
        ] {
            let lint = copy(&[sentence(hook)]);
            assert_eq!(kinds(&lint), vec![kind], "{hook}");
            assert_eq!(lint.hard_count(), 1, "{hook}");
        }
        assert_eq!(copy(&[sentence(BATCH)]).score(), 100);
    }

    #[test]
    fn the_rules_for_a_spoken_script_stay_silent_on_short_copy() {
        // A long flat hook, questions in the beats, no call to action and a post caption past one
        // breath: every soft rule would fire on a script like this, and none applies to copy.
        let lint = copy(&[
            sentence(
                "Why does every founder you know keep putting off the marketing they already know \
                 they need to do?",
            ),
            label("What it costs"),
            sentence("What does a month of posts cost you?"),
            label("Who writes"),
            sentence("Who writes the posts when you are busy shipping?"),
            sentence(
                "Your homepage already says what your product does and who it is for and why it \
                 matters to them, and Looptake turns that page into a short video every single \
                 day so your feed keeps moving while you keep building the product.",
            ),
        ]);
        assert_eq!(kinds(&lint), Vec::<LintKind>::new());
    }

    #[test]
    fn a_one_word_label_is_a_title_and_a_one_word_sentence_is_not() {
        let titled = copy(&[
            sentence("Your homepage already wrote 30 posts."),
            label("Speed"),
            sentence("Setup takes four minutes."),
            label("Price"),
            sentence("One plan for every founder."),
        ]);
        assert_eq!(kinds(&titled), Vec::<LintKind>::new());

        // Counted across the item: one in the hook and one in the post caption is two.
        let dramatic = copy(&[
            sentence("Stop. Your homepage already wrote 30 posts."),
            label("Speed"),
            sentence("Setup takes four minutes."),
            sentence("Seriously. Paste your URL today."),
        ]);
        assert_eq!(kinds(&dramatic), vec![LintKind::OneWordSentences]);
    }

    #[test]
    fn an_emoji_on_its_own_line_is_not_a_one_word_sentence() {
        let lint = copy(&[sentence(
            "Your homepage already wrote 30 posts.\n\u{1f447}\nPaste your URL today.\n\u{1f517}",
        )]);
        assert_eq!(kinds(&lint), Vec::<LintKind>::new());
    }

    #[test]
    fn a_short_hook_is_read_in_the_language_of_its_batch() {
        // Four words with no common English word read as another language on their own, so the
        // word lists would let a banned word through.
        let hook = "Seamless posting, zero effort";
        let alone = check_copy(&[sentence(hook)], Language::of(hook), &OwnWords::none());
        assert!(!fires(&alone, LintKind::BannedWord), "{alone:?}");
        assert!(fires(&copy(&[sentence(hook)]), LintKind::BannedWord));

        // A Spanish batch keeps its punctuation rules and drops the English word lists.
        let spanish = Language::of(
            "Tu web ya tiene 30 publicaciones al mes. Looptake lee la página una vez al día.",
        );
        let dashed = check_copy(
            &[sentence("Tu web ya escribe \u{2014} sola. Seamless.")],
            spanish,
            &OwnWords::none(),
        );
        assert_eq!(kinds(&dashed), vec![LintKind::EmDash]);
    }

    #[test]
    fn the_brand_and_the_customer_may_use_their_own_words() {
        let hook = [sentence("Seamless checkout in four minutes")];
        assert!(fires(&copy(&hook), LintKind::BannedWord));
        let own = OwnWords::none().with("A video about our Seamless checkout");
        let lint = check_copy(&hook, Language::of(BATCH), &own);
        assert_eq!(kinds(&lint), Vec::<LintKind>::new());
    }

    #[test]
    fn a_call_to_action_meets_the_hard_rules_and_must_ask_for_something() {
        let cta = |text| Shown {
            field: Field::CallToAction,
            text,
        };
        let hook = sentence("Your homepage already wrote 30 posts.");
        assert_eq!(
            kinds(&copy(&[hook, cta("Follow for part two")])),
            Vec::<LintKind>::new()
        );
        let dashed = copy(&[hook, cta("Follow \u{2014} part two lands tomorrow")]);
        assert_eq!(kinds(&dashed), vec![LintKind::EmDash]);
        assert_eq!(dashed.hard_count(), 1);
        // A slogan on the end card asks for nothing: soft, so it never triggers a repair alone.
        let slogan = copy(&[hook, cta("Content on autopilot")]);
        assert_eq!(kinds(&slogan), vec![LintKind::NoCallToAction]);
        assert_eq!(slogan.hard_count(), 0);
        // And it is a sentence to the one-word rule.
        let terse = copy(&[
            sentence("Stop. Your homepage wrote 30 posts."),
            cta("Follow."),
        ]);
        assert_eq!(kinds(&terse), vec![LintKind::OneWordSentences]);
    }

    #[test]
    fn the_hook_limit_is_the_house_styles_on_screen_limit() {
        assert!(crate::prompt::HOUSE_STYLE.contains("longer than fourteen words"));
        assert_eq!(MAX_HOOK_WORDS, 14);
    }
}
