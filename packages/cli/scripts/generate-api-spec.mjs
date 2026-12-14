#!/usr/bin/env node
/**
 * Regenerates `src/api-spec.gen.mjs` from the API registry at `apps/web/src/data/api-spec.ts`.
 * The CLI has no build step or dependencies, so the registry is copied as plain data.
 *
 *     node packages/cli/scripts/generate-api-spec.mjs
 *     node packages/cli/scripts/generate-api-spec.mjs --check   # exit 1 if stale
 *
 * Needs Node 22.18+ (type stripping). Sources are staged in a temp directory because Node does
 * not resolve extensionless ESM imports.
 */
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { mkdtemp, mkdir, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const CHECK_ONLY = process.argv.includes('--check');

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = resolve(HERE, '..');
const WEB_SRC = resolve(PKG, '../../apps/web/src');
const OUT = join(PKG, 'src', 'api-spec.gen.mjs');

/**
 * Files staged, relative to `apps/web/src`. Not transitive: a new module that `api-spec.ts`
 * imports must be added here, or the generator fails with `ERR_MODULE_NOT_FOUND`.
 */
const SOURCES = ['lib/site.ts', 'data/formats.ts', 'data/languages.ts', 'data/importLimits.ts', 'data/api-spec.ts'];

/** The entry point of the graph, and the module whose exports are serialised. */
const ENTRY = 'data/api-spec.ts';

/** Extensionless relative imports, which Node's ESM resolver will not guess at. */
const RELATIVE_IMPORT = /(\bfrom\s+['"])(\.\.?\/[^'"]*?)(['"])/g;

const addExtension = (source) =>
  source.replace(RELATIVE_IMPORT, (whole, head, spec, tail) =>
    /\.[cm]?[jt]s$/.test(spec) ? whole : `${head}${spec}.ts${tail}`,
  );

async function main() {
  const originals = new Map();
  for (const rel of SOURCES) originals.set(rel, await readFile(join(WEB_SRC, rel), 'utf8'));

  // A digest over the source bytes, so a drift test can recompute it.
  const digest = createHash('sha256');
  for (const rel of SOURCES) digest.update(`${rel}\0${originals.get(rel)}\0`);
  const sourceDigest = digest.digest('hex');

  const stage = await mkdtemp(join(tmpdir(), 'looptake-spec-'));
  try {
    for (const [rel, source] of originals) {
      const target = join(stage, rel);
      await mkdir(dirname(target), { recursive: true });
      await writeFile(target, addExtension(source), 'utf8');
    }

    const mod = await import(pathToFileURL(join(stage, ENTRY)).href);
    // `API_BASE` is consumed by the registry but not re-exported by it, so it is read from the
    // module that owns it. The CLI needs it as its default base URL.
    const site = await import(pathToFileURL(join(stage, 'lib/site.ts')).href);
    const next = render({ ...mod, API_BASE: site.API_BASE }, sourceDigest);
    const current = existsSync(OUT) ? await readFile(OUT, 'utf8') : null;
    const summary =
      `  ${mod.ENDPOINTS.length} endpoints, ${mod.SCOPES.length} scopes, ` +
      `${mod.ERROR_TYPES.length} error types\n  source sha256 ${sourceDigest}\n`;

    if (current === next) {
      process.stderr.write(`unchanged ${OUT}\n${summary}`);
      return;
    }

    if (CHECK_ONLY) {
      // Say which half moved. A digest-only difference means the registry changed in a way that
      // does not alter the serialised data — a comment, a helper — and the copy is still correct
      // in substance while its own freshness marker lies about it. Both are stale; only one is
      // alarming, and a check that cannot tell them apart gets ignored.
      const dataMoved = strip(current ?? '') !== strip(next);
      process.stderr.write(
        `STALE ${OUT}\n${summary}` +
          `  ${dataMoved ? 'the copied registry data differs from the sources' : 'the data matches; only SOURCE_DIGEST is stale'}\n` +
          `  regenerate: node ${relativeSelf()}\n`,
      );
      process.exitCode = 1;
      return;
    }

    await writeFile(OUT, next, 'utf8');
    process.stderr.write(`wrote ${OUT}\n${summary}`);
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

/** Everything but the digest, so "the data is fine" and "the marker is stale" are distinguishable. */
const strip = (source) => source.replace(/[0-9a-f]{64}/g, '<digest>');

const relativeSelf = () => fileURLToPath(import.meta.url).replace(`${resolve(PKG, '../..')}/`, '');

const constant = (name, value) => `export const ${name} = ${JSON.stringify(value, null, 2)};\n`;

function render(mod, sourceDigest) {
  return `${HEADER(sourceDigest)}
${constant('API_BASE', mod.API_BASE)}
${constant('PLATFORM_IDS', mod.PLATFORM_IDS)}
${constant('FORMAT_IDS', mod.FORMAT_IDS)}
${constant('SCOPES', mod.SCOPES)}
${constant('ERROR_TYPES', mod.ERROR_TYPES)}
${constant('RATE_LIMIT_GROUPS', mod.RATE_LIMIT_GROUPS)}
${constant('RATE_LIMIT_HEADERS', mod.RATE_LIMIT_HEADERS)}
${constant('LANGUAGES', mod.LANGUAGES)}
${constant('RESOURCES', mod.RESOURCES)}
${constant('ENDPOINTS', mod.ENDPOINTS)}
${HELPERS}`;
}

const HEADER = (sourceDigest) => `// @generated by packages/cli/scripts/generate-api-spec.mjs — do not edit by hand.
//
// Source of truth: apps/web/src/data/api-spec.ts (plus data/formats.ts and lib/site.ts, for
// FORMAT_IDS and API_BASE), copied here as plain data because this CLI has no build step.
//
// To regenerate after the API changes:
//
//     node packages/cli/scripts/generate-api-spec.mjs
//
// Source sha256: ${sourceDigest}
// The helpers at the bottom are the registry's own functions with types erased.

/** sha256 over the TypeScript sources this file was generated from. */
export const SOURCE_DIGEST = ${JSON.stringify(sourceDigest)};
`;

/**
 * The registry's helpers, type-erased, kept in this generated file so the copy is one file.
 */
const HELPERS = `export const ENDPOINT_COUNT = ENDPOINTS.length;

export function endpointsFor(resource) {
  return ENDPOINTS.filter((e) => e.resource === resource);
}

export function endpointById(id) {
  const found = ENDPOINTS.find((e) => e.id === id);
  if (!found) throw new Error(\`unknown endpoint: \${id}\`);
  return found;
}

/** The path with its \`{id}\` placeholders, as the reference prints it. */
export function signature(endpoint) {
  return \`\${endpoint.method} \${endpoint.path}\`;
}

/** The type as the reference prints it: \`string\`, \`string[]\`, \`integer 1-10\`, \`enum\`. */
export function typeLabel(field) {
  if (field.values?.length) return 'enum';
  if (field.type === 'array') return \`\${field.items ?? 'string'}[]\`;
  if (field.type === 'integer' && field.min !== undefined && field.max !== undefined) {
    return \`integer \${field.min}-\${field.max}\`;
  }
  return field.type;
}
`;

await main();
