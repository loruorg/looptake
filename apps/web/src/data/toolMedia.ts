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
  poster: `${CDN}/${file}-360.jpg`,
  preview: `${CDN}/${file}-360.mp4`,
});

/** What each screen fills with, fanned in its empty state. */
export const EMPTY_MEDIA = {
  posts: [clip('v6/play-dead'), clip('v6/he-let-me-in'), clip('v6/get-inside')],
  calendar: [clip('v6/check-the-bag'), clip('v6/she-ate-the-ship'), clip('v6/aisle-seat')],
  analytics: [clip('v5/viral-granny-chase'), clip('v6/i-bought-one'), clip('v5/promo-burger-drop')],
  assets: [clip('v5/promo-storm-can'), clip('v6/open-casket'), clip('v5/ugc-dragon-sauce')],
  generations: [clip('v6/floor-level'), clip('v6/i-cast-nine-millimeter'), clip('v6/two-minutes-in-the-box')],
  runs: [clip('v6/the-quiet-floor'), clip('v6/wrong-backpack'), clip('v6/the-last-dumpling')],
  influencers: [clip('v5/ugc-jet-vacuum'), clip('v5/ugc-dragon-sauce'), clip('v6/aisle-seat')],
  automations: [clip('v6/do-you-accept-cookies'), clip('v6/play-dead'), clip('v5/viral-duck-roll')],
} as const satisfies Record<string, readonly EmptyMedia[]>;
