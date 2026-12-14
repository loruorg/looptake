/**
 * Public links to a take or an asset, as the app makes and revokes them: `GET`, `POST` and
 * `DELETE` on `/lab/items/{id}/share` and `/assets/{id}/share`. The API renders the page, its
 * player and the embed code (`/oembed`).
 */
import { API_V1, ApiError, apiJson, apiRequest, field } from './api';

/** What a link opens: one take or one asset. */
export type ShareTarget = { readonly kind: 'take' | 'asset'; readonly id: string };

export interface ShareLink {
  readonly id: string;
  readonly url: string;
  readonly embedUrl: string;
  readonly title: string;
  readonly showPrompt: boolean;
}

/** The longest title a link takes. Kept equal to `looptake_db::shares::MAX_TITLE`. */
export const MAX_SHARE_TITLE = 120;

export function sharePath(target: ShareTarget): string {
  const id = encodeURIComponent(target.id);
  return target.kind === 'take' ? `${API_V1}/lab/items/${id}/share` : `${API_V1}/assets/${id}/share`;
}

/** A link as the API answers it, or null for `null` or anything that is not one. */
export function toShareLink(value: unknown): ShareLink | null {
  const text = (key: string) => {
    const found = field(value, key);
    return typeof found === 'string' && found.length > 0 ? found : null;
  };
  const [id, url, embedUrl, title] = [text('id'), text('url'), text('embedUrl'), text('title')];
  if (!id || !url || !embedUrl || !title) return null;
  return { id, url, embedUrl, title, showPrompt: field(value, 'showPrompt') === true };
}

/** The embed code in an oEmbed answer: its iframe, or null when it has none. */
export function toEmbedCode(value: unknown): string | null {
  const html = field(value, 'html');
  return typeof html === 'string' && html.startsWith('<iframe ') ? html : null;
}

/** The iframe code for a link, sized for the file it shows: the site's oEmbed answer for it. */
export async function getEmbedCode(link: ShareLink, signal?: AbortSignal): Promise<string> {
  const answer = await apiJson(`/oembed?url=${encodeURIComponent(link.url)}&format=json`, { signal });
  const code = toEmbedCode(answer);
  if (code === null) throw new ApiError('internal_error', 'The oEmbed answer has no iframe.');
  return code;
}

export async function getShareLink(target: ShareTarget, signal?: AbortSignal): Promise<ShareLink | null> {
  return toShareLink(await apiRequest<unknown>('GET', sharePath(target), { signal }));
}

/** Make the link, or change its title or prompt setting. */
export async function putShareLink(target: ShareTarget, body: { title?: string; showPrompt?: boolean }): Promise<ShareLink | null> {
  return toShareLink(await apiRequest<unknown>('POST', sharePath(target), { body }));
}

export async function revokeShareLink(target: ShareTarget): Promise<void> {
  await apiRequest<unknown>('DELETE', sharePath(target), {});
}
