/**
 * Assertions about the SHAPE of a string a customer reads.
 *
 * `docs/FAILURE-MODES.md` records why this file exists rather than a pile of `.includes()` calls:
 * four customer-facing sentences shipped with an eighteen-space gap in the middle and every test
 * stayed green, because each one matched a fragment shorter than a line. A fragment cannot see a
 * broken line. So nothing here restates the copy; every check below is a property the sentence has
 * to hold whatever it says, and a run of whitespace is the first one.
 *
 * The trade is stated rather than hidden: shape cannot tell you the sentence is TRUE, or that it is
 * the right sentence for the state. It tells you the sentence is a sentence. Where the exact words
 * carry a decision, the test asserts them in full - a whole string, never a substring of one.
 */
import assert from 'node:assert/strict';

/** Every rule below applies to a label as much as to a sentence. Kept in one place. */
function assertRenderable(text: unknown, where: string): string {
  assert.equal(typeof text, 'string', `${where}: is not a string`);
  const value = text as string;
  assert.notEqual(value.length, 0, `${where}: is empty`);
  assert.equal(value, value.trim(), `${where}: has leading or trailing whitespace`);
  assert.ok(!/\s{2,}/.test(value), `${where}: has a run of whitespace: ${JSON.stringify(value)}`);
  assert.ok(!value.includes('\n'), `${where}: spans a line break`);
  // The rule above counts characters and this one names them, because a SINGLE character of the
  // wrong whitespace clears a run of two. `test/helpers.test.ts` found it as a minimal pair: a tab
  // in the middle of a blocked-reason sentence passed every check on this list. In an attribute -
  // `alt`, `title`, `aria-label`, `placeholder`, which is exactly where `docs/FAILURE-MODES.md` §3
  // records two em dashes shipping under three measurements reporting zero - a tab is rendered
  // rather than collapsed, and a non-breaking space is rendered everywhere. The line-break check
  // above is now subsumed by this one and is kept for its message: it names the case a reader
  // expects, and this one names the case a reader does not.
  assert.ok(
    !/[^\S ]/.test(value),
    `${where}: carries whitespace that is not a plain space: ${JSON.stringify(value)}`,
  );
  assert.ok(
    !value.includes('—'),
    `${where}: has an em dash, which this site does not render: ${JSON.stringify(value)}`,
  );
  assert.ok(/^[A-Z0-9]/.test(value), `${where}: does not open on a capital: ${JSON.stringify(value)}`);
  return value;
}

/**
 * A chip's word. One or two words, no terminal punctuation.
 *
 * Two words is the ceiling `posts.ts` sets for itself in as many words, and the reason is the
 * badge: a third word wraps it. "Render queued" is the longest one that exists.
 */
export function assertLabel(text: unknown, where: string): void {
  const value = assertRenderable(text, where);
  assert.ok(!/[.]$/.test(value), `${where}: a label is not a sentence: ${JSON.stringify(value)}`);
  const words = value.split(' ');
  assert.ok(
    words.length <= 2,
    `${where}: ${words.length} words, and a badge fits two: ${JSON.stringify(value)}`,
  );
}

/** A sentence shown where there is room to explain. Ends as a sentence ends. */
export function assertSentence(text: unknown, where: string): void {
  const value = assertRenderable(text, where);
  // A dozen characters is the line between an explanation and a code or a stray fragment. It is
  // not tight: it exists so an empty-ish string cannot pass as a sentence, and the rules above do
  // the work that catches a sentence broken in the middle.
  assert.ok(
    value.length >= 12,
    `${where}: too short to be an explanation: ${JSON.stringify(value)}`,
  );
  assert.ok(
    /[.!?]$/.test(value),
    `${where}: does not end as a sentence does: ${JSON.stringify(value)}`,
  );
}

/** Sorted, so a set comparison reads as a set comparison rather than as an ordering one. */
export function keys(record: object): readonly string[] {
  return Object.keys(record).slice().sort();
}
