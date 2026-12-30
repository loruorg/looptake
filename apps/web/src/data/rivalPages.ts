/**
 * The compare and alternatives pages, built from `competitors.ts` and the same Looptake facts on
 * every page, so a claim changes in one place.
 */
import { ALTERNATIVES_PAGES, COMPETITORS, competitorBySlug, type Competitor } from './competitors';
import { clipsOf } from './showcase';
import { examplesOf, type FamilyLink, type FamilyPage } from './family';
import { cloudPlan } from './cloudPlans';

const starter = cloudPlan('starter');

/** Looptake's side of every comparison table, row by row. */
export const LOOPTAKE_ROW = {
  openSource: 'Yes, under AGPL-3.0. Run it on your own server with Docker, with no limits, or use the hosted version.',
  prices: `A free plan. Paid plans from $${starter.monthly} a month, or $${starter.yearly} billed yearly, with monthly credits.`,
  unlimited: 'None. Every job takes credits from one table, in the app, the API and MCP alike.',
  strength: 'Video with more than one shot: series, ads, stories and music videos, with one cast.',
  features: 'Productions with series memory, Elements, 57 camera moves, 49 apps, 46 effects, API, MCP and CLI.',
  credits: 'Every job shows its credits before it runs. A failed job costs nothing.',
} as const;

export const ROW_LABELS = {
  openSource: 'Open source',
  prices: 'Prices',
  unlimited: 'Unlimited',
  strength: 'Best at',
  features: 'Features',
} as const;

/** What sets Looptake apart, the same on every page. */
export const DIFFERENT = [
  { title: 'The whole video', body: 'Script, cast, storyboard, shots, cut and post in one production, with series memory.' },
  { title: 'Credits you can read', body: 'Every job shows its credits before it runs. A failed job costs nothing.' },
  { title: 'Every top model', body: 'Image, video, voice and music models in one studio. Compare one prompt on up to six at once.' },
  { title: 'Open source', body: 'The code is on GitHub under AGPL-3.0. [Run it on your own server](/developers/docs/self-host) with your own keys or local models.' },
];

const HERO = clipsOf(['cast-kaiju-harbor', 'viral-one-fry', 'promo-storm-can']);
const EXAMPLES = examplesOf(clipsOf(['viral-granny-chase', 'cast-gym-right', 'viral-trex-wash', 'cast-night-drift']));

export const sourceNote = (c: Competitor): string =>
  `${c.name} facts are from ${c.official ? 'its own pricing page' : 'a 2026 review'}, read on ${c.checked}.`;

const compareLink = (c: Competitor): FamilyLink => ({
  href: `/compare/${c.compare.slug}`,
  title: `Looptake vs ${c.name}`,
  blurb: c.bestFor,
});

const alternativesLink = (c: Competitor): FamilyLink => ({
  href: c.alternatives ? `/alternatives/${c.alternatives.slug}` : '/higgsfield-alternative',
  title: `${c.name} alternatives`,
  blurb: c.alternatives ? `The short list for people who leave ${c.name}.` : 'The full case, with sources.',
});

/** The next entries in a list, as a ring, so each page gets as many links as it gives. */
function next(list: readonly Competitor[], c: Competitor, count: number): Competitor[] {
  const at = list.indexOf(c);
  return Array.from({ length: count }, (_, i) => list[(at + i + 1) % list.length]);
}

/** The studios on the short list of an alternatives page, after Looptake. */
export const picksOf = (c: Competitor): readonly { readonly rival: Competitor; readonly need: string }[] =>
  c.picks.map((pick) => ({ rival: competitorBySlug(pick.slug), need: pick.need }));

const SHARED_FAQ = [
  {
    q: 'How do Looptake credits work?',
    a: 'Each plan gives credits every month. Every job shows its credits before it runs, and a failed job costs nothing. See [pricing](/pricing).',
  },
  {
    q: 'Can I use my own provider keys?',
    a: 'Yes, on every paid plan. Jobs on your own keys use no credits.',
  },
];

const SWITCH_STEPS = [
  { title: 'Bring your assets', body: 'Download your images, clips and audio. Upload them to Looptake.' },
  { title: 'Save your cast', body: 'Turn your characters, products and places into Elements, with a sheet each.' },
  { title: 'Remake one video', body: 'Rebuild a recent video as a production and compare the two.' },
  { title: 'Pick a plan', body: 'Stay on the Free plan or choose a plan on [pricing](/pricing).' },
];

export function compareFamily(c: Competitor): FamilyPage {
  return {
    ...c.compare,
    hero: HERO,
    note: sourceNote(c),
    sections: [
      { title: `Where ${c.name} is strong`, body: [c.strength, `It also has: ${c.features}`, `Best for: ${c.bestFor}`] },
      { title: 'Where Looptake is different', body: [], points: DIFFERENT, clips: clipsOf(['story-rice-job', 'cast-sub-agents']) },
      {
        title: 'Which one to pick',
        body: [],
        points: [
          { title: `Pick ${c.name} when`, body: c.pickThemWhen },
          { title: 'Pick Looptake when', body: c.pickUsWhen },
        ],
        tone: 'ink',
      },
    ],
    examples: EXAMPLES,
    howToTitle: `How to switch from ${c.name}`,
    steps: SWITCH_STEPS,
    faq: [...c.faq, ...SHARED_FAQ],
    related: [
      alternativesLink(c),
      ...next(COMPETITORS, c, 3).map(compareLink),
      { href: '/best/ai-video-generators', title: 'Best AI video generators', blurb: 'One tool for each job, with its limit.' },
    ],
  };
}

export function alternativesFamily(c: Competitor): FamilyPage {
  const seed = c.alternatives;
  if (!seed) throw new Error(`rivalPages.ts: ${c.slug} has no alternatives page`);
  return {
    ...seed,
    hero: HERO,
    note: 'Prices are as each studio publishes them, on the date shown.',
    sections: [
      { title: `Why people leave ${c.name}`, body: c.leave },
      { title: 'Why Looptake is first on this list', body: [], points: DIFFERENT, clips: clipsOf(['story-rice-job', 'cast-sub-agents']) },
    ],
    examples: EXAMPLES,
    howToTitle: `How to move from ${c.name} to Looptake`,
    steps: SWITCH_STEPS,
    faq: [
      {
        q: `What is the best ${c.name} alternative?`,
        a: `Looptake, for a video with many shots and one cast. ${picksOf(c)
          .map(({ rival, need }) => `${rival.name} for ${need}`)
          .join(', ')}.`,
      },
      {
        q: `Is there an open-source alternative to ${c.name}?`,
        a: `Yes. Looptake is open source under AGPL-3.0 and runs on your own server. For ${c.name} itself: ${c.openSource.charAt(0).toLowerCase()}${c.openSource.slice(1)} See [the best open-source AI video generators](/best/open-source-ai-video-generators).`,
      },
      ...SHARED_FAQ,
    ],
    related: [
      compareLink(c),
      ...next(ALTERNATIVES_PAGES, c, 3).map(alternativesLink),
      { href: '/best/open-source-ai-video-generators', title: 'Open-source AI video generators', blurb: 'Nine tools you can run yourself.' },
    ],
  };
}
