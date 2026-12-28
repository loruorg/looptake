#!/usr/bin/env node
/**
 * Publishes the npm packages whose content is not what npm has. CI runs it after each deploy of
 * `main`, with trusted publishing, so there is no token.
 *
 * The version in `package.json` is a floor: raise it for a minor or a major release. For any other
 * change this script takes the next patch after the one on npm, and stamps it only in the checkout.
 *
 *   node scripts/publish-packages.mjs --dry-run   # says what it would publish
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const DRY = process.argv.includes('--dry-run');

/** Each package, and the files beside `package.json` that repeat its version. */
const PACKAGES = [
  { dir: 'packages/cli', also: [] },
  { dir: 'packages/sdk', also: ['src/index.js'] },
  { dir: 'packages/mcp', also: [] },
];

/** How often a version that npm holds but does not list yet is stepped over. */
const TRIES = 5;

const run = (command, args, cwd = ROOT) => execFileSync(command, args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }).trim();

const parts = (version) => version.split('.').map(Number);
const nextPatch = (version) => {
  const [major, minor, patch] = parts(version);
  return `${major}.${minor}.${patch + 1}`;
};
function isNewer(a, b) {
  const [left, right] = [parts(a), parts(b)];
  const at = left.findIndex((part, index) => part !== right[index]);
  return at !== -1 && left[at] > right[at];
}

/** The latest version on npm, or null for a package that is not there. */
async function published(name) {
  const response = await fetch(`https://registry.npmjs.org/${name.replace('/', '%2f')}`);
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`npm answered ${response.status} for ${name}`);
  return (await response.json())['dist-tags'].latest;
}

/** Writes `to` where the package says `from`. */
function stamp({ dir, also }, from, to) {
  if (from === to) return;
  for (const file of ['package.json', ...also]) {
    const path = join(ROOT, dir, file);
    const text = readFileSync(path, 'utf8');
    const stamped = text.replace(file === 'package.json' ? `"version": "${from}"` : `'${from}'`, (match) => match.replace(from, to));
    if (stamped === text) throw new Error(`${dir}/${file} does not say ${from}`);
    writeFileSync(path, stamped);
  }
}

/** Unpacks what `npm pack` gives for `spec` into its own folder. */
function unpack(spec, into, cwd) {
  const folder = mkdtempSync(join(into, 'pack-'));
  run('npm', ['pack', ...spec, '--silent', '--pack-destination', folder], cwd);
  run('tar', ['-xzf', join(folder, readdirSync(folder)[0]), '-C', folder]);
  return join(folder, 'package');
}

/** Whether the checkout, at the version npm has, packs the same files as npm has. */
function sameAsPublished(pkg, name, latest, scratch) {
  const { version } = JSON.parse(readFileSync(join(ROOT, pkg.dir, 'package.json'), 'utf8'));
  stamp(pkg, version, latest);
  try {
    const ours = unpack([], scratch, join(ROOT, pkg.dir));
    const theirs = unpack([`${name}@${latest}`], scratch, scratch);
    const diff = spawnSync('diff', ['-rq', theirs, ours], { encoding: 'utf8' });
    if (diff.status > 1) throw new Error(diff.stderr);
    if (diff.status === 1) console.log(diff.stdout.replaceAll(theirs, 'npm').replaceAll(ours, 'here').trimEnd().replace(/^/gm, '  '));
    return diff.status === 0;
  } finally {
    stamp(pkg, latest, version);
  }
}

function publish(pkg, name, first) {
  let version = first;
  for (let attempt = 1; ; attempt += 1) {
    stamp(pkg, JSON.parse(readFileSync(join(ROOT, pkg.dir, 'package.json'), 'utf8')).version, version);
    const { status, stdout, stderr } = spawnSync('npm', ['publish', '--access', 'public'], { cwd: join(ROOT, pkg.dir), encoding: 'utf8' });
    if (status === 0) return version;
    // npm can hold a version for some minutes before it lists it.
    if (attempt === TRIES || !/previously published/i.test(stderr)) throw new Error(`${name}@${version}: ${stdout}${stderr}`);
    version = nextPatch(version);
  }
}

const scratch = mkdtempSync(join(tmpdir(), 'looptake-npm-'));
let failed = false;
try {
  for (const pkg of PACKAGES) {
    const { name, version } = JSON.parse(readFileSync(join(ROOT, pkg.dir, 'package.json'), 'utf8'));
    try {
      const latest = await published(name);
      const raised = latest === null || isNewer(version, latest);
      if (!raised && sameAsPublished(pkg, name, latest, scratch)) {
        console.log(`${name}: npm has it as ${latest}`);
        continue;
      }
      const next = raised ? version : nextPatch(latest);
      console.log(DRY ? `${name}: would publish ${next}, npm has ${latest}` : `${name}: published ${publish(pkg, name, next)}`);
    } catch (error) {
      // One package that fails does not hold back the others.
      failed = true;
      console.error(`${name}: ${error.message}`);
    }
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
