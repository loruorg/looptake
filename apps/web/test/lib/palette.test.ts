/**
 * The command palette's ranking: every typed word must match, a label that starts with the query
 * comes first, accents and case do not matter, and the arrow keys wrap.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { score, search, step } from '../../src/lib/palette';

const ENTRIES = [
  { id: 'voice', label: 'Voice change', detail: 'Your recording in another voice' },
  { id: 'speech', label: 'Speech', detail: 'A voice for any script', keywords: 'tts voiceover' },
  { id: 'seedance', label: 'Seedance 2.5', detail: 'ByteDance · Video', keywords: 'bytedance/seedance-2.5' },
  { id: 'seedream', label: 'Seedream 5.0 Pro', detail: 'ByteDance · Image' },
  { id: 'dub', label: 'Language swap', detail: 'Your clip in another language', keywords: 'dub translate' },
];

test('an empty query keeps every entry in order', () => {
  assert.deepEqual(
    search('', ENTRIES).map((entry) => entry.id),
    ENTRIES.map((entry) => entry.id),
  );
  assert.equal(score('   ', ENTRIES[0]), 1);
});

test('a label prefix outranks a match in the detail', () => {
  assert.deepEqual(
    search('voice', ENTRIES).map((entry) => entry.id),
    ['voice', 'speech'],
  );
});

test('every word must match somewhere', () => {
  assert.deepEqual(
    search('seed image', ENTRIES).map((entry) => entry.id),
    ['seedream'],
  );
  assert.deepEqual(search('seed audio', ENTRIES), []);
});

test('keywords match but rank below the label', () => {
  assert.deepEqual(
    search('dub', ENTRIES).map((entry) => entry.id),
    ['dub'],
  );
  assert.ok(score('language', ENTRIES[4]) > score('dub', ENTRIES[4]));
});

test('case, accents and version dots do not get in the way', () => {
  assert.deepEqual(
    search('SÉEDANCE 2.5', ENTRIES).map((entry) => entry.id),
    ['seedance'],
  );
});

test('a limit cuts the tail', () => {
  assert.equal(search('', ENTRIES, 2).length, 2);
});

test('the highlight wraps at both ends', () => {
  assert.equal(step(0, -1, 5), 4);
  assert.equal(step(4, 1, 5), 0);
  assert.equal(step(2, 1, 5), 3);
  assert.equal(step(3, 1, 0), 0);
});
