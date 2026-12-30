/**
 * Finds the page that a wrong address means. People and AI agents make up addresses from the name
 * of a subject ("/docs/webhooks", "/ai-music-video-maker"). The site build makes the index
 * (`scripts/markdown.mjs`), and the site worker looks the words up (`workers/web/src/readers.ts`).
 * It is here because the image build has only `apps/web`.
 */

export interface Page {
  readonly path: string;
  readonly title: string;
  /** One line that says what is on the page. */
  readonly line: string;
}

export interface PageIndex {
  readonly pages: readonly Page[];
  /** The words of an address or a title, to the number of the one page that has them. */
  readonly names: Readonly<Record<string, number>>;
  /** The same without the words that fit every page of the product. */
  readonly subjects: Readonly<Record<string, number>>;
  /** The weight of a word (rare words count more), the pages with it in the address, and those with it in the title. */
  readonly words: Readonly<Record<string, readonly [weight: number, address: readonly number[], title: readonly number[]]>>;
}

/** The Markdown copy of a page. */
export const copyPath = (page: string): string => (page === '/' ? '/index.md' : `${page}.md`);

/** Words that say nothing about the subject. */
const FILLER = new Set(['a', 'an', 'the', 'and', 'or', 'for', 'of', 'in', 'to', 'your', 'my', 'with', 'what', 'is', 'are', 'how', 'vs', 'versus']);

/** One form for a word and its plural. */
const singular = (word: string): string =>
  word.length > 3 && /[a-z]s$/.test(word) && !/(?:ss|us|is)$/.test(word) ? word.slice(0, -1) : word;

/** Words that fit every page of the product: "/ai-music-video-maker" is the page about music videos. */
const GENERIC = new Set(
  ['ai', 'app', 'best', 'creator', 'free', 'generator', 'guide', 'looptake', 'maker', 'online', 'overview', 'page', 'software', 'studio', 'tool', 'tutorial'].map(singular),
);

const tokens = (text: string): string[] =>
  text
    .toLowerCase()
    .replace(/\.(?:html?|mdx?|txt|json|php)$/, '')
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)
    .map(singular);

/** The words of an address or a title: "/Docs/Webhooks.html" is doc, webhook. */
export function wordsOf(text: string): string[] {
  const words = tokens(text);
  const useful = words.filter((word) => !FILLER.has(word));
  return useful.length > 0 ? useful : words;
}

/**
 * The same for each order of the words, but not around "to": /tiktok-to-mp3 is not /mp3-to-tiktok.
 * `drop` leaves words out. Empty when none is left.
 */
function keyOf(text: string, drop: ReadonlySet<string> = new Set()): string {
  const all = tokens(text);
  const at = all.indexOf('to');
  const sides = at > 0 && at < all.length - 1 ? [all.slice(0, at), all.slice(at + 1)] : [all];
  const keys = sides.map((side) => [...new Set(side.filter((word) => !FILLER.has(word) && !drop.has(word)))].sort().join(' '));
  return keys.every(Boolean) ? keys.join(' > ') : keys.join('');
}

const lastPart = (path: string): string => path.slice(path.lastIndexOf('/') + 1);
const isPost = (page: Page): boolean => page.path.startsWith('/blog/');

export function pageIndex(pages: readonly Page[]): PageIndex {
  /** Each key that exactly one page of a rank has. A later rank wins over an earlier one. */
  const unique = (ranks: readonly (readonly [keyFor: (page: Page) => string, included: (page: Page) => boolean])[]): Record<string, number> => {
    const names: Record<string, number> = {};
    for (const [keyFor, included] of ranks) {
      const found = new Map<string, number>();
      pages.forEach((page, i) => {
        const key = included(page) ? keyFor(page) : '';
        if (key) found.set(key, found.has(key) ? -1 : i);
      });
      for (const [key, i] of found) names[key] = i;
    }
    return names;
  };
  const isMain = (page: Page): boolean => !isPost(page);
  const names = unique([
    [(page) => keyOf(page.title), isPost],
    [(page) => keyOf(page.title), isMain],
    [(page) => keyOf(lastPart(page.path)), isPost],
    [(page) => keyOf(lastPart(page.path)), isMain],
    [(page) => keyOf(page.path), () => true],
  ]);
  const subjects = unique([[(page) => keyOf(lastPart(page.path), GENERIC), isMain]]);

  const places = new Map<string, { address: number[]; title: number[] }>();
  pages.forEach((page, i) => {
    const address = new Set(wordsOf(page.path));
    for (const word of new Set([...address, ...wordsOf(page.title)])) {
      const place = places.get(word) ?? { address: [], title: [] };
      places.set(word, place);
      place[address.has(word) ? 'address' : 'title'].push(i);
    }
  });
  const words: Record<string, [number, number[], number[]]> = {};
  for (const [word, { address, title }] of places) {
    words[word] = [Math.round(100 * Math.log(1 + pages.length / (address.length + title.length))), address, title];
  }
  return { pages, names, subjects, words };
}

/** The page of a key, when exactly one page has it. */
function pageOf(index: PageIndex, record: Readonly<Record<string, number>>, key: string): Page | undefined {
  return key && Object.hasOwn(record, key) ? index.pages[record[key] ?? -1] : undefined;
}

/** The path of the one page that the address names in other words, or undefined. */
export function namedPath(index: PageIndex, address: string): string | undefined {
  const parts = [address, lastPart(address)];
  for (const part of parts) {
    const page = pageOf(index, index.names, keyOf(part));
    if (page) return page.path;
  }
  for (const part of parts) {
    const page = pageOf(index, index.subjects, keyOf(part, GENERIC));
    if (page) return page.path;
  }
  return undefined;
}

/** The changes from one word to the other: add, drop or replace a letter. Stops above `max`. */
function distance(a: string, b: string, max: number): number {
  if (Math.abs(a.length - b.length) > max) return max + 1;
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min((row[j] ?? 0) + 1, (next[j - 1] ?? 0) + 1, (row[j - 1] ?? 0) + (a[i - 1] === b[j - 1] ? 0 : 1));
    }
    if (Math.min(...next) > max) return max + 1;
    row = next;
  }
  return row[b.length] ?? max + 1;
}

/** The word that pages use for a misspelled one. */
function spelled(words: PageIndex['words'], word: string): string | undefined {
  if (Object.hasOwn(words, word)) return word;
  if (word.length < 4 || /\d/.test(word)) return undefined;
  let best: string | undefined;
  let least = word.length < 7 ? 2 : 3;
  for (const known of Object.keys(words)) {
    if (known[0] !== word[0] || known.length < 4) continue;
    const changes = distance(word, known, least - 1);
    if (changes < least) [best, least] = [known, changes];
  }
  return best;
}

/** The pages that share words with the address, the closest first, and the words that no page has. */
export function similarPages(index: PageIndex, address: string, limit = 10): { pages: Page[]; unknown: string[] } {
  const asked = new Set<string>();
  const unknown: string[] = [];
  for (const word of wordsOf(address.slice(0, 200)).slice(0, 12)) {
    const known = spelled(index.words, word);
    if (known) asked.add(known);
    else unknown.push(word);
  }
  // A page that shares only a number with the address is no answer.
  if ([...asked].every((word) => /^\d+$/.test(word))) return { pages: [], unknown };
  const hits = new Map<number, number>();
  let total = 0;
  for (const word of asked) {
    const [weight, inAddress, inTitle] = index.words[word] ?? [0, [], []];
    total += weight;
    for (const i of inAddress) hits.set(i, (hits.get(i) ?? 0) + weight);
    for (const i of inTitle) hits.set(i, (hits.get(i) ?? 0) + weight * 0.7);
  }
  const pages = [...hits]
    // A page that shares only a common word with a long address is no help.
    .filter(([, hit]) => hit >= total * 0.2)
    .map(([i, hit]) => ({ page: index.pages[i], hit }))
    .filter((found): found is { page: Page; hit: number } => found.page !== undefined)
    .sort((a, b) => b.hit - a.hit || a.page.path.length - b.page.path.length)
    .slice(0, limit)
    .map(({ page }) => page);
  return { pages, unknown };
}
