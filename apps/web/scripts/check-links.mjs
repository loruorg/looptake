/**
 * Post-build check: the site's link graph. Fails on broken internal links, orphan pages, hubs
 * that list fewer children than `src/data/nav.ts` declares, and assets a page references but
 * `dist/` lacks.
 *
 *   node scripts/check-links.mjs
 */
import { readdir, readFile, access } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join, relative, sep } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const dist = join(web, 'dist');
const ORIGIN = 'https://looptake.com';

/** Paths that are real but are not built HTML: generated text files and API routes. */
const NON_HTML_ROUTES = new Set(['/llms.txt', '/llms-full.txt', '/robots.txt', '/openapi/v1.json']);

/** Pages that stand in for a token URL: no page links to them and they carry no nav. */
const TOKEN_PAGES = new Set(['/review', '/report', '/s', '/embed']);

/**
 * Paths with no page in `dist/` by design. `/api/*` is another origin in production. Each entry
 * needs a reason.
 */
const EXTERNAL_PREFIXES = ['/api/'];

async function htmlFiles(dir) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await htmlFiles(full)));
    else if (entry.name.endsWith('.html')) out.push(full);
  }
  return out;
}

function urlPathOf(file) {
  const rel = relative(dist, file).split(sep).join('/');
  const stripped = rel.replace(/index\.html$/, '').replace(/\.html$/, '');
  const path = `/${stripped}`.replace(/\/$/, '');
  return path === '' ? '/' : path;
}

async function exists(p) {
  try {
    await access(p);
    return true;
  } catch {
    return false;
  }
}

const files = await htmlFiles(dist);
if (files.length === 0) {
  process.stderr.write('check-links: dist/ has no HTML. Did the build run?\n');
  process.exit(1);
}

const built = new Set(files.map(urlPathOf));
const errors = [];
/** path -> how many other pages link to it. */
const inbound = new Map([...built].map((p) => [p, 0]));
/** path -> how many internal links it emits. */
const outbound = new Map();

for (const file of files) {
  const html = await readFile(file, 'utf8');
  const from = urlPathOf(file);
  let outCount = 0;

  for (const [, href] of html.matchAll(/<a\b[^>]*\bhref="([^"]+)"/gi)) {
    if (/^(https?:|mailto:|tel:|#)/i.test(href)) continue;

    const clean = href.split('#')[0].split('?')[0].replace(/\/$/, '') || '/';
    if (NON_HTML_ROUTES.has(clean)) continue;
    if (EXTERNAL_PREFIXES.some((p) => clean.startsWith(p))) continue;
    if (!clean.startsWith('/')) {
      errors.push(`${from}: relative link "${href}" — every internal link must be root-relative`);
      continue;
    }

    outCount += 1;
    // A download from `public/` (a template file), not a page: it must be in dist/.
    if (/\.(json|txt|csv|zip)$/i.test(clean)) {
      if (!(await exists(join(dist, clean)))) errors.push(`${from}: links to ${clean}, which is not in dist/`);
      continue;
    }
    if (!built.has(clean)) {
      errors.push(`${from}: links to ${clean}, which was not built`);
      continue;
    }
    if (clean !== from) inbound.set(clean, (inbound.get(clean) ?? 0) + 1);
  }

  outbound.set(from, outCount);

  // Assets referenced from the document must exist on disk.
  const assets = [
    ...[...html.matchAll(/<link\b[^>]*\bhref="(\/[^"]+)"/gi)].map((m) => m[1]),
    ...[...html.matchAll(/<img\b[^>]*\bsrc="(\/[^"]+)"/gi)].map((m) => m[1]),
    ...[...html.matchAll(/<meta\b[^>]*\bcontent="(https:\/\/looptake\.com\/[^"]+\.(?:png|jpg|svg|webp))"/gi)].map(
      (m) => m[1].replace(ORIGIN, ''),
    ),
  ];
  for (const asset of new Set(assets)) {
    const clean = asset.split('?')[0];
    if (clean.startsWith('/_astro/')) continue; // hashed and emitted by the bundler
    if (NON_HTML_ROUTES.has(clean)) continue;
    if (clean.endsWith('.xml')) continue; // sitemap, written after this check in some orders
    if (!(await exists(join(dist, clean)))) {
      errors.push(`${from}: references ${clean}, which is not in dist/`);
    }
  }
}

// ── orphans ───────────────────────────────────────────────────────────────
//
// Every page but the home page must be linked from at least one other page.
for (const [path, count] of inbound) {
  if (path === '/') continue;
  if (path.startsWith('/app')) continue; // reached from the nav, which is on every page anyway
  // `/404` and its translations (`/ja/404`) are reached only by unmatched requests; they are still
  // held to the outbound floor below.
  if (path === '/404' || /^\/[a-z-]+\/404$/.test(path)) continue;
  // `/review`, `/report`, `/s` and `/embed` are reached only by minted token links (rewritten by
  // `public/_redirects` or served by the site worker). A tokenless link would only show an error,
  // and they stay out of the sitemap.
  if (TOKEN_PAGES.has(path)) continue;
  if (count === 0) errors.push(`${path}: ORPHAN — no page on the site links to it`);
}

// ── thin pages in the link graph ──────────────────────────────────────────
//
// A page below the floor rendered without its layout; the shared header and footer clear it.
for (const [path, count] of outbound) {
  // `/app` screens use `App.astro`, which has no marketing nav or footer, so they are exempt.
  if (path.startsWith('/app')) continue;
  // The token pages have no nav by design (the reader has no account), so they are exempt.
  if (TOKEN_PAGES.has(path)) continue;
  if (count < 10) errors.push(`${path}: only ${count} internal links — did the layout render?`);
}

// ── hub completeness ──────────────────────────────────────────────────────
//
// Every hub in src/data/nav.ts must be built with the children it declares and link to all of them.
const navSource = await readFile(join(web, 'src', 'data', 'nav.ts'), 'utf8');
const hubBlock = navSource.match(/export const HUBS[\s\S]*?\n\];/);
const publishedPosts = async () => {
  const folder = join(web, 'src', 'content', 'blog');
  const files = (await readdir(folder)).filter((name) => name.endsWith('.md'));
  const posts = await Promise.all(files.map((name) => readFile(join(folder, name), 'utf8')));
  return posts.filter((post) => !/^draft:\s*true\s*$/m.test(post.split('\n---')[0])).length;
};
if (hubBlock) {
  for (const [, path, expected] of hubBlock[0].matchAll(
    /path:\s*'([^']+)'[\s\S]*?expected:\s*(\d+|'posts')/g,
  )) {
    const want = expected === "'posts'" ? await publishedPosts() : Number(expected);
    const children = [...built].filter((p) => p.startsWith(`${path}/`));
    if (!built.has(path)) {
      errors.push(`hub ${path}: the hub page itself was not built`);
      continue;
    }
    if (children.length !== want) {
      errors.push(`hub ${path}: built ${children.length} children, nav.ts declares ${want}`);
    }
    const hubHtml = await readFile(
      join(dist, path === '/' ? 'index.html' : `${path.slice(1)}.html`),
      'utf8',
    ).catch(() => '');
    const missing = children.filter((c) => !hubHtml.includes(`href="${c}"`));
    if (missing.length) {
      errors.push(`hub ${path}: does not link to ${missing.length} of its children, e.g. ${missing[0]}`);
    }
  }
}

// ── redirects: every 301 in public/_redirects must land on a built page or a file of dist/ ──
//
// A rule with `:splat` must have built pages under its target. Another site is not checked.
const redirects = await readFile(join(web, 'public', '_redirects'), 'utf8');
// Cloudflare refuses the deploy above these limits, and counts every rule after the first wildcard as
// dynamic. Neither the dry run nor `wrangler dev` checks this.
const rules = redirects.split('\n').map((line) => line.trim()).filter((line) => line && !line.startsWith('#'));
const firstDynamic = rules.findIndex((rule) => /[*:]/.test(rule.split(/\s+/)[0]));
const dynamicRules = firstDynamic < 0 ? 0 : rules.length - firstDynamic;
if (dynamicRules > 100) errors.push(`_redirects: ${dynamicRules} rules from the first wildcard on, and Cloudflare takes 100. Put the wildcard rules last.`);
if (rules.length - dynamicRules > 2000) errors.push(`_redirects: ${rules.length - dynamicRules} static rules, and Cloudflare takes 2,000.`);
for (const line of redirects.split('\n')) {
  const parts = line.trim().split(/\s+/);
  if (parts.length !== 3 || parts[0].startsWith('#') || parts[2] !== '301') continue;
  const [from, to] = parts;
  const clean = to.replace(/\/$/, '') || '/';
  const lands = to.startsWith('https://')
    ? true
    : to.endsWith('/:splat')
      ? [...built].some((page) => page.startsWith(to.slice(0, -':splat'.length)))
      : built.has(clean) || (/\.\w+$/.test(clean) && (await exists(join(dist, clean))));
  if (!lands) errors.push(`_redirects: ${from} -> ${to}, which was not built`);
  if (!from.includes('*') && built.has(from)) errors.push(`_redirects: ${from} is redirected but still built`);
}

if (errors.length) {
  process.stderr.write(`\ncheck-links: ${errors.length} problem(s) across ${files.length} pages\n`);
  for (const e of errors.slice(0, 60)) process.stderr.write(`  FAIL  ${e}\n`);
  if (errors.length > 60) process.stderr.write(`  ... and ${errors.length - 60} more\n`);
  process.exit(1);
}

const totalLinks = [...outbound.values()].reduce((a, b) => a + b, 0);
process.stdout.write(
  `check-links: ${files.length} pages, ${totalLinks} internal links, 0 broken, 0 orphans. OK\n`,
);
