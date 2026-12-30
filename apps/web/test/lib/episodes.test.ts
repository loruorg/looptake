/** The episode: one clock for the scenes, the lines and the clip. */
import { existsSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { EPISODE } from '../../src/data/episodes';

const { clip, cast, scenes, lines, peaks } = EPISODE;

test('every scene and line is inside the clip and in order', () => {
  for (const list of [scenes, lines]) {
    list.forEach(({ at }, i) => assert.ok(at < clip.seconds && (i === 0 || at > list[i - 1].at), String(at)));
  }
  for (const { at, to } of lines) assert.ok(to > at && to <= clip.seconds, String(at));
});

test('every scene has its still', () => {
  assert.equal(scenes[0].at, 0);
  for (const { still } of scenes) assert.ok(existsSync(new URL(`../../public${still}`, import.meta.url)), still);
});

test('who speaks is in the cast', () => {
  assert.equal(new Set(cast).size, 5);
  for (const { who } of lines) assert.ok(who === null || cast.includes(who));
});

test('the music is loudness from 0 to 100', () => {
  assert.equal(Math.max(...peaks), 100);
  assert.ok(peaks.every((peak) => peak >= 0 && peak <= 100));
});
