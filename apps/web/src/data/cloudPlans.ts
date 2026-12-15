/**
 * Looptake Cloud plans, as the marketing pages show them: prices, monthly credits, seats, parallel
 * jobs and "about N" outputs a month. Every figure comes from `plans.gen.ts`, which
 * `crates/core/src/plan.rs` generates. Copy lives in the i18n dictionaries. Public pages name the
 * output, never the model.
 */
import {
  CREDIT_MICROS,
  GENERATED_PLANS,
  GENERATED_REFERENCE_JOBS,
  PROVIDER_FEE_PERMILLE,
  type GeneratedPlan,
  type GeneratedPlanId,
} from './plans.gen';

export type PlanId = GeneratedPlanId;
export type Audience = 'individual' | 'business';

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
  };
}

/** The plan the page marks as the one most people pick. */
export const POPULAR: PlanId = GENERATED_PLANS.find((p) => p.popular)?.id ?? 'plus';

export type ReferenceJobId = 'video' | 'short' | 'image';

/** The i18n key of each reference job, in the order `plan.rs` lists them. */
const REFERENCE_JOB_IDS: readonly ReferenceJobId[] = ['video', 'short', 'image'];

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

/** The real cost one credit covers, in USD. */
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

/** The largest yearly saving of any plan: "save up to 20%". */
export const MAX_SAVE_PERCENT = Math.max(...CLOUD_PLANS.map((p) => p.savePercent));

/** The cheapest paid plan's yearly price a month: "from $9". */
export const FROM_USD = Math.min(...CLOUD_PLANS.flatMap((p) => (p.yearly ? [p.yearly] : [])));

/**
 * The credit table's rule: the credits a provider price in USD takes. Its real cost (the price plus
 * `PROVIDER_FEE_PERMILLE`) in whole credits, rounded up in the same steps as the API.
 */
export function creditsFor(usd: number): number {
  if (!(usd > 0)) return 0;
  const micros = Math.ceil(usd * 1_000_000 - 1e-6);
  const real = Math.ceil((micros * (1_000 + PROVIDER_FEE_PERMILLE)) / 1_000 - 1e-9);
  return Math.ceil(real / CREDIT_MICROS - 1e-9);
}
