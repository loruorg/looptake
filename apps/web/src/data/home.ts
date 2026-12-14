/**
 * What the home page shows, section by section. Every list is real generations from the showcase.
 *
 * Each section reads a group from the manifests in `content/showcase/` (`scripts/import-showcase.mjs`):
 * new clips of the group come first, in manifest `order`, then the older clips. A remake takes the
 * place of the clip it replaces. So a new manifest changes the page with no edit here.
 */
import { inSlot, type ShowcaseClip } from './showcase';
import { MOVE_PAGES, type PresetPage } from './presetPages';

/** Where the main buttons go: sign-up, then the app. */
export const START_HREF = `/app/sign-up?next=${encodeURIComponent('/app')}`;

const tall = (clips: readonly ShowcaseClip[]) => clips.filter((c) => c.aspect === '9:16');
const unique = (clips: readonly ShowcaseClip[]) => [...new Set(clips)];

/** The brand clip with Loopy: kept for the brand pages, not the mascot rail. */
const BRAND = 'director';

/** The hero, landscape: the `hero` group, the strongest first. */
export const HERO_WIDE: readonly ShowcaseClip[] = inSlot('hero').filter((c) => c.aspect === '16:9');

/** The hero, portrait: the most intense vertical clips, new viral clips first. */
export const HERO_TALL: readonly ShowcaseClip[] = unique([...tall(inSlot('viral')), ...tall(inSlot('promos'))]).slice(0, 12);

/** The anime-in-real-life rail: the `mascots` group. */
export const MASCOTS: readonly ShowcaseClip[] = inSlot('mascots').filter((c) => c.slug !== BRAND);

/** The viral band: the `viral` group in three rows. */
const VIRAL = inSlot('viral').filter((c) => c.aspect !== '16:9');
export const VIRAL_ROWS: readonly (readonly ShowcaseClip[])[] = [0, 1, 2].map((row) => VIRAL.filter((_, i) => i % 3 === row));

/** Ads: the `promos` and `ugc-ads` groups, then the older ads. */
export const ADS: readonly ShowcaseClip[] = unique([...inSlot('promos'), ...inSlot('ugc-ads'), ...inSlot('ads')])
  .filter((c) => c.aspect !== '16:9')
  .slice(0, 8);

/** Camera moves with their real preview runs (group `presets`), trending moves first. */
export const MOVES: readonly PresetPage[] = MOVE_PAGES.filter((page) => page.clip).slice(0, 10);

/** The closing wall: the wide hero clips and the rest of the strongest work, in two rows. */
const CLOSING = unique([...HERO_WIDE, ...inSlot('production'), ...inSlot('explainers')]).filter((c) => c.aspect === '16:9');
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [0, 1].map((row) => CLOSING.filter((_, i) => i % 2 === row));

