/**
 * A character on the page. The markup has the first picture of her take at the point where she stands
 * (`components/cast/Chibi.astro`); an actor plays the take in its place. Positions are CSS pixels from
 * that point, so she scrolls with the page and never lags behind it.
 *
 * All of her movement is drawn: an actor never bends or swaps a drawing. Gags (`director.ts`) choose
 * the take, and move the page with it. Actors take no pointer events and no focus.
 */
import { paint, able, type Effect } from './painter';
import { FPS, TAKES, type TakeId } from './takes.gen';

export interface Place {
  x: number;
  y: number;
  /** Radians. Positive turns clockwise. */
  turn: number;
  /** Her size: 1 is the size of the still. */
  size: number;
  alpha: number;
}

const REST: Place = { x: 0, y: 0, turn: 0, size: 1, alpha: 1 };
/** A take that takes longer to load comes too late for its gag. */
const LOAD_MS = 5000;

const actors = new Set<Actor>();
let frame = 0;

const screen = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver(
  (entries) => {
    for (const entry of entries) for (const actor of actors) if (actor.host === entry.target) actor.seen(entry.isIntersecting);
  },
  { rootMargin: '160px' },
);

function wake(): void {
  if (!frame && !document.hidden && [...actors].some((actor) => actor.live)) frame = requestAnimationFrame(tick);
}

function tick(now: number): void {
  frame = 0;
  for (const actor of actors) if (actor.live) actor.draw(now / 1000);
  wake();
}

if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    for (const actor of actors) actor.seen(actor.onScreen);
  });
}

export const takeUrl = (take: TakeId, still = false): string => `/media/cast/takes/${take}.${still ? 'webp' : 'mp4'}`;

/** The font size of the host is her standing height, so the page can size her with any CSS length. */
const standOf = (host: HTMLElement): number => Number.parseFloat(getComputedStyle(host).fontSize);

export class Actor {
  readonly at: Place = { ...REST };
  readonly canvas = document.createElement('canvas');
  /** Mirrors her. */
  flip: boolean;
  effect: Effect = 'none';
  amount = 0;
  onScreen = true;
  private readonly target: CanvasRenderingContext2D;
  private readonly videos = new Map<TakeId, Promise<HTMLVideoElement>>();
  private take: TakeId | null = null;
  private video: HTMLVideoElement | null = null;
  /** Her take waits: a freeze, or the turntable. */
  private held = false;
  private painted = -1;
  private hidden = false;
  private height: number;

  readonly host: HTMLElement;

  constructor(host: HTMLElement) {
    this.host = host;
    this.target = this.canvas.getContext('2d')!;
    this.height = standOf(host);
    this.flip = host.dataset.flip !== undefined;
    actors.add(this);
    screen?.observe(host);
  }

  get live(): boolean {
    return this.onScreen && !this.hidden && this.video !== null;
  }

  /** Her standing height in CSS pixels. */
  get size(): number {
    return this.height;
  }

  get current(): TakeId | null {
    return this.take;
  }

  /** CSS pixels for one pixel of the present take. */
  get unit(): number {
    return this.take ? this.height / TAKES[this.take].unit : 1;
  }

  /** The time in the present take, in seconds. */
  get time(): number {
    return this.video?.currentTime ?? 0;
  }

  measure(): void {
    this.height = standOf(this.host);
    this.fit();
  }

  /** Loads a take once. */
  load(take: TakeId): Promise<HTMLVideoElement> {
    const known = this.videos.get(take);
    if (known) return known;
    const video = document.createElement('video');
    Object.assign(video, { muted: true, playsInline: true, preload: 'auto', loop: TAKES[take].loop, src: takeUrl(take) });
    const ready = new Promise<HTMLVideoElement>((resolve, reject) => {
      const late = setTimeout(() => reject(new Error(`cast: ${take} did not load in ${LOAD_MS} ms`)), LOAD_MS);
      video.addEventListener('canplay', () => (clearTimeout(late), resolve(video)), { once: true });
      video.addEventListener('error', () => (clearTimeout(late), reject(new Error(`cast: ${take} did not load`))), { once: true });
    });
    this.videos.set(take, ready);
    ready.catch(() => this.videos.delete(take));
    return ready;
  }

  /**
   * Starts a take at `from` seconds. The old one stays in the picture until the new one has a frame, so
   * nothing flashes. Returns its video, or null when it did not load: then she keeps the old one.
   */
  async start(take: TakeId, from = 0, rate = 1): Promise<HTMLVideoElement | null> {
    const video = await this.load(take).catch(() => null);
    if (!video || !able()) return null;
    video.currentTime = from;
    video.playbackRate = rate;
    this.held = false;
    await video.play().catch(() => {});
    await shown(video);
    if (this.video !== video) this.video?.pause();
    this.take = take;
    this.video = video;
    this.fit();
    if (!this.canvas.isConnected) this.host.append(this.canvas);
    this.draw(performance.now() / 1000);
    this.host.dataset.live = '';
    this.seen(this.onScreen);
    return video;
  }

  /** How fast the present take plays. */
  rate(times: number): void {
    if (this.video) this.video.playbackRate = times;
  }

  /** Stops on a picture, or goes on. */
  hold(on: boolean): void {
    this.held = on;
    this.seen(this.onScreen);
  }

  /** Shows the picture at `time`: for a take that the visitor turns by hand. */
  seek(time: number): void {
    if (this.video && !this.video.seeking) this.video.currentTime = time;
    wake();
  }

  seen(on: boolean): void {
    this.onScreen = on;
    const { video } = this;
    if (!video) return;
    if (this.live && !this.held && !document.hidden) {
      if (video.paused && !video.ended) video.play().catch(() => {});
    } else video.pause();
    wake();
  }

  show(on: boolean): void {
    this.hidden = !on;
    this.host.toggleAttribute('data-off', !on);
    this.seen(this.onScreen);
  }

  reset(place: Partial<Place> = {}): void {
    Object.assign(this.at, REST, place);
    this.effect = 'none';
    this.amount = 0;
    this.flip = this.host.dataset.flip !== undefined;
    if (this.held) this.hold(false);
    wake();
  }

  remove(): void {
    actors.delete(this);
    screen?.unobserve(this.host);
    this.video?.pause();
    for (const video of this.videos.values()) video.then((v) => v.removeAttribute('src'), () => {});
    this.canvas.remove();
    delete this.host.dataset.live;
  }

  private fit(): void {
    if (!this.take) return;
    const { width, height, anchor } = TAKES[this.take];
    const { unit } = this;
    const dense = Math.min(devicePixelRatio || 1, 2);
    // Never more pixels than the take has.
    const share = Math.min(1, unit * dense);
    this.canvas.width = Math.round(width * share);
    this.canvas.height = Math.round(height * share);
    Object.assign(this.canvas.style, { width: `${width * unit}px`, height: `${height * unit}px`, transformOrigin: `${anchor[0] * unit}px ${anchor[1] * unit}px` });
    this.painted = -1;
  }

  draw(now: number): void {
    const { at, video, take } = this;
    if (!video || !take) return;
    if (video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && (video.currentTime !== this.painted || this.effect !== 'none')) {
      paint(this.target, video, this.effect, this.amount, now);
      this.painted = this.effect === 'none' ? video.currentTime : -1;
    }
    const { anchor } = TAKES[take];
    const x = at.x - anchor[0] * this.unit;
    const y = at.y - anchor[1] * this.unit;
    this.canvas.style.transform = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) rotate(${at.turn.toFixed(4)}rad) scale(${(at.size * (this.flip ? -1 : 1)).toFixed(4)}, ${at.size.toFixed(4)})`;
    const alpha = at.alpha.toFixed(3);
    if (this.canvas.style.opacity !== alpha) this.canvas.style.opacity = alpha;
  }
}

/** Waits until a video has a picture to show, but not for ever. */
function shown(video: HTMLVideoElement): Promise<void> {
  return new Promise((resolve) => {
    const late = setTimeout(resolve, 200);
    if ('requestVideoFrameCallback' in video) video.requestVideoFrameCallback(() => (clearTimeout(late), resolve()));
  });
}

/** How far the block of a push has moved at `time`, in pixels of the take. Between two pictures it moves on. */
export function edgeAt(take: 'claude-push' | 'gpt-push', time: number): number {
  const path: readonly number[] = TAKES[take].edge;
  const i = Math.min(path.length - 1, Math.max(0, (time * FPS) / 2));
  const low = Math.floor(i);
  return path[low] + ((path[low + 1] ?? path[low]) - path[low]) * (i - low);
}
