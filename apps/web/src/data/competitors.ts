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
  readonly bestFor: string;
  readonly pickThemWhen: string;
  readonly pickUsWhen: string;
  readonly faq: readonly FaqEntry[];
  readonly compare: PageSeed;
  /** `null` when the alternatives page lives elsewhere (Higgsfield). */
  readonly alternatives: PageSeed | null;
}

const CHECKED = '2026-12-13';

type Input = Omit<Competitor, 'compare' | 'alternatives' | 'checked'> & {
  readonly checked?: string;
  readonly compareMeta: { readonly metaTitle: string; readonly metaDescription: string };
  readonly alternativesMeta: { readonly metaTitle: string; readonly metaDescription: string } | null;
};

function entry({ compareMeta, alternativesMeta, ...c }: Input): Competitor {
  return {
    ...c,
    checked: c.checked ?? CHECKED,
    compare: {
      slug: `looptake-vs-${c.slug}`,
      title: `Looptake vs ${c.name}`,
      lede: `${c.name} is strong at one thing: ${c.strength.charAt(0).toLowerCase()}${c.strength.slice(1)} Looptake is the open-source studio for video with more than one shot, with no credits.`,
      ...compareMeta,
    },
    alternatives: alternativesMeta && {
      slug: `${c.slug}-alternatives`,
      title: `${c.name} alternatives`,
      lede: `Leaving ${c.name}? Here are the studios worth a look, with their prices as they publish them and what each one does best.`,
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
    features: 'Cinema Studio, Marketing Studio, Elements, 94 apps, hosted MCP, CLI and a developer API.',
    bestFor: 'Creators who want one-click apps and trend effects.',
    pickThemWhen: 'You want their one-click apps and effects, and credits that reset each month suit how you work.',
    pickUsWhen: 'You make videos with more than one shot, you want no credits, or you want to run the studio on your own server.',
    faq: [
      {
        q: 'Do Higgsfield credits expire?',
        a: 'Subscription credits reset each cycle with no rollover on individual plans, and credit packs expire after 90 days, per Higgsfield’s help center.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Higgsfield: Pricing and Features | Looptake',
      metaDescription:
        'Looptake vs Higgsfield, from their own pricing page: plans, credits, unlimited rules, MCP and self-hosting. Looptake has no credits and is open source.',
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
    unlimited: 'Relaxed mode on its own image models. A 7-day Nano Banana 3 promo. Unlimited LoRA training on Max.',
    strength: 'Real-time generation, and Krea Nodes with an App Builder that turns a graph into an app.',
    features: 'Agent, nodes, app builder, LoRA training, upscaler, team spend limits and an API.',
    bestFor: 'Designers who iterate on images in real time and build node graphs.',
    pickThemWhen: 'You work on single images in real time, or you build node graphs and apps.',
    pickUsWhen: 'You make multi-shot videos with a fixed cast, or you want no credits and a self-hosted option.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Krea: AI Video Studio Compared | Looptake',
      metaDescription:
        'Looptake vs Krea: prices from Krea’s pricing page, relaxed and unlimited rules, and what each does best. Looptake is open source with no credits.',
    },
    alternativesMeta: {
      metaTitle: 'Krea Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'The best Krea alternatives for AI video and images: prices as each studio publishes them, unlimited rules and strengths, plus open-source Looptake.',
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
    strength: 'Its own models (Gen-4.5, Aleph 2.0 video editing, Act-Two) and Workflows that publish a model chain as an endpoint.',
    features: 'Agent, App Studio, Runway Ads, Brand Kits, voice clone, MCP and ProRes or HDR export.',
    bestFor: 'Editors who want Runway’s own models and video-to-video editing.',
    pickThemWhen: 'You need Aleph video editing or Runway’s own models, and pro export formats.',
    pickUsWhen: 'You want every top model in one studio, productions with series memory, no credits, or your own server.',
    faq: [
      {
        q: 'Does Runway still have an unlimited plan?',
        a: 'Runway closed its Unlimited plan to new users on 2026-06-01 and moves existing users to Max from 2026-12-01, per its help center.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Runway: Plans, Models, Unlimited | Looptake',
      metaDescription:
        'Looptake vs Runway: prices and unlimited rules from Runway’s pricing page, own models against every model, and why Looptake has no credits.',
    },
    alternativesMeta: {
      metaTitle: 'Runway Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'Runway alternatives compared: prices as each studio publishes them, unlimited rules and strengths, now that Runway’s Unlimited plan is closed.',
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
    pickUsWhen: 'You want to direct each shot yourself, keep a series going, pay no credits, or self-host.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs OpenArt: Multi-Scene AI Video | Looptake',
      metaDescription:
        'Looptake vs OpenArt: both make multi-scene video. Prices from OpenArt’s pricing page, how each keeps characters, and why Looptake has no credits.',
    },
    alternativesMeta: {
      metaTitle: 'OpenArt Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'OpenArt alternatives for multi-scene AI video: prices as each studio publishes them, unlimited rules and strengths, plus open-source Looptake.',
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
    pickUsWhen: 'You make multi-shot video with a fixed cast, and you want no credits or your own server.',
    faq: [
      {
        q: 'Is Magnific the same as Freepik?',
        a: 'Yes. The Freepik AI suite was renamed Magnific on 2026-04-28.',
      },
    ],
    compareMeta: {
      metaTitle: 'Looptake vs Magnific (Freepik) for AI Video | Looptake',
      metaDescription:
        'Looptake vs Magnific, formerly Freepik: prices and Relax mode from Magnific’s pricing page, and what each does best. Looptake is open source.',
    },
    alternativesMeta: {
      metaTitle: 'Magnific and Freepik Alternatives in 2026 | Looptake',
      metaDescription:
        'Alternatives to Magnific, formerly Freepik, for AI video: prices as each studio publishes them, unlimited rules and strengths, plus Looptake.',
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
    bestFor: 'Creators who want Kling’s own model at first-party prices.',
    pickThemWhen: 'You only want Kling’s model and its multi-shot storyboard.',
    pickUsWhen: 'You want many models in one production, a cast that carries across episodes, or a self-hosted studio.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Kling AI: Studio or Single Model | Looptake',
      metaDescription:
        'Looptake vs Kling AI: Kling’s plans from a 2026 review, its multi-shot storyboard, and a studio that runs many models with one cast and no credits.',
    },
    alternativesMeta: {
      metaTitle: 'Kling AI Alternatives for Video in 2026 | Looptake',
      metaDescription:
        'Kling AI alternatives: studios and model apps with their published prices, unlimited rules and strengths, plus open-source Looptake with no credits.',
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
    strength: 'Script to storyboard to video on its own open model, LTX-2.',
    features: 'Storyboard, consistent characters and collaborators.',
    bestFor: 'Teams who want script-to-storyboard on LTX’s own model.',
    pickThemWhen: 'You want LTX’s storyboard flow on its own model.',
    pickUsWhen: 'You want every top model in the same storyboard, no credits, or the whole studio on your own server.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs LTX Studio: Storyboard to Video | Looptake',
      metaDescription:
        'Looptake vs LTX Studio: both go from script to storyboard to video. Prices from a 2026 review, models, and why Looptake is open source with no credits.',
    },
    alternativesMeta: {
      metaTitle: 'LTX Studio Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'LTX Studio alternatives for storyboard-to-video work: prices as each studio publishes them, unlimited rules and strengths, plus Looptake.',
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
    pickUsWhen: 'You make series, ads or stories with more than one shot, on every top model, with no credits.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Pika: Effects or Full Productions | Looptake',
      metaDescription:
        'Looptake vs Pika: prices from Pika’s pricing page, effects and swaps against multi-shot productions, and a studio with no credits you can self-host.',
    },
    alternativesMeta: {
      metaTitle: 'Pika Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'Pika alternatives for AI video and effects: prices as each studio publishes them, unlimited rules and strengths, plus open-source Looptake.',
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
    strength: 'Character-3 talking avatars, and a Studio that is now an agent.',
    features: 'Talking avatars up to 10 minutes, an agent and MCP. Its pricing page also sells GPU compute.',
    bestFor: 'Talking-head and avatar videos.',
    pickThemWhen: 'Your video is one talking avatar for minutes at a time.',
    pickUsWhen: 'Your video has scenes, a cast and camera moves, and you want no credits or your own server.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs Hedra: Avatars or Productions | Looptake',
      metaDescription:
        'Looptake vs Hedra: prices from a 2026 review, Character-3 talking avatars against multi-shot productions, and a studio with no credits.',
    },
    alternativesMeta: {
      metaTitle: 'Hedra Alternatives for AI Video in 2026 | Looptake',
      metaDescription:
        'Hedra alternatives for AI avatars and video: prices as each studio publishes them, unlimited rules and strengths, plus open-source Looptake.',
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
    pickUsWhen: 'You generate every shot with top models, keep a cast across episodes, and want no credits or your own server.',
    faq: [],
    compareMeta: {
      metaTitle: 'Looptake vs invideo AI: Agent Video Compared | Looptake',
      metaDescription:
        'Looptake vs invideo AI: per-seat prices from invideo’s pricing page, its timeline agent, and a studio that generates every shot with no credits.',
    },
    alternativesMeta: {
      metaTitle: 'invideo AI Alternatives in 2026 | Looptake',
      metaDescription:
        'invideo AI alternatives for agent-made video: prices as each studio publishes them, unlimited rules and strengths, plus open-source Looptake.',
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
