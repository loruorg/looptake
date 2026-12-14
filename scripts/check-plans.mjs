#!/usr/bin/env node
/**
 * Generates `apps/web/src/data/plans.gen.ts` from `looptake pricing --json` (which reads
 * `crates/core/src/plan.rs`), and fails when the committed copy disagrees. Rust is the only
 * reader of the prices, so the site's figures are the ones charged.
 *
 *     node scripts/check-plans.mjs           # exit 1 when the copy is stale
 *     node scripts/check-plans.mjs --write   # regenerate after changing the Rust table
 *
 * Only figures are generated. Copy stays in `plans.ts` and the i18n dictionaries. Literal prices
 * typed into pages are not checked here.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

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
        `    unlimited: ${ts(p.unlimited)},\n` +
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
 * of each reference job one seat's month holds. Copy lives in \`plans.ts\` and the i18n
 * dictionaries.
 */

/** No ceiling is \`null\`, never a sentinel: \`4294967295 posts\` is how that mistake reads. */
export type GeneratedQuota = number | null;

export type GeneratedPlanId = ${data.plans.map((p) => ts(p.id)).join(' | ')};

export interface GeneratedOffer {
  readonly model: string;
  readonly tier: string;
  /** The longest unlimited clip. \`null\` for images. */
  readonly maxSeconds: number | null;
  readonly media: 'image' | 'video';
}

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
  readonly unlimited: readonly GeneratedOffer[];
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
  /** What one takes, in credits. */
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

/** The provider cost one credit stands for, in micro-USD. */
export const CREDIT_MICROS = ${data.creditMicros};

export const GENERATED_PLANS: readonly GeneratedPlan[] = [
${plans}
];

export const GENERATED_REFERENCE_JOBS: readonly GeneratedReferenceJob[] = [
${jobs}
];

export const USAGE_PRICES: readonly GeneratedUsagePrice[] = [
${data.usagePrices.map((p) => `  ${ts(p)},`).join('\n')}
];

/** The relaxed queue's fair use: slots per seats, the daily ceiling per seat, the spacing past it. */
export const RELAXED = ${ts(data.relaxed)} as const;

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
