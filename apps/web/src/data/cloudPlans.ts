/**
 * Looptake Cloud plans, as the marketing pages show them: prices, seats, parallel jobs, the
 * unlimited models and "about N" outputs a month. Every figure comes from `plans.gen.ts`, which
 * `crates/core/src/plan.rs` generates. Copy lives in the i18n dictionaries. Budgets are never
 * shown: they only turn into "about N" counts.
 */
import {
  GENERATED_PLANS,
  GENERATED_REFERENCE_JOBS,
  RELAXED,
  type GeneratedOffer,
  type GeneratedPlan,
  type GeneratedPlanId,
} from './plans.gen';
import { CATALOG } from './catalog.gen';
import type { CatalogModel } from '../lib/catalog';

export type PlanId = GeneratedPlanId;
export type Audience = 'individual' | 'business';

/** One unlimited model on a plan: runs in the relaxed queue at these settings and never counts. */
export interface Unlimited {
  readonly model: string;
  readonly setting: string;
}

interface Figures {
  readonly id: PlanId;
  /** A product name: the same in every language. */
  readonly name: string;
  readonly audience: Audience;
  /** USD a month (a seat a month on business plans). `null` is a custom price. */
  readonly monthly: number | null;
  /** USD a month when billed yearly. */
  readonly yearly: number | null;
  /** Jobs at once, per seat on business plans. */
  readonly parallel: number | null;
  /** The ceiling on jobs at once for a business team. */
  readonly parallelMax?: number;
  readonly seats: { readonly min: number; readonly max: number } | null;
  readonly unlimitedImages: readonly Unlimited[];
  readonly unlimitedVideo: readonly Unlimited[];
}

const unlimited = (offer: GeneratedOffer): Unlimited => ({
  model: offer.model,
  setting: offer.maxSeconds === null ? offer.tier : `${offer.tier}, ${offer.maxSeconds} s`,
});

const dollars = (cents: number | null, plan: GeneratedPlan): number | null =>
  plan.contactSales ? null : (cents ?? 0) / 100;

function figures(plan: GeneratedPlan): Figures {
  return {
    id: plan.id,
    name: plan.name,
    audience: plan.perSeat || plan.contactSales ? 'business' : 'individual',
    monthly: dollars(plan.monthlyCents, plan),
    yearly: dollars(plan.yearlyCents, plan),
    parallel: plan.parallelJobs,
    ...(plan.maxParallelJobs === null ? {} : { parallelMax: plan.maxParallelJobs }),
    seats: plan.contactSales ? null : { min: plan.minSeats, max: plan.maxSeats ?? plan.minSeats },
    unlimitedImages: plan.unlimited.filter((o) => o.media === 'image').map(unlimited),
    unlimitedVideo: plan.unlimited.filter((o) => o.media === 'video').map(unlimited),
  };
}

/** The plan the page marks as the one most people pick. */
export const POPULAR: PlanId = GENERATED_PLANS.find((p) => p.popular)?.id ?? 'plus';

/** Fair use on the relaxed queue, per seat a day, before relaxed jobs wait between runs. */
export const FAIR_USE = {
  images: RELAXED.dailyImagesPerSeat,
  videoDrafts: RELAXED.dailyVideosPerSeat,
  waitMinutes: RELAXED.spacingMinutes,
} as const;

type ReferenceJobId = 'seedance-25' | 'seedance-20-fast' | 'banana';

/** The i18n key of each reference job, by model. */
const REFERENCE_JOB_IDS: Record<string, ReferenceJobId> = {
  'bytedance/seedance-2.5': 'seedance-25',
  'bytedance/seedance-2.0-fast': 'seedance-20-fast',
  'google/gemini-nano-banana-2.1': 'banana',
};

/** The jobs the pricing page counts in "about N a month", in the order it lists them. */
export interface ReferenceJob {
  readonly id: ReferenceJobId;
  readonly model: string;
  readonly tier: string;
  readonly seconds: number | null;
}

function catalogModel(id: string): CatalogModel {
  const found = CATALOG.models.find((m) => m.id === id);
  if (!found) throw new Error(`cloudPlans.ts: "${id}" is not in the catalog`);
  return found;
}

export const REFERENCE_JOBS: readonly ReferenceJob[] = GENERATED_REFERENCE_JOBS.map((job) => {
  const id = REFERENCE_JOB_IDS[job.model];
  if (!id) throw new Error(`cloudPlans.ts: no copy for the reference job "${job.model}"`);
  return { id, model: job.model, tier: job.tier, seconds: job.seconds };
});

/** Rounds a count down so it never promises more: 654 is "650", 42 stays "42". */
function roundDown(n: number): number {
  if (n < 100) return Math.floor(n);
  const step = 10 ** (Math.floor(Math.log10(n)) - 1);
  return Math.floor(n / step) * step;
}

export interface CloudPlan extends Figures {
  /** "About N a month" per reference job, per seat on business plans. Empty on Enterprise. */
  readonly about: readonly { readonly job: ReferenceJob; readonly count: number }[];
  /** The yearly saving against monthly, as a whole percentage. */
  readonly savePercent: number;
}

export const CLOUD_PLANS: readonly CloudPlan[] = GENERATED_PLANS.map((generated) => {
  const plan = figures(generated);
  return {
    ...plan,
    about: generated.contactSales
      ? []
      : REFERENCE_JOBS.map((job, i) => ({ job, count: roundDown(generated.about[i] ?? 0) })),
    savePercent: plan.monthly && plan.yearly !== null ? Math.floor((1 - plan.yearly / plan.monthly) * 100) : 0,
  };
});

export function cloudPlan(id: PlanId): CloudPlan {
  const plan = CLOUD_PLANS.find((p) => p.id === id);
  if (!plan) throw new Error(`cloudPlans.ts: no plan "${id}"`);
  return plan;
}

/** The largest yearly saving of any plan: "save up to 40%". */
export const MAX_SAVE_PERCENT = Math.max(...CLOUD_PLANS.map((p) => p.savePercent));

/** The cheapest paid plan's yearly price a month: "from $9". */
export const FROM_USD = Math.min(...CLOUD_PLANS.flatMap((p) => (p.yearly ? [p.yearly] : [])));

export const modelName = (id: string): string => catalogModel(id).name;
