/** The AI video cost calculator: what a second costs across the catalog's video models. */
import type { CatalogModel } from '../catalog';

export const RESOLUTIONS = ['480p', '720p', '1080p', '4K'] as const;
export type Resolution = (typeof RESOLUTIONS)[number];

/** USD per second of video at one resolution, with or without sound, over `models` models. */
export interface PriceRow {
  readonly resolution: Resolution;
  readonly sound: boolean;
  readonly models: number;
  readonly low: number;
  readonly median: number;
  readonly high: number;
}

/** The middle value, or the mean of the two middle values. */
export function median(values: readonly number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const half = Math.floor(sorted.length / 2);
  if (!sorted.length) return 0;
  return sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2;
}

/**
 * One row for each resolution and sound setting that a video model has a price for. The silent
 * rows count every model. The sound rows count the models that make sound, at their price for it.
 */
export function priceRows(models: readonly CatalogModel[]): PriceRow[] {
  const video = models.filter((model) => model.kind === 'video' && model.price.unit === 'second');
  return RESOLUTIONS.flatMap((resolution) =>
    [false, true].flatMap((sound) => {
      const rates = video.flatMap((model) => {
        if (sound && !model.audio) return [];
        const rate = (sound ? model.price.audioRates?.[resolution] : undefined) ?? model.price.rates[resolution];
        return rate === undefined ? [] : [rate];
      });
      if (!rates.length) return [];
      return [{ resolution, sound, models: rates.length, low: Math.min(...rates), median: median(rates), high: Math.max(...rates) }];
    }),
  );
}

/** Seconds to generate for a video of `seconds` when each shot is made `takes` times. */
export function generatedSeconds(seconds: number, takes: number): number {
  return Math.max(0, seconds) * Math.max(1, takes);
}

/** "$4.80", "$126": whole dollars from a hundred up. */
export function costLabel(usd: number): string {
  return usd >= 100 ? `$${Math.round(usd).toLocaleString('en-US')}` : `$${usd.toFixed(2)}`;
}
