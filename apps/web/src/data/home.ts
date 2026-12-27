/**
 * What the home page shows, section by section. Every list is real generations from the showcase.
 *
 * Each section reads a group from the manifests in `content/showcase/` (`scripts/import-showcase.mjs`):
 * new clips of the group come first, in manifest `order`, then the older clips. A remake takes the
 * place of the clip it replaces. So a new manifest changes the page with no edit here.
 */
import { STILLS, clipOf, inSlot, type ShowcaseClip, type ShowcaseStill } from './showcase';
import { MOVE_PAGES, type PresetPage } from './presetPages';

/** Where the main buttons go: sign-up, then the app. */
export const START_HREF = `/app/sign-up?next=${encodeURIComponent('/app')}`;

const unique = (clips: readonly ShowcaseClip[]) => [...new Set(clips)];

/** The wide hero clips, the strongest first. */
const HERO_WIDE: readonly ShowcaseClip[] = inSlot('hero').filter((c) => c.aspect === '16:9');

const still = (slug: string): ShowcaseStill => {
  const found = STILLS.find((s) => s.slug === slug);
  if (!found) throw new Error(`home: no still "${slug}" in the showcase`);
  return found;
};
const clip = (slug: string): ShowcaseClip => {
  const found = clipOf(slug);
  if (!found) throw new Error(`home: no clip "${slug}" in the showcase`);
  return found;
};

/** A shot of the hero's episode: when it starts, its still, and the two colours of its light. */
export interface EpisodeShot {
  readonly at: number;
  readonly still: string;
  readonly light: readonly [string, string];
}

/** The hero's episode, with the character sheets it was made from and its storyboard. */
export const EPISODE = {
  clip: clip('prod-not-a-diamond'),
  cast: [
    { name: 'Mara', face: '/media/not-a-diamond-mara.jpg', sheet: still('prod-sheet-mara') },
    { name: 'Juno', face: '/media/not-a-diamond-juno.jpg', sheet: still('prod-sheet-juno') },
  ],
  shots: [
    { at: 0, still: '/media/not-a-diamond-shot-1.jpg', light: ['#c4202f', '#0f4a52'] },
    { at: 4, still: '/media/not-a-diamond-shot-2.jpg', light: ['#b8741c', '#0e5a5c'] },
    { at: 8, still: '/media/not-a-diamond-shot-3.jpg', light: ['#96202c', '#1f4650'] },
    { at: 14, still: '/media/not-a-diamond-shot-4.jpg', light: ['#3f8f96', '#0c4350'] },
    { at: 20, still: '/media/not-a-diamond-shot-5.jpg', light: ['#0a7fd6', '#0d2f7a'] },
    { at: 26, still: '/media/not-a-diamond-shot-6.jpg', light: ['#c0622a', '#14646a'] },
  ] satisfies readonly EpisodeShot[],
};

/** The production templates the start form offers, by id in `crates/core/src/production/templates.json`. */
export const START_TEMPLATES = ['micro-drama', 'series-episode', 'character-skit', 'music-video', 'ugc-ad', 'explainer'] as const;

/** The anime-in-real-life rail: the `mascots` group. */
export const MASCOTS: readonly ShowcaseClip[] = inSlot('mascots');

/** The viral band: the `viral` group in two rows. */
const VIRAL = inSlot('viral').filter((c) => c.aspect !== '16:9');
export const VIRAL_ROWS: readonly (readonly ShowcaseClip[])[] = [0, 1].map((row) => VIRAL.filter((_, i) => i % 2 === row));

/** Ads: two creator ads beside two product films. */
const tallOf = (group: 'promos' | 'ugc-ads') => inSlot(group).filter((c) => c.aspect === '9:16').slice(0, 2);
export const ADS: readonly ShowcaseClip[] = unique([...tallOf('ugc-ads'), ...tallOf('promos')]);

/** Camera moves with their real preview runs (group `presets`), trending moves first. */
export const MOVES: readonly PresetPage[] = MOVE_PAGES.filter((page) => page.clip).slice(0, 5);

/**
 * The closing wall: the wide hero clips and the rest of the strongest work. Both rows hold every
 * clip, the second starting halfway, so each row is wider than a 1920 screen even when it stands
 * still under reduced motion.
 */
const CLOSING = unique([...HERO_WIDE, ...inSlot('production'), ...inSlot('explainers')]).filter((c) => c.aspect === '16:9');
const half = Math.ceil(CLOSING.length / 2);
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [CLOSING, [...CLOSING.slice(half), ...CLOSING.slice(0, half)]];

