/**
 * The topics of the blog. The first post of a topic is its main guide. The blog hub shows the posts by
 * topic, and each post links to the rest of its topic. A post that no topic names is still listed, under
 * "More guides", so a new post never breaks the build.
 */
export interface BlogTopic {
  readonly id: string;
  readonly title: string;
  readonly lede: string;
  readonly posts: readonly string[];
}

export const BLOG_TOPICS: readonly BlogTopic[] = [
  {
    id: 'prompts-and-shots',
    title: 'Prompts and shots',
    lede: 'How to ask a model for the shot in your head, and what to do when it gives you another one.',
    posts: [
      'how-to-write-an-ai-video-prompt',
      'image-to-video-prompts',
      'camera-moves-for-ai-video',
      'multi-shot-ai-video',
      'make-a-longer-ai-video',
      'ai-video-looks',
      'ai-video-transitions',
      'draft-then-finish-ai-video',
      'ai-video-seed',
      'ai-video-mistakes-and-fixes',
      'ai-video-aspect-ratios',
      'slow-motion-ai-video',
      'seamless-looping-ai-video',
      'swap-or-restyle-an-ai-video',
      'how-to-prompt-realistic-ai-photos',
      'readable-text-in-ai-images',
    ],
  },
  {
    id: 'characters-and-stories',
    title: 'Characters and stories',
    lede: 'The same face in every shot, and ideas that carry more than one clip.',
    posts: [
      'character-set-prop-sheets',
      'vertical-micro-drama-script-template',
      'ai-movie-trailer',
      'ai-motion-transfer',
      'face-swap-a-video',
      'talking-animal-videos-with-ai',
      'found-footage-ai-videos',
      'miniature-world-ai-videos',
      'how-to-make-ai-asmr-videos',
      'twist-surprising-ai-ideas',
    ],
  },
  {
    id: 'voice-sound-and-captions',
    title: 'Voice, sound and captions',
    lede: 'What people hear and read while they watch.',
    posts: [
      'pick-an-ai-voice',
      'make-a-photo-talk',
      'dub-a-video-and-keep-the-voice',
      'ai-music-for-short-videos',
      'ai-sound-effects',
      'caption-styles-for-short-videos',
      'how-to-add-captions-to-short-videos',
    ],
  },
  {
    id: 'ads-and-products',
    title: 'Ads and products',
    lede: 'UGC ads, presenters and product videos, with the labels that the platforms ask for.',
    posts: [
      'ai-ugc-ads',
      'ai-ugc-generator',
      'how-to-make-ai-product-videos-for-ecommerce',
      'swap-a-product-in-a-video',
      'ai-spokesperson-videos-for-ads',
      'ai-testimonial-and-street-interview-ads',
      'how-to-make-ai-influencer',
      'how-to-make-ai-avatar-videos',
      'ai-b-roll',
      'ai-video-for-real-estate',
    ],
  },
  {
    id: 'faceless-channels',
    title: 'Faceless channels',
    lede: 'Channels with no presenter: niches, formats, money and the rules.',
    posts: [
      'ultimate-guide-to-faceless-video-content',
      'faceless-youtube-channel',
      'how-to-make-faceless-videos-for-tiktok',
      'best-niches-for-faceless-channels',
      'faceless-video-content-ideas',
      'how-to-grow-a-faceless-instagram-page',
      'how-to-make-money-with-faceless-videos',
      'text-based-video-format-for-tiktok',
      'tiktok-slideshow',
      'how-to-make-green-screen-meme-videos',
    ],
  },
  {
    id: 'scripts-and-posting',
    title: 'Scripts and posting',
    lede: 'Hooks, scripts and a posting pace that you can keep.',
    posts: [
      'how-to-write-video-hooks-that-stop-the-scroll',
      'ai-script-writing-for-short-form',
      'short-form-script-templates',
      'ai-video-generator-for-tiktok',
      'how-to-go-viral-on-tiktok',
      'how-to-schedule-tiktok-posts',
      'how-to-automate-instagram-reels-posting',
      'best-time-to-post-on-tiktok',
      'best-time-to-post-instagram-reels',
      'how-often-to-post-on-tiktok',
      'how-to-post-consistently-on-social-media',
      'how-to-repurpose-one-video-for-tiktok-reels-and-shorts',
      'how-to-warm-up-tiktok-account',
    ],
  },
];

export const topicOf = (slug: string): BlogTopic | undefined => BLOG_TOPICS.find((topic) => topic.posts.includes(slug));
