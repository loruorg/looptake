/**
 * Copy by language. `t(lang)` is the dictionary for one language with English underneath, so a
 * keyed record (showcase clips, best-for lines, tags) that lacks an entry shows the English one.
 * Static keys cannot be missing: each language file is typed against `en.ts`.
 */

import { en, type Dict } from './en';
import { ko } from './ko';
import { ja } from './ja';
import { zhCn } from './zh-cn';
import { zhTw } from './zh-tw';
import { es } from './es';
import { ptBr } from './pt-br';
import { de } from './de';
import { LOCALE_INFO, type Locale } from './locales';

export * from './locales';
export type { Dict };

export const DICTIONARIES: Record<Locale, Dict> = {
  en,
  ko,
  ja,
  'zh-cn': zhCn,
  'zh-tw': zhTw,
  es,
  'pt-br': ptBr,
  de,
};

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** `over` on top of `base`, key by key. Arrays and strings come from `over` when it has them. */
function layer<T>(base: T, over: unknown): T {
  if (isObject(base) && isObject(over)) {
    const out: Record<string, unknown> = { ...base };
    for (const [key, value] of Object.entries(over)) out[key] = key in base ? layer(base[key as keyof T], value) : value;
    return out as T;
  }
  return (over ?? base) as T;
}

const cache = new Map<Locale, Dict>();

/** The dictionary for `lang`, with English under any keyed entry it lacks. */
export function t(lang: Locale): Dict {
  let dict = cache.get(lang);
  if (!dict) {
    dict = lang === 'en' ? en : layer(en, DICTIONARIES[lang]);
    cache.set(lang, dict);
  }
  return dict;
}

/** Fills `{name}` placeholders. An unknown name is left as written, so a typo shows on the page. */
export function fmt(text: string, vars: Record<string, string | number> = {}): string {
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in vars ? String(vars[name]) : whole));
}

export type Token = { text: string } | { key: string };

/** Splits a string at its placeholders, for copy that puts markup in the middle of a sentence. */
export function tokens(text: string): Token[] {
  return text
    .split(/(\{\w+\})/)
    .filter((part) => part !== '')
    .map((part) => {
      const m = /^\{(\w+)\}$/.exec(part);
      return m ? { key: m[1] } : { text: part };
    });
}

/** A count in the reader's language: `1,000` in English, `1.000` in German. */
export function num(n: number, lang: Locale): string {
  return n.toLocaleString(LOCALE_INFO[lang].tag);
}
