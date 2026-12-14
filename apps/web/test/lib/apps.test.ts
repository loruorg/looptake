/**
 * The Apps screen reads presets from the server and sends a run back: a preset the screen cannot
 * show is dropped, and a run sends each input once, trimmed, with choices at their defaults.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { APPS_PATHS, missingInputs, needsConsent, runBody, searchApps, toAppView, toAppViews } from '../../src/lib/apps';

const RAW = {
  id: 'headshot',
  kind: 'app',
  name: 'Headshot',
  summary: 'A studio headshot from any selfie',
  category: 'photo',
  output: 'image',
  inputs: [
    { key: 'photo', kind: 'image', label: 'Selfie', optional: false },
    { key: 'backdrop', kind: 'choice', label: 'Backdrop', options: [{ value: 'grey', label: 'Grey' }, { value: 'beige', label: 'Beige' }] },
    { key: 'note', kind: 'text', label: 'Note', optional: true, placeholder: 'calm' },
  ],
  trending: true,
  tags: ['linkedin'],
  preview: { preview: 'https://cdn.looptake.com/a-360.mp4', poster: 'https://cdn.looptake.com/a.jpg', video: null },
  available: true,
  needs: null,
  steps: [{ number: 1, tool: 'image', title: 'Picture', from: [], model: 'google/gemini-3-pro-image' }],
  estimateUsd: 0.18,
};

test('a preset from the server is read with its inputs, steps and price', () => {
  const view = toAppView(RAW);
  assert.ok(view);
  assert.equal(view.inputs.length, 3);
  assert.equal(view.inputs[1].options?.length, 2);
  assert.equal(view.steps[0].model, 'google/gemini-3-pro-image');
  assert.equal(view.estimateUsd, 0.18);
  assert.equal(view.preview?.video, null);
});

test('a preset with an input the screen cannot read is dropped', () => {
  assert.equal(toAppView({ ...RAW, inputs: [{ key: 'x', kind: 'hologram', label: 'X' }] }), null);
  assert.equal(toAppView({ ...RAW, kind: 'move' }), null);
  assert.deepEqual(toAppViews([RAW, { id: '' }, null]).map((view) => view.id), ['headshot']);
});

test('a run sends trimmed values, leaves empty ones out and defaults the choices', () => {
  const view = toAppView(RAW);
  assert.ok(view);
  assert.deepEqual(runBody(view, { photo: ' https://x.test/a.jpg ', note: '  ' }, { draft: true }), {
    inputs: { photo: 'https://x.test/a.jpg', backdrop: 'grey' },
    draft: true,
  });
  assert.deepEqual(missingInputs(view, {}).map((input) => input.key), ['photo']);
  assert.equal(needsConsent(view), false);
  assert.equal(needsConsent({ ...view, steps: [{ ...view.steps[0], tool: 'faceswap' }] }), true);
});

test('search matches every word in the name, summary or tags', () => {
  const view = toAppView(RAW);
  assert.ok(view);
  assert.equal(searchApps([view], 'studio LINKEDIN').length, 1);
  assert.equal(searchApps([view], 'studio cat').length, 0);
  assert.equal(searchApps([view], '').length, 1);
  assert.equal(APPS_PATHS.run('melt'), '/api/v1/apps/melt/runs');
});
