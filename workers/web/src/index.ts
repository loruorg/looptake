/**
 * looptake.com: static site from `apps/web/dist`, and a same-origin proxy to the API for
 * `/api/*`, `/go/*`, `/mcp`, the OAuth server (`/oauth/*`) and its discovery documents
 * (`/.well-known/oauth-*`, `/.well-known/openid-configuration`), and the share pages, their player
 * and `/oembed`, which the API renders. Same origin keeps the session cookie first-party, which the
 * OAuth consent step reads. `/.well-known/security.txt` stays static.
 */
interface Env {
  ASSETS: Fetcher;
  API_ORIGIN: string;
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

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.hostname.startsWith('www.')) {
      url.hostname = url.hostname.slice(4);
      return Response.redirect(url.toString(), 301);
    }
    const signIn = signInFirst(request, url);
    if (signIn) return signIn;
    if (!PROXIED.some((re) => re.test(url.pathname))) return env.ASSETS.fetch(request);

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
