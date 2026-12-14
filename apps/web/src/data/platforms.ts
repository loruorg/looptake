/**
 * Networks and the one publishing platform. Mirrors `crates/core/src/platform.rs`.
 * Looptake publishes only through ViceVox; TikTok, Instagram and YouTube are networks that ViceVox
 * reaches, kept here for their caption and video rules. Lengths are UTF-16 code units.
 */

/** A network with its own caption and video rules. */
export type NetworkId = 'tiktok' | 'instagram' | 'youtube';

/** A `Platform` value: a network, or ViceVox, the only one an account or a post target can have. */
export type PlatformId = NetworkId | 'vicevox';

/** What one network will accept. Mirrors `PublishingConstraints`. */
export interface PublishingConstraints {
  /** Longest caption body, in UTF-16 code units. */
  readonly maxCaptionUnits: number;
  /** Longest title, where the network has one distinct from the caption. */
  readonly maxTitleUnits: number | null;
  /** Most hashtags the network will index. */
  readonly maxHashtags: number;
  /** Shortest video accepted, in seconds. */
  readonly minVideoSeconds: number;
  /** Longest video accepted, in seconds. */
  readonly maxVideoSeconds: number;
  /** Aspect ratios that publish without letterboxing. */
  readonly acceptedRatios: readonly string[];
}

export interface PlatformInfo<Id extends PlatformId = PlatformId> {
  readonly id: Id;
  /** The name a person reads. Matches `Platform::human_name`. */
  readonly name: string;
  /** The one-word form, for prose that already says "Reels" or "Shorts" elsewhere. */
  readonly short: string;
  /** The page that covers this platform end to end. */
  readonly page: string;
  /** One line for a card or a table cell. */
  readonly blurb: string;
  readonly constraints: PublishingConstraints;
}

/** The vertical frame all three prefer and two of them require. */
const VERTICAL_ONLY = ['9:16'] as const;

/** TikTok publishes square and landscape too, letterboxed in the feed. */
const ALL_RATIOS = ['9:16', '1:1', '16:9'] as const;

/** The three networks with their own pages and limits. */
export const PLATFORM_INFO: readonly PlatformInfo<NetworkId>[] = [
  {
    id: 'tiktok',
    name: 'TikTok',
    short: 'TikTok',
    page: '/auto-post-to-tiktok',
    blurb: 'Publish to TikTok accounts you connected in ViceVox.',
    constraints: {
      maxCaptionUnits: 2_200,
      maxTitleUnits: null,
      maxHashtags: 30,
      minVideoSeconds: 3,
      maxVideoSeconds: 600,
      acceptedRatios: ALL_RATIOS,
    },
  },
  {
    id: 'instagram',
    name: 'Instagram Reels',
    short: 'Instagram',
    page: '/auto-post-to-instagram',
    blurb: 'Publish Reels to a Business or Creator account through ViceVox. Vertical only.',
    constraints: {
      maxCaptionUnits: 2_200,
      maxTitleUnits: null,
      maxHashtags: 30,
      minVideoSeconds: 3,
      maxVideoSeconds: 900,
      acceptedRatios: VERTICAL_ONLY,
    },
  },
  {
    id: 'youtube',
    name: 'YouTube Shorts',
    short: 'YouTube',
    page: '/auto-post-to-youtube',
    blurb: 'Publish Shorts with a title and description through ViceVox.',
    constraints: {
      maxCaptionUnits: 5_000,
      maxTitleUnits: 100,
      maxHashtags: 15,
      minVideoSeconds: 1,
      maxVideoSeconds: 180,
      acceptedRatios: VERTICAL_ONLY,
    },
  },
];

/** The publishing platform. Every account and every post target is a ViceVox account. */
export const VICEVOX: PlatformInfo<'vicevox'> = {
  id: 'vicevox',
  name: 'ViceVox',
  short: 'ViceVox',
  page: '/integrations',
  blurb: 'Publish to the accounts you connected in ViceVox.',
  constraints: {
    maxCaptionUnits: 5_000,
    maxTitleUnits: 300,
    maxHashtags: 30,
    minVideoSeconds: 1,
    maxVideoSeconds: 900,
    acceptedRatios: ALL_RATIOS,
  },
};

/** Whether a ViceVox network name is one of the three networks with their own rules. */
export function isNetwork(id: string | null | undefined): id is NetworkId {
  return id === 'tiktok' || id === 'instagram' || id === 'youtube';
}

/** The rules for a ViceVox account's network, or null for a network without its own entry. */
export function networkInfo(id: string | null | undefined): PlatformInfo<NetworkId> | null {
  return isNetwork(id) ? platformById(id) : null;
}

/** Every network ViceVox publishes to: the values of an account's `vicevoxPlatform`. */
export const VICEVOX_NETWORKS = [
  { id: 'tiktok', name: 'TikTok' },
  { id: 'instagram', name: 'Instagram' },
  { id: 'youtube', name: 'YouTube' },
  { id: 'facebook', name: 'Facebook' },
  { id: 'linkedin', name: 'LinkedIn' },
  { id: 'pinterest', name: 'Pinterest' },
  { id: 'reddit', name: 'Reddit' },
  { id: 'x', name: 'X' },
  { id: 'threads', name: 'Threads' },
  { id: 'bluesky', name: 'Bluesky' },
  { id: 'mastodon', name: 'Mastodon' },
  { id: 'discord', name: 'Discord' },
] as const;

/** Title limits of the networks that have no `PLATFORM_INFO` entry, as `NetworkLimits` in crates/core sets them. */
export const NETWORK_TITLE_UNITS: Readonly<Record<string, number>> = { pinterest: 100, reddit: 300 };

/** The name of a ViceVox network (`tiktok`, `linkedin`, ...), as a person reads it. */
export function socialPlatformName(id: string): string {
  if (id === VICEVOX.id) return VICEVOX.name;
  const known = VICEVOX_NETWORKS.find((network) => network.id === id);
  return known ? known.name : id.charAt(0).toUpperCase() + id.slice(1);
}

export function platformById(id: NetworkId): PlatformInfo<NetworkId> {
  const found = PLATFORM_INFO.find((p) => p.id === id);
  if (!found) throw new Error(`unknown platform: ${id}`);
  return found;
}

/** The other two, for the sideways links every leaf page owes its siblings. */
export function otherPlatforms(id: NetworkId): readonly PlatformInfo<NetworkId>[] {
  return PLATFORM_INFO.filter((p) => p.id !== id);
}

/** `600` becomes `600 seconds (10 minutes)`. Below a minute it stays as seconds. */
export function secondsLabel(seconds: number): string {
  if (seconds < 60) return `${seconds} ${seconds === 1 ? 'second' : 'seconds'}`;
  const minutes = seconds / 60;
  const rounded = Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1);
  return `${seconds} seconds (${rounded} minutes)`;
}

/** `2200` becomes `2,200`. Grouped, because a four-digit limit is read as a quantity. */
export function units(n: number): string {
  return n.toLocaleString('en-US');
}

/** Webhook events. */
export const WEBHOOK_EVENTS = [
  { name: 'post.published', when: 'A post reached every account it targeted.' },
  { name: 'post.failed', when: 'A post failed on at least one account, with the reason.' },
  { name: 'content.ready', when: 'A render finished and the video is ready to download.' },
  { name: 'usage.threshold', when: 'The team used 80% or 100% of its month.' },
] as const;
