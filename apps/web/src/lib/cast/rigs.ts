/**
 * Where each drawing stands and where it bends. All points are in tenths of the drawing: `[0, 0]` is
 * its top left corner and `[10, 10]` its bottom right.
 *
 * `foot` is the point that touches the ground (or the edge she sits on). The page places it.
 * A bone runs from the point that holds still to the point that swings. `stage.ts` bends the drawing
 * around it and a spring moves it, so hair and tails follow every move by themselves.
 */
import type { ArtId } from './art.gen';

export type BoneKind = 'head' | 'hair' | 'tail' | 'ear' | 'cloth';

export interface Bone {
  readonly kind: BoneKind;
  readonly from: readonly [number, number];
  readonly to: readonly [number, number];
  /** How far from the line it reaches. */
  readonly reach: number;
}

export interface Rig {
  readonly foot: readonly [number, number];
  readonly bones: readonly Bone[];
}

const bone =
  (kind: BoneKind) =>
  (x1: number, y1: number, x2: number, y2: number, reach: number): Bone => ({ kind, from: [x1, y1], to: [x2, y2], reach });
const head = bone('head');
const hair = bone('hair');
const tail = bone('tail');
const ear = bone('ear');
const cloth = bone('cloth');

export const RIGS = {
  // ── DeepSeek: heavy, and the tail has a will of its own ──
  'deepseek/crouch': { foot: [5.3, 9.75], bones: [tail(8.7, 6, 8.4, 1.2, 1.9), hair(8, 5, 9.4, 7.6, 1.1), hair(1.5, 6, 1.6, 8.4, 0.9), ear(3.2, 1.2, 1.5, 0.8, 0.8), head(4, 6.6, 4, 1, 4.2)] },
  'deepseek/dive': { foot: [4.8, 6.6], bones: [tail(7.4, 5.4, 8.6, 1.4, 1.9), hair(4.6, 4, 7.6, 3.4, 1.8), ear(2.8, 1.3, 2.2, 0.6, 0.8), cloth(7.2, 7.4, 9.4, 7.8, 1.4)] },
  'deepseek/slide': { foot: [4, 9.7], bones: [tail(7.6, 5.4, 8, 0.8, 1.8), hair(5.4, 5, 6.4, 2.6, 1.3), ear(3.3, 3.2, 2, 2.6, 0.7), cloth(7.8, 7, 9.4, 6.2, 1.5)] },
  'deepseek/sulk': { foot: [4.2, 9.75], bones: [tail(6.9, 9, 8.9, 6, 1.6), hair(1.6, 5, 1, 7.4, 1.1), hair(6.8, 5, 7.2, 7.4, 0.9), ear(4, 1, 2.5, 0.6, 0.8), head(4, 5.6, 4, 0.6, 4.4)] },
  'deepseek/stand': { foot: [4.3, 9.9], bones: [tail(6.9, 8.2, 9.4, 5.6, 1.7), hair(1.9, 4.6, 0.9, 7.4, 1.4), hair(7, 4.4, 7.4, 7, 1), ear(3.9, 0.9, 2.6, 0.6, 0.8), head(4.2, 5.1, 4.4, 0.6, 4.4)] },
  'deepseek/tail': { foot: [6, 9.9], bones: [tail(6, 9.6, 5, 0.6, 8)] },

  // ── Claude: stands straight, and holds the page together with both hands ──
  'claude/calm': { foot: [5, 9.85], bones: [hair(1.6, 4.6, 0.8, 7.6, 1.5), hair(8.2, 4.6, 9.3, 7.6, 1.5), head(5, 4.3, 5, 0.3, 4.4)] },
  'claude/gasp': { foot: [4.6, 9.85], bones: [hair(6.6, 3, 9.4, 5.6, 1.9), hair(2.4, 2.6, 0.6, 4.2, 1.2), cloth(4.8, 6.4, 4.8, 8, 2.6), head(4.9, 4.4, 4.9, 0.4, 3.2)] },
  'claude/push': { foot: [5, 9.85], bones: [hair(5.8, 3.2, 9.6, 4.8, 2.4), cloth(5, 6.6, 6.4, 8.2, 2), head(4.2, 4.8, 4.2, 0.4, 3.2)] },
  'claude/crossed': { foot: [4.4, 9.85], bones: [hair(1.4, 4.6, 0.6, 7.6, 1.5), hair(8, 4.6, 9.4, 7.6, 1.6), head(4.6, 4.3, 4.6, 0.3, 4.2)] },

  // ── GPT: moves in straight lines, and a metre of hair arrives later ──
  'gpt/point': { foot: [5.9, 9.85], bones: [tail(2.8, 7.4, 0.8, 5.4, 1.3), hair(8, 5, 9.5, 8, 1.4), head(6.2, 4.5, 6.2, 0.5, 3.4)] },
  'gpt/push': { foot: [5.4, 9.85], bones: [hair(4, 2.8, 0.4, 5, 2.2), tail(3.6, 7.4, 1.3, 5.8, 1.3), head(5.8, 4.8, 5.6, 0.5, 3)] },
  /** Her fists hold the edge, so she swings from there. */
  'gpt/hang': { foot: [5.55, 0.42], bones: [cloth(5.6, 6.6, 5.6, 9.8, 2.2), tail(2.6, 7.8, 0.7, 5.6, 1.4), hair(7.8, 4, 9.4, 7.8, 1.6), hair(3, 4, 1.8, 7.6, 1.2)] },
  /** The edge is under her hands and her legs hang over it. */
  'gpt/seat': { foot: [5.2, 7.6], bones: [cloth(5.2, 7.6, 5.2, 9.8, 1.6), tail(2.4, 7, 0.7, 5.2, 1.3), hair(8, 4.4, 9.6, 7.4, 1.4), head(5.4, 4.4, 5.4, 0.5, 3.6)] },
  'gpt/sit': { foot: [5.2, 9.75], bones: [tail(2.2, 8, 0.9, 6.4, 1.5), hair(8, 5, 9.6, 8, 1.4), hair(3, 4.6, 2, 8, 1.3), head(5.8, 5, 5.6, 0.6, 4)] },

  // ── Gemini: a spring with ears ──
  'gemini/run0': { foot: [6, 11.05], bones: [hair(4.8, 2.8, 1, 5, 2.2), tail(4.4, 7.8, 2.4, 7.2, 1), ear(4.7, 2, 4.4, 0.5, 0.9)] },
  'gemini/run1': { foot: [5.7, 9.85], bones: [hair(5, 2.2, 1, 3.4, 2.2), tail(4.4, 7, 2.6, 6.6, 1), ear(5.8, 2, 5.3, 0.5, 0.9)] },
  'gemini/run2': { foot: [5.5, 11.2], bones: [hair(4.8, 2.8, 1, 5, 2.2), tail(4.4, 7.8, 2.4, 7.2, 1), ear(5, 2, 4.4, 0.6, 0.9)] },
  'gemini/run3': { foot: [5.8, 9.85], bones: [hair(4.8, 2.2, 0.8, 4.4, 2), tail(4.8, 6.6, 2.6, 6, 1), ear(5.2, 1.6, 4.8, 0.5, 0.9)] },
  'gemini/cheer': { foot: [4.5, 9.9], bones: [hair(2.6, 2.6, 1.2, 6.4, 1.7), hair(7.2, 2.4, 8.8, 6, 1.7), tail(6.4, 7.4, 7.4, 6.2, 0.9), ear(3, 1.7, 2.6, 0.7, 0.8), ear(6.4, 1.2, 6.8, 0.2, 0.8), head(5, 5, 5, 0.8, 2.9)] },
  'gemini/pin': { foot: [4.6, 9.85], bones: [hair(2.2, 3.6, 0.6, 2.4, 1.7), hair(6.8, 3.4, 9.4, 3.4, 1.8), ear(2.6, 3.6, 2, 2.3, 0.8), ear(5.4, 2.8, 5.8, 1, 0.8), cloth(7.6, 6.8, 9, 6.4, 1)] },

  // ── Grok: leans into everything ──
  'grok/lost': { foot: [5.4, 9.8], bones: [hair(8, 2.8, 9.4, 3.2, 1.2), hair(2.6, 2.4, 1, 2.6, 1.2), ear(5.6, 0.8, 3, 0.6, 0.8), head(5.2, 4.4, 5, 0.5, 3.6)] },
  'grok/squint': { foot: [4.9, 9.8], bones: [hair(8, 3, 9.4, 3.8, 1.2), ear(5.4, 0.9, 3, 0.6, 0.8), head(5, 4.6, 5, 0.6, 4)] },

  // ── the turntable: the three views of each sheet ──
  'deepseek/front': { foot: [4.2, 9.9], bones: [tail(6.4, 7.8, 9.4, 6.6, 1.3), hair(1.8, 4.6, 0.8, 6.6, 1.2), hair(7, 4.6, 7.4, 6.6, 1), head(4.2, 5, 4.2, 0.5, 4.2)] },
  'deepseek/side': { foot: [2.8, 9.9], bones: [tail(5, 7.6, 9.2, 6.4, 1.5), hair(6, 4, 8, 7, 1.7), head(3.4, 4.9, 3.4, 0.5, 4)] },
  'deepseek/back': { foot: [4.6, 9.9], bones: [tail(6.6, 8, 9.6, 6.6, 1.3), hair(2, 4.6, 1.2, 6.8, 1.2), hair(6.6, 4.6, 7.2, 6.8, 1.2), head(4.4, 5, 4.4, 0.5, 4.2)] },
  'claude/front': { foot: [4.4, 9.9], bones: [hair(1.6, 4, 0.8, 7, 1.4), hair(7.6, 4, 9, 7, 1.6), head(4.4, 4.1, 4.4, 0.3, 4)] },
  'claude/side': { foot: [3, 9.9], bones: [hair(6, 3.6, 8.6, 7.2, 1.8), head(3.4, 4.1, 3.6, 0.3, 4)] },
  'claude/back': { foot: [5, 9.9], bones: [hair(2, 4, 1, 7, 1.5), hair(8, 4, 9, 7, 1.5), head(5, 4.1, 5, 0.3, 4)] },
  'gpt/front': { foot: [5.6, 9.9], bones: [tail(2, 6.4, 0.6, 5.4, 1.1), hair(7.8, 4.4, 9.4, 7.6, 1.3), hair(3, 4.4, 2.2, 7.8, 1.1), head(5.6, 4.4, 5.6, 0.5, 4)] },
  'gpt/side': { foot: [2.6, 9.9], bones: [tail(6.4, 7.6, 9.4, 5.6, 1.4), hair(5, 4, 7, 8, 1.6), head(3.4, 4.4, 3.4, 0.5, 4)] },
  'gpt/back': { foot: [4.4, 9.9], bones: [tail(8, 6.6, 9.4, 5.4, 1.1), hair(2.2, 4.4, 0.6, 7.6, 1.3), hair(6.6, 4.4, 7.4, 7.8, 1.2), head(4.4, 4.4, 4.4, 0.5, 4)] },
  'gemini/front': { foot: [4.9, 9.9], bones: [hair(2.2, 2.4, 1.4, 5.8, 1.7), hair(7.6, 2.4, 8.6, 5.8, 1.7), tail(6.2, 8.6, 7.6, 7.8, 0.8), head(5, 4.8, 5, 0.5, 2.8)] },
  'gemini/side': { foot: [2.9, 9.9], bones: [hair(6, 2.6, 8, 5.6, 1.8), tail(4.4, 8.4, 6.6, 7.4, 1), head(3, 4.8, 3.4, 0.5, 3)] },
  'gemini/back': { foot: [5, 9.9], bones: [hair(2.4, 2.4, 1.2, 5.8, 1.7), hair(7.8, 2.4, 8.8, 5.8, 1.7), head(5, 4.8, 5, 0.5, 2.8)] },
  'grok/front': { foot: [4.8, 9.9], bones: [hair(7.8, 3, 9.4, 3.8, 1.2), hair(2, 3, 0.6, 3.8, 1.2), ear(5.2, 0.8, 2.6, 0.6, 0.8), head(4.8, 4.4, 4.8, 0.5, 4.2)] },
  'grok/side': { foot: [3.4, 9.9], bones: [hair(7, 2.6, 9.4, 3.8, 1.5), ear(4, 0.8, 1.6, 0.8, 0.8), head(3.8, 4.4, 4, 0.5, 4.2)] },
  'grok/back': { foot: [5, 9.9], bones: [hair(7.8, 3, 9.4, 3.8, 1.2), hair(2, 3, 0.6, 3.8, 1.2), head(5, 4.4, 5, 0.5, 4.2)] },
} as const satisfies Partial<Record<ArtId, Rig>>;

/** A drawing the stage can move. */
export type PoseId = keyof typeof RIGS;
