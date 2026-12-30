/**
 * Deploy step, after the build: puts `lastmod` in the sitemap for each page whose text changed, and
 * writes `page-dates.json`, which the next deploy reads from the live site. The text of a page is its
 * Markdown copy (`scripts/markdown.mjs`). Blog posts keep the date of their frontmatter.
 *
 * A record that does not load stops the deploy: without it, every page would look new. Only a 404 is
 * the first run.
 *
 *   node scripts/sitemap-dates.mjs
 */
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { datePages, withDates } from '../src/lib/pageDates.ts';
import { copyPath } from '../src/lib/pageIndex.ts';

const RECORD = 'https://looptake.com/page-dates.json';
const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const sitemapFile = join(dist, 'sitemap-0.xml');

async function readRecord() {
  const response = await fetch(RECORD, { signal: AbortSignal.timeout(30_000) });
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`${RECORD} answered ${response.status}`);
  return response.json();
}

const sitemap = readFileSync(sitemapFile, 'utf8');
const paths = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map((match) => new URL(match[1]).pathname);
const hashes = {};
for (const path of paths) {
  const copy = join(dist, copyPath(path));
  if (existsSync(copy)) hashes[path] = createHash('sha256').update(readFileSync(copy)).digest('hex').slice(0, 16);
}

const before = await readRecord();
const today = new Date().toISOString().slice(0, 10);
const dates = datePages(hashes, before, today);
writeFileSync(sitemapFile, withDates(sitemap, (path) => dates[path]?.date));
writeFileSync(join(dist, 'page-dates.json'), `${JSON.stringify(dates)}\n`);

const changed = before ? Object.keys(dates).filter((path) => before[path]?.hash !== dates[path].hash) : [];
process.stdout.write(`sitemap-dates: ${paths.length} pages, ${changed.length} changed${before ? '' : ' (first record)'}\n`);
for (const path of changed) process.stdout.write(`  ${path}\n`);
