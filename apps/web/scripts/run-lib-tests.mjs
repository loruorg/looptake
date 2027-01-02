#!/usr/bin/env node
/**
 * Runs the tests for the pure modules in `apps/web/src/lib/` with `node --test`.
 *
 *   node scripts/run-lib-tests.mjs        (resolves its own paths)
 *
 * Covers the modules listed in `SUITE`, through the same imports the site builds from. It does
 * not run components, pages or anything needing a DOM; `astro check` covers types. Node runs the
 * `.ts` files by stripping types (Node 22.18+), and `lib/resolve-ts.mjs` resolves extensionless
 * imports.
 *
 * Guards against a suite that silently shrinks: per-file test minimums, each file must import its
 * subject, a total minimum, and skipped or todo tests do not count. Node's `run()` does not set an
 * exit code on failure, so this script sets it.
 */
import { readFile, readdir } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { run } from 'node:test';
import { spec } from 'node:test/reporters';

const here = dirname(fileURLToPath(import.meta.url));
const web = dirname(here);
const TEST_ROOT = join(web, 'test');
const HOOK = pathToFileURL(join(here, 'lib/resolve-ts.mjs')).href;

/**
 * Every test file, the module it covers, and its minimum test count.
 *
 * `subject` is the specifier as the file writes it; `module` is the path from `apps/web`, which
 * keys `NOT_EXERCISED`.
 */
const SUITE = [
  { file: 'test/helpers.test.ts', subject: './helpers', module: 'test/helpers.ts', tests: 8 },
  { file: 'test/lib/approvals.test.ts', subject: '../../src/lib/approvals', module: 'src/lib/approvals.ts', tests: 21 },
  { file: 'test/lib/posts.parse.test.ts', subject: '../../src/lib/posts', module: 'src/lib/posts.ts', tests: 18 },
  { file: 'test/lib/posts.predicates.test.ts', subject: '../../src/lib/posts', module: 'src/lib/posts.ts', tests: 49 },
  { file: 'test/lib/posts.status.test.ts', subject: '../../src/lib/posts', module: 'src/lib/posts.ts', tests: 19 },
  { file: 'test/lib/posts.time.test.ts', subject: '../../src/lib/posts', module: 'src/lib/posts.ts', tests: 23 },
  { file: 'test/lib/targets.test.ts', subject: '../../src/lib/targets', module: 'src/lib/targets.ts', tests: 6 },
  { file: 'test/lib/perPlatform.test.ts', subject: '../../src/lib/perPlatform', module: 'src/lib/perPlatform.ts', tests: 14 },
  { file: 'test/lib/declarations.test.ts', subject: '../../src/lib/declarations', module: 'src/lib/declarations.ts', tests: 14 },
  { file: 'test/lib/analyticsRange.test.ts', subject: '../../src/lib/analyticsRange', module: 'src/lib/analyticsRange.ts', tests: 11 },
  { file: 'test/lib/postsImport.test.ts', subject: '../../src/lib/postsImport', module: 'src/lib/postsImport.ts', tests: 22 },
  { file: 'test/lib/director.test.ts', subject: '../../src/lib/director', module: 'src/lib/director.ts', tests: 66 },
  { file: 'test/lib/director.audio.test.ts', subject: '../../src/lib/director', module: 'src/lib/director.ts', tests: 28 },
  { file: 'test/lib/director.tools.test.ts', subject: '../../src/lib/director', module: 'src/lib/director.ts', tests: 13 },
  { file: 'test/lib/director.cliptools.test.ts', subject: '../../src/lib/director', module: 'src/lib/director.ts', tests: 3 },
  { file: 'test/lib/lab.tools.test.ts', subject: '../../src/lib/lab', module: 'src/lib/lab.ts', tests: 32 },
  { file: 'test/lib/clipTools.test.ts', subject: '../../src/lib/clipTools', module: 'src/lib/clipTools.ts', tests: 10 },
  { file: 'test/lib/director.lips.test.ts', subject: '../../src/lib/director', module: 'src/lib/director.ts', tests: 11 },
  { file: 'test/lib/lips.test.ts', subject: '../../src/lib/lips', module: 'src/lib/lips.ts', tests: 24 },
  { file: 'test/lib/spend.test.ts', subject: '../../src/lib/spend', module: 'src/lib/spend.ts', tests: 23 },
  { file: 'test/lib/trends.test.ts', subject: '../../src/lib/trends', module: 'src/lib/trends.ts', tests: 5 },
  { file: 'test/lib/locales.test.ts', subject: '../../src/i18n/locales', module: 'src/i18n/locales.ts', tests: 8 },
  { file: 'test/lib/landing.test.ts', subject: '../../src/lib/landing/feed', module: 'src/lib/landing/feed.ts', tests: 3 },
  { file: 'test/lib/sound.test.ts', subject: '../../src/lib/landing/sound', module: 'src/lib/landing/sound.ts', tests: 5 },
  { file: 'test/lib/cast.test.ts', subject: '../../src/lib/cast/actor', module: 'src/lib/cast/actor.ts', tests: 7 },
  { file: 'test/lib/crowd.test.ts', subject: '../../src/lib/cast/crowd', module: 'src/lib/cast/crowd.ts', tests: 5 },
  { file: 'test/lib/logo.test.ts', subject: '../../src/lib/logo/shape', module: 'src/lib/logo/shape.ts', tests: 5 },
  { file: 'test/lib/episodes.test.ts', subject: '../../src/data/episodes', module: 'src/data/episodes.ts', tests: 4 },
  { file: 'test/lib/openapi.test.ts', subject: '../../src/lib/openapi', module: 'src/lib/openapi.ts', tests: 3 },
  { file: 'test/lib/i18n.test.ts', subject: '../../src/i18n/index', module: 'src/i18n/index.ts', tests: 15 },
  { file: 'test/lib/palette.test.ts', subject: '../../src/lib/palette', module: 'src/lib/palette.ts', tests: 7 },
  { file: 'test/lib/uploads.test.ts', subject: '../../src/lib/uploads', module: 'src/lib/uploads.ts', tests: 15 },
  { file: 'test/lib/teamBilling.test.ts', subject: '../../src/lib/teamBilling', module: 'src/lib/teamBilling.ts', tests: 7 },
  { file: 'test/lib/assets.test.ts', subject: '../../src/lib/assets', module: 'src/lib/assets.ts', tests: 14 },
  { file: 'test/lib/labSource.test.ts', subject: '../../src/lib/labSource', module: 'src/lib/labSource.ts', tests: 12 },
  { file: 'test/lib/labSource.lips.test.ts', subject: '../../src/lib/labSource', module: 'src/lib/labSource.ts', tests: 7 },
  { file: 'test/lib/labHistory.test.ts', subject: '../../src/lib/labHistory', module: 'src/lib/labHistory.ts', tests: 9 },
  { file: 'test/lib/chain.test.ts', subject: '../../src/lib/chain', module: 'src/lib/chain.ts', tests: 14 },
  { file: 'test/lib/shareLinks.test.ts', subject: '../../src/lib/shareLinks', module: 'src/lib/shareLinks.ts', tests: 3 },
  { file: 'test/lib/cues.test.ts', subject: '../../src/lib/landing/cues', module: 'src/lib/landing/cues.ts', tests: 10 },
  { file: 'test/lib/broll.test.ts', subject: '../../src/lib/broll', module: 'src/lib/broll.ts', tests: 6 },
  { file: 'test/lib/vicevox.test.ts', subject: '../../src/lib/vicevox', module: 'src/lib/vicevox.ts', tests: 13 },
  { file: 'test/lib/elements.test.ts', subject: '../../src/lib/elements', module: 'src/lib/elements.ts', tests: 5 },
  { file: 'test/lib/presets.test.ts', subject: '../../src/lib/presets', module: 'src/lib/presets.ts', tests: 13 },
  { file: 'test/lib/apps.test.ts', subject: '../../src/lib/apps', module: 'src/lib/apps.ts', tests: 4 },
  { file: 'test/lib/pageDates.test.ts', subject: '../../src/lib/pageDates', module: 'src/lib/pageDates.ts', tests: 4 },
  { file: 'test/lib/tools/prompt.test.ts', subject: '../../../src/lib/tools/prompt', module: 'src/lib/tools/prompt.ts', tests: 3 },
  { file: 'test/lib/tools/safeZones.test.ts', subject: '../../../src/lib/tools/safeZones', module: 'src/lib/tools/safeZones.ts', tests: 5 },
  { file: 'test/lib/tools/script.test.ts', subject: '../../../src/lib/tools/script', module: 'src/lib/tools/script.ts', tests: 5 },
  { file: 'test/lib/tools/engagement.test.ts', subject: '../../../src/lib/tools/engagement', module: 'src/lib/tools/engagement.ts', tests: 4 },
  { file: 'test/lib/tools/ugcRate.test.ts', subject: '../../../src/lib/tools/ugcRate', module: 'src/lib/tools/ugcRate.ts', tests: 3 },
  { file: 'test/lib/tools/videoCost.test.ts', subject: '../../../src/lib/tools/videoCost', module: 'src/lib/tools/videoCost.ts', tests: 4 },
  { file: 'test/lib/tools/frames.test.ts', subject: '../../../src/lib/tools/frames', module: 'src/lib/tools/frames.ts', tests: 3 },
  { file: 'test/components/query.test.ts', subject: '../../src/components/app/query', module: 'src/components/app/query.ts', tests: 3 },
  { file: 'test/scripts/renderedText.test.ts', subject: '../../scripts/lib/rendered-text.mjs', module: 'scripts/lib/rendered-text.mjs', tests: 3 },
];

/** The total. At least the sum of the rows above, and it is asserted to be, below. */
const MIN_TESTS = 652;

/**
 * The value exports of a covered module that no test imports, asserted exactly in both
 * directions: testing one fails until its row is removed, and untested exports must be listed.
 *
 * `scanPosts` and its page constants need a `fetch`; `browserTimeZone` reads the host; the
 * review-link constants and `MAX_REASON` mirror Rust constants; `readStoredLinks` and
 * `readMintedLink` are not tested yet.
 */
const NOT_EXERCISED = {
  'src/lib/openapi.ts': [],
  'src/lib/posts.ts': ['SCAN_MAX_PAGES', 'SCAN_PAGE_SIZE', 'browserTimeZone', 'scanPosts'],
  'src/lib/approvals.ts': [
    'DEFAULT_LINK_DAYS',
    'MAX_LINK_DAYS',
    'MAX_LINK_LABEL',
    'MAX_LINK_POSTS',
    'MAX_REASON',
    'MIN_LINK_DAYS',
    'readMintedLink',
    'readStoredLinks',
  ],
  'src/lib/targets.ts': [],
  // Every value export is reached. `declarations.ts` decides which platform statement a customer
  // is asked for, which of their answers reaches the wire, and which of them a form will not
  // submit without — and it is the module where an unreached export is most expensive, because an
  // untested narrowing rule is a disclosure sent to a platform that never asked for it.
  'src/lib/declarations.ts': [],
  // Every value export is reached. `perPlatform.ts` holds the browser's copy of
  // `looptake_core::CopyOverride`'s fallback rule, and a fallback rule with an untested branch is the
  // branch that answers differently from the four readings of it that are not in this language.
  'src/lib/perPlatform.ts': [],
  // Every value export is reached, including the two constants (trend guard above the cap).
  'src/lib/analyticsRange.ts': [],
  // Every value export is reached.
  'src/lib/postsImport.ts': [],
  // Every value export is reached. `director.ts` prices a run before it is sent, and the run bar
  // shows that figure as the one the API reserves.
  'src/lib/director.ts': [],
  // The pure half is reached: the readers, the caption line editor, the tools' checks and bodies,
  // and the influencer builder. The rest calls the API, which these tests do not reach.
  'src/lib/lab.ts': [
    'LAB_API',
    'LAB_PATHS',
    'advise',
    'compose',
    'deleteLook',
    'deleteReference',
    'finishItem',
    'getModels',
    'getRun',
    'labErrorMessage',
    'listLooks',
    'listReferences',
    'listHistory',
    'listRuns',
    'lookFromImage',
    'markItem',
    'keepSheet',
    'makeSheets',
    'planBriefStream',
    'quote',
    'saveLook',
    'saveReference',
    'startRun',
    'toLook',
    'toReference',
  ],
  // Every value export is reached. The clip and image tools' checks, bodies and default models.
  'src/lib/clipTools.ts': [],
  // Every value export is reached. `lips.ts` builds the re-sync and product avatar bodies and the
  // settings they are priced with.
  'src/lib/lips.ts': [],
  // Every value export is reached.
  'src/lib/spend.ts': [],
  'src/lib/trends.ts': [],
  // Every value export is reached.
  'src/i18n/locales.ts': [],
  // Every value export is reached.
  'src/i18n/index.ts': [],
  'src/lib/palette.ts': [],
  'src/lib/teamBilling.ts': [],
  // `uploadFile` needs `XMLHttpRequest` and a `fetch`.
  'src/lib/uploads.ts': ['uploadFile'],
  // The three requests need a `fetch`.
  'src/lib/assets.ts': ['deleteAsset', 'listAssets', 'patchAsset'],
  // Every value export is reached.
  'src/lib/labSource.ts': [],
  'src/lib/labHistory.ts': [],
  // The two requests need a `fetch`.
  'src/lib/chain.ts': ['fetchChain', 'startChain'],
  // The four requests need a `fetch`.
  'src/lib/shareLinks.ts': ['getEmbedCode', 'getShareLink', 'putShareLink', 'revokeShareLink'],
  // Every value export is reached. The live captions' cue rules.
  'src/lib/landing/cues.ts': [],
  // `startFeed` needs a DOM.
  'src/lib/landing/feed.ts': ['startFeed'],
  // Every value export is reached. `broll.ts` decides what the Create forms send and show as held.
  'src/lib/broll.ts': [],
  // The six requests need a `fetch`.
  'src/lib/vicevox.ts': [
    'addViceVoxAccounts',
    'connectViceVoxKey',
    'disconnectViceVox',
    'fetchViceVoxAccounts',
    'fetchViceVoxStatus',
    'startViceVoxOAuth',
  ],
  // The requests need a `fetch`; the mention helpers and the reader are reached.
  'src/lib/elements.ts': [
    'addImage',
    'builderMenus',
    'castFromBuilder',
    'checkLikeness',
    'copyStarter',
    'createElement',
    'deleteElement',
    'editElement',
    'elementFromPhotos',
    'elementFromProduct',
    'elementFromPrompt',
    'getElement',
    'listElements',
    'listStarters',
    'listVersions',
    'previewVoice',
    'proposeFromScript',
    'renderSheet',
    'resolveMentions',
    'withdrawConsent',
  ],
  // Every value export is reached. `presets.ts` writes the Director's choices as the server does.
  'src/lib/presets.ts': [],
  // The four requests need a `fetch`.
  'src/lib/apps.ts': ['getApp', 'listApps', 'listEffects', 'runApp'],
  // Every value export is reached.
  'src/lib/pageDates.ts': [],
  // Every value export of the free tools is reached.
  'src/lib/tools/prompt.ts': [],
  'src/lib/tools/safeZones.ts': [],
  'src/lib/tools/script.ts': [],
  'src/lib/tools/engagement.ts': [],
  'src/lib/tools/ugcRate.ts': [],
  'src/lib/tools/videoCost.ts': [],
  'src/lib/tools/frames.ts': [],
  // These read the address bar.
  'src/components/app/query.ts': ['nextParam', 'tokenParam', 'withNext'],
  'scripts/lib/rendered-text.mjs': ['VISIBLE_ATTRS', 'VISIBLE_ATTR_NAMES', 'metaProse'],
  'test/helpers.ts': [],
};

/**
 * The fewest value exports each covered module has, so a reader that stops matching fails
 * instead of reporting an empty set.
 */
const MIN_EXPORTS = {
  'src/lib/posts.ts': 39,
  'src/lib/approvals.ts': 20,
  'src/lib/targets.ts': 1,
  'src/lib/declarations.ts': 12,
  'src/lib/perPlatform.ts': 7,
  'src/lib/analyticsRange.ts': 6,
  'src/lib/director.ts': 39,
  'src/lib/lab.ts': 59,
  'src/lib/clipTools.ts': 27,
  'src/lib/lips.ts': 33,
  'src/lib/spend.ts': 22,
  'src/lib/trends.ts': 5,
  'src/i18n/locales.ts': 11,
  'src/i18n/index.ts': 5,
  'src/lib/palette.ts': 3,
  'src/lib/teamBilling.ts': 4,
  'src/lib/uploads.ts': 15,
  'src/lib/assets.ts': 25,
  'src/lib/labSource.ts': 9,
  'src/lib/labHistory.ts': 12,
  'src/lib/chain.ts': 12,
  'src/lib/shareLinks.ts': 8,
  'src/lib/landing/cues.ts': 11,
  'src/lib/landing/feed.ts': 2,
  'src/lib/broll.ts': 7,
  'src/lib/vicevox.ts': 21,
  'src/lib/elements.ts': 29,
  'src/lib/presets.ts': 10,
  'src/lib/apps.ts': 11,
  'src/lib/pageDates.ts': 2,
  'src/lib/tools/prompt.ts': 2,
  'src/lib/tools/safeZones.ts': 5,
  'src/lib/tools/script.ts': 5,
  'src/lib/tools/engagement.ts': 3,
  'src/lib/tools/ugcRate.ts': 2,
  'src/lib/tools/videoCost.ts': 5,
  'src/lib/tools/frames.ts': 3,
  'src/components/app/query.ts': 4,
  'scripts/lib/rendered-text.mjs': 6,
  'test/helpers.ts': 3,
};

const rel = (file) => relative(web, file);

function die(lines) {
  for (const line of [].concat(lines)) process.stderr.write(`  ${line}\n`);
  process.exit(1);
}

/** Every `*.test.ts` under `test/`, at any depth, sorted so a run is reproducible. */
async function discover(dir) {
  const found = [];
  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return found;
  }
  for (const entry of entries) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) found.push(...(await discover(full)));
    else if (entry.name.endsWith('.test.ts')) found.push(full);
  }
  return found.sort();
}

/**
 * Block comments removed before source is matched. Minimal: doc comment lines start with an
 * asterisk and the patterns are anchored. It does not understand string literals; no file in
 * `SUITE` needs that, and a failure would show as a missing subject import.
 */
const stripComments = (source) => source.replace(/\/\*[\s\S]*?\*\//g, '');

/** `export function x`, `export const x`. Anchored at column zero, which every one of ours is. */
function valueExportsOf(source) {
  const found = new Set();
  const re = /^export\s+(?:async\s+)?(?:function|const|let|class)\s+([A-Za-z_$][\w$]*)/gm;
  let match;
  while ((match = re.exec(source)) !== null) found.add(match[1]);
  return found;
}

/** The names a file imports from one specifier. An `import type` block is not read as coverage. */
function namedImportsOf(source, specifier) {
  const quoted = specifier.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(`import\\s+\\{([^}]*)\\}\\s*from\\s*['"]${quoted}['"]`, 'g');
  const found = new Set();
  let match;
  while ((match = re.exec(source)) !== null) {
    for (const part of match[1].split(',')) {
      const name = part.trim().split(/\s+as\s+/)[0].trim();
      if (name.length > 0) found.add(name);
    }
  }
  return found;
}

if (!process.features.typescript) {
  die([
    `This runner executes TypeScript directly and this Node cannot: ${process.version}.`,
    'Node 22.18 or newer strips types without a flag. package.json asks for >=22.23.4, which Astro',
    'needs. Upgrade Node, or run the suite under a newer one.',
  ]);
}

const declaredTotal = SUITE.reduce((sum, row) => sum + row.tests, 0);
if (MIN_TESTS < declaredTotal) {
  die([
    `MIN_TESTS is ${MIN_TESTS} and the rows in SUITE add up to ${declaredTotal}.`,
    'The total floor must be at least the sum of the per-file ones, or a file can lose tests while',
    'the total still clears. Raise MIN_TESTS, or restore the row that was lowered by mistake.',
  ]);
}

const files = await discover(TEST_ROOT);
const discovered = new Set(files.map(rel));

const missing = SUITE.filter((row) => !discovered.has(row.file));
if (missing.length > 0) {
  die([
    `SUITE names ${SUITE.length} test files and ${missing.length} of them were not discovered:`,
    ...missing.map((row) => `  ${row.file}  (covers ${row.module})`),
    `Found instead: ${[...discovered].join(', ') || 'nothing'}`,
    'Nothing was run. A runner that discovers nothing and exits 0 reports a clean sweep over an',
    'empty set. If a file was deleted or renamed on purpose, change its row in SUITE and say why.',
  ]);
}

/**
 * Each file imports what its row says it covers, read as text before anything runs. Proves the
 * module is named, not that it is asserted on.
 */
const wrongSubject = [];
for (const row of SUITE) {
  const source = stripComments(await readFile(join(web, row.file), 'utf8'));
  if (namedImportsOf(source, row.subject).size === 0) {
    wrongSubject.push(
      `${row.file} imports nothing from '${row.subject}', which its row in SUITE says it covers.`,
    );
  }
}
if (wrongSubject.length > 0) die(wrongSubject);

/**
 * Which value exports of each covered module the suite imports, read from source so nothing has
 * to load.
 */
const coverageProblems = [];
const coverageLines = [];
for (const [module, expected] of Object.entries(NOT_EXERCISED)) {
  const exported = valueExportsOf(stripComments(await readFile(join(web, module), 'utf8')));
  const floor = MIN_EXPORTS[module] ?? 0;
  if (exported.size < floor) {
    coverageProblems.push(
      `Read ${exported.size} value exports from ${module} and expected at least ${floor}. The reader has stopped matching, so every number under it is meaningless.`,
    );
    continue;
  }
  const seen = new Set();
  for (const row of SUITE) {
    if (row.module !== module) continue;
    const source = stripComments(await readFile(join(web, row.file), 'utf8'));
    for (const name of namedImportsOf(source, row.subject)) seen.add(name);
  }
  const untouched = [...exported].filter((name) => !seen.has(name)).sort();
  const stated = [...expected].sort();
  if (untouched.join(' ') !== stated.join(' ')) {
    const now = untouched.filter((name) => !stated.includes(name));
    const gone = stated.filter((name) => !untouched.includes(name));
    coverageProblems.push(
      `NOT_EXERCISED['${module}'] no longer matches what the suite touches.` +
        (now.length > 0 ? `\n    Untested and not listed: ${now.join(', ')}` : '') +
        (gone.length > 0 ? `\n    Listed and now tested: ${gone.join(', ')} - delete the row.` : ''),
    );
  }
  coverageLines.push(
    `  ${module}: ${exported.size - untouched.length} of ${exported.size} value exports imported by a test`,
  );
}
if (coverageProblems.length > 0) die(coverageProblems);

process.stdout.write(
  `apps/web/src/lib only: no components, no pages, no DOM. ${files.length} files:\n`,
);
for (const file of files) process.stdout.write(`  ${rel(file)}\n`);
process.stdout.write('\n');
for (const line of coverageLines) process.stdout.write(`${line}\n`);
process.stdout.write('\n');

let passed = 0;
let failed = 0;
let notRun = 0;
/** The names, so a skipped test is reported as itself rather than as a hole in a total. */
const skipped = [];
/** Counted per file, so a file that goes quiet is named rather than absorbed into a total. */
const perFile = new Map(files.map((file) => [file, 0]));

/**
 * Sorts one runner event into passed, failed or problems.
 *
 * A file-named synthetic pass (a file with no tests) does not count; a file-named synthetic fail
 * (a file that could not load) does. Skipped and todo tests arrive as `test:pass` with
 * `skip`/`todo` set; they are excluded from `passed` and reported. A todo test that throws still
 * emits `test:fail`, so the `ok` guard keeps it a failure.
 */
function record(event, ok) {
  if (ok && event.name === event.file) return;
  if (ok && (event.skip === true || event.todo === true)) {
    notRun += 1;
    skipped.push(`${event.file ? rel(event.file) : 'unknown file'}: ${event.name}`);
    return;
  }
  if (ok) passed += 1;
  else failed += 1;
  if (perFile.has(event.file)) perFile.set(event.file, perFile.get(event.file) + 1);
}

const stream = run({ files, concurrency: 1, execArgv: ['--import', HOOK] });
stream.on('test:pass', (event) => record(event, true));
stream.on('test:fail', (event) => record(event, false));

for await (const chunk of stream.compose(spec)) process.stdout.write(chunk);

const problems = [];
if (failed > 0) problems.push(`${failed} test(s) failed.`);
if (notRun > 0) {
  problems.push(
    `${notRun} test(s) were skipped or marked todo, and a test that does not run is not coverage.`,
  );
  problems.push('    Node reports each of them as a pass, which is why they are counted apart here:');
  for (const name of skipped.slice(0, 12)) problems.push(`    ${name}`);
  if (skipped.length > 12) problems.push(`    ... and ${skipped.length - 12} more`);
}
const total = passed + failed;
if (total < MIN_TESTS) {
  problems.push(
    `Ran ${total} tests and expected at least ${MIN_TESTS}. A file can survive discovery with its body emptied; this is the floor that sees it.`,
  );
}
for (const row of SUITE) {
  const ran = perFile.get(join(web, row.file)) ?? 0;
  if (ran < row.tests) {
    problems.push(
      `${row.file} ran ${ran} tests and its row in SUITE says ${row.tests}. It covers ${row.module}, and a total that still clears is not evidence about this file.`,
    );
  }
}
for (const [file, count] of perFile) {
  if (count === 0 && !SUITE.some((row) => row.file === rel(file))) {
    problems.push(`${rel(file)} was discovered and ran no tests.`);
  }
}

process.stdout.write(
  `\n${files.length} files, ${total} tests, ${failed} failed, ${notRun} not run. ` +
    `Floors: ${SUITE.length} files, ${MIN_TESTS} tests, and each file's own row in SUITE.\n`,
);

if (problems.length > 0) {
  process.stdout.write('\n');
  die(problems);
}
