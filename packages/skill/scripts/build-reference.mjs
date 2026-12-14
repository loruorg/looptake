#!/usr/bin/env node
/**
 * Regenerates the parts of this skill that come from the API registry
 * (`apps/web/src/data/api-spec.ts`).
 *
 * Writes `reference/api.md` in full, and the regions between `<!-- generated:<id> -->` and
 * `<!-- /generated:<id> -->` in `reference/errors.md` and `SKILL.md`.
 *
 * Usage:  node packages/skill/scripts/build-reference.mjs [--check]
 *   --check writes nothing and exits 1 if a file is stale. Needs Node 22.18+ (type stripping).
 */

import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const SKILL_DIR = resolve(HERE, '..');
const REPO_ROOT = resolve(SKILL_DIR, '..', '..');
const REGISTRY = join(REPO_ROOT, 'apps', 'web', 'src', 'data', 'api-spec.ts');
const REGISTRY_LABEL = relative(REPO_ROOT, REGISTRY);
const SELF_LABEL = relative(REPO_ROOT, fileURLToPath(import.meta.url));

const CHECK_ONLY = process.argv.includes('--check');

/**
 * The registry's relative imports have no extension; a resolve hook adds `.ts`.
 */
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && !/\.[a-z]+$/i.test(specifier)) {
      const candidate = new URL(`${specifier}.ts`, context.parentURL);
      if (existsSync(fileURLToPath(candidate))) return { url: candidate.href, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

/** @type {import('../../../apps/web/src/data/api-spec.ts')} */
let spec;
try {
  spec = await import(pathToFileURL(REGISTRY).href);
} catch (cause) {
  console.error(
    `Could not load the API registry at ${REGISTRY}.\n` +
      `Node 22.18+ or 24+ is required (TypeScript type stripping must be on by default).\n` +
      `Running Node ${process.version}.\n\n${cause instanceof Error ? cause.stack : String(cause)}`,
  );
  process.exit(1);
}

const {
  ENDPOINTS,
  RESOURCES,
  SCOPES,
  ERROR_TYPES,
  RATE_LIMIT_GROUPS,
  RATE_LIMIT_HEADERS,
  endpointsFor,
  signature,
  typeLabel,
  curlFor,
  responseFor,
  responseFenceFor,
} = spec;

// ─────────────────────────────── markdown helpers ───────────────────────────────

/** Table cells are pipe-delimited, so a pipe inside a description has to stop being one. */
const cell = (text) => String(text).replaceAll('|', '\\|').replace(/\s*\n\s*/g, ' ').trim();

const code = (text) => `\`${text}\``;

const table = (headers, rows) =>
  [
    `| ${headers.join(' | ')} |`,
    `| ${headers.map(() => '---').join(' | ')} |`,
    ...rows.map((r) => `| ${r.join(' | ')} |`),
  ].join('\n');

const rateLabel = (groupId) => {
  const g = RATE_LIMIT_GROUPS[groupId];
  return `${g.limit}/${g.windowSeconds}s`;
};

const NUMBER_WORDS = [
  'zero', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten',
  'eleven', 'twelve', 'thirteen', 'fourteen', 'fifteen', 'sixteen', 'seventeen', 'eighteen',
  'nineteen', 'twenty',
];

/**
 * `14` → `fourteen`, for prose that counts something the registry owns, so counts are derived.
 */
const numberWord = (n) => NUMBER_WORDS[n] ?? String(n);

const usageLabel = (endpoint) => (endpoint.usage ? `uses the plan per ${endpoint.usage.per}` : 'free');

/**
 * Everything a caller needs before reading a single field: what it costs in scope, in the plan,
 * in rate-limit budget, and whether a retry is safe.
 */
function metaLine(endpoint) {
  const bits = [
    `scope ${code(endpoint.scope)}`,
    `→ ${endpoint.status}`,
    `limit ${rateLabel(endpoint.rateLimit)}`,
    usageLabel(endpoint),
  ];
  if (endpoint.idempotent) bits.push('honours `Idempotency-Key`');
  if (endpoint.paginated) bits.push('paginated');
  if (endpoint.status === 202) bits.push('**poll `statusUrl`**');
  return bits.join(' · ');
}

/** One row per field: the constraints live in the last column so the shape stays four wide. */
function fieldTable(title, fields) {
  const rows = fields.map((f) => {
    const extras = [];
    if (f.values?.length) extras.push(`One of: ${f.values.map(code).join(', ')}.`);
    if (f.default !== undefined) extras.push(`Default ${code(f.default)}.`);
    if (!f.values?.length && f.min !== undefined && f.max === undefined) extras.push(`Min ${f.min}.`);
    if (f.format) extras.push(`Format ${code(f.format)}.`);
    return [
      code(f.name),
      code(typeLabel(f)),
      f.required ? 'yes' : '—',
      cell([f.description, ...extras].join(' ')),
    ];
  });
  return `**${title}**\n\n${table(['Field', 'Type', 'Required', 'Description'], rows)}`;
}

function endpointSection(endpoint, { includeResponse }) {
  const out = [`### ${signature(endpoint)}`, '', `${endpoint.summary} \`operationId: ${endpoint.id}\``, '', metaLine(endpoint), '', endpoint.description];

  if (endpoint.pathParams?.length) out.push('', fieldTable('Path', endpoint.pathParams));
  if (endpoint.query?.length) out.push('', fieldTable('Query', endpoint.query));
  if (endpoint.body?.length) out.push('', fieldTable('Body', endpoint.body));
  if (endpoint.notes?.length) out.push('', ...endpoint.notes.map((n) => `- ${n}`));

  out.push('', '```bash', curlFor(endpoint), '```');
  // The fence language comes from the endpoint rather than being `json` on every one of them: a
  // CSV in a block labelled `json` is a snippet nobody can paste and a highlighter renders as an
  // error.
  if (includeResponse) {
    out.push('', `\`\`\`${responseFenceFor(endpoint)}`, responseFor(endpoint), '```');
  }
  return out.join('\n');
}

// ─────────────────────────────── reference/api.md ───────────────────────────────

function buildApiMd() {
  const out = [];

  out.push('# Looptake REST API v1 — endpoint reference');
  out.push('');
  out.push(
    `<!-- GENERATED FILE. Do not edit by hand.\n` +
      `     Source:      ${REGISTRY_LABEL}\n` +
      `     Regenerate:  node ${SELF_LABEL}\n` +
      `-->`,
  );
  out.push('');
  out.push(
    `Generated from \`${REGISTRY_LABEL}\`, which is the same registry the public reference, the ` +
      `OpenAPI document and \`llms.txt\` are generated from. Regenerate with ` +
      `\`node ${SELF_LABEL}\`. Do not hand-edit this file: the next regeneration discards the edit ` +
      `and the API will not have changed anyway.`,
  );
  out.push('');
  out.push(
    `${ENDPOINTS.length} endpoints across ${RESOURCES.length} resources. Read the resource you ` +
      `need; nobody has to read all of it.`,
  );

  // Conventions.
  out.push('', '## Conventions', '');
  out.push('- Base URL: `https://looptake.com/api/v1`. Every path below is relative to it.');
  out.push('- Auth: `Authorization: Bearer lt_live_…` or `X-API-Key: lt_live_…`. Test keys are `lt_test_`.');
  out.push('- Success: `{"success": true, "data": …}`, plus `"pagination": {total, page, limit, pages}` where an endpoint is marked paginated.');
  out.push('- Failure: `{"success": false, "error": {"type", "message"}}`. See `errors.md`.');
  out.push('- `Idempotency-Key`: honoured on every POST that uses the plan or publishes, marked per endpoint below. Same key + same body replays the stored response; same key + different body is `409 conflict`.');
  out.push('- `202` means the work was accepted, not done. The body carries a `statusUrl`. Poll it.');

  // Scopes.
  out.push('', '## Scopes', '');
  out.push(
    `${SCOPES.length} scopes. A key carries a set of them and they cannot be added afterwards — ` +
      `issue a new key. The scope is checked before the resource is looked up, so a key without ` +
      `the scope gets \`403 forbidden_scope\` whether or not the id exists.`,
  );
  out.push('');
  out.push(table(['Scope', 'Grants'], SCOPES.map((s) => [code(s.name), cell(s.grants)])));

  // Rate limits.
  out.push('', '## Rate limits', '');
  out.push('Per key, sliding window. Every endpoint below names its group.');
  out.push('');
  out.push(
    table(
      ['Group', 'Limit', 'Applies to'],
      Object.values(RATE_LIMIT_GROUPS).map((g) => [
        code(g.id),
        `${g.limit} / ${g.windowSeconds}s`,
        cell(g.applies),
      ]),
    ),
  );
  out.push('');
  out.push(table(['Header', 'Meaning'], RATE_LIMIT_HEADERS.map((h) => [code(h.name), cell(h.meaning)])));
  out.push('');
  // A limit is easy to read and hard to act on; the pace it implies is what a polling loop needs.
  out.push(
    'A read is metered in the group of the resource it reads, so the limit is also your polling ' +
      'floor — one request every ' +
      Object.values(RATE_LIMIT_GROUPS)
        .map((g) => `${(g.windowSeconds / g.limit).toFixed(1)}s in \`${g.id}\``)
        .join(', ') +
      '. Poll renders (`default`), never generations.',
  );

  // Errors, in brief. The long form is errors.md.
  out.push('', '## Errors', '');
  out.push(
    table(
      ['Status', 'Type', 'Meaning'],
      ERROR_TYPES.map((e) => [String(e.status), code(e.type), cell(e.meaning)]),
    ),
  );
  out.push('', 'Causes, recovery and the two polling flows are in `errors.md`.');

  // Contents.
  out.push('', '## Resources', '');
  out.push(
    table(
      ['Resource', 'Endpoints'],
      RESOURCES.map((r) => [
        `[${r.name}](#${r.name.toLowerCase().replaceAll(' ', '-')})`,
        endpointsFor(r.id).map((e) => code(signature(e))).join('<br>'),
      ]),
    ),
  );

  // The endpoints themselves.
  for (const resource of RESOURCES) {
    const endpoints = endpointsFor(resource.id);
    out.push('', `## ${resource.name}`, '', resource.blurb);

    // The studio endpoints answer with the same envelope; printing it once per endpoint teaches
    // nothing and costs a reader that many scrolls.
    const sharedResponse = resource.id === 'studio';
    if (sharedResponse) {
      out.push(
        '',
        `All ${numberWord(endpoints.length)} answer \`202\` with the same envelope — only the id ` +
          'differs — and all use the plan per render, held at acceptance and released ' +
          'automatically if the render fails:',
        '',
        '```json',
        responseFor(endpoints[0]),
        '```',
        '',
        'Poll `statusUrl` (`GET /content/{id}`) until `renderStatus` is `ready` or `failed`.',
      );
    }

    for (const endpoint of endpoints) {
      out.push('', endpointSection(endpoint, { includeResponse: !sharedResponse }));
    }
  }

  return `${out.join('\n')}\n`;
}

// ─────────────────────────────── generated regions ───────────────────────────────

/** The compact index SKILL.md carries so the agent knows what exists without opening api.md. */
function buildSkillIndex() {
  const out = [];
  out.push(
    `${ENDPOINTS.length} endpoints, ${RESOURCES.length} resources, ${SCOPES.length} scopes, ` +
      `${ERROR_TYPES.length} error types. Full fields, examples and responses: ` +
      '`reference/api.md`.',
  );
  out.push('');
  out.push(
    table(
      ['Resource', 'Scopes', 'Endpoints'],
      RESOURCES.map((r) => {
        const endpoints = endpointsFor(r.id);
        const scopes = [...new Set(endpoints.map((e) => e.scope))].map(code).join(', ');
        return [r.name, scopes, endpoints.map((e) => code(signature(e))).join(' ')];
      }),
    ),
  );
  return out.join('\n');
}

/**
 * The polling table, checked against the registry before it is written.
 *
 * Where the registry has the statuses as an enum (`status` on `GET /posts`), the check is exact in
 * both directions; where it only has prose, each word must appear in that endpoint's text.
 * Statuses are working, terminal, or at rest (a post's `draft`: no outcome, and it will not change
 * on its own).
 */
const POLLS = [
  {
    poll: 'GET /posts/{id}',
    working: ['queued', 'scheduled', 'publishing'],
    terminal: ['posted', 'partial', 'failed', 'cancelled'],
    atRest: ['draft'],
    atRestBecause:
      'stop on `draft` as well: that is a post saved unfinished, and nothing moves it until somebody calls `POST /posts/{id}/publish`',
    also: 'a `renderStatus` of `failed` is terminal too, whatever `status` says',
    // The one row the registry declares as data, so it is checked for completeness too.
    enumFrom: { endpoint: 'get-posts', field: 'status' },
    vocabularyFrom: ['get-post', 'get-posts'],
  },
  {
    poll: 'GET /content/{id}',
    field: 'renderStatus',
    working: ['pending', 'rendering'],
    terminal: ['ready', 'failed'],
    vocabularyFrom: ['get-content'],
  },
  {
    poll: 'GET /videos/{id}',
    working: ['queued', 'processing'],
    terminal: ['ready', 'failed'],
    vocabularyFrom: ['get-video'],
  },
  {
    poll: 'GET /automations/{id}',
    working: ['generating'],
    terminal: ['review', 'cancelled'],
    also: 'a run that lands back in `draft` generated nothing',
    vocabularyFrom: ['post-automation-generate', 'get-automations'],
  },
];

/** Everything the registry says in words about an endpoint, for the vocabulary check. */
const endpointText = (id) => {
  const endpoint = ENDPOINTS.find((e) => e.id === id);
  if (!endpoint) throw new Error(`POLLS names an endpoint the registry does not have: ${id}`);
  return [endpoint.summary, endpoint.description, ...(endpoint.notes ?? [])].join(' ');
};

function validatePolls() {
  const problems = [];

  for (const row of POLLS) {
    const named = [...row.working, ...row.terminal, ...(row.atRest ?? [])];

    if (row.enumFrom) {
      const endpoint = ENDPOINTS.find((e) => e.id === row.enumFrom.endpoint);
      const field = [...(endpoint?.query ?? []), ...(endpoint?.body ?? [])].find((f) => f.name === row.enumFrom.field);
      const declared = field?.values;
      if (!declared) {
        problems.push(`${row.poll}: ${row.enumFrom.endpoint}.${row.enumFrom.field} no longer declares an enum to check against`);
      } else {
        for (const status of named) {
          if (!declared.includes(status)) problems.push(`${row.poll}: \`${status}\` is not a status the registry declares (${declared.join(', ')})`);
        }
        for (const status of declared) {
          if (!named.includes(status)) problems.push(`${row.poll}: the registry declares \`${status}\` and this table classifies it as neither working nor terminal`);
        }
      }
      continue;
    }

    const text = row.vocabularyFrom.map(endpointText).join(' ');
    for (const status of named) {
      if (!text.includes(`\`${status}\``)) {
        problems.push(`${row.poll}: \`${status}\` appears nowhere in the registry's text for ${row.vocabularyFrom.join(', ')}`);
      }
    }
  }

  return problems;
}

function buildPollingRegion() {
  const rows = POLLS.map((row) => {
    const field = row.field ? `${code(row.field)} ` : '';
    // The at-rest note goes in this column because the column answers "when do I stop", and an
    // agent that reads only the first two cells would poll a draft for ever. It is worded as an
    // instruction rather than as a status list, so it cannot be read as another outcome.
    const terminal =
      row.terminal.map(code).join(', ') +
      (row.atRest ? `. ${row.atRestBecause}` : '') +
      (row.also ? ` — and ${row.also}` : '');
    return [code(row.poll), `${field}${row.working.map(code).join(', ')}`, cell(terminal)];
  });
  rows.push([
    `${code('GET /workspaces/{id}')} after ${code('POST /brand/analyze')}`,
    `${code('brandContext.refreshedAt')} unchanged`,
    'it moves past the time of your call',
  ]);
  return table(['Poll', 'Keep going while', 'Terminal'], rows);
}

/** Cross-cuts that are tedious to work out by hand and trivial to derive. */
function buildErrorRegion() {
  const out = [];

  out.push(
    table(
      ['Status', 'Type', 'Means', 'Do'],
      ERROR_TYPES.map((e) => [String(e.status), code(e.type), cell(e.meaning), cell(e.recover)]),
    ),
  );

  const list = (endpoints) => endpoints.map((e) => code(signature(e))).join(', ');

  out.push('', '**Calls that can answer `402 usage_limit_reached`** — the only calls that use the plan:');
  out.push('');
  for (const e of ENDPOINTS.filter((e) => e.usage)) {
    out.push(`- ${code(signature(e))} — per ${e.usage.per}`);
  }
  out.push(
    '',
    'Every other endpoint is free. Publishing is free. When the month is used up, run an unlimited model, use your own provider keys, upgrade, or wait for the reset.',
  );

  out.push(
    '',
    '**Calls that honour `Idempotency-Key`.** Send one on every request in this list; a retry ' +
      'without one is a second charge or a second post:',
    '',
    list(ENDPOINTS.filter((e) => e.idempotent)),
  );

  out.push(
    '',
    '**Calls that answer `202` and must be polled** — the response carries `statusUrl`:',
    '',
    list(ENDPOINTS.filter((e) => e.status === 202)),
  );

  const conflicts = ENDPOINTS.filter((e) =>
    [e.description, ...(e.notes ?? [])].some((t) => t.includes('409')),
  );
  out.push(
    '',
    '**Calls that document a `409 conflict` as normal behaviour** — a state check, not a bug:',
    '',
    ...conflicts.map((e) => `- ${code(signature(e))} — ${cell([e.description, ...(e.notes ?? [])].find((t) => t.includes('409')))}`),
  );

  return out.join('\n');
}

/**
 * Replaces one marked region and leaves every byte outside it alone, so authored prose and
 * generated fact can live in one file without the generator owning the file.
 */
function spliceRegion(source, id, body, file) {
  const open = `<!-- generated:${id} -->`;
  const close = `<!-- /generated:${id} -->`;
  const start = source.indexOf(open);
  const end = source.indexOf(close);
  if (start === -1 || end === -1 || end < start) {
    throw new Error(`${file}: missing region markers ${open} … ${close}`);
  }
  const before = source.slice(0, start + open.length);
  const after = source.slice(end);
  return `${before}\n\n${body}\n\n${after}`;
}

// ─────────────────────────── the files this skill ships ───────────────────────────

/**
 * Every file the skill ships, with a heading that identifies it, so `--check` fails if one is
 * deleted or stubbed. Must agree with `package.json` `files`.
 */
const SHIPPED = [
  // The skill's own front matter is what makes it loadable at all, so it is part of the check.
  { path: 'SKILL.md', opensWith: '---\nname: looptake', mustContain: '# Looptake', minBytes: 4000 },
  { path: 'reference/api.md', opensWith: '# Looptake REST API v1', minBytes: 20_000 },
  { path: 'reference/errors.md', opensWith: '# ', minBytes: 4000 },
  { path: 'reference/webhooks.md', opensWith: '# ', minBytes: 2000 },
  { path: 'reference/workflows.md', opensWith: '# ', minBytes: 6000 },
  { path: 'reference/scripts.md', opensWith: '# ', minBytes: 2000 },
];

/**
 * Endpoint paths as they appear in prose: `$BASE/posts/{id}` in a curl, `` `GET /posts/{id}` ``
 * inline. The signature form needs backticks, so request examples in `webhooks.md` (the
 * customer's own paths) are not matched.
 */
const PATH_IN_PROSE = /(?:\$BASE|\bhttps?:\/\/[^\s"']*\/api\/v1)(\/[A-Za-z0-9{}\-_/]*)/g;
const SIGNATURE_IN_PROSE = /`(GET|POST|PATCH|DELETE)\s+(\/[A-Za-z0-9{}\-_/*]*)`/g;

/**
 * Every endpoint path a shipped file names must exist in the registry. Does not check that
 * examples are correct.
 */
/** Whether `path` is `endpoint`'s path with each closed-set parameter filled by one of its values. */
function fillsClosedParams(endpoint, path) {
  const want = endpoint.path.replace(/\/+$/, '').split('/');
  const got = path.split('/');
  if (want.length !== got.length) return false;
  return want.every((segment, index) => {
    const name = /^\{([^}]+)\}$/.exec(segment)?.[1];
    if (!name) return segment === got[index];
    const values = endpoint.pathParams?.find((param) => param.name === name)?.values;
    return got[index] === '{}' || (values ?? []).includes(got[index]);
  });
}

function validateReferencedPaths(files) {
  const known = new Set(ENDPOINTS.map((e) => e.path));
  // `{id}` and `{contentId}` are the same shape to a reader; compare on the shape.
  const shapeOf = (path) => path.replace(/\{[^}]+\}/g, '{}').replace(/\/+$/, '');
  const knownShapes = new Set([...known].map(shapeOf));
  // A path with a value in place of each parameter: `/elements/starters/loopy`, `/versions/1`.
  const templates = [...known].map((path) => new RegExp(`^${path.replace(/\{[^}]+\}/g, '[^/]+')}$`));
  const problems = [];

  for (const [relPath, source] of files) {
    const seen = new Set();
    for (const [, path] of source.matchAll(PATH_IN_PROSE)) seen.add(path);
    for (const [, , path] of source.matchAll(SIGNATURE_IN_PROSE)) seen.add(path);

    for (const path of seen) {
      // `/content/*` is how the studio group is written when it is meant as a group.
      if (path.includes('*')) continue;
      const shape = shapeOf(path);
      if (shape === '' || knownShapes.has(shape)) continue;
      // A path with a real id substituted in — `/posts/973821cf-…`, `/apps/melt` — reduces to a
      // known shape. App and effect ids are words, not uuids.
      const generalised = shapeOf(
        path
          .replace(/\/[0-9a-f]{8}-[0-9a-f-]+/gi, '/{}')
          .replace(/\/\d{4}-\d{2}(?=\/|$)/g, '/{}')
          .replace(/^\/apps\/[a-z0-9-]+(?=\/|$)/, '/apps/{}'),
      );
      if (knownShapes.has(generalised)) continue;
      if (templates.some((template) => template.test(path.replace(/\/+$/, '')))) continue;
      // A path parameter with a closed set of values (`/stages/{stage}/run`) is written with one
      // of them filled in.
      if (ENDPOINTS.some((e) => fillsClosedParams(e, generalised))) continue;
      problems.push(`${relPath}: names ${path}, which is not an endpoint in the registry`);
    }
  }
  return problems;
}

// ─────────────────────────────── write ───────────────────────────────

const results = [];

async function emit(relPath, next) {
  const path = join(SKILL_DIR, relPath);
  const current = existsSync(path) ? await readFile(path, 'utf8') : null;
  if (current === next) {
    results.push(`  unchanged  ${relPath}`);
    return true;
  }
  if (CHECK_ONLY) {
    results.push(`  STALE      ${relPath}`);
    return false;
  }
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, next, 'utf8');
  results.push(`  written    ${relPath}`);
  return true;
}

let ok = true;

// Validate the polling statuses against the registry before writing them.
const pollProblems = validatePolls();
for (const problem of pollProblems) results.push(`  INVALID    ${problem}`);
if (pollProblems.length) ok = false;

ok = (await emit('reference/api.md', buildApiMd())) && ok;

for (const [relPath, id, body] of [
  ['SKILL.md', 'endpoint-index', buildSkillIndex()],
  ['SKILL.md', 'polling', buildPollingRegion()],
  ['reference/errors.md', 'error-facts', buildErrorRegion()],
]) {
  const path = join(SKILL_DIR, relPath);
  if (!existsSync(path)) {
    results.push(`  MISSING    ${relPath}`);
    ok = false;
    continue;
  }
  const source = await readFile(path, 'utf8');
  ok = (await emit(relPath, spliceRegion(source, id, body, relPath))) && ok;
}

// Every shipped file is present, is the file it claims to be, and is not a stub.
/** @type {[string, string][]} */
const shippedSources = [];
for (const { path: relPath, opensWith, mustContain, minBytes } of SHIPPED) {
  const path = join(SKILL_DIR, relPath);
  if (!existsSync(path)) {
    results.push(`  MISSING    ${relPath} — the skill ships this file and it is not here`);
    ok = false;
    continue;
  }
  const source = await readFile(path, 'utf8');
  shippedSources.push([relPath, source]);
  if (!source.startsWith(opensWith)) {
    results.push(`  INVALID    ${relPath} — does not open with ${JSON.stringify(opensWith)}`);
    ok = false;
  }
  if (mustContain && !source.includes(mustContain)) {
    results.push(`  INVALID    ${relPath} — does not contain ${JSON.stringify(mustContain)}`);
    ok = false;
  }
  if (Buffer.byteLength(source, 'utf8') < minBytes) {
    results.push(`  INVALID    ${relPath} — ${Buffer.byteLength(source, 'utf8')} bytes, expected at least ${minBytes}`);
    ok = false;
  }
}

const pathProblems = validateReferencedPaths(shippedSources);
for (const problem of pathProblems) results.push(`  INVALID    ${problem}`);
if (pathProblems.length) ok = false;

console.log(`${CHECK_ONLY ? 'Checking' : 'Generating'} from ${REGISTRY_LABEL}`);
console.log(results.join('\n'));

if (!ok) {
  console.error('\nStale. Run: node ' + SELF_LABEL);
  process.exit(1);
}
