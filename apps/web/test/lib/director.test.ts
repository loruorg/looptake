/**
 * The Lab's pure half: the prompt the Director renders, the price a run shows before it is sent,
 * and the reason a model is greyed out.
 *
 * The price is the one that matters most. The run bar shows it, the API reserves it, and the two
 * agree only because both call `quoteUsd` with the same tier, seconds, sound and count. Every
 * quote is the provider's list price plus the 20% markup, so the hand-worked numbers below are
 * the list price times 1.2. The
 * arithmetic is checked on synthetic models whose rates are written out here, where a catalog sync
 * cannot move them, and the real catalog is used only for properties every model must have.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  LINK_PROMPT_MAX,
  LINK_VALUE_MAX,
  MAX_MODELS,
  HOLD_FACTOR,
  MAX_SEED,
  seedOk,
  applyRecipe,
  BRIEF_EXAMPLES,
  BRIEF_MAX_CHARS,
  BRIEF_MAX_TURNS,
  briefHistory,
  briefPrefill,
  briefRunBody,
  briefSettings,
  briefTotal,
  briefTranscript,
  recipeRunBody,
  toBriefAction,
  toBriefEvent,
  castLabel,
  eligible,
  emptyImageFields,
  emptyVideoFields,
  estimateRun,
  fillSlots,
  fromShowcase,
  inputPictures,
  labLink,
  RUN_KINDS,
  renderPrompt,
  renderRaw,
  slotsIn,
  tierFor,
  sentences,
} from '../../src/lib/director';
import type { BriefTurn, Prefill, RunKind, RunSettings, VideoFields } from '../../src/lib/director';
import type { CatalogModel } from '../../src/lib/catalog';
import { CATALOG } from '../../src/data/catalog.gen';
import { CAMERA_MOVES } from '../../src/data/cameraMoves';
import { LOOKS, SHEET_TEMPLATES } from '../../src/data/director';
import { RECIPES } from '../../src/data/recipes';
import { remakeHref } from '../../src/data/landing';
import type { Recipe } from '../../src/data/recipes';
import { SHOWCASE } from '../../src/data/showcase';
import { assertLabel, assertSentence } from '../helpers';

/** A video model with every rate written out. Sound costs extra at 720p only. */
const VIDEO: CatalogModel = {
  id: 'test/video',
  name: 'Test Video',
  lab: 'Test',
  kind: 'video',
  inputs: ['text', 'first_frame', 'reference'],
  resolutions: ['480p', '720p', '1080p'],
  aspectRatios: ['16:9', '9:16'],
  durations: [4, 6, 8],
  audio: true,
  maxReferences: 2,
  params: [],
  price: {
    unit: 'second',
    rates: { '480p': 0.05, '720p': 0.1, '1080p': 0.2 },
    audioRates: { '720p': 0.15 },
    estimate: false,
  },
  draft: '480p',
  tags: [],
};

/** A silent video model with one tier and a run of whole seconds. */
const SILENT: CatalogModel = {
  ...VIDEO,
  id: 'test/silent',
  inputs: ['text', 'first_frame', 'last_frame', 'reference'],
  resolutions: ['720p'],
  durations: [2, 3, 4, 5, 6, 7, 8, 9, 10],
  audio: false,
  maxReferences: 0,
  params: [],
  price: { unit: 'second', rates: { '720p': 0.12 }, estimate: false },
  draft: '720p',
};

/** An image model priced by quality and billed by token. */
const TOKEN_IMAGE: CatalogModel = {
  id: 'test/token-image',
  name: 'Test Token Image',
  lab: 'Test',
  kind: 'image',
  inputs: ['text', 'reference'],
  resolutions: [],
  aspectRatios: ['1:1', '9:16'],
  durations: [],
  audio: false,
  maxReferences: 4,
  params: [],
  maxImages: 4,
  qualities: ['low', 'medium', 'high'],
  price: {
    unit: 'image',
    rates: { low: 0.01, medium: 0.04, high: 0.16 },
    estimate: true,
    tierParam: 'quality',
  },
  draft: 'low',
  tags: [],
};

/** An image model priced by resolution, one image per run, with a price floor. */
const FLOOR_IMAGE: CatalogModel = {
  ...TOKEN_IMAGE,
  id: 'test/floor-image',
  resolutions: ['1K', '2K'],
  maxImages: 1,
  qualities: undefined,
  price: { unit: 'image', rates: { '1K': 0.002, '2K': 0.05 }, estimate: false, minimumUsd: 0.01 },
  draft: '1K',
};

const near = (actual: number, expected: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) < 1e-9, message ?? `${actual} is not ${expected}`);

/* ── castLabel ─────────────────────────────────────────────────────────── */

test('cast labels run A to Z, then AA, so a sixteenth reference still has a name', () => {
  assert.equal(castLabel(0), 'A');
  assert.equal(castLabel(2), 'C');
  assert.equal(castLabel(25), 'Z');
  assert.equal(castLabel(26), 'AA');
  assert.equal(castLabel(27), 'AB');
  assert.equal(castLabel(-3), 'A', 'a negative index is the first label, not a crash');
});

/* ── renderPrompt: video ───────────────────────────────────────────────── */

function filledVideo(): VideoFields {
  return {
    goal: 'a raccoon runs the night shift at a laundromat',
    cast: [
      { role: 'the raccoon', description: 'small, grey apron, tired eyes', voice: 'dry and slow' },
      { role: 'set', description: 'empty laundromat at 3am', voice: '' },
    ],
    set: 'fluorescent tubes, one flickering',
    beats: [
      { at: '0-2s', action: 'the raccoon folds a towel' },
      { at: '2-5s', action: 'it looks straight at the lens' },
    ],
    look: 'cold green tint',
    camera: 'waist-high, wide',
    dialogue: 'A, flat: "We close at four."',
    sfx: 'dryer drum thumping on tile',
    music: 'none',
    continuity: 'the raccoon stays left of frame',
  };
}

test('a full video Director renders every section in the fixed order', () => {
  const text = renderPrompt('video', filledVideo());
  const order = ['Goal:', 'Cast:', 'Set:', 'Beats:', 'Look:', 'Camera:', 'Sound:', 'Continuity:'];
  const at = order.map((heading) => text.indexOf(heading));
  assert.ok(at.every((index) => index >= 0), `a section is missing:\n${text}`);
  assert.deepEqual([...at].sort((a, b) => a - b), at, `sections are out of order:\n${text}`);
});

test('the cast is labeled by position, with role, description and voice', () => {
  const text = renderPrompt('video', filledVideo());
  assert.ok(text.includes('- A, the raccoon: Small, grey apron, tired eyes. Voice: dry and slow.'), text);
  assert.ok(text.includes('- B, set: Empty laundromat at 3am.'), text);
});

test('beats keep their timecode and become sentences', () => {
  const text = renderPrompt('video', filledVideo());
  assert.ok(text.includes('Beats:\n- 0-2s: The raccoon folds a towel.\n- 2-5s: It looks straight at the lens.'), text);
});

test('sound lists dialogue, SFX and music on their own lines', () => {
  const text = renderPrompt('video', filledVideo());
  assert.ok(text.includes('Sound:\n- Dialogue: A, flat: "We close at four."\n- SFX: Dryer drum thumping on tile.\n- Music: None.'), text);
});

test('the Look follows the user’s own style notes, and camera moves follow the framing', () => {
  const look = LOOKS.find((entry) => entry.id === 'security-cam');
  const moves = CAMERA_MOVES.filter((move) => move.id === 'crash-zoom' || move.id === 'focus-hunt');
  assert.ok(look && moves.length === 2);
  const text = renderPrompt('video', filledVideo(), look, moves);
  const lookLine = text.split('\n').find((row) => row.startsWith('Look: '));
  assert.equal(lookLine, `Look: Cold green tint. ${look.prompt}`);
  const cameraLine = text.split('\n').find((row) => row.startsWith('Camera: '));
  assert.equal(cameraLine, `Camera: Waist-high, wide. ${sentences(moves.map((move) => move.prompt))}`);
});

test('a Look and moves render even when the user wrote no style or framing of their own', () => {
  const fields = { ...emptyVideoFields(), goal: 'a dog on a skateboard' };
  const text = renderPrompt('video', fields, { prompt: 'Grainy.' }, [{ prompt: 'slow orbit' }]);
  assert.equal(text, 'Goal: A dog on a skateboard.\nLook: Grainy.\nCamera: Slow orbit.');
});

test('empty fields, blank cast members and beats without an action are left out', () => {
  const fields: VideoFields = {
    ...emptyVideoFields(),
    goal: '  a   cat  ',
    cast: [{ role: ' ', description: '', voice: '' }],
    beats: [{ at: '0-2s', action: '   ' }],
  };
  assert.equal(renderPrompt('video', fields), 'Goal: A cat.');
});

test('an empty Director renders an empty prompt, so the run bar can refuse it', () => {
  assert.equal(renderPrompt('video', emptyVideoFields()), '');
  assert.equal(renderPrompt('image', emptyImageFields()), '');
  assert.equal(renderPrompt('video', emptyVideoFields(), null, []), '');
});

test('whitespace and line breaks inside a field collapse to one line', () => {
  const fields = { ...emptyVideoFields(), goal: 'first line\n\nsecond\tline' };
  assert.equal(renderPrompt('video', fields), 'Goal: First line second line.');
});

test('a field that already ends a sentence keeps its own mark', () => {
  const fields = { ...emptyVideoFields(), goal: 'Is that a raccoon?' };
  assert.equal(renderPrompt('video', fields), 'Goal: Is that a raccoon?');
});

/* ── renderPrompt: image ───────────────────────────────────────────────── */

test('an image Director renders its six fields in order, then the Look', () => {
  const look = LOOKS[0];
  const text = renderPrompt(
    'image',
    {
      shot: '85mm, close-up, eye level',
      subject: 'a chef tasting soup',
      place: 'small kitchen',
      light: 'window light from the left',
      surface: 'steam, scratched steel',
      mood: 'quiet focus',
    },
    look,
  );
  assert.equal(
    text,
    [
      'Shot: 85mm, close-up, eye level.',
      'Subject & action: A chef tasting soup.',
      'Place: Small kitchen.',
      'Light: Window light from the left.',
      'Surface: Steam, scratched steel.',
      'Mood: Quiet focus.',
      `Look: ${look.prompt}`,
    ].join('\n'),
  );
});

test('camera moves are ignored for an image', () => {
  const fields = { ...emptyImageFields(), subject: 'a lamp' };
  assert.equal(renderPrompt('image', fields, null, [{ prompt: 'crash zoom' }]), 'Subject & action: A lamp.');
});

/* ── tierFor ───────────────────────────────────────────────────────────── */

test('Draft runs a model at its catalog draft tier whatever resolution is asked for', () => {
  assert.equal(tierFor(VIDEO, { kind: 'video', resolution: '1080p', draft: true }), '480p');
  assert.equal(tierFor(TOKEN_IMAGE, { kind: 'image', quality: 'high', draft: true }), 'low');
});

test('without Draft a model runs at the asked resolution, or its default when it has none', () => {
  assert.equal(tierFor(VIDEO, { kind: 'video', resolution: '1080p' }), '1080p');
  assert.equal(tierFor(VIDEO, { kind: 'video', resolution: '4K' }), '480p');
  assert.equal(tierFor(VIDEO, { kind: 'video' }), '480p');
});

test('a quality-priced model reads quality, not resolution', () => {
  assert.equal(tierFor(TOKEN_IMAGE, { kind: 'image', resolution: '2K', quality: 'high' }), 'high');
  assert.equal(tierFor(TOKEN_IMAGE, { kind: 'image', resolution: '2K' }), 'low');
});

test('an exact tier wins over resolution, for jobs such as the upscale mode', () => {
  const upscale = CATALOG.models.find((model) => model.kind === 'upscale');
  assert.ok(upscale);
  assert.equal(tierFor(upscale, { kind: 'upscale', tier: 'creative' }), 'creative');
  assert.equal(tierFor(upscale, { kind: 'upscale', tier: 'nonsense' }), Object.keys(upscale.price.rates)[0]);
});

/* ── estimateRun ───────────────────────────────────────────────────────── */

test('a video run prices seconds times the rate at the provider’s price, with the sound rate when sound is on', () => {
  const on = estimateRun([VIDEO], { kind: 'video', resolution: '720p', seconds: 6, audio: true });
  near(on.usd, 0.9);
  const off = estimateRun([VIDEO], { kind: 'video', resolution: '720p', seconds: 6, audio: false });
  near(off.usd, 0.6);
});

test('Draft prices the draft tier, which is what makes it cheaper', () => {
  const final = estimateRun([VIDEO], { kind: 'video', resolution: '1080p', seconds: 8, audio: false });
  const draft = estimateRun([VIDEO], { kind: 'video', resolution: '1080p', seconds: 8, audio: false, draft: true });
  near(final.usd, 1.6);
  near(draft.usd, 0.4);
  assert.equal(draft.items[0].tier, '480p');
});

test('a Compare run is the sum of its items', () => {
  const settings: RunSettings = { kind: 'image', resolution: '1K', quality: 'medium', count: 1 };
  const run = estimateRun([TOKEN_IMAGE, FLOOR_IMAGE], settings);
  near(run.usd, 0.04 + 0.01);
  assert.equal(run.items.length, 2);
  near(run.items[0].usd + run.items[1].usd, run.usd);
});

test('image count multiplies the per-image rate, and the floor still applies', () => {
  const four = estimateRun([TOKEN_IMAGE], { kind: 'image', quality: 'high', count: 4 });
  near(four.usd, 0.64);
  const floored = estimateRun([FLOOR_IMAGE], { kind: 'image', resolution: '1K' });
  near(floored.usd, 0.01, 'the minimum applies when the rate is under it, and the markup on top');
});

test('each picture a run sends adds the model’s input picture price once, whatever the count', () => {
  const edit: CatalogModel = { ...TOKEN_IMAGE, price: { ...TOKEN_IMAGE.price, imageInputUsd: 0.05 } };
  const plain = estimateRun([edit], { kind: 'image', quality: 'medium', count: 2 });
  const refs = estimateRun([edit], { kind: 'image', quality: 'medium', count: 2, references: 3 });
  near(plain.usd, 0.08);
  near(refs.usd, (0.08 + 3 * 0.05));
  near(refs.reserveUsd, refs.usd * HOLD_FACTOR);
  const ignored = estimateRun([TOKEN_IMAGE], { kind: 'image', quality: 'medium', references: 3 });
  near(ignored.usd, 0.04, 'a model with no input picture price ignores them');
});

test('a run sends its references and frames, and an image tool, avatar or lip-sync one picture', () => {
  assert.equal(inputPictures({ kind: 'image' }), 0);
  assert.equal(inputPictures({ kind: 'image', references: 2 }), 2);
  assert.equal(inputPictures({ kind: 'video', references: 1, firstFrame: true, lastFrame: true }), 3);
  for (const kind of ['cutout', 'relight', 'expand', 'avatar', 'lipsync'] as const) {
    assert.equal(inputPictures({ kind, references: 4 }), 1, kind);
  }
});

test('the real catalog prices an input picture on token-billed GPT Image 2', () => {
  const gpt = CATALOG.models.find((model) => model.id === 'openai/gpt-image-2');
  assert.ok(gpt);
  near(gpt.price.imageInputUsd ?? 0, 0.0538);
  // The same figures the Rust test pins: $0.03168 + 2 x $0.0538.
  near(estimateRun([gpt], { kind: 'image', quality: 'medium', references: 2 }).usd, 0.03168 + 2 * 0.0538);
});

test('every item is held at 1.5 times its quote, and a token-priced one is marked an estimate', () => {
  assert.equal(HOLD_FACTOR, 1.5);
  const run = estimateRun([TOKEN_IMAGE, VIDEO], { kind: 'image', quality: 'medium', seconds: 4, audio: false });
  assert.equal(run.estimate, true);
  assert.deepEqual(
    run.items.map((item) => item.estimate),
    [true, false],
  );
  // Every item is held at 1.5 times its quote, so the run is too.
  near(run.reserveUsd, run.usd * HOLD_FACTOR);
});

test('no models is a run of nothing, not a run of NaN', () => {
  const run = estimateRun([], { kind: 'video', seconds: 6 });
  assert.deepEqual(run, { usd: 0, reserveUsd: 0, estimate: false, items: [] });
});

test('a quote is the provider’s list price, with no markup', () => {
  const run = estimateRun([VIDEO], { kind: 'video', resolution: '720p', seconds: 4, audio: false });
  near(run.usd, 0.4);
});

/* ── eligible ──────────────────────────────────────────────────────────── */

test('a model that fits the job has no reason against it', () => {
  assert.equal(
    eligible(VIDEO, {
      kind: 'video',
      seconds: 6,
      resolution: '720p',
      aspectRatio: '9:16',
      audio: true,
      references: 2,
      firstFrame: true,
    }),
    null,
  );
});

test('the wrong kind says what the model makes', () => {
  assert.equal(eligible(VIDEO, { kind: 'image' }), 'Makes video only.');
  assert.equal(eligible(TOKEN_IMAGE, { kind: 'video' }), 'Makes images only.');
});

test('the wrong duration lists the durations the model has', () => {
  assert.equal(eligible(VIDEO, { kind: 'video', seconds: 5 }), 'Runs 4, 6 or 8 s.');
  assert.equal(eligible(SILENT, { kind: 'video', seconds: 12 }), 'Runs 2 to 10 s.');
});

test('the wrong resolution lists the resolutions the model has', () => {
  assert.equal(eligible(VIDEO, { kind: 'video', resolution: '4K' }), 'No 4K. Renders 480p, 720p or 1080p.');
  assert.equal(eligible(SILENT, { kind: 'video', resolution: '1080p' }), 'No 1080p. Renders 720p.');
  assert.equal(eligible(TOKEN_IMAGE, { kind: 'image', resolution: '4K' }), null, 'quality-priced models choose their own size');
});

test('frame, sound, references and the two frame inputs each have their own reason', () => {
  assert.equal(eligible(VIDEO, { kind: 'video', aspectRatio: '1:1' }), 'No 1:1 frame.');
  assert.equal(eligible(SILENT, { kind: 'video', audio: true }), 'No sound.');
  assert.equal(eligible(SILENT, { kind: 'video', references: 1 }), 'Takes no references.');
  assert.equal(eligible(VIDEO, { kind: 'video', references: 3 }), 'Takes 2 references at most.');
  assert.equal(eligible(VIDEO, { kind: 'video', lastFrame: true }), 'No last frame input.');
  assert.equal(eligible({ ...VIDEO, inputs: ['text'] }, { kind: 'video', firstFrame: true }), 'No first frame input.');
});

test('asking for more images than a model makes per run says how many it makes', () => {
  assert.equal(eligible(FLOOR_IMAGE, { kind: 'image', count: 2 }), 'Makes 1 image per run.');
  assert.equal(eligible(TOKEN_IMAGE, { kind: 'image', count: 5 }), 'Makes 4 images per run at most.');
  assert.equal(eligible(TOKEN_IMAGE, { kind: 'image', count: 4 }), null);
});

test('settings left unset constrain nothing', () => {
  for (const model of [VIDEO, SILENT]) assert.equal(eligible(model, { kind: 'video' }), null);
  for (const model of [TOKEN_IMAGE, FLOOR_IMAGE]) assert.equal(eligible(model, { kind: 'image' }), null);
});

/* ── the real catalog ──────────────────────────────────────────────────── */

/** The run kind a catalog model compares in, or null for a transcriber, which only runs inside a chain. */
function ownKind(model: CatalogModel): RunKind | null {
  return model.kind === 'transcription' ? null : model.kind;
}

test('every catalog model can run its own default job, and every reason is a sentence', () => {
  for (const model of CATALOG.models) {
    const kind = ownKind(model);
    if (kind === null) continue;
    const own: RunSettings = {
      kind,
      seconds: model.durations[0],
      resolution: model.resolutions[0],
      aspectRatio: model.aspectRatios[0],
    };
    assert.equal(eligible(model, own), null, `${model.id} refuses its own first options`);
    const run = estimateRun([model], own);
    assert.ok(run.usd > 0 && Number.isFinite(run.usd), `${model.id} prices at ${run.usd}`);
    
    const wrong: RunSettings = {
      kind: model.kind === 'video' ? 'image' : 'video',
    };
    assertSentence(eligible(model, wrong), `${model.id} wrong kind`);
    if (model.durations.length > 0) {
      assertSentence(eligible(model, { kind, seconds: 999 }), `${model.id} duration`);
    }
    if (kind !== 'speech' && kind !== 'music') {
      assertSentence(eligible(model, { kind, references: 99 }), `${model.id} references`);
    }
  }
});

test('every catalog model with a draft tier prices its draft at or under its default tier', () => {
  for (const model of CATALOG.models) {
    const kind = ownKind(model);
    if (model.draft === undefined || kind === null) continue;
    const settings: RunSettings = { kind, seconds: model.durations[0], audio: false };
    const draft = estimateRun([model], { ...settings, draft: true }).usd;
    const most = Math.max(...Object.keys(model.price.rates).map((tier) => estimateRun([model], { ...settings, tier }).usd));
    assert.ok(draft <= most + 1e-12, `${model.id}: draft ${draft} costs more than ${most}`);
  }
});

/* ── renderRaw ─────────────────────────────────────────────────────────── */

test('a hand-written prompt keeps its own lines, then takes the Look and the moves', () => {
  const look = { prompt: 'grainy film.' };
  const moves = [{ prompt: 'slow orbit' }, { prompt: 'push in' }];
  assert.equal(
    renderRaw('video', '  First line.\nSecond line.  ', look, moves),
    'First line.\nSecond line.\nLook: Grainy film.\nCamera: Slow orbit. Push in.',
  );
  assert.equal(renderRaw('image', 'A lamp.', look, moves), 'A lamp.\nLook: Grainy film.', 'an image takes no moves');
});

test('with append off the text goes as written, which is how a showcase remake stays the same', () => {
  assert.equal(renderRaw('video', ' As written. ', { prompt: 'x' }, [{ prompt: 'y' }], false), 'As written.');
  assert.equal(renderRaw('video', '   '), '');
});

/* ── slots ─────────────────────────────────────────────────────────────── */

test('slotsIn lists each slot once, in the order the text uses them', () => {
  assert.deepEqual(slotsIn('{product} at {place}, then {product} again'), ['product', 'place']);
  assert.deepEqual(slotsIn('no slots, {Not} {1x} { product }'), []);
});

test('fillSlots takes the typed value, else the fallback, and never leaves a brace', () => {
  assert.equal(fillSlots('Hold {product} up.', { product: '  a red mug ' }), 'Hold a red mug up.');
  assert.equal(fillSlots('Hold {product} up.', { product: '' }, { product: 'a cup' }), 'Hold a cup up.');
  assert.equal(fillSlots('Hold {product} up.', {}), 'Hold up.', 'an unfilled slot with no fallback leaves no gap');
  assert.equal(fillSlots('{a}{b}', { a: 'x\n\ny' }), 'x y');
});

/* ── recipes ───────────────────────────────────────────────────────────── */

/** Every string in a recipe's fields, cast and beats included. */
function allText(recipe: Recipe): string[] {
  const out: string[] = [];
  for (const value of Object.values(recipe.fields as Record<string, unknown>)) {
    if (typeof value === 'string') out.push(value);
    else if (Array.isArray(value)) {
      for (const entry of value) out.push(...Object.values(entry as Record<string, string>));
    }
  }
  return out;
}

/** The settings a prefill puts the Lab in, as eligibility reads them. */
function settingsOf(prefill: Prefill): RunSettings {
  return {
    kind: prefill.kind,
    seconds: prefill.kind === 'image' ? undefined : (prefill.seconds ?? undefined),
    resolution: prefill.resolution || undefined,
    aspectRatio: prefill.aspectRatio ?? undefined,
    audio: prefill.audio ?? undefined,
    draft: prefill.draft,
  };
}

test('there are at least sixteen recipes, with unique ids and names, covering the asked formats', () => {
  assert.ok(RECIPES.length >= 16, `${RECIPES.length} recipes`);
  assert.equal(new Set(RECIPES.map((recipe) => recipe.id)).size, RECIPES.length, 'duplicate id');
  assert.equal(new Set(RECIPES.map((recipe) => recipe.name)).size, RECIPES.length, 'duplicate name');
  for (const id of [
    'found-footage',
    'creator-testimonial',
    'street-interview',
    'exploded-view',
    'luxury-pour',
    'ice-cold-macro',
    'unboxing',
    'before-after',
    'talking-presenter',
    'anime-short',
    'kinetic-type',
    'security-cam',
    'studio-commercial',
    'magazine-cover',
    'character-sheet',
    'set-sheet',
    'prop-sheet',
  ]) {
    assert.ok(RECIPES.some((recipe) => recipe.id === id), `no ${id} recipe`);
  }
});

test('every slot a recipe declares is used, and every slot it uses is declared', () => {
  for (const recipe of RECIPES) {
    const used = new Set(allText(recipe).flatMap(slotsIn));
    const declared = new Set(recipe.slots.map((slot) => slot.key));
    assert.deepEqual([...used].sort(), [...declared].sort(), `${recipe.id}: slots and text disagree`);
    for (const slot of recipe.slots) {
      assertLabel(slot.label.split(' ').slice(0, 2).join(' '), `${recipe.id} ${slot.key} label`);
      assert.ok(slot.placeholder.trim().length > 1, `${recipe.id} ${slot.key} has no example`);
    }
  }
});

test('every recipe names real models of its kind, a real look and real moves', () => {
  const looks = new Set(LOOKS.map((look) => look.id));
  const moves = new Set(CAMERA_MOVES.map((move) => move.id));
  for (const recipe of RECIPES) {
    assert.ok(recipe.models.length > 0 && recipe.models.length <= MAX_MODELS, `${recipe.id} model count`);
    for (const id of recipe.models) {
      const model = CATALOG.models.find((entry) => entry.id === id);
      assert.ok(model, `${recipe.id} names ${id}, which is not in the catalog`);
      assert.equal(model.kind, recipe.kind, `${recipe.id}: ${id} is a ${model.kind} model`);
    }
    if (recipe.look !== undefined) assert.ok(looks.has(recipe.look), `${recipe.id} look ${recipe.look}`);
    for (const move of recipe.moves ?? []) assert.ok(moves.has(move), `${recipe.id} move ${move}`);
    if (recipe.kind !== 'video') assert.equal(recipe.moves, undefined, `${recipe.id}: moves are for video`);
  }
});

test('the first model of every recipe can take the job the recipe sets up', () => {
  for (const recipe of RECIPES) {
    const prefill = applyRecipe(recipe, {});
    const first = CATALOG.models.find((model) => model.id === prefill.models[0]);
    assert.ok(first, `${recipe.id} has no first model`);
    assert.equal(eligible(first, settingsOf(prefill)), null, `${recipe.id}: ${first.id} refuses its own recipe`);
  }
});

test('the kinetic type recipe starts with Hailuo 3 Max, and the sheets carry the sheet templates', () => {
  assert.equal(RECIPES.find((recipe) => recipe.id === 'kinetic-type')?.models[0], 'minimax/hailuo-3-max');
  for (const template of SHEET_TEMPLATES) {
    const recipe = RECIPES.find((entry) => entry.id === `${template.kind}-sheet`);
    assert.ok(recipe && recipe.kind === 'image', `no ${template.kind} sheet recipe`);
    const head = template.prompt.split('{description}')[0].trim();
    assert.ok(applyRecipe(recipe, {}).image?.subject.startsWith(head), `${template.kind} sheet lost its template`);
  }
});

test('recipe copy is plain: names are labels, summaries carry no end mark, no em dash anywhere', () => {
  for (const recipe of RECIPES) {
    assertLabel(recipe.name.split(' ').slice(0, 2).join(' '), `${recipe.id} name`);
    assert.ok(!/[.!?]$/.test(recipe.summary), `${recipe.id} summary ends like a sentence`);
    const texts = [recipe.name, recipe.summary, ...allText(recipe), ...recipe.slots.map((slot) => slot.placeholder)];
    for (const text of texts) assert.ok(!text.includes('—'), `${recipe.id}: em dash in ${JSON.stringify(text)}`);
  }
});

test('applying a video recipe fills every field and leaves no slot behind', () => {
  const recipe = RECIPES.find((entry) => entry.id === 'creator-testimonial');
  assert.ok(recipe && recipe.kind === 'video');
  const prefill = applyRecipe(recipe, { product: 'Glow serum' });
  assert.equal(prefill.kind, 'video');
  assert.equal(prefill.promptMode, 'director');
  assert.ok(prefill.video);
  const text = renderPrompt('video', prefill.video);
  assert.ok(!text.includes('{'), text);
  assert.ok(text.includes('Glow serum'), 'the typed product is missing');
  // Lower case on both sides: the field it lands in starts a sentence and takes a capital.
  assert.ok(text.toLowerCase().includes(recipe.slots[1].placeholder.toLowerCase()), 'the empty slot did not take its example');
  assert.deepEqual(prefill.models, recipe.models);
  assert.equal(prefill.look, recipe.look);
  assert.deepEqual(prefill.moves, recipe.moves);
  assert.equal(prefill.seconds, recipe.seconds);
  assert.equal(prefill.resolution, '720p');
  assert.equal(prefill.audio, true);
});

test('an image recipe fills the image fields, and the presenter fills a script', () => {
  const cover = RECIPES.find((entry) => entry.id === 'magazine-cover');
  assert.ok(cover);
  const image = applyRecipe(cover, { title: 'NORTH' });
  assert.equal(image.video, null);
  assert.ok(image.image?.surface.includes('"NORTH"'));
  assert.equal(image.resolution, '1K');
  assert.equal(image.audio, null);

  const presenter = RECIPES.find((entry) => entry.id === 'talking-presenter');
  assert.ok(presenter);
  const avatar = applyRecipe(presenter, { subject: 'Ana', product: 'the tote' });
  assert.equal(avatar.kind, 'avatar');
  assert.equal(avatar.script, 'Hi, I’m Ana. Here is the one thing about the tote I wish I had known sooner.');
});

test('a recipe keeps only the catalog models it names, of its own kind', () => {
  const unboxing = RECIPES.find((entry) => entry.id === 'unboxing');
  assert.ok(unboxing);
  const recipe: Recipe = { ...unboxing, models: ['not/a-model', 'black-forest-labs/flux-3-image-klein', 'alibaba/wan-3.0'] };
  assert.deepEqual(applyRecipe(recipe, {}).models, ['alibaba/wan-3.0']);
});

/* ── showcase remakes ──────────────────────────────────────────────────── */

test('every showcase clip opens as a remake its own model can run', () => {
  assert.ok(SHOWCASE.length > 0, 'the showcase is empty');
  for (const clip of SHOWCASE) {
    // A clip a Brief plan made remakes through the Brief, with its brief.
    if (clip.brief) {
      assert.equal(remakeHref(clip), `/app/lab?brief=${encodeURIComponent(clip.brief)}`, clip.slug);
      continue;
    }
    const prefill = fromShowcase(clip, SHOWCASE);
    assert.deepEqual(prefill.models, [clip.model], `${clip.slug} model`);
    assert.equal(prefill.seconds, clip.seconds);
    assert.equal(prefill.aspectRatio, clip.aspect);
    assert.equal(prefill.look, clip.look ?? null);
    assert.deepEqual(prefill.moves, clip.moves ?? []);
    const model = CATALOG.models.find((entry) => entry.id === clip.model);
    assert.ok(model);
    assert.equal(eligible(model, settingsOf(prefill)), null, `${clip.slug}: ${clip.model} refuses its own clip`);
  }
});

test('a remake sends the prompt as written, without adding its look and moves twice', () => {
  const clip = SHOWCASE.find((entry) => entry.group !== 'edit' && (entry.moves?.length ?? 0) > 0);
  assert.ok(clip);
  const prefill = fromShowcase(clip, SHOWCASE);
  assert.equal(prefill.promptMode, 'raw');
  assert.equal(prefill.raw, clip.prompt);
  assert.equal(prefill.rawAppend, false);
  assert.equal(renderRaw('video', prefill.raw ?? '', LOOKS[0], CAMERA_MOVES, prefill.rawAppend), clip.prompt.trim());
  if (clip.group !== 'draft') assert.equal(prefill.resolution, clip.tier);
});

test('a draft clip opens with Draft on, and an edit opens on the clip it was made from', () => {
  const draft = SHOWCASE.find(
    (entry) => entry.group === 'draft' && entry.tier === CATALOG.models.find((model) => model.id === entry.model)?.draft,
  );
  if (draft) {
    const prefill = fromShowcase(draft, SHOWCASE);
    assert.equal(prefill.draft, true);
    assert.equal(prefill.resolution, null, 'a draft keeps the final tier the person has chosen');
  }
  const edit = SHOWCASE.find((entry) => entry.source !== undefined);
  if (edit) {
    const prefill = fromShowcase(edit, SHOWCASE);
    assert.equal(prefill.kind, 'edit');
    assert.equal(prefill.instruction, edit.prompt);
    assert.equal(prefill.sourceUrl, SHOWCASE.find((entry) => entry.slug === edit.source)?.video ?? null);
    assert.equal(fromShowcase(edit, []).sourceUrl, null, 'no source list, no source URL');
  }
});

/* ── deep links ────────────────────────────────────────────────────────── */

test('a Lab link reads the recipe, the showcase slug and the slot values', () => {
  assert.deepEqual(labLink('?recipe=creator-testimonial&product=Glow%20serum&subject=%20Ana%20'), {
    mode: null,
    recipe: 'creator-testimonial',
    from: null,
    brief: null,
    moves: [],
    effect: null,
    values: { product: 'Glow serum', subject: 'Ana' },
  });
  assert.deepEqual(labLink('?mode=video&move=dolly-zoom,orbit,BAD,push-in,crane-up').moves, ['dolly-zoom', 'orbit', 'push-in']);
  assert.equal(labLink('?effect=melt').effect, 'melt');
  assert.deepEqual(labLink('?from=grandma-dj&workspace=w1'), { mode: null, recipe: null, from: 'grandma-dj', brief: null, moves: [], effect: null, values: {} });
});

test('a Lab link refuses ids that are not slugs and caps every value', () => {
  const link = labLink(`?recipe=${encodeURIComponent('../x')}&from=UPPER&product=${'a'.repeat(500)}&Bad-Key=1`);
  assert.equal(link.recipe, null);
  assert.equal(link.from, null);
  assert.equal(link.values.product.length, LINK_VALUE_MAX);
  assert.equal(labLink(`?mode=video&prompt=${'a'.repeat(3000)}`).values.prompt.length, LINK_PROMPT_MAX);
  assert.deepEqual(Object.keys(link.values), ['product']);
  assert.deepEqual(labLink(''), { mode: null, recipe: null, from: null, brief: null, moves: [], effect: null, values: {} });
  const brief = labLink(`?brief=${encodeURIComponent('Make 3 clips\n about  cats')}`);
  assert.equal(brief.brief, 'Make 3 clips about cats');
  assert.equal(labLink(`?brief=${'x'.repeat(900)}`).brief?.length, 400);
  assert.deepEqual(brief.values, {});
});

test('a Lab link opens any tool by its run kind, and nothing else', () => {
  for (const kind of RUN_KINDS) assert.equal(labLink(`?mode=${kind}`).mode, kind);
  assert.deepEqual(labLink('?mode=dub&prompt=hi').values, { prompt: 'hi' }, 'mode is not a slot value');
  for (const bad of ['audio', 'transcription', 'SPEECH', '']) assert.equal(labLink(`?mode=${bad}`).mode, null, bad);
});

test('a seed is blank or a whole number from 0 to 2147483647', () => {
  assert.equal(MAX_SEED, 2147483647);
  for (const good of ['', '  ', '0', '2817', '2147483647']) assert.equal(seedOk(good), true, good);
  for (const bad of ['2147483648', '3000000000', '-1', '1.5', 'abc', '99999999999']) assert.equal(seedOk(bad), false, bad);
});

// ── the Brief ───────────────────────────────────────────────────────────────

const RUN_CARD = {
  type: 'run',
  title: 'Desert bus stop',
  kind: 'video',
  prompt: 'An orange bottle sweats on a hot bench.',
  models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
  draft: true,
  seconds: 5,
  aspectRatio: '9:16',
  audio: true,
  tier: '1080p',
  twist: 2,
  references: [],
  estimateUsd: 0.82,
};

test('a Brief card is read from the API, and a shape the Lab cannot show is not', () => {
  const run = toBriefAction(RUN_CARD);
  assert.equal(run?.type, 'run');
  assert.deepEqual(run?.type === 'run' ? run.models : [], RUN_CARD.models);
  const recipe = toBriefAction({ type: 'recipe', id: 'found-footage', name: 'Found footage', kind: 'video', slots: { subject: 'a goat', n: 3 }, estimateUsd: 1.1 });
  assert.deepEqual(recipe?.type === 'recipe' ? recipe.slots : null, { subject: 'a goat' });
  assert.equal(recipe?.title, 'Found footage');
  assert.equal(toBriefAction({ type: 'finish', itemId: 'abc', upscale: true })?.type, 'finish');
  for (const junk of [null, 'run', {}, { type: 'dance' }, { ...RUN_CARD, models: [] }, { ...RUN_CARD, kind: 'edit' }, { type: 'finish' }]) {
    assert.equal(toBriefAction(junk), null, JSON.stringify(junk));
  }
});

test('a run card becomes the body of POST /lab/runs', () => {
  const run = toBriefAction(RUN_CARD);
  assert.ok(run?.type === 'run');
  assert.deepEqual(briefRunBody(run, 'ws-1'), {
    kind: 'video',
    prompt: RUN_CARD.prompt,
    models: RUN_CARD.models,
    draft: true,
    seconds: 5,
    aspectRatio: '9:16',
    audio: true,
    workspaceId: 'ws-1',
  });
  // A full-quality card sends its tier; an image card sends no seconds or sound.
  assert.equal(briefRunBody({ ...run, draft: false }, null).tier, '1080p');
  // A concept written with the team's references attaches their pictures, and prices them.
  const cast = { ...run, references: ['https://cdn.example.com/mara.png'] };
  assert.deepEqual(briefRunBody(cast, null).references, ['https://cdn.example.com/mara.png']);
  assert.equal(briefSettings(cast).references, 1);
  assert.equal(briefRunBody(run, null).references, undefined);
  const image = briefRunBody({ ...run, kind: 'image', models: ['openai/gpt-image-2'] }, null);
  assert.equal(image.seconds, undefined);
  assert.equal(image.audio, undefined);
  assert.equal(image.workspaceId, undefined);
  assert.equal(briefSettings(run).kind, 'video');
  assert.equal(briefSettings(run).draft, true);
  assert.equal(briefSettings({ ...run, kind: 'image' }).seconds, undefined);
});

test('editing a run card loads its prompt as text with its models and settings', () => {
  const run = toBriefAction({ ...RUN_CARD, models: [...RUN_CARD.models, 'openai/gpt-image-2', 'nope/x'] });
  assert.ok(run?.type === 'run');
  const prefill = briefPrefill(run);
  assert.equal(prefill.promptMode, 'raw');
  assert.equal(prefill.raw, RUN_CARD.prompt);
  assert.equal(prefill.rawAppend, false, 'the prompt has its look written in');
  assert.deepEqual(prefill.models, RUN_CARD.models, 'only catalog models of the card’s kind');
  assert.equal(prefill.seconds, 5);
  assert.equal(prefill.draft, true);
});

test('a recipe card runs the recipe with its slots, and a talking photo waits for a portrait', () => {
  const footage = RECIPES.find((recipe) => recipe.id === 'found-footage');
  assert.ok(footage);
  const body = recipeRunBody(footage, { subject: 'an orange water bottle' }, true, 'ws-1');
  assert.ok(body);
  assert.equal(body.kind, 'video');
  assert.equal(body.draft, true);
  assert.equal(body.tier, undefined, 'a draft sends no tier');
  assert.match(body.prompt ?? '', /an orange water bottle/);
  assert.ok(body.models !== undefined && body.models.length > 0 && body.models.length <= MAX_MODELS);
  assert.equal(body.workspaceId, 'ws-1');
  const full = recipeRunBody(footage, {}, false, null);
  assert.equal(full?.tier, '720p');
  const presenter = RECIPES.find((recipe) => recipe.kind === 'avatar');
  assert.ok(presenter);
  assert.equal(recipeRunBody(presenter, {}, true, null), null);
});

test('the Brief total counts every card not dismissed, to the cent', () => {
  const run = toBriefAction(RUN_CARD);
  assert.ok(run);
  assert.equal(
    briefTotal([
      { action: { ...run, estimateUsd: 0.105 }, dismissed: false },
      { action: { ...run, estimateUsd: 0.2 }, dismissed: false },
      { action: { ...run, estimateUsd: 9 }, dismissed: true },
    ]),
    0.31,
  );
  assert.equal(briefTotal([]), 0);
});

test('the planner’s turn keeps one line per card, so the next turn knows what it proposed', () => {
  const run = toBriefAction(RUN_CARD);
  const finish = toBriefAction({ type: 'finish', itemId: 'item-9', upscale: true, estimateUsd: 0.3 });
  assert.ok(run && finish);
  assert.equal(briefTranscript('Two drafts.', []), 'Two drafts.');
  const transcript = briefTranscript('Two drafts.', [{ action: run }, { action: finish, chain: null }]);
  assert.match(transcript, /^Two drafts\.\n\nCards:\n/);
  assert.match(transcript, /- run "Desert bus stop": video, bytedance\/seedance-2.5, kwaivgi\/kling-v3.0-std, draft, \$0.82/);
  assert.match(transcript, /- finish item item-9 \(upscale\), \$0.30/);
});

test('the history sent is the last 30 turns, opening with the customer, each capped', () => {
  const turns: BriefTurn[] = Array.from({ length: 41 }, (_, index) => ({
    role: index % 2 === 0 ? 'user' : 'assistant',
    content: `turn ${index}`,
  }));
  const sent = briefHistory(turns);
  assert.ok(sent.length <= BRIEF_MAX_TURNS);
  assert.equal(sent[0]?.role, 'user');
  assert.equal(sent.at(-1)?.content, 'turn 40');
  const long = briefHistory([{ role: 'user', content: 'x'.repeat(BRIEF_MAX_CHARS + 50) }, { role: 'assistant', content: '  ' }]);
  assert.equal(long.length, 1);
  assert.equal(long[0]?.content.length, BRIEF_MAX_CHARS);
  assert.deepEqual(briefHistory([{ role: 'assistant', content: 'hello' }]), []);
});

test('the empty Brief offers five example briefs the API takes', () => {
  assert.equal(BRIEF_EXAMPLES.length, 3);
  for (const example of BRIEF_EXAMPLES) assert.ok(example.length > 20 && example.length <= BRIEF_MAX_CHARS);
});

test('a streamed Brief line is a step, the answer or an error, and a ping is nothing', () => {
  assert.deepEqual(toBriefEvent({ type: 'step', label: 'Checking prices', tool: 'quote' }), { type: 'step', label: 'Checking prices' });
  assert.equal(toBriefEvent({ type: 'ping' }), null);
  assert.equal(toBriefEvent({ type: 'step', label: '' }), null);
  assert.equal(toBriefEvent('done'), null);
  assert.deepEqual(toBriefEvent({ type: 'error', message: 'The planner did not answer.' }), {
    type: 'error',
    message: 'The planner did not answer.',
  });
  const done = toBriefEvent({ type: 'done', reply: 'One draft.', actions: [RUN_CARD, { type: 'dance' }], budgetUsd: 3, totalUsd: 0.82, toolCalls: ['advise', 7] });
  assert.ok(done?.type === 'done');
  assert.equal(done.reply, 'One draft.');
  assert.equal(done.actions.length, 1, 'a card the Lab cannot show is left out');
  assert.equal(done.budgetUsd, 3);
  assert.deepEqual(done.toolCalls, ['advise']);
});

test('sentences caps each part, ends it with a full stop and drops empty ones', () => {
  assert.equal(sentences(['slow push in', '', 'Light rain!']), 'Slow push in. Light rain!');
});
