/**
 * A character on the page. The markup has the first picture of her take at the point where she stands
 * (`components/cast/Chibi.astro`); an actor plays the take in its place. Positions are CSS pixels from
 * that point, so she scrolls with the page and never lags behind it.
 *
 * All of her movement is drawn: an actor never bends or swaps a drawing. Residents (`resident.ts`) and
 * gags (`director.ts`) choose the take, and move the page with it. Actors take no pointer events and no focus.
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

export interface Take {
  readonly width: number;
  readonly height: number;
  readonly frames: number;
  readonly loop: boolean;
  readonly unit: number;
  readonly anchor: readonly [number, number];
  readonly path?: readonly number[];
  readonly cycle?: number;
  readonly air?: readonly [number, number];
  readonly edge?: readonly number[];
  readonly bar?: readonly number[];
  readonly sweep?: readonly number[];
  readonly card?: readonly (readonly number[])[];
  readonly cast?: Readonly<Record<string, number>>;
  readonly ends?: Readonly<Record<string, number>>;
}

const REST: Place = { x: 0, y: 0, turn: 0, size: 1, alpha: 1 };
/** A take that takes longer to load comes too late for its gag. */
const LOAD_MS = 5000;
/** One plays, one waits for its turn, and two stay ready. A browser allows only a few dozen players on a page. */
const PLAYERS = 4;
/** How long the old drawing stays under the new one when their poses differ a little. */
const BLEND_MS = 110;
/** Off screen for this long, she keeps the player of her present take only. */
const REST_MS = 4000;

export const takeOf = (id: TakeId): Take => TAKES[id];
export const isTake = (id: string): id is TakeId => id in TAKES;
/** The length of a take in seconds. */
export const lengthOf = (id: TakeId): number => TAKES[id].frames / FPS;

/** A value between two pictures of a list, at `at` pictures from its start. */
export function along(list: readonly number[], at: number): number {
  const i = Math.min(list.length - 1, Math.max(0, at));
  const low = Math.floor(i);
  return list[low] + ((list[low + 1] ?? list[low]) - list[low]) * (i - low);
}

/** How far the block of a push has moved at `time`, in pixels of the take. */
export const edgeAt = (id: TakeId, time: number): number => along(takeOf(id).edge ?? [0], (time * FPS) / 2);

export const takeUrl = (take: TakeId, still = false): string => `/media/cast/takes/${take}.${still ? 'webp' : 'mp4'}`;

const files = new Map<TakeId, Promise<string>>();
/** Gets the file of a take once for the whole page, so a player never waits for the network in the middle of a movement. */
export function fetchTake(take: TakeId): Promise<string> {
  const known = files.get(take);
  if (known) return known;
  const file = fetch(takeUrl(take)).then(async (answer) => {
    if (!answer.ok) throw new Error(`cast: ${take} answered ${answer.status}`);
    return URL.createObjectURL(await answer.blob());
  });
  files.set(take, file);
  file.catch(() => files.delete(take));
  return file;
}

const actors = new Set<Actor>();
/** Called before the actors draw, so that everything that moves them runs in the same picture. */
const movers = new Set<(now: number) => void>();
let frame = 0;

const screen = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver(
  (entries) => {
    for (const entry of entries) for (const actor of actors) if (actor.host === entry.target) actor.seen(entry.isIntersecting);
  },
  { rootMargin: '160px' },
);

function wake(): void {
  if (!frame && !document.hidden && (movers.size > 0 || [...actors].some((actor) => actor.live))) frame = requestAnimationFrame(tick);
}

function tick(now: number): void {
  frame = 0;
  for (const move of movers) move(now);
  for (const actor of actors) if (actor.live) actor.draw(now / 1000);
  wake();
}

/** Runs `move` before each picture until it is taken away again. */
export function everyFrame(move: (now: number) => void): () => void {
  movers.add(move);
  wake();
  return () => void movers.delete(move);
}

if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    for (const actor of actors) actor.seen(actor.onScreen);
    wake();
  });
}

/** The font size of the host is her standing height, so the page can size her with any CSS length. */
const standOf = (host: HTMLElement): number => Number.parseFloat(getComputedStyle(host).fontSize);

interface Player {
  readonly video: HTMLVideoElement;
  take: TakeId | null;
  ready: Promise<HTMLVideoElement>;
  used: number;
}

export class Actor {
  readonly at: Place = { ...REST };
  readonly canvas = document.createElement('canvas');
  /** Mirrors her. */
  flip: boolean;
  effect: Effect = 'none';
  amount = 0;
  onScreen = true;
  /** Nothing of her shows below this line, in pixels from her host: she comes up from behind an edge. */
  sill: number | null = null;
  private readonly target: CanvasRenderingContext2D;
  private readonly players: Player[] = [];
  private take: TakeId | null = null;
  private video: HTMLVideoElement | null = null;
  /** Her take waits: a freeze, or the turntable. */
  private held = false;
  private painted = -1;
  private hidden = false;
  private height: number;
  private uses = 0;
  private resting = 0;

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

  /** CSS pixels for one pixel of a take: of the present one, or of another. */
  unitOf(take: TakeId): number {
    return this.height / TAKES[take].unit;
  }

  get unit(): number {
    return this.take ? this.unitOf(this.take) : 1;
  }

  /** The time in the present take, in seconds. */
  get time(): number {
    return this.video?.currentTime ?? 0;
  }

  measure(): void {
    this.height = standOf(this.host);
    this.fit();
  }

  /** Puts a take in a player that is free. */
  load(take: TakeId): Promise<HTMLVideoElement> {
    this.uses += 1;
    const known = this.players.find((player) => player.take === take);
    if (known) {
      known.used = this.uses;
      return known.ready;
    }
    const free = this.players.length < PLAYERS ? null : this.players.filter(({ video }) => video !== this.video).sort((a, b) => a.used - b.used)[0];
    const video = free?.video ?? document.createElement('video');
    video.pause();
    Object.assign(video, { muted: true, playsInline: true, preload: 'auto', loop: TAKES[take].loop });
    const ready = fetchTake(take).then((file) => new Promise<HTMLVideoElement>((resolve, reject) => {
      const late = setTimeout(() => reject(new Error(`cast: ${take} did not load in ${LOAD_MS} ms`)), LOAD_MS);
      video.addEventListener('canplay', () => (clearTimeout(late), resolve(video)), { once: true });
      video.addEventListener('error', () => (clearTimeout(late), reject(new Error(`cast: ${take} did not load`))), { once: true });
      video.src = file;
      video.load();
    }));
    const player: Player = { video, take, ready, used: this.uses };
    if (free) this.players.splice(this.players.indexOf(free), 1);
    this.players.push(player);
    ready.catch(() => {
      if (player.take === take) player.take = null;
    });
    return ready;
  }

  /**
   * Starts a take at `from` seconds. The old one stays in the picture until the new one has a frame, so
   * nothing flashes. With `blend` the old drawing goes out softly, for two poses that are not quite the same.
   * Returns its video, or null when it did not load: then she keeps the old one.
   */
  async start(take: TakeId, from = 0, rate = 1, blend = false): Promise<HTMLVideoElement | null> {
    const video = await this.load(take).catch(() => null);
    if (!video || !able()) return null;
    const there = video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && !video.seeking && !video.ended && Math.abs(video.currentTime - from) < 0.012;
    if (!there) video.currentTime = from;
    video.playbackRate = rate;
    this.held = false;
    const going = video.play().catch(() => {});
    if (!there) {
      await going;
      await shown(video);
    }
    const old = this.video;
    if (blend && this.take && this.live) this.ghost();
    this.take = take;
    this.video = video;
    this.fit();
    if (!this.canvas.isConnected) this.host.append(this.canvas);
    this.draw(performance.now() / 1000);
    this.host.dataset.live = '';
    this.seen(this.onScreen);
    if (old && old !== video) {
      old.pause();
      old.currentTime = 0;
    }
    return video;
  }

  /** A copy of the present drawing that goes out over the next one. */
  private ghost(): void {
    const copy = this.canvas.cloneNode() as HTMLCanvasElement;
    copy.getContext('2d')?.drawImage(this.canvas, 0, 0);
    this.canvas.before(copy);
    copy.animate([{ opacity: Number(this.canvas.style.opacity || 1) }, { opacity: 0 }], { duration: BLEND_MS, easing: 'linear' }).finished.catch(() => {}).then(() => copy.remove());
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
    if (this.video && !this.video.seeking && Math.abs(this.video.currentTime - time) > 0.5 / FPS) this.video.currentTime = time;
    wake();
  }

  seen(on: boolean): void {
    this.onScreen = on;
    clearTimeout(this.resting);
    if (!on) this.resting = window.setTimeout(() => this.release(({ video }) => video !== this.video), REST_MS);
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

  get shown(): boolean {
    return !this.hidden;
  }

  reset(place: Partial<Place> = {}): void {
    Object.assign(this.at, REST, place);
    this.effect = 'none';
    this.amount = 0;
    this.sill = null;
    this.flip = this.host.dataset.flip !== undefined;
    if (this.held) this.hold(false);
    wake();
  }

  remove(): void {
    actors.delete(this);
    screen?.unobserve(this.host);
    clearTimeout(this.resting);
    this.release(() => true);
    this.canvas.remove();
    delete this.host.dataset.live;
  }

  /** Gives players back to the browser. */
  private release(which: (player: Player) => boolean): void {
    for (const player of this.players.filter(which)) {
      this.players.splice(this.players.indexOf(player), 1);
      player.video.pause();
      player.video.removeAttribute('src');
      player.video.load();
    }
  }

  private fit(): void {
    if (!this.take) return;
    const { width, height, anchor } = TAKES[this.take];
    const { unit } = this;
    const dense = Math.min(devicePixelRatio || 1, 2);
    // Never more pixels than the take has.
    const share = Math.min(1, unit * dense);
    const [wide, tall] = [Math.round(width * share), Math.round(height * share)];
    if (this.canvas.width !== wide || this.canvas.height !== tall) Object.assign(this.canvas, { width: wide, height: tall });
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
    const { anchor, height } = TAKES[take];
    const { unit, canvas } = this;
    const x = at.x - anchor[0] * unit;
    const y = at.y - anchor[1] * unit;
    canvas.style.transform = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) rotate(${at.turn.toFixed(4)}rad) scale(${(at.size * (this.flip ? -1 : 1)).toFixed(4)}, ${at.size.toFixed(4)})`;
    const alpha = at.alpha.toFixed(3);
    if (canvas.style.opacity !== alpha) canvas.style.opacity = alpha;
    const cover = this.sill === null ? 0 : Math.max(0, y + height * unit - this.sill);
    const clip = cover > 0 ? `inset(-50% -50% ${cover.toFixed(1)}px -50%)` : '';
    if (canvas.style.clipPath !== clip) canvas.style.clipPath = clip;
  }
}

/** Waits until a video has a picture to show, but not for ever. */
function shown(video: HTMLVideoElement): Promise<void> {
  return new Promise((resolve) => {
    const late = setTimeout(resolve, 200);
    if ('requestVideoFrameCallback' in video) video.requestVideoFrameCallback(() => (clearTimeout(late), resolve()));
  });
}
