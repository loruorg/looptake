/**
 * GENERATED FILE — DO NOT EDIT.
 *
 * Written by `scripts/check-plans.mjs` from `looptake pricing --json`, which reads
 * `crates/core/src/plan.rs`.
 *
 * Regenerate:  node scripts/check-plans.mjs --write
 *
 * Every figure is computed in Rust. `credits` is a plan's monthly credits and `about` how many
 * of each reference job one seat's month holds. A job takes its real cost (provider price plus
 * `PROVIDER_FEE_PERMILLE`) in whole credits. Copy lives in `plans.ts` and the i18n dictionaries.
 */

/** No ceiling is `null`, never a sentinel: `4294967295 posts` is how that mistake reads. */
export type GeneratedQuota = number | null;

export type GeneratedPlanId = "free" | "starter" | "plus" | "ultra" | "team" | "scale" | "enterprise";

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
  readonly audio: boolean;
  /** What one takes, in credits. */
  readonly credits: number;
}

/** One row of the credit table: credits per unit of a model at a tier, with or without sound. */
export interface GeneratedCreditRate {
  readonly model: string;
  readonly kind: string;
  /** `second`, `image`, `thousand_characters`, `minute`, `track` or `megapixel_second`. */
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
export const CREDIT_MICROS = 10000;

/** What Looptake pays on top of a provider price, in tenths of a percent (OpenRouter's fee). */
export const PROVIDER_FEE_PERMILLE = 55;

export const GENERATED_PLANS: readonly GeneratedPlan[] = [
  {
    id: "free",
    name: "Free",
    monthlyCents: null,
    yearlyCents: null,
    perSeat: false,
    credits: 50,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 1,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":true,"api":false,"ownKeys":false,"priorityQueue":false,"firstMonthRollover":false},
    about: [0,1,25],
  },
  {
    id: "starter",
    name: "Starter",
    monthlyCents: 900,
    yearlyCents: 800,
    perSeat: false,
    credits: 620,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 2,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    about: [11,22,310],
  },
  {
    id: "plus",
    name: "Plus",
    monthlyCents: 2900,
    yearlyCents: 2300,
    perSeat: false,
    credits: 1800,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 4,
    maxParallelJobs: null,
    popular: true,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    about: [32,64,900],
  },
  {
    id: "ultra",
    name: "Ultra",
    monthlyCents: 5900,
    yearlyCents: 4700,
    perSeat: false,
    credits: 3700,
    contactSales: false,
    minSeats: 1,
    maxSeats: 1,
    parallelJobs: 8,
    maxParallelJobs: null,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    about: [67,132,1850],
  },
  {
    id: "team",
    name: "Team",
    monthlyCents: 3900,
    yearlyCents: 3100,
    perSeat: true,
    credits: 2400,
    contactSales: false,
    minSeats: 2,
    maxSeats: 20,
    parallelJobs: 3,
    maxParallelJobs: 32,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":false,"firstMonthRollover":false},
    about: [43,85,1200],
  },
  {
    id: "scale",
    name: "Scale",
    monthlyCents: 9900,
    yearlyCents: 7900,
    perSeat: true,
    credits: 6200,
    contactSales: false,
    minSeats: 5,
    maxSeats: 50,
    parallelJobs: 4,
    maxParallelJobs: 64,
    popular: false,
    features: {"watermark":false,"api":true,"ownKeys":true,"priorityQueue":true,"firstMonthRollover":true},
    about: [112,221,3100],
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
    about: [null,null,null],
  },
];

export const GENERATED_REFERENCE_JOBS: readonly GeneratedReferenceJob[] = [
  {"label":"10 s video, 720p, with sound","model":"bytedance/seedance-1-5-pro","tier":"720p","seconds":10,"audio":true,"credits":55},
  {"label":"5 s video, 720p, with sound","model":"bytedance/seedance-1-5-pro","tier":"720p","seconds":5,"audio":true,"credits":28},
  {"label":"Image, 1K","model":"bytedance-seed/seedream-5-0-flash","tier":"1K","seconds":null,"audio":false,"credits":2},
];

export const USAGE_PRICES: readonly GeneratedUsagePrice[] = [
  {"kind":"image","unit":"image","usd":0.07392,"credits":8},
  {"kind":"premium_video","unit":"generation","usd":0.378,"credits":40},
  {"kind":"influencer_video_per_second","unit":"second of video","usd":0.05,"credits":6},
  {"kind":"influencer_preview","unit":"preview","usd":0.3,"credits":32},
  {"kind":"studio_render","unit":"render","usd":1.134,"credits":120},
  {"kind":"tts_per_15s","unit":"15 seconds of speech","usd":0.038334,"credits":5},
  {"kind":"clip_minute","unit":"minute of source video","usd":0.038334,"credits":5},
  {"kind":"music","unit":"music track","usd":0.076667,"credits":9},
  {"kind":"broll","unit":"cutaway","usd":0.1296,"credits":14},
];

/** The credit table: every model, tier and sound setting, in credits per unit. */
export const CREDIT_TABLE: readonly GeneratedCreditRate[] = [
  {"model":"alibaba/wan-3.0","kind":"video","unit":"second","tier":"480p","audio":true,"credits":5.28},
  {"model":"alibaba/wan-3.0","kind":"video","unit":"second","tier":"720p","audio":true,"credits":10.55},
  {"model":"alibaba/wan-3.0","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":21.1},
  {"model":"black-forest-labs/flux-3-video","kind":"video","unit":"second","tier":"720p","audio":true,"credits":17.94},
  {"model":"black-forest-labs/flux-3-video","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":30.6},
  {"model":"black-forest-labs/flux-3-video","kind":"video","unit":"second","tier":"2K","audio":true,"credits":29.54},
  {"model":"black-forest-labs/flux-3-video","kind":"video","unit":"second","tier":"4K","audio":true,"credits":43.26},
  {"model":"bytedance/seedance-2.0","kind":"video","unit":"second","tier":"480p","audio":true,"credits":7.1},
  {"model":"bytedance/seedance-2.0","kind":"video","unit":"second","tier":"720p","audio":true,"credits":15.96},
  {"model":"bytedance/seedance-2.0","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":39.49},
  {"model":"bytedance/seedance-2.0","kind":"video","unit":"second","tier":"4K","audio":true,"credits":82.04},
  {"model":"bytedance/seedance-2.5","kind":"video","unit":"second","tier":"480p","audio":true,"credits":10.85},
  {"model":"bytedance/seedance-2.5","kind":"video","unit":"second","tier":"720p","audio":true,"credits":24.39},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"720p","audio":false,"credits":21.1},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"720p","audio":true,"credits":42.2},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":21.1},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":42.2},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"4K","audio":false,"credits":42.2},
  {"model":"google/veo-3.1","kind":"video","unit":"second","tier":"4K","audio":true,"credits":63.3},
  {"model":"kwaivgi/kling-v3.0-std","kind":"video","unit":"second","tier":"720p","audio":false,"credits":8.87},
  {"model":"kwaivgi/kling-v3.0-std","kind":"video","unit":"second","tier":"720p","audio":true,"credits":13.3},
  {"model":"minimax/hailuo-3","kind":"video","unit":"second","tier":"2K","audio":true,"credits":13.72},
  {"model":"minimax/hailuo-3-max","kind":"video","unit":"second","tier":"480p","audio":false,"credits":5.28},
  {"model":"minimax/hailuo-3-max","kind":"video","unit":"second","tier":"768p","audio":false,"credits":8.44},
  {"model":"x-ai/grok-imagine-video-1.5-lite","kind":"video","unit":"second","tier":"480p","audio":false,"credits":2.11},
  {"model":"x-ai/grok-imagine-video-1.5-lite","kind":"video","unit":"second","tier":"720p","audio":false,"credits":3.17},
  {"model":"x-ai/grok-imagine-video-1.5-lite","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":14.77},
  {"model":"alibaba/happyhorse-1.0","kind":"video","unit":"second","tier":"720p","audio":false,"credits":10.43},
  {"model":"alibaba/happyhorse-1.0","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":17.88},
  {"model":"alibaba/happyhorse-1.1","kind":"video","unit":"second","tier":"720p","audio":false,"credits":10.43},
  {"model":"alibaba/happyhorse-1.1","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":13.49},
  {"model":"alibaba/wan-2.6","kind":"video","unit":"second","tier":"720p","audio":true,"credits":10.55},
  {"model":"alibaba/wan-2.6","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":15.83},
  {"model":"alibaba/wan-2.7","kind":"video","unit":"second","tier":"720p","audio":true,"credits":10.55},
  {"model":"alibaba/wan-2.7","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":10.55},
  {"model":"alibaba/wan-3.0-prime","kind":"video","unit":"second","tier":"480p","audio":true,"credits":7.18},
  {"model":"alibaba/wan-3.0-prime","kind":"video","unit":"second","tier":"720p","audio":true,"credits":14.77},
  {"model":"alibaba/wan-3.0-prime","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":29.54},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"480p","audio":false,"credits":1.22},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"480p","audio":true,"credits":2.44},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"720p","audio":false,"credits":2.74},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"720p","audio":true,"credits":5.47},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":6.16},
  {"model":"bytedance/seedance-1-5-pro","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":12.31},
  {"model":"bytedance/seedance-2.0-fast","kind":"video","unit":"second","tier":"480p","audio":true,"credits":4.26},
  {"model":"bytedance/seedance-2.0-fast","kind":"video","unit":"second","tier":"720p","audio":true,"credits":9.58},
  {"model":"bytedance/seedance-2.0-mini","kind":"video","unit":"second","tier":"480p","audio":true,"credits":3.55},
  {"model":"bytedance/seedance-2.0-mini","kind":"video","unit":"second","tier":"720p","audio":true,"credits":7.98},
  {"model":"bytedance/seedance-2.6","kind":"video","unit":"second","tier":"720p","audio":true,"credits":26.67},
  {"model":"bytedance/seedance-2.6","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":65.63},
  {"model":"bytedance/seedance-2.6","kind":"video","unit":"second","tier":"4K","audio":true,"credits":106.65},
  {"model":"bytedance/seedance-2.6-flash","kind":"video","unit":"second","tier":"720p","audio":true,"credits":10.72},
  {"model":"bytedance/seedance-2.6-flash","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":21.54},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"720p","audio":false,"credits":8.44},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"720p","audio":true,"credits":10.55},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":10.55},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":12.66},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"4K","audio":false,"credits":26.38},
  {"model":"google/veo-3.1-fast","kind":"video","unit":"second","tier":"4K","audio":true,"credits":31.65},
  {"model":"google/veo-3.1-lite","kind":"video","unit":"second","tier":"720p","audio":false,"credits":3.17},
  {"model":"google/veo-3.1-lite","kind":"video","unit":"second","tier":"720p","audio":true,"credits":5.28},
  {"model":"google/veo-3.1-lite","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":5.28},
  {"model":"google/veo-3.1-lite","kind":"video","unit":"second","tier":"1080p","audio":true,"credits":8.44},
  {"model":"heygen/heygen-video-1","kind":"video","unit":"second","tier":"480p","audio":false,"credits":2.11},
  {"model":"heygen/heygen-video-1","kind":"video","unit":"second","tier":"768p","audio":false,"credits":3.8},
  {"model":"heygen/heygen-video-1","kind":"video","unit":"second","tier":"2K","audio":false,"credits":10.55},
  {"model":"kwaivgi/kling-v3.0-pro","kind":"video","unit":"second","tier":"720p","audio":false,"credits":11.82},
  {"model":"kwaivgi/kling-v3.0-pro","kind":"video","unit":"second","tier":"720p","audio":true,"credits":17.73},
  {"model":"kwaivgi/kling-video-o1","kind":"video","unit":"second","tier":"720p","audio":true,"credits":11.82},
  {"model":"minimax/hailuo-2.3","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":8.62},
  {"model":"runway/gen-4.5","kind":"video","unit":"second","tier":"720p","audio":false,"credits":12.66},
  {"model":"x-ai/grok-imagine-video","kind":"video","unit":"second","tier":"480p","audio":false,"credits":5.28},
  {"model":"x-ai/grok-imagine-video","kind":"video","unit":"second","tier":"720p","audio":false,"credits":7.39},
  {"model":"x-ai/grok-imagine-video-1.5","kind":"video","unit":"second","tier":"480p","audio":false,"credits":8.44},
  {"model":"x-ai/grok-imagine-video-1.5","kind":"video","unit":"second","tier":"720p","audio":false,"credits":14.77},
  {"model":"x-ai/grok-imagine-video-1.5","kind":"video","unit":"second","tier":"1080p","audio":false,"credits":26.38},
  {"model":"black-forest-labs/flux-video-edit","kind":"edit","unit":"second","tier":"*","audio":false,"credits":3.17},
  {"model":"runway/aleph-2","kind":"edit","unit":"second","tier":"*","audio":false,"credits":29.54},
  {"model":"heygen/avatar-iv","kind":"avatar","unit":"second","tier":"720p","audio":false,"credits":5.28},
  {"model":"heygen/avatar-iv","kind":"avatar","unit":"second","tier":"1080p","audio":false,"credits":5.28},
  {"model":"black-forest-labs/flux-video-upscale","kind":"upscale","unit":"megapixel_second","tier":"precise","audio":false,"credits":3.7},
  {"model":"black-forest-labs/flux-video-upscale","kind":"upscale","unit":"megapixel_second","tier":"creative","audio":false,"credits":5.28},
  {"model":"black-forest-labs/flux-3-image-klein","kind":"image","unit":"image","tier":"768","audio":false,"credits":0.85},
  {"model":"black-forest-labs/flux-3-image-klein","kind":"image","unit":"image","tier":"1K","audio":false,"credits":0.95},
  {"model":"black-forest-labs/flux-3-image-klein","kind":"image","unit":"image","tier":"1.5K","audio":false,"credits":1.17},
  {"model":"black-forest-labs/flux-3-image-klein","kind":"image","unit":"image","tier":"2K","audio":false,"credits":1.48},
  {"model":"black-forest-labs/flux-3-image-klein","kind":"image","unit":"image","tier":"4K","audio":false,"credits":3.8},
  {"model":"black-forest-labs/flux.2-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.33},
  {"model":"bytedance-seed/seedream-5-0-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.75},
  {"model":"bytedance-seed/seedream-5-0-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":9.5},
  {"model":"google/gemini-3-pro-image","kind":"image","unit":"image","tier":"1K","audio":false,"credits":14.18},
  {"model":"google/gemini-3-pro-image","kind":"image","unit":"image","tier":"2K","audio":false,"credits":14.18},
  {"model":"google/gemini-3-pro-image","kind":"image","unit":"image","tier":"4K","audio":false,"credits":25.32},
  {"model":"google/gemini-nano-banana-2.1","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.55},
  {"model":"google/gemini-nano-banana-2.1","kind":"image","unit":"image","tier":"2K","audio":false,"credits":3.55},
  {"model":"google/gemini-nano-banana-2.1","kind":"image","unit":"image","tier":"4K","audio":false,"credits":6.33},
  {"model":"openai/gpt-image-2.5-flare","kind":"image","unit":"image","tier":"low","audio":false,"credits":0.87},
  {"model":"openai/gpt-image-2.5-flare","kind":"image","unit":"image","tier":"medium","audio":false,"credits":3.35},
  {"model":"openai/gpt-image-2.5-flare","kind":"image","unit":"image","tier":"high","audio":false,"credits":13.17},
  {"model":"openai/gpt-image-2.5-sunburst","kind":"image","unit":"image","tier":"low","audio":false,"credits":0.87},
  {"model":"openai/gpt-image-2.5-sunburst","kind":"image","unit":"image","tier":"medium","audio":false,"credits":3.35},
  {"model":"openai/gpt-image-2.5-sunburst","kind":"image","unit":"image","tier":"high","audio":false,"credits":13.17},
  {"model":"recraft/recraft-v4.1-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":8.44},
  {"model":"black-forest-labs/flux-3-image","kind":"image","unit":"image","tier":"768","audio":false,"credits":4.33},
  {"model":"black-forest-labs/flux-3-image","kind":"image","unit":"image","tier":"1K","audio":false,"credits":5.07},
  {"model":"black-forest-labs/flux-3-image","kind":"image","unit":"image","tier":"1.5K","audio":false,"credits":7.39},
  {"model":"black-forest-labs/flux-3-image","kind":"image","unit":"image","tier":"2K","audio":false,"credits":10.55},
  {"model":"black-forest-labs/flux-3-image","kind":"image","unit":"image","tier":"4K","audio":false,"credits":64.04},
  {"model":"black-forest-labs/flux.2-flex","kind":"image","unit":"image","tier":"1K","audio":false,"credits":6.65},
  {"model":"black-forest-labs/flux.2-klein-4b","kind":"image","unit":"image","tier":"1K","audio":false,"credits":1.56},
  {"model":"black-forest-labs/flux.2-max","kind":"image","unit":"image","tier":"1K","audio":false,"credits":7.76},
  {"model":"bytedance-seed/seedream-4.5","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.22},
  {"model":"bytedance-seed/seedream-4.5","kind":"image","unit":"image","tier":"2K","audio":false,"credits":4.22},
  {"model":"bytedance-seed/seedream-4.5","kind":"image","unit":"image","tier":"4K","audio":false,"credits":4.22},
  {"model":"bytedance-seed/seedream-5-0-flash","kind":"image","unit":"image","tier":"1K","audio":false,"credits":1.9},
  {"model":"bytedance-seed/seedream-5-0-flash","kind":"image","unit":"image","tier":"2K","audio":false,"credits":1.9},
  {"model":"bytedance-seed/seedream-5-0-lite","kind":"image","unit":"image","tier":"2K","audio":false,"credits":3.7},
  {"model":"bytedance-seed/seedream-5-0-lite","kind":"image","unit":"image","tier":"4K","audio":false,"credits":3.7},
  {"model":"google/gemini-2.5-flash-image","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.09},
  {"model":"google/gemini-3-pro-image-preview","kind":"image","unit":"image","tier":"1K","audio":false,"credits":7.09},
  {"model":"google/gemini-3-pro-image-preview","kind":"image","unit":"image","tier":"2K","audio":false,"credits":7.09},
  {"model":"google/gemini-3-pro-image-preview","kind":"image","unit":"image","tier":"4K","audio":false,"credits":12.66},
  {"model":"google/gemini-3.1-flash-image","kind":"image","unit":"image","tier":"512","audio":false,"credits":3.9},
  {"model":"google/gemini-3.1-flash-image","kind":"image","unit":"image","tier":"1K","audio":false,"credits":7.8},
  {"model":"google/gemini-3.1-flash-image","kind":"image","unit":"image","tier":"2K","audio":false,"credits":7.8},
  {"model":"google/gemini-3.1-flash-image","kind":"image","unit":"image","tier":"4K","audio":false,"credits":13.93},
  {"model":"google/gemini-3.1-flash-image-preview","kind":"image","unit":"image","tier":"512","audio":false,"credits":3.55},
  {"model":"google/gemini-3.1-flash-image-preview","kind":"image","unit":"image","tier":"1K","audio":false,"credits":7.09},
  {"model":"google/gemini-3.1-flash-image-preview","kind":"image","unit":"image","tier":"2K","audio":false,"credits":7.09},
  {"model":"google/gemini-3.1-flash-image-preview","kind":"image","unit":"image","tier":"4K","audio":false,"credits":12.66},
  {"model":"google/gemini-3.1-flash-lite-image","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.55},
  {"model":"krea/k3-edit","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.17},
  {"model":"krea/k3-edit","kind":"image","unit":"image","tier":"2K","audio":false,"credits":6.33},
  {"model":"krea/krea-2-large","kind":"image","unit":"image","tier":"1K","audio":false,"credits":6.33},
  {"model":"krea/krea-2-medium","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.17},
  {"model":"krea/krea-2-medium-turbo","kind":"image","unit":"image","tier":"1K","audio":false,"credits":1.59},
  {"model":"microsoft/mai-image-2.5","kind":"image","unit":"image","tier":"1K","audio":false,"credits":5.08},
  {"model":"microsoft/mai-image-2.5","kind":"image","unit":"image","tier":"2K","audio":false,"credits":20.32},
  {"model":"microsoft/mai-image-2.5-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":11.67},
  {"model":"microsoft/mai-image-2.5-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":46.67},
  {"model":"microsoft/mai-image-2.6","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.11},
  {"model":"microsoft/mai-image-2.6","kind":"image","unit":"image","tier":"2K","audio":false,"credits":16.43},
  {"model":"microsoft/mai-image-2.6-flash","kind":"image","unit":"image","tier":"1K","audio":false,"credits":2.06},
  {"model":"microsoft/mai-image-2.6-flash","kind":"image","unit":"image","tier":"2K","audio":false,"credits":8.22},
  {"model":"openai/gpt-5-image","kind":"image","unit":"image","tier":"low","audio":false,"credits":1.15},
  {"model":"openai/gpt-5-image","kind":"image","unit":"image","tier":"medium","audio":false,"credits":4.46},
  {"model":"openai/gpt-5-image","kind":"image","unit":"image","tier":"high","audio":false,"credits":17.56},
  {"model":"openai/gpt-5-image-mini","kind":"image","unit":"image","tier":"low","audio":false,"credits":0.23},
  {"model":"openai/gpt-5-image-mini","kind":"image","unit":"image","tier":"medium","audio":false,"credits":0.9},
  {"model":"openai/gpt-5-image-mini","kind":"image","unit":"image","tier":"high","audio":false,"credits":3.52},
  {"model":"openai/gpt-5.4-image-2","kind":"image","unit":"image","tier":"low","audio":false,"credits":0.87},
  {"model":"openai/gpt-5.4-image-2","kind":"image","unit":"image","tier":"medium","audio":false,"credits":3.35},
  {"model":"openai/gpt-5.4-image-2","kind":"image","unit":"image","tier":"high","audio":false,"credits":13.17},
  {"model":"openai/gpt-image-2","kind":"image","unit":"image","tier":"low","audio":false,"credits":0.87},
  {"model":"openai/gpt-image-2","kind":"image","unit":"image","tier":"medium","audio":false,"credits":3.35},
  {"model":"openai/gpt-image-2","kind":"image","unit":"image","tier":"high","audio":false,"credits":13.17},
  {"model":"qwen/qwen-image-2.1-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.86},
  {"model":"qwen/qwen-image-2.1-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":4.86},
  {"model":"qwen/qwen-image-2.1-turbo","kind":"image","unit":"image","tier":"1K","audio":false,"credits":1.95},
  {"model":"qwen/qwen-image-2.1-turbo","kind":"image","unit":"image","tier":"2K","audio":false,"credits":1.95},
  {"model":"qwen/qwen-image-3","kind":"image","unit":"image","tier":"1K","audio":false,"credits":3.17},
  {"model":"qwen/qwen-image-3","kind":"image","unit":"image","tier":"2K","audio":false,"credits":3.17},
  {"model":"qwen/qwen-image-3-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":4.22},
  {"model":"qwen/qwen-image-3-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":7.92},
  {"model":"recraft/recraft-v3","kind":"image","unit":"image","tier":"*","audio":false,"credits":4.22},
  {"model":"recraft/recraft-v4","kind":"image","unit":"image","tier":"*","audio":false,"credits":4.22},
  {"model":"recraft/recraft-v4-pro","kind":"image","unit":"image","tier":"*","audio":false,"credits":26.38},
  {"model":"recraft/recraft-v4-pro-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":31.65},
  {"model":"recraft/recraft-v4-styles","kind":"image","unit":"image","tier":"*","audio":false,"credits":3.7},
  {"model":"recraft/recraft-v4-styles-pro","kind":"image","unit":"image","tier":"*","audio":false,"credits":10.55},
  {"model":"recraft/recraft-v4-styles-pro-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":12.66},
  {"model":"recraft/recraft-v4-styles-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":5.28},
  {"model":"recraft/recraft-v4-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":8.44},
  {"model":"recraft/recraft-v4.1","kind":"image","unit":"image","tier":"*","audio":false,"credits":3.7},
  {"model":"recraft/recraft-v4.1-flash","kind":"image","unit":"image","tier":"*","audio":false,"credits":0.74},
  {"model":"recraft/recraft-v4.1-pro","kind":"image","unit":"image","tier":"*","audio":false,"credits":22.16},
  {"model":"recraft/recraft-v4.1-pro-vector","kind":"image","unit":"image","tier":"*","audio":false,"credits":31.65},
  {"model":"recraft/recraft-v4.1-utility","kind":"image","unit":"image","tier":"*","audio":false,"credits":3.7},
  {"model":"recraft/recraft-v4.1-utility-pro","kind":"image","unit":"image","tier":"*","audio":false,"credits":22.16},
  {"model":"sourceful/riverflow-v2-fast","kind":"image","unit":"image","tier":"1K","audio":false,"credits":2.11},
  {"model":"sourceful/riverflow-v2-fast","kind":"image","unit":"image","tier":"2K","audio":false,"credits":4.22},
  {"model":"sourceful/riverflow-v2-fast","kind":"image","unit":"image","tier":"4K","audio":false,"credits":4.22},
  {"model":"sourceful/riverflow-v2-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":15.83},
  {"model":"sourceful/riverflow-v2-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":15.83},
  {"model":"sourceful/riverflow-v2-pro","kind":"image","unit":"image","tier":"4K","audio":false,"credits":34.82},
  {"model":"sourceful/riverflow-v2.5-fast","kind":"image","unit":"image","tier":"1K","audio":false,"credits":2.01},
  {"model":"sourceful/riverflow-v2.5-fast","kind":"image","unit":"image","tier":"2K","audio":false,"credits":2.22},
  {"model":"sourceful/riverflow-v2.5-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":13.72},
  {"model":"sourceful/riverflow-v2.5-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":15.83},
  {"model":"sourceful/riverflow-v2.5-pro","kind":"image","unit":"image","tier":"4K","audio":false,"credits":17.94},
  {"model":"sourceful/riverflow-v2.6-pro","kind":"image","unit":"image","tier":"1K","audio":false,"credits":13.72},
  {"model":"sourceful/riverflow-v2.6-pro","kind":"image","unit":"image","tier":"2K","audio":false,"credits":15.83},
  {"model":"sourceful/riverflow-v2.6-pro","kind":"image","unit":"image","tier":"4K","audio":false,"credits":17.94},
  {"model":"tencent/hy-image-v3.5-preview","kind":"image","unit":"image","tier":"1K","audio":false,"credits":0.18},
  {"model":"tencent/hy-image-v3.5-preview","kind":"image","unit":"image","tier":"2K","audio":false,"credits":0.7},
  {"model":"x-ai/grok-imagine-image-2.0","kind":"image","unit":"image","tier":"1K","audio":false,"credits":6.33},
  {"model":"x-ai/grok-imagine-image-2.0","kind":"image","unit":"image","tier":"2K","audio":false,"credits":8.44},
  {"model":"elevenlabs/eleven-v4","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":8.44},
  {"model":"fish-audio/s2.1-pro","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"google/gemini-3.8-flash-tts","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.6},
  {"model":"hexgrad/kokoro-82m","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":0.43},
  {"model":"heygen/heygen-voice-1","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"minimax/speech-2.8-hd","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":10.55},
  {"model":"assemblyai/assemblyai-tts-1","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"bytedance-seed/seed-audio-1-0","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":17.59},
  {"model":"canopylabs/orpheus-3b-0.1-ft","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"deepgram/aura-2","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":3.17},
  {"model":"deepgram/flux-tts","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.75},
  {"model":"elevenlabs/eleven-flash-v2","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"elevenlabs/eleven-flash-v2.5","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"elevenlabs/eleven-multilingual-v2","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":8.44},
  {"model":"elevenlabs/eleven-turbo-v2","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"elevenlabs/eleven-turbo-v2.5","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"elevenlabs/eleven-v3","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":8.44},
  {"model":"elevenlabs/eleven-v3-conversational","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"elevenlabs/eleven-v4-turbo","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":4.22},
  {"model":"fish-audio/drama-3","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":0.22},
  {"model":"fish-audio/s1","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"fish-audio/s2-pro","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"google/gemini-3.8-flash-lite-tts","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.07},
  {"model":"heygen/heygen-voice-1-turbo","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":0.43},
  {"model":"microsoft/mai-voice-2","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":2.33},
  {"model":"microsoft/mai-voice-2-flash","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"microsoft/mai-voice-2.1","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":2.33},
  {"model":"microsoft/mai-voice-2.1-flash","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"minimax/speech-2.8-turbo","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":6.33},
  {"model":"mistralai/voxtral-mini-tts-2603","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.86},
  {"model":"mistralai/voxtral-mini-tts-3-0","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.51},
  {"model":"qwen/qwen-audio-3.0-tts-flash","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"qwen/qwen-audio-3.0-tts-plus","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":2.11},
  {"model":"sesame/csm-1b","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":0.74},
  {"model":"x-ai/grok-voice-tts-1.0","kind":"speech","unit":"thousand_characters","tier":"*","audio":false,"credits":1.59},
  {"model":"elevenlabs/scribe-v2","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.39},
  {"model":"openai/whisper-large-v3-turbo","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.08},
  {"model":"assemblyai/universal-3-5-pro","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.53},
  {"model":"assemblyai/universal-3-6-pro","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.53},
  {"model":"deepgram/nova-3","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.46},
  {"model":"elevenlabs/scribe-v2-medical","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.39},
  {"model":"fish-audio/transcribe-1","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.64},
  {"model":"fish-audio/transcribe-1-pro","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.64},
  {"model":"google/chirp-3","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":1.69},
  {"model":"google/gemini-3.5-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.71},
  {"model":"meta/muse-voice-transcribe-1.0","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.32},
  {"model":"microsoft/mai-transcribe-1.5","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.64},
  {"model":"microsoft/mai-transcribe-2","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.18},
  {"model":"mistralai/voxtral-mini-3b-2507","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.11},
  {"model":"mistralai/voxtral-mini-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.35},
  {"model":"mistralai/voxtral-mini-transcribe-3-0","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.41},
  {"model":"mistralai/voxtral-small-24b-2507-stt","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.32},
  {"model":"mistralai/voxtral-small-transcribe-3-0","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.47},
  {"model":"nvidia/nemotron-3.5-asr-streaming-multilingual-0.6b","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.03},
  {"model":"nvidia/nemotron-3.5-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.22},
  {"model":"nvidia/parakeet-tdt-0.6b-v3","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.16},
  {"model":"openai/gpt-4o-mini-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.38},
  {"model":"openai/gpt-4o-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.76},
  {"model":"openai/gpt-transcribe","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.48},
  {"model":"openai/whisper-1","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.64},
  {"model":"openai/whisper-large-v3","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.2},
  {"model":"qwen/qwen3-asr-0.6b","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.03},
  {"model":"qwen/qwen3-asr-1.7b","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.05},
  {"model":"x-ai/grok-stt-1.0","kind":"transcription","unit":"minute","tier":"*","audio":false,"credits":0.18},
  {"model":"google/lyria-3-clip-preview","kind":"music","unit":"track","tier":"*","audio":false,"credits":4.22},
  {"model":"google/lyria-3-pro-preview","kind":"music","unit":"track","tier":"*","audio":false,"credits":8.44},
];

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
