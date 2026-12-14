/**
 * Plan copy and team limits for every page. The plan figures come from `plans.gen.ts` (generated
 * from `crates/core/src/plan.rs`) through `cloudPlans.ts`; this file adds copy and helpers only.
 * Money is integer cents or whole dollars. No page names a budget: plans show "about N" counts.
 */

import { LIMITS, PAST_DUE_GRACE_DAYS, USAGE_PRICES, type GeneratedQuota } from './plans.gen';
import { FAIR_USE, FROM_USD } from './cloudPlans';

export { LIMITS, PAST_DUE_GRACE_DAYS };

/** The canonical claims, word for word, so every page says them the same way. */
export const CLAIMS = {
  models: 'Every image, video and audio model. One plan. Every price on the page.',
  billing: 'You see what a job uses before you run it. A failed job uses nothing.',
  plans: `A free plan, and paid plans from $${FROM_USD} a month. Every paid plan has unlimited models.`,
} as const;

/** The fair-use rule of the relaxed queue, in one sentence. */
export const FAIR_USE_TEXT =
  `Unlimited models run in a relaxed queue, one job at a time. Past ${FAIR_USE.images.toLocaleString('en-US')} images ` +
  `or ${FAIR_USE.videoDrafts} video drafts a day per seat, relaxed jobs wait ${FAIR_USE.waitMinutes} minutes between runs.`;

// ── limits ──

export type Quota = number | 'unlimited';

const quota = (value: GeneratedQuota): Quota => (value === null ? 'unlimited' : value);

/** The limits every team works under, for the pages that print them. */
export const TEAM_LIMITS = {
  workspaces: quota(LIMITS.workspaces),
  accounts: quota(LIMITS.accounts),
  automationsPerMonth: quota(LIMITS.automationsPerMonth),
  contentPiecesPerMonth: quota(LIMITS.contentPiecesPerMonth),
  turboPostsPerMonth: quota(LIMITS.turboPostsPerMonth),
  influencers: LIMITS.influencers,
  scriptCharacters: LIMITS.ugcCharacters,
  maxResolution: LIMITS.maxResolution,
} as const;

export function quotaLabel(q: Quota): string {
  return q === 'unlimited' ? 'Unlimited' : q.toLocaleString('en-US');
}

/** The longest UGC script, e.g. "5,000". */
export const MAX_SCRIPT_CHARACTERS = LIMITS.ugcCharacters.toLocaleString('en-US');

/** Presenters a team may keep. */
export const MAX_INFLUENCERS = LIMITS.influencers;

// ── usage ──

/** What never counts against a plan: no model runs. */
export const FREE_ACTIONS: readonly string[] = [
  'Rendering text and slideshow formats',
  'Editing and captions',
  'Scheduling and auto-posting',
  'Analytics and reports',
];

// ── helpers ──

export function usd(cents: number): string {
  return cents % 100 === 0 ? `$${(cents / 100).toLocaleString('en-US')}` : `$${(cents / 100).toFixed(2)}`;
}

// ── flat prices ──

const USAGE_LABELS: Record<string, string> = {
  image: 'AI image',
  premium_video: 'Premium AI video',
  influencer_video_per_second: 'Influencer talking-head video',
  influencer_preview: 'AI influencer preview',
  studio_render: 'Studio render (swap, clone, green screen)',
  tts_per_15s: 'Voiceover',
  clip_minute: 'Long video to clips',
  music: 'Background music',
  broll: 'AI B-roll cutaway in a composed video',
};

export interface UsageCost {
  readonly kind: string;
  readonly action: string;
  /** The provider's price of one unit, in USD: what it uses of a plan. */
  readonly usd: number;
  readonly unit: string;
}

/** What each flat-priced action uses of a plan, at the provider's price. */
export const USAGE_COSTS: readonly UsageCost[] = USAGE_PRICES.map((price) => ({
  kind: price.kind,
  action: USAGE_LABELS[price.kind] ?? price.kind.replace(/_/g, ' '),
  usd: price.usd,
  unit: `per ${price.unit}`,
}));

/** The provider's price of one unit of `kind`, in USD. */
export function unitUsd(kind: string): number {
  const found = USAGE_PRICES.find((price) => price.kind === kind);
  if (!found) throw new Error(`plans.gen.ts has no \`${kind}\` price. Run node scripts/check-plans.mjs --write.`);
  return found.usd;
}
