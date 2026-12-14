/**
 * The Lab's clip tools and image tools, as the browser sends them: their fields, what each refuses
 * before Run, and the exact body of `POST /lab/runs`.
 *
 * Clip tools (trim, reframe, sound, speed, grade, join) run only ffmpeg on Looptake's workers. They
 * take no model, use nothing of a plan and are rate limited per team. Image tools (cutout, relight,
 * expand) send a picture to an image model that takes a reference, priced as one image. The limits
 * mirror `looptake_core::clip_tools` and `looptake_core::image_tools`.
 */
import { CATALOG } from '../data/catalog.gen';
import type { CatalogModel } from './catalog';
import { quoteUsd } from './catalog';
import type { ClipToolKind, ImageToolKind } from './director';
import { editsPictures } from './director';
import type { RunRequest } from './lab';
import { https, parseTime } from './lab';

/** The longest source a clip tool works on, in seconds. For a join, the clips together. */
export const MAX_CLIP_TOOL_SECONDS = 300;

/** The shortest cut a trim makes, in seconds. */
export const MIN_TRIM_SECONDS = 0.5;

/** The slowest and fastest a speed change plays. */
export const SPEED_MIN = 0.5;
export const SPEED_MAX = 2;

/** How many clips a join takes. */
export const JOIN_MIN_CLIPS = 2;
export const JOIN_MAX_CLIPS = 10;

/** Clip tool runs a team may start in each window. Mirrors the API's `ClipTools` limit. */
export const CLIP_TOOL_RUNS = 20;
export const CLIP_TOOL_WINDOW_MINUTES = 5;

/** The frames a reframe makes. */
export type ClipFrame = '9:16' | '1:1' | '4:5' | '16:9';

export const CLIP_FRAMES: readonly ClipFrame[] = ['9:16', '1:1', '4:5', '16:9'];

export type ClipFit = 'crop' | 'pad';

export type SoundEdit = 'extract' | 'remove';

export type Grade = 'warm' | 'cool' | 'mono' | 'noir' | 'faded' | 'contrast' | 'vivid' | 'vhs' | 'film';

export interface GradeInfo {
  readonly id: Grade;
  readonly label: string;
  readonly summary: string;
  /** A CSS filter near the ffmpeg chain, for the preview only. */
  readonly preview: string;
}

/** The colour presets, in the order the panel shows them. */
export const GRADES: readonly GradeInfo[] = [
  { id: 'warm', label: 'Warm', summary: 'More red and gold, less blue.', preview: 'sepia(0.25) saturate(1.1) hue-rotate(-8deg)' },
  { id: 'cool', label: 'Cool', summary: 'More blue, a little less colour.', preview: 'saturate(0.95) hue-rotate(12deg) brightness(1.02)' },
  { id: 'mono', label: 'Mono', summary: 'Black and white.', preview: 'grayscale(1) contrast(1.05)' },
  { id: 'noir', label: 'Noir', summary: 'Hard black and white with dark corners.', preview: 'grayscale(1) contrast(1.35) brightness(0.95)' },
  { id: 'faded', label: 'Faded film', summary: 'Lifted blacks, soft colour.', preview: 'contrast(0.85) saturate(0.8) brightness(1.06) sepia(0.1)' },
  { id: 'contrast', label: 'High contrast', summary: 'Deeper shadows, brighter highlights.', preview: 'contrast(1.3) saturate(1.12)' },
  { id: 'vivid', label: 'Vivid', summary: 'Strong colour.', preview: 'saturate(1.45) contrast(1.08)' },
  { id: 'vhs', label: 'VHS', summary: 'Soft picture, colour fringes and grain.', preview: 'saturate(1.25) contrast(1.1) blur(0.4px)' },
  { id: 'film', label: 'Film', summary: 'Grain, softness and lifted blacks. Takes the AI sheen off.', preview: 'contrast(0.92) saturate(0.9) sepia(0.12) blur(0.5px)' },
];

export type Light = 'golden-hour' | 'softbox' | 'neon' | 'overcast' | 'candle';

/** The light presets of a relight. Mirrors `looptake_core::image_tools::Light`. */
export const LIGHTS: readonly { readonly id: Light; readonly label: string; readonly summary: string }[] = [
  { id: 'golden-hour', label: 'Golden hour', summary: 'Low, warm sun from one side.' },
  { id: 'softbox', label: 'Studio softbox', summary: 'Soft, even studio light.' },
  { id: 'neon', label: 'Neon', summary: 'Magenta and cyan from each side.' },
  { id: 'overcast', label: 'Overcast', summary: 'Flat daylight with no hard shadows.' },
  { id: 'candle', label: 'Candle', summary: 'Dim, warm light from below.' },
];

/** The model a relight or an expand runs on unless another is picked. */
export const IMAGE_EDIT_MODEL = 'google/gemini-nano-banana-2.1';

/** Whether a model can make a transparent background. */
export function makesTransparent(model: CatalogModel): boolean {
  return model.params.includes('background');
}

/** The model an image tool starts with. */
export function defaultImageToolModel(): string[] {
  return CATALOG.models.some((entry) => entry.id === IMAGE_EDIT_MODEL) ? [IMAGE_EDIT_MODEL] : [];
}

// ── clip tools ──────────────────────────────────────────────────────────────

/** One clip of a join: its link and whole seconds, as typed or read from the file. */
export interface JoinClip {
  url: string;
  seconds: string;
}

/** What the six clip tools ask for besides the source clip, which all but join share. */
export interface ClipFields {
  /** Trim: `0:01.50` or `1.5`, as typed. */
  start: string;
  end: string;
  frame: ClipFrame;
  fit: ClipFit;
  /** Reframe with crop: 0 the left edge, 1 the right. */
  position: number;
  sound: SoundEdit;
  speed: number;
  grade: Grade;
  clips: JoinClip[];
  /** Join: a music or voice track mixed under the clips. Optional. */
  track: string;
  /** Join with a track: end each clip on a beat of the track. */
  onBeat: boolean;
}

export const EMPTY_CLIP: ClipFields = {
  start: '0:00.00',
  end: '',
  frame: '9:16',
  fit: 'crop',
  position: 0.5,
  sound: 'extract',
  speed: 1.5,
  grade: 'warm',
  clips: [
    { url: '', seconds: '' },
    { url: '', seconds: '' },
  ],
  track: '',
  onBeat: true,
};

/** Whole seconds typed into a field, or null. */
function whole(text: string): number | null {
  return /^\d{1,4}$/.test(text.trim()) ? Number(text.trim()) : null;
}

/** The clips of a join together, in whole seconds. Null while any clip has no length. */
export function joinSeconds(clips: readonly JoinClip[]): number | null {
  let total = 0;
  for (const clip of clips) {
    const seconds = whole(clip.seconds);
    if (seconds === null || seconds < 1) return null;
    total += seconds;
  }
  return total;
}

/** A trim's cut in seconds, or null when the fields do not read as times. */
export function trimCut(fields: Pick<ClipFields, 'start' | 'end'>): { start: number; end: number } | null {
  const start = parseTime(fields.start);
  const end = parseTime(fields.end);
  return start === null || end === null ? null : { start, end };
}

/** A speed to two decimals, inside the range. */
export function clampSpeed(value: number): number {
  if (!Number.isFinite(value)) return 1;
  return Math.min(SPEED_MAX, Math.max(SPEED_MIN, Math.round(value * 100) / 100));
}

/**
 * Why a clip tool cannot run yet, or null. `source.seconds` is the clip length as typed, null when
 * blank; a join reads its own clips instead.
 */
export function clipToolBlocked(
  kind: ClipToolKind,
  fields: ClipFields,
  source: { url: string; seconds: number | null },
): string | null {
  if (kind === 'join') {
    if (fields.clips.length < JOIN_MIN_CLIPS) return `Add at least ${JOIN_MIN_CLIPS} clips.`;
    if (fields.clips.length > JOIN_MAX_CLIPS) return `A join takes at most ${JOIN_MAX_CLIPS} clips.`;
    if (fields.clips.some((clip) => !https(clip.url))) return 'Add a link or a file for every clip.';
    const total = joinSeconds(fields.clips);
    if (total === null) return 'Set the length of every clip in whole seconds.';
    if (total > MAX_CLIP_TOOL_SECONDS) return `The clips add up to ${total} seconds. A join takes ${MAX_CLIP_TOOL_SECONDS} at most.`;
    if (fields.track.trim() !== '' && !https(fields.track)) return 'The track needs a full https:// link.';
    return null;
  }
  if (!https(source.url)) return 'Add the source clip.';
  const length = source.seconds;
  if (length === null || !Number.isInteger(length) || length < 1 || length > MAX_CLIP_TOOL_SECONDS) {
    return `Set the clip length: 1 to ${MAX_CLIP_TOOL_SECONDS} seconds.`;
  }
  if (kind === 'trim') {
    const cut = trimCut(fields);
    if (cut === null) return 'Set the start and the end, such as 0:01.50.';
    if (cut.end <= cut.start) return 'The end must come after the start.';
    if (cut.end > length) return `The end is past the clip, which is ${length} seconds long.`;
    if (cut.end - cut.start < MIN_TRIM_SECONDS) return 'Keep at least half a second.';
  }
  if (kind === 'speed' && (fields.speed < SPEED_MIN || fields.speed > SPEED_MAX)) {
    return `Set the speed from ${SPEED_MIN}x to ${SPEED_MAX}x.`;
  }
  return null;
}

/** The body of `POST /lab/runs` for a clip tool: exactly the fields its kind uses, and no models. */
export function clipToolBody(
  kind: ClipToolKind,
  fields: ClipFields,
  source: { url: string; seconds: number },
  workspaceId: string | null = null,
): RunRequest {
  const owner = workspaceId ? { workspaceId } : {};
  if (kind === 'join') {
    const track = fields.track.trim();
    return {
      kind,
      clips: fields.clips.map((clip) => clip.url.trim()),
      seconds: joinSeconds(fields.clips) ?? 0,
      ...(track !== '' ? { audioUrl: track, ...(fields.onBeat ? { onBeat: true } : {}) } : {}),
      ...owner,
    };
  }
  const base = { kind, sourceVideoUrl: source.url.trim(), seconds: source.seconds, ...owner };
  switch (kind) {
    case 'trim': {
      const cut = trimCut(fields) ?? { start: 0, end: source.seconds };
      return { ...base, start: cut.start, end: cut.end };
    }
    case 'reframe':
      return fields.fit === 'pad'
        ? { ...base, aspectRatio: fields.frame, fit: 'pad' }
        : { ...base, aspectRatio: fields.frame, fit: 'crop', position: Math.round(fields.position * 1000) / 1000 };
    case 'sound':
      return { ...base, mode: fields.sound };
    case 'speed':
      return { ...base, speed: clampSpeed(fields.speed) };
    case 'grade':
      return { ...base, preset: fields.grade };
  }
}

/** Seconds as a person writes them: `1.25 s`, `4 s`. */
function said(seconds: number): string {
  return `${Number(seconds.toFixed(3))} s`;
}

/** What a clip tool run does, in a line. Mirrors `ClipEdit::describe`, which the API stores. */
export function clipToolTitle(
  body: Pick<RunRequest, 'kind' | 'start' | 'end' | 'aspectRatio' | 'fit' | 'mode' | 'speed' | 'preset' | 'clips' | 'audioUrl' | 'onBeat'>,
): string {
  switch (body.kind) {
    case 'trim':
      return `Trim from ${said(body.start ?? 0)} to ${said(body.end ?? 0)}.`;
    case 'reframe':
      return body.fit === 'pad' ? `Reframe to ${body.aspectRatio} over a blurred fill.` : `Reframe to ${body.aspectRatio}, cropped.`;
    case 'sound':
      return body.mode === 'remove' ? 'Remove the sound.' : 'Extract the sound.';
    case 'speed':
      return `Play at ${body.speed}x.`;
    case 'grade':
      return `Colour look: ${body.preset}.`;
    case 'join':
      if (!body.audioUrl) return `Join ${body.clips?.length ?? 0} clips.`;
      return `Join ${body.clips?.length ?? 0} clips ${body.onBeat ? 'cut to the beat of a track' : 'over a track'}.`;
    default:
      return '';
  }
}

// ── image tools ─────────────────────────────────────────────────────────────

export interface ImageToolFields {
  /** The picture to work on. */
  picture: string;
  /** Relight: a preset. Null with words only. */
  light: Light | null;
  /** Relight: the light in words. Expand: what fills the new area. Optional for both. */
  words: string;
  /** Expand: the new frame. */
  frame: string;
}

export const EMPTY_IMAGE_TOOL: ImageToolFields = { picture: '', light: 'golden-hour', words: '', frame: '16:9' };

/** The frames an expand offers. Each model takes the ones it lists. */
export const EXPAND_FRAMES: readonly string[] = ['9:16', '4:5', '1:1', '4:3', '3:4', '16:9', '21:9'];

/** The longest words a relight or an expand adds. Mirrors the API's room for a tool prompt. */
export const MAX_IMAGE_TOOL_WORDS = 500;

/** Why an image tool cannot run yet, or null. */
export function imageToolBlocked(kind: ImageToolKind, fields: ImageToolFields): string | null {
  if (!https(fields.picture)) return 'Add the picture.';
  if (fields.words.trim().length > MAX_IMAGE_TOOL_WORDS) return `Keep the words to ${MAX_IMAGE_TOOL_WORDS} characters.`;
  if (kind === 'relight' && fields.light === null && fields.words.trim() === '') return 'Pick a light or describe one.';
  if (kind === 'expand' && fields.frame === '') return 'Pick the new frame.';
  return null;
}

/** The body of `POST /lab/runs` for an image tool: exactly the fields its kind uses. */
export function imageToolBody(
  kind: ImageToolKind,
  fields: ImageToolFields,
  models: string[],
  workspaceId: string | null = null,
): RunRequest {
  const words = fields.words.trim();
  const base = {
    kind,
    models,
    sourceImageUrl: fields.picture.trim(),
    ...(workspaceId ? { workspaceId } : {}),
  };
  if (kind === 'cutout') return base;
  if (kind === 'relight') {
    return { ...base, ...(fields.light !== null ? { preset: fields.light } : {}), ...(words !== '' ? { prompt: words } : {}) };
  }
  return { ...base, aspectRatio: fields.frame, ...(words !== '' ? { prompt: words } : {}) };
}

/** What an image tool run does, in a line. */
export function imageToolTitle(body: Pick<RunRequest, 'kind' | 'preset' | 'prompt' | 'aspectRatio'>): string {
  if (body.kind === 'cutout') return 'Remove the background';
  if (body.kind === 'relight') {
    const light = LIGHTS.find((entry) => entry.id === body.preset)?.label;
    return light ? `Relight: ${light.toLowerCase()}` : `Relight: ${body.prompt ?? ''}`;
  }
  return `Expand to ${body.aspectRatio ?? ''}`;
}
