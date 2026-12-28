/**
 * Post-build check: what a search engine reads, on every page in `dist/`.
 *
 * Fails on a missing or duplicate title or description, a title over 60 characters, a
 * description outside 130-165, zero or several h1s, and a canonical that disagrees with the path.
 *
 * Also fails on a page whose stylesheets lack the `.lt-sr-only` rule.
 *
 *   node scripts/check-meta.mjs
 */
import { readdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join, relative, sep } from 'node:path';
import { decode, renderedText } from './lib/rendered-text.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, '..', 'dist');
const ORIGIN = 'https://looptake.com';

/**
 * CJK characters and Hangul take two columns in a search result, so the limits count display
 * width: a Japanese title of 30 characters is as wide as an English one of 60.
 */
const WIDE = /[\u1100-\u115F\u2E80-\uA4CF\uAC00-\uD7A3\uF900-\uFAFF\uFE30-\uFE4F\uFF00-\uFF60\uFFE0-\uFFE6]/u;
const WIDE_ALL = new RegExp(WIDE.source, 'gu');

function width(s) {
  let w = 0;
  for (const ch of s) w += WIDE.test(ch) ? 2 : 1;
  return w;
}

const LIMITS = {
  titleMax: 60,
  titleMin: 15,
  descriptionMin: 130,
  descriptionMax: 165,
};

/**
 * Filler phrases with no legitimate use on this site, checked in the rendered text.
 */
const BANNED = [
  'unlock the power',
  'supercharge',
  'game-changer',
  'game changer',
  'revolutionize',
  'revolutionise',
  "in today's fast-paced",
  'take it to the next level',
  'look no further',
  'delve into',
];

/**
 * The body-copy link grammar (`[words](/path)`), read from `src/lib/prose.ts` so there is one
 * regex. Unresolved brackets in rendered text or meta mean a field skipped `Prose` or `plain()`.
 * Throws if the declaration cannot be found.
 */
const PROSE_SRC = await readFile(join(here, '..', 'src', 'lib', 'prose.ts'), 'utf8');
const DECLARED = PROSE_SRC.match(/export const INLINE_LINK = \/(.+)\/g;/);
if (!DECLARED) {
  process.stderr.write('check-meta: no INLINE_LINK declaration in src/lib/prose.ts to read the grammar from\n');
  process.exit(1);
}
const UNRESOLVED_LINK = new RegExp(DECLARED[1], 'g');

async function htmlFiles(dir) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await htmlFiles(full)));
    else if (entry.name.endsWith('.html')) out.push(full);
  }
  return out;
}

/** The URL path a built file corresponds to, matching `build.format: 'file'`. */
function urlPathOf(file) {
  const rel = relative(dist, file).split(sep).join('/');
  const stripped = rel.replace(/index\.html$/, '').replace(/\.html$/, '');
  const path = `/${stripped}`.replace(/\/$/, '');
  return path === '' ? '/' : path;
}

function firstMatch(html, re) {
  const m = html.match(re);
  return m ? m[1].trim() : null;
}

/**
 * Rendered text (`lib/rendered-text.mjs`), lowercased for the two rules below.
 */
const visibleText = (html) => renderedText(html).toLowerCase();

const files = await htmlFiles(dist);
if (files.length === 0) {
  process.stderr.write('check-meta: dist/ has no HTML. Did the build run?\n');
  process.exit(1);
}

const errors = [];
const warnings = [];

/** Stylesheets that hold the screen-reader-only rule. Without it, hidden labels show on the page. */
const SR_ONLY = new Set();
for (const name of await readdir(join(dist, '_astro'))) {
  if (name.endsWith('.css') && (await readFile(join(dist, '_astro', name), 'utf8')).includes('.lt-sr-only{')) SR_ONLY.add(name);
}
const titles = new Map();
const descriptions = new Map();

for (const file of files) {
  const html = await readFile(file, 'utf8');
  const path = urlPathOf(file);
  const at = (msg) => `${path}: ${msg}`;

  const sheets = [...html.matchAll(/\/_astro\/([^"']+\.css)/g)].map((m) => m[1]);
  if (!sheets.some((name) => SR_ONLY.has(name))) errors.push(at('loads no stylesheet with .lt-sr-only'));

  // Pages under /app are an application surface. They are exempt from the length rules —
  // their titles are UI labels — but not from having a title, a description or one h1.
  const isApp = path.startsWith('/app');
  // The share page and its player are shells the site worker fills with one shared file and its
  // title at request time. They show that and nothing else, so they have no word floor.
  const isShareShell = path === '/s' || path === '/embed';

  const title = firstMatch(html, /<title>([\s\S]*?)<\/title>/i);
  if (!title) errors.push(at('no <title>'));
  else {
    const t = decode(title);
    if (!isApp && width(t) > LIMITS.titleMax) {
      errors.push(at(`title is ${width(t)} wide, over ${LIMITS.titleMax}: "${t}"`));
    }
    if (width(t) < LIMITS.titleMin) errors.push(at(`title is suspiciously short: "${t}"`));
    const seen = titles.get(t);
    if (seen) errors.push(at(`title duplicates ${seen}: "${t}"`));
    else titles.set(t, path);
  }

  const desc = firstMatch(html, /<meta\s+name="description"\s+content="([\s\S]*?)"/i);
  if (!desc) errors.push(at('no meta description'));
  else {
    const d = decode(desc);
    if (!isApp && (width(d) < LIMITS.descriptionMin || width(d) > LIMITS.descriptionMax)) {
      errors.push(
        at(`description is ${width(d)} wide, outside ${LIMITS.descriptionMin}-${LIMITS.descriptionMax}`),
      );
    }
    const seen = descriptions.get(d);
    if (seen) errors.push(at(`description duplicates ${seen}`));
    else descriptions.set(d, path);
  }

  const h1s = html.match(/<h1[\s>]/gi) ?? [];
  if (h1s.length !== 1) errors.push(at(`has ${h1s.length} <h1> elements, expected exactly 1`));

  const canonical = firstMatch(html, /<link\s+rel="canonical"\s+href="([^"]+)"/i);
  if (!canonical) errors.push(at('no canonical link'));
  else {
    const expected = path === '/' ? ORIGIN : `${ORIGIN}${path}`;
    if (canonical !== expected) {
      errors.push(at(`canonical is ${canonical}, expected ${expected}`));
    }
  }

  // Open Graph. A card with a title and no description unfurls as a bare link.
  for (const prop of ['og:title', 'og:description', 'og:url', 'og:type', 'og:site_name']) {
    if (!new RegExp(`property="${prop}"`).test(html)) errors.push(at(`missing ${prop}`));
  }

  // Exactly one JSON-LD graph, and it must parse. An unparseable graph is worse than none:
  // it is ignored silently and nothing reports it.
  const ld = [...html.matchAll(/<script type="application\/ld\+json"[^>]*>([\s\S]*?)<\/script>/g)];
  if (ld.length === 0) errors.push(at('no JSON-LD'));
  else if (ld.length > 1) errors.push(at(`has ${ld.length} JSON-LD blocks, expected 1 graph`));
  else {
    try {
      const parsed = JSON.parse(ld[0][1]);
      if (!parsed['@graph']) errors.push(at('JSON-LD is not a @graph'));
      // Checked on the block rather than on the parsed object, so it covers every node type and
      // every depth without this rule having to know which helpers exist. A schema helper that
      // takes body text and forgets `plain()` fails here rather than in a rich result six weeks
      // from now.
      for (const [raw] of ld[0][1].matchAll(UNRESOLVED_LINK)) {
        errors.push(at(`link grammar reached JSON-LD unresolved: ${raw}`));
      }
    } catch (e) {
      errors.push(at(`JSON-LD does not parse: ${e.message}`));
    }
  }

  // Heading order. A page that jumps h2 to h4 has a hole in its outline.
  const levels = [...html.matchAll(/<h([1-4])[\s>]/gi)].map((m) => Number(m[1]));
  // The outline must open at the h1. Separate from the jump rule, which only checks increasing
  // steps.
  if (levels.length && levels[0] !== 1) {
    errors.push(at(`first heading is h${levels[0]}, expected the h1 to open the outline`));
  }
  for (let i = 1; i < levels.length; i += 1) {
    if (levels[i] - levels[i - 1] > 1) {
      warnings.push(at(`heading jumps from h${levels[i - 1]} to h${levels[i]}`));
      break;
    }
  }

  // Images need alt text. An empty alt is allowed and meaningful: it marks the image as
  // decorative. A missing attribute is not the same thing.
  for (const [, tag] of html.matchAll(/<img\s([^>]*)>/gi)) {
    if (!/\balt=/.test(tag)) errors.push(at(`<img> with no alt attribute: ${tag.slice(0, 70)}`));
  }

  const text = visibleText(html);
  for (const phrase of BANNED) {
    if (text.includes(phrase)) errors.push(at(`banned phrase in visible text: "${phrase}"`));
  }
  if (text.includes('—')) warnings.push(at('an em dash reached the rendered page'));
  for (const [raw] of text.matchAll(UNRESOLVED_LINK)) {
    errors.push(at(`link grammar reached the rendered page unresolved: ${raw}`));
  }

  // A page with almost no words is a page that will not rank and probably rendered wrong.
  // CJK text has no spaces between words; two characters count as one word.
  const wide = (text.match(WIDE_ALL) ?? []).length;
  const words = text.replace(WIDE_ALL, ' ').split(' ').filter(Boolean).length + Math.round(wide / 2);
  if (!isApp && !isShareShell && words < 250) errors.push(at(`only ${words} words of visible text`));
}

/**
 * Served text files that are not HTML, checked for em dashes only: `llms-full.txt` (what agents
 * read instead of the pages), `robots.txt` and `.well-known/security.txt`.
 *
 * Not listed: the sitemaps (URLs only) and `_headers` (host configuration, never served).
 */
const TEXT_ARTIFACTS = [
  'llms.txt',
  'llms-full.txt',
  'robots.txt',
  'openapi/v1.json',
  '.well-known/security.txt',
];

let artifactsScanned = 0;
for (const name of TEXT_ARTIFACTS) {
  let body;
  try {
    body = await readFile(join(dist, name), 'utf8');
  } catch (err) {
    // A missing artifact is a real failure, not a skip: every name in the list is emitted by
    // this build, so an ENOENT means a route stopped being generated and nothing else would say
    // so. Swallowing it is how a scan silently covers nothing while still printing a count.
    errors.push(`${name}: not in dist/, but this build is supposed to emit it (${err.code})`);
    continue;
  }
  artifactsScanned += 1;
  const dashes = (body.match(/—/g) ?? []).length;
  if (dashes > 0) warnings.push(`${name}: ${dashes} em dash(es) reached a served artifact`);
  // These files take `metaTitle` and `metaDescription`, neither of which accepts the grammar, so
  // this rule is here for the day one of them starts quoting a field that does. An agent reads
  // `llms-full.txt` INSTEAD of the pages, so a raw `[words](/path)` in it is read as a link that
  // resolves against nothing.
  for (const [raw] of body.matchAll(UNRESOLVED_LINK)) {
    errors.push(`${name}: link grammar reached a served artifact unresolved: ${raw}`);
  }
}

for (const w of warnings) process.stdout.write(`  warn  ${w}\n`);

if (errors.length) {
  process.stderr.write(`\ncheck-meta: ${errors.length} problem(s) across ${files.length} pages\n`);
  for (const e of errors) process.stderr.write(`  FAIL  ${e}\n`);
  process.exit(1);
}

process.stdout.write(
  `check-meta: ${files.length} pages, ${titles.size} unique titles, ${descriptions.size} unique descriptions, ${artifactsScanned} served text artifacts. OK\n`,
);
