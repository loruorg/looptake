/**
 * The preset libraries are data the site publishes and the server runs, so every entry is checked
 * here: the fields a page and a picker need, unique ids and slugs, real catalog models, slots that
 * name declared inputs, and Director text in the order the server writes it.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { APPS } from '../../src/data/apps';
import { CAMERA_MOVES } from '../../src/data/cameraMoves';
import { APERTURES, CAMERA_BODIES, ERAS, GENRES, LENSES, LIGHTS, PACINGS, SPEED_RAMPS } from '../../src/data/cinema';
import { CATALOG } from '../../src/data/catalog.gen';
import { EFFECTS } from '../../src/data/effects';
import { GRADES } from '../../src/data/grades';
import type { PresetInput, PresetSeo, PresetStep, PreviewMedia } from '../../src/data/presets';
import { fillSlots, sentences } from '../../src/lib/director';
import {
  CAMERA_CONTROLS,
  DIRECTOR_CONTROLS,
  MAX_MOVES,
  RUNNABLES,
  direct,
  effectPrefill,
  movesOf,
  runnable,
  settingSlots,
  stepsOf,
  withDirection,
} from '../../src/lib/presets';

const KEBAB = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const CAMEL = /^[a-z][a-zA-Z0-9]*$/;
const HEX = /^#[0-9a-f]{6}$/;
const CDN = 'https://cdn.looptake.com/media/';
const RUN_KINDS = new Set([
  'image',
  'video',
  'edit',
  'upscale',
  'avatar',
  'speech',
  'voice',
  'music',
  'dub',
  'lipsync',
  'caption',
  'remix',
  'faceswap',
  'resync',
  'trim',
  'reframe',
  'sound',
  'speed',
  'grade',
  'join',
  'cutout',
  'relight',
  'expand',
]);
/** The camera moves the Lab shipped before v2. Recipes, showcase clips and old plans name them. */
const LEGACY_MOVES = [
  'handheld-drift',
  'crash-zoom',
  'whip-pan',
  'walk-back',
  'frame-block',
  'exposure-shift',
  'focus-hunt',
  'peek',
  'orbit',
  'push-in',
];
/** Slots the server fills from a product page before an app with `prepare: 'page'` runs. */
const PAGE_SLOTS = ['pageTitle', 'pageSummary', 'pageImage'];
const MEDIA_KINDS = new Set(['image', 'video', 'audio', 'character', 'product', 'location']);

function model(id: string) {
  return CATALOG.models.find((entry) => entry.id === id);
}

function unique(label: string, values: readonly string[]) {
  const seen = new Set<string>();
  for (const value of values) {
    assert.ok(!seen.has(value), `${label}: ${value} twice`);
    seen.add(value);
  }
}

function checkSeo(id: string, seo: PresetSeo) {
  assert.ok(seo.title.length > 10 && seo.title.length <= 60, `${id}: title is ${seo.title.length} characters`);
  assert.ok(
    seo.description.length >= 110 && seo.description.length <= 165,
    `${id}: description is ${seo.description.length} characters`,
  );
  assert.ok(seo.steps.length >= 3 && seo.steps.length <= 5, `${id}: ${seo.steps.length} steps`);
  assert.ok(seo.faq.length >= 2 && seo.faq.length <= 4, `${id}: ${seo.faq.length} questions`);
  for (const entry of seo.faq) assert.ok(entry.q.endsWith('?') && entry.a.length > 0, `${id}: ${entry.q}`);
  assert.ok(!/OpenMontage|credits?\b/i.test(JSON.stringify(seo)), `${id}: names a credit or another project`);
}

function checkPreview(id: string, preview: PreviewMedia | undefined) {
  if (preview === undefined) return;
  for (const url of [preview.preview, preview.poster, preview.video].filter((url) => url !== undefined)) {
    assert.ok(url.startsWith(CDN), `${id}: ${url} is not on the CDN`);
  }
  assert.ok(model(preview.model), `${id}: preview model ${preview.model} is not in the catalog`);
}

function checkInputs(id: string, inputs: readonly PresetInput[]) {
  unique(
    `${id} inputs`,
    inputs.map((input) => input.key),
  );
  for (const input of inputs) {
    assert.match(input.key, CAMEL, `${id}: input ${input.key}`);
    assert.ok(input.label.trim() !== '', `${id}: ${input.key} has no label`);
    if (input.kind === 'choice') assert.ok((input.options ?? []).length >= 2, `${id}: ${input.key} has no options`);
    else assert.equal(input.options, undefined, `${id}: ${input.key} has options but is not a choice`);
    if (input.optional && (input.kind === 'text' || input.kind === 'url')) {
      assert.ok((input.placeholder ?? '').trim() !== '', `${id}: optional ${input.key} needs a placeholder`);
    }
  }
  assert.ok(inputs.filter((input) => input.kind === 'video').length <= 1, `${id}: more than one clip input`);
}

function checkSteps(id: string, steps: readonly PresetStep[], inputs: readonly PresetInput[], page: boolean) {
  assert.ok(steps.length >= 1 && steps.length <= 8, `${id}: ${steps.length} steps`);
  const keys = new Set([...inputs.map((input) => input.key), ...(page ? PAGE_SLOTS : [])]);
  const used = new Set<string>();
  steps.forEach((step, index) => {
    const at = `${id} step ${index + 1}`;
    assert.ok(RUN_KINDS.has(step.tool), `${at}: ${step.tool} is not a Lab kind`);
    for (const from of step.from ?? []) assert.ok(from >= 1 && from <= index, `${at}: from ${from}`);
    for (const modelId of step.models ?? []) assert.ok(model(modelId), `${at}: ${modelId} is not in the catalog`);
    for (const slot of settingSlots(step)) {
      assert.ok(keys.has(slot), `${at}: {${slot}} names no input`);
      used.add(slot);
    }
    const choices = step.director;
    if (choices) {
      for (const move of choices.moves ?? []) assert.ok(movesOf([move]).length === 1, `${at}: move ${move}`);
      for (const control of DIRECTOR_CONTROLS) {
        const value: string | undefined = choices[control.key];
        if (value !== undefined)
          assert.ok(
            control.options.some((option) => option.id === value),
            `${at}: ${control.key} ${value}`,
          );
      }
    }
    const prompt = step.settings.prompt;
    if (prompt !== undefined) {
      const values = Object.fromEntries([...keys].map((key) => [key, `value of ${key}`]));
      assert.doesNotMatch(fillSlots(prompt, values), /[{}]/, `${at}: the prompt keeps a brace`);
    }
  });
  // A page app reads its link before the steps.
  if (page) for (const input of inputs) if (input.kind === 'url') used.add(input.key);
  for (const input of inputs) {
    if (MEDIA_KINDS.has(input.kind) || input.kind === 'url') assert.ok(used.has(input.key), `${id}: ${input.key} is never used`);
  }
}

test('there are more than 50 camera moves, each with what a chip, a model and a page need', () => {
  assert.ok(CAMERA_MOVES.length >= 50, `${CAMERA_MOVES.length} moves`);
  for (const move of CAMERA_MOVES) {
    assert.match(move.id, KEBAB);
    assert.match(move.slug, KEBAB);
    assert.ok(move.name && move.summary && move.prompt, move.id);
    assert.ok(move.prompt === move.prompt.trim() && !move.prompt.endsWith('.'), `${move.id}: prompt ends with a full stop`);
    assert.ok(move.models.length >= 1, `${move.id}: no models`);
    for (const id of move.models) assert.equal(model(id)?.kind, 'video', `${move.id}: ${id}`);
    assert.ok(move.seconds >= 3 && move.seconds <= 15, `${move.id}: ${move.seconds} s`);
    checkSeo(move.id, move.seo);
    checkPreview(move.id, move.preview);
  }
  unique(
    'move slugs',
    CAMERA_MOVES.map((move) => move.slug),
  );
});

test('the moves the Lab shipped before keep their ids', () => {
  for (const id of LEGACY_MOVES) assert.ok(movesOf([id]).length === 1, id);
});

test('every Director control has its options, and grades have swatches', () => {
  const floors: [string, readonly { id: string; name: string; summary: string; prompt: string }[], number][] = [
    ['bodies', CAMERA_BODIES, 9],
    ['lenses', LENSES, 6],
    ['apertures', APERTURES, 3],
    ['genres', GENRES, 9],
    ['eras', ERAS, 11],
    ['lights', LIGHTS, 9],
    ['pacings', PACINGS, 4],
    ['ramps', SPEED_RAMPS, 7],
    ['grades', GRADES, 40],
  ];
  for (const [label, options, floor] of floors) {
    assert.ok(options.length >= floor, `${label}: ${options.length}`);
    unique(
      label,
      options.map((option) => option.id),
    );
    for (const option of options) {
      assert.match(option.id, KEBAB, `${label}: ${option.id}`);
      assert.ok(option.name && option.summary && option.prompt, `${label}: ${option.id}`);
    }
  }
  for (const grade of GRADES) for (const hex of grade.palette) assert.match(hex, HEX, grade.id);
});

test('there are more than 40 effects and 40 apps, with ids unique across every preset', () => {
  assert.ok(EFFECTS.length >= 40, `${EFFECTS.length} effects`);
  assert.ok(APPS.length >= 40, `${APPS.length} apps`);
  unique('preset ids', [...CAMERA_MOVES.map((move) => move.id), ...RUNNABLES.map((entry) => entry.preset.id)]);
  unique(
    'effect slugs',
    EFFECTS.map((effect) => effect.slug),
  );
  unique(
    'app slugs',
    APPS.map((app) => app.slug),
  );
});

test('every effect and app has its fields, and every slot names one of its inputs', () => {
  for (const entry of RUNNABLES) {
    const preset = entry.preset;
    assert.match(preset.id, KEBAB);
    assert.match(preset.slug, KEBAB);
    assert.ok(preset.name && preset.summary, preset.id);
    assert.ok(preset.tags.length >= 1, `${preset.id}: no tags`);
    checkInputs(preset.id, preset.inputs);
    checkSteps(preset.id, stepsOf(entry), preset.inputs, entry.kind === 'app' && entry.preset.prepare === 'page');
    checkSeo(preset.id, preset.seo);
    checkPreview(preset.id, preset.preview);
  }
});

test('an effect is one step that makes what it says', () => {
  for (const effect of EFFECTS) {
    const made = ['image', 'cutout', 'relight', 'expand'].includes(effect.step.tool) ? 'image' : 'video';
    assert.equal(effect.output, made, effect.id);
  }
});

test('runnable finds apps and effects by id, and nothing else', () => {
  assert.equal(runnable(APPS[0].id)?.kind, 'app');
  assert.equal(runnable(EFFECTS[0].id)?.kind, 'effect');
  assert.equal(runnable(CAMERA_MOVES[0].id), null);
  assert.equal(stepsOf({ kind: 'effect', preset: EFFECTS[0] }).length, 1);
});

test('settingSlots reads slots in strings and lists, each once', () => {
  const step: PresetStep = {
    tool: 'video',
    settings: {
      prompt: '{a} then {b} then {a}',
      references: ['{c}', 'https://x/y.png'],
      firstFrame: '{b}',
    },
  };
  assert.deepEqual(settingSlots(step), ['a', 'b', 'c']);
});

test('direct writes the Look in a fixed order, one sentence each', () => {
  const choices = {
    genre: GENRES[0]?.id,
    body: CAMERA_BODIES[0].id,
    grade: GRADES[0].id,
  };
  const { look, camera } = direct(choices);
  assert.equal(look, sentences([GENRES[0]?.prompt ?? '', CAMERA_BODIES[0].prompt, GRADES[0].prompt]));
  assert.deepEqual(camera, []);
});

test('direct puts the moves first in the Camera, then the ramp and the pacing', () => {
  const moves = CAMERA_MOVES.slice(0, MAX_MOVES + 1).map((move) => move.id);
  const ramp = SPEED_RAMPS[0];
  const pacing = PACINGS[0];
  const { look, camera } = direct({
    moves,
    ramp: ramp?.id,
    pacing: pacing?.id,
  });
  assert.equal(look, '');
  assert.deepEqual(camera, [
    ...CAMERA_MOVES.slice(0, MAX_MOVES).map((move) => move.prompt),
    ...[ramp?.prompt, pacing?.prompt].filter((part) => part !== undefined),
  ]);
});

test('direct ignores ids it does not know and writes nothing for no choices', () => {
  assert.deepEqual([...CAMERA_CONTROLS], ['ramp', 'pacing']);
  assert.deepEqual(direct({}), { look: '', camera: [] });
  assert.deepEqual(direct({ moves: ['no-such-move'], body: 'no-such-body' }), {
    look: '',
    camera: [],
  });
});

test('withDirection writes the style after the Look and the camera after the moves', () => {
  const move = CAMERA_MOVES[0];
  const { look, camera } = withDirection({ prompt: 'Shot on 35mm.' }, [move], { lens: LENSES[0].id, ramp: SPEED_RAMPS[0].id });
  assert.equal(look?.prompt, `Shot on 35mm. ${sentences([LENSES[0].prompt])}`);
  assert.deepEqual(camera, [{ prompt: move.prompt }, { prompt: SPEED_RAMPS[0].prompt }]);
  assert.deepEqual(withDirection(null, [], {}), { look: null, camera: [] });
});

test('an effect opens in the Lab with its prompt, a catalog model and its settings', () => {
  const effect = EFFECTS.find((entry) => entry.id === 'melt');
  assert.ok(effect);
  const prefill = effectPrefill(effect);
  assert.equal(prefill.kind, 'video');
  assert.equal(prefill.promptMode, 'raw');
  assert.doesNotMatch(prefill.raw ?? '', /[{}]/);
  assert.match(prefill.raw ?? '', /the person/);
  assert.equal(prefill.models.length, 1);
  assert.equal(prefill.seconds, effect.step.settings.seconds);
});
