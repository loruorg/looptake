/** The /best/{slug} roundups. Each row has a fair strength and a real limitation. */
import { PROMPT_FORMAT_COUNT } from './formats';
import { OPEN_SOURCE_ROUNDUP } from './openSourceTools';
import type { Roundup } from './types';

const LOOPTAKE_URL = 'https://looptake.com';

export const ROUNDUPS: readonly Roundup[] = [
  OPEN_SOURCE_ROUNDUP,

  {
    slug: 'ai-video-generators',
    title: 'The best AI video generators',
    metaTitle: 'Best AI Video Generators, by What You Make',
    metaDescription:
      'The best AI video generators by job: whole videos with one cast, single clips, talking avatars, real-time images and team editing, with a limit for each.',
    lede: 'Most AI video generators make one clip at a time. A few take an idea to a finished video. This list says which job each tool is for, and where it stops.',
    category: 'AI video generators',
    criteria: [
      'What it makes from one idea: a clip, or a video with a script and a cut',
      'Whether characters stay the same from shot to shot',
      'How much you control: the model, the camera, each shot',
      'What it costs, and whether you can run it yourself',
    ],
    items: [
      {
        name: 'Looptake',
        bestFor:
          'Videos with more than one shot: script, cast, storyboard, shots, sound and cut in one [production](/productions). It is open source, so you can run it on your own server.',
        limitation: 'You approve a script, a cast and shots. For one quick clip on a phone, Pika takes fewer steps.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'Runway',
        bestFor: 'Editing footage with its own video models, and export formats for professional editors.',
        limitation: 'The free plan is 125 credits, once. The Unlimited plan is closed to new users.',
        url: 'https://runway.com',
      },
      {
        name: 'Higgsfield',
        bestFor: 'One-click apps and trend effects on many models.',
        limitation: 'Unlimited runs on its website only. Its MCP server and CLI always use credits.',
        url: 'https://higgsfield.ai',
      },
      {
        name: 'OpenArt',
        bestFor: 'A chat agent that makes a film of up to 5 minutes with consistent characters, voice and music.',
        limitation: 'You talk to an agent, so there is less control over each shot.',
        url: 'https://openart.ai',
      },
      {
        name: 'LTX Studio',
        bestFor: 'Teams who go from script to storyboard to video.',
        limitation: 'It runs on its own model.',
        url: 'https://ltx.io',
      },
      {
        name: 'invideo AI',
        bestFor: 'Teams who edit stock-heavy videos together on a timeline.',
        limitation: 'Priced per seat, and built around stock footage more than generated shots.',
        url: 'https://invideo.io',
      },
      {
        name: 'Hedra',
        bestFor: 'One talking avatar for up to 10 minutes.',
        limitation: 'Made for a person who talks to the camera, not for scenes.',
        url: 'https://www.hedra.com',
      },
      {
        name: 'Pika',
        bestFor: 'Quick effects and swaps from a phone app.',
        limitation: 'Its free plan has no credits.',
        url: 'https://pika.art',
      },
    ],
    faq: [
      {
        q: 'Which AI video generator keeps the same character?',
        a: 'Looptake saves a character as an Element with a sheet and a voice, and every shot uses it. OpenArt, LTX Studio and Kling AI also have character references. See [consistent characters](/use-cases/consistent-characters).',
      },
      {
        q: 'Can AI make a whole video from text?',
        a: 'Yes. Looptake writes the script and the storyboard, makes each shot, and cuts them with voice, music and captions. You approve each stage or let it run. See [how it works](/how-it-works).',
      },
      {
        q: 'Which AI video generators are free?',
        a: 'Looptake is free on your own server, and the hosted version has a free plan with a watermark. Runway gives 125 credits once. Kling AI has a free daily allowance.',
      },
      {
        q: 'Which ones are open source?',
        a: 'Of the tools on this page, only Looptake. See [the best open-source AI video generators](/best/open-source-ai-video-generators) for eight more.',
      },
      {
        q: 'How much does an AI video cost?',
        a: 'At provider prices, a second at 720p costs about 10 cents on the middle model. See [what AI video costs](/ai-video-cost).',
      },
    ],
    related: ['open-source-ai-video-generators', 'faceless-video-generators', 'ai-avatar-video-generators'],
  },

  {
    slug: 'faceless-video-generators',
    title: 'The best faceless video generators',
    metaTitle: 'Best Faceless Video Generators for TikTok & Shorts',
    metaDescription:
      'The best faceless video generators for TikTok, Reels and YouTube Shorts, ranked on format range, hook quality, voice and captions, and whether they auto-post.',
    lede: 'Faceless channels need a steady stream of videos with strong hooks and no camera. These tools make that possible.',
    category: 'faceless video generators',
    criteria: [
      'Range of faceless formats',
      'Strength of the hook and script',
      'Voice and caption quality',
      'Whether it can post on a schedule',
    ],
    items: [
      {
        name: 'Looptake',
        bestFor: `${PROMPT_FORMAT_COUNT} short formats from one sentence, and a script and cast for longer stories. Posting goes through ViceVox.`,
        limitation: 'More options than a one-format story channel needs. Crayo is simpler for that.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'Revid',
        bestFor: 'Fast faceless shorts from a prompt or a link, with automations',
        limitation: 'Fewer agency tools such as client approvals and white label.',
        url: 'https://www.revid.ai',
      },
      {
        name: 'AutoShorts',
        bestFor: 'A faceless series set once to keep one channel posting',
        limitation: 'Built around a series, so less control over each single video.',
        url: 'https://autoshorts.ai',
      },
      {
        name: 'Crayo',
        bestFor: 'Reddit story, fake text and auto-clip videos',
        limitation: 'A narrow set of formats. Not built for brand content.',
        url: 'https://crayo.ai',
      },
      {
        name: 'InVideo AI',
        bestFor: 'Stock-footage faceless videos of any length',
        limitation: 'General purpose, so the short-form hooks are less tuned.',
        url: 'https://invideo.io',
      },
    ],
    faq: [
      {
        q: 'Can faceless videos go viral?',
        a: 'Yes. Story, list, text and fact formats do well when the first second has a clear hook. See [viral content principles](/viral-content-principles).',
      },
      {
        q: 'Do I need to disclose AI voices?',
        a: 'TikTok, Instagram and YouTube ask you to label realistic AI content. Use the platform toggle.',
      },
      {
        q: 'How often should a faceless channel post?',
        a: 'Daily is common. An automation that posts on a cadence makes that steady without extra work.',
      },
    ],
    related: ['ai-video-generators', 'tiktok-video-generators', 'tiktok-automation-tools'],
  },

  {
    slug: 'tiktok-video-generators',
    title: 'The best TikTok video generators',
    metaTitle: 'Best TikTok Video Generators, Ranked',
    metaDescription:
      'The best AI TikTok video generators, ranked on how close they get to a ready-to-post TikTok from little input, hook strength, captions and direct posting.',
    lede: 'A good TikTok tool gets you from idea to a posted video with a hook that holds the first second.',
    category: 'TikTok video generators',
    criteria: [
      'How close the first render is to ready-to-post',
      'Hook and script strength',
      'Word-timed captions and music',
      'Posting to TikTok without a download',
    ],
    items: [
      {
        name: 'Looptake',
        bestFor: `A captioned 9:16 video from one sentence in one of ${PROMPT_FORMAT_COUNT} formats, or an episode with a cast. Open source.`,
        limitation: 'Generates the video. If you film yourself, a hand editor gives more control.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'Revid',
        bestFor: 'Faceless TikToks from a prompt with viral-style templates',
        limitation: 'Fewer tools for clients and approvals.',
        url: 'https://www.revid.ai',
      },
      {
        name: 'CapCut',
        bestFor: 'Hand editing with trending templates and effects',
        limitation: 'You make the video yourself. AI helps, but it does not write and post for you.',
        url: 'https://www.capcut.com',
      },
      {
        name: 'Captions',
        bestFor: 'Editing talking-head footage you film',
        limitation: 'Best when you film. Less suited to faceless channels.',
        url: 'https://www.captions.ai',
      },
      {
        name: 'Crayo',
        bestFor: 'Reddit story and fake text TikToks',
        limitation: 'A narrow set of formats.',
        url: 'https://crayo.ai',
      },
    ],
    faq: [
      {
        q: 'How long should a TikTok be?',
        a: 'Short enough to hold attention to the end. Many viral TikToks are 15 to 45 seconds. Check yours with the [caption length checker](/caption-length-checker).',
      },
      {
        q: 'Can AI post to TikTok for me?',
        a: 'Yes. Looptake posts to TikTok through ViceVox. See [auto-post to TikTok](/auto-post-to-tiktok).',
      },
      {
        q: 'Does TikTok limit AI videos?',
        a: 'TikTok allows AI content but asks for a label on realistic AI media.',
      },
    ],
    related: ['faceless-video-generators', 'tiktok-automation-tools', 'ai-video-generators'],
  },

  {
    slug: 'ai-ugc-video-generators',
    title: 'The best AI UGC video generators',
    metaTitle: 'Best AI UGC Video Generators, Ranked',
    metaDescription:
      'The best AI UGC video generators, ranked on actor realism, script control, cost per usable video and what the tool does after the render: export, schedule or post.',
    lede: 'AI UGC works when a viewer reads it as a person talking, not an ad. That is what this list ranks on.',
    category: 'AI UGC video generators',
    criteria: [
      'Whether the actor reads as a real person',
      'How much of the script you control',
      'Cost per usable video, not per attempt',
      'What happens after the render: export, schedule or post',
    ],
    items: [
      {
        name: 'Arcads',
        bestFor: 'AI actor UGC ads for paid testing',
        limitation: 'Stops at the file. No native posting.',
        url: 'https://www.arcads.ai',
      },
      {
        name: 'Creatify',
        bestFor: 'Batches of product ad variants from a URL',
        limitation: 'Ad-shaped output, which can feel like an ad in organic feeds.',
        url: 'https://creatify.ai',
      },
      {
        name: 'Looptake',
        bestFor: 'Creator-style ads from a product photo or link: ten hooks, one cut for each feed size, labelled as AI.',
        limitation: 'Fewer actor choices than Arcads. Pick Arcads for large paid tests.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'HeyGen',
        bestFor: 'Avatar delivery in 175+ languages',
        limitation: 'Avatars can read as a presenter rather than a creator.',
        url: 'https://www.heygen.com',
      },
      {
        name: 'Captions',
        bestFor: 'AI creators and your own AI twin',
        limitation: 'Built around editing and creators, not a posting pipeline.',
        url: 'https://www.captions.ai',
      },
    ],
    faq: [
      {
        q: 'Do I have to disclose AI UGC?',
        a: 'Yes. TikTok, Instagram and YouTube ask for a label on realistic synthetic media.',
      },
      {
        q: 'Is AI UGC cheaper than creators?',
        a: 'Per video, yes. Real creators still win when the product must be handled or the audience knows the person.',
      },
      {
        q: 'Can I try AI UGC for free?',
        a: 'Yes. Try the [free AI UGC generator](/free-ai-ugc-generator) or read about [AI UGC](/ai-ugc).',
      },
    ],
    related: ['ai-avatar-video-generators', 'ai-video-generators', 'short-form-video-tools-for-agencies'],
  },

  {
    slug: 'ai-avatar-video-generators',
    title: 'The best AI avatar video generators',
    metaTitle: 'Best AI Avatar Video Generators, Ranked',
    metaDescription:
      'The best AI avatar video generators, ranked on avatar realism, language range, custom avatars and how well the output works as a short-form social video.',
    lede: 'Avatar tools put a person on screen without a shoot. Some are built for training, some for the feed.',
    category: 'AI avatar video generators',
    criteria: [
      'Avatar realism and lip sync',
      'Language range',
      'Custom avatars or twins',
      'Fit for short-form social',
    ],
    items: [
      {
        name: 'HeyGen',
        bestFor: 'Realistic avatars and lip-synced translation in 175+ languages',
        limitation: 'No native short-form auto-posting.',
        url: 'https://www.heygen.com',
      },
      {
        name: 'Synthesia',
        bestFor: 'Training and internal video with enterprise controls',
        limitation: 'Built for corporate video, not for social feeds.',
        url: 'https://www.synthesia.io',
      },
      {
        name: 'Captions',
        bestFor: 'AI twins and creators with strong mobile editing',
        limitation: 'Not a posting or approval pipeline.',
        url: 'https://www.captions.ai',
      },
      {
        name: 'Creatify',
        bestFor: 'Avatar product ads in batches',
        limitation: 'Ad-focused output.',
        url: 'https://creatify.ai',
      },
      {
        name: 'Looptake',
        bestFor: 'A presenter you save once and use in ads, explainers and episodes with other characters.',
        limitation: 'Fewer avatars and languages than HeyGen or Synthesia.',
        url: LOOPTAKE_URL,
      },
    ],
    faq: [
      {
        q: 'Which avatar tool is best for TikTok?',
        a: 'One that puts the avatar in a 9:16 video with captions. HeyGen, Captions and Looptake do. See [AI influencers](/ai-influencers).',
      },
      {
        q: 'Can I clone myself?',
        a: 'HeyGen, Synthesia and Captions offer custom avatars or twins. Each has its own consent steps.',
      },
      {
        q: 'Do avatar videos need a label?',
        a: 'Yes, on major platforms, when the person looks real.',
      },
    ],
    related: ['ai-ugc-video-generators', 'ai-video-generators', 'tiktok-video-generators'],
  },

  {
    slug: 'ai-clipping-tools',
    title: 'The best AI clipping tools',
    metaTitle: 'Best AI Clipping Tools for Shorts, Ranked',
    metaDescription:
      'The best AI clipping tools for turning podcasts, streams and webinars into vertical shorts, ranked on moment picking, reframing, captions and direct posting.',
    lede: 'Clipping tools find the best moments in a long video and cut them into captioned vertical shorts.',
    category: 'AI clipping tools',
    criteria: [
      'How well it picks the strongest moments',
      'Reframing to 9:16 and captions',
      'Brand templates',
      'Publishing without a download',
    ],
    items: [
      {
        name: 'OpusClip',
        bestFor: 'Long videos cut into captioned vertical clips, with one-click publishing',
        limitation: 'Needs footage. It does not make videos from a prompt.',
        url: 'https://www.opus.pro',
      },
      {
        name: 'Crayo',
        bestFor: 'Fast auto clips for clipping and streamer channels',
        limitation: 'Not built for brands or teams.',
        url: 'https://crayo.ai',
      },
      {
        name: 'Looptake',
        bestFor: 'Clips from a long video next to videos made from a prompt, in one calendar.',
        limitation: 'Clipping is one input of five. OpusClip goes deeper on clipping alone.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'Pictory',
        bestFor: 'Highlights from webinars and recordings with stock B-roll',
        limitation: 'Less tuned for viral hooks.',
        url: 'https://pictory.ai',
      },
    ],
    faq: [
      {
        q: 'How many clips can one podcast make?',
        a: 'It depends on the content. A strong hour often gives several clips with a clear hook.',
      },
      {
        q: 'Can Looptake clip long videos?',
        a: 'Yes. See [clip long videos](/clip-long-videos).',
      },
      {
        q: 'Do clips need captions?',
        a: 'Yes. Many people watch with sound off, and word-timed captions keep them watching.',
      },
    ],
    related: ['ai-video-generators', 'tiktok-video-generators', 'short-form-video-tools-for-agencies'],
  },

  {
    slug: 'short-form-video-tools-for-agencies',
    title: 'The best short-form video tools for agencies',
    metaTitle: 'Best Short-Form Video Tools for Agencies',
    metaDescription:
      'The best short-form video tools for agencies, ranked on client workspaces, brand kits, approvals, white label and the volume of TikToks, Reels and Shorts they ship.',
    lede: 'Agencies need more than a video maker: separate clients, brand kits, approvals and reports that carry their own name.',
    category: 'short-form video tools for agencies',
    criteria: [
      'Client workspaces and brand kits',
      'Approvals clients can use without an account',
      'White-label review pages and reports',
      'Volume and automation across clients',
    ],
    items: [
      {
        name: 'Looptake',
        bestFor: 'Client workspaces, approvals, white label and auto-posting in one tool',
        limitation: 'Posting needs a ViceVox subscription on top of the plan.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'OpusClip',
        bestFor: 'Clipping client podcasts and webinars with brand templates',
        limitation: 'Needs client footage to start.',
        url: 'https://www.opus.pro',
      },
      {
        name: 'Creatify',
        bestFor: 'Paid ad variants for ecommerce clients',
        limitation: 'Ad-focused, less for organic calendars.',
        url: 'https://creatify.ai',
      },
      {
        name: 'HeyGen',
        bestFor: 'Avatar and translated video for global clients',
        limitation: 'No native short-form auto-posting.',
        url: 'https://www.heygen.com',
      },
      {
        name: 'CapCut',
        bestFor: 'Hand editing client footage at low cost',
        limitation: 'Manual work per video. No client approvals.',
        url: 'https://www.capcut.com',
      },
    ],
    faq: [
      {
        q: 'What do agencies need in a video tool?',
        a: 'Separate client workspaces, brand kits, approvals, white-label reports and enough volume. See [Looptake for agencies](/for/agencies).',
      },
      {
        q: 'Can clients approve without an account?',
        a: 'In Looptake, yes. Clients review on a link and approve, reject or comment.',
      },
      {
        q: 'Is white label on every account?',
        a: 'In Looptake, every team has it: review pages and reports carry your agency’s name, logo and colours. See [Looptake for agencies](/for/agencies).',
      },
    ],
    related: ['tiktok-automation-tools', 'ai-ugc-video-generators', 'ai-clipping-tools'],
  },

  {
    slug: 'tiktok-automation-tools',
    title: 'The best TikTok automation tools',
    metaTitle: 'Best TikTok Automation Tools, Ranked',
    metaDescription:
      'The best TikTok automation and auto-posting tools, ranked on whether they make the video too, posting without a phone, review steps and analytics.',
    lede: 'Some tools only schedule what you made. Others make the video and post it. This list covers both.',
    category: 'TikTok automation tools',
    criteria: [
      'Whether it makes the video or only schedules it',
      'Posting without a phone or a download',
      'Review or approval before posting',
      'Analytics that feed the next batch',
    ],
    items: [
      {
        name: 'Looptake',
        bestFor: 'Making the videos and posting them on a schedule, with an approval before each batch.',
        limitation: 'Publishes through ViceVox, so each account is connected there first.',
        url: LOOPTAKE_URL,
      },
      {
        name: 'Revid',
        bestFor: 'Automations that create and publish faceless shorts',
        limitation: 'Fewer client and approval tools.',
        url: 'https://www.revid.ai',
      },
      {
        name: 'AutoShorts',
        bestFor: 'One faceless channel on autopilot',
        limitation: 'Less control over single videos.',
        url: 'https://autoshorts.ai',
      },
      {
        name: 'Buffer',
        bestFor: 'Scheduling across many networks',
        limitation: 'A scheduler. You still make the video.',
        url: 'https://buffer.com',
      },
    ],
    faq: [
      {
        q: 'Is auto-posting to TikTok allowed?',
        a: 'Yes. Looptake posts to TikTok through ViceVox. See [auto-post to TikTok](/auto-post-to-tiktok).',
      },
      {
        q: 'Can I review posts first?',
        a: 'In Looptake, yes. Posts can wait for approval, or stay as drafts in Looptake until you publish them.',
      },
      {
        q: 'How do automations work?',
        a: 'Set a topic and a cadence. The tool makes and posts videos on that schedule. See [automations](/tiktok-automation).',
      },
    ],
    related: ['faceless-video-generators', 'short-form-video-tools-for-agencies', 'tiktok-video-generators'],
  },
];
