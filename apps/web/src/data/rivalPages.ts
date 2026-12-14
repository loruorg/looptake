/**
 * The compare and alternatives pages, built from `competitors.ts` and the same Looptake facts on
 * every page, so a claim changes in one place.
 */
import { COMPETITORS, type Competitor } from './competitors';
import { clipsOf } from './showcase';
import { examplesOf, type FamilyLink, type FamilyPage } from './family';
import { cloudPlan } from './cloudPlans';

const starter = cloudPlan('starter');

/** Looptake's side of every comparison table, row by row. */
export const LOOPTAKE_ROW = {
  prices: `A free plan. Paid plans from $${starter.monthly} a month, or $${starter.yearly} billed yearly. Self-host free.`,
  unlimited: 'A relaxed queue with fair use, in the app, the API and MCP. It never counts against your usage.',
  strength: 'Video with more than one shot: series, ads, stories and music videos, with one cast.',
  features: 'Productions with series memory, Elements, camera presets, every top model, any provider, API, MCP and CLI.',
  hosting: 'Open source under AGPL-3.0. Self-host with your own keys, or use Looptake Cloud.',
} as const;

export const ROW_LABELS = {
  prices: 'Prices',
  unlimited: 'Unlimited',
  strength: 'Best at',
  features: 'Features',
  hosting: 'Where it runs',
} as const;

/** What sets Looptake apart, the same on every page. */
export const DIFFERENT = [
  { title: 'The whole video', body: 'Script, cast, storyboard, shots, cut and post in one production, with series memory.' },
  { title: 'No credits', body: 'A usage bar that resets every month. Unlimited models never count. A failed job costs nothing.' },
  { title: 'Every model, any provider', body: 'Use Looptake Cloud, or bring OpenRouter, fal, Replicate, a direct API or your own GPU.' },
  { title: 'Open source', body: 'AGPL-3.0. The same app on your server, free, with no limits. See [self-host](/open-source).' },
];

const HERO = clipsOf(['rooftop-cutscene', 'pug-courier', 'grandma-dj']);
const EXAMPLES = examplesOf(clipsOf(['grandma-getaway', 'office-safari', 'dragon-night-market', 'bodycam-leopard']));

export const sourceNote = (c: Competitor): string =>
  `${c.name} facts are from ${c.official ? 'its own pricing page' : 'a 2026 review'}, read on ${c.checked}.`;

const compareLink = (c: Competitor): FamilyLink => ({
  href: `/compare/${c.compare.slug}`,
  title: `Looptake vs ${c.name}`,
  blurb: c.bestFor,
});

/** The next three comparisons in the list, so every page links on. */
function siblings(c: Competitor): Competitor[] {
  const i = COMPETITORS.indexOf(c);
  return [1, 2, 3].map((n) => COMPETITORS[(i + n) % COMPETITORS.length]);
}

const SHARED_FAQ = [
  {
    q: 'Does Looptake use credits?',
    a: 'No. Each plan has a usage bar that resets every month, and jobs on the unlimited models never count. See [pricing](/pricing).',
  },
  {
    q: 'Can I self-host Looptake?',
    a: 'Yes. Looptake is AGPL-3.0. Run one Docker image with your own provider keys: no limits and no billing. See [self-host](/open-source).',
  },
];

const SWITCH_STEPS = [
  { title: 'Bring your assets', body: 'Download your images, clips and audio. Upload them to Looptake.' },
  { title: 'Save your cast', body: 'Turn your characters, products and places into Elements, with a sheet each.' },
  { title: 'Remake one video', body: 'Rebuild a recent video as a production and compare the two.' },
  { title: 'Pick where it runs', body: 'Stay on the Free plan, choose a plan, or [self-host](/open-source) with your own keys.' },
];

export function compareFamily(c: Competitor): FamilyPage {
  return {
    ...c.compare,
    hero: HERO,
    note: sourceNote(c),
    sections: [
      { title: `Where ${c.name} is strong`, body: [c.strength, `It also has: ${c.features}`, `Best for: ${c.bestFor}`] },
      { title: 'Where Looptake is different', body: [], points: DIFFERENT, clips: clipsOf(['pug-courier', 'grandma-getaway']) },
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
      ...siblings(c).map(compareLink),
      { href: '/higgsfield-alternative', title: 'Higgsfield alternative', blurb: 'No credits, and you can self-host.' },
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
      {
        title: `Why people leave ${c.name}`,
        body: [
          `${c.name} is good at this: ${c.strength.charAt(0).toLowerCase()}${c.strength.slice(1)} People look elsewhere when they need something it does not do, or a way to pay that suits them better.`,
          `Its prices: ${c.prices} Unlimited: ${c.unlimited}`,
        ],
      },
      { title: 'Why Looptake is first on this list', body: [], points: DIFFERENT, clips: clipsOf(['pug-courier', 'grandma-getaway']) },
    ],
    examples: EXAMPLES,
    howToTitle: `How to move from ${c.name} to Looptake`,
    steps: SWITCH_STEPS,
    faq: [
      {
        q: `What is the best ${c.name} alternative?`,
        a: 'It depends on the job. For video with more than one shot, one cast and no credits, Looptake. For one job done well, see the list on this page.',
      },
      ...SHARED_FAQ,
    ],
    related: [
      compareLink(c),
      ...siblings(c).map(compareLink).slice(0, 2),
      { href: '/alternatives', title: 'All alternatives', blurb: 'Every studio we compare.' },
    ],
  };
}
