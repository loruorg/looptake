/** The springs of the drawings, and the table that says where each drawing stands and bends. */
import { existsSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { FEEL, swing, weigh, type Push } from '../../src/lib/cast/physics';
import { ART } from '../../src/lib/cast/art.gen';
import { RIGS, type Bone } from '../../src/lib/cast/rigs';

const still: Push = { ax: 0, ay: 0, turn: 0, wind: 0, time: 0 };
const run = (push: Push, seconds: number, spring = { angle: 0, speed: 0 }, along = Math.PI / 2) => {
  for (let t = 0; t < seconds; t += 1 / 60) swing(spring, 'hair', along, push, 1 / 60);
  return spring;
};

test('a spring comes back to rest', () => {
  const spring = run(still, 3, { angle: 0.6, speed: 0 });
  assert.ok(Math.abs(spring.angle) < 0.01, String(spring.angle));
});

test('hair that hangs down trails behind a start to the right', () => {
  // Down is the positive y axis, so a positive angle swings its tip to the left.
  assert.ok(run({ ...still, ax: 10 }, 0.15).angle > 0.05);
  assert.ok(run({ ...still, ax: -10 }, 0.15).angle < -0.05);
});

test('wind to the right carries it to the right', () => {
  assert.ok(run({ ...still, wind: 1 }, 1).angle < -0.1);
});

test('no push swings a bone past its limit', () => {
  assert.ok(Math.abs(run({ ...still, ax: 500 }, 1).angle) <= FEEL.hair.limit);
});

test('a point at the root of a bone holds still and its tip follows', () => {
  const bone: Bone = { kind: 'hair', from: [5, 2], to: [5, 8], reach: 1 };
  assert.equal(weigh(bone, 50, 20, 10, 10), 0);
  assert.equal(weigh(bone, 50, 80, 10, 10), 1);
  assert.equal(weigh(bone, 90, 80, 10, 10), 0);
});

test('every drawing in the table exists and has its foot in reach', () => {
  for (const [pose, rig] of Object.entries(RIGS)) {
    assert.ok(pose in ART, pose);
    assert.ok(existsSync(new URL(`../../public/media/cast/${pose}.webp`, import.meta.url)), pose);
    for (const n of rig.foot) assert.ok(n >= 0 && n <= 12, `${pose}: foot ${n}`);
  }
});

test('every bone has a length and lies in its drawing', () => {
  for (const [pose, rig] of Object.entries(RIGS)) {
    for (const { from, to, reach } of rig.bones as readonly Bone[]) {
      assert.ok(Math.hypot(to[0] - from[0], to[1] - from[1]) > 0.3 && reach > 0, pose);
      for (const n of [...from, ...to]) assert.ok(n >= 0 && n <= 10, `${pose}: ${n}`);
    }
  }
});
