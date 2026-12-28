/**
 * "Use in": where an image, a clip or a recording can go next in the Lab, and the link that opens
 * it there: `/app/lab?mode=<tool>&as=<role>&src=<url>`, with `&seconds=` when the length is known.
 * Compare, the history and the asset library build the same links, and the Lab reads them on load.
 */
import { CATALOG } from '../data/catalog.gen';
import type { LabTool, RunKind } from './director';
import { LAB_TOOLS, isClipTool, takes } from './director';
import { clipLength } from './lab';

export type MediaKind = 'image' | 'video' | 'audio';

/** A document event whose `detail` is a {@link LabSource}: the Lab on the page fills it in. */
export const SOURCE_EVENT = 'lt:lab-source';

/** A document event whose `detail` is a run: the Lab on the page shows its takes in Compare. */
export const OPEN_RUN_EVENT = 'lt:lab-open-run';

/** What the file is to the tool it opens in. */
export type SourceRole =
  | 'firstFrame'
  | 'reference'
  | 'photo'
  | 'face'
  | 'character'
  | 'source'
  | 'audio'
  | 'voice'
  | 'product';

export interface SourceTarget {
  readonly mode: LabTool;
  readonly as: SourceRole;
  /** The menu line. */
  readonly label: string;
}

/** Every place a file of each kind can go, in menu order. */
const TARGETS: Readonly<Record<MediaKind, readonly SourceTarget[]>> = {
  image: [
    { mode: 'video', as: 'firstFrame', label: 'Video, as the first frame' },
    { mode: 'video', as: 'reference', label: 'Video, as a reference' },
    { mode: 'image', as: 'reference', label: 'Image, as a reference to edit' },
    { mode: 'avatar', as: 'photo', label: 'Talking photo, as the portrait' },
    { mode: 'lipsync', as: 'photo', label: 'Lipsync, as the portrait' },
    { mode: 'influencer', as: 'photo', label: 'Influencer, as the face' },
    { mode: 'product', as: 'photo', label: 'Product avatar, as the portrait' },
    { mode: 'product', as: 'product', label: 'Product avatar, as the product' },
    { mode: 'remix', as: 'character', label: 'Remix, as the character' },
    { mode: 'faceswap', as: 'face', label: 'Face swap, as the face' },
    { mode: 'cutout', as: 'source', label: 'Remove background' },
    { mode: 'relight', as: 'source', label: 'Relight' },
    { mode: 'expand', as: 'source', label: 'Expand' },
  ],
  video: [
    { mode: 'edit', as: 'source', label: 'Restyle' },
    { mode: 'caption', as: 'source', label: 'Caption' },
    { mode: 'remix', as: 'source', label: 'Remix' },
    { mode: 'faceswap', as: 'source', label: 'Face swap' },
    { mode: 'upscale', as: 'source', label: 'Upscale' },
    { mode: 'dub', as: 'source', label: 'Language swap' },
    { mode: 'voice', as: 'source', label: 'Voice change' },
    { mode: 'resync', as: 'source', label: 'Lip re-sync' },
    { mode: 'trim', as: 'source', label: 'Trim' },
    { mode: 'reframe', as: 'source', label: 'Reframe' },
    { mode: 'speed', as: 'source', label: 'Speed' },
    { mode: 'grade', as: 'source', label: 'Colour look' },
    { mode: 'sound', as: 'source', label: 'Sound' },
    { mode: 'join', as: 'source', label: 'Join clips, as the first clip' },
  ],
  audio: [
    { mode: 'lipsync', as: 'audio', label: 'Lipsync, as the recording' },
    { mode: 'dub', as: 'source', label: 'Language swap' },
    { mode: 'voice', as: 'source', label: 'Voice change' },
    { mode: 'speech', as: 'voice', label: 'Speech, as the voice to clone' },
    { mode: 'resync', as: 'audio', label: 'Lip re-sync, as the new audio' },
  ],
};

/**
 * The run kind a tool runs: the influencer builder renders image sheets, and the product avatar
 * starts with an image run, which is where a picture sent to it goes.
 */
function runKindOf(mode: LabTool): RunKind {
  return mode === 'influencer' || mode === 'product' ? 'image' : mode;
}

/**
 * True when the catalog has a model for the tool and, for a cloned voice, one that clones. A clip
 * tool runs no model, so it is always live.
 */
function live(target: SourceTarget): boolean {
  const kind = runKindOf(target.mode);
  if (isClipTool(kind)) return true;
  return CATALOG.models.some(
    (model) => takes(kind, model) && (target.as !== 'voice' || model.voiceCloning === true),
  );
}

/** Where a file of this kind can go, in menu order, leaving out tools no model runs. */
export function targetsFor(kind: MediaKind): readonly SourceTarget[] {
  return TARGETS[kind].filter(live);
}

/** The longest `src` a link carries. */
export const SOURCE_URL_MAX = 2048;

/** The longest clip or recording a link may say it is, in seconds. */
const SECONDS_MAX = 3600;

/**
 * An absolute http(s) URL with a host and no credentials, as the API takes it, or null.
 */
export function sourceUrl(raw: string | null | undefined): string | null {
  const value = raw?.trim() ?? '';
  if (value === '' || value.length > SOURCE_URL_MAX) return null;
  try {
    const parsed = new URL(value);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return null;
    if (parsed.hostname === '' || parsed.username !== '' || parsed.password !== '') return null;
    return parsed.href;
  } catch {
    return null;
  }
}

/** A length in whole seconds, rounded up as `clipLength` does and capped, or null when it is not a positive number. */
export function wholeSeconds(seconds: number | null | undefined): number | null {
  const whole = clipLength(seconds ?? null, null);
  return whole === null ? null : Math.min(SECONDS_MAX, whole);
}

/** The link that opens `target` with `src` filled in, and the length when it is known. */
export function sourceHref(target: Pick<SourceTarget, 'mode' | 'as'>, src: string, seconds?: number | null): string {
  const params = new URLSearchParams({ mode: target.mode, as: target.as, src });
  const whole = wholeSeconds(seconds);
  if (whole !== null) params.set('seconds', String(whole));
  return `/app/lab?${params.toString()}`;
}

/** One line of a "Use in" menu. */
export interface SourceLink {
  readonly label: string;
  readonly href: string;
}

/** The "Use in" menu for a file: each tool that takes it, with its link. None for a URL the Lab cannot take. */
export function sourceLinks(kind: MediaKind, url: string | null, seconds?: number | null): readonly SourceLink[] {
  const src = sourceUrl(url);
  if (src === null) return [];
  return targetsFor(kind).map((target) => ({ label: target.label, href: sourceHref(target, src, seconds) }));
}

const EXTENSIONS: readonly (readonly [MediaKind, RegExp])[] = [
  ['image', /\.(png|jpe?g|webp|gif|avif)$/i],
  ['video', /\.(mp4|mov|webm|m4v)$/i],
  ['audio', /\.(mp3|wav|m4a|aac|ogg|flac)$/i],
];

/** The kind a URL's extension names, or null. */
export function kindOfUrl(url: string): MediaKind | null {
  let path: string;
  try {
    path = new URL(url).pathname;
  } catch {
    return null;
  }
  return EXTENSIONS.find(([, pattern]) => pattern.test(path))?.[0] ?? null;
}

/** What a `?src=` link asks the Lab to fill in. */
export interface LabSource {
  readonly mode: LabTool;
  readonly as: SourceRole;
  readonly src: string;
  /** Whole seconds, when the link says. */
  readonly seconds: number | null;
}

/**
 * Read `?mode=&as=&src=&seconds=`. Null without a tool and a valid `src`. An `as` the tool does
 * not take is ignored: the role then follows the file's extension, else the tool's first role.
 */
export function readSource(search: string): LabSource | null {
  const params = new URLSearchParams(search);
  const mode = LAB_TOOLS.find((tool) => tool === params.get('mode')?.trim()) ?? null;
  const src = sourceUrl(params.get('src'));
  if (mode === null || src === null) return null;
  const roles = (Object.entries(TARGETS) as [MediaKind, readonly SourceTarget[]][]).flatMap(([kind, targets]) =>
    targets.filter((target) => target.mode === mode).map((target) => ({ kind, as: target.as })),
  );
  const asked = params.get('as')?.trim();
  const kind = kindOfUrl(src);
  const role =
    roles.find((entry) => entry.as === asked) ?? roles.find((entry) => entry.kind === kind) ?? roles[0] ?? null;
  if (role === null) return null;
  const typed = params.get('seconds')?.trim() ?? '';
  const seconds = /^\d{1,4}$/.test(typed) && Number(typed) >= 1 && Number(typed) <= SECONDS_MAX ? Number(typed) : null;
  return { mode, as: role.as, src, seconds };
}
