/**
 * The media on each tool card: a poster at rest and a looping, silent 360p preview on hover. Tool
 * loops come from `TOOL_LOOPS` in `showcase.ts`, made from real generations on the media CDN. The
 * Lab shows a compare clip.
 */
import type { ToolId } from './appTools';
import { TOOL_LOOPS } from './showcase';

export type { ToolId } from './appTools';

const CDN = 'https://cdn.looptake.com/media/showcase';

/** A tool loop's 360p poster and silent preview. */
function loop(id: string): { poster: string; preview?: string } {
  const found = TOOL_LOOPS[id];
  if (!found) throw new Error(`toolMedia: no tool loop "${id}" in showcase.ts`);
  return { poster: found.thumb, preview: found.preview };
}

export const TOOL_MEDIA: Record<ToolId, { poster: string; preview?: string }> = {
  lab: { poster: `${CDN}/penguin-kling-360.jpg`, preview: `${CDN}/penguin-kling-360.mp4` },
  image: loop('image'),
  video: loop('video'),
  speech: loop('speech'),
  voice: loop('voice'),
  music: loop('music'),
  lipsync: loop('lipsync'),
  dub: loop('dub'),
  caption: loop('caption'),
  remix: loop('remix'),
  faceswap: loop('faceswap'),
  influencer: loop('influencer'),
  upscale: loop('upscale'),
  // Trim, reframe, speed and join show the showcase clips they work on.
  trim: { poster: `${CDN}/raccoon-barista-360.jpg`, preview: `${CDN}/raccoon-barista-360.mp4` },
  reframe: { poster: `${CDN}/cat-grwm-360.jpg`, preview: `${CDN}/cat-grwm-360.mp4` },
  sound: loop('voice'),
  speed: { poster: `${CDN}/grandpa-kickflip-360.jpg`, preview: `${CDN}/grandpa-kickflip-360.mp4` },
  grade: loop('grade'),
  join: loop('video'),
  cutout: loop('cutout'),
  relight: loop('relight'),
  expand: loop('expand'),
  resync: loop('resync'),
  product: loop('product'),
};

/** A card in an empty state's fan: a poster, and a loop for the middle card. */
export interface EmptyMedia {
  readonly poster: string;
  readonly preview?: string;
}

/** Named by file, not looked up in `SHOWCASE`: the list would ship to every screen. */
const clip = (file: string): EmptyMedia => ({
  poster: `${CDN}/v5/${file}-360.jpg`,
  preview: `${CDN}/v5/${file}-360.mp4`,
});

/** What each screen fills with, fanned in its empty state. */
export const EMPTY_MEDIA = {
  posts: [clip('cast-gym-right'), clip('viral-bear-delivery'), clip('cast-tornado-tub-b')],
  calendar: [clip('cast-night-drift'), clip('cast-kaiju-harbor-b'), clip('viral-one-fry')],
  analytics: [clip('viral-granny-chase'), clip('cast-sub-agents'), clip('promo-burger-drop')],
  assets: [clip('promo-storm-can'), clip('cast-subway-drums'), clip('ugc-dragon-sauce')],
  generations: [clip('cast-goose-rider'), clip('viral-trex-wash-b'), clip('cast-penalty-b')],
  runs: [clip('cast-banana-dive'), clip('cast-gpus-melting'), clip('cast-train-duel')],
  influencers: [clip('ugc-jet-vacuum'), clip('ugc-dragon-sauce'), clip('viral-one-fry')],
  automations: [clip('cast-doorbell-rice'), clip('cast-gym-right'), clip('viral-duck-roll')],
} as const satisfies Record<string, readonly EmptyMedia[]>;
