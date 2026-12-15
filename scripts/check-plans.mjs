#!/usr/bin/env node
/**
 * Generates `apps/web/src/data/plans.gen.ts` from `looptake pricing --json` (which reads
 * `crates/core/src/plan.rs`), and fails when the committed copy disagrees. Rust is the only
 * reader of the prices, so the site's figures are the ones charged.
 *
 *     node scripts/check-plans.mjs           # exit 1 when the copy is stale or a promise breaks
 *     node scripts/check-plans.mjs --write   # regenerate after changing the Rust table
 *
 * It also fails when a promise breaks:
 * - a paid plan keeps less than `MIN_MARGIN_PERCENT` gross margin, monthly or yearly, when every
 *   credit goes on the job that costs Looptake most (a credit never covers more than one cent of
 *   real cost) and Stripe takes its worst-case fee;
 * - a paid plan's monthly price is above half of the matching Higgsfield plan, or a compared job
 *   costs more than half of Higgsfield's on any plan (`apps/web/src/data/priceComparison.ts`).
 *
 * `--verbose` prints each margin and comparison.
 *
 * Only figures are generated. Copy stays in `plans.ts` and the i18n dictionaries. Literal prices
 * typed into pages are not checked here.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const OUT = join(ROOT, 'apps/web/src/data/plans.gen.ts');
const WRITE = process.argv.includes('--write');

/** Fewer plans than this means the command did not return the table. */
const MIN_PLANS = 6;

function read() {
  const raw = execFileSync(
    'cargo',
    ['run', '--quiet', '-p', 'looptake-cli', '--bin', 'looptake', '--', 'pricing', '--json'],
    { cwd: ROOT, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024 },
  );
  const envelope = JSON.parse(raw);
  if (envelope.success !== true) {
    throw new Error(`looptake pricing --json did not succeed: ${raw.slice(0, 200)}`);
  }
  return envelope.data;
}

const ts = (value) => JSON.stringify(value);

/** `number | null`, where null is "no ceiling" — never a sentinel. */
const quota = (value) => (value === null ? 'null' : String(value));

function render(data) {
  const plans = data.plans
    .map(
      (p) =>
        `  {\n` +
        `    id: ${ts(p.id)},\n` +
        `    name: ${ts(p.name)},\n` +
        `    monthlyCents: ${ts(p.monthlyCents)},\n` +
        `    yearlyCents: ${ts(p.yearlyCents)},\n` +
        `    perSeat: ${p.perSeat},\n` +
        `    credits: ${ts(p.credits)},\n` +
        `    contactSales: ${p.contactSales},\n` +
        `    minSeats: ${p.minSeats},\n` +
        `    maxSeats: ${ts(p.maxSeats)},\n` +
        `    parallelJobs: ${ts(p.parallelJobs)},\n` +
        `    maxParallelJobs: ${ts(p.maxParallelJobs)},\n` +
        `    popular: ${p.popular},\n` +
        `    features: ${ts(p.features)},\n` +
        `    about: ${ts(p.about)},\n` +
        `  },`,
    )
    .join('\n');
  const jobs = data.referenceJobs.map((j) => `  ${ts(j)},`).join('\n');
  const l = data.limits;
  return `/**
 * GENERATED FILE — DO NOT EDIT.
 *
 * Written by \`scripts/check-plans.mjs\` from \`looptake pricing --json\`, which reads
 * \`crates/core/src/plan.rs\`.
 *
 * Regenerate:  node scripts/check-plans.mjs --write
 *
 * Every figure is computed in Rust. \`credits\` is a plan's monthly credits and \`about\` how many
 * of each reference job one seat's month holds. A job takes its real cost (provider price plus
 * \`PROVIDER_FEE_PERMILLE\`) in whole credits. Copy lives in \`plans.ts\` and the i18n dictionaries.
 */

/** No ceiling is \`null\`, never a sentinel: \`4294967295 posts\` is how that mistake reads. */
export type GeneratedQuota = number | null;

export type GeneratedPlanId = ${data.plans.map((p) => ts(p.id)).join(' | ')};

export interface GeneratedPlan {
  readonly id: GeneratedPlanId;
  readonly name: string;
  /** Per month billed monthly, per seat on a per-seat plan. \`null\` on a free or custom plan. */
  readonly monthlyCents: number | null;
  /** Per month billed yearly. */
  readonly yearlyCents: number | null;
  readonly perSeat: boolean;
  /** Credits a month, per seat on a per-seat plan. \`null\` on a custom plan. */
  readonly credits: number | null;
  readonly contactSales: boolean;
  readonly minSeats: number;
  readonly maxSeats: number | null;
  /** Jobs at once, per seat on a per-seat plan. \`null\` on a custom plan. */
  readonly parallelJobs: number | null;
  readonly maxParallelJobs: number | null;
  readonly popular: boolean;
  readonly features: {
    readonly watermark: boolean;
    readonly api: boolean;
    readonly ownKeys: boolean;
    readonly priorityQueue: boolean;
    readonly firstMonthRollover: boolean;
  };
  /** About how many of each \`REFERENCE_JOBS\` entry one seat's month holds. \`null\` on a custom plan. */
  readonly about: readonly (number | null)[];
}

/** What one unit of a flat-priced kind of work takes: the provider's USD price and its credits. */
export interface GeneratedUsagePrice {
  readonly kind: string;
  readonly unit: string;
  readonly usd: number;
  readonly credits: number;
}

export interface GeneratedReferenceJob {
  readonly label: string;
  readonly model: string;
  readonly tier: string;
  readonly seconds: number | null;
  readonly audio: boolean;
  /** What one takes, in credits. */
  readonly credits: number;
}

/** One row of the credit table: credits per unit of a model at a tier, with or without sound. */
export interface GeneratedCreditRate {
  readonly model: string;
  readonly kind: string;
  /** \`second\`, \`image\`, \`thousand_characters\`, \`minute\`, \`track\` or \`megapixel_second\`. */
  readonly unit: string;
  readonly tier: string;
  readonly audio: boolean;
  readonly credits: number;
}

/** The limits every team works under. Each one stops abuse; none is a price. */
export interface GeneratedLimits {
  readonly turboPostsPerMonth: GeneratedQuota;
  readonly ugcCharacters: number;
  readonly influencers: number;
  readonly automationsPerMonth: GeneratedQuota;
  readonly contentPiecesPerMonth: GeneratedQuota;
  readonly accounts: GeneratedQuota;
  readonly workspaces: GeneratedQuota;
  readonly maxResolution: string;
}

/** The real cost one credit covers, in micro-USD. */
export const CREDIT_MICROS = ${data.creditMicros};

/** What Looptake pays on top of a provider price, in tenths of a percent (OpenRouter's fee). */
export const PROVIDER_FEE_PERMILLE = ${data.providerFeePermille};

export const GENERATED_PLANS: readonly GeneratedPlan[] = [
${plans}
];

export const GENERATED_REFERENCE_JOBS: readonly GeneratedReferenceJob[] = [
${jobs}
];

export const USAGE_PRICES: readonly GeneratedUsagePrice[] = [
${data.usagePrices.map((p) => `  ${ts(p)},`).join('\n')}
];

/** The credit table: every model, tier and sound setting, in credits per unit. */
export const CREDIT_TABLE: readonly GeneratedCreditRate[] = [
${data.creditTable.map((r) => `  ${ts(r)},`).join('\n')}
];

/** Days a past-due plan keeps working before the team falls back to Free. */
export const PAST_DUE_GRACE_DAYS = ${data.pastDueGraceDays};

export const LIMITS: GeneratedLimits = {
  turboPostsPerMonth: ${quota(l.turboPostsPerMonth)},
  ugcCharacters: ${l.ugcCharacters},
  influencers: ${l.influencers},
  automationsPerMonth: ${quota(l.automationsPerMonth)},
  contentPiecesPerMonth: ${quota(l.contentPiecesPerMonth)},
  accounts: ${quota(l.accounts)},
  workspaces: ${quota(l.workspaces)},
  maxResolution: ${ts(l.maxResolution)},
};
`;
}

const data = read();

if (!Array.isArray(data.plans) || data.plans.length < MIN_PLANS) {
  console.error(
    `check-plans: ${data.plans?.length ?? 0} plans, fewer than the floor of ${MIN_PLANS}. That is ` +
      'the command answering something other than the table.',
  );
  process.exit(1);
}

const comparison = await import(pathToFileURL(join(ROOT, 'apps/web/src/data/priceComparison.ts')).href);

/** Every broken promise, and a line for each margin and comparison. */
function promises() {
  const broken = [];
  const notes = [];
  const fee = comparison.STRIPE_FEE;
  // The credit table rounds every job up to whole credits, so one credit never covers more than
  // this real cost, in cents: the worst job for Looptake costs at most this per credit.
  const creditCents = data.creditMicros / 10_000;
  for (const plan of data.plans) {
    if (plan.monthlyCents === null || plan.credits === null) continue;
    const seats = plan.perSeat ? plan.minSeats : 1;
    for (const [interval, cents, months] of [
      ['monthly', plan.monthlyCents, 1],
      ['yearly', plan.yearlyCents, 12],
    ]) {
      const revenue = cents * seats;
      const stripe = revenue * (fee.percent / 100) + fee.fixedCents / months;
      const cost = plan.credits * seats * creditCents;
      const margin = ((revenue - stripe - cost) / revenue) * 100;
      notes.push(`${plan.name} ${interval}: worst-case gross margin ${margin.toFixed(1)}%`);
      if (margin < comparison.MIN_MARGIN_PERCENT) {
        broken.push(
          `${plan.name} ${interval} keeps ${margin.toFixed(1)}% at full use, under ${comparison.MIN_MARGIN_PERCENT}%`,
        );
      }
    }
  }
  const free = data.plans.find((p) => p.id === 'free');
  if (!free || free.credits * creditCents > 100) broken.push('Free costs more than $1 a month at full use');
  for (const rival of comparison.RIVAL_PLANS) {
    const plan = data.plans.find((p) => p.id === rival.plan);
    if (!plan || plan.monthlyCents === null || !plan.credits) {
      broken.push(`no paid plan "${rival.plan}" to compare`);
      continue;
    }
    notes.push(`${plan.name}: $${plan.monthlyCents / 100} against ${rival.rivalPlan} $${rival.listUsd}`);
    if (plan.monthlyCents * 2 > rival.listUsd * 100) {
      broken.push(`${plan.name} is $${plan.monthlyCents / 100}, more than half of ${rival.rivalPlan}'s $${rival.listUsd}`);
    }
    const ourCentsPerCredit = plan.monthlyCents / plan.credits;
    const theirCentsPerCredit = (rival.listUsd * 100) / rival.credits;
    for (const job of comparison.RIVAL_JOBS.filter((j) => j.plans.includes(rival.plan))) {
      const ours = data.referenceJobs.find((r) => r.label === job.job);
      if (!ours) {
        broken.push(`no reference job "${job.job}" in plan.rs`);
        continue;
      }
      const our = ours.credits * ourCentsPerCredit;
      const their = job.credits * theirCentsPerCredit;
      notes.push(
        `${plan.name}, ${job.job}: ${our.toFixed(1)}c against ${job.model} ${their.toFixed(1)}c (${((our / their) * 100).toFixed(0)}%)`,
      );
      if (our * 2 > their) {
        broken.push(`${plan.name}, ${job.job}: ${our.toFixed(1)}c is more than half of ${job.model}'s ${their.toFixed(1)}c`);
      }
    }
  }
  return { broken, notes };
}

const { broken, notes } = promises();
if (process.argv.includes('--verbose')) for (const note of notes) console.log(`check-plans: ${note}`);
if (broken.length > 0) {
  for (const line of broken) console.error(`check-plans: ${line}`);
  process.exit(1);
}
console.log(
  'check-plans: every paid plan keeps its margin at full use, and every compared job is at half price or less. OK',
);

const next = render(data);
const current = existsSync(OUT) ? readFileSync(OUT, 'utf8') : null;

if (WRITE) {
  if (current === next) {
    console.log('check-plans: apps/web/src/data/plans.gen.ts is already current. OK');
  } else {
    writeFileSync(OUT, next, 'utf8');
    console.log('check-plans: wrote apps/web/src/data/plans.gen.ts');
  }
  process.exit(0);
}

console.log(
  `check-plans: ${data.plans.length} plans, read from crates/core through \`looptake pricing --json\``,
);

if (current === next) {
  console.log('check-plans: apps/web/src/data/plans.gen.ts matches crates/core. OK');
  process.exit(0);
}

console.error(
  'check-plans: apps/web/src/data/plans.gen.ts disagrees with crates/core/src/plan.rs.\n' +
    '        The Rust table is the one that gets charged, so the file is what is wrong.\n' +
    '        Regenerate it:  node scripts/check-plans.mjs --write',
);
if (current === null) {
  console.error('        (the file does not exist at all)');
} else {
  const a = current.split('\n');
  const b = next.split('\n');
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    if (a[i] !== b[i]) {
      console.error(`        first difference at line ${i + 1}:`);
      console.error(`          committed: ${a[i] ?? '(end of file)'}`);
      console.error(`          crates/core: ${b[i] ?? '(end of file)'}`);
      break;
    }
  }
}
process.exit(1);
