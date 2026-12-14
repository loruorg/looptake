/**
 * The guard nothing guarded.
 *
 * `test/helpers.ts` carries the whole of this suite's "assert shape, not a restated fragment"
 * discipline: every sentence and every label in `test/lib/` is checked through `assertSentence` or
 * `assertLabel`, and neither of them was checked by anything. An audit measured what that costs.
 * Replacing the body of the private `assertRenderable` with `return text as string` left all
 * seventy-one tests green, and with it gutted the eighteen-space gap that `docs/FAILURE-MODES.md`
 * names as the defect this file exists to prevent went back into a customer-facing sentence under
 * a green board. Two edits, both inside `test/`, and the product ships broken copy.
 *
 * That is `docs/FAILURE-MODES.md` §1 arriving inside the test tree: the assertion helper is a guard
 * whose verdict every caller consumes and nobody derives. So this file is the negative control the
 * repository's own rule demands of it, written as the rule rather than as a fixed defect.
 *
 * # How it is written, and why not as a list of throws
 *
 * Every rule below is a MINIMAL PAIR: one string that is legal and the same string with exactly one
 * property broken. Both halves are asserted - the legal one must pass and the illegal one must
 * throw - because a helper that rejects everything is as useless as one that accepts everything,
 * and only the pair can tell those apart. A single `assert.throws` over a string that breaks three
 * rules at once proves that some rule fired, which is the shape that let this file go unwatched.
 *
 * `assertRenderable` is private and is reached through the two exported wrappers on purpose: what
 * ships is the wrappers, and a test that imported the private one would be asserting a function no
 * caller has.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { assertLabel, assertSentence, keys } from './helpers';

/** A sentence that breaks nothing, so a pair below differs from it in exactly one property. */
const GOOD_SENTENCE = 'Already publishing. The platform calls are in flight.';

/** A label that breaks nothing. Two words, no stop, opens on a capital. */
const GOOD_LABEL = 'Render queued';

/**
 * One row per rule `assertRenderable` enforces, each naming the property and breaking only it.
 *
 * The `broken` column is what the rule is for, in one string. `runOfWhitespace` is the row this
 * whole file exists for: four customer-facing sentences shipped with an eighteen-space hole in the
 * middle and every test stayed green, because each of them matched a fragment shorter than a line.
 */
const RENDERABLE_RULES = [
  { rule: 'notAString', legal: GOOD_SENTENCE, broken: 42 },
  { rule: 'empty', legal: GOOD_SENTENCE, broken: '' },
  { rule: 'leadingSpace', legal: GOOD_SENTENCE, broken: ` ${GOOD_SENTENCE}` },
  { rule: 'trailingSpace', legal: GOOD_SENTENCE, broken: `${GOOD_SENTENCE} ` },
  {
    rule: 'runOfWhitespace',
    legal: GOOD_SENTENCE,
    broken: 'Already publishing. The platform calls                  are in flight.',
  },
  { rule: 'doubleSpace', legal: GOOD_SENTENCE, broken: 'Already publishing.  The calls are in flight.' },
  { rule: 'lineBreak', legal: GOOD_SENTENCE, broken: 'Already publishing.\nThe calls are in flight.' },
  { rule: 'tab', legal: GOOD_SENTENCE, broken: 'Already publishing.\tThe calls are in flight.' },
  {
    rule: 'emDash',
    legal: GOOD_SENTENCE,
    broken: 'Already publishing — the platform calls are in flight.',
  },
  { rule: 'lowercaseOpener', legal: GOOD_SENTENCE, broken: 'already publishing. The calls are in flight.' },
] as const;

test('every rule assertRenderable enforces has a string that breaks it and one that does not', () => {
  // The floor a table-driven test needs, so a table that empties reports a clean sweep of nothing.
  assert.ok(RENDERABLE_RULES.length >= 10, `the rule table collapsed to ${RENDERABLE_RULES.length}`);
  for (const { rule, legal, broken } of RENDERABLE_RULES) {
    assertSentence(legal, `${rule}: the legal half`);
    assert.throws(
      () => assertSentence(broken, `${rule}: the broken half`),
      (error: unknown) => error instanceof assert.AssertionError,
      `assertSentence accepted a string breaking ${rule}: ${JSON.stringify(broken)}`,
    );
  }
});

test('every one of those rules is enforced for a label as well, not only for a sentence', () => {
  // The rules live in one private function and both wrappers call it. This is the assertion that
  // says so, and it is what fails if one wrapper is ever given its own copy of them.
  for (const { rule, broken } of RENDERABLE_RULES) {
    if (typeof broken === 'string' && broken.length === 0) continue;
    const asLabel = typeof broken === 'string' ? broken.replace(/[.]/g, '') : broken;
    assert.throws(
      () => assertLabel(asLabel, `${rule}: as a label`),
      (error: unknown) => error instanceof assert.AssertionError,
      `assertLabel accepted a value breaking ${rule}: ${JSON.stringify(asLabel)}`,
    );
  }
  assertLabel(GOOD_LABEL, 'the legal label');
});

test('a failure says where it happened, because a message with no subject is one nobody can act on', () => {
  // Every call in this suite passes a `where` naming the function and the state under test. If the
  // helper drops it, a red gate names a string and not the control that produced it.
  const where = 'moveBlockedReason(scheduled, one target publishing)';
  assert.throws(
    () => assertSentence('already lowercase and wrong.', where),
    (error: unknown) => error instanceof assert.AssertionError && error.message.includes(where),
    'the where label did not reach the failure message',
  );
});

test('a sentence has to end as a sentence ends, and a label has to not', () => {
  assertSentence('This ends on a stop.', 'stop');
  assertSentence('Does this end on a question?', 'question');
  assertSentence('This one ends on a bang!', 'bang');
  assert.throws(() => assertSentence('This one just stops', 'no terminator'), assert.AssertionError);
  assert.throws(() => assertLabel('Render queued.', 'a label with a stop'), assert.AssertionError);
});

test('a sentence too short to explain anything is not a sentence', () => {
  // The rule that stops a code or a stray fragment passing as an explanation. Eleven characters is
  // the last string it rejects, which is the boundary rather than a value from the middle.
  assert.throws(() => assertSentence('Too short.', 'ten characters'), assert.AssertionError);
  assert.throws(() => assertSentence('Elevenchar.', 'eleven characters'), assert.AssertionError);
  assertSentence('Twelvechars.', 'twelve characters');
});

test('a label is one or two words, because a third one wraps the badge', () => {
  assertLabel('Draft', 'one word');
  assertLabel('Render queued', 'two words');
  assert.throws(() => assertLabel('Render queued now', 'three words'), assert.AssertionError);
});

test('a digit opens a string as well as a capital does', () => {
  // `postStatusWord` shows an unrecognised status verbatim, and the API is free to send one that
  // opens on a digit. The opener rule exists to catch a sentence fragment, not to police a word.
  assertLabel('2 accounts', 'opens on a digit');
  assert.throws(() => assertLabel('two accounts', 'opens on a lowercase word'), assert.AssertionError);
});

test('keys sorts and does not disturb what it was handed', () => {
  const record = { scheduled: 1, draft: 2, cancelled: 3 };
  assert.deepEqual(keys(record), ['cancelled', 'draft', 'scheduled']);
  assert.deepEqual(Object.keys(record), ['scheduled', 'draft', 'cancelled'], 'keys mutated its argument');
  assert.deepEqual(keys({}), []);
});
