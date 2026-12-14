/**
 * The site's inline-link grammar: `[the linked words](/some/path)`, inside body text.
 *
 * Only site paths match: the path must start with `/` and the next character must not be `/` or
 * `\` (protocol-relative). Both parts stay plain text and are escaped by Astro; nothing that
 * consumes this uses `set:html`.
 */

/** A run of body text, optionally carrying the internal path it links to. */
export type Span = { readonly text: string; readonly href?: string };

export const INLINE_LINK = /\[([^\]\n]+)\]\((\/(?![/\\])[^\s)]*)\)/g;

/**
 * Body text with the link syntax flattened to its label, for structured data, text artifacts
 * and counting.
 */
export function plain(text: string): string {
  return text.replace(INLINE_LINK, '$1');
}

/** Splits one run of body text into its text runs and its links, in order. */
export function toSpans(text: string): readonly Span[] {
  const spans: Span[] = [];
  let at = 0;
  for (const hit of text.matchAll(INLINE_LINK)) {
    if (hit.index > at) spans.push({ text: text.slice(at, hit.index) });
    spans.push({ text: hit[1], href: hit[2] });
    at = hit.index + hit[0].length;
  }
  if (at < text.length) spans.push({ text: text.slice(at) });
  return spans;
}
