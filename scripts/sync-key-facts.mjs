#!/usr/bin/env node
/**
 * The key facts in the README, from `apps/web/src/data/keyFacts.ts`, so the README and the site say
 * them in the same words.
 *
 *     node scripts/sync-key-facts.mjs           # write
 *     node scripts/sync-key-facts.mjs --check   # exit 1 when the README is stale
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const WEB = join(ROOT, 'apps/web');
const README = join(ROOT, 'README.md');
const SITE = 'https://looptake.com';
const START = '<!-- key-facts: node scripts/sync-key-facts.mjs writes this part -->';
const END = '<!-- /key-facts -->';

await import(pathToFileURL(join(WEB, 'scripts/lib/resolve-ts.mjs')).href);
const { KEY_FACTS, KEY_FACT_VALUES } = await import(pathToFileURL(join(WEB, 'src/data/keyFacts.ts')).href);

const words = (text) => text.replace(/\{(\w+)\}/g, (_, name) => String(KEY_FACT_VALUES[name])).replace(/\]\(\//g, `](${SITE}/`);
const part = `${START}\n${KEY_FACTS.rows.map(({ label, text }) => `- ${label}: ${words(text)}`).join('\n')}\n${END}`;

const readme = readFileSync(README, 'utf8');
const from = readme.indexOf(START);
const to = readme.indexOf(END);
if (from < 0 || to < from) throw new Error(`README.md has no part between "${START}" and "${END}"`);
const next = readme.slice(0, from) + part + readme.slice(to + END.length);

if (next === readme) process.stdout.write('key facts: the README is current\n');
else if (process.argv.includes('--check')) {
  process.stderr.write('README.md has other key facts than the site. Run: node scripts/sync-key-facts.mjs\n');
  process.exit(1);
} else {
  writeFileSync(README, next);
  process.stdout.write('key facts: wrote README.md\n');
}
