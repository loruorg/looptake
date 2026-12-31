/**
 * Runs the gags, one in front at a time. What the visitor does starts at once and drops the gag that
 * runs. A gag that starts by itself (a section scrolls in) waits its turn, or never comes: missed gags
 * do not queue. A hidden tab, or a stage that leaves the screen, drops the gag as well.
 */
import { prefersReducedMotion } from '../motion';
import { lengthOf, takeOf, type Actor, type Place } from './actor';
import { FPS, type TakeId } from './takes.gen';

/** Thrown inside a gag that was dropped. The gag's `finally` puts everything back. */
export class Dropped extends Error {}

export type Ease = (t: number) => number;
export const ease = {
  line: (t: number) => t,
  in: (t: number) => t * t * t,
  out: (t: number) => 1 - (1 - t) ** 3,
  both: (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2),
  /** Goes past the end and comes back. */
  over: (t: number) => 1 + 2.7 * (t - 1) ** 3 + 1.7 * (t - 1) ** 2,
  /** Pulls back before it goes. */
  back: (t: number) => 2.7 * t ** 3 - 1.7 * t ** 2,
} satisfies Record<string, Ease>;

/** The clock of one gag. Every wait and every move goes through it. */
export class Cut {
  private dropped = false;
  private readonly wake = new Set<() => void>();

  get over(): boolean {
    return this.dropped;
  }

  drop(): void {
    this.dropped = true;
    for (const go of [...this.wake]) go();
  }

  /** Calls `draw` with 0 to 1 over `ms`. */
  run(ms: number, draw: (t: number) => void, curve: Ease = ease.line): Promise<void> {
    return new Promise((resolve, reject) => {
      if (this.dropped) return reject(new Dropped());
      const start = performance.now();
      let id = 0;
      const stop = () => {
        cancelAnimationFrame(id);
        this.wake.delete(stop);
        reject(new Dropped());
      };
      const step = (now: number) => {
        const t = Math.min(1, Math.max(0, (now - start) / ms));
        draw(curve(t));
        if (t < 1) return void (id = requestAnimationFrame(step));
        this.wake.delete(stop);
        resolve();
      };
      this.wake.add(stop);
      step(start);
    });
  }

  wait(ms: number): Promise<void> {
    return this.run(ms, () => {});
  }

  /** Waits for something else, but not when the gag is dropped. */
  until<T>(work: Promise<T>): Promise<T> {
    return new Promise((resolve, reject) => {
      if (this.dropped) return reject(new Dropped());
      const stop = () => {
        this.wake.delete(stop);
        reject(new Dropped());
      };
      this.wake.add(stop);
      work.then((value) => (this.wake.delete(stop), resolve(value)), (error: unknown) => (this.wake.delete(stop), reject(error)));
    });
  }

  /** Moves an actor from where she is. */
  move(actor: Actor, to: Partial<Place>, ms: number, curve: Ease = ease.out): Promise<void> {
    const from = { ...actor.at };
    return this.run(ms, (t) => {
      for (const key of Object.keys(to) as (keyof Place)[]) actor.at[key] = from[key] + ((to[key] ?? from[key]) - from[key]) * t;
    }, curve);
  }

  /** A jump: a straight line across and a real fall. `height` is above the higher end. */
  leap(actor: Actor, x: number, y: number, height: number, ms: number, turn = actor.at.turn): Promise<void> {
    const from = { ...actor.at };
    const top = Math.min(from.y, y) - height;
    const up = Math.sqrt(from.y - top);
    const down = Math.sqrt(y - top);
    const peak = up / (up + down || 1);
    return this.run(ms, (t) => {
      actor.at.x = from.x + (x - from.x) * t;
      actor.at.y = t < peak ? top + (from.y - top) * (1 - t / peak) ** 2 : top + (y - top) * ((t - peak) / (1 - peak || 1)) ** 2;
      actor.at.turn = from.turn + (turn - from.turn) * t;
    });
  }

  /**
   * Plays a take from `from` to `to` seconds, to its end by default. `each` gets the time in the take
   * for every picture on screen, so the page can move with her hands. Returns false when it did not load.
   */
  async take(actor: Actor, take: TakeId, { from = 0, to = lengthOf(take) - 0.6 / FPS, rate = 1, blend = false, each }: { from?: number; to?: number; rate?: number; blend?: boolean; each?: (time: number) => void } = {}): Promise<boolean> {
    const video = await actor.start(take, from, rate, blend);
    if (this.dropped) throw new Dropped();
    if (!video) return false;
    // A video can stall. The gag ends after twice its time in every case.
    const late = performance.now() + (((to - from) / rate) * 2 + 1) * 1000;
    await new Promise<void>((resolve, reject) => {
      let id = 0;
      const stop = () => {
        cancelAnimationFrame(id);
        this.wake.delete(stop);
        reject(new Dropped());
      };
      const step = () => {
        each?.(video.currentTime);
        if (video.currentTime < to && !video.ended && performance.now() < late) return void (id = requestAnimationFrame(step));
        this.wake.delete(stop);
        resolve();
      };
      this.wake.add(stop);
      step();
    });
    return true;
  }

  /**
   * Plays a loop for a number of its rounds and stops at the end of one, so the next take can follow. `each`
   * gets the pictures since the start, and `done` ends it at the end of the present round.
   */
  async rounds(actor: Actor, take: TakeId, rounds: number, { rate = 1, each, done }: { rate?: number; each?: (pictures: number) => void; done?: () => boolean } = {}): Promise<void> {
    const video = await actor.start(take, 0, rate);
    if (this.dropped) throw new Dropped();
    if (!video) return;
    const { frames, cycle = frames } = takeOf(take);
    const late = performance.now() + (((rounds * cycle) / FPS / rate) * 2 + 1) * 1000;
    let laps = 0;
    let last = 0;
    let goal = rounds * cycle;
    await new Promise<void>((resolve, reject) => {
      let id = 0;
      const stop = () => {
        cancelAnimationFrame(id);
        this.wake.delete(stop);
        reject(new Dropped());
      };
      const step = () => {
        const now = video.currentTime * FPS;
        if (now < last - frames / 2) laps += 1;
        last = now;
        const pictures = laps * frames + now;
        if (done?.()) goal = Math.min(goal, Math.ceil(pictures / cycle) * cycle);
        each?.(Math.min(pictures, goal));
        if (pictures < goal && performance.now() < late) return void (id = requestAnimationFrame(step));
        this.wake.delete(stop);
        resolve();
      };
      this.wake.add(stop);
      step();
    });
  }
}

export type Gag = (cut: Cut) => Promise<void>;

interface Run {
  readonly cut: Cut;
  readonly stage: Element;
  /** Settles when the gag has put everything back. */
  done: Promise<void>;
}
let running: Run | null = null;
let turn = 0;
/** Gags of the visitor that wait for an old one to clean up. */
let waiting = 0;
/** No gags under reduced motion or Save-Data: the still drawings stay. */
export function quiet(): boolean {
  const connection = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection;
  return prefersReducedMotion() || connection?.saveData === true;
}

function visible(stage: Element): boolean {
  const box = stage.getBoundingClientRect();
  return box.bottom > 0 && box.top < innerHeight && box.width > 0;
}

/** Plays a gag on a stage. `asked` says that the visitor caused it. Returns whether it ran to its end. */
export async function play(stage: Element, gag: Gag, asked = true): Promise<boolean> {
  if (document.hidden || quiet() || !visible(stage) || (!asked && (running || waiting))) return false;
  const mine = (turn += 1);
  if (running) {
    waiting += 1;
    running.cut.drop();
    // A gag that still loads its drawing cleans up when it has it. The new one does not wait for that.
    await Promise.race([running.done, new Promise((resolve) => setTimeout(resolve, 250))]);
    waiting -= 1;
    // The visitor did something newer while the old gag cleaned up.
    if (mine !== turn) return false;
  }
  const cut = new Cut();
  let ended = false;
  const work = gag(cut).then(
    () => void (ended = true),
    (error: unknown) => {
      if (!(error instanceof Dropped)) throw error;
    },
  );
  const run: Run = { cut, stage, done: work.catch(() => {}) };
  running = run;
  try {
    await work;
  } finally {
    if (running === run) running = null;
  }
  return ended;
}

export const busy = (): boolean => running !== null || waiting > 0;

if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => document.hidden && running?.cut.drop());
  addEventListener('scroll', () => running && !visible(running.stage) && running.cut.drop(), { passive: true });
}

/** Calls `enter` the first time a part of the page is well on screen. */
export function onFirstView(target: Element, enter: () => void, share = 0.55): void {
  const seen = new IntersectionObserver(
    ([entry]) => {
      const tall = entry.boundingClientRect.height > innerHeight;
      if (!entry.isIntersecting || (!tall && entry.intersectionRatio < share)) return;
      seen.disconnect();
      enter();
    },
    { threshold: [0.05, 0.3, share, 0.8] },
  );
  seen.observe(target);
}

/** Plays a gag once, the first time a part of the page is well on screen. It waits until no other gag plays. */
export function firstTurn(target: Element, stage: Element, gag: Gag, share?: number): void {
  const attempt = () => {
    if (busy() || document.hidden || !visible(stage)) return void setTimeout(attempt, 400);
    void play(stage, gag, false);
  };
  onFirstView(target, attempt, share);
}
