/**
 * The asset library's model: one asset as `GET /assets` describes it, the filters the screen sends,
 * and the labels and links the grid, the list and the drawer share. Pure, except for the request
 * helpers at the end.
 */
import { API_V1, apiRequest, field } from './api';
import type { SourceLink } from './labSource';
import { sourceLinks } from './labSource';
import { withWorkspace } from './workspace';

export type AssetKind = 'image' | 'video' | 'audio' | 'font';

/** Where a file came from: uploaded here, made in the Lab, or added by URL. */
export type AssetSource = 'upload' | 'lab' | 'import';

export interface LibraryAsset {
  readonly id: string;
  readonly kind: AssetKind;
  readonly source: AssetSource;
  readonly name: string;
  readonly category: string | null;
  /** An http(s) URL, or null when the API sent something else. */
  readonly url: string | null;
  /** Null means not measured yet, never zero. */
  readonly bytes: number | null;
  readonly width: number | null;
  readonly height: number | null;
  readonly durationMs: number | null;
  readonly liked: boolean;
  readonly turboEnabled: boolean;
  readonly labItemId: string | null;
  readonly createdAt: string | null;
}

export const ASSET_KINDS: readonly { readonly id: AssetKind; readonly label: string }[] = [
  { id: 'image', label: 'Images' },
  { id: 'video', label: 'Video' },
  { id: 'audio', label: 'Audio' },
  { id: 'font', label: 'Fonts' },
];

export const ASSET_SOURCES: readonly { readonly id: AssetSource; readonly label: string }[] = [
  { id: 'upload', label: 'Uploaded' },
  { id: 'lab', label: 'Made in the Lab' },
  { id: 'import', label: 'Imported' },
];

export type DatePreset = 'any' | 'today' | 'week' | 'month';

export const DATE_PRESETS: readonly { readonly id: DatePreset; readonly label: string }[] = [
  { id: 'any', label: 'Any time' },
  { id: 'today', label: 'Today' },
  { id: 'week', label: 'Last 7 days' },
  { id: 'month', label: 'Last 30 days' },
];

/** The longest `search` the API takes. */
export const SEARCH_MAX = 100;

/** The most rows `GET /assets` returns in one page. */
export const PAGE_MAX = 100;

const KINDS: ReadonlySet<string> = new Set(ASSET_KINDS.map((entry) => entry.id));
const SOURCES: ReadonlySet<string> = new Set(ASSET_SOURCES.map((entry) => entry.id));

function text(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

/** A finite, non-negative number, or null. The API sends null for "not measured". */
function measure(source: unknown, key: string): number | null {
  const value = field(source, key);
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null;
}

/** An http(s) URL, resolved against the page when relative, or null. */
export function safeUrl(value: string | null, base = 'https://looptake.com'): string | null {
  if (value === null) return null;
  try {
    const parsed = new URL(value, base);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? value : null;
  } catch {
    return null;
  }
}

/** One asset, or null when the entry has no id. Unknown kinds and sources fall back, never throw. */
export function toAsset(value: unknown): LibraryAsset | null {
  const id = text(value, 'id');
  if (id === null) return null;
  const kind = text(value, 'kind');
  const source = text(value, 'source');
  return {
    id,
    kind: kind !== null && KINDS.has(kind) ? (kind as AssetKind) : 'image',
    source: source !== null && SOURCES.has(source) ? (source as AssetSource) : 'import',
    name: text(value, 'name') ?? 'Untitled asset',
    category: text(value, 'category'),
    url: safeUrl(text(value, 'url')),
    bytes: measure(value, 'bytes'),
    width: measure(value, 'width'),
    height: measure(value, 'height'),
    durationMs: measure(value, 'durationMs'),
    liked: field(value, 'liked') === true,
    turboEnabled: field(value, 'turboEnabled') === true,
    labItemId: text(value, 'labItemId'),
    createdAt: text(value, 'createdAt'),
  };
}

/** Every asset in a list answer, dropping entries with no id. */
export function toAssets(data: unknown): readonly LibraryAsset[] {
  if (!Array.isArray(data)) return [];
  return data.map(toAsset).filter((asset): asset is LibraryAsset => asset !== null);
}

// ── labels ──────────────────────────────────────────────────────────────────

/**
 * A byte count in binary units, labelled the way people read them: `840 KB`, `4.6 MB`. Binary, so
 * the size shown and the upload limits (20, 50 and 500 MiB) agree. A dash for null.
 */
export function bytesLabel(bytes: number | null): string {
  if (bytes === null || !Number.isFinite(bytes) || bytes < 0) return '-';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ['KB', 'MB', 'GB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  // Kilobytes are whole; larger units keep one decimal under 100.
  const digits = unit === 0 || value >= 100 || Number.isInteger(value) ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

/** `1080×1920`, or a dash when either side is unknown. */
export function dimensionsLabel(width: number | null, height: number | null): string {
  if (width === null || height === null || width <= 0 || height <= 0) return '-';
  return `${Math.round(width).toLocaleString('en-US')}×${Math.round(height).toLocaleString('en-US')}`;
}

/** `0:09`, `2:05`, `1:02:03`. A dash for null. */
export function durationLabel(durationMs: number | null): string {
  if (durationMs === null || !Number.isFinite(durationMs) || durationMs < 0) return '-';
  const total = Math.round(durationMs / 1000);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = String(total % 60).padStart(2, '0');
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, '0')}:${seconds}` : `${minutes}:${seconds}`;
}

export function sourceLabel(source: AssetSource): string {
  return ASSET_SOURCES.find((entry) => entry.id === source)?.label ?? 'Imported';
}

/** The pastel a kind wears: image rose, video sky, audio mint, font lavender. */
export function pastelOf(kind: AssetKind): string {
  return kind === 'video' ? 'sky' : kind === 'audio' ? 'mint' : kind === 'font' ? 'lavender' : 'rose';
}

/** A filename for a download: the name, with the URL's extension when the name has none. */
export function downloadName(asset: Pick<LibraryAsset, 'name' | 'url'>): string {
  const base = asset.name.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, '-').trim() || 'asset';
  if (/\.[a-z0-9]{2,5}$/i.test(base) || asset.url === null) return base;
  const path = asset.url.split(/[?#]/)[0] ?? '';
  const extension = /\.([a-z0-9]{2,5})$/i.exec(path)?.[1];
  return extension ? `${base}.${extension.toLowerCase()}` : base;
}

// ── the Lab hand-off ────────────────────────────────────────────────────────

/**
 * The Lab tools that take this file, as "Use in" lists them, each with the link that opens the
 * tool with the file filled in. None for a font or an asset with no URL.
 */
export function labTargetsFor(asset: Pick<LibraryAsset, 'kind' | 'url' | 'durationMs'>): readonly SourceLink[] {
  if (asset.kind === 'font') return [];
  return sourceLinks(asset.kind, asset.url, asset.durationMs === null ? null : asset.durationMs / 1000);
}

/** The first of {@link labTargetsFor}: an image starts a video, a clip is restyled, a recording is lip-synced. */
export function labHrefFor(asset: Pick<LibraryAsset, 'kind' | 'url' | 'durationMs'>): string | null {
  return labTargetsFor(asset)[0]?.href ?? null;
}

// ── the query ───────────────────────────────────────────────────────────────

export interface LibraryQuery {
  readonly kind: AssetKind | '';
  readonly source: AssetSource | '';
  readonly liked: boolean;
  readonly date: DatePreset;
  readonly search: string;
  readonly page: number;
}

export const NO_QUERY: LibraryQuery = { kind: '', source: '', liked: false, date: 'any', search: '', page: 1 };

/** True when any filter narrows the library. The page number is not a filter. */
export function isFiltered(query: LibraryQuery): boolean {
  return query.kind !== '' || query.source !== '' || query.liked || query.date !== 'any' || query.search.trim() !== '';
}

/**
 * The lower bound a date preset means, as RFC 3339, or null for any time. "Today" starts at the
 * reader's local midnight; the others count whole days back from it.
 */
export function fromOf(preset: DatePreset, now: Date): string | null {
  if (preset === 'any') return null;
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  if (preset === 'week') start.setDate(start.getDate() - 6);
  if (preset === 'month') start.setDate(start.getDate() - 29);
  return start.toISOString();
}

/** The search as sent: trimmed, single-spaced, at most `SEARCH_MAX` characters. */
export function searchTerm(raw: string): string {
  return raw.trim().replace(/\s+/g, ' ').slice(0, SEARCH_MAX);
}

/** The query string `GET /assets` gets for these filters. Empty filters are left out. */
export function assetsQueryString(query: LibraryQuery, limit: number, now: Date): string {
  const params = new URLSearchParams();
  if (query.kind) params.set('kind', query.kind);
  if (query.source) params.set('source', query.source);
  if (query.liked) params.set('liked', 'true');
  const from = fromOf(query.date, now);
  if (from !== null) params.set('from', from);
  const search = searchTerm(query.search);
  if (search !== '') params.set('search', search);
  params.set('page', String(Math.max(1, Math.trunc(query.page))));
  params.set('limit', String(Math.min(PAGE_MAX, Math.max(1, Math.trunc(limit)))));
  return `?${params.toString()}`;
}

/** What the filters are, as the end of a sentence. */
export function describeQuery(query: LibraryQuery): string {
  const parts: string[] = [];
  if (query.kind) parts.push(ASSET_KINDS.find((entry) => entry.id === query.kind)?.label.toLowerCase() ?? query.kind);
  if (query.source) parts.push(sourceLabel(query.source).toLowerCase());
  if (query.liked) parts.push('liked');
  if (query.date !== 'any') parts.push(DATE_PRESETS.find((entry) => entry.id === query.date)?.label.toLowerCase() ?? '');
  const search = searchTerm(query.search);
  if (search) parts.push(`matching “${search}”`);
  return parts.length === 0 ? 'everything in this workspace' : parts.join(', ');
}

// ── requests ────────────────────────────────────────────────────────────────

/** One page of the library. */
export async function listAssets(
  query: LibraryQuery,
  limit: number,
  workspaceId: string | null,
  signal?: AbortSignal,
): Promise<readonly LibraryAsset[]> {
  const path = withWorkspace(`${API_V1}/assets${assetsQueryString(query, limit, new Date())}`, workspaceId);
  return toAssets(await apiRequest<unknown>('GET', path, { signal }));
}

/** `PATCH /assets/{id}`, returning the asset as it now stands (or null if the answer had no id). */
export async function patchAsset(id: string, body: Record<string, unknown>): Promise<LibraryAsset | null> {
  return toAsset(await apiRequest<unknown>('PATCH', `${API_V1}/assets/${encodeURIComponent(id)}`, { body }));
}

/** `DELETE /assets/{id}`. */
export async function deleteAsset(id: string): Promise<void> {
  await apiRequest<unknown>('DELETE', `${API_V1}/assets/${encodeURIComponent(id)}`, {});
}
