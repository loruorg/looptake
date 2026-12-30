/** Video formats. Mirrors `Format::ALL` in `crates/core/src/format.rs`; the entry count is pinned to it. */

import { LANGUAGE_COUNT } from './languages';

export type FormatId =
  | 'walloftext'
  | 'slideshow'
  | 'greenscreen'
  | 'talkinghead'
  | 'ugc'
  | 'characterswap'
  | 'listicle'
  | 'ranking'
  | 'askmeanything'
  | 'splitscreen'
  | 'grid2x2'
  | 'fadein'
  | 'hookdemo'
  | 'interview'
  | 'productspokesperson'
  | 'greenscreenmobile'
  | 'clonevideo'
  | 'statvideo';

export interface VideoFormat {
  readonly id: FormatId;
  readonly name: string;
  /** One sentence. What it is and when it wins. Shared with the API reference. */
  readonly blurb: string;
  /** Turbo renders with no AI media and uses nothing of a plan. Studio generates media, which does. */
  readonly tier: 'turbo' | 'studio';
  /** Where this format tends to earn its keep. Used to cross-link industry pages. */
  readonly bestFor: readonly string[];
}

export const FORMATS: readonly VideoFormat[] = [
  {
    id: 'walloftext',
    name: 'Wall of text',
    blurb:
      'Bold text over a quiet background clip. It reads in half a second.',
    tier: 'turbo',
    bestFor: ['saas', 'newsletters', 'content-creators'],
  },
  {
    id: 'slideshow',
    name: 'Slideshow',
    blurb:
      'Text cards paced as video. No AI media, so it costs only the writing.',
    tier: 'turbo',
    bestFor: ['ecommerce', 'fashion', 'beauty-skincare', 'real-estate'],
  },
  {
    id: 'greenscreen',
    name: 'Green screen meme',
    blurb:
      'A reaction meme with your product behind the presenter.',
    tier: 'turbo',
    bestFor: ['saas', 'ai-tools', 'games'],
  },
  {
    id: 'talkinghead',
    name: 'Talking head',
    blurb:
      `An AI presenter delivers your script to camera, lip-synced, in ${LANGUAGE_COUNT} languages.`,
    tier: 'studio',
    bestFor: ['saas', 'courses-coaches', 'fintech'],
  },
  {
    id: 'ugc',
    name: 'AI UGC',
    blurb:
      'A hand-held, creator-style testimonial that looks filmed on a phone.',
    tier: 'studio',
    bestFor: ['ecommerce', 'supplements', 'beauty-skincare', 'pet-brands'],
  },
  {
    id: 'characterswap',
    name: 'Character swap',
    blurb:
      'Keep a video that worked and replace the person in it.',
    tier: 'studio',
    bestFor: ['agencies', 'ecommerce'],
  },
  {
    id: 'listicle',
    name: 'Listicle',
    blurb:
      'Numbered points that land one at a time.',
    tier: 'studio',
    bestFor: ['saas', 'newsletters', 'tutoring-test-prep'],
  },
  {
    id: 'ranking',
    name: 'Ranking / tier list',
    blurb:
      'A tier list for your niche. It starts arguments in the comments.',
    tier: 'studio',
    bestFor: ['games', 'ai-tools', 'content-creators'],
  },
  {
    id: 'askmeanything',
    name: 'Ask me anything',
    blurb:
      'A question card answered to camera. Good for objections.',
    tier: 'studio',
    bestFor: ['courses-coaches', 'financial-advisors', 'law-firms'],
  },
  {
    id: 'splitscreen',
    name: 'Split screen',
    blurb:
      'Your clip on top, a satisfying clip below. Built for watch time.',
    tier: 'studio',
    bestFor: ['mobile-apps', 'games', 'saas'],
  },
  {
    id: 'grid2x2',
    name: '2x2 grid',
    blurb:
      'Four variations playing at once in one post.',
    tier: 'studio',
    bestFor: ['ecommerce', 'agencies'],
  },
  {
    id: 'fadein',
    name: 'Single fade-in',
    blurb:
      'One image, one line, one slow push. For products that sell themselves.',
    tier: 'studio',
    bestFor: ['jewelry-accessories', 'hotels-rentals', 'real-estate'],
  },
  {
    id: 'hookdemo',
    name: 'Hook + demo',
    blurb:
      'A three-second hook stitched onto your product footage.',
    tier: 'studio',
    bestFor: ['saas', 'mobile-apps', 'ai-tools'],
  },
  {
    id: 'interview',
    name: 'Interview clip',
    blurb:
      'A two-shot podcast cut. A claim lands better when overheard.',
    tier: 'studio',
    bestFor: ['podcasters', 'saas', 'fintech'],
  },
  {
    id: 'productspokesperson',
    name: 'Product spokesperson',
    blurb:
      'A presenter holding your product, made from one photo of it.',
    tier: 'studio',
    bestFor: ['ecommerce', 'supplements', 'pet-brands'],
  },
  {
    id: 'greenscreenmobile',
    name: 'App green screen',
    blurb:
      'A presenter in front of your app screen, walking through the flow.',
    tier: 'studio',
    bestFor: ['mobile-apps', 'saas'],
  },
  {
    id: 'clonevideo',
    name: 'Motion clone',
    blurb:
      'Take a video whose movement worked and put your character in it.',
    tier: 'studio',
    bestFor: ['agencies', 'content-creators'],
  },
  {
    id: 'statvideo',
    name: 'Stat video',
    blurb:
      'One big number, counted up. For the stat that is the whole pitch.',
    tier: 'studio',
    bestFor: ['saas', 'fintech', 'nonprofits'],
  },
];

/** Formats by tier. Print their lengths; never type the numbers. */
export const TURBO_FORMATS = FORMATS.filter((f) => f.tier === 'turbo');
export const STUDIO_FORMATS = FORMATS.filter((f) => f.tier === 'studio');

export function formatById(id: FormatId): VideoFormat {
  const found = FORMATS.find((f) => f.id === id);
  if (!found) throw new Error(`unknown format: ${id}`);
  return found;
}

/** Format count. Derived. */
export const FORMAT_COUNT = FORMATS.length;

/** The formats that one prompt or a CSV row can make. Mirrors `PROMPT_FORMATS` in `crates/agent/src/create.rs`. */
const PROMPT_FORMATS: readonly FormatId[] = [
  'walloftext',
  'slideshow',
  'greenscreen',
  'listicle',
  'ranking',
  'splitscreen',
  'askmeanything',
  'statvideo',
  'fadein',
];

export const PROMPT_FORMAT_COUNT = PROMPT_FORMATS.length;
