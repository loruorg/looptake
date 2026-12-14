/**
 * Command options, derived from `ENDPOINTS` in the API registry, so `--help` prints the same
 * fields as the reference page.
 */
import { toFlag } from './args.mjs';
import { PLATFORM_IDS } from './api-spec.gen.mjs';
import { EXIT } from './exit.mjs';

/**
 * Shorter spellings for long wire names. Additive: the documented flag always works too.
 */
const ALIASES = Object.freeze({
  workspaceId: ['workspace', 'ws'],
  influencerId: ['influencer'],
  suggestionId: ['suggestion'],
  contentId: ['content'],
  automationId: ['automation'],
  scheduledTime: ['at'],
  characterImageUrl: ['character'],
  avatarImageUrl: ['avatar'],
  demoVideoUrl: ['demo'],
  hookVideoUrl: ['hook'],
  appScreenshot: ['screenshot'],
  presenterImage: ['presenter'],
  productImage: ['product'],
  spokespersonImage: ['spokesperson'],
});

/**
 * The API's defaults are shown, never sent: sending one would change the derived idempotency key.
 */
export function optionFromField(field, where) {
  return {
    flag: toFlag(field.name),
    name: field.name,
    in: where,
    type: field.type,
    items: field.items,
    values: field.values,
    required: Boolean(field.required),
    description: field.description,
    apiDefault: field.default,
    format: field.format,
    min: field.min,
    max: field.max,
    aliases: ALIASES[field.name] ?? [],
  };
}

/** Query for reads, body for writes, path parameters as options so `--id` works as well. */
export function optionsForEndpoint(endpoint, overrides = {}) {
  const options = [
    ...(endpoint.pathParams ?? []).map((f) => ({ ...optionFromField(f, 'path'), required: false })),
    ...(endpoint.query ?? []).map((f) => optionFromField(f, 'query')),
    ...(endpoint.body ?? []).map((f) => optionFromField(f, 'body')),
  ];
  return options.map((option) => (overrides[option.name] ? { ...option, ...overrides[option.name] } : option));
}

/**
 * `--vicevox acc_1 --vicevox acc_2` instead of `--selected-accounts '{"vicevox":[...]}'`,
 * generated from `PLATFORM_IDS`.
 */
export const platformAccountOptions = () =>
  PLATFORM_IDS.map((platform) => ({
    flag: platform,
    name: `account:${platform}`,
    in: 'local',
    type: 'array',
    items: 'string',
    description: `Add ${/^[aeiou]/.test(platform) ? 'an' : 'a'} ${platform} account id to selectedAccounts. Repeatable.`,
  }));

/** Merge the `--vicevox` flag into whatever `--selected-accounts` already holds. */
export function mergeSelectedAccounts(values, body) {
  const selected = { ...(body.selectedAccounts ?? {}) };
  let touched = false;
  for (const platform of PLATFORM_IDS) {
    // Stored as `account:${platform}`, namespaced so it cannot collide with a body field.
    const ids = values[`account:${platform}`];
    if (!ids?.length) continue;
    selected[platform] = [...new Set([...(selected[platform] ?? []), ...ids])];
    touched = true;
  }
  if (touched || body.selectedAccounts) body.selectedAccounts = selected;
  return body;
}

export const hasAnyAccount = (selected) =>
  Boolean(selected) && Object.values(selected).some((ids) => Array.isArray(ids) && ids.length > 0);

/**
 * Options every command carries. They are declared once so `--json` means the same thing
 * everywhere, which is the only reason an agent can rely on it.
 */
export const GLOBAL_OPTIONS = Object.freeze([
  {
    flag: 'json',
    name: 'json',
    in: 'local',
    type: 'boolean',
    description: 'Print only the API envelope on stdout. Every human line moves to stderr.',
  },
  {
    flag: 'key',
    name: 'key',
    in: 'local',
    type: 'string',
    description: 'API key for this call. Beats LOOPTAKE_API_KEY and the stored login.',
  },
  {
    flag: 'base',
    name: 'base',
    in: 'local',
    type: 'string',
    description: 'API base URL. Beats LOOPTAKE_API_BASE and the stored value.',
  },
  {
    flag: 'request-timeout',
    name: 'requestTimeout',
    in: 'local',
    type: 'number',
    description: 'Seconds a single HTTP request may take before it is abandoned.',
    apiDefault: 60,
  },
  {
    flag: 'retries',
    name: 'retries',
    in: 'local',
    type: 'integer',
    min: 0,
    max: 10,
    description: 'Retries for a repeatable request after a 429, a 5xx or a dropped connection.',
    apiDefault: 2,
  },
  {
    flag: 'dry-run',
    name: 'dryRun',
    in: 'local',
    type: 'boolean',
    description: 'Print the request that would be sent, including the derived Idempotency-Key, and send nothing.',
  },
  {
    flag: 'quiet',
    name: 'quiet',
    in: 'local',
    type: 'boolean',
    short: 'q',
    description: 'Suppress progress and notes on stderr. Errors still print.',
  },
  {
    flag: 'verbose',
    name: 'verbose',
    in: 'local',
    type: 'boolean',
    description: 'Log every request, retry and rate-limit header on stderr.',
  },
  {
    flag: 'color',
    name: 'color',
    in: 'local',
    type: 'boolean',
    description: 'Colour human output. Off by default when stdout is not a terminal, or when NO_COLOR is set.',
  },
  {
    flag: 'help',
    name: 'help',
    in: 'local',
    type: 'boolean',
    short: 'h',
    description: 'Show this help.',
  },
]);

/** Only registered on commands that can actually poll, so `--wait` never silently does nothing. */
export const WAIT_OPTIONS = Object.freeze([
  {
    flag: 'wait',
    name: 'wait',
    in: 'local',
    type: 'boolean',
    description: 'Poll until the job reaches a terminal state, then print the final resource.',
  },
  {
    flag: 'timeout',
    name: 'timeout',
    in: 'local',
    type: 'number',
    // Interpolated from `EXIT.TIMEOUT`, so it matches the exit-code table.
    description: `Seconds --wait may spend before giving up with exit code ${EXIT.TIMEOUT}.`,
    apiDefault: 600,
  },
  {
    flag: 'poll-interval',
    name: 'pollInterval',
    in: 'local',
    type: 'number',
    description: 'Seconds between the first two polls. Backs off from there, capped at 15s.',
    apiDefault: 2,
  },
]);

/** Only on POSTs the registry marks idempotent, which is exactly where the header is honoured. */
export const IDEMPOTENCY_OPTION = Object.freeze({
  flag: 'idempotency-key',
  name: 'idempotencyKey',
  in: 'local',
  type: 'string',
  description: 'Override the key derived from the command. Use a fresh one to deliberately create a second thing.',
});
