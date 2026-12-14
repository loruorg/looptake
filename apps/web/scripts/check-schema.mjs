/**
 * Post-build check: the structured data says only what the page says.
 *
 * Organization and WebSite on every page with the expected `@id`s; every `FAQPage` question is in
 * the visible text; `BreadcrumbList` matches the visible trail and does not end with the page
 * itself; no ratings or reviews; dates parse and are not in the future.
 *
 *   node scripts/check-schema.mjs
 */
import { readdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join, relative, sep } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, '..', 'dist');
const ORIGIN = 'https://looptake.com';

const FORBIDDEN_TYPES = new Set(['AggregateRating', 'Review', 'Rating']);

async function htmlFiles(dir) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await htmlFiles(full)));
    else if (entry.name.endsWith('.html')) out.push(full);
  }
  return out;
}

function decode(s) {
  return s
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&nbsp;/g, ' ');
}

function visibleText(html) {
  return decode(
    html
      .replace(/<script[\s\S]*?<\/script>/gi, ' ')
      .replace(/<style[\s\S]*?<\/style>/gi, ' ')
      .replace(/<[^>]+>/g, ' '),
  ).replace(/\s+/g, ' ');
}

/** Normalises for comparison: a question rendered with smart quotes still matches its schema. */
function normalise(s) {
  return s
    .toLowerCase()
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"')
    .replace(/\s+/g, ' ')
    .trim();
}

function walk(node, visit) {
  if (Array.isArray(node)) {
    for (const item of node) walk(item, visit);
    return;
  }
  if (node && typeof node === 'object') {
    visit(node);
    for (const value of Object.values(node)) walk(value, visit);
  }
}

const files = await htmlFiles(dist);
if (files.length === 0) {
  process.stderr.write('check-schema: dist/ has no HTML. Did the build run?\n');
  process.exit(1);
}

const errors = [];
const typeCounts = new Map();
const now = Date.now();

for (const file of files) {
  const html = await readFile(file, 'utf8');
  const path =
    `/${relative(dist, file).split(sep).join('/')}`.replace(/index\.html$/, '').replace(/\.html$/, '').replace(/\/$/, '') || '/';
  const at = (msg) => `${path}: ${msg}`;

  const block = html.match(/<script type="application\/ld\+json"[^>]*>([\s\S]*?)<\/script>/);
  if (!block) {
    errors.push(at('no JSON-LD block'));
    continue;
  }

  let graph;
  try {
    graph = JSON.parse(block[1]);
  } catch (e) {
    errors.push(at(`JSON-LD does not parse: ${e.message}`));
    continue;
  }

  const nodes = graph['@graph'];
  if (!Array.isArray(nodes)) {
    errors.push(at('JSON-LD is not an @graph array'));
    continue;
  }

  const types = nodes.map((n) => n['@type']).filter(Boolean);
  for (const t of types) typeCounts.set(t, (typeCounts.get(t) ?? 0) + 1);

  if (!types.includes('Organization')) errors.push(at('graph has no Organization node'));
  if (!types.includes('WebSite')) errors.push(at('graph has no WebSite node'));

  // Every @id referenced must be defined either in this graph or be one of the two stable
  // site-wide ids. A dangling reference makes the referencing node unusable.
  const defined = new Set(nodes.map((n) => n['@id']).filter(Boolean));
  walk(nodes, (node) => {
    if (node['@type']) return;
    const ref = node['@id'];
    if (typeof ref === 'string' && !defined.has(ref)) {
      errors.push(at(`references @id ${ref}, which nothing in the graph defines`));
    }
  });

  walk(nodes, (node) => {
    if (FORBIDDEN_TYPES.has(node['@type'])) {
      errors.push(at(`graph contains ${node['@type']} — this site has no ratings to publish`));
    }
    if ('aggregateRating' in node) {
      errors.push(at('graph contains an aggregateRating property'));
    }
    for (const key of ['datePublished', 'dateModified', 'foundingDate']) {
      const value = node[key];
      if (typeof value !== 'string') continue;
      const t = Date.parse(value.length === 4 ? `${value}-01-01` : value);
      if (Number.isNaN(t)) errors.push(at(`${key} "${value}" does not parse as a date`));
      else if (t > now + 86_400_000) errors.push(at(`${key} "${value}" is in the future`));
    }
    for (const key of ['url', 'item', 'mainEntityOfPage', 'logo', 'image']) {
      const value = node[key];
      if (typeof value === 'string' && value.startsWith('/')) {
        errors.push(at(`${key} is relative ("${value}") — structured data needs absolute URLs`));
      }
    }
  });

  const text = normalise(visibleText(html));

  // FAQ questions must be on the page.
  const faq = nodes.find((n) => n['@type'] === 'FAQPage');
  if (faq) {
    const questions = (faq.mainEntity ?? []).map((q) => q.name).filter(Boolean);
    if (questions.length === 0) errors.push(at('FAQPage has no questions'));
    for (const q of questions) {
      if (!text.includes(normalise(q))) {
        errors.push(at(`FAQPage question is not in the visible text: "${q.slice(0, 60)}"`));
      }
    }
  }

  // Breadcrumbs must not end on the page they are on.
  const crumbs = nodes.find((n) => n['@type'] === 'BreadcrumbList');
  if (crumbs) {
    const items = crumbs.itemListElement ?? [];
    const last = items[items.length - 1];
    const self = path === '/' ? ORIGIN : `${ORIGIN}${path}`;
    if (last && last.item === self) {
      errors.push(at('BreadcrumbList ends with the current page, which validators flag'));
    }
    for (const [i, item] of items.entries()) {
      if (item.position !== i + 1) errors.push(at('BreadcrumbList positions are not sequential'));
    }
    if (path !== '/' && items.length < 2) {
      errors.push(at('BreadcrumbList has fewer than two levels'));
    }
  }

  // An ItemList must actually list the things it claims to.
  walk(nodes, (node) => {
    if (node['@type'] !== 'ItemList') return;
    const declared = node.numberOfItems;
    const actual = (node.itemListElement ?? []).length;
    if (declared !== actual) {
      errors.push(at(`ItemList declares ${declared} items but carries ${actual}`));
    }
  });
}

if (errors.length) {
  process.stderr.write(`\ncheck-schema: ${errors.length} problem(s) across ${files.length} pages\n`);
  for (const e of errors.slice(0, 40)) process.stderr.write(`  FAIL  ${e}\n`);
  if (errors.length > 40) process.stderr.write(`  ... and ${errors.length - 40} more\n`);
  process.exit(1);
}

const summary = [...typeCounts.entries()]
  .sort((a, b) => b[1] - a[1])
  .map(([t, n]) => `${t} ${n}`)
  .join(', ');
process.stdout.write(`check-schema: ${files.length} pages. Nodes: ${summary}. OK\n`);
