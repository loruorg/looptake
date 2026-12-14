/**
 * "Use in" for lip re-sync and the product avatar: a clip goes to re-sync as its source, a
 * recording as its new audio, and a picture to the product avatar as the portrait or the product.
 * The links read back to the same tool and role, and an `as` a tool does not take falls back.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { readSource, sourceHref, sourceLinks, targetsFor } from '../../src/lib/labSource';
import { CATALOG } from '../../src/data/catalog.gen';
import { takes } from '../../src/lib/director';

const CLIP = 'https://cdn.looptake.com/media/take.mp4';
const SOUND = 'https://cdn.looptake.com/media/line.mp3';
const PICTURE = 'https://cdn.looptake.com/media/mara.png';

const roles = (kind: 'image' | 'video' | 'audio') => targetsFor(kind).map((target) => `${target.mode}:${target.as}`);

test('a picture goes to the product avatar as the portrait or the product, after the influencer', () => {
  const image = roles('image');
  const portrait = image.indexOf('product:photo');
  assert.ok(portrait > image.indexOf('influencer:photo'));
  assert.equal(image[portrait + 1], 'product:product');
  assert.ok(!roles('video').some((role) => role.startsWith('product:')));
  assert.ok(!roles('audio').some((role) => role.startsWith('product:')));
});

test('a clip goes to lip re-sync as its source, a recording as its new audio', () => {
  assert.ok(roles('video').includes('resync:source'));
  assert.ok(roles('audio').includes('resync:audio'));
  assert.ok(!roles('image').some((role) => role.startsWith('resync:')));
  assert.deepEqual(roles('audio').slice(0, 3), ['lipsync:audio', 'dub:source', 'voice:source'], 'the old order stays');
});

test('re-sync is offered while a model lip-syncs, the product avatar while an image model runs', () => {
  const lips = CATALOG.models.some((model) => takes('resync', model));
  assert.equal(roles('video').includes('resync:source'), lips);
  const images = CATALOG.models.some((model) => takes('image', model));
  assert.equal(roles('image').includes('product:photo'), images);
});

test('the new menu lines are short labels', () => {
  const lines = [...targetsFor('image'), ...targetsFor('video'), ...targetsFor('audio')]
    .filter((target) => target.mode === 'resync' || target.mode === 'product')
    .map((target) => target.label);
  assert.deepEqual(lines, [
    'Product avatar, as the portrait',
    'Product avatar, as the product',
    'Lip re-sync',
    'Lip re-sync, as the new audio',
  ]);
});

test('a re-sync or product link reads back to the same tool, role, file and length', () => {
  const cases = [
    [{ mode: 'resync', as: 'source' }, CLIP, 8.2, 9],
    [{ mode: 'resync', as: 'audio' }, SOUND, 6, 6],
    [{ mode: 'product', as: 'photo' }, PICTURE, null, null],
    [{ mode: 'product', as: 'product' }, PICTURE, null, null],
  ] as const;
  for (const [target, src, seconds, whole] of cases) {
    const href = sourceHref(target, src, seconds);
    assert.deepEqual(readSource(href.slice(href.indexOf('?'))), { ...target, src, seconds: whole }, href);
  }
});

test('without a role a re-sync link follows the file, and an unknown role falls back', () => {
  const read = (query: string) => readSource(query);
  assert.equal(read(`?mode=resync&src=${encodeURIComponent(CLIP)}`)?.as, 'source');
  assert.equal(read(`?mode=resync&src=${encodeURIComponent(SOUND)}`)?.as, 'audio');
  assert.equal(read(`?mode=resync&as=photo&src=${encodeURIComponent(SOUND)}`)?.as, 'audio');
  assert.equal(read(`?mode=product&src=${encodeURIComponent(PICTURE)}`)?.as, 'photo', 'the portrait first');
  assert.equal(read(`?mode=product&as=firstFrame&src=${encodeURIComponent(PICTURE)}`)?.as, 'photo');
  assert.equal(read('?mode=product&as=product&src=javascript:alert(1)'), null);
});

test('a picture’s menu links open the product avatar with the file', () => {
  const links = sourceLinks('image', PICTURE).filter((link) => link.label.startsWith('Product avatar'));
  assert.deepEqual(
    links.map((link) => link.href),
    [
      `/app/lab?mode=product&as=photo&src=${encodeURIComponent(PICTURE)}`,
      `/app/lab?mode=product&as=product&src=${encodeURIComponent(PICTURE)}`,
    ],
  );
});
