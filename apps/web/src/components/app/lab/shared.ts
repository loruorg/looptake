/**
 * What the Lab's components share: the catalog by kind, the screen's own state shapes, and the
 * few browser checks (which media the CSP lets the page show).
 */
import { CATALOG } from '../../../data/catalog.gen';
import { GENERATED_REFERENCE_JOBS } from '../../../data/plans.gen';
import { LANGUAGES } from '../../../data/languages';
import type { CatalogModel } from '../../../lib/catalog';
import { defaultImageToolModel } from '../../../lib/clipTools';
import type { ClipToolKind, ImageToolKind, LabTool, RunKind } from '../../../lib/director';
import { DEFAULT_TRANSCRIBE_MODEL, isClipTool, isImageTool, takes } from '../../../lib/director';
import type { ReferenceKind } from '../../../lib/lab';

/** Compare holds this many models. */
export const MAX_COMPARE = 6;

export type Mode = 'image' | 'video' | 'audio' | 'edit' | 'cliptools' | 'imagetools' | 'influencer' | 'product';

/** The ways to work on a clip, a portrait or a recording that exists. */
export type EditTask = 'restyle' | 'upscale' | 'caption' | 'remix' | 'faceswap' | 'avatar' | 'dub' | 'lipsync' | 'resync';

/** The three things the Audio mode makes. */
export type AudioTask = 'speech' | 'voice' | 'music';

export const MODELS_BY_ID: ReadonlyMap<string, CatalogModel> = new Map(
  CATALOG.models.map((model) => [model.id, model]),
);

/** The models a run kind takes: featured first, then the catalog's own order. */
export function modelsOf(kind: RunKind): readonly CatalogModel[] {
  const all = CATALOG.models.filter((model) => takes(kind, model));
  return [...all.filter((model) => model.featured), ...all.filter((model) => !model.featured)];
}

/** Where a run kind lives on the screen: its mode, and its task within the mode. */
export interface Place {
  mode: Mode;
  task?: EditTask;
  audio?: AudioTask;
  clip?: ClipToolKind;
  picture?: ImageToolKind;
}

/** True when the catalog has a model that swaps faces. Without one the tool is not shown. */
export const FACESWAP_LIVE = modelsOf('faceswap').length > 0;

/** The mode and task that run a kind or open a tool, for `?mode=` and `?model=` links. */
export function placeOf(kind: LabTool): Place {
  if (isClipTool(kind)) return { mode: 'cliptools', clip: kind };
  if (isImageTool(kind)) return { mode: 'imagetools', picture: kind };
  switch (kind) {
    case 'influencer':
    case 'product':
      return { mode: kind };
    case 'faceswap':
      return FACESWAP_LIVE ? { mode: 'edit', task: kind } : { mode: 'edit', task: 'restyle' };
    case 'image':
    case 'video':
      return { mode: kind };
    case 'edit':
      return { mode: 'edit', task: 'restyle' };
    case 'speech':
    case 'voice':
    case 'music':
      return { mode: 'audio', audio: kind };
    default:
      return { mode: 'edit', task: kind };
  }
}

/** The run kind a mode and its task run. */
export function kindOf(
  mode: Mode,
  task: EditTask,
  audio: AudioTask,
  clip: ClipToolKind = 'trim',
  picture: ImageToolKind = 'cutout',
): RunKind {
  if (mode === 'audio') return audio;
  if (mode === 'cliptools') return clip;
  if (mode === 'imagetools') return picture;
  // The influencer builder renders character sheets, which are image runs. The product avatar picks
  // its own models, so the Lab's picker is not shown for it.
  if (mode === 'influencer' || mode === 'product') return 'image';
  if (mode !== 'edit') return mode;
  return task === 'restyle' ? 'edit' : task;
}

/** The speech model a dub starts with. */
const DEFAULT_DUB_MODEL = 'heygen/heygen-voice-1';

/**
 * The model an image or video run starts with: the one the plans' reference jobs run on, so the
 * Lab's first pick costs what the pricing page counts.
 */
const REFERENCE_MODEL: Partial<Record<RunKind, string>> = {
  video: GENERATED_REFERENCE_JOBS.find((job) => job.seconds !== null)?.model,
  image: GENERATED_REFERENCE_JOBS.find((job) => job.seconds === null)?.model,
};

/** The model a kind starts with: its reference model, else its first featured model, else its first. */
export function defaultModelFor(kind: RunKind): string[] {
  const reference = REFERENCE_MODEL[kind];
  if (reference && MODELS_BY_ID.has(reference)) return [reference];
  if (kind === 'dub' && MODELS_BY_ID.has(DEFAULT_DUB_MODEL)) return [DEFAULT_DUB_MODEL];
  if (kind === 'caption' && MODELS_BY_ID.has(DEFAULT_TRANSCRIBE_MODEL)) return [DEFAULT_TRANSCRIBE_MODEL];
  if (isImageTool(kind)) return defaultImageToolModel();
  const first = modelsOf(kind)[0];
  return first ? [first.id] : [];
}

/** Extensions read as a video clip. Anything else a voice change or dub gets is a recording. */
const VIDEO_EXTENSIONS = /\.(mp4|mov|webm)$/i;

/** True when a source URL names a video clip (`.mp4`, `.mov`, `.webm`), not a recording. */
export function isVideoUrl(url: string): boolean {
  try {
    return VIDEO_EXTENSIONS.test(new URL(url.trim()).pathname);
  } catch {
    return false;
  }
}

/** A language tag's name, or the tag when the list does not have it. */
export function languageName(tag: string): string {
  return LANGUAGES.find((language) => language.tag === tag)?.name ?? tag;
}

/** Whole seconds typed into a field, or null when it is not a whole number from 1 to `max`. */
export function wholeSeconds(text: string, max: number): number | null {
  if (!/^\d{1,4}$/.test(text.trim())) return null;
  const value = Number(text.trim());
  return value >= 1 && value <= max ? value : null;
}

/**
 * A reference attached to the next run. Its label (A, B, C) is its place in the list. `refId` is
 * null for an output attached straight from a result.
 */
export interface Attached {
  key: string;
  refId: string | null;
  kind: ReferenceKind | 'image';
  name: string;
  description: string;
  url: string;
  /** What it plays in this shot. Written into the Cast section. */
  role: string;
  voice: string;
}

export interface LabSettings {
  aspectRatio: string;
  /** Seconds of video. */
  seconds: number;
  /** Empty means each model's own default. */
  resolution: string;
  quality: 'low' | 'medium' | 'high';
  audio: boolean;
  count: number;
  /** As typed. Empty means a random seed. */
  seed: string;
  draft: boolean;
  upscaleMode: 'precise' | 'creative';
}

export const DEFAULT_SETTINGS: LabSettings = {
  aspectRatio: '9:16',
  seconds: 6,
  resolution: '720p',
  quality: 'medium',
  audio: true,
  count: 1,
  seed: '',
  draft: false,
  upscaleMode: 'precise',
};

/** Seconds a video run can ask for. Each chip greys out the models it excludes. */
export const DURATIONS = [4, 5, 6, 8, 10, 15, 20, 30] as const;

/** Frames offered, in the order a short-form editor reaches for them. */
export const FRAMES = ['9:16', '4:5', '1:1', '4:3', '3:4', '16:9', '21:9'] as const;

export const VIDEO_RESOLUTIONS = ['480p', '720p', '1080p', '2K', '4K'] as const;
export const IMAGE_RESOLUTIONS = ['1K', '2K', '4K'] as const;

/** Tags shown as filters, most asked-for first. A tag no model of the kind carries is not shown. */
const TAG_ORDER = [
  'realism',
  'budget',
  'dialogue',
  'cinematic',
  'anime',
  'stylized',
  'motion-graphics',
  'product',
  'text',
  'vector',
  'design',
  'long',
  'audio',
  'fast',
  'consistency',
  'edit',
  '4k',
  'multi-shot',
  'prompt-following',
  'restyle',
  'swap',
  'lipsync',
  'expressive',
  'narration',
  'cloning',
  'multi-speaker',
  'instructions',
  'multilingual',
  'sfx',
  'instrumental',
  'vocals',
];

export function tagsOf(models: readonly CatalogModel[]): string[] {
  const present = new Set(models.flatMap((model) => model.tags));
  return TAG_ORDER.filter((tag) => present.has(tag));
}

const TAG_LABELS: Record<string, string> = {
  '4k': '4K',
  'motion-graphics': 'Motion graphics',
  'multi-shot': 'Multi-shot',
  'prompt-following': 'Follows prompts',
  'image-to-video': 'Image to video',
  lipsync: 'Lipsync',
  cloning: 'Voice cloning',
  'multi-speaker': 'Multi-speaker',
  sfx: 'Sound effects',
};

export function tagLabel(tag: string): string {
  return TAG_LABELS[tag] ?? tag.charAt(0).toUpperCase() + tag.slice(1);
}

/** Origins the CSP `img-src` and `media-src` allow besides this site. */
const MEDIA_ORIGINS = ['https://cdn.looptake.com'];

/** True when the page may show this URL inline: this site or the media CDN, over http(s). */
export function displayable(url: string): boolean {
  if (typeof window === 'undefined') return false;
  try {
    const parsed = new URL(url, window.location.href);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return false;
    return parsed.origin === window.location.origin || MEDIA_ORIGINS.includes(parsed.origin);
  } catch {
    return false;
  }
}

/** A URL safe for an `href`: http or https only. */
export function safeHref(url: string): string | null {
  try {
    const parsed = new URL(url, typeof window === 'undefined' ? 'https://looptake.com' : window.location.href);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.href : null;
  } catch {
    return null;
  }
}

/** The host name of a URL, for a file the page cannot show inline. */
export function hostOf(url: string): string {
  try {
    return new URL(url, typeof window === 'undefined' ? 'https://looptake.com' : window.location.href).hostname;
  } catch {
    return 'file';
  }
}

/** True for an absolute https URL, which is what the API fetches. */
export function isHttpsUrl(value: string): boolean {
  try {
    return new URL(value.trim()).protocol === 'https:';
  } catch {
    return false;
  }
}

/** `0:07`, `2:41`. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

/** `9:16` as a CSS aspect ratio, or null for a value that is not two positive numbers. */
export function cssRatio(frame: string | null | undefined): string | null {
  const match = /^(\d+(?:\.\d+)?):(\d+(?:\.\d+)?)$/.exec(frame ?? '');
  if (!match) return null;
  const width = Number(match[1]);
  const height = Number(match[2]);
  return width > 0 && height > 0 ? `${width} / ${height}` : null;
}

/** True when the reader asked the system for less motion. Read in the browser only. */
export function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

let keyCounter = 0;

/** A key for a list row the browser made. */
export function localKey(prefix: string): string {
  keyCounter += 1;
  return `${prefix}-${Date.now().toString(36)}-${keyCounter}`;
}
