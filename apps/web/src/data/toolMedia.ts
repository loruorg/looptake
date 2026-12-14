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

/** A card in an empty state's fan: a poster, a loop for the middle card, a label and a pastel. */
export interface EmptyMedia {
  readonly poster: string;
  readonly preview?: string;
  readonly label?: string;
  readonly tone?: string;
}

const card = (id: ToolId, label: string, tone: string): EmptyMedia => ({ ...TOOL_MEDIA[id], label, tone });
const clip = (slug: string, label?: string): EmptyMedia => ({
  poster: `${CDN}/${slug}-360.jpg`,
  preview: `${CDN}/${slug}-360.mp4`,
  label,
});

/** What each screen fills with, fanned in its empty state. */
export const EMPTY_MEDIA = {
  posts: [clip('doorbell-bear', 'TikTok'), clip('cat-grwm', 'Reels'), clip('penguin-reporter', 'Shorts')],
  calendar: [clip('grandma-dj', 'Mon 9:00'), clip('raccoon-barista', 'Wed 18:30'), clip('knight-drive-thru', 'Fri 12:00')],
  analytics: [clip('cat-grwm', '12.4k views'), clip('doorbell-bear', '48.1k views'), clip('grandpa-kickflip', '9.7k views')],
  assets: [card('image', 'Image', 'image'), card('video', 'Video', 'video'), card('music', 'Music', 'music')],
  generations: [card('video', 'Video', 'video'), card('lipsync', 'Lipsync', 'lipsync'), card('image', 'Image', 'image')],
  runs: [card('image', 'Image', 'image'), card('video', 'Video', 'video'), card('speech', 'Speech', 'audio')],
  influencers: [card('faceswap', 'Face', 'lipsync'), card('influencer', 'Presenter', 'lipsync'), card('lipsync', 'Lipsync', 'lipsync')],
  automations: [clip('grandma-dj', 'Daily'), clip('cat-grwm', 'Auto'), clip('raccoon-barista', 'Weekly')],
} as const satisfies Record<string, readonly EmptyMedia[]>;
