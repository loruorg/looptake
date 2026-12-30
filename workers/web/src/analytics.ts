/**
 * Visit counts of looptake.com, on Micaforge: cookieless, with no identity.
 *
 * The site's files also run on other people's servers, so they carry no counter. This Worker, which
 * only Looptake Cloud runs, adds the script to each page and opens the page's two policies for it.
 * Crawlers and AI agents run no script, so the Worker reports their reads itself.
 */
import { isAgent, Micaforge } from '@micaforge/sdk-server';

const HOST = 'https://api.micaforge.com';
const SITE_ID = 64;

/** Pages whose address or links belong to one customer: the app, and the pages of a token. */
const PRIVATE = /^\/(app|review|report)(\/|$)/;

/** The script tag for a page. A private page reports its section only: no address, query or link. */
export function counterTag(path: string): string {
  const mask = PRIVATE.test(path)
    ? ' data-mask="/app/**,/review/**,/report/**" data-strip-query data-spa="false" data-outbound="false" data-downloads="false"'
    : '';
  return `<script defer data-site="${SITE_ID}"${mask} src="${HOST}/mf.js"></script>`;
}

/** A Content-Security-Policy whose `directive` also takes the counter's host. */
export function allowCounter(policy: string, directive: 'script-src' | 'connect-src'): string {
  return policy.replace(new RegExp(`(^|;\\s*)${directive} [^;]*`), `$& ${HOST}`);
}

/** The response with the counter's host in its policy. A 304 has one too, and the browser keeps it. */
export function withCounterPolicy(response: Response): Response {
  const policy = response.headers.get('content-security-policy');
  if (!policy) return response;
  const out = new Response(response.body, response);
  out.headers.set('content-security-policy', allowCounter(policy, 'connect-src'));
  return out;
}

/** Adds the counter to a page. */
export function withCounter(rewriter: HTMLRewriter, path: string): HTMLRewriter {
  return rewriter
    .on('meta[http-equiv="content-security-policy"]', {
      element: (el) => void el.setAttribute('content', allowCounter(el.getAttribute('content') ?? '', 'script-src')),
    })
    .on('head', { element: (el) => void el.append(counterTag(path), { html: true }) });
}

/** Reports a page read by a crawler or an AI agent. People are counted by the script. */
export async function reportAgent(
  request: Request,
  response: Response,
  startedAt: number,
  ingestKey: string | undefined,
  /** For tests. The client binds the global `fetch` itself: Workers refuse one that is passed around. */
  send?: typeof fetch,
): Promise<void> {
  const userAgent = request.headers.get('user-agent') ?? '';
  if (!ingestKey || !isAgent(userAgent)) return;
  const client = new Micaforge({ host: HOST, siteId: SITE_ID, ingestKey, ...(send && { fetch: send }) });
  client.agentHit({
    userAgent,
    url: request.url,
    method: request.method,
    status: response.status,
    contentType: response.headers.get('content-type') ?? undefined,
    durationMs: Date.now() - startedAt,
    ip: request.headers.get('cf-connecting-ip') ?? undefined,
  });
  await client.flush();
}
