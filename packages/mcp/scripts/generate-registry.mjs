#!/usr/bin/env node
/**
 * Regenerates `src/registry.gen.mjs` from the API registry at `apps/web/src/data/api-spec.ts`.
 *
 * This package has no dependencies or build step, so the registry is copied as plain ESM. Node
 * strips the TypeScript types (22.18+); the source tree is staged in a temp directory with `.ts`
 * extensions added to relative imports.
 *
 *   node scripts/generate-registry.mjs           # rewrite src/registry.gen.mjs
 *   node scripts/generate-registry.mjs --check   # exit 1 if the committed copy is stale
 */
import { createHash } from 'node:crypto';
import { mkdtemp, mkdir, copyFile, readdir, readFile, writeFile, rm } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const PACKAGE_ROOT = resolve(HERE, '..');
const REPO_ROOT = resolve(PACKAGE_ROOT, '..', '..');
const WEB_SRC = join(REPO_ROOT, 'apps', 'web', 'src');
const ENTRY = join(WEB_SRC, 'data', 'api-spec.ts');
const SITE = join(WEB_SRC, 'lib', 'site.ts');
const OUTPUT = join(PACKAGE_ROOT, 'src', 'registry.gen.mjs');
const JSON_OUTPUT = join(PACKAGE_ROOT, 'src', 'registry.json');

/**
 * The endpoint fields carried across, in order. Everything is kept, `example` included, so the
 * output is a faithful projection.
 */
const ENDPOINT_KEYS = [
  'id',
  'resource',
  'method',
  'path',
  'summary',
  'description',
  'scope',
  'status',
  'rateLimit',
  'usage',
  'idempotent',
  'paginated',
  'produces',
  'pathParams',
  'query',
  'body',
  'example',
  'notes',
];

/** Relative import specifiers, as they appear in the TypeScript source. */
const RELATIVE_IMPORT = /(\bfrom\s+|\bimport\s*\(\s*)(['"])(\.{1,2}\/[^'"]+)\2/g;

/**
 * Copies `entry` and everything it imports relatively into `destRoot`, adding `.ts` extensions.
 * The crawl is transitive.
 */
async function stageSources(entry, destRoot, seen = new Set()) {
  const abs = resolve(entry);
  if (seen.has(abs)) return;
  seen.add(abs);

  const source = await readFile(abs, 'utf8');
  const rewritten = source.replace(RELATIVE_IMPORT, (match, head, quote, spec) => {
    const target = resolve(dirname(abs), spec);
    // Only add the extension where a `.ts` file really exists: `./x.json` and `./x.mjs` are
    // already resolvable and rewriting them would break them.
    if (!spec.endsWith('.ts') && existsSync(`${target}.ts`)) {
      return `${head}${quote}${spec}.ts${quote}`;
    }
    return match;
  });

  const rel = relative(WEB_SRC, abs);
  const dest = join(destRoot, rel);
  await mkdir(dirname(dest), { recursive: true });
  await writeFile(dest, rewritten, 'utf8');

  for (const [, , , spec] of source.matchAll(RELATIVE_IMPORT)) {
    const target = resolve(dirname(abs), spec);
    const candidate = target.endsWith('.ts') ? target : `${target}.ts`;
    if (existsSync(candidate)) await stageSources(candidate, destRoot, seen);
  }
}

/**
 * The registry module's values, types stripped by Node. `lib/site.ts` is loaded too, for the API
 * base.
 */
async function loadRegistry() {
  const stage = await mkdtemp(join(tmpdir(), 'looptake-registry-'));
  try {
    await stageSources(ENTRY, stage);
    const staged = (file) => pathToFileURL(join(stage, relative(WEB_SRC, file))).href;
    const spec = await import(staged(ENTRY));
    const site = await import(staged(SITE));
    return { spec, site };
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

/** `export const NAME = <json>;` with a doc comment above it. */
function block(doc, name, value) {
  return `${doc}\nexport const ${name} = ${JSON.stringify(value, null, 2)};\n`;
}

/** Keeps only the listed keys, in the listed order, and drops the ones that are undefined. */
function project(object, keys) {
  const out = {};
  for (const key of keys) if (object[key] !== undefined) out[key] = object[key];
  return out;
}

async function render() {
  const { spec: registry, site } = await loadRegistry();
  const sourceText = await readFile(ENTRY, 'utf8');
  const sha = createHash('sha256').update(sourceText).digest('hex');

  const parts = [
    `/**
 * GENERATED FILE — DO NOT EDIT.
 *
 * Source:      apps/web/src/data/api-spec.ts (sha256 ${sha.slice(0, 16)}…)
 * Regenerate:  node scripts/generate-registry.mjs
 * Verify:      node scripts/generate-registry.mjs --check
 *
 * A plain-ESM projection of the REST v1 registry, since this package has no dependencies, build
 * step or TypeScript toolchain. If it disagrees with the source, regenerate it.
 */
`,
    block(
      '/** The sha256 of the registry this file was generated from, so `--check` can be exact. */',
      'SOURCE_SHA256',
      sha,
    ),
    block(
      '/** Base URL of the public REST API. Overridable at runtime by LOOPTAKE_API_BASE. */',
      'API_BASE',
      site.API_BASE,
    ),
    block(
      '/** The live key prefix. Test keys carry `lt_test_` and reach no platform. */',
      'API_KEY_PREFIX',
      site.API_KEY_PREFIX,
    ),
    block(
      '/** The `platform` of every account and target, and the one `selectedAccounts` key. */',
      'PLATFORM_IDS',
      [...registry.PLATFORM_IDS],
    ),
    block('/** Every format id the API accepts. */', 'FORMAT_IDS', [...registry.FORMAT_IDS]),
    block(
      '/** The scopes a key can carry, and what each one grants. */',
      'SCOPES',
      registry.SCOPES.map((s) => ({ ...s })),
    ),
    block(
      `/**
 * The ten error types, their statuses, and what a client should do about each.
 *
 * The MCP server preserves \`type\` verbatim in every tool error, so an agent branches on the
 * same string the HTTP client would.
 */`,
      'ERROR_TYPES',
      registry.ERROR_TYPES.map((e) => ({ ...e })),
    ),
    block(
      '/** Four sliding-window groups, counted per key. Every window is 300 seconds. */',
      'RATE_LIMIT_GROUPS',
      registry.RATE_LIMIT_GROUPS,
    ),
    block(
      '/** The three headers every response carries, and the fourth only a 429 carries. */',
      'RATE_LIMIT_HEADERS',
      registry.RATE_LIMIT_HEADERS.map((h) => ({ ...h })),
    ),
    block(
      '/** The reading order of the reference: identity first, then the loop, then the extras. */',
      'RESOURCES',
      registry.RESOURCES.map((r) => ({ ...r })),
    ),
    block(
      `/**
 * Every endpoint of REST v1, with typed parameters and one example each.
 *
 * \`pathParams\`, \`query\` and \`body\` are arrays of fields: { name, type, required, description,
 * items?, values?, format?, default?, min?, max? }. The JSON Schema for every tool is built from
 * exactly these, which is why an enum added upstream reaches an agent the moment this file is
 * regenerated.
 */`,
      'ENDPOINTS',
      registry.ENDPOINTS.map((e) => project(e, ENDPOINT_KEYS)),
    ),
    block(
      `/**
 * The tool table: the name an agent sees, the endpoints behind it, and the guard it carries.
 *
 * Kept in the registry so the docs, the skill and the server name the same tools and agree on
 * \`confirm\`. A tool here without an entry in \`src/tools.mjs\`, or the reverse, fails the build.
 */`,
      'MCP_TOOLS',
      registry.MCP_TOOLS.map((t) => ({ ...t, endpoints: [...t.endpoints] })),
    ),
    block(
      `/**
 * Every published operation with no tool, and why. \`test/mcp.test.mjs\` checks it against the
 * endpoints no tool names, exactly and in both directions.
 */`,
      'MCP_UNTOOLED',
      registry.MCP_UNTOOLED.map((row) => ({ ...row })),
    ),
  ];

  return parts.join('\n');
}

/**
 * `src/registry.json` for the hosted server, built from the tool objects.
 *
 * The package sources are copied to a temp dir beside the fresh `registry.gen.mjs`, so `--check`
 * compares against what the new data would build, not against the stale copy.
 */
async function renderJson(generated) {
  const stage = await mkdtemp(join(tmpdir(), 'looptake-mcp-src-'));
  try {
    const src = join(PACKAGE_ROOT, 'src');
    for (const name of await readdir(src)) {
      if (name.endsWith('.mjs')) await copyFile(join(src, name), join(stage, name));
    }
    await writeFile(join(stage, 'registry.gen.mjs'), generated, 'utf8');
    const { hostedRegistry } = await import(pathToFileURL(join(stage, 'hosted.mjs')).href);
    return `${JSON.stringify(hostedRegistry(), null, 2)}\n`;
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

const wanted = await render();
const wantedJson = await renderJson(wanted);
const checkOnly = process.argv.includes('--check');

for (const [file, content] of [
  [OUTPUT, wanted],
  [JSON_OUTPUT, wantedJson],
]) {
  const name = relative(PACKAGE_ROOT, file);
  const current = existsSync(file) ? await readFile(file, 'utf8') : null;
  if (checkOnly) {
    if (current === content) {
      process.stderr.write(`${name} is up to date\n`);
    } else {
      process.stderr.write(`${name} is STALE. Run: node scripts/generate-registry.mjs\n`);
      process.exitCode = 1;
    }
  } else if (current === content) {
    process.stderr.write(`${name} unchanged\n`);
  } else {
    await mkdir(dirname(file), { recursive: true });
    await writeFile(file, content, 'utf8');
    process.stderr.write(`wrote ${relative(REPO_ROOT, file)}\n`);
  }
}
