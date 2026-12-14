/**
 * Uploading a file into the asset library: the rules (which types, how large), the checks a file
 * passes before a byte is sent, and the three steps of an upload.
 *
 *   1. `POST /uploads` mints a presigned `PUT` URL and the headers signed into it.
 *   2. The browser sends the file straight to the bucket with `XMLHttpRequest`, for progress events.
 *   3. `POST /uploads/{id}/complete` records the asset.
 *
 * The rule table is the web's only copy of the API's limits. A Rust test reads this file and checks
 * that every content type and byte limit below matches the API's, so keep them literal.
 */
import { API_V1, ApiError, apiRequest, field } from './api';
import { bytesLabel, toAsset } from './assets';
import type { LibraryAsset } from './assets';

export type UploadKind = 'image' | 'video' | 'audio';

export interface UploadRule {
  readonly kind: UploadKind;
  readonly label: string;
  /** The largest file of this kind, in bytes. */
  readonly maxBytes: number;
  /** The content types the API takes for this kind, exactly as it spells them. */
  readonly types: readonly string[];
  /** What a person calls those types. */
  readonly formats: string;
}

export const UPLOAD_RULES: readonly UploadRule[] = [
  {
    kind: 'image',
    label: 'Image',
    maxBytes: 20 * 1024 * 1024,
    types: ['image/png', 'image/jpeg', 'image/webp'],
    formats: 'PNG, JPEG or WebP',
  },
  {
    kind: 'video',
    label: 'Video',
    maxBytes: 500 * 1024 * 1024,
    types: ['video/mp4', 'video/quicktime', 'video/webm'],
    formats: 'MP4, MOV or WebM',
  },
  {
    kind: 'audio',
    label: 'Audio',
    maxBytes: 50 * 1024 * 1024,
    types: ['audio/mpeg', 'audio/wav', 'audio/mp4'],
    formats: 'MP3, WAV or M4A',
  },
];

export const ALL_UPLOAD_KINDS: readonly UploadKind[] = UPLOAD_RULES.map((rule) => rule.kind);

/** The type a file extension stands for, for a file the browser could not type. */
const EXTENSION_TYPES: Readonly<Record<string, string>> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  mp4: 'video/mp4',
  mov: 'video/quicktime',
  webm: 'video/webm',
  mp3: 'audio/mpeg',
  wav: 'audio/wav',
  m4a: 'audio/mp4',
};

/** Other spellings browsers and systems use for the same types. */
const TYPE_ALIASES: Readonly<Record<string, string>> = {
  'image/jpg': 'image/jpeg',
  'image/pjpeg': 'image/jpeg',
  'audio/mp3': 'audio/mpeg',
  'audio/x-mp3': 'audio/mpeg',
  'audio/x-mpeg': 'audio/mpeg',
  'audio/x-wav': 'audio/wav',
  'audio/wave': 'audio/wav',
  'audio/vnd.wave': 'audio/wav',
  'audio/x-m4a': 'audio/mp4',
  'audio/m4a': 'audio/mp4',
  'audio/aac-adts': 'audio/mp4',
};

/** Types that say nothing about the file, so the extension decides. */
const UNTYPED: ReadonlySet<string> = new Set(['', 'application/octet-stream', 'binary/octet-stream']);

/** The rule for a kind. Every kind has one. */
export function ruleOf(kind: UploadKind): UploadRule {
  return UPLOAD_RULES.find((rule) => rule.kind === kind) ?? UPLOAD_RULES[0];
}

/** The lower-case extension of a filename, without the dot, or `''`. */
export function extensionOf(filename: string): string {
  const match = /\.([A-Za-z0-9]+)$/.exec(filename.trim());
  return match ? match[1].toLowerCase() : '';
}

/**
 * The content type the API should be told: the browser's type with aliases folded in, or the
 * extension's type when the browser gave none. Null when neither is one the API takes.
 */
export function contentTypeOf(file: { readonly name: string; readonly type: string }): string | null {
  const raw = file.type.split(';')[0].trim().toLowerCase();
  const declared = UNTYPED.has(raw) ? (EXTENSION_TYPES[extensionOf(file.name)] ?? '') : (TYPE_ALIASES[raw] ?? raw);
  return UPLOAD_RULES.some((rule) => rule.types.includes(declared)) ? declared : null;
}

/** The kind a content type belongs to, or null. */
export function kindOf(contentType: string): UploadKind | null {
  return UPLOAD_RULES.find((rule) => rule.types.includes(contentType))?.kind ?? null;
}

/** "images, video or audio", for the kinds a drop takes. */
export function kindsPhrase(kinds: readonly UploadKind[]): string {
  const words = kinds.map((kind) => (kind === 'image' ? 'images' : kind));
  if (words.length <= 1) return words[0] ?? '';
  return `${words.slice(0, -1).join(', ')} or ${words[words.length - 1]}`;
}

/** The formats and limits for the kinds a drop takes, one sentence. */
export function acceptHint(kinds: readonly UploadKind[]): string {
  return `${kinds
    .map((kind) => {
      const rule = ruleOf(kind);
      return `${rule.formats} up to ${bytesLabel(rule.maxBytes)}`;
    })
    .join('. ')}.`;
}

/** The `accept` attribute for a file input: types and extensions, so every picker filters. */
export function acceptAttribute(kinds: readonly UploadKind[]): string {
  const types = kinds.flatMap((kind) => ruleOf(kind).types);
  const extensions = Object.entries(EXTENSION_TYPES)
    .filter(([, type]) => types.includes(type))
    .map(([extension]) => `.${extension}`);
  return [...types, ...extensions].join(',');
}

export type FileCheck =
  | { readonly ok: true; readonly kind: UploadKind; readonly contentType: string }
  | { readonly ok: false; readonly reason: string };

/**
 * Whether a file can be uploaded here, checked before any request: its type, whether this drop
 * takes that kind, and its size against the kind's limit.
 */
export function checkFile(
  file: { readonly name: string; readonly type: string; readonly size: number },
  accept: readonly UploadKind[] = ALL_UPLOAD_KINDS,
): FileCheck {
  const contentType = contentTypeOf(file);
  const kind = contentType === null ? null : kindOf(contentType);
  if (contentType === null || kind === null) {
    return { ok: false, reason: `This file type is not supported. Use ${acceptHint(accept).replace(/\.$/, '')}.` };
  }
  if (!accept.includes(kind)) {
    return { ok: false, reason: `This takes ${kindsPhrase(accept)}. This file is ${kind === 'image' ? 'an image' : kind}.` };
  }
  if (file.size <= 0) return { ok: false, reason: 'This file is empty.' };
  const rule = ruleOf(kind);
  if (file.size > rule.maxBytes) {
    return {
      ok: false,
      reason: `${rule.label} files can be up to ${bytesLabel(rule.maxBytes)}. This one is ${bytesLabel(file.size)}.`,
    };
  }
  return { ok: true, kind, contentType };
}

/** Whole percent sent, 0 to 100. An unknown total reads as 0 until the end. */
export function percentOf(loaded: number, total: number): number {
  if (!Number.isFinite(loaded) || !Number.isFinite(total) || total <= 0) return 0;
  return Math.min(100, Math.max(0, Math.floor((loaded / total) * 100)));
}

/**
 * Peaks for a waveform: the loudest sample in each of `buckets` equal slices, scaled so the
 * loudest slice is 1. Silence is all zeros.
 */
export function waveformPeaks(samples: ArrayLike<number>, buckets: number): number[] {
  const count = Math.max(0, Math.trunc(buckets));
  const peaks = new Array<number>(count).fill(0);
  if (count === 0 || samples.length === 0) return peaks;
  const step = samples.length / count;
  let loudest = 0;
  for (let bucket = 0; bucket < count; bucket += 1) {
    const start = Math.floor(bucket * step);
    const end = Math.max(start + 1, Math.floor((bucket + 1) * step));
    let peak = 0;
    for (let index = start; index < end && index < samples.length; index += 1) {
      const value = Math.abs(samples[index]);
      if (value > peak) peak = value;
    }
    peaks[bucket] = peak;
    if (peak > loudest) loudest = peak;
  }
  return loudest === 0 ? peaks : peaks.map((peak) => peak / loudest);
}

/** The label a file gets in the library: its own name, trimmed to the API's 120 characters. */
export function assetNameOf(filename: string): string {
  const name = filename.trim().replace(/\s+/g, ' ');
  return (name || 'Untitled upload').slice(0, 120);
}

// ── the upload ──────────────────────────────────────────────────────────────

/** What `POST /uploads` answers. */
export interface UploadTicket {
  readonly assetId: string;
  readonly uploadUrl: string;
  readonly headers: Readonly<Record<string, string>>;
}

/** The ticket in an answer, or null when it lacks the id, the URL or a header map of strings. */
export function readTicket(value: unknown): UploadTicket | null {
  const assetId = field(value, 'assetId');
  const uploadUrl = field(value, 'uploadUrl');
  const raw = field(value, 'headers');
  if (typeof assetId !== 'string' || assetId === '' || typeof uploadUrl !== 'string') return null;
  if (!/^https?:\/\//.test(uploadUrl)) return null;
  const headers: Record<string, string> = {};
  if (raw !== null && typeof raw === 'object') {
    for (const [name, header] of Object.entries(raw)) {
      if (typeof header === 'string') headers[name] = header;
    }
  }
  return { assetId, uploadUrl, headers };
}

export interface UploadOptions {
  /** The file's kind and API content type, from `checkFile`. */
  readonly contentType: string;
  readonly workspaceId: string | null;
  /** The library label. Defaults to the file's name. */
  readonly name?: string;
  readonly category?: string;
  readonly signal?: AbortSignal;
  /** Bytes sent so far and the total, as the bucket receives them. */
  readonly onProgress?: (loaded: number, total: number) => void;
}

function abortError(): DOMException {
  return new DOMException('The upload was cancelled.', 'AbortError');
}

/** Send the file to the presigned URL with exactly the signed headers. Resolves when stored. */
function put(file: Blob, ticket: UploadTicket, options: UploadOptions): Promise<void> {
  return new Promise((resolve, reject) => {
    if (options.signal?.aborted) {
      reject(abortError());
      return;
    }
    const request = new XMLHttpRequest();
    const onAbort = () => request.abort();
    options.signal?.addEventListener('abort', onAbort, { once: true });
    const done = () => options.signal?.removeEventListener('abort', onAbort);

    request.open('PUT', ticket.uploadUrl);
    for (const [name, value] of Object.entries(ticket.headers)) request.setRequestHeader(name, value);
    request.upload.onprogress = (event) => options.onProgress?.(event.loaded, event.lengthComputable ? event.total : file.size);
    request.onload = () => {
      done();
      if (request.status >= 200 && request.status < 300) {
        options.onProgress?.(file.size, file.size);
        resolve();
      } else {
        reject(new ApiError('internal_error', `Storage refused the file (${request.status}). Try again.`, request.status));
      }
    };
    request.onerror = () => {
      done();
      reject(new ApiError('network_error', 'The file did not reach storage. Check the connection and try again.'));
    };
    request.onabort = () => {
      done();
      reject(abortError());
    };
    request.send(file);
  });
}

/**
 * Upload one checked file and add it to the library. Rejects with an `ApiError`, or with an
 * `AbortError` when `signal` aborts.
 */
export async function uploadFile(file: File, options: UploadOptions): Promise<LibraryAsset> {
  const minted = await apiRequest<unknown>('POST', `${API_V1}/uploads`, {
    body: {
      filename: file.name,
      contentType: options.contentType,
      bytes: file.size,
      ...(options.workspaceId !== null ? { workspaceId: options.workspaceId } : {}),
    },
    signal: options.signal,
  });
  const ticket = readTicket(minted);
  if (ticket === null) throw new ApiError('internal_error', 'Looptake answered without an upload URL. Try again.');

  await put(file, ticket, options);

  const completed = await apiRequest<unknown>(
    'POST',
    `${API_V1}/uploads/${encodeURIComponent(ticket.assetId)}/complete`,
    {
      body: {
        name: assetNameOf(options.name ?? file.name),
        ...(options.category?.trim() ? { category: options.category.trim() } : {}),
        ...(options.workspaceId !== null ? { workspaceId: options.workspaceId } : {}),
      },
      signal: options.signal,
    },
  );
  const asset = toAsset(completed);
  if (asset === null) throw new ApiError('internal_error', 'The file was stored, but the answer had no asset. Reload the library.');
  return asset;
}
