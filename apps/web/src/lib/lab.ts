/**
 * The browser's client for the Lab API: models, quotes, the Advisor, compose, runs, finish, Looks
 * and Cast & Sets. Every call goes through `apiRequest`, so the session cookie, the envelope and
 * the error types are the ones every other screen uses.
 *
 * Answers are read field by field into the types below. A field the API leaves out reads as null
 * or empty, never as a crash, because the screen has to render whatever comes back.
 *
 * The tools at the end (caption, remix, face swap and the influencer builder) are pure: their
 * fields, the checks before Run, and the body each one sends.
 */
import { count } from './analytics';
import { API_V1, ApiError, apiErrorMessage, apiPage, apiRequest, apiStream, field } from './api';
import { withWorkspace } from './workspace';
import type { BriefCardAction, BriefTurn, RunKind, DirectorKind, ImageFields, RunSettings, VideoFields } from './director';
import { CLIP_TOOL_KINDS, IMAGE_TOOL_KINDS, emptyImageFields, emptyVideoFields, toBriefEvent } from './director';

/**
 * The prefix of every Lab path. The Lab uses the public v1 paths with the session cookie, as the
 * Studio screen does. Change it here if the session API gets its own copy.
 */
export const LAB_API = API_V1;

export const LAB_PATHS = {
  models: `${LAB_API}/models`,
  quote: `${LAB_API}/models/quote`,
  advise: `${LAB_API}/lab/advise`,
  compose: `${LAB_API}/lab/compose`,
  brief: `${LAB_API}/lab/brief`,
  runs: `${LAB_API}/lab/runs`,
  run: (id: string) => `${LAB_API}/lab/runs/${encodeURIComponent(id)}`,
  finish: (itemId: string) => `${LAB_API}/lab/items/${encodeURIComponent(itemId)}/finish`,
  item: (itemId: string) => `${LAB_API}/lab/items/${encodeURIComponent(itemId)}`,
  looks: `${LAB_API}/looks`,
  look: (id: string) => `${LAB_API}/looks/${encodeURIComponent(id)}`,
  lookFromImage: `${LAB_API}/looks/from-image`,
  elements: `${LAB_API}/elements`,
  element: (id: string) => `${LAB_API}/elements/${encodeURIComponent(id)}`,
  elementSheet: (id: string) => `${LAB_API}/elements/${encodeURIComponent(id)}/sheet`,
  elementImages: (id: string) => `${LAB_API}/elements/${encodeURIComponent(id)}/images`,
} as const;

// ── reading answers ─────────────────────────────────────────────────────────

function text(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function number(source: unknown, key: string): number | null {
  const value = field(source, key);
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function array(source: unknown, key?: string): readonly unknown[] {
  const value = key === undefined ? source : field(source, key);
  return Array.isArray(value) ? value : [];
}

export type ItemStatus = 'queued' | 'running' | 'succeeded' | 'failed';

const STATUSES: ReadonlySet<string> = new Set<ItemStatus>(['queued', 'running', 'succeeded', 'failed']);

function status(source: unknown): ItemStatus | null {
  const value = text(source, 'status');
  return value !== null && STATUSES.has(value) ? (value as ItemStatus) : null;
}

/** True while the work can still change: queued or running. */
export function isActive(value: ItemStatus): boolean {
  return value === 'queued' || value === 'running';
}

export interface LabOutput {
  url: string;
  kind: 'image' | 'video' | 'audio';
  width: number | null;
  height: number | null;
  seconds: number | null;
}

/** What an item was asked to do beyond its run: the voice it speaks in, a dub's language. */
export interface ItemParams {
  voice?: string;
  /** A dub item's target language tag. */
  language?: string;
  /** True when the item speaks in a cloned voice. */
  clone?: boolean;
  /** A re-sync: the time of the frame it animated, in seconds, and the frame as an image. */
  frameSeconds?: number;
  frameUrl?: string;
}

/** One word of a caption line, timed in seconds from the start of the clip. */
export interface CaptionWord {
  text: string;
  start: number;
  end: number;
}

/**
 * One caption: its text and when it is on screen, in seconds. `words` are the transcript's own
 * timings; the API spreads the words over the line by length when they are left out.
 */
export interface CaptionLine {
  start: number;
  end: number;
  text: string;
  words?: CaptionWord[];
}

/** What a caption item heard: the spoken language when the transcriber said, and the lines. */
export interface Transcript {
  language: string | null;
  lines: CaptionLine[];
}

export interface LabItem {
  id: string;
  model: string;
  tier: string | null;
  status: ItemStatus;
  /** `metered` or `own_keys`. Items from before 2026-12-15 may be `relaxed`, the removed unlimited queue. */
  lane: string | null;
  /** The provider's receipt, in USD: what the item used of the plan, unless its lane is free. */
  providerUsd: number | null;
  seed: number | null;
  error: string | null;
  outputs: LabOutput[];
  params: ItemParams;
  /** A caption item's lines, once it has transcribed the clip. */
  transcript: Transcript | null;
  /** The caller's mark on a succeeded take. */
  liked: boolean;
  /** When a file of the take was last downloaded. */
  downloadedAt: string | null;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface LabRun {
  id: string;
  status: ItemStatus;
  kind: RunKind | null;
  prompt: string | null;
  draft: boolean;
  aspectRatio: string | null;
  seconds: number | null;
  createdAt: string | null;
  items: LabItem[];
}

const RUN_KINDS: ReadonlySet<string> = new Set<RunKind>([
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
  ...CLIP_TOOL_KINDS,
  ...IMAGE_TOOL_KINDS,
]);

/** Seconds from `key`, or from `keyMs` in milliseconds, so either spelling of a time reads. */
function seconds(source: unknown, key: string): number | null {
  const value = number(source, key);
  if (value !== null) return value;
  const ms = number(source, `${key}Ms`);
  return ms === null ? null : ms / 1000;
}

function toWord(raw: unknown): CaptionWord | null {
  const word = text(raw, 'text');
  const start = seconds(raw, 'start');
  const end = seconds(raw, 'end');
  return word === null || start === null || end === null ? null : { text: word, start, end };
}

function toLine(raw: unknown): CaptionLine | null {
  const said = text(raw, 'text');
  const start = seconds(raw, 'start');
  const end = seconds(raw, 'end');
  if (said === null || start === null || end === null) return null;
  const words = array(raw, 'words')
    .map(toWord)
    .filter((word): word is CaptionWord => word !== null);
  return { start, end, text: said, ...(words.length > 0 ? { words } : {}) };
}

function toTranscript(raw: unknown): Transcript | null {
  const lines = array(raw, 'lines')
    .map(toLine)
    .filter((line): line is CaptionLine => line !== null);
  return lines.length === 0 ? null : { language: text(raw, 'language'), lines };
}

function toParams(raw: unknown): ItemParams {
  const voice = text(raw, 'voice');
  const language = text(raw, 'language');
  const frameSeconds = number(raw, 'frameSeconds');
  const frameUrl = text(raw, 'frameUrl');
  return {
    ...(voice !== null ? { voice } : {}),
    ...(language !== null ? { language } : {}),
    ...(field(raw, 'clone') === true ? { clone: true } : {}),
    ...(frameSeconds !== null && frameSeconds >= 0 ? { frameSeconds } : {}),
    ...(frameUrl !== null ? { frameUrl } : {}),
  };
}

function toOutput(raw: unknown): LabOutput | null {
  const url = text(raw, 'url');
  if (url === null) return null;
  const said = text(raw, 'kind');
  const kind = said === 'video' || said === 'audio' ? said : 'image';
  return {
    url,
    kind,
    width: number(raw, 'width'),
    height: number(raw, 'height'),
    seconds: number(raw, 'seconds'),
  };
}

export function toItem(raw: unknown): LabItem | null {
  const id = text(raw, 'id');
  const model = text(raw, 'model');
  if (id === null || model === null) return null;
  return {
    id,
    model,
    tier: text(raw, 'tier'),
    status: status(raw) ?? 'queued',
    lane: text(raw, 'lane'),
    providerUsd: number(raw, 'providerUsd'),
    seed: number(raw, 'seed'),
    error: text(raw, 'error') ?? text(field(raw, 'error'), 'message'),
    outputs: array(raw, 'outputs')
      .map(toOutput)
      .filter((output): output is LabOutput => output !== null),
    params: toParams(field(raw, 'params')),
    transcript: toTranscript(field(raw, 'transcript')),
    liked: field(raw, 'liked') === true,
    downloadedAt: text(raw, 'downloadedAt'),
    startedAt: text(raw, 'startedAt'),
    finishedAt: text(raw, 'finishedAt'),
  };
}

/** A run's own status when it sent one, else the one its items add up to. */
function overall(items: readonly LabItem[]): ItemStatus {
  if (items.some((item) => item.status === 'running')) return 'running';
  if (items.some((item) => item.status === 'queued')) return 'queued';
  if (items.length > 0 && items.every((item) => item.status === 'failed')) return 'failed';
  return 'succeeded';
}

export function toRun(raw: unknown): LabRun | null {
  const id = text(raw, 'id');
  if (id === null) return null;
  const items = array(raw, 'items')
    .map(toItem)
    .filter((item): item is LabItem => item !== null);
  const kind = text(raw, 'kind');
  return {
    id,
    status: status(raw) ?? overall(items),
    kind: kind !== null && RUN_KINDS.has(kind) ? (kind as RunKind) : null,
    prompt: text(raw, 'prompt'),
    draft: field(raw, 'draft') === true,
    aspectRatio: text(raw, 'aspectRatio'),
    seconds: number(raw, 'seconds'),
    createdAt: text(raw, 'createdAt'),
    items,
  };
}

// ── models and quotes ───────────────────────────────────────────────────────

export interface QuoteRequest {
  model: string;
  tier?: string;
  seconds?: number;
  audio?: boolean;
  /** Images, or music tracks. */
  count?: number;
  /** Characters of text, for a speech model. */
  characters?: number;
}

export interface Quote {
  /** `metered`, `relaxed` or `own_keys`. */
  lane: string;
  /** The credits the job takes. Null with billing off. */
  credits: number | null;
  /** How many more like it fit in the month. Null when it does not count. */
  moreLikeThis: number | null;
  /** The provider cost, with billing off only. */
  costUsd: number | null;
  estimate: boolean;
}

/** The live catalog. The Lab renders from the committed copy and does not need this to start. */
export function getModels(filters: { kind?: string; tag?: string } = {}, signal?: AbortSignal): Promise<unknown> {
  const query = new URLSearchParams();
  if (filters.kind) query.set('kind', filters.kind);
  if (filters.tag) query.set('tag', filters.tag);
  const search = query.toString();
  return apiRequest<unknown>('GET', search ? `${LAB_PATHS.models}?${search}` : LAB_PATHS.models, { signal });
}

export async function quote(body: QuoteRequest, signal?: AbortSignal): Promise<Quote> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.quote, { body, signal });
  const usage = field(data, 'usage');
  return {
    lane: text(usage, 'lane') ?? 'metered',
    credits: number(usage, 'credits'),
    moreLikeThis: number(usage, 'moreLikeThis'),
    costUsd: number(usage, 'costUsd'),
    estimate: field(data, 'priceIsEstimate') === true,
  };
}

// ── the Advisor ─────────────────────────────────────────────────────────────

export interface AdviseRequest {
  prompt: string;
  kind: DirectorKind;
  seconds?: number;
  tier?: string;
  references?: number;
  budgetUsd?: number;
}

export interface AdvicePick {
  model: string;
  /** 0 to 100. */
  fit: number;
  reason: string;
  /** The provider's price, in USD. */
  usd: number | null;
}

export interface Advice {
  picks: AdvicePick[];
  budgetPick: AdvicePick | null;
  excluded: { model: string; reason: string }[];
}

function toPick(raw: unknown): AdvicePick | null {
  const model = text(raw, 'model');
  if (model === null) return null;
  const fit = number(raw, 'fit') ?? 0;
  return {
    model,
    fit: Math.max(0, Math.min(100, Math.round(fit))),
    reason: text(raw, 'reason') ?? '',
    usd: number(raw, 'usd'),
  };
}

export async function advise(body: AdviseRequest, signal?: AbortSignal): Promise<Advice> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.advise, { body, signal });
  return {
    picks: array(data, 'picks')
      .map(toPick)
      .filter((pick): pick is AdvicePick => pick !== null),
    budgetPick: toPick(field(data, 'budgetPick')),
    excluded: array(data, 'excluded').flatMap((raw) => {
      const model = text(raw, 'model');
      return model === null ? [] : [{ model, reason: text(raw, 'reason') ?? '' }];
    }),
  };
}

// ── the Brief ───────────────────────────────────────────────────────────────

export interface BriefReply {
  reply: string;
  actions: BriefCardAction[];
  /** The budget the planner read in the conversation, in USD. */
  budgetUsd: number | null;
  totalUsd: number;
  toolCalls: string[];
}

/**
 * One planner turn, streamed: `onStep` hears each step as it starts ("Checking prices"), and the
 * answer resolves at the end. A plan that fails after the stream starts throws its own message.
 */
export async function planBriefStream(
  messages: readonly BriefTurn[],
  workspaceId: string | null,
  onStep: (label: string) => void,
  signal?: AbortSignal,
): Promise<BriefReply> {
  const body = { messages, ...(workspaceId ? { workspaceId } : {}) };
  const heard: { answer: BriefReply | null; stopped: string | null } = { answer: null, stopped: null };
  await apiStream('POST', LAB_PATHS.brief, { body, signal }, (raw) => {
    const event = toBriefEvent(raw);
    if (event?.type === 'step') onStep(event.label);
    else if (event?.type === 'done') heard.answer = event;
    else if (event?.type === 'error') heard.stopped = event.message;
  });
  if (heard.answer !== null) return heard.answer;
  throw new ApiError('internal_error', heard.stopped ?? 'The plan stopped before it finished. Try again.', 503);
}

// ── compose ─────────────────────────────────────────────────────────────────

export interface ComposeRequest {
  /** Required unless `prompt` and `notes` revise a take. */
  idea?: string;
  kind: DirectorKind;
  look?: string;
  moves?: string[];
  cast?: { label: string; description: string }[];
  seconds?: number;
  /** With `notes`: the prompt of the take to do again. */
  prompt?: string;
  /** With `prompt`: what to change in the take. */
  notes?: string;
  /** The workspace whose elements the idea's `@mentions` name. */
  workspaceId?: string;
}

export interface Twist {
  level: 0 | 1 | 2 | 3;
  label: string;
  why: string;
  raise: string;
}

/** One cast member as compose wrote it. `label` names an attached reference when it has one. */
export interface ComposedCast {
  label: string | null;
  role: string;
  description: string;
  voice: string;
}

export interface Composed {
  /** The video fields with an empty cast: the cast is in `cast`, with its labels. */
  video: VideoFields;
  image: ImageFields;
  cast: ComposedCast[];
  prompt: string | null;
  twist: Twist | null;
}

function own(source: unknown, ...keys: string[]): string {
  for (const key of keys) {
    const found = text(source, key);
    if (found !== null) return found;
  }
  return '';
}

function toTwist(raw: unknown): Twist | null {
  const level = number(raw, 'level');
  if (level === null) return null;
  const clamped = Math.max(0, Math.min(3, Math.round(level))) as Twist['level'];
  return { level: clamped, label: own(raw, 'label'), why: own(raw, 'why'), raise: own(raw, 'raise') };
}

export async function compose(body: ComposeRequest, signal?: AbortSignal): Promise<Composed> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.compose, { body, signal });
  const fields = field(data, 'fields');
  const sound = field(fields, 'sound');

  const cast = array(fields, 'cast').flatMap((raw): ComposedCast[] => {
    const entry = {
      label: text(raw, 'label'),
      role: own(raw, 'role', 'name'),
      description: own(raw, 'description'),
      voice: own(raw, 'voice'),
    };
    return entry.role === '' && entry.description === '' && entry.voice === '' ? [] : [entry];
  });

  const video: VideoFields = {
    ...emptyVideoFields(),
    goal: own(fields, 'goal'),
    set: own(fields, 'set'),
    beats: array(fields, 'beats').flatMap((raw) => {
      const action = own(raw, 'action', 'text');
      return action === '' ? [] : [{ at: own(raw, 'at', 'time'), action }];
    }),
    look: own(fields, 'look'),
    camera: own(fields, 'camera'),
    dialogue: own(sound, 'dialogue') || own(fields, 'dialogue'),
    sfx: own(sound, 'sfx') || own(fields, 'sfx'),
    music: own(sound, 'music') || own(fields, 'music'),
    continuity: own(fields, 'continuity'),
  };

  const image: ImageFields = {
    ...emptyImageFields(),
    shot: own(fields, 'shot'),
    subject: own(fields, 'subject', 'subjectAction', 'subject_action'),
    place: own(fields, 'place'),
    light: own(fields, 'light'),
    surface: own(fields, 'surface'),
    mood: own(fields, 'mood'),
  };

  return { video, image, cast, prompt: text(data, 'prompt'), twist: toTwist(field(data, 'twist')) };
}

// ── runs ────────────────────────────────────────────────────────────────────

/** One line of a multi-speaker speech run. */
export interface SpeechTurn {
  speaker: string;
  text: string;
  voice?: string;
  instructions?: string;
}

/**
 * The body of `POST /lab/runs`. The API refuses a field the run's kind does not use, so each kind
 * sends only its own.
 */
export interface RunRequest {
  kind: RunKind;
  /** Required except for voice change, dub, lip-sync and speech in turns. */
  prompt?: string;
  /** Left out for a clip tool, which runs no model. */
  models?: string[];
  draft?: boolean;
  tier?: string;
  seconds?: number;
  aspectRatio?: string;
  audio?: boolean;
  count?: number;
  seed?: number;
  references?: string[];
  firstFrame?: string;
  lastFrame?: string;
  sourceVideoUrl?: string;
  /** Speech, voice change and dub: a stock voice for every model that lists it. */
  voice?: string;
  /** Speech and voice change: a stock voice per model id. */
  voices?: Record<string, string>;
  /** Speech and voice change: tone, pace, emotion. */
  instructions?: string;
  /** Speech and voice change: a recording of one speaker to clone. */
  voiceUrl?: string;
  turns?: SpeechTurn[];
  /** Voice change and dub: a recording to work on, where `sourceVideoUrl` is a clip. */
  sourceAudioUrl?: string;
  sourceLanguage?: string;
  /** Dub: target language tags, one item each. */
  languages?: string[];
  cloneVoice?: boolean;
  subtitles?: boolean;
  /** Music: genre and instruments. */
  style?: string;
  bpm?: number;
  key?: string;
  /** Lip-sync and re-sync: the recording the face speaks. Join: a track mixed under the clips. */
  audioUrl?: string;
  /** Re-sync: the recording's length in seconds, where `seconds` is the clip's. */
  audioSeconds?: number;
  /** Lip-sync and re-sync: a script to voice first, in place of `audioUrl`. */
  script?: string;
  /** Lip-sync and re-sync: the speech model that voices `script`, in the stock `voice`. */
  speechModel?: string;
  /** Re-sync: the time of the frame to animate. Left out, the worker picks the best frame. */
  frameSeconds?: number;
  /** Dub: re-sync the lips of a one-speaker clip to each language. */
  resyncLips?: boolean;
  /** Remix: a character performs the clip's motion, or a thing in it is swapped. Sound: the sound
   * pulled out as an MP3, or taken off. */
  mode?: RemixMode | 'extract' | 'remove';
  /** Face swap: the person running it accepted {@link FACESWAP_CONSENT}. */
  consent?: boolean;
  /** Caption: how the burned lines look. */
  captions?: CaptionLook;
  /** Caption: the lines to burn. With them nothing is transcribed and the item is free. */
  lines?: CaptionLine[];
  /** Trim: the cut, in seconds from the start of the clip. */
  start?: number;
  end?: number;
  /** Reframe: cut the frame out (`crop`) or fit the whole clip over a blurred fill (`pad`). */
  fit?: 'crop' | 'pad';
  /** Reframe with `crop`: where the frame sits across the clip, 0 the left edge, 1 the right. */
  position?: number;
  /** Speed: 0.5 to 2 times as fast. */
  speed?: number;
  /** Grade: the colour preset. Relight: the light. */
  preset?: string;
  /** Join: 2 to 10 clip URLs, in the order they play. */
  clips?: string[];
  /** Join with `audioUrl`: end each clip on a beat of the track. */
  onBeat?: boolean;
  /** Cutout, relight and expand: the picture to work on. */
  sourceImageUrl?: string;
  workspaceId?: string;
}

/** A run the API accepted. It reads as a fresh run when the answer left the items out. */
function accepted(data: unknown): LabRun {
  const run = toRun(data);
  if (run === null) throw new ApiError('internal_error', 'The run answer carried no id.');
  return run;
}

export async function startRun(body: RunRequest, idempotencyKey?: string): Promise<LabRun> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.runs, {
    body,
    idempotencyKey,
    idempotent: idempotencyKey === undefined,
  });
  count('make', { with: 'create' });
  return accepted(data);
}

export async function getRun(id: string, signal?: AbortSignal): Promise<LabRun> {
  return accepted(await apiRequest<unknown>('GET', LAB_PATHS.run(id), { signal }));
}

export interface RunPage {
  runs: LabRun[];
  /** True when the page came back full, so a next page may exist. */
  more: boolean;
}

export async function listRuns(
  page: number,
  limit: number,
  workspaceId: string | null,
  signal?: AbortSignal,
): Promise<RunPage> {
  const path = withWorkspace(`${LAB_PATHS.runs}?page=${page}&limit=${limit}`, workspaceId);
  const data = await apiRequest<unknown>('GET', path, { signal });
  const list = Array.isArray(data) ? data : array(data, 'runs').length > 0 ? array(data, 'runs') : array(data, 'items');
  const runs = list.map(toRun).filter((run): run is LabRun => run !== null);
  return { runs, more: runs.length >= limit };
}

/** One page of the history, and where the next one starts. */
export interface HistoryPage {
  runs: LabRun[];
  /** Every run that passes the filters, on every page. */
  total: number | null;
  /** `pagination.nextCursor`: null on the last page. */
  next: string | null;
}

/** `GET /lab/runs` with a query string from `runsQueryString`. */
export async function listHistory(query: string, workspaceId: string | null, signal?: AbortSignal): Promise<HistoryPage> {
  const { data, pagination } = await apiPage<unknown>(withWorkspace(`${LAB_PATHS.runs}${query}`, workspaceId), { signal });
  return {
    runs: array(data).map(toRun).filter((run): run is LabRun => run !== null),
    total: number(pagination, 'total'),
    next: text(pagination, 'nextCursor'),
  };
}

/** `PATCH /lab/items/{id}`: like a take, take the like back, or record a download. */
export async function markItem(itemId: string, body: { liked?: boolean; downloaded?: true }): Promise<LabItem | null> {
  return toItem(await apiRequest<unknown>('PATCH', LAB_PATHS.item(itemId), { body }));
}

export async function finishItem(
  itemId: string,
  body: { tier?: string; upscale?: boolean },
  idempotencyKey?: string,
): Promise<LabRun> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.finish(itemId), {
    body,
    idempotencyKey,
    idempotent: idempotencyKey === undefined,
  });
  return accepted(data);
}

// ── Looks ───────────────────────────────────────────────────────────────────

export interface SavedLook {
  id: string;
  name: string;
  summary: string;
  prompt: string;
  palette: [string, string, string];
}

const HEX = /^#[0-9a-f]{3,8}$/i;

export function toLook(raw: unknown): SavedLook | null {
  const prompt = text(raw, 'prompt');
  if (prompt === null) return null;
  const colours = array(raw, 'palette').filter(
    (value): value is string => typeof value === 'string' && HEX.test(value),
  );
  const fill = colours.length > 0 ? colours : ['#808080'];
  return {
    id: text(raw, 'id') ?? '',
    name: text(raw, 'name') ?? 'Untitled look',
    summary: text(raw, 'summary') ?? '',
    prompt,
    palette: [fill[0], fill[1] ?? fill[0], fill[2] ?? fill[1] ?? fill[0]],
  };
}

function looksOf(data: unknown): SavedLook[] {
  const list = Array.isArray(data) ? data : array(data, 'looks');
  return list.map(toLook).filter((look): look is SavedLook => look !== null && look.id !== '');
}

export async function listLooks(workspaceId: string | null, signal?: AbortSignal): Promise<SavedLook[]> {
  return looksOf(await apiRequest<unknown>('GET', withWorkspace(LAB_PATHS.looks, workspaceId), { signal }));
}

export async function saveLook(
  look: Omit<SavedLook, 'id'>,
  workspaceId: string | null,
): Promise<SavedLook> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.looks, {
    body: { ...look, ...(workspaceId ? { workspaceId } : {}) },
  });
  const saved = toLook(data);
  if (saved === null || saved.id === '') throw new ApiError('internal_error', 'The look answer carried no id.');
  return saved;
}

export async function deleteLook(id: string): Promise<void> {
  await apiRequest<unknown>('DELETE', LAB_PATHS.look(id));
}

/** A look written from a reference image. It has an id when the API saved it as well. */
export async function lookFromImage(imageUrl: string, signal?: AbortSignal): Promise<SavedLook> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.lookFromImage, { body: { imageUrl }, signal });
  const look = toLook(field(data, 'look') ?? data);
  if (look === null) throw new ApiError('internal_error', 'The look answer carried no prompt.');
  return look;
}

// ── Cast & Sets ─────────────────────────────────────────────────────────────

/**
 * The workspace's elements, as the Lab attaches them: a picture (or a recording) with a name.
 * `lib/elements.ts` has the full element; this is what Cast & Sets and the tools need of one.
 */
export type ReferenceKind = 'character' | 'location' | 'prop' | 'product' | 'outfit' | 'voice' | 'style';

const REFERENCE_KINDS: ReadonlySet<string> = new Set<ReferenceKind>(['character', 'location', 'prop', 'product', 'outfit', 'voice', 'style']);

export interface Reference {
  id: string;
  kind: ReferenceKind;
  label: string;
  /** How a prompt calls it: `@handle`. */
  handle: string;
  description: string;
  imageUrl: string | null;
  audioUrl: string | null;
}

/** An element answer, read as a reference: its name, cover picture and recording. */
export function toReference(raw: unknown): Reference | null {
  const id = text(raw, 'id');
  const kind = text(raw, 'kind');
  if (id === null || kind === null || !REFERENCE_KINDS.has(kind)) return null;
  const voice = field(raw, 'voice');
  return {
    id,
    kind: kind as ReferenceKind,
    label: text(raw, 'name') ?? text(raw, 'label') ?? 'Untitled',
    handle: text(raw, 'handle') ?? '',
    description: text(raw, 'description') ?? '',
    imageUrl: text(raw, 'cover') ?? text(raw, 'imageUrl'),
    audioUrl: text(voice, 'sampleUrl') ?? text(raw, 'audioUrl'),
  };
}

export async function listReferences(workspaceId: string | null, signal?: AbortSignal): Promise<Reference[]> {
  const data = await apiRequest<unknown>('GET', withWorkspace(LAB_PATHS.elements, workspaceId), { signal });
  const list = Array.isArray(data) ? data : array(data, 'elements');
  return list.map(toReference).filter((ref): ref is Reference => ref !== null);
}

export interface NewReference {
  kind: ReferenceKind;
  label: string;
  description: string;
  imageUrl?: string;
  audioUrl?: string;
}

/**
 * Save a picture or a recording as a new element. The Lab saves invented characters only: a real
 * person needs their consent, which Cast records.
 */
export async function saveReference(body: NewReference, workspaceId: string | null): Promise<Reference> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.elements, {
    body: {
      kind: body.kind,
      name: body.label,
      description: body.description,
      ...(body.imageUrl ? { images: [{ url: body.imageUrl, view: 'sheet' }] } : {}),
      ...(body.audioUrl ? { voice: { sampleUrl: body.audioUrl } } : {}),
      subject: 'synthetic',
      ...(workspaceId ? { workspaceId } : {}),
    },
  });
  const saved = toReference(data);
  if (saved === null) throw new ApiError('internal_error', 'The element answer carried no id.');
  return saved;
}

export async function deleteReference(id: string): Promise<void> {
  await apiRequest<unknown>('DELETE', LAB_PATHS.element(id));
}

export interface SheetRequest {
  kind: 'character' | 'location' | 'prop';
  /** The element's name, printed on the sheet. */
  name: string;
  description: string;
  model?: string;
  photoUrl?: string;
  /** With a photo: the person says it shows an invented character, not a real person. */
  invented?: boolean;
  workspaceId?: string;
}

/**
 * Make the element a sheet is of, then start `count` sheet runs on it. A take is kept with
 * {@link keepSheet}. A photo of a real person is refused: their consent is recorded in Cast.
 */
export async function makeSheets(request: SheetRequest, count = 1): Promise<{ readonly element: Reference; readonly runs: LabRun[] }> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.elements, {
    body: {
      kind: request.kind,
      name: request.name,
      description: request.description,
      ...(request.photoUrl ? { images: [{ url: request.photoUrl, view: 'photo' }] } : {}),
      subject: request.photoUrl && !request.invented ? 'real_person' : 'synthetic',
      ...(request.workspaceId ? { workspaceId: request.workspaceId } : {}),
    },
  });
  const element = toReference(data);
  if (element === null) throw new ApiError('internal_error', 'The element answer carried no id.');
  const runs: LabRun[] = [];
  for (let index = 0; index < count; index += 1) {
    const started = await apiRequest<unknown>('POST', LAB_PATHS.elementSheet(element.id), {
      body: request.model ? { model: request.model } : {},
      idempotent: true,
    });
    runs.push(accepted(field(started, 'run')));
  }
  return { element, runs };
}

/** Keep a sheet take as the element's sheet. */
export async function keepSheet(elementId: string, url: string): Promise<Reference> {
  const data = await apiRequest<unknown>('POST', LAB_PATHS.elementImages(elementId), {
    body: { url, view: 'sheet', replace: true },
  });
  const saved = toReference(data);
  if (saved === null) throw new ApiError('internal_error', 'The element answer carried no id.');
  return saved;
}

// ── messages ────────────────────────────────────────────────────────────────

/**
 * The sentence a person reads when a Lab call fails. A 404 means the Lab service is not there,
 * which the shared wording would call a missing job.
 */
export function labErrorMessage(error: unknown, action: 'run' | 'read' = 'read'): string {
  if (error instanceof ApiError) {
    if (error.type === 'not_found') {
      return action === 'run'
        ? 'The Lab service is not live yet, so nothing ran.'
        : 'The Lab service is not live yet. The model list and prices still work.';
    }
    if (error.type === 'usage_limit_reached') {
      return "This run needs more credits than are left this month. Nothing ran.";
    }
    if (error.type === 'rate_limited' && action === 'run') {
      return error.retryAfterSeconds
        ? `Too many jobs are waiting. Try again in ${error.retryAfterSeconds} seconds.`
        : 'Too many jobs are waiting. Try again when some finish.';
    }
    if (error.type === 'invalid_input' && error.message.length > 0 && action === 'run') {
      return error.message;
    }
  }
  return apiErrorMessage(error);
}

// ── tools: caption ──────────────────────────────────────────────────────────

export type CaptionStyle =
  | 'highlight'
  | 'pop'
  | 'bounce'
  | 'typewriter'
  | 'outline'
  | 'box'
  | 'glass'
  | 'gradient'
  | 'neon'
  | 'minimal';

export type CaptionPosition = 'bottom' | 'middle' | 'top';

export type CaptionSize = 's' | 'm' | 'l';

/** How burned captions look: the `captions` field of a caption run. Colours are `#rrggbb`. */
export interface CaptionLook {
  style: CaptionStyle;
  position: CaptionPosition;
  size: CaptionSize;
  /** The text colour. */
  color: string;
  /** The second colour: the spoken word, the box, the glow or the gradient's end. */
  accent: string;
}

export interface CaptionStyleInfo {
  id: CaptionStyle;
  name: string;
  summary: string;
  /** The text and accent colours the style starts with. */
  color: string;
  accent: string;
  /** True when the style follows the speech one word at a time. */
  timed: boolean;
}

/** The ten styles, in the order the picker shows them. Colours mirror `SubtitleStyle::colours`. */
export const CAPTION_STYLES: readonly CaptionStyleInfo[] = [
  { id: 'highlight', name: 'Highlight', summary: 'The whole line, the spoken word in the accent.', color: '#ffffff', accent: '#ffd400', timed: true },
  { id: 'pop', name: 'Pop', summary: 'Words appear one at a time with a small pop.', color: '#ffffff', accent: '#ff4fa3', timed: true },
  { id: 'bounce', name: 'Bounce', summary: 'The line rises in. The spoken word grows and settles.', color: '#ffffff', accent: '#ffd400', timed: true },
  { id: 'typewriter', name: 'Typewriter', summary: 'Words type out in a monospaced face.', color: '#ffffff', accent: '#000000', timed: true },
  { id: 'outline', name: 'Outline', summary: 'Bold text with a heavy outline.', color: '#ffffff', accent: '#000000', timed: false },
  { id: 'box', name: 'Box', summary: 'Text on a solid box.', color: '#ffffff', accent: '#111111', timed: false },
  { id: 'glass', name: 'Glass', summary: 'Dark text on a soft, see-through panel.', color: '#111111', accent: '#ffffff', timed: false },
  { id: 'gradient', name: 'Gradient', summary: 'Letters shade from the text colour to the accent.', color: '#ffe259', accent: '#ff4fa3', timed: false },
  { id: 'neon', name: 'Neon', summary: 'Text with a coloured glow.', color: '#ffffff', accent: '#2ee6ff', timed: false },
  { id: 'minimal', name: 'Minimal', summary: 'Small plain text with a soft shadow.', color: '#ffffff', accent: '#000000', timed: false },
];

/** A style at its own colours, at the bottom, medium size. */
export function captionLook(style: CaptionStyle = 'highlight'): CaptionLook {
  const info = CAPTION_STYLES.find((entry) => entry.id === style) ?? CAPTION_STYLES[0];
  return { style: info.id, position: 'bottom', size: 'm', color: info.color, accent: info.accent };
}

/** Whether `value` is a `#rrggbb` colour, the only form the API takes. */
export function isHexColour(value: string): boolean {
  return /^#[0-9a-f]{6}$/i.test(value);
}

/** The most lines one caption run burns. Mirrors `looptake_core::subtitles::MAX_LINES`. */
export const MAX_CAPTION_LINES = 600;

/** The longest line, in characters. Mirrors `MAX_LINE_CHARS`. */
export const MAX_CAPTION_CHARS = 200;

/** Seconds kept to the millisecond, so a time survives being sent and read back. */
function ms(value: number): number {
  return Math.round(Math.max(0, value) * 1000) / 1000;
}

function wordsOf(said: string): string[] {
  return said.trim().split(/\s+/).filter(Boolean);
}

/** True when a line's own word times still spell its text and fit inside it, in order. */
function wordsFit(line: CaptionLine): boolean {
  const said = wordsOf(line.text);
  const words = line.words ?? [];
  return (
    words.length > 0 &&
    words.length === said.length &&
    words.every((word, index) => word.text.trim() === said[index]) &&
    words.every((word, index) => index === 0 || words[index - 1].end <= word.start) &&
    words.every((word) => word.start >= line.start && word.end <= line.end && word.end > word.start)
  );
}

/** The line with its words only when they still fit, as the API would read them. */
function keepFitting(line: CaptionLine): CaptionLine {
  const { words, ...rest } = line;
  return words !== undefined && wordsFit(line) ? { ...rest, words } : rest;
}

/**
 * Word times for a line: its own when they fit, else spread over the line by length. Mirrors
 * `SubtitleLine::timed_words`, so a preview lights the word the burn will.
 */
export function timedWords(line: CaptionLine): CaptionWord[] {
  if (wordsFit(line)) return line.words ?? [];
  const said = wordsOf(line.text);
  const total = said.reduce((sum, word) => sum + [...word].length, 0);
  const span = Math.max(0, line.end - line.start);
  let seen = 0;
  return said.map((word) => {
    const start = line.start + (total === 0 ? 0 : (span * seen) / total);
    seen += [...word].length;
    return { text: word, start: ms(start), end: ms(line.start + (total === 0 ? span : (span * seen) / total)) };
  });
}

/**
 * Line `index` cut in two before word `at` (the middle when left out). The cut falls between the
 * two words' times, so each half shows while its own words are said.
 */
export function splitLine(lines: readonly CaptionLine[], index: number, at?: number): CaptionLine[] {
  const line = lines[index];
  const said = line ? wordsOf(line.text) : [];
  if (!line || said.length < 2) return [...lines];
  const cut = Math.min(said.length - 1, Math.max(1, Math.trunc(at ?? Math.ceil(said.length / 2))));
  const timed = timedWords(line);
  const own = wordsFit(line);
  const first: CaptionLine = {
    start: line.start,
    end: timed[cut - 1].end,
    text: said.slice(0, cut).join(' '),
    ...(own ? { words: timed.slice(0, cut) } : {}),
  };
  const second: CaptionLine = {
    start: timed[cut].start,
    end: line.end,
    text: said.slice(cut).join(' '),
    ...(own ? { words: timed.slice(cut) } : {}),
  };
  return [...lines.slice(0, index), first, second, ...lines.slice(index + 1)];
}

/** Line `index` and the one after it as one line, from the first start to the last end. */
export function mergeLines(lines: readonly CaptionLine[], index: number): CaptionLine[] {
  const first = lines[index];
  const second = lines[index + 1];
  if (!first || !second) return [...lines];
  const merged = keepFitting({
    start: Math.min(first.start, second.start),
    end: Math.max(first.end, second.end),
    text: [first.text.trim(), second.text.trim()].filter(Boolean).join(' '),
    ...(first.words && second.words && wordsFit(first) && wordsFit(second)
      ? { words: [...first.words, ...second.words] }
      : {}),
  });
  return [...lines.slice(0, index), merged, ...lines.slice(index + 2)];
}

/** Line `index` shown from a new start or until a new end. Word times that no longer fit go. */
export function retimeLine(
  lines: readonly CaptionLine[],
  index: number,
  times: { start?: number; end?: number },
): CaptionLine[] {
  const line = lines[index];
  if (!line) return [...lines];
  const next = keepFitting({
    ...line,
    ...(times.start !== undefined && Number.isFinite(times.start) ? { start: ms(times.start) } : {}),
    ...(times.end !== undefined && Number.isFinite(times.end) ? { end: ms(times.end) } : {}),
  });
  return lines.map((entry, place) => (place === index ? next : entry));
}

/** Line `index` with new text, as typed. Its word times stay only while they still spell it. */
export function editLine(lines: readonly CaptionLine[], index: number, said: string): CaptionLine[] {
  const line = lines[index];
  if (!line) return [...lines];
  const next = keepFitting({ ...line, text: said });
  return lines.map((entry, place) => (place === index ? next : entry));
}

/** Seconds a new line lasts. */
const NEW_LINE_SECONDS = 2;

/** A blank line after the last one, cut short at the clip's end when that is known. */
export function addLine(lines: readonly CaptionLine[], clipSeconds?: number): CaptionLine[] {
  const last = lines[lines.length - 1];
  const start = last ? last.end : 0;
  const end = clipSeconds !== undefined && clipSeconds > start ? Math.min(clipSeconds, start + NEW_LINE_SECONDS) : start + NEW_LINE_SECONDS;
  return [...lines, { start: ms(start), end: ms(end), text: '' }];
}

/**
 * The first reason these lines cannot be burned, with the line it is about (-1 for the set), or
 * null. No lines is fine: the run transcribes the clip instead.
 */
export function checkLines(
  lines: readonly CaptionLine[],
  clipSeconds?: number,
): { index: number; message: string } | null {
  if (lines.length > MAX_CAPTION_LINES) return { index: -1, message: `Burn ${MAX_CAPTION_LINES} lines at most.` };
  for (const [index, line] of lines.entries()) {
    const n = index + 1;
    const said = line.text.trim();
    if (said === '') return { index, message: `Line ${n} has no text.` };
    if ([...said].length > MAX_CAPTION_CHARS) {
      return { index, message: `Line ${n} is longer than ${MAX_CAPTION_CHARS} characters.` };
    }
    if (!Number.isFinite(line.start) || !Number.isFinite(line.end) || line.end <= line.start) {
      return { index, message: `Line ${n} ends before it starts.` };
    }
    if (clipSeconds !== undefined && line.start >= clipSeconds) {
      return { index, message: `Line ${n} starts after the clip ends.` };
    }
    const previous = lines[index - 1];
    if (previous && line.start < previous.end - 0.0005) {
      return { index, message: `Line ${n} starts before line ${n - 1} ends.` };
    }
  }
  return null;
}

/** Lines as the API takes them: text trimmed, times to the millisecond, words only when they fit. */
export function cleanLines(lines: readonly CaptionLine[]): CaptionLine[] {
  return lines.map((line) => keepFitting({ ...line, text: line.text.trim(), start: ms(line.start), end: ms(line.end) }));
}

/** `3.42` → `0:03.42`, `65.1` → `1:05.10`: minutes, seconds and hundredths. */
export function formatTime(value: number): string {
  const hundredths = Math.round(Math.max(0, value) * 100);
  const minutes = Math.floor(hundredths / 6000);
  const rest = (hundredths % 6000) / 100;
  return `${minutes}:${rest.toFixed(2).padStart(5, '0')}`;
}

/** `1:05.1`, `65.1`, `0:03` → seconds. Null for anything else. */
export function parseTime(typed: string): number | null {
  const match = /^(?:(\d{1,3}):)?(\d{1,4}(?:\.\d{0,3})?)$/.exec(typed.trim());
  if (!match) return null;
  const minutes = match[1] === undefined ? 0 : Number(match[1]);
  const secs = Number(match[2]);
  if (match[1] !== undefined && secs >= 60) return null;
  return ms(minutes * 60 + secs);
}

/** A caption item's transcript, the run it came from, and the clip it heard. */
export interface FoundTranscript {
  runId: string;
  itemId: string;
  /** The clip the run captioned, when the screen knows it. */
  source: string | null;
  transcript: Transcript;
}

/** The first caption run in `runs` (newest first) with a transcript, or null. */
export function findTranscript(
  runs: readonly (LabRun | null | undefined)[],
  sourceOf: (runId: string) => string | null,
): FoundTranscript | null {
  for (const run of runs) {
    if (!run || run.kind !== 'caption') continue;
    const item = run.items.find((entry) => entry.transcript !== null);
    if (item?.transcript) return { runId: run.id, itemId: item.id, source: sourceOf(run.id), transcript: item.transcript };
  }
  return null;
}

// ── tools: remix, face swap, and what all three send ────────────────────────

export type RemixMode = 'motion' | 'swap';

/** The consent a face swap stores with the run, word for word. */
export const FACESWAP_CONSENT =
  'I have the right to use this face. I will not use it to impersonate or mislead anyone.';

/** The run kinds that work on a clip with the fields below. */
export type ToolKind = 'caption' | 'remix' | 'faceswap';

export const TOOL_KINDS: readonly ToolKind[] = ['caption', 'remix', 'faceswap'];

export function isToolKind(kind: RunKind): kind is ToolKind {
  return (TOOL_KINDS as readonly string[]).includes(kind);
}

/**
 * The longest source clip each tool takes, in seconds. Mirrors `looptake_core::lab`'s
 * `MAX_CAPTION_SECONDS` and `MAX_REMIX_SECONDS`.
 */
export const TOOL_MAX_SECONDS: Readonly<Record<ToolKind, number>> = { caption: 300, remix: 30, faceswap: 30 };

/** What caption, remix and face swap ask for besides the source clip, which all three share. */
export interface ToolFields {
  look: CaptionLook;
  /** Lines to burn. With none, the run transcribes the clip first. */
  lines: CaptionLine[];
  /** The caption item the lines came from, so its transcript loads once. */
  linesFrom: string | null;
  /** The spoken language tag. Empty lets the transcriber detect it. */
  language: string;
  remix: RemixMode;
  /** Motion transfer: the picture of the character who performs the clip. */
  character: string;
  /** Motion transfer: extra direction. Optional. */
  direction: string;
  /** Objects swap: what to swap. */
  instruction: string;
  /** Objects swap: a picture of the new thing. Optional. */
  thing: string;
  /** Face swap: the picture of the face. */
  face: string;
  consent: boolean;
}

export const EMPTY_TOOLS: ToolFields = {
  look: captionLook(),
  lines: [],
  linesFrom: null,
  language: '',
  remix: 'motion',
  character: '',
  direction: '',
  instruction: '',
  thing: '',
  face: '',
  consent: false,
};

/** True for an absolute https URL, which is what the API fetches. */
export function https(value: string): boolean {
  try {
    return new URL(value.trim()).protocol === 'https:';
  } catch {
    return false;
  }
}

/**
 * Whole seconds of a clip or recording, for the length fields: the length the browser read from
 * the file, else the asset's measured `durationMs`. Rounded up, and a read a millisecond past a
 * whole second counts as that second. Null when neither is known.
 */
export function clipLength(fileSeconds: number | null, durationMs: number | null): number | null {
  const seconds =
    fileSeconds !== null && Number.isFinite(fileSeconds) && fileSeconds > 0
      ? fileSeconds
      : durationMs !== null && Number.isFinite(durationMs) && durationMs > 0
        ? durationMs / 1000
        : null;
  return seconds === null ? null : Math.max(1, Math.ceil(seconds - 0.001));
}

/** The pictures a tool sends as `references`. */
function pictures(kind: ToolKind, tools: ToolFields): string[] {
  if (kind === 'faceswap') return [tools.face.trim()];
  if (kind === 'remix') {
    const picture = tools.remix === 'motion' ? tools.character.trim() : tools.thing.trim();
    return picture === '' ? [] : [picture];
  }
  return [];
}

/** The settings a tool is priced and its models checked with. */
export function toolSettings(
  kind: ToolKind,
  tools: ToolFields,
  seconds: number | undefined,
  resolution?: string,
): RunSettings {
  if (kind === 'caption') return { kind, seconds, lines: tools.lines.length > 0 };
  return {
    kind,
    seconds,
    ...(resolution ? { resolution } : {}),
    references: pictures(kind, tools).length,
    ...(kind === 'remix' ? { remix: tools.remix } : {}),
  };
}

/** Why a tool cannot run yet, or null. `seconds` is the clip length as typed, null when blank. */
export function toolBlocked(
  kind: ToolKind,
  tools: ToolFields,
  source: { url: string; seconds: number | null },
): string | null {
  if (!https(source.url)) return 'Add the source clip URL.';
  const max = TOOL_MAX_SECONDS[kind];
  const length = source.seconds;
  if (length === null || !Number.isInteger(length) || length < 1 || length > max) {
    return `Set the clip length: 1 to ${max} seconds.`;
  }
  if (kind === 'caption') return checkLines(tools.lines, length)?.message ?? null;
  if (kind === 'faceswap') {
    if (!https(tools.face)) return 'Add the picture of the face.';
    if (!tools.consent) return 'Confirm you have the right to use this face.';
    return null;
  }
  if (tools.remix === 'motion') return https(tools.character) ? null : 'Add the picture of the character.';
  if (tools.instruction.trim() === '') return 'Say what to swap.';
  if (tools.thing.trim() !== '' && !https(tools.thing)) {
    return 'The picture of the new thing needs a full https:// link.';
  }
  return null;
}

/** The body of `POST /lab/runs` for a tool: exactly the fields its kind uses. */
export function toolBody(
  kind: ToolKind,
  tools: ToolFields,
  source: { url: string; seconds: number },
  models: string[],
  options: { tier?: string; workspaceId?: string | null } = {},
): RunRequest {
  const base = {
    kind,
    models,
    sourceVideoUrl: source.url.trim(),
    seconds: source.seconds,
    ...(options.workspaceId ? { workspaceId: options.workspaceId } : {}),
  };
  if (kind === 'caption') {
    return {
      ...base,
      captions: { ...tools.look },
      ...(tools.lines.length > 0 ? { lines: cleanLines(tools.lines) } : {}),
      ...(tools.language !== '' ? { sourceLanguage: tools.language } : {}),
    };
  }
  const sent = pictures(kind, tools);
  const tier = options.tier ? { tier: options.tier } : {};
  if (kind === 'faceswap') return { ...base, ...tier, references: sent, consent: true };
  const prompt = (tools.remix === 'motion' ? tools.direction : tools.instruction).trim();
  return {
    ...base,
    ...tier,
    mode: tools.remix,
    ...(prompt !== '' ? { prompt } : {}),
    ...(sent.length > 0 ? { references: sent } : {}),
  };
}

// ── tools: the influencer builder ───────────────────────────────────────────

export type CharacterType = 'natural' | 'bold' | 'extreme';

/** One option of a trait: what the chip says and the words the description uses. */
export interface Trait {
  id: string;
  label: string;
  words: string;
}

export interface CharacterTypeInfo {
  id: CharacterType;
  label: string;
  summary: string;
  words: string;
}

export const CHARACTER_TYPES: readonly CharacterTypeInfo[] = [
  {
    id: 'natural',
    label: 'Natural',
    summary: 'A person you could meet. Real skin, everyday styling.',
    words: 'A realistic, natural-looking person with real skin texture, everyday styling and light makeup.',
  },
  {
    id: 'bold',
    label: 'Bold',
    summary: 'Styled to stand out. Strong features, statement hair and makeup.',
    words: 'A striking, fashion-forward person with strong features and statement hair and makeup.',
  },
  {
    id: 'extreme',
    label: 'Extreme',
    summary: 'Stylized and unreal. Surreal colours and proportions.',
    words: 'An exaggerated, stylized character with surreal colours and proportions, clearly not a real person.',
  },
];

function traits(list: readonly (readonly [string, string])[]): Trait[] {
  return list.map(([label, words]) => ({ id: label.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, ''), label, words }));
}

/** The traits a character is built from. Skin tones carry a swatch colour for the picker. */
export const INFLUENCER_TRAITS = {
  gender: traits([
    ['Woman', 'woman'],
    ['Man', 'man'],
    ['Non-binary', 'non-binary person'],
  ]),
  age: traits([
    ['20s', 'in their 20s'],
    ['30s', 'in their 30s'],
    ['40s', 'in their 40s'],
    ['50s', 'in their 50s'],
    ['60s', 'in their 60s'],
    ['70+', 'over 70'],
  ]),
  build: traits([
    ['Slim', 'slim build'],
    ['Athletic', 'athletic build'],
    ['Average', 'average build'],
    ['Curvy', 'curvy build'],
    ['Muscular', 'muscular build'],
    ['Plus size', 'plus-size build'],
  ]),
  skin: [
    { id: 'very-fair', label: 'Very fair', words: 'very fair skin', swatch: '#f6e3d7' },
    { id: 'fair', label: 'Fair', words: 'fair skin', swatch: '#efd0ba' },
    { id: 'light', label: 'Light', words: 'light skin', swatch: '#e4b998' },
    { id: 'light-medium', label: 'Light medium', words: 'light medium skin', swatch: '#d4a07a' },
    { id: 'medium', label: 'Medium', words: 'medium skin', swatch: '#c08a60' },
    { id: 'olive', label: 'Olive', words: 'olive skin', swatch: '#a9824f' },
    { id: 'tan', label: 'Tan', words: 'tan skin', swatch: '#9c6a42' },
    { id: 'brown', label: 'Brown', words: 'brown skin', swatch: '#7f5032' },
    { id: 'deep-brown', label: 'Deep brown', words: 'deep brown skin', swatch: '#5f3a23' },
    { id: 'deep', label: 'Deep', words: 'deep dark skin', swatch: '#432817' },
  ] as const satisfies readonly (Trait & { swatch: string })[],
  hair: traits([
    ['Buzz cut', 'a buzz cut'],
    ['Pixie', 'a pixie cut'],
    ['Bob', 'a sharp bob'],
    ['Shoulder length', 'shoulder-length hair'],
    ['Long straight', 'long straight hair'],
    ['Long waves', 'long wavy hair'],
    ['Curly', 'big curly hair'],
    ['Afro', 'a full afro'],
    ['Braids', 'long braids'],
    ['Locs', 'locs'],
    ['Ponytail', 'a high ponytail'],
    ['Top bun', 'a top bun'],
    ['Mullet', 'a mullet'],
    ['Undercut', 'an undercut'],
    ['Bald', 'a shaved head'],
  ]),
  hairColour: traits([
    ['Black', 'black'],
    ['Dark brown', 'dark brown'],
    ['Brown', 'brown'],
    ['Auburn', 'auburn'],
    ['Copper', 'copper red'],
    ['Blonde', 'blonde'],
    ['Platinum', 'platinum blonde'],
    ['Grey', 'silver grey'],
    ['Pink', 'pastel pink'],
    ['Lavender', 'lavender'],
    ['Blue', 'electric blue'],
    ['Green', 'mint green'],
  ]),
  outfit: traits([
    ['Streetwear', 'oversized streetwear, a hoodie and cargo pants'],
    ['Smart casual', 'smart casual, a knit sweater and tailored trousers'],
    ['Suit', 'a sharp tailored suit'],
    ['Athleisure', 'athleisure, a sports bra or tank and leggings'],
    ['Y2K', 'Y2K fashion, low-rise jeans and a baby tee'],
    ['Vintage', '1970s vintage, flared trousers and a patterned shirt'],
    ['Techwear', 'black techwear with straps and pockets'],
    ['Evening', 'evening wear'],
    ['Cottagecore', 'a cottagecore linen dress'],
    ['Workwear', 'workwear, a canvas jacket and boots'],
    ['Skater', 'skater clothes, a graphic tee and baggy jeans'],
    ['Preppy', 'preppy clothes, a polo and pleated skirt or chinos'],
  ]),
  vibe: traits([
    ['Friendly', 'friendly'],
    ['Confident', 'confident'],
    ['Mysterious', 'mysterious'],
    ['Playful', 'playful'],
    ['Edgy', 'edgy'],
    ['Calm', 'calm'],
    ['Glam', 'glamorous'],
    ['Nerdy', 'nerdy'],
    ['Sporty', 'sporty'],
    ['Artsy', 'artsy'],
  ]),
};

export type TraitName = keyof typeof INFLUENCER_TRAITS;

/** The most sheets one press renders. */
export const MAX_BATCH = 4;

/** The influencer builder's fields. A trait is a {@link Trait} id, or empty for none. */
export interface InfluencerFields {
  /** A photo to base the face on. Optional. */
  photo: string;
  /** The person says the photo shows an invented character. A real person needs consent in Cast. */
  invented: boolean;
  type: CharacterType;
  gender: string;
  age: string;
  build: string;
  skin: string;
  hair: string;
  hairColour: string;
  outfit: string;
  vibe: string;
  /** Anything else, in the person's own words. */
  details: string;
  /** The label the saved character takes. */
  name: string;
  /** Sheets per press, 1 to {@link MAX_BATCH}. */
  batch: number;
  /** The image model that renders the sheet. */
  model: string;
}

export const EMPTY_INFLUENCER: InfluencerFields = {
  photo: '',
  invented: false,
  type: 'natural',
  gender: '',
  age: '',
  build: '',
  skin: '',
  hair: '',
  hairColour: '',
  outfit: '',
  vibe: '',
  details: '',
  name: '',
  batch: 1,
  model: '',
};

const TRAIT_NAMES: readonly TraitName[] = ['gender', 'age', 'build', 'skin', 'hair', 'hairColour', 'outfit', 'vibe'];

function words(name: TraitName, id: string): string {
  return (INFLUENCER_TRAITS[name] as readonly Trait[]).find((entry) => entry.id === id)?.words ?? '';
}

/** One sentence: a capital first, a full stop last. Empty stays empty. */
function asSentence(said: string): string {
  const flat = said.replace(/\s+/g, ' ').trim();
  if (flat === '') return '';
  const capped = flat.charAt(0).toUpperCase() + flat.slice(1);
  return /[.!?]$/.test(capped) ? capped : `${capped}.`;
}

/** The description a character sheet is rendered from: the type, then each trait that is set. */
export function describeInfluencer(fields: InfluencerFields): string {
  const type = CHARACTER_TYPES.find((entry) => entry.id === fields.type) ?? CHARACTER_TYPES[0];
  const who = [words('gender', fields.gender) || 'person', words('age', fields.age)].filter(Boolean).join(' ');
  const body = [words('build', fields.build), words('skin', fields.skin)].filter(Boolean).join(', ');
  const hairColour = words('hairColour', fields.hairColour);
  const hair = words('hair', fields.hair);
  const hairLine = hair === 'a shaved head' ? hair : [hair, hairColour].filter(Boolean).join(', ');
  const outfit = words('outfit', fields.outfit);
  const vibe = words('vibe', fields.vibe);
  return [
    type.words,
    asSentence([who, body].filter(Boolean).join(', ')),
    hairLine === '' ? '' : asSentence(`Hair: ${hairLine}`),
    outfit === '' ? '' : asSentence(`Wears ${outfit}`),
    vibe === '' ? '' : asSentence(`Vibe: ${vibe}`),
    asSentence(fields.details),
  ]
    .filter(Boolean)
    .join(' ');
}

/** Names a randomized character can take. */
const NAMES = ['Mara', 'Jun', 'Ines', 'Theo', 'Amara', 'Kai', 'Lena', 'Rafa', 'Noor', 'Sol', 'Yuki', 'Bodhi', 'Zara', 'Eli'];

/**
 * Every trait and the name picked at random. The photo, character type, details, batch and model
 * stay. `random` returns a number in [0, 1), as `Math.random` does.
 */
export function randomInfluencer(fields: InfluencerFields, random: () => number = Math.random): InfluencerFields {
  const pick = <T>(list: readonly T[]): T => list[Math.min(list.length - 1, Math.floor(random() * list.length))];
  const next: InfluencerFields = { ...fields, name: pick(NAMES) };
  for (const name of TRAIT_NAMES) next[name] = pick(INFLUENCER_TRAITS[name] as readonly Trait[]).id;
  if (next.hair === 'bald') next.hairColour = '';
  return next;
}

/** Why the builder cannot render yet, or null. */
export function influencerBlocked(fields: InfluencerFields): string | null {
  if (fields.photo.trim() !== '' && !https(fields.photo)) return 'Use a full https:// link for the photo, or leave it empty.';
  if (fields.model === '') return 'Pick a model.';
  if (!Number.isInteger(fields.batch) || fields.batch < 1 || fields.batch > MAX_BATCH) {
    return `Render 1 to ${MAX_BATCH} sheets.`;
  }
  const chosen = TRAIT_NAMES.some((name) => fields[name] !== '');
  if (!chosen && fields.details.trim() === '' && fields.photo.trim() === '') {
    return 'Pick a trait, write a detail or add a photo.';
  }
  return null;
}

/** The sheet request a press makes: one character, rendered `sheetCount` times. */
export function influencerSheet(fields: InfluencerFields, workspaceId: string | null): SheetRequest {
  return {
    kind: 'character',
    name: fields.name.trim() || 'Character',
    description: describeInfluencer(fields),
    ...(fields.model !== '' ? { model: fields.model } : {}),
    ...(fields.photo.trim() !== '' ? { photoUrl: fields.photo.trim(), invented: fields.invented } : {}),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/** How many sheets one press renders: the batch, within 1 to {@link MAX_BATCH}. */
export function sheetCount(fields: InfluencerFields): number {
  return Math.min(MAX_BATCH, Math.max(1, Math.trunc(fields.batch)));
}
