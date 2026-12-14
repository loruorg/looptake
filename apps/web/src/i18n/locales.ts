/**
 * The site's languages and the paths that exist in each. English is the default and has no
 * prefix; every other language lives under `/<code>`. Only the pages in `TRANSLATED_PATHS` are
 * translated; every other link from a translated page goes to the English page.
 */

export const LOCALES = ['en', 'ko', 'ja', 'zh-cn', 'zh-tw', 'es', 'pt-br', 'de'] as const;

export type Locale = (typeof LOCALES)[number];

export const DEFAULT_LOCALE: Locale = 'en';

/** Every language but the default: the `[lang]` routes build these. */
export const PREFIXED_LOCALES = LOCALES.filter((l): l is Exclude<Locale, 'en'> => l !== DEFAULT_LOCALE);

export interface LocaleInfo {
  /** `<html lang>` and `hreflang`, BCP 47. */
  tag: string;
  /** The language's own name, for the switcher. */
  name: string;
  /** Open Graph locale. */
  og: string;
}

export const LOCALE_INFO: Record<Locale, LocaleInfo> = {
  en: { tag: 'en', name: 'English', og: 'en_US' },
  ko: { tag: 'ko', name: '한국어', og: 'ko_KR' },
  ja: { tag: 'ja', name: '日本語', og: 'ja_JP' },
  'zh-cn': { tag: 'zh-CN', name: '简体中文', og: 'zh_CN' },
  'zh-tw': { tag: 'zh-TW', name: '繁體中文', og: 'zh_TW' },
  es: { tag: 'es', name: 'Español', og: 'es_ES' },
  'pt-br': { tag: 'pt-BR', name: 'Português (Brasil)', og: 'pt_BR' },
  de: { tag: 'de', name: 'Deutsch', og: 'de_DE' },
};

/** Pages that exist in every language, as English paths. */
export const TRANSLATED_PATHS = ['/', '/pricing', '/models'] as const;

export function isLocale(value: string): value is Locale {
  return (LOCALES as readonly string[]).includes(value);
}

/** The path without a trailing slash or `.html`, `/` for the root. */
function clean(path: string): string {
  const stripped = path.replace(/\.html$/, '').replace(/\/index$/, '').replace(/\/$/, '');
  return stripped || '/';
}

/** The English path and the language of a URL path: `/ja/pricing` is `{ lang: 'ja', path: '/pricing' }`. */
export function splitPath(pathname: string): { lang: Locale; path: string } {
  const path = clean(pathname);
  const [, first, ...rest] = path.split('/');
  if (first && first !== DEFAULT_LOCALE && isLocale(first)) {
    return { lang: first, path: clean(`/${rest.join('/')}`) };
  }
  return { lang: DEFAULT_LOCALE, path };
}

/** True when `path` (an English path, query and hash ignored) has a page in every language. */
export function isTranslated(path: string): boolean {
  return (TRANSLATED_PATHS as readonly string[]).includes(clean(path.split(/[?#]/)[0]));
}

/**
 * Where a link from a page in `lang` should go. A translated page gets its twin in `lang`; any
 * other path stays English. The query string and hash are kept.
 */
export function localizeHref(href: string, lang: Locale): string {
  if (lang === DEFAULT_LOCALE || !href.startsWith('/')) return href;
  const [, path = '/', tail = ''] = /^([^?#]*)(.*)$/.exec(href) ?? [];
  if (!isTranslated(path)) return href;
  const base = clean(path);
  return `/${lang}${base === '/' ? '' : base}${tail}`;
}

/**
 * The page in `target` that matches the current page: its twin when the page is translated,
 * that language's home page otherwise.
 */
export function switchHref(pathname: string, target: Locale): string {
  const { path } = splitPath(pathname);
  return localizeHref(isTranslated(path) ? path : '/', target);
}

/** `hreflang` alternates for a translated page, with x-default on English. */
export function alternates(path: string): { hreflang: string; href: string }[] {
  if (!isTranslated(path)) return [];
  return [
    ...LOCALES.map((l) => ({ hreflang: LOCALE_INFO[l].tag, href: localizeHref(path, l) })),
    { hreflang: 'x-default', href: clean(path) },
  ];
}
