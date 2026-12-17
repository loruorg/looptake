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

/** The wide hero clips, the strongest first. */
const HERO_WIDE: readonly ShowcaseClip[] = inSlot('hero').filter((c) => c.aspect === '16:9');

/**
 * The first-screen wall: five columns of five clips, mixed tall, wide and square. A phone shows
 * the first four columns, so the strongest clips go there. `T` takes the next tall clip, `W` the
 * next wide one, `S` the next square one (a tall one when none is left).
 */
const HERO_SHAPES = ['TWTWT', 'WTSTW', 'TTWTW', 'WTWTT', 'TWTTW'];
const heroQueues = {
  T: unique([...tall(inSlot('viral')), ...tall(inSlot('mascots')), ...tall(inSlot('promos')), ...tall(inSlot('ugc-ads'))]),
  W: unique([...HERO_WIDE, ...inSlot('presets').filter((c) => c.aspect === '16:9')]),
  S: unique([...inSlot('promos'), ...inSlot('ugc-ads')].filter((c) => c.aspect === '1:1')),
};
const heroTake = (shape: string): ShowcaseClip[] => {
  const queue = shape === 'S' && heroQueues.S.length ? heroQueues.S : shape === 'W' ? heroQueues.W : heroQueues.T;
  const clip = queue.shift();
  return clip ? [clip] : [];
};
export const HERO_COLUMNS: readonly (readonly ShowcaseClip[])[] = HERO_SHAPES.map((column) => [...column].flatMap(heroTake));

/** The anime-in-real-life rail: the `mascots` group. */
export const MASCOTS: readonly ShowcaseClip[] = inSlot('mascots');

/** The viral band: the `viral` group in three rows. */
const VIRAL = inSlot('viral').filter((c) => c.aspect !== '16:9');
export const VIRAL_ROWS: readonly (readonly ShowcaseClip[])[] = [0, 1, 2].map((row) => VIRAL.filter((_, i) => i % 3 === row));

/** Ads: the `promos` and `ugc-ads` groups, then the older ads. */
export const ADS: readonly ShowcaseClip[] = unique([...inSlot('promos'), ...inSlot('ugc-ads'), ...inSlot('ads')])
  .filter((c) => c.aspect !== '16:9')
  .slice(0, 8);

/** Camera moves with their real preview runs (group `presets`), trending moves first. */
export const MOVES: readonly PresetPage[] = MOVE_PAGES.filter((page) => page.clip).slice(0, 10);

/**
 * The closing wall: the wide hero clips and the rest of the strongest work. Both rows hold every
 * clip, the second starting halfway, so each row is wider than a 1920 screen even when it stands
 * still under reduced motion.
 */
const CLOSING = unique([...HERO_WIDE, ...inSlot('production'), ...inSlot('explainers')]).filter((c) => c.aspect === '16:9');
const half = Math.ceil(CLOSING.length / 2);
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [CLOSING, [...CLOSING.slice(half), ...CLOSING.slice(0, half)]];

