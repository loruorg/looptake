/**
 * What a model costs and what a budget buys, for the marketing pages: the models browser, the
 * model pages, the pricing calculator and the billing story on the home page. Prices come from
 * `catalog.ts`: the provider's list prices, which are also what a job uses of a plan.
 */

import {
  DEFAULT_QUOTE_AUDIO_SECONDS,
  DEFAULT_QUOTE_CHARACTERS,
  formatUsd,
  fromUsd,
  quoteUsd,
  rate,
  type CatalogModel,
  type QuoteInput,
} from './catalog';

/** Every job holds its quote times this while it runs; the receipt settles it. */
export const ESTIMATE_RESERVE = 1.5;

/** Characters a minute of speech takes, at about 150 words a minute. */
export const SPEECH_CHARACTERS_PER_MINUTE = 900;

/** The clip length the pages quote when none is given. */
export const TYPICAL_SECONDS = 5;

/**
 * The input a "typical job" quote uses: one image or track, 1,000 characters to speak, a minute of
 * audio to transcribe, or a clip close to five seconds.
 */
export function typicalInput(model: CatalogModel, tier?: string): QuoteInput {
  const unit = model.price.unit;
  if (unit === 'image' || unit === 'track') return { tier, count: 1 };
  if (unit === 'thousand_characters') return { tier, characters: DEFAULT_QUOTE_CHARACTERS };
  if (unit === 'minute') return { tier, seconds: DEFAULT_QUOTE_AUDIO_SECONDS };
  const durations = model.durations.length ? model.durations : [TYPICAL_SECONDS];
  const seconds = durations.reduce((best, d) =>
    Math.abs(d - TYPICAL_SECONDS) < Math.abs(best - TYPICAL_SECONDS) ? d : best,
  );
  return { tier, seconds };
}

/** What a typical job is, in words: "1 image", "1,000 characters", "A 5 s clip". */
export function jobLabel(model: CatalogModel): string {
  const unit = model.price.unit;
  if (unit === 'image') return '1 image';
  if (unit === 'track') return '1 track';
  if (unit === 'thousand_characters') return `${DEFAULT_QUOTE_CHARACTERS.toLocaleString('en-US')} characters`;
  if (unit === 'minute') return '1 minute of audio';
  return `A ${typicalInput(model).seconds} s clip`;
}

/** What one typical job at a tier costs, at the provider's price. */
export function jobUsd(model: CatalogModel, tier?: string): number {
  return quoteUsd(model, typicalInput(model, tier));
}

export interface TierRate {
  tier: string;
  usd: number;
  /** Per unit with sound, when the model prices sound separately. */
  audioUsd?: number;
}

/** Every tier with its rate, cheapest first. */
export function tierRates(model: CatalogModel): TierRate[] {
  return Object.keys(model.price.rates)
    .map((tier) => ({
      tier,
      usd: rate(model, tier),
      ...(model.price.audioRates ? { audioUsd: rate(model, tier, true) } : {}),
    }))
    .sort((a, b) => a.usd - b.usd);
}

/** The most expensive tier: what a finish uses. */
export function finalTier(model: CatalogModel): string {
  const rates = tierRates(model);
  return rates[rates.length - 1]?.tier ?? '*';
}

/** Whole jobs a budget pays for. */
export function jobsFor(budgetUsd: number, unitUsd: number): number {
  if (unitUsd <= 0) return 0;
  return Math.floor(budgetUsd / unitUsd + 1e-9);
}

/** What a minute of speech costs on a speech model, at the provider's price. */
export function speechMinuteUsd(model: CatalogModel): number {
  return quoteUsd(model, { characters: SPEECH_CHARACTERS_PER_MINUTE });
}

/** The middle model by typical job price (the cheaper of the two middles), for "what it buys" examples. */
export function midModel<T extends CatalogModel>(models: readonly T[]): T | undefined {
  const sorted = [...models].sort((a, b) => jobUsd(a) - jobUsd(b));
  return sorted[Math.floor((sorted.length - 1) / 2)];
}

const UNIT_LABELS: Record<CatalogModel['price']['unit'], string> = {
  second: 'per second',
  image: 'per image',
  megapixel_second: 'per megapixel-second',
  thousand_characters: 'per 1K characters',
  minute: 'per minute',
  track: 'per track',
};

export function unitLabel(model: CatalogModel): string {
  return UNIT_LABELS[model.price.unit];
}

/** "from $0.05 per second". */
export function fromLabel(model: CatalogModel): string {
  return `from ${formatUsd(fromUsd(model))} ${unitLabel(model)}`;
}

const KIND_LABELS: Record<CatalogModel['kind'], string> = {
  video: 'Video',
  image: 'Image',
  edit: 'Video edit',
  avatar: 'Talking photo',
  upscale: 'Upscale',
  speech: 'Speech',
  transcription: 'Transcription',
  music: 'Music',
};

export function kindLabel(kind: CatalogModel['kind']): string {
  return KIND_LABELS[kind];
}

/** Kinds that make or read sound, priced per character, minute or track at one rate. */
const AUDIO_KINDS: ReadonlySet<CatalogModel['kind']> = new Set(['speech', 'transcription', 'music']);

/** A tier's name on a page: the tier, or for the one-rate "*" tier "Any size" or "One rate". */
export function tierName(model: CatalogModel, tier: string): string {
  if (tier !== '*') return tier;
  return AUDIO_KINDS.has(model.kind) ? 'One rate' : 'Any size';
}

/** "george, sarah, adam and 18 more": the first few stock voices of a speech model. */
export function voiceList(model: CatalogModel, shown = 3): string | null {
  const voices = model.voices ?? [];
  if (voices.length === 0) return null;
  const head = voices.slice(0, shown);
  const rest = voices.length - head.length;
  if (rest > 0) return `${head.join(', ')} and ${rest} more`;
  return head.length === 1 ? head[0] : `${head.slice(0, -1).join(', ')} and ${head[head.length - 1]}`;
}

/** The largest output size, from the listed resolutions or else the tier names. */
export function maxResolution(model: CatalogModel): string | null {
  const listed = model.resolutions.length ? model.resolutions : Object.keys(model.price.rates);
  const sized = listed.filter((r) => /^\d+(\.\d+)?[pK]?$/.test(r));
  if (!sized.length) return null;
  const pixels = (r: string) => (r.endsWith('K') ? Number.parseFloat(r) * 1000 : Number.parseFloat(r));
  return sized.reduce((a, b) => (pixels(b) > pixels(a) ? b : a));
}

/** "2 to 30 s", "8 s", or null for image models. */
export function durationRange(model: CatalogModel): string | null {
  if (!model.durations.length) return null;
  const lo = Math.min(...model.durations);
  const hi = Math.max(...model.durations);
  return lo === hi ? `${lo} s` : `${lo} to ${hi} s`;
}

/** Short capability labels, in a fixed order. */
export function capabilities(model: CatalogModel): string[] {
  if (AUDIO_KINDS.has(model.kind)) return audioCapabilities(model);
  const out: string[] = [];
  const res = maxResolution(model);
  if (res) out.push(`Up to ${res}`);
  const range = durationRange(model);
  if (range) out.push(range);
  if (model.audio) out.push('Sound');
  if (model.inputs.includes('first_frame')) out.push('First frame');
  if (model.inputs.includes('last_frame')) out.push('Last frame');
  if (model.maxReferences > 0) out.push(`${model.maxReferences} ${model.maxReferences === 1 ? 'reference' : 'references'}`);
  if (model.price.estimate) out.push('Billed by token');
  return out;
}

/** Speech, transcription and music: voices, cloning, turns, directions, timings, track length. */
function audioCapabilities(model: CatalogModel): string[] {
  const out: string[] = [];
  const voices = model.voices?.length ?? 0;
  if (voices > 0) out.push(`${voices} ${voices === 1 ? 'voice' : 'voices'}`);
  if (model.voiceCloning) out.push('Voice cloning');
  if (model.multiSpeaker) out.push('Multi-speaker');
  if (model.params.includes('instructions')) out.push('Delivery instructions');
  if (model.params.includes('timestamp_granularities')) out.push('Timestamps');
  if (model.tags.includes('diarization')) out.push('Speaker labels');
  if (model.tags.includes('multilingual')) out.push('Multilingual');
  const range = durationRange(model);
  if (range) out.push(`${range} tracks`);
  if (model.price.estimate) out.push('Estimated price');
  return out;
}

const META_MIN = 130;
const META_MAX = 165;

/** The model page's meta description: a sentence a person reads, 130 to 165 characters. */
export function modelDescription(model: CatalogModel): string {
  const lead = `${model.name} by ${model.lab} on Looptake: ${fromLabel(model)}, self-hosted or in the Cloud.`;
  const best = model.bestFor ? ` ${model.bestFor}.` : '';
  const res = maxResolution(model);
  const range = durationRange(model);
  const audioSpec = audioCapabilities(model)
    .filter((label) => label !== 'Estimated price')
    .map((label, index) => (index === 0 ? label : label.toLowerCase()));
  // A music model's use already names its track length, so its spec would say it twice.
  const spec = AUDIO_KINDS.has(model.kind)
    ? audioSpec.length > 0 && !(model.kind === 'music' && model.bestFor)
      ? ` ${audioSpec.join(', ')}.`
      : ''
    : model.kind === 'image'
      ? ` ${res ? `Up to ${res}` : 'Any size'}${model.maxReferences ? `, ${model.maxReferences} reference images` : ''}.`
      : ` ${[res && `Up to ${res}`, range, model.audio && 'with sound'].filter(Boolean).join(', ')}.`;
  // The Lab does not run transcription models on their own, so their pages do not offer it.
  const runs = runsInLab(model);
  const lab = runs ? ' Run it in the Lab or compare it with other models.' : ' Compare it with the other transcription models.';
  const short = runs ? ' Compare it in the Lab.' : ' See the other transcription models.';
  const candidates = [
    lead + best + spec,
    lead + best,
    lead + spec + short,
    lead + spec + lab,
    lead + best + short,
    lead + lab,
    lead + short,
    `${model.name} by ${model.lab}: ${fromLabel(model)}, on one prepaid balance.${best}`,
  ];
  const fit = candidates.find((c) => c.length >= META_MIN && c.length <= META_MAX);
  if (!fit) throw new Error(`spend.ts: no description in ${META_MIN}-${META_MAX} characters for ${model.id}`);
  return fit;
}

/** The model page's title, under 60 characters. A transcription page has no prompts to try. */
export function modelTitle(model: CatalogModel): string {
  const candidates = [
    ...(runsInLab(model) ? [`${model.name}: price, specs and prompts`] : []),
    `${model.name}: price and specs`,
    `${model.name} price`,
  ];
  return candidates.find((c) => c.length <= 60) ?? model.name.slice(0, 60);
}

/** Whether the Lab runs this model. Transcription models only run inside voice change and dubbing. */
export function runsInLab(model: Pick<CatalogModel, 'kind'>): boolean {
  return model.kind !== 'transcription';
}

/** The model page's path. Catalog ids hold one slash, which the URL keeps. */
export function modelPath(model: Pick<CatalogModel, 'id'>): string {
  return `/models/${model.id}`;
}

/** A Lab link that opens with this model picked. */
export function labHref(model: Pick<CatalogModel, 'id'>, prompt?: string): string {
  const params = new URLSearchParams({ model: model.id });
  if (prompt) params.set('prompt', prompt);
  return `/app/lab?${params.toString()}`;
}

