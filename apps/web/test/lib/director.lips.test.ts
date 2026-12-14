/**
 * Lip re-sync and the dub that re-syncs lips, as the run bar prices them, and the `?mode=` links
 * that open re-sync and the product avatar.
 *
 * The quote rules mirror `looptake_core::lab`: a lip-sync or re-sync item is the lip-sync model's
 * rate on the audio's seconds, plus the speech model's rate on the script when there is one, plus
 * the markup once. A dub with lips adds the re-sync model on the source length to every language.
 * The figures are the ones the Rust tests pin.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  HOLD_FACTOR,
  LAB_TOOLS,
  RESYNC_MODEL,
  RUN_KINDS,
  eligible,
  estimateRun,
  labLink,
  maxModelsFor,
  resyncUsd,
  takes,
  tierFor,
} from '../../src/lib/director';
import { TOOLS } from '../../src/data/appTools';
import { CATALOG } from '../../src/data/catalog.gen';
import type { CatalogModel } from '../../src/lib/catalog';
import { assertSentence } from '../helpers';

const model = (id: string): CatalogModel => {
  const found = CATALOG.models.find((entry) => entry.id === id);
  assert.ok(found, `${id} is not in the catalog`);
  return found;
};

const near = (actual: number, expected: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) < 1e-9, message ?? `${actual} is not ${expected}`);

const AVATAR = model(RESYNC_MODEL);
const ELEVEN = 'elevenlabs/eleven-v4';

/* ── which models re-sync ──────────────────────────────────────────────── */

test('a re-sync takes the lip-sync models, one at a time', () => {
  assert.equal(RESYNC_MODEL, 'heygen/avatar-iv');
  assert.equal(takes('resync', AVATAR), true);
  assert.equal(takes('resync', model('bytedance/seedance-2.0-mini')), false);
  const tagged = CATALOG.models.filter((entry) => takes('resync', entry)).map((entry) => entry.id);
  assert.deepEqual(tagged, CATALOG.models.filter((entry) => takes('lipsync', entry)).map((entry) => entry.id));
  assert.equal(maxModelsFor('resync'), 1);
});

test('a re-sync is as long as its audio, so a long one is not left out', () => {
  assert.equal(eligible(AVATAR, { kind: 'resync', seconds: 90 }), null);
  assert.equal(eligible(AVATAR, { kind: 'resync', seconds: 120, characters: 1800, speechModel: ELEVEN }), null);
  const refused = eligible(model('bytedance/seedance-2.0-mini'), { kind: 'resync' });
  assert.equal(refused, 'Does not lip-sync to a recording.');
  assertSentence(refused, 'resync refusal');
});

test('a re-sync runs at the model’s default tier', () => {
  assert.equal(tierFor(AVATAR, { kind: 'resync' }), '720p');
});

/* ── quotes ────────────────────────────────────────────────────────────── */

test('re-syncing to a recording is the lip-sync rate on its seconds', () => {
  const run = estimateRun([AVATAR], { kind: 'resync', seconds: 8 });
  near(run.usd, 0.05 * 8);
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
  assert.equal(run.estimate, false);
  assert.equal(run.items[0].tier, '720p');
});

test('a script adds the speech model’s rate on its characters and makes the quote an estimate', () => {
  // 90 characters at $0.08 per 1,000, then six seconds of lip-sync: the Rust test's figures.
  const run = estimateRun([AVATAR], { kind: 'resync', seconds: 6, characters: 90, speechModel: ELEVEN });
  near(run.usd, (0.3 + 0.0072));
  assert.equal(run.estimate, true);
});

test('a lip-sync of a portrait with a script is priced the same way', () => {
  const lipsync = estimateRun([AVATAR], { kind: 'lipsync', seconds: 6, characters: 90, speechModel: ELEVEN });
  const resync = estimateRun([AVATAR], { kind: 'resync', seconds: 6, characters: 90, speechModel: ELEVEN });
  near(lipsync.usd, resync.usd);
  assert.equal(lipsync.estimate, true);
  assert.equal(estimateRun([AVATAR], { kind: 'lipsync', seconds: 6 }).estimate, false, 'a recording is known');
});

test('a speech model the catalog does not have adds nothing', () => {
  const run = estimateRun([AVATAR], { kind: 'resync', seconds: 6, characters: 90, speechModel: 'nobody/none' });
  near(run.usd, 0.3);
  assert.equal(run.estimate, false);
});

test('the re-sync model costs $0.05 a second at the provider', () => {
  near(resyncUsd(8), 0.4);
  near(resyncUsd(1), 0.05);
});

test('a dub with lips adds the re-sync model on the source to every language', () => {
  const voice = model('heygen/heygen-voice-1');
  const plain = estimateRun([voice], { kind: 'dub', seconds: 8, languages: ['es-ES', 'de'] });
  const lips = estimateRun([voice], { kind: 'dub', seconds: 8, languages: ['es-ES', 'de'], resyncLips: true });
  assert.equal(lips.items.length, 2);
  for (const [index, item] of lips.items.entries()) {
    near(item.usd - plain.items[index].usd, resyncUsd(8), item.language);
    assert.equal(item.estimate, true);
  }
  const off = estimateRun([voice], { kind: 'dub', seconds: 8, languages: ['es-ES'], resyncLips: false });
  near(off.usd, plain.items[0].usd);
});

/* ── links ─────────────────────────────────────────────────────────────── */

test('a Lab link opens re-sync and the product avatar, and nothing near them', () => {
  assert.ok(RUN_KINDS.includes('resync'));
  assert.ok(!(RUN_KINDS as readonly string[]).includes('product'), 'the product avatar chains runs of other kinds');
  assert.deepEqual(LAB_TOOLS.slice(-2), ['influencer', 'product']);
  assert.equal(labLink('?mode=resync').mode, 'resync');
  assert.equal(labLink('?mode=product&workspace=w1').mode, 'product');
  assert.equal(labLink('?mode=re-sync').mode, null);
  assert.equal(labLink('?mode=products').mode, null);
});

test('the re-sync and product avatar cards open their modes', () => {
  for (const id of ['resync', 'product'] as const) {
    const tool = TOOLS.find((entry) => entry.id === id);
    assert.ok(tool, `${id} has a card`);
    assert.equal(tool.mode, id);
    assert.equal(labLink(tool.href.slice(tool.href.indexOf('?'))).mode, id);
  }
});
