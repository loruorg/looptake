/** The script timer: words, seconds, what is left, and the opening a viewer hears. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { durationLabel, openingOf, spokenSeconds, wordsLeft, wordsOf } from '../../../src/lib/tools/script';

test('punctuation alone is not a word, and a joined word is one', () => {
  assert.deepEqual(wordsOf('Wait - it’s a 24-hour  laundromat…\n\nReally?'), ['Wait', 'it’s', 'a', '24-hour', 'laundromat…', 'Really?']);
  assert.deepEqual(wordsOf(' \n '), []);
});

test('seconds follow the pace', () => {
  assert.equal(spokenSeconds(150, 150), 60);
  assert.equal(spokenSeconds(0, 150), 0);
});

test('words left counts down to the words to cut', () => {
  assert.equal(wordsLeft(30, 15, 150), 7);
  assert.equal(wordsLeft(37, 15, 150), 0);
  assert.equal(wordsLeft(40, 15, 150), -3);
});

test('the opening is what fits the first seconds, and at least one word', () => {
  assert.equal(openingOf('one two three four five six seven eight nine', 3, 150), 'one two three four five six seven eight');
  assert.equal(openingOf('one two', 0.1, 100), 'one');
  assert.equal(openingOf('', 3, 150), '');
});

test('a length rounds up, with minutes from sixty seconds', () => {
  assert.equal(durationLabel(0), '0 s');
  assert.equal(durationLabel(14.2), '15 s');
  assert.equal(durationLabel(15.0000001), '15 s');
  assert.equal(durationLabel(60), '1 min');
  assert.equal(durationLabel(71.3), '1 min 12 s');
});
