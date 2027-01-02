/**
 * The Markdown copies and the 404 answers, with a map in place of the static files.
 *
 *     node --test
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { forReader, wantsMarkdown, withSimilar, type Assets } from '../src/readers.ts';
import { pageIndex, similarPages, namedPath } from '../../../apps/web/src/lib/pageIndex.ts';

const PAGES = pageIndex([
  { path: '/', title: 'Open-source AI video studio', line: 'The studio.' },
  { path: '/pricing', title: 'Looptake pricing', line: 'The plans.' },
  { path: '/tiktok-to-mp3', title: 'TikTok to MP3', line: 'Audio from a clip.' },
  { path: '/use-cases/ai-music-video', title: 'AI music video maker', line: 'Cuts on the beat.' },
  { path: '/use-cases/ai-series', title: 'AI series', line: 'One cast.' },
  { path: '/developers/docs/webhooks', title: 'Webhooks: events and signatures', line: 'Signed events.' },
  { path: '/developers/docs/mcp', title: 'MCP server', line: 'Tools for agents.' },
  { path: '/blog/how-to-make-an-ai-music-video', title: 'How to make an AI music video', line: 'A guide.' },
]);

const NOT_FOUND =
  '<h1>Page not found</h1><!--similar--><a href="/faq">FAQ</a><!--/similar--><template data-similar-card data-astro-cid-x><a href="/">%title%</a><p>%line%</p></template>';

const FILES: Record<string, string> = {
  '/': '<main>home</main>',
  '/index.md': '# Home',
  '/pricing': '<main>pricing</main>',
  '/pricing.md': '# Pricing',
  '/page-index.json': JSON.stringify(PAGES),
};
const MOVED: Record<string, string> = { '/plans': '/pricing', '/open-source': '/developers/docs/webhooks', '/code': 'https://github.com/looptake/looptake' };

const assets: Assets = {
  async fetch(request) {
    const { pathname } = new URL(request.url);
    // As the assets binding does: a rule is followed unless the request says not to.
    const moved = MOVED[pathname];
    if (moved?.startsWith('/') && request.redirect === 'follow') return assets.fetch(new Request(new URL(moved, request.url)));
    if (MOVED[pathname]) return new Response(null, { status: 301, headers: { location: MOVED[pathname] } });
    if (pathname.length > 1 && pathname.endsWith('/') && FILES[pathname.slice(0, -1)]) return new Response(null, { status: 307, headers: { location: pathname.slice(0, -1) } });
    const file = FILES[pathname];
    const type = pathname.endsWith('.json') ? 'application/json' : pathname.endsWith('.md') ? 'text/markdown' : 'text/html';
    return file === undefined
      ? new Response(NOT_FOUND, { status: 404, headers: { 'content-type': 'text/html', etag: '"x"', 'cache-control': 'public, max-age=31536000, immutable' } })
      : new Response(file, { headers: { 'content-type': type } });
  },
};

async function get(path: string, accept = '*/*', method = 'GET'): Promise<Response> {
  const request = new Request(`https://looptake.com${path}`, { method, headers: { accept }, redirect: 'manual' });
  return forReader(request, await assets.fetch(request), assets);
}
const BROWSER = 'text/html,application/xhtml+xml,*/*;q=0.8';

test('a client that names Markdown gets the copy, a browser gets the page', async () => {
  assert.equal(wantsMarkdown('text/markdown, text/html;q=0.9'), true);
  assert.equal(wantsMarkdown('text/html, text/markdown;q=0.5'), false);
  assert.equal(wantsMarkdown(BROWSER), false);
  const copy = await get('/pricing', 'text/markdown, */*');
  assert.equal(await copy.text(), '# Pricing');
  assert.equal(copy.headers.get('content-type'), 'text/markdown; charset=utf-8');
  assert.equal(copy.headers.get('link'), '<https://looptake.com/pricing>; rel="canonical"');
  const page = await get('/pricing', BROWSER);
  assert.equal(await page.text(), '<main>pricing</main>');
  assert.equal(page.headers.get('vary'), 'Accept');
});

test('the copy of the home page names the home page as canonical', async () => {
  const copy = await get('/index.md');
  assert.equal(copy.headers.get('link'), '<https://looptake.com/>; rel="canonical"');
  assert.equal(copy.headers.get('content-type'), 'text/markdown; charset=utf-8');
});

test('a last slash is a permanent move', async () => {
  const moved = await get('/pricing/');
  assert.equal(moved.status, 308);
  assert.equal(moved.headers.get('location'), '/pricing');
});

test('an address never leads to another site', async () => {
  for (const path of ['/%5Cexample.com/Pricing', '/%5C%5Cexample.com/pricing.html', '/%09/example.com/Pricing', '/%2Fexample.com/PRICING.md', '/%5C%5B/Pricing']) {
    const answer = await get(path, BROWSER);
    const location = answer.headers.get('location');
    assert.ok(location === null || new URL(location, 'https://looptake.com').origin === 'https://looptake.com', `${path} goes to ${location}`);
  }
});

test('a long run of slashes is answered at once', async () => {
  const start = performance.now();
  assert.equal((await get(`/${'%2F'.repeat(100_000)}x`)).status, 404);
  assert.ok(performance.now() - start < 1000);
});

test('an address in other words goes to its page, and its .md form to the copy', async () => {
  const cases: [string, string][] = [
    ['/Pricing.html', '/pricing'],
    ['/PRICING.md', '/pricing.md'],
    ['/plans.md', '/pricing.md'],
    ['/plans/', '/pricing'],
    ['/open-source.md', '/developers/docs/webhooks.md'],
    ['/docs/webhooks', '/developers/docs/webhooks'],
    ['/webhooks.md', '/developers/docs/webhooks.md'],
    ['/ai-music-video-generator', '/use-cases/ai-music-video'],
    ['/music-video-maker', '/use-cases/ai-music-video'],
  ];
  for (const [from, to] of cases) {
    const moved = await get(from);
    assert.equal(moved.status, 301, from);
    assert.equal(moved.headers.get('location'), `https://looptake.com${to}`, from);
  }
  assert.equal((await get('/code.md')).headers.get('location'), 'https://github.com/looptake/looptake');
});

test('the order around "to" counts', () => {
  assert.equal(namedPath(PAGES, '/convert/tiktok-to-mp3'), '/tiktok-to-mp3');
  assert.equal(namedPath(PAGES, '/mp3-to-tiktok'), undefined);
});

test('a program gets the closest pages as Markdown with status 404', async () => {
  const answer = await get('/docs/webhook-signatures-zebra');
  assert.equal(answer.status, 404);
  assert.equal(answer.headers.get('cache-control'), 'no-store');
  const text = await answer.text();
  assert.match(text, /\(https:\/\/looptake\.com\/developers\/docs\/webhooks\.md\): Signed events\./);
  assert.match(text, /No page is about: zebra\./);
  assert.match(text, /https:\/\/looptake\.com\/llms\.txt/);
});

test('a browser gets the closest pages in the 404 page', async () => {
  const answer = await get('/webhook-signatures-zebra', BROWSER);
  assert.equal(answer.status, 404);
  assert.equal(answer.headers.get('etag'), null);
  const html = await answer.text();
  assert.match(html, /<!--similar--><a href="\/developers\/docs\/webhooks">/);
  assert.doesNotMatch(html.replace(/<template[\s\S]*/, ''), /FAQ/);
  assert.match(await (await get('/zebra', BROWSER)).text(), /FAQ/);
});

test('titles are escaped in the 404 page', () => {
  const html = withSimilar(NOT_FOUND, [{ path: '/a', title: '<b>&"', line: '$1' }]);
  assert.match(html, /<a href="\/a">&lt;b&gt;&amp;&quot;<\/a><p>\$1<\/p>/);
});

test('a missing data file answers JSON, a missing script a short text, and neither is cached', async () => {
  const data = await get('/api-docs.json');
  assert.equal(data.status, 404);
  const body = (await data.json()) as { error: { type: string }; files: { openapi: string } };
  assert.equal(body.error.type, 'not_found');
  assert.equal(body.files.openapi, 'https://looptake.com/openapi/v1.json');
  assert.equal((body as { mcp?: string }).mcp, 'https://looptake.com/mcp');
  for (const accept of ['*/*', BROWSER]) {
    const script = await get('/_astro/none.js', accept);
    assert.equal(script.status, 404);
    assert.equal(script.headers.get('cache-control'), 'no-store');
  }
});

test('HEAD has the status and no body', async () => {
  const answer = await get('/docs/webhook-signatures-zebra', '*/*', 'HEAD');
  assert.equal(answer.status, 404);
  assert.equal(await answer.text(), '');
});

test('a misspelled word still finds its page, a number alone does not', () => {
  assert.equal(similarPages(PAGES, '/webhoks-guide-x').pages[0]?.path, '/developers/docs/webhooks');
  assert.deepEqual(similarPages(PAGES, '/2027').pages, []);
});
