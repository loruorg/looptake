/**
 * The day each page last changed, for the sitemap. A page is dated by its own text: the site keeps a
 * hash of it in `page-dates.json`, and the next deploy compares. A new menu or footer changes no date.
 */

/** The hash of a page's text, and the day it became that. `null`: not known. */
export interface PageDate {
  readonly hash: string;
  readonly date: string | null;
}

export type PageDates = Readonly<Record<string, PageDate>>;

/**
 * The dates after a deploy. A page with the same text keeps its date, and a changed or new page gets
 * `today`. With no record at all (`before` is null), nothing is known of any page.
 */
export function datePages(hashes: Readonly<Record<string, string>>, before: PageDates | null, today: string): Record<string, PageDate> {
  return Object.fromEntries(
    Object.entries(hashes).map(([path, hash]) => {
      if (!before) return [path, { hash, date: null }];
      const known = Object.hasOwn(before, path) ? before[path] : undefined;
      return [path, { hash, date: known?.hash === hash ? known.date : today }];
    }),
  );
}

/** The pages to tell search engines about: new, changed and gone. With no record before, every page. */
export function changedPages(before: PageDates | null, after: PageDates): string[] {
  const changed = Object.keys(after).filter((path) => !before || !Object.hasOwn(before, path) || before[path]?.hash !== after[path]?.hash);
  return [...changed, ...Object.keys(before ?? {}).filter((path) => !Object.hasOwn(after, path))];
}

/** A sitemap with a `lastmod` on each address that has a date and no `lastmod` yet. */
export function withDates(sitemap: string, dateOf: (path: string) => string | null | undefined): string {
  return sitemap.replace(/<url><loc>([^<]+)<\/loc>(?=([\s\S]*?)<\/url>)/g, (all, loc: string, rest: string) => {
    if (rest.includes('<lastmod>')) return all;
    const date = dateOf(new URL(loc).pathname);
    return date ? `${all}<lastmod>${date}</lastmod>` : all;
  });
}
