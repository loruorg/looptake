/**
 * Elements: the client for `/elements` and the pure helpers the mention input uses.
 *
 * An element is a character, location, prop, product, outfit, voice or style that a prompt calls
 * with `@handle`. The server turns mentions into text and references (`POST /elements/resolve`
 * shows what it will do); the helpers here only find and insert mentions as the user types, with
 * the server's rules: not inside an email or a path, and `\@` is a literal `@`.
 */
import { API_V1, ApiError, apiRequest, field } from './api';
import { toRun } from './lab';
import type { LabRun } from './lab';
import { withWorkspace } from './workspace';

export const ELEMENT_KINDS = ['character', 'location', 'prop', 'product', 'outfit', 'voice', 'style'] as const;
export type ElementKind = (typeof ELEMENT_KINDS)[number];

export const KIND_LABELS: Readonly<Record<ElementKind, string>> = {
  character: 'Character',
  location: 'Location',
  prop: 'Prop',
  product: 'Product',
  outfit: 'Outfit',
  voice: 'Voice',
  style: 'Style',
};

export const VIEWS = ['sheet', 'front', 'three_quarter', 'side', 'back', 'face', 'expression', 'wide', 'detail', 'photo', 'mood'] as const;
export type View = (typeof VIEWS)[number];

export const VIEW_LABELS: Readonly<Record<View, string>> = {
  sheet: 'Sheet',
  front: 'Front',
  three_quarter: 'Three-quarter',
  side: 'Side',
  back: 'Back',
  face: 'Face',
  expression: 'Expression',
  wide: 'Wide',
  detail: 'Detail',
  photo: 'Photo',
  mood: 'Mood',
};

export interface ElementImage {
  readonly url: string;
  readonly view: View;
  readonly label: string | null;
}

export type ElementVoice =
  | { readonly source: 'stock'; readonly model: string; readonly voice: string }
  | { readonly source: 'clone'; readonly sampleUrl: string; readonly model: string | null };

export interface ElementBody {
  readonly name: string;
  readonly description: string;
  readonly persona: string;
  readonly tags: readonly string[];
  readonly images: readonly ElementImage[];
  readonly voice: ElementVoice | null;
  readonly palette: readonly string[];
  readonly cover: string | null;
}

export interface Element extends ElementBody {
  readonly id: string;
  readonly workspaceId: string;
  readonly kind: ElementKind;
  readonly handle: string;
  readonly version: number;
  readonly currentVersion: number;
  readonly origin: string;
  readonly subject: 'synthetic' | 'real_person' | null;
  readonly consentStatus: string | null;
  readonly consentPermitsRender: boolean;
  readonly note: string;
  readonly updatedAt: string | null;
}

export interface ElementVersion extends ElementBody {
  readonly version: number;
  readonly note: string;
  readonly createdAt: string | null;
}

export interface Starter extends ElementBody {
  readonly handle: string;
  readonly kind: ElementKind;
  readonly style: string;
}

const PATHS = {
  list: `${API_V1}/elements`,
  one: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}`,
  versions: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/versions`,
  images: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/images`,
  sheet: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/sheet`,
  preview: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/voice/preview`,
  check: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/check`,
  consent: (id: string) => `${API_V1}/elements/${encodeURIComponent(id)}/consent`,
  builder: `${API_V1}/elements/builder`,
  fromBuilder: `${API_V1}/elements/from-builder`,
  fromPrompt: `${API_V1}/elements/from-prompt`,
  fromPhotos: `${API_V1}/elements/from-photos`,
  fromScript: `${API_V1}/elements/from-script`,
  fromProduct: `${API_V1}/elements/from-product`,
  resolve: `${API_V1}/elements/resolve`,
  starters: `${API_V1}/elements/starters`,
  starter: (handle: string) => `${API_V1}/elements/starters/${encodeURIComponent(handle)}`,
} as const;

// ── reading answers ─────────────────────────────────────────────────────────

function text(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' ? value : null;
}

function list(source: unknown, key?: string): readonly unknown[] {
  const value = key === undefined ? source : field(source, key);
  return Array.isArray(value) ? value : [];
}

function isKind(value: string | null): value is ElementKind {
  return value !== null && (ELEMENT_KINDS as readonly string[]).includes(value);
}

function toImage(raw: unknown): ElementImage | null {
  const url = text(raw, 'url');
  const view = text(raw, 'view');
  if (!url || view === null || !(VIEWS as readonly string[]).includes(view)) return null;
  return { url, view: view as View, label: text(raw, 'label') };
}

function toVoice(raw: unknown): ElementVoice | null {
  const source = text(raw, 'source');
  if (source === 'stock') {
    const model = text(raw, 'model');
    const voice = text(raw, 'voice');
    return model && voice ? { source, model, voice } : null;
  }
  if (source === 'clone') {
    const sampleUrl = text(raw, 'sampleUrl');
    return sampleUrl ? { source, sampleUrl, model: text(raw, 'model') } : null;
  }
  return null;
}

function toBody(raw: unknown): ElementBody {
  return {
    name: text(raw, 'name') ?? 'Untitled',
    description: text(raw, 'description') ?? '',
    persona: text(raw, 'persona') ?? '',
    tags: list(raw, 'tags').filter((tag): tag is string => typeof tag === 'string'),
    images: list(raw, 'images').map(toImage).filter((image): image is ElementImage => image !== null),
    voice: toVoice(field(raw, 'voice')),
    palette: list(raw, 'palette').filter((colour): colour is string => typeof colour === 'string'),
    cover: text(raw, 'cover'),
  };
}

export function toElement(raw: unknown): Element | null {
  const id = text(raw, 'id');
  const kind = text(raw, 'kind');
  const handle = text(raw, 'handle');
  if (!id || !handle || !isKind(kind)) return null;
  const subject = text(raw, 'subject');
  const version = field(raw, 'version');
  const current = field(raw, 'currentVersion');
  return {
    ...toBody(raw),
    id,
    workspaceId: text(raw, 'workspaceId') ?? '',
    kind,
    handle,
    version: typeof version === 'number' ? version : 1,
    currentVersion: typeof current === 'number' ? current : 1,
    origin: text(raw, 'origin') ?? 'manual',
    subject: subject === 'synthetic' || subject === 'real_person' ? subject : null,
    consentStatus: text(raw, 'consentStatus'),
    consentPermitsRender: field(raw, 'consentPermitsRender') !== false,
    note: text(raw, 'note') ?? '',
    updatedAt: text(raw, 'updatedAt'),
  };
}

function toVersion(raw: unknown): ElementVersion | null {
  const version = field(raw, 'version');
  if (typeof version !== 'number') return null;
  return { ...toBody(raw), version, note: text(raw, 'note') ?? '', createdAt: text(raw, 'createdAt') };
}

function toStarter(raw: unknown): Starter | null {
  const handle = text(raw, 'handle');
  const kind = text(raw, 'kind');
  if (!handle || !isKind(kind)) return null;
  return { ...toBody(raw), handle, kind, style: text(raw, 'style') ?? '' };
}

function one(data: unknown): Element {
  const element = toElement(data);
  if (element === null) throw new ApiError('internal_error', 'The element answer carried no id.');
  return element;
}

function runOf(data: unknown): LabRun {
  const run = toRun(field(data, 'run'));
  if (run === null) throw new ApiError('internal_error', 'The answer carried no run.');
  return run;
}

// ── requests ────────────────────────────────────────────────────────────────

export interface ElementQuery {
  readonly kind?: ElementKind;
  readonly q?: string;
}

export async function listElements(workspaceId: string | null, query: ElementQuery = {}, signal?: AbortSignal): Promise<Element[]> {
  const params = new URLSearchParams();
  if (query.kind) params.set('kind', query.kind);
  if (query.q?.trim()) params.set('q', query.q.trim());
  const path = params.size > 0 ? `${PATHS.list}?${params}` : PATHS.list;
  const data = await apiRequest<unknown>('GET', withWorkspace(path, workspaceId), { signal });
  return list(data).map(toElement).filter((element): element is Element => element !== null);
}

export async function getElement(id: string, signal?: AbortSignal): Promise<Element> {
  return one(await apiRequest<unknown>('GET', PATHS.one(id), { signal }));
}

export interface ImageInput {
  readonly url: string;
  readonly view: View;
  readonly label?: string;
}

export type VoiceInput = { readonly model: string; readonly voice: string } | { readonly sampleUrl: string; readonly model?: string };

export interface NewElement {
  readonly kind: ElementKind;
  readonly name: string;
  readonly handle?: string;
  readonly description?: string;
  readonly persona?: string;
  readonly tags?: readonly string[];
  readonly images?: readonly ImageInput[];
  readonly voice?: VoiceInput;
  readonly palette?: readonly string[];
  /** For a character or a voice. Unstated is a real person, which needs consent. */
  readonly subject?: 'synthetic' | 'real_person';
}

export async function createElement(body: NewElement, workspaceId: string | null): Promise<Element> {
  return one(
    await apiRequest<unknown>('POST', PATHS.list, {
      body: { ...body, ...(workspaceId ? { workspaceId } : {}) },
    }),
  );
}

export interface ElementEdit {
  readonly handle?: string;
  readonly name?: string;
  readonly description?: string;
  readonly persona?: string;
  readonly tags?: readonly string[];
  readonly images?: readonly ImageInput[];
  /** `null` removes the voice. */
  readonly voice?: VoiceInput | null;
  readonly palette?: readonly string[];
  readonly restoreVersion?: number;
  readonly note?: string;
  readonly basedOn?: number;
}

export async function editElement(id: string, edit: ElementEdit): Promise<Element> {
  return one(await apiRequest<unknown>('PATCH', PATHS.one(id), { body: edit }));
}

export async function deleteElement(id: string): Promise<void> {
  await apiRequest<unknown>('DELETE', PATHS.one(id));
}

export async function listVersions(id: string, signal?: AbortSignal): Promise<ElementVersion[]> {
  const data = await apiRequest<unknown>('GET', PATHS.versions(id), { signal });
  return list(data).map(toVersion).filter((version): version is ElementVersion => version !== null);
}

/** Add a picture, or a succeeded Lab take by item id, as the next version. */
export async function addImage(
  id: string,
  picture: { readonly url: string } | { readonly itemId: string },
  view: View = 'sheet',
  replace = false,
): Promise<Element> {
  return one(await apiRequest<unknown>('POST', PATHS.images(id), { body: { ...picture, view, replace } }));
}

/** Start the run that renders the element's model sheet. */
export async function renderSheet(id: string, options: { readonly model?: string; readonly style?: string } = {}): Promise<LabRun> {
  return runOf(await apiRequest<unknown>('POST', PATHS.sheet(id), { body: options, idempotent: true }));
}

/** Start a speech run of one line in the element's voice. */
export async function previewVoice(id: string, text?: string): Promise<LabRun> {
  return runOf(await apiRequest<unknown>('POST', PATHS.preview(id), { body: text ? { text } : {}, idempotent: true }));
}

export interface Likeness {
  readonly score: number;
  readonly consistent: boolean;
  readonly differences: readonly string[];
}

export async function checkLikeness(id: string, imageUrl: string): Promise<Likeness> {
  const data = await apiRequest<unknown>('POST', PATHS.check(id), { body: { imageUrl } });
  const score = field(data, 'score');
  return {
    score: typeof score === 'number' ? score : 0,
    consistent: field(data, 'consistent') === true,
    differences: list(data, 'differences').filter((line): line is string => typeof line === 'string'),
  };
}

export async function withdrawConsent(id: string, statement: string): Promise<void> {
  await apiRequest<unknown>('POST', PATHS.consent(id), { body: { action: 'withdraw', statement } });
}

// ── makers ──────────────────────────────────────────────────────────────────

export interface Choice {
  readonly id: string;
  readonly label: string;
}

export interface Menu {
  readonly id: string;
  readonly label: string;
  readonly most: number;
  readonly choices: readonly Choice[];
}

export async function builderMenus(signal?: AbortSignal): Promise<Menu[]> {
  const data = await apiRequest<unknown>('GET', PATHS.builder, { signal });
  return list(data, 'menus').flatMap((raw) => {
    const id = text(raw, 'id');
    const label = text(raw, 'label');
    const most = field(raw, 'most');
    if (!id || !label) return [];
    const choices = list(raw, 'choices').flatMap((choice) => {
      const choiceId = text(choice, 'id');
      const choiceLabel = text(choice, 'label');
      return choiceId && choiceLabel ? [{ id: choiceId, label: choiceLabel }] : [];
    });
    return [{ id, label, most: typeof most === 'number' ? most : 1, choices }];
  });
}

/** One choice per single menu, a list for `features`, and free notes. */
export type Brief = Readonly<Record<string, string | readonly string[]>>;

export async function castFromBuilder(
  name: string,
  brief: Brief,
  workspaceId: string | null,
): Promise<{ readonly element: Element; readonly run: LabRun }> {
  const data = await apiRequest<unknown>('POST', PATHS.fromBuilder, {
    body: { name, brief, ...(workspaceId ? { workspaceId } : {}) },
    idempotent: true,
  });
  return { element: one(field(data, 'element')), run: runOf(data) };
}

export async function elementFromPrompt(prompt: string, kind: ElementKind | null, workspaceId: string | null): Promise<Element> {
  return one(
    await apiRequest<unknown>('POST', PATHS.fromPrompt, {
      body: { prompt, ...(kind ? { kind } : {}), ...(workspaceId ? { workspaceId } : {}) },
    }),
  );
}

export async function elementFromPhotos(
  body: { readonly name: string; readonly photos: readonly string[]; readonly kind: ElementKind; readonly subject: 'synthetic' | 'real_person' },
  workspaceId: string | null,
): Promise<Element> {
  const data = await apiRequest<unknown>('POST', PATHS.fromPhotos, {
    body: { ...body, ...(workspaceId ? { workspaceId } : {}) },
  });
  return one(field(data, 'element'));
}

/** A product element from its page: made at once, filled in by a job that reads the page. */
export async function elementFromProduct(url: string, name: string, workspaceId: string | null): Promise<Element> {
  const data = await apiRequest<unknown>('POST', PATHS.fromProduct, {
    body: { url, ...(name.trim() ? { name: name.trim() } : {}), ...(workspaceId ? { workspaceId } : {}) },
  });
  return one(field(data, 'element'));
}

export interface Proposal {
  readonly kind: ElementKind;
  readonly handle: string;
  readonly name: string;
  readonly description: string;
  readonly persona: string;
  readonly tags: readonly string[];
  readonly existingId: string | null;
}

export async function proposeFromScript(script: string, workspaceId: string | null): Promise<Proposal[]> {
  const data = await apiRequest<unknown>('POST', PATHS.fromScript, {
    body: { script, ...(workspaceId ? { workspaceId } : {}) },
  });
  return list(data, 'proposals').flatMap((raw) => {
    const kind = text(raw, 'kind');
    const handle = text(raw, 'handle');
    const name = text(raw, 'name');
    if (!isKind(kind) || !handle || !name) return [];
    return [
      {
        kind,
        handle,
        name,
        description: text(raw, 'description') ?? '',
        persona: text(raw, 'persona') ?? '',
        tags: list(raw, 'tags').filter((tag): tag is string => typeof tag === 'string'),
        existingId: text(raw, 'existingId'),
      },
    ];
  });
}

export async function listStarters(signal?: AbortSignal): Promise<Starter[]> {
  const data = await apiRequest<unknown>('GET', PATHS.starters, { signal });
  return list(data).map(toStarter).filter((starter): starter is Starter => starter !== null);
}

export async function copyStarter(handle: string, workspaceId: string | null): Promise<Element> {
  return one(await apiRequest<unknown>('POST', PATHS.starter(handle), { body: workspaceId ? { workspaceId } : {} }));
}

export interface Resolved {
  readonly prompt: string;
  readonly references: readonly string[];
  readonly unknown: readonly string[];
  readonly maxReferences: number;
}

/** What a prompt's mentions become on these models, without running anything. */
export async function resolveMentions(
  prompt: string,
  options: { readonly models?: readonly string[]; readonly kind?: 'image' | 'video'; readonly references?: readonly string[] },
  workspaceId: string | null,
  signal?: AbortSignal,
): Promise<Resolved> {
  const data = await apiRequest<unknown>('POST', PATHS.resolve, {
    body: { prompt, ...options, ...(workspaceId ? { workspaceId } : {}) },
    signal,
  });
  const max = field(data, 'maxReferences');
  return {
    prompt: text(data, 'prompt') ?? prompt,
    references: list(data, 'references').filter((url): url is string => typeof url === 'string'),
    unknown: list(data, 'unknown').filter((handle): handle is string => typeof handle === 'string'),
    maxReferences: typeof max === 'number' ? max : 0,
  };
}

// ── mentions as the user types ──────────────────────────────────────────────

const HANDLE = /^[a-z][a-z0-9_]{1,31}$/;
const JOINS = /[\p{L}\p{N}_/.@+=&-]/u;

/** Whether an `@` at `at` starts a mention: not escaped, not inside a word, address or path. */
function startsMention(text: string, at: number): boolean {
  if (text[at] !== '@') return false;
  const before = text[at - 1];
  if (before === '\\') return false;
  return before === undefined || !JOINS.test(before);
}

/** Every handle a text mentions, lowercase, in order of first mention. */
export function mentionedHandles(text: string): string[] {
  const out: string[] = [];
  for (let at = 0; at < text.length; at += 1) {
    if (!startsMention(text, at)) continue;
    const word = /^[A-Za-z0-9_]*/.exec(text.slice(at + 1))?.[0] ?? '';
    const after = text[at + 1 + word.length];
    const handle = word.toLowerCase();
    if (HANDLE.test(handle) && !(after !== undefined && /[\p{L}\p{N}]/u.test(after)) && !out.includes(handle)) {
      out.push(handle);
    }
  }
  return out;
}

/** The mention being typed at the caret: the `@` and the letters after it, up to the caret. */
export function activeMention(text: string, caret: number): { readonly start: number; readonly query: string } | null {
  let at = caret - 1;
  while (at >= 0 && /[A-Za-z0-9_]/.test(text[at])) at -= 1;
  if (at < 0 || !startsMention(text, at)) return null;
  const query = text.slice(at + 1, caret);
  if (query.length > 32 || (query.length > 0 && !/^[A-Za-z]/.test(query))) return null;
  return { start: at, query: query.toLowerCase() };
}

/** Replace the mention being typed with `@handle ` and give the new caret. */
export function insertMention(text: string, start: number, caret: number, handle: string): { readonly text: string; readonly caret: number } {
  const rest = text.slice(caret).replace(/^[A-Za-z0-9_]*/, '');
  const inserted = `@${handle}${rest.startsWith(' ') ? '' : ' '}`;
  return { text: `${text.slice(0, start)}${inserted}${rest}`, caret: start + inserted.length };
}

/** Elements that match what is typed after `@`: handle first, then name, at most `limit`. */
export function suggest(elements: readonly Element[], query: string, limit = 8): Element[] {
  const q = query.toLowerCase();
  const rank = (element: Element): number => {
    if (q === '') return 0;
    if (element.handle.startsWith(q)) return 0;
    if (element.name.toLowerCase().startsWith(q)) return 1;
    if (element.handle.includes(q) || element.name.toLowerCase().includes(q)) return 2;
    return -1;
  };
  return elements
    .map((element) => ({ element, rank: rank(element) }))
    .filter((entry) => entry.rank >= 0)
    .sort((a, b) => a.rank - b.rank || a.element.handle.localeCompare(b.element.handle))
    .slice(0, limit)
    .map((entry) => entry.element);
}
