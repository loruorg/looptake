/**
 * Looptake Cloud plans, as the marketing pages show them: prices, monthly credits, seats, parallel
 * jobs, the unlimited offers and "about N" outputs a month. Every figure comes from `plans.gen.ts`,
 * which `crates/core/src/plan.rs` generates. Copy lives in the i18n dictionaries. Public pages
 * describe an unlimited offer by its output, never by its model.
 */
import {
  CREDIT_MICROS,
  GENERATED_PLANS,
  GENERATED_REFERENCE_JOBS,
  RELAXED,
  type GeneratedOffer,
  type GeneratedPlan,
  type GeneratedPlanId,
} from './plans.gen';

export type PlanId = GeneratedPlanId;
export type Audience = 'individual' | 'business';

/** Unlimited models of one kind at one setting: run in the relaxed queue and use no credits. */
export interface Unlimited {
  readonly media: 'image' | 'video';
  readonly tier: string;
  /** The longest unlimited clip. `null` for images. */
  readonly maxSeconds: number | null;
  /** How many models run unlimited at this setting. */
  readonly models: number;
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
  /** Credits a month, per seat on business plans. `null` on a custom plan. */
  readonly credits: number | null;
  /** Jobs at once, per seat on business plans. */
  readonly parallel: number | null;
  /** The ceiling on jobs at once for a business team. */
  readonly parallelMax?: number;
  readonly seats: { readonly min: number; readonly max: number } | null;
  readonly unlimited: readonly Unlimited[];
}

/** The offers grouped by kind and setting, images first. */
function unlimited(offers: readonly GeneratedOffer[]): Unlimited[] {
  const groups = new Map<string, Unlimited>();
  for (const offer of [...offers].sort((a, b) => (a.media === b.media ? 0 : a.media === 'image' ? -1 : 1))) {
    const key = `${offer.media}|${offer.tier}|${offer.maxSeconds}`;
    const seen = groups.get(key);
    groups.set(key, seen ? { ...seen, models: seen.models + 1 } : { media: offer.media, tier: offer.tier, maxSeconds: offer.maxSeconds, models: 1 });
  }
  return [...groups.values()];
}

const dollars = (cents: number | null, plan: GeneratedPlan): number | null =>
  plan.contactSales ? null : (cents ?? 0) / 100;

function figures(plan: GeneratedPlan): Figures {
  return {
    id: plan.id,
    name: plan.name,
    audience: plan.perSeat || plan.contactSales ? 'business' : 'individual',
    monthly: dollars(plan.monthlyCents, plan),
    yearly: dollars(plan.yearlyCents, plan),
    credits: plan.credits,
    parallel: plan.parallelJobs,
    ...(plan.maxParallelJobs === null ? {} : { parallelMax: plan.maxParallelJobs }),
    seats: plan.contactSales ? null : { min: plan.minSeats, max: plan.maxSeats ?? plan.minSeats },
    unlimited: unlimited(plan.unlimited),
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

export type ReferenceJobId = 'video' | 'fast' | 'image';

/** The i18n key of each reference job, in the order `plan.rs` lists them. */
const REFERENCE_JOB_IDS: readonly ReferenceJobId[] = ['video', 'fast', 'image'];

/** The jobs the pricing page counts in "about N a month", in the order it lists them. */
export interface ReferenceJob {
  readonly id: ReferenceJobId;
  readonly tier: string;
  readonly seconds: number | null;
  /** What one takes, in credits. */
  readonly credits: number;
}

if (GENERATED_REFERENCE_JOBS.length !== REFERENCE_JOB_IDS.length) {
  throw new Error('cloudPlans.ts: plan.rs lists another number of reference jobs; update REFERENCE_JOB_IDS');
}

export const REFERENCE_JOBS: readonly ReferenceJob[] = GENERATED_REFERENCE_JOBS.map((job, i) => ({
  id: REFERENCE_JOB_IDS[i] as ReferenceJobId,
  tier: job.tier,
  seconds: job.seconds,
  credits: job.credits,
}));

/** The credits of a reference job: "a 10 s video is 152 credits". */
export function jobCredits(id: ReferenceJobId): number {
  return REFERENCE_JOBS.find((job) => job.id === id)?.credits ?? 0;
}

/** The provider cost of one credit, in USD. */
export const CREDIT_USD = CREDIT_MICROS / 1_000_000;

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

/** An unlimited offer in English, by its output: "3 image models at 1K", "a video model at 480p, up to 6 s". */
export function unlimitedText(u: Unlimited): string {
  const kind = u.media === 'image' ? 'image' : 'video';
  const who = u.models === 1 ? `a ${kind} model` : `${u.models} ${kind} models`;
  return `${who} at ${u.tier}${u.maxSeconds === null ? '' : `, up to ${u.maxSeconds} s`}`;
}

/** Credits a provider cost in USD takes, rounded up as the API rounds it. */
export const creditsFor = (usd: number): number => Math.ceil(usd / CREDIT_USD - 1e-9);
