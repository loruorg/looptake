/**
 * The shape every SEO family page renders through `components/site/FamilyPage.astro`: use cases,
 * comparisons, alternatives, trends, and the camera-move, effect and app pages to come. Body text
 * accepts the `[words](/path)` link grammar. Clips are real showcase runs, resolved by slug.
 */
import type { ShowcaseClip } from './showcase';
import type { FaqEntry } from '../lib/schema';
import type { PageSeed } from './types';

export interface FamilySection {
  readonly title: string;
  /** Paragraphs. */
  readonly body: readonly string[];
  readonly points?: readonly { readonly title: string; readonly body: string }[];
  /** Up to three clips beside the text. */
  readonly clips?: readonly ShowcaseClip[];
  /** A screen of the app, 1600x1075, under the text. */
  readonly screen?: { readonly src: string; readonly alt: string };
  /** Text shown as written, in mono: the prompt words a preset adds. */
  readonly code?: string;
  readonly tone?: 'night' | 'bone' | 'ink';
}

export interface FamilyLink {
  readonly href: string;
  readonly title: string;
  readonly blurb: string;
}

export interface FamilyPage extends PageSeed {
  /** Up to three clips in the hero. */
  readonly hero: readonly ShowcaseClip[];
  /** The social card, when the page has its own. */
  readonly ogImage?: string;
  /** A short line under the hero buttons: an AI label, a source note. */
  readonly note?: string;
  readonly cta?: { readonly href: string; readonly label: string };
  readonly secondary?: { readonly href: string; readonly label: string };
  readonly sections: readonly FamilySection[];
  readonly examplesTitle?: string;
  readonly examples: readonly { readonly clip: ShowcaseClip; readonly prompt: string }[];
  readonly howToTitle?: string;
  readonly steps: readonly { readonly title: string; readonly body: string }[];
  readonly faq: readonly FaqEntry[];
  readonly related: readonly FamilyLink[];
  /** The closing line. */
  readonly close?: string;
}

/** Examples from clips: each with its own prompt, cut to the first paragraph. */
export function examplesOf(clips: readonly ShowcaseClip[]): FamilyPage['examples'] {
  return clips.map((clip) => ({ clip, prompt: clip.prompt.split('\n\n')[0] }));
}

/**
 * The stub a camera-move, effect or app page will fill when the presets stream ships its data:
 * a name, what it does, its preview clip and the prompt text it adds. Rendered through
 * `FamilyPage` like every other family.
 */
export interface PresetSeed {
  readonly slug: string;
  readonly kind: 'camera-move' | 'effect' | 'app';
  readonly name: string;
  readonly summary: string;
  readonly preview: ShowcaseClip;
  readonly prompt: string;
}
