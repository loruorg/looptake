#!/usr/bin/env node
/**
 * The production templates for the docs, from the file that the server reads. Also checks that the
 * API registry (`PRODUCTION_TEMPLATE_IDS` in `apps/web/src/data/api-spec.ts`) names the same ones.
 *
 *     node scripts/sync-templates.mjs           # write
 *     node scripts/sync-templates.mjs --check   # exit 1 when the copy is stale
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SOURCE = join(ROOT, 'crates/core/src/production/templates.json');
const COPY = join(ROOT, 'apps/web/src/data/productionTemplates.gen.ts');
const SPEC = join(ROOT, 'apps/web/src/data/api-spec.ts');

const templates = JSON.parse(readFileSync(SOURCE, 'utf8')).map(({ id, name, summary, aspect, seconds, gates }) => ({
  id,
  name,
  summary,
  aspect,
  seconds,
  waits: Object.keys(gates).filter((stage) => gates[stage] === 'approve'),
}));

const text = `/**
 * GENERATED FILE. Do not edit. Written by \`scripts/sync-templates.mjs\` from
 * \`crates/core/src/production/templates.json\`.
 */

export interface ProductionTemplate {
  readonly id: string;
  readonly name: string;
  readonly summary: string;
  readonly aspect: string;
  readonly seconds: { readonly min: number; readonly max: number; readonly default: number };
  /** The stages that wait for an approval. */
  readonly waits: readonly string[];
}

export const PRODUCTION_TEMPLATES: readonly ProductionTemplate[] = ${JSON.stringify(templates, null, 2)};
`;

const problems = [];
const listed = /PRODUCTION_TEMPLATE_IDS = \[([\s\S]*?)\]/.exec(readFileSync(SPEC, 'utf8'))?.[1].match(/[\w-]+/g) ?? [];
if (listed.join() !== templates.map(({ id }) => id).join()) {
  problems.push(`PRODUCTION_TEMPLATE_IDS in api-spec.ts must be: ${templates.map(({ id }) => id).join(', ')}`);
}
if (process.argv.includes('--check')) {
  let copy = '';
  try {
    copy = readFileSync(COPY, 'utf8');
  } catch {
    // A missing copy is a stale one.
  }
  if (copy !== text) problems.push('productionTemplates.gen.ts is stale. Run: node scripts/sync-templates.mjs');
} else {
  writeFileSync(COPY, text);
}
if (problems.length > 0) {
  process.stderr.write(`${problems.join('\n')}\n`);
  process.exit(1);
}
process.stdout.write(`production templates: ${templates.length}, the docs and the API registry agree with the server\n`);
