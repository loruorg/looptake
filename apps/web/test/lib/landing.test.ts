/** The arithmetic of the home page: where a feed card stands, and which scene is on air. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { placeOf } from '../../src/lib/landing/feed';
import { onAir } from '../../src/lib/landing/timeline';

test('a feed card stands at its shortest distance from the middle', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5, 6].map((i) => placeOf(i, 0, 7)), [0, 1, 2, 3, -3, -2, -1]);
  assert.deepEqual([0, 1, 2, 3, 4, 5, 6].map((i) => placeOf(i, 6, 7)), [1, 2, 3, -3, -2, -1, 0]);
});

test('every step of the feed moves each card one place', () => {
  for (let at = 0; at < 7; at += 1) {
    for (let card = 0; card < 7; card += 1) {
      const from = placeOf(card, at, 7);
      const to = placeOf(card, (at + 1) % 7, 7);
      assert.equal(to, from === -3 ? 3 : from - 1);
    }
  }
});

test('the scene on air is the last one that has started', () => {
  const starts = [0, 8.8, 15];
  assert.equal(onAir(starts, 0), 0);
  assert.equal(onAir(starts, 8.79), 0);
  assert.equal(onAir(starts, 8.8), 1);
  assert.equal(onAir(starts, 99), 2);
  assert.equal(onAir([0.6], 0), -1);
});
