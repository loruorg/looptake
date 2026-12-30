/**
 * The OpenAPI 3.1 document, built from the endpoint registry in `src/data/api-spec.ts`, so it,
 * the reference page and `llms.txt` stay in step.
 *
 * 3.1 because it is a superset of JSON Schema 2020-12 (`type: ['string', 'null']`, `examples`).
 */
import { API_BASE, SITE_ORIGIN, SITE_NAME, SITE_TAGLINE, API_KEY_PREFIX, SUPPORT_CONTACT_EMAIL } from './site';
import {
  ENDPOINTS,
  RESOURCES,
  SCOPES,
  ERROR_TYPES,
  RATE_LIMIT_GROUPS,
  producesFor,
  responseFor,
  type Endpoint,
  type Field,
} from '../data/api-spec';

const BOUNDS: Partial<Record<Field['type'], readonly [string, string]>> = {
  string: ['minLength', 'maxLength'],
  array: ['minItems', 'maxItems'],
};

/** JSON Schema for one registry field. */
function fieldSchema(field: Field): Record<string, unknown> {
  const schema: Record<string, unknown> = {};

  if (field.values?.length) {
    // An enum carries its own type; declaring both is redundant but harmless, and several
    // generators produce a bare `string` union without it.
    schema.type = 'string';
    schema.enum = [...field.values];
  } else if (field.type === 'array') {
    schema.type = 'array';
    schema.items = { type: field.items ?? 'string' };
  } else {
    schema.type = field.type;
  }

  if (field.description) schema.description = field.description;
  if (field.format === 'uri') schema.format = 'uri';
  if (field.format === 'date-time') schema.format = 'date-time';
  if (field.format === 'date') schema.format = 'date';
  if (field.format === 'id') schema.format = 'uuid';
  // `timezone` is not a JSON Schema format, so the description says it.
  if (field.format === 'timezone') schema.description = `${field.description} IANA name, for example "Europe/Berlin".`;
  if (field.default !== undefined) schema.default = field.default;
  // A bound of a text is its length, and a bound of a list is its number of items.
  const [low, high] = BOUNDS[field.type] ?? ['minimum', 'maximum'];
  if (field.min !== undefined) schema[low] = field.min;
  if (field.max !== undefined) schema[high] = field.max;

  return schema;
}

function parameters(endpoint: Endpoint): Record<string, unknown>[] {
  const out: Record<string, unknown>[] = [];
  for (const p of endpoint.pathParams ?? []) {
    out.push({
      name: p.name,
      in: 'path',
      required: true, // A path parameter is required by definition; the registry's flag is advisory.
      description: p.description,
      schema: fieldSchema(p),
    });
  }
  for (const q of endpoint.query ?? []) {
    out.push({
      name: q.name,
      in: 'query',
      required: q.required,
      description: q.description,
      schema: fieldSchema(q),
    });
  }
  return out;
}

function requestBody(endpoint: Endpoint): Record<string, unknown> | undefined {
  if (!endpoint.body?.length) return undefined;
  const properties: Record<string, unknown> = {};
  const required: string[] = [];
  for (const field of endpoint.body) {
    properties[field.name] = fieldSchema(field);
    if (field.required) required.push(field.name);
  }
  return {
    required: required.length > 0,
    content: {
      'application/json': {
        schema: {
          type: 'object',
          properties,
          ...(required.length ? { required } : {}),
          additionalProperties: false,
        },
        ...(endpoint.example.body ? { example: endpoint.example.body } : {}),
      },
    },
  };
}

/**
 * The error responses every endpoint can return, attached to all of them so generated clients
 * handle a 429 everywhere.
 */
function errorResponses(endpoint: Endpoint): Record<string, unknown> {
  const statuses = new Set<number>([400, 401, 403, 404, 429, 500]);
  if (endpoint.usage) statuses.add(402);
  const text = [endpoint.description, ...(endpoint.notes ?? [])].join(' ');
  if (endpoint.idempotent || /\b409\b/.test(text)) statuses.add(409);

  const out: Record<string, unknown> = {};
  for (const status of [...statuses].sort((a, b) => a - b)) {
    const spec = ERROR_TYPES.find((e) => e.status === status);
    out[String(status)] = {
      description: spec ? `${spec.type}: ${spec.meaning}` : 'Error.',
      content: { 'application/json': { schema: { $ref: '#/components/schemas/ErrorEnvelope' } } },
    };
  }
  return out;
}

/**
 * The `content` map of a success response, keyed on the real media type so generated clients pick
 * the right deserialiser. Non-JSON responses have no envelope and no `$ref`.
 */
function successContent(endpoint: Endpoint): Record<string, unknown> {
  const produces = producesFor(endpoint);
  if (produces === 'application/json') {
    return {
      'application/json': {
        schema: { $ref: '#/components/schemas/SuccessEnvelope' },
        example: endpoint.example.response,
      },
    };
  }
  return {
    [produces]: {
      schema: { type: 'string' },
      example: responseFor(endpoint),
    },
  };
}

function operation(endpoint: Endpoint): Record<string, unknown> {
  const limit = RATE_LIMIT_GROUPS[endpoint.rateLimit];
  const headers: Record<string, unknown> = {
    'X-RateLimit-Limit': { schema: { type: 'integer' }, description: 'Requests permitted in the window.' },
    'X-RateLimit-Remaining': { schema: { type: 'integer' }, description: 'Requests left in the window.' },
    'X-RateLimit-Reset': { schema: { type: 'integer' }, description: 'Unix seconds at which the window resets.' },
  };

  // The description carries the operational facts that have no field in OpenAPI: what the call
  // costs, whether it is idempotent, and how hard it is rate limited. A caller reading a
  // generated client has nowhere else to learn them.
  const facts: string[] = [
    `Scope: \`${endpoint.scope}\`.`,
    `Rate limit: ${limit.limit} requests per ${limit.windowSeconds} seconds.`,
    endpoint.usage
      ? `Uses the plan, per ${endpoint.usage.per}.`
      : 'The call itself uses nothing of the plan.',
  ];
  if (endpoint.idempotent) {
    facts.push('Honours `Idempotency-Key`. Replaying a key with the same body replays the stored response; a different body returns 409.');
  }
  if (endpoint.status === 202) {
    facts.push('Returns 202. The work is accepted and must be polled at the returned `statusUrl`.');
  }
  if (producesFor(endpoint) !== 'application/json') {
    // Said in prose as well as in the content key, because the prose is what a human reads in a
    // generated client and the key is what the generator reads. An endpoint that answers a file is
    // the one place in this API where "unwrap `data`" is the wrong instruction.
    facts.push(
      `Answers \`${producesFor(endpoint)}\`, not the success envelope. The body is the file; there is no \`data\` to unwrap. Errors are still JSON.`,
    );
  }

  return {
    operationId: endpoint.id.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase()),
    summary: endpoint.summary,
    description: [endpoint.description, ...(endpoint.notes ?? []), ...facts].join('\n\n'),
    tags: [endpoint.resource],
    ...(endpoint.scope === 'any' ? {} : { security: [{ bearerAuth: [] }, { apiKeyAuth: [] }] }),
    parameters: parameters(endpoint),
    ...(requestBody(endpoint) ? { requestBody: requestBody(endpoint) } : {}),
    responses: {
      [String(endpoint.status)]: {
        description: endpoint.status === 202 ? 'Accepted. Poll the status URL.' : 'Success.',
        headers,
        content: successContent(endpoint),
      },
      ...errorResponses(endpoint),
    },
  };
}

export function buildOpenApi(): Record<string, unknown> {
  const paths: Record<string, Record<string, unknown>> = {};
  for (const endpoint of ENDPOINTS) {
    // OpenAPI keys paths by template, so two methods on one path share an entry. Sorting is not
    // needed for correctness but keeps the emitted document stable across builds, which is what
    // makes a diff of it readable.
    const key = endpoint.path;
    paths[key] ??= {};
    paths[key][endpoint.method.toLowerCase()] = operation(endpoint);
  }

  return {
    openapi: '3.1.0',
    info: {
      title: `${SITE_NAME} API`,
      version: '1.0.0',
      summary: SITE_TAGLINE,
      description: [
        `The public REST API for ${SITE_NAME}. Every screen in the product is one of these endpoints.`,
        `Authenticate with \`Authorization: Bearer ${API_KEY_PREFIX}...\` or \`X-API-Key\`.`,
        'Success responses are `{ "success": true, "data": ... }`, optionally with `pagination`. Failures are `{ "success": false, "error": { "type", "message" } }`.',
        'Send `Idempotency-Key` on any POST that uses the plan or publishes. Retrying with the same key and body replays the stored response, so a network timeout cannot double-post.',
      ].join('\n\n'),
      contact: { name: `${SITE_NAME} support`, email: SUPPORT_CONTACT_EMAIL, url: `${SITE_ORIGIN}/developers` },
      termsOfService: `${SITE_ORIGIN}/terms`,
    },
    servers: [{ url: API_BASE, description: 'Production' }],
    tags: RESOURCES.map((r) => ({ name: r.id, description: `${r.name}. ${r.blurb}` })),
    paths,
    components: {
      securitySchemes: {
        bearerAuth: {
          type: 'http',
          scheme: 'bearer',
          description: `An API key created at ${SITE_ORIGIN}/app/settings/developers. Shown once; stored as a SHA-256 digest.`,
        },
        apiKeyAuth: {
          type: 'apiKey',
          in: 'header',
          name: 'X-API-Key',
          description: 'The same key, for clients that cannot set an Authorization header.',
        },
      },
      schemas: {
        SuccessEnvelope: {
          type: 'object',
          required: ['success', 'data'],
          properties: {
            success: { type: 'boolean', const: true },
            data: { description: 'The payload. Its shape is documented per endpoint.' },
            pagination: { $ref: '#/components/schemas/Pagination' },
          },
        },
        ErrorEnvelope: {
          type: 'object',
          required: ['success', 'error'],
          properties: {
            success: { type: 'boolean', const: false },
            error: {
              type: 'object',
              required: ['type', 'message'],
              properties: {
                type: { type: 'string', enum: ERROR_TYPES.map((e) => e.type) },
                message: { type: 'string', description: 'Human readable. Never branch on this; branch on `type`.' },
              },
            },
          },
        },
        Pagination: {
          type: 'object',
          required: ['total', 'page', 'limit', 'pages'],
          properties: {
            total: { type: 'integer' },
            page: { type: 'integer', minimum: 1 },
            limit: { type: 'integer', minimum: 1, maximum: 100 },
            pages: { type: 'integer' },
            nextCursor: {
              type: ['string', 'null'],
              description: 'On a listing that pages by cursor: send it back as `cursor` for the next page. Null on the last.',
            },
          },
        },
      },
    },
    'x-scopes': SCOPES.map((s) => ({ name: s.name, grants: s.grants })),
    'x-rate-limits': Object.entries(RATE_LIMIT_GROUPS).map(([id, g]) => ({
      group: id,
      limit: g.limit,
      windowSeconds: g.windowSeconds,
    })),
  };
}
