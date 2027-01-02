/**
 * Admin tools for platform operators. Hand-written: the admin API is not in the public registry.
 *
 * Endpoints use the registry shape. Paths are relative to /api/admin and every one needs a key
 * with the `admin` scope.
 */
import { trimSlashes } from './client.mjs';
import { buildTools } from './tools.mjs';

const id = (what) => ({ name: 'id', type: 'string', required: true, format: 'id', description: `The ${what} id.` });

const limit = {
  name: 'limit',
  type: 'integer',
  required: false,
  default: 50,
  min: 1,
  max: 200,
  description: 'Maximum rows to return.',
};

const search = (what) => ({
  name: 'q',
  type: 'string',
  required: false,
  description: `Search text. Matches ${what}.`,
});

const reason = (required) => ({
  name: 'reason',
  type: 'string',
  required,
  description: 'Why. Written to the admin action log.',
});

const teamId = { name: 'teamId', type: 'string', required: false, format: 'id', description: 'Only this team.' };

/** One admin endpoint, with the defaults every admin endpoint shares. */
function endpoint(fields) {
  return {
    resource: 'admin',
    scope: 'admin',
    status: 200,
    rateLimit: 'default',
    usage: null,
    idempotent: false,
    paginated: false,
    ...fields,
  };
}

export const ADMIN_ENDPOINTS = [
  endpoint({
    id: 'admin-get-overview',
    method: 'GET',
    path: '/overview',
    summary: 'Read platform totals.',
    description: 'Counts of users, teams, jobs by status and recent signups, for a quick health check.',
  }),
  endpoint({
    id: 'admin-search-users',
    method: 'GET',
    path: '/users',
    summary: 'Search users.',
    description: 'Finds users by email or name. Newest first.',
    query: [search('email or name'), limit],
  }),
  endpoint({
    id: 'admin-get-user',
    method: 'GET',
    path: '/users/{id}',
    summary: 'Read one user.',
    description: 'The user, their teams and roles, their sessions and their status.',
    pathParams: [id('user')],
  }),
  endpoint({
    id: 'admin-disable-user',
    method: 'POST',
    path: '/users/{id}/disable',
    summary: 'Disable a user.',
    description: 'Blocks sign-in and revokes every session. The data stays.',
    pathParams: [id('user')],
    body: [reason(true)],
  }),
  endpoint({
    id: 'admin-enable-user',
    method: 'POST',
    path: '/users/{id}/enable',
    summary: 'Enable a disabled user.',
    description: 'Lets the user sign in again.',
    pathParams: [id('user')],
    body: [reason(false)],
  }),
  endpoint({
    id: 'admin-revoke-sessions',
    method: 'POST',
    path: '/users/{id}/revoke-sessions',
    summary: 'Sign a user out everywhere.',
    description: 'Revokes every session of the user. API keys are not touched.',
    pathParams: [id('user')],
    body: [reason(false)],
  }),
  endpoint({
    id: 'admin-list-teams',
    method: 'GET',
    path: '/teams',
    summary: 'List teams.',
    description: 'Finds teams by name or owner email. Newest first.',
    query: [search('team name or owner email'), limit],
  }),
  endpoint({
    id: 'admin-get-team',
    method: 'GET',
    path: '/teams/{id}',
    summary: 'Read one team.',
    description: 'The team, its plan and usage, members and latest usage rows.',
    pathParams: [id('team')],
  }),
  endpoint({
    id: 'admin-set-plan',
    method: 'PUT',
    path: '/teams/{id}/plan',
    summary: 'Give a team a plan by hand, or take it away.',
    description:
      'For Enterprise and support. Sets a plan until a date, with Enterprise\'s credits and parallel jobs; `free` removes the grant. Refused while the team pays through Stripe.',
    pathParams: [id('team')],
    body: [
      { name: 'plan', type: 'string', required: true, description: 'starter, plus, ultra, team, scale, enterprise or free.' },
      { name: 'seats', type: 'integer', required: false, description: 'Seats. Default: the plan\'s minimum.' },
      { name: 'until', type: 'string', required: false, description: 'When the grant ends, RFC 3339. Required for every plan but free.' },
      { name: 'credits', type: 'integer', required: false, description: 'Credits a period. Required for enterprise.' },
      { name: 'parallelJobs', type: 'integer', required: false, description: 'Jobs at once. Required for enterprise.' },
      reason(true),
    ],
  }),
  endpoint({
    id: 'admin-list-jobs',
    method: 'GET',
    path: '/jobs',
    summary: 'List queue jobs.',
    description: 'Jobs across all teams, newest first.',
    query: [
      {
        name: 'status',
        type: 'string',
        required: false,
        values: ['pending', 'running', 'succeeded', 'dead'],
        description: 'Only jobs in this status.',
      },
      { name: 'kind', type: 'string', required: false, description: 'Only jobs of this kind.' },
      teamId,
      limit,
    ],
  }),
  endpoint({
    id: 'admin-retry-job',
    method: 'POST',
    path: '/jobs/{id}/retry',
    summary: 'Retry a job.',
    description: 'Puts a dead or failed job back in the queue.',
    pathParams: [id('job')],
    body: [reason(false)],
  }),
  endpoint({
    id: 'admin-cancel-job',
    method: 'POST',
    path: '/jobs/{id}/cancel',
    summary: 'Cancel a job.',
    description: 'Stops a pending or running job. It is not run again.',
    pathParams: [id('job')],
    body: [reason(false)],
  }),
  endpoint({
    id: 'admin-list-audit-log',
    method: 'GET',
    path: '/audit',
    summary: 'Read the team audit log.',
    description: 'Audit events across all teams, newest first.',
    query: [
      teamId,
      { name: 'action', type: 'string', required: false, description: 'Only this action.' },
      limit,
    ],
  }),
  endpoint({
    id: 'admin-list-admin-actions',
    method: 'GET',
    path: '/actions',
    summary: 'Read the admin action log.',
    description: 'Every admin change, who made it and why, newest first.',
    query: [limit],
  }),
  endpoint({
    id: 'admin-list-flags',
    method: 'GET',
    path: '/flags',
    summary: 'List feature flags.',
    description: 'Every flag and its current value.',
  }),
  endpoint({
    id: 'admin-set-flag',
    method: 'PUT',
    path: '/flags/{key}',
    summary: 'Set a feature flag.',
    description: 'Sets the flag value. Takes effect at once.',
    pathParams: [{ name: 'key', type: 'string', required: true, description: 'The flag key.' }],
    body: [
      { name: 'value', type: 'json', required: true, description: 'The new value. Any JSON.' },
      reason(true),
    ],
  }),
];

export const ADMIN_MCP_TOOLS = [
  { name: 'looptake_admin_get_overview', endpoints: ['admin-get-overview'] },
  { name: 'looptake_admin_search_users', endpoints: ['admin-search-users'] },
  { name: 'looptake_admin_get_user', endpoints: ['admin-get-user'] },
  {
    name: 'looptake_admin_disable_user',
    endpoints: ['admin-disable-user'],
    confirm: 'destructive',
    warning: 'IRREVERSIBLE: this signs the user out everywhere and blocks sign-in until enabled again.',
  },
  { name: 'looptake_admin_enable_user', endpoints: ['admin-enable-user'] },
  {
    name: 'looptake_admin_revoke_sessions',
    endpoints: ['admin-revoke-sessions'],
    confirm: 'destructive',
    warning: 'IRREVERSIBLE: this signs the user out on every device.',
  },
  { name: 'looptake_admin_list_teams', endpoints: ['admin-list-teams'] },
  { name: 'looptake_admin_get_team', endpoints: ['admin-get-team'] },
  {
    name: 'looptake_admin_set_plan',
    endpoints: ['admin-set-plan'],
    confirm: 'spend',
    warning: 'IRREVERSIBLE: this changes the plan of a customer team.',
  },
  { name: 'looptake_admin_list_jobs', endpoints: ['admin-list-jobs'] },
  { name: 'looptake_admin_retry_job', endpoints: ['admin-retry-job'] },
  {
    name: 'looptake_admin_cancel_job',
    endpoints: ['admin-cancel-job'],
    confirm: 'destructive',
    warning: 'IRREVERSIBLE: this stops the job and throws away its work.',
  },
  { name: 'looptake_admin_list_audit_log', endpoints: ['admin-list-audit-log'] },
  { name: 'looptake_admin_list_admin_actions', endpoints: ['admin-list-admin-actions'] },
  { name: 'looptake_admin_list_flags', endpoints: ['admin-list-flags'] },
  { name: 'looptake_admin_set_flag', endpoints: ['admin-set-flag'] },
];

const ADMIN_BY_ID = new Map(ADMIN_ENDPOINTS.map((e) => [e.id, e]));

/** @param {string} endpointId */
export function adminEndpointById(endpointId) {
  const found = ADMIN_BY_ID.get(endpointId);
  if (!found) throw new Error(`unknown admin endpoint: ${endpointId}`);
  return found;
}

export const ADMIN_TOOLS = buildTools(ADMIN_MCP_TOOLS, adminEndpointById);

/** The admin base for a v1 base: `.../api/v1` becomes `.../api/admin`. */
export function adminBaseFor(apiBase) {
  const base = trimSlashes(apiBase);
  return /\/v1$/.test(base) ? base.replace(/\/v1$/, '/admin') : `${base}/admin`;
}
