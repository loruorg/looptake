/**
 * The automatic `Idempotency-Key` for POSTs the registry marks `idempotent: true`.
 *
 * Derived purely from the request (no clock, no randomness), so a retry replays the stored
 * response. Running the same command later returns the earlier result; pass `--idempotency-key`
 * for a deliberate second copy.
 */
import { createHash } from 'node:crypto';

const PREFIX = 'lt-cli';

/** Object keys in insertion order would make two equivalent requests hash differently. */
function canonical(value) {
  if (value === null || typeof value !== 'object') return JSON.stringify(value ?? null);
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  const keys = Object.keys(value)
    .filter((k) => value[k] !== undefined)
    .sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(value[k])}`).join(',')}}`;
}

/**
 * @param {object} request
 * @param {string} request.command  The command words, e.g. `posts create`.
 * @param {string} request.method
 * @param {string} request.path     With ids already substituted.
 * @param {object} [request.query]
 * @param {object} [request.body]
 * @param {string} [request.workspaceHint] Anything else that changes what is created.
 */
export function deriveIdempotencyKey({ command, method, path, query, body, workspaceHint }) {
  const material = canonical({ command, method, path, query: query ?? null, body: body ?? null, workspaceHint: workspaceHint ?? null });
  const digest = createHash('sha256').update(material).digest('hex');
  // 32 hex characters is 128 bits: far past collision relevance for one team's request history,
  // and short enough to read in a log line next to the command that produced it.
  return `${PREFIX}-${digest.slice(0, 32)}`;
}

export const idempotencyMaterial = canonical;
