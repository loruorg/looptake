/**
 * The HTTP client: one function, with the API's documented retry policy. A non-2xx becomes a
 * `CliError` carrying the exact envelope; the exit code follows `error.type`.
 */
import { CliError, EXIT, exitCodeForErrorType } from './exit.mjs';

/** How long a single request may take before it is abandoned. Not the `--wait` budget. */
export const DEFAULT_REQUEST_TIMEOUT_MS = 60_000;

/** Attempts after the first, for requests that are safe to repeat. */
export const DEFAULT_RETRIES = 2;

/**
 * A `Retry-After` longer than this is reported, not slept through: beyond the 300-second window it
 * is a plan quota.
 */
export const MAX_RETRY_AFTER_MS = 300_000;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Seconds, or an HTTP date. Returns null when the header is absent or unreadable, which is the
 * signal to fall back to backoff rather than to guess a number the server did not send.
 */
export function retryAfterMs(headerValue, now = Date.now()) {
  if (headerValue == null) return null;
  const raw = String(headerValue).trim();
  if (raw === '') return null;
  if (/^\d+(\.\d+)?$/.test(raw)) return Math.round(Number(raw) * 1000);
  const at = Date.parse(raw);
  if (Number.isNaN(at)) return null;
  return Math.max(0, at - now);
}

export function rateLimitHeaders(headers) {
  const read = (name) => {
    const value = headers.get(name);
    return value == null ? null : Number(value);
  };
  return {
    limit: read('x-ratelimit-limit'),
    remaining: read('x-ratelimit-remaining'),
    reset: read('x-ratelimit-reset'),
    retryAfter: retryAfterMs(headers.get('retry-after')),
  };
}

export function buildUrl(apiBase, path, query) {
  const url = new URL(`${apiBase}${path}`);
  for (const [name, value] of Object.entries(query ?? {})) {
    if (value === undefined || value === null) continue;
    if (Array.isArray(value)) {
      // Repeated key rather than a comma joined list: the API's list parameters are declared as
      // arrays, and repetition is the encoding that survives a value containing a comma.
      for (const item of value) url.searchParams.append(name, String(item));
    } else {
      url.searchParams.append(name, String(value));
    }
  }
  return url;
}

/**
 * A request is repeatable when repeating it cannot create a second thing: reads, deletes, and a
 * POST with an `Idempotency-Key` (the API replays the stored response).
 */
export const isRepeatable = ({ method, idempotencyKey }) =>
  method === 'GET' || method === 'DELETE' || (method === 'POST' && Boolean(idempotencyKey));

export function userAgent(version) {
  return `looptake-cli/${version} (node ${process.versions.node}; ${process.platform})`;
}

/**
 * Perform one API call, with retries.
 *
 * @param {object} options
 * @param {string} options.method
 * @param {string} options.path        Path template already filled in, e.g. `/posts/post_1`.
 * @param {object} [options.query]
 * @param {object} [options.body]
 * @param {string} options.apiBase
 * @param {string} options.apiKey
 * @param {string} [options.idempotencyKey]
 * @param {number} [options.timeoutMs] Per attempt.
 * @param {number} [options.retries]
 * @param {(event: object) => void} [options.onEvent] Progress, for stderr. Never for stdout.
 * @param {typeof fetch} [options.fetchImpl]
 * @returns {Promise<{status: number, envelope: object, rateLimit: object, url: string}>}
 */
export async function apiRequest(options) {
  const {
    method,
    path,
    query,
    body,
    apiBase,
    apiKey,
    idempotencyKey,
    version = '0.0.0',
    timeoutMs = DEFAULT_REQUEST_TIMEOUT_MS,
    retries = DEFAULT_RETRIES,
    maxRetryAfterMs = MAX_RETRY_AFTER_MS,
    onEvent = () => {},
    fetchImpl = fetch,
  } = options;

  const url = buildUrl(apiBase, path, query);
  const headers = {
    // Both header forms are documented; Authorization is the one proxies already know to redact.
    Authorization: `Bearer ${apiKey}`,
    Accept: 'application/json',
    'User-Agent': userAgent(version),
  };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;

  const repeatable = isRepeatable({ method, idempotencyKey });
  const payload = body === undefined ? undefined : JSON.stringify(body);

  let attempt = 0;
  for (;;) {
    attempt += 1;
    onEvent({ kind: 'request', method, url: url.toString(), attempt });

    let response;
    try {
      response = await fetchImpl(url, {
        method,
        headers,
        body: payload,
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (err) {
      // A transport failure has no envelope, so it can only be retried or reported.
      if (repeatable && attempt <= retries) {
        const delay = backoffMs(attempt);
        onEvent({ kind: 'retry', reason: 'network', message: err.message, delay, attempt });
        await sleep(delay);
        continue;
      }
      throw new CliError(`request failed: ${err.message}`, {
        type: 'internal_error',
        exitCode: EXIT.FAILURE,
        hint: `${method} ${url}`,
      });
    }

    const rateLimit = rateLimitHeaders(response.headers);
    // Read once as bytes and kept as text and envelope, so non-envelope bodies (the CSV export)
    // survive. Decoded with `ignoreBOM` (keep the BOM), because `response.text()` strips the BOM
    // the CSV carries for Excel.
    const text = new TextDecoder('utf-8', { ignoreBOM: true }).decode(await response.arrayBuffer());
    const envelope = parseEnvelope(text);
    onEvent({ kind: 'response', status: response.status, rateLimit });

    // A 429 is `rate_limited` (retry after `Retry-After`) or `quota_exceeded` (a monthly quota:
    // do not retry; it has its own exit code).
    const quotaExhausted = envelope?.error?.type === 'quota_exceeded';
    if (response.status === 429 && !quotaExhausted && attempt <= retries) {
      // Use the server's `Retry-After`.
      const wait = rateLimit.retryAfter ?? backoffMs(attempt);
      if (wait <= maxRetryAfterMs) {
        onEvent({ kind: 'retry', reason: 'rate_limited', delay: wait, attempt });
        await sleep(wait);
        continue;
      }
    }

    if (response.status >= 500 && repeatable && attempt <= retries) {
      const delay = backoffMs(attempt);
      onEvent({ kind: 'retry', reason: 'server', delay, attempt, status: response.status });
      await sleep(delay);
      continue;
    }

    if (!response.ok || envelope?.success === false) {
      throw errorFromEnvelope({ status: response.status, envelope, rateLimit, method, url });
    }

    return { status: response.status, envelope, text, rateLimit, url: url.toString() };
  }
}

/** 1s, 2s, 4s, capped. Only ever used when the server did not say how long to wait. */
function backoffMs(attempt) {
  return Math.min(1000 * 2 ** (attempt - 1), 8000);
}

/**
 * The envelope, or `null` when the body is not one. The raw text is returned too, since an HTML
 * error page, an empty body and a CSV export are all "not an envelope".
 */
function parseEnvelope(text) {
  if (text.trim() === '') return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

/**
 * The envelope decides the error. The status is only consulted when there is no envelope, which
 * happens for a proxy error page or a body that is not JSON at all.
 */
export function errorFromEnvelope({ status, envelope, rateLimit, method, url }) {
  const error = envelope?.error;
  const type = error?.type ?? typeForStatus(status);
  const message = error?.message ?? `${method} ${url} failed with HTTP ${status}`;
  return new CliError(message, {
    type,
    status,
    exitCode: exitCodeForErrorType(type),
    envelope: envelope ?? { success: false, error: { type, message } },
    headers: rateLimit,
    hint: hintFor(type, rateLimit),
  });
}

const STATUS_TO_TYPE = {
  400: 'invalid_input',
  401: 'unauthorized',
  402: 'usage_limit_reached',
  403: 'forbidden_scope',
  404: 'not_found',
  409: 'conflict',
  429: 'rate_limited',
};

const typeForStatus = (status) => STATUS_TO_TYPE[status] ?? 'internal_error';

function hintFor(type, rateLimit) {
  if (type === 'rate_limited' || type === 'quota_exceeded') {
    const seconds = rateLimit?.retryAfter != null ? Math.ceil(rateLimit.retryAfter / 1000) : null;
    return seconds != null ? `Retry-After: ${seconds}s` : undefined;
  }
  if (type === 'unauthorized') return 'Check LOOPTAKE_API_KEY, or run `looptake login`.';
  if (type === 'forbidden_scope') return 'Issue a key carrying the scope named above. Scopes cannot be added to an existing key.';
  if (type === 'usage_limit_reached') return 'Nothing was reserved. Run it on an unlimited model, use your own provider keys, upgrade, or wait for the reset.';
  if (type === 'email_unverified') return 'The team owner opens the link in the verification email, or sends a new one from the app.';
  return undefined;
}
