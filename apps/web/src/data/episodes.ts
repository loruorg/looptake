/**
 * The episode that the home page takes apart: the idea, the faces, the scenes, the voices and the music
 * on one clock.
 */
import { clipOf, type ShowcaseClip } from './showcase';

export type CastId = 'deepseek' | 'claude' | 'gpt' | 'gemini' | 'grok';

/** A spoken line: who says it (null for a voice off screen), when, and the words. */
export interface EpisodeLine {
  readonly at: number;
  readonly to: number;
  readonly who: CastId | null;
  readonly text: string;
}

export interface Episode {
  readonly clip: ShowcaseClip;
  readonly cast: readonly CastId[];
  /** Where each scene starts, in seconds, and its still. */
  readonly scenes: readonly { readonly at: number; readonly still: string }[];
  readonly lines: readonly EpisodeLine[];
  /** The loudness of the mix, 0 to 100, in equal steps over the episode. */
  readonly peaks: readonly number[];
}

const clip = clipOf('story-drop-it');
if (!clip) throw new Error('episodes: "story-drop-it" is not in the showcase');

export const EPISODE: Episode = {
  clip,
  cast: ['deepseek', 'grok', 'claude', 'gpt', 'gemini'],
  scenes: [0, 9.7, 15.7, 22.7, 28.8, 36.25].map((at, i) => ({ at, still: `/media/cast/scene-${i + 1}.webp` })),
  lines: [
    { at: 1.7, to: 2.5, who: 'claude', text: 'Put it back.' },
    { at: 11.1, to: 12.1, who: 'grok', text: 'LEAN LEFT!' },
    { at: 16.0, to: 17.0, who: 'gpt', text: 'Room for four!' },
    { at: 22.15, to: 22.68, who: null, text: 'Oh, no.' },
    { at: 26.05, to: 26.9, who: 'claude', text: 'Sit?' },
    { at: 30.15, to: 31.4, who: 'gemini', text: 'FETCH!' },
    { at: 38.5, to: 39.6, who: 'deepseek', text: 'Can we keep him?' },
  ],
  peaks: [
    41, 14, 25, 37, 68, 19, 31, 32, 52, 22, 35, 31, 40, 19, 35, 60, 45, 41, 27, 24, 81, 100, 31, 31, 27, 43, 60, 51, 81, 67, 51, 52, 76, 64, 37, 39, 40, 62, 38, 44, 25, 36, 49, 68, 94, 90, 48, 41,
    43, 24, 34, 53, 52, 4, 67, 51, 32, 16, 3, 34, 8, 63, 80, 42, 13, 30, 29, 28, 53, 27, 47, 28, 28, 33, 66, 38, 30, 69, 74, 72, 50, 76, 34, 70, 23, 17, 15, 37, 46, 19, 75, 72, 66, 54, 38, 16,
  ],
};
