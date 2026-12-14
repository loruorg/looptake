/**
 * Exit codes, and the single mapping from an API error type to one. Part of the contract:
 * `--help` and the tests read from this file.
 */
import { ERROR_TYPES } from './api-spec.gen.mjs';

export const EXIT = Object.freeze({
  OK: 0,
  FAILURE: 1,
  USAGE: 2,
  AUTH: 3,
  NOT_FOUND: 4,
  CONFLICT: 5,
  USAGE_LIMIT: 6,
  // 7 and 8 differ: a monthly quota does not clear on retry; a rate limit clears after `Retry-After`.
  QUOTA: 7,
  RATE_LIMITED: 8,
  // 9, because 8 is `rate_limited` in the published table. A `--wait` timeout is not an API error
  // at all: nothing failed, we stopped watching, and the job is still running.
  TIMEOUT: 9,
});

/** The table `--help` prints and the README repeats. Order is numeric, not alphabetical. */
export const EXIT_CODES = Object.freeze([
  { code: EXIT.OK, name: 'success', meaning: 'The command did what it said. With --wait, the job reached a terminal state that is not a failure.' },
  { code: EXIT.FAILURE, name: 'failure', meaning: 'Anything else: a 500, a network error, or a job that finished in a failed state.' },
  { code: EXIT.USAGE, name: 'usage', meaning: 'The command line was wrong, or the API rejected the input (400 invalid_input).' },
  { code: EXIT.AUTH, name: 'auth', meaning: 'No key, a rejected key (401), a key without the scope (403 forbidden_scope), or a team owner whose email is not verified (403 email_unverified).' },
  { code: EXIT.NOT_FOUND, name: 'not found', meaning: '404 not_found. The id does not exist inside this team.' },
  { code: EXIT.CONFLICT, name: 'conflict', meaning: '409 conflict. The resource is not in a state that allows the call.' },
  { code: EXIT.USAGE_LIMIT, name: 'usage limit reached', meaning: '402 usage_limit_reached. Nothing was reserved and nothing was queued.' },
  { code: EXIT.QUOTA, name: 'quota exceeded', meaning: '429 quota_exceeded. A monthly quota, which retrying will not clear.' },
  { code: EXIT.RATE_LIMITED, name: 'rate limited', meaning: '429 rate_limited, after Retry-After was respected. Retrying later will clear it.' },
  { code: EXIT.TIMEOUT, name: 'timeout', meaning: '--wait gave up before the job reached a terminal state. The job is still running.' },
]);

/**
 * One exit code per error type. `quota_exceeded` and `rate_limited` (both HTTP 429) differ;
 * `forbidden_scope` and `email_unverified` share 3 with `unauthorized`: a person has to act before
 * a retry can work.
 */
const EXIT_BY_ERROR_TYPE = Object.freeze({
  invalid_input: EXIT.USAGE,
  unauthorized: EXIT.AUTH,
  forbidden_scope: EXIT.AUTH,
  email_unverified: EXIT.AUTH,
  not_found: EXIT.NOT_FOUND,
  conflict: EXIT.CONFLICT,
  usage_limit_reached: EXIT.USAGE_LIMIT,
  quota_exceeded: EXIT.QUOTA,
  rate_limited: EXIT.RATE_LIMITED,
  internal_error: EXIT.FAILURE,
});

// Fail at load rather than at runtime if the API grows an eleventh error type: an unmapped type
// would silently collapse to exit 1 and every caller's error branch would quietly stop working.
const unmapped = ERROR_TYPES.filter((e) => !(e.type in EXIT_BY_ERROR_TYPE)).map((e) => e.type);
if (unmapped.length > 0) {
  throw new Error(`api-spec.gen.mjs has error types with no exit code: ${unmapped.join(', ')}`);
}

export function exitCodeForErrorType(type) {
  return EXIT_BY_ERROR_TYPE[type] ?? EXIT.FAILURE;
}

/**
 * Every failure the CLI reports, from the API or the parser, always carrying an envelope in the
 * API's shape so `--json` output is the same either way.
 */
export class CliError extends Error {
  constructor(message, { type = 'internal_error', exitCode, status, envelope, hint, headers } = {}) {
    super(message);
    this.name = 'CliError';
    this.type = type;
    this.status = status;
    this.hint = hint;
    this.headers = headers;
    this.exitCode = exitCode ?? exitCodeForErrorType(type);
    this.envelope = envelope ?? { success: false, error: { type, message } };
  }
}

export const usageError = (message, hint) => new CliError(message, { type: 'invalid_input', exitCode: EXIT.USAGE, hint });

export const authError = (message, hint) => new CliError(message, { type: 'unauthorized', exitCode: EXIT.AUTH, hint });

export const timeoutError = (message, hint) =>
  new CliError(message, { type: 'internal_error', exitCode: EXIT.TIMEOUT, hint });

export const failure = (message, hint) => new CliError(message, { type: 'internal_error', exitCode: EXIT.FAILURE, hint });
