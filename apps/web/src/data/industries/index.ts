/** The `/for/{slug}` industry pages. `/for/agencies` is a dedicated page, not an entry here. */
import type { Industry } from '../types';
import { TEAM_LIMITS } from '../plans';
import { cloudPlan } from '../cloudPlans';

export type { Industry };

export const INDUSTRIES: readonly Industry[] = [
  {
    slug: 'saas',
    noun: 'SaaS companies',
    title: 'AI video generator for SaaS companies',
    metaTitle: 'AI Video Generator for SaaS: Daily Shorts | Looptake',
    metaDescription:
      'Turn your SaaS site into daily TikToks, Reels and Shorts. Describe the video and Looptake writes the hook, builds the demo around your screen recording and posts it.',
    lede: 'Software has nothing to film. Describe the video in one sentence, add your site or a screen recording, and get shorts that sell the product.',
    prompts: [
      'Wall of text: 3 spreadsheet mistakes our invoicing app fixes, dry humour',
      'Hook + demo: signup to first report in 4 clicks, using my screen recording',
      "Green screen meme reacting to a competitor's pricing page, no names",
      'Slideshow: 5 signs your team has outgrown its task board',
    ],
    formats: ['walloftext', 'hookdemo', 'greenscreen', 'slideshow'],
    faq: [
      {
        q: 'Can Looptake record our product?',
        a: 'No. Upload a screen recording once and the Hook + demo and App green screen formats build around it. Add your website and every video follows your product, value props and tone.',
      },
      {
        q: 'Is short-form worth it for B2B?',
        a: 'Buyers scroll, but not in buying mode. Treat it as awareness that pays off when they search later. Analytics per post and link tracking show which videos sent visitors to your site.',
      },
      {
        q: 'What does a daily cadence cost?',
        a: 'Wall of text, slideshow and green screen need no AI media, so a text-led daily cadence uses only the writing, a little of the plan a video. See [pricing](/pricing).',
      },
    ],
    related: ['mobile-apps', 'ecommerce', 'courses-coaches'],
  },
  {
    slug: 'ecommerce',
    noun: 'ecommerce brands',
    title: 'AI product videos for ecommerce brands',
    metaTitle: 'AI Product Videos for Ecommerce Brands | Looptake',
    metaDescription:
      'Add your store and get AI UGC, spokesperson and slideshow videos for every product, made for TikTok, Reels and Shorts, then scheduled and posted for you. No shoot.',
    lede: 'Ad creative tires in days and a shoot takes weeks. Add your store or describe the video, and get UGC-style shorts for every product.',
    prompts: [
      'AI UGC: a woman in her twenties unboxes our linen sheets, honest first impression, 30s',
      'Product spokesperson for our cold brew kit: 3 reasons to switch from pods',
      'Slideshow: 5 gift ideas for coffee lovers from our store, cosy winter vibe',
      'Ranking our 6 candle scents, from cosy to chaos',
    ],
    formats: ['ugc', 'productspokesperson', 'slideshow', 'ranking'],
    faq: [
      {
        q: 'Can it use my product photos?',
        a: 'Yes. Upload product photos and clips once and every batch reuses them. AI clips and images fill the scenes around the product.',
      },
      {
        q: 'Can I make a video for every product?',
        a: 'Yes. Upload a spreadsheet with one row per video and Looptake renders the whole batch. An automation can then post them on a schedule.',
      },
      {
        q: 'Do AI UGC videos need a label?',
        a: 'TikTok and Meta ask you to label realistic AI-generated content. Turn the AI label on when you post, and never present an AI presenter as a real customer. More on [AI UGC](/ai-ugc).',
      },
    ],
    related: ['beauty-skincare', 'mobile-apps', 'restaurants-food'],
  },
  {
    slug: 'mobile-apps',
    noun: 'mobile app teams',
    title: 'AI promo videos for mobile apps',
    metaTitle: 'App Promo Videos for TikTok and Reels | Looptake',
    metaDescription:
      'Make app promo videos from one sentence. Looptake builds green screen, split screen and demo shorts around your screen recordings and posts them to TikTok daily.',
    lede: 'Installs follow volume. Describe the video, add a screen recording, and get app promo shorts every day without a shoot or a creator fee.',
    prompts: [
      "App green screen: creator reacts to our habit tracker's streak screen, upbeat",
      'Split screen: doing a monthly budget by hand vs in our app, 20s',
      'Read a one-star review, then show the update that fixed it',
      'Slideshow: 4 hidden phone features, our widget is number 4',
    ],
    formats: ['greenscreenmobile', 'splitscreen', 'hookdemo', 'slideshow'],
    faq: [
      {
        q: 'Does Looptake pull our store screenshots?',
        a: 'No. Upload screenshots and screen recordings once. App green screen, Split screen and Hook + demo reuse them in every batch.',
      },
      {
        q: 'Which platform should we start on?',
        a: 'TikTok. Slideshows and text formats need no AI media, so you can post daily from day one for a little of the plan a video. The same 9:16 video then posts to Reels and Shorts with no re-cut.',
      },
      {
        q: 'Our UI changes every release. Do we start again?',
        a: 'No. Replace the recording in your assets and regenerate. Hooks, captions and the schedule stay as they are.',
      },
    ],
    related: ['saas', 'content-creators', 'ecommerce'],
  },
  {
    slug: 'content-creators',
    noun: 'content creators',
    title: 'AI shorts generator for content creators',
    metaTitle: 'AI Shorts Generator for Content Creators | Looptake',
    metaDescription:
      'Post daily without burning out. Describe the video and Looptake writes the hook, voice and captions, then posts to TikTok, Reels and Shorts. Clips long videos too.',
    lede: 'Your channel needs volume and you need sleep. Describe the video, or paste a long one, and get finished shorts in your style.',
    prompts: [
      'Clip my 40-minute stream into 5 shorts with the funniest moments',
      'Remix this viral video for my cooking channel, same structure, my topic',
      'Story time wall of text: the worst client I ever had, ends on a twist',
      'Tier list of every fast food breakfast, brutal takes',
    ],
    formats: ['walloftext', 'ranking', 'greenscreen', 'talkinghead'],
    faq: [
      {
        q: 'Will it sound like me?',
        a: 'Clone your voice once or pick a stock voice. Your brand kit keeps fonts, caption style and outro the same on every video.',
      },
      {
        q: 'Can it clip my long videos?',
        a: 'Yes. Paste a stream, podcast or vlog and get captioned shorts of the strongest moments. See [clip long videos](/clip-long-videos).',
      },
      {
        q: 'Can I change a video before it posts?',
        a: 'Yes. Every video opens in the scene editor. Change any line, clip, caption or the music, then schedule it.',
      },
    ],
    related: ['podcasters', 'music-artists', 'courses-coaches'],
  },
  {
    slug: 'beauty-skincare',
    noun: 'beauty and skincare brands',
    title: 'AI video for beauty and skincare brands',
    metaTitle: 'AI Videos for Beauty and Skincare Brands | Looptake',
    metaDescription:
      'Routines, ingredient explainers and AI UGC for beauty brands. Describe the video and Looptake makes it for TikTok, Reels and Shorts, then posts it on your schedule.',
    lede: 'Beauty sells on routines, ingredients and honest reviews. Describe one and get a short with voice, word-timed captions and music.',
    prompts: [
      'Morning routine for oily skin in 4 steps, our gel cleanser is step 1',
      'Ingredient myth-busting: does niacinamide shrink pores? calm expert tone',
      'AI UGC: first try of our lip oil, honest review, 20s',
      'Ranking 5 sunscreen textures from greasy to invisible',
    ],
    formats: ['ugc', 'listicle', 'ranking', 'slideshow'],
    faq: [
      {
        q: 'Can the video show results on skin?',
        a: 'Do not use AI images as proof of results. Skincare claims are regulated, so keep them to what your product page already says, and hold posts for approval before they go out.',
      },
      {
        q: 'Will it match our brand look?',
        a: 'Yes. A brand kit sets your logo, colours, fonts, voice, caption style and outro, and every render uses it.',
      },
      {
        q: 'Which formats cost the least?',
        a: 'Slideshow, wall of text and green screen: they need no AI media, so they cost only the writing. AI UGC and other formats with generated media cost more.',
      },
    ],
    related: ['ecommerce', 'fitness-gyms', 'content-creators'],
  },
  {
    slug: 'fitness-gyms',
    noun: 'gyms and fitness coaches',
    title: 'AI video for gyms and fitness coaches',
    metaTitle: 'AI Fitness Videos for Gyms and Coaches | Looptake',
    metaDescription:
      'Workout tips, myth-busting and class promos for gyms and coaches. Describe the video and Looptake writes, voices and captions it, then posts to TikTok and Reels.',
    lede: 'Fitness is one of the most crowded feeds. Describe a sharp take or a workout and get a short built to stop the scroll.',
    prompts: [
      'Why most people quit the gym in February, and the fix, funny, 30s',
      'Tier list of gym machines for total beginners',
      'AI presenter explains progressive overload in 45s, no jargon',
      'Slideshow: a 20-minute hotel room workout in 5 moves',
    ],
    formats: ['ranking', 'talkinghead', 'slideshow', 'walloftext'],
    faq: [
      {
        q: 'Can I use footage from my gym?',
        a: 'Yes. Upload your own clips and Looptake mixes them with AI clips and stock. Real footage of your space works best for class promos.',
      },
      {
        q: 'Can it promote a local class?',
        a: 'Yes. Put the city, class and time in the prompt. The script and captions name them, and the post goes out when you schedule it.',
      },
      {
        q: 'What about health claims?',
        a: 'Keep advice general and avoid medical promises. Every post can wait for approval, so a coach can check it before it goes live.',
      },
    ],
    related: ['beauty-skincare', 'courses-coaches', 'restaurants-food'],
  },
  {
    slug: 'real-estate',
    noun: 'real estate agents',
    title: 'AI video for real estate agents',
    metaTitle: 'AI Real Estate Videos for TikTok and Reels | Looptake',
    metaDescription:
      'Listing tours, market explainers and buyer tips for agents. Add listing photos or describe the video, and Looptake makes the short and posts it to TikTok and Reels.',
    lede: 'Listings sell on video and agents have no time to edit. Add the photos, describe the angle, and get a tour short with voice and captions.',
    prompts: [
      'Listing tour from these 12 photos: 3-bed in Austin, warm tone, 30s',
      'Wall of text: 5 closing costs first-time buyers forget',
      'Green screen over a listing photo: what this kitchen tells you about the house',
      'Ranking 5 Tampa neighbourhoods by walkability',
    ],
    formats: ['slideshow', 'walloftext', 'greenscreen', 'ranking'],
    faq: [
      {
        q: 'Can I use my listing photos?',
        a: 'Yes, and you should. Show the real property in your own photos. Use AI visuals only for b-roll, never to show the home itself.',
      },
      {
        q: 'What about fair housing rules?',
        a: 'Describe the property and the area, not who should live there. Approvals let a broker check every post before it goes out.',
      },
      {
        q: 'Can a brokerage run it for many agents?',
        a: `Yes. Give each agent or team a workspace with its own brand kit and accounts. The Team and Scale plans take up to ${cloudPlan('scale').seats?.max} seats, and every team up to ${TEAM_LIMITS.workspaces} workspaces, see [pricing](/pricing).`,
      },
    ],
    related: ['restaurants-food', 'fitness-gyms', 'beauty-skincare'],
  },
  {
    slug: 'restaurants-food',
    noun: 'restaurants and food brands',
    title: 'AI video for restaurants and food brands',
    metaTitle: 'AI Food Videos for Restaurants and Cafes | Looptake',
    metaDescription:
      'Menu drops, 30-second recipes and food rankings. Describe the video, add dish photos, and Looptake makes and posts the short to TikTok, Reels and Shorts for you.',
    lede: 'Food is made for short-form, but the kitchen has no time to film. Describe the dish or the special and get a short ready to post.',
    prompts: [
      'Recipe in 30s: our spicy vodka pasta, fast cuts, upbeat',
      'Slideshow from my 8 dish photos: new autumn menu, cosy',
      'Ranking every sauce on our menu, mild to unhinged',
      'Wall of text: why our bread takes 48 hours',
    ],
    formats: ['slideshow', 'ranking', 'walloftext', 'listicle'],
    faq: [
      {
        q: 'Will AI food look fake?',
        a: 'Use your own photos and clips for the dishes you sell. AI visuals work for ingredients, mood and b-roll.',
      },
      {
        q: 'Can it post the daily special?',
        a: 'Yes. Upload a week of specials as a spreadsheet, or set an automation that posts on a cadence. Posts go to TikTok, Instagram and YouTube.',
      },
      {
        q: 'Can the owner approve posts first?',
        a: 'Yes. Hold any post for approval. Reviewers can approve, reject or comment on a review link with no account.',
      },
    ],
    related: ['real-estate', 'fitness-gyms', 'ecommerce'],
  },
  {
    slug: 'courses-coaches',
    noun: 'course creators and coaches',
    title: 'AI video for course creators and coaches',
    metaTitle: 'AI Videos for Course Creators and Coaches | Looptake',
    metaDescription:
      'Turn your lessons into daily shorts. Describe one idea and Looptake makes the explainer with an AI presenter or text, then posts it to TikTok, Reels and Shorts.',
    lede: 'Your best lessons are stuck inside a course. Describe one idea and get a short that teaches it and points people to the rest.',
    prompts: [
      'Explain compound interest like a gossip story',
      'AI presenter: the 3-question framework I use on every sales call, 45s',
      "Ask me anything: answer 'how do I price my first client?'",
      'Listicle: 5 spreadsheet shortcuts that save an hour a week',
    ],
    formats: ['talkinghead', 'askmeanything', 'listicle', 'walloftext'],
    faq: [
      {
        q: 'Can it use my course videos?',
        a: 'Yes. Paste a lesson or webinar and get captioned shorts of the best moments. See [clip long videos](/clip-long-videos).',
      },
      {
        q: 'Do I need to be on camera?',
        a: 'No. Use an AI presenter for explainers, upload your own clips, or use text formats with no face at all.',
      },
      {
        q: 'Can I promise results?',
        a: 'Avoid income or outcome promises you cannot prove. Teach one useful thing per video and let the course sell the rest.',
      },
    ],
    related: ['content-creators', 'podcasters', 'saas'],
  },
  {
    slug: 'music-artists',
    noun: 'music artists',
    title: 'AI promo videos for music artists',
    metaTitle: 'AI Music Promo Videos for TikTok and Reels | Looptake',
    metaDescription:
      'Keep your profile alive between releases. Describe the video, add your track, and Looptake builds lyric, story and teaser shorts for TikTok, Reels and Shorts.',
    lede: 'The song is done. Now people need a reason to care. Describe the moment you want to share and get a short built around your track.',
    prompts: [
      'Lyric video for my chorus, moody night drive visuals, 15s',
      'Wall of text: the voice memo this song started as, then the drop',
      'Story time: why I almost cut this track from the album',
      'Release countdown: 7 days, one teaser a day',
    ],
    formats: ['walloftext', 'fadein', 'slideshow', 'interview'],
    faq: [
      {
        q: 'Will it use my track?',
        a: 'Only if you upload it. Your audio is an asset you own. Looptake does not clear rights, so samples and features are your call.',
      },
      {
        q: 'Can it post to all three platforms at once?',
        a: 'Yes. One post can go to TikTok, Instagram Reels and YouTube Shorts, each with its own caption.',
      },
      {
        q: 'Can it make my sound trend?',
        a: 'No tool can promise that. Looptake makes daily posting easy and shows trending hooks, so you can test more ideas.',
      },
    ],
    related: ['content-creators', 'podcasters', 'courses-coaches'],
  },
  {
    slug: 'podcasters',
    noun: 'podcasters',
    title: 'AI clips and promo videos for podcasters',
    metaTitle: 'Podcast Clips for TikTok, Reels and Shorts | Looptake',
    metaDescription:
      'Paste an episode and get captioned shorts of the best moments, plus text and interview-style promos. Looptake schedules and posts them to TikTok, Reels and Shorts.',
    lede: 'Every episode hides ten good shorts. Paste the episode or describe a moment, and get captioned clips that send people to the full show.',
    prompts: [
      'Clip episode 42 into 6 shorts, the hottest takes first',
      'Wall of text: the one line from our guest everyone argued about',
      'Interview clip restaging our debate on remote work, 40s',
      'Slideshow: 5 books our guests recommended this season',
    ],
    formats: ['interview', 'walloftext', 'slideshow', 'askmeanything'],
    faq: [
      {
        q: 'Does Looptake cut clips from my episode?',
        a: 'Yes. Paste the episode and it finds strong moments and adds word-timed captions. See [clip long videos](/clip-long-videos).',
      },
      {
        q: 'Do guests need to agree?',
        a: 'Yes. Ask in the booking email for clip and promo rights, including any AI-altered voice or likeness.',
      },
      {
        q: 'How do clips turn into listeners?',
        a: 'Put the show name and episode in the on-screen text. Analytics per post show which clips sent people to your link.',
      },
    ],
    related: ['content-creators', 'courses-coaches', 'music-artists'],
  },
];

export const INDUSTRY_COUNT = INDUSTRIES.length;

export function industryBySlug(slug: string): Industry {
  const found = INDUSTRIES.find((i) => i.slug === slug);
  if (!found) throw new Error(`unknown industry: ${slug}`);
  return found;
}

export function relatedIndustries(industry: Industry): readonly Industry[] {
  return industry.related.map(industryBySlug);
}
