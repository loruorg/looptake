/**
 * Catalog lookups for the home page. Model ids are catalog ids and are checked at build; prices
 * are the catalog's or the showcase run's, never typed here.
 */

import { CATALOG } from './catalog.gen';
import type { ShowcaseClip } from './showcase';
import type { CatalogModel } from '../lib/catalog';

export function model(id: string): CatalogModel {
  const found = CATALOG.models.find((m) => m.id === id);
  if (!found) throw new Error(`landing.ts: "${id}" is not in the catalog`);
  return found;
}

export const MODEL_COUNT = CATALOG.models.length;
export const VIDEO_MODEL_COUNT = CATALOG.models.filter((m) => m.kind === 'video').length;
export const IMAGE_MODEL_COUNT = CATALOG.models.filter((m) => m.kind === 'image').length;

/**
 * Where to remake a showcase clip: the Lab with the same model, prompt and settings; for a
 * Studio render, Create with its title as the prompt; for a clip a Brief plan made, the Brief
 * with its brief.
 */
export function remakeHref(clip: Pick<ShowcaseClip, 'slug' | 'group' | 'title' | 'brief'>): string {
  if (clip.group === 'studio') return `/app/create?prompt=${encodeURIComponent(clip.title)}`;
  if (clip.brief) return `/app/lab?brief=${encodeURIComponent(clip.brief)}`;
  return `/app/lab?from=${encodeURIComponent(clip.slug)}`;
}
