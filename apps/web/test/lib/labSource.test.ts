/**
 * "Use in": which Lab tools each kind of file can go to, the `?mode=&as=&src=` link that opens
 * one, and how the Lab reads that link back. A link is an address anyone can type, so `src` must
 * be an http(s) URL and an `as` the tool does not take is ignored.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  OPEN_RUN_EVENT,
  SOURCE_EVENT,
  SOURCE_URL_MAX,
  kindOfUrl,
  readSource,
  sourceHref,
  sourceLinks,
  sourceUrl,
  targetsFor,
  wholeSeconds,
} from '../../src/lib/labSource';
import { CATALOG } from '../../src/data/catalog.gen';
import { takes } from '../../src/lib/director';

const CLIP = 'https://cdn.looptake.com/media/take.mp4';

test('an image goes to a first frame, a reference, a portrait and the influencer face', () => {
  const targets = targetsFor('image').map((target) => `${target.mode}:${target.as}`);
  for (const expected of [
    'video:firstFrame',
    'video:reference',
    'image:reference',
    'avatar:photo',
    'lipsync:photo',
    'influencer:photo',
    'cutout:source',
    'relight:source',
    'expand:source',
  ]) {
    assert.ok(targets.includes(expected), expected);
  }
  assert.equal(targets[0], 'video:firstFrame', 'the first is the default');
});

test('a clip goes to every clip tool, and a recording to lipsync, dub and voice change', () => {
  const clip = targetsFor('video').map((target) => target.mode);
  for (const mode of ['edit', 'caption', 'remix', 'upscale', 'dub', 'voice'] as const) {
    assert.ok(clip.includes(mode), mode);
  }
  // The clip tools run no model, so they are always offered.
  for (const mode of ['trim', 'reframe', 'speed', 'grade', 'sound', 'join'] as const) {
    assert.ok(clip.includes(mode), mode);
  }
  assert.ok(targetsFor('video').every((target) => target.as === 'source'));
  const sound = targetsFor('audio').map((target) => `${target.mode}:${target.as}`);
  assert.deepEqual(sound.slice(0, 3), ['lipsync:audio', 'dub:source', 'voice:source']);
});

test('a tool no model runs is left out of the menu', () => {
  const swaps = CATALOG.models.some((model) => takes('faceswap', model));
  assert.equal(targetsFor('video').some((target) => target.mode === 'faceswap'), swaps);
  const clones = CATALOG.models.some((model) => takes('speech', model) && model.voiceCloning === true);
  assert.equal(targetsFor('audio').some((target) => target.as === 'voice'), clones);
});

test('every menu line is a short label with no trailing stop', () => {
  for (const kind of ['image', 'video', 'audio'] as const) {
    for (const target of targetsFor(kind)) {
      assert.ok(target.label.length > 0 && target.label.length <= 40, target.label);
      assert.ok(!target.label.endsWith('.'), target.label);
    }
  }
});

test('a link carries the tool, the role, the file and its length rounded up', () => {
  assert.equal(
    sourceHref({ mode: 'caption', as: 'source' }, CLIP, 8.2),
    `/app/lab?mode=caption&as=source&src=${encodeURIComponent(CLIP)}&seconds=9`,
  );
  assert.equal(sourceHref({ mode: 'caption', as: 'source' }, CLIP, 8), `/app/lab?mode=caption&as=source&src=${encodeURIComponent(CLIP)}&seconds=8`);
  for (const unknown of [null, undefined, 0, -3, Number.NaN]) {
    assert.ok(!sourceHref({ mode: 'edit', as: 'source' }, CLIP, unknown).includes('seconds='), String(unknown));
    assert.equal(wholeSeconds(unknown), null);
  }
  assert.equal(wholeSeconds(0.2), 1);
  assert.equal(wholeSeconds(4.0005), 4, 'a read a hair past a whole second is that second');
  assert.equal(wholeSeconds(90_000), 3600);
});

test('the menu is one link per tool, in order, and none for a URL the Lab cannot take', () => {
  const links = sourceLinks('audio', 'https://cdn.looptake.com/voice.mp3', 4.2);
  assert.deepEqual(links.map((link) => link.label), targetsFor('audio').map((target) => target.label));
  assert.ok(links.every((link) => link.href.endsWith('&seconds=5')));
  assert.deepEqual(sourceLinks('image', null), []);
  assert.deepEqual(sourceLinks('image', 'ftp://example.com/a.png'), []);
});

test('src is an absolute http(s) URL with a host and no credentials', () => {
  assert.equal(sourceUrl(` ${CLIP} `), CLIP);
  assert.equal(sourceUrl('http://example.com/a.png'), 'http://example.com/a.png');
  for (const bad of [
    null,
    '',
    'javascript:alert(1)',
    'data:image/png;base64,AAAA',
    'file:///etc/passwd',
    '/media/take.mp4',
    'https://user:secret@cdn.looptake.com/a.mp4',
    `https://cdn.looptake.com/${'a'.repeat(SOURCE_URL_MAX)}.mp4`,
  ]) {
    assert.equal(sourceUrl(bad), null, String(bad));
  }
});

test('the extension names the kind of file', () => {
  assert.equal(kindOfUrl('https://cdn.looptake.com/a.JPG?x=1'), 'image');
  assert.equal(kindOfUrl(CLIP), 'video');
  assert.equal(kindOfUrl('https://cdn.looptake.com/a.m4a'), 'audio');
  assert.equal(kindOfUrl('https://cdn.looptake.com/a'), null);
  assert.equal(kindOfUrl('not a url'), null);
});

test('the event the history sends to the Lab is the app’s own', () => {
  assert.match(SOURCE_EVENT, /^lt:[a-z-]+$/);
  assert.match(OPEN_RUN_EVENT, /^lt:[a-z-]+$/);
});

test('the Lab reads back the link it made', () => {
  const href = sourceHref({ mode: 'dub', as: 'source' }, CLIP, 12);
  assert.deepEqual(readSource(href.slice(href.indexOf('?'))), { mode: 'dub', as: 'source', src: CLIP, seconds: 12 });
  for (const kind of ['image', 'video', 'audio'] as const) {
    for (const target of targetsFor(kind)) {
      const link = sourceHref(target, CLIP);
      const read = readSource(link.slice(link.indexOf('?')));
      assert.deepEqual(read && { mode: read.mode, as: read.as }, { mode: target.mode, as: target.as }, link);
    }
  }
});

test('an unknown as is ignored: the role follows the extension, else the tool’s first', () => {
  const src = encodeURIComponent('https://cdn.looptake.com/voice.mp3');
  assert.equal(readSource(`?mode=lipsync&as=hologram&src=${src}`)?.as, 'audio');
  assert.equal(readSource(`?mode=lipsync&src=${encodeURIComponent('https://cdn.looptake.com/face.png')}`)?.as, 'photo');
  assert.equal(readSource(`?mode=lipsync&as=source&src=${src}`)?.as, 'audio', 'lipsync takes no source clip');
  assert.equal(readSource(`?mode=caption&as=photo&src=${encodeURIComponent(CLIP)}`)?.as, 'source');
  assert.equal(readSource(`?mode=lipsync&as=photo&src=${src}`)?.as, 'photo', 'an as the tool takes wins');
});

test('no tool, an unknown tool, a bad src or a bad length reads as no source or no length', () => {
  const src = encodeURIComponent(CLIP);
  assert.equal(readSource(`?src=${src}`), null);
  assert.equal(readSource(`?mode=teleport&src=${src}`), null);
  assert.equal(readSource('?mode=caption&src=javascript%3Aalert(1)'), null);
  assert.equal(readSource('?mode=caption'), null);
  for (const seconds of ['0', '-4', '4.5', 'ten', '99999']) {
    assert.equal(readSource(`?mode=caption&src=${src}&seconds=${seconds}`)?.seconds, null, seconds);
  }
});
