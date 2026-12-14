/**
 * The checks a file passes before it is uploaded, and the helpers the drop zone draws with. A file
 * the API would refuse must be refused here first, with a sentence a person can act on, and a file
 * the API takes must never be refused here.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ALL_UPLOAD_KINDS,
  UPLOAD_RULES,
  acceptAttribute,
  acceptHint,
  assetNameOf,
  checkFile,
  contentTypeOf,
  extensionOf,
  kindOf,
  kindsPhrase,
  percentOf,
  readTicket,
  ruleOf,
  waveformPeaks,
} from '../../src/lib/uploads';

const MiB = 1024 * 1024;

test('the rules are the API’s: three kinds, nine types, and the three limits', () => {
  assert.deepEqual(ALL_UPLOAD_KINDS, ['image', 'video', 'audio']);
  assert.deepEqual(
    UPLOAD_RULES.flatMap((rule) => rule.types),
    ['image/png', 'image/jpeg', 'image/webp', 'video/mp4', 'video/quicktime', 'video/webm', 'audio/mpeg', 'audio/wav', 'audio/mp4'],
  );
  assert.equal(ruleOf('image').maxBytes, 20 * MiB);
  assert.equal(ruleOf('audio').maxBytes, 50 * MiB);
  assert.equal(ruleOf('video').maxBytes, 500 * MiB);
});

test('a browser’s other spellings fold into the type the API takes', () => {
  const cases: [string, string, string][] = [
    ['take.wav', 'audio/x-wav', 'audio/wav'],
    ['take.wav', 'audio/wave', 'audio/wav'],
    ['take.wav', 'audio/vnd.wave', 'audio/wav'],
    ['take.m4a', 'audio/x-m4a', 'audio/mp4'],
    ['take.m4a', 'audio/m4a', 'audio/mp4'],
    ['take.mp3', 'audio/mp3', 'audio/mpeg'],
    ['shot.jpg', 'image/jpg', 'image/jpeg'],
    ['shot.jpg', 'IMAGE/JPEG', 'image/jpeg'],
    ['clip.mov', 'video/quicktime', 'video/quicktime'],
  ];
  for (const [name, type, expected] of cases) {
    assert.equal(contentTypeOf({ name, type }), expected, `${name} ${type}`);
  }
});

test('a file with no type is typed by its extension, in any case', () => {
  assert.equal(contentTypeOf({ name: 'voice.M4A', type: '' }), 'audio/mp4');
  assert.equal(contentTypeOf({ name: 'clip.MOV', type: 'application/octet-stream' }), 'video/quicktime');
  assert.equal(contentTypeOf({ name: 'logo.webp', type: '' }), 'image/webp');
  assert.equal(contentTypeOf({ name: 'notes', type: '' }), null);
  assert.equal(extensionOf('a.b.JPEG '), 'jpeg');
  assert.equal(extensionOf('README'), '');
});

test('a declared type wins over the extension, so a GIF named .png is refused', () => {
  assert.equal(contentTypeOf({ name: 'loop.png', type: 'image/gif' }), null);
  assert.equal(contentTypeOf({ name: 'photo.heic', type: 'image/heic' }), null);
});

test('each type belongs to one kind', () => {
  for (const rule of UPLOAD_RULES) {
    for (const type of rule.types) assert.equal(kindOf(type), rule.kind);
  }
  assert.equal(kindOf('text/html'), null);
});

test('a supported file under its limit passes with its kind and type', () => {
  assert.deepEqual(checkFile({ name: 'aisle.mp4', type: 'video/mp4', size: 4_812_004 }), {
    ok: true,
    kind: 'video',
    contentType: 'video/mp4',
  });
  assert.deepEqual(checkFile({ name: 'logo.png', type: 'image/png', size: 20 * MiB }), {
    ok: true,
    kind: 'image',
    contentType: 'image/png',
  });
});

test('one byte over the limit is refused and the message says both sizes', () => {
  const check = checkFile({ name: 'big.png', type: 'image/png', size: 20 * MiB + 1 });
  assert.equal(check.ok, false);
  if (!check.ok) {
    assert.match(check.reason, /Image files can be up to 20 MB/);
    assert.match(check.reason, /This one is 20\.0 MB|This one is 20 MB/);
  }
  const video = checkFile({ name: 'long.mp4', type: 'video/mp4', size: 612 * MiB });
  assert.ok(!video.ok && /500 MB/.test(video.reason) && /612 MB/.test(video.reason));
});

test('an unsupported type is refused with the formats that are taken', () => {
  const check = checkFile({ name: 'page.html', type: 'text/html', size: 10 });
  assert.equal(check.ok, false);
  if (!check.ok) {
    assert.match(check.reason, /not supported/);
    assert.match(check.reason, /PNG, JPEG or WebP/);
    assert.match(check.reason, /MP3, WAV or M4A/);
  }
});

test('a drop that takes only some kinds refuses the others by name', () => {
  const check = checkFile({ name: 'song.mp3', type: 'audio/mpeg', size: 1000 }, ['image', 'video']);
  assert.equal(check.ok, false);
  if (!check.ok) assert.equal(check.reason, 'This takes images or video. This file is audio.');
  const image = checkFile({ name: 'a.png', type: 'image/png', size: 1000 }, ['audio']);
  assert.ok(!image.ok && image.reason.endsWith('This file is an image.'));
});

test('an empty file is refused', () => {
  const check = checkFile({ name: 'a.png', type: 'image/png', size: 0 });
  assert.deepEqual(check, { ok: false, reason: 'This file is empty.' });
});

test('the hint and the picker filter name the same kinds', () => {
  assert.equal(acceptHint(['audio']), 'MP3, WAV or M4A up to 50 MB.');
  assert.equal(
    acceptHint(ALL_UPLOAD_KINDS),
    'PNG, JPEG or WebP up to 20 MB. MP4, MOV or WebM up to 500 MB. MP3, WAV or M4A up to 50 MB.',
  );
  const attribute = acceptAttribute(['image']).split(',');
  assert.ok(attribute.includes('image/png') && attribute.includes('.jpeg') && attribute.includes('.webp'));
  assert.ok(!attribute.includes('.mp4'));
  assert.equal(kindsPhrase(['image', 'video', 'audio']), 'images, video or audio');
  assert.equal(kindsPhrase(['video']), 'video');
});

test('progress is a whole percent between 0 and 100', () => {
  assert.equal(percentOf(0, 100), 0);
  assert.equal(percentOf(49.9, 100), 49);
  assert.equal(percentOf(150, 100), 100);
  assert.equal(percentOf(10, 0), 0);
  assert.equal(percentOf(Number.NaN, 100), 0);
});

test('waveform peaks are the loudest sample per slice, scaled to the loudest slice', () => {
  const samples = [0.1, -0.5, 0.2, 0.25, 0, 0, -0.05, 0.1];
  assert.deepEqual(waveformPeaks(samples, 4), [1, 0.5, 0, 0.2]);
  assert.deepEqual(waveformPeaks(new Float32Array(6), 3), [0, 0, 0]);
  assert.deepEqual(waveformPeaks(new Float32Array(0), 3), [0, 0, 0]);
  assert.deepEqual(waveformPeaks(samples, 0), []);
  // More slices than samples: every slice still reads a sample, none reads past the end.
  const many = waveformPeaks(new Float32Array([1, -1]), 5);
  assert.equal(many.length, 5);
  assert.ok(many.every((peak) => peak >= 0 && peak <= 1));
});

test('the library label is the file’s name, single-spaced and at most 120 characters', () => {
  assert.equal(assetNameOf('  Aisle   pan.mp4 '), 'Aisle pan.mp4');
  assert.equal(assetNameOf('x'.repeat(200)).length, 120);
  assert.equal(assetNameOf('   '), 'Untitled upload');
});

test('a ticket needs an id, an http(s) URL, and keeps only string headers', () => {
  const ticket = readTicket({
    assetId: 'a1',
    uploadUrl: 'https://s3.example.com/b/k?sig=1',
    method: 'PUT',
    headers: { 'Content-Type': 'video/mp4', 'Cache-Control': 'public, max-age=86400', Bad: 3 },
  });
  assert.deepEqual(ticket, {
    assetId: 'a1',
    uploadUrl: 'https://s3.example.com/b/k?sig=1',
    headers: { 'Content-Type': 'video/mp4', 'Cache-Control': 'public, max-age=86400' },
  });
  assert.equal(readTicket({ assetId: 'a1', uploadUrl: 'javascript:alert(1)' }), null);
  assert.equal(readTicket({ uploadUrl: 'https://s3.example.com/k' }), null);
  assert.deepEqual(readTicket({ assetId: 'a1', uploadUrl: 'https://s3.example.com/k' })?.headers, {});
});
