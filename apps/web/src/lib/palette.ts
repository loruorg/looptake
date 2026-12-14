/**
 * The command palette's search: ranks tools, screens, models and runs against what was typed.
 * Pure, so the order is testable.
 */

export interface Entry {
  readonly id: string;
  readonly label: string;
  /** Second line, also searched. */
  readonly detail?: string;
  /** Extra words that match but are not shown. */
  readonly keywords?: string;
}

function words(text: string): string[] {
  return text
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .split(/[^a-z0-9.]+/)
    .filter((word) => word !== '');
}

/**
 * How well an entry matches, 0 for no match. Every typed word must match somewhere. A label that
 * starts with the query ranks first, then a word in the label that starts with it, then a word
 * anywhere.
 */
export function score(query: string, entry: Entry): number {
  const terms = words(query);
  if (terms.length === 0) return 1;
  const label = entry.label.toLowerCase();
  const labelWords = words(entry.label);
  const otherWords = words(`${entry.detail ?? ''} ${entry.keywords ?? ''}`);
  let total = 0;
  for (const term of terms) {
    if (labelWords.some((word) => word.startsWith(term))) total += 3;
    else if (label.includes(term)) total += 2;
    else if (otherWords.some((word) => word.startsWith(term))) total += 1;
    else return 0;
  }
  if (label.startsWith(query.trim().toLowerCase())) total += 4;
  return total;
}

/** The entries that match, best first; ties keep the given order. At most `limit`. */
export function search<T extends Entry>(query: string, entries: readonly T[], limit = Infinity): T[] {
  return entries
    .map((entry, index) => ({ entry, index, score: score(query, entry) }))
    .filter((row) => row.score > 0)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .slice(0, limit)
    .map((row) => row.entry);
}

/** The next index in a list of `count`, wrapping at both ends. */
export function step(index: number, delta: number, count: number): number {
  if (count <= 0) return 0;
  return (((index + delta) % count) + count) % count;
}
