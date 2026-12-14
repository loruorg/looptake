/**
 * The model catalog's shape and its quote arithmetic. The data is generated
 * (`data/catalog.gen.ts`, from `crates/core/src/catalog.json`); the Rust quote in
 * `looptake_core::catalog` uses the same rules, so the price on the page is the price reserved.
 *
 * The catalog holds the provider's list prices, which are also what a job uses of a plan: there is
 * no markup.
 */

export type ModelKind = 'video' | 'edit' | 'avatar' | 'upscale' | 'image' | 'speech' | 'transcription' | 'music';

export interface ModelPrice {
  /**
   * What one rate buys: a second of output video, an image, a megapixel-second (upscale), 1,000
   * characters of text to speak, a minute of audio to transcribe, or one music track.
   */
  unit: 'second' | 'image' | 'megapixel_second' | 'thousand_characters' | 'minute' | 'track';
  /** USD per unit, by tier. The tier is a resolution ("720p", "2K"), a quality, or "*". */
  rates: Record<string, number>;
  /** USD per unit when sound is generated, by tier, when that differs from `rates`. */
  audioRates?: Record<string, number>;
  /** True when the provider bills by token and the rate is an estimate; the receipt decides. */
  estimate: boolean;
  /** For image models whose tier is the quality setting rather than the resolution. */
  tierParam?: 'quality';
  minimumUsd?: number;
  /** USD per input picture (a reference, a frame or a picture to edit), where the provider charges for them. */
  imageInputUsd?: number;
}

export interface CatalogModel {
  id: string;
  name: string;
  lab: string;
  kind: ModelKind;
  inputs: string[];
  resolutions: string[];
  aspectRatios: string[];
  durations: number[];
  audio: boolean;
  maxReferences: number;
  maxImages?: number;
  /** Request fields the provider accepts for this model; anything else is a 400. */
  params: string[];
  qualities?: string[];
  price: ModelPrice;
  /** The cheapest tier: what a draft run uses. */
  draft?: string;
  tags: string[];
  bestFor?: string;
  featured?: boolean;
  /** Stock voice ids a speech model speaks in. The first is its default. */
  voices?: string[];
  /** Audio formats a speech model returns: "mp3", "pcm" or both. */
  formats?: string[];
  /** A speech model that clones a voice from a recording sent with the request. */
  voiceCloning?: boolean;
  /** A speech model that voices a list of turns, each in its own voice, in one request. */
  multiSpeaker?: boolean;
}

export interface Catalog {
  source: string;
  syncedAt: string;
  models: CatalogModel[];
}

export interface QuoteInput {
  tier?: string;
  /** Seconds of output, for video. */
  seconds?: number;
  audio?: boolean;
  /** Images, for image models; tracks, for music. */
  count?: number;
  /** Characters of text, for speech. */
  characters?: number;
  /** Pictures sent with the job. Each costs `imageInputUsd`, once per job however many outputs it makes. */
  images?: number;
}

/** Characters a speech quote assumes when none were given: one rate's worth. */
export const DEFAULT_QUOTE_CHARACTERS = 1000;
/** Seconds of input audio a transcription quote assumes when none were given: one rate's worth. */
export const DEFAULT_QUOTE_AUDIO_SECONDS = 60;

/** The tier a quote uses when none is given: the first listed, else the only one. */
export function defaultTier(model: CatalogModel): string {
  return Object.keys(model.price.rates)[0] ?? '*';
}

/** The provider's rate in USD per unit for a tier, falling back to "*" and then the first rate. */
export function rate(model: CatalogModel, tier: string, audio = false): number {
  const table = audio && model.price.audioRates ? model.price.audioRates : model.price.rates;
  return table[tier] ?? table['*'] ?? model.price.rates[tier] ?? Object.values(model.price.rates)[0] ?? 0;
}

/** The provider's list price for one job, in USD. */
export function quoteUsd(model: CatalogModel, input: QuoteInput = {}): number {
  const tier = input.tier ?? defaultTier(model);
  const per = rate(model, tier, input.audio ?? model.audio);
  let usd: number;
  const unit = model.price.unit;
  if (unit === 'image' || unit === 'track') usd = per * (input.count ?? 1);
  else if (unit === 'thousand_characters') usd = (per * (input.characters ?? DEFAULT_QUOTE_CHARACTERS)) / 1000;
  else if (unit === 'minute') usd = (per * (input.seconds ?? DEFAULT_QUOTE_AUDIO_SECONDS)) / 60;
  else usd = per * (input.seconds ?? model.durations[0] ?? 5);
  const pictures = (model.price.imageInputUsd ?? 0) * (input.images ?? 0);
  return Math.max(usd + pictures, model.price.minimumUsd ?? 0);
}

/**
 * "$0.41", "$0.006", "$0.00067": enough digits that a cheap image or a per-minute rate does not
 * read as free. Under a tenth of a cent, two significant digits.
 */
export function formatUsd(usd: number): string {
  if (usd >= 0.1) return `$${usd.toFixed(2)}`;
  if (usd >= 0.01) return `$${usd.toFixed(3).replace(/0$/, '')}`;
  if (usd >= 0.001) return `$${usd.toFixed(4).replace(/0+$/, '')}`;
  if (!(usd > 0)) return '$0';
  return `$${usd.toFixed(1 - Math.floor(Math.log10(usd))).replace(/0+$/, '')}`;
}

/** The lowest per-unit price on a model, for "from $x" labels. */
export function fromUsd(model: CatalogModel): number {
  return Math.min(...Object.values(model.price.rates));
}

/** "$5", "$1,000", "$4.21": cents only when there are cents. */
export function dollars(usd: number): string {
  const cents = Math.round(usd * 100);
  const whole = cents % 100 === 0;
  return `$${(cents / 100).toLocaleString('en-US', {
    minimumFractionDigits: whole ? 0 : 2,
    maximumFractionDigits: whole ? 0 : 2,
  })}`;
}
