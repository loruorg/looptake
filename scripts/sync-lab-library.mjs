#!/usr/bin/env node
/**
 * The Lab's library for the server, copied from the site's data so the API, MCP, the Brief and
 * the Lab screen offer and write the same things.
 *
 * Reads apps/web/src/data (director, cameraMoves, recipes, cinema, grades, effects, apps) and writes:
 *   crates/agent/src/lab_library.json    looks, camera moves and recipes (the Brief and the API)
 *   crates/agent/src/presets.json        the Director's controls, effects and apps (the API)
 *   crates/agent/src/director_cases.json what `direct` in apps/web/src/lib/presets.ts writes for a
 *                                        set of choices; a Rust test checks the server writes the same
 *
 *     node scripts/sync-lab-library.mjs           # write
 *     node scripts/sync-lab-library.mjs --check   # exit 1 when a JSON file is stale
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const AGENT = join(ROOT, 'crates/agent/src');
const WEB = join(ROOT, 'apps/web');

await import(pathToFileURL(join(WEB, 'scripts/lib/resolve-ts.mjs')).href);
const load = (path) => import(pathToFileURL(join(WEB, path)).href);
const { LOOKS } = await load('src/data/director.ts');
const { CAMERA_MOVES } = await load('src/data/cameraMoves.ts');
const { RECIPES } = await load('src/data/recipes.ts');
const { EFFECTS } = await load('src/data/effects.ts');
const { APPS } = await load('src/data/apps.ts');
const { DIRECTOR_CONTROLS, CAMERA_CONTROLS, MAX_MOVES, direct } = await load('src/lib/presets.ts');

const library = {
  looks: LOOKS.map((look) => ({ id: look.id, name: look.name, summary: look.summary, prompt: look.prompt })),
  moves: CAMERA_MOVES.map((move) => ({
    id: move.id,
    name: move.name,
    summary: move.summary,
    prompt: move.prompt,
    group: move.group,
    models: move.models,
    seconds: move.seconds,
    trending: move.trending === true,
    slug: move.slug,
    preview: move.preview ?? null,
  })),
  recipes: RECIPES.map((recipe) => ({
    id: recipe.id,
    name: recipe.name,
    kind: recipe.kind,
    summary: recipe.summary,
    slots: recipe.slots.map((slot) => ({ key: slot.key, label: slot.label, placeholder: slot.placeholder })),
    models: recipe.models,
    look: recipe.look ?? null,
    seconds: recipe.seconds ?? null,
    aspectRatio: recipe.aspectRatio,
    resolution: recipe.resolution ?? null,
    audio: recipe.audio ?? null,
  })),
};

/** A preset as the server reads it: everything but the page copy, which only the site needs. */
function preset(entry) {
  const { seo: _seo, ...rest } = entry;
  return { ...rest, trending: entry.trending === true, preview: entry.preview ?? null };
}

const presets = {
  maxMoves: MAX_MOVES,
  controls: DIRECTOR_CONTROLS.map((control) => ({
    key: control.key,
    label: control.label,
    section: CAMERA_CONTROLS.includes(control.key) ? 'camera' : 'look',
    options: control.options.map((option) => ({ id: option.id, name: option.name, summary: option.summary, prompt: option.prompt })),
  })),
  effects: EFFECTS.map(preset),
  apps: APPS.map(preset),
};

/** Every option alone, the moves in threes, every control at once, and ids nobody knows. */
function directorCases() {
  const choices = [{}, { moves: ['no-such-move'], body: 'no-such-body' }];
  for (const control of DIRECTOR_CONTROLS) for (const option of control.options) choices.push({ [control.key]: option.id });
  for (let index = 0; index < CAMERA_MOVES.length; index += MAX_MOVES + 1) {
    choices.push({ moves: CAMERA_MOVES.slice(index, index + MAX_MOVES + 1).map((move) => move.id) });
  }
  const every = Object.fromEntries(DIRECTOR_CONTROLS.map((control) => [control.key, control.options.at(-1)?.id]));
  choices.push({ ...every, moves: CAMERA_MOVES.slice(0, 2).map((move) => move.id) });
  return choices.map((entry) => ({ choices: entry, ...direct(entry) }));
}

const OUTPUTS = [
  ['lab_library.json', library],
  ['presets.json', presets],
  ['director_cases.json', directorCases()],
].map(([name, value]) => [join(AGENT, name), `${JSON.stringify(value, null, 2)}\n`]);

const summary = `${library.recipes.length} recipes, ${library.looks.length} looks, ${library.moves.length} moves, ${presets.effects.length} effects, ${presets.apps.length} apps`;
if (process.argv.includes('--check')) {
  const stale = OUTPUTS.filter(([path, text]) => {
    try {
      return readFileSync(path, 'utf8') !== text;
    } catch {
      return true;
    }
  });
  if (stale.length > 0) {
    for (const [path] of stale) console.error(`sync-lab-library: ${path.slice(ROOT.length + 1)} is stale.`);
    console.error('Run node scripts/sync-lab-library.mjs');
    process.exit(1);
  }
  console.log(`sync-lab-library: ${summary}. OK`);
} else {
  for (const [path, text] of OUTPUTS) writeFileSync(path, text);
  console.log(`sync-lab-library: wrote ${summary}`);
}
