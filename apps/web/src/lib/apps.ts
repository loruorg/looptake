/**
 * One-click apps and effects, as this instance serves them: `GET /apps`, `GET /effects`,
 * `GET /apps/{id}` and `POST /apps/{id}/runs`. The server says which presets it can run (its
 * catalog decides), prices each at its defaults and runs one as a Lab chain, so a run is read
 * with `fetchChain` in `lib/chain.ts`.
 *
 * The readers drop what the screen cannot show. Nothing here reads the DOM.
 */
import { API_V1, ApiError, apiRequest } from './api';
import { toChain } from './chain';
import type { Chain } from './chain';
import type { InputKind, PresetInput } from '../data/presets';

export const APPS_PATHS = {
  apps: `${API_V1}/apps`,
  effects: `${API_V1}/effects`,
  app: (id: string) => `${API_V1}/apps/${encodeURIComponent(id)}`,
  run: (id: string) => `${API_V1}/apps/${encodeURIComponent(id)}/runs`,
} as const;

/** A step of a preset, with the model this instance runs it on. */
export interface AppStep {
  number: number;
  tool: string;
  title: string;
  from: number[];
  model: string | null;
}

/** A preview clip of a preset. */
export interface AppPreview {
  preview: string;
  poster: string;
  video: string | null;
}

/** An app or an effect, as the server lists it. */
export interface AppView {
  id: string;
  kind: 'app' | 'effect';
  name: string;
  summary: string;
  category: string;
  output: string;
  inputs: PresetInput[];
  trending: boolean;
  tags: string[];
  preview: AppPreview | null;
  available: boolean;
  /** Why it is hidden, when it is. */
  needs: string | null;
  steps: AppStep[];
  /** USD of a run at its defaults; null when the server could not price it. */
  estimateUsd: number | null;
}

/** What a run sends. */
export interface AppRunBody {
  inputs: Record<string, string>;
  /** The length of the clip input, in whole seconds. */
  seconds?: number;
  consent?: boolean;
  draft?: boolean;
  workspaceId?: string;
}

type Entry = Record<string, unknown>;

const INPUT_KINDS: ReadonlySet<string> = new Set<InputKind>([
  'image',
  'video',
  'audio',
  'character',
  'product',
  'location',
  'text',
  'url',
  'choice',
]);

const entryOf = (value: unknown): Entry | null =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Entry) : null;
const text = (value: unknown): string => (typeof value === 'string' ? value : '');
const textOrNull = (value: unknown): string | null => (typeof value === 'string' && value !== '' ? value : null);
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);

function toInput(raw: unknown): PresetInput | null {
  const entry = entryOf(raw);
  if (entry === null) return null;
  const key = text(entry.key);
  const kind = text(entry.kind);
  const label = text(entry.label);
  if (key === '' || label === '' || !INPUT_KINDS.has(kind)) return null;
  const options = list(entry.options)
    .map(entryOf)
    .filter((option): option is Entry => option !== null && text(option.value) !== '')
    .map((option) => ({ value: text(option.value), label: text(option.label) || text(option.value) }));
  if (kind === 'choice' && options.length === 0) return null;
  return {
    key,
    kind: kind as InputKind,
    label,
    ...(textOrNull(entry.hint) ? { hint: text(entry.hint) } : {}),
    ...(entry.optional === true ? { optional: true as const } : {}),
    ...(textOrNull(entry.placeholder) ? { placeholder: text(entry.placeholder) } : {}),
    ...(options.length > 0 ? { options } : {}),
  };
}

function toPreview(raw: unknown): AppPreview | null {
  const entry = entryOf(raw);
  if (entry === null) return null;
  const preview = text(entry.preview);
  const poster = text(entry.poster);
  if (preview === '' || poster === '') return null;
  return { preview, poster, video: textOrNull(entry.video) };
}

/** One preset from the server, or null when it cannot be shown. */
export function toAppView(raw: unknown): AppView | null {
  const entry = entryOf(raw);
  if (entry === null) return null;
  const id = text(entry.id);
  const name = text(entry.name);
  const kind = text(entry.kind);
  if (id === '' || name === '' || (kind !== 'app' && kind !== 'effect')) return null;
  const inputs = list(entry.inputs).map(toInput);
  // A preset with an input the screen cannot read cannot be run from it.
  if (inputs.some((input) => input === null)) return null;
  const estimate = entry.estimateUsd;
  return {
    id,
    kind,
    name,
    summary: text(entry.summary),
    category: text(entry.category),
    output: text(entry.output) || 'video',
    inputs: inputs as PresetInput[],
    trending: entry.trending === true,
    tags: list(entry.tags).filter((tag): tag is string => typeof tag === 'string'),
    preview: toPreview(entry.preview),
    available: entry.available !== false,
    needs: textOrNull(entry.needs),
    steps: list(entry.steps)
      .map(entryOf)
      .filter((step): step is Entry => step !== null)
      .map((step, index) => ({
        number: typeof step.number === 'number' ? step.number : index + 1,
        tool: text(step.tool),
        title: text(step.title) || text(step.tool),
        from: list(step.from).filter((value): value is number => Number.isInteger(value)),
        model: textOrNull(step.model),
      })),
    estimateUsd: typeof estimate === 'number' && Number.isFinite(estimate) && estimate >= 0 ? estimate : null,
  };
}

/** A list of presets: the readable ones, in the server's order. */
export function toAppViews(data: unknown): AppView[] {
  return list(data)
    .map(toAppView)
    .filter((view): view is AppView => view !== null);
}

/** Whether a preset's steps include a face swap, which needs the consent box. */
export function needsConsent(view: AppView): boolean {
  return view.steps.some((step) => step.tool === 'faceswap');
}

/** The inputs a run is missing: each required one left empty. */
export function missingInputs(view: AppView, values: Readonly<Record<string, string>>): PresetInput[] {
  return view.inputs.filter((input) => !input.optional && input.kind !== 'choice' && (values[input.key] ?? '').trim() === '');
}

/** The body of a run: each value trimmed, empty ones left out, choices at their first option. */
export function runBody(
  view: AppView,
  values: Readonly<Record<string, string>>,
  extra: Omit<AppRunBody, 'inputs'>,
): AppRunBody {
  const inputs: Record<string, string> = {};
  for (const input of view.inputs) {
    const value = (values[input.key] ?? '').trim() || (input.kind === 'choice' ? (input.options?.[0]?.value ?? '') : '');
    if (value !== '') inputs[input.key] = value;
  }
  return { inputs, ...extra };
}

/** Presets that match the words, in name, summary and tags. Empty words match all. */
export function searchApps(views: readonly AppView[], words: string): AppView[] {
  const terms = words.toLowerCase().split(/\s+/).filter((term) => term !== '');
  return views.filter((view) => {
    const haystack = [view.name, view.summary, ...view.tags].join(' ').toLowerCase();
    return terms.every((term) => haystack.includes(term));
  });
}

export async function listApps(signal?: AbortSignal): Promise<AppView[]> {
  return toAppViews(await apiRequest<unknown>('GET', APPS_PATHS.apps, { signal }));
}

export async function listEffects(signal?: AbortSignal): Promise<AppView[]> {
  return toAppViews(await apiRequest<unknown>('GET', APPS_PATHS.effects, { signal }));
}

export async function getApp(id: string, signal?: AbortSignal): Promise<AppView | null> {
  return toAppView(await apiRequest<unknown>('GET', APPS_PATHS.app(id), { signal }));
}

/** Run a preset. The chain it started, as `GET /lab/chains/{id}` reads it. A retry replays. */
export async function runApp(id: string, body: AppRunBody): Promise<Chain> {
  const chain = toChain(await apiRequest<unknown>('POST', APPS_PATHS.run(id), { body, idempotent: true }));
  if (chain === null) throw new ApiError('internal_error', 'The run answer carried no chain.');
  return chain;
}
