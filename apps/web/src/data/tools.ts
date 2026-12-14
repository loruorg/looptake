/** Numbers the free tools print and their islands enforce. Caption limits come from platforms.ts. */
import { MEDIA_RETENTION } from '../lib/site';
import { PLATFORM_INFO } from './platforms';
import { LANGUAGE_COUNT } from './languages';

// ── captions ──

/** The tightest caption limit across platforms: fit this and the caption fits everywhere. */
export const TIGHTEST_CAPTION_UNITS = Math.min(
  ...PLATFORM_INFO.map((platform) => platform.constraints.maxCaptionUnits),
);

// ── free UGC tier ──

/** Short-form speaking pace. Errs fast so estimates do not run short. */
export const SPEAKING_RATE_WPM = 150;

/** Seconds a script of `words` words takes to say, rounded up. */
export function scriptSeconds(words: number): number {
  return Math.ceil((words / SPEAKING_RATE_WPM) * 60);
}

/** How long a free render may run. Mirrored in apps/api tools.rs. */
export const FREE_UGC_SECONDS = 15;

/** Free renders per account per day. */
export const FREE_UGC_PER_DAY = 1;

/** Words that fit in FREE_UGC_SECONDS. */
export const FREE_UGC_WORD_CAP = Math.floor((SPEAKING_RATE_WPM * FREE_UGC_SECONDS) / 60);

export interface FreeLimit {
  readonly what: string;
  readonly value: string;
}

export const FREE_UGC_LIMITS: readonly FreeLimit[] = [
  { what: 'Renders', value: `${FREE_UGC_PER_DAY} a day, per account` },
  { what: 'Length', value: `Up to ${FREE_UGC_SECONDS} seconds, about ${FREE_UGC_WORD_CAP} words` },
  { what: 'Frame', value: '1080 by 1920, 9:16, with burned-in captions' },
  { what: 'Language', value: `English. The app has ${LANGUAGE_COUNT} languages` },
  { what: 'Watermark', value: 'looptake.com in the corner' },
  { what: 'Kept', value: MEDIA_RETENTION.charAt(0).toUpperCase() + MEDIA_RETENTION.slice(1) },
  { what: 'Not included', value: 'Scheduling, auto-posting, automations and the API' },
];

export { UGC_CHARACTERS, UGC_PRESET_COUNT } from './characters';
export type { UgcCharacter } from './characters';

// ── stat video ──

export const STAT_VIDEO_DURATION_MS = 6000;
export const STAT_VIDEO_FPS = 30;


export interface StatPreset {
  readonly id: string;
  readonly value: string;
  readonly label: string;
  readonly source: string;
}

/** Example shapes, not claims about Looptake. */
export const STAT_PRESETS: readonly StatPreset[] = [
  { id: 'count', value: '12,480', label: 'orders shipped this quarter', source: 'Your own dashboard' },
  { id: 'multiple', value: '3.2x', label: 'return on ad spend', source: 'Your ad account' },
  { id: 'fall', value: '-41%', label: 'time to first reply', source: 'Your support tool' },
];
