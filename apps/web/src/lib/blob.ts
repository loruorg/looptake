/**
 * Loopy, the mascot: a soft black dome with a white face.
 *
 * `<lt-blob>` is a custom element so the same mascot runs on static pages and inside React
 * islands. One shared rAF loop drives every blob on the page and stops when none is visible.
 *
 * Attributes (each one is also a property):
 *   mood      idle | happy | think | work | sleep | wow | sad | party   (default idle)
 *   party     rainbow party mode on top of any mood
 *   size      pixels (default 120)
 *   color     body colour (default var(--lt-blob, #09090b); the face is var(--lt-blob-face, #fff))
 *   still     a static pose (also forced by prefers-reduced-motion); party is a still rainbow
 *   track     eyes follow the pointer
 *   reaction  plays that reaction each time the attribute is set (same values as `react()`)
 *
 * Methods:
 *   react(kind)   one-off reaction: hop | spin | flip | wave | melt | peek | wow | party.
 *                 `party` is 3 s of party mode with a confetti burst. A reaction asked for during
 *                 another one plays after it.
 *   jump()        same as react('hop')
 *   poke(s)       squish, strength 0..1
 *   wiggle(s)     shake side to side, strength 0..1
 *
 * Behaviour: pops in with a spring when it first scrolls into view, blinks, breathes, wobbles,
 * morphs its face between moods, does random tricks, jiggles on fast scroll, leans in on hover,
 * squashes on press, stretches when dragged, hops on click (confetti in party mode), and falls
 * asleep after 25 s without input.
 */

export type Mood = 'idle' | 'happy' | 'think' | 'work' | 'sleep' | 'wow' | 'sad' | 'party';
export type Reaction = 'hop' | 'spin' | 'flip' | 'wave' | 'melt' | 'peek' | 'wow' | 'party';

const TAU = Math.PI * 2;
const NS = 'http://www.w3.org/2000/svg';
const SLEEP_AFTER = 25;
/** Party sway and rainbow cycles per second. */
const PARTY_HZ = 1;
/** How long `react('party')` keeps party mode on, in seconds. */
const PARTY_FOR = 3.2;

/**
 * The resting outline: 24 points at equal angles around (0, CENTER_Y), clockwise from the top.
 * The floor is y = 0, the dome is wider at the base and its peak sits right of centre.
 */
const OUTLINE: ReadonlyArray<readonly [number, number]> = [
  [0, -95.8], [14, -96.9], [29, -94.7], [42.4, -86.9], [52.8, -75], [58, -60],
  [59.8, -44.5], [59.9, -28.5], [56.3, -12.8], [41.4, -5.7], [26.8, -1.8], [12.9, -0.3],
  [0, 0], [-12.7, -0.6], [-26.7, -1.8], [-41.4, -5.7], [-56.1, -12.9], [-58.9, -28.7],
  [-54.8, -44.5], [-48.8, -57.6], [-42.2, -68.9], [-34.5, -79], [-24.5, -86.9], [-12.9, -92.8],
];
const N = OUTLINE.length;
const CENTER_Y = -44.5;
const ANGLE = OUTLINE.map((_, i) => -Math.PI / 2 + (i / N) * TAU);
/** The outline seen from behind, for the spin: point i is the mirror of point N - i. */
const MIRROR = OUTLINE.map((_, i) => {
  const [x, y] = OUTLINE[(N - i) % N];
  return [-x, y] as const;
});

/** Where the face sits on the body, its tilt in degrees, and its angle around the body. */
const FACE_X = 18;
const FACE_Y = -58;
const FACE_TILT = -10;
const FACE_TURN = Math.asin(FACE_X / 62);

/** Party colours, red to purple. */
const RAINBOW: ReadonlyArray<readonly [number, number, number]> = [
  [255, 71, 87],
  [255, 138, 31],
  [245, 192, 0],
  [46, 204, 113],
  [59, 130, 246],
  [168, 85, 247],
];

/**
 * Face geometry in face space. Eyes and mouth are both "lenses": two curves from corner to
 * corner, filled and stroked white. Apart bulges draw an open shape; equal bulges draw an arc.
 */
interface Face {
  /** Eye half-spacing and height. */
  ex: number;
  ey: number;
  /** Eye half-width, upper and lower lid bulge (negative is up), curve spread (1 oval, 0.5 arc), stroke. */
  ew: number;
  eu: number;
  el: number;
  ek: number;
  es: number;
  /** Eye tilt in radians; positive lifts the inner corners. */
  et: number;
  /** Mouth centre, half-width, upper and lower lip bulge (positive is down), spread, stroke, tilt. */
  mx: number;
  my: number;
  mw: number;
  mu: number;
  ml: number;
  mk: number;
  ms: number;
  mt: number;
}

interface BodyShape {
  /** Wobble amplitude, as a fraction of radius. */
  wobble: number;
  /** Wobble and breathing speed. */
  speed: number;
  /** Breathing amplitude for squash and stretch. */
  breathe: number;
  /** Height of the mood's looping hop, 0 for none. */
  hop: number;
  /** How much the body sags. */
  slump: number;
}

interface MoodShape {
  body: BodyShape;
  face: Face;
  /** Resting gaze in [-1, 1]. */
  gaze: readonly [number, number];
}

const EYES = { ex: 19, ey: -9, ew: 3.8, eu: -6, el: 6, ek: 1, es: 2.6, et: 0 };
const SMILE = { mx: 3, my: 8, mw: 20, mu: 5, ml: 5, mk: 0.55, ms: 4.6, mt: 0 };
const HAPPY_EYES = { ew: 5.4, eu: -4.6, el: -4.6, ek: 0.55, es: 3.4 };

const MOODS: Record<Mood, MoodShape> = {
  idle: {
    body: { wobble: 0.03, speed: 1, breathe: 0.03, hop: 0, slump: 0 },
    face: { ...EYES, ...SMILE },
    gaze: [0, 0],
  },
  happy: {
    body: { wobble: 0.045, speed: 1.5, breathe: 0.04, hop: 8, slump: 0 },
    face: { ...EYES, ...HAPPY_EYES, ...SMILE, my: 6, mw: 20, mu: 3, ml: 13, mk: 0.62, ms: 4 },
    gaze: [0, -0.2],
  },
  think: {
    body: { wobble: 0.025, speed: 0.7, breathe: 0.025, hop: 0, slump: 0 },
    face: { ...EYES, ey: -10, eu: -4.8, el: 4.8, ...SMILE, mx: 7, my: 10, mw: 10, mu: 0, ml: 0, mt: -0.1 },
    gaze: [0.7, -0.8],
  },
  work: {
    body: { wobble: 0.05, speed: 2.2, breathe: 0.05, hop: 5, slump: 0 },
    face: { ...EYES, ex: 18, ey: -8, ew: 4.4, eu: -0.6, el: 3.8, ek: 0.9, et: -0.2, ...SMILE, my: 9, mw: 8, mu: 0.6, ml: 0.6 },
    gaze: [0, 0.35],
  },
  sleep: {
    body: { wobble: 0.015, speed: 0.45, breathe: 0.06, hop: 0, slump: 0.06 },
    face: { ...EYES, ey: -6, ew: 5, eu: 3.4, el: 3.4, ek: 0.55, es: 2.8, ...SMILE, my: 10, mw: 3.2, mu: -2.6, ml: 2.6, mk: 1, ms: 2.8 },
    gaze: [0, 0.3],
  },
  wow: {
    body: { wobble: 0.06, speed: 1.8, breathe: 0.04, hop: 12, slump: 0 },
    face: { ...EYES, ex: 20, ey: -10, ew: 4.4, eu: -7.6, el: 7.6, ...SMILE, mx: 6, my: 11, mw: 5.6, mu: -6.6, ml: 6.6, mk: 1, ms: 3.4 },
    gaze: [0, -0.3],
  },
  sad: {
    body: { wobble: 0.02, speed: 0.6, breathe: 0.02, hop: 0, slump: 0.08 },
    face: { ...EYES, ex: 18, ey: -6, ew: 3.6, eu: -3.8, el: 5, et: 0.32, ...SMILE, my: 12, mw: 13, mu: -5, ml: -5 },
    gaze: [0, 0.7],
  },
  party: {
    body: { wobble: 0.03, speed: 1.4, breathe: 0, hop: 0, slump: 0 },
    face: { ...EYES, ...SMILE, my: 7, mw: 21, mu: 4, ml: 11, mk: 0.6, ms: 4 },
    gaze: [0, -0.1],
  },
};

const REACTIONS: ReadonlySet<string> = new Set<Reaction>(['hop', 'spin', 'flip', 'wave', 'melt', 'peek', 'wow', 'party']);

/** Reaction lengths in seconds. */
const LENGTH: Record<Reaction, number> = {
  hop: 0.66,
  party: 0.66,
  wow: 1.2,
  spin: 0.84,
  flip: 0.9,
  wave: 1.7,
  melt: 2.3,
  peek: 2.5,
};

/** What a running reaction does to the body this frame. */
interface Pose {
  /** Height above the floor. */
  lift: number;
  /** Stretch (+) or squash (-). */
  sq: number;
  /** Rotation in degrees, for the flip. */
  rot: number;
  /** Turn around the vertical axis in radians, for the spin. */
  spin: number;
  /** Melt amount: 1 is a puddle, negative is a tall stretch. */
  melt: number;
  /** Drop below the floor as a fraction of height, for the peek. */
  peek: number;
  /** The waving arm: how far it is out (0..1) and its angle. */
  arm: number;
  armAt: number;
  /** Extra shear. */
  lean: number;
  face?: Mood;
  gaze?: readonly [number, number];
}

interface Bit {
  el: SVGRectElement;
  x: number;
  y: number;
  vx: number;
  vy: number;
  g: number;
  r: number;
  vr: number;
  flip: number;
  life: number;
}

const live = new Set<LoopBlob>();
let raf = 0;
let pointer: { x: number; y: number } | null = null;
/** Last pointer, key or scroll activity, in seconds. Idle blobs fall asleep after SLEEP_AFTER. */
let lastActivity = 0;
let uid = 0;

let motionQuery: MediaQueryList | null = null;

function reducedMotion(): boolean {
  motionQuery ??= window.matchMedia('(prefers-reduced-motion: reduce)');
  return motionQuery.matches;
}

function loop(now: number): void {
  // Read every box before any blob writes, so one blob's writes never force another's layout.
  for (const blob of live) blob.measure();
  for (const blob of live) blob.frame(now / 1000);
  raf = live.size ? requestAnimationFrame(loop) : 0;
}

function wake(): void {
  if (!raf && live.size) raf = requestAnimationFrame(loop);
}

const r2 = (n: number): number => Math.round(n * 100) / 100;
const clamp = (n: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, n));
const ease = (u: number): number => (u < 0.5 ? 4 * u * u * u : 1 - (-2 * u + 2) ** 3 / 2);
const smooth = (a: number, b: number, u: number): number => {
  const x = clamp((u - a) / (b - a), 0, 1);
  return x * x * (3 - 2 * x);
};

function put(el: Element, name: string, value: string): void {
  if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}

function show(el: SVGElement, visible: boolean): void {
  const value = visible ? '' : 'none';
  if (el.style.display !== value) el.style.display = value;
}

/** Boolean attribute value from a property: true and '' are on. */
const on = (value: unknown): boolean => value === '' || Boolean(value);

/** Smooth closed path through points (Catmull-Rom converted to cubic Béziers). */
function smoothPath(pts: Array<[number, number]>): string {
  const n = pts.length;
  let d = `M${r2(pts[0][0])},${r2(pts[0][1])}`;
  for (let i = 0; i < n; i++) {
    const p0 = pts[(i - 1 + n) % n];
    const p1 = pts[i];
    const p2 = pts[(i + 1) % n];
    const p3 = pts[(i + 2) % n];
    d += `C${r2(p1[0] + (p2[0] - p0[0]) / 6)},${r2(p1[1] + (p2[1] - p0[1]) / 6)} ${r2(p2[0] - (p3[0] - p1[0]) / 6)},${r2(p2[1] - (p3[1] - p1[1]) / 6)} ${r2(p2[0])},${r2(p2[1])}`;
  }
  return `${d}Z`;
}

/** A closed lens between two corners; see `Face`. */
function lens(cx: number, cy: number, w: number, up: number, lo: number, k: number, tilt: number): string {
  const c = Math.cos(tilt);
  const s = Math.sin(tilt);
  const pt = (x: number, y: number) => `${r2(cx + x * c - y * s)},${r2(cy + x * s + y * c)}`;
  const u = (up * 4) / 3;
  const l = (lo * 4) / 3;
  const kw = k * w;
  return `M${pt(-w, 0)}C${pt(-kw, u)} ${pt(kw, u)} ${pt(w, 0)}C${pt(kw, l)} ${pt(-kw, l)} ${pt(-w, 0)}Z`;
}

/** A stubby arm from the shoulder, as a second subpath of the body so the party fill covers it too. */
function arm(shoulder: readonly [number, number], out: number, angle: number): string {
  const len = 24 * out;
  const half = 7.5 * smooth(0, 0.3, out);
  const ux = Math.cos(angle);
  const uy = Math.sin(angle);
  const cx = shoulder[0] * 0.9 + ux * len * 0.5;
  const cy = shoulder[1] * 0.9 + CENTER_Y * 0.1 + uy * len * 0.5;
  const a = len * 0.5 + half;
  const k = 0.5523;
  const pt = (s: number, t: number) => `${r2(cx + ux * a * s - uy * half * t)},${r2(cy + uy * a * s + ux * half * t)}`;
  return (
    `M${pt(1, 0)}C${pt(1, k)} ${pt(k, 1)} ${pt(0, 1)}C${pt(-k, 1)} ${pt(-1, k)} ${pt(-1, 0)}` +
    `C${pt(-1, -k)} ${pt(-k, -1)} ${pt(0, -1)}C${pt(k, -1)} ${pt(1, -k)} ${pt(1, 0)}Z`
  );
}

/** Party colour at cycle position u; it dwells a moment on each colour. */
function rainbow(u: number): string {
  const x = (((u % 1) + 1) % 1) * RAINBOW.length;
  const i = Math.floor(x);
  const f = smooth(0, 1, x - i);
  const a = RAINBOW[i];
  const b = RAINBOW[(i + 1) % RAINBOW.length];
  const mix = (j: number) => Math.round(a[j] + (b[j] - a[j]) * f);
  return `rgb(${mix(0)},${mix(1)},${mix(2)})`;
}

/** A jump: crouch, take off stretched, land squashed. Returns true once landed. */
function jumpPose(pose: Pose, p: number, crouch: number, air: number, height: number): boolean {
  if (p < crouch) pose.sq = -0.16 * Math.sin(((p / crouch) * Math.PI) / 2);
  else if (p < crouch + air) {
    const u = (p - crouch) / air;
    pose.lift = height * 4 * u * (1 - u);
    pose.sq = 0.13 * Math.abs(1 - 2 * u);
  }
  return p >= crouch + air;
}

// A stand-in base so the module can load during the server render.
const Base = (typeof HTMLElement === 'undefined' ? class {} : HTMLElement) as typeof HTMLElement;

export class LoopBlob extends Base {
  static observedAttributes = ['mood', 'size', 'color', 'still', 'party', 'reaction'];

  private svg!: SVGSVGElement;
  private defs!: SVGDefsElement;
  private clipper!: SVGGElement;
  private root!: SVGGElement;
  private body!: SVGPathElement;
  private rainbow!: SVGPathElement;
  private face!: SVGGElement;
  private eyes: SVGPathElement[] = [];
  private mouth!: SVGPathElement;
  private shadow!: SVGEllipseElement;
  private zs: SVGTextElement[] = [];
  private bits: Bit[] = [];
  private bitLayer?: SVGGElement;
  private floor?: string;
  private fill?: string;
  private readonly uid = ++uid;

  /** Rendered size, viewBox units per pixel, and face boosts so small blobs stay readable. */
  private px = 120;
  private upp = 140 / 120;
  private boost = 1;
  private strokeBoost = 1;
  private faceShift = 1;

  private seed = Math.random() * 100;
  private last = -1;
  /** Wobble, mood hop and party phases. */
  private wph = 0;
  private hph = 0;
  private pph = 0;
  /** Smoothed body shape, face and party amount, so moods morph instead of snapping. */
  private shape: BodyShape = { ...MOODS.idle.body };
  private look: Face = { ...MOODS.idle.face };
  private pa = 0;
  private partyUntil = 0;
  /** Spring for squish impulses (poke, land, scroll). */
  private squish = 0;
  private squishV = 0;
  /** Spring for a sideways wiggle. */
  private wig = 0;
  private wigV = 0;
  /** Spring that follows the reaction's squash, so a crouch turns into a stretch without a snap. */
  private sq = 0;
  private sqV = 0;
  /** Entrance scale spring. */
  private grow = 1;
  private growV = 0;
  private entered = false;
  /** Rubber-band pull while dragged, in viewBox units, springing back on release. */
  private pullX = 0;
  private pullY = 0;
  private pullVX = 0;
  private pullVY = 0;
  private dragging = false;
  private dragFrom: { x: number; y: number } | null = null;
  private dragMoved = false;
  private hovered = false;
  private pressed = false;
  /** Eased gaze. */
  private gx = 0;
  private gy = 0;
  private nextBlink = 0;
  private blinkAt = -1;
  private act: { kind: Reaction; start: number; landed: boolean } | null = null;
  private queued: Reaction | null = null;
  private pending: Reaction | null = null;
  private nextTrick = 0;
  private wasAsleep = false;
  private visible = false;
  private box: DOMRect | null = null;
  private io?: IntersectionObserver;

  connectedCallback(): void {
    // A framework may set properties before the element upgrades; route them through the setters.
    const self = this as unknown as Record<string, unknown>;
    for (const key of ['mood', 'party', 'track', 'still']) {
      if (Object.prototype.hasOwnProperty.call(this, key)) {
        const value = self[key];
        delete self[key];
        self[key] = value;
      }
    }
    if (!this.svg) this.build();
    if (!this.entered && !this.frozen()) this.grow = 0;
    this.io = new IntersectionObserver(([entry]) => {
      this.visible = entry.isIntersecting;
      if (this.visible && !this.frozen()) {
        this.entered = true;
        live.add(this);
        wake();
      } else live.delete(this);
    });
    this.io.observe(this);
    if (this.pending) this.react(this.pending);
    this.pending = null;
    this.frame(performance.now() / 1000);
  }

  disconnectedCallback(): void {
    this.io?.disconnect();
    live.delete(this);
  }

  attributeChangedCallback(name: string, old?: string | null, value?: string | null): void {
    if (name === 'reaction') {
      if (value && REACTIONS.has(value)) {
        if (this.svg) this.react(value as Reaction);
        else this.pending = value as Reaction;
      }
      return;
    }
    if (!this.svg) return;
    if (name === 'size') this.applySize();
    if (name === 'color') this.body.style.fill = this.getAttribute('color') || 'var(--lt-blob, #09090b)';
    if ((name === 'mood' || name === 'party') && old !== value) this.poke(0.6);
    if (name === 'still') {
      if (this.frozen()) {
        live.delete(this);
        this.grow = 1;
      } else if (this.visible) {
        live.add(this);
        wake();
      }
    }
    this.frame(performance.now() / 1000);
  }

  /** Squish the blob. Strength 0..1. */
  poke(strength = 1): void {
    this.squishV -= 9 * strength;
    wake();
  }

  /** Shake side to side. Strength 0..1. */
  wiggle(strength = 1): void {
    this.wigV += 40 * strength;
    wake();
  }

  /** A hop with a crouch, a stretch on take-off and a squash on landing. */
  jump(): void {
    this.react('hop');
  }

  /** Play a one-off reaction. One asked for during another plays after it. */
  react(kind: Reaction): void {
    if (!REACTIONS.has(kind) || !this.svg || this.frozen()) return;
    const t = performance.now() / 1000;
    if (kind === 'party') {
      this.partyUntil = t + PARTY_FOR;
      this.burst();
    }
    if (this.act) {
      this.queued = kind;
      return;
    }
    this.act = { kind, start: t, landed: false };
    if (kind === 'peek') this.clip(true);
    wake();
  }

  get mood(): Mood {
    const m = this.getAttribute('mood') as Mood | null;
    return m && m in MOODS ? m : 'idle';
  }

  // React sets custom element props as properties, so each getter needs a setter.
  set mood(value: Mood) {
    this.setAttribute('mood', value);
  }

  get party(): boolean {
    return this.hasAttribute('party');
  }

  set party(value: boolean) {
    this.toggleAttribute('party', on(value));
  }

  get track(): boolean {
    return this.hasAttribute('track');
  }

  set track(value: boolean) {
    this.toggleAttribute('track', on(value));
  }

  get still(): boolean {
    return this.hasAttribute('still');
  }

  set still(value: boolean) {
    this.toggleAttribute('still', on(value));
  }

  /** Called by the loop before any blob writes. */
  measure(): void {
    this.box = pointer && (this.hovered || this.hasAttribute('track')) ? this.getBoundingClientRect() : null;
  }

  private frozen(): boolean {
    return this.hasAttribute('still') || reducedMotion();
  }

  private partyOn(t: number): boolean {
    return this.mood === 'party' || this.hasAttribute('party') || t < this.partyUntil;
  }

  private applySize(): void {
    const size = Number(this.getAttribute('size')) || 120;
    // Small blobs fill more of their box and get a bigger face and bolder strokes.
    const small = size < 44;
    const span = small ? 126 : 140;
    this.px = size;
    this.upp = span / size;
    this.boost = size >= 72 ? 1 : Math.min(1.7, 1 + (72 - size) / 64);
    this.strokeBoost = size >= 72 ? 1 : Math.min(1.45, 1 + (72 - size) / 90);
    this.faceShift = size >= 72 ? 1 : clamp(0.4 + (0.6 * (size - 16)) / 56, 0.4, 1);
    this.svg.setAttribute('viewBox', small ? '-63 -108 126 126' : '-70 -116 140 140');
    this.svg.setAttribute('width', String(size));
    this.svg.setAttribute('height', String(size));
    this.shadow.style.display = size < 40 ? 'none' : '';
  }

  private el<K extends keyof SVGElementTagNameMap>(tag: K): SVGElementTagNameMap[K] {
    return document.createElementNS(NS, tag);
  }

  private build(): void {
    this.svg = this.el('svg');
    this.svg.setAttribute('aria-hidden', 'true');
    this.svg.style.overflow = 'visible';
    this.svg.style.display = 'block';
    this.defs = this.el('defs');

    this.shadow = this.el('ellipse');
    this.shadow.setAttribute('cy', '3');
    this.shadow.setAttribute('ry', '4');
    this.shadow.style.fill = 'currentColor';

    this.clipper = this.el('g');
    this.root = this.el('g');
    this.body = this.el('path');
    this.body.style.fill = this.getAttribute('color') || 'var(--lt-blob, #09090b)';
    this.rainbow = this.el('path');
    this.rainbow.style.display = 'none';

    this.face = this.el('g');
    this.face.style.fill = 'var(--lt-blob-face, #fff)';
    this.face.style.stroke = 'var(--lt-blob-face, #fff)';
    this.face.style.strokeLinecap = 'round';
    this.face.style.strokeLinejoin = 'round';
    for (let i = 0; i < 2; i++) this.eyes.push(this.el('path'));
    this.mouth = this.el('path');
    this.face.append(...this.eyes, this.mouth);
    this.root.append(this.body, this.rainbow, this.face);
    this.clipper.append(this.root);

    for (let i = 0; i < 3; i++) {
      const z = this.el('text');
      z.textContent = 'z';
      z.style.font = '700 16px var(--lt-font-display, system-ui)';
      z.style.fill = 'currentColor';
      z.style.display = 'none';
      this.zs.push(z);
    }
    this.svg.append(this.defs, this.shadow, this.clipper, ...this.zs);
    this.append(this.svg);
    this.applySize();
    this.style.display ||= 'inline-block';
    this.style.color ||= 'inherit';
    this.style.cursor = 'grab';
    this.style.touchAction = 'none';
    this.style.userSelect = 'none';
    this.style.setProperty('-webkit-tap-highlight-color', 'transparent');

    this.addEventListener('pointerenter', (e) => {
      if (e.pointerType === 'touch') return;
      this.hovered = true;
      this.poke(0.35);
    });
    this.addEventListener('pointerleave', () => {
      this.hovered = false;
    });
    this.addEventListener('pointerdown', (e) => {
      if (this.frozen()) return;
      this.dragging = true;
      this.pressed = true;
      this.dragMoved = false;
      this.dragFrom = { x: e.clientX, y: e.clientY };
      this.style.cursor = 'grabbing';
      this.setPointerCapture(e.pointerId);
      wake();
    });
    this.addEventListener('pointermove', (e) => {
      if (!this.dragging || !this.dragFrom) return;
      const scale = this.upp * (this.px / (this.getBoundingClientRect().width || this.px));
      const dx = (e.clientX - this.dragFrom.x) * scale;
      const dy = (e.clientY - this.dragFrom.y) * scale;
      if (Math.hypot(dx, dy) > 6) this.dragMoved = true;
      // Resist harder the further it is pulled.
      const len = Math.hypot(dx, dy) || 1;
      const reach = 34 * Math.tanh(len / 60);
      this.pullX = (dx / len) * reach;
      this.pullY = (dy / len) * reach;
      this.pullVX = this.pullVY = 0;
    });
    const release = () => {
      if (!this.dragging) return;
      this.dragging = false;
      this.pressed = false;
      this.style.cursor = 'grab';
      if (this.dragMoved) this.poke(0.6);
      else {
        if (this.partyOn(performance.now() / 1000)) this.burst();
        this.react('hop');
      }
    };
    this.addEventListener('pointerup', release);
    this.addEventListener('pointercancel', release);
  }

  /** Turns the floor clip on for the peek, so the body can hide below its own floor. */
  private clip(on: boolean): void {
    if (on && !this.floor) {
      this.floor = `url(#lt-blob-${this.uid}-floor)`;
      const path = this.el('clipPath');
      path.id = `lt-blob-${this.uid}-floor`;
      const rect = this.el('rect');
      rect.setAttribute('x', '-400');
      rect.setAttribute('y', '-800');
      rect.setAttribute('width', '800');
      rect.setAttribute('height', '800.5');
      path.append(rect);
      this.defs.append(path);
    }
    if (on && this.floor) this.clipper.setAttribute('clip-path', this.floor);
    else this.clipper.removeAttribute('clip-path');
  }

  /** The still party body: a rainbow gradient instead of the colour cycle. */
  private gradient(): string {
    if (!this.fill) {
      this.fill = `url(#lt-blob-${this.uid}-rainbow)`;
      const grad = this.el('linearGradient');
      grad.id = `lt-blob-${this.uid}-rainbow`;
      grad.setAttribute('x1', '0.08');
      grad.setAttribute('y1', '0.3');
      grad.setAttribute('x2', '0.92');
      grad.setAttribute('y2', '0.7');
      RAINBOW.forEach((c, i) => {
        const stop = this.el('stop');
        stop.setAttribute('offset', String(i / (RAINBOW.length - 1)));
        stop.setAttribute('stop-color', `rgb(${c.join(',')})`);
        grad.append(stop);
      });
      this.defs.append(grad);
    }
    return this.fill;
  }

  /** Confetti from the top of the head. */
  private burst(): void {
    if (this.frozen() || !this.svg) return;
    if (!this.bitLayer) {
      this.bitLayer = this.el('g');
      this.svg.append(this.bitLayer);
    }
    // Sizes in pixels, converted to viewBox units, so small blobs still throw visible confetti.
    const reach = Math.max(this.px * 0.9, 56) * this.upp;
    const w = clamp(this.px * 0.03, 3, 6) * this.upp;
    for (let i = 0; i < 24; i++) {
      let bit = this.bits[i];
      if (!bit) {
        const el = this.el('rect');
        this.bitLayer.append(el);
        bit = { el, x: 0, y: 0, vx: 0, vy: 0, g: 0, r: 0, vr: 0, flip: 0, life: 0 };
        this.bits.push(bit);
      }
      const a = -Math.PI / 2 + (Math.random() - 0.5) * 2.6;
      const speed = reach * (1.7 + Math.random() * 1.5);
      const round = i % 3 === 0;
      const h = round ? w : w * 1.8;
      bit.x = (Math.random() - 0.3) * 30;
      bit.y = -70;
      bit.vx = Math.cos(a) * speed;
      bit.vy = Math.sin(a) * speed;
      bit.g = reach * 5;
      bit.r = Math.random() * 360;
      bit.vr = (Math.random() - 0.5) * 900;
      bit.flip = Math.random() * TAU;
      bit.life = 0.9 + Math.random() * 0.7;
      bit.el.setAttribute('x', String(r2(-w / 2)));
      bit.el.setAttribute('y', String(r2(-h / 2)));
      bit.el.setAttribute('width', String(r2(w)));
      bit.el.setAttribute('height', String(r2(h)));
      bit.el.setAttribute('rx', round ? String(r2(w / 2)) : '0.6');
      bit.el.setAttribute('fill', `rgb(${RAINBOW[i % RAINBOW.length].join(',')})`);
    }
    show(this.bitLayer, true);
    wake();
  }

  /** Random idle tricks so a blob left alone keeps doing things. */
  private trick(t: number): void {
    const first = this.nextTrick === 0;
    if (!first && t < this.nextTrick) return;
    this.nextTrick = t + 6 + Math.random() * 8;
    if (first) return;
    const roll = Math.random();
    if (roll < 0.3) this.react('hop');
    else if (roll < 0.48) this.wiggle(0.8);
    else if (roll < 0.62) this.react('wave');
    else if (roll < 0.74) this.react('spin');
    else if (roll < 0.82) this.react('flip');
    else if (roll < 0.9) this.react('peek');
    else if (roll < 0.95) this.react('melt');
    else this.poke(1);
  }

  /** Ends the running reaction and starts the queued one. */
  private finish(t: number): void {
    const act = this.act;
    if (!act) return;
    if (act.kind === 'peek') this.clip(false);
    if (!act.landed) this.poke(0.8);
    this.act = null;
    const next = this.queued;
    this.queued = null;
    if (next) {
      this.act = { kind: next, start: t, landed: false };
      if (next === 'peek') this.clip(true);
    }
  }

  /** The running reaction's pose at time t. */
  private pose(t: number): Pose {
    const pose: Pose = { lift: 0, sq: 0, rot: 0, spin: 0, melt: 0, peek: 0, arm: 0, armAt: 0, lean: 0 };
    let act = this.act;
    if (act && t - act.start >= LENGTH[act.kind]) {
      this.finish(t);
      act = this.act;
    }
    if (!act) return pose;
    const p = t - act.start;
    let landed = false;
    switch (act.kind) {
      case 'hop':
        landed = jumpPose(pose, p, 0.12, 0.46, 30);
        break;
      case 'party':
        landed = jumpPose(pose, p, 0.12, 0.46, 30);
        pose.face = 'party';
        break;
      case 'wow':
        landed = jumpPose(pose, p, 0.06, 0.34, 16);
        pose.face = 'wow';
        break;
      case 'spin': {
        landed = jumpPose(pose, p, 0.12, 0.6, 34);
        pose.spin = TAU * ease(clamp((p - 0.12) / 0.6, 0, 1));
        break;
      }
      case 'flip': {
        landed = jumpPose(pose, p, 0.14, 0.66, 52);
        const u = clamp((p - 0.14) / 0.66, 0, 1);
        pose.rot = -360 * ease(u);
        pose.sq -= 0.12 * Math.sin(Math.PI * u);
        break;
      }
      case 'wave': {
        const env = smooth(0, 0.25, p) * (1 - smooth(1.4, 1.7, p));
        pose.arm = env;
        pose.armAt = -0.95 + 0.38 * Math.sin(TAU * 2.2 * p);
        pose.lean = -0.04 * env;
        pose.face = 'happy';
        landed = true;
        break;
      }
      case 'melt': {
        if (p < 0.7) pose.melt = ease(p / 0.7);
        else if (p < 1.3) pose.melt = 1;
        else {
          // Reform with a little overshoot into a tall stretch.
          const u = clamp((p - 1.3) / 0.5, 0, 1);
          const back = 1 + 2.7 * (u - 1) ** 3 + 1.7 * (u - 1) ** 2;
          pose.melt = 1 - back;
        }
        pose.face = p < 1.3 ? 'sad' : 'happy';
        landed = p >= 1.8;
        break;
      }
      case 'peek': {
        if (p < 0.22) pose.peek = ease(p / 0.22);
        else if (p < 0.5) pose.peek = 1;
        else if (p < 0.95) pose.peek = 1 - 0.45 * ease((p - 0.5) / 0.45);
        else if (p < 1.9) {
          pose.peek = 0.55;
          pose.gaze = p < 1.4 ? [-1, 0.1] : [1, 0.1];
        } else {
          const u = clamp((p - 1.9) / 0.32, 0, 1);
          pose.peek = 0.55 * (1 - ease(u));
          pose.lift = 22 * Math.sin(Math.PI * u);
          pose.sq = 0.12 * Math.sin(Math.PI * u);
          pose.face = 'happy';
        }
        landed = p >= 2.22;
        break;
      }
    }
    if (landed && !act.landed) {
      act.landed = true;
      this.poke(act.kind === 'flip' ? 1 : 0.85);
    }
    return pose;
  }

  /** Snap every spring and smoothed value to rest, for the still pose. */
  private rest(mood: Mood): void {
    this.squish = this.squishV = this.wig = this.wigV = this.sq = this.sqV = 0;
    this.pullX = this.pullY = this.pullVX = this.pullVY = 0;
    this.grow = 1;
    this.growV = 0;
    this.act = null;
    this.queued = null;
    this.wph = this.hph = this.pph = 0;
    Object.assign(this.shape, MOODS[mood].body);
    Object.assign(this.look, MOODS[mood].face);
    this.gx = MOODS[mood].gaze[0];
    this.gy = MOODS[mood].gaze[1];
    for (const bit of this.bits) bit.life = 0;
    this.clip(false);
  }

  frame(t: number): void {
    const still = this.frozen();
    let dt = this.last < 0 || t - this.last > 0.1 || t < this.last ? 1 / 60 : t - this.last;
    dt = Math.min(dt, 1 / 30);
    this.last = t;

    const party = this.partyOn(t);
    const asleep = !still && !party && !this.act && this.mood === 'idle' && t - lastActivity > SLEEP_AFTER;
    if (this.wasAsleep && !asleep) {
      this.react('hop');
      this.wiggle(1);
    }
    this.wasAsleep = asleep;
    const bodyMood: Mood = asleep ? 'sleep' : party ? 'party' : this.mood;
    if (still) this.rest(bodyMood);
    const pose = this.pose(t);
    const faceMood = pose.face ?? bodyMood;

    if (!still && !asleep && !party && !this.act && !this.dragging && !this.hovered && (bodyMood === 'idle' || bodyMood === 'happy')) {
      this.trick(t);
    }

    // Morph body and face towards the mood.
    const target = MOODS[faceMood].face;
    const kFace = still ? 1 : 1 - Math.exp(-dt * 12);
    for (const key in target) {
      const k = key as keyof Face;
      this.look[k] += (target[k] - this.look[k]) * kFace;
    }
    const goal = MOODS[bodyMood].body;
    const kBody = still ? 1 : 1 - Math.exp(-dt * 5);
    for (const key in goal) {
      const k = key as keyof BodyShape;
      this.shape[k] += (goal[k] - this.shape[k]) * kBody;
    }
    this.pa = still ? (party ? 1 : 0) : this.pa + ((party ? 1 : 0) - this.pa) * (1 - Math.exp(-dt * 7));
    const shape = this.shape;
    const f = this.look;

    if (!still) {
      this.wph += dt * shape.speed;
      this.hph += dt * 4.2;
      this.pph += dt * TAU * PARTY_HZ;
      // Springs, in small steps so stiff ones stay stable at any frame rate.
      const steps = Math.ceil(dt / (1 / 240));
      const h = dt / steps;
      const sqGoal = pose.sq + (this.pressed && !this.dragMoved ? -0.14 : 0);
      for (let i = 0; i < steps; i++) {
        this.squishV += (-220 * this.squish - 9 * this.squishV) * h;
        this.squish += this.squishV * h;
        this.wigV += (-260 * this.wig - 7 * this.wigV) * h;
        this.wig += this.wigV * h;
        this.sqV += (-900 * (this.sq - sqGoal) - 42 * this.sqV) * h;
        this.sq += this.sqV * h;
        if (this.visible || this.entered) {
          this.growV += (-300 * (this.grow - 1) - 19 * this.growV) * h;
          this.grow += this.growV * h;
        }
        if (!this.dragging) {
          this.pullVX += (-180 * this.pullX - 8 * this.pullVX) * h;
          this.pullVY += (-180 * this.pullY - 8 * this.pullVY) * h;
          this.pullX += this.pullVX * h;
          this.pullY += this.pullVY * h;
        }
      }
    }

    // Party: rock side to side, bounce through the middle and squash on each side.
    const sway = Math.sin(this.pph);
    const swing = Math.abs(Math.cos(this.pph));
    const pa = still ? 0 : this.pa;
    const bobX = 5 * sway * pa;
    const partyLift = 7 * swing * pa;
    const beat = pa * (0.06 * swing - 0.15 * Math.max(0, 1 - swing / 0.4) ** 2);

    // Lift: the mood's looping hop, a reaction's jump and the party bounce.
    let lift = 0;
    if (!still && shape.hop > 0.2) lift = Math.max(0, Math.sin(this.hph)) ** 1.6 * shape.hop;
    const hopStretch = lift > 1 ? Math.min(0.1, lift / 200) : 0;
    lift = Math.max(lift, pose.lift) + partyLift;

    const breathe = still ? 0 : Math.sin(this.wph * 2.1) * shape.breathe;
    const stretch = this.sq + beat + hopStretch;
    const sx = (1 + breathe * 0.6 - this.squish * 0.6 - stretch * 0.8) * (1 + shape.slump * 0.5);
    const sy = (1 - breathe + this.squish * 0.7 + stretch) * (1 - shape.slump);
    const melt = pose.melt;
    const mx = 1 + 0.45 * melt;
    const my = 1 - 0.62 * melt;
    const turn = pose.spin;
    const behind = (1 - Math.cos(turn)) / 2;
    const narrow = 1 - 0.1 * Math.sin(turn) ** 2;
    const lean = this.hasAttribute('track') || this.hovered ? this.gx * 0.05 : 0;
    const shear = this.wig * 0.05 + 0.2 * sway * pa + lean + pose.lean;
    const wobble = still ? 0 : shape.wobble + 0.05 * Math.max(0, melt);
    const pullLen = Math.hypot(this.pullX, this.pullY);

    // Body: the resting outline, turned, wobbled, squashed, sheared and pulled.
    const pts: Array<[number, number]> = [];
    for (let i = 0; i < N; i++) {
      const bx = OUTLINE[i][0] + (MIRROR[i][0] - OUTLINE[i][0]) * behind;
      const by = OUTLINE[i][1] + (MIRROR[i][1] - OUTLINE[i][1]) * behind;
      const a = ANGLE[i];
      // The floor stays put: wobble fades out over the bottom 24 units.
      const ground = Math.min(1, -by / 24);
      const w =
        (Math.sin(a * 3 + this.wph * 2.3) * wobble + Math.sin(a * 2 - this.wph * 1.7 + 1.3) * wobble * 0.7) * ground;
      let x = bx * (1 + w);
      let y = CENTER_Y + (by - CENTER_Y) * (1 + w);
      x *= sx * mx * narrow;
      y *= sy * my;
      x -= shear * y;
      // Pull drags the side facing the pointer out further than the far side.
      if (pullLen > 0.01) {
        const facing = (Math.cos(a) * this.pullX + Math.sin(a) * this.pullY) / pullLen;
        const k = 0.35 + 0.65 * Math.max(0, facing);
        x += this.pullX * k;
        y += this.pullY * k * (y > -12 ? 0.3 : 1);
      }
      pts.push([x, y]);
    }
    let d = smoothPath(pts);
    if (pose.arm > 0.02) d += arm(pts[4], pose.arm, pose.armAt);
    this.body.setAttribute('d', d);
    show(this.rainbow, this.pa > 0.005);
    if (this.pa > 0.005) {
      this.rainbow.setAttribute('d', d);
      this.rainbow.setAttribute('fill', still ? this.gradient() : rainbow(this.pph / TAU));
      put(this.rainbow, 'opacity', String(r2(this.pa)));
    }

    const peekDrop = pose.peek * 100;
    put(
      this.root,
      'transform',
      `translate(${r2(bobX)} ${r2(peekDrop - lift)}) rotate(${r2(pose.rot)} 0 ${r2(CENTER_Y * sy)}) scale(${r2(Math.max(0, this.grow))})`,
    );

    const near = Math.max(0.4, 1 - lift / 60);
    put(this.shadow, 'rx', String(r2(48 * sx * mx * near * Math.max(0, this.grow))));
    put(this.shadow, 'cx', String(r2(bobX + this.pullX * 0.3)));
    put(this.shadow, 'opacity', String(r2(0.12 * near * (1 - pose.peek))));

    // Gaze: a pull, a reaction, the pointer, or the mood's own, eased.
    let [tx, ty] = MOODS[faceMood].gaze;
    if (pullLen > 1) {
      tx = this.pullX / 34;
      ty = this.pullY / 34;
    } else if (pose.gaze) [tx, ty] = pose.gaze;
    else if (pointer && this.box && !still && !asleep) {
      const dx = pointer.x - (this.box.left + this.box.width / 2);
      const dy = pointer.y - (this.box.top + this.box.height / 2);
      const len = Math.hypot(dx, dy) || 1;
      const reach = Math.min(1, len / 240);
      tx = (dx / len) * reach;
      ty = (dy / len) * reach;
    } else if (!still && faceMood === 'idle') tx += Math.sin((t + this.seed) * 0.37) * 0.35; // idle look-around
    const kGaze = still ? 1 : 1 - Math.exp(-dt * 8);
    this.gx += (tx - this.gx) * kGaze;
    this.gy += (ty - this.gy) * kGaze;

    // Face: rides the body's squash, shear and pull, and slides round the back during a spin.
    const rest = FACE_TURN * this.faceShift;
    const around = rest + turn;
    const facing = Math.cos(around) / Math.cos(rest);
    const ax = (62 * Math.sin(around) + this.gx * 6) * sx * mx * narrow;
    const ay = (FACE_Y + this.gy * 4) * sy * my;
    const fx = ax - shear * ay + this.pullX * 0.6;
    const fy = ay + this.pullY * 0.5;
    const fsx = this.boost * (1 + (sx * mx - 1) * 0.6) * Math.sqrt(clamp(facing, 0, 1));
    const fsy = this.boost * (1 + (sy * my - 1) * 0.6);
    const skew = (Math.atan(-shear) * 180) / Math.PI;
    put(
      this.face,
      'transform',
      `translate(${r2(fx)} ${r2(fy)}) skewX(${r2(skew)}) rotate(${FACE_TILT}) scale(${r2(fsx)} ${r2(fsy)})`,
    );
    put(this.face, 'opacity', String(r2(clamp(facing * 5, 0, 1))));

    // Blink on a random cadence; double-blink now and then.
    if (!still && t > this.nextBlink) {
      this.blinkAt = t;
      this.nextBlink = t + (Math.random() < 0.2 ? 0.3 : 2 + Math.random() * 3.5);
    }
    const bp = (t - this.blinkAt) / 0.16;
    const blink = !still && !asleep && bp >= 0 && bp <= 1 ? 1 - 0.9 * Math.sin(Math.PI * bp) ** 0.6 : 1;
    const wide = (pullLen > 8 ? 1.25 : 1) * (this.hovered ? 1.1 : 1);
    const open = blink * wide * (this.pressed ? 0.45 : 1) * clamp(1 - this.squish * 0.8, 0.3, 1.4);

    const strokeScale = this.strokeBoost;
    const mid = (f.eu + f.el) / 2;
    const half = ((f.el - f.eu) / 2) * open;
    this.eyes.forEach((eye, i) => {
      const side = i === 0 ? -1 : 1;
      put(eye, 'd', lens(side * f.ex + this.gx * 4, f.ey + this.gy * 3.2, f.ew, mid - half, mid + half, f.ek, side * f.et));
      put(eye, 'stroke-width', String(r2(f.es * strokeScale)));
    });
    const smile = this.hovered && f.mu > 0 ? 2.5 : 0;
    put(this.mouth, 'd', lens(f.mx + this.gx * 1.8, f.my + this.gy * 1.4, f.mw, f.mu, f.ml + smile, f.mk, f.mt));
    put(this.mouth, 'stroke-width', String(r2(f.ms * strokeScale)));

    // Sleeping: three z's drift up and fade, staggered. A still sleeper keeps two.
    const showZ = asleep || (still && bodyMood === 'sleep');
    this.zs.forEach((z, i) => {
      show(z, showZ && this.px >= 48 && (!still || i < 2));
      if (!showZ) return;
      const p = still ? 0.25 + i * 0.35 : ((t + this.seed) * 0.35 + i / 3) % 1;
      const x = 36 + p * 20 + Math.sin(p * 6 + i) * 4;
      const y = -92 * sy - p * 38 - lift;
      put(z, 'transform', `translate(${r2(x)} ${r2(y)}) scale(${r2(0.75 + p * 0.6)})`);
      put(z, 'opacity', String(r2(still ? 0.7 : Math.sin(p * Math.PI) * 0.8)));
    });

    // Confetti: thrown up, falls with gravity, flutters and fades.
    if (this.bitLayer) {
      let alive = false;
      for (const bit of this.bits) {
        if (bit.life <= 0) {
          put(bit.el, 'opacity', '0');
          continue;
        }
        alive = true;
        bit.life -= dt;
        bit.vy += bit.g * dt;
        bit.vx *= Math.exp(-1.6 * dt);
        bit.x += bit.vx * dt;
        bit.y += bit.vy * dt;
        bit.r += bit.vr * dt;
        bit.flip += dt * 9;
        bit.el.setAttribute(
          'transform',
          `translate(${r2(bit.x)} ${r2(bit.y)}) rotate(${r2(bit.r)}) scale(${r2(Math.cos(bit.flip))} 1)`,
        );
        put(bit.el, 'opacity', String(r2(clamp(bit.life / 0.35, 0, 1))));
      }
      show(this.bitLayer, alive);
    }
  }
}

if (typeof window !== 'undefined' && !customElements.get('lt-blob')) {
  customElements.define('lt-blob', LoopBlob);
  const active = () => {
    const now = performance.now() / 1000;
    if (now - lastActivity > SLEEP_AFTER) wake();
    lastActivity = now;
  };
  window.addEventListener(
    'pointermove',
    (e) => {
      pointer = { x: e.clientX, y: e.clientY };
      active();
    },
    { passive: true },
  );
  window.addEventListener('keydown', active, { passive: true });
  // Fast scrolling jiggles every visible blob.
  let lastY = window.scrollY;
  let lastT = performance.now();
  window.addEventListener(
    'scroll',
    () => {
      active();
      const now = performance.now();
      const v = Math.abs(window.scrollY - lastY) / Math.max(1, now - lastT);
      lastY = window.scrollY;
      lastT = now;
      if (v > 1.2) for (const blob of live) blob.poke(Math.min(1, v / 6));
    },
    { passive: true },
  );
  window
    .matchMedia('(prefers-reduced-motion: reduce)')
    .addEventListener('change', () => document.querySelectorAll('lt-blob').forEach((b) => b.attributeChangedCallback('still')));
}

declare global {
  interface HTMLElementTagNameMap {
    'lt-blob': LoopBlob;
  }
}
