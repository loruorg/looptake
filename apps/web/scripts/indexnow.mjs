/**
 * Deploy step, after the deploy: tells the search engines that read IndexNow which pages are new,
 * changed or gone. It compares the page record of the build (`scripts/sitemap-dates.mjs`) with the
 * one that was live before.
 *
 *   node scripts/indexnow.mjs BEFORE.json
 */
import { readFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { changedPages } from '../src/lib/pageDates.ts';

const SITE = 'https://looptake.com';
/** Public by design: the site serves it at `/<key>.txt`. */
const KEY = '4c584567f974ccd6eea85aa5783e4b2d';

const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const read = async (path) => JSON.parse(await readFile(path, 'utf8'));

const [file] = process.argv.slice(2);
if (!file) throw new Error('Give the page record that was live before the deploy: node scripts/indexnow.mjs BEFORE.json');
const pages = changedPages(await read(file), await read(join(dist, 'page-dates.json')));
if (pages.length === 0) {
  process.stdout.write('indexnow: no page changed\n');
} else {
  const response = await fetch('https://api.indexnow.org/indexnow', {
    method: 'POST',
    headers: { 'content-type': 'application/json; charset=utf-8' },
    body: JSON.stringify({
      host: new URL(SITE).host,
      key: KEY,
      keyLocation: `${SITE}/${KEY}.txt`,
      urlList: pages.map((path) => new URL(path, SITE).href),
    }),
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`IndexNow answered ${response.status} for ${pages.length} pages`);
  process.stdout.write(`indexnow: sent ${pages.length} pages\n`);
}
