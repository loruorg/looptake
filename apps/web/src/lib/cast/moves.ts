/**
 * How a character gets about. Every movement starts and ends on her neutral drawing, so any of them can
 * follow any other. The take says how far her feet carry her, and the page moves her exactly as far.
 */
import type { CastId } from '../../data/episodes';
import { along, isTake, lengthOf, takeOf, type Actor } from './actor';
import type { Cut } from './director';
import { FPS, type TakeId } from './takes.gen';

/** `back` is the trot to the left: her tail and her hair clip stay on their own sides. */
type Movement = 'idle' | 'hop' | 'look' | 'sit' | 'trot' | 'back';

/** The take of a movement of one character. */
export function moveOf(who: CastId, movement: Movement, part?: 'in' | 'out'): TakeId {
  const id = part ? `${who}-${movement}-${part}` : `${who}-${movement}`;
  if (!isTake(id)) throw new Error(`cast: there is no take "${id}"`);
  return id;
}

export interface Strides {
  /** Rounds of the loop between the first and the last steps. */
  readonly rounds: number;
  /** How much longer each step is than it was drawn. */
  readonly stretch: number;
}

/** Fits whole strides into a way. `first`, `round` and `last` are how far the three parts of the take carry her. */
export function strides(way: number, first: number, round: number, last: number): Strides {
  const rounds = Math.max(0, Math.round((way - first - last) / round));
  return { rounds, stretch: way / (first + rounds * round + last) };
}

/** Puts her on the ground at `x`. It is called for every picture of a movement. */
export type Stand = (x: number) => void;

/** The shortest way that a trot can take, in standing heights. A shorter one is a hop. */
export const TROT_FROM = 1.1;

const end = (id: TakeId): number => takeOf(id).path?.at(-1) ?? 0;

/** Trots from where she is to `to`, on her own feet: the steps of the drawing hold the ground. `haste` 1 is her normal pace. */
export async function trot(cut: Cut, her: Actor, who: CastId, to: number, stand: Stand, step: (x: number) => void = () => {}, haste = 1): Promise<void> {
  const from = her.at.x;
  const way = to < from ? 'back' : 'trot';
  const [first, round, last] = [moveOf(who, way, 'in'), moveOf(who, way), moveOf(who, way, 'out')];
  await Promise.all([first, round, last].map((take) => her.load(take).catch(() => null)));
  const unit = her.unitOf(round);
  const { frames, cycle = frames, path = [0] } = takeOf(round);
  const times = frames / cycle;
  const far = Math.abs(to - from);
  const plan = strides(far, Math.abs(end(first)) * unit, Math.abs(end(round) / times) * unit, Math.abs(end(last)) * unit);
  // She hurries on a long way.
  const rate = haste * (1.1 + Math.min(0.45, (far / her.size) * 0.05));
  const scale = unit * plan.stretch;

  let base = from;
  const follow = (take: TakeId) => (time: number) => stand(base + along(takeOf(take).path ?? [0], time * FPS) * scale);
  await cut.take(her, first, { rate, each: follow(first) });
  base += end(first) * scale;
  if (plan.rounds) {
    let feet = 0;
    await cut.rounds(her, round, plan.rounds, {
      rate,
      each: (pictures) => {
        const laps = Math.floor(pictures / frames);
        const x = base + (laps * end(round) + along(path, pictures - laps * frames)) * scale;
        stand(x);
        // Two feet in each round.
        if (Math.floor((pictures / cycle) * 2) > feet) {
          feet += 1;
          step(x);
        }
      },
    });
    base += (end(round) / times) * plan.rounds * scale;
  }
  await cut.take(her, last, { rate, each: follow(last) });
  stand(to);
}

export interface Leap {
  /** Where she leaves from and where she lands, asked again for each picture, because both can move. */
  readonly from: () => { x: number; y: number };
  readonly to: () => { x: number; y: number };
  readonly off?: () => void;
  readonly on?: () => void;
  readonly rate?: number;
  /** Seconds of the crouch to leave out: when there is no time for it. */
  readonly skip?: number;
}

/** The height of a jump in standing heights: on the spot, and how much more for each standing height of the way. */
const HIGH = 0.44;
const HIGHER = 0.13;

/** Jumps from one place to another. The drawing has the crouch, the flight and the landing, the page adds a true fall. */
export async function hop(cut: Cut, her: Actor, who: CastId, { from, to, off, on, rate = 1.15, skip = 0 }: Leap): Promise<void> {
  const take = moveOf(who, 'hop');
  const [up, down] = takeOf(take).air ?? [0, lengthOf(take)];
  let left = false;
  let landed = false;
  let start = from();
  await cut.take(her, take, {
    from: Math.min(skip, up),
    rate,
    each: (time) => {
      const t = Math.min(1, Math.max(0, (time - up) / (down - up)));
      if (t <= 0) return void Object.assign(her.at, (start = from()));
      if (!left) {
        left = true;
        off?.();
      }
      const goal = to();
      const lift = her.size * Math.min(0.66, HIGH + (Math.hypot(goal.x - start.x, goal.y - start.y) / her.size) * HIGHER);
      her.at.x = start.x + (goal.x - start.x) * t;
      her.at.y = start.y + (goal.y - start.y) * t - lift * 4 * t * (1 - t);
      if (t < 1 || landed) return;
      landed = true;
      on?.();
    },
  });
  Object.assign(her.at, to());
}

/** She starts this far below the edge, and is highest at this part of the flight. */
const DEEP = 1.15;
const TOP = 0.62;

/** Jumps up from behind an edge and lands on it. */
export async function rise(cut: Cut, her: Actor, who: CastId, top: () => { x: number; y: number }, on?: () => void): Promise<void> {
  const take = moveOf(who, 'hop');
  const [up, down] = takeOf(take).air ?? [0, lengthOf(take)];
  const { x, y } = top();
  Object.assign(her.at, { x, y: y + her.size * DEEP });
  her.sill = y;
  let landed = false;
  await cut.take(her, take, {
    from: up,
    rate: 1.05,
    each: (time) => {
      const t = Math.min(1, (time - up) / (down - up));
      const place = top();
      // One throw from below the edge to its highest point, and down to the edge.
      const height = her.size * (-DEEP + (DEEP + HIGH) * (1 - ((t - TOP) / (t < TOP ? TOP : 1 - TOP)) ** 2 * (t < TOP ? 1 : HIGH / (DEEP + HIGH))));
      her.at.x = place.x;
      her.at.y = place.y - height;
      her.sill = t < TOP ? place.y : null;
      if (t < 1 || landed) return;
      landed = true;
      on?.();
    },
  });
  her.sill = null;
}

/** Sits down on the edge for some rounds of the loop, and gets up. `done` ends it early. */
export async function sit(cut: Cut, her: Actor, who: CastId, seconds: number, stay: () => void, done: () => boolean): Promise<void> {
  const [down, seat, up] = [moveOf(who, 'sit', 'in'), moveOf(who, 'sit'), moveOf(who, 'sit', 'out')];
  await cut.take(her, down, { rate: 1.1, each: stay });
  const length = lengthOf(seat);
  void her.load(up).catch(() => null);
  await cut.rounds(her, seat, Math.max(1, Math.round(seconds / length)), { each: stay, done });
  await cut.take(her, up, { rate: done() ? 1.5 : 1.1, each: stay });
}
