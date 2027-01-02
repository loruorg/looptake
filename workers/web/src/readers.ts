/**
 * What a reader gets that a static file cannot give: the Markdown copy for a client that asks for
 * Markdown, and for an address without a page a redirect to the page that it means, or status 404
 * with the closest pages.
 */
import { copyPath, namedPath, similarPages, type Page, type PageIndex } from '../../../apps/web/src/lib/pageIndex.ts';

export interface Assets {
  fetch(request: Request): Promise<Response>;
}

const SITE = 'https://looptake.com';
const COPY = /\.mdx?$/;
/** Files that a page could stand for. Another extension is a missing picture or script. */
const PAGE_LIKE = /\.(?:html?|mdx?|txt|php|json|ya?ml)$/;

/** True when the client names Markdown and does not prefer HTML, as coding agents do. */
export function wantsMarkdown(accept: string | null): boolean {
  const quality = (name: string): number => {
    const part = (accept ?? '')
      .toLowerCase()
      .split(',')
      .find((value) => value.split(';')[0]?.trim() === name);
    return part ? Number(/;\s*q=([\d.]+)/.exec(part)?.[1] ?? 1) : 0;
  };
  return quality('text/markdown') > 0 && quality('text/markdown') >= quality('text/html');
}

function withHeaders(response: Response, headers: Readonly<Record<string, string>>): Response {
  const out = new Response(response.body, response);
  for (const [name, value] of Object.entries(headers)) out.headers.set(name, value);
  return out;
}

const asCopy = (response: Response, page: string): Response =>
  withHeaders(response, {
    'content-type': 'text/markdown; charset=utf-8',
    link: `<${SITE}${page}>; rel="canonical"`,
    vary: 'Accept',
  });

let index: Promise<PageIndex | undefined> | undefined;

/** `page-index.json` of the build, read once. A failed read is not kept. */
function readIndex(assets: Assets): Promise<PageIndex | undefined> {
  index ??= assets
    .fetch(new Request(`${SITE}/page-index.json`))
    .then((response) => (response.ok ? response.json<PageIndex>() : undefined))
    .catch(() => undefined)
    .then((found) => {
      if (!found) index = undefined;
      return found;
    });
  return index;
}

/** Kept for a day only: a page with this address can come later. */
const redirect = (to: URL): Response =>
  new Response(null, {
    status: 301,
    headers: { location: to.href, 'cache-control': 'public, max-age=86400', vary: 'Accept' },
  });

/** `path` on this site. Joined, because `//name` resolved against the address is another host. */
const onSite = (url: URL, path: string): URL => new URL(url.origin + path);

/** `path` without the slashes at its end. A loop, because `/\/+$/` is slow on a long run of slashes. */
function trimSlashes(path: string): string {
  let end = path.length;
  while (end > 0 && path[end - 1] === '/') end -= 1;
  return path.slice(0, end);
}

const escape = (text: string): string =>
  text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/**
 * Puts the closest pages in place of the usual links of the 404 page. The page holds the card
 * (`NotFoundPage.astro`), so its markup and its styles stay in one file.
 */
export function withSimilar(html: string, pages: readonly Page[]): string {
  const card = /<template data-similar-card[^>]*>([\s\S]*?)<\/template>/.exec(html)?.[1];
  if (!card || pages.length === 0) return html;
  const cards = pages
    .map((page) =>
      card.replace(/href="\/"|%title%|%line%/g, (place) =>
        place === '%title%' ? escape(page.title) : place === '%line%' ? escape(page.line) : `href="${escape(page.path)}"`,
      ),
    )
    .join('');
  return html.replace(/(<!--similar-->)[\s\S]*?(<!--\/similar-->)/, (_, start: string, end: string) => start + cards + end);
}

const asMarkdown = (path: string, pages: readonly Page[], unknown: readonly string[]): string =>
  [
    '# Page not found',
    `There is no page at ${SITE}${path} (status 404).${unknown.length > 0 ? ` No page is about: ${unknown.join(', ')}.` : ''}`,
    ...(pages.length > 0
      ? ['The closest pages:', pages.map((page) => `- [${page.title}](${SITE}${copyPath(page.path)}): ${page.line}`).join('\n')]
      : []),
    `The main pages are in ${SITE}/llms.txt. Add .md to the address of a page to get it as Markdown.`,
    '',
  ].join('\n\n');

const noData = (path: string): string =>
  `${JSON.stringify({
    success: false,
    error: { type: 'not_found', message: `There is no file at ${SITE}${path}. The API is at ${SITE}/api/v1.` },
    mcp: `${SITE}/mcp`,
    files: { openapi: `${SITE}/openapi/v1.json`, reference: `${SITE}/developers/reference.md`, index: `${SITE}/llms.txt` },
  })}\n`;

async function missingPage(request: Request, url: URL, file: Response, assets: Assets): Promise<Response> {
  const accept = request.headers.get('accept') ?? '';
  const answer = (type: string, text: string): Response =>
    new Response(request.method === 'HEAD' ? null : text, {
      status: 404,
      headers: { 'content-type': `${type}; charset=utf-8`, 'cache-control': 'no-store', 'x-content-type-options': 'nosniff', vary: 'Accept' },
    });
  const page = (html: BodyInit | null): Response => {
    const headers = new Headers(file.headers);
    headers.delete('etag');
    headers.delete('content-length');
    headers.set('cache-control', 'no-store');
    headers.set('vary', 'Accept');
    return new Response(html, { status: 404, headers });
  };

  let address: string;
  try {
    address = trimSlashes(decodeURIComponent(url.pathname).toLowerCase());
  } catch {
    return page(file.body);
  }
  const markdown = COPY.test(address);
  if (/\.[a-z0-9]+$/.test(address) && !PAGE_LIKE.test(address)) {
    return accept.includes('text/html') ? page(file.body) : answer('text/markdown', asMarkdown(url.pathname, [], []));
  }

  // The same address without its ending, its capitals or its last slash can be a page or a rule in `_redirects`.
  const bare = address.replace(/\.(?:html?|mdx?|php)$/, '');
  if (bare && bare !== url.pathname) {
    const known = await assets.fetch(new Request(onSite(url, bare), { redirect: 'manual' }));
    const location = known.headers.get('location');
    if (known.ok) return redirect(onSite(url, markdown ? copyPath(bare) : bare));
    if (known.status >= 300 && known.status < 400 && location) {
      const to = new URL(location, url);
      const copied = markdown && to.origin === url.origin && !to.pathname.includes('.');
      return redirect(copied ? onSite(url, copyPath(to.pathname)) : to);
    }
  }
  // A program that asks for JSON cannot read a page.
  if (/\.(?:json|ya?ml)$/.test(address)) return answer('application/json', noData(url.pathname));

  const pages = await readIndex(assets);
  if (!pages) return page(file.body);
  const named = namedPath(pages, bare);
  if (named) return redirect(onSite(url, markdown ? copyPath(named) : named));
  const { pages: similar, unknown } = similarPages(pages, bare);
  if (markdown || !accept.includes('text/html') || wantsMarkdown(accept)) {
    return answer('text/markdown', asMarkdown(url.pathname, similar, unknown));
  }
  return page(request.method === 'HEAD' ? null : withSimilar(await file.text(), similar));
}

/**
 * The answer of the static files in the form that the reader asks for.
 *
 * @param file the answer of the static files
 */
export async function forReader(request: Request, file: Response, assets: Assets): Promise<Response> {
  if (request.method !== 'GET' && request.method !== 'HEAD') return file;
  const url = new URL(request.url);
  if (file.status === 404) return missingPage(request, url, file, assets);
  // The asset layer moves /page/ and /page.html to /page with a 307. The short address is the only one.
  if (file.status === 307) return new Response(null, { status: 308, headers: file.headers });
  if (!file.ok) return file;
  if (url.pathname.endsWith('.md')) {
    return asCopy(file, url.pathname === '/index.md' ? '/' : url.pathname.slice(0, -'.md'.length));
  }
  if (!file.headers.get('content-type')?.startsWith('text/html')) return file;
  if (wantsMarkdown(request.headers.get('accept'))) {
    const copy = await assets.fetch(new Request(new URL(copyPath(url.pathname), url), { method: request.method }));
    if (copy.ok) return asCopy(copy, url.pathname);
  }
  return withHeaders(file, { vary: 'Accept' });
}
