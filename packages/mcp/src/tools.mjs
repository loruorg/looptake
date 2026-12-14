/**
 * The tools, built from the registry: `MCP_TOOLS` names them and their endpoints, and the endpoint
 * definitions supply summary, scope, rate limit, cost, idempotency and fields. This file adds
 * `confirm`, `idempotencyKey` and the agent-facing prose.
 *
 * Guarded tools (publish, spend, destructive) need `confirm: true`, default false. The API key is
 * never a tool argument.
 */
import { randomUUID } from 'node:crypto';
import {
  FORMAT_IDS,
  MCP_TOOLS,
  RESOURCES,
  TERMINAL_STATUSES,
  endpointById,
  rateLimitFor,
} from './registry.mjs';
import { buildInputSchema, validateArguments } from './schema.mjs';

/** What each guard is protecting, in the sentence the agent reads before it decides. */
const CONFIRM_REASONS = {
  publish: {
    headline: 'IRREVERSIBLE: this publishes to a live audience under the customer\'s brand.',
    consequence: 'content reaching real followers on TikTok, Instagram or YouTube',
  },
  spend: {
    headline: 'IRREVERSIBLE: this uses the team\'s plan.',
    consequence: 'usage of the team\'s plan for the month',
  },
  destructive: {
    headline: 'IRREVERSIBLE: this throws away work that already exists.',
    consequence: 'scheduled work being destroyed',
  },
};

/** The confirmation property. Absent means false means refuse — never the other way round. */
function confirmProperty(spec) {
  return {
    type: 'boolean',
    default: false,
    description: `Must be exactly true for this call to run. ${confirmHeadline(spec)} Leave it out, or pass false, and the tool refuses and tells you what it would have done. Set it only after a human has agreed to this specific call.`,
  };
}

/**
 * The idempotency property, on every POST that uses the plan or publishes. Generated when the
 * caller supplies none, so a retry after a timeout replays the stored result.
 */
const IDEMPOTENCY_PROPERTY = {
  type: 'string',
  description:
    'Optional. Reuse the key from a previous attempt to replay its stored response instead of repeating the work. The same key with a different body is a `conflict`. One is generated per call when this is left out.',
};

/** The guard sentence. A spec may override it with `warning`. */
function confirmHeadline(spec) {
  return spec.warning ?? CONFIRM_REASONS[spec.confirm].headline;
}

/** `Uses the plan per render.` */
function usageSentence(usage) {
  if (!usage) return null;
  return `Uses the plan per ${usage.per}.`;
}

/** Every field an endpoint accepts, in the order path → query → body. */
function fieldsOf(endpoint) {
  return [...(endpoint.pathParams ?? []), ...(endpoint.query ?? []), ...(endpoint.body ?? [])];
}

/** Where each argument belongs on the wire. Built once per endpoint, read on every call. */
function placementOf(endpoint) {
  /** @type {Map<string, 'path'|'query'|'body'>} */
  const placement = new Map();
  for (const field of endpoint.pathParams ?? []) placement.set(field.name, 'path');
  for (const field of endpoint.query ?? []) placement.set(field.name, 'query');
  for (const field of endpoint.body ?? []) placement.set(field.name, 'body');
  return placement;
}

/**
 * The description an agent reads: the warning first, then what it does, then endpoint, scope and
 * rate limit, then the registry's notes (terminal statuses, 409 conditions, ordering).
 */
function describe(spec, endpoint, { extraLines = [], headline, paragraph, signature } = {}) {
  const lines = [];

  if (spec.confirm) {
    lines.push(`${confirmHeadline(spec)} Requires \`confirm: true\`.`);
    lines.push('');
  }

  lines.push(headline ?? endpoint.summary);
  lines.push('');
  lines.push(paragraph ?? endpoint.description);

  const cost = usageSentence(endpoint.usage);
  if (cost) lines.push(cost);

  if (extraLines.length) {
    lines.push('');
    lines.push(...extraLines);
  }

  const limit = rateLimitFor(endpoint);
  const facts = [
    signature ?? `${endpoint.method} ${endpoint.path}`,
    `scope \`${endpoint.scope}\``,
    `${limit.limit} requests per ${limit.windowSeconds}s`,
  ];
  if (endpoint.paginated) facts.push('paginated');
  if (endpoint.idempotent) facts.push('honours `Idempotency-Key`');
  lines.push('');
  lines.push(facts.join(' · ') + '.');

  if (endpoint.status === 202) {
    lines.push(
      'Returns 202: the work is queued, not done. Poll the returned `statusUrl` id with the matching read tool until the status is terminal.',
    );
  }
  for (const note of endpoint.notes ?? []) lines.push(`- ${note}`);

  return lines.join('\n');
}

/**
 * POST endpoints that change nothing: a price, a preview and two model answers. Their tools are
 * read-only to an MCP client. `LOOPTAKE_READ_ONLY` still registers GET tools only.
 */
const READS_OVER_POST = new Set(['post-models-quote', 'post-posts-preview', 'post-lab-advise', 'post-lab-compose']);

/**
 * MCP annotations. Hints only; the confirm gate is the enforcement.
 */
function annotationsFor(spec, endpoint) {
  return {
    title: endpoint.summary.replace(/\.$/, ''),
    readOnlyHint: endpoint.method === 'GET' || READS_OVER_POST.has(endpoint.id),
    destructiveHint: spec.confirm === 'destructive' || spec.confirm === 'publish',
    idempotentHint: endpoint.method === 'GET' || endpoint.idempotent,
    // Every call reaches a service outside this process, whose state changes without us.
    openWorldHint: true,
  };
}

/** Substitutes `{id}` placeholders and drops the path arguments from the remaining bag. */
function fillPath(endpoint, args) {
  let path = endpoint.path;
  for (const field of endpoint.pathParams ?? []) {
    path = path.replace(`{${field.name}}`, encodeURIComponent(String(args[field.name])));
  }
  return path;
}

/**
 * Splits validated arguments into a request.
 *
 * @param {object} endpoint
 * @param {Record<string, unknown>} args
 * @param {Set<string>} skip properties this package added, which the API knows nothing about
 */
function toRequest(endpoint, args, skip) {
  const placement = placementOf(endpoint);
  /** @type {Record<string, unknown>} */
  const query = {};
  /** @type {Record<string, unknown>} */
  const body = {};

  for (const [name, value] of Object.entries(args)) {
    if (skip.has(name) || value === undefined || value === null) continue;
    const where = placement.get(name);
    if (where === 'query') query[name] = value;
    else if (where === 'body') body[name] = value;
    // `path` is consumed by fillPath; anything else was rejected by validation already.
  }

  const request = {
    method: endpoint.method,
    path: fillPath(endpoint, args),
  };
  if (Object.keys(query).length) request.query = query;
  // An endpoint that declares no body fields is sent without one: `POST /automations/{id}/launch`
  // takes nothing, and an empty `{}` would only invite a parser to disagree about it.
  if (endpoint.body?.length) request.body = body;
  if (endpoint.idempotent) {
    request.idempotencyKey = typeof args.idempotencyKey === 'string' ? args.idempotencyKey : randomUUID();
  }
  return request;
}

/**
 * The workspace pin: `LOOPTAKE_WORKSPACE` is injected only where the endpoint has a `workspaceId`
 * field and the caller named none. An explicit argument wins.
 */
function applyWorkspacePin(endpoint, args, defaultWorkspaceId) {
  if (!defaultWorkspaceId) return args;
  const accepts = fieldsOf(endpoint).some((field) => field.name === 'workspaceId');
  if (!accepts || args.workspaceId !== undefined) return args;
  return { ...args, workspaceId: defaultWorkspaceId };
}

/** How the hosted server reaches one endpoint. `when` is the selector value it serves. */
function routeOf(endpoint, when = null) {
  const names = (fields) => (fields ?? []).map((field) => field.name);
  return {
    when,
    method: endpoint.method,
    path: endpoint.path,
    pathParams: names(endpoint.pathParams),
    query: names(endpoint.query),
    body: endpoint.body?.length ? names(endpoint.body) : null,
    idempotent: Boolean(endpoint.idempotent),
    status: endpoint.status ?? 200,
  };
}

/** One tool over one endpoint. */
function buildSimpleTool(spec, lookup) {
  const endpoint = lookup(spec.endpoints[0]);
  const extra = {};
  if (endpoint.idempotent) extra.idempotencyKey = IDEMPOTENCY_PROPERTY;
  if (spec.confirm) extra.confirm = confirmProperty(spec);

  const inputSchema = buildInputSchema(fieldsOf(endpoint), extra);
  const localOnly = new Set(['confirm', 'idempotencyKey']);

  return {
    name: spec.name,
    scope: endpoint.scope,
    confirm: spec.confirm ?? null,
    method: endpoint.method,
    endpointIds: [endpoint.id],
    selector: null,
    routes: [routeOf(endpoint)],
    description: describe(spec, endpoint),
    inputSchema,
    annotations: annotationsFor(spec, endpoint),

    prepare(rawArgs, { defaultWorkspaceId } = {}) {
      const args = applyWorkspacePin(endpoint, rawArgs ?? {}, defaultWorkspaceId);
      const problems = validateArguments(inputSchema, args);
      if (problems.length) return { kind: 'invalid', problems };
      if (spec.confirm && args.confirm !== true) {
        return { kind: 'unconfirmed', reason: spec.confirm, endpoint };
      }
      return { kind: 'ready', request: toRequest(endpoint, args, localOnly), endpoint };
    },
  };
}

/**
 * One tool over the fourteen content studio endpoints, dispatching on `format`, so the tool list
 * stays short. Per-format required fields are enforced at call time.
 */
function buildStudioTool(spec, lookup) {
  const endpoints = spec.endpoints.map((id) => lookup(id));
  const first = endpoints[0];
  const slugOf = (endpoint) => endpoint.path.slice('/content/'.length);

  const byFormat = new Map(endpoints.map((endpoint) => [slugOf(endpoint), endpoint]));

  const formatField = {
    name: 'format',
    type: 'string',
    required: true,
    values: [...byFormat.keys()],
    description: 'Which studio format to render. The other fields accepted depend on this one.',
  };

  /**
   * The union of fourteen bodies. Only `format` is required in the schema; per-format requirements
   * are in the description and enforced by `prepare`.
   */
  const fieldUse = new Map();
  for (const endpoint of endpoints) {
    for (const field of endpoint.body ?? []) {
      const entry = fieldUse.get(field.name) ?? { field, requiredIn: [] };
      if (field.required) entry.requiredIn.push(slugOf(endpoint));
      fieldUse.set(field.name, entry);
    }
  }

  const merged = [
    formatField,
    ...[...fieldUse.values()].map(({ field, requiredIn }) => ({
      ...field,
      required: false,
      description: requiredIn.length
        ? `${field.description} Required by format: ${requiredIn.join(', ')}.`
        : field.description,
    })),
  ];

  const inputSchema = buildInputSchema(merged, {
    idempotencyKey: IDEMPOTENCY_PROPERTY,
    confirm: confirmProperty(spec),
  });

  const requirementLines = endpoints.map((endpoint) => {
    const required = (endpoint.body ?? []).filter((field) => field.required).map((field) => `\`${field.name}\``);
    const optional = (endpoint.body ?? []).filter((field) => !field.required).map((field) => `\`${field.name}\``);
    const requires = required.length ? `requires ${required.join(', ')}` : 'requires nothing';
    return `- \`${slugOf(endpoint)}\` — ${endpoint.summary} ${requires}; also takes ${optional.join(', ')}.`;
  });

  const localOnly = new Set(['confirm', 'idempotencyKey', 'format']);

  return {
    name: spec.name,
    scope: first.scope,
    confirm: spec.confirm ?? null,
    method: 'POST',
    endpointIds: endpoints.map((endpoint) => endpoint.id),
    selector: 'format',
    routes: endpoints.map((endpoint) => routeOf(endpoint, slugOf(endpoint))),
    description: describe(spec, first, {
      // The group, not the first endpoint of it: `first` is character-swap, and describing the
      // dispatcher as "Replace the person in a video" would be a lie in thirteen of fourteen cases.
      headline: spec.does,
      paragraph: RESOURCES.find((resource) => resource.id === 'studio').blurb,
      signature: 'POST /content/{format}',
      extraLines: [
        "Pick `format`, then send only that format's fields:",
        ...requirementLines,
        `Every format uses the plan per ${first.usage.per} and returns a \`contentId\`. Poll it with \`looptake_get_content\` until \`renderStatus\` is ${TERMINAL_STATUSES.render.join(' or ')}.`,
      ],
    }),
    inputSchema,
    annotations: annotationsFor(spec, first),

    prepare(rawArgs, { defaultWorkspaceId } = {}) {
      const args = rawArgs ?? {};
      const problems = validateArguments(inputSchema, args);
      if (problems.length) return { kind: 'invalid', problems };

      const endpoint = byFormat.get(args.format);
      if (!endpoint) {
        return { kind: 'invalid', problems: [`\`format\` must be one of ${[...byFormat.keys()].join(', ')}`] };
      }

      // The merged schema accepts the union of fourteen bodies, so per-format checking is the
      // only thing standing between `hookVideoUrl` and a render endpoint that has never heard of
      // it. Rejecting names the fields this format does take, which is what the caller needs.
      const accepted = new Set((endpoint.body ?? []).map((field) => field.name));
      const strays = Object.keys(args).filter((name) => !localOnly.has(name) && !accepted.has(name));
      const missing = (endpoint.body ?? [])
        .filter((field) => field.required && args[field.name] === undefined)
        .map((field) => field.name);
      if (missing.length || strays.length) {
        const problems = [];
        for (const name of missing) problems.push(`\`${name}\` is required by format \`${args.format}\``);
        for (const name of strays) {
          problems.push(`\`${name}\` is not a field of format \`${args.format}\`. Accepted: ${[...accepted].join(', ')}`);
        }
        return { kind: 'invalid', problems };
      }

      if (args.confirm !== true) return { kind: 'unconfirmed', reason: spec.confirm, endpoint };

      const pinned = applyWorkspacePin(endpoint, args, defaultWorkspaceId);
      return { kind: 'ready', request: toRequest(endpoint, pinned, localOnly), endpoint };
    },
  };
}

/**
 * Every tool, in registry order. A tool must be named in the registry to exist here.
 */
export const TOOLS = buildTools(MCP_TOOLS, endpointById);

/**
 * Builds tools from a tool table and an endpoint lookup. Admin tools use it too.
 *
 * @param {readonly object[]} specs
 * @param {(id: string) => object} lookup
 */
export function buildTools(specs, lookup) {
  return specs.map((spec) =>
    spec.endpoints.length > 1 ? buildStudioTool(spec, lookup) : buildSimpleTool(spec, lookup),
  );
}

const BY_NAME = new Map(TOOLS.map((tool) => [tool.name, tool]));

/** @param {string} name */
export function toolByName(name) {
  return BY_NAME.get(name) ?? null;
}

/** What a client sees in `tools/list`. The internals — `prepare`, `scope` — stay here. */
export function toolDescriptor(tool) {
  return {
    name: tool.name,
    description: tool.description,
    inputSchema: tool.inputSchema,
    annotations: tool.annotations,
  };
}

/** Format ids are re-exported so the server can name them in its instructions. */
export { FORMAT_IDS };
