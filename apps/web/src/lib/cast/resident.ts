/**
 * A character who lives on the edges of a part of the page. She breathes, looks at the pointer, strolls from
 * card to card, sits down and jumps, and the cards give way under her feet (`ledge.ts`). She goes to the card
 * that the visitor points at. She keeps away from the others (`crowd.ts`), until a scene asks for her: then
 * she walks to her mark and waits there (`lend`).
 *
 * Every movement ends on her neutral drawing, so nothing about her ever cuts or fades.
 */
import type { CastId } from '../../data/episodes';
import { Actor, everyFrame, takeOf } from './actor';
import { crossed, crowd, roomy, type Body } from './crowd';
import { Cut, Dropped, quiet } from './director';
import { Ledge } from './ledge';
import { hop, moveOf, rise, sit, trot, TROT_FROM } from './moves';
import type { TakeId } from './takes.gen';

export type Habit = 'stroll' | 'hop' | 'sit';

/** A place on an edge: which one, and where on it, from 0 at its left end to 1 at its right end. */
export interface Spot {
  readonly on: HTMLElement;
  readonly share: number;
}

export interface Life {
  readonly who: CastId;
  /** The edges she may stand on, from left to right. */
  readonly edges: () => readonly HTMLElement[];
  /** The box that she and the others of a scene are placed in. Without it, the one that the markup has her in. */
  readonly box?: HTMLElement;
  /** Where she comes up first. */
  readonly home: () => Spot;
  /** What she does by herself. The more often a habit is in the list, the more often she does it. */
  readonly habits?: readonly Habit[];
  /** She does not walk nearer than this to the end of an edge, in standing heights. */
  readonly margin?: number;
}

/** How near the pointer has to be before she looks at it, in standing heights. */
const SEES = 3.4;
const IDLE_MS = [1800, 4200] as const;
const between = (low: number, high: number) => low + Math.random() * (high - low);
const pickOne = <T>(list: readonly T[]): T | undefined => list[Math.floor(Math.random() * list.length)];

let pointer: { x: number; y: number; at: number } | null = null;
if (typeof document !== 'undefined') {
  document.addEventListener('pointermove', ({ clientX: x, clientY: y, pointerType }) => (pointer = pointerType === 'mouse' ? { x, y, at: performance.now() } : null), { passive: true });
}

export class Resident {
  readonly actor: Actor;
  readonly life: Life;
  private spot: Spot;
  private cut = new Cut();
  /** She only waits, so something new can start at once. */
  private idle = false;
  private wish: ((cut: Cut) => Promise<void>) | null = null;
  private borrower: ((giveBack: () => void) => void) | null = null;
  private near = false;
  private wakeUp: (() => void) | null = null;
  private here = false;
  private gone = false;

  constructor(host: HTMLElement, life: Life) {
    this.actor = new Actor(host);
    this.life = life;
    this.spot = life.home();
    new IntersectionObserver(([entry]) => {
      this.near = entry.isIntersecting;
      if (this.near) this.wakeUp?.();
      else if (this.idle) this.cut.drop();
    }, { rootMargin: '40px' }).observe(host.parentElement ?? host);
    document.addEventListener('visibilitychange', () => (document.hidden ? this.idle && this.cut.drop() : this.wakeUp?.()));
    void this.live();
  }

  // ── where she is ──

  /** The middle of her feet at a spot, from her host, on the edge as it is now. */
  place(wanted: Spot = this.spot): { x: number; y: number } {
    const spot = this.there(wanted);
    const from = this.actor.host.getBoundingClientRect();
    const box = spot.on.getBoundingClientRect();
    const ledge = Ledge.of(spot.on);
    const left = box.left - from.left;
    return { x: left + box.width * spot.share, y: box.top - from.top - ledge.lift + ledge.sag(spot.share) };
  }

  /** A tab can take an edge away while she is on her way to it. Then it is the one that is there now. */
  private there(spot: Spot): Spot {
    return spot.on.offsetWidth ? spot : this.spotAt(this.actor.at.x);
  }

  /** The same place on the page, for the others. */
  private body(spot: Spot = this.spot): Body {
    const box = spot.on.getBoundingClientRect();
    return { x: box.left + scrollX + box.width * spot.share, y: box.top + scrollY, size: this.actor.size };
  }

  get at(): Spot {
    return this.spot;
  }

  get x(): number {
    return this.actor.at.x;
  }

  /** Whether she is on the page and free. */
  get free(): boolean {
    return this.here && this.idle && !this.borrower;
  }

  /** Whether she leads her own life. She can sit or walk then, and does a wish when she is done. */
  get home(): boolean {
    return this.here && !this.borrower;
  }

  private settle(wanted: Spot): void {
    const spot = this.there(wanted);
    if (this.spot.on !== spot.on) Ledge.of(this.spot.on).leave(this);
    this.spot = spot;
    Ledge.of(spot.on).hold(this, spot.share);
    crowd.put(this, this.body(spot));
  }

  /** Keeps her on her edge, also when the edge moves. */
  readonly stay = (): void => void Object.assign(this.actor.at, this.place());

  /** Puts her at `x` on the edge below it, or on the nearest one. */
  readonly stand = (x: number): void => {
    const spot = this.spotAt(x);
    this.settle({ on: spot.on, share: Math.min(1, Math.max(0, spot.share)) });
    Object.assign(this.actor.at, { x, y: this.place().y });
  };

  private edges(): readonly HTMLElement[] {
    return this.life.edges().filter((edge) => edge.offsetWidth > 0);
  }

  // ── her life ──

  private async live(): Promise<void> {
    const { actor } = this;
    const start = actor.host.dataset.take as TakeId | undefined;
    if (start) {
      if (!(await actor.start(start))) return this.quit();
      // The markup placed her still. From here on the page places her itself, from the corner of its box.
      Object.assign(actor.host.style, { left: '0', top: '0', right: 'auto', bottom: 'auto' });
      this.life.box?.append(actor.host);
    }
    this.stay();
    // In this same picture, or she would show at the corner for a moment.
    actor.draw(performance.now() / 1000);
    while (!this.gone) {
      if (!this.near || document.hidden || quiet()) await new Promise<void>((resolve) => (this.wakeUp = resolve));
      this.wakeUp = null;
      this.cut = new Cut();
      try {
        if (!this.here) await this.arrive(this.cut);
        else if (this.borrower) await this.serve();
        else if (this.wish) {
          const { wish } = this;
          this.wish = null;
          await wish(this.cut);
        } else await this.habit(this.cut);
      } catch (error) {
        if (!(error instanceof Dropped)) throw error;
      }
      this.idle = false;
    }
  }

  /** She was not on the page: she jumps up from behind her edge. One whom the markup placed is there already. */
  private async arrive(cut: Cut): Promise<void> {
    const { actor } = this;
    this.spot = this.life.home();
    if (actor.host.dataset.take) {
      this.settle(this.spot);
      this.here = true;
      return;
    }
    actor.show(false);
    await actor.load(moveOf(this.life.who, 'hop')).catch(() => null);
    crowd.put(this, this.body());
    actor.show(true);
    await rise(cut, actor, this.life.who, () => this.place(), () => (this.settle(this.spot), Ledge.of(this.spot.on).hit(this.spot.share, 1)));
    this.here = true;
  }

  private async habit(cut: Cut): Promise<void> {
    // After a scene the two part again.
    const close = !roomy(this.body(), crowd.others(this));
    await this.rest(cut, close ? between(500, 1100) : between(...IDLE_MS));
    const { habits = ['stroll', 'stroll', 'stroll', 'sit', 'hop'] } = this.life;
    const what = close ? 'stroll' : pickOne(habits);
    if (what === 'sit') await this.sitDown(cut, between(3, 7));
    else if (what === 'hop') await this.jump(cut);
    else if (what === 'stroll') {
      const goal = this.somewhere();
      if (goal) await this.go(cut, goal);
    }
  }

  /** Breathes on the spot, and looks at a pointer that comes near. */
  private async rest(cut: Cut, ms: number): Promise<void> {
    const { actor, life } = this;
    const until = performance.now() + ms;
    const stop = everyFrame(this.stay);
    this.idle = true;
    try {
      if (actor.current !== moveOf(life.who, 'idle')) await cut.take(actor, moveOf(life.who, 'idle'), { to: 0 });
      while (performance.now() < until || this.watched()) {
        if (this.watched()) await this.watch(cut);
        else await cut.wait(120);
      }
    } finally {
      stop();
      this.idle = false;
    }
  }

  private watched(): boolean {
    if (!pointer || performance.now() - pointer.at > 1500) return false;
    const box = this.actor.host.getBoundingClientRect();
    const { x, y } = this.actor.at;
    return Math.hypot(pointer.x - box.left - x, pointer.y - box.top - y + this.actor.size / 2) < this.actor.size * SEES;
  }

  /** Her head follows the pointer: the visitor turns the take by hand. */
  private async watch(cut: Cut): Promise<void> {
    const { actor, life } = this;
    const take = moveOf(life.who, 'look');
    const [left, front, right] = takeOf(take).sweep ?? [0, 0, 0];
    const video = await actor.start(take, front, 1, true);
    if (cut.over) throw new Dropped();
    if (!video) return;
    actor.hold(true);
    let turn = 0;
    try {
      let before = performance.now();
      for (;;) {
        const seen = this.watched() && pointer;
        const box = actor.host.getBoundingClientRect();
        const goal = seen ? Math.max(-1, Math.min(1, (seen.x - box.left - actor.at.x) / (actor.size * 1.9))) : 0;
        await cut.wait(1);
        const now = performance.now();
        turn += (goal - turn) * (1 - Math.exp(-(now - before) / 95));
        before = now;
        actor.seek(turn < 0 ? front + (front - left) * turn : front + (right - front) * turn);
        if (!seen && Math.abs(turn) < 0.03) break;
      }
    } finally {
      actor.hold(false);
    }
    await cut.take(actor, moveOf(life.who, 'idle'), { to: 0, blend: true });
  }

  /** A free place to stroll to: not near anybody, and nobody on the way. */
  private somewhere(): Spot | null {
    const others = crowd.others(this);
    const from = this.body();
    const margin = (this.life.margin ?? 0.3) * this.actor.size;
    const goals: Spot[] = [];
    for (const on of this.edges()) {
      const { left, right, width } = on.getBoundingClientRect();
      for (const share of [0.25, 0.5, 0.75]) {
        if (left + width * share < margin || right - width * (1 - share) > innerWidth - margin) continue;
        const spot = { on, share };
        const body = this.body(spot);
        if (Math.abs(body.x - from.x) < this.actor.size * 0.5 || Math.abs(body.x - from.x) > this.actor.size * 7) continue;
        if (roomy(body, others) && !crossed(from, body, others)) goals.push(spot);
      }
    }
    return pickOne(goals) ?? null;
  }

  // ── what she can do ──

  /** Goes to a spot: on foot along a row, with a jump when it is near or on another height. */
  async go(cut: Cut, spot: Spot, haste = 1): Promise<void> {
    const { actor, life } = this;
    const [from, to] = [this.place(), this.place(spot)];
    const far = Math.abs(to.x - from.x);
    if (far < actor.size * 0.08 && Math.abs(to.y - from.y) < 4) return;
    crowd.put(this, this.body(spot));
    if (far < actor.size * TROT_FROM || Math.abs(to.y - from.y) > actor.size * 0.2) return this.jump(cut, spot);
    await trot(cut, actor, life.who, to.x, this.stand, () => Ledge.of(this.spot.on).hit(this.spot.share, 0.16), haste);
    this.settle(spot);
    this.stay();
  }

  /** Jumps on the spot or to another one. Her edge springs back as she leaves and gives way as she lands. */
  async jump(cut: Cut, spot: Spot = this.spot, { skip = 0, rate = 1.15 }: { skip?: number; rate?: number } = {}): Promise<void> {
    const from = this.spot;
    await hop(cut, this.actor, this.life.who, {
      from: () => this.place(from),
      to: () => this.place(spot),
      off: () => {
        Ledge.of(from.on).hit(from.share, 0.45);
        Ledge.of(from.on).leave(this);
      },
      on: () => {
        this.settle(spot);
        Ledge.of(spot.on).hit(spot.share, 1);
      },
      skip,
      rate,
    });
    this.settle(spot);
  }

  async sitDown(cut: Cut, seconds: number): Promise<void> {
    await sit(cut, this.actor, this.life.who, seconds, this.stay, () => this.borrower !== null || this.wish !== null);
  }

  // ── what others want from her ──

  /** Asks her for something. She does it as soon as she stands on both feet, and forgets an older wish. */
  ask(wish: (cut: Cut) => Promise<void>): void {
    this.wish = wish;
    if (this.idle) this.cut.drop();
  }

  /** Comes to an edge, if nobody is there. */
  come(on: HTMLElement): void {
    if (this.spot.on === on) return;
    const others = crowd.others(this);
    const from = this.body();
    const spots = [0.5, 0.3, 0.7].map((share): Spot => ({ on, share })).filter((spot) => roomy(this.body(spot), others) && !crossed(from, this.body(spot), others));
    if (spots[0]) this.ask((cut) => this.go(cut, spots[0], 1.3));
  }

  /** Takes her out of her own life for a scene. She is free when she stands; call the answer to let her go again. */
  lend(): Promise<() => void> {
    return new Promise((resolve) => {
      this.borrower = resolve;
      if (this.idle) this.cut.drop();
      this.wakeUp?.();
    });
  }

  private async serve(): Promise<void> {
    const { borrower } = this;
    await new Promise<void>((back) => borrower?.(() => {
      this.borrower = null;
      back();
    }));
  }

  /** She stands there and breathes until the answer is called: for a scene that waits for the other one. */
  wait(): () => void {
    void this.actor.start(moveOf(this.life.who, 'idle'));
    return everyFrame(this.stay);
  }

  /** The spot on her edges at `x`. */
  spotAt(x: number): Spot {
    const from = this.actor.host.getBoundingClientRect();
    let best: Spot = this.spot;
    let least = Infinity;
    for (const on of this.edges()) {
      const box = on.getBoundingClientRect();
      const share = (x - (box.left - from.left)) / box.width;
      const far = Math.max(-share, share - 1, 0) * box.width;
      if (far < least) [best, least] = [{ on, share }, far];
    }
    return best;
  }

  /** Where she is after a scene. */
  putAt(spot: Spot): void {
    this.settle(spot);
    this.stay();
  }

  private quit(): void {
    this.gone = true;
    crowd.drop(this);
    this.actor.remove();
  }
}

/** The nearest free one of them goes to the edge that the pointer is on. When all are busy, the first one that is done. */
export function followPointer(parent: HTMLElement, edges: () => readonly HTMLElement[], residents: readonly Resident[]): void {
  let wanted: HTMLElement | undefined;
  let timer = 0;
  const call = () => {
    clearTimeout(timer);
    const edge = wanted;
    if (!edge || residents.some(({ at }) => at.on === edge)) return;
    const middle = edge.getBoundingClientRect().left + edge.offsetWidth / 2;
    const far = ({ actor }: Resident) => Math.abs(actor.host.getBoundingClientRect().left + actor.at.x - middle);
    const [nearest] = residents.filter((one) => one.free).sort((a, b) => far(a) - far(b));
    nearest?.come(edge);
    timer = window.setTimeout(call, 900);
  };
  parent.addEventListener('pointerover', (event) => {
    if (event.pointerType !== 'mouse') return;
    const edge = edges().find((el) => el.contains(event.target as Node));
    if (edge === wanted) return;
    wanted = edge;
    call();
  });
  parent.addEventListener('pointerleave', () => (wanted = undefined));
}
