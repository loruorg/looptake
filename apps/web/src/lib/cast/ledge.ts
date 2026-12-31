/**
 * An edge of the page that the characters stand on. It is a board on springs: it sinks a little under
 * their weight, tips to the side where they stand, answers each step and swings out after a landing. It
 * moves the picture of the element only (`translate` and `rotate`), never the layout.
 */
import { everyFrame } from './actor';

/** Springs that swing about once and stop, in units of one second. */
const STIFF = 210;
const DAMP = 15;
/** A narrow card moves more than a wide one. This is the width that moves as the numbers here say. */
const WIDE = 170;
/** Above this width only its height moves: a tilt would make its text shimmer. */
const TILTS_BELOW = 420;

export interface Board {
  /** How far it is down in pixels, how far it is turned in degrees, and how fast both change. */
  y: number;
  turn: number;
  down: number;
  spin: number;
}

/** Moves a board on by `seconds` under a steady `weight` (pixels) and `tip` (degrees). */
export function swing(board: Board, weight: number, tip: number, seconds: number): Board {
  // Small steps, so a slow picture does not throw it off.
  const steps = Math.max(1, Math.ceil(seconds / 0.008));
  const dt = seconds / steps;
  let { y, turn, down, spin } = board;
  for (let i = 0; i < steps; i += 1) {
    down += ((weight - y) * STIFF - down * DAMP) * dt;
    spin += ((tip - turn) * STIFF - spin * DAMP) * dt;
    y += down * dt;
    turn += spin * dt;
  }
  return { y, turn, down, spin };
}

const ledges = new WeakMap<Element, Ledge>();

export class Ledge {
  readonly el: HTMLElement;
  private board: Board = { y: 0, turn: 0, down: 0, spin: 0 };
  /** Who stands on it, and where: 0 is its left end, 1 its right end. */
  private readonly loads = new Map<object, number>();
  private stop: (() => void) | null = null;
  private before = 0;
  private width: number;

  static of(el: HTMLElement): Ledge {
    let ledge = ledges.get(el);
    if (!ledge) ledges.set(el, (ledge = new Ledge(el)));
    return ledge;
  }

  private constructor(el: HTMLElement) {
    this.el = el;
    this.width = el.offsetWidth;
  }

  private get give(): number {
    return Math.min(1.25, Math.max(0.35, WIDE / Math.max(1, this.width)));
  }

  /** Someone stands at `share` of its width. */
  hold(who: object, share: number): void {
    if (this.loads.get(who) === share) return;
    this.loads.set(who, share);
    this.wake();
  }

  leave(who: object): void {
    if (this.loads.delete(who)) this.wake();
  }

  /** A foot, a landing or a push. `force` 1 is a landing after a jump. */
  hit(share: number, force: number): void {
    this.board.down += 150 * force * this.give;
    this.board.spin += (share - 0.5) * 60 * force * this.give;
    this.wake();
  }

  /** How far its top is below its place in the layout, at `share` of its width. */
  sag(share: number): number {
    return this.board.y + (share - 0.5) * this.width * Math.tan((this.board.turn * Math.PI) / 180);
  }

  /** How far the box that the browser measures starts below its place in the layout. */
  get lift(): number {
    return this.board.y - (Math.abs(Math.sin((this.board.turn * Math.PI) / 180)) * this.width) / 2;
  }

  private wake(): void {
    if (this.stop) return;
    this.width = this.el.offsetWidth;
    this.before = performance.now();
    this.stop = everyFrame((now) => this.step(now));
  }

  private step(now: number): void {
    const seconds = Math.min(0.05, Math.max(0, now - this.before) / 1000);
    this.before = now;
    const tilts = this.width < TILTS_BELOW;
    let weight = 0;
    let tip = 0;
    for (const share of this.loads.values()) {
      weight += 2.2 * this.give;
      tip += (share - 0.5) * 1.3 * this.give;
    }
    this.board = swing(this.board, weight, tilts ? tip : 0, seconds);
    if (!tilts) Object.assign(this.board, { turn: 0, spin: 0 });
    const { y, turn, down, spin } = this.board;
    const still = Math.abs(down) + Math.abs(spin) < 0.4 && Math.abs(y - weight) < 0.05 && Math.abs(turn - (tilts ? tip : 0)) < 0.02;
    const { style } = this.el;
    if (still && !this.loads.size) {
      this.board = { y: 0, turn: 0, down: 0, spin: 0 };
      style.removeProperty('translate');
      style.removeProperty('rotate');
    } else {
      style.translate = `0 ${y.toFixed(2)}px`;
      style.rotate = `${turn.toFixed(3)}deg`;
    }
    if (!still) return;
    this.stop?.();
    this.stop = null;
  }
}
