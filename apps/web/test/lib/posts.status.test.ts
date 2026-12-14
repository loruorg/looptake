/**
 * The status vocabulary in `src/lib/posts.ts`: the words, and the class the tint becomes.
 *
 * `posts.ts` states two rules in its own header and this file is the thing that holds it to them.
 * The first is that a status is a WORD before it is a colour, so every entry carries a label that
 * is rendered as text and a tone that only tints the chip around it (WCAG 1.4.1). The second is
 * that a word the app has never seen is shown verbatim rather than hidden or guessed at.
 *
 * Neither rule is visible to any other gate. `check-claims` reads `src/` for restated numbers and
 * would not notice a missing status; `astro check` types the table and cannot run `badgeClass`.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  POST_STATUS,
  POST_STATUS_FILTERS,
  RENDER_STATUS,
  badgeClass,
  postStatusWord,
  renderStatusWord,
  targetStatusWord,
} from '../../src/lib/posts';
import type { Tone } from '../../src/lib/posts';
import { assertLabel, assertSentence, keys } from '../helpers';

/**
 * The eight the API can send, written out rather than derived.
 *
 * Derived from `Object.keys(POST_STATUS)` this test would agree with the table by construction and
 * assert nothing at all. Written out, a ninth status added to the union without a word fails here,
 * and a word deleted fails here, which is the only way this list is worth having.
 *
 * `queued` is the eighth and it arrived with `0047`, which also changed what `draft` means. Both
 * words are asserted below for the label a badge shows and the sentence under it, and the pair is
 * the point: the two are one letter apart in a status column and opposite in what they promise.
 *
 * `completed` is an automation status, not a post status.
 */
const POST_STATUSES = [
  'draft',
  'queued',
  'scheduled',
  'publishing',
  'posted',
  'partial',
  'failed',
  'cancelled',
];

/** The four a render passes through. Same argument. */
const RENDER_STATUSES = ['pending', 'rendering', 'ready', 'failed'];

/** The five tones the type names. `badgeClass` must answer for every one of them. */
const TONES: readonly Tone[] = ['quiet', 'live', 'good', 'warn', 'bad'];

test('POST_STATUS has a word for every post status and no others', () => {
  assert.deepEqual(keys(POST_STATUS), POST_STATUSES.slice().sort());
});

test('RENDER_STATUS has a word for every render status and no others', () => {
  assert.deepEqual(keys(RENDER_STATUS), RENDER_STATUSES.slice().sort());
});

test('every post status carries a label a badge fits and a sentence that explains it', () => {
  for (const status of POST_STATUSES) {
    const word = postStatusWord(status);
    assertLabel(word.label, `POST_STATUS.${status}.label`);
    assertSentence(word.meaning, `POST_STATUS.${status}.meaning`);
    assert.ok(TONES.includes(word.tone), `POST_STATUS.${status}.tone: ${word.tone} is not a tone`);
  }
});

test('draft and queued say opposite things, in the words a scheduler customer expects', () => {
  // The whole of competitor gap 10's second half, asserted where a customer reads it. Until `0047`
  // the word `draft` sat against the post CLOSEST to publishing, while Later, Buffer and Genviral
  // all sell that word for a post saved unfinished — so the one sentence a customer had to go on
  // said the opposite of what the row did.
  //
  // Asserted by meaning rather than by exact string, because an exact string is walked past by a
  // rewording: what has to stay true is that one of these two says nothing sends it and the other
  // says it is on its way.
  const draft = postStatusWord('draft');
  const queued = postStatusWord('queued');
  assert.notEqual(draft.label, queued.label, 'two states cannot share one badge word');
  assert.match(
    draft.meaning,
    /until you say so/i,
    `a draft has to promise that nothing publishes it: ${draft.meaning}`,
  );
  assert.match(
    queued.meaning,
    /as soon as/i,
    `a queued post has to say it is on its way: ${queued.meaning}`,
  );
  assert.doesNotMatch(
    draft.meaning,
    /goes out as soon as/i,
    `this is the sentence the word used to carry, and it is the defect: ${draft.meaning}`,
  );
});

test('every render status carries a label a badge fits and a sentence that explains it', () => {
  for (const status of RENDER_STATUSES) {
    const word = renderStatusWord(status);
    assertLabel(word.label, `RENDER_STATUS.${status}.label`);
    assertSentence(word.meaning, `RENDER_STATUS.${status}.meaning`);
    assert.ok(TONES.includes(word.tone), `RENDER_STATUS.${status}.tone: ${word.tone} is not a tone`);
  }
});

test('no two post statuses share a label, so the word alone separates them', () => {
  const labels = POST_STATUSES.map((status) => postStatusWord(status).label);
  assert.equal(new Set(labels).size, labels.length, `two statuses share a word: ${labels.join(', ')}`);
});

test('no two post statuses share an explanation', () => {
  const meanings = POST_STATUSES.map((status) => postStatusWord(status).meaning);
  assert.equal(new Set(meanings).size, meanings.length);
});

test('the two states a reader is most likely to confuse are given different words', () => {
  // Both are quiet, both are waiting, and the tint cannot separate them. Only the label can.
  assert.notEqual(postStatusWord('scheduled').label, postStatusWord('publishing').label);
  assert.notEqual(postStatusWord('posted').label, postStatusWord('completed').label);
});

test('badgeClass answers for all five tones and only tints three of them', () => {
  assert.deepEqual(
    TONES.map(badgeClass),
    ['lt-badge', 'lt-badge', 'lt-badge lt-badge-good', 'lt-badge lt-badge-warn', 'lt-badge lt-badge-bad'],
  );
});

test('every class badgeClass returns is the plain badge plus at most one modifier', () => {
  for (const tone of TONES) {
    const parts = badgeClass(tone).split(' ');
    assert.equal(parts[0], 'lt-badge', `tone ${tone} does not start from the plain badge`);
    assert.ok(parts.length <= 2, `tone ${tone} returned ${parts.length} classes`);
    assert.equal(new Set(parts).size, parts.length, `tone ${tone} repeated a class`);
  }
});

test('the three tinted tones get three different modifiers', () => {
  const tinted = (['good', 'warn', 'bad'] as const).map(badgeClass);
  assert.equal(new Set(tinted).size, 3);
});

test('a status the screen has never seen is shown verbatim, not hidden', () => {
  const word = postStatusWord('quarantined_by_platform');
  assert.equal(word.label, 'quarantined_by_platform');
  assert.equal(word.tone, 'quiet');
  assertSentence(word.meaning, 'unknown status meaning');
});

test('an empty status still produces a word rather than an empty badge', () => {
  assert.equal(postStatusWord('').label, 'Unknown');
  assert.equal(renderStatusWord('').label, 'Unknown');
});

test('an unknown status never borrows the tint of a real one', () => {
  for (const status of ['', 'posted ', 'POSTED', 'ready', 'nonsense']) {
    assert.equal(postStatusWord(status).tone, 'quiet', `unknown status ${JSON.stringify(status)}`);
  }
});

test('render statuses and post statuses are read from different tables', () => {
  // `ready` is a render status and not a post one; `posted` is the other way round. A single
  // table behind both readers would answer for both, which is how a post gets badged "Rendered".
  assert.equal(postStatusWord('ready').label, 'ready');
  assert.equal(renderStatusWord('posted').label, 'posted');
  assert.equal(renderStatusWord('failed').label, RENDER_STATUS.failed.label);
  assert.notEqual(renderStatusWord('failed').label, postStatusWord('failed').label);
});

test('a target reads from the post table, which is what makes partial legible', () => {
  assert.equal(targetStatusWord, postStatusWord);
  for (const status of ['scheduled', 'publishing', 'posted', 'failed']) {
    assert.deepEqual(targetStatusWord(status), postStatusWord(status));
  }
});

test('the status filter both list screens draw offers every status and nothing else', () => {
  // The defect this replaces: two screens held two hand-written copies of this list, `0047` added
  // `queued` to one of them, and the other went on offering seven under a comment asserting it
  // offered every status the endpoint accepts. `GET /calendar` accepts all eight.
  //
  // Asked as a SET against `POST_STATUS`, plus the leading `all`, so a status added to the
  // vocabulary and missing from the control fails here rather than on a screen nothing executes.
  const values = POST_STATUS_FILTERS.map((option) => option.value);
  assert.equal(values[0], 'all', 'the default has to lead, and it is not a status');
  assert.deepEqual(values.slice(1).slice().sort(), POST_STATUSES.slice().sort());
  assert.equal(new Set(values).size, values.length, 'an option is offered twice');
});

test('every status filter carries the same word the badge shows', () => {
  // Two vocabularies for one status is how a customer filters for "Draft" and reads "Held".
  for (const option of POST_STATUS_FILTERS) {
    if (option.value === 'all') continue;
    assert.equal(option.label, postStatusWord(option.value).label, option.value);
  }
});

test('no screen can offer a filter for a word the API cannot answer with', () => {
  // `completed` was in this vocabulary and is an AutomationStatus. A filter offering it would send
  // `status=completed` to an endpoint whose own 400 says it is not a status.
  assert.equal(
    POST_STATUS_FILTERS.some((option) => option.value === 'completed'),
    false,
  );
});
