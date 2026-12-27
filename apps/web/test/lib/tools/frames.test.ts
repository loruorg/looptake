/** The last frame extractor: seek times stay on a frame, and a saved frame has a clear name. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { frameName, lastFrameTime, stepTime } from '../../../src/lib/tools/frames';

test('the last frame is just before the end, and never before the start', () => {
  assert.equal(lastFrameTime(5), 4.99);
  assert.equal(lastFrameTime(0), 0);
});

test('a step stays between the first and the last frame', () => {
  assert.equal(stepTime(0, -0.04, 5), 0);
  assert.equal(stepTime(1, 0.5, 5), 1.5);
  assert.equal(stepTime(4.98, 0.04, 5), 4.99);
});

test('the file name says which frame it is', () => {
  assert.equal(frameName('shot 3.final.mp4', 4.99, 5), 'shot 3.final-last-frame.png');
  assert.equal(frameName('shot.mov', 2.5, 5), 'shot-2.50s.png');
  assert.equal(frameName('.mp4', 0, 5), 'clip-0.00s.png');
});
