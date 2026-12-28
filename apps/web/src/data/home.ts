/**
 * What the home page shows, section by section. Every clip is a real generation from the showcase,
 * named by slug, so a clip that leaves the showcase fails the build here and not on the page.
 */
import { APPS } from './apps';
import { EFFECTS } from './effects';
import { MOVE_PAGES, type PresetPage } from './presetPages';
import type { NetworkId } from './platforms';
import { clipOf, type ShowcaseClip } from './showcase';

/** Where the main buttons go: sign-up, then the app. */
export const START_HREF = `/app/sign-up?next=${encodeURIComponent('/app')}`;

/** Sign-up with a clip's idea, which opens as a new production. */
export const recreateHref = (clip: ShowcaseClip): string =>
  `/app/sign-up?${new URLSearchParams({ template: clip.characters ? 'character-skit' : 'ugc-ad', idea: clip.brief ?? clip.hook })}`;

const clip = (slug: string): ShowcaseClip => {
  const found = clipOf(slug);
  if (!found) throw new Error(`home: no clip "${slug}" in the showcase`);
  return found;
};

// ── the cast ──

export type CastId = 'deepseek' | 'claude' | 'gpt' | 'gemini' | 'grok';

/** The fan characters. Their names stay as they are in every language. */
export const CAST: Readonly<Record<CastId, { readonly name: string; readonly face: string }>> = {
  deepseek: { name: 'DeepSeek-chan', face: '/media/cast/deepseek-face.webp' },
  claude: { name: 'Claude-chan', face: '/media/cast/claude-face.webp' },
  gpt: { name: 'GPT-chan', face: '/media/cast/gpt-face.webp' },
  gemini: { name: 'Gemini-chan', face: '/media/cast/gemini-face.webp' },
  grok: { name: 'Grok-chan', face: '/media/cast/grok-face.webp' },
};

/** A cut-out loop of a character: its file under `public/media/cast` and its size in pixels. */
export const CAST_LOOPS = {
  'deepseek-sit': { width: 346, height: 480 },
  'grok-lean': { width: 216, height: 480 },
  'gemini-run': { width: 336, height: 400 },
  'claude-tea': { width: 258, height: 480 },
  'gpt-type': { width: 402, height: 440 },
} as const;
export type CastLoopId = keyof typeof CAST_LOOPS;

// ── the hero feed ──

export interface FeedPost {
  readonly clip: ShowcaseClip;
  readonly network: NetworkId;
  /** What the cast says under the clip. */
  readonly chat: readonly (readonly [CastId, string])[];
}

const post = (slug: string, network: NetworkId, ...chat: (readonly [CastId, string])[]): FeedPost => ({ clip: clip(slug), network, chat });

export const FEED: readonly FeedPost[] = [
  post('cast-kaiju-harbor', 'tiktok', ['claude', 'That is a cargo ship.'], ['deepseek', 'It is lunch.']),
  post('cast-gym-right', 'instagram', ['grok', 'Now with two plates more.'], ['claude', 'You’re absolutely right!']),
  post('viral-one-fry', 'youtube', ['gemini', 'Drop the fries, Dave!'], ['grok', 'Skill issue.']),
  post('cast-sub-agents', 'tiktok', ['gpt', 'He said a few.'], ['claude', 'I am being thorough.']),
  post('cast-tornado-tub', 'instagram', ['gpt', 'Get out of there!'], ['deepseek', 'The water is warm.']),
  post('viral-bear-delivery', 'youtube', ['deepseek', 'Is that pizza?'], ['gpt', 'Is that a BEAR?']),
  post('cast-subway-drums', 'tiktok', ['gpt', 'My ears.'], ['gemini', 'AGAIN!']),
];

// ── clips to recreate ──

export const TREND_TABS = ['all', 'anime', 'chaos', 'ads'] as const;
export type TrendTab = (typeof TREND_TABS)[number];

export interface Trend {
  readonly clip: ShowcaseClip;
  readonly tabs: readonly TrendTab[];
}

const trends = (tab: Exclude<TrendTab, 'all'>, front: readonly string[], rest: readonly string[]): Trend[] => [
  ...front.map((slug) => ({ clip: clip(slug), tabs: ['all', tab] as const })),
  ...rest.map((slug) => ({ clip: clip(slug), tabs: [tab] as const })),
];

const ANIME = trends(
  'anime',
  ['cast-goose-rider', 'cast-night-drift', 'cast-gpus-melting', 'cast-penalty', 'cast-doorbell-rice', 'cast-banana-dive', 'cast-train-duel'],
  ['cast-kaiju-harbor', 'cast-gym-right', 'cast-sub-agents', 'cast-tornado-tub', 'cast-subway-drums'],
);
const CHAOS = trends('chaos', ['viral-trex-wash', 'viral-granny-chase', 'viral-duck-roll'], ['viral-washer-escape', 'viral-one-fry', 'viral-bear-delivery']);
const ADS = trends('ads', ['ugc-dragon-sauce', 'ugc-jet-vacuum'], ['promo-burger-drop', 'promo-storm-can', 'promo-can-ice', 'promo-perfume-orbit']);

/** Mixed for the first tab: an anime clip, then one of another kind. */
export const TRENDS: readonly Trend[] = (() => {
  const others = [ADS[0], CHAOS[0], ADS[1], CHAOS[1], CHAOS[2], ...CHAOS.slice(3), ...ADS.slice(2)];
  return Array.from({ length: Math.max(ANIME.length, others.length) }, (_, i) => [ANIME[i], others[i]]).flat().filter((t) => t !== undefined);
})();

// ── the episode ──

export interface EpisodeScene {
  /** Seconds. */
  readonly at: number;
  readonly still: string;
}

/** A spoken line: who says it (null for a voice off screen), when, and the words. */
export interface EpisodeLine {
  readonly at: number;
  readonly to: number;
  readonly who: CastId | null;
  readonly text: string;
}

/** The finished episode, with the timeline it was cut on. */
export const EPISODE = {
  clip: clip('story-rice-job'),
  cast: ['claude', 'gpt', 'deepseek', 'grok', 'gemini'] satisfies readonly CastId[],
  scenes: [0, 8.8, 15, 20.7, 27.75, 36.55].map((at, i) => ({ at, still: `/media/cast/scene-${i + 1}.webp` })) satisfies readonly EpisodeScene[],
  lines: [
    { at: 0.6, to: 2.1, who: 'claude', text: 'The plan is simple.' },
    { at: 4.05, to: 6.35, who: 'grok', text: 'This is a terrible plan. I love it.' },
    { at: 7.85, to: 8.8, who: 'deepseek', text: 'Rice.' },
    { at: 15.4, to: 16.4, who: 'gpt', text: 'Thinking.' },
    { at: 17.1, to: 18.1, who: 'grok', text: 'Think faster.' },
    { at: 26.15, to: 27.45, who: null, text: 'Run! RUN!' },
    { at: 30.05, to: 32.85, who: null, text: 'They’re throwing rice. I repeat: rice.' },
    { at: 37.75, to: 39.05, who: 'deepseek', text: 'Worth it.' },
  ] satisfies readonly EpisodeLine[],
  /** The loudness of the mix, 0 to 100, in equal steps over the episode. */
  peaks: [
    26, 51, 68, 43, 30, 35, 63, 58, 14, 52, 49, 44, 61, 27, 55, 45, 60, 27, 63, 32, 30, 34, 28, 30, 34, 60, 9, 40, 35, 53, 43, 42, 22, 53, 47, 89, 51, 55, 55, 53, 53, 43, 34, 60, 79, 86, 75, 54,
    75, 100, 90, 72, 71, 65, 52, 49, 39, 52, 44, 65, 51, 74, 59, 46, 42, 52, 56, 45, 50, 62, 19, 48, 33, 46, 26, 37, 41, 38, 42, 45, 53, 47, 37, 6, 7, 23, 47, 8, 9, 7, 17, 42, 29, 11, 4, 4,
  ],
} as const;

/** The production templates the start form offers, by id in `crates/core/src/production/templates.json`. */
export const START_TEMPLATES = ['micro-drama', 'series-episode', 'character-skit', 'music-video', 'ugc-ad', 'explainer'] as const;

// ── the studio ──

const movePage = (slug: string): PresetPage => {
  const found = MOVE_PAGES.find((page) => page.href === `/camera-moves/${slug}` && page.clip);
  if (!found) throw new Error(`home: no camera move "${slug}" with a clip`);
  return found;
};

export const STUDIO = {
  sheet: '/media/cast/deepseek-sheet.webp',
  castClips: ['cast-kaiju-harbor', 'cast-tornado-tub', 'cast-doorbell-rice'].map(clip),
  moves: ['bullet-time-effect', 'crash-zoom', 'fpv-drone-shot'].map(movePage),
  dub: clip('cast-gym-right'),
  /** The line of the dubbed clip, in the languages it cycles through. */
  dubLines: [
    { lang: 'en', text: 'You’re absolutely right!' },
    { lang: 'es', text: '¡Tienes toda la razón!' },
    { lang: 'ja', text: 'まったくその通りです！' },
    { lang: 'de', text: 'Du hast völlig recht!' },
    { lang: 'pt-BR', text: 'Você está coberto de razão!' },
    { lang: 'ko', text: '정말 맞는 말씀이에요!' },
  ],
  effects: ['preset-turn-to-gold', 'preset-shatter', 'preset-claymation', 'preset-set-on-fire', 'preset-giant-product', 'preset-freeze', 'preset-disintegrate', 'preset-explode'].map(clip),
  ad: clip('promo-storm-can'),
  counts: { moves: MOVE_PAGES.length, apps: APPS.length, effects: EFFECTS.length },
} as const;

// ── the week ──

/** Seven posts, Monday to Sunday. */
export const WEEK: readonly { readonly clip: ShowcaseClip; readonly network: NetworkId }[] = [
  { clip: clip('cast-doorbell-rice'), network: 'tiktok' },
  { clip: clip('ugc-dragon-sauce'), network: 'instagram' },
  { clip: clip('cast-night-drift'), network: 'youtube' },
  { clip: clip('viral-trex-wash'), network: 'tiktok' },
  { clip: clip('cast-goose-rider'), network: 'instagram' },
  { clip: clip('promo-storm-can'), network: 'youtube' },
  { clip: clip('story-rice-job'), network: 'tiktok' },
];

/** The closing wall. */
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [
  ['cast-roller-coaster', 'promo-lava-run', 'hero-kraken-lighthouse', 'hero-flame-dress', 'hero-falls-dive', 'hero-sprint-chalk'].map(clip),
];
