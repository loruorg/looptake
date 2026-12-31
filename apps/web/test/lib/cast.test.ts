/** The takes: each one has its files, its size and its anchor, and says how the page has to move with it. */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { along, edgeAt, lengthOf, takeOf, takeUrl } from '../../src/lib/cast/actor';
import { FPS, TAKES, type TakeId } from '../../src/lib/cast/takes.gen';

const all = Object.keys(TAKES) as TakeId[];
const WHO = ['claude', 'deepseek', 'gemini', 'gpt', 'grok'] as const;
const file = (url: string) => new URL(`../../public${url}`, import.meta.url);

test('every take has a clip, and every one that the markup shows has a still', () => {
  for (const name of all) assert.ok(existsSync(file(takeUrl(name))), name);
  const markup = readdirSync(new URL('../../src/components/', import.meta.url), { recursive: true, encoding: 'utf8' }).filter((name) => name.endsWith('.astro'));
  const shown = markup.flatMap((name) => [...readFileSync(new URL(`../../src/components/${name}`, import.meta.url), 'utf8').matchAll(/<Chibi take="([a-z-]+)"([^>]*)/g)]);
  assert.ok(shown.length >= 15, String(shown.length));
  for (const [, take, rest] of shown) {
    assert.ok(take in TAKES, take);
    if (!rest.includes('hidden')) assert.ok(existsSync(file(takeUrl(take as TakeId, true))), take);
  }
});

test('the takes are fluid: 60 pictures a second', () => {
  assert.equal(FPS, 60);
  for (const name of all) assert.ok(lengthOf(name) > 0.5, `${name}: ${lengthOf(name)} s`);
});

test('video needs even sides, and she stands inside or on the edge of the picture', () => {
  for (const name of all) {
    const { width, height, anchor, unit } = takeOf(name);
    assert.ok(width % 2 === 0 && height % 2 === 0, name);
    assert.ok(anchor[0] >= 0 && anchor[0] <= width + 2 && anchor[1] > 0 && anchor[1] <= height + 2, name);
    assert.ok(unit > 200, name);
  }
});

test('everybody can breathe, jump, look, sit and go both ways', () => {
  for (const who of WHO) {
    assert.ok(takeOf(`${who}-idle`).loop);
    const [up, down] = takeOf(`${who}-hop`).air ?? [0, 0];
    assert.ok(up > 0.1 && down - up > 0.3 && down < lengthOf(`${who}-hop`), `${who}: ${up} ${down}`);
    const [left, front, right] = takeOf(`${who}-look`).sweep ?? [];
    assert.ok(left < front && front < right && right <= lengthOf(`${who}-look`), who);
    for (const way of ['trot', 'back'] as const) {
      const [first, round, last] = [takeOf(`${who}-${way}-in`), takeOf(`${who}-${way}`), takeOf(`${who}-${way}-out`)];
      const sign = way === 'trot' ? 1 : -1;
      for (const { path = [] } of [first, round, last]) assert.ok(sign * (path.at(-1) ?? 0) > 0, `${who}-${way}`);
      assert.equal(round.path?.length, round.frames + 1);
      assert.equal(round.frames % (round.cycle ?? 0), 0);
    }
    assert.ok(takeOf(`${who}-sit`).loop && !takeOf(`${who}-sit-in`).loop && !takeOf(`${who}-sit-out`).loop);
  }
});

test('Claude is pushed to the right and then pushes to the left', () => {
  assert.equal(edgeAt('claude-push', 0), 0);
  assert.ok(edgeAt('claude-push', Infinity) < -60);
  assert.ok(Math.max(...TAKES['claude-push'].edge) > 5);
});

test('a shared take says where both stand, and the carried card goes with them', () => {
  for (const name of ['gpt-claude', 'deepseek-grok', 'gemini-deepseek', 'deepseek-grok-tug', 'gemini-grok-carry'] as const) {
    const [a, b] = Object.values(takeOf(name).cast ?? {});
    assert.ok(Math.abs(a - b) > takeOf(name).unit * 0.8, name);
  }
  const { card = [], path = [], ends = {}, cast = {} } = takeOf('gemini-grok-carry');
  const moved = card.at(-1)![0] - card[0][0];
  assert.ok(Math.abs(moved - (ends.grok - cast.grok)) < 12, String(moved));
  assert.ok(Math.abs(moved - path.at(-1)!) < 25, String(path.at(-1)));
});

test('a value between two pictures', () => {
  assert.equal(along([0, 10, 30], 1.5), 20);
  assert.equal(along([0, 10, 30], 9), 30);
  assert.equal(along([4], -1), 4);
});
