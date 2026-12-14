/**
 * The trend library, as the Trends screen shows it: what each kind of trend is, and the brief
 * that turns one into clips in the Lab (`/app/lab?brief=...`).
 */

export type TrendKind = 'format' | 'topic' | 'sound' | 'hashtag';
export type TrendPlatform = 'tiktok' | 'instagram' | 'youtube';

export interface Trend {
  id: string;
  platform: TrendPlatform;
  kind: TrendKind;
  title: string;
  /** A number and its unit, as the API words it: "1200 videos using it". */
  metric: string;
  observedAt: string | null;
}

export const TREND_KINDS: readonly { id: TrendKind; label: string; summary: string }[] = [
  { id: 'format', label: 'Formats', summary: 'Video structures that get more views than usual' },
  { id: 'topic', label: 'Topics', summary: 'What people post about today' },
  { id: 'sound', label: 'Sounds', summary: 'Audio that many new videos use' },
  { id: 'hashtag', label: 'Hashtags', summary: 'Tags on many new posts' },
];

export const TREND_PLATFORMS: readonly { id: TrendPlatform; label: string }[] = [
  { id: 'tiktok', label: 'TikTok' },
  { id: 'instagram', label: 'Instagram' },
  { id: 'youtube', label: 'YouTube Shorts' },
];

/** The longest brief a link carries; matches the Lab's `brief` parameter cap. */
export const BRIEF_MAX = 400;

const platformLabel = (platform: TrendPlatform): string =>
  TREND_PLATFORMS.find((entry) => entry.id === platform)?.label ?? platform;

/** The first line of a trend title, without quotes, so it cannot break the brief's quoting. */
function clean(title: string): string {
  return title.split(/\r?\n/)[0].replace(/["“”]/g, '').trim().slice(0, 120);
}

/** What to ask the Brief for, so the plan follows the trend and still stops the scroll. */
export function briefFor(trend: Pick<Trend, 'kind' | 'title' | 'platform'>): string {
  const title = clean(trend.title);
  const where = platformLabel(trend.platform);
  const ask = {
    format: `Make 3 short vertical videos in the "${title}" format that is trending on ${where}.`,
    topic: `Make 3 short vertical videos about "${title}", a topic trending on ${where} today.`,
    sound: `Make 3 short vertical videos to post with the trending ${where} sound "${title}". No dialogue, so the sound carries them.`,
    hashtag: `Make 3 short vertical videos for the ${title.startsWith('#') ? title : `#${title}`} hashtag on ${where}.`,
  }[trend.kind];
  return `${ask} Realistic, Twist 2 or higher, draft first, under $3 in total.`.slice(0, BRIEF_MAX);
}

/** The Lab address that opens the Brief with this trend's request in the box. */
export function labLinkFor(trend: Pick<Trend, 'kind' | 'title' | 'platform'>): string {
  return `/app/lab?brief=${encodeURIComponent(briefFor(trend))}`;
}
