/** Shapes for the programmatic page data in src/data. */
import type { FormatId } from './formats';
import type { FaqEntry } from '../lib/schema';

/** Fields shared by every programmatic page. */
export interface PageSeed {
  /** URL segment. Lowercase, hyphenated, never renamed once published. */
  readonly slug: string;
  /** The `<h1>`. Written for a person. */
  readonly title: string;
  /** The `<title>` tag, under 60 characters including the brand suffix the layout adds. */
  readonly metaTitle: string;
  /** The meta description. 140 to 160 characters, a sentence someone would read. */
  readonly metaDescription: string;
  /** The lede under the h1. One or two sentences. */
  readonly lede: string;
}

// ─────────────────────────── /for/{slug} ───────────────────────────

export interface Industry extends PageSeed {
  /** Plural noun, written mid-sentence, e.g. "SaaS companies". */
  readonly noun: string;
  /** Example prompts a reader could paste as is. */
  readonly prompts: readonly string[];
  /** Formats that work here, best first. */
  readonly formats: readonly FormatId[];
  /** Answers accept the `[words](/path)` link grammar. */
  readonly faq: readonly FaqEntry[];
  /** Sibling slugs. Must exist in INDUSTRIES. */
  readonly related: readonly string[];
}

// ─────────────────────────── /playbook/{slug} ───────────────────────────

export interface Playbook extends PageSeed {
  /** The channel this playbook covers, e.g. "Reddit". */
  readonly channel: string;
  /** Honest read on when this channel is worth it and when it is not. */
  readonly verdict: string;
  /** Sections of the playbook. `body` is markdown-flavoured plain text. */
  readonly sections: readonly { readonly heading: string; readonly body: string }[];
  /** Concrete first actions, each doable in an afternoon. */
  readonly actions: readonly string[];
  /** How this channel connects back to short-form video, if it does. Honest if it does not. */
  readonly shortFormTieIn: string;
  readonly related: readonly string[];
}

// ─────────────────────────── /best/{slug} ───────────────────────────

export interface RoundupItem {
  readonly name: string;
  /** One clause. Accepts `[words](/path)`. */
  readonly bestFor: string;
  /** A real weakness. Accepts `[words](/path)`. */
  readonly limitation: string;
  readonly url: string | null;
}

export interface Roundup extends PageSeed {
  /** The category ranked, e.g. "AI UGC video generators". */
  readonly category: string;
  /** How the list is ordered. Accepts `[words](/path)`. */
  readonly criteria: readonly string[];
  readonly items: readonly RoundupItem[];
  /** The facts readers choose on, side by side. One cell per column, one row per item. */
  readonly table?: {
    readonly caption: string;
    readonly columns: readonly string[];
    readonly rows: readonly { readonly name: string; readonly cells: readonly string[] }[];
    readonly note: string;
  };
  /** Sections after the list. Paragraphs accept `[words](/path)`. */
  readonly sections?: readonly { readonly title: string; readonly body: readonly string[] }[];
  readonly faq: readonly FaqEntry[];
  readonly related: readonly string[];
}

// ─────────────────────────── validation ───────────────────────────

/**
 * The floor every entry must clear. The meta limits are also enforced on the built pages by
 * `scripts/check-meta.mjs`.
 */
export const CONTENT_RULES = {
  metaTitleMax: 60,
  metaDescriptionMin: 130,
  metaDescriptionMax: 165,
  ledeMinWords: 18,
  minFaqEntries: 3,
  minRelated: 3,
} as const;
