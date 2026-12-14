/**
 * The Lab's audio and lip-sync runs: what speech, voice change, dub, music and lip-sync cost
 * before they are sent, and why a model is left out of one.
 *
 * The quote rules mirror `looptake_core::lab`: speech per character, voice change as a transcript
 * plus the speech, a dub as a transcript, a translation and the speech, music per track, lip-sync
 * per second. Each formula is pinned with a number worked out by hand, on a synthetic model where
 * the rate matters and on the real catalog where the contract names a model. A quote is the
 * providers' prices plus the 20% markup, added once to the sum: `transcribeUsd` and
 * `translateUsd` are the providers' own figures, before it.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  DEFAULT_TRANSCRIBE_MODEL,
  HOLD_FACTOR,
  LIPSYNC_TAG,
  MAX_MODELS,
  SPEECH_CHARS_PER_SECOND,
  TRANSLATE_USD_PER_MINUTE,
  eligible,
  estimateRun,
  maxModelsFor,
  speechCharacters,
  speechEligible,
  takes,
  tierFor,
  transcribeUsd,
  translateUsd,
  voiceFor,
} from '../../src/lib/director';
import type { RunKind } from '../../src/lib/director';
import type { CatalogModel } from '../../src/lib/catalog';
import { CATALOG } from '../../src/data/catalog.gen';
import { assertSentence } from '../helpers';

/** A speech model with two stock voices, no cloning, one voice at a time. $0.03 per 1,000 characters. */
const VOICE: CatalogModel = {
  id: 'test/voice',
  name: 'Test Voice',
  lab: 'Test',
  kind: 'speech',
  inputs: ['text'],
  resolutions: [],
  aspectRatios: [],
  durations: [],
  audio: false,
  maxReferences: 0,
  params: ['input', 'response_format', 'voice'],
  price: { unit: 'thousand_characters', rates: { '*': 0.03 }, estimate: false },
  tags: [],
  voices: ['ava', 'ben'],
  formats: ['mp3'],
};

/** A speech model with no stock voices that clones a recording and voices speaker turns. */
const CLONER: CatalogModel = {
  ...VOICE,
  id: 'test/cloner',
  inputs: ['text', 'reference'],
  params: ['input', 'response_format', 'instructions', 'input_references'],
  voices: undefined,
  voiceCloning: true,
  multiSpeaker: true,
};

/** A multi-speaker model with stock voices. */
const DIALOGUE: CatalogModel = { ...VOICE, id: 'test/dialogue', multiSpeaker: true };

/** Two music models: one makes 30 s tracks only, one 30 or 60 s. */
const CLIP_MUSIC: CatalogModel = {
  ...VOICE,
  id: 'test/clip-music',
  kind: 'music',
  params: ['prompt', 'seed'],
  durations: [30],
  price: { unit: 'track', rates: { '*': 0.04 }, estimate: true },
  voices: undefined,
  formats: undefined,
};
const LONG_MUSIC: CatalogModel = { ...CLIP_MUSIC, id: 'test/long-music', durations: [30, 60] };

const model = (id: string): CatalogModel => {
  const found = CATALOG.models.find((entry) => entry.id === id);
  assert.ok(found, `${id} is not in the catalog`);
  return found;
};

const near = (actual: number, expected: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) < 1e-12, message ?? `${actual} is not ${expected}`);

/* ── constants ─────────────────────────────────────────────────────────── */

test('the constants match the Rust side', () => {
  assert.equal(DEFAULT_TRANSCRIBE_MODEL, 'openai/whisper-large-v3-turbo');
  assert.equal(SPEECH_CHARS_PER_SECOND, 15);
  assert.equal(TRANSLATE_USD_PER_MINUTE, 0.005);
  assert.equal(LIPSYNC_TAG, 'lipsync');
  assert.equal(HOLD_FACTOR, 1.5);
  assert.equal(model(DEFAULT_TRANSCRIBE_MODEL).kind, 'transcription');
});

/* ── which models a run takes ──────────────────────────────────────────── */

test('speech, voice change and dub take speech models, music takes music, lip-sync takes the tag', () => {
  for (const kind of ['speech', 'voice', 'dub'] as const) {
    assert.equal(takes(kind, VOICE), true, kind);
    assert.equal(takes(kind, CLIP_MUSIC), false, kind);
  }
  assert.equal(takes('music', CLIP_MUSIC), true);
  assert.equal(takes('music', VOICE), false);
  assert.equal(takes('lipsync', model('heygen/avatar-iv')), true);
  assert.equal(takes('lipsync', model('bytedance/seedance-2.0-mini')), false, 'Seedance ignores the recording');
  assert.equal(takes('speech', model(DEFAULT_TRANSCRIBE_MODEL)), false);
  const tagged = CATALOG.models.filter((entry) => takes('lipsync', entry)).map((entry) => entry.id);
  assert.deepEqual(tagged, ['heygen/avatar-iv']);
});

test('a dub runs one model, music two, every other kind six', () => {
  assert.equal(maxModelsFor('dub'), 1);
  assert.equal(maxModelsFor('music'), 2);
  for (const kind of ['image', 'video', 'edit', 'upscale', 'avatar', 'speech', 'voice', 'lipsync'] as RunKind[]) {
    assert.equal(maxModelsFor(kind), MAX_MODELS, kind);
  }
});

/* ── characters ────────────────────────────────────────────────────────── */

test('a speech run counts the text and the delivery instructions', () => {
  assert.equal(speechCharacters({ prompt: 'Hello there.', instructions: 'Warm.' }), 12 + 5);
  assert.equal(speechCharacters({}), 0);
});

test('turns count each line and each line’s own instructions, and the prompt wins when both are sent', () => {
  const turns = [
    { text: 'Ready?', instructions: 'Loud.' },
    { text: 'Always.' },
  ];
  assert.equal(speechCharacters({ turns, instructions: 'Fast.' }), 6 + 7 + 5 + 5);
  assert.equal(speechCharacters({ prompt: 'A: Ready? B: Always.', turns }), 20 + 5);
});

test('an emoji or an accented letter is one character, as the API counts them', () => {
  assert.equal(speechCharacters({ prompt: 'Olé 👋' }), 5);
});

/* ── quotes ────────────────────────────────────────────────────────────── */

test('speech is the per-1,000-character rate times the characters, at the provider’s price', () => {
  const run = estimateRun([VOICE], { kind: 'speech', characters: 2500 });
  near(run.usd, 0.075);
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
  assert.equal(run.estimate, false);
  assert.equal(run.items[0].tier, '*');

  // Kokoro lists $0.004 per 1,000 characters: 2,500 characters are a cent.
  const kokoro = estimateRun([model('hexgrad/kokoro-82m')], { kind: 'speech', characters: 2500 });
  near(kokoro.usd, 0.01);
});

test('speech without text is quoted at 1,000 characters, one rate’s worth', () => {
  near(estimateRun([VOICE], { kind: 'speech' }).usd, 0.03);
});

test('a token-priced speech model is marked an estimate', () => {
  const gemini = model('google/gemini-3.8-flash-tts');
  assert.equal(estimateRun([gemini], { kind: 'speech', characters: 1000 }).estimate, true);
});

test('transcription is the default transcriber’s per-minute rate, and translation is per started minute', () => {
  // Whisper Large V3 Turbo lists $0.000667 a minute. Both are the providers' prices, at the provider.
  near(transcribeUsd(60), 0.000667);
  near(transcribeUsd(90), 0.0010005);
  near(translateUsd(0), 0.005, 'at least one minute');
  near(translateUsd(1), 0.005);
  near(translateUsd(60), 0.005);
  near(translateUsd(61), 0.01);
  near(translateUsd(300), 0.025);
});

test('a voice change is the transcript plus the speech at 15 characters a second', () => {
  // A minute on Kokoro: 900 characters at $0.004 per 1,000, plus a minute of transcription.
  const run = estimateRun([model('hexgrad/kokoro-82m')], { kind: 'voice', seconds: 60 });
  near(run.usd, (0.0036 + 0.000667));
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
  assert.equal(run.estimate, true, 'the receipts decide');

  const synthetic = estimateRun([VOICE], { kind: 'voice', seconds: 20 });
  near(synthetic.usd, ((0.03 * 300) / 1000 + (0.000667 * 20) / 60));
});

test('a dub adds the translation and quotes one item per target language, in order', () => {
  const kokoro = model('hexgrad/kokoro-82m');
  const run = estimateRun([kokoro], { kind: 'dub', seconds: 60, languages: ['es-ES', 'de', 'ja'] });
  assert.deepEqual(
    run.items.map((item) => item.language),
    ['es-ES', 'de', 'ja'],
  );
  for (const item of run.items) {
    near(item.usd, (0.0036 + 0.000667 + 0.005));
    assert.equal(item.model, kokoro.id);
  }
  near(run.usd, 3 * (0.0036 + 0.000667 + 0.005));
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
  assert.equal(run.estimate, true);
});

test('a dub with no language picked is priced as one, without a language', () => {
  const run = estimateRun([VOICE], { kind: 'dub', seconds: 61, languages: [] });
  assert.equal(run.items.length, 1);
  assert.equal(run.items[0].language, undefined);
  near(run.usd, ((0.03 * 915) / 1000 + (0.000667 * 61) / 60 + 0.01));
});

test('a voice change or dub with no length is quoted on a minute', () => {
  near(estimateRun([VOICE], { kind: 'voice' }).usd, estimateRun([VOICE], { kind: 'voice', seconds: 60 }).usd);
});

test('music is the per-track rate, one track, always an estimate', () => {
  const run = estimateRun([model('google/lyria-3-clip-preview')], { kind: 'music', seconds: 30 });
  near(run.usd, 0.04);
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
  assert.equal(run.estimate, true);
  near(estimateRun([model('google/lyria-3-pro-preview')], { kind: 'music' }).usd, 0.08);
});

test('a lip-sync is priced per second of the recording at the asked resolution', () => {
  const avatar = model('heygen/avatar-iv');
  const run = estimateRun([avatar], { kind: 'lipsync', seconds: 12, resolution: '1080p' });
  assert.equal(run.items[0].tier, '1080p');
  near(run.usd, 0.05 * 12);
  assert.equal(run.estimate, false);
});

test('speech and music run at their one rate whatever resolution or draft is asked', () => {
  assert.equal(tierFor(VOICE, { kind: 'speech', resolution: '1080p', draft: true, tier: 'x' }), '*');
  assert.equal(tierFor(CLIP_MUSIC, { kind: 'music', resolution: '720p' }), '*');
  assert.equal(tierFor(model('heygen/avatar-iv'), { kind: 'lipsync', resolution: '720p' }), '720p');
});

/* ── voices ────────────────────────────────────────────────────────────── */

test('a model speaks in its own pick, else the shared voice when it lists it, else its first voice', () => {
  assert.equal(voiceFor(VOICE, {}), 'ava');
  assert.equal(voiceFor(VOICE, { voice: 'ben' }), 'ben');
  assert.equal(voiceFor(VOICE, { voice: 'george' }), 'ava', 'a voice it does not list falls back');
  assert.equal(voiceFor(VOICE, { voice: 'ben', voices: { 'test/voice': 'ava' } }), 'ava');
  assert.equal(voiceFor(VOICE, { voices: { 'test/other': 'ben' } }), 'ava');
  assert.equal(voiceFor(VOICE, { clone: true }), null, 'a cloned voice is no stock voice');
  assert.equal(voiceFor(CLONER, {}), null, 'no stock voices: the model default');
});

test('every catalog speech model with stock voices defaults to its first one', () => {
  for (const entry of CATALOG.models) {
    if (entry.kind !== 'speech' || !entry.voices?.length) continue;
    assert.equal(voiceFor(entry, {}), entry.voices[0], entry.id);
    assert.equal(new Set(entry.voices).size, entry.voices.length, `${entry.id} lists a voice twice`);
  }
});

/* ── eligibility ───────────────────────────────────────────────────────── */

test('a recording to clone leaves out every model that cannot clone', () => {
  assert.equal(eligible(VOICE, { kind: 'speech', clone: true }), 'Cannot clone a voice.');
  assert.equal(eligible(VOICE, { kind: 'voice', clone: true }), 'Cannot clone a voice.');
  assert.equal(eligible(VOICE, { kind: 'dub', clone: true }), 'Cannot clone a voice.');
  assert.equal(eligible(CLONER, { kind: 'speech', clone: true }), null);
});

test('speaker turns leave out every model that voices one speaker', () => {
  assert.equal(eligible(VOICE, { kind: 'speech', turns: true }), 'Takes no speaker turns.');
  assert.equal(eligible(DIALOGUE, { kind: 'speech', turns: true }), null);
  assert.equal(eligible(CLONER, { kind: 'speech', turns: true }), 'Needs a voice id on each turn.', 'no stock voice to give a speaker');
});

test('a voice picked for a model must be one it lists', () => {
  assert.equal(eligible(VOICE, { kind: 'speech', voices: { 'test/voice': 'george' } }), 'No voice george.');
  assert.equal(eligible(CLONER, { kind: 'voice', voices: { 'test/cloner': 'ava' } }), 'Has no stock voices.');
  assert.equal(eligible(VOICE, { kind: 'speech', voices: { 'test/voice': 'ben' } }), null);
  assert.equal(eligible(VOICE, { kind: 'speech', voices: { 'test/cloner': 'george' } }), null, 'another model’s pick');
});

test('a shared voice binds a dub’s one model, and only falls back in a Compare', () => {
  assert.equal(eligible(VOICE, { kind: 'dub', voice: 'george' }), 'No voice george.');
  assert.equal(eligible(VOICE, { kind: 'dub', voice: 'ben' }), null);
  assert.equal(eligible(VOICE, { kind: 'speech', voice: 'george' }), null);
  assert.equal(speechEligible(VOICE, { kind: 'voice', voice: 'george' }), null);
});

test('a lip-sync needs the lipsync tag', () => {
  assert.equal(eligible(model('bytedance/seedance-2.0-mini'), { kind: 'lipsync' }), 'Does not lip-sync to a recording.');
  assert.equal(eligible(model('heygen/avatar-iv'), { kind: 'lipsync', seconds: 90, resolution: '720p' }), null);
  assert.equal(eligible(model('heygen/avatar-iv'), { kind: 'lipsync', aspectRatio: '4:5' }), 'No 4:5 frame.');
});

test('a music length must be one the model offers, when it lists any', () => {
  assert.equal(eligible(CLIP_MUSIC, { kind: 'music', seconds: 60 }), 'Makes 30 s tracks only.');
  assert.equal(eligible(LONG_MUSIC, { kind: 'music', seconds: 45 }), 'Makes tracks of 30 or 60 s.');
  assert.equal(eligible(CLIP_MUSIC, { kind: 'music', seconds: 30 }), null);
  assert.equal(eligible(CLIP_MUSIC, { kind: 'music' }), null);
  assert.equal(eligible(model('google/lyria-3-pro-preview'), { kind: 'music', seconds: 95 }), null, 'Pro lists no lengths');
});

test('the wrong kind says what the model makes', () => {
  assert.equal(eligible(VOICE, { kind: 'music' }), 'Makes speech only.');
  assert.equal(eligible(CLIP_MUSIC, { kind: 'speech' }), 'Makes music only.');
  assert.equal(eligible(model(DEFAULT_TRANSCRIBE_MODEL), { kind: 'voice' }), 'Transcribes audio only.');
});

test('every reason a speech, music or lip-sync run gives is a sentence', () => {
  const reasons = [
    eligible(VOICE, { kind: 'speech', clone: true }),
    eligible(VOICE, { kind: 'speech', turns: true }),
    eligible(VOICE, { kind: 'dub', voice: 'george' }),
    eligible(CLONER, { kind: 'speech', voices: { 'test/cloner': 'ava' } }),
    eligible(CLIP_MUSIC, { kind: 'music', seconds: 60 }),
    eligible(LONG_MUSIC, { kind: 'music', seconds: 45 }),
    eligible(VOICE, { kind: 'lipsync' }),
    eligible(model(DEFAULT_TRANSCRIBE_MODEL), { kind: 'speech' }),
  ];
  reasons.forEach((reason, index) => assertSentence(reason, `reason ${index}`));
});

test('every catalog speech model takes a plain speech, voice change and dub job', () => {
  for (const entry of CATALOG.models) {
    if (entry.kind !== 'speech') continue;
    for (const kind of ['speech', 'voice', 'dub'] as const) {
      assert.equal(eligible(entry, { kind, seconds: 30, characters: 400 }), null, `${entry.id} ${kind}`);
      const run = estimateRun([entry], { kind, seconds: 30, characters: 400 });
      assert.ok(run.usd > 0, `${entry.id} ${kind} prices at ${run.usd}`);
    }
    if (entry.voiceCloning) assert.equal(eligible(entry, { kind: 'speech', clone: true }), null, entry.id);
    if (entry.multiSpeaker) {
      const turns = eligible(entry, { kind: 'speech', turns: true });
      assert.equal(turns, entry.voices?.length ? null : 'Needs a voice id on each turn.', entry.id);
    }
  }
});
