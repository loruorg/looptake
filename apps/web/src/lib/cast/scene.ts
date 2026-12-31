/**
 * Scenes for two: both residents walk to their marks on the edge, and one shared take carries on from their
 * neutral drawings. It ends on the same drawings, so they walk on from there. The page moves with their hands.
 */
import { along, takeOf, type Actor } from './actor';
import { Cut, Dropped, quiet } from './director';
import { FPS, type TakeId } from './takes.gen';
import type { Resident } from './resident';

export type Pair = readonly [Resident, Resident];

let playing = false;

const onScreen = (stage: Element): boolean => {
  const box = stage.getBoundingClientRect();
  return box.bottom > 0 && box.top < innerHeight && box.width > 0;
};

/** Plays a scene when both are free to come. Only one scene plays on the page at a time. */
export async function scene(stage: Element, pair: Pair, act: (cut: Cut) => Promise<void>): Promise<boolean> {
  if (playing || quiet() || document.hidden || !onScreen(stage)) return false;
  playing = true;
  const cut = new Cut();
  const look = setInterval(() => (document.hidden || !onScreen(stage)) && cut.drop(), 250);
  const lent = Promise.all(pair.map((one) => one.lend()));
  let ended = false;
  try {
    await cut.until(lent);
    await act(cut);
    ended = true;
  } catch (error) {
    if (!(error instanceof Dropped)) throw error;
  } finally {
    clearInterval(look);
    for (const { actor } of pair) actor.show(true);
    void lent.then((back) => back.forEach((free) => free()));
    playing = false;
  }
  return ended;
}

export interface Duet {
  readonly take: TakeId;
  readonly pair: Pair;
  /** An actor for both, at the corner of the same box as the two residents. */
  readonly both: Actor;
  /** Where the middle of the scene is. */
  readonly x: number;
  /** How much longer the way is than it was drawn, for a scene that travels. */
  readonly stretch?: number;
  readonly rate?: number;
  /** Their edge moves over the page and takes the scene with it. */
  readonly rides?: boolean;
  /** For every picture: the time in the take, and where its anchor is on the page. */
  readonly each?: (time: number, at: { readonly x: number; readonly y: number }) => void;
}

/** Where the two have to stand for a take. */
export function marks({ take, both, pair, x }: Pick<Duet, 'take' | 'both' | 'pair' | 'x'>, when: 'cast' | 'ends' = 'cast'): readonly number[] {
  const { [when]: places = takeOf(take).cast ?? {} } = takeOf(take);
  return pair.map(({ life }) => x + (places[life.who] ?? 0) * both.unitOf(take));
}

/** Sends both to their marks and plays the take. */
export async function duet(cut: Cut, options: Duet): Promise<void> {
  const { take, pair, both, x, stretch = 1, rate = 1, rides = false, each } = options;
  const { path = [0] } = takeOf(take);
  const loaded = both.load(take);
  const unit = both.unitOf(take);
  const [first, second] = pair;
  const waits: (() => void)[] = [];
  try {
    await Promise.all(pair.map(async (one, i) => {
      await one.go(cut, one.spotAt(marks(options)[i]), 1.2);
      waits.push(one.wait());
    }));
    await cut.until(loaded.catch(() => null));
  } finally {
    for (const stop of waits) stop();
  }
  const from = first.place().x;
  // The mark of the first one, which the edge can have moved since she stood on it.
  const start = rides ? from - (takeOf(take).cast?.[first.life.who] ?? 0) * unit : x;
  const drift = () => (rides ? first.place().x - from : 0);
  let on = false;
  both.at.alpha = 0;
  const played = await cut.take(both, take, {
    rate,
    each: (time) => {
      const now = start + drift();
      const at = { x: now + along(path, time * FPS) * unit * stretch, y: (first.place().y + second.place().y) / 2 };
      Object.assign(both.at, at);
      if (!on) {
        // In the same picture: both drawings are the same.
        on = true;
        both.at.alpha = 1;
        for (const { actor } of pair) actor.show(false);
      }
      each?.(time, { x: now, y: at.y });
    },
  });
  if (!played) return;
  const ends = marks({ ...options, x: start + drift() + along(path, Infinity) * unit * (stretch - 1) }, 'ends');
  pair.forEach((one, i) => one.putAt(one.spotAt(ends[i])));
  for (const { actor } of pair) actor.show(true);
  both.at.alpha = 0;
}

/** Calls `act` when the stage is on screen, first after `soon` and then every `often` milliseconds, with some chance in it. */
export function nowAndThen(stage: Element, soon: number, often: number, act: () => Promise<boolean>): void {
  let timer = 0;
  const next = (ms: number) => {
    clearTimeout(timer);
    timer = window.setTimeout(async () => next((await act()) ? often * (0.8 + Math.random() * 0.5) : 2500), ms);
  };
  new IntersectionObserver(([entry]) => {
    clearTimeout(timer);
    if (entry.isIntersecting) next(soon);
  }, { threshold: 0.35 }).observe(stage);
}
