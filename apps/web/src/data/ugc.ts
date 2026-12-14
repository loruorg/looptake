/**
 * The AI UGC clips on the home page: one clip per format and one per language. Every one is a
 * showcase clip. A slug that is not in the showcase is left out, so the page shows only what
 * exists.
 */
import { UGC, type UgcClip, type UgcFormat } from './showcase';

/** The primary language subtag: `pt` for `pt-BR`. */
const base = (tag: string) => tag.split('-')[0].toLowerCase();

const bySlug = new Map(UGC.map((clip) => [clip.slug, clip]));

/** The formats in the order the page lists them. */
export const FORMATS: readonly UgcFormat[] = [
  'testimonial',
  'unboxing',
  'street-interview',
  'grwm',
  'podcast',
  'before-after',
  'review',
  'demo',
  'reaction',
  'tutorial',
];

/** One clip per format that has one: English first, and not one of `shown` if it can. */
export function formatClips(shown: ReadonlySet<string> = new Set()): { format: UgcFormat; clip: UgcClip }[] {
  const rank = (clip: UgcClip) => Number(shown.has(clip.slug)) * 2 + Number(base(clip.lang) !== 'en');
  const pool = [...UGC].sort((a, b) => rank(a) - rank(b));
  return FORMATS.flatMap((format) => {
    const clip = pool.find((c) => c.format === format);
    return clip ? [{ format, clip }] : [];
  });
}

/** The languages row, in this order: one clip each. */
const LANGUAGE_ROW = ['en', 'es', 'de', 'ja', 'pt-BR', 'ko'];
/** The English clip in the row: one the hero and the formats do not play. */
const ENGLISH_IN_ROW = 'sneaker-street';

/** The languages row: one clip per language. */
export function languageClips(): UgcClip[] {
  return LANGUAGE_ROW.flatMap((lang) => {
    const clip = lang === 'en' ? bySlug.get(ENGLISH_IN_ROW) : UGC.find((c) => c.lang === lang);
    return clip ? [clip] : [];
  });
}

/** The language's own name, for a label under its clip: "Deutsch" for `de`. */
export function languageName(tag: string): string {
  const name = new Intl.DisplayNames([tag], { type: 'language' }).of(tag) ?? tag;
  return name.charAt(0).toLocaleUpperCase(tag) + name.slice(1);
}
