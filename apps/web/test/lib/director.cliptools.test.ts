/**
 * The clip and image tools as run kinds: which models they take, what they cost before Run, and
 * the Lab links that open them. The clip tools take no model and cost nothing; the image tools are
 * priced as one image on an image model that takes a reference.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import {
  CLIP_TOOL_KINDS,
  CLIP_TOOL_MODEL,
  IMAGE_TOOL_KINDS,
  RUN_KINDS,
  editsPictures,
  eligible,
  estimateRun,
  isClipTool,
  isImageTool,
  labLink,
  maxModelsFor,
  takes,
} from '../../src/lib/director';
import { IMAGE_EDIT_MODEL } from '../../src/lib/clipTools';
import { toRun } from '../../src/lib/lab';
import { CATALOG } from '../../src/data/catalog.gen';
import { assertSentence } from '../helpers';

const rust = (path: string) => readFileSync(new URL(`../../../../${path}`, import.meta.url), 'utf8');
const CORE = rust('crates/core/src/clip_tools.rs');

function model(id: string) {
  const found = CATALOG.models.find((entry) => entry.id === id);
  assert.ok(found, id);
  return found;
}

test('the nine kinds are run kinds, Lab links and readable runs', () => {
  assert.deepEqual(CLIP_TOOL_KINDS, ['trim', 'reframe', 'sound', 'speed', 'grade', 'join']);
  assert.deepEqual(IMAGE_TOOL_KINDS, ['cutout', 'relight', 'expand']);
  for (const kind of [...CLIP_TOOL_KINDS, ...IMAGE_TOOL_KINDS]) {
    assert.ok(RUN_KINDS.includes(kind), kind);
    assert.equal(labLink(`?mode=${kind}`).mode, kind);
    assert.equal(toRun({ id: 'r', kind })?.kind, kind);
    assert.match(CORE + rust('crates/db/migrations/0108_lab_clip_tools.sql'), new RegExp(`'${kind}'`));
  }
  assert.ok(isClipTool('join') && !isClipTool('cutout') && !isClipTool(null));
  assert.ok(isImageTool('expand') && !isImageTool('trim') && !isImageTool('influencer'));
});

test('a clip tool takes no model and costs nothing', () => {
  const nano = model(IMAGE_EDIT_MODEL);
  for (const kind of CLIP_TOOL_KINDS) {
    assert.equal(takes(kind, nano), false);
    assert.equal(maxModelsFor(kind), 0);
    const estimate = estimateRun([nano], { kind });
    assert.deepEqual(estimate, {
      usd: 0,
      reserveUsd: 0,
      estimate: false,
      items: [{ model: CLIP_TOOL_MODEL, tier: '*', usd: 0, estimate: false }],
    });
  }
});

test('an image tool takes image models with a reference and is priced as one image', () => {
  const nano = model(IMAGE_EDIT_MODEL);
  assert.ok(editsPictures(nano));
  assert.equal(editsPictures(model('recraft/recraft-v4.1-flash')), false, 'takes no reference');
  for (const kind of IMAGE_TOOL_KINDS) {
    assert.equal(takes(kind, nano), true);
    assert.equal(takes(kind, model('bytedance/seedance-2.5')), false);
    assert.equal(maxModelsFor(kind), 6);
    const one = estimateRun([nano], { kind });
    assert.deepEqual(one, estimateRun([nano], { kind: 'image', count: 1 }));
  }
  assertSentence(eligible(model('recraft/recraft-v4.1-flash'), { kind: 'cutout' }), 'no picture');
  assert.equal(eligible(nano, { kind: 'expand', aspectRatio: '16:9' }), null);
  assertSentence(eligible(model('openai/gpt-5-image-mini'), { kind: 'expand', aspectRatio: '16:9' }), 'no 16:9 frame');
});

