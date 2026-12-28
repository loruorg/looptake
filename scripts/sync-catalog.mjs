#!/usr/bin/env node
/**
 * The model catalog: every image, video and audio model Looptake can run, with the provider's
 * price.
 *
 * Reads the OpenRouter image, video, speech, transcription and music catalogs and writes:
 *   crates/core/src/catalog.json      read by Rust (quotes and settlement)
 *   apps/web/src/data/catalog.gen.ts  read by the site and the app
 *
 *     node scripts/sync-catalog.mjs           # fetch, normalize, write both
 *     node scripts/sync-catalog.mjs --check   # offline: exit 1 when the TS copy is stale
 *
 * Prices are US dollars per unit, copied from the provider. Nothing here adds a margin. A model
 * that bills by token gets an estimate per image (`estimate: true`); the job is billed at the
 * provider's receipt when it finishes, and the difference is refunded. `imageInputUsd` is the
 * price of one input picture, which the quote adds once per picture sent.
 *
 * Audio units: speech per 1,000 characters of input, transcription per minute of input audio,
 * music per track. A speech model billed per second or per token is converted at the speaking
 * rate below and marked as an estimate.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const JSON_OUT = join(ROOT, 'crates/core/src/catalog.json');
const TS_OUT = join(ROOT, 'apps/web/src/data/catalog.gen.ts');
const API = 'https://openrouter.ai/api/v1';

/** Pixels of each video tier at 16:9 or 9:16, for models that bill per output token. */
const VIDEO_PIXELS = { '480p': 854 * 480, '720p': 1280 * 720, '1080p': 1920 * 1080, '4K': 3840 * 2160 };
/** Token-priced video models count `width * height * fps / 1024` tokens per second. */
const VIDEO_FPS = 24;
/** Megapixels of each image tier at 1:1. */
const IMAGE_MEGAPIXELS = { '1K': 1.05, '2K': 4.19, '4K': 16.78 };
/** Output tokens per image for token-priced image models, from the providers' published counts. */
const GEMINI_TOKENS = { '512': 560, '1K': 1120, '2K': 1120, '4K': 2000 };
const GEMINI_25_TOKENS = { '1K': 1290 };
const OPENAI_TOKENS = { low: 272, medium: 1056, high: 4160 };
const GENERIC_TOKENS = { '1K': 1024, '2K': 4096 };
/**
 * Tokens one input picture counts as, for models that bill input pictures per token. The catalog
 * gives the rate per token but not the count, so these are the high end of the providers' docs:
 * a quote must not undershoot the receipt. OpenAI GPT Image: 65 base tokens, 129 per 512 px tile
 * (up to 4), and 6,144 more for a non-square picture at high input fidelity, which GPT Image 2
 * always uses. Gemini 3 Pro Image: 560 per picture. Gemini 2.5 Flash Image: 258 per 768 px tile,
 * 9 tiles for a 2048 px picture. Any other model publishes no count: a 2K picture's 4,096.
 */
const OPENAI_INPUT_TOKENS = 65 + 129 * 4 + 6144;
const GEMINI_PRO_INPUT_TOKENS = 560;
const GEMINI_25_INPUT_TOKENS = 258 * 9;
const GENERIC_INPUT_TOKENS = GENERIC_TOKENS['2K'];
/** Megapixels one input picture counts as, for models that bill input per megapixel: a 2K picture. */
const INPUT_MEGAPIXELS = IMAGE_MEGAPIXELS['2K'];

/** Characters of text a voice speaks per second. Kept equal to `SPEECH_CHARS_PER_SECOND` in Rust. */
const SPEECH_CHARS_PER_SECOND = 15;
/** Characters per text token, for a speech model that bills input tokens. */
const CHARS_PER_TOKEN = 4;
/** Audio tokens per second of speech a token-billed speech model writes. */
const SPEECH_OUTPUT_TOKENS_PER_SECOND = 25;
/** Audio tokens per second of input a token-billed transcriber reads, and text tokens it writes. */
const TRANSCRIBE_INPUT_TOKENS_PER_SECOND = 32;
const TRANSCRIBE_OUTPUT_TOKENS_PER_SECOND = 4;
/** A per-second transcription price above this is a per-hour price. */
const PER_HOUR_FLOOR = 0.01;

/** Speech models that read `instructions` (tone, pace) instead of speaking it. */
const SPEECH_INSTRUCTIONS = (id) => /^google\/gemini-.*tts/.test(id) || id.startsWith('fish-audio/') || id.startsWith('openai/');
/** Speech models that voice a list of turns in one request. Fish S1 does not. */
const SPEECH_MULTI_SPEAKER = (id) => /^google\/gemini-.*tts/.test(id) || (id.startsWith('fish-audio/') && id !== 'fish-audio/s1');
/** Speech models that return only raw PCM, or only MP3. Every other model returns both. */
const SPEECH_PCM_ONLY = (id) => id.startsWith('heygen/') || /^google\/gemini-.*tts/.test(id);
const SPEECH_MP3_ONLY = (id) => id.startsWith('minimax/');
/** Transcribers that refuse `verbose_json`, so they return no timestamps. */
const NO_TIMESTAMPS = new Set(['openai/gpt-4o-transcribe', 'openai/gpt-4o-mini-transcribe', 'microsoft/mai-transcribe-1.5']);

/**
 * Music models. They list a price of zero; the price per track is in the description. When it is
 * not, the fallback is quoted and the receipt settles it.
 */
const MUSIC = {
  'google/lyria-3-clip-preview': { durations: [30], fallbackUsd: 0.06 },
  'google/lyria-3-pro-preview': { durations: [], fallbackUsd: 0.12 },
};

/** Curated notes. Anything not listed still ships, with tags derived from its capabilities. */
const NOTES = {
  'bytedance/seedance-2.6': { bestFor: 'The steadiest characters and physics, up to 30 seconds in one take', tags: ['realism', 'dialogue', 'multi-shot'] },
  'bytedance/seedance-2.6-flash': { bestFor: 'Realistic takes with sound at under half the price of 2.6', tags: ['realism', 'dialogue', 'budget'] },
  'bytedance/seedance-2.5': { bestFor: 'The most realistic motion, multi-shot scenes and dialogue', tags: ['realism', 'dialogue', 'multi-shot'], featured: true },
  'bytedance/seedance-2.0': { bestFor: 'Realism close to 2.5 for less, up to 4K', tags: ['realism'], featured: true },
  'bytedance/seedance-2.0-fast': { bestFor: 'Fast realistic drafts', tags: ['realism', 'fast'] },
  'bytedance/seedance-2.0-mini': { bestFor: 'Cheap realistic clips with sound', tags: ['realism', 'budget', 'remix'] },
  'bytedance/seedance-1-5-pro': { bestFor: 'Low-cost clips with optional audio', tags: ['budget'] },
  'kwaivgi/kling-v3.0-std': { bestFor: 'Most of the realism of the top models at a fraction of the price', tags: ['realism', 'budget'], featured: true },
  'kwaivgi/kling-v3.0-pro': { bestFor: 'Sharp, stable motion and good product shots', tags: ['product', 'realism'] },
  'kwaivgi/kling-video-o1': { bestFor: 'Reasoned shots that follow long prompts', tags: ['prompt-following'] },
  'minimax/hailuo-3': { bestFor: 'Anime, stylized scenes and 2K output', tags: ['anime', 'stylized'], featured: true },
  'minimax/hailuo-3-max': { bestFor: 'Anime, kinetic typography and motion graphics', tags: ['anime', 'motion-graphics', 'stylized'], featured: true },
  'minimax/hailuo-2.3': { bestFor: 'Stylized 1080p clips on a budget', tags: ['stylized', 'budget'] },
  'google/veo-3.1': { bestFor: 'Cinematic shots with native dialogue and sound', tags: ['cinematic', 'dialogue', 'audio'], featured: true },
  'google/veo-3.1-fast': { bestFor: 'Cinematic shots with sound, faster and cheaper', tags: ['cinematic', 'audio'] },
  'google/veo-3.1-lite': { bestFor: 'Talking shots with sound for less', tags: ['audio', 'budget'] },
  'black-forest-labs/flux-3-video': { bestFor: 'Near-top realism for less, up to 4K', tags: ['realism', '4k'], featured: true },
  'alibaba/wan-3.0': { bestFor: 'Long takes up to 30 seconds with sound', tags: ['long', 'audio', 'budget', 'remix', 'faceswap'], featured: true },
  'alibaba/wan-3.0-prime': { bestFor: 'Long takes with more detail', tags: ['long', 'audio'] },
  'alibaba/wan-2.7': { bestFor: 'Reliable 1080p clips with sound', tags: ['audio'] },
  'alibaba/wan-2.6': { bestFor: 'Budget clips with sound', tags: ['budget', 'audio'] },
  'alibaba/happyhorse-1.1': { bestFor: 'Character animation and playful scenes', tags: ['stylized'] },
  'alibaba/happyhorse-1.0': { bestFor: 'Character animation', tags: ['stylized'] },
  'x-ai/grok-imagine-video-1.5': { bestFor: 'Fast, loose, fun clips', tags: ['fast'] },
  'x-ai/grok-imagine-video-1.5-lite': { bestFor: 'The cheapest drafts on the list', tags: ['budget', 'fast', 'draft'], featured: true },
  'x-ai/grok-imagine-video': { bestFor: 'Quick experiments', tags: ['fast', 'budget'] },
  'runway/gen-4.5': { bestFor: 'Stylized, art-directed cinematic shots', tags: ['cinematic', 'stylized'] },
  'heygen/heygen-video-1': { bestFor: 'General clips with dialogue and ambience', tags: ['audio', 'dialogue'] },
  'heygen/avatar-iv': { bestFor: 'A photo that talks: lip-synced presenter video', tags: ['avatar', 'lipsync'], featured: true },
  'runway/aleph-2': { bestFor: 'Restyle a clip, swap objects or people, keep the motion', tags: ['restyle', 'swap'], featured: true },
  'black-forest-labs/flux-video-edit': { bestFor: 'Add, remove or replace things in a clip', tags: ['swap', 'edit', 'remix'], featured: true },
  'black-forest-labs/flux-video-upscale': { bestFor: 'Finish a draft at 1.5x to 3x resolution', tags: ['upscale'], featured: true },

  'openai/gpt-image-2.5-flare': { bestFor: 'Photoreal people, candid phone looks and legible text', tags: ['realism', 'text'], featured: true },
  'openai/gpt-image-2.5-sunburst': { bestFor: 'Exact products, layouts and edits that follow the brief', tags: ['product', 'text', 'edit'], featured: true },
  'openai/gpt-image-2': { bestFor: 'Reliable all-rounder with good text', tags: ['text'] },
  'google/gemini-nano-banana-2.1': { bestFor: 'Edits with many references and consistent characters', tags: ['edit', 'consistency', 'product'], featured: true },
  'google/gemini-3-pro-image': { bestFor: 'Character and product sheets that stay on model', tags: ['consistency', 'product'], featured: true },
  'google/gemini-3.1-flash-image': { bestFor: 'Fast edits and variations', tags: ['edit', 'fast'] },
  'google/gemini-3.1-flash-lite-image': { bestFor: 'Cheap quick variations', tags: ['budget', 'fast'] },
  'bytedance-seed/seedream-5-0-pro': { bestFor: 'Cinematic realism and character sheets', tags: ['realism', 'consistency'], featured: true },
  'bytedance-seed/seedream-5-0-lite': { bestFor: 'Realism at 2K and 4K for little', tags: ['realism', 'budget'] },
  'bytedance-seed/seedream-5-0-flash': { bestFor: 'Very cheap realistic drafts', tags: ['budget', 'fast'] },
  'black-forest-labs/flux.2-pro': { bestFor: 'Camera-real photos, film grain and skin', tags: ['realism'], featured: true },
  'black-forest-labs/flux.2-max': { bestFor: 'The most detailed FLUX photos', tags: ['realism'] },
  'black-forest-labs/flux-3-image': { bestFor: 'Clean, polished images up to 4K', tags: ['polished', '4k'] },
  'black-forest-labs/flux-3-image-klein': { bestFor: 'Penny-cheap drafts', tags: ['budget', 'fast'], featured: true },
  'recraft/recraft-v4.1': { bestFor: 'Design, posters and brand graphics', tags: ['design'] },
  'recraft/recraft-v4.1-vector': { bestFor: 'Logos and icons as SVG', tags: ['vector', 'design'], featured: true },
  'qwen/qwen-image-3-pro': { bestFor: 'Dense text and layouts', tags: ['text'] },
  'x-ai/grok-imagine-image-2.0': { bestFor: 'Bold, loose, meme-ready images', tags: ['stylized'] },
  'krea/krea-2-large': { bestFor: 'Aesthetic, art-directed looks', tags: ['stylized'] },

  'elevenlabs/eleven-v4': { bestFor: 'Expressive voice-over in 90+ languages', tags: ['expressive', 'multilingual'], featured: true },
  'elevenlabs/eleven-v4-turbo': { bestFor: 'Expressive voice-over at half the price', tags: ['expressive', 'fast'] },
  'elevenlabs/eleven-v3': { bestFor: 'Emotion from inline audio tags', tags: ['expressive'] },
  'elevenlabs/eleven-flash-v2.5': { bestFor: 'Fast multilingual reads', tags: ['fast', 'multilingual'] },
  'elevenlabs/eleven-multilingual-v2': { bestFor: 'Steady narration in many languages', tags: ['narration', 'multilingual'] },
  'minimax/speech-2.8-hd': { bestFor: 'Studio narration with many voices', tags: ['narration', 'expressive'], featured: true },
  'minimax/speech-2.8-turbo': { bestFor: 'MiniMax voices, faster and cheaper', tags: ['narration', 'fast'] },
  'fish-audio/s2.1-pro': { bestFor: 'Clone a voice from one short clip, and two-voice dialogue', tags: ['cloning', 'dialogue'], featured: true },
  'fish-audio/s2-pro': { bestFor: 'Expressive narration and dialogue', tags: ['dialogue'] },
  'fish-audio/drama-3': { bestFor: 'Directed performances from cues in brackets', tags: ['expressive', 'budget'] },
  'heygen/heygen-voice-1': { bestFor: 'Clone a voice from one recording, room sound included', tags: ['cloning'], featured: true },
  'heygen/heygen-voice-1-turbo': { bestFor: 'Cheap cloned voices for dubbing', tags: ['cloning', 'budget'] },
  'google/gemini-3.8-flash-tts': { bestFor: 'Two-voice dialogue directed by plain instructions', tags: ['dialogue', 'expressive'], featured: true },
  'google/gemini-3.8-flash-lite-tts': { bestFor: 'Directed voices and dialogue for little', tags: ['dialogue', 'budget'] },
  'bytedance-seed/seed-audio-1-0': { bestFor: 'Speech, sound effects and ambience from one prompt', tags: ['sfx'] },
  'hexgrad/kokoro-82m': { bestFor: 'The cheapest clean narration', tags: ['budget', 'narration'], featured: true },
  'deepgram/aura-2': { bestFor: 'Clear voices for explainers', tags: ['narration'] },
  'microsoft/mai-voice-2.1': { bestFor: 'Many locales and accents', tags: ['multilingual'] },

  'openai/whisper-large-v3-turbo': { bestFor: 'Fast, cheap timestamps in 99 languages', tags: ['budget'], featured: true },
  'elevenlabs/scribe-v2': { bestFor: 'Word timings and speaker labels in 90+ languages', tags: ['multilingual'], featured: true },
  'openai/gpt-transcribe': { bestFor: 'High accuracy on recorded audio', tags: [] },
  'microsoft/mai-transcribe-2': { bestFor: 'Mixed-language speech', tags: ['multilingual'] },

  'google/lyria-3-clip-preview': { bestFor: 'A 30-second track for one clip', tags: ['instrumental', 'budget'], featured: true },
  'google/lyria-3-pro-preview': { bestFor: 'Full songs with structure and vocals', tags: ['vocals', 'long'] },
};

const KIND_OF_VIDEO = {
  'runway/aleph-2': 'edit',
  'black-forest-labs/flux-video-edit': 'edit',
  'black-forest-labs/flux-video-upscale': 'upscale',
  'heygen/avatar-iv': 'avatar',
};

/** Every kind, in the catalog's order. */
const KINDS = { video: 0, edit: 1, avatar: 2, upscale: 3, image: 4, speech: 5, transcription: 6, music: 7 };

/**
 * Not listed. The routers pick a model themselves. Mischief 1 runs only from a first frame and
 * refuses a prompt alone; the catalog cannot mark a frame as required, so the Lab would offer it
 * for text-to-video.
 */
const SKIP = new Set(['openrouter/auto', 'openrouter/auto-beta', 'tbc/mischief-1']);
/**
 * Models their makers retired. Dropped from the catalog even when a provider still lists them.
 * gpt-image-1 ended 2026-10-23, gpt-image-1-mini 2026-12-01, grok-imagine-image-quality
 * 2026-11-02 (now grok-imagine-image-2.0), gemini-3.1-flash-tts-preview ends 2026-12-18.
 */
const RETIRED = new Set([
  'openai/gpt-image-1',
  'openai/gpt-image-1-mini',
  'x-ai/grok-imagine-image-quality',
  'google/gemini-3.1-flash-tts-preview',
]);
/** Free variants are rate-limited test endpoints; the paid model is listed instead. */
const isFree = (id) => id.endsWith(':free');

const round = (n) => Math.round(n * 1e6) / 1e6;

/** Display names where the provider's reads badly next to its lab. */
const NAMES = {
  'kwaivgi/kling-v3.0-std': 'Kling 3.0 Standard',
  'kwaivgi/kling-v3.0-pro': 'Kling 3.0 Pro',
  'kwaivgi/kling-video-o1': 'Kling O1',
  'minimax/hailuo-3': 'Hailuo 3',
  'minimax/hailuo-3-max': 'Hailuo 3 Max',
};
const LABS = { SpaceXAI: 'xAI', hexgrad: 'Hexgrad' };

function splitName(id, full) {
  const at = full.indexOf(': ');
  const lab = at < 0 ? '' : full.slice(0, at);
  // "Nano Banana Pro (Gemini 3 Pro Image Preview)": keep the short name, keep "Preview".
  let name = (at < 0 ? full : full.slice(at + 2)).replace(/\s*\([^)]*\)\s*$/, '').replace(/^MAI-Image-/, 'MAI Image ');
  if (id.endsWith('-preview') && !/preview/i.test(name)) name += ' Preview';
  return { lab: LABS[lab] ?? lab, name: NAMES[id] ?? name };
}

async function get(path) {
  const res = await fetch(API + path, { headers: { 'user-agent': 'looptake-catalog/1.0' } });
  if (!res.ok) throw new Error(`${path}: HTTP ${res.status}`);
  return res.json();
}

function videoPrice(model) {
  const sku = Object.fromEntries(Object.entries(model.pricing_skus ?? {}).map(([k, v]) => [k, Number(v)]));
  const resolutions = model.supported_resolutions ?? [];
  const rates = {};
  const audioRates = {};
  const set = (into, res, usd) => {
    if (Number.isFinite(usd) && usd > 0) into[res] = round(usd);
  };
  const tiers = resolutions.length ? resolutions : ['*'];
  let unit = 'second';
  let minimumUsd;

  if ('video_tokens' in sku) {
    for (const res of tiers) {
      const perToken = sku[`video_tokens_${res.toLowerCase()}`] ?? sku.video_tokens_without_audio ?? sku.video_tokens;
      const withAudio = sku[`video_tokens_${res.toLowerCase()}`] ?? sku.video_tokens;
      const tokens = ((VIDEO_PIXELS[res] ?? VIDEO_PIXELS['720p']) * VIDEO_FPS) / 1024;
      set(rates, res, perToken * tokens);
      if (withAudio !== perToken) set(audioRates, res, withAudio * tokens);
    }
  } else if (Object.keys(sku).some((k) => k.startsWith('cents_per_video_output_second'))) {
    for (const res of tiers) set(rates, res, sku[`cents_per_video_output_second_${res}`] / 100);
  } else if (Object.keys(sku).some((k) => k.startsWith('cents_per_megapixel_second'))) {
    unit = 'megapixel_second';
    for (const [k, v] of Object.entries(sku)) {
      const tier = k.replace('cents_per_megapixel_second_', '');
      set(rates, tier, v / 100);
    }
  } else if ('cents_per_second_output' in sku || Object.keys(sku).some((k) => k.startsWith('cents_per_second_output_'))) {
    for (const res of tiers) set(rates, res, (sku[`cents_per_second_output_${res.toLowerCase()}`] ?? sku.cents_per_second_output) / 100);
    if (sku.minimum_cents_per_generation) minimumUsd = sku.minimum_cents_per_generation / 100;
  } else if (Object.keys(sku).some((k) => k.startsWith('duration_seconds_with') || k.startsWith('duration_seconds_without'))) {
    // Veo, Kling: separate rates with and without sound; the bare key is the top tier.
    for (const res of tiers) {
      const r = res.toLowerCase();
      const quiet = sku[`duration_seconds_without_audio_${r}`] ?? sku.duration_seconds_without_audio ?? sku.duration_seconds;
      const loud = sku[`duration_seconds_with_audio_${r}`] ?? sku.duration_seconds_with_audio;
      set(rates, res, quiet ?? loud);
      if (loud && loud !== quiet) set(audioRates, res, loud);
    }
  } else if (Object.keys(sku).some((k) => k.includes('to_video_duration_seconds'))) {
    for (const res of tiers) {
      const r = res.toLowerCase();
      // Quote the dearer of text and image input, so a quote never undershoots.
      set(rates, res, Math.max(sku[`text_to_video_duration_seconds_${r}`] ?? 0, sku[`image_to_video_duration_seconds_${r}`] ?? 0));
    }
  } else {
    for (const res of tiers) set(rates, res, sku[`duration_seconds_${res.toLowerCase()}`] ?? sku.duration_seconds);
  }
  const out = { unit, rates: ordered(rates), estimate: false };
  if (Object.keys(audioRates).length) out.audioRates = ordered(audioRates);
  if (minimumUsd) out.minimumUsd = minimumUsd;
  if (sku.cents_per_image_input) out.imageInputUsd = sku.cents_per_image_input / 100;
  if (sku.reference_input_images) out.imageInputUsd = sku.reference_input_images;
  return out;
}

function inputImageTokens(id) {
  if (id.startsWith('openai/')) return OPENAI_INPUT_TOKENS;
  if (id === 'google/gemini-2.5-flash-image') return GEMINI_25_INPUT_TOKENS;
  if (/^google\/gemini-3-pro-image/.test(id)) return GEMINI_PRO_INPUT_TOKENS;
  return GENERIC_INPUT_TOKENS;
}

/**
 * USD per input picture: the dearest listed rate for an input image or a reference picture, a
 * per-token or per-megapixel rate turned into a per-picture one. Undefined when none is billed.
 */
function imageInputUsd(id, pricing) {
  const per = (p) => {
    if (p.unit === 'image') return p.cost_usd;
    if (p.unit === 'token') return p.cost_usd * inputImageTokens(id);
    if (p.unit === 'megapixel') return p.cost_usd * INPUT_MEGAPIXELS;
    return 0;
  };
  const usd = Math.max(0, ...pricing.filter((p) => p.billable === 'input_image' || (p.billable === 'input_reference' && p.unit === 'image')).map(per));
  return usd > 0 ? round(usd) : undefined;
}

function imagePrice(id, endpoint) {
  const sp = endpoint.supported_parameters ?? {};
  const out = endpoint.pricing.filter((p) => p.billable === 'output_image');
  const inputUsd = imageInputUsd(id, endpoint.pricing);
  const resolutions = sp.resolution?.values ?? [];
  const rates = {};
  let estimate = false;
  let tierParam = 'resolution';
  const unitOf = out[0]?.unit;

  if (unitOf === 'image') {
    const base = out.find((p) => !p.variant)?.cost_usd;
    const byVariant = Object.fromEntries(out.filter((p) => p.variant).map((p) => [p.variant.toLowerCase(), p.cost_usd]));
    const tiers = resolutions.length ? resolutions : ['*'];
    let floor = 0;
    for (const res of tiers) {
      const key = res.toLowerCase();
      const usd = byVariant[key] ?? byVariant[`medium_${key}`] ?? (key !== tiers[0].toLowerCase() ? byVariant.high_resolution : undefined) ?? base ?? byVariant[`low_${key}`];
      // A tier with no price of its own costs at least the tier below it.
      if (usd) rates[res] = round(Math.max(usd, floor));
      floor = rates[res] ?? floor;
    }
  } else if (unitOf === 'megapixel') {
    // Without a resolution parameter the model renders about one megapixel.
    const tiers = resolutions.length ? resolutions.filter((r) => IMAGE_MEGAPIXELS[r]) : ['1K'];
    for (const res of tiers) rates[res] = round(out[0].cost_usd * IMAGE_MEGAPIXELS[res]);
    estimate = true;
  } else if (unitOf === 'token') {
    estimate = true;
    const perToken = out[0].cost_usd;
    let table = GENERIC_TOKENS;
    if (id.startsWith('openai/')) {
      table = OPENAI_TOKENS;
      tierParam = 'quality';
    } else if (id === 'google/gemini-2.5-flash-image') table = GEMINI_25_TOKENS;
    else if (id.startsWith('google/')) table = GEMINI_TOKENS;
    const tiers = tierParam === 'quality' ? Object.keys(OPENAI_TOKENS) : resolutions.length ? resolutions : Object.keys(table);
    for (const res of tiers) if (table[res]) rates[res] = round(perToken * table[res]);
  }
  const price = { unit: 'image', rates: ordered(rates), estimate };
  if (tierParam !== 'resolution') price.tierParam = tierParam;
  if (inputUsd) price.imageInputUsd = inputUsd;
  return price;
}

/** Tiers from smallest to largest, so the first rate is the cheapest sensible default. */
const TIER_ORDER = ['*', '512', '768', '480p', '720p', '768p', '1K', '1080p', '1.5K', '2K', '4K', 'low', 'medium', 'high', 'precise', 'creative'];

function ordered(rates) {
  const rank = (t) => (TIER_ORDER.includes(t) ? TIER_ORDER.indexOf(t) : TIER_ORDER.length);
  return Object.fromEntries(Object.entries(rates).sort((a, b) => rank(a[0]) - rank(b[0])));
}

function cheapestTier(rates) {
  const entries = Object.entries(rates);
  if (!entries.length) return undefined;
  return entries.reduce((a, b) => (b[1] < a[1] ? b : a))[0];
}

/** The request fields a video model accepts. Anything else is rejected with a 400. */
function videoParams(v) {
  const params = ['prompt', 'input_references'];
  if (v.supported_durations?.length) params.push('duration');
  if (v.supported_resolutions?.length) params.push('resolution');
  if (v.supported_aspect_ratios?.length) params.push('aspect_ratio');
  if (v.supported_frame_images?.length) params.push('frame_images');
  if (v.seed === true) params.push('seed');
  if (v.generate_audio === true) params.push('generate_audio');
  if (v.upscale_factor) params.push('upscale_factor');
  if (v.creativity) params.push('creativity');
  return params;
}

function derivedTags(kind, m) {
  const tags = [];
  if (m.audio) tags.push('audio');
  if (m.durations?.length && Math.max(...m.durations) >= 20) tags.push('long');
  if (m.inputs.includes('first_frame')) tags.push('image-to-video');
  if (kind === 'image' && m.maxReferences >= 4) tags.push('references');
  return tags;
}

/** The dearest of a model's endpoints, so a quote never undershoots whichever one serves it. */
function dearest(endpoints, field) {
  return Math.max(0, ...endpoints.map((e) => Number(e.pricing?.[field] ?? 0)).filter(Number.isFinite));
}

/** USD per 1,000 characters of input text. */
function speechPrice(endpoints) {
  const prompt = dearest(endpoints, 'prompt');
  const completion = dearest(endpoints, 'completion');
  const seconds = 1000 / SPEECH_CHARS_PER_SECOND;
  let usd;
  let estimate = true;
  if (completion > 0 && prompt === 0) {
    // Billed per second of audio written.
    usd = completion * seconds;
  } else if (completion > 0) {
    // Billed per token: text tokens in, audio tokens out.
    usd = prompt * (1000 / CHARS_PER_TOKEN) + completion * seconds * SPEECH_OUTPUT_TOKENS_PER_SECOND;
  } else {
    usd = prompt * 1000;
    estimate = false;
  }
  return { unit: 'thousand_characters', rates: { '*': round(usd) }, estimate };
}

/** USD per minute of input audio. */
function transcriptionPrice(endpoints) {
  const prompt = dearest(endpoints, 'prompt');
  const completion = dearest(endpoints, 'completion');
  let perSecond;
  let estimate = true;
  if (completion > 0) {
    perSecond = prompt * TRANSCRIBE_INPUT_TOKENS_PER_SECOND + completion * TRANSCRIBE_OUTPUT_TOKENS_PER_SECOND;
  } else if (prompt > PER_HOUR_FLOOR) {
    perSecond = prompt / 3600;
  } else {
    perSecond = prompt;
    estimate = false;
  }
  return { unit: 'minute', rates: { '*': round(perSecond * 60) }, estimate };
}

/** USD per track, from the endpoint price when there is one, else the description. */
function musicPrice(model) {
  const listed = Number(model.pricing?.request ?? 0);
  const said = /priced at \$(\d+(?:\.\d+)?) per (?:clip|song|track)/i.exec(model.description ?? '');
  const usd = listed > 0 ? listed : said ? Number(said[1]) : MUSIC[model.id].fallbackUsd;
  // The list price is zero, so the figure is read, not billed: the receipt decides.
  return { unit: 'track', rates: { '*': round(usd) }, estimate: true };
}

async function endpointsOf(model) {
  const detail = await get(model.links?.details?.replace(/^\/api\/v1/, '') ?? `/models/${model.id}/endpoints`);
  return (detail.data ?? detail).endpoints ?? [];
}

async function audioModels() {
  const [speech, transcription, audio] = await Promise.all([
    get('/models?output_modalities=speech'),
    get('/models?output_modalities=transcription'),
    get('/models?output_modalities=audio'),
  ]);
  const models = [];

  for (const sp of speech.data) {
    if (SKIP.has(sp.id) || isFree(sp.id)) continue;
    const endpoints = await endpointsOf(sp);
    if (!endpoints.length) continue;
    const price = speechPrice(endpoints);
    if (!(price.rates['*'] > 0)) continue;
    const cloning = endpoints.some((e) => e.supports_voice_cloning);
    const voices = sp.supported_voices ?? [];
    const params = ['input', 'response_format'];
    if (voices.length) params.push('voice');
    if (SPEECH_INSTRUCTIONS(sp.id)) params.push('instructions');
    if (cloning) params.push('input_references');
    const { lab, name } = splitName(sp.id, sp.name);
    const m = {
      id: sp.id,
      name,
      lab,
      kind: 'speech',
      inputs: cloning ? ['text', 'reference'] : ['text'],
      resolutions: [],
      aspectRatios: [],
      durations: [],
      audio: false,
      maxReferences: cloning ? (endpoints.some((e) => e.supports_multiple_audio_references) ? 3 : 1) : 0,
      params,
      price,
    };
    if (voices.length) m.voices = voices;
    m.formats = SPEECH_PCM_ONLY(sp.id) ? ['pcm'] : SPEECH_MP3_ONLY(sp.id) ? ['mp3'] : ['mp3', 'pcm'];
    if (cloning) m.voiceCloning = true;
    if (SPEECH_MULTI_SPEAKER(sp.id)) m.multiSpeaker = true;
    const derived = [cloning && 'cloning', m.multiSpeaker && 'multi-speaker', params.includes('instructions') && 'instructions'];
    models.push(withNotes(m, derived));
  }

  for (const tr of transcription.data) {
    if (SKIP.has(tr.id) || isFree(tr.id)) continue;
    const endpoints = await endpointsOf(tr);
    if (!endpoints.length) continue;
    const price = transcriptionPrice(endpoints);
    if (!(price.rates['*'] > 0)) continue;
    const timestamps = !NO_TIMESTAMPS.has(tr.id);
    const { lab, name } = splitName(tr.id, tr.name);
    const m = {
      id: tr.id,
      name,
      lab,
      kind: 'transcription',
      inputs: ['audio'],
      resolutions: [],
      aspectRatios: [],
      durations: [],
      audio: false,
      maxReferences: 0,
      params: ['input_audio', 'language', 'temperature', ...(timestamps ? ['response_format', 'timestamp_granularities'] : [])],
      price,
    };
    const derived = [timestamps && 'timestamps', endpoints.some((e) => e.supports_diarization) && 'diarization'];
    models.push(withNotes(m, derived));
  }

  for (const mu of audio.data) {
    if (!MUSIC[mu.id]) continue;
    const { lab, name } = splitName(mu.id, mu.name);
    const m = {
      id: mu.id,
      name,
      lab,
      kind: 'music',
      inputs: ['text'],
      resolutions: [],
      aspectRatios: [],
      durations: MUSIC[mu.id].durations,
      audio: false,
      maxReferences: 0,
      params: ['prompt', ...((mu.supported_parameters ?? []).includes('seed') ? ['seed'] : [])],
      price: musicPrice(mu),
    };
    models.push(withNotes(m, []));
  }
  return models;
}

/** The curated note's tags first, then the derived ones; best-for and featured from the note. */
function withNotes(m, derived) {
  const note = NOTES[m.id] ?? {};
  m.tags = [...new Set([...(note.tags ?? []), ...derived.filter(Boolean)])];
  if (note.bestFor) m.bestFor = note.bestFor;
  if (note.featured) m.featured = true;
  return m;
}

async function build() {
  const [videos, images] = await Promise.all([get('/videos/models'), get('/images/models')]);
  const models = [];

  for (const v of videos.data) {
    if (SKIP.has(v.id)) continue;
    const kind = KIND_OF_VIDEO[v.id] ?? 'video';
    const { lab, name } = splitName(v.id, v.name);
    const price = videoPrice(v);
    if (!Object.keys(price.rates).length) continue;
    const frames = v.supported_frame_images ?? [];
    const m = {
      id: v.id,
      name,
      lab,
      kind,
      inputs: ['text', ...frames, 'reference'].filter((x, i, a) => a.indexOf(x) === i),
      resolutions: v.supported_resolutions ?? [],
      aspectRatios: v.supported_aspect_ratios ?? [],
      durations: (v.supported_durations ?? []).filter((seconds) => seconds > 0),
      audio: v.generate_audio === true || Boolean(price.audioRates),
      // Video takes style references; edit and avatar take one image (the swap-in or the portrait).
      maxReferences: { video: 4, edit: 1, avatar: 1 }[kind] ?? 0,
      params: videoParams(v),
      price,
    };
    if (kind === 'video') m.draft = cheapestTier(price.rates);
    const note = NOTES[v.id] ?? {};
    m.tags = [...new Set([...(note.tags ?? []), ...derivedTags(kind, m)])];
    if (note.bestFor) m.bestFor = note.bestFor;
    if (note.featured) m.featured = true;
    models.push(m);
  }

  for (const im of images.data) {
    if (SKIP.has(im.id)) continue;
    const detail = await get(`/images/models/${im.id}/endpoints`);
    const endpoint = (detail.data ?? detail).endpoints?.[0];
    if (!endpoint) continue;
    const price = imagePrice(im.id, endpoint);
    if (!Object.keys(price.rates).length) continue;
    const sp = endpoint.supported_parameters ?? {};
    const { lab, name } = splitName(im.id, im.name);
    const m = {
      id: im.id,
      name,
      lab,
      kind: 'image',
      inputs: (im.architecture?.input_modalities ?? ['text']).includes('image') ? ['text', 'reference'] : ['text'],
      resolutions: price.tierParam ? [] : Object.keys(price.rates).filter((r) => r !== '*'),
      aspectRatios: (sp.aspect_ratio?.values ?? []).filter((r) => r !== 'auto'),
      durations: [],
      audio: false,
      maxReferences: sp.input_references?.max ?? 0,
      maxImages: sp.n?.max ?? 1,
      params: ['prompt', ...Object.keys(sp)],
      price,
    };
    if (price.tierParam === 'quality') m.qualities = Object.keys(price.rates);
    m.draft = cheapestTier(price.rates);
    const note = NOTES[im.id] ?? {};
    m.tags = [...new Set([...(note.tags ?? []), ...derivedTags('image', m), ...(im.id.includes('vector') ? ['vector'] : [])])];
    if (note.bestFor) m.bestFor = note.bestFor;
    if (note.featured) m.featured = true;
    models.push(m);
  }

  models.push(...(await audioModels()));

  // A catalog id never changes: a model OpenRouter stopped listing stays, because other providers
  // serve it. The router hides it when no configured provider does.
  const listed = new Set(models.map((m) => m.id));
  const previous = JSON.parse(readFileSync(JSON_OUT, 'utf8')).models;
  models.push(...previous.filter((m) => !listed.has(m.id)));
  const kept = models.filter((m) => !RETIRED.has(m.id));
  models.length = 0;
  models.push(...kept);

  const order = KINDS;
  models.sort((a, b) => order[a.kind] - order[b.kind] || Number(Boolean(b.featured)) - Number(Boolean(a.featured)) || a.id.localeCompare(b.id));
  return { source: 'openrouter', syncedAt: new Date().toISOString().slice(0, 10), models };
}

function ts(catalog) {
  return `// Generated by scripts/sync-catalog.mjs from crates/core/src/catalog.json. Do not edit.
import type { Catalog } from '../lib/catalog';

export const CATALOG: Catalog = ${JSON.stringify(catalog, null, 2)};
`;
}

if (process.argv.includes('--check')) {
  const catalog = JSON.parse(readFileSync(JSON_OUT, 'utf8'));
  const want = ts(catalog);
  const have = readFileSync(TS_OUT, 'utf8');
  if (want !== have) {
    console.error('catalog.gen.ts is stale: run node scripts/sync-catalog.mjs --ts');
    process.exit(1);
  }
  console.log(`catalog: ${catalog.models.length} models, TS copy current`);
} else if (process.argv.includes('--ts')) {
  writeFileSync(TS_OUT, ts(JSON.parse(readFileSync(JSON_OUT, 'utf8'))));
} else {
  const catalog = await build();
  writeFileSync(JSON_OUT, `${JSON.stringify(catalog, null, 2)}\n`);
  writeFileSync(TS_OUT, ts(catalog));
  const count = (k) => catalog.models.filter((m) => m.kind === k).length;
  console.log(`catalog: ${Object.keys(KINDS).map((k) => `${count(k)} ${k}`).join(', ')}`);
}
