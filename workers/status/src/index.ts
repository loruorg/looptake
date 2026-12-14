/**
 * status.looptake.com: checks the API, the site, the model catalog and the media CDN every five
 * minutes, keeps 90 days of daily counts in KV, and serves them as a page and as JSON.
 */
import { renderPage } from './page.ts';
import { EMPTY, SERVICES, record, summarize, type CheckResult, type Service, type ServiceId, type State } from './state.ts';

interface Env {
  STATUS: KVNamespace;
}

const STATE_KEY = 'state';

/** A check that takes longer than this is down. */
const TIMEOUT_MS = 10_000;

/** A failed check is tried once more after this pause, so one dropped connection is not an outage. */
const RETRY_PAUSE_MS = 3_000;

async function checkOnce(service: Service): Promise<CheckResult> {
  const started = Date.now();
  const at = new Date(started).toISOString();
  try {
    const response = await fetch(service.url, {
      method: service.method,
      headers: { 'user-agent': 'looptake-status/1 (+https://status.looptake.com)' },
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    const problem = response.ok ? await service.accept(response) : `HTTP ${response.status}`;
    await response.body?.cancel().catch(() => {});
    const ms = Date.now() - started;
    return problem === null ? { ok: true, status: response.status, ms, at } : { ok: false, status: response.status, ms, at, error: problem };
  } catch (err) {
    const timedOut = err instanceof Error && err.name === 'TimeoutError';
    return { ok: false, status: null, ms: Date.now() - started, at, error: timedOut ? `no answer in ${TIMEOUT_MS / 1000} s` : 'connection failed' };
  }
}

async function check(service: Service): Promise<CheckResult> {
  const first = await checkOnce(service);
  if (first.ok) return first;
  await new Promise((resolve) => setTimeout(resolve, RETRY_PAUSE_MS));
  return checkOnce(service);
}

async function load(env: Env): Promise<State> {
  return (await env.STATUS.get<State>(STATE_KEY, 'json')) ?? EMPTY;
}

const SECURITY_HEADERS = {
  'x-content-type-options': 'nosniff',
  'referrer-policy': 'no-referrer',
  'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'",
};

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method !== 'GET' && request.method !== 'HEAD') return new Response(null, { status: 405, headers: { allow: 'GET, HEAD' } });
    const url = new URL(request.url);
    if (url.pathname !== '/' && url.pathname !== '/api/status') return new Response('not found', { status: 404, headers: SECURITY_HEADERS });

    const summary = summarize(await load(env), new Date());
    const headers: Record<string, string> = { ...SECURITY_HEADERS, 'cache-control': 'public, max-age=60' };
    let body: string;
    if (url.pathname === '/api/status') {
      body = JSON.stringify(summary);
      headers['content-type'] = 'application/json; charset=utf-8';
      headers['access-control-allow-origin'] = '*';
    } else {
      body = renderPage(summary);
      headers['content-type'] = 'text/html; charset=utf-8';
    }
    return new Response(request.method === 'HEAD' ? null : body, { headers });
  },

  async scheduled(_controller: ScheduledController, env: Env): Promise<void> {
    const results = await Promise.all(SERVICES.map(async (service) => [service.id, await check(service)] as const));
    const next = record(await load(env), Object.fromEntries(results) as Record<ServiceId, CheckResult>, new Date());
    await env.STATUS.put(STATE_KEY, JSON.stringify(next));
  },
} satisfies ExportedHandler<Env>;
