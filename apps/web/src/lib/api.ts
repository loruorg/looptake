/**
 * The browser's client for the Looptake API. Every island talks to the API through here, so there
 * is one mapping from error kind to message.
 *
 * It does not retry (a retried POST can charge twice; callers retry with an `Idempotency-Key`),
 * never carries an API key (islands use the `HttpOnly` session cookie), and throws `ApiError`
 * with a published type rather than the raw response.
 */
import { API_BASE } from './site';

/**
 * The API base as a same-origin path. `API_BASE` is absolute for docs; `fetch` must stay
 * same-origin so previews work and `connect-src 'self'` holds.
 */
export const API_V1 = new URL(API_BASE).pathname;

/**
 * The first-party session API, separate from the public, versioned `/api/v1`, so it can change
 * without a version bump and never appears in the public reference.
 */
export const SESSION_API = '/api/session';

/**
 * The published error types, plus `network_error`, which a failed `fetch` becomes (DNS, offline,
 * blocked). Kept apart from `internal_error` because the remedy differs.
 */
export type ApiErrorType =
  | 'invalid_input'
  | 'unauthorized'
  | 'forbidden_scope'
  | 'email_unverified'
  | 'not_found'
  | 'conflict'
  | 'usage_limit_reached'
  | 'quota_exceeded'
  | 'rate_limited'
  | 'internal_error'
  | 'network_error';

export class ApiError extends Error {
  readonly type: ApiErrorType;
  readonly status: number;
  /** From `Retry-After` on a 429. Null when the response did not carry one. */
  readonly retryAfterSeconds: number | null;

  constructor(type: ApiErrorType, message: string, status = 0, retryAfterSeconds: number | null = null) {
    super(message);
    this.name = 'ApiError';
    this.type = type;
    this.status = status;
    this.retryAfterSeconds = retryAfterSeconds;
  }
}

/**
 * Status to error type, for a response whose body did not name one (a proxy timeout, a CDN error
 * page). A well-formed error names its own type.
 */
const STATUS_FALLBACK: ReadonlyMap<number, ApiErrorType> = new Map([
  [400, 'invalid_input'],
  [401, 'unauthorized'],
  [402, 'usage_limit_reached'],
  [403, 'forbidden_scope'],
  [404, 'not_found'],
  [409, 'conflict'],
  [429, 'rate_limited'],
]);

const KNOWN_TYPES: ReadonlySet<string> = new Set<ApiErrorType>([
  'invalid_input',
  'unauthorized',
  'forbidden_scope',
  'email_unverified',
  'not_found',
  'conflict',
  'usage_limit_reached',
  'quota_exceeded',
  'rate_limited',
  'internal_error',
  'network_error',
]);

export interface RequestOptions {
  readonly body?: unknown;
  readonly signal?: AbortSignal;
  /**
   * Sends an `Idempotency-Key`. Set it on anything that uses the plan or publishes, so a
   * retry after a timeout replays the stored response instead of doing the work twice.
   */
  readonly idempotent?: boolean;
  /**
   * The exact key to send, for a caller that will retry.
   * Mint one with `newIdempotencyKey()` and reuse it while the body is unchanged, so a retry
   * replays the stored response instead of acting twice.
   */
  readonly idempotencyKey?: string;
}

/** A random key for the idempotency header, or null where the platform cannot make one. */
export function newIdempotencyKey(): string | null {
  if (typeof crypto === 'undefined' || typeof crypto.randomUUID !== 'function') return null;
  return crypto.randomUUID();
}

/** Reads a property off an unknown value without asserting the whole shape. */
export function field(value: unknown, key: string): unknown {
  if (typeof value !== 'object' || value === null) return undefined;
  return (value as Record<string, unknown>)[key];
}

function stringField(value: unknown, key: string): string | null {
  const found = field(value, key);
  return typeof found === 'string' && found.length > 0 ? found : null;
}

/**
 * One request, one envelope, one error type. Returns the success envelope's `data`; a 202 is a
 * success.
 */
export async function apiRequest<T = unknown>(
  method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE',
  path: string,
  options: RequestOptions = {},
): Promise<T> {
  return field(await envelope(method, path, options), 'data') as T;
}

/** A GET whose success is a JSON document of its own, not the envelope (`/oembed`). */
export async function apiJson(path: string, options: { readonly signal?: AbortSignal } = {}): Promise<unknown> {
  return envelope('GET', path, options);
}

/** A paginated read: the envelope's `data` and its `pagination`, as `apiRequest` checks them. */
export async function apiPage<T = unknown>(path: string, options: RequestOptions = {}): Promise<{ data: T; pagination: unknown }> {
  const payload = await envelope('GET', path, options);
  return { data: field(payload, 'data') as T, pagination: field(payload, 'pagination') };
}

async function envelope(
  method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE',
  path: string,
  options: RequestOptions,
): Promise<unknown> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  if (options.body !== undefined) headers['Content-Type'] = 'application/json';
  if (options.idempotencyKey) {
    headers['Idempotency-Key'] = options.idempotencyKey;
  } else if (options.idempotent) {
    const key = newIdempotencyKey();
    if (key) headers['Idempotency-Key'] = key;
  }

  let response: Response;
  try {
    response = await fetch(path, {
      method,
      headers,
      // The session cookie is `SameSite=Lax` and `HttpOnly`; this is what attaches it.
      credentials: 'same-origin',
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: options.signal,
    });
  } catch (cause) {
    // An aborted request is the caller's own doing (unmount, a newer request) and must not be
    // reported to a visitor as a failure.
    if (cause instanceof DOMException && cause.name === 'AbortError') throw cause;
    throw new ApiError('network_error', 'The request did not reach Looptake.');
  }

  const retryAfterSeconds = retryAfterOf(response);

  const text = await response.text();
  let payload: unknown = null;
  if (text.length > 0) {
    try {
      payload = JSON.parse(text) as unknown;
    } catch {
      payload = null;
    }
  }

  if (!response.ok || field(payload, 'success') === false) {
    const error = failure(response, payload, retryAfterSeconds);
    if (error.type === 'email_unverified') refuseUnverified();
    throw error;
  }

  return payload;
}

/**
 * Whether the API refused paid work in this page because no team owner has verified their email
 * (`email_unverified`). The run screens show a "Verify your email" prompt while it holds.
 */
let unverified = false;
const unverifiedListeners = new Set<() => void>();

function refuseUnverified(): void {
  if (unverified) return;
  unverified = true;
  for (const listener of unverifiedListeners) listener();
}

export function wasRefusedUnverified(): boolean {
  return unverified;
}

export function onRefusedUnverified(listener: () => void): () => void {
  unverifiedListeners.add(listener);
  return () => unverifiedListeners.delete(listener);
}

/**
 * A request whose answer streams as NDJSON: one JSON value per line, handed to `onLine` as each
 * arrives. A refused request (a 4xx or 5xx before the stream starts) throws as `apiRequest`
 * does; once it streams, failures arrive as lines of their own. A line that is not JSON is
 * skipped.
 */
export async function apiStream(
  method: 'POST',
  path: string,
  options: RequestOptions,
  onLine: (value: unknown) => void,
): Promise<void> {
  let response: Response;
  try {
    response = await fetch(path, {
      method,
      headers: { Accept: 'application/x-ndjson', 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: options.signal,
    });
  } catch (cause) {
    if (cause instanceof DOMException && cause.name === 'AbortError') throw cause;
    throw new ApiError('network_error', 'The request did not reach Looptake.');
  }
  if (!response.ok || !response.body) {
    const text = await response.text();
    let payload: unknown = null;
    try {
      payload = text.length > 0 ? (JSON.parse(text) as unknown) : null;
    } catch {
      payload = null;
    }
    throw failure(response, payload, retryAfterOf(response));
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = '';
  const emit = (text: string) => {
    const trimmed = text.trim();
    if (trimmed === '') return;
    try {
      onLine(JSON.parse(trimmed) as unknown);
    } catch {
      // Not a line of ours; the next one may be.
    }
  };
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += value;
      let end = buffer.indexOf('\n');
      while (end >= 0) {
        emit(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        end = buffer.indexOf('\n');
      }
    }
  } catch (cause) {
    if (cause instanceof DOMException && cause.name === 'AbortError') throw cause;
    throw new ApiError('network_error', 'The connection to Looptake dropped before the answer came.');
  }
  emit(buffer);
}

/** `Retry-After` as a number, or null where the response did not carry a usable one. */
function retryAfterOf(response: Response): number | null {
  const header = response.headers.get('Retry-After');
  const seconds = header === null ? null : Number.parseInt(header, 10);
  return seconds !== null && Number.isFinite(seconds) ? seconds : null;
}

/**
 * The `ApiError` a refused response describes. Shared by `apiRequest` and `apiFile`.
 */
function failure(response: Response, payload: unknown, retryAfterSeconds: number | null): ApiError {
  const error = field(payload, 'error');
  const declared = stringField(error, 'type');
  const type: ApiErrorType =
    declared !== null && KNOWN_TYPES.has(declared)
      ? (declared as ApiErrorType)
      : (STATUS_FALLBACK.get(response.status) ?? 'internal_error');
  const message = stringField(error, 'message') ?? `Request failed with status ${response.status}.`;
  return new ApiError(type, message, response.status, retryAfterSeconds);
}

/** A file the API returned, with the name it should be saved under. */
export interface ApiFile {
  readonly blob: Blob;
  readonly filename: string;
}

/**
 * A GET whose success is a file rather than the envelope (`GET /analytics/export`).
 * Failures are still the envelope and are read by `failure`. No idempotency key and no retry.
 */
export async function apiFile(
  path: string,
  fallbackFilename: string,
  options: { readonly signal?: AbortSignal } = {},
): Promise<ApiFile> {
  let response: Response;
  try {
    response = await fetch(path, {
      method: 'GET',
      // Both, in preference order. The success is a file and every failure is the JSON envelope,
      // so a request that accepted only one of the two would be lying about one of the answers.
      headers: { Accept: 'text/csv, application/json' },
      credentials: 'same-origin',
      signal: options.signal,
    });
  } catch (cause) {
    if (cause instanceof DOMException && cause.name === 'AbortError') throw cause;
    throw new ApiError('network_error', 'The request did not reach Looptake.');
  }

  const retryAfterSeconds = retryAfterOf(response);

  if (!response.ok) {
    const text = await response.text();
    let payload: unknown = null;
    if (text.length > 0) {
      try {
        payload = JSON.parse(text) as unknown;
      } catch {
        payload = null;
      }
    }
    throw failure(response, payload, retryAfterSeconds);
  }

  return { blob: await response.blob(), filename: filenameFrom(response.headers.get('Content-Disposition'), fallbackFilename) };
}

/**
 * The name a downloaded file is saved under. Only letters, digits, dot, dash and underscore are
 * kept, because the browser writes it to disk.
 */
function filenameFrom(disposition: string | null, fallback: string): string {
  const quoted = /filename="([^"]*)"/.exec(disposition ?? '')?.[1];
  if (quoted === undefined) return fallback;
  const safe = quoted.replace(/[^A-Za-z0-9._-]/g, '');
  return safe.length > 0 && safe !== '.' && safe !== '..' ? safe : fallback;
}

/**
 * The sentence a visitor reads for a given failure, written once for every screen. The API's own
 * `message` is for developers and is not shown.
 */
export function apiErrorMessage(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return 'Something failed before the request was sent. Reload the page and try again.';
  }
  switch (error.type) {
    case 'invalid_input':
      return 'Looptake could not accept that. Check the fields above and try again.';
    case 'unauthorized':
      return 'You need to be signed in for this step.';
    case 'forbidden_scope':
      return 'This key does not carry the scope that action needs.';
    case 'email_unverified':
      return 'Nothing ran. The team owner has to verify their email first.';
    case 'not_found':
      return 'That job is no longer available.';
    case 'conflict':
      return 'That request has already been handled once.';
    case 'usage_limit_reached':
      return "This month's usage cannot cover that. Run on an unlimited model, use your own provider keys, upgrade, or wait for the reset.";
    case 'quota_exceeded':
      return 'This team has reached a monthly limit for that. It resets next month.';
    case 'rate_limited':
      return error.retryAfterSeconds
        ? `Too many requests. Try again in ${error.retryAfterSeconds} seconds.`
        : 'Too many requests. Wait a moment and try again.';
    case 'network_error':
      return 'The request did not reach Looptake. Check your connection and try again.';
    case 'internal_error':
    default:
      return 'Looptake failed on its side. Nothing was used, and a retry is safe.';
  }
}

/** True when the failure is one a visitor can fix by pressing the button again. */
export function isRetryable(error: unknown): boolean {
  if (!(error instanceof ApiError)) return false;
  return error.type === 'network_error' || error.type === 'internal_error' || error.type === 'rate_limited';
}

/**
 * True when the only thing missing is an account. Checks the error type, not message text.
 */
export function needsAccount(error: unknown): boolean {
  return error instanceof ApiError && error.type === 'unauthorized';
}
