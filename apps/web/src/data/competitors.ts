/**
 * The studios Looptake is compared with. Each renders /compare/looptake-vs-{slug} and, except
 * Higgsfield (whose page is /higgsfield-alternative), /alternatives/{slug}-alternatives.
 *
 * Facts about them come only from the market research of 2026-12-13: their own pricing pages where
 * `source` is "official", else a 2026 review, linked. Nothing here is a guess; a fact we do not
 * have is left out.
 */
import { HIGGSFIELD_CHECKED, HIGGSFIELD_PLANS, HIGGSFIELD_SOURCES } from './higgsfield';
import type { FaqEntry } from '../lib/schema';
import type { PageSeed } from './types';

export interface Competitor {
  readonly slug: string;
  readonly name: string;
  readonly url: string;
  /** Where the facts come from, and when they were read. */
  readonly source: string;
  readonly official: boolean;
  readonly checked: string;
  /** Their prices, as they publish them. */
  readonly prices: string;
  readonly unlimited: string;
  /** What they do best. */
  readonly strength: string;
  readonly features: string;
  /** Whether its code is public and people can run it themselves. */
  readonly openSource: string;
  readonly bestFor: string;
  readonly pickThemWhen: string;
  readonly pickUsWhen: string;
  readonly faq: readonly FaqEntry[];
  /** Why people look for something else, from the facts above. Not on Higgsfield, which has its own page. */
  readonly leave: readonly string[];
  /** The short list on its alternatives page: a need, and the studio that fits it. Looptake comes first on every list. */
  readonly picks: readonly Pick[];
  readonly compare: PageSeed;
  /** `null` when the alternatives page lives elsewhere (Higgsfield). */
  readonly alternatives: PageSeed | null;
}

export interface Pick {
  /** The slug of another competitor. */
  readonly slug: string;
  /** Finishes "Pick it for ...". */
  readonly need: string;
}

const CHECKED = '2026-12-13';

const HOSTED_ONLY = 'No. It runs on the company’s servers only.';

type Input = Omit<Competitor, 'compare' | 'alternatives' | 'checked' | 'openSource' | 'leave' | 'picks'> & {
  readonly checked?: string;
  readonly openSource?: string;
  readonly leave?: readonly string[];
  readonly picks?: readonly Pick[];
  readonly compareMeta: { readonly metaTitle: string; readonly metaDescription: string };
  readonly alternativesMeta: { readonly metaTitle: string; readonly metaDescription: string; readonly lede: string } | null;
};

function entry({ compareMeta, alternativesMeta, ...c }: Input): Competitor {
  return {
    ...c,
    checked: c.checked ?? CHECKED,
    openSource: c.openSource ?? HOSTED_ONLY,
    leave: c.leave ?? [],
    picks: c.picks ?? [],
    compare: {
      slug: `looptake-vs-${c.slug}`,
      title: `Looptake vs ${c.name}`,
      lede: `${c.name} is strong at one thing: ${c.strength.charAt(0).toLowerCase()}${c.strength.slice(1)} Looptake is an open-source AI video studio that makes the whole video: many shots, one cast, and the credits of each job before it runs.`,
      ...compareMeta,
    },
    alternatives: alternativesMeta && {
      slug: `${c.slug}-alternatives`,
      title: `${c.name} alternatives`,
      ...alternativesMeta,
    },
  };
}

export const COMPETITORS: readonly Competitor[] = [
  entry({
    slug: 'higgsfield',
    name: 'Higgsfield',
    url: 'https://higgsfield.ai',
    source: HIGGSFIELD_SOURCES.pricing,
    official: true,
    checked: HIGGSFIELD_CHECKED,
    prices: `Starter $${HIGGSFIELD_PLANS.starter.monthly}. Plus $${HIGGSFIELD_PLANS.plus.monthly} ($${HIGGSFIELD_PLANS.plus.yearly} yearly). Ultra $${HIGGSFIELD_PLANS.ultra.monthly} ($${HIGGSFIELD_PLANS.ultra.yearly} yearly) for 3,000 credits. Team $${HIGGSFIELD_PLANS.team.monthly} a seat.`,
    unlimited: 'Selected models for set periods, on the website only, in the standard queue. MCP and CLI always use credits.',
    strength: 'Packaged studios and one-click apps over many third-party models and its own.',
    features: 'Cinema Studio, Marketing Studio, Elements, one-click apps, hosted MCP, CLI and a developer API.',
    bestFor: 'Creators who want one-click apps and trend effects.',
    pickThemWhen: 'You want their one-click apps and effects, and credits that reset each month suit how you work.',
    pickUsWhen: 'You make videos with more than one shot, with one cast, and you want the same credits in the app, the API and MCP.',
    faq: [
      {
        q: 'Do Higgsfield credits expire?',
        a: 'Subscription credits reset each cycle with no rollover on individual plans, and credit packs expire after 90 days, per Higgsfield’s help center.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Higgsfield: Pricing and Features | Looptake',
      metaDescription:
        'Looptake vs Higgsfield, from their own pricing page: plans, credits, unlimited rules and MCP. Looptake prices every job from one credit table.',
    },
    alternativesMeta: null,
  }),
  entry({
    slug: 'krea',
    name: 'Krea',
    url: 'https://www.krea.ai',
    source: 'https://www.krea.ai/pricing',
    official: true,
    prices: 'Free 100 units a day. Basic $9 ($5.25 yearly). Pro $35 ($21). Max $70 to $165. Business $50 to $2,000, up to 50 seats.',
    unlimited: 'Relaxed mode on its own image models. A 7-day image promo. Unlimited style training on Max.',
    strength: 'Real-time generation, and Krea Nodes with an App Builder that turns a graph into an app.',
    features: 'Agent, nodes, app builder, style training, upscaler, team spend limits and an API.',
    bestFor: 'Designers who iterate on images in real time and build node graphs.',
    pickThemWhen: 'You work on single images in real time, or you build node graphs and apps.',
    pickUsWhen: 'You make multi-shot videos with a fixed cast, on every top model.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Krea: AI Video Studio Compared | Looptake',
      metaDescription:
        'Looptake vs Krea: prices from Krea’s pricing page, relaxed and unlimited rules, and what each does best. Looptake is open source, with a hosted version.',
    },
    leave: [
      'Krea is made for single images in real time and for node graphs. The relaxed mode covers its own image models only, so a video uses the units you pay for.',
      'Free accounts get 100 units a day. Paid plans start at $9 a month, and the Max plans run from $70 to $165.',
    ],
    picks: [
      { slug: 'magnific', need: 'a stock library and an upscaler next to your images' },
      { slug: 'runway', need: 'editing footage that you already have' },
      { slug: 'higgsfield', need: 'one-click apps and trend effects' },
      { slug: 'ltx-studio', need: 'a storyboard before the video' },
    ],
    alternativesMeta: {
      metaTitle: 'Krea Alternatives for AI Video, With Prices | Looptake',
      metaDescription:
        'Krea alternatives for people who make video: Looptake for many shots with one cast, Magnific for upscaling, Runway for editing. Prices from each pricing page.',
      lede: 'Krea is quick for single images. For a video with a script, a cast and a cut, these five studios fit better, each with its published price.',
    },
  }),
  entry({
    slug: 'runway',
    name: 'Runway',
    url: 'https://runway.com',
    source: 'https://runway.com/pricing',
    official: true,
    prices: 'Free 125 credits once. Standard $15. Pro $35. Max $95 for 9,500 credits with a 1-month rollover.',
    unlimited: 'The Unlimited plan closed to new users on 2026-06-01. "Unlimited Mode" remains for some models on Pro and Max.',
    strength: 'Its own models, video-to-video editing and Workflows that publish a model chain as an endpoint.',
    features: 'Agent, App Studio, Runway Ads, Brand Kits, voice clone, MCP and ProRes or HDR export.',
    bestFor: 'Editors who want Runway’s own models and video-to-video editing.',
    pickThemWhen: 'You need Runway’s own video editing models and pro export formats.',
    pickUsWhen: 'You want every top model in one studio and productions with series memory.',
    faq: [
      {
        q: 'Does Runway still have an unlimited plan?',
        a: 'Runway closed its Unlimited plan to new users on 2026-06-01 and moves existing users to Max from 2026-12-01, per its help center.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Runway: Plans, Models, Unlimited | Looptake',
      metaDescription:
        'Looptake vs Runway: prices and unlimited rules from Runway’s pricing page, own models against every top model in one studio. Looptake is open source and self-hosted.',
    },
    leave: [
      'Runway closed its Unlimited plan to new users on 2026-06-01. Unlimited Mode remains for some models on Pro and Max, and the 125 free credits come once, not each month.',
      'It is centred on its own models. People who want to pick another model for each shot, or keep a cast across episodes, look elsewhere.',
    ],
    picks: [
      { slug: 'kling', need: 'native audio and a multi-shot storyboard from the maker of the model' },
      { slug: 'ltx-studio', need: 'a script and a storyboard before the video' },
      { slug: 'openart', need: 'a chat agent that makes the whole film' },
      { slug: 'pika', need: 'quick effects from a phone' },
    ],
    alternativesMeta: {
      metaTitle: 'Runway Alternatives, With Prices and Limits | Looptake',
      metaDescription:
        'Runway alternatives after the end of its Unlimited plan: Looptake for productions with one cast, Kling AI, LTX Studio, OpenArt and Pika, with published prices.',
      lede: 'Runway no longer sells its Unlimited plan to new users. These five studios cover what people used it for, each with its published price.',
    },
  }),
  entry({
    slug: 'openart',
    name: 'OpenArt',
    url: 'https://openart.ai',
    source: 'https://openart.ai/pricing',
    official: true,
    prices: 'Starter $14. Plus $34. Pro $56. Wonder $240.',
    unlimited: 'No unlimited plan.',
    strength: 'Director, a chat agent from June 2026 that makes multi-scene films up to 5 minutes with consistent characters, voice and music.',
    features: 'Consistent characters (13 to 353 per tier), 8 to 32 parallel jobs, music video from a song, UGC ad and micro-drama starters and MCP.',
    bestFor: 'Creators who want a chat agent to make a short film for them.',
    pickThemWhen: 'You want a chat agent to make the whole film and you are happy with credits.',
    pickUsWhen: 'You want to direct each shot yourself and keep a series going.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs OpenArt: Multi-Scene AI Video | Looptake',
      metaDescription:
        'Looptake vs OpenArt: both make multi-scene video. Prices from OpenArt’s pricing page, and how each keeps characters. Looptake is open source, with a hosted version.',
    },
    leave: [
      'OpenArt’s Director is a chat agent: you describe a film and it makes up to 5 minutes. That is fast, but you direct through a conversation and not shot by shot.',
      'It has no unlimited plan. Prices go from $14 to $240 a month, and the number of consistent characters depends on the plan.',
    ],
    picks: [
      { slug: 'ltx-studio', need: 'a storyboard that your team edits together' },
      { slug: 'invideo', need: 'an agent with a real timeline' },
      { slug: 'hedra', need: 'one talking avatar for minutes at a time' },
      { slug: 'kling', need: 'first-party video with native audio' },
    ],
    alternativesMeta: {
      metaTitle: 'OpenArt Alternatives for Multi-Scene Video | Looptake',
      metaDescription:
        'OpenArt alternatives for films with more than one scene: Looptake to direct each shot, LTX Studio for storyboards, invideo AI for a timeline. With prices.',
      lede: 'OpenArt makes a film from a chat. If you want to set each shot yourself, or edit on a timeline, start with these five.',
    },
  }),
  entry({
    slug: 'magnific',
    name: 'Magnific (formerly Freepik)',
    url: 'https://www.magnific.com',
    source: 'https://www.magnific.com/pricing',
    official: true,
    prices: 'Premium €15 (€10.50 yearly). Plus €34 (€25.50). Pro €83 (€62.25). One yearly credit pool.',
    unlimited: 'Relax mode with fair use on 30 or more models. Some premium models moved to credits.',
    strength: 'A stock library, the Magnific upscaler and many models in one place. Freepik became Magnific on 2026-04-28.',
    features: 'Spaces (a shared canvas), MCP, a ComfyUI integration, an API on every plan and teams.',
    bestFor: 'Designers who want stock, upscaling and generation in one subscription.',
    pickThemWhen: 'You need the stock library and the upscaler with your generations.',
    pickUsWhen: 'You make multi-shot video with a fixed cast.',
    faq: [
      {
        q: 'Is Magnific the same as Freepik?',
        a: 'Yes. The Freepik AI suite was renamed Magnific on 2026-04-28.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Magnific (Freepik) for AI Video | Looptake',
      metaDescription:
        'Looptake vs Magnific, formerly Freepik: prices and Relax mode from Magnific’s pricing page, and what each does best. Looptake is open source, with a hosted version.',
    },
    leave: [
      'Magnific, the former Freepik suite, is priced in euros with one yearly credit pool. Some premium models moved from Relax mode to credits.',
      'Its center is stock, single images and upscaling. A video with a cast and a story needs another kind of tool.',
    ],
    picks: [
      { slug: 'krea', need: 'real-time images and node graphs' },
      { slug: 'higgsfield', need: 'one-click apps and trend effects' },
      { slug: 'runway', need: 'editing footage that you already have' },
      { slug: 'pika', need: 'quick effects from a phone' },
    ],
    alternativesMeta: {
      metaTitle: 'Magnific (Freepik) Alternatives for Video | Looptake',
      metaDescription:
        'Alternatives to Magnific, formerly Freepik, for video work: Looptake for many shots with one cast, Krea for real-time images, Runway for editing. With prices.',
      lede: 'Freepik became Magnific in April 2026, and some models moved to credits. These five studios do the video side, each with its published price.',
    },
  }),
  entry({
    slug: 'kling',
    name: 'Kling AI',
    url: 'https://klingai.com',
    source: 'https://voyager.so/blog/kling-ai-pricing',
    official: false,
    prices: 'Free 66 a day. Standard $10. Pro $37. Premier $81 to $377. Ultra+ $545 to $619 since 2026-10-20.',
    unlimited: 'No unlimited plan.',
    strength: 'The cheapest top-quality first-party video with native audio.',
    features: 'Multi-shot storyboard (2 to 6 shots), element and face references, voice binding, motion control, lip-sync, avatars and an API.',
    bestFor: 'Creators who want one maker’s video model at first-party prices.',
    pickThemWhen: 'You only want its own model and its multi-shot storyboard.',
    pickUsWhen: 'You want many models in one production and a cast that carries across episodes.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Kling AI: Studio or Single Model | Looptake',
      metaDescription:
        'Looptake vs Kling AI: Kling’s plans from a 2026 review, its multi-shot storyboard, and a studio that runs many models with one cast. Looptake is open source.',
    },
    leave: [
      'Kling AI runs one maker’s models. Its storyboard holds 2 to 6 shots, so a longer story is split over several runs.',
      'Plans run from $10 to more than $600 a month, with no unlimited plan.',
    ],
    picks: [
      { slug: 'runway', need: 'editing footage that you already have' },
      { slug: 'openart', need: 'a chat agent that makes the whole film' },
      { slug: 'pika', need: 'quick effects from a phone' },
      { slug: 'higgsfield', need: 'one-click apps on many models' },
    ],
    alternativesMeta: {
      metaTitle: 'Kling AI Alternatives for Longer Videos | Looptake',
      metaDescription:
        'Kling AI alternatives when one model is not enough: Looptake runs many models in one production, plus Runway, OpenArt, Pika and Higgsfield, with their prices.',
      lede: 'Kling AI is one maker’s video model with a short storyboard. These five give you other models, longer stories or other ways to edit.',
    },
  }),
  entry({
    slug: 'ltx-studio',
    name: 'LTX Studio',
    url: 'https://ltx.io',
    source: 'https://omidsaffari.com/blog/ltx-studio-pricing',
    official: false,
    prices: 'Free 800 once. Lite $15. Standard $35. Pro $125.',
    unlimited: 'No unlimited plan.',
    openSource: 'The studio is hosted only. The company also has LTX Desktop, a separate open-source app for single clips.',
    strength: 'Script to storyboard to video on its own open model.',
    features: 'Storyboard, consistent characters and collaborators.',
    bestFor: 'Teams who want script-to-storyboard on LTX’s own model.',
    pickThemWhen: 'You want LTX’s storyboard flow on its own model.',
    pickUsWhen: 'You want every top model in the same storyboard.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs LTX Studio: Storyboard to Video | Looptake',
      metaDescription:
        'Looptake vs LTX Studio: both go from script to storyboard to video. Prices from a 2026 review, and the models each one runs. Looptake is open source and self-hosted.',
    },
    leave: [
      'LTX Studio goes from script to storyboard to video, on its own model. People leave when they want another model for a shot.',
      'The free plan is 800 credits, once. Paid plans are $15, $35 and $125 a month.',
    ],
    picks: [
      { slug: 'openart', need: 'a chat agent that makes the whole film' },
      { slug: 'invideo', need: 'a team that edits on a timeline' },
      { slug: 'runway', need: 'editing footage that you already have' },
      { slug: 'kling', need: 'first-party video with native audio' },
    ],
    alternativesMeta: {
      metaTitle: 'LTX Studio Alternatives With More Models | Looptake',
      metaDescription:
        'LTX Studio alternatives for script-to-storyboard work: Looptake runs the storyboard on many models, plus OpenArt, invideo AI, Runway and Kling AI, with prices.',
      lede: 'LTX Studio plans well and shoots on one model. These five let you change the model, the agent or the way you edit.',
    },
  }),
  entry({
    slug: 'pika',
    name: 'Pika',
    url: 'https://pika.art',
    source: 'https://pika.art/pricing',
    official: true,
    prices: 'Free with 0 credits. Starter $10. Creator $35. Fancy from $95.',
    unlimited: 'No unlimited plan.',
    strength: 'Consumer and social video, with a TikTok-style iOS app.',
    features: 'Effects and swaps, and MCP.',
    bestFor: 'People who want quick effects on a phone.',
    pickThemWhen: 'You want quick effects and swaps from a phone app.',
    pickUsWhen: 'You make series, ads or stories with more than one shot, on every top model.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Pika: Effects or Full Productions | Looptake',
      metaDescription:
        'Looptake vs Pika: prices from Pika’s pricing page, effects and swaps against multi-shot productions, and a studio that makes the whole video.',
    },
    leave: [
      'Pika is made for quick effects and swaps on a phone. Its free plan has 0 credits, so each clip needs a paid plan from $10 a month.',
      'A story with several shots and the same people is outside what it is built for.',
    ],
    picks: [
      { slug: 'higgsfield', need: 'one-click apps and trend effects' },
      { slug: 'kling', need: 'first-party video with native audio' },
      { slug: 'krea', need: 'real-time images' },
      { slug: 'runway', need: 'editing footage that you already have' },
    ],
    alternativesMeta: {
      metaTitle: 'Pika Alternatives for Effects and Full Videos | Looptake',
      metaDescription:
        'Pika alternatives for effects and for longer videos: Looptake has 46 effects and whole productions, plus Higgsfield, Kling AI, Krea and Runway, with prices.',
      lede: 'Pika’s free plan has no credits. These five make effects, clips or whole videos, each with its published price.',
    },
  }),
  entry({
    slug: 'hedra',
    name: 'Hedra',
    url: 'https://www.hedra.com',
    source: 'https://agent-finder.co/reviews/hedra',
    official: false,
    prices: 'Basic $20. Pro $50. Teams $75. Ultra $100 since September 2026.',
    unlimited: 'No unlimited plan.',
    strength: 'Talking avatars, and a Studio that is now an agent.',
    features: 'Talking avatars up to 10 minutes, an agent and MCP. Its pricing page also sells GPU compute.',
    bestFor: 'Talking-head and avatar videos.',
    pickThemWhen: 'Your video is one talking avatar for minutes at a time.',
    pickUsWhen: 'Your video has scenes, a cast and camera moves.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Hedra: Avatars or Productions | Looptake',
      metaDescription:
        'Looptake vs Hedra: prices from a 2026 review, and talking avatars against multi-shot productions with one cast on every top model. Looptake is open source.',
    },
    leave: [
      'Hedra makes talking avatars of up to 10 minutes. A video with several people, places and camera moves needs more than an avatar.',
      'Plans start at $20 a month, and there is no unlimited plan.',
    ],
    picks: [
      { slug: 'invideo', need: 'avatars with stock footage on a timeline' },
      { slug: 'openart', need: 'a chat agent that makes the whole film' },
      { slug: 'higgsfield', need: 'one-click apps and trend effects' },
      { slug: 'kling', need: 'lip-sync and avatars from the maker of the model' },
    ],
    alternativesMeta: {
      metaTitle: 'Hedra Alternatives for Avatars and Scenes | Looptake',
      metaDescription:
        'Hedra alternatives for talking avatars and full scenes: Looptake puts a presenter in a video with other shots, plus invideo AI, OpenArt and Kling AI. With prices.',
      lede: 'Hedra is good at one person who talks to the camera. These five add scenes, a cast or a timeline around that person.',
    },
  }),
  entry({
    slug: 'invideo',
    name: 'invideo AI',
    url: 'https://invideo.io',
    source: 'https://invideo.io/pricing',
    official: true,
    prices: 'Per seat: Basic $9. Pro $30. Ultra $72. Up to 5, 10 or 20 seats.',
    unlimited: 'No unlimited plan, apart from one 30-day image promo.',
    strength: 'An agent with a real timeline editor and editing by several people at once.',
    features: 'Timeline, UGC ads, avatars, stock, MCP and a CLI.',
    bestFor: 'Teams who edit stock-heavy videos together on a timeline.',
    pickThemWhen: 'You edit stock-heavy videos as a team on a timeline.',
    pickUsWhen: 'You generate every shot with top models and keep a cast across episodes.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs invideo AI: Agent Video Compared | Looptake',
      metaDescription:
        'Looptake vs invideo AI: per-seat prices from invideo’s pricing page, its timeline agent, and a studio that generates every shot. Looptake is open source.',
    },
    leave: [
      'invideo AI is priced per seat, with up to 5, 10 or 20 seats by plan. A small team pays for each editor.',
      'It leans on stock footage and a timeline. People who want each shot generated, with the same characters, look for a studio.',
    ],
    picks: [
      { slug: 'openart', need: 'a chat agent that makes the whole film' },
      { slug: 'ltx-studio', need: 'a storyboard before the video' },
      { slug: 'hedra', need: 'one talking avatar for minutes at a time' },
      { slug: 'runway', need: 'editing footage with its own models' },
    ],
    alternativesMeta: {
      metaTitle: 'invideo AI Alternatives for Generated Video | Looptake',
      metaDescription:
        'invideo AI alternatives for generated video: Looptake makes each shot with one cast, plus OpenArt, LTX Studio, Hedra and Runway, with their published prices.',
      lede: 'invideo AI edits stock footage well, at a price per seat. These five generate the shots instead.',
    },
  }),
];

export const COMPARE_PAGES = COMPETITORS;
export const ALTERNATIVES_PAGES = COMPETITORS.filter((c) => c.alternatives);

export function competitorBySlug(slug: string): Competitor {
  const found = COMPETITORS.find((c) => c.slug === slug);
  if (!found) throw new Error(`competitors.ts: no competitor "${slug}"`);
  return found;
}
