/**
 * The arithmetic the marketing pages print next to a model: a typical job, what a budget buys,
 * and the hold every job takes. The page shows these
 * numbers as prices, so each rule is pinned with a hand-made model rather than the live catalog;
 * the catalog is only used to check that every real model gets a usable title and description.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ESTIMATE_RESERVE,
  SPEECH_CHARACTERS_PER_MINUTE,
  TYPICAL_SECONDS,
  capabilities,
  durationRange,
  finalTier,
  fromLabel,
  jobLabel,
  jobUsd,
  jobsFor,
  kindLabel,
  labHref,
  maxResolution,
  midModel,
  modelDescription,
  modelPath,
  modelTitle,
  runsInLab,
  speechMinuteUsd,
  tierName,
  tierRates,
  typicalInput,
  unitLabel,
  voiceList,
} from '../../src/lib/spend';
import type { CatalogModel } from '../../src/lib/catalog';
import { CATALOG } from '../../src/data/catalog.gen';

/** Equal to the twelfth decimal: prices are not exact in binary. */
function near(actual: number, expected: number): void {
  assert.ok(Math.abs(actual - expected) < 1e-12, `${actual} is not ${expected}`);
}

function video(over: Partial<CatalogModel> = {}): CatalogModel {
  return {
    id: 'lab/clip-1',
    name: 'Clip 1',
    lab: 'Lab',
    kind: 'video',
    inputs: ['text', 'first_frame', 'reference'],
    resolutions: ['480p', '1080p', '2K'],
    aspectRatios: ['9:16'],
    durations: [4, 6, 8],
    audio: true,
    maxReferences: 4,
    params: [],
    price: { unit: 'second', rates: { '1080p': 0.2, '480p': 0.05, '2K': 0.3 }, estimate: false },
    tags: [],
    ...over,
  };
}

function image(over: Partial<CatalogModel> = {}): CatalogModel {
  return {
    id: 'lab/still-1',
    name: 'Still 1',
    lab: 'Lab',
    kind: 'image',
    inputs: ['text', 'reference'],
    resolutions: [],
    aspectRatios: ['1:1'],
    durations: [],
    audio: false,
    maxReferences: 1,
    params: [],
    price: { unit: 'image', rates: { '1K': 0.04, '4K': 0.12 }, estimate: true },
    tags: [],
    ...over,
  };
}

function speech(over: Partial<CatalogModel> = {}): CatalogModel {
  return {
    id: 'lab/voice-1',
    name: 'Voice 1',
    lab: 'Lab',
    kind: 'speech',
    inputs: ['text', 'reference'],
    resolutions: [],
    aspectRatios: [],
    durations: [],
    audio: false,
    maxReferences: 0,
    params: ['input', 'voice', 'instructions'],
    price: { unit: 'thousand_characters', rates: { '*': 0.002 }, estimate: false },
    tags: ['multilingual'],
    voices: ['ava', 'ben', 'cleo', 'dev', 'eli'],
    voiceCloning: true,
    multiSpeaker: true,
    ...over,
  };
}

function transcriber(over: Partial<CatalogModel> = {}): CatalogModel {
  return {
    ...speech(),
    id: 'lab/ears-1',
    kind: 'transcription',
    inputs: ['audio'],
    params: ['input_audio', 'timestamp_granularities'],
    price: { unit: 'minute', rates: { '*': 0.000667 }, estimate: false },
    tags: ['diarization'],
    voices: undefined,
    voiceCloning: undefined,
    multiSpeaker: undefined,
    ...over,
  };
}

function music(over: Partial<CatalogModel> = {}): CatalogModel {
  return {
    ...transcriber(),
    id: 'lab/tune-1',
    kind: 'music',
    inputs: ['text'],
    params: ['prompt', 'seed'],
    durations: [30],
    price: { unit: 'track', rates: { '*': 0.04 }, estimate: true },
    tags: [],
    ...over,
  };
}

test('a typical image job is one image', () => {
  assert.deepEqual(typicalInput(image()), { tier: undefined, count: 1 });
});

test('a typical clip uses the listed duration nearest five seconds', () => {
  assert.equal(TYPICAL_SECONDS, 5);
  assert.equal(typicalInput(video()).seconds, 4);
  assert.equal(typicalInput(video({ durations: [8, 10] })).seconds, 8);
  assert.equal(typicalInput(video({ durations: [] })).seconds, 5);
});

test('a typical audio job is 1,000 characters, a minute of audio, or one track', () => {
  assert.deepEqual(typicalInput(speech()), { tier: undefined, characters: 1000 });
  assert.deepEqual(typicalInput(transcriber()), { tier: undefined, seconds: 60 });
  assert.deepEqual(typicalInput(music()), { tier: undefined, count: 1 });
  near(jobUsd(speech()), 0.002);
  near(jobUsd(transcriber()), 0.000667);
  near(jobUsd(music()), 0.04);
});

test('a typical job is named in words for every unit', () => {
  assert.equal(jobLabel(image()), '1 image');
  assert.equal(jobLabel(video()), 'A 4 s clip');
  assert.equal(jobLabel(speech()), '1,000 characters');
  assert.equal(jobLabel(transcriber()), '1 minute of audio');
  assert.equal(jobLabel(music()), '1 track');
});

test('jobUsd prices the typical job at the asked tier, at the provider’s price', () => {
  near(jobUsd(video(), '480p'), 0.05 * 4);
  near(jobUsd(image(), '4K'), 0.12);
});

test('tierRates sorts cheapest first and carries sound rates when priced apart', () => {
  assert.deepEqual(
    tierRates(video()).map((t) => t.tier),
    ['480p', '1080p', '2K'],
  );
  const sound = video({ price: { unit: 'second', rates: { a: 0.1 }, audioRates: { a: 0.2 }, estimate: false } });
  const [rate] = tierRates(sound);
  assert.equal(rate.tier, 'a');
  near(rate.usd, 0.1);
  near(rate.audioUsd ?? 0, 0.2);
});

test('a minute of speech is 900 characters at the rate', () => {
  assert.equal(SPEECH_CHARACTERS_PER_MINUTE, 900);
  assert.ok(Math.abs(speechMinuteUsd(speech()) - 0.002 * 0.9) < 1e-12);
});

test('midModel picks the cheaper middle model by typical job price', () => {
  const cheap = image({ id: 'a', price: { unit: 'image', rates: { '*': 0.01 }, estimate: false } });
  const mid = image({ id: 'b', price: { unit: 'image', rates: { '*': 0.02 }, estimate: false } });
  const dear = image({ id: 'c', price: { unit: 'image', rates: { '*': 0.03 }, estimate: false } });
  const top = image({ id: 'd', price: { unit: 'image', rates: { '*': 0.04 }, estimate: false } });
  assert.equal(midModel([dear, cheap, mid])?.id, 'b');
  assert.equal(midModel([top, dear, cheap, mid])?.id, 'b');
  assert.equal(midModel([]), undefined);
});

test('finalTier is the most expensive tier', () => {
  assert.equal(finalTier(video()), '2K');
});

test('jobsFor counts whole jobs and never divides by zero', () => {
  assert.equal(jobsFor(5, 0.25), 20);
  assert.equal(jobsFor(1, 0.3), 3);
  assert.equal(jobsFor(0.3, 0.1), 3);
  assert.equal(jobsFor(5, 0), 0);
});

test('unit, from and kind labels', () => {
  assert.equal(unitLabel(video()), 'per second');
  assert.equal(unitLabel(image()), 'per image');
  assert.equal(fromLabel(video()), 'from $0.05 per second');
  assert.equal(kindLabel('avatar'), 'Talking photo');
  assert.equal(unitLabel(speech()), 'per 1K characters');
  assert.equal(unitLabel(transcriber()), 'per minute');
  assert.equal(unitLabel(music()), 'per track');
  assert.equal(kindLabel('speech'), 'Speech');
  assert.equal(kindLabel('transcription'), 'Transcription');
  assert.equal(kindLabel('music'), 'Music');
});

test('a tiny audio rate never reads as free', () => {
  assert.equal(fromLabel(transcriber()), 'from $0.00067 per minute');
  assert.equal(fromLabel(speech()), 'from $0.002 per 1K characters');
  assert.equal(fromLabel(transcriber({ price: { unit: 'minute', rates: { '*': 0.0002 }, estimate: false } })), 'from $0.0002 per minute');
});

test('the one-rate tier is a size for pictures and a rate for sound', () => {
  assert.equal(tierName(image(), '*'), 'Any size');
  assert.equal(tierName(speech(), '*'), 'One rate');
  assert.equal(tierName(video(), '1080p'), '1080p');
});

test('voiceList names the first voices and counts the rest', () => {
  assert.equal(voiceList(speech()), 'ava, ben, cleo and 2 more');
  assert.equal(voiceList(speech({ voices: ['ava', 'ben'] })), 'ava and ben');
  assert.equal(voiceList(speech({ voices: ['ava'] })), 'ava');
  assert.equal(voiceList(speech({ voices: ['ava', 'ben', 'cleo'] })), 'ava, ben and cleo');
  assert.equal(voiceList(speech({ voices: undefined })), null);
});

test('audio capabilities list voices, cloning, turns, directions, timings and track length', () => {
  assert.deepEqual(capabilities(speech()), ['5 voices', 'Voice cloning', 'Multi-speaker', 'Delivery instructions', 'Multilingual']);
  assert.deepEqual(capabilities(transcriber()), ['Timestamps', 'Speaker labels']);
  assert.deepEqual(capabilities(music()), ['30 s tracks', 'Estimated price']);
});

test('the Lab runs every kind but transcription', () => {
  assert.equal(runsInLab(speech()), true);
  assert.equal(runsInLab(music()), true);
  assert.equal(runsInLab(video()), true);
  assert.equal(runsInLab(transcriber()), false);
});

test('maxResolution compares K and p sizes and falls back to tier names', () => {
  assert.equal(maxResolution(video()), '2K');
  assert.equal(maxResolution(image()), '4K');
  assert.equal(maxResolution(image({ price: { unit: 'image', rates: { low: 0.01 }, estimate: false } })), null);
});

test('durationRange reads one length, a range, or none', () => {
  assert.equal(durationRange(video()), '4 to 8 s');
  assert.equal(durationRange(video({ durations: [8] })), '8 s');
  assert.equal(durationRange(image()), null);
});

test('capabilities lists size, length, sound, frames, references and token billing in order', () => {
  assert.deepEqual(capabilities(video()), ['Up to 2K', '4 to 8 s', 'Sound', 'First frame', '4 references']);
  assert.deepEqual(capabilities(image()), ['Up to 4K', '1 reference', 'Billed by token']);
});

test('a job holds its quote times the reserve while it runs', () => {
  assert.equal(ESTIMATE_RESERVE, 1.5);
});

test('every catalog model gets a description of 130 to 165 characters', () => {
  for (const model of CATALOG.models) {
    const text = modelDescription(model);
    assert.ok(text.length >= 130 && text.length <= 165, `${model.id}: ${text.length}`);
    assert.ok(text.includes(model.name));
  }
});

test('every catalog model gets a unique title under 60 characters', () => {
  const titles = CATALOG.models.map(modelTitle);
  for (const title of titles) assert.ok(title.length <= 60, title);
  assert.equal(new Set(titles).size, titles.length);
});

test('model paths keep the lab segment and Lab links carry the model and prompt', () => {
  assert.equal(modelPath(video()), '/models/lab/clip-1');
  assert.equal(labHref(video()), '/app/lab?model=lab%2Fclip-1');
  assert.equal(labHref(video(), 'a cat'), '/app/lab?model=lab%2Fclip-1&prompt=a+cat');
});
