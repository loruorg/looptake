/**
 * Checks that every environment variable the code reads is documented in `.env.example`. A
 * variable documented but read nowhere is a warning.
 *
 *   node scripts/check-env-docs.mjs
 */
import { readFile, readdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');
const ENV_EXAMPLE = join(root, '.env.example');

/** Where configuration is read. `apps/web` is a static site and reads none of it. */
const SOURCE_DIRS = ['crates', 'apps/api', 'apps/worker', 'apps/server', 'apps/cli', 'packages'];
const SOURCE_EXT = ['.rs', '.mjs'];

/**
 * Names that are read but deliberately undocumented. Each needs a reason.
 */
const EXEMPT = new Map([
  // Read by `tracing_subscriber::EnvFilter`, not by us, and documented by tracing itself.
  ['RUST_LOG', 'a tracing convention, not an Looptake variable'],
  // Set by the test harness, never by an operator.
  ['LOOPTAKE_TEST_FIXTURE_DIR', 'test-only'],
]);

async function sources(dir) {
  const out = [];
  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    const full = join(dir, entry.name);
    if (entry.name === 'node_modules' || entry.name === 'target' || entry.name === 'dist') continue;
    if (entry.isDirectory()) out.push(...(await sources(full)));
    else if (SOURCE_EXT.some((ext) => entry.name.endsWith(ext))) out.push(full);
  }
  return out;
}

let code = '';
for (const dir of SOURCE_DIRS) {
  for (const file of await sources(join(root, dir))) code += `\n${await readFile(file, 'utf8')}`;
}

const example = await readFile(ENV_EXAMPLE, 'utf8').catch(() => null);
if (example === null) {
  process.stderr.write('check-env-docs: .env.example is missing.\n');
  process.exit(1);
}

/**
 * A name counts as read when it appears as a quoted string or as an `environment.NAME` access.
 * Unquoted mentions in comments do not count.
 */
const read = new Set();
for (const m of code.matchAll(/"((?:LOOPTAKE|ANTHROPIC)_[A-Z0-9_]+|DATABASE_URL|RUST_LOG)"/g)) {
  read.add(m[1]);
}
// Property access in every spelling the JS packages use: `process.env.NAME`, `environment.NAME`
// (the MCP server injects its environment) and a destructure.
for (const m of code.matchAll(/\b(?:process\.env|environment|env)\.((?:LOOPTAKE|ANTHROPIC)_[A-Z0-9_]+)/g)) {
  read.add(m[1]);
}
for (const m of code.matchAll(/\b(?:process\.env|environment|env)\[["']((?:LOOPTAKE|ANTHROPIC)_[A-Z0-9_]+)["']\]/g)) {
  read.add(m[1]);
}

/** Documented means it appears at the start of a line, set or commented out. */
const documented = new Set();
for (const m of example.matchAll(/^#?\s*((?:LOOPTAKE|ANTHROPIC)_[A-Z0-9_]+|DATABASE_URL)=/gm)) {
  documented.add(m[1]);
}

const undocumented = [...read].filter((n) => !documented.has(n) && !EXEMPT.has(n)).sort();
const unread = [...documented].filter((n) => !read.has(n)).sort();

process.stdout.write(
  `check-env-docs: ${read.size} variables read, ${documented.size} documented, ` +
    `${undocumented.length} undocumented\n`,
);

if (unread.length) {
  process.stdout.write(
    `  warn  documented but read by nothing (${unread.length}): ${unread.join(', ')}\n` +
      `        Either wire it up or delete it: an operator who sets it expects it to do something.\n`,
  );
}

if (undocumented.length) {
  process.stderr.write(
    `\n  READ BUT NOT DOCUMENTED (${undocumented.length}) — an operator has no way to learn these\n` +
      `  exist, and a required one means a process that refuses to start with no guide to fixing it:\n`,
  );
  for (const name of undocumented) process.stderr.write(`    ${name}\n`);
  process.exit(1);
}

process.stdout.write('check-env-docs: every variable the code reads is documented. OK\n');
