/**
 * Lip re-sync and the product avatar, as the browser sends them: the audio a face speaks, what
 * each refuses before Run, the exact body each posts, the speech takes it offers, and what each
 * product step costs.
 *
 * The wire names are the shared contract's. A script's length is quoted as `looptake_core::lab`
 * quotes it, one second per fifteen characters, and the default speech model is its
 * `DEFAULT_SPEECH_MODEL`.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  DEFAULT_SPEECH_MODEL,
  EMPTY_RESYNC,
  EMPTY_SPOKEN,
  LIP_MODELS,
  MAX_LIPS_SECONDS,
  MAX_PRODUCT_NOTE,
  MAX_SCRIPT_CHARS,
  PHOTO_MODELS,
  PRODUCT_FRAMES,
  PRODUCT_IMAGE_MODEL,
  VOICE_MODELS,
  approvePhoto,
  audioLength,
  emptyProduct,
  frameLabel,
  photoBlocked,
  photoBody,
  photoEstimate,
  photoSettings,
  pickTake,
  productPlan,
  productPrompt,
  resyncBlocked,
  resyncBody,
  resyncSettings,
  speechTakes,
  spokenBlocked,
  spokenSeconds,
  talkBlocked,
  talkBody,
  talkEstimate,
  talkSettings,
  withPhoto,
} from '../../src/lib/lips';
import type { ProductState, ResyncFields, SpokenAudio } from '../../src/lib/lips';
import { RESYNC_MODEL, SPEECH_CHARS_PER_SECOND, eligible } from '../../src/lib/director';
import { toItem, toRun } from '../../src/lib/lab';
import { CATALOG } from '../../src/data/catalog.gen';
import { assertSentence } from '../helpers';

const CLIP = 'https://cdn.looptake.com/media/clip.mp4';
const AUDIO = 'https://cdn.looptake.com/media/line.mp3';
const FACE = 'https://cdn.looptake.com/media/mara.png';
const BOTTLE = 'https://cdn.looptake.com/media/bottle.png';
const PHOTO = 'https://cdn.looptake.com/media/mara-bottle.png';
const ELEVEN = 'elevenlabs/eleven-v4';

const near = (actual: number, expected: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) < 1e-9, message ?? `${actual} is not ${expected}`);

const file = (seconds = '8'): SpokenAudio => ({ ...EMPTY_SPOKEN, source: 'file', url: AUDIO, seconds });
const script = (said: string, voice = ''): SpokenAudio => ({ ...EMPTY_SPOKEN, source: 'script', script: said, voice });
const resync = (patch: Partial<ResyncFields> = {}): ResyncFields => ({ ...EMPTY_RESYNC, audio: file(), ...patch });

/** Ninety characters: six seconds as the quote reads it. */
const NINETY = 'Two weeks with this serum and my skin has never looked better. Here is what changed, fast!';

/* ── the audio a face speaks ───────────────────────────────────────────── */

test('a script is quoted at fifteen characters a second, rounded up, at least one', () => {
  assert.equal(SPEECH_CHARS_PER_SECOND, 15);
  assert.equal(NINETY.length, 90);
  assert.equal(spokenSeconds(''), null);
  assert.equal(spokenSeconds('   '), null);
  assert.equal(spokenSeconds('Hi'), 1);
  assert.equal(spokenSeconds('x'.repeat(15)), 1);
  assert.equal(spokenSeconds('x'.repeat(16)), 2);
  assert.equal(spokenSeconds(`  ${NINETY}  `), 6, 'the ends are trimmed');
  assert.equal(spokenSeconds('🙂'.repeat(16)), 2, 'an emoji is one character');
});

test('the audio length is the file’s as typed, or the script’s as it reads', () => {
  assert.equal(audioLength(file('12')), 12);
  assert.equal(audioLength(file('')), null);
  assert.equal(audioLength(file('1.5')), null);
  assert.equal(audioLength(script(NINETY)), 6);
  assert.equal(audioLength({ ...file('12'), source: 'take' }), 12);
});

test('a script is voiced by the first featured speech model with stock voices, as the API defaults', () => {
  assert.equal(DEFAULT_SPEECH_MODEL, ELEVEN);
  assert.equal(EMPTY_SPOKEN.speechModel, ELEVEN);
  assert.ok(VOICE_MODELS.length > 1);
  for (const entry of VOICE_MODELS) {
    assert.equal(entry.kind, 'speech', entry.id);
    assert.ok((entry.voices ?? []).length > 0, entry.id);
  }
  const firstPlain = VOICE_MODELS.findIndex((entry) => !entry.featured);
  assert.ok(VOICE_MODELS.slice(firstPlain).every((entry) => !entry.featured), 'featured first');
  assert.equal(MAX_SCRIPT_CHARS, MAX_LIPS_SECONDS * SPEECH_CHARS_PER_SECOND);
});

test('audio that cannot be sent says why in a sentence', () => {
  const reasons = [
    spokenBlocked(script('')),
    spokenBlocked(script('x'.repeat(MAX_SCRIPT_CHARS + 1))),
    spokenBlocked({ ...script('Hello there.'), speechModel: 'heygen/avatar-iv' }),
    spokenBlocked({ ...file(), url: '' }),
    spokenBlocked({ ...file(), url: 'http://cdn.looptake.com/a.mp3' }),
    spokenBlocked({ ...file(), source: 'take', url: '' }),
    spokenBlocked(file('')),
    spokenBlocked(file('0')),
    spokenBlocked(file(String(MAX_LIPS_SECONDS + 1))),
  ];
  for (const [index, reason] of reasons.entries()) assertSentence(reason, `reason ${index}`);
  assert.equal(reasons[5], 'Pick a speech take.');
  assert.equal(spokenBlocked(script('x'.repeat(MAX_SCRIPT_CHARS))), null);
  assert.equal(spokenBlocked(file(String(MAX_LIPS_SECONDS))), null);
  assert.equal(spokenBlocked({ ...file('3'), source: 'take' }), null);
});

/* ── speech takes ──────────────────────────────────────────────────────── */

const speechRun = (id: string, prompt: string | null, items: unknown[], kind = 'speech') =>
  toRun({ id, kind, prompt, items });
const take = (id: string, url: string, seconds?: number, status = 'succeeded') => ({
  id,
  model: ELEVEN,
  status,
  outputs: [{ url, kind: 'audio', ...(seconds !== undefined ? { seconds } : {}) }],
});

test('speech takes are the succeeded sound files of speech and voice change runs, each once', () => {
  const runs = [
    null,
    speechRun('r1', 'Hello there.\nSecond line.', [take('i1', AUDIO, 6.2), take('i2', AUDIO, 6.2)]),
    toRun({ id: 'r2', kind: 'video', prompt: 'A clip', items: [take('i3', 'https://cdn.looptake.com/v.mp3')] }),
    speechRun('r3', null, [take('i4', 'https://cdn.looptake.com/b.mp3'), take('i5', 'https://cdn.looptake.com/c.mp3', 3, 'failed')], 'voice'),
    speechRun('r1', 'Hello there.', [take('i1', AUDIO, 6.2)]),
    undefined,
  ];
  const found = speechTakes(runs);
  assert.deepEqual(found, [
    { runId: 'r1', url: AUDIO, seconds: 7, label: 'Hello there.', model: ELEVEN },
    { runId: 'r3', url: 'https://cdn.looptake.com/b.mp3', seconds: null, label: 'Voice change', model: ELEVEN },
  ]);
  assert.equal(speechTakes(runs, 1).length, 1);
  assert.equal(speechTakes([speechRun('r4', 'x'.repeat(200), [take('i6', AUDIO)])])[0].label.length, 80);
});

test('picking a take fills the link and, when measured, the length', () => {
  const [measured, unmeasured] = speechTakes([
    speechRun('r1', 'One', [take('i1', AUDIO, 4)]),
    speechRun('r2', 'Two', [take('i2', 'https://cdn.looptake.com/b.mp3')]),
  ]);
  assert.deepEqual(pickTake(script('Hi'), measured), { ...script('Hi'), source: 'take', url: AUDIO, seconds: '4' });
  const kept = pickTake(file('9'), unmeasured);
  assert.equal(kept.seconds, '9', 'an unmeasured take keeps the typed length');
  assert.equal(kept.source, 'take');
});

/* ── lip re-sync ───────────────────────────────────────────────────────── */

test('a re-sync starts on the best frame and an empty file', () => {
  assert.equal(EMPTY_RESYNC.frame, 'best');
  assert.equal(EMPTY_RESYNC.frameSeconds, 0);
  assert.equal(EMPTY_RESYNC.audio.source, 'file');
});

test('a re-sync is priced on the new audio, and a script on its characters too', () => {
  assert.deepEqual(resyncSettings(resync()), { kind: 'resync', seconds: 8 });
  assert.deepEqual(resyncSettings(resync({ audio: script(NINETY) })), {
    kind: 'resync',
    seconds: 6,
    characters: 90,
    speechModel: ELEVEN,
  });
  assert.deepEqual(resyncSettings(resync({ audio: file('') })), { kind: 'resync', seconds: undefined });
});

test('a re-sync refuses a missing clip, a bad length, a frame outside the clip and bad audio', () => {
  const ok = { url: CLIP, seconds: 10 };
  assert.equal(resyncBlocked(resync(), ok), null);
  const reasons = [
    resyncBlocked(resync(), { url: '', seconds: 10 }),
    resyncBlocked(resync(), { url: CLIP, seconds: null }),
    resyncBlocked(resync(), { url: CLIP, seconds: 0 }),
    resyncBlocked(resync(), { url: CLIP, seconds: MAX_LIPS_SECONDS + 1 }),
    resyncBlocked(resync(), { url: CLIP, seconds: 2.5 }),
    resyncBlocked(resync({ frame: 'time', frameSeconds: 10 }), ok),
    resyncBlocked(resync({ frame: 'time', frameSeconds: -1 }), ok),
    resyncBlocked(resync({ frame: 'time', frameSeconds: Number.NaN }), ok),
    resyncBlocked(resync({ audio: script('') }), ok),
  ];
  for (const [index, reason] of reasons.entries()) assertSentence(reason, `reason ${index}`);
  assert.equal(resyncBlocked(resync({ frame: 'time', frameSeconds: 9.95 }), ok), null);
  assert.equal(resyncBlocked(resync({ frameSeconds: 99 }), ok), null, 'the best frame ignores a stale time');
  assert.equal(resyncBlocked(resync(), { url: CLIP, seconds: MAX_LIPS_SECONDS }), null);
});

test('a re-sync to a file sends the clip, its length, the file and the file’s length', () => {
  const body = resyncBody(resync(), { url: ` ${CLIP} `, seconds: 10 }, [RESYNC_MODEL], { tier: '720p', workspaceId: 'w1' });
  assert.deepEqual(body, {
    kind: 'resync',
    models: [RESYNC_MODEL],
    sourceVideoUrl: CLIP,
    seconds: 10,
    audioUrl: AUDIO,
    audioSeconds: 8,
    tier: '720p',
    workspaceId: 'w1',
  });
});

test('a re-sync at a set time sends the frame to the millisecond; the best frame sends none', () => {
  const timed = resyncBody(resync({ frame: 'time', frameSeconds: 3.20049 }), { url: CLIP, seconds: 10 }, [RESYNC_MODEL]);
  assert.equal(timed.frameSeconds, 3.2);
  assert.equal(timed.tier, undefined);
  assert.equal(timed.workspaceId, undefined);
  const best = resyncBody(resync({ frameSeconds: 3 }), { url: CLIP, seconds: 10 }, [RESYNC_MODEL]);
  assert.ok(!('frameSeconds' in best));
});

test('a re-sync with a script sends it with the speech model and its voice, and no audio', () => {
  const body = resyncBody(resync({ audio: script(` ${NINETY} `) }), { url: CLIP, seconds: 10 }, [RESYNC_MODEL]);
  assert.deepEqual(body, {
    kind: 'resync',
    models: [RESYNC_MODEL],
    sourceVideoUrl: CLIP,
    seconds: 10,
    script: NINETY,
    speechModel: ELEVEN,
    voice: 'george',
  });
  const voiced = resyncBody(resync({ audio: script('Hi.', 'sarah') }), { url: CLIP, seconds: 10 }, [RESYNC_MODEL]);
  assert.equal(voiced.voice, 'sarah');
  const unknown = resyncBody(resync({ audio: script('Hi.', 'nobody') }), { url: CLIP, seconds: 10 }, [RESYNC_MODEL]);
  assert.equal(unknown.voice, 'george', 'a voice the model does not list falls back to its first');
});

test('a re-sync take says which frame it animated, when the API says', () => {
  const item = toItem({ id: 'i1', model: RESYNC_MODEL, params: { frameSeconds: 3.2, frameUrl: PHOTO } });
  assert.ok(item);
  assert.equal(item.params.frameSeconds, 3.2);
  assert.equal(item.params.frameUrl, PHOTO);
  assert.equal(frameLabel(item.params), 'frame 0:03.20');
  assert.equal(frameLabel({}), null);
  const bad = toItem({ id: 'i2', model: RESYNC_MODEL, params: { frameSeconds: -1, frameUrl: '' } });
  assert.deepEqual(bad?.params, {});
});

/* ── the product avatar ────────────────────────────────────────────────── */

const ready = (patch: Partial<ProductState['fields']> = {}): ProductState => {
  const start = emptyProduct();
  return { ...start, fields: { ...start.fields, portrait: FACE, product: BOTTLE, ...patch } };
};

test('the product avatar starts on step 1, a cheap two-picture image model and a script', () => {
  const start = emptyProduct();
  assert.equal(start.step, 'photo');
  assert.deepEqual(start.photos, []);
  assert.equal(start.approved, null);
  assert.equal(start.fields.imageModel, PRODUCT_IMAGE_MODEL);
  assert.equal(start.fields.lipModel, RESYNC_MODEL);
  assert.equal(start.fields.frame, '9:16');
  assert.equal(start.fields.audio.source, 'script');
  assert.notEqual(emptyProduct(), start, 'a fresh state each time');
});

test('the photo models take two pictures and the frames suit both steps', () => {
  assert.ok(PHOTO_MODELS.some((entry) => entry.id === PRODUCT_IMAGE_MODEL));
  for (const entry of PHOTO_MODELS) {
    assert.equal(entry.kind, 'image', entry.id);
    assert.ok(entry.maxReferences >= 2, entry.id);
  }
  assert.deepEqual(LIP_MODELS.map((entry) => entry.id), [RESYNC_MODEL]);
  const image = CATALOG.models.find((entry) => entry.id === PRODUCT_IMAGE_MODEL);
  for (const frame of PRODUCT_FRAMES) {
    assert.ok(LIP_MODELS[0].aspectRatios.includes(frame), frame);
    assert.ok(image?.aspectRatios.includes(frame), frame);
  }
});

test('the photo prompt keeps the person and the product, and ends on the note', () => {
  const plain = productPrompt('');
  const lines = plain.split('\n');
  assert.equal(lines[0], 'A product photo of a person holding a product.', 'History shows the first line');
  assert.ok(lines[1].includes('first image') && lines[1].includes('second image'));
  assert.ok(plain.includes('mouth closed'));
  assert.equal(lines[lines.length - 1], 'Soft even light, sharp focus, a realistic photo.');
  assert.ok(!/ {2,}/.test(plain));
  assert.equal(productPrompt('  in a bright   kitchen '), `${plain}\nIn a bright kitchen.`);
  assert.equal(productPrompt('Smiling!'), `${plain}\nSmiling!`);
  assert.equal(productPrompt('x'.repeat(MAX_PRODUCT_NOTE + 50)).length, plain.length + 1 + MAX_PRODUCT_NOTE + 1);
});

test('step 1 is one image from two pictures, priced on the image model', () => {
  const { fields } = ready();
  assert.deepEqual(photoSettings(fields), { kind: 'image', count: 1, references: 2, aspectRatio: '9:16', quality: 'medium' });
  const estimate = photoEstimate(fields);
  near(estimate.usd, 0.0336);
  assert.equal(estimate.estimate, true, 'Nano Banana bills by token');
  assert.equal(estimate.items[0].tier, '1K');
  assert.equal(photoEstimate({ ...fields, imageModel: 'nobody/none' }).items.length, 0);
});

test('step 1 refuses a missing picture or a model that cannot take both', () => {
  assert.equal(photoBlocked(ready().fields), null);
  const reasons = [
    photoBlocked({ ...ready().fields, portrait: '' }),
    photoBlocked({ ...ready().fields, product: 'bottle.png' }),
    photoBlocked({ ...ready().fields, imageModel: 'krea/krea-2-large' }),
    photoBlocked({ ...ready().fields, imageModel: 'nobody/none' }),
  ];
  for (const [index, reason] of reasons.entries()) assertSentence(reason, `reason ${index}`);
  const narrow = PHOTO_MODELS.find((entry) => eligible(entry, photoSettings({ ...ready().fields, frame: '16:9' })) !== null);
  if (narrow) assertSentence(photoBlocked({ ...ready().fields, imageModel: narrow.id, frame: '16:9' }), narrow.id);
});

test('step 1 sends an image run with the portrait first and the product second', () => {
  const body = photoBody({ ...ready().fields, note: 'In a kitchen', portrait: ` ${FACE} ` }, 'w1');
  assert.deepEqual(body, {
    kind: 'image',
    prompt: productPrompt('In a kitchen'),
    models: [PRODUCT_IMAGE_MODEL],
    references: [FACE, BOTTLE],
    aspectRatio: '9:16',
    count: 1,
    tier: '1K',
    workspaceId: 'w1',
  });
  assert.equal(photoBody(ready().fields, null).workspaceId, undefined);
  assert.equal(photoBody({ ...ready().fields, imageModel: 'openai/gpt-image-2' }, null).tier, 'medium');
});

test('step 2 is the lip-sync of the approved photo, a script priced on both models', () => {
  const state = approvePhoto(ready({ audio: script(NINETY) }), PHOTO);
  assert.deepEqual(talkSettings(state.fields), {
    kind: 'lipsync',
    aspectRatio: '9:16',
    seconds: 6,
    characters: 90,
    speechModel: ELEVEN,
  });
  const estimate = talkEstimate(state.fields);
  near(estimate.usd, (0.3 + 0.0072));
  assert.equal(estimate.estimate, true);
  near(talkEstimate({ ...state.fields, audio: file('10') }).usd, 0.5);
});

test('step 2 waits for an approved photo and good audio', () => {
  const waiting = ready({ audio: script(NINETY) });
  assert.equal(talkBlocked(waiting), 'Approve a photo first.');
  const approved = approvePhoto(waiting, PHOTO);
  assert.equal(talkBlocked(approved), null);
  assertSentence(talkBlocked({ ...approved, fields: { ...approved.fields, audio: script('') } }), 'no script');
  assertSentence(talkBlocked({ ...approved, fields: { ...approved.fields, lipModel: ELEVEN } }), 'not a lip-sync model');
});

test('step 2 sends the approved photo as the first frame with a script or a recording', () => {
  const state = approvePhoto(ready({ audio: script(NINETY, 'sarah') }), PHOTO);
  assert.deepEqual(talkBody(state, 'w1'), {
    kind: 'lipsync',
    models: [RESYNC_MODEL],
    firstFrame: PHOTO,
    aspectRatio: '9:16',
    seconds: 6,
    script: NINETY,
    speechModel: ELEVEN,
    voice: 'sarah',
    tier: '720p',
    workspaceId: 'w1',
  });
  const recorded = talkBody({ ...state, fields: { ...state.fields, audio: file('11'), frame: '1:1' } }, null);
  assert.deepEqual(recorded, {
    kind: 'lipsync',
    models: [RESYNC_MODEL],
    firstFrame: PHOTO,
    aspectRatio: '1:1',
    seconds: 11,
    audioUrl: AUDIO,
    tier: '720p',
  });
});

test('Run runs the open step, with no body while it is blocked', () => {
  const blocked = productPlan(emptyProduct(), null);
  assert.equal(blocked.step, 'photo');
  assert.equal(blocked.body, null);
  assertSentence(blocked.blocked, 'photo blocked');
  near(blocked.estimate.usd, photoEstimate(emptyProduct().fields).usd);

  const photo = productPlan(ready(), 'w1');
  assert.equal(photo.blocked, null);
  assert.deepEqual(photo.body, photoBody(ready().fields, 'w1'));
  assert.deepEqual(photo.settings, photoSettings(ready().fields));

  const talk = productPlan(approvePhoto(ready(), PHOTO), null);
  assert.equal(talk.step, 'talk');
  assert.equal(talk.blocked, 'Write the script.');
  assert.equal(talk.body, null);
  const said = approvePhoto(ready({ audio: script(NINETY) }), PHOTO);
  assert.deepEqual(productPlan(said, null).body, talkBody(said, null));
  assert.deepEqual(productPlan(said, null).settings, talkSettings(said.fields));
});

test('a photo run heads the takes once, and approving one opens step 2 on it', () => {
  const one = withPhoto(emptyProduct(), 'r1');
  const two = withPhoto(one, 'r2');
  assert.deepEqual(two.photos, ['r2', 'r1']);
  assert.deepEqual(withPhoto(two, 'r1').photos, ['r1', 'r2']);
  const approved = approvePhoto({ ...two, step: 'photo' }, PHOTO);
  assert.equal(approved.approved, PHOTO);
  assert.equal(approved.step, 'talk');
  assert.deepEqual(approved.photos, two.photos);
});
