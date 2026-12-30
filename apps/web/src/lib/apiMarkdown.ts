/**
 * The API reference as Markdown, from the registry: one block per endpoint, for `llms-full.txt` and
 * for the copies of the reference page. The page itself is far longer than an agent reads in one
 * piece, so `/developers/reference.md` is an index and each group of endpoints has a copy of its
 * own. A group that is still too long gets a copy per endpoint.
 */
import {
  ENDPOINT_COUNT,
  ERROR_TYPES,
  RATE_LIMIT_GROUPS,
  RESOURCES,
  curlFor,
  endpointsFor,
  responseFenceFor,
  responseFor,
  signature,
  typeLabel,
  type Endpoint,
  type Field,
  type Resource,
} from '../data/api-spec';
import { REFERENCE } from '../data/docs';
import { API_BASE, API_KEY_PREFIX, SITE_ORIGIN } from './site';

const FENCE = '```';
/** The build fails above 50 KB (`scripts/markdown.mjs`). */
const MAX_BYTES = 48 * 1024;

/** Joins blocks with a blank line. Em dashes from registry prose become commas. */
export function doc(blocks: readonly string[]): string {
  const text = blocks.filter((b) => b.trim().length > 0).join('\n\n');
  return `${text.replace(/\s*\u2014\s*/g, ', ')}\n`;
}

export const fence = (lang: string, body: string): string => `${FENCE}${lang}\n${body}\n${FENCE}`;
export const list = (items: readonly string[]): string => items.map((i) => `- ${i}`).join('\n');

function fieldLine(field: Field): string {
  const facts: string[] = [typeLabel(field), field.required ? 'required' : 'optional'];
  if (field.format) facts.push(`format ${field.format}`);
  if (field.default !== undefined) facts.push(`default ${JSON.stringify(field.default)}`);
  const bounded = field.min !== undefined && field.max !== undefined;
  if (!bounded && field.min !== undefined) facts.push(`minimum ${field.min}`);
  if (!bounded && field.max !== undefined) facts.push(`maximum ${field.max}`);
  if (field.values?.length) facts.push(`one of: ${field.values.join(' | ')}`);
  return `- ${field.name} (${facts.join('; ')}): ${field.description}`;
}

function fieldBlock(label: string, fields: readonly Field[] | undefined): string {
  return fields?.length ? `${label}\n${fields.map(fieldLine).join('\n')}` : '';
}

/** One endpoint: what it does, what it needs, its fields, a request and the answer. */
export function endpointBlock(endpoint: Endpoint, heading = '###'): string {
  const limit = RATE_LIMIT_GROUPS[endpoint.rateLimit];
  return [
    `${heading} ${signature(endpoint)}`,
    endpoint.summary,
    endpoint.description,
    list([
      `Scope: ${endpoint.scope === 'any' ? 'none required' : endpoint.scope}`,
      `Success: ${endpoint.status}${endpoint.status === 202 ? ' (poll statusUrl)' : ''}`,
      `Rate limit: ${limit.limit} per ${limit.windowSeconds} s (${limit.id})`,
      `Uses the plan: ${endpoint.usage ? `per ${endpoint.usage.per}` : 'no'}`,
      `Idempotency-Key: ${endpoint.idempotent ? 'honoured' : 'ignored'}`,
      `Paginated: ${endpoint.paginated ? 'yes' : 'no'}`,
    ]),
    endpoint.notes?.length ? `Notes:\n${list(endpoint.notes)}` : '',
    fieldBlock('Path parameters:', endpoint.pathParams),
    fieldBlock('Query parameters:', endpoint.query),
    fieldBlock('Body fields:', endpoint.body),
    `Example request:\n${fence('bash', curlFor(endpoint))}`,
    `Example response (${endpoint.status}):\n${fence(responseFenceFor(endpoint), responseFor(endpoint))}`,
  ]
    .filter((p) => p.trim().length > 0)
    .join('\n\n');
}

/** A Markdown copy: its address without `.md`, and the text. */
export interface ReferenceCopy {
  readonly path: string;
  readonly text: string;
}

const groupPath = (resource: Resource): string => `${REFERENCE.href}/${resource.id}`;
const link = (label: string, path: string): string => `[${label}](${SITE_ORIGIN}${path}.md)`;

function groupCopies(resource: Resource): ReferenceCopy[] {
  const path = groupPath(resource);
  const endpoints = endpointsFor(resource.id);
  const head = [`# Looptake API: ${resource.name}`, resource.blurb, `Base URL: ${API_BASE}. Auth, errors and the other groups: ${link('API reference', REFERENCE.href)}.`];
  const whole = doc([...head, ...endpoints.map((endpoint) => endpointBlock(endpoint, '##'))]);
  if (new TextEncoder().encode(whole).length <= MAX_BYTES) return [{ path, text: whole }];
  return [
    { path, text: doc([...head, list(endpoints.map((endpoint) => `${link(signature(endpoint), `${path}/${endpoint.id}`)}: ${endpoint.summary}`))]) },
    ...endpoints.map((endpoint) => ({
      path: `${path}/${endpoint.id}`,
      text: doc([endpointBlock(endpoint, '#'), `Base URL: ${API_BASE}. More of this group: ${link(resource.name, path)}.`]),
    })),
  ];
}

/** Every copy under the reference: one for each group, and one for each endpoint of a long group. */
export const REFERENCE_COPIES: readonly ReferenceCopy[] = RESOURCES.filter((r) => endpointsFor(r.id).length > 0).flatMap(groupCopies);

/** `/developers/reference.md`: what all calls share, and each endpoint with its group's copy. */
export function referenceIndex(): string {
  return doc([
    '# Looptake REST API v1',
    `Source: ${SITE_ORIGIN}${REFERENCE.href}`,
    `${ENDPOINT_COUNT} endpoints in ${RESOURCES.length} groups. Each group below links its copy with every field, a request and the answer. The same as one file: ${SITE_ORIGIN}/openapi/v1.json (OpenAPI 3.1).`,
    '## Calls',
    list([
      `Base URL: \`${API_BASE}\`. A self-hosted server has the same API at its own address.`,
      `Auth: \`Authorization: Bearer ${API_KEY_PREFIX}...\` or \`X-API-Key\`. Keys carry scopes: ${link('authentication', '/developers/docs/authentication')}.`,
      `Every answer has \`success\`, and \`data\` or \`error\` (\`type\`, \`message\`). Types: ${ERROR_TYPES.map((e) => `${e.type} (${e.status})`).join(', ')}. See ${link('errors and rate limits', '/developers/docs/errors-and-rate-limits')}.`,
      `Ids, pages, times and polling: ${link('conventions', '/developers/docs/reference')}.`,
    ]),
    fence('bash', `curl "${API_BASE}/me" -H "Authorization: Bearer $LOOPTAKE_API_KEY"`),
    ...RESOURCES.filter((r) => endpointsFor(r.id).length > 0).flatMap((resource) => [
      `## ${link(resource.name, groupPath(resource))}`,
      resource.blurb,
      list(endpointsFor(resource.id).map((endpoint) => `\`${signature(endpoint)}\`: ${endpoint.summary}`)),
    ]),
  ]);
}
