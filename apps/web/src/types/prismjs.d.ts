/**
 * Types for the two Prism members this build uses: the grammar table and `highlight`.
 * Language files are imported for their side effect of registering a grammar.
 */
declare module 'prismjs' {
  /** A compiled grammar. Opaque: nothing in this repo reads inside one. */
  export interface Grammar {
    readonly [token: string]: unknown;
  }

  /** Registered grammars, keyed by language id. Undefined for a language never imported. */
  export const languages: Record<string, Grammar | undefined>;

  /**
   * Highlights `text` with `grammar`, returning HTML. Prism escapes the source before it
   * tokenises, so the only markup in the result is the token spans it wrote itself.
   */
  export function highlight(text: string, grammar: Grammar, language: string): string;

  const Prism: {
    languages: typeof languages;
    highlight: typeof highlight;
  };

  export default Prism;
}

declare module 'prismjs/components/prism-bash.js';
declare module 'prismjs/components/prism-json.js';
