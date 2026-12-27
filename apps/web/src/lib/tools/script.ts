/** The script timer: how long a script takes to say, and what fits a set length. */

/** The words of `text`. Numbers, contractions and hyphenated words count as one. */
export function wordsOf(text: string): readonly string[] {
  return text.split(/\s+/).filter((part) => /[\p{L}\p{N}]/u.test(part));
}

/** Seconds that `words` words take at `pace` words a minute. */
export function spokenSeconds(words: number, pace: number): number {
  return (words / pace) * 60;
}

/** Words left for a length, or a negative number of words to cut. */
export function wordsLeft(words: number, seconds: number, pace: number): number {
  return Math.floor((seconds * pace) / 60) - words;
}

/** The part of the script a viewer hears in the first `seconds`, at least one word. */
export function openingOf(text: string, seconds: number, pace: number): string {
  const words = wordsOf(text);
  return words.slice(0, Math.max(1, Math.round((seconds * pace) / 60))).join(' ');
}

/** "41 s", or "1 min 12 s" from a minute up. Rounded up, so a script never runs over its label. */
export function durationLabel(seconds: number): string {
  const total = Math.ceil(Math.round(seconds * 100) / 100);
  if (total < 60) return `${total} s`;
  const rest = total % 60;
  return rest ? `${Math.floor(total / 60)} min ${rest} s` : `${total / 60} min`;
}
