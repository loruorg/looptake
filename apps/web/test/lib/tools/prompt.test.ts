/** The video prompt builder: what each pick adds, and what a random pick covers. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { surprise, videoPrompt, type PromptControl } from '../../../src/lib/tools/prompt';

const CONTROLS: readonly PromptControl[] = [
  { key: 'move', label: 'Move', part: 'camera', options: [{ id: 'orbit', name: 'Orbit', text: 'a slow orbit around the subject' }] },
  { key: 'pacing', label: 'Pacing', part: 'camera', options: [{ id: 'fast', name: 'Fast', text: 'Quick cuts.' }] },
  { key: 'lens', label: 'Lens', part: 'look', options: [{ id: '35', name: '35 mm', text: 'Shot on a 35mm lens.' }] },
];

test('the prompt holds the subject, then the camera, then the look', () => {
  assert.equal(
    videoPrompt('a pug on a scooter', CONTROLS, { lens: '35', move: 'orbit', pacing: 'fast' }),
    'A pug on a scooter.\n\nCamera: A slow orbit around the subject. Quick cuts.\n\nLook: Shot on a 35mm lens.',
  );
});

test('a control with no pick, or an unknown one, adds nothing', () => {
  assert.equal(videoPrompt('A pug!', CONTROLS, { move: 'nope' }), 'A pug!');
  assert.equal(videoPrompt('  ', CONTROLS, {}), '');
  assert.equal(videoPrompt('', CONTROLS, { lens: '35' }), 'Look: Shot on a 35mm lens.');
});

test('a surprise always picks the first control and the asked number of others', () => {
  const picks = surprise(CONTROLS, 1, () => 0);
  assert.deepEqual(picks, { move: 'orbit', pacing: 'fast' });
  assert.deepEqual(Object.keys(surprise(CONTROLS, 9, () => 0.99)).sort(), ['lens', 'move', 'pacing']);
  assert.deepEqual(surprise([], 2), {});
});
