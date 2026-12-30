/**
 * A character on the page. The markup has a still drawing at the point where she stands
 * (`components/cast/Chibi.astro`); an actor draws the living one in its place and moves it from there.
 * Positions are CSS pixels from that point, so she scrolls with the page and never lags behind it.
 *
 * Actors are decoration: they take no pointer events and no focus. A gag moves them through a `Cut`
 * (`director.ts`), which stops every move at once when the gag is dropped.
 */
import { ART, STAND } from './art.gen';
import { Figure, MARGIN, load, type Effect } from './painter';
import { RIGS, type PoseId } from './rigs';

export interface Place {
  x: number;
  y: number;
  /** Radians. Positive turns clockwise. */
  turn: number;
  /** Stretch: 1 is the drawing. */
  wide: number;
  tall: number;
  alpha: number;
}

const REST: Place = { x: 0, y: 0, turn: 0, wide: 1, tall: 1, alpha: 1 };
const actors = new Set<Actor>();
let frame = 0;
let before = 0;

const screen = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      const actor = [...actors].find((a) => a.host === entry.target);
      if (actor) actor.onScreen = entry.isIntersecting;
    }
    wake();
  },
  { rootMargin: '300px' },
);

function wake(): void {
  if (frame || document.hidden || ![...actors].some((actor) => actor.live)) return;
  before = performance.now();
  frame = requestAnimationFrame(tick);
}

function tick(now: number): void {
  frame = 0;
  const seconds = Math.min(0.05, (now - before) / 1000);
  before = now;
  for (const actor of actors) if (actor.live) actor.advance(now / 1000, seconds);
  if (!document.hidden && [...actors].some((actor) => actor.live)) frame = requestAnimationFrame(tick);
}

if (typeof document !== 'undefined') document.addEventListener('visibilitychange', wake);

/** The font size of the host is her standing height, so the page can size her with any CSS length. */
const standOf = (host: HTMLElement): number => Number.parseFloat(getComputedStyle(host).fontSize);

export class Actor {
  readonly at: Place = { ...REST };
  readonly canvas = document.createElement('canvas');
  /** Mirrors her. The drawings look to the left, Gemini runs to the right. */
  flip = false;
  wind = 0;
  effect: Effect = 'none';
  amount = 0;
  /** Holds the springs still, for a freeze. */
  stiff = false;
  onScreen = true;
  private figure: Figure | null = null;
  private readonly target: CanvasRenderingContext2D;
  private readonly last = { x: 0, y: 0, vx: 0, vy: 0, turn: 0, speed: 0 };
  /** A squash that springs back by itself, on top of `at`. */
  private squash = 0;
  private squashSpeed = 0;
  private painted = 0;
  private hidden = false;
  private height: number;
  /** Her foot point in the canvas. */
  private readonly foot = { x: 0, y: 0 };

  constructor(readonly host: HTMLElement) {
    this.target = this.canvas.getContext('2d')!;
    this.height = standOf(host);
    this.flip = host.dataset.flip !== undefined;
    actors.add(this);
    screen?.observe(host);
  }

  get live(): boolean {
    return this.onScreen && !this.hidden && this.figure !== null;
  }

  /** Her standing height in CSS pixels. */
  get size(): number {
    return this.height;
  }

  /** Reads her size again, after a layout change. */
  measure(): void {
    this.height = standOf(this.host);
    this.fit();
  }

  /**
   * Changes the drawing. The first one replaces the still. A change comes with a small squash, so it
   * reads as one move. If a drawing does not load, she keeps the one she has.
   */
  async pose(pose: PoseId, pop = 0.9): Promise<void> {
    const image = await load(pose).catch(() => null);
    if (image) this.use(pose, image, pop);
  }

  /** The same for a drawing that is loaded already: no wait, so a run cycle keeps its beat. */
  use(pose: PoseId, image: HTMLImageElement, pop = 0): void {
    if (this.figure?.pose === pose) return;
    const old = this.figure;
    this.figure = new Figure(pose, image);
    old?.springs.forEach((spring, i) => {
      const next = this.figure?.springs[i];
      if (next) Object.assign(next, { angle: spring.angle * 0.5, speed: spring.speed * 0.5 });
    });
    this.fit();
    if (pop && old) this.squashSpeed -= pop * 5;
    if (!this.canvas.isConnected) {
      this.host.append(this.canvas);
      this.host.dataset.live = '';
    }
    this.advance(performance.now() / 1000, 0);
    wake();
  }

  get current(): PoseId | null {
    return this.figure?.pose ?? null;
  }

  /** A knock: positive stretches her, negative squashes her. Her hair and tail feel it too. */
  knock(strength: number): void {
    this.squashSpeed += strength * 9;
    this.figure?.kick(strength * 5);
  }

  show(on: boolean): void {
    this.hidden = !on;
    this.host.toggleAttribute('data-off', !on);
    if (on) wake();
  }

  /** Back to the still place, for the end of a gag. */
  reset(place: Partial<Place> = {}): void {
    Object.assign(this.at, REST, place);
    Object.assign(this, { wind: 0, effect: 'none', amount: 0, stiff: false });
    Object.assign(this.last, { x: this.at.x, y: this.at.y, vx: 0, vy: 0, turn: this.at.turn, speed: 0 });
    this.flip = this.host.dataset.flip !== undefined;
    wake();
  }

  remove(): void {
    actors.delete(this);
    screen?.unobserve(this.host);
    this.canvas.remove();
    delete this.host.dataset.live;
  }

  private fit(): void {
    if (!this.figure) return;
    const [w, h] = ART[this.figure.pose];
    const { foot } = RIGS[this.figure.pose];
    const k = this.height / STAND;
    const room = MARGIN * Math.max(w, h);
    const dpr = Math.min(devicePixelRatio || 1, 2);
    const wide = (w + room * 2) * k;
    const tall = (h + room * 2) * k;
    this.canvas.width = Math.round(wide * dpr);
    this.canvas.height = Math.round(tall * dpr);
    const fx = ((foot[0] / 10) * w + room) * k;
    const fy = ((foot[1] / 10) * h + room) * k;
    Object.assign(this.canvas.style, { width: `${wide}px`, height: `${tall}px`, left: '0', top: '0', transformOrigin: `${fx}px ${fy}px` });
    // A transform, so a new drawing does not count as a shift of the layout.
    Object.assign(this.foot, { x: fx, y: fy });
    this.painted = 0;
  }

  advance(time: number, seconds: number): void {
    const { figure, at, last } = this;
    if (!figure) return;
    if (seconds > 0) {
      const vx = (at.x - last.x) / seconds / this.height;
      const vy = (at.y - last.y) / seconds / this.height;
      const speed = (at.turn - last.turn) / seconds;
      const limit = (n: number) => Math.max(-45, Math.min(45, n));
      let ax = limit((vx - last.vx) / seconds);
      const ay = limit((vy - last.vy) / seconds + (speed - last.speed) * 2);
      if (this.flip) ax = -ax;
      const c = Math.cos(-at.turn);
      const s = Math.sin(-at.turn);
      Object.assign(last, { x: at.x, y: at.y, vx, vy, turn: at.turn, speed });
      if (!this.stiff) {
        const drag = Math.max(-1.4, Math.min(1.4, -vx * 0.22)) * (this.flip ? -1 : 1);
        figure.step({ ax: ax * c - ay * s, ay: ax * s + ay * c, turn: this.flip ? -at.turn : at.turn, wind: this.wind * (this.flip ? -1 : 1) + drag, time }, seconds);
      }
      for (let left = seconds; left > 0; left -= 1 / 120) {
        const dt = Math.min(1 / 120, left);
        this.squashSpeed += (-this.squash * 520 - this.squashSpeed * 17) * dt;
        this.squash += this.squashSpeed * dt;
      }
      this.squash = Math.max(-0.5, Math.min(0.5, this.squash));
    }
    const still = this.stiff && !this.amount;
    // At rest a breath needs 30 pictures a second and a move needs them all. Clay moves in steps.
    const calm = Math.abs(last.vx) + Math.abs(last.vy) < 0.01 && Math.abs(this.squashSpeed) < 0.05 && this.effect === 'none';
    const gap = this.effect === 'clay' ? 0.14 : calm ? 0.03 : 0;
    if (!this.painted || (!still && time - this.painted >= gap)) {
      const dpr = this.canvas.width / Number.parseFloat(this.canvas.style.width);
      figure.paint(this.target, (this.height / STAND) * dpr, this.effect, this.amount, time);
      this.painted = time;
    }
    const breath = this.stiff ? 0 : Math.sin(time * 2.1 + this.height) * 0.006;
    const tall = at.tall * (1 + this.squash + breath);
    const wide = at.wide * (1 - this.squash * 0.75 - breath * 0.6) * (this.flip ? -1 : 1);
    this.canvas.style.transform = `translate(${(at.x - this.foot.x).toFixed(2)}px, ${(at.y - this.foot.y).toFixed(2)}px) rotate(${at.turn.toFixed(4)}rad) scale(${wide.toFixed(4)}, ${tall.toFixed(4)})`;
    const alpha = at.alpha.toFixed(3);
    if (this.canvas.style.opacity !== alpha) this.canvas.style.opacity = alpha;
  }
}
