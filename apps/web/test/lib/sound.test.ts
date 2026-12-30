/** Which clip has the sound. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { choose, KEEP } from '../../src/lib/landing/sound';

const view = (share: number, away = 0) => ({ share, away });

test('a clip keeps the sound while enough of it shows', () => {
  assert.equal(choose([view(1), view(KEEP, 0.9)], 1), 1);
});

test('the most central clip takes over from one that left', () => {
  assert.equal(choose([view(0.1), view(0.9, 0.5), view(1, 0.2)], 0), 2);
});

test('with no clip well in view nothing has the sound', () => {
  assert.equal(choose([view(0.1), view(0.4)], -1), -1);
  assert.equal(choose([], -1), -1);
});

test('a press of the control takes the clip that shows most, even if it is cut off', () => {
  assert.equal(choose([view(0.2), view(0.35), view(0.05)], -1, true), 1);
  assert.equal(choose([view(0.05)], -1, true), -1);
});

test('a clip that is no longer on the list loses the sound', () => {
  assert.equal(choose([view(1, 0.1)], 4), 0);
});
