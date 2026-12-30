/** The takes: each one has its files, its size and its anchor, and the pushes say where the block is. */
import { existsSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { edgeAt, takeUrl } from '../../src/lib/cast/actor';
import { FPS, TAKES, type TakeId } from '../../src/lib/cast/takes.gen';

const all = Object.entries(TAKES) as [TakeId, (typeof TAKES)[TakeId]][];

test('every take has a clip and a still', () => {
  for (const [name] of all) {
    for (const still of [true, false]) assert.ok(existsSync(new URL(`../../public${takeUrl(name, still)}`, import.meta.url)), name);
  }
});

test('the takes are fluid: 48 pictures a second, for two seconds or more', () => {
  assert.equal(FPS, 48);
  for (const [name, { frames }] of all) assert.ok(frames >= FPS * 2, `${name}: ${frames}`);
});

test('video needs even sides, and she stands inside or on the edge of the picture', () => {
  for (const [name, { width, height, anchor, unit }] of all) {
    assert.ok(width % 2 === 0 && height % 2 === 0, name);
    assert.ok(anchor[0] >= 0 && anchor[0] <= width + 2 && anchor[1] > 0 && anchor[1] <= height + 2, name);
    assert.ok(unit > 200, name);
  }
});

test('Claude is pushed to the right and then pushes to the left', () => {
  assert.equal(edgeAt('claude-push', 0), 0);
  const end = edgeAt('claude-push', Infinity);
  assert.ok(end < -60, String(end));
  assert.ok(Math.max(...TAKES['claude-push'].edge) > 5);
});

test('GPT only pushes forward', () => {
  assert.ok(edgeAt('gpt-push', Infinity) > 100);
  const path: readonly number[] = TAKES['gpt-push'].edge;
  assert.ok(path.every((at, i) => i === 0 || at >= path[i - 1]), String(path));
});
