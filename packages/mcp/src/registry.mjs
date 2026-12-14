/**
 * The registry plus derived lookups. `registry.gen.mjs` is data only; helpers live here.
 */
export * from './registry.gen.mjs';

import {
  ENDPOINTS,
  ERROR_TYPES,
  MCP_TOOLS,
  RATE_LIMIT_GROUPS,
} from './registry.gen.mjs';

/** @typedef {(typeof ENDPOINTS)[number]} Endpoint */
/** @typedef {(typeof MCP_TOOLS)[number]} McpToolSpec */

const ENDPOINTS_BY_ID = new Map(ENDPOINTS.map((endpoint) => [endpoint.id, endpoint]));
const ERRORS_BY_TYPE = new Map(ERROR_TYPES.map((error) => [error.type, error]));

/**
 * @param {string} id
 * @returns {Endpoint}
 */
export function endpointById(id) {
  const found = ENDPOINTS_BY_ID.get(id);
  if (!found) throw new Error(`unknown endpoint: ${id}`);
  return found;
}

/** @param {string} resource */
export function endpointsFor(resource) {
  return ENDPOINTS.filter((endpoint) => endpoint.resource === resource);
}

/** @param {string} type */
export function errorSpecFor(type) {
  return ERRORS_BY_TYPE.get(type) ?? null;
}

/** @param {Endpoint} endpoint */
export function rateLimitFor(endpoint) {
  return RATE_LIMIT_GROUPS[endpoint.rateLimit];
}

/**
 * Status to error type, used only when a response has no readable envelope (a proxy page, an
 * empty 502). The API's own `type` is otherwise kept verbatim; a 429 can be `rate_limited` or
 * `quota_exceeded`.
 */
export const STATUS_TO_ERROR_TYPE = Object.freeze({
  400: 'invalid_input',
  401: 'unauthorized',
  402: 'usage_limit_reached',
  403: 'forbidden_scope',
  404: 'not_found',
  409: 'conflict',
  429: 'rate_limited',
  500: 'internal_error',
});

/**
 * The statuses that end a poll. The registry has these only as prose, so they are restated here.
 */
export const TERMINAL_STATUSES = Object.freeze({
  /**
   * A post: posted, partial, failed, cancelled. `renderStatus: 'failed'` is terminal too.
   */
  post: Object.freeze(['posted', 'partial', 'failed', 'cancelled']),
  /** A content piece, studio or Turbo. */
  render: Object.freeze(['ready', 'failed']),
  /** An influencer video. */
  video: Object.freeze(['ready', 'failed']),
  /** An automation being filled by `looptake_generate_automation`. */
  automationGenerate: Object.freeze(['review', 'cancelled']),
});

/**
 * Which tool to poll after a 202 call, and which terminal set applies. Every 202 endpoint must
 * appear here.
 */
export const POLL_TARGETS = Object.freeze({
  'post-posts': { tool: 'looptake_get_post', terminal: 'post' },
  'post-influencer-videos': { tool: 'looptake_get_video', terminal: 'video' },
  'post-videos': { tool: 'looptake_get_video', terminal: 'video' },
  'post-automation-generate': { tool: 'looptake_get_automation', terminal: 'automationGenerate' },
  'post-automation-extend': { tool: 'looptake_get_automation', terminal: 'automationGenerate' },
  'post-brand-analyze': { tool: 'looptake_get_workspace', terminal: null },
  ...Object.fromEntries(
    ENDPOINTS.filter((endpoint) => endpoint.resource === 'studio').map((endpoint) => [
      endpoint.id,
      { tool: 'looptake_get_content', terminal: 'render' },
    ]),
  ),
});

/**
 * True when a post payload has stopped moving.
 *
 * @param {{ status?: string, renderStatus?: string }} post
 */
export function isPostTerminal(post) {
  if (post?.renderStatus === 'failed') return true;
  return TERMINAL_STATUSES.post.includes(post?.status);
}

/** @param {string} name */
export function toolSpecByName(name) {
  return MCP_TOOLS.find((tool) => tool.name === name) ?? null;
}
