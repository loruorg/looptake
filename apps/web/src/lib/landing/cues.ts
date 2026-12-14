/**
 * Spoken words to the short caption cues the home page draws over a clip, as the Caption tool
 * shows them: a few words at a time, the word being said highlighted. A cue ends at a pause, at
 * its word or character limit, or when it has run too long. Pure, so it is tested without a DOM.
 */
import type { SpokenWord } from '../../data/showcase';

export interface Cue {
  words: readonly SpokenWord[];
  /** Seconds: from the first word's start to the last word's end plus the hold. */
  start: number;
  end: number;
}

/** Most words in one cue. Fewer than the burned-in captions: a phone on a web page is small. */
export const MAX_WORDS = 3;
/** Most characters in one cue, spaces included. */
export const MAX_CHARS = 16;
/** Most characters in one cue for a language written without spaces. */
export const MAX_CHARS_DENSE = 8;
/** A silence at least this long, in seconds, ends the cue. */
export const GAP_BREAK = 0.42;
/** Longest a cue may run, in seconds. */
export const MAX_CUE = 3.5;
/** How long a cue stays after its last word, in seconds, clamped to the next cue's start. */
export const HOLD = 0.18;

/** True for Japanese and Chinese, which are written without spaces between words. */
export function isDense(lang: string): boolean {
  return /^(ja|zh)\b/i.test(lang);
}

/** The words of a cue as one line of text. */
export function cueText(words: readonly Pick<SpokenWord, 'w'>[], lang: string): string {
  return words.map((word) => word.w).join(isDense(lang) ? '' : ' ');
}

/** The cues for `words`, in order. Words with no text are dropped. */
export function cues(words: readonly SpokenWord[], lang: string): Cue[] {
  const maxChars = isDense(lang) ? MAX_CHARS_DENSE : MAX_CHARS;
  const out: Cue[] = [];
  let current: SpokenWord[] = [];
  const close = () => {
    if (!current.length) return;
    out.push({ words: current, start: current[0].s, end: current[current.length - 1].e + HOLD });
    current = [];
  };
  for (const word of words) {
    if (!word.w.trim()) continue;
    const last = current[current.length - 1];
    const full =
      current.length >= MAX_WORDS ||
      cueText([...current, word], lang).length > maxChars ||
      (last !== undefined && word.s - last.e >= GAP_BREAK) ||
      (current.length > 0 && word.e - current[0].s > MAX_CUE) ||
      (last !== undefined && /[.!?。！？]$/.test(last.w));
    if (full) close();
    current.push(word);
  }
  close();
  for (let i = 0; i < out.length - 1; i++) out[i].end = Math.min(out[i].end, out[i + 1].start);
  return out;
}

/** The index of the cue on screen at `time`, or -1 between cues. */
export function cueAt(list: readonly Cue[], time: number): number {
  return list.findIndex((cue) => time >= cue.start && time < cue.end);
}

/** The index of the word being said at `time` inside `cue`: the last one that has started. */
export function wordAt(cue: Cue, time: number): number {
  let index = 0;
  cue.words.forEach((word, i) => {
    if (time >= word.s) index = i;
  });
  return index;
}
