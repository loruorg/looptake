/**
 * The Lab's clip tools: which models caption, remix and face swap take, what they cost before they
 * are sent, why a model is left out, and the `?mode=` links that open them.
 *
 * The quote rules mirror `looptake_core::lab`: a caption run is the transcriber's per-minute rate on
 * the clip (nothing when the lines are sent), and a remix or face swap item is a video model's rate
 * for the source plus the new clip, or an edit model's rate for the source alone, each plus the
 * markup. The numbers are the ones the Rust tests pin, on the real catalog models the contract
 * names.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  DEFAULT_TRANSCRIBE_MODEL,
  FACESWAP_TAG,
  LAB_TOOLS,
  MAX_MODELS,
  REMIX_TAG,
  RUN_KINDS,
  TIMESTAMPS_PARAM,
  eligible,
  estimateRun,
  labLink,
  maxModelsFor,
  remixSeconds,
  remixUsd,
  takes,
  tierFor,
} from '../../src/lib/director';
import type { RunSettings } from '../../src/lib/director';
import { TOOLS } from '../../src/data/appTools';
import type { CatalogModel } from '../../src/lib/catalog';
import { CATALOG } from '../../src/data/catalog.gen';
import { assertSentence } from '../helpers';

const model = (id: string): CatalogModel => {
  const found = CATALOG.models.find((entry) => entry.id === id);
  assert.ok(found, `${id} is not in the catalog`);
  return found;
};

const near = (actual: number, expected: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) < 1e-9, message ?? `${actual} is not ${expected}`);

const WAN = 'alibaba/wan-3.0';
const SEEDANCE = 'bytedance/seedance-2.0-mini';
const FLUX_EDIT = 'black-forest-labs/flux-video-edit';

/* ── which models a tool takes ─────────────────────────────────────────── */

test('the tags and the timestamp field match the Rust side', () => {
  assert.equal(REMIX_TAG, 'remix');
  assert.equal(FACESWAP_TAG, 'faceswap');
  assert.equal(TIMESTAMPS_PARAM, 'timestamp_granularities');
});

test('a caption run takes a transcriber that times each word, and nothing else', () => {
  assert.equal(takes('caption', model(DEFAULT_TRANSCRIBE_MODEL)), true);
  assert.equal(takes('caption', model('openai/gpt-4o-transcribe')), false, 'no word timestamps');
  assert.equal(takes('caption', model(WAN)), false);
  for (const entry of CATALOG.models.filter((candidate) => takes('caption', candidate))) {
    assert.equal(entry.kind, 'transcription', entry.id);
    assert.ok(entry.params.includes(TIMESTAMPS_PARAM), entry.id);
  }
});

test('remix takes every model with the remix tag, face swap every model with its own', () => {
  const remix = CATALOG.models.filter((entry) => takes('remix', entry)).map((entry) => entry.id).sort();
  assert.deepEqual(remix, [WAN, FLUX_EDIT, SEEDANCE].sort());
  assert.equal(takes('remix', model('runway/aleph-2')), false, 'refuses picture references');
  assert.equal(takes('faceswap', model(WAN)), true);
  assert.equal(takes('faceswap', model(SEEDANCE)), false, 'refuses real faces');
});

test('a caption runs one transcriber, remix and face swap compare up to six', () => {
  assert.equal(maxModelsFor('caption'), 1);
  assert.equal(maxModelsFor('remix'), MAX_MODELS);
  assert.equal(maxModelsFor('faceswap'), MAX_MODELS);
});

/* ── quotes ────────────────────────────────────────────────────────────── */

test('a remix asks for the shortest length that covers the source', () => {
  assert.equal(remixSeconds(model(WAN), 6), 6);
  assert.equal(remixSeconds(model(SEEDANCE), 3), 4, 'its shortest is four');
  assert.equal(remixSeconds(model(SEEDANCE), 16), null, 'it makes fifteen at most');
  assert.equal(remixSeconds(model(FLUX_EDIT), 9), 9, 'an edit model keeps the source length');
});

test('a video model is quoted for the source and the new clip, an edit model for the source', () => {
  near(remixUsd(model(WAN), '480p', 6), 0.6, 'six read and six made at $0.05 a second');
  near(remixUsd(model(FLUX_EDIT), '*', 5), 0.15, 'the source only');
  near(remixUsd(model(SEEDANCE), '480p', 3), 0.033626 * 7, 'three read, four made');
});

test('remix and face swap runs price each model at its tier on the source length', () => {
  const settings: RunSettings = { kind: 'remix', seconds: 6, resolution: '480p', remix: 'motion', references: 1 };
  const run = estimateRun([model(WAN), model(SEEDANCE)], settings);
  near(run.items[0].usd, 0.6);
  near(run.items[1].usd, 0.033626 * 12);
  assert.equal(run.items[0].tier, '480p');
  const swap = estimateRun([model(WAN)], { kind: 'faceswap', seconds: 10, resolution: '720p', references: 1 });
  near(swap.usd, 0.1 * 20);
});

test('a caption run is the transcriber’s per-minute rate, and free when the lines are sent', () => {
  const whisper = model(DEFAULT_TRANSCRIBE_MODEL);
  const heard = estimateRun([whisper], { kind: 'caption', seconds: 90 });
  near(heard.usd, ((whisper.price.rates['*'] * 90) / 60));
  assert.equal(heard.items[0].tier, '*');
  assert.equal(tierFor(whisper, { kind: 'caption', resolution: '720p' }), '*');
  const burned = estimateRun([whisper], { kind: 'caption', seconds: 90, lines: true });
  assert.equal(burned.usd, 0);
  assert.equal(burned.reserveUsd, 0);
});

/* ── why a model is left out ───────────────────────────────────────────── */

test('motion transfer and a swap with a picture need a video model', () => {
  const flux = model(FLUX_EDIT);
  assertSentence(eligible(flux, { kind: 'remix', remix: 'motion', references: 1 }), 'motion on an edit model');
  assertSentence(eligible(flux, { kind: 'remix', remix: 'swap', references: 1 }), 'swap picture on an edit model');
  assert.equal(eligible(flux, { kind: 'remix', remix: 'swap', references: 0, seconds: 40 }), null, 'words only');
  assert.equal(eligible(model(WAN), { kind: 'remix', remix: 'motion', references: 1, seconds: 8 }), null);
  assert.equal(eligible(model(WAN), { kind: 'faceswap', references: 1, seconds: 30, resolution: '1080p' }), null);
});

test('a source longer than a model makes, or a resolution it lacks, leaves it out', () => {
  const long = eligible(model(SEEDANCE), { kind: 'remix', remix: 'motion', references: 1, seconds: 16 });
  assert.equal(long, 'Makes 15 s at most.');
  assertSentence(eligible(model(SEEDANCE), { kind: 'remix', remix: 'motion', resolution: '1080p' }), 'resolution');
  assertSentence(eligible(model(WAN), { kind: 'faceswap', seconds: 31 }), 'face swap length');
});

test('a model the tool does not take says so in a sentence', () => {
  assertSentence(eligible(model('openai/gpt-4o-transcribe'), { kind: 'caption' }), 'caption');
  assertSentence(eligible(model(SEEDANCE), { kind: 'faceswap' }), 'face swap');
  assertSentence(eligible(model(DEFAULT_TRANSCRIBE_MODEL), { kind: 'remix' }), 'remix');
  assert.equal(eligible(model(DEFAULT_TRANSCRIBE_MODEL), { kind: 'caption', seconds: 600 }), null);
});

/* ── links ─────────────────────────────────────────────────────────────── */

test('a Lab link opens caption, remix, face swap and the influencer builder', () => {
  for (const tool of ['caption', 'remix', 'faceswap', 'influencer'] as const) {
    assert.equal(labLink(`?mode=${tool}`).mode, tool);
  }
  assert.deepEqual(LAB_TOOLS, [...RUN_KINDS, 'influencer', 'product']);
  assert.equal(labLink('?mode=influencers').mode, null);
});

test('every tool card that opens a Lab mode opens it', () => {
  const modes = TOOLS.filter((tool) => tool.mode !== undefined);
  for (const id of ['caption', 'remix', 'faceswap', 'influencer']) {
    assert.ok(modes.some((tool) => tool.id === id), `${id} has a card`);
  }
  for (const tool of modes) {
    assert.equal(labLink(tool.href.slice(tool.href.indexOf('?'))).mode, tool.mode, tool.id);
  }
});
