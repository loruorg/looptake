/**
 * The client against a stub `fetch`: no network, no server.
 *
 *     node --test
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import Looptake, { API_BASE, ENDPOINTS, LooptakeError, LooptakeTimeoutError, retryAfterMs } from '../src/index.js';

const KEY = 'lt_test_sdk000000000000000000000000';
const BASE = 'https://api.test/api/v1';

/**
 * A stub fetch that answers from a queue, one entry per call, and records every request. An entry
 * is `[status, body, headers?]`, or an Error to throw.
 */
function stub(...answers) {
  const calls = [];
  const fetch = async (url, init) => {
    calls.push({ url: new URL(url), method: init.method, headers: init.headers, body: init.body && JSON.parse(init.body) });
    const next = answers.shift();
    if (!next) throw new Error(`unexpected request ${init.method} ${url}`);
    if (next instanceof Error) throw next;
    const [status, body, headers = {}] = next;
    const text = typeof body === 'string' ? body : JSON.stringify(body);
    return new Response(text, { status, headers: { 'content-type': 'application/json', ...headers } });
  };
  return { fetch, calls };
}

const client = (fetch, options = {}) => new Looptake({ apiKey: KEY, baseUrl: BASE, fetch, ...options });
const ok = (data, extra = {}) => ({ success: true, data, ...extra });
const fail = (type, message) => ({ success: false, error: { type, message } });
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

const RUN = 'run-1';
const run = (status) => ({ id: RUN, status, items: [] });

test('the default base URL is the API', () => {
  assert.equal(API_BASE, 'https://looptake.com/api/v1');
});

test('every endpoint is a function on the client', () => {
  const c = client(stub().fetch);
  for (const name of Object.keys(ENDPOINTS)) {
    const fn = name.split('.').reduce((node, part) => node?.[part], c);
    assert.equal(typeof fn, 'function', name);
  }
  assert.ok(Object.keys(ENDPOINTS).length > 100);
  assert.equal(ENDPOINTS['lab.runs.create'].path, '/lab/runs');
  assert.equal(ENDPOINTS['models.quote'].path, '/models/quote');
});

test('lab.runs.create posts JSON with the key and a random Idempotency-Key', async () => {
  const s = stub([202, ok(run('queued'))]);
  const data = await client(s.fetch).lab.runs.create({ kind: 'video', models: ['bytedance/seedance-2.5'], seed: undefined });
  assert.deepEqual(data, run('queued'));
  const [call] = s.calls;
  assert.equal(call.method, 'POST');
  assert.equal(call.url.href, `${BASE}/lab/runs`);
  assert.equal(call.headers.Authorization, `Bearer ${KEY}`);
  assert.equal(call.headers['Content-Type'], 'application/json');
  assert.match(call.headers['Idempotency-Key'], UUID);
  assert.deepEqual(call.body, { kind: 'video', models: ['bytedance/seedance-2.5'] }, 'undefined fields are dropped');
});

test('reads send no body and no Idempotency-Key', async () => {
  const s = stub([200, ok(run('running'))]);
  await client(s.fetch).lab.runs.get(RUN);
  const [call] = s.calls;
  assert.equal(call.method, 'GET');
  assert.equal(call.url.pathname, `/api/v1/lab/runs/${RUN}`);
  assert.equal(call.body, undefined);
  assert.equal(call.headers['Idempotency-Key'], undefined);
});

test('query parameters skip undefined and repeat arrays', async () => {
  const s = stub([200, ok({ models: [] })], [200, ok([])]);
  const c = client(s.fetch);
  await c.models.list({ kind: 'video', tag: undefined });
  assert.equal(s.calls[0].url.search, '?kind=video');
  await c.trends.list({ platform: 'tiktok', page: 2 });
  assert.equal(s.calls[1].url.searchParams.get('page'), '2');
});

test('a path id is encoded and must be a string', async () => {
  const s = stub([200, ok({})]);
  await client(s.fetch).lab.runs.get('a/b');
  assert.equal(s.calls[0].url.pathname, '/api/v1/lab/runs/a%2Fb');
  await assert.rejects(client(s.fetch).lab.runs.get(), TypeError);
});

test('a paginated endpoint returns data and pagination', async () => {
  const pagination = { total: 3, page: 1, limit: 2, pages: 2 };
  const s = stub([200, ok([run('failed')], { pagination })]);
  const page = await client(s.fetch).lab.runs.list({ limit: 2 });
  assert.deepEqual(page, { data: [run('failed')], pagination });
});

test('models.quote sends its body and returns data', async () => {
  const quote = { model: 'vendor/video-model', tier: '480p', priceIsEstimate: false, usage: { lane: 'metered', credits: 42, moreLikeThis: 121, costUsd: null } };
  const s = stub([200, ok(quote)]);
  assert.deepEqual(await client(s.fetch).models.quote({ model: quote.model, seconds: 4 }), quote);
  assert.deepEqual(s.calls[0].body, { model: quote.model, seconds: 4 });
});

test('a CSV endpoint returns text', async () => {
  const s = stub([200, 'date,views\n2026-09-01,10\n', { 'content-type': 'text/csv' }]);
  assert.equal(await client(s.fetch).analytics.export(), 'date,views\n2026-09-01,10\n');
});

test('an error carries the API type, status and message', async () => {
  const s = stub([402, fail('usage_limit_reached', 'This month cannot cover every item.')]);
  const err = await client(s.fetch).lab.runs.create({ kind: 'video', models: ['m'] }).catch((e) => e);
  assert.ok(err instanceof LooptakeError);
  assert.equal(err.type, 'usage_limit_reached');
  assert.equal(err.status, 402);
  assert.equal(err.message, 'This month cannot cover every item.');
  assert.equal(err.endpoint, 'lab.runs.create');
  assert.equal(s.calls.length, 1, 'a 402 is not retried');
});

test('a body that is not the envelope gets the type of its status', async () => {
  const s = stub([404, '<html>not here</html>']);
  const err = await client(s.fetch, { maxRetries: 0 }).lab.runs.get(RUN).catch((e) => e);
  assert.equal(err.type, 'not_found');
  assert.equal(err.body, '<html>not here</html>');
});

test('429 rate_limited waits for Retry-After and keeps the Idempotency-Key', async () => {
  const s = stub([429, fail('rate_limited', 'Slow down.'), { 'retry-after': '0' }], [202, ok(run('queued'))]);
  const data = await client(s.fetch).lab.runs.create({ kind: 'image', models: ['m'] }, { idempotencyKey: 'k-1' });
  assert.equal(data.status, 'queued');
  assert.equal(s.calls.length, 2);
  assert.equal(s.calls[0].headers['Idempotency-Key'], 'k-1');
  assert.equal(s.calls[1].headers['Idempotency-Key'], 'k-1');
});

test('429 rate_limited is retried for a write without a key, since nothing ran', async () => {
  const s = stub([429, fail('rate_limited', 'Slow down.'), { 'retry-after': '0' }], [201, ok({ id: 'w' })]);
  assert.deepEqual(await client(s.fetch).workspaces.create({ name: 'Northwind', websiteUrl: 'https://example.com' }), { id: 'w' });
});

test('a Retry-After past five minutes is thrown, not slept through', async () => {
  const s = stub([429, fail('rate_limited', 'Slow down.'), { 'retry-after': '3600' }]);
  const err = await client(s.fetch).lab.runs.get(RUN).catch((e) => e);
  assert.equal(err.type, 'rate_limited');
  assert.equal(err.retryAfterMs, 3_600_000);
  assert.equal(s.calls.length, 1);
});

test('429 usage_limit_reached is not retried', async () => {
  const s = stub([429, fail('usage_limit_reached', 'Quota.'), { 'retry-after': '0' }]);
  const err = await client(s.fetch).me.get().catch((e) => e);
  assert.equal(err.type, 'usage_limit_reached');
  assert.equal(s.calls.length, 1);
});

test('a 5xx is retried for a read and for a keyed write, not for an unkeyed write', async () => {
  const read = stub([503, fail('internal_error', 'Down.')], [200, ok(run('running'))]);
  assert.equal((await client(read.fetch).lab.runs.get(RUN)).status, 'running');
  assert.equal(read.calls.length, 2);

  const keyed = stub([500, fail('internal_error', 'Down.')], [202, ok(run('queued'))]);
  await client(keyed.fetch).lab.runs.create({ kind: 'video', models: ['m'] });
  assert.equal(keyed.calls.length, 2);
  assert.equal(keyed.calls[0].headers['Idempotency-Key'], keyed.calls[1].headers['Idempotency-Key']);

  const unkeyed = stub([500, fail('internal_error', 'Down.')]);
  await assert.rejects(client(unkeyed.fetch).workspaces.create({ name: 'N', websiteUrl: 'https://example.com' }), LooptakeError);
  assert.equal(unkeyed.calls.length, 1);
});

test('a network error is retried for a read', async () => {
  const s = stub(new TypeError('fetch failed'), [200, ok({ models: [] })]);
  assert.deepEqual(await client(s.fetch).models.list(), { models: [] });
});

test('maxRetries bounds the attempts', async () => {
  const s = stub([503, 'down'], [503, 'down']);
  const err = await client(s.fetch, { maxRetries: 1 }).models.list().catch((e) => e);
  assert.equal(err.status, 503);
  assert.equal(err.type, 'internal_error');
  assert.equal(s.calls.length, 2);
});

test('no Authorization header without a key', async () => {
  const s = stub([200, ok({ models: [] })]);
  await new Looptake({ baseUrl: BASE, fetch: s.fetch }).models.list();
  assert.equal(s.calls[0].headers.Authorization, undefined);
});

test('slashes at the end of the base URL are dropped, also from a long run', async () => {
  const s = stub([200, ok({ models: [] })]);
  await client(s.fetch, { baseUrl: `${BASE}//` }).models.list();
  assert.equal(s.calls[0].url.pathname, '/api/v1/models');

  const start = performance.now();
  client(s.fetch, { baseUrl: `${BASE}${'/'.repeat(100_000)}x` });
  assert.ok(performance.now() - start < 1000);
});

test('waitFor polls until the run is terminal', async () => {
  const s = stub([200, ok(run('running'))], [200, ok(run('succeeded'))]);
  const seen = [];
  const done = await client(s.fetch).waitFor(run('queued'), { intervalMs: 1, onPoll: (r) => seen.push(r.status) });
  assert.equal(done.status, 'succeeded');
  assert.deepEqual(seen, ['running', 'succeeded']);
  assert.equal(s.calls.length, 2);
});

test('waitFor takes an id, and returns a terminal run at once', async () => {
  const s = stub([200, ok(run('failed'))]);
  assert.equal((await client(s.fetch).waitFor(RUN)).status, 'failed');
  assert.equal((await client(s.fetch).waitFor(run('succeeded'))).status, 'succeeded');
  assert.equal(s.calls.length, 1);
});

test('waitFor throws LooptakeTimeoutError with the last state', async () => {
  const s = stub([200, ok(run('running'))], [200, ok(run('running'))], [200, ok(run('running'))]);
  const err = await client(s.fetch).waitFor(run('queued'), { intervalMs: 5, timeoutMs: 20 }).catch((e) => e);
  assert.ok(err instanceof LooptakeTimeoutError, err);
  assert.equal(err.run.status, 'running');
});

test('waitFor stops on abort', async () => {
  const controller = new AbortController();
  const s = stub([200, ok(run('running'))]);
  const pending = client(s.fetch).waitFor(run('queued'), { intervalMs: 10_000, signal: controller.signal });
  controller.abort(new Error('stop'));
  await assert.rejects(pending, /stop/);
});

test('retryAfterMs reads seconds and dates', () => {
  assert.equal(retryAfterMs('2'), 2000);
  assert.equal(retryAfterMs(null), null);
  assert.equal(retryAfterMs('soon'), null);
  assert.equal(retryAfterMs('Thu, 29 Oct 2026 09:00:10 GMT', Date.parse('2026-10-29T09:00:00Z')), 10_000);
});
