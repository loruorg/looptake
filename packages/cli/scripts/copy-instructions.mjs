#!/usr/bin/env node
/**
 * Copies the guide for coding agents into the package. `/developers/docs/agents` on the site shows
 * `apps/web/src/content/agents/instructions.md`, and `looptake instructions` prints this copy.
 *
 *     node packages/cli/scripts/copy-instructions.mjs
 *     node packages/cli/scripts/copy-instructions.mjs --check   # exit 1 if stale
 */
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const SOURCE = new URL('../../../apps/web/src/content/agents/instructions.md', import.meta.url);
const COPY = new URL('../src/instructions.md', import.meta.url);

const source = await readFile(SOURCE, 'utf8');
if (process.argv.includes('--check')) {
  const copy = await readFile(COPY, 'utf8').catch(() => '');
  if (copy !== source) {
    process.stderr.write(`${fileURLToPath(COPY)} is not the site's guide. Run: node packages/cli/scripts/copy-instructions.mjs\n`);
    process.exit(1);
  }
  process.stdout.write('the guide for coding agents is the same in the CLI and on the site\n');
} else {
  await writeFile(COPY, source);
  process.stdout.write(`wrote ${fileURLToPath(COPY)}\n`);
}
