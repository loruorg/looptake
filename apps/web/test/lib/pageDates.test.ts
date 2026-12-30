/** The dates in the sitemap: what counts as a change, and where `lastmod` goes. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { changedPages, datePages, withDates } from '../../src/lib/pageDates';

const BEFORE = { '/a': { hash: '1', date: '2026-01-01' }, '/b': { hash: '2', date: '2026-01-01' }, '/c': { hash: '3', date: null } };

test('a page with the same text keeps its date, a changed or new page gets today', () => {
  assert.deepEqual(datePages({ '/a': '1', '/b': 'x', '/c': '3', '/new': '9' }, BEFORE, '2026-02-02'), {
    '/a': { hash: '1', date: '2026-01-01' },
    '/b': { hash: 'x', date: '2026-02-02' },
    '/c': { hash: '3', date: null },
    '/new': { hash: '9', date: '2026-02-02' },
  });
});

test('the first record claims no date', () => {
  assert.deepEqual(datePages({ '/a': '1' }, null, '2026-02-02'), { '/a': { hash: '1', date: null } });
});

test('new, changed and gone pages are sent, and every page when nothing was known', () => {
  const after = datePages({ '/a': '1', '/b': 'x', '/new': '9' }, BEFORE, '2026-02-02');
  assert.deepEqual(changedPages(BEFORE, after), ['/b', '/new', '/c']);
  assert.deepEqual(changedPages(null, after), ['/a', '/b', '/new']);
  assert.deepEqual(changedPages(after, after), []);
});

test('lastmod follows loc, and an address with its own date keeps it', () => {
  const xml =
    '<urlset><url><loc>https://looptake.com/a</loc><xhtml:link href="x"/></url>' +
    '<url><loc>https://looptake.com/blog/p</loc><lastmod>2025-05-05</lastmod></url>' +
    '<url><loc>https://looptake.com/c</loc></url></urlset>';
  const dates: Record<string, string | null> = { '/a': '2026-01-01', '/blog/p': '2026-01-01', '/c': null };
  assert.equal(
    withDates(xml, (path) => dates[path]),
    '<urlset><url><loc>https://looptake.com/a</loc><lastmod>2026-01-01</lastmod><xhtml:link href="x"/></url>' +
      '<url><loc>https://looptake.com/blog/p</loc><lastmod>2025-05-05</lastmod></url>' +
      '<url><loc>https://looptake.com/c</loc></url></urlset>',
  );
});
