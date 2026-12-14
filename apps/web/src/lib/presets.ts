/**
 * The preset libraries' pure half: Director choices to Look and Camera text, and the presets a
 * person runs in one click (apps and effects) by id.
 *
 * `direct` mirrors `direct` in `crates/agent/src/presets.rs`, so the Lab shows the prompt the API
 * and MCP send. `scripts/sync-lab-library.mjs` writes the cases both must render the same into
 * `crates/agent/src/director_cases.json`, and a Rust test reads them.
 */
import { APPS } from '../data/apps';
import { CAMERA_MOVES } from '../data/cameraMoves';
import type { CameraMove } from '../data/cameraMoves';
import { APERTURES, CAMERA_BODIES, ERAS, GENRES, LENSES, LIGHTS, PACINGS, SPEED_RAMPS } from '../data/cinema';
import type { DirectorOption } from '../data/cinema';
import { EFFECTS } from '../data/effects';
import { GRADES } from '../data/grades';
import { CATALOG } from '../data/catalog.gen';
import type { DirectorChoices, Effect, PresetApp, PresetStep } from '../data/presets';
import type { MoveText, Prefill } from './director';
import { fillSlots, sentences, takes } from './director';

/** The most camera moves one shot takes. */
export const MAX_MOVES = 3;

/** Director choices as text: the Look sentences, and the Camera parts after the moves. */
export interface Directed {
  look: string;
  camera: string[];
}

/** Every single-choice control of the Director, in the order its text is written. */
export const DIRECTOR_CONTROLS = [
  { key: 'genre', label: 'Genre', options: GENRES },
  { key: 'era', label: 'Era', options: ERAS },
  { key: 'body', label: 'Camera', options: CAMERA_BODIES },
  { key: 'lens', label: 'Lens', options: LENSES },
  { key: 'aperture', label: 'Aperture', options: APERTURES },
  { key: 'light', label: 'Light', options: LIGHTS },
  { key: 'grade', label: 'Grade', options: GRADES },
  { key: 'ramp', label: 'Speed ramp', options: SPEED_RAMPS },
  { key: 'pacing', label: 'Pacing', options: PACINGS },
] as const satisfies readonly {
  key: Exclude<keyof DirectorChoices, 'moves'>;
  label: string;
  options: readonly DirectorOption[];
}[];

export type DirectorControl = (typeof DIRECTOR_CONTROLS)[number]['key'];

/** The controls written into the Camera section, after the moves. The rest go to the Look. */
export const CAMERA_CONTROLS: readonly DirectorControl[] = ['ramp', 'pacing'];

function promptOf(options: readonly DirectorOption[], id: string | undefined): string {
  return id === undefined ? '' : (options.find((option) => option.id === id)?.prompt ?? '');
}

/** The camera moves of `ids` that exist, in order, at most {@link MAX_MOVES}. */
export function movesOf(ids: readonly string[]): CameraMove[] {
  return ids
    .map((id) => CAMERA_MOVES.find((move) => move.id === id))
    .filter((move) => move !== undefined)
    .slice(0, MAX_MOVES);
}

/**
 * Director choices as prompt text. Look: genre, era, camera body, lens, aperture, light and grade,
 * one sentence each. Camera: the moves, then the speed ramp and the pacing. Unknown ids add nothing.
 */
export function direct(choices: DirectorChoices): Directed {
  const look = sentences(
    DIRECTOR_CONTROLS.filter((control) => !CAMERA_CONTROLS.includes(control.key)).map((control) =>
      promptOf(control.options, choices[control.key]),
    ),
  );
  const camera = [
    ...movesOf(choices.moves ?? []).map((move) => move.prompt),
    ...CAMERA_CONTROLS.map((key) => {
      const control = DIRECTOR_CONTROLS.find((entry) => entry.key === key);
      return control ? promptOf(control.options, choices[key]) : '';
    }),
  ].filter((part) => part.trim() !== '');
  return { look, camera };
}

/** A preset a person runs in one click: an app, or an effect run as a one-step app. */
export type Runnable = { kind: 'app'; preset: PresetApp } | { kind: 'effect'; preset: Effect };

export const RUNNABLES: readonly Runnable[] = [
  ...APPS.map((preset) => ({ kind: 'app' as const, preset })),
  ...EFFECTS.map((preset) => ({ kind: 'effect' as const, preset })),
];

export function runnable(id: string): Runnable | null {
  return RUNNABLES.find((entry) => entry.preset.id === id) ?? null;
}

/** The steps a runnable preset runs. */
export function stepsOf(entry: Runnable): readonly PresetStep[] {
  return entry.kind === 'app' ? entry.preset.steps : [entry.preset.step];
}

/** The `{key}` slots in a step's settings, each once, in order. */
export function settingSlots(step: PresetStep): string[] {
  const keys: string[] = [];
  const visit = (value: unknown) => {
    if (typeof value === 'string') {
      for (const match of value.matchAll(/\{([a-z][a-zA-Z0-9]*)\}/g)) if (!keys.includes(match[1])) keys.push(match[1]);
    } else if (Array.isArray(value)) value.forEach(visit);
    else if (value !== null && typeof value === 'object') Object.values(value).forEach(visit);
  };
  visit(step.settings);
  return keys;
}

/** The Look with the Director's text after it, and the camera texts with theirs: what the Lab renders. */
export function withDirection(
  look: { readonly prompt: string } | null,
  moves: readonly MoveText[],
  choices: DirectorChoices,
): { look: { prompt: string } | null; camera: MoveText[] } {
  const directed = direct(choices);
  const lookText = [look?.prompt ?? '', directed.look].filter((part) => part.trim() !== '').join(' ');
  return {
    look: lookText === '' ? null : { prompt: lookText },
    camera: [...moves.map((move) => ({ prompt: move.prompt })), ...directed.camera.map((prompt) => ({ prompt }))],
  };
}

/**
 * An effect as the Lab opens it: its template as the prompt (text slots at their examples, the
 * media slots left for the attached picture), its models that this catalog has, and its settings.
 */
export function effectPrefill(effect: Effect, values: Readonly<Record<string, string>> = {}): Prefill {
  const step = effect.step;
  const kind = step.tool === 'image' ? 'image' : 'video';
  const media = new Set(effect.inputs.filter((input) => input.kind !== 'text' && input.kind !== 'choice').map((input) => input.key));
  const fallbacks = Object.fromEntries(
    effect.inputs
      .filter((input) => !media.has(input.key))
      .map((input) => [input.key, input.placeholder ?? input.options?.[0]?.value ?? '']),
  );
  const template = (step.settings.prompt ?? '').replace(/\{([a-z][a-zA-Z0-9]*)\}/g, (slot, key: string) =>
    media.has(key) ? 'the attached picture' : slot,
  );
  const models = (step.models ?? [])
    .filter((id) => CATALOG.models.some((model) => model.id === id && takes(kind, model)))
    .slice(0, 1);
  return {
    kind,
    promptMode: 'raw',
    video: null,
    image: null,
    raw: fillSlots(template, values, fallbacks),
    rawAppend: true,
    script: null,
    instruction: null,
    sourceUrl: null,
    models,
    look: null,
    moves: [...(step.director?.moves ?? [])],
    seconds: step.settings.seconds ?? null,
    aspectRatio: step.settings.aspectRatio ?? null,
    resolution: null,
    audio: kind === 'video' ? (step.settings.audio ?? true) : null,
    draft: false,
  };
}
