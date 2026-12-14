/**
 * The shapes the preset libraries share: camera moves (`cameraMoves.ts`), the Director's other
 * controls (`cinema.ts`, `grades.ts`), effects (`effects.ts`) and one-click apps (`apps.ts`).
 *
 * The site builds one public page for each camera move, effect and app from these files.
 * `scripts/sync-lab-library.mjs` copies what the server needs into
 * `crates/agent/src/lab_library.json`, so the API, MCP and the Lab compose the same prompt text.
 * `test/lib/presets.test.ts` checks every entry.
 */
import type { RunKind } from '../lib/director';
import type { RunRequest } from '../lib/lab';

/** A real result of the preset, made with Looptake. URLs on cdn.looptake.com. */
export interface PreviewMedia {
  /** 360p silent loop, for grids and hover. */
  preview: string;
  /** 720 wide JPG at the best frame. */
  poster: string;
  /** 720p MP4 with sound, for a detail view. Absent for a still. */
  video?: string;
  /** The catalog model that made it. */
  model: string;
}

/** What the public page of a preset says. Plain words, no claims we cannot show. */
export interface PresetSeo {
  /** The page title, at most 60 characters. */
  title: string;
  /** The meta description, 120 to 160 characters. */
  description: string;
  /** How to make it in Looptake: 3 to 5 short steps. */
  steps: readonly string[];
  /** 2 to 4 questions people search for, each with a short answer. */
  faq: readonly { readonly q: string; readonly a: string }[];
}

/**
 * The Director's choices, by id. `direct` in `lib/presets.ts` (and `direct` in
 * `crates/agent/src/presets.rs`) turns them into Look and Camera text.
 */
export interface DirectorChoices {
  /** Camera move ids from `cameraMoves.ts`, at most three, in order. */
  moves?: readonly string[];
  /** Ids from the lists in `cinema.ts`. */
  body?: string;
  lens?: string;
  aperture?: string;
  genre?: string;
  era?: string;
  light?: string;
  pacing?: string;
  ramp?: string;
  /** A grade id from `grades.ts`. */
  grade?: string;
}

/**
 * What an effect or an app asks for. `character`, `product` and `location` are Elements from Cast:
 * the picker gives the picture of the Element (its sheet), so the value is an image URL like
 * `image`. `choice` takes one of `options`.
 */
export type InputKind = 'image' | 'video' | 'audio' | 'character' | 'product' | 'location' | 'text' | 'url' | 'choice';

export interface PresetInput {
  /** The name in `{braces}` in a step's settings. camelCase. */
  key: string;
  kind: InputKind;
  label: string;
  /** One line under the field. */
  hint?: string;
  optional?: true;
  /**
   * Text and URL inputs: an example for the field. An empty optional text input takes it, so a
   * preset always runs.
   */
  placeholder?: string;
  /** Choice inputs: the values, the first one the default. */
  options?: readonly { readonly value: string; readonly label: string }[];
}

/** What a step's model must take, in the catalog's `inputs` words. `video` is a reference clip. */
export type ModelInput = 'first_frame' | 'last_frame' | 'reference' | 'video' | 'audio';

/**
 * The `POST /lab/runs` fields of a step, without the kind, the models and the seed. String values
 * (and the strings in `references` and `languages`) may hold `{input}` slots. A field or a list item
 * that is only the slot of an optional input left empty is dropped.
 */
export type StepSettings = Omit<RunRequest, 'kind' | 'models' | 'seed' | 'draft' | 'workspaceId'>;

/** One step of a preset: a Lab run, run as a step of a Lab chain. */
export interface PresetStep {
  /** The Lab kind. */
  tool: RunKind;
  /** The earlier steps it takes its inputs from, by number (the first step is 1). */
  from?: readonly number[];
  /**
   * Catalog ids, best first. The server runs the first one this instance serves that takes the
   * step; with none of them, any catalog model that does. Empty for a clip tool.
   */
  models?: readonly string[];
  /** What the model must take beyond the step's kind. No such model on this instance hides the preset. */
  needs?: readonly ModelInput[];
  /** Camera and look choices, added to `settings.prompt` as Look and Camera text. */
  director?: DirectorChoices;
  settings: StepSettings;
}

/** Where a preset sits on the Apps screen and in the Effects picker. */
export type EffectCategory = 'vfx' | 'transform' | 'style' | 'scale' | 'footage' | 'camera';

export type AppCategory = 'characters' | 'ads' | 'photo' | 'video' | 'voice' | 'fun';

interface PresetBase {
  /** Unique across camera moves, effects and apps. kebab-case. */
  id: string;
  name: string;
  /** One line for the card. */
  summary: string;
  inputs: readonly PresetInput[];
  /** What the last step makes. */
  output: 'image' | 'video' | 'audio';
  /** Shown in the trending row. */
  trending?: true;
  /** Words the search also matches. */
  tags: readonly string[];
  /** The public page's slug. Unique within its kind. */
  slug: string;
  seo: PresetSeo;
  preview?: PreviewMedia;
}

/** A one-step preset: one photo or clip in, one result out. Runs as a one-step app. */
export interface Effect extends PresetBase {
  category: EffectCategory;
  step: PresetStep;
}

/** A one-click app: a small pipeline of Lab steps (at most eight). */
export interface PresetApp extends PresetBase {
  category: AppCategory;
  steps: readonly PresetStep[];
  /**
   * `page`: before the steps, the server reads the product page in the `url` input and fills the
   * `{pageTitle}`, `{pageSummary}` and `{pageImage}` slots from it.
   */
  prepare?: 'page';
}
