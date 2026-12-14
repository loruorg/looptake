/**
 * GENERATED FILE — DO NOT EDIT.
 *
 * Written by `scripts/check-plans.mjs` from `looptake pricing --json`, which reads
 * `crates/core/src/plan.rs`.
 *
 * Regenerate:  node scripts/check-plans.mjs --write
 *
 * Every figure is computed in Rust. `credits` is a plan's monthly credits and `about` how many
 * of each reference job one seat's month holds. Copy lives in `plans.ts` and the i18n
 * dictionaries.
 */

/** No ceiling is `null`, never a sentinel: `4294967295 posts` is how that mistake reads. */
export type GeneratedQuota = number | null;

export type GeneratedPlanId = "free" | "starter" | "plus" | "ultra" | "team" | "scale" | "enterprise";

export interface GeneratedOffer {
  readonly model: string;
  readonly tier: string;
  /** The longest unlimited clip. `null` for images. */
  readonly maxSeconds: number | null;
  readonly media: 'image' | 'video';
}

export interface GeneratedPlan {
  readonly id: GeneratedPlanId;
  readonly name: string;
  /** Per month billed monthly, per seat on a per-seat plan. `null` on a free or custom plan. */
  readonly monthlyCents: number | null;
  /** Per month billed yearly. */
  readonly yearlyCents: number | null;
  readonly perSeat: boolean;
  /** Credits a month, per seat on a per-seat plan. `null` on a custom plan. */
  readonly credits: number | null;
  readonly contactSales: boolean;
  readonly minSeats: number;
  readonly maxSeats: number | null;
  /** Jobs at once, per seat on a per-seat plan. `null` on a custom plan. */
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
  /** About how many of each `REFERENCE_JOBS` entry one seat's month holds. `null` on a custom plan. */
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
export const CREDIT_MICROS = 10000;

export const GENERATED_PLANS: readonly GeneratedPlan[] = [
  {
    id: "free",
    name: "Free",
    monthlyCents: null,
    yearlyCents: null,
    perSeat: false,
    credits: 75,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 1,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":true,"api":false,"ownKeys":false,"priorityQueue":false,"firstMonthRollover":false},
    unlimited: [],
    about: [0,1,22],
  },
  {
    id: "starter",
    name: "Starter",
    monthlyCents: 1500,
    yearlyCents: 900,
    perSeat: false,
    credits: 900,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 2,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"}],
    about: [5,19,267],
  },
  {
    id: "plus",
    name: "Plus",
    monthlyCents: 3500,
    yearlyCents: 2100,
    perSeat: false,
    credits: 2200,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 4,
    maxParallelJobs: null,
    popular: true,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-flash","tier":"1K","maxSeconds":null,"media":"image"},{"model":"x-ai/grok-imagine-video-1.5-lite","tier":"480p","maxSeconds":6,"media":"video"}],
    about: [14,48,654],
  },
  {
    id: "ultra",
    name: "Ultra",
    monthlyCents: 7900,
    yearlyCents: 4700,
    perSeat: false,
    credits: 5000,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 8,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-flash","tier":"1K","maxSeconds":null,"media":"image"},{"model":"google/gemini-nano-banana-2.1","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-lite","tier":"2K","maxSeconds":null,"media":"image"},{"model":"x-ai/grok-imagine-video-1.5-lite","tier":"480p","maxSeconds":6,"media":"video"},{"model":"bytedance/seedance-2.0-mini","tier":"480p","maxSeconds":5,"media":"video"}],
    about: [33,110,1488],
  },
  {
    id: "team",
    name: "Team",
    monthlyCents: 4500,
    yearlyCents: 2900,
    perSeat: true,
    credits: 2500,
    contactSales: false,
    minSeats: 2,
    maxSeats: 20,
    parallelJobs: 3,
    maxParallelJobs: 32,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-flash","tier":"1K","maxSeconds":null,"media":"image"},{"model":"x-ai/grok-imagine-video-1.5-lite","tier":"480p","maxSeconds":6,"media":"video"}],
    about: [16,55,744],
  },
  {
    id: "scale",
    name: "Scale",
    monthlyCents: 8900,
    yearlyCents: 5900,
    perSeat: true,
    credits: 6000,
    contactSales: false,
    minSeats: 5,
    maxSeats: 50,
    parallelJobs: 4,
    maxParallelJobs: 64,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":true,"firstMonthRollover":true},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-flash","tier":"1K","maxSeconds":null,"media":"image"},{"model":"google/gemini-nano-banana-2.1","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-lite","tier":"2K","maxSeconds":null,"media":"image"},{"model":"x-ai/grok-imagine-video-1.5-lite","tier":"480p","maxSeconds":6,"media":"video"},{"model":"bytedance/seedance-2.0-mini","tier":"480p","maxSeconds":5,"media":"video"}],
    about: [39,132,1785],
  },
  {
    id: "enterprise",
    name: "Enterprise",
    monthlyCents: null,
    yearlyCents: null,
    perSeat: false,
    credits: null,
    contactSales: true,
    minSeats: 1,
    maxSeats: null,
    parallelJobs: null,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":true,"firstMonthRollover":false},
    unlimited: [{"model":"black-forest-labs/flux-3-image-klein","tier":"1K","maxSeconds":null,"media":"image"},{"model":"tencent/hy-image-v3.5-preview","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-flash","tier":"1K","maxSeconds":null,"media":"image"},{"model":"google/gemini-nano-banana-2.1","tier":"1K","maxSeconds":null,"media":"image"},{"model":"bytedance-seed/seedream-5-0-lite","tier":"2K","maxSeconds":null,"media":"image"},{"model":"x-ai/grok-imagine-video-1.5-lite","tier":"480p","maxSeconds":6,"media":"video"},{"model":"bytedance/seedance-2.0-mini","tier":"480p","maxSeconds":5,"media":"video"}],
    about: [null,null,null],
  },
];

export const GENERATED_REFERENCE_JOBS: readonly GeneratedReferenceJob[] = [
  {"label":"10 s video, 720p, with sound","model":"bytedance/seedance-2.0","tier":"720p","seconds":10,"credits":152},
  {"label":"5 s video, 720p, fast","model":"bytedance/seedance-2.0-fast","tier":"720p","seconds":5,"credits":46},
  {"label":"Image, 1K","model":"google/gemini-nano-banana-2.1","tier":"1K","seconds":null,"credits":4},
];

export const USAGE_PRICES: readonly GeneratedUsagePrice[] = [
  {"kind":"image","unit":"image","usd":0.07392,"credits":8},
  {"kind":"premium_video","unit":"generation","usd":0.378,"credits":38},
  {"kind":"influencer_video_per_second","unit":"second of video","usd":0.05,"credits":5},
  {"kind":"influencer_preview","unit":"preview","usd":0.3,"credits":30},
  {"kind":"studio_render","unit":"render","usd":1.134,"credits":114},
  {"kind":"tts_per_15s","unit":"15 seconds of speech","usd":0.038334,"credits":4},
  {"kind":"clip_minute","unit":"minute of source video","usd":0.038334,"credits":4},
  {"kind":"music","unit":"music track","usd":0.076667,"credits":8},
  {"kind":"broll","unit":"cutaway","usd":0.1296,"credits":13},
];

/** The relaxed queue's fair use: slots per seats, the daily ceiling per seat, the spacing past it. */
export const RELAXED = {"seatsPerSlot":4,"dailyImagesPerSeat":300,"dailyVideosPerSeat":40,"spacingMinutes":10} as const;

/** Days a past-due plan keeps working before the team falls back to Free. */
export const PAST_DUE_GRACE_DAYS = 7;

export const LIMITS: GeneratedLimits = {
  turboPostsPerMonth: 10000,
  ugcCharacters: 5000,
  influencers: 200,
  automationsPerMonth: 500,
  contentPiecesPerMonth: 10000,
  accounts: 200,
  workspaces: 100,
  maxResolution: "4k",
};
