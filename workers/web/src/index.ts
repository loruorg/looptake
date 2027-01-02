/**
 * looptake.com: static site from `apps/web/dist`, and a same-origin proxy to the API for
 * `/api/*`, `/go/*`, `/mcp`, the OAuth server (`/oauth/*`) and its discovery documents
 * (`/.well-known/oauth-*`, `/.well-known/openid-configuration`), and the share pages, their player
 * and `/oembed`, which the API renders. Same origin keeps the session cookie first-party, which the
 * OAuth consent step reads. `/.well-known/security.txt` stays static.
 *
 * Static pages have a Markdown copy, and a wrong address gets the closest pages (`readers.ts`).
 * Visits are counted in `analytics.ts`.
 */
import { reportAgent, withCounter, withCounterPolicy } from './analytics.ts';
import { forReader } from './readers.ts';

interface Env {
  ASSETS: Fetcher;
  API_ORIGIN: string;
  /** A secret of the Worker. Without it, reads by crawlers and AI agents are not counted. */
  MICAFORGE_INGEST_KEY?: string;
}

const PROXIED = [
  /^\/api\//,
  /^\/go\//,
  /^\/mcp(\/|$)/,
  /^\/oauth\//,
  /^\/\.well-known\/oauth-(protected-resource|authorization-server)(\/|$)/,
  /^\/\.well-known\/openid-configuration$/,
  // The shells (`/s`, `/embed`) too: they are never served bare.
  /^\/(s|embed)(\/|\.html$|$)/,
  /^\/oembed$/,
];

/** The `/app` screens a visitor without a session may open. Each handles its own state. */
const SIGNED_OUT_APP = /^\/app\/(sign-in|sign-up|verify|reset|recover|invite|authorize)(\.html|\/)?$/;

/** The session cookie names the API sets (`apps/api/src/cookie.rs`). */
const SESSION_COOKIE = /(?:^|;\s*)(?:__Host-)?looptake_session=[^;]/;

/**
 * Every other `/app` screen needs a session. Without the cookie the visitor goes to sign-in and
 * comes back after. An expired cookie still passes here; the app shell sends that visitor on.
 */
function signInFirst(request: Request, url: URL): Response | null {
  if (request.method !== 'GET' && request.method !== 'HEAD') return null;
  if (!/^\/app(\/|\.html$|$)/.test(url.pathname) || SIGNED_OUT_APP.test(url.pathname)) return null;
  if (SESSION_COOKIE.test(request.headers.get('cookie') ?? '')) return null;
  const next = url.pathname + url.search;
  const target = new URL('/app/sign-in', url);
  if (next !== '/app' && next !== '/app/') target.searchParams.set('next', next);
  return new Response(null, {
    status: 302,
    headers: { location: target.pathname + target.search, 'cache-control': 'no-store' },
  });
}

const REPO = 'https://api.github.com/repos/looptake/looptake';

/** The stars of the repository, at most an hour old. Null when GitHub is slow or refuses: the page keeps the number of its build. */
async function stars(): Promise<number | null> {
  try {
    const answer = await fetch(REPO, {
      headers: { 'user-agent': 'looptake-web', accept: 'application/vnd.github+json' },
      signal: AbortSignal.timeout(700),
      cf: { cacheEverything: true, cacheTtlByStatus: { '200-299': 3600, '400-599': 300 } },
    });
    if (!answer.ok) return null;
    const { stargazers_count: count } = (await answer.json()) as { stargazers_count?: unknown };
    return typeof count === 'number' ? count : null;
  } catch {
    return null;
  }
}

/** The page, with the visit counter and the present number of stars on its GitHub button. */
async function page(request: Request, env: Env): Promise<Response> {
  const [file, count] = await Promise.all([
    env.ASSETS.fetch(request).then((asset) => forReader(request, asset, env.ASSETS)),
    request.headers.get('accept')?.includes('text/html') ? stars() : null,
  ]);
  const response = withCounterPolicy(file);
  if (!response.headers.get('content-type')?.startsWith('text/html')) return response;
  const rewriter = withCounter(new HTMLRewriter(), new URL(request.url).pathname);
  if (count !== null) {
    rewriter
      .on('.lt-nav-stars', { element: (el) => void el.removeAttribute('hidden') })
      .on('[data-stars]', { element: (el) => void el.setInnerContent(String(count)) });
  }
  return rewriter.transform(response);
}

export default {
  async fetch(request: Request, env: Env, context: ExecutionContext): Promise<Response> {
    const startedAt = Date.now();
    const url = new URL(request.url);
    if (url.hostname.startsWith('www.')) {
      url.hostname = url.hostname.slice(4);
      return Response.redirect(url.toString(), 301);
    }
    const signIn = signInFirst(request, url);
    if (signIn) return signIn;
    if (!PROXIED.some((re) => re.test(url.pathname))) {
      const response = await page(request, env);
      context.waitUntil(reportAgent(request, response, startedAt, env.MICAFORGE_INGEST_KEY));
      return response;
    }

    const target = new URL(url.pathname + url.search, env.API_ORIGIN);
    const headers = new Headers(request.headers);
    headers.set('x-forwarded-host', url.host);
    headers.set('x-forwarded-proto', 'https');
    const ip = request.headers.get('cf-connecting-ip');
    if (ip) headers.set('x-forwarded-for', ip);

    return fetch(target, {
      method: request.method,
      headers,
      body: request.body,
      redirect: 'manual',
    });
  },
};
