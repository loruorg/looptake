/**
 * What the home page shows, section by section. Every clip is a real generation from the showcase,
 * named by slug, so a clip that leaves the showcase fails the build here and not on the page.
 */
import { APPS } from './apps';
import { EFFECTS } from './effects';
import { MOVE_PAGES, type PresetPage } from './presetPages';
import type { CastId } from './episodes';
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

export type { CastId };

/** The fan characters. Their names stay as they are in every language. */
export const CAST: Readonly<Record<CastId, { readonly name: string; readonly face: string }>> = {
  deepseek: { name: 'DeepSeek-chan', face: '/media/cast/deepseek/avatar.webp' },
  claude: { name: 'Claude-chan', face: '/media/cast/claude/avatar.webp' },
  gpt: { name: 'GPT-chan', face: '/media/cast/gpt/avatar.webp' },
  gemini: { name: 'Gemini-chan', face: '/media/cast/gemini/avatar.webp' },
  grok: { name: 'Grok-chan', face: '/media/cast/grok/avatar.webp' },
};
export const CAST_IDS = Object.keys(CAST) as readonly CastId[];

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

/** The production templates the start form offers, by id in `crates/core/src/production/templates.json`. */
export const START_TEMPLATES = ['micro-drama', 'series-episode', 'character-skit', 'music-video', 'ugc-ad', 'explainer'] as const;

// ── the studio ──

const movePage = (slug: string): PresetPage => {
  const found = MOVE_PAGES.find((page) => page.href === `/camera-moves/${slug}` && page.clip);
  if (!found) throw new Error(`home: no camera move "${slug}" with a clip`);
  return found;
};

export const STUDIO = {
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

export interface WeekPost {
  readonly image: string;
  readonly network: NetworkId;
}
const still = (who: CastId, network: NetworkId): WeekPost => ({ image: `/media/cast/${who}/scene.webp`, network });
const short = (slug: string, network: NetworkId): WeekPost => ({ image: clip(slug).thumb, network });

/** Seven posts, Monday to Sunday: the five stills of the cast and the two clips that stay. */
export const WEEK: readonly WeekPost[] = [
  still('deepseek', 'tiktok'),
  still('claude', 'instagram'),
  short('viral-granny-chase', 'youtube'),
  still('gpt', 'instagram'),
  still('grok', 'tiktok'),
  short('viral-duck-roll', 'youtube'),
  still('gemini', 'instagram'),
];

/** The closing wall. */
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [
  ['cast-roller-coaster', 'promo-lava-run', 'hero-kraken-lighthouse', 'hero-flame-dress', 'hero-falls-dive', 'hero-sprint-chalk'].map(clip),
];
