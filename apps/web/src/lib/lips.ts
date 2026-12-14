/**
 * Lip re-sync and the product avatar, the pure half: their fields, the checks before Run, the body
 * each one sends and the settings it is priced with. `director.ts` does the arithmetic, so the
 * figure in the run bar is the one the API holds. Nothing here reads the DOM or the network.
 *
 * A re-sync gives a clip new audio. The worker takes one frame of the clip and animates it with the
 * lip-sync model: the head and face move, the hands and a product in them can move and lose
 * detail, and the clothes and background come from that frame. The product avatar chains two runs
 * the Lab already has: a photo of a person with a product, made from two pictures, then that photo
 * lip-synced to a script or a recording.
 */
import { CATALOG } from '../data/catalog.gen';
import type { CatalogModel } from './catalog';
import type { RunEstimate, RunSettings } from './director';
import { LIPSYNC_TAG, SPEECH_CHARS_PER_SECOND, eligible, estimateRun, tierFor, voiceFor } from './director';
import type { ItemParams, LabRun, RunRequest } from './lab';
import { clipLength, formatTime } from './lab';

function https(value: string): boolean {
  try {
    return new URL(value.trim()).protocol === 'https:';
  } catch {
    return false;
  }
}

/** Unicode characters, as the API counts them. */
function chars(value: string): number {
  return [...value].length;
}

/** Whole seconds typed into a field, or null for anything that is not a whole number. */
function typedSeconds(value: string): number | null {
  return /^\d{1,4}$/.test(value.trim()) ? Number(value.trim()) : null;
}

/** Catalog models that pass `keep`, featured first, then in the catalog's order. */
function featuredFirst(keep: (model: CatalogModel) => boolean): readonly CatalogModel[] {
  const all = CATALOG.models.filter(keep);
  return [...all.filter((model) => model.featured), ...all.filter((model) => !model.featured)];
}

function modelById(id: string): CatalogModel | null {
  return CATALOG.models.find((model) => model.id === id) ?? null;
}

// ── the audio a face speaks ─────────────────────────────────────────────────

/** Where the new audio comes from: a file (an upload or a link), a Lab speech take, or a script. */
export type AudioSource = 'file' | 'take' | 'script';

/** The audio a lip-sync or a re-sync speaks, as the panels keep it. */
export interface SpokenAudio {
  source: AudioSource;
  /** A file or a take: its https link. */
  url: string;
  /** A file or a take: its length in whole seconds, as typed. */
  seconds: string;
  /** A script, voiced first by `speechModel` in `voice`. */
  script: string;
  speechModel: string;
  /** A stock voice of `speechModel`. Empty for its first. */
  voice: string;
}

/** The longest audio a lip-sync or re-sync speaks, and the longest clip a re-sync takes, in seconds. */
export const MAX_LIPS_SECONDS = 120;

/** The longest script, in characters: about {@link MAX_LIPS_SECONDS} of speech. */
export const MAX_SCRIPT_CHARS = MAX_LIPS_SECONDS * SPEECH_CHARS_PER_SECOND;

/** Speech models with stock voices, featured first: the ones a script can be voiced with. */
export const VOICE_MODELS: readonly CatalogModel[] = featuredFirst(
  (model) => model.kind === 'speech' && (model.voices ?? []).length > 0,
);

/** The speech model a script starts with: the first featured one with stock voices. */
export const DEFAULT_SPEECH_MODEL = VOICE_MODELS[0]?.id ?? '';

export const EMPTY_SPOKEN: SpokenAudio = {
  source: 'file',
  url: '',
  seconds: '',
  script: '',
  speechModel: DEFAULT_SPEECH_MODEL,
  voice: '',
};

/**
 * Seconds a script takes to say, rounded up, as the quote reads it: one second per
 * {@link SPEECH_CHARS_PER_SECOND} characters. Null for an empty script.
 */
export function spokenSeconds(script: string): number | null {
  const count = chars(script.trim());
  return count === 0 ? null : Math.max(1, Math.ceil(count / SPEECH_CHARS_PER_SECOND));
}

/** The length the audio is quoted on: a file's as typed, a script's as it reads. Null when unknown. */
export function audioLength(audio: SpokenAudio): number | null {
  return audio.source === 'script' ? spokenSeconds(audio.script) : typedSeconds(audio.seconds);
}

/** The audio as the quote reads it: its length, and a script's characters and speech model. */
function spokenSettings(audio: SpokenAudio): Pick<RunSettings, 'seconds' | 'characters' | 'speechModel'> {
  const seconds = audioLength(audio) ?? undefined;
  if (audio.source !== 'script') return { seconds };
  return { seconds, characters: chars(audio.script.trim()), speechModel: audio.speechModel };
}

/** Why the audio cannot be sent yet, or null. */
export function spokenBlocked(audio: SpokenAudio): string | null {
  if (audio.source === 'script') {
    const script = audio.script.trim();
    if (script === '') return 'Write the script.';
    if (chars(script) > MAX_SCRIPT_CHARS) {
      return `Keep the script to ${MAX_SCRIPT_CHARS} characters, about ${MAX_LIPS_SECONDS} seconds of speech.`;
    }
    return VOICE_MODELS.some((model) => model.id === audio.speechModel) ? null : 'Pick a voice model.';
  }
  if (!https(audio.url)) return audio.source === 'take' ? 'Pick a speech take.' : 'Add the audio file or its https:// link.';
  const seconds = typedSeconds(audio.seconds);
  if (seconds === null || seconds < 1 || seconds > MAX_LIPS_SECONDS) {
    return `Set the audio length: 1 to ${MAX_LIPS_SECONDS} seconds.`;
  }
  return null;
}

/**
 * The request fields for the audio: the file and its length under `lengthKey`, or the script with
 * the speech model and the stock voice it speaks in.
 */
function spokenFields(audio: SpokenAudio, lengthKey: 'seconds' | 'audioSeconds'): Partial<RunRequest> {
  if (audio.source === 'script') {
    const model = modelById(audio.speechModel);
    const voice = model ? voiceFor(model, { voice: audio.voice === '' ? undefined : audio.voice }) : null;
    return { script: audio.script.trim(), speechModel: audio.speechModel, ...(voice !== null ? { voice } : {}) };
  }
  return { audioUrl: audio.url.trim(), [lengthKey]: Number(audio.seconds.trim()) };
}

/** A sound take the Lab already shows: its file, its length, and a line to know it by. */
export interface SpeechTake {
  runId: string;
  url: string;
  /** Whole seconds, when the API measured the file. */
  seconds: number | null;
  label: string;
  model: string;
}

/** The longest label a take carries. */
const TAKE_LABEL_MAX = 80;

/**
 * Succeeded speech and voice change takes with a sound file, in the order of `runs`, each file once
 * and at most `most` of them.
 */
export function speechTakes(runs: readonly (LabRun | null | undefined)[], most = 12): SpeechTake[] {
  const seen = new Set<string>();
  const found: SpeechTake[] = [];
  for (const run of runs) {
    if (!run || (run.kind !== 'speech' && run.kind !== 'voice')) continue;
    const said = run.prompt?.split('\n').find((part) => part.trim() !== '')?.trim() ?? '';
    const label = said === '' ? (run.kind === 'voice' ? 'Voice change' : 'Speech') : said.slice(0, TAKE_LABEL_MAX);
    for (const item of run.items) {
      const output = item.status === 'succeeded' ? item.outputs.find((entry) => entry.kind === 'audio') : undefined;
      if (!output || seen.has(output.url)) continue;
      seen.add(output.url);
      found.push({ runId: run.id, url: output.url, seconds: clipLength(output.seconds, null), label, model: item.model });
    }
  }
  return found.slice(0, most);
}

/** The audio fields with a take picked: its link, and its length when the API measured it. */
export function pickTake(audio: SpokenAudio, take: SpeechTake): SpokenAudio {
  return { ...audio, source: 'take', url: take.url, seconds: take.seconds === null ? audio.seconds : String(take.seconds) };
}

// ── lip re-sync ─────────────────────────────────────────────────────────────

/** How the frame to animate is chosen: the worker picks the best one, or the time the user set. */
export type FrameChoice = 'best' | 'time';

export interface ResyncFields {
  audio: SpokenAudio;
  frame: FrameChoice;
  /** The time of the frame to animate, in seconds from the start, when `frame` is `time`. */
  frameSeconds: number;
}

export const EMPTY_RESYNC: ResyncFields = { audio: EMPTY_SPOKEN, frame: 'best', frameSeconds: 0 };

/** The settings a re-sync is priced and its model checked with: the new audio's length. */
export function resyncSettings(fields: ResyncFields): RunSettings {
  return { kind: 'resync', ...spokenSettings(fields.audio) };
}

/** Why a re-sync cannot run yet, or null. `source.seconds` is the clip length as typed, null when blank. */
export function resyncBlocked(fields: ResyncFields, source: { url: string; seconds: number | null }): string | null {
  if (!https(source.url)) return 'Add the source clip URL.';
  const length = source.seconds;
  if (length === null || !Number.isInteger(length) || length < 1 || length > MAX_LIPS_SECONDS) {
    return `Set the clip length: 1 to ${MAX_LIPS_SECONDS} seconds.`;
  }
  if (fields.frame === 'time' && !(Number.isFinite(fields.frameSeconds) && fields.frameSeconds >= 0 && fields.frameSeconds < length)) {
    return 'Set a frame time inside the clip.';
  }
  return spokenBlocked(fields.audio);
}

/** The body of `POST /lab/runs` for a re-sync: the clip, the frame when one is set, and the audio. */
export function resyncBody(
  fields: ResyncFields,
  source: { url: string; seconds: number },
  models: string[],
  options: { tier?: string; workspaceId?: string | null } = {},
): RunRequest {
  return {
    kind: 'resync',
    models,
    sourceVideoUrl: source.url.trim(),
    seconds: source.seconds,
    ...(fields.frame === 'time' ? { frameSeconds: Math.round(Math.max(0, fields.frameSeconds) * 1000) / 1000 } : {}),
    ...spokenFields(fields.audio, 'audioSeconds'),
    ...(options.tier ? { tier: options.tier } : {}),
    ...(options.workspaceId ? { workspaceId: options.workspaceId } : {}),
  };
}

/** What a re-sync take says about its frame, `frame 0:03.20`, or null when the API did not say. */
export function frameLabel(params: ItemParams): string | null {
  return params.frameSeconds === undefined ? null : `frame ${formatTime(params.frameSeconds)}`;
}

// ── the product avatar ──────────────────────────────────────────────────────

/** Image models that take two pictures, the person and the product, featured first. */
export const PHOTO_MODELS: readonly CatalogModel[] = featuredFirst(
  (model) => model.kind === 'image' && model.maxReferences >= 2,
);

/** Lip-sync models, featured first. */
export const LIP_MODELS: readonly CatalogModel[] = featuredFirst((model) => model.tags.includes(LIPSYNC_TAG));

/** The image model a product photo starts with: it keeps a face and a product from two pictures. */
export const PRODUCT_IMAGE_MODEL = 'google/gemini-nano-banana-2.1';

/** The frames a product avatar comes in: the ones the lip-sync model makes. */
export const PRODUCT_FRAMES = ['9:16', '1:1', '16:9'] as const;

export type ProductFrame = (typeof PRODUCT_FRAMES)[number];

/** Step 1 makes the photo; step 2 makes it talk. */
export type ProductStep = 'photo' | 'talk';

export interface ProductFields {
  /** The person: a saved character's picture, or an upload. */
  portrait: string;
  /** The product. */
  product: string;
  /** Anything else about the photo. Optional. */
  note: string;
  imageModel: string;
  frame: ProductFrame;
  /** What the photo says in step 2. */
  audio: SpokenAudio;
  lipModel: string;
}

export interface ProductState {
  fields: ProductFields;
  /** The step Run runs. */
  step: ProductStep;
  /** Photo runs this mode started, newest first. */
  photos: string[];
  /** The photo step 2 animates, or null until one is approved. */
  approved: string | null;
}

export function emptyProduct(): ProductState {
  const image = PHOTO_MODELS.find((model) => model.id === PRODUCT_IMAGE_MODEL) ?? PHOTO_MODELS[0];
  return {
    fields: {
      portrait: '',
      product: '',
      note: '',
      imageModel: image?.id ?? '',
      frame: '9:16',
      audio: { ...EMPTY_SPOKEN, source: 'script' },
      lipModel: LIP_MODELS[0]?.id ?? '',
    },
    step: 'photo',
    photos: [],
    approved: null,
  };
}

/** The longest note a product photo takes, in characters. */
export const MAX_PRODUCT_NOTE = 300;

/** One sentence: one line, a capital first, a full stop last. Empty stays empty. */
function asSentence(value: string): string {
  const flat = value.replace(/\s+/g, ' ').trim();
  if (flat === '') return '';
  const capped = flat.charAt(0).toUpperCase() + flat.slice(1);
  return /[.!?]$/.test(capped) ? capped : `${capped}.`;
}

/**
 * The prompt a product photo is made from, one line each: the person from the first picture holds
 * the product from the second, face clear and mouth closed, so step 2 has a face to animate. The
 * first line is short, as History shows it; the note goes last.
 */
export function productPrompt(note: string): string {
  return [
    'A product photo of a person holding a product.',
    'The person is the one in the first image. They hold the product in the second image at chest height and show it to the camera.',
    'Keep the person exactly as in the first image: face, hair, skin and build.',
    'Keep the product exactly as in the second image: shape, colours, label and text.',
    'Head and shoulders in frame, facing the camera, mouth closed, the whole face visible and clear of the product.',
    'Soft even light, sharp focus, a realistic photo.',
    asSentence(note.slice(0, MAX_PRODUCT_NOTE)),
  ]
    .filter(Boolean)
    .join('\n');
}

/** The settings step 1 is priced and its model checked with: one image from two pictures. */
export function photoSettings(fields: ProductFields): RunSettings {
  return { kind: 'image', count: 1, references: 2, aspectRatio: fields.frame, quality: 'medium' };
}

/** The settings step 2 is priced and its model checked with: the audio's length in the frame. */
export function talkSettings(fields: ProductFields): RunSettings {
  return { kind: 'lipsync', aspectRatio: fields.frame, ...spokenSettings(fields.audio) };
}

/** What step 1 costs before it is sent. */
export function photoEstimate(fields: ProductFields): RunEstimate {
  const model = modelById(fields.imageModel);
  return estimateRun(model ? [model] : [], photoSettings(fields));
}

/** What step 2 costs before it is sent. */
export function talkEstimate(fields: ProductFields): RunEstimate {
  const model = modelById(fields.lipModel);
  return estimateRun(model ? [model] : [], talkSettings(fields));
}

/** Why step 1 cannot run yet, or null. */
export function photoBlocked(fields: ProductFields): string | null {
  if (!https(fields.portrait)) return 'Add the portrait.';
  if (!https(fields.product)) return 'Add the product picture.';
  const model = modelById(fields.imageModel);
  if (model === null || !PHOTO_MODELS.includes(model)) return 'Pick an image model that takes two pictures.';
  return eligible(model, photoSettings(fields));
}

/** Why step 2 cannot run yet, or null. */
export function talkBlocked(state: ProductState): string | null {
  if (state.approved === null) return 'Approve a photo first.';
  const model = modelById(state.fields.lipModel);
  if (model === null || !LIP_MODELS.includes(model)) return 'Pick a lip-sync model.';
  return spokenBlocked(state.fields.audio) ?? eligible(model, talkSettings(state.fields));
}

/** The body of step 1: an image run with the portrait and the product as its two references. */
export function photoBody(fields: ProductFields, workspaceId: string | null): RunRequest {
  const model = modelById(fields.imageModel);
  return {
    kind: 'image',
    prompt: productPrompt(fields.note),
    models: [fields.imageModel],
    references: [fields.portrait.trim(), fields.product.trim()],
    aspectRatio: fields.frame,
    count: 1,
    ...(model ? { tier: tierFor(model, photoSettings(fields)) } : {}),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/**
 * The body of step 2: a lip-sync of the approved photo. `seconds` is the length it is priced on: a
 * recording's own, or the script's as it reads.
 */
export function talkBody(state: ProductState, workspaceId: string | null): RunRequest {
  const { fields } = state;
  const model = modelById(fields.lipModel);
  return {
    kind: 'lipsync',
    models: [fields.lipModel],
    firstFrame: (state.approved ?? '').trim(),
    aspectRatio: fields.frame,
    seconds: audioLength(fields.audio) ?? 1,
    ...spokenFields(fields.audio, 'seconds'),
    ...(model ? { tier: tierFor(model, talkSettings(fields)) } : {}),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/** What Run does in the product avatar: the open step, its price, why it cannot run, its body. */
export interface ProductPlan {
  step: ProductStep;
  settings: RunSettings;
  estimate: RunEstimate;
  blocked: string | null;
  /** Null while `blocked` says why. */
  body: RunRequest | null;
}

export function productPlan(state: ProductState, workspaceId: string | null): ProductPlan {
  if (state.step === 'photo') {
    const blocked = photoBlocked(state.fields);
    return {
      step: 'photo',
      settings: photoSettings(state.fields),
      estimate: photoEstimate(state.fields),
      blocked,
      body: blocked === null ? photoBody(state.fields, workspaceId) : null,
    };
  }
  const blocked = talkBlocked(state);
  return {
    step: 'talk',
    settings: talkSettings(state.fields),
    estimate: talkEstimate(state.fields),
    blocked,
    body: blocked === null ? talkBody(state, workspaceId) : null,
  };
}

/** The state with a photo run started: it heads the list. */
export function withPhoto(state: ProductState, runId: string): ProductState {
  return { ...state, photos: [runId, ...state.photos.filter((id) => id !== runId)] };
}

/** The state with a photo approved: step 2 opens on it. */
export function approvePhoto(state: ProductState, url: string): ProductState {
  return { ...state, approved: url, step: 'talk' };
}
