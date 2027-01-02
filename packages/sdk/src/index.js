/**
 * The Looptake API client. Its methods are built from the generated endpoint table, so every
 * endpoint in the reference has one. No dependencies: it needs `fetch`, which Node 20 and every
 * browser have.
 */
import { API_BASE, ENDPOINTS, ERROR_STATUS } from './endpoints.gen.js';

export { API_BASE, ENDPOINTS, ERROR_TYPES } from './endpoints.gen.js';

export const VERSION = '0.1.0';

/** How long one attempt may take before it is abandoned. Not the `waitFor` budget. */
export const DEFAULT_TIMEOUT_MS = 60_000;

/** Attempts after the first, for requests that are safe to repeat. */
export const DEFAULT_MAX_RETRIES = 2;

/** A `Retry-After` longer than this is thrown, not slept through. */
export const MAX_RETRY_AFTER_MS = 300_000;

/** A lab run is terminal when every item is: `succeeded` if any item succeeded, else `failed`. */
export const TERMINAL_RUN_STATUSES = ['succeeded', 'failed'];

/** A non-2xx answer. `type` is the API's `error.type`; branch on it, never on the message. */
export class LooptakeError extends Error {
  constructor({ type, message, status, retryAfterMs = null, endpoint, body }) {
    super(message);
    this.name = 'LooptakeError';
    this.type = type;
    this.status = status;
    this.retryAfterMs = retryAfterMs;
    this.endpoint = endpoint;
    this.body = body;
  }
}

/** `waitFor` ran out of time. The run is still working; `run` is its last state. */
export class LooptakeTimeoutError extends Error {
  constructor(message, run) {
    super(message);
    this.name = 'LooptakeTimeoutError';
    this.run = run;
  }
}

/** Seconds, or an HTTP date. Null when the header is absent or unreadable. */
export function retryAfterMs(value, now = Date.now()) {
  if (value == null) return null;
  const raw = String(value).trim();
  if (raw === '') return null;
  if (/^\d+(\.\d+)?$/.test(raw)) return Math.round(Number(raw) * 1000);
  const at = Date.parse(raw);
  return Number.isNaN(at) ? null : Math.max(0, at - now);
}

const backoffMs = (attempt) => Math.min(500 * 2 ** attempt, 8_000);

function sleep(ms, signal) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(signal.reason);
    const timer = setTimeout(done, ms);
    function done() {
      signal?.removeEventListener('abort', abort);
      resolve();
    }
    function abort() {
      clearTimeout(timer);
      reject(signal.reason);
    }
    signal?.addEventListener('abort', abort, { once: true });
  });
}

/** The API type for a status, for an error body that is not the API's envelope (a proxy page). */
function typeForStatus(status) {
  if (status === 429) return 'rate_limited';
  const match = Object.entries(ERROR_STATUS).find(([, s]) => s === status);
  return match ? match[0] : 'internal_error';
}

function buildUrl(baseUrl, path, query) {
  const url = new URL(`${baseUrl}${path}`);
  for (const [name, value] of Object.entries(query)) {
    if (value === undefined || value === null) continue;
    // A repeated key, not a comma-joined list: it survives a value that contains a comma.
    if (Array.isArray(value)) for (const item of value) url.searchParams.append(name, String(item));
    else url.searchParams.append(name, String(value));
  }
  return url;
}

/** `url` without the slashes at its end. A loop, because `/\/+$/` is slow on a long run of slashes. */
function trimSlashes(url) {
  let end = url.length;
  while (end > 0 && url[end - 1] === '/') end -= 1;
  return url.slice(0, end);
}

const newIdempotencyKey = () => globalThis.crypto?.randomUUID?.();

export class Looptake {
  #apiKey;
  #baseUrl;
  #fetch;
  #timeoutMs;
  #maxRetries;

  constructor({ apiKey, baseUrl = API_BASE, fetch, timeoutMs = DEFAULT_TIMEOUT_MS, maxRetries = DEFAULT_MAX_RETRIES } = {}) {
    this.#apiKey = apiKey;
    this.#baseUrl = trimSlashes(baseUrl);
    // Called through globalThis: a browser's `fetch` throws when called with another `this`.
    this.#fetch = fetch ?? ((...args) => globalThis.fetch(...args));
    this.#timeoutMs = timeoutMs;
    this.#maxRetries = maxRetries;

    for (const [name, endpoint] of Object.entries(ENDPOINTS)) {
      const parts = name.split('.');
      let node = this;
      for (const part of parts.slice(0, -1)) node = node[part] ??= {};
      node[parts.at(-1)] = (...args) => this.#call(name, endpoint, args);
    }
  }

  /**
   * Poll a lab run until it is terminal, then return it. Takes the run from `lab.runs.create`, or
   * its id. The interval grows by half each poll, up to `maxIntervalMs`.
   */
  async waitFor(run, { intervalMs = 2_000, maxIntervalMs = 15_000, timeoutMs = 600_000, signal, onPoll } = {}) {
    const id = typeof run === 'string' ? run : run?.id;
    if (typeof id !== 'string' || id === '') throw new TypeError('waitFor: pass a lab run or its id');
    const deadline = Date.now() + timeoutMs;
    let current = typeof run === 'string' || !run.status ? await this.lab.runs.get(id, { signal }) : run;
    let delay = intervalMs;
    while (!TERMINAL_RUN_STATUSES.includes(current.status)) {
      const wait = Math.min(delay, deadline - Date.now());
      if (wait <= 0) throw new LooptakeTimeoutError(`lab run ${id} is still ${current.status} after ${timeoutMs} ms`, current);
      await sleep(wait, signal);
      delay = Math.min(Math.round(delay * 1.5), maxIntervalMs);
      current = await this.lab.runs.get(id, { signal });
      onPoll?.(current);
    }
    return current;
  }

  async #call(name, endpoint, args) {
    const ids = args.slice(0, endpoint.pathParams.length);
    const rest = args.slice(endpoint.pathParams.length);
    const takesParams = endpoint.body !== null || endpoint.query.length > 0;
    const [params, options = {}] = takesParams ? rest : [undefined, rest[0]];

    let path = endpoint.path;
    endpoint.pathParams.forEach((param, i) => {
      const value = ids[i];
      if (typeof value !== 'string' || value === '') throw new TypeError(`${name}: ${param} must be a non-empty string`);
      path = path.replace(`{${param}}`, encodeURIComponent(value));
    });

    const query = {};
    let body = endpoint.body === null ? undefined : {};
    for (const [field, value] of Object.entries(params ?? {})) {
      if (value === undefined) continue;
      if (body === undefined || endpoint.query.includes(field)) query[field] = value;
      else body[field] = value;
    }

    // One key for every attempt, so a retry after a lost answer replays instead of repeating.
    const idempotencyKey = options.idempotencyKey ?? (endpoint.idempotent ? newIdempotencyKey() : undefined);
    const headers = { Accept: endpoint.text ? '*/*' : 'application/json', ...options.headers };
    if (this.#apiKey) headers.Authorization = `Bearer ${this.#apiKey}`;
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;

    const url = buildUrl(this.#baseUrl, path, query);
    const init = { method: endpoint.method, headers, body: body === undefined ? undefined : JSON.stringify(body) };
    // Repeating cannot create a second thing: a read, a delete, or a write the API replays by key.
    const repeatable = endpoint.method === 'GET' || endpoint.method === 'DELETE' || Boolean(idempotencyKey);
    const maxRetries = options.maxRetries ?? this.#maxRetries;

    for (let attempt = 0; ; attempt++) {
      let response;
      try {
        response = await this.#attempt(url, init, options);
      } catch (err) {
        if (options.signal?.aborted || !repeatable || attempt >= maxRetries) throw err;
        await sleep(backoffMs(attempt), options.signal);
        continue;
      }
      if (response.ok) return this.#read(response, endpoint);

      const error = await this.#error(response, name);
      // A rate-limited request was refused before any work, so any method may be repeated.
      const rateLimited = error.type === 'rate_limited' && (error.retryAfterMs ?? 0) <= MAX_RETRY_AFTER_MS;
      const retryable = rateLimited || (response.status >= 500 && repeatable);
      if (!retryable || attempt >= maxRetries) throw error;
      await sleep(rateLimited ? (error.retryAfterMs ?? backoffMs(attempt)) : backoffMs(attempt), options.signal);
    }
  }

  async #attempt(url, init, options) {
    const timeoutMs = options.timeoutMs ?? this.#timeoutMs;
    const controller = new AbortController();
    const timer = setTimeout(
      () => controller.abort(new DOMException(`no answer from ${url.pathname} in ${timeoutMs} ms`, 'TimeoutError')),
      timeoutMs,
    );
    const forward = () => controller.abort(options.signal.reason);
    if (options.signal?.aborted) forward();
    options.signal?.addEventListener('abort', forward, { once: true });
    try {
      return await this.#fetch(url.href, { ...init, signal: controller.signal });
    } finally {
      clearTimeout(timer);
      options.signal?.removeEventListener('abort', forward);
    }
  }

  async #read(response, endpoint) {
    if (endpoint.text) return response.text();
    const envelope = await response.json();
    return endpoint.paginated ? { data: envelope.data, pagination: envelope.pagination } : envelope.data;
  }

  async #error(response, name) {
    const text = await response.text().catch(() => '');
    let body = text;
    try {
      body = JSON.parse(text);
    } catch {
      // A body that is not JSON (a proxy's error page) is kept as text.
    }
    const apiError = typeof body === 'object' && body?.error?.type ? body.error : null;
    return new LooptakeError({
      type: apiError?.type ?? typeForStatus(response.status),
      message: apiError?.message ?? `${name}: HTTP ${response.status}`,
      status: response.status,
      retryAfterMs: retryAfterMs(response.headers.get('retry-after')),
      endpoint: name,
      body,
    });
  }
}

export default Looptake;
