/**
 * The facts that the home page, the pricing page, the docs home, the quickstart, `llms.txt` and the
 * README say in the same words: what Looptake is, what it costs, how to start and what is
 * different. The English copy is here; the other languages are in `src/i18n`. The README holds a
 * copy that `scripts/sync-key-facts.mjs` writes and CI checks.
 */
import { GENERATED_PLANS } from './plans.gen';

export interface KeyFact {
  readonly label: string;
  /** May have `{credits}`, `{monthly}`, `{yearly}` and links (`src/lib/prose.ts`). */
  readonly text: string;
}

export interface KeyFactsCopy {
  readonly title: string;
  readonly rows: readonly KeyFact[];
}

export const KEY_FACTS: KeyFactsCopy = {
  title: 'Key facts',
  rows: [
    {
      label: 'What it is',
      text: 'An open-source AI video studio with every Higgsfield feature. It makes clips, ads, music videos and whole series with the same cast in every shot.',
    },
    {
      label: 'Self-host',
      text: 'Free under AGPL-3.0 with Docker, your own provider keys or local models. There are no limits. See [the self-host guide](/developers/docs/self-host).',
    },
    {
      label: 'Looptake Cloud',
      text: 'The hosted version. The Free plan has {credits} credits a month and a watermark, and needs no card. Paid plans cost from {monthly} a month, or {yearly} a month billed yearly. See [pricing](/pricing).',
    },
    {
      label: 'How to start',
      text: 'Run three commands on a server with Docker, or [sign up](/app/sign-up) for the Free plan. An agent connects to https://looptake.com/mcp with your sign-in, or uses the CLI: npx looptake instructions.',
    },
    {
      label: 'What is different',
      text: 'One production takes an idea to a finished video: script, cast, storyboard, shots, sound, edit and render. Each job shows its credits before it runs, and a failed job costs nothing.',
    },
  ],
};

const prices = (key: 'monthlyCents' | 'yearlyCents'): number[] =>
  GENERATED_PLANS.filter((plan) => !plan.contactSales).flatMap((plan) => (plan[key] ? [plan[key]] : []));

const dollars = (cents: number): string => `$${cents / 100}`;

/** What the placeholders stand for, in every language. */
export const KEY_FACT_VALUES = {
  credits: GENERATED_PLANS.find((plan) => plan.id === 'free')?.credits ?? 0,
  monthly: dollars(Math.min(...prices('monthlyCents'))),
  yearly: dollars(Math.min(...prices('yearlyCents'))),
} as const;
