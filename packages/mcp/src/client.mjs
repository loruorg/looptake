/**
 * The HTTP client for REST v1, with no dependencies (Node 22 built-ins). The key is passed in by
 * the server and never logged, echoed or returned.
 */
import { API_BASE, STATUS_TO_ERROR_TYPE } from './registry.mjs';

/**
 * Loopback names a plaintext base URL is allowed to use.
 *
 * `new URL('http://[::1]:3000').hostname` keeps the brackets, so both spellings are here.
 */
const LOOPBACK_HOSTS = new Set(['localhost', '::1', '[::1]', '0.0.0.0', '[::]']);

const isLoopbackHost = (hostname) =>
  LOOPBACK_HOSTS.has(hostname) ||
  hostname.endsWith('.localhost') ||
  /^127(\.\d{1,3}){3}$/.test(hostname);

/**
 * Why this base URL must not be given a key, or null when it may have one. Allowed: any `https`,
 * or plaintext to loopback. `LOOPTAKE_ALLOW_INSECURE_HTTP=1` allows a plaintext gateway.
 *
 * @param {string} raw
 * @param {{ allowInsecure?: boolean }} [options]
 * @returns {string | null}
 */
export function baseUrlProblem(raw, { allowInsecure = false } = {}) {
  let url;
  try {
    url = new URL(raw);
  } catch {
    return `not a URL (${raw})`;
  }
  if (url.protocol === 'https:') return null;
  if (url.protocol !== 'http:') {
    return `${url.protocol.replace(':', '')}, and only http and https can carry an API key`;
  }
  if (isLoopbackHost(url.hostname)) return null;
  if (allowInsecure) return null;
  return `plaintext http to ${url.hostname}, which would put the API key on the wire in clear text`;
}

/**
 * An API failure, carrying the `type` an agent branches on. `source` is `api` (from the envelope)
 * or `transport` (no answer; retry with the same `Idempotency-Key`).
 */
export class ApiError extends Error {
  constructor({ type, message, status = null, retryAfterSeconds = null, rateLimit = null, source = 'api' }) {
    super(message);
    this.name = 'ApiError';
    this.type = type;
    this.status = status;
    this.retryAfterSeconds = retryAfterSeconds;
    this.rateLimit = rateLimit;
    this.source = source;
  }
}

/** The four rate-limit headers, read into a plain object. Absent headers stay absent. */
function readRateLimit(headers) {
  const numeric = (name) => {
    const raw = headers.get(name);
    if (raw === null) return undefined;
    const value = Number(raw);
    return Number.isFinite(value) ? value : undefined;
  };
  const rateLimit = {
    limit: numeric('x-ratelimit-limit'),
    remaining: numeric('x-ratelimit-remaining'),
    reset: numeric('x-ratelimit-reset'),
    retryAfter: numeric('retry-after'),
  };
  return Object.fromEntries(Object.entries(rateLimit).filter(([, v]) => v !== undefined));
}

/**
 * Query string from a plain object. Booleans are sent as `true`/`false`.
 */
function buildQuery(query) {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value === undefined || value === null) continue;
    // No query parameter in the registry is an array today; joining is the conventional fallback
    // rather than a guess at repeated keys, which servers disagree about.
    params.set(key, Array.isArray(value) ? value.join(',') : String(value));
  }
  const encoded = params.toString();
  return encoded ? `?${encoded}` : '';
}

/** `url` without the slashes at its end. A loop, because `/\/+$/` is slow on a long run of slashes. */
export function trimSlashes(url) {
  let end = url.length;
  while (end > 0 && url[end - 1] === '/') end -= 1;
  return url.slice(0, end);
}

/**
 * @param {object} options
 * @param {string} options.apiKey
 * @param {string} [options.baseUrl]
 * @param {number} [options.timeoutMs]
 * @param {typeof fetch} [options.fetchImpl] injected by the tests, which run a local API
 * @param {string} [options.userAgent]
 */
export function createClient({ apiKey, baseUrl = API_BASE, timeoutMs = 60_000, fetchImpl = fetch, userAgent = 'looptake-mcp' }) {
  const base = trimSlashes(baseUrl);

  /**
   * @param {object} request
   * @param {'GET'|'POST'|'PATCH'|'PUT'|'DELETE'} request.method
   * @param {string} request.path path with placeholders already substituted
   * @param {Record<string, unknown>} [request.query]
   * @param {Record<string, unknown>} [request.body]
   * @param {string} [request.idempotencyKey]
   * @returns {Promise<{status: number, data: unknown, pagination?: object, rateLimit: object}>}
   */
  async function request({ method, path, query, body, idempotencyKey }) {
    const url = `${base}${path}${buildQuery(query)}`;
    /** @type {Record<string, string>} */
    const headers = {
      // Bearer rather than X-API-Key: both are accepted, and one convention in one place is one
      // fewer thing to get wrong when a key is rotated.
      Authorization: `Bearer ${apiKey}`,
      Accept: 'application/json',
      'User-Agent': userAgent,
    };
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;

    let response;
    try {
      response = await fetchImpl(url, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (cause) {
      const timedOut = cause?.name === 'TimeoutError' || cause?.name === 'AbortError';
      throw new ApiError({
        type: 'internal_error',
        source: 'transport',
        message: timedOut
          ? `The request to ${method} ${path} did not answer within ${Math.round(timeoutMs / 1000)}s. Retry with the same Idempotency-Key if it was a call that uses the plan or publishes.`
          : `Could not reach ${base}: ${cause?.message ?? 'network error'}`,
      });
    }

    const rateLimit = readRateLimit(response.headers);
    const text = await response.text();
    /** @type {any} */
    let envelope = null;
    if (text) {
      try {
        envelope = JSON.parse(text);
      } catch {
        envelope = null;
      }
    }

    if (response.ok && envelope?.success === true) {
      return {
        status: response.status,
        data: envelope.data,
        pagination: envelope.pagination,
        rateLimit,
      };
    }

    // The type is taken from the envelope whenever there is one. Re-deriving it from the status
    // would collapse the two 429s — `rate_limited` clears by waiting, `quota_exceeded` does
    // not — and an agent that cannot tell them apart retries a quota until the window resets.
    const type =
      typeof envelope?.error?.type === 'string'
        ? envelope.error.type
        : (STATUS_TO_ERROR_TYPE[response.status] ?? 'internal_error');
    const message =
      typeof envelope?.error?.message === 'string' && envelope.error.message.length > 0
        ? envelope.error.message
        : `${method} ${path} failed with HTTP ${response.status}`;

    throw new ApiError({
      type,
      message,
      status: response.status,
      retryAfterSeconds: rateLimit.retryAfter ?? null,
      rateLimit,
      source: envelope?.error?.type ? 'api' : 'transport',
    });
  }

  return { request, baseUrl: base };
}
