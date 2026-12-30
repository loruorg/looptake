/** The visit counter's tag and policies, and the reports of crawlers and AI agents. */
import assert from 'node:assert/strict';
import test from 'node:test';

import { allowCounter, counterTag, reportAgent, withCounterPolicy } from '../src/analytics.ts';

const HOST = 'https://api.micaforge.com';

test('a public page reports its address, and a private one only its section', () => {
  assert.equal(counterTag('/pricing'), `<script defer data-site="64" src="${HOST}/mf.js"></script>`);
  assert.equal(counterTag('/apps/relight'), counterTag('/pricing'), 'a page about an app is public');
  for (const path of ['/app', '/app/verify', '/review/abc', '/report/abc']) {
    const tag = counterTag(path);
    for (const part of ['data-mask="/app/**,/review/**,/report/**"', 'data-strip-query ', 'data-outbound="false"', 'data-downloads="false"'])
      assert.ok(tag.includes(part), `${path} has ${part}`);
  }
});

test('each policy gets the host in its own directive only', () => {
  const meta = "script-src 'self' 'sha256-a='; style-src-elem 'self'";
  assert.equal(allowCounter(meta, 'script-src'), `script-src 'self' 'sha256-a=' ${HOST}; style-src-elem 'self'`);
  const header = "base-uri 'self'; connect-src 'self' https://*.backblazeb2.com; media-src 'self'";
  assert.equal(allowCounter(header, 'connect-src'), `base-uri 'self'; connect-src 'self' https://*.backblazeb2.com ${HOST}; media-src 'self'`);
});

test('a 304 gets the same policy as the page it stands for', () => {
  const answer = new Response(null, { status: 304, headers: { 'content-security-policy': "connect-src 'self'", etag: '"a"' } });
  const out = withCounterPolicy(answer);
  assert.equal(out.status, 304);
  assert.equal(out.headers.get('content-security-policy'), `connect-src 'self' ${HOST}`);
  assert.equal(out.headers.get('etag'), '"a"');
});

const read = (userAgent: string) =>
  new Request('https://looptake.com/pricing', { headers: { 'user-agent': userAgent, 'cf-connecting-ip': '203.0.113.9' } });

test('an agent is reported with a signature, and a person or a Worker without a key is not', async () => {
  const sent: { url: string; init: RequestInit }[] = [];
  const send = (async (url: string, init: RequestInit) => {
    sent.push({ url: String(url), init });
    return new Response('{}', { status: 202 });
  }) as unknown as typeof fetch;
  const page = new Response('', { status: 200, headers: { 'content-type': 'text/html' } });

  await reportAgent(read('Mozilla/5.0 (Macintosh) Chrome/149.0 Safari/537.36'), page, Date.now(), 'key', send);
  await reportAgent(read('GPTBot/1.2'), page, Date.now(), undefined, send);
  assert.equal(sent.length, 0);

  await reportAgent(read('GPTBot/1.2'), page, Date.now(), 'key', send);
  assert.equal(sent.length, 1);
  assert.equal(sent[0]?.url, `${HOST}/api/log/edge`);
  assert.match(new Headers(sent[0]?.init.headers).get('x-micaforge-signature') ?? '', /^t=\d+,v1=[0-9a-f]{64}$/);
  const body = JSON.parse(String(sent[0]?.init.body));
  assert.equal(body.site_id, 64);
  assert.equal(body.agent_events[0].pathname, '/pricing');
  assert.equal(body.agent_events[0].status, 200);
});
