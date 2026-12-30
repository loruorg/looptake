/** Gemini's run: the page moves her as fast as her supporting shoe moves back, so her feet do not slide. */
import type { Actor } from '../../cast/actor';
import type { Cut } from '../../cast/director';
import { beats } from './stage';

/** Pixels of the take for each second of the run at its normal rate. */
const PACE = 940;
/** The run plays a little faster than it was drawn. */
const RATE = 1.35;
/** In `gemini-stop` she still runs for this long, and starts this far from the edge in pixels of the take. */
const BEFORE_EDGE = 448;

interface Course {
  readonly from: number;
  /** The edge where she has to stop. */
  readonly to: number;
  readonly y: number;
  /** What happens when she passes a place. */
  readonly over?: readonly { readonly x: number; readonly act: () => void }[];
}

/** Runs from one place to an edge, to either side, overshoots it and scrambles back. Ends in the first pose of `gemini-rest`. */
export async function runTo(cut: Cut, her: Actor, { from, to, y, over = [] }: Course): Promise<void> {
  const way = to < from ? -1 : 1;
  her.flip = way < 0;
  await her.start('gemini-run', 0, RATE);
  const { unit } = her;
  Object.assign(her.at, { x: from, y, alpha: 1 });
  const stop = to - way * BEFORE_EDGE * unit;
  const passed = beats(over.map(({ x, act }) => [x * way, act] as const));
  if ((stop - from) * way > 0) {
    await cut.run((Math.abs(stop - from) / (PACE * RATE * unit)) * 1000, (t) => {
      her.at.x = from + (stop - from) * t;
      passed(her.at.x * way);
    });
  }
  her.at.x = to;
  await cut.take(her, 'gemini-stop', { each: () => passed(Infinity) });
}
