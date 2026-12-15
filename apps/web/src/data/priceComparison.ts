/**
 * The proof of "Half the price.": Looptake's plans and jobs against Higgsfield's, at Higgsfield's
 * normal list prices. A sale, a first-month price or an annual price is never used. Each rival
 * figure has its source and the day it was read. Where Higgsfield's own pages disagree on a
 * credit cost, the lowest figure is used, so the claim holds against every one of them.
 *
 * `scripts/check-plans.mjs` fails when a paid plan's monthly price is above half of the matching
 * Higgsfield plan, or a compared job costs more than half on any plan. The site shows only the
 * claim and the date.
 */

/** The day of the comparison. */
export const COMPARED_ON = '2026-12-15';

export const SOURCES = {
  pricing: 'https://higgsfield.ai/pricing.md',
  costTable: 'https://higgsfield.ai/blog/higgsfield-pricing-explained',
  videoCredits: 'https://higgsfield.ai/blog/ai-video-credits-explained',
  seedancePricing: 'https://higgsfield.ai/blog/seedance-2-0-pricing-2026',
} as const;

export type SourceId = keyof typeof SOURCES;

/** A Looptake plan level and the Higgsfield plan it is compared with. */
export interface RivalPlan {
  /** The Looptake plan id. */
  readonly plan: 'starter' | 'plus' | 'ultra' | 'team' | 'scale';
  readonly rivalPlan: string;
  /** The list price a month, monthly billing, per seat on Team and Scale. */
  readonly listUsd: number;
  /** Credits a month, per seat on Team and Scale. */
  readonly credits: number;
}

/** Higgsfield's plans on `SOURCES.pricing`, read on `COMPARED_ON`. */
export const RIVAL_PLANS: readonly RivalPlan[] = [
  { plan: 'starter', rivalPlan: 'Starter', listUsd: 19, credits: 270 },
  { plan: 'plus', rivalPlan: 'Plus', listUsd: 59, credits: 1_200 },
  { plan: 'ultra', rivalPlan: 'Ultra, 3,000 credits', listUsd: 129, credits: 3_000 },
  { plan: 'team', rivalPlan: 'Team', listUsd: 79, credits: 1_000 },
  { plan: 'scale', rivalPlan: 'Scale', listUsd: 215, credits: 2_500 },
];

/** One job on Higgsfield, in its credits. */
export interface RivalJob {
  /** The Looptake reference job it is compared with, by its label in `plan.rs`. */
  readonly job: string;
  /** Higgsfield's model. */
  readonly model: string;
  readonly credits: number;
  /** The Looptake plans it is compared on: the Higgsfield plans that include the model. */
  readonly plans: readonly RivalPlan['plan'][];
  /** How the figure was read. */
  readonly basis: string;
  readonly source: SourceId;
}

const WITH_SEEDANCE = ['plus', 'ultra', 'team', 'scale'] as const;

/**
 * The jobs compared. Higgsfield's Starter has Seedance 2.0 Fast and Mini only, so its videos are
 * compared with Mini, the cheaper of the two.
 */
export const RIVAL_JOBS: readonly RivalJob[] = [
  {
    job: 'Image, 1K',
    model: 'Nano Banana Pro',
    credits: 2,
    plans: ['starter', ...WITH_SEEDANCE],
    basis: '1 image: 2 credits (4K: 4).',
    source: 'costTable',
  },
  {
    job: '5 s video, 720p, with sound',
    model: 'Seedance 2.0',
    credits: 23,
    plans: WITH_SEEDANCE,
    basis: '5 s at 720p: 23 credits. The cost table on the same site says 30; the lower one is used.',
    source: 'videoCredits',
  },
  {
    job: '10 s video, 720p, with sound',
    model: 'Seedance 2.0',
    credits: 45,
    plans: WITH_SEEDANCE,
    basis: '10 s at 720p: 45 credits.',
    source: 'videoCredits',
  },
  {
    job: '5 s video, 720p, with sound',
    model: 'Seedance 2.0 Mini',
    credits: 12.5,
    plans: ['starter'],
    basis: '8 s at 720p: 20 credits. Video is billed by the second: 5 s is 12.5.',
    source: 'seedancePricing',
  },
  {
    job: '10 s video, 720p, with sound',
    model: 'Seedance 2.0 Mini',
    credits: 25,
    plans: ['starter'],
    basis: '8 s at 720p: 20 credits. Video is billed by the second: 10 s is 25.',
    source: 'seedancePricing',
  },
];

/**
 * Models that are not at half price, and why. Half of Higgsfield's price is below what the
 * provider charges Looptake, so these are priced at cost plus margin by the credit table and left
 * out of the comparison. The compared jobs run on the Lab's default models instead.
 */
export const NOT_AT_HALF: readonly { readonly model: string; readonly reason: string }[] = [
  { model: 'Seedance 2.0', reason: '10 s at 720p costs Looptake $1.60 with the fee. Half of Higgsfield Ultra is $0.97.' },
  { model: 'Nano Banana (Gemini image)', reason: '1K costs Looptake $0.035 with the fee. Half of Higgsfield Ultra is $0.043, and the 15% margin needs $0.045.' },
  { model: 'Seedance 2.0 Fast and Mini', reason: 'Half of Higgsfield’s price is below Looptake’s cost plus the 15% margin.' },
  { model: 'Kling 3.0, Veo 3.1, Flux.2 Pro', reason: 'Half of Higgsfield’s price is below Looptake’s cost plus the 15% margin.' },
];

/** Stripe's fee in the worst case: card 2.9% + 30 cents, international card 1.5%, currency conversion 1%, Billing 0.7%. */
export const STRIPE_FEE = { percent: 6.1, fixedCents: 30 } as const;

/** The least gross margin a paid plan keeps when every credit goes on the job that costs Looptake most. */
export const MIN_MARGIN_PERCENT = 15;
