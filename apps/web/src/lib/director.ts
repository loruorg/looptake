/**
 * The Lab's pure half: Director fields to prompt text, the price of a run before it is sent, and
 * whether a model can take the job at all.
 *
 * The prices come from `lib/catalog.ts`, the same arithmetic the API reserves with, so the figure
 * in the run bar is the figure reserved. Every quote includes the markup once. Nothing here
 * reads the DOM or the network.
 */
import { CATALOG } from '../data/catalog.gen';
import { CAMERA_MOVES } from '../data/cameraMoves';
import { LOOKS } from '../data/director';
import type { Recipe } from '../data/recipes';
import type { ShowcaseClip } from '../data/showcase';
import type { CatalogModel, ModelKind } from './catalog';
import { DEFAULT_QUOTE_AUDIO_SECONDS, defaultTier, quoteUsd } from './catalog';
import type { RunRequest } from './lab';
import { toPlanAction } from './chain';
import type { Chain, PlanAction } from './chain';

/**
 * What a Lab run makes. Image and video are composed in the Director; speech, voice change and
 * music are the Audio mode; the rest work on a clip, a portrait or a recording that exists.
 */
export type RunKind =
  | 'image'
  | 'video'
  | 'edit'
  | 'upscale'
  | 'avatar'
  | 'speech'
  | 'voice'
  | 'music'
  | 'dub'
  | 'lipsync'
  | 'caption'
  | 'remix'
  | 'faceswap'
  | 'resync'
  | ClipToolKind
  | ImageToolKind;

/**
 * The clip tools: edits that run only ffmpeg on Looptake's workers. They take no model and use
 * nothing of a plan. Mirrors `looptake_core::lab::LabKind::is_clip_tool`.
 */
export type ClipToolKind = 'trim' | 'reframe' | 'sound' | 'speed' | 'grade' | 'join';

/** The image tools: a picture sent to an image model that takes a reference, priced as one image. */
export type ImageToolKind = 'cutout' | 'relight' | 'expand';

export const CLIP_TOOL_KINDS: readonly ClipToolKind[] = ['trim', 'reframe', 'sound', 'speed', 'grade', 'join'];

export const IMAGE_TOOL_KINDS: readonly ImageToolKind[] = ['cutout', 'relight', 'expand'];

export function isClipTool(kind: string | null): kind is ClipToolKind {
  return (CLIP_TOOL_KINDS as readonly (string | null)[]).includes(kind);
}

export function isImageTool(kind: string | null): kind is ImageToolKind {
  return (IMAGE_TOOL_KINDS as readonly (string | null)[]).includes(kind);
}

/** What a clip tool item names as its model. Mirrors `looptake_core::clip_tools::CLIP_TOOL_MODEL`. */
export const CLIP_TOOL_MODEL = 'looptake/ffmpeg';

/**
 * Whether a model can run an image tool: an image model that takes a picture as a reference.
 * Mirrors `looptake_core::image_tools::edits_pictures`.
 */
export function editsPictures(model: CatalogModel): boolean {
  return model.kind === 'image' && model.inputs.includes('reference') && model.maxReferences > 0;
}

/** The transcriber a voice change and a dub run first. Mirrors `looptake_core::catalog`. */
export const DEFAULT_TRANSCRIBE_MODEL = 'openai/whisper-large-v3-turbo';

/** Characters of text a voice speaks per second, near enough for a quote. */
export const SPEECH_CHARS_PER_SECOND = 15;

/** The provider's price for translating a started minute of speech, in USD, before the markup. */
export const TRANSLATE_USD_PER_MINUTE = 0.005;

/** The tag a model carries when it lip-syncs a portrait to a recording. */
export const LIPSYNC_TAG = 'lipsync';

/**
 * The model that re-animates one frame of a clip to new audio, for a re-sync and a dub with lips.
 * Mirrors `looptake_core::catalog::DEFAULT_AVATAR_MODEL`.
 */
export const RESYNC_MODEL = 'heygen/avatar-iv';

/**
 * The tag a model carries when it remakes a clip: a character from a picture performing the
 * clip's motion, or a thing in the clip swapped. Mirrors `looptake_core::lab::REMIX_TAG`.
 */
export const REMIX_TAG = 'remix';

/** The tag a model carries when it puts the face in a picture on the person in a clip. */
export const FACESWAP_TAG = 'faceswap';

/** The request field a transcriber needs to time each word, which a caption run burns by. */
export const TIMESTAMPS_PARAM = 'timestamp_granularities';

/**
 * The catalog kind each run kind compares. Lip-sync, remix and face swap take any model with
 * their tag instead: see {@link MODEL_TAG}.
 */
const MODEL_KIND: Record<RunKind, ModelKind | null> = {
  image: 'image',
  video: 'video',
  edit: 'edit',
  upscale: 'upscale',
  avatar: 'avatar',
  speech: 'speech',
  voice: 'speech',
  dub: 'speech',
  music: 'music',
  caption: 'transcription',
  lipsync: null,
  remix: null,
  faceswap: null,
  trim: null,
  reframe: null,
  sound: null,
  speed: null,
  grade: null,
  join: null,
  cutout: 'image',
  relight: 'image',
  expand: 'image',
  resync: null,
};

const MODEL_TAG: Partial<Record<RunKind, string>> = {
  lipsync: LIPSYNC_TAG,
  resync: LIPSYNC_TAG,
  remix: REMIX_TAG,
  faceswap: FACESWAP_TAG,
};

/**
 * Whether a model can run in a run of this kind at all, before any setting is read. A caption run
 * needs a transcriber that times each word.
 */
export function takes(kind: RunKind, model: CatalogModel): boolean {
  if (isClipTool(kind)) return false;
  if (isImageTool(kind)) return editsPictures(model);
  const tag = MODEL_TAG[kind];
  if (tag !== undefined) return model.tags.includes(tag);
  if (kind === 'caption') return model.kind === 'transcription' && model.params.includes(TIMESTAMPS_PARAM);
  return model.kind === MODEL_KIND[kind];
}

/**
 * The most models one run of this kind takes: none for a clip tool, one for a dub, a caption or a
 * re-sync, two for music, else six.
 */
export function maxModelsFor(kind: RunKind): number {
  if (isClipTool(kind)) return 0;
  if (kind === 'dub' || kind === 'caption' || kind === 'resync') return 1;
  if (kind === 'music') return 2;
  return MAX_MODELS;
}

/** The two kinds the Director writes prompts for. */
export type DirectorKind = 'image' | 'video';

/** One person or thing in the cast. Its label (A, B, C) is its place in the attached references. */
export interface CastEntry {
  role: string;
  description: string;
  /** How they sound: accent, pitch, pace. Empty for a silent part. */
  voice: string;
}

/** One timed action. `at` is a span such as `0-2s`. */
export interface Beat {
  at: string;
  action: string;
}

export interface VideoFields {
  goal: string;
  cast: CastEntry[];
  set: string;
  beats: Beat[];
  /** Style notes of the user's own. The chosen Look is added after them. */
  look: string;
  /** Framing and lens. The chosen camera moves are added after it. */
  camera: string;
  /** Lines with their delivery. */
  dialogue: string;
  /** Effects with the surface that makes them. */
  sfx: string;
  /** Music with tempo and key. */
  music: string;
  /** Positions, left and right, accents: what must stay the same from shot to shot. */
  continuity: string;
}

export interface ImageFields {
  /** Lens, framing and angle. */
  shot: string;
  subject: string;
  place: string;
  light: string;
  /** Texture details. */
  surface: string;
  mood: string;
}

export interface DirectorFields {
  video: VideoFields;
  image: ImageFields;
}

/** The part of a Look the prompt needs. Built-in and saved looks both have it. */
export interface LookText {
  prompt: string;
}

/** The part of a camera move the prompt needs. */
export interface MoveText {
  prompt: string;
}

export function emptyVideoFields(): VideoFields {
  return {
    goal: '',
    cast: [],
    set: '',
    beats: [],
    look: '',
    camera: '',
    dialogue: '',
    sfx: '',
    music: '',
    continuity: '',
  };
}

export function emptyImageFields(): ImageFields {
  return { shot: '', subject: '', place: '', light: '', surface: '', mood: '' };
}

/** `0` → `A`, `25` → `Z`, `26` → `AA`. The label a reference carries in the prompt and the tray. */
export function castLabel(index: number): string {
  let n = Math.max(0, Math.trunc(index));
  let label = '';
  do {
    label = String.fromCharCode(65 + (n % 26)) + label;
    n = Math.floor(n / 26) - 1;
  } while (n >= 0);
  return label;
}

/** One line: whitespace collapsed, ends trimmed. */
function line(text: string): string {
  return text.replace(/\s+/g, ' ').trim();
}

/**
 * A sentence: one line, a capital first, a full stop last when it has no end mark. A mark inside
 * closing quotes or brackets counts.
 */
function sentence(text: string): string {
  const flat = line(text);
  if (flat === '') return '';
  const capped = flat.charAt(0).toUpperCase() + flat.slice(1);
  return /[.!?…]["'”’)\]]*$/.test(capped) ? capped : `${capped}.`;
}

/** Sentences joined with a space, empty ones dropped. */
export function sentences(parts: readonly string[]): string {
  return parts.map(sentence).filter((part) => part !== '').join(' ');
}

/** `Name: body`, or nothing when the body is empty. */
function section(name: string, body: string): string | null {
  return body === '' ? null : `${name}: ${body}`;
}

/** `Name:` and one `- item` line per entry, or nothing when there are none. */
function listSection(name: string, items: readonly string[]): string | null {
  const kept = items.filter((item) => item !== '');
  return kept.length === 0 ? null : [`${name}:`, ...kept.map((item) => `- ${item}`)].join('\n');
}

function castLine(entry: CastEntry, index: number): string {
  const role = line(entry.role);
  const body = sentences([entry.description, line(entry.voice) === '' ? '' : `Voice: ${line(entry.voice)}`]);
  if (role === '' && body === '') return '';
  const head = role === '' ? castLabel(index) : `${castLabel(index)}, ${role}`;
  return body === '' ? head : `${head}: ${body}`;
}

function beatLine(beat: Beat): string {
  const at = line(beat.at);
  const action = sentence(beat.action);
  if (action === '') return '';
  return at === '' ? action : `${at}: ${action}`;
}

function renderVideo(fields: VideoFields, look: LookText | null, moves: readonly MoveText[]): string {
  const sound = [
    line(fields.dialogue) === '' ? '' : `Dialogue: ${sentence(fields.dialogue)}`,
    line(fields.sfx) === '' ? '' : `SFX: ${sentence(fields.sfx)}`,
    line(fields.music) === '' ? '' : `Music: ${sentence(fields.music)}`,
  ];
  return [
    section('Goal', sentence(fields.goal)),
    listSection('Cast', fields.cast.map(castLine)),
    section('Set', sentence(fields.set)),
    listSection('Beats', fields.beats.map(beatLine)),
    section('Look', sentences([fields.look, look?.prompt ?? ''])),
    section('Camera', sentences([fields.camera, ...moves.map((move) => move.prompt)])),
    listSection('Sound', sound),
    section('Continuity', sentence(fields.continuity)),
  ]
    .filter((part): part is string => part !== null)
    .join('\n');
}

function renderImage(fields: ImageFields, look: LookText | null): string {
  return [
    section('Shot', sentence(fields.shot)),
    section('Subject & action', sentence(fields.subject)),
    section('Place', sentence(fields.place)),
    section('Light', sentence(fields.light)),
    section('Surface', sentence(fields.surface)),
    section('Mood', sentence(fields.mood)),
    section('Look', sentence(look?.prompt ?? '')),
  ]
    .filter((part): part is string => part !== null)
    .join('\n');
}

/**
 * A prompt written by hand, with the Look and (video only) the camera moves added after it when
 * `append` is on. The text keeps its own line breaks.
 */
export function renderRaw(
  kind: DirectorKind,
  text: string,
  look: LookText | null = null,
  moves: readonly MoveText[] = [],
  append = true,
): string {
  const own = text.trim();
  if (!append) return own;
  return [
    own === '' ? null : own,
    section('Look', sentence(look?.prompt ?? '')),
    kind === 'video' ? section('Camera', sentences(moves.map((move) => move.prompt))) : null,
  ]
    .filter((part): part is string => part !== null)
    .join('\n');
}

/**
 * The final prompt text for a run: the Director fields in a fixed order, the Look after the
 * user's own style notes, and (video only) the camera moves after the framing. Empty fields are
 * left out, so an empty Director renders an empty string.
 */
export function renderPrompt<K extends DirectorKind>(
  kind: K,
  fields: DirectorFields[K],
  look: LookText | null = null,
  moves: readonly MoveText[] = [],
): string {
  return kind === 'video'
    ? renderVideo(fields as VideoFields, look, moves)
    : renderImage(fields as ImageFields, look);
}

/** What the Lab asks of a run. Everything is optional; a missing value constrains nothing. */
export interface RunSettings {
  kind: RunKind;
  /**
   * Seconds of output, for video, edit, upscale and avatar; the track length, for music; the
   * source recording's length, for voice change, dub and lip-sync; the source clip's length, for
   * caption, remix and face swap.
   */
  seconds?: number;
  /** The wanted resolution (`720p`, `2K`). Empty means each model's own default. */
  resolution?: string;
  /** The wanted quality for models priced by quality (`low`, `medium`, `high`). */
  quality?: string;
  /** An exact tier, for single-model jobs such as the upscale mode (`precise`, `creative`). */
  tier?: string;
  audio?: boolean;
  /** Images per run, for image models. */
  count?: number;
  aspectRatio?: string;
  /** Attached references, first and last frame not counted. */
  references?: number;
  firstFrame?: boolean;
  lastFrame?: boolean;
  /** Runs each model at its cheapest tier. */
  draft?: boolean;
  /** Characters of text to speak, for speech: see {@link speechCharacters}. */
  characters?: number;
  /** A stock voice. A dub needs its one model to list it; speech and voice change fall back. */
  voice?: string;
  /** A stock voice per model id, for speech and voice change. Each must be one the model lists. */
  voices?: Readonly<Record<string, string>>;
  /** A voice is cloned: a recording for speech and voice change, the speaker's own for a dub. */
  clone?: boolean;
  /** Speech in speaker turns, which only a multi-speaker model voices. */
  turns?: boolean;
  /** Target language tags, for a dub. One item each. */
  languages?: readonly string[];
  /** A remix: a character performs the clip's motion, or a thing in the clip is swapped. */
  remix?: 'motion' | 'swap';
  /** A caption run that sends its own lines: nothing is transcribed, so the item is free. */
  lines?: boolean;
  /**
   * A lip-sync or re-sync that speaks a script first: the speech model that voices it. The script's
   * length is in `characters`, and `seconds` is the length it is quoted to take.
   */
  speechModel?: string;
  /** A dub of a one-speaker clip that re-syncs the lips to each new language. */
  resyncLips?: boolean;
}

/** Run kinds a speech model does: text to speech, voice change and dubbing. */
const SPEECH_RUNS: ReadonlySet<RunKind> = new Set<RunKind>(['speech', 'voice', 'dub']);

/**
 * The tier a model runs at for these settings: the draft tier when Draft is on, else an exact
 * tier the model has, else the wanted quality or resolution, else the model's default. Speech and
 * music have one rate, so they always run at the default.
 */
export function tierFor(model: CatalogModel, settings: RunSettings): string {
  if (SPEECH_RUNS.has(settings.kind) || settings.kind === 'music' || settings.kind === 'caption') {
    return defaultTier(model);
  }
  const rates = model.price.rates;
  if (settings.draft && model.draft !== undefined && rates[model.draft] !== undefined) return model.draft;
  if (settings.tier && rates[settings.tier] !== undefined) return settings.tier;
  if (model.price.tierParam === 'quality') {
    if (settings.quality && rates[settings.quality] !== undefined) return settings.quality;
    return defaultTier(model);
  }
  if (settings.resolution && rates[settings.resolution] !== undefined) return settings.resolution;
  return defaultTier(model);
}

export interface ItemEstimate {
  model: string;
  tier: string;
  /** The provider's price: what the item uses of the plan. */
  usd: number;
  /** True when the receipt decides: a model billed by token, or a chain of calls. */
  estimate: boolean;
  /** The target language, for a dub item. */
  language?: string;
}

export interface RunEstimate {
  usd: number;
  /** What the API holds of the month while the run is in flight: every item at 1.5 times its quote. */
  reserveUsd: number;
  estimate: boolean;
  items: ItemEstimate[];
}

/** The hold on every item, as a multiple of its quote. The receipt decides what is charged. */
export const HOLD_FACTOR = 1.5;

/** The largest seed the API takes: a signed 32-bit integer, the most every seeded model accepts. */
export const MAX_SEED = 2147483647;

/** Whether `text` is a seed the API takes: blank for a random one, or 0 to {@link MAX_SEED}. */
export function seedOk(text: string): boolean {
  const trimmed = text.trim();
  return trimmed === '' || (/^\d{1,10}$/.test(trimmed) && Number(trimmed) <= MAX_SEED);
}

/** Unicode characters, as the API counts them: an emoji is one. */
function chars(text: string | undefined): number {
  return text ? [...text].length : 0;
}

/** The text of a speech run, as the request carries it. */
export interface SpeechText {
  prompt?: string;
  instructions?: string;
  turns?: readonly { readonly text: string; readonly instructions?: string }[];
}

/**
 * Characters a speech run is quoted on: the prompt (else the sum of the turn texts), plus the
 * delivery instructions, plus each turn's own instructions.
 */
export function speechCharacters(input: SpeechText): number {
  const turns = input.turns ?? [];
  const spoken = chars(input.prompt) > 0 ? chars(input.prompt) : turns.reduce((sum, turn) => sum + chars(turn.text), 0);
  return spoken + chars(input.instructions) + turns.reduce((sum, turn) => sum + chars(turn.instructions), 0);
}

/**
 * The provider's price for transcribing `seconds` of audio with {@link DEFAULT_TRANSCRIBE_MODEL},
 * in USD, before the markup. A voice change or dub item adds the markup to its sum once.
 */
export function transcribeUsd(seconds: number): number {
  const model = CATALOG.models.find((entry) => entry.id === DEFAULT_TRANSCRIBE_MODEL);
  return model ? quoteUsd(model, { seconds }) : 0;
}

/**
 * The provider's price for translating `seconds` of speech, in USD, before the markup: per
 * started minute, at least one.
 */
export function translateUsd(seconds: number): number {
  return TRANSLATE_USD_PER_MINUTE * Math.max(1, Math.ceil(seconds / 60));
}

/**
 * The provider's price for re-animating `seconds` of a clip with {@link RESYNC_MODEL}, before the
 * markup. Finding the frame runs on our servers and costs nothing.
 */
export function resyncUsd(seconds: number): number {
  const model = CATALOG.models.find((entry) => entry.id === RESYNC_MODEL);
  return model ? quoteUsd(model, { seconds }) : 0;
}

/**
 * The provider's price for voicing a script of `characters` with `speechModel`, before the
 * markup. Null when the run speaks no script, or the model is not in the catalog.
 */
function scriptUsd(settings: Pick<RunSettings, 'speechModel' | 'characters'>): number | null {
  const model = settings.speechModel ? CATALOG.models.find((entry) => entry.id === settings.speechModel) : undefined;
  return model ? quoteUsd(model, { characters: settings.characters ?? 0 }) : null;
}

/** The source length a remix or face swap is quoted on when none is set yet, in seconds. */
const DEFAULT_REMIX_SECONDS = 5;

/**
 * Seconds of output a remix or face swap asks `model` for, to cover a source of `seconds`: the
 * shortest length it makes that is at least as long. Null when it makes nothing that long. An
 * edit model lists no lengths and keeps the source's. Mirrors `looptake_core::lab::remix_seconds`.
 */
export function remixSeconds(model: CatalogModel, seconds: number): number | null {
  if (model.durations.length === 0) return seconds;
  const long = model.durations.filter((length) => length >= seconds);
  return long.length === 0 ? null : Math.min(...long);
}

/**
 * One remix or face swap item at `tier`: the provider's price in USD, before the markup. A video
 * model reads the source as well as making the new clip, so it is priced on both; an edit model
 * on the source alone. Mirrors `looptake_core::lab::remix_usd`.
 */
export function remixUsd(model: CatalogModel, tier: string, seconds: number): number {
  const out = remixSeconds(model, seconds) ?? seconds;
  const quoted = model.kind === 'video' ? out + seconds : seconds;
  return quoteUsd(model, { tier, seconds: quoted, audio: false });
}

/** The provider's price for speaking again what `seconds` of a recording said, before the markup. */
function respeakUsd(model: CatalogModel, seconds: number): number {
  return quoteUsd(model, { characters: seconds * SPEECH_CHARS_PER_SECOND });
}

/**
 * Pictures a run sends to each model, which the quote counts: its references and frames. An
 * avatar or a lip-sync sends its portrait, a re-sync its frame, and an image tool the picture it
 * edits. Mirrors
 * `RunSpec::input_pictures` in `apps/api`.
 */
export function inputPictures(settings: RunSettings): number {
  if (settings.kind === 'avatar' || settings.kind === 'lipsync' || settings.kind === 'resync' || isImageTool(settings.kind)) {
    return 1;
  }
  return (settings.references ?? 0) + (settings.firstFrame ? 1 : 0) + (settings.lastFrame ? 1 : 0);
}

/**
 * The quotes for one model under these settings: one item, or one per target language for a dub.
 * Voice change, dub and music chain calls or bill per track, so their quotes are estimates.
 */
function itemEstimates(model: CatalogModel, settings: RunSettings): ItemEstimate[] {
  const tier = tierFor(model, settings);
  const item = (usd: number, estimate: boolean): ItemEstimate => ({ model: model.id, tier, usd, estimate });
  const source = settings.seconds ?? DEFAULT_QUOTE_AUDIO_SECONDS;
  switch (settings.kind) {
    case 'speech':
      return [item(quoteUsd(model, { characters: settings.characters }), model.price.estimate)];
    case 'voice':
      return [item(transcribeUsd(source) + respeakUsd(model, source), true)];
    case 'dub': {
      const lips = settings.resyncLips ? resyncUsd(source) : 0;
      const one = item(transcribeUsd(source) + translateUsd(source) + respeakUsd(model, source) + lips, true);
      const languages = settings.languages ?? [];
      // No language picked yet: the price of one, so the list still shows what a language costs.
      return languages.length === 0 ? [one] : languages.map((language) => ({ ...one, language }));
    }
    case 'music':
      return [item(quoteUsd(model, { count: 1 }), true)];
    case 'lipsync':
    case 'resync': {
      // A script is voiced first: its length, and so the lips' price, is known from the receipt.
      const voiced = scriptUsd(settings);
      const lips = quoteUsd(model, { tier, seconds: settings.seconds, images: inputPictures(settings) });
      return [item(lips + (voiced ?? 0), model.price.estimate || voiced !== null)];
    }
    case 'caption':
      // Lines the person sent are burned as they are: no model runs, so nothing is charged.
      return [settings.lines ? item(0, false) : item(quoteUsd(model, { seconds: source }), model.price.estimate)];
    case 'remix':
    case 'faceswap':
      return [item(remixUsd(model, tier, settings.seconds ?? DEFAULT_REMIX_SECONDS), model.price.estimate)];
    default:
      return [
        item(
          quoteUsd(model, {
            tier,
            seconds: settings.seconds,
            audio: model.audio && settings.audio !== false,
            count: model.kind === 'image' ? Math.max(1, settings.count ?? 1) : undefined,
            images: inputPictures(settings),
          }),
          model.price.estimate,
        ),
      ];
  }
}

/**
 * The price of running every model in `models` once with these settings. A clip tool runs no
 * model: one item, for nothing, whatever `models` holds.
 */
export function estimateRun(models: readonly CatalogModel[], settings: RunSettings): RunEstimate {
  const items = isClipTool(settings.kind)
    ? [{ model: CLIP_TOOL_MODEL, tier: '*', usd: 0, estimate: false }]
    : models.flatMap((model) => itemEstimates(model, settings));
  const usd = items.reduce((sum, item) => sum + item.usd, 0);
  return {
    usd,
    reserveUsd: usd * HOLD_FACTOR,
    estimate: items.some((item) => item.estimate),
    items,
  };
}

/** `4, 6 or 8 s`, `2 to 30 s` for a run of whole seconds, `6 s only` for one. */
function secondsList(durations: readonly number[]): string {
  const sorted = [...durations].sort((a, b) => a - b);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (sorted.length === 1) return `${first} s only`;
  if (sorted.length > 2 && sorted.every((value, index) => value === first + index)) {
    return `${first} to ${last} s`;
  }
  return `${sorted.slice(0, -1).join(', ')} or ${last} s`;
}

/** `720p`, `720p or 1080p`, `480p, 720p or 1080p`. */
function orList(values: readonly string[]): string {
  if (values.length <= 1) return values.join('');
  return `${values.slice(0, -1).join(', ')} or ${values[values.length - 1]}`;
}

const KIND_ONLY: Record<ModelKind, string> = {
  video: 'Makes video only.',
  image: 'Makes images only.',
  edit: 'Edits clips only.',
  upscale: 'Upscales clips only.',
  avatar: 'Animates a photo only.',
  speech: 'Makes speech only.',
  transcription: 'Transcribes audio only.',
  music: 'Makes music only.',
};

/** Why a model is left out of a run kind that takes models by tag or by a request field. */
const NOT_TAKEN: Partial<Record<RunKind, string>> = {
  lipsync: 'Does not lip-sync to a recording.',
  resync: 'Does not lip-sync to a recording.',
  caption: 'Does not time each word.',
  remix: 'Does not remix a clip.',
  faceswap: 'Does not swap faces.',
  cutout: 'Takes no picture to work on.',
  relight: 'Takes no picture to work on.',
  expand: 'Takes no picture to work on.',
};

/**
 * Null when a remix or face swap model can take the job, else why not. Motion transfer, and a
 * swap with a picture of the new thing, need a video model; an edit model works from words only.
 */
function remixEligible(model: CatalogModel, settings: RunSettings): string | null {
  const pictures = settings.references ?? 0;
  if (settings.kind === 'remix' && model.kind !== 'video') {
    if (settings.remix === 'motion') return 'Does not transfer motion.';
    if (pictures > 0) return 'Swaps from words only, without a picture.';
  }
  if (settings.seconds !== undefined && remixSeconds(model, settings.seconds) === null) {
    return `Makes ${Math.max(...model.durations)} s at most.`;
  }
  if (
    settings.resolution &&
    model.resolutions.length > 0 &&
    !model.resolutions.includes(settings.resolution)
  ) {
    return `No ${settings.resolution}. Renders ${orList(model.resolutions)}.`;
  }
  if (pictures > model.maxReferences) return 'Takes no picture.';
  return null;
}

/**
 * The stock voice a speech model speaks in: its own entry in `voices`, else `voice` when it lists
 * it, else its first listed voice. Null when a voice is cloned, or for a model with no stock voices.
 */
export function voiceFor(model: CatalogModel, settings: Pick<RunSettings, 'voice' | 'voices' | 'clone'>): string | null {
  if (settings.clone) return null;
  const listed = model.voices ?? [];
  const own = settings.voices?.[model.id];
  if (own !== undefined) return own;
  if (settings.voice !== undefined && listed.includes(settings.voice)) return settings.voice;
  return listed[0] ?? null;
}

/**
 * Null when a speech model can take a speech, voice change or dub job, else why not: a voice to
 * clone, speaker turns, or a stock voice it does not list. A voice for every model (`voice`) only
 * binds a dub, whose one model must list it; in a Compare the others speak in their own default.
 */
export function speechEligible(model: CatalogModel, settings: RunSettings): string | null {
  if (settings.clone && !model.voiceCloning) return 'Cannot clone a voice.';
  if (settings.turns && !model.multiSpeaker) return 'Takes no speaker turns.';
  // The screen gives each speaker a stock voice; a model with none needs a voice id per turn.
  if (settings.turns && (model.voices ?? []).length === 0) return 'Needs a voice id on each turn.';
  const asked = settings.voices?.[model.id] ?? (settings.kind === 'dub' ? settings.voice : undefined);
  if (asked !== undefined && !(model.voices ?? []).includes(asked)) {
    return (model.voices ?? []).length === 0 ? 'Has no stock voices.' : `No voice ${asked}.`;
  }
  return null;
}

/**
 * Null when the model can take this job, else the first reason it cannot: kind, the speech
 * checks, track length, duration, resolution, frame, sound, references, first or last frame,
 * image count.
 */
export function eligible(model: CatalogModel, settings: RunSettings): string | null {
  if (!takes(settings.kind, model)) return NOT_TAKEN[settings.kind] ?? KIND_ONLY[model.kind];

  if (SPEECH_RUNS.has(settings.kind)) return speechEligible(model, settings);

  if (settings.kind === 'caption') return null;

  if (settings.kind === 'remix' || settings.kind === 'faceswap') return remixEligible(model, settings);

  if (settings.kind === 'music') {
    if (settings.seconds !== undefined && model.durations.length > 0 && !model.durations.includes(settings.seconds)) {
      return model.durations.length === 1
        ? `Makes ${model.durations[0]} s tracks only.`
        : `Makes tracks of ${secondsList(model.durations)}.`;
    }
    return null;
  }

  // A lip-sync or re-sync is as long as its audio, so its seconds are not an output length to check.
  if (
    settings.kind !== 'lipsync' &&
    settings.kind !== 'resync' &&
    settings.seconds !== undefined &&
    model.durations.length > 0 &&
    !model.durations.includes(settings.seconds)
  ) {
    return `Runs ${secondsList(model.durations)}.`;
  }

  if (
    settings.resolution &&
    model.resolutions.length > 0 &&
    model.price.tierParam !== 'quality' &&
    !model.resolutions.includes(settings.resolution)
  ) {
    return `No ${settings.resolution}. Renders ${orList(model.resolutions)}.`;
  }

  if (settings.aspectRatio && model.aspectRatios.length > 0 && !model.aspectRatios.includes(settings.aspectRatio)) {
    return `No ${settings.aspectRatio} frame.`;
  }

  if (settings.audio && settings.kind === 'video' && !model.audio) return 'No sound.';

  const references = settings.references ?? 0;
  if (references > model.maxReferences) {
    return model.maxReferences === 0
      ? 'Takes no references.'
      : `Takes ${model.maxReferences} ${model.maxReferences === 1 ? 'reference' : 'references'} at most.`;
  }

  if (settings.firstFrame && !model.inputs.includes('first_frame')) return 'No first frame input.';
  if (settings.lastFrame && !model.inputs.includes('last_frame')) return 'No last frame input.';

  const count = settings.count ?? 1;
  if (model.kind === 'image' && count > (model.maxImages ?? 1)) {
    const most = model.maxImages ?? 1;
    return most === 1 ? 'Makes 1 image per run.' : `Makes ${most} images per run at most.`;
  }

  return null;
}

// ── recipes, showcase remakes and deep links ────────────────────────────────

/** A slot in recipe text: `{product}`. */
const SLOT = /\{([a-z][a-zA-Z]*)\}/g;

/** The slot keys a text uses, in order, each once. */
export function slotsIn(text: string): string[] {
  return [...new Set([...text.matchAll(SLOT)].map((match) => match[1]))];
}

/**
 * Recipe text with its slots filled: the typed value, else the fallback, else nothing. Runs of
 * spaces left by an empty slot collapse to one.
 */
export function fillSlots(
  text: string,
  values: Readonly<Record<string, string>>,
  fallbacks: Readonly<Record<string, string>> = {},
): string {
  return text
    .replace(SLOT, (_, key: string) => line(values[key] ?? '') || line(fallbacks[key] ?? ''))
    .replace(/ {2,}/g, ' ')
    .trim();
}

/** Everything the Lab sets when a recipe or a showcase clip opens it. */
export interface Prefill {
  kind: RunKind;
  /** `raw` when the prompt is text to send as written. */
  promptMode: 'director' | 'raw';
  video: VideoFields | null;
  image: ImageFields | null;
  raw: string | null;
  /** Adds the Look and moves to raw text. Off when the text already has them written in. */
  rawAppend: boolean;
  /** The talking photo's script. */
  script: string | null;
  /** What an edit changes. */
  instruction: string | null;
  /** The clip an edit starts from. */
  sourceUrl: string | null;
  models: string[];
  look: string | null;
  moves: string[];
  seconds: number | null;
  aspectRatio: string | null;
  /** `''` for each model's own default, null to keep the current choice. */
  resolution: string | null;
  audio: boolean | null;
  draft: boolean;
}

/** The most models Compare holds. */
export const MAX_MODELS = 6;

/** Ids that name a catalog model this kind of run takes, in order, at most as many as it holds. */
function knownModels(ids: readonly string[], kind: RunKind): string[] {
  return ids
    .filter((id) => CATALOG.models.some((model) => model.id === id && takes(kind, model)))
    .slice(0, maxModelsFor(kind));
}

const DEFAULT_RESOLUTION: Partial<Record<RunKind, string>> = { video: '720p', image: '1K', avatar: '720p' };

/** A recipe with its slots filled, as the Lab applies it. An empty slot takes its example. */
export function applyRecipe(recipe: Recipe, values: Readonly<Record<string, string>>): Prefill {
  const fallbacks = Object.fromEntries(recipe.slots.map((slot) => [slot.key, slot.placeholder]));
  const fill = (text: string | undefined) => fillSlots(text ?? '', values, fallbacks);
  const base: Prefill = {
    kind: recipe.kind,
    promptMode: 'director',
    video: null,
    image: null,
    raw: null,
    rawAppend: true,
    script: null,
    instruction: null,
    sourceUrl: null,
    models: knownModels(recipe.models, recipe.kind),
    look: recipe.look ?? null,
    moves: recipe.moves ?? [],
    seconds: recipe.seconds ?? null,
    aspectRatio: recipe.aspectRatio,
    resolution: recipe.resolution ?? DEFAULT_RESOLUTION[recipe.kind] ?? null,
    audio: recipe.kind === 'video' ? (recipe.audio ?? true) : null,
    draft: false,
  };

  if (recipe.kind === 'avatar') return { ...base, script: fill(recipe.fields.script) };

  if (recipe.kind === 'image') {
    const fields = recipe.fields;
    return {
      ...base,
      image: {
        shot: fill(fields.shot),
        subject: fill(fields.subject),
        place: fill(fields.place),
        light: fill(fields.light),
        surface: fill(fields.surface),
        mood: fill(fields.mood),
      },
    };
  }

  const fields = recipe.fields;
  return {
    ...base,
    video: {
      goal: fill(fields.goal),
      cast: (fields.cast ?? []).map((entry) => ({
        role: fill(entry.role),
        description: fill(entry.description),
        voice: fill(entry.voice),
      })),
      set: fill(fields.set),
      beats: (fields.beats ?? []).map((beat) => ({ at: beat.at, action: fill(beat.action) })),
      look: fill(fields.look),
      camera: fill(fields.camera),
      dialogue: fill(fields.dialogue),
      sfx: fill(fields.sfx),
      music: fill(fields.music),
      continuity: fill(fields.continuity),
    },
  };
}

/**
 * A showcase clip as the Lab opens it to remake: the prompt as written (it already carries its
 * look and moves, so they are selected but not added again), the model, tier, length and frame.
 * An edit opens on the clip it was made from.
 */
export function fromShowcase(clip: ShowcaseClip, clips: readonly ShowcaseClip[] = []): Prefill {
  const model = CATALOG.models.find((entry) => entry.id === clip.model);
  const kind: RunKind = model && model.kind !== 'transcription' ? model.kind : clip.source ? 'edit' : 'video';
  const draft = clip.group === 'draft' && model?.draft === clip.tier;
  const tierKnown = model !== undefined && model.price.rates[clip.tier] !== undefined;
  const base: Prefill = {
    kind,
    promptMode: 'raw',
    video: null,
    image: null,
    raw: null,
    rawAppend: false,
    script: null,
    instruction: null,
    sourceUrl: null,
    models: knownModels([clip.model], kind),
    look: clip.look ?? null,
    moves: clip.moves ?? [],
    seconds: clip.seconds,
    aspectRatio: clip.aspect,
    resolution: tierKnown && !draft ? clip.tier : null,
    audio: kind === 'video' ? (model?.audio ?? null) : null,
    draft,
  };
  if (kind === 'edit') {
    const source = clips.find((entry) => entry.slug === clip.source);
    return { ...base, promptMode: 'director', instruction: clip.prompt, sourceUrl: source?.video ?? null };
  }
  return { ...base, raw: clip.prompt };
}

/** Every run kind, as `?mode=` names it: `/app/lab?mode=speech` opens the Lab on that tool. */
export const RUN_KINDS: readonly RunKind[] = [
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
  ...CLIP_TOOL_KINDS,
  ...IMAGE_TOOL_KINDS,
  'resync',
];

/**
 * A tool `?mode=` opens: a run kind, the influencer builder, which renders reference sheets, or the
 * product avatar, which chains an image run and a lip-sync.
 */
export type LabTool = RunKind | 'influencer' | 'product';

/** Every tool `?mode=` opens. */
export const LAB_TOOLS: readonly LabTool[] = [...RUN_KINDS, 'influencer', 'product'];

export interface LabLink {
  /** The tool to open, from `?mode=`. */
  mode: LabTool | null;
  recipe: string | null;
  /** A showcase slug. */
  from: string | null;
  /** A request to put in the Brief's box, from `?brief=` (the Trends screen links with one). */
  brief: string | null;
  /** Camera moves to choose, from `?move=<id>[,<id>]` (the Apps screen links with one). */
  moves: string[];
  /** An effect to load, from `?effect=<id>`. */
  effect: string | null;
  /** Slot values: every other parameter, trimmed and capped. */
  values: Record<string, string>;
}

/** Parameters that are not recipe slots. */
const LINK_RESERVED: ReadonlySet<string> = new Set(['mode', 'recipe', 'from', 'workspace', 'brief', 'move', 'effect']);

/** Longest Brief request a link may carry. */
const LINK_BRIEF_MAX = 400;

/** Longest slot value a link may carry. */
export const LINK_VALUE_MAX = 200;

/**
 * Reads `?mode=<run kind>`, `?recipe=<id>`, `?from=<slug>`, `?brief=<text>`, `?move=<ids>`,
 * `?effect=<id>` and slot values such as `&product=...`.
 */
export function labLink(search: string): LabLink {
  const params = new URLSearchParams(search);
  const values: Record<string, string> = {};
  for (const [key, value] of params) {
    if (LINK_RESERVED.has(key) || !/^[a-z][a-zA-Z]*$/.test(key)) continue;
    const trimmed = line(value).slice(0, LINK_VALUE_MAX);
    if (trimmed !== '') values[key] = trimmed;
  }
  const pick = (key: string) => {
    const value = params.get(key)?.trim() ?? '';
    return /^[a-z0-9-]{1,80}$/.test(value) ? value : null;
  };
  const brief = line(params.get('brief') ?? '').slice(0, LINK_BRIEF_MAX);
  const mode = LAB_TOOLS.find((tool) => tool === params.get('mode')?.trim()) ?? null;
  const moves = (params.get('move') ?? '')
    .split(',')
    .map((id) => id.trim())
    .filter((id) => /^[a-z0-9-]{1,80}$/.test(id))
    .slice(0, 3);
  return { mode, recipe: pick('recipe'), from: pick('from'), brief: brief === '' ? null : brief, moves, effect: pick('effect'), values };
}

// ── the Brief ───────────────────────────────────────────────────────────────

/** A card that runs one prompt on its models: `POST /lab/runs`. */
export interface BriefRunAction {
  type: 'run';
  title: string;
  kind: 'video' | 'image';
  prompt: string;
  models: string[];
  draft: boolean;
  seconds: number | null;
  aspectRatio: string | null;
  audio: boolean | null;
  tier: string | null;
  /** The concept's Twist level, 0 to 3, when the planner scored it. */
  twist: number | null;
  /** Pictures of the team's references the concept was written with, labelled A, B, C. */
  references: string[];
  /** What running it costs, in USD, markup included. */
  estimateUsd: number;
}

/** A card that loads a recipe with its slots filled. */
export interface BriefRecipeAction {
  type: 'recipe';
  title: string;
  id: string;
  name: string;
  kind: RunKind;
  slots: Record<string, string>;
  models: string[];
  draft: boolean;
  estimateUsd: number;
}

/** A card that finishes a succeeded item: `POST /lab/items/{id}/finish`. */
export interface BriefFinishAction {
  type: 'finish';
  title: string;
  itemId: string;
  model: string;
  tier: string | null;
  upscale: boolean;
  estimateUsd: number;
}

/** A card the Lab runs on its own paths. */
export type BriefAction = BriefRunAction | BriefRecipeAction | BriefFinishAction;

/** Every card a Brief answer holds: the Lab's own, and plans, which run as a chain. */
export type BriefCardAction = BriefAction | PlanAction;

/** One turn of a Brief conversation, as `POST /lab/brief` takes it. */
export interface BriefTurn {
  role: 'user' | 'assistant';
  content: string;
}

/** One line of the streamed answer of `POST /lab/brief`. Pings are not events. */
export type BriefEvent =
  | { type: 'step'; label: string }
  | { type: 'done'; reply: string; actions: BriefCardAction[]; budgetUsd: number | null; totalUsd: number; toolCalls: string[] }
  | { type: 'error'; message: string };

/** A streamed line, read. Null for a ping or a line the Lab does not know. */
export function toBriefEvent(raw: unknown): BriefEvent | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const line = raw as Record<string, unknown>;
  if (line.type === 'step') return text(line.label) === '' ? null : { type: 'step', label: text(line.label) };
  if (line.type === 'error') return { type: 'error', message: text(line.message) || 'The plan stopped. Try again.' };
  if (line.type !== 'done') return null;
  return {
    type: 'done',
    reply: text(line.reply),
    actions: (Array.isArray(line.actions) ? line.actions : [])
      .map(toBriefAction)
      .filter((action): action is BriefCardAction => action !== null),
    budgetUsd: numberOrNull(line.budgetUsd),
    totalUsd: usd(line.totalUsd),
    toolCalls: strings(line.toolCalls),
  };
}

/** Turns the API reads; the Lab sends no more. */
export const BRIEF_MAX_TURNS = 30;

/** The longest turn the API takes, in characters. */
export const BRIEF_MAX_CHARS = 4000;

const text = (value: unknown): string => (typeof value === 'string' ? value : '');
const textOrNull = (value: unknown): string | null => (typeof value === 'string' && value !== '' ? value : null);
const numberOrNull = (value: unknown): number | null =>
  typeof value === 'number' && Number.isFinite(value) ? value : null;
const strings = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === 'string') : [];
const usd = (value: unknown): number => numberOrNull(value) ?? 0;

/** One card from the API, or null for a shape the Lab cannot show. */
export function toBriefAction(raw: unknown): BriefCardAction | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const entry = raw as Record<string, unknown>;
  if (entry.type === 'plan') return toPlanAction(raw);
  const title = text(entry.title);
  if (entry.type === 'run') {
    if (entry.kind !== 'video' && entry.kind !== 'image') return null;
    const models = strings(entry.models);
    if (text(entry.prompt) === '' || models.length === 0) return null;
    return {
      type: 'run',
      title: title || 'Run',
      kind: entry.kind,
      prompt: text(entry.prompt),
      models,
      draft: entry.draft !== false,
      seconds: numberOrNull(entry.seconds),
      aspectRatio: textOrNull(entry.aspectRatio),
      audio: typeof entry.audio === 'boolean' ? entry.audio : null,
      tier: textOrNull(entry.tier),
      twist: numberOrNull(entry.twist),
      references: strings(entry.references),
      estimateUsd: usd(entry.estimateUsd),
    };
  }
  if (entry.type === 'recipe') {
    if (text(entry.id) === '') return null;
    const slots: Record<string, string> = {};
    if (typeof entry.slots === 'object' && entry.slots !== null) {
      for (const [key, value] of Object.entries(entry.slots)) if (typeof value === 'string') slots[key] = value;
    }
    return {
      type: 'recipe',
      title: title || text(entry.name) || 'Recipe',
      id: text(entry.id),
      name: text(entry.name),
      kind: (text(entry.kind) || 'video') as RunKind,
      slots,
      models: strings(entry.models),
      draft: entry.draft !== false,
      estimateUsd: usd(entry.estimateUsd),
    };
  }
  if (entry.type === 'finish') {
    if (text(entry.itemId) === '') return null;
    return {
      type: 'finish',
      title: title || 'Finish',
      itemId: text(entry.itemId),
      model: text(entry.model),
      tier: textOrNull(entry.tier),
      upscale: entry.upscale === true,
      estimateUsd: usd(entry.estimateUsd),
    };
  }
  return null;
}

/** The body of `POST /lab/runs` for a run card. */
export function briefRunBody(action: BriefRunAction, workspaceId: string | null): RunRequest {
  const video = action.kind === 'video';
  return {
    kind: action.kind,
    prompt: action.prompt,
    models: action.models.slice(0, MAX_MODELS),
    draft: action.draft,
    ...(video && action.seconds !== null ? { seconds: action.seconds } : {}),
    ...(action.aspectRatio !== null ? { aspectRatio: action.aspectRatio } : {}),
    ...(video && action.audio !== null ? { audio: action.audio } : {}),
    ...(!action.draft && action.tier !== null ? { tier: action.tier } : {}),
    ...(action.references.length > 0 ? { references: action.references } : {}),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/** The settings a run card is priced with, for the run bar's arithmetic. */
export function briefSettings(action: BriefRunAction): RunSettings {
  const references = action.references.length > 0 ? { references: action.references.length } : {};
  if (action.kind === 'image') {
    return {
      kind: 'image',
      ...(action.tier !== null ? { resolution: action.tier, quality: action.tier } : {}),
      ...(action.aspectRatio !== null ? { aspectRatio: action.aspectRatio } : {}),
      ...references,
      draft: action.draft,
    };
  }
  return {
    kind: 'video',
    ...(action.seconds !== null ? { seconds: action.seconds } : {}),
    ...(action.tier !== null ? { resolution: action.tier } : {}),
    ...(action.audio !== null ? { audio: action.audio } : {}),
    ...(action.aspectRatio !== null ? { aspectRatio: action.aspectRatio } : {}),
    ...references,
    draft: action.draft,
  };
}

/** A run card loaded into the Lab for editing: its prompt as text, its models and settings. */
export function briefPrefill(action: BriefRunAction): Prefill {
  return {
    kind: action.kind,
    promptMode: 'raw',
    video: null,
    image: null,
    raw: action.prompt,
    rawAppend: false,
    script: null,
    instruction: null,
    sourceUrl: null,
    models: action.models.filter((id) => CATALOG.models.some((model) => model.id === id && takes(action.kind, model))),
    look: null,
    moves: [],
    seconds: action.seconds,
    aspectRatio: action.aspectRatio,
    resolution: action.tier,
    audio: action.audio,
    draft: action.draft,
  };
}

/**
 * The body of `POST /lab/runs` for a recipe card: the recipe applied with the card's slots, its
 * fields rendered with its Look and moves. Null for a talking photo, which needs a portrait.
 */
export function recipeRunBody(
  recipe: Recipe,
  slots: Readonly<Record<string, string>>,
  draft: boolean,
  workspaceId: string | null,
): RunRequest | null {
  const prefill = applyRecipe(recipe, slots);
  const look = prefill.look !== null ? (LOOKS.find((entry) => entry.id === prefill.look) ?? null) : null;
  const moves = prefill.moves
    .map((id) => CAMERA_MOVES.find((move) => move.id === id))
    .filter((move) => move !== undefined);
  let prompt: string;
  if (prefill.kind === 'video' && prefill.video) prompt = renderPrompt('video', prefill.video, look, moves);
  else if (prefill.kind === 'image' && prefill.image) prompt = renderPrompt('image', prefill.image, look);
  else return null;
  const video = prefill.kind === 'video';
  return {
    kind: prefill.kind,
    prompt,
    models: prefill.models,
    draft,
    ...(video && prefill.seconds !== null ? { seconds: prefill.seconds } : {}),
    ...(prefill.aspectRatio !== null ? { aspectRatio: prefill.aspectRatio } : {}),
    ...(video && prefill.audio !== null ? { audio: prefill.audio } : {}),
    ...(!draft && prefill.resolution ? { tier: prefill.resolution } : {}),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/** USD the cards still on the table come to: every card not dismissed, plans at their steps' total. */
export function briefTotal(cards: readonly { readonly action: BriefCardAction; readonly dismissed: boolean }[]): number {
  const cents = cards.reduce((sum, card) => (card.dismissed ? sum : sum + Math.round(card.action.estimateUsd * 100)), 0);
  return cents / 100;
}

/** What the transcript says about a plan that ran. */
type ChainRef = Pick<Chain, 'id' | 'status' | 'failedStep' | 'postId'>;

/**
 * The planner's turn as the history keeps it: the reply, then one line per card. A plan that ran
 * names its chain and where it ended, so a later turn can find it and its post.
 */
export function briefTranscript(
  reply: string,
  cards: readonly { readonly action: BriefCardAction; readonly chain?: ChainRef | null }[],
): string {
  const lines = cards.map(({ action, chain = null }) => {
    const price = `$${action.estimateUsd.toFixed(2)}`;
    if (action.type === 'plan') {
      const steps = action.steps.length;
      const line = `- plan "${action.title}": ${steps} ${steps === 1 ? 'step' : 'steps'}, ${price}`;
      if (!chain) return line;
      const ended = chain.status === 'failed' && chain.failedStep !== null ? `failed at step ${chain.failedStep}` : chain.status;
      return `${line}, ran as plan ${chain.id}, ${ended}${chain.postId ? `, post ${chain.postId}` : ''}`;
    }
    if (action.type === 'run') {
      return `- run "${action.title}": ${action.kind}, ${action.models.join(', ')}, ${action.draft ? 'draft' : 'full'}, ${price}`;
    }
    if (action.type === 'recipe') return `- recipe ${action.id} "${action.title}", ${price}`;
    return `- finish item ${action.itemId}${action.upscale ? ' (upscale)' : ''}, ${price}`;
  });
  return lines.length === 0 ? reply : `${reply}\n\nCards:\n${lines.join('\n')}`;
}

/** The turns to send: the last {@link BRIEF_MAX_TURNS}, opening with the customer's, each capped. */
export function briefHistory(turns: readonly BriefTurn[]): BriefTurn[] {
  const kept = turns.slice(-BRIEF_MAX_TURNS);
  const start = kept.findIndex((turn) => turn.role === 'user');
  return (start < 0 ? [] : kept.slice(start))
    .map((turn) => ({ role: turn.role, content: turn.content.trim().slice(0, BRIEF_MAX_CHARS) }))
    .filter((turn) => turn.content !== '');
}

/** Briefs the empty Brief offers, one click each. */
export const BRIEF_EXAMPLES: readonly string[] = [
  'A 20-second trailer for my coffee brand: music first, four shots cut on the beat, film look, under $8',
  'Me as the hero of a game cutscene, with my character sheet from Cast & Sets',
  '3 TikTok ads for my orange water bottle, realistic, under $5 total',
  'One 8-second found-footage clip of a capybara running a board meeting, as cheap as possible',
  'Make a 5 s video of my bottle, caption it, reframe it to 9:16 and post it to TikTok tomorrow at 6 pm',
  'How did my last post do?',
];
