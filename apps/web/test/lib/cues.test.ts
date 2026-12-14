/**
 * The home page's live captions: spoken words to short cues, and which cue and word are on screen
 * at a moment of the clip. The limits are shorter than the burned-in captions' because a phone on
 * a web page is small.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { GAP_BREAK, HOLD, MAX_CHARS, MAX_CHARS_DENSE, MAX_CUE, MAX_WORDS, cueAt, cueText, cues, isDense, wordAt } from '../../src/lib/landing/cues';

/** Words of `text`, each 0.3 s long with `gap` seconds between them. */
function spoken(text: string, gap = 0.05, start = 0) {
  let at = start;
  return text.split(' ').map((w) => {
    const word = { w, s: at, e: at + 0.3 };
    at = word.e + gap;
    return word;
  });
}

const texts = (list: ReturnType<typeof cues>, lang = 'en') => list.map((cue) => cueText(cue.words, lang));

test('a cue holds at most MAX_WORDS words', () => {
  const list = cues(spoken('a b c d e f g'), 'en');
  assert.ok(list.every((cue) => cue.words.length <= MAX_WORDS));
  assert.deepEqual(texts(list), ['a b c', 'd e f', 'g']);
});

test('a cue holds at most MAX_CHARS characters', () => {
  const list = cues(spoken('honestly obsessed wonderful'), 'en');
  assert.ok(list.every((cue) => cueText(cue.words, 'en').length <= MAX_CHARS));
  assert.deepEqual(texts(list), ['honestly', 'obsessed', 'wonderful']);
});

test('a pause of GAP_BREAK or more ends the cue', () => {
  const words = [...spoken('one two'), ...spoken('three', 0, 0.65 + GAP_BREAK)];
  assert.deepEqual(texts(cues(words, 'en')), ['one two', 'three']);
});

test('a sentence end closes the cue', () => {
  assert.deepEqual(texts(cues(spoken('This. Ice stays'), 'en')), ['This.', 'Ice stays']);
});

test('a cue never runs past MAX_CUE seconds', () => {
  const slow = [
    { w: 'so', s: 0, e: 2 },
    { w: 'very', s: 2.05, e: MAX_CUE + 0.5 },
  ];
  assert.deepEqual(texts(cues(slow, 'en')), ['so', 'very']);
});

test('a cue is held HOLD after its last word, but not into the next one', () => {
  const [first, second] = cues([...spoken('a b c'), ...spoken('d', 0, 1.06)], 'en');
  assert.equal(second.end, 1.36 + HOLD);
  assert.equal(first.end, second.start);
  const [alone] = cues(spoken('end.'), 'en');
  assert.equal(alone.end, 0.3 + HOLD);
});

test('Japanese and Chinese join without spaces and take fewer characters', () => {
  assert.ok(isDense('ja') && isDense('zh-CN') && !isDense('ko') && !isDense('en'));
  const words = '今日 は この ヘア アイロン で'.split(' ').map((w, i) => ({ w, s: i * 0.3, e: i * 0.3 + 0.25 }));
  const list = cues(words, 'ja');
  assert.ok(list.every((cue) => cueText(cue.words, 'ja').length <= MAX_CHARS_DENSE));
  assert.equal(cueText(list[0].words, 'ja'), '今日はこの');
});

test('empty words are dropped', () => {
  assert.deepEqual(texts(cues([{ w: ' ', s: 0, e: 0.2 }, ...spoken('hi', 0, 0.3)], 'en')), ['hi']);
  assert.deepEqual(cues([], 'en'), []);
});

test('cueAt finds the cue on screen and -1 between cues', () => {
  const list = cues([...spoken('a b c'), ...spoken('d', 0, 3)], 'en');
  assert.equal(cueAt(list, 0.1), 0);
  assert.equal(cueAt(list, 2), -1);
  assert.equal(cueAt(list, 3.1), 1);
  assert.equal(cueAt(list, 9), -1);
});

test('wordAt is the last word that has started', () => {
  const [cue] = cues(spoken('a b c'), 'en');
  assert.equal(wordAt(cue, 0), 0);
  assert.equal(wordAt(cue, 0.4), 1);
  assert.equal(wordAt(cue, 0.36), 1);
  assert.equal(wordAt(cue, 5), 2);
});
