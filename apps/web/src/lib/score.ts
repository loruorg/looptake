/**
 * The hook scorer: one pure function, six weighted criteria, a word table per criterion.
 *
 * Runs in the browser on `/viral-content-principles` and `/hook-analyzer`, and matches the rubric
 * `crates/agent/src/hooks.rs` applies to generated suggestions. Deterministic and table-driven;
 * every criterion returns the tokens it rewarded and penalised. It reads text only, not video.
 */

// ─────────────────────────────────────────────────────────────────────────────
// Weights
//
// Six numbers that sum to 100. Their ratio is the argument the pages make in prose, so each
// one carries the reason it is the size it is. Changing a weight changes what the product
// recommends, so it is changed here and nowhere else.
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Specificity is the largest weight because it is the failure that survives every other fix.
 * A vague line can be short, second person, front-loaded and numbered and still say nothing a
 * viewer can picture, and nothing that is true only of you can be copied by a competitor.
 */
export const WEIGHT_SPECIFICITY = 26;

/**
 * A curiosity gap is what converts a stopped scroll into a watched second. It is weighted just
 * under specificity rather than above it because an open question about nothing is a clickbait
 * hook: it wins the first second and loses the account.
 */
export const WEIGHT_CURIOSITY = 22;

/**
 * Front-loading is third because it is the cheapest defect to fix and the most common to have.
 * Most weak hooks contain a good hook starting at word five. The rule is not "be interesting",
 * it is "delete the run-up", which is why it is worth a sixth of the total.
 */
export const WEIGHT_FRONT_LOADING = 18;

/**
 * Length is a real constraint, not a style note: an on-screen hook has to be read at a glance
 * on a phone, inside a text box that clears the platform's own interface. It is weighted below
 * the three content criteria because a long hook with a real idea beats a short hook with none.
 */
export const WEIGHT_LENGTH = 14;

/**
 * Second person decides who the line is addressed to. It is weighted low because it is close
 * to free: almost any hook can be rewritten from "people" to "you" without losing anything.
 * A criterion that is trivially satisfied should not be able to carry a bad hook.
 */
export const WEIGHT_SECOND_PERSON = 12;

/**
 * Numerals are the smallest weight on purpose. Digits stop the eye, and a number in the first
 * three words is worth having, but "7 tips" is the most imitated and least specific pattern in
 * short-form. Weighting it any higher would reward the padding it produces.
 */
export const WEIGHT_NUMERALS = 8;

/** The scale. Asserted rather than assumed, because a rubric that sums to 97 is unarguable. */
export const WEIGHT_TOTAL =
  WEIGHT_SPECIFICITY +
  WEIGHT_CURIOSITY +
  WEIGHT_FRONT_LOADING +
  WEIGHT_LENGTH +
  WEIGHT_SECOND_PERSON +
  WEIGHT_NUMERALS;

if (WEIGHT_TOTAL !== 100) {
  throw new Error(`hook weights must sum to 100, got ${WEIGHT_TOTAL}`);
}

// ─────────────────────────────────────────────────────────────────────────────
// Sub-weights
//
// The internal bands of each criterion. Named for the same reason the weights are: every one
// of them is printed on a page, and a number that is printed and typed twice will drift.
// ─────────────────────────────────────────────────────────────────────────────

/** Each distinct kind of concrete marker found, up to the cap. */
export const SPECIFICITY_PER_MARKER = 7;
/** Four kinds exist; three earn points and the fourth earns the density bonus instead. */
export const SPECIFICITY_MARKER_CAP = 3;
/** Paid once, for a line carrying every kind of marker at once. */
export const SPECIFICITY_DENSITY_BONUS = 5;
/** Charged per word from the vague table, against whatever the markers earned. */
export const VAGUE_PENALTY = 6;

/** Paid per phrase from the curiosity table. */
export const CURIOSITY_PER_TRIGGER = 11;
/** Two triggers is a hook. Three is a tease, and the third one earns nothing. */
export const CURIOSITY_TRIGGER_CAP = 2;
/** Charged per phrase that answers the line before anyone has asked. */
export const CLOSED_PENALTY = 8;

/** The payload word lands in the first three words. */
export const FRONT_TIER_IMMEDIATE = 18;
/** It lands in words four or five. */
export const FRONT_TIER_NEAR = 13;
/** It lands in words six to eight, which on screen is the second line. */
export const FRONT_TIER_LATE = 7;
/** Charged when the opening words are throat-clearing from the warm-up table. */
export const WARM_UP_PENALTY = 8;
/** How many words at the front are inspected for a warm-up phrase. */
export const WARM_UP_WINDOW = 6;

/** Word count inside the rubric's ideal band. */
export const LENGTH_IN_BAND = 14;
/** Within one step of the band. */
export const LENGTH_NEAR_BAND = 9;
/** Within two steps of the band. */
export const LENGTH_FAR_BAND = 5;
/** How wide a step outside the band is, in words. */
export const LENGTH_BAND_STEP = 3;
/** Charged when the line is over the rubric's character ceiling, whatever its word count. */
export const LENGTH_OVERLONG_PENALTY = 4;

/** The first second-person word. */
export const SECOND_PERSON_FIRST = 8;
/** A second, distinct one. Sustained address rather than a single "your" bolted on. */
export const SECOND_PERSON_SUSTAINED = 4;
/** Charged per corporate first-person plural. "I" is not penalised; "we" is. */
export const CORPORATE_VOICE_PENALTY = 5;

/** A digit inside the first three words. */
export const NUMERAL_FRONT = 8;
/** A digit anywhere else in the line. */
export const NUMERAL_PRESENT = 5;
/** A number spelled out in letters, which does not stop the eye the way a digit does. */
export const NUMERAL_SPELLED = 3;
/** How many words at the front count as "in front" for the numeral criterion. */
export const NUMERAL_FRONT_WINDOW = 3;

/** The textarea ceiling on both pages. Past this, the line is not a hook, it is a script. */
export const MAX_INPUT_CHARACTERS = 300;

// ─────────────────────────────────────────────────────────────────────────────
// Shared tables
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Second-person markers.
 *
 * Only the pronouns. "Everyone", "people" and "most founders" are third person even when they
 * are aimed at the viewer, and treating them as address is how a rubric ends up rewarding a
 * line nobody feels spoken to by.
 */
export const SECOND_PERSON_WORDS: readonly string[] = [
  'you',
  'your',
  "you're",
  "you've",
  "you'll",
  "you'd",
  'yours',
  'yourself',
  'yourselves',
];

/**
 * Corporate first person.
 *
 * "I" is deliberately absent. A first-person hook from a person is one of the strongest shapes
 * in short-form; a first-person hook from a company is an announcement, and an announcement is
 * not a hook.
 */
export const CORPORATE_VOICE_WORDS: readonly string[] = [
  'we',
  'our',
  'ours',
  "we're",
  "we've",
  "we'll",
  'us',
];

/** Numbers written as words. Counted, but at the lowest tier: a digit is a shape, a word is not. */
export const SPELLED_NUMBERS: readonly string[] = [
  'one',
  'two',
  'three',
  'four',
  'five',
  'six',
  'seven',
  'eight',
  'nine',
  'ten',
  'eleven',
  'twelve',
  'twenty',
  'fifty',
  'hundred',
  'thousand',
  'million',
  'dozen',
  'half',
  'twice',
  'double',
];

/**
 * Words that are capitalised for grammar rather than because they name something.
 *
 * The proper-noun marker skips the first word of every sentence, and these are the words that
 * still slip through in a line written in title case.
 */
const CAPITALISED_STOPWORDS: readonly string[] = [
  'i',
  'the',
  'a',
  'an',
  'and',
  'but',
  'or',
  'if',
  'so',
  'this',
  'that',
  'these',
  'those',
  'you',
  'your',
  'we',
  'our',
  'my',
  'it',
  'they',
  'their',
  'what',
  'why',
  'how',
  'when',
  'where',
  'who',
  'most',
  'every',
  'no',
  'nobody',
  'never',
  'stop',
  'here',
  'there',
  'after',
  'before',
  'instead',
  'without',
  'is',
  'are',
  'do',
  'don\'t',
  'new',
];

// ─────────────────────────────────────────────────────────────────────────────
// Criteria
// ─────────────────────────────────────────────────────────────────────────────

export type CriterionId =
  | 'specificity'
  | 'curiosity'
  | 'frontLoading'
  | 'length'
  | 'secondPerson'
  | 'numerals';

export interface CriterionSpec {
  readonly id: CriterionId;
  readonly label: string;
  readonly weight: number;
}

/** The rubric's order, which is also the order both pages print it in. Highest weight first. */
export const CRITERIA: readonly CriterionSpec[] = [
  { id: 'specificity', label: 'Specificity', weight: WEIGHT_SPECIFICITY },
  { id: 'curiosity', label: 'Curiosity gap', weight: WEIGHT_CURIOSITY },
  { id: 'frontLoading', label: 'Front-loading', weight: WEIGHT_FRONT_LOADING },
  { id: 'length', label: 'Length', weight: WEIGHT_LENGTH },
  { id: 'secondPerson', label: 'Second person', weight: WEIGHT_SECOND_PERSON },
  { id: 'numerals', label: 'Numerals', weight: WEIGHT_NUMERALS },
];

// ─────────────────────────────────────────────────────────────────────────────
// Rubrics
//
// Same engine, same weights, two vocabularies. A hook for a video and a sentence about a
// product fail in different words, and a scorer that used one table for both would tell a
// founder their pitch was fine because it did not contain "hey guys".
// ─────────────────────────────────────────────────────────────────────────────

export interface Rubric {
  readonly id: 'content' | 'app';
  /** What the visitor is asked to paste. Used in the island's own copy. */
  readonly subject: string;
  /** Inclusive word band that scores full marks for length. */
  readonly idealWords: readonly [number, number];
  /** Character ceiling. Past it, the length criterion is docked whatever the word count. */
  readonly maxCharacters: number;
  /** Words that prove the line is about a real thing. */
  readonly concrete: readonly string[];
  /** Words that could be written about any product by anyone. */
  readonly vague: readonly string[];
  /** Phrases that open a question the reader wants closed. */
  readonly curiosity: readonly string[];
  /** Phrases that close the question, or ask for a decision before earning one. */
  readonly closed: readonly string[];
  /** Openings that spend the first second on nothing. */
  readonly warmUp: readonly string[];
  /** What each criterion is asking of this kind of line. Printed on the page. */
  readonly questions: Readonly<Record<CriterionId, string>>;
  /** What each criterion takes points away for. Printed next to the question. */
  readonly costs: Readonly<Record<CriterionId, string>>;
}

/** The rubric for a video hook: the first line on screen, or the first line spoken. */
export const CONTENT_RUBRIC: Rubric = {
  id: 'content',
  subject: 'hook',
  // Five to twelve words is one glance. Below five a hook is usually a fragment with no claim
  // in it; above twelve it becomes a second line of on-screen text, which is read after the
  // decision to scroll has already been made.
  idealWords: [5, 12],
  // Roughly two lines in the deck's hook box at a size that survives a phone held at arm's
  // length, with the platform's own interface overlapping the right and bottom edges.
  maxCharacters: 90,
  concrete: [
    'second',
    'seconds',
    'minute',
    'minutes',
    'hour',
    'hours',
    'day',
    'days',
    'week',
    'weeks',
    'month',
    'months',
    'year',
    'years',
    'percent',
    'dollar',
    'dollars',
    'price',
    'pricing',
    'refund',
    'invoice',
    'invoices',
    'receipt',
    'inbox',
    'email',
    'emails',
    'signup',
    'signups',
    'customer',
    'customers',
    'buyer',
    'buyers',
    'subscriber',
    'subscribers',
    'follower',
    'followers',
    'checkout',
    'cart',
    'carts',
    'shipping',
    'returns',
    'warranty',
    'ingredient',
    'ingredients',
    'recipe',
    'battery',
    'commute',
    'rent',
    'mortgage',
    'tax',
    'taxes',
    'payroll',
    'spreadsheet',
    'screenshot',
    'deadline',
    'budget',
    'margin',
    'margins',
    'waitlist',
    'churn',
    'retention',
    'demo',
    'trial',
    'onboarding',
    'ticket',
    'tickets',
    'queue',
  ],
  vague: [
    'amazing',
    'incredible',
    'awesome',
    'powerful',
    'innovative',
    'cutting-edge',
    'world-class',
    'ultimate',
    'insane',
    'epic',
    'stuff',
    'things',
    'great',
    'quality',
    'unique',
    'exciting',
    'solution',
    'solutions',
    'platform',
    'journey',
    'robust',
    'holistic',
    'literally',
    'basically',
    'honestly',
    'very',
    'really',
    'super',
    'best',
    'top',
  ],
  curiosity: [
    'why',
    'how',
    'what',
    'nobody',
    'no one',
    'most people',
    'everyone',
    'stop',
    'never',
    'the reason',
    'turns out',
    'mistake',
    'mistakes',
    'wrong',
    'before you',
    'if you',
    'worst',
    'secret',
    'actually',
    'the one thing',
    'until',
    'unless',
    'instead',
    'without',
    'still',
    'here is',
    'this is what',
    'what happens',
    'the moment',
    'the truth',
    'i stopped',
    'i tried',
    'i was',
  ],
  closed: [
    'link in bio',
    'check out',
    'sign up',
    'download now',
    'buy now',
    'introducing',
    'excited to announce',
    'we are excited',
    'learn more',
    'click here',
    'swipe up',
    'our new',
    'available now',
    'limited time',
    'follow for more',
  ],
  warmUp: [
    'hey guys',
    'what is up',
    'in this video',
    'today i want',
    'today we',
    'let me tell you',
    'have you ever wondered',
    'so basically',
    'i just wanted',
    'as a',
    'in order to',
    'when it comes to',
    'a lot of people',
    'first of all',
    'i am going to',
  ],
  questions: {
    specificity: 'Could a viewer draw the thing being described?',
    curiosity: 'Is there a question left open that the video closes?',
    frontLoading: 'Does the first word carry weight, or warm up?',
    length: 'Can it be read in one glance on a phone?',
    secondPerson: 'Is it addressed to one viewer?',
    numerals: 'Is there a digit early enough to stop the eye?',
  },
  costs: {
    specificity: 'Each word from the vague table costs 6, subtracted from whatever the markers earned.',
    curiosity: 'A call to action inside the hook costs 8: it asks before it has earned.',
    frontLoading: 'An opening from the warm-up table costs 8 on top of the tier it lands in.',
    length: 'Over 90 characters costs 4 more, whatever the word count.',
    secondPerson: 'Each corporate "we", "our" or "us" costs 5. A personal "I" costs nothing.',
    numerals: 'Nothing is deducted. A hook without a number can still score 92.',
  },
};

/** The rubric for a product line: the sentence one person repeats to another. */
export const APP_RUBRIC: Rubric = {
  id: 'app',
  subject: 'pitch',
  // A sentence has to survive being repeated from memory in a group chat. Six to fourteen
  // words is the band that people reproduce accurately; past that they paraphrase, and the
  // paraphrase is what actually travels.
  idealWords: [6, 14],
  maxCharacters: 110,
  concrete: [
    'minute',
    'minutes',
    'second',
    'seconds',
    'click',
    'clicks',
    'tap',
    'taps',
    'csv',
    'api',
    'invoice',
    'invoices',
    'receipt',
    'receipts',
    'spreadsheet',
    'inbox',
    'calendar',
    'password',
    'passwords',
    'screenshot',
    'screenshots',
    'pdf',
    'export',
    'import',
    'webhook',
    'refund',
    'payroll',
    'tax',
    'taxes',
    'rent',
    'mileage',
    'recipe',
    'grocery',
    'flight',
    'flights',
    'booking',
    'shift',
    'shifts',
    'timesheet',
    'contract',
    'signature',
    'photo',
    'photos',
    'backup',
    'sync',
    'offline',
    'browser',
    'terminal',
    'keyboard',
    'shortcut',
    'sms',
    'email',
    'emails',
    'subscription',
    'subscriptions',
    'trial',
    'onboarding',
    'migration',
    'dashboard',
    'report',
    'reports',
    'checkout',
    'refunds',
  ],
  vague: [
    'platform',
    'solution',
    'solutions',
    'ecosystem',
    'suite',
    'all-in-one',
    'end-to-end',
    'next-generation',
    'robust',
    'scalable',
    'powerful',
    'innovative',
    'intuitive',
    'user-friendly',
    'world-class',
    'holistic',
    'productivity',
    'workflow',
    'workflows',
    'streamline',
    'ai-powered',
    'smart',
    'simple',
    'easy',
    'fast',
    'better',
    'amazing',
    'stuff',
    'things',
    'management',
  ],
  curiosity: [
    'without',
    'instead of',
    'no more',
    'never',
    'in one',
    'stops',
    'before you',
    'even if',
    'so you never',
    'turns',
    'replaces',
    'why',
    'how',
    'nobody',
    'most',
    'the only',
    'still',
    'what if',
    'finally',
    'until',
    'unless',
  ],
  closed: [
    'sign up',
    'download now',
    'learn more',
    'get started',
    'join the waitlist',
    'coming soon',
    'check it out',
    'best app',
    'number one app',
    'available on the app store',
    'try it free',
  ],
  warmUp: [
    'we built',
    'we are building',
    'we have created',
    'we made',
    'our team',
    'introducing',
    'i am excited',
    'we are excited',
    'this is a',
    'it is an app',
    'basically it',
    'as a',
    'in order to',
    'when it comes to',
    'the app that',
  ],
  questions: {
    specificity: 'Does it name the job, or the category the job lives in?',
    curiosity: 'Is there a "how does that work" left in the sentence?',
    frontLoading: 'Does the outcome come before the category?',
    length: 'Can one person repeat it to another from memory?',
    secondPerson: 'Does it say whose problem this is?',
    numerals: 'Is there a number that is a claim, not decoration?',
  },
  costs: {
    specificity: 'Category words like "platform" and "workflow" cost 6 each.',
    curiosity: 'A call to action costs 8. A pitch that ends in "get started" has stopped pitching.',
    frontLoading: 'Opening with "we built" costs 8: the sentence is about you, not the job.',
    length: 'Over 110 characters costs 4 more. Nobody repeats a paragraph.',
    secondPerson: 'Each "we" or "our" costs 5, because the listener is not in the sentence.',
    numerals: 'Nothing is deducted. Most of the strongest product lines have no number in them.',
  },
};

// ─────────────────────────────────────────────────────────────────────────────
// Result shape
// ─────────────────────────────────────────────────────────────────────────────

export interface CriterionResult {
  readonly id: CriterionId;
  readonly label: string;
  /** Awarded points, 0 to `weight`, always an integer. */
  readonly points: number;
  readonly weight: number;
  /** One sentence saying why this row landed where it did. */
  readonly note: string;
  /** The exact strings that earned points. */
  readonly hits: readonly string[];
  /** The exact strings that cost points. */
  readonly misses: readonly string[];
}

export interface Band {
  readonly id: 'strong' | 'workable' | 'weak';
  readonly label: string;
  /** The floor of the band, inclusive. */
  readonly min: number;
  /** What to do next at this score. */
  readonly advice: string;
}

export interface ScoreResult {
  readonly total: number;
  readonly band: Band;
  readonly criteria: readonly CriterionResult[];
  readonly words: number;
  readonly characters: number;
}

/**
 * Three bands, not five.
 *
 * The decision a person makes with this number has three outcomes: post it, rewrite the front
 * of it, or throw it away. A five-band scale would imply a precision the rubric does not have.
 */
export const BANDS: readonly Band[] = [
  {
    id: 'strong',
    label: 'Strong',
    min: 70,
    advice: 'Worth using. Write two more at this level and let the audience choose between them.',
  },
  {
    id: 'workable',
    label: 'Workable',
    min: 45,
    advice: 'The idea is there. Look at the lowest row below and rewrite for that one thing.',
  },
  {
    id: 'weak',
    label: 'Weak',
    min: 0,
    advice: 'Do not edit this one. Write five more and score those instead. Editing a weak line keeps its shape.',
  },
];

export function bandFor(total: number): Band {
  // BANDS is ordered high to low, so the first floor the score clears is its band.
  for (const band of BANDS) {
    if (total >= band.min) return band;
  }
  return BANDS[BANDS.length - 1] as Band;
}

// ─────────────────────────────────────────────────────────────────────────────
// Parsing
// ─────────────────────────────────────────────────────────────────────────────

interface Parsed {
  /** The original string, trimmed. Kept because capitalisation is a signal. */
  readonly raw: string;
  /** Lower-cased words with punctuation stripped, apostrophes and hyphens kept. */
  readonly tokens: readonly string[];
  /** ` a b c ` so a phrase lookup is one `includes` with word boundaries built in. */
  readonly padded: string;
  /** Capitalised words that are not sentence-initial and not grammatical. */
  readonly properNouns: readonly string[];
  readonly words: number;
  readonly characters: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

function unique(values: readonly string[]): string[] {
  return [...new Set(values)];
}

function parse(input: string): Parsed {
  const raw = input.trim();
  const lower = raw
    .toLowerCase()
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"');
  const tokens = lower
    .replace(/[^a-z0-9'\- ]+/g, ' ')
    .split(/\s+/)
    .filter(Boolean);

  // Sentence-initial capitals are grammar. Everything else that starts with a capital is
  // either a name or a brand, and both are the strongest specificity signal a line can carry.
  const properNouns: string[] = [];
  for (const sentence of raw.split(/(?<=[.!?])\s+/)) {
    const parts = sentence.split(/\s+/).filter(Boolean);
    for (let i = 1; i < parts.length; i += 1) {
      const word = parts[i]?.replace(/[^A-Za-z'-]/g, '') ?? '';
      if (word.length < 3) continue;
      if (!/^[A-Z][a-z]/.test(word)) continue;
      if (CAPITALISED_STOPWORDS.includes(word.toLowerCase())) continue;
      properNouns.push(word);
    }
  }

  return {
    raw,
    tokens,
    padded: ` ${tokens.join(' ')} `,
    properNouns: unique(properNouns),
    words: tokens.length,
    characters: raw.length,
  };
}

/** Table lookup. A multi-word entry matches only on whole-word boundaries. */
function phraseHits(parsed: Parsed, table: readonly string[]): string[] {
  return table.filter((phrase) => parsed.padded.includes(` ${phrase} `));
}

/** The index of the first token at which any phrase in the table starts, or -1. */
function firstPhraseIndex(parsed: Parsed, table: readonly string[]): number {
  for (let i = 0; i < parsed.tokens.length; i += 1) {
    const tail = parsed.tokens.slice(i).join(' ');
    for (const phrase of table) {
      if (tail === phrase || tail.startsWith(`${phrase} `)) return i;
    }
  }
  return -1;
}

function firstTokenIndex(parsed: Parsed, test: (token: string) => boolean): number {
  return parsed.tokens.findIndex(test);
}

const hasDigit = (token: string): boolean => /\d/.test(token);

// ─────────────────────────────────────────────────────────────────────────────
// The six criteria
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Specificity.
 *
 * Four kinds of marker, each counted once: a digit, a price or percentage, a named thing, and
 * a concrete noun from the rubric's table. Counting kinds rather than occurrences is
 * deliberate. A line with four digits in it is not four times as specific as a line with one;
 * a line with a digit, a price, a brand name and a real noun is a line about something.
 */
function scoreSpecificity(parsed: Parsed, rubric: Rubric): CriterionResult {
  const concreteHits = phraseHits(parsed, rubric.concrete);
  const vagueHits = phraseHits(parsed, rubric.vague);

  const markers: string[] = [];
  if (parsed.tokens.some(hasDigit)) markers.push('a number');
  if (/[$€£]\s?\d|\d\s?%|\d\s?percent/i.test(parsed.raw)) markers.push('a price or a percentage');
  if (parsed.properNouns.length > 0) markers.push(`a named thing (${parsed.properNouns.join(', ')})`);
  if (concreteHits.length > 0) markers.push(`a concrete noun (${concreteHits.slice(0, 3).join(', ')})`);

  const counted = Math.min(markers.length, SPECIFICITY_MARKER_CAP);
  const density = markers.length > SPECIFICITY_MARKER_CAP ? SPECIFICITY_DENSITY_BONUS : 0;
  const earned = counted * SPECIFICITY_PER_MARKER + density;
  const points = clamp(earned - vagueHits.length * VAGUE_PENALTY, 0, WEIGHT_SPECIFICITY);

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (markers.length === 0 && vagueHits.length > 0) {
    note = `No concrete marker, and ${vagueHits.length} word${vagueHits.length === 1 ? '' : 's'} that could be written about anything.`;
  } else if (markers.length === 0) {
    note = 'No number, no name and no concrete noun. There is nothing here to picture.';
  } else if (vagueHits.length > 0) {
    note = `${markers.length} concrete marker${markers.length === 1 ? '' : 's'}, held back by ${vagueHits.join(', ')}.`;
  } else if (markers.length > SPECIFICITY_MARKER_CAP) {
    note = 'Every kind of marker is present. This line could only have been written about one thing.';
  } else {
    note = `${markers.length} of 4 kinds of concrete marker present.`;
  }

  return {
    id: 'specificity',
    label: 'Specificity',
    points,
    weight: WEIGHT_SPECIFICITY,
    note,
    hits: markers,
    misses: vagueHits,
  };
}

/**
 * Curiosity gap.
 *
 * Two triggers is the ceiling. A line stacking four of them is not twice as interesting as one
 * with two; it is a tease, and the rubric should not pay for the fourth.
 */
function scoreCuriosity(parsed: Parsed, rubric: Rubric): CriterionResult {
  const triggers = phraseHits(parsed, rubric.curiosity);
  const closers = phraseHits(parsed, rubric.closed);

  const counted = Math.min(triggers.length, CURIOSITY_TRIGGER_CAP);
  const points = clamp(
    counted * CURIOSITY_PER_TRIGGER - closers.length * CLOSED_PENALTY,
    0,
    WEIGHT_CURIOSITY,
  );

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (closers.length > 0 && triggers.length === 0) {
    note = `"${closers[0]}" asks for a decision before the line has earned one, and nothing is left open.`;
  } else if (closers.length > 0) {
    note = `An open question, then "${closers[0]}" closes it in the same breath.`;
  } else if (triggers.length === 0) {
    note = 'The line states rather than asks. Nothing is left open for anyone to close.';
  } else if (triggers.length >= CURIOSITY_TRIGGER_CAP) {
    note = 'A question is open, and this line is not where it gets answered.';
  } else {
    note = `One opening ("${triggers[0]}"). A second one would carry the gap further.`;
  }

  return {
    id: 'curiosity',
    label: 'Curiosity gap',
    points,
    weight: WEIGHT_CURIOSITY,
    note,
    hits: triggers,
    misses: closers,
  };
}

/**
 * Front-loading.
 *
 * The payload is the first token that is a digit, a curiosity trigger or a concrete noun. Its
 * index is the whole measurement: a hook is not judged on whether it contains a good line, but
 * on where that line starts.
 */
function scoreFrontLoading(parsed: Parsed, rubric: Rubric): CriterionResult {
  const candidates = [
    firstTokenIndex(parsed, hasDigit),
    firstPhraseIndex(parsed, rubric.curiosity),
    firstPhraseIndex(parsed, rubric.concrete),
  ].filter((i) => i >= 0);
  const payloadIndex = candidates.length ? Math.min(...candidates) : -1;

  const head = ` ${parsed.tokens.slice(0, WARM_UP_WINDOW).join(' ')} `;
  const warmUps = rubric.warmUp.filter((phrase) => head.includes(` ${phrase} `));

  let tier = 0;
  if (payloadIndex >= 0 && payloadIndex <= 2) tier = FRONT_TIER_IMMEDIATE;
  else if (payloadIndex >= 0 && payloadIndex <= 4) tier = FRONT_TIER_NEAR;
  else if (payloadIndex >= 0 && payloadIndex <= 7) tier = FRONT_TIER_LATE;

  const points = clamp(tier - warmUps.length * WARM_UP_PENALTY, 0, WEIGHT_FRONT_LOADING);

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (payloadIndex < 0) {
    note = 'No number, question or concrete noun anywhere in the line.';
  } else if (warmUps.length > 0) {
    note = `The first words are "${warmUps[0]}", which is a run-up. Delete everything before word ${payloadIndex + 1}.`;
  } else if (payloadIndex <= 2) {
    note = `The payload lands at word ${payloadIndex + 1}. Nothing is spent getting there.`;
  } else {
    note = `The payload lands at word ${payloadIndex + 1}. The ${payloadIndex} word${payloadIndex === 1 ? '' : 's'} before it are doing nothing.`;
  }

  return {
    id: 'frontLoading',
    label: 'Front-loading',
    points,
    weight: WEIGHT_FRONT_LOADING,
    note,
    hits: payloadIndex >= 0 ? [`payload at word ${payloadIndex + 1}`] : [],
    misses: warmUps,
  };
}

/** Length. A band, two steps either side of it, and a character ceiling. */
function scoreLength(parsed: Parsed, rubric: Rubric): CriterionResult {
  const [low, high] = rubric.idealWords;
  const distance = parsed.words < low ? low - parsed.words : Math.max(0, parsed.words - high);

  let band = 0;
  if (parsed.words > 0) {
    if (distance === 0) band = LENGTH_IN_BAND;
    else if (distance <= LENGTH_BAND_STEP) band = LENGTH_NEAR_BAND;
    else if (distance <= LENGTH_BAND_STEP * 2) band = LENGTH_FAR_BAND;
  }

  const overlong = parsed.characters > rubric.maxCharacters;
  const points = clamp(band - (overlong ? LENGTH_OVERLONG_PENALTY : 0), 0, WEIGHT_LENGTH);

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (distance === 0 && !overlong) {
    note = `${parsed.words} words, inside the ${low} to ${high} band that reads in one glance.`;
  } else if (overlong) {
    note = `${parsed.characters} characters. Past ${rubric.maxCharacters} it stops being read and starts being skimmed.`;
  } else if (parsed.words < low) {
    note = `${parsed.words} words is a fragment. There is room for a claim here and it is not being used.`;
  } else {
    note = `${parsed.words} words. Cut to ${high} and the whole line lands at once.`;
  }

  return {
    id: 'length',
    label: 'Length',
    points,
    weight: WEIGHT_LENGTH,
    note,
    hits: [`${parsed.words} words`, `${parsed.characters} characters`],
    misses: overlong ? [`over ${rubric.maxCharacters} characters`] : [],
  };
}

/** Second person. Two distinct pronouns is sustained address; one is a bolted-on "your". */
function scoreSecondPerson(parsed: Parsed): CriterionResult {
  const found = unique(phraseHits(parsed, SECOND_PERSON_WORDS));
  const corporate = phraseHits(parsed, CORPORATE_VOICE_WORDS);

  let earned = 0;
  if (found.length >= 1) earned += SECOND_PERSON_FIRST;
  if (found.length >= 2) earned += SECOND_PERSON_SUSTAINED;
  const points = clamp(earned - corporate.length * CORPORATE_VOICE_PENALTY, 0, WEIGHT_SECOND_PERSON);

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (found.length === 0 && corporate.length > 0) {
    note = `The line is about ${corporate.join(' and ')}. Rewrite it so the reader is the subject.`;
  } else if (found.length === 0) {
    note = 'Nobody is addressed. The same sentence about "people" is a sentence about no one.';
  } else if (corporate.length > 0) {
    note = `Addressed to the reader, then handed back to "${corporate[0]}".`;
  } else if (found.length >= 2) {
    note = 'Addressed to one person, and it stays that way.';
  } else {
    note = `One "${found[0]}". Enough to land, and cheap to reinforce.`;
  }

  return {
    id: 'secondPerson',
    label: 'Second person',
    points,
    weight: WEIGHT_SECOND_PERSON,
    note,
    hits: found,
    misses: corporate,
  };
}

/** Numerals. Three tiers, no penalty. A hook with no number can still be a great hook. */
function scoreNumerals(parsed: Parsed): CriterionResult {
  const digitIndex = firstTokenIndex(parsed, hasDigit);
  const spelled = phraseHits(parsed, SPELLED_NUMBERS);

  let points = 0;
  if (digitIndex >= 0 && digitIndex < NUMERAL_FRONT_WINDOW) points = NUMERAL_FRONT;
  else if (digitIndex >= 0) points = NUMERAL_PRESENT;
  else if (spelled.length > 0) points = NUMERAL_SPELLED;

  let note: string;
  if (parsed.words === 0) {
    note = 'Nothing to read yet.';
  } else if (digitIndex >= 0 && digitIndex < NUMERAL_FRONT_WINDOW) {
    note = `A digit at word ${digitIndex + 1}, where the eye is already looking.`;
  } else if (digitIndex >= 0) {
    note = `A digit at word ${digitIndex + 1}. Moving it to the front is usually a free rewrite.`;
  } else if (spelled.length > 0) {
    note = `"${spelled[0]}" is a number spelled out. As a digit it would stop the eye.`;
  } else {
    note = 'No number. This costs nothing, but a digit is the cheapest way to stop the eye.';
  }

  return {
    id: 'numerals',
    label: 'Numerals',
    points,
    weight: WEIGHT_NUMERALS,
    note,
    hits: digitIndex >= 0 ? [`digit at word ${digitIndex + 1}`] : spelled,
    misses: [],
  };
}

// ─────────────────────────────────────────────────────────────────────────────
// The function
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Score one line against one rubric.
 *
 * Pure: same input, same output, no I/O of any kind. The islands on both pages call this on
 * every keystroke, which is affordable precisely because there is nothing behind it.
 */
export function scoreText(input: string, rubric: Rubric): ScoreResult {
  const parsed = parse(input);
  const criteria: CriterionResult[] = [
    scoreSpecificity(parsed, rubric),
    scoreCuriosity(parsed, rubric),
    scoreFrontLoading(parsed, rubric),
    scoreLength(parsed, rubric),
    scoreSecondPerson(parsed),
    scoreNumerals(parsed),
  ];

  const total = clamp(
    criteria.reduce((sum, criterion) => sum + criterion.points, 0),
    0,
    WEIGHT_TOTAL,
  );

  return {
    total,
    band: bandFor(total),
    criteria,
    words: parsed.words,
    characters: parsed.characters,
  };
}

/** The weakest row, which is the one worth rewriting for. Ties break toward the heavier weight. */
export function weakestCriterion(result: ScoreResult): CriterionResult {
  return [...result.criteria].sort((a, b) => {
    const shortfall = b.weight - b.points - (a.weight - a.points);
    return shortfall !== 0 ? shortfall : b.weight - a.weight;
  })[0] as CriterionResult;
}
