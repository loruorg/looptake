/**
 * What a reader sees on a built page, and the meta prose a crawler reads instead.
 *
 * Attribute text is harvested before tags are stripped. Case is preserved; `check-meta.mjs`
 * lowercases for its rules.
 */

/**
 * Attributes whose value is shown to a reader although it lives inside a tag: `<optgroup label>`,
 * `alt`, `title`, `placeholder` and `aria-label` (the accessible name).
 *
 * `content` is excluded: on most `<meta>` tags it is configuration; `metaProse()` reads the prose
 * ones. The names are exported for callers that scan source.
 */
export const VISIBLE_ATTR_NAMES = ['alt', 'title', 'placeholder', 'label', 'aria-label'];
export const VISIBLE_ATTRS = new RegExp(
  String.raw`\s(?:${VISIBLE_ATTR_NAMES.join('|')})="([^"]*)"`,
  'gi',
);

/** The `<meta>` names and properties whose `content` is a sentence rather than a setting. */
const PROSE_META = /^(?:description|twitter:description|og:description|og:image:alt|twitter:image:alt)$/i;

/** Decodes the handful of entities that appear in a title, a description or body copy. */
export function decode(s) {
  return s
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&nbsp;/g, ' ')
    // Last, so `&amp;lt;` is the text `&lt;` and not a bracket.
    .replace(/&amp;/g, '&');
}

const withoutCode = (html) =>
  html
    .replace(/<script\b[\s\S]*?<\/script\b[^>]*>/gi, ' ')
    .replace(/<style\b[\s\S]*?<\/style\b[^>]*>/gi, ' ');

const withoutTags = (html) => html.replace(/<[^>]+>/g, ' ');

/** The text between the tags, with script, style and JSON-LD removed. */
export const visibleText = (html) => decode(withoutTags(withoutCode(html))).replace(/\s+/g, ' ');

/** The visible text and the attributes that a reader sees. */
export function renderedText(html) {
  const body = withoutCode(html);

  // Harvested BEFORE the tags are stripped, because stripping is what loses them.
  const fromAttrs = [...body.matchAll(VISIBLE_ATTRS)].map((m) => m[1]).join(' ');

  return decode(`${withoutTags(body)} ${fromAttrs}`).replace(/\s+/g, ' ');
}

/**
 * The prose inside `<meta content>`: description, Open Graph and Twitter descriptions, image alt.
 * One source string is often emitted three times; deduplicating is the caller's choice.
 */
export function metaProse(html) {
  const out = [];
  for (const [tag] of html.matchAll(/<meta\s[^>]*>/gi)) {
    const key = tag.match(/\s(?:name|property)="([^"]*)"/i)?.[1];
    if (!key || !PROSE_META.test(key)) continue;
    const content = tag.match(/\scontent="([^"]*)"/i)?.[1];
    if (content) out.push(decode(content).replace(/\s+/g, ' '));
  }
  return out;
}
