/**
 * What the home page shows, section by section. Every clip is a real generation from the showcase,
 * named by slug, so a clip that leaves the showcase fails the build here and not on the page.
 */
import { APPS } from './apps';
import { EFFECTS } from './effects';
import { MOVE_PAGES, type PresetPage } from './presetPages';
import type { CastId } from './episodes';
import type { NetworkId } from './platforms';
import { clipOf, CUT_THE_STRINGS, type FeedClip, type ShowcaseClip } from './showcase';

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
  readonly clip: FeedClip;
  readonly network: NetworkId;
  /** What the cast says under the clip. */
  readonly chat: readonly (readonly [CastId, string])[];
}

const post = (slug: string, network: NetworkId, ...chat: (readonly [CastId, string])[]): FeedPost => ({ clip: clip(slug), network, chat });

export const FEED: readonly FeedPost[] = [
  post('drive-drive-drive', 'tiktok', ['grok', 'Check his badge.'], ['deepseek', 'She went that way.']),
  { clip: CUT_THE_STRINGS, network: 'youtube', chat: [['gemini', 'AGAIN! AGAIN!'], ['deepseek', 'I could do that.']] },
  post('she-ate-the-ship', 'instagram', ['claude', 'That is a cargo ship.'], ['deepseek', 'It was lunch.']),
  post('he-let-me-in', 'tiktok', ['claude', 'He makes a good point.'], ['grok', 'Fire the horse.']),
  post('all-you-can-eat', 'instagram', ['gemini', 'Why are you on the belt?'], ['deepseek', 'The salmon was.']),
  post('play-dead', 'youtube', ['claude', 'I stand by the call.'], ['gpt', 'All three are fine.']),
  post('get-inside', 'tiktok', ['gpt', 'GET INSIDE!'], ['deepseek', 'I was inside.']),
];

if (FEED.length !== 7) throw new Error(`home: the feed has places for 7 clips, not ${FEED.length}`);

// ── clips to recreate ──

export const TREND_TABS = ['all', 'anime', 'camera', 'chaos'] as const;
export type TrendTab = (typeof TREND_TABS)[number];

export interface Trend {
  readonly clip: ShowcaseClip;
  readonly tabs: readonly TrendTab[];
}

/** In the order of the wall. Each tab has full rows of six on a wide screen. */
export const TRENDS: readonly Trend[] = (
  [
    ['viral-granny-chase', 'all', 'camera', 'chaos'],
    ['someones-at-the-door', 'all', 'camera'],
    ['the-last-dumpling', 'all', 'anime'],
    ['viral-duck-roll', 'all', 'chaos'],
    ['check-the-bag', 'all', 'anime', 'camera'],
    ['i-cast-nine-millimeter', 'all', 'camera', 'chaos'],
    ['i-bought-one', 'all', 'anime', 'chaos'],
    ['aisle-seat', 'all', 'chaos'],
    ['open-casket', 'all', 'anime'],
    ['two-minutes-in-the-box', 'all', 'anime'],
    ['the-upstairs-neighbor', 'all', 'anime'],
    ['please-open-the-door', 'all', 'camera'],
    ['wrong-backpack', 'anime', 'camera'],
    ['the-quiet-floor', 'anime'],
    ['do-you-accept-cookies', 'camera'],
    ['one-small-correction', 'anime', 'chaos'],
    ['package-delivered', 'camera'],
    ['front-camera', 'anime'],
    ['the-porch-light', 'camera'],
    ['kill-the-lights', 'anime'],
    ['drive-drive-drive', 'camera'],
    ['she-ate-the-ship', 'anime', 'chaos'],
    ['the-moon-has-a-handle', 'chaos'],
    ['one-second-of-silence', 'anime', 'chaos'],
    ['he-let-me-in', 'camera'],
    ['get-inside', 'chaos'],
    ['floor-level', 'camera'],
    ['play-dead', 'chaos'],
  ] as const
).map(([slug, ...tabs]) => ({ clip: clip(slug), tabs }));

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
  dub: clip('wrong-backpack'),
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
  ad: clip('the-moon-has-a-handle'),
  counts: { moves: MOVE_PAGES.length, apps: APPS.length, effects: EFFECTS.length },
} as const;

// ── the week ──

/** Seven posts, Monday to Sunday. */
export const WEEK: readonly { readonly clip: ShowcaseClip; readonly network: NetworkId }[] = [
  { clip: clip('drive-drive-drive'), network: 'tiktok' },
  { clip: clip('check-the-bag'), network: 'instagram' },
  { clip: clip('viral-granny-chase'), network: 'youtube' },
  { clip: clip('floor-level'), network: 'instagram' },
  { clip: clip('she-ate-the-ship'), network: 'tiktok' },
  { clip: clip('viral-duck-roll'), network: 'youtube' },
  { clip: clip('two-minutes-in-the-box'), network: 'instagram' },
];

/** The closing wall. */
export const CLOSING_ROWS: readonly (readonly ShowcaseClip[])[] = [
  ['loose-articles', 'cleared-for-takeoff', 'low-tide', 'take-a-bow', 'two-sugars', 'false-start'].map(clip),
];
