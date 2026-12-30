/**
 * The cover of each blog post: a showcase clip that fits the topic, and a topic with a pastel tone.
 * A post that is not in the map gets a clip picked from its id, so a new post still has a cover.
 */

import { SHOWCASE, type ShowcaseClip } from '../data/showcase';

export type BlogTopic = 'Ads' | 'Faceless' | 'Posting' | 'Scripts' | 'AI video' | 'Editing' | 'Growth' | 'Pricing';

/** The tone name of each topic. The covers are black and white, so it only names the topic. */
export const TOPIC_TONE: Record<BlogTopic, string> = {
  Ads: 'peach',
  Faceless: 'lavender',
  Posting: 'sky',
  Scripts: 'butter',
  'AI video': 'rose',
  Editing: 'rose',
  Growth: 'mint',
  Pricing: 'mint',
};

const COVERS: Record<string, [slug: string, topic: BlogTopic]> = {
  'ai-script-writing-for-short-form': ['toaster-trailer', 'Scripts'],
  'ai-spokesperson-videos-for-ads': ['ugc-serum', 'Ads'],
  'ai-testimonial-and-street-interview-ads': ['street-interview-bottle', 'Ads'],
  'ai-ugc-ads': ['pug-translator', 'Ads'],
  'ai-ugc-generator': ['energy-can-ice', 'Ads'],
  'ai-video-generator-for-tiktok': ['kaiju-cat', 'AI video'],
  'ai-video-looks': ['glass-strawberry', 'AI video'],
  'best-niches-for-faceless-channels': ['capybara-spa', 'Faceless'],
  'best-time-to-post-instagram-reels': ['seagull-interview', 'Posting'],
  'best-time-to-post-on-tiktok': ['viral-washer-escape', 'Posting'],
  'camera-moves-for-ai-video': ['bodycam-leopard', 'AI video'],
  'character-set-prop-sheets': ['knight-drive-thru', 'AI video'],
  'draft-then-finish-ai-video': ['bulldog-final', 'AI video'],
  'faceless-video-content-ideas': ['cloud-slice', 'Faceless'],
  'faceless-youtube-channel': ['saturn-sand', 'Faceless'],
  'how-often-to-post-on-tiktok': ['grandpa-kickflip', 'Posting'],
  'how-to-add-captions-to-short-videos': ['cat-grwm', 'Editing'],
  'how-to-automate-instagram-reels-posting': ['tiny-firefighters', 'Posting'],
  'how-to-go-viral-on-tiktok': ['grandma-dj', 'Growth'],
  'how-to-grow-a-faceless-instagram-page': ['bulldog-draft', 'Faceless'],
  'how-to-make-ai-avatar-videos': ['lipsync-photo', 'AI video'],
  'how-to-make-ai-influencer': ['bigfoot-vlog', 'AI video'],
  'how-to-make-ai-product-videos-for-ecommerce': ['sneaker-explode', 'Ads'],
  'how-to-make-faceless-videos-for-tiktok': ['trailcam-raccoon', 'Faceless'],
  'how-to-make-green-screen-meme-videos': ['penguin-reporter', 'Editing'],
  'how-to-make-money-with-faceless-videos': ['doorbell-bear', 'Faceless'],
  'how-to-post-consistently-on-social-media': ['raccoon-barista', 'Posting'],
  'how-to-prompt-realistic-ai-photos': ['perfume-splash', 'AI video'],
  'how-to-repurpose-one-video-for-tiktok-reels-and-shorts': ['dragon-night-market', 'Posting'],
  'how-to-schedule-tiktok-posts': ['goose-bouncer', 'Posting'],
  'how-to-warm-up-tiktok-account': ['horse-elevator', 'Growth'],
  'how-to-write-video-hooks-that-stop-the-scroll': ['octopus-chef', 'Scripts'],
  'short-form-script-templates': ['astronaut-groceries', 'Scripts'],
  'swap-or-restyle-an-ai-video': ['edit-raccoon-to-panda', 'Editing'],
  'text-based-video-format-for-tiktok': ['anime-train-race', 'Scripts'],
  'tiktok-slideshow': ['capybara-ceo', 'Posting'],
  'twist-surprising-ai-ideas': ['hydraulic-duck', 'Growth'],
  'ultimate-guide-to-faceless-video-content': ['penguin-hailuo', 'Faceless'],
};

export interface BlogCover {
  clip: ShowcaseClip;
  topic: BlogTopic;
  tone: string;
}

const BY_SLUG = new Map(SHOWCASE.map((clip) => [clip.slug, clip]));

function hash(text: string): number {
  let h = 0;
  for (const ch of text) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return h;
}

export function blogCover(id: string): BlogCover {
  const [slug, topic] = COVERS[id] ?? ['', 'Growth'];
  const clip = BY_SLUG.get(slug) ?? SHOWCASE[hash(id) % SHOWCASE.length];
  return { clip, topic, tone: TOPIC_TONE[topic] };
}

/** The two sizes of a post's cover. The CDN answers with the full image when the small one is missing. */
export function coverSizes(image: string): string {
  return `${image.replace(/\/cover\.webp$/, '/cover-800.webp')} 800w, ${image} 1600w`;
}
