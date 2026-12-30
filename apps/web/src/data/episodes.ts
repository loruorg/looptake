/**
 * The episode that the home page takes apart: the idea, the faces, the scenes, the voices and the music
 * on one clock. `LIVE_EPISODE` picks it. The others are stories with no footage yet: they run as a
 * storyboard on `/preview/<id>` of the dev server and never reach the built site.
 *
 * To put a story live: generate its clip, add it to the showcase, fill `clip`, `scenes[].still` and
 * `peaks` below, and set `LIVE_EPISODE`. The words are in every language already (`story.episodes`).
 */
import type { PoseId } from '../lib/cast/rigs';
import { clipOf, type ShowcaseClip } from './showcase';

export type CastId = 'deepseek' | 'claude' | 'gpt' | 'gemini' | 'grok';
export type EpisodeId = 'rice-job' | 'drop-it' | 'one-more-try';

/** One of the cast on a storyboard frame: where she stands in percent, and her height in percent of the frame. */
export interface BoardFigure {
  readonly pose: PoseId;
  readonly x: number;
  readonly y: number;
  readonly size: number;
  readonly turn?: number;
  readonly flip?: boolean;
}

/** A storyboard frame, for a scene that is not shot yet. */
export interface Board {
  readonly camera: string;
  readonly ground: 'hall' | 'monitor' | 'cabin' | 'street' | 'neon';
  /** The other character of the story. */
  readonly shape?: { readonly kind: 'skull' | 'claw'; readonly x: number; readonly y: number; readonly size: number; readonly turn?: number };
  readonly cast: readonly BoardFigure[];
}

export interface EpisodeScene {
  /** Seconds. */
  readonly at: number;
  readonly still?: string;
  readonly board?: Board;
}

/** A spoken line: who says it (null for a voice off screen), when, and the words. */
export interface EpisodeLine {
  readonly at: number;
  readonly to: number;
  readonly who: CastId | null;
  readonly text: string;
}

export interface Episode {
  readonly id: EpisodeId;
  readonly seconds: number;
  /** The finished episode. Null while there is only a script. */
  readonly clip: ShowcaseClip | null;
  readonly cast: readonly CastId[];
  /** The portraits of the cast as this episode draws them. */
  readonly faces: 'first' | 'chibi';
  readonly scenes: readonly EpisodeScene[];
  readonly lines: readonly EpisodeLine[];
  /** The loudness of the mix, 0 to 100, in equal steps over the episode. */
  readonly peaks?: readonly number[];
  /** The sounds that the script asks for, while there is no mix. */
  readonly cues?: readonly { readonly at: number; readonly text: string }[];
}

const CUTS = [0, 8.8, 15, 20.7, 27.75, 36.55] as const;
const boards = (...frames: readonly [Board, Board, Board, Board, Board, Board]): EpisodeScene[] => CUTS.map((at, i) => ({ at, board: frames[i] }));

const riceJob = clipOf('story-rice-job');
if (!riceJob) throw new Error('episodes: "story-rice-job" is not in the showcase');

export const EPISODES: Readonly<Record<EpisodeId, Episode>> = {
  'rice-job': {
    id: 'rice-job',
    seconds: riceJob.seconds,
    clip: riceJob,
    cast: ['claude', 'gpt', 'deepseek', 'grok', 'gemini'],
    faces: 'first',
    scenes: CUTS.map((at, i) => ({ at, still: `/media/cast/scene-${i + 1}.webp` })),
    lines: [
      { at: 0.6, to: 2.1, who: 'claude', text: 'The plan is simple.' },
      { at: 4.05, to: 6.35, who: 'grok', text: 'This is a terrible plan. I love it.' },
      { at: 7.85, to: 8.8, who: 'deepseek', text: 'Rice.' },
      { at: 15.4, to: 16.4, who: 'gpt', text: 'Thinking.' },
      { at: 17.1, to: 18.1, who: 'grok', text: 'Think faster.' },
      { at: 26.15, to: 27.45, who: null, text: 'Run! RUN!' },
      { at: 30.05, to: 32.85, who: null, text: 'They’re throwing rice. I repeat: rice.' },
      { at: 37.75, to: 39.05, who: 'deepseek', text: 'Worth it.' },
    ],
    peaks: [
      26, 51, 68, 43, 30, 35, 63, 58, 14, 52, 49, 44, 61, 27, 55, 45, 60, 27, 63, 32, 30, 34, 28, 30, 34, 60, 9, 40, 35, 53, 43, 42, 22, 53, 47, 89, 51, 55, 55, 53, 53, 43, 34, 60, 79, 86, 75, 54,
      75, 100, 90, 72, 71, 65, 52, 49, 39, 52, 44, 65, 51, 74, 59, 46, 42, 52, 56, 45, 50, 62, 19, 48, 33, 46, 26, 37, 41, 38, 42, 45, 53, 47, 37, 6, 7, 23, 47, 8, 9, 7, 17, 42, 29, 11, 4, 4,
    ],
  },
  'drop-it': {
    id: 'drop-it',
    seconds: 42.6,
    clip: null,
    cast: ['deepseek', 'grok', 'claude', 'gpt', 'gemini'],
    faces: 'chibi',
    scenes: boards(
      {
        camera: 'Exhibit camera',
        ground: 'hall',
        shape: { kind: 'skull', x: 62, y: 26, size: 40, turn: 14 },
        cast: [{ pose: 'deepseek/stand', x: 36, y: 62, size: 27 }, { pose: 'grok/lost', x: 62, y: 92, size: 27 }, { pose: 'claude/front', x: 17, y: 92, size: 24 }],
      },
      {
        camera: 'Ceiling CCTV',
        ground: 'monitor',
        shape: { kind: 'skull', x: 66, y: 24, size: 38, turn: -34 },
        cast: [{ pose: 'deepseek/slide', x: 46, y: 88, size: 30, turn: -0.12 }, { pose: 'grok/squint', x: 40, y: 66, size: 26, turn: -0.3 }],
      },
      {
        camera: 'Guard’s body camera',
        ground: 'cabin',
        shape: { kind: 'skull', x: 74, y: 30, size: 44, turn: 6 },
        cast: [{ pose: 'gpt/point', x: 24, y: 74, size: 27 }, { pose: 'gemini/run0', x: 58, y: 90, size: 27, flip: true }, { pose: 'claude/front', x: 40, y: 96, size: 26 }],
      },
      {
        camera: 'Elevator camera',
        ground: 'cabin',
        shape: { kind: 'skull', x: 54, y: 30, size: 56, turn: 16 },
        cast: [{ pose: 'claude/side', x: 34, y: 95, size: 34, flip: true }, { pose: 'deepseek/sulk', x: 74, y: 96, size: 24 }],
      },
      {
        camera: 'Tourist’s phone',
        ground: 'street',
        shape: { kind: 'skull', x: 24, y: 24, size: 36, turn: -8 },
        cast: [{ pose: 'gemini/run2', x: 50, y: 74, size: 32 }, { pose: 'grok/lost', x: 82, y: 94, size: 26 }, { pose: 'gpt/side', x: 20, y: 94, size: 25, flip: true }],
      },
      {
        camera: 'Taxi cabin camera',
        ground: 'cabin',
        shape: { kind: 'skull', x: 52, y: 24, size: 48, turn: 4 },
        cast: [
          { pose: 'gpt/sit', x: 16, y: 92, size: 25 },
          { pose: 'claude/front', x: 36, y: 100, size: 25 },
          { pose: 'deepseek/stand', x: 53, y: 98, size: 25 },
          { pose: 'grok/squint', x: 72, y: 100, size: 25 },
          { pose: 'gemini/cheer', x: 88, y: 98, size: 25 },
        ],
      },
    ),
    lines: [
      { at: 1.2, to: 2.6, who: 'claude', text: 'Put it back.' },
      { at: 9.6, to: 10.8, who: 'grok', text: 'LEAN LEFT!' },
      { at: 15.4, to: 16.8, who: 'gpt', text: 'Room for four!' },
      { at: 19.6, to: 20.6, who: null, text: 'Oh, no.' },
      { at: 25, to: 26, who: 'claude', text: 'Sit?' },
      { at: 28.5, to: 29.8, who: 'gemini', text: 'FETCH!' },
      { at: 39, to: 40.6, who: 'deepseek', text: 'Can we keep him?' },
    ],
    cues: [
      { at: 6, text: 'A bolt on marble' },
      { at: 13.4, text: 'The gift shop' },
      { at: 20, text: 'Elevator chime' },
      { at: 26, text: 'It sits' },
      { at: 35.4, text: 'Taxi door' },
      { at: 41.4, text: 'A tiny whine' },
    ],
  },
  'one-more-try': {
    id: 'one-more-try',
    seconds: 42.6,
    clip: null,
    cast: ['deepseek', 'gemini', 'claude', 'gpt', 'grok'],
    faces: 'chibi',
    scenes: boards(
      {
        camera: 'Player’s phone',
        ground: 'neon',
        shape: { kind: 'claw', x: 50, y: 18, size: 38 },
        cast: [{ pose: 'deepseek/dive', x: 50, y: 54, size: 32, turn: 0.2 }, { pose: 'gemini/cheer', x: 20, y: 96, size: 26 }, { pose: 'grok/lost', x: 80, y: 96, size: 26 }],
      },
      {
        camera: 'Prize chute camera',
        ground: 'neon',
        cast: [{ pose: 'deepseek/front', x: 50, y: 104, size: 74 }, { pose: 'gemini/front', x: 80, y: 46, size: 24 }],
      },
      {
        camera: 'Over the controls',
        ground: 'monitor',
        cast: [{ pose: 'claude/front', x: 24, y: 76, size: 32 }, { pose: 'gpt/point', x: 72, y: 74, size: 32 }, { pose: 'grok/squint', x: 48, y: 98, size: 32 }],
      },
      {
        camera: 'Camera on the claw',
        ground: 'neon',
        shape: { kind: 'claw', x: 50, y: 18, size: 44 },
        cast: [{ pose: 'deepseek/stand', x: 50, y: 74, size: 40 }],
      },
      {
        camera: 'Arcade CCTV',
        ground: 'monitor',
        cast: [{ pose: 'grok/lost', x: 30, y: 60, size: 30 }, { pose: 'deepseek/slide', x: 66, y: 74, size: 26 }, { pose: 'deepseek/slide', x: 40, y: 92, size: 26, flip: true }],
      },
      {
        camera: 'Attendant’s phone',
        ground: 'neon',
        shape: { kind: 'claw', x: 52, y: 14, size: 34 },
        cast: [{ pose: 'deepseek/sulk', x: 52, y: 58, size: 32 }, { pose: 'gemini/run0', x: 20, y: 96, size: 22, flip: true }],
      },
    ),
    lines: [
      { at: 1, to: 2.4, who: 'deepseek', text: 'Don’t let go.' },
      { at: 9.5, to: 10.4, who: 'gemini', text: 'That one!' },
      { at: 12, to: 14.2, who: 'deepseek', text: 'I KNOW WHICH ONE I AM!' },
      { at: 15.6, to: 16.6, who: 'claude', text: 'Last one.' },
      { at: 19, to: 20, who: 'gpt', text: 'Two left.' },
      { at: 21.5, to: 22.6, who: 'gpt', text: 'Hold still.' },
      { at: 26, to: 27.2, who: 'grok', text: 'Oh, she’s good.' },
      { at: 28, to: 29, who: 'grok', text: 'MOVE!' },
      { at: 37, to: 38.4, who: null, text: 'Thank you!' },
      { at: 41, to: 42.2, who: 'deepseek', text: 'Got a coin?' },
    ],
    cues: [
      { at: 3, text: 'The motor skips' },
      { at: 7, text: 'A soft squeak' },
      { at: 17, text: 'The coin spins' },
      { at: 24, text: 'The motor groans' },
      { at: 29.6, text: 'A stuck buzzer' },
      { at: 39.4, text: 'Two taps on glass' },
    ],
  },
};

/** The episode on the home page. The user picks the next one; until then the finished one stays. */
export const LIVE_EPISODE: EpisodeId = 'rice-job';
export const EPISODE: Episode = EPISODES[LIVE_EPISODE];
