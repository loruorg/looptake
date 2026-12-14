//! The hook scorer: a caption in, a 0–100 score out.
//!
//! A Rust transliteration of `CONTENT_RUBRIC` in `apps/web/src/lib/score.ts`, which the public
//! `/viral-content-principles` tool runs. Both must give the same integer for the same string:
//! every constant, table and branch here has a counterpart there. The total is the sum of six
//! sub-scores, not a weighted mean. Pure integer arithmetic, so stored scores stay comparable.

use std::collections::BTreeMap;

/// One of the six things measured. `CriterionId` in `score.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HookSignal {
    /// Concrete markers: a digit, a price, a named thing, a concrete noun.
    Specificity,
    /// An open loop the line does not close.
    Curiosity,
    /// Where the payload lands.
    FrontLoading,
    /// Whether it fits in the time a thumb gives it.
    Length,
    /// Whether it is addressed to the viewer.
    SecondPerson,
    /// A digit, and how early it appears.
    Numerals,
}

impl HookSignal {
    /// Every signal, heaviest first, as `CRITERIA` declares them in `score.ts`. Declaration order
    /// is also the derived `Ord`, which sets the serialised order of [`HookScore::components`].
    pub const ALL: [Self; 6] = [
        Self::Specificity,
        Self::Curiosity,
        Self::FrontLoading,
        Self::Length,
        Self::SecondPerson,
        Self::Numerals,
    ];

    /// The wire string. `CriterionId` in `score.ts`, character for character.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Specificity => "specificity",
            Self::Curiosity => "curiosity",
            Self::FrontLoading => "frontLoading",
            Self::Length => "length",
            Self::SecondPerson => "secondPerson",
            Self::Numerals => "numerals",
        }
    }

    /// The label shown to a person. `CriterionSpec::label` in `score.ts`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Specificity => "Specificity",
            Self::Curiosity => "Curiosity gap",
            Self::FrontLoading => "Front-loading",
            Self::Length => "Length",
            Self::SecondPerson => "Second person",
            Self::Numerals => "Numerals",
        }
    }

    /// This signal's share of the total (`WEIGHT_*` in `score.ts`). The six sum to 100.
    #[must_use]
    pub const fn weight(self) -> u8 {
        match self {
            Self::Specificity => WEIGHT_SPECIFICITY,
            Self::Curiosity => WEIGHT_CURIOSITY,
            Self::FrontLoading => WEIGHT_FRONT_LOADING,
            Self::Length => WEIGHT_LENGTH,
            Self::SecondPerson => WEIGHT_SECOND_PERSON,
            Self::Numerals => WEIGHT_NUMERALS,
        }
    }

    /// One sentence a customer can act on, shown next to the component score.
    #[must_use]
    pub const fn advice(self) -> &'static str {
        match self {
            Self::Specificity => {
                "Name a number, a price, a real noun or a real name. `Cut checkout to 40 seconds` beats `transform your workflow`."
            }
            Self::Curiosity => "Withhold the answer. Open a loop the viewer has to stay for.",
            Self::FrontLoading => {
                "Delete the run-up. Whatever is interesting has to be in the first three words."
            }
            Self::Length => {
                "Aim for five to twelve words. Longer than that and the thumb moves first."
            }
            Self::SecondPerson => "Say `you`. A hook about the brand is a hook about nobody.",
            Self::Numerals => "Put a digit in it, and put it near the front.",
        }
    }
}

impl std::fmt::Display for HookSignal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a total reads to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HookBand {
    /// Nothing here stops a scroll.
    Weak,
    /// Publishable, unremarkable. `workable` on the published page.
    Fair,
    /// Worth posting.
    Strong,
    /// Rare. A subdivision of `Strong`, not a public band.
    Exceptional,
}

impl HookBand {
    /// The label shown to a person.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Weak => "Weak",
            Self::Fair => "Workable",
            Self::Strong => "Strong",
            Self::Exceptional => "Exceptional",
        }
    }
}

/// The lowest total in each band.
///
/// [`FAIR_FLOOR`] and [`STRONG_FLOOR`] match `BANDS` in `score.ts` (45 and 70). [`crate::suggest`]
/// refuses a batch averaging below `FAIR`.
pub const WEAK_FLOOR: u8 = 0;
/// Lowest total in the `Fair` band, which the published tool calls `Workable`.
pub const FAIR_FLOOR: u8 = 45;
/// Lowest total in the `Strong` band.
pub const STRONG_FLOOR: u8 = 70;
/// Lowest total in the `Exceptional` band: a dashboard-only subdivision of `Strong`, not a band
/// the public page draws.
pub const EXCEPTIONAL_FLOOR: u8 = 85;

/// A scored caption.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookScore {
    /// 0–100. The sum of the six components, exactly as `scoreText` sums its six
    /// `CriterionResult.points`.
    pub total: u8,
    /// Each signal's awarded points, `0..=`[`HookSignal::weight`], as `CriterionResult.points` in
    /// `score.ts`, so [`HookScore::total`] is the plain sum. A `BTreeMap` so serialised order is
    /// stable across processes.
    pub components: BTreeMap<HookSignal, u8>,
    /// What the scorer noticed, in order. Static forms of the `note`s in `score.ts`, without the
    /// interpolated words.
    pub notes: Vec<&'static str>,
}

impl HookScore {
    /// Which band the total falls in.
    #[must_use]
    pub const fn band(&self) -> HookBand {
        if self.total >= EXCEPTIONAL_FLOOR {
            HookBand::Exceptional
        } else if self.total >= STRONG_FLOOR {
            HookBand::Strong
        } else if self.total >= FAIR_FLOOR {
            HookBand::Fair
        } else {
            HookBand::Weak
        }
    }

    /// One component's awarded points, `0..=`[`HookSignal::weight`].
    #[must_use]
    pub fn component(&self, signal: HookSignal) -> u8 {
        self.components.get(&signal).copied().unwrap_or(0)
    }

    /// The signal that cost the most points (`weight - points`), as `weakestCriterion` in
    /// `score.ts`. Ties break toward the heavier weight.
    #[must_use]
    pub fn weakest(&self) -> HookSignal {
        let mut worst = HookSignal::Specificity;
        let mut worst_shortfall = 0_u8;
        for signal in HookSignal::ALL {
            let shortfall = signal.weight().saturating_sub(self.component(signal));
            if shortfall > worst_shortfall {
                worst_shortfall = shortfall;
                worst = signal;
            }
        }
        worst
    }
}

/// Score a caption, 0–100. `scoreText(input, CONTENT_RUBRIC)` in `score.ts`.
///
/// Deterministic and total: an empty string scores 0 (`Weak`).
#[must_use]
pub fn score(caption: &str) -> HookScore {
    let parsed = Parsed::of(caption);
    let mut notes = Vec::new();
    let mut components = BTreeMap::new();
    let mut total = 0_u16;

    for signal in HookSignal::ALL {
        let points = match signal {
            HookSignal::Specificity => parsed.specificity(&mut notes),
            HookSignal::Curiosity => parsed.curiosity(&mut notes),
            HookSignal::FrontLoading => parsed.front_loading(&mut notes),
            HookSignal::Length => parsed.length(&mut notes),
            HookSignal::SecondPerson => parsed.second_person(&mut notes),
            HookSignal::Numerals => parsed.numerals(&mut notes),
        };
        total += u16::from(points);
        components.insert(signal, points);
    }

    HookScore {
        // Each component is clamped to its weight and the weights sum to 100; the clamp mirrors
        // `score.ts`.
        total: u8::try_from(total.min(100)).unwrap_or(100),
        components,
        notes,
    }
}

// ---------------------------------------------------------------------------------------------
// Weights. `WEIGHT_*` in `score.ts`.
// ---------------------------------------------------------------------------------------------

const WEIGHT_SPECIFICITY: u8 = 26;
const WEIGHT_CURIOSITY: u8 = 22;
const WEIGHT_FRONT_LOADING: u8 = 18;
const WEIGHT_LENGTH: u8 = 14;
const WEIGHT_SECOND_PERSON: u8 = 12;
const WEIGHT_NUMERALS: u8 = 8;

// ---------------------------------------------------------------------------------------------
// Sub-weights: the internal bands of each criterion, printed on the public page.
// ---------------------------------------------------------------------------------------------

/// Each distinct kind of concrete marker found, up to the cap.
const SPECIFICITY_PER_MARKER: i32 = 7;
/// Four kinds exist; three earn points and the fourth earns the density bonus instead.
const SPECIFICITY_MARKER_CAP: usize = 3;
/// Paid once, for a line carrying every kind of marker at once.
const SPECIFICITY_DENSITY_BONUS: i32 = 5;
/// Charged per word from the vague table, against whatever the markers earned.
const VAGUE_PENALTY: i32 = 6;

/// Paid per phrase from the curiosity table.
const CURIOSITY_PER_TRIGGER: i32 = 11;
/// Two triggers is a hook. Three is a tease, and the third one earns nothing.
const CURIOSITY_TRIGGER_CAP: usize = 2;
/// Charged per phrase that answers the line before anyone has asked.
const CLOSED_PENALTY: i32 = 8;

/// The payload word lands in the first three words.
const FRONT_TIER_IMMEDIATE: i32 = 18;
/// It lands in words four or five.
const FRONT_TIER_NEAR: i32 = 13;
/// It lands in words six to eight, which on screen is the second line.
const FRONT_TIER_LATE: i32 = 7;
/// Charged when the opening words are throat-clearing from the warm-up table.
const WARM_UP_PENALTY: i32 = 8;
/// How many words at the front are inspected for a warm-up phrase.
const WARM_UP_WINDOW: usize = 6;

/// Word count inside the rubric's ideal band.
const LENGTH_IN_BAND: i32 = 14;
/// Within one step of the band.
const LENGTH_NEAR_BAND: i32 = 9;
/// Within two steps of the band.
const LENGTH_FAR_BAND: i32 = 5;
/// How wide a step outside the band is, in words.
const LENGTH_BAND_STEP: usize = 3;
/// Charged when the line is over the character ceiling, whatever its word count.
const LENGTH_OVERLONG_PENALTY: i32 = 4;

/// The first second-person word.
const SECOND_PERSON_FIRST: i32 = 8;
/// A second, distinct one. Sustained address rather than a single "your" bolted on.
const SECOND_PERSON_SUSTAINED: i32 = 4;
/// Charged per corporate first-person plural. "I" is not penalised; "we" is.
const CORPORATE_VOICE_PENALTY: i32 = 5;

/// A digit inside the first three words.
const NUMERAL_FRONT: i32 = 8;
/// A digit anywhere else in the line.
const NUMERAL_PRESENT: i32 = 5;
/// A number spelled out in letters, which does not stop the eye the way a digit does.
const NUMERAL_SPELLED: i32 = 3;
/// How many words at the front count as "in front" for the numeral criterion.
const NUMERAL_FRONT_WINDOW: usize = 3;

/// Inclusive word band that scores full marks for length. `CONTENT_RUBRIC.idealWords`.
/// Five to twelve words is one glance.
const IDEAL_WORDS_LOW: usize = 5;
/// The top of that band.
const IDEAL_WORDS_HIGH: usize = 12;

/// The character ceiling (`CONTENT_RUBRIC.maxCharacters`): about two lines in the deck's hook box.
const MAX_HOOK_CHARS: usize = 90;

// ---------------------------------------------------------------------------------------------
// Tables. `CONTENT_RUBRIC` and the shared tables in `score.ts`, in the same order.
// ---------------------------------------------------------------------------------------------

/// Words that prove the line is about a real thing. `CONTENT_RUBRIC.concrete`.
const CONCRETE: &[&str] = &[
    "second",
    "seconds",
    "minute",
    "minutes",
    "hour",
    "hours",
    "day",
    "days",
    "week",
    "weeks",
    "month",
    "months",
    "year",
    "years",
    "percent",
    "dollar",
    "dollars",
    "price",
    "pricing",
    "refund",
    "invoice",
    "invoices",
    "receipt",
    "inbox",
    "email",
    "emails",
    "signup",
    "signups",
    "customer",
    "customers",
    "buyer",
    "buyers",
    "subscriber",
    "subscribers",
    "follower",
    "followers",
    "checkout",
    "cart",
    "carts",
    "shipping",
    "returns",
    "warranty",
    "ingredient",
    "ingredients",
    "recipe",
    "battery",
    "commute",
    "rent",
    "mortgage",
    "tax",
    "taxes",
    "payroll",
    "spreadsheet",
    "screenshot",
    "deadline",
    "budget",
    "margin",
    "margins",
    "waitlist",
    "churn",
    "retention",
    "demo",
    "trial",
    "onboarding",
    "ticket",
    "tickets",
    "queue",
];

/// Words that could be written about any product by anyone. `CONTENT_RUBRIC.vague`.
const VAGUE: &[&str] = &[
    "amazing",
    "incredible",
    "awesome",
    "powerful",
    "innovative",
    "cutting-edge",
    "world-class",
    "ultimate",
    "insane",
    "epic",
    "stuff",
    "things",
    "great",
    "quality",
    "unique",
    "exciting",
    "solution",
    "solutions",
    "platform",
    "journey",
    "robust",
    "holistic",
    "literally",
    "basically",
    "honestly",
    "very",
    "really",
    "super",
    "best",
    "top",
];

/// Phrases that open a question the reader wants closed. `CONTENT_RUBRIC.curiosity`.
const CURIOSITY: &[&str] = &[
    "why",
    "how",
    "what",
    "nobody",
    "no one",
    "most people",
    "everyone",
    "stop",
    "never",
    "the reason",
    "turns out",
    "mistake",
    "mistakes",
    "wrong",
    "before you",
    "if you",
    "worst",
    "secret",
    "actually",
    "the one thing",
    "until",
    "unless",
    "instead",
    "without",
    "still",
    "here is",
    "this is what",
    "what happens",
    "the moment",
    "the truth",
    "i stopped",
    "i tried",
    "i was",
];

/// Phrases that close the question, or ask for a decision before earning one.
/// `CONTENT_RUBRIC.closed`.
const CLOSED: &[&str] = &[
    "link in bio",
    "check out",
    "sign up",
    "download now",
    "buy now",
    "introducing",
    "excited to announce",
    "we are excited",
    "learn more",
    "click here",
    "swipe up",
    "our new",
    "available now",
    "limited time",
    "follow for more",
];

/// Openings that spend the first second on nothing. `CONTENT_RUBRIC.warmUp`.
const WARM_UP: &[&str] = &[
    "hey guys",
    "what is up",
    "in this video",
    "today i want",
    "today we",
    "let me tell you",
    "have you ever wondered",
    "so basically",
    "i just wanted",
    "as a",
    "in order to",
    "when it comes to",
    "a lot of people",
    "first of all",
    "i am going to",
];

/// Second-person markers. `SECOND_PERSON_WORDS`. Pronouns only: "everyone" or "people" are third
/// person.
const SECOND_PERSON_WORDS: &[&str] = &[
    "you",
    "your",
    "you're",
    "you've",
    "you'll",
    "you'd",
    "yours",
    "yourself",
    "yourselves",
];

/// Corporate first person. `CORPORATE_VOICE_WORDS`. "I" is absent on purpose: a person's
/// first-person hook is strong; a company's is an announcement.
const CORPORATE_VOICE_WORDS: &[&str] = &["we", "our", "ours", "we're", "we've", "we'll", "us"];

/// Numbers written as words. `SPELLED_NUMBERS`.
const SPELLED_NUMBERS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "twenty", "fifty", "hundred", "thousand", "million", "dozen", "half", "twice",
    "double",
];

/// Words capitalised for grammar rather than because they name something.
/// `CAPITALISED_STOPWORDS`. Catches title-case lines past the sentence-initial skip.
const CAPITALISED_STOPWORDS: &[&str] = &[
    "i", "the", "a", "an", "and", "but", "or", "if", "so", "this", "that", "these", "those", "you",
    "your", "we", "our", "my", "it", "they", "their", "what", "why", "how", "when", "where", "who",
    "most", "every", "no", "nobody", "never", "stop", "here", "there", "after", "before",
    "instead", "without", "is", "are", "do", "don't", "new",
];

// ---------------------------------------------------------------------------------------------
// Parsing. `parse()` in `score.ts`.
// ---------------------------------------------------------------------------------------------

struct Parsed {
    /// Lower-cased words with punctuation stripped, apostrophes and hyphens kept.
    tokens: Vec<String>,
    /// `" a b c "`, so a phrase lookup is one `contains` with word boundaries built in.
    padded: String,
    /// Whether any capitalised word is a name rather than grammar.
    has_proper_noun: bool,
    /// Whether the line carries a price or a percentage.
    has_price_or_percent: bool,
    words: usize,
    characters: usize,
}

impl Parsed {
    fn of(input: &str) -> Self {
        let raw = input.trim();

        // `raw.toLowerCase().replace(/[‘’]/g, "'").replace(/[“”]/g, '"')`, then
        // `.replace(/[^a-z0-9'\- ]+/g, ' ')`. The curly-quote fold must come first or `you’re`
        // splits into two words.
        let lowered: String = raw
            .to_lowercase()
            .chars()
            .map(|c| match c {
                '\u{2018}' | '\u{2019}' => '\'',
                '\u{201c}' | '\u{201d}' => '"',
                other => other,
            })
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '\'' || c == '-' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        let tokens: Vec<String> = lowered.split_whitespace().map(ToOwned::to_owned).collect();

        Self {
            padded: format!(" {} ", tokens.join(" ")),
            has_proper_noun: has_proper_noun(raw),
            has_price_or_percent: has_price_or_percent(&raw.to_lowercase()),
            words: tokens.len(),
            // `raw.length` in JavaScript counts UTF-16 code units (an emoji is two), so match it.
            characters: raw.encode_utf16().count(),
            tokens,
        }
    }

    /// `phraseHits`: the table entries present as whole words. Multi-word entries match only on
    /// word boundaries, which is what the surrounding spaces buy.
    fn phrase_hits(&self, table: &[&str]) -> usize {
        table
            .iter()
            .filter(|phrase| self.padded.contains(&format!(" {phrase} ")))
            .count()
    }

    /// `firstPhraseIndex`: the token index at which any phrase in the table starts.
    fn first_phrase_index(&self, table: &[&str]) -> Option<usize> {
        for index in 0..self.tokens.len() {
            let tail = self.tokens[index..].join(" ");
            for phrase in table {
                if tail == *phrase || tail.starts_with(&format!("{phrase} ")) {
                    return Some(index);
                }
            }
        }
        None
    }

    /// `firstTokenIndex(hasDigit)`.
    fn first_digit_index(&self) -> Option<usize> {
        self.tokens
            .iter()
            .position(|token| token.chars().any(|c| c.is_ascii_digit()))
    }

    /// Specificity. Four kinds of marker, each counted once: kinds, not occurrences.
    fn specificity(&self, notes: &mut Vec<&'static str>) -> u8 {
        let concrete = self.phrase_hits(CONCRETE);
        let vague = self.phrase_hits(VAGUE);

        let mut markers = 0_usize;
        if self.first_digit_index().is_some() {
            markers += 1;
        }
        if self.has_price_or_percent {
            markers += 1;
        }
        if self.has_proper_noun {
            markers += 1;
        }
        if concrete > 0 {
            markers += 1;
        }

        let counted = markers.min(SPECIFICITY_MARKER_CAP);
        let density = if markers > SPECIFICITY_MARKER_CAP {
            SPECIFICITY_DENSITY_BONUS
        } else {
            0
        };
        let earned = i32::try_from(counted).unwrap_or(0) * SPECIFICITY_PER_MARKER + density;
        let points = clamp(
            earned - i32::try_from(vague).unwrap_or(0) * VAGUE_PENALTY,
            WEIGHT_SPECIFICITY,
        );

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if markers == 0 && vague > 0 {
            notes.push("No concrete marker, and words that could be written about anything.");
        } else if markers == 0 {
            notes
                .push("No number, no name and no concrete noun. There is nothing here to picture.");
        } else if vague > 0 {
            notes.push("Concrete markers, held back by filler that fits any product.");
        } else if markers > SPECIFICITY_MARKER_CAP {
            notes.push(
                "Every kind of marker is present. This line could only have been written about one thing.",
            );
        }
        points
    }

    /// Curiosity gap. Two triggers is the ceiling: a line stacking four of them is not twice as
    /// interesting as one with two, it is a tease.
    fn curiosity(&self, notes: &mut Vec<&'static str>) -> u8 {
        let triggers = self.phrase_hits(CURIOSITY);
        let closers = self.phrase_hits(CLOSED);
        let counted = triggers.min(CURIOSITY_TRIGGER_CAP);
        let points = clamp(
            i32::try_from(counted).unwrap_or(0) * CURIOSITY_PER_TRIGGER
                - i32::try_from(closers).unwrap_or(0) * CLOSED_PENALTY,
            WEIGHT_CURIOSITY,
        );

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if closers > 0 && triggers == 0 {
            notes.push(
                "A call to action asks for a decision before the line has earned one, and nothing is left open.",
            );
        } else if closers > 0 {
            notes.push("An open question, then a call to action closes it in the same breath.");
        } else if triggers == 0 {
            notes.push(
                "The line states rather than asks. Nothing is left open for anyone to close.",
            );
        } else if triggers >= CURIOSITY_TRIGGER_CAP {
            notes.push("A question is open, and this line is not where it gets answered.");
        } else {
            notes.push("One opening. A second one would carry the gap further.");
        }
        points
    }

    /// Front-loading. The payload is the first token that is a digit, a curiosity trigger or a
    /// concrete noun; its index is the whole measurement.
    fn front_loading(&self, notes: &mut Vec<&'static str>) -> u8 {
        let payload = [
            self.first_digit_index(),
            self.first_phrase_index(CURIOSITY),
            self.first_phrase_index(CONCRETE),
        ]
        .into_iter()
        .flatten()
        .min();

        let head = format!(
            " {} ",
            self.tokens[..self.tokens.len().min(WARM_UP_WINDOW)].join(" ")
        );
        let warm_ups = WARM_UP
            .iter()
            .filter(|phrase| head.contains(&format!(" {phrase} ")))
            .count();

        let tier = match payload {
            Some(0..=2) => FRONT_TIER_IMMEDIATE,
            Some(3..=4) => FRONT_TIER_NEAR,
            Some(5..=7) => FRONT_TIER_LATE,
            _ => 0,
        };
        let points = clamp(
            tier - i32::try_from(warm_ups).unwrap_or(0) * WARM_UP_PENALTY,
            WEIGHT_FRONT_LOADING,
        );

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if payload.is_none() {
            notes.push("No number, question or concrete noun anywhere in the line.");
        } else if warm_ups > 0 {
            notes.push("The first words are a run-up. Delete everything before the payload.");
        } else if payload.is_some_and(|index| index <= 2) {
            notes.push(
                "The payload lands in the first three words. Nothing is spent getting there.",
            );
        } else {
            notes.push("The words before the payload are doing nothing.");
        }
        points
    }

    /// Length. A band, two steps either side of it, and a character ceiling.
    fn length(&self, notes: &mut Vec<&'static str>) -> u8 {
        let distance = if self.words < IDEAL_WORDS_LOW {
            IDEAL_WORDS_LOW - self.words
        } else {
            self.words.saturating_sub(IDEAL_WORDS_HIGH)
        };

        let band = if self.words == 0 {
            0
        } else if distance == 0 {
            LENGTH_IN_BAND
        } else if distance <= LENGTH_BAND_STEP {
            LENGTH_NEAR_BAND
        } else if distance <= LENGTH_BAND_STEP * 2 {
            LENGTH_FAR_BAND
        } else {
            0
        };

        let overlong = self.characters > MAX_HOOK_CHARS;
        let points = clamp(
            band - if overlong { LENGTH_OVERLONG_PENALTY } else { 0 },
            WEIGHT_LENGTH,
        );

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if distance == 0 && !overlong {
            notes.push("Inside the five to twelve word band that reads in one glance.");
        } else if overlong {
            notes.push("Past the character ceiling: it stops being read and starts being skimmed.");
        } else if self.words < IDEAL_WORDS_LOW {
            notes.push("A fragment. There is room for a claim here and it is not being used.");
        } else {
            notes.push("Too long to land at once. Cut it to twelve words.");
        }
        points
    }

    /// Second person. Two distinct pronouns is sustained address; one is a bolted-on "your".
    fn second_person(&self, notes: &mut Vec<&'static str>) -> u8 {
        let found = self.phrase_hits(SECOND_PERSON_WORDS);
        let corporate = self.phrase_hits(CORPORATE_VOICE_WORDS);

        let mut earned = 0_i32;
        if found >= 1 {
            earned += SECOND_PERSON_FIRST;
        }
        if found >= 2 {
            earned += SECOND_PERSON_SUSTAINED;
        }
        let points = clamp(
            earned - i32::try_from(corporate).unwrap_or(0) * CORPORATE_VOICE_PENALTY,
            WEIGHT_SECOND_PERSON,
        );

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if found == 0 && corporate > 0 {
            notes.push("The line is about the brand. Rewrite it so the reader is the subject.");
        } else if found == 0 {
            notes.push("Nobody is addressed. The same sentence about \"people\" is about no one.");
        } else if corporate > 0 {
            notes.push("Addressed to the reader, then handed back to the brand.");
        } else if found >= 2 {
            notes.push("Addressed to one person, and it stays that way.");
        } else {
            notes.push("Addressed to the reader once. Enough to land, and cheap to reinforce.");
        }
        points
    }

    /// Numerals. Three tiers, no penalty. A hook with no number can still be a great hook.
    fn numerals(&self, notes: &mut Vec<&'static str>) -> u8 {
        let digit = self.first_digit_index();
        let spelled = self.phrase_hits(SPELLED_NUMBERS);

        let points = match digit {
            Some(index) if index < NUMERAL_FRONT_WINDOW => NUMERAL_FRONT,
            Some(_) => NUMERAL_PRESENT,
            None if spelled > 0 => NUMERAL_SPELLED,
            None => 0,
        };

        if self.words == 0 {
            notes.push("Nothing to read yet.");
        } else if digit.is_some_and(|index| index < NUMERAL_FRONT_WINDOW) {
            notes.push("A digit near the front, where the eye is already looking.");
        } else if digit.is_some() {
            notes.push("A digit late in the line. Moving it forward is usually a free rewrite.");
        } else if spelled > 0 {
            notes.push("A number spelled out. As a digit it would stop the eye.");
        } else {
            notes.push(
                "No number. This costs nothing, but a digit is the cheapest way to stop the eye.",
            );
        }
        clamp(points, WEIGHT_NUMERALS)
    }
}

/// `/[$€£]\s?\d|\d\s?%|\d\s?percent/i`, hand-rolled to avoid the `regex` dependency. `\s?` is one
/// optional whitespace character.
fn has_price_or_percent(lowered: &str) -> bool {
    let chars: Vec<char> = lowered.chars().collect();
    for (index, current) in chars.iter().enumerate() {
        // Optionally skip a single whitespace after the anchor character.
        let next = |offset: usize| -> Option<usize> {
            let mut at = index + offset;
            if chars.get(at).is_some_and(|c| c.is_whitespace()) {
                at += 1;
            }
            Some(at)
        };

        if matches!(current, '$' | '\u{20ac}' | '\u{a3}')
            && next(1)
                .and_then(|at| chars.get(at))
                .is_some_and(char::is_ascii_digit)
        {
            return true;
        }
        if current.is_ascii_digit() {
            let Some(at) = next(1) else { continue };
            if chars.get(at) == Some(&'%') {
                return true;
            }
            if chars[at..].starts_with(&['p', 'e', 'r', 'c', 'e', 'n', 't']) {
                return true;
            }
        }
    }
    false
}

/// Whether any capitalised word names something, rather than being capitalised for grammar.
/// Skips the first word of every sentence (split on `.`, `!`, `?` as `score.ts` does).
fn has_proper_noun(raw: &str) -> bool {
    for sentence in sentences(raw) {
        for word in sentence.split_whitespace().skip(1) {
            let cleaned: String = word
                .chars()
                .filter(|c| c.is_ascii_alphabetic() || *c == '\'' || *c == '-')
                .collect();
            if cleaned.len() < 3 {
                continue;
            }
            let mut glyphs = cleaned.chars();
            let first = glyphs.next();
            let second = glyphs.next();
            if !first.is_some_and(|c| c.is_ascii_uppercase())
                || !second.is_some_and(|c| c.is_ascii_lowercase())
            {
                continue;
            }
            if CAPITALISED_STOPWORDS.contains(&cleaned.to_lowercase().as_str()) {
                continue;
            }
            return true;
        }
    }
    false
}

/// `raw.split(/(?<=[.!?])\s+/)`: a terminator followed by whitespace ends a sentence.
fn sentences(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut start = 0_usize;
    let mut index = 0_usize;
    while index < bytes.len() {
        if matches!(bytes[index], b'.' | b'!' | b'?') {
            let mut after = index + 1;
            while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                after += 1;
            }
            if after > index + 1 {
                // Both ends are ASCII here, so these are character boundaries.
                out.push(&raw[start..=index]);
                start = after;
                index = after;
                continue;
            }
        }
        index += 1;
    }
    if start < raw.len() {
        out.push(&raw[start..]);
    }
    out
}

/// `clamp(value, 0, weight)`.
fn clamp(value: i32, weight: u8) -> u8 {
    u8::try_from(value.clamp(0, i32::from(weight))).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captions paired with the number `apps/web/src/lib/score.ts` gives them, recorded by running
    /// `scoreText`. If a change moves any of them, the published tool and the product diverged.
    const PUBLISHED: &[(&str, u8)] = &[
        ("3 settings that cut your render time to 40 seconds", 62),
        ("Nobody tells you why your first 20 posts flop", 78),
        ("Why does your best post always come out on a Tuesday?", 52),
        (
            "Your website already has the script for tomorrow's video",
            22,
        ),
        ("We are excited to announce our new innovative solution", 14),
        (
            "Transform your amazing journey with our powerful cutting-edge ecosystem for modern businesses everywhere",
            8,
        ),
        (
            "In this video I want to show you three things about content",
            25,
        ),
        ("Marketing", 5),
        ("Stop guessing why your render queue takes 9 minutes", 81),
        (
            "We are excited to announce a revolutionary new rendering solution",
            14,
        ),
        (
            "Transform your amazing journey with our powerful ecosystem",
            17,
        ),
        ("Transform your journey with 40 fewer clicks a week", 48),
        ("5 hooks your competitor already stole from you", 59),
        ("your team ships faster than it markets", 22),
        ("your team ships 3x faster than it markets", 47),
        ("7 reasons your posts stall after the second week", 62),
        (
            "Your posts tend to stall after roughly 7 days of steady output",
            48,
        ),
        (
            "In this video I want to show you 5 specific settings that halve render time",
            29,
        ),
        ("We announce our seamless innovative platform", 14),
        ("3 things you already have", 49),
        ("you're doing this wrong", 41),
        ("The one thing nobody tells you about checkout", 72),
        (
            "Most people get their pricing page wrong in the first 5 seconds",
            73,
        ),
        ("Here is why your invoice email never gets opened", 69),
        ("Cut your onboarding from 12 minutes to 90 seconds", 59),
        (
            "Our platform delivers world-class solutions for modern teams",
            14,
        ),
        ("Stop rewriting your captions", 46),
        ("What happens when you delete half your onboarding", 76),
        (
            "Your churn is a checkout problem, not a product problem",
            47,
        ),
        ("The truth about follower counts", 50),
        ("I stopped posting daily and my retention doubled", 50),
        ("50% of your trial users never see the dashboard", 80),
        ("Before you raise your price, read this", 62),
        ("hey guys welcome to my channel", 14),
        ("The best amazing incredible solution ever", 14),
        ("Why your ads cost 3x what they should", 74),
        ("A spreadsheet is not a dashboard", 39),
        ("Never send a demo link before this", 50),
    ];

    #[test]
    fn every_caption_scores_what_the_published_tool_gives_it() {
        // A line scored on /viral-content-principles must score the same in the product.
        let mut wrong = Vec::new();
        for (caption, expected) in PUBLISHED {
            let got = score(caption).total;
            if got != *expected {
                wrong.push(format!(
                    "  {expected:>3} published, {got:>3} here  {caption}"
                ));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} captions diverge from apps/web/src/lib/score.ts:\n{}",
            wrong.len(),
            PUBLISHED.len(),
            wrong.join("\n")
        );
    }

    #[test]
    fn the_weights_sum_to_exactly_one_hundred() {
        // Otherwise the total is not on the scale the public tool advertises, and the fix would
        // silently rescore every stored generation. `score.ts` throws at module load for this.
        let total: u32 = HookSignal::ALL.iter().map(|s| u32::from(s.weight())).sum();
        assert_eq!(total, 100);
        assert_eq!(HookSignal::ALL.len(), 6);
    }

    #[test]
    fn the_total_is_the_sum_of_the_components() {
        // `score.ts` sums six `points`; a weighted mean of percentages rounds differently.
        for (caption, _) in PUBLISHED {
            let scored = score(caption);
            let summed: u32 = HookSignal::ALL
                .iter()
                .map(|s| u32::from(scored.component(*s)))
                .sum();
            assert_eq!(u32::from(scored.total), summed, "{caption}");
        }
    }

    #[test]
    fn no_component_can_exceed_its_own_weight() {
        for (caption, _) in PUBLISHED {
            let scored = score(caption);
            for signal in HookSignal::ALL {
                assert!(
                    scored.component(signal) <= signal.weight(),
                    "{signal} scored {} of {} on `{caption}`",
                    scored.component(signal),
                    signal.weight()
                );
            }
        }
    }

    #[test]
    fn the_two_published_band_lines_are_where_the_page_draws_them() {
        // `BANDS` in score.ts: workable at 45, strong at 70.
        let at = |total| {
            HookScore {
                total,
                components: BTreeMap::new(),
                notes: Vec::new(),
            }
            .band()
        };
        assert_eq!(at(FAIR_FLOOR - 1), HookBand::Weak);
        assert_eq!(at(FAIR_FLOOR), HookBand::Fair);
        assert_eq!(at(STRONG_FLOOR - 1), HookBand::Fair);
        assert_eq!(at(STRONG_FLOOR), HookBand::Strong);
        assert_eq!(at(EXCEPTIONAL_FLOOR), HookBand::Exceptional);
        assert_eq!(FAIR_FLOOR, 45);
        assert_eq!(STRONG_FLOOR, 70);
    }

    #[test]
    fn the_bands_never_go_backwards_across_the_whole_range() {
        let mut previous = HookBand::Weak;
        for total in WEAK_FLOOR..=100 {
            let band = HookScore {
                total,
                components: BTreeMap::new(),
                notes: Vec::new(),
            }
            .band();
            assert!(band >= previous, "band went backwards at {total}");
            previous = band;
        }
    }

    #[test]
    fn scoring_is_deterministic_and_repeatable() {
        // The score is stored on every generation row and compared across batches. Drift makes two
        // rows incomparable, which breaks the only thing the number is for.
        let caption = "5 hooks your competitor already stole from you";
        let first = score(caption);
        for _ in 0..8 {
            assert_eq!(score(caption), first);
        }
    }

    #[test]
    fn a_good_hook_outscores_the_same_claim_written_as_marketing() {
        // The single comparison the tool exists to make. If this ever inverts, the score is worse
        // than useless: it endorses the caption a customer should not post.
        let good = score("Stop guessing why your render queue takes 9 minutes");
        let bad = score("We are excited to announce a revolutionary new rendering solution");
        assert!(
            good.total > bad.total + 30,
            "good {} vs bad {}",
            good.total,
            bad.total
        );
        assert!(good.band() >= HookBand::Strong, "{good:?}");
        assert_eq!(bad.band(), HookBand::Weak);
    }

    #[test]
    fn a_caption_about_nothing_cannot_reach_the_strong_band() {
        // No hard cap needed: specificity and curiosity are 48 of the 100 points, so a line with
        // neither cannot clear 52, below STRONG_FLOOR.
        let hollow = score("Transform your amazing journey with our powerful ecosystem");
        assert_eq!(hollow.component(HookSignal::Specificity), 0);
        assert_eq!(hollow.component(HookSignal::Curiosity), 0);
        assert!(hollow.total < STRONG_FLOOR, "{hollow:?}");

        let ceiling = u32::from(WEIGHT_FRONT_LOADING)
            + u32::from(WEIGHT_LENGTH)
            + u32::from(WEIGHT_SECOND_PERSON)
            + u32::from(WEIGHT_NUMERALS);
        assert!(ceiling < u32::from(STRONG_FLOOR), "{ceiling}");

        // One concrete number is enough to move it, because now there is something to say.
        let grounded = score("Transform your journey with 40 fewer clicks a week");
        assert!(grounded.total > hollow.total, "{grounded:?}");
    }

    #[test]
    fn each_component_moves_only_when_its_own_signal_changes() {
        // A number added to a caption must not move the second-person score: components must not
        // cross-talk, or advice targets the wrong signal.
        let base = score("your team ships faster than it markets");
        let numbered = score("your team ships 3x faster than it markets");
        assert_eq!(
            base.component(HookSignal::SecondPerson),
            numbered.component(HookSignal::SecondPerson)
        );
        assert!(
            numbered.component(HookSignal::Numerals) > base.component(HookSignal::Numerals),
            "{:?} vs {:?}",
            base.components,
            numbered.components
        );
    }

    #[test]
    fn a_leading_number_beats_a_buried_one() {
        // A numeral is a shape the eye catches before it reads a word, and only if it is early.
        let leading = score("7 reasons your posts stall after the second week");
        let buried = score("Your posts tend to stall after roughly 7 days of steady output");
        assert_eq!(leading.component(HookSignal::Numerals), 8);
        assert_eq!(buried.component(HookSignal::Numerals), 5);
    }

    #[test]
    fn a_run_up_costs_the_front_loading_tier_it_would_have_earned() {
        // WARM_UP_PENALTY is 8 against a tier of at most 18: `score.ts` charges, it does not erase.
        let scored =
            score("In this video I want to show you 5 specific settings that halve render time");
        let clean = score("5 specific settings that halve render time");
        assert!(
            scored.component(HookSignal::FrontLoading) < clean.component(HookSignal::FrontLoading),
            "{} vs {}",
            scored.component(HookSignal::FrontLoading),
            clean.component(HookSignal::FrontLoading)
        );
    }

    #[test]
    fn the_weakest_signal_is_the_one_with_the_largest_shortfall() {
        // Raw score would send a customer to fix a 0 on a 12-weight signal while a 40% on a
        // 22-weight one goes unmentioned, which is how a scoring tool loses trust in one reading.
        let scored = score("We announce our seamless innovative platform");
        assert_eq!(scored.weakest(), HookSignal::Specificity);
        assert!(!HookSignal::Specificity.advice().is_empty());
    }

    #[test]
    fn every_signal_has_a_distinct_wire_string_label_and_advice() {
        // These ship to the public tool. A duplicate reads as a rendering bug.
        let mut wire = std::collections::BTreeSet::new();
        let mut labels = std::collections::BTreeSet::new();
        let mut advice = std::collections::BTreeSet::new();
        for signal in HookSignal::ALL {
            assert!(
                wire.insert(signal.as_str()),
                "{signal} duplicates a wire string"
            );
            assert!(labels.insert(signal.label()));
            assert!(advice.insert(signal.advice()));
            assert!(signal.advice().len() > 20, "{signal} has no usable advice");
        }
    }

    #[test]
    fn the_wire_strings_are_the_published_criterion_ids() {
        // `CriterionId` in score.ts. The serde form has to agree with `as_str`, or the same
        // breakdown reaches the dashboard under two spellings depending on which produced it.
        let names: Vec<&str> = HookSignal::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "specificity",
                "curiosity",
                "frontLoading",
                "length",
                "secondPerson",
                "numerals"
            ]
        );
        for signal in HookSignal::ALL {
            let encoded = serde_json::to_string(&signal).expect("encode");
            assert_eq!(encoded, format!("\"{}\"", signal.as_str()));
        }
    }

    #[test]
    fn the_score_serialises_in_declaration_order_from_every_node() {
        // The `BTreeMap` orders by the derived `Ord` (declaration order), so stored and served
        // output has the same order on every node.
        let json = serde_json::to_string(&score("3 things you already have")).expect("encode");
        let positions: Vec<usize> = HookSignal::ALL
            .iter()
            .map(|signal| json.find(signal.as_str()).unwrap_or(usize::MAX))
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{json}");
    }

    #[test]
    fn an_empty_caption_scores_zero_rather_than_panicking() {
        let scored = score("");
        assert_eq!(scored.total, 0);
        assert_eq!(scored.band(), HookBand::Weak);
        assert!(
            scored
                .notes
                .iter()
                .all(|note| *note == "Nothing to read yet.")
        );
        assert_eq!(score("   ").total, 0);
    }

    #[test]
    fn curly_apostrophes_fold_to_straight_ones_before_the_tables_are_consulted() {
        // Otherwise `you’re` misses `you're` in SECOND_PERSON_WORDS and the same sentence scores
        // differently depending on which keyboard typed it.
        assert_eq!(
            score("you\u{2019}re doing this wrong").total,
            score("you're doing this wrong").total
        );
    }

    #[test]
    fn a_price_or_a_percentage_counts_as_its_own_marker() {
        // The `/[$€£]\s?\d|\d\s?%|\d\s?percent/i` alternation, hand-rolled, so each arm is tested.
        assert!(has_price_or_percent("it costs $40 a month"));
        assert!(has_price_or_percent("it costs \u{20ac} 40 a month"));
        assert!(has_price_or_percent("\u{a3}9 a seat"));
        assert!(has_price_or_percent("50% of your trial users"));
        assert!(has_price_or_percent("50 % of your trial users"));
        assert!(has_price_or_percent("50 percent of your trial users"));
        assert!(has_price_or_percent("50percent"));
        assert!(!has_price_or_percent("40 seconds"));
        assert!(!has_price_or_percent("no numbers at all"));
        // Two whitespace characters is not `\s?`, which matches at most one.
        assert!(!has_price_or_percent("$  40"));
    }

    #[test]
    fn sentence_initial_capitals_are_grammar_and_do_not_count_as_names() {
        // The first word of every sentence is skipped, and the stopword table catches what a line
        // in title case still slips through.
        assert!(!has_proper_noun("Your website already has the script"));
        assert!(!has_proper_noun("Stop guessing. Never send a demo link."));
        assert!(has_proper_noun("Why does Tuesday beat every other day"));
        assert!(has_proper_noun("Stop guessing. Ask Looptake instead."));
        // Under three letters is an initial or an abbreviation, not a name.
        assert!(!has_proper_noun("we ship to Nz"));
    }

    #[test]
    fn characters_are_counted_the_way_javascript_counts_them() {
        // `raw.length` is UTF-16 code units. An astral character is two there and one `char` here,
        // and the ceiling that decides LENGTH_OVERLONG_PENALTY has to agree with the page.
        let parsed = Parsed::of("\u{1f600}");
        assert_eq!(parsed.characters, 2, "an emoji is two UTF-16 code units");
        let ascii = Parsed::of("abc");
        assert_eq!(ascii.characters, 3);
    }

    #[test]
    fn the_character_ceiling_docks_a_caption_that_is_inside_the_word_band() {
        // Both are inside the five-to-twelve word band; the second is 103 characters, which the
        // ceiling is there to catch.
        let short = score("Cut your onboarding from 12 minutes to 90 seconds");
        let padded = score(
            "Cut your extraordinarily overcomplicated onboarding questionnaire from twelve minutes to ninety seconds",
        );
        assert!(
            padded.component(HookSignal::Length) < short.component(HookSignal::Length),
            "{} vs {}",
            padded.component(HookSignal::Length),
            short.component(HookSignal::Length)
        );
    }
}
