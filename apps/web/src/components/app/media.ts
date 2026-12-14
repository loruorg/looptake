/**
 * Browser checks for media the app's own screens draw: which URLs the CSP lets a page show, and
 * what a model's price reads as. Shared by the palette and the guide.
 */
import type { CatalogModel } from '../../lib/catalog';
import { formatUsd, fromUsd } from '../../lib/catalog';
import { currentWorkspaceId, WORKSPACE_PARAM } from '../../lib/workspace';

/** `img-src` and `media-src` in `public/_headers`, besides this origin. */
const MEDIA_ORIGINS = ['https://cdn.looptake.com'];

/** True for a URL an `<img>` or `<video>` on this page may load. */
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

const UNIT: Record<string, string> = { second: '/s', image: '/image', megapixel_second: '/MP·s' };

/** "from $0.12/s": the lowest rate as the customer pays it. `fromUsd` holds the markup. */
export function fromLabel(model: CatalogModel): string {
  return `from ${formatUsd(fromUsd(model))}${UNIT[model.price.unit] ?? ''}`;
}

const KIND_PASTEL: Record<string, string> = {
  video: 'sky',
  image: 'rose',
  edit: 'rose',
  upscale: 'sky',
  avatar: 'peach',
  lipsync: 'peach',
  speech: 'mint',
  transcription: 'mint',
  voice: 'mint',
  music: 'butter',
  dub: 'lavender',
};

/** The pastel a kind of output wears everywhere in the app. */
export function pastelOfKind(kind: string | null): string {
  return (kind && KIND_PASTEL[kind]) || 'lavender';
}

/** The Lab mode a catalog kind opens in: every run kind is a mode; transcription runs inside voice change. */
export function modeOfKind(kind: string): string {
  return kind === 'transcription' ? 'voice' : kind;
}

/** An app path with the selected workspace kept, so a jump does not change brand. */
export function withCurrentWorkspace(href: string): string {
  const workspace = currentWorkspaceId();
  if (workspace === null || typeof window === 'undefined') return href;
  const url = new URL(href, window.location.origin);
  url.searchParams.set(WORKSPACE_PARAM, workspace);
  return `${url.pathname}${url.search}${url.hash}`;
}

/** True when the visitor asked for less motion. */
export function reducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}
