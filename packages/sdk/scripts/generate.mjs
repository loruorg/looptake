#!/usr/bin/env node
/**
 * Regenerates `src/endpoints.gen.js` (the endpoint table the client runs on) and
 * `src/endpoints.gen.d.ts` (the request and response types) from the API registry at
 * `apps/web/src/data/api-spec.ts`.
 *
 *     node packages/sdk/scripts/generate.mjs
 *     node packages/sdk/scripts/generate.mjs --check   # exit 1 if stale
 *
 * Needs Node 22.18+ (type stripping). The SDK itself runs on Node 20. Sources are staged in a
 * temp directory because Node does not resolve extensionless ESM imports.
 */
import { existsSync } from 'node:fs';
import { mkdtemp, mkdir, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const CHECK_ONLY = process.argv.includes('--check');

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = resolve(HERE, '..');
const ROOT = resolve(PKG, '../..');
const WEB_SRC = join(ROOT, 'apps/web/src');
const OUT_JS = join(PKG, 'src', 'endpoints.gen.js');
const OUT_DTS = join(PKG, 'src', 'endpoints.gen.d.ts');

/**
 * Files staged, relative to `apps/web/src`: the registry and what it imports. The same list as
 * `packages/cli/scripts/generate-api-spec.mjs`; a new import must be added to both.
 */
const SOURCES = ['lib/site.ts', 'data/formats.ts', 'data/languages.ts', 'data/importLimits.ts', 'data/api-spec.ts'];

const RELATIVE_IMPORT = /(\bfrom\s+['"])(\.\.?\/[^'"]*?)(['"])/g;

const addExtension = (source) =>
  source.replace(RELATIVE_IMPORT, (whole, head, spec, tail) =>
    /\.[cm]?[jt]s$/.test(spec) ? whole : `${head}${spec}.ts${tail}`,
  );

async function loadRegistry() {
  const stage = await mkdtemp(join(tmpdir(), 'looptake-sdk-'));
  try {
    for (const rel of SOURCES) {
      const target = join(stage, rel);
      await mkdir(dirname(target), { recursive: true });
      await writeFile(target, addExtension(await readFile(join(WEB_SRC, rel), 'utf8')), 'utf8');
    }
    const registry = await import(pathToFileURL(join(stage, 'data/api-spec.ts')).href);
    const site = await import(pathToFileURL(join(stage, 'lib/site.ts')).href);
    return { ...registry, API_BASE: site.API_BASE };
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

// ─────────────────────────────── method names ───────────────────────────────

const camel = (segment) => segment.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
const pascal = (parts) => parts.map((p) => p[0].toUpperCase() + p.slice(1)).join('');

/** Names the path rules below get wrong: reads of one thing without a trailing id. */
const OVERRIDES = {
  'get-me': ['me', 'get'],
  'get-calendar': ['calendar', 'get'],
  'get-analytics-overview': ['analytics', 'overview'],
  'get-analytics-export': ['analytics', 'export'],
  'get-workspace-brand-kit': ['workspaces', 'brandKit', 'get'],
  'get-content-download': ['content', 'download'],
  'post-production-takes': ['productions', 'retake'],
  'post-production-take-pick': ['productions', 'pick'],
};

/**
 * The method path for each endpoint, from its URL. The static segments are the namespace. GET is
 * `get` with a trailing id and `list` without; PATCH is `update`; DELETE is `delete`. A POST to a
 * collection is `create`; any other POST is an action named by its last segment
 * (`/workspaces/{id}/archive` is `workspaces.archive`). Names are public API: once published, an
 * endpoint keeps its name, so an override is the fix when a new path would rename an old one.
 */
function methodNames(endpoints) {
  const statics = (e) => e.path.split('/').filter((s) => s && !s.startsWith('{')).map(camel);
  const collections = new Set(endpoints.filter((e) => e.method !== 'POST').map((e) => statics(e).join('.')));
  const names = new Map();
  for (const e of endpoints) {
    const s = statics(e);
    const trailingId = e.path.endsWith('}');
    let name;
    if (OVERRIDES[e.id]) name = OVERRIDES[e.id];
    else if (e.method === 'GET') name = [...s, trailingId ? 'get' : 'list'];
    else if (e.method === 'PATCH') name = [...s, 'update'];
    else if (e.method === 'DELETE') name = [...s, 'delete'];
    else if (s.length === 1 || trailingId || collections.has(s.join('.'))) name = [...s, 'create'];
    else name = s;
    names.set(e.id, name.join('.'));
  }
  const all = [...names.values()];
  for (const name of all) {
    if (all.filter((n) => n === name).length > 1) throw new Error(`two endpoints are named ${name}`);
    const asNamespace = all.find((n) => n.startsWith(`${name}.`));
    if (asNamespace) throw new Error(`${name} is a method and the namespace of ${asNamespace}`);
  }
  return names;
}

// ─────────────────────────────── types ───────────────────────────────

const IDENT = /^[A-Za-z_$][\w$]*$/;
const key = (k) => (IDENT.test(k) ? k : JSON.stringify(k));
const pad = (depth) => '  '.repeat(depth);

/** JSDoc for one line or a paragraph. Backticks stay; `*\/` cannot appear in registry prose. */
function doc(text, depth) {
  const lines = text.split('\n');
  if (lines.length === 1) return `${pad(depth)}/** ${text} */\n`;
  return `${pad(depth)}/**\n${lines.map((l) => `${pad(depth)} *${l ? ` ${l}` : ''}`).join('\n')}\n${pad(depth)} */\n`;
}

/** Value sets with a name of their own, so 44 language tags are written once. */
function namedUnions(registry) {
  return [
    { name: 'LanguageTag', values: registry.LANGUAGES.map((l) => l.tag) },
    { name: 'FormatId', values: registry.FORMAT_IDS },
    { name: 'PlatformId', values: [...registry.PLATFORM_IDS] },
  ];
}

const sameSet = (a, b) => a.length === b.length && a.every((v) => b.includes(v));

function fieldType(field, unions) {
  const scalar = (t) => (t === 'integer' || t === 'number' ? 'number' : t === 'object' ? 'Record<string, unknown>' : t);
  if (field.values?.length) {
    const named = unions.find((u) => sameSet(u.values, field.values));
    const union = named ? named.name : field.values.map((v) => JSON.stringify(v)).join(' | ');
    return field.type === 'array' ? (named || field.values.length === 1 ? `${union}[]` : `(${union})[]`) : union;
  }
  if (field.type === 'array') return `${scalar(field.items ?? 'string')}[]`;
  return scalar(field.type);
}

function fieldDoc(field) {
  const facts = [field.description];
  if (field.default !== undefined) facts.push(`Default: \`${JSON.stringify(field.default)}\`.`);
  if (field.min !== undefined && field.max !== undefined) facts.push(`From ${field.min} to ${field.max}.`);
  else if (field.min !== undefined) facts.push(`At least ${field.min}.`);
  else if (field.max !== undefined) facts.push(`At most ${field.max}.`);
  return facts.join(' ');
}

/**
 * The TypeScript type of every sample at one position of an example response. A key present in
 * some samples only is optional; a key that is `null` in one sample and a string in another is
 * `string | null`. An object whose keys are not identifiers (`"480p"`, `"es-ES"`) is a map.
 */
function infer(samples, depth) {
  const kinds = new Set();
  const arrays = [];
  const objects = [];
  for (const value of samples) {
    if (value === null) kinds.add('null');
    else if (Array.isArray(value)) arrays.push(value);
    else if (typeof value === 'object') objects.push(value);
    else kinds.add(typeof value);
  }
  const parts = [];
  for (const k of ['string', 'number', 'boolean']) if (kinds.has(k)) parts.push(k);
  if (arrays.length) {
    const items = arrays.flat();
    const item = items.length ? infer(items, depth) : 'unknown';
    parts.push(/^[\w<>, ]+$/.test(item) ? `${item}[]` : `Array<${item}>`);
  }
  if (objects.length) parts.push(inferObject(objects, depth));
  if (parts.length === 0) return 'unknown';
  if (kinds.has('null')) parts.push('null');
  return parts.join(' | ');
}

function inferObject(objects, depth) {
  const keys = [...new Set(objects.flatMap((o) => Object.keys(o)))];
  if (keys.length === 0) return 'Record<string, unknown>';
  if (!keys.every((k) => IDENT.test(k))) {
    return `Record<string, ${infer(objects.flatMap((o) => Object.values(o)), depth)}>`;
  }
  const lines = keys.map((k) => {
    const present = objects.filter((o) => Object.hasOwn(o, k));
    const optional = present.length < objects.length ? '?' : '';
    return `${pad(depth + 1)}${key(k)}${optional}: ${infer(present.map((o) => o[k]), depth + 1)};`;
  });
  return `{\n${lines.join('\n')}\n${pad(depth)}}`;
}

/**
 * Views that several endpoints return. Their type is inferred from every example at once, so a
 * field that is `null` while queued and a number once billed is `number | null`. `many` endpoints
 * return a list of the view.
 */
const SHARED = {
  LabRun: {
    about: 'A lab run and its items, as every Lab endpoint returns it.',
    one: ['post-lab-runs', 'get-lab-run', 'post-lab-item-finish'],
    many: ['get-lab-runs'],
  },
  Element: {
    about: 'An element at one version: a character, location, prop, product, outfit, voice or style a prompt calls with @handle.',
    one: ['get-element', 'post-elements', 'patch-element', 'post-element-images', 'post-elements-starter', 'post-elements-from-prompt'],
    many: ['get-elements'],
  },
};

function sharedTypes(registry) {
  const byId = new Map(registry.ENDPOINTS.map((e) => [e.id, e]));
  const types = [];
  for (const [name, { about, one, many }] of Object.entries(SHARED)) {
    const data = (id) => {
      const found = byId.get(id);
      if (!found) throw new Error(`SHARED.${name}: unknown endpoint ${id}`);
      return found.example.response.data;
    };
    const samples = [...one.map(data), ...many.flatMap(data)];
    types.push({ name, about, type: infer(samples, 0), one: new Set(one), many: new Set(many) });
  }
  return types;
}

// ─────────────────────────────── render ───────────────────────────────

const HEADER = `// @generated by packages/sdk/scripts/generate.mjs from apps/web/src/data/api-spec.ts.
// Do not edit by hand. To regenerate after the API changes:
//
//     node packages/sdk/scripts/generate.mjs
`;

function plan(registry) {
  const names = methodNames(registry.ENDPOINTS);
  return registry.ENDPOINTS.map((e) => {
    const name = names.get(e.id);
    const fields = [...(e.query ?? []), ...(e.body ?? [])];
    return {
      e,
      name,
      typeName: pascal(name.split('.')),
      pathParams: (e.pathParams ?? []).map((f) => f.name),
      fields,
      text: Boolean(e.produces && e.produces !== 'application/json'),
    };
  });
}

function renderJs(registry, endpoints) {
  const table = Object.fromEntries(
    endpoints.map(({ e, name, pathParams, text }) => [
      name,
      {
        id: e.id,
        method: e.method,
        path: e.path,
        pathParams,
        query: (e.query ?? []).map((f) => f.name),
        body: e.body?.length ? e.body.map((f) => f.name) : null,
        idempotent: e.idempotent,
        paginated: e.paginated,
        text,
      },
    ]),
  );
  return `${HEADER}
/** The default base URL. */
export const API_BASE = ${JSON.stringify(registry.API_BASE)};

/** Every \`error.type\` the API sends. */
export const ERROR_TYPES = ${JSON.stringify(registry.ERROR_TYPES.map((t) => t.type))};

/** The HTTP status of each error type. */
export const ERROR_STATUS = ${JSON.stringify(Object.fromEntries(registry.ERROR_TYPES.map((t) => [t.type, t.status])))};

/**
 * One entry per endpoint, keyed by method path. \`query\` names the fields sent in the query
 * string; every other field goes in the JSON body, which \`body: null\` endpoints do not take.
 */
export const ENDPOINTS = ${JSON.stringify(table, null, 2)};
`;
}

function renderDts(registry, endpoints) {
  const unions = namedUnions(registry);
  let out = `${HEADER}
import type { Page, RequestOptions } from './index.js';

/** The default base URL. */
export declare const API_BASE: string;

/** Every \`error.type\` the API sends. */
export type ApiErrorType = ${registry.ERROR_TYPES.map((t) => JSON.stringify(t.type)).join(' | ')};

export declare const ERROR_TYPES: readonly ApiErrorType[];
export declare const ERROR_STATUS: Readonly<Record<ApiErrorType, number>>;

export interface EndpointSpec {
  readonly id: string;
  readonly method: 'GET' | 'POST' | 'PATCH' | 'DELETE';
  readonly path: string;
  readonly pathParams: readonly string[];
  readonly query: readonly string[];
  readonly body: readonly string[] | null;
  readonly idempotent: boolean;
  readonly paginated: boolean;
  readonly text: boolean;
}

export declare const ENDPOINTS: Readonly<Record<string, EndpointSpec>>;

`;
  for (const u of unions) out += `export type ${u.name} = ${u.values.map((v) => JSON.stringify(v)).join(' | ')};\n\n`;
  const shared = sharedTypes(registry);
  for (const t of shared) out += `${doc(t.about, 0)}export type ${t.name} = ${t.type};\n\n`;

  for (const { e, typeName, fields, text } of endpoints) {
    out += `// ${e.method} ${e.path}\n\n`;
    if (fields.length) {
      out += doc(`Parameters of \`${e.method} ${e.path}\`.`, 0);
      out += `export interface ${typeName}Params {\n`;
      for (const f of fields) {
        out += doc(fieldDoc(f), 1);
        out += `  ${key(f.name)}${f.required ? '' : '?'}: ${fieldType(f, unions)};\n`;
      }
      out += '}\n\n';
    }
    const response = e.example.response;
    const view = shared.find((t) => t.one.has(e.id) || t.many.has(e.id));
    const data = text
      ? 'string'
      : view
        ? `${view.name}${view.many.has(e.id) ? '[]' : ''}`
        : response
          ? infer([response.data], 0)
          : 'unknown';
    out += doc(
      text
        ? `The \`${e.produces}\` body of \`${e.method} ${e.path}\`.`
        : `The \`data\` of \`${e.method} ${e.path}\`, typed from the reference example.`,
      0,
    );
    out += `export type ${typeName}Response = ${e.paginated ? `Page<${data}>` : data};\n\n`;
  }

  out += doc('Every endpoint, grouped as the client exposes them.', 0);
  out += `export interface LooptakeResources ${renderTree(endpoints)}\n`;
  return out;
}

function renderTree(endpoints) {
  const root = {};
  for (const ep of endpoints) {
    const parts = ep.name.split('.');
    let node = root;
    for (const p of parts.slice(0, -1)) node = node[p] ??= {};
    node[parts.at(-1)] = ep;
  }
  const render = (node, depth) => {
    const lines = Object.entries(node).map(([k, v]) => {
      if (!v.e) return `${pad(depth + 1)}readonly ${k}: ${render(v, depth + 1)};`;
      const { e, typeName, pathParams, fields } = v;
      const facts = [e.summary, `\`${e.method} ${e.path}\`.`];
      if (e.status === 202) facts.push('Returns 202: the work runs after the call.');
      if (e.idempotent) facts.push('Sends an `Idempotency-Key`.');
      const args = pathParams.map((p) => `${p}: string`);
      if (fields.length) args.push(`params${fields.some((f) => f.required) ? '' : '?'}: ${typeName}Params`);
      args.push('options?: RequestOptions');
      return `${doc(facts.join(' '), depth + 1)}${pad(depth + 1)}${k}(${args.join(', ')}): Promise<${typeName}Response>;`;
    });
    return `{\n${lines.join('\n')}\n${pad(depth)}}`;
  };
  return render(root, 0);
}

// ─────────────────────────────── main ───────────────────────────────

async function main() {
  const registry = await loadRegistry();
  const endpoints = plan(registry);
  const outputs = [
    [OUT_JS, renderJs(registry, endpoints)],
    [OUT_DTS, renderDts(registry, endpoints)],
  ];
  let stale = false;
  for (const [path, next] of outputs) {
    const current = existsSync(path) ? await readFile(path, 'utf8') : null;
    const rel = path.slice(ROOT.length + 1);
    if (current === next) {
      process.stderr.write(`unchanged ${rel}\n`);
    } else if (CHECK_ONLY) {
      process.stderr.write(`STALE ${rel}\n`);
      stale = true;
    } else {
      await writeFile(path, next, 'utf8');
      process.stderr.write(`wrote ${rel}\n`);
    }
  }
  process.stderr.write(`  ${endpoints.length} endpoints\n`);
  if (stale) {
    process.stderr.write('  regenerate: node packages/sdk/scripts/generate.mjs\n');
    process.exitCode = 1;
  }
}

await main();
