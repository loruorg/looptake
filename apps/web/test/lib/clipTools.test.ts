/**
 * The Lab's clip tools and image tools, as the browser sends them: what each refuses before Run,
 * the exact body each posts, the titles a run is remembered by, and the default models.
 *
 * The limits mirror Rust constants, so the test reads them from the Rust source and fails when
 * either side moves alone.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import {
  CLIP_FRAMES,
  CLIP_TOOL_RUNS,
  CLIP_TOOL_WINDOW_MINUTES,
  EMPTY_CLIP,
  EMPTY_IMAGE_TOOL,
  EXPAND_FRAMES,
  GRADES,
  IMAGE_EDIT_MODEL,
  JOIN_MAX_CLIPS,
  JOIN_MIN_CLIPS,
  LIGHTS,
  MAX_CLIP_TOOL_SECONDS,
  MAX_IMAGE_TOOL_WORDS,
  MIN_TRIM_SECONDS,
  SPEED_MAX,
  SPEED_MIN,
  clampSpeed,
  clipToolBlocked,
  clipToolBody,
  clipToolTitle,
  defaultImageToolModel,
  imageToolBlocked,
  imageToolBody,
  imageToolTitle,
  joinSeconds,
  makesTransparent,
  trimCut,
} from '../../src/lib/clipTools';
import type { ClipFields, ImageToolFields } from '../../src/lib/clipTools';
import { CLIP_TOOL_KINDS, CLIP_TOOL_MODEL, IMAGE_TOOL_KINDS, editsPictures } from '../../src/lib/director';
import { CATALOG } from '../../src/data/catalog.gen';
import { assertSentence } from '../helpers';

const CLIP = 'https://cdn.looptake.com/media/clip.mp4';
const PHOTO = 'https://cdn.looptake.com/media/photo.png';

const rust = (path: string) => readFileSync(new URL(`../../../../${path}`, import.meta.url), 'utf8');
const CORE = rust('crates/core/src/clip_tools.rs');
const IMAGE_CORE = rust('crates/core/src/image_tools.rs');

function model(id: string) {
  const found = CATALOG.models.find((entry) => entry.id === id);
  assert.ok(found, id);
  return found;
}

function clip(patch: Partial<ClipFields> = {}): ClipFields {
  return { ...EMPTY_CLIP, ...patch };
}

function picture(patch: Partial<ImageToolFields> = {}): ImageToolFields {
  return { ...EMPTY_IMAGE_TOOL, picture: PHOTO, ...patch };
}

const source = { url: CLIP, seconds: 12 };

/* ── the contract ──────────────────────────────────────────────────────── */

test('the limits are the Rust ones', () => {
  assert.match(CORE, new RegExp(`MAX_CLIP_TOOL_SECONDS: u32 = ${MAX_CLIP_TOOL_SECONDS};`));
  assert.match(CORE, new RegExp(`MIN_TRIM_MS: u32 = ${MIN_TRIM_SECONDS * 1000};`));
  assert.match(CORE, new RegExp(`SPEED_RANGE: std::ops::RangeInclusive<f64> = ${SPEED_MIN}\\.\\.=${SPEED_MAX}\\.0;`));
  assert.match(CORE, new RegExp(`JOIN_CLIPS: std::ops::RangeInclusive<usize> = ${JOIN_MIN_CLIPS}\\.\\.=${JOIN_MAX_CLIPS};`));
  assert.match(CORE, new RegExp(`CLIP_TOOL_MODEL: &str = "${CLIP_TOOL_MODEL}";`));
  assert.match(IMAGE_CORE, new RegExp(`IMAGE_EDIT_MODEL: &str = "${IMAGE_EDIT_MODEL}";`));
  assert.match(rust('apps/api/src/ratelimit.rs'), new RegExp(`Self::ClipTools => ${CLIP_TOOL_RUNS},`));
  assert.match(rust('apps/api/src/ratelimit.rs'), new RegExp(`WINDOW_SECONDS: u64 = ${CLIP_TOOL_WINDOW_MINUTES * 60};`));
  for (const frame of CLIP_FRAMES) assert.match(CORE, new RegExp(`=> "${frame}",`));
  for (const grade of GRADES) assert.match(CORE, new RegExp(`Self::\\w+ => "${grade.id}",`), grade.id);
  for (const light of LIGHTS) assert.match(IMAGE_CORE, new RegExp(`=> "${light.id}",`), light.id);
  assert.equal(GRADES.length, 9);
  assert.equal(LIGHTS.length, 5);
});

/* ── models ────────────────────────────────────────────────────────────── */

test('every image tool starts on the relight model, and a cutout keys on green there', () => {
  assert.equal(makesTransparent(model(IMAGE_EDIT_MODEL)), false);
  assert.ok(editsPictures(model(IMAGE_EDIT_MODEL)));
  assert.deepEqual(defaultImageToolModel(), [IMAGE_EDIT_MODEL]);
});

/* ── clip tools ────────────────────────────────────────────────────────── */

test('a trim reads its times and keeps half a second inside the clip', () => {
  assert.deepEqual(trimCut({ start: '0:01.25', end: '4' }), { start: 1.25, end: 4 });
  assert.equal(trimCut({ start: 'soon', end: '4' }), null);
  const blocked = (start: string, end: string) => clipToolBlocked('trim', clip({ start, end }), source);
  assert.equal(blocked('0:01.00', '0:04.00'), null);
  assertSentence(blocked('1', ''), 'start and end');
  assertSentence(blocked('4', '2'), 'end before start');
  assertSentence(blocked('1', '13'), 'past the clip');
  assertSentence(blocked('1', '1.3'), 'too short');
  assert.equal(MIN_TRIM_SECONDS, 0.5);
});

test('every clip tool but join needs the clip and its length', () => {
  for (const kind of CLIP_TOOL_KINDS.filter((entry) => entry !== 'join')) {
    assertSentence(clipToolBlocked(kind, clip({ end: '2' }), { url: '', seconds: 12 }), `${kind} without a clip`);
    assertSentence(clipToolBlocked(kind, clip({ end: '2' }), { url: CLIP, seconds: null }), `${kind} without a length`);
    assertSentence(clipToolBlocked(kind, clip({ end: '2' }), { url: CLIP, seconds: 301 }), `${kind} too long`);
    assert.equal(clipToolBlocked(kind, clip({ end: '2' }), source), null, kind);
  }
  assertSentence(clipToolBlocked('speed', clip({ speed: 3 }), source), 'too fast');
});

test('a join counts its clips and their length together', () => {
  const two = [
    { url: CLIP, seconds: '100' },
    { url: CLIP, seconds: '200' },
  ];
  assert.equal(joinSeconds(two), 300);
  assert.equal(joinSeconds([{ url: CLIP, seconds: '' }]), null);
  assert.equal(clipToolBlocked('join', clip({ clips: two }), { url: '', seconds: null }), null, 'no source clip needed');
  assertSentence(clipToolBlocked('join', clip({ clips: [two[0]] }), source), 'one clip');
  assertSentence(clipToolBlocked('join', clip({ clips: Array.from({ length: 11 }, () => two[0]) }), source), 'eleven clips');
  assertSentence(clipToolBlocked('join', clip({ clips: [two[0], { url: '', seconds: '3' }] }), source), 'a clip without a link');
  assertSentence(clipToolBlocked('join', clip({ clips: [two[0], { url: CLIP, seconds: '' }] }), source), 'a clip without a length');
  assertSentence(clipToolBlocked('join', clip({ clips: [two[0], { url: CLIP, seconds: '201' }] }), source), '301 seconds');
  assertSentence(clipToolBlocked('join', clip({ clips: two, track: 'song.mp3' }), source), 'a bad track');
});

test('each clip tool sends exactly its fields and no models', () => {
  const sent = { kind: 'trim' as const, sourceVideoUrl: CLIP, seconds: 12, workspaceId: 'ws-1' };
  assert.deepEqual(clipToolBody('trim', clip({ start: '0:01.25', end: '4' }), { url: ` ${CLIP} `, seconds: 12 }, 'ws-1'), {
    ...sent,
    start: 1.25,
    end: 4,
  });
  const at = { url: CLIP, seconds: 12 };
  assert.deepEqual(clipToolBody('reframe', clip({ frame: '4:5', position: 0.2345 }), at), {
    kind: 'reframe',
    sourceVideoUrl: CLIP,
    seconds: 12,
    aspectRatio: '4:5',
    fit: 'crop',
    position: 0.235,
  });
  assert.deepEqual(clipToolBody('reframe', clip({ frame: '16:9', fit: 'pad' }), at), {
    kind: 'reframe',
    sourceVideoUrl: CLIP,
    seconds: 12,
    aspectRatio: '16:9',
    fit: 'pad',
  });
  assert.deepEqual(clipToolBody('sound', clip({ sound: 'remove' }), at), { kind: 'sound', sourceVideoUrl: CLIP, seconds: 12, mode: 'remove' });
  assert.deepEqual(clipToolBody('speed', clip({ speed: 1.234 }), at), { kind: 'speed', sourceVideoUrl: CLIP, seconds: 12, speed: 1.23 });
  assert.deepEqual(clipToolBody('grade', clip({ grade: 'vhs' }), at), { kind: 'grade', sourceVideoUrl: CLIP, seconds: 12, preset: 'vhs' });
  const clips = [
    { url: ` ${CLIP}`, seconds: '4' },
    { url: CLIP, seconds: '6' },
  ];
  assert.deepEqual(clipToolBody('join', clip({ clips, track: ' https://cdn.looptake.com/media/song.mp3 ' }), at), {
    kind: 'join',
    clips: [CLIP, CLIP],
    seconds: 10,
    audioUrl: 'https://cdn.looptake.com/media/song.mp3',
    onBeat: true,
  });
  // Off, or with no track to cut to, the join sends no `onBeat`.
  assert.equal('onBeat' in clipToolBody('join', clip({ clips, track: 'https://a.test/s.mp3', onBeat: false }), at), false);
  assert.equal('onBeat' in clipToolBody('join', clip({ clips, track: '' }), at), false);
  for (const kind of CLIP_TOOL_KINDS) assert.equal('models' in clipToolBody(kind, clip({ end: '2', clips }), at), false, kind);
});

test('a speed stays in range at two decimals', () => {
  assert.equal(clampSpeed(0.1), SPEED_MIN);
  assert.equal(clampSpeed(9), SPEED_MAX);
  assert.equal(clampSpeed(1.256), 1.26);
  assert.equal(clampSpeed(Number.NaN), 1);
});

test('a clip tool run is remembered by what the API stores as its prompt', () => {
  assert.equal(clipToolTitle({ kind: 'trim', start: 1.25, end: 4 }), 'Trim from 1.25 s to 4 s.');
  assert.equal(clipToolTitle({ kind: 'reframe', aspectRatio: '9:16', fit: 'crop' }), 'Reframe to 9:16, cropped.');
  assert.equal(clipToolTitle({ kind: 'reframe', aspectRatio: '1:1', fit: 'pad' }), 'Reframe to 1:1 over a blurred fill.');
  assert.equal(clipToolTitle({ kind: 'sound', mode: 'extract' }), 'Extract the sound.');
  assert.equal(clipToolTitle({ kind: 'sound', mode: 'remove' }), 'Remove the sound.');
  assert.equal(clipToolTitle({ kind: 'speed', speed: 1.5 }), 'Play at 1.5x.');
  assert.equal(clipToolTitle({ kind: 'grade', preset: 'warm' }), 'Colour look: warm.');
  assert.equal(clipToolTitle({ kind: 'join', clips: [CLIP, CLIP, CLIP], audioUrl: CLIP }), 'Join 3 clips over a track.');
  assert.equal(clipToolTitle({ kind: 'join', clips: [CLIP, CLIP] }), 'Join 2 clips.');
  assert.equal(clipToolTitle({ kind: 'join', clips: [CLIP, CLIP], audioUrl: CLIP, onBeat: true }), 'Join 2 clips cut to the beat of a track.');
  assert.equal(clipToolTitle({ kind: 'image' }), '');
  // The same lines as `ClipEdit::describe`.
  for (const line of ['"Trim from {} to {}."', '"Reframe to {}, cropped."', '"Play at {factor}x."', '"Colour look: {}."', '"Join {} clips cut to the beat of a track."']) {
    assert.ok(CORE.includes(line), line);
  }
});

/* ── image tools ───────────────────────────────────────────────────────── */

test('an image tool needs its picture, and a relight a light', () => {
  for (const kind of IMAGE_TOOL_KINDS) {
    assertSentence(imageToolBlocked(kind, picture({ picture: '' })), `${kind} without a picture`);
    assertSentence(imageToolBlocked(kind, picture({ words: 'x'.repeat(MAX_IMAGE_TOOL_WORDS + 1) })), `${kind} long words`);
    assert.equal(imageToolBlocked(kind, picture()), null, kind);
  }
  assertSentence(imageToolBlocked('relight', picture({ light: null })), 'no light');
  assert.equal(imageToolBlocked('relight', picture({ light: null, words: 'A red rim light.' })), null);
  assertSentence(imageToolBlocked('expand', picture({ frame: '' })), 'no frame');
});

test('each image tool sends exactly its fields', () => {
  const models = [IMAGE_EDIT_MODEL];
  assert.deepEqual(imageToolBody('cutout', picture({ words: 'ignored' }), models, 'ws-1'), {
    kind: 'cutout',
    models,
    sourceImageUrl: PHOTO,
    workspaceId: 'ws-1',
  });
  assert.deepEqual(imageToolBody('relight', picture({ light: 'neon', words: ' Brighter face. ' }), models), {
    kind: 'relight',
    models,
    sourceImageUrl: PHOTO,
    preset: 'neon',
    prompt: 'Brighter face.',
  });
  assert.deepEqual(imageToolBody('relight', picture({ light: null, words: 'Candles.' }), models), {
    kind: 'relight',
    models,
    sourceImageUrl: PHOTO,
    prompt: 'Candles.',
  });
  assert.deepEqual(imageToolBody('expand', picture({ frame: '9:16' }), models), {
    kind: 'expand',
    models,
    sourceImageUrl: PHOTO,
    aspectRatio: '9:16',
  });
  assert.ok(EXPAND_FRAMES.includes('16:9') && EXPAND_FRAMES.includes('9:16'));
  assert.equal(imageToolTitle({ kind: 'cutout' }), 'Remove the background');
  assert.equal(imageToolTitle({ kind: 'relight', preset: 'golden-hour' }), 'Relight: golden hour');
  assert.equal(imageToolTitle({ kind: 'relight', prompt: 'a red rim light' }), 'Relight: a red rim light');
  assert.equal(imageToolTitle({ kind: 'expand', aspectRatio: '16:9' }), 'Expand to 16:9');
});
