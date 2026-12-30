/**
 * The living logo. The flat mark (`components/Wordmark.astro`) is in the page and stays for visitors
 * with no script, no WebGL or reduced motion. Here a solid Loopy takes its place: he turns to the
 * pointer, light runs over him when he moves, and at rest he is the flat mark again.
 *
 * Rest the pointer or the focus on him and he jumps out of the logo, and one of the cast is there
 * (`gags.ts`). The link around him works all the time.
 */
import { quiet, onFirstView } from '../cast/director';
import { FLAT, Mark, type Look } from './mark';
import { FLOOR, MID } from './shape';

const WIDTH = 300;
const HEIGHT = 260;
/** Where the floor of the resting mark is in the canvas. In the footer he plays above his name, in the header below it. */
const ORIGIN = { header: { x: 90, y: 92 }, footer: { x: 90, y: 190 } } as const;
const DWELL_MS = 650;

export class Loopy {
  readonly look: Look = { ...FLAT };
  /** Where he lives, and where he jumps to for a gag. */
  readonly home: { readonly x: number; readonly y: number; readonly scale: number };
  readonly stage: { readonly x: number; readonly y: number; readonly scale: number };
  /** Characters behind him and in front of him. Both layers start at the corner of the canvas. */
  readonly behind = document.createElement('span');
  readonly front = document.createElement('span');
  /** A gag moves him, not the idle loop. */
  held = false;
  hover = false;
  pressed = false;
  private pointer: { x: number; y: number } | null = null;
  private lastPointer = 0;
  private seen = true;
  private frame = 0;
  private before = 0;
  private nextBlink = 2;
  private blinkAt = -1;
  private nextLook = 6;
  private lookUntil = 0;
  private lookTo = 0;
  private clock = 0;
  private drawn = 0;
  private yawSpeed = 0;
  private squash = 0;
  private squashSpeed = 0;

  constructor(private readonly mark: Mark, readonly root: HTMLElement, svg: SVGElement, readonly low: boolean) {
    const small = innerWidth < 600;
    const unit = svg.getBoundingClientRect().width / 32;
    const origin = low ? ORIGIN.header : ORIGIN.footer;
    this.home = { ...origin, scale: unit };
    this.stage = low
      ? { x: origin.x + (small ? 40 : 60), y: origin.y + (small ? 86 : 112), scale: small ? 2.5 : 3.3 }
      : { x: origin.x + 50, y: origin.y - 32, scale: 2.5 };
    Object.assign(this.look, this.home);
    const box = svg.getBoundingClientRect();
    const from = root.getBoundingClientRect();
    const left = box.left - from.left + MID[0] * unit - origin.x;
    const top = box.top - from.top + FLOOR * unit - origin.y;
    for (const layer of [this.behind, mark.canvas, this.front]) {
      Object.assign(layer.style, { position: 'absolute', left: `${left}px`, top: `${top}px`, pointerEvents: 'none' });
      layer.setAttribute('aria-hidden', 'true');
      root.append(layer);
    }
    root.dataset.solid = '';
    addEventListener('pointermove', (event) => {
      this.pointer = { x: event.clientX, y: event.clientY };
      this.lastPointer = performance.now();
    }, { passive: true });
    new IntersectionObserver(([entry]) => {
      this.seen = entry.isIntersecting;
      this.wake();
    }).observe(root);
    document.addEventListener('visibilitychange', () => this.wake());
    this.wake();
  }

  wake(): void {
    if (this.frame || !this.seen || document.hidden) return;
    this.before = performance.now();
    this.frame = requestAnimationFrame(this.tick);
  }

  knock(strength: number): void {
    this.squashSpeed += strength * 9;
  }

  private readonly tick = (now: number): void => {
    this.frame = 0;
    const seconds = Math.min(0.06, (now - this.before) / 1000);
    this.before = now;
    this.clock += seconds;
    if (!this.held) this.idle(seconds);
    this.squashSpeed += (-this.squash * 300 - this.squashSpeed * 13) * seconds;
    this.squash += this.squashSpeed * seconds;
    this.blink(seconds);
    // 30 pictures a second are enough for a breath.
    const lively = this.held || this.hover || Math.abs(this.look.yaw) > 0.01 || Math.abs(this.squash) > 0.004;
    if (lively || now - this.drawn > 31) {
      const { look } = this;
      this.mark.draw({ ...look, tall: look.tall * (1 + this.squash), wide: look.wide * (1 - this.squash * 0.6) });
      this.drawn = now;
    }
    if (this.seen && !document.hidden) this.frame = requestAnimationFrame(this.tick);
  };

  private blink(seconds: number): void {
    this.nextBlink -= seconds;
    if (this.nextBlink < 0 && this.blinkAt < 0) this.blinkAt = 0;
    if (this.blinkAt < 0) return;
    this.blinkAt += seconds;
    const t = this.blinkAt / 0.2;
    this.look.blink = t < 0.35 ? t / 0.35 : Math.max(0, 1 - (t - 0.35) / 0.65);
    if (t < 1) return;
    this.look.blink = 0;
    this.blinkAt = -1;
    // Now and then he blinks twice.
    this.nextBlink = Math.random() < 0.2 ? 0.12 : 2.2 + Math.random() * 3.5;
  }

  private idle(seconds: number): void {
    const { look } = this;
    const ease = (from: number, to: number, rate: number) => from + (to - from) * (1 - Math.exp(-seconds * rate));
    look.phase = (this.clock / 8) * Math.PI * 2;
    look.live = ease(look.live, 1, 1.5);

    let yaw = 0;
    let pitch = 0;
    const near = this.pointer && performance.now() - this.lastPointer < 1600;
    if (near && this.pointer) {
      const box = this.root.getBoundingClientRect();
      const x = this.pointer.x - box.left - 14;
      const y = this.pointer.y - box.top - 14;
      const pull = Math.max(0, 1 - Math.hypot(x, y) / 900);
      yaw = Math.max(-0.75, Math.min(0.75, x / 260)) * pull;
      pitch = Math.max(-0.35, Math.min(0.45, y / 420)) * pull;
    } else {
      // A look at his own name.
      this.nextLook -= seconds;
      if (this.nextLook < 0) {
        this.lookTo = Math.random() < 0.25 ? -0.35 : 0.5;
        this.lookUntil = this.clock + 1.3;
        this.nextLook = 7 + Math.random() * 6;
        look.sweep = -0.2;
      }
      if (this.clock < this.lookUntil) yaw = this.lookTo;
    }
    // The eyes lead and the body follows on a spring, so a push can spin him.
    look.gazeX = ease(look.gazeX, yaw * 1.1, 16);
    look.gazeY = ease(look.gazeY, pitch * 1.4, 16);
    const turns = Math.round(look.yaw / (Math.PI * 2)) * Math.PI * 2;
    const spinning = Math.abs(this.yawSpeed) > 7;
    this.yawSpeed += (spinning ? 0 : (yaw + turns - look.yaw) * 70 * seconds) - this.yawSpeed * (spinning ? 1.1 : 11) * seconds;
    look.yaw += this.yawSpeed * seconds;
    if (!spinning && Math.abs(turns) > 1 && Math.abs(look.yaw - turns) < 0.6) look.yaw -= turns;
    look.pitch = ease(look.pitch, pitch, 9);
    if (Math.abs(look.yaw) < 0.002 && Math.abs(this.yawSpeed) < 0.01 && !yaw) look.yaw = 0;

    look.smile = ease(look.smile, this.hover ? 1 : 0, 18);
    look.tall = ease(look.tall, this.pressed ? 0.86 : this.hover ? 1.07 : 1, 20);
    look.wide = ease(look.wide, this.pressed ? 1.08 : this.hover ? 0.96 : 1, 20);
    // No light at rest: then he is the flat mark.
    const moving = Math.min(1, Math.abs(Math.sin(look.yaw)) * 1.7 + Math.abs(look.pitch) * 1.2 + (this.hover ? 0.5 : 0));
    look.light = ease(look.light, moving < 0.02 ? 0 : moving, 8);
    if (look.light < 0.004) look.light = 0;
    look.sweep = look.sweep < -0.5 || look.sweep > 1.4 ? -1 : look.sweep + seconds * 1.5;
  }

  /** Back in the logo after a gag. */
  settle(): void {
    Object.assign(this.look, { ...FLAT, phase: this.look.phase }, this.home);
    this.yawSpeed = 0;
    this.squash = 0;
    this.squashSpeed = 0;
    this.held = false;
  }
}

/** Makes the logos of the page solid: the one in the header now, the one in the footer when it is near. */
export function startLogo(): void {
  if (quiet()) return;
  document.querySelectorAll<HTMLElement>('.lt-wordmark').forEach((root) => {
    const low = Boolean(root.closest('header'));
    if (low) wakeUp(root, low);
    else onFirstView(root, () => wakeUp(root, low), 0.1);
  });
}

function wakeUp(root: HTMLElement, low: boolean): void {
  const svg = root.querySelector<SVGSVGElement>('.lt-mark');
  const link = root.closest('a');
  if (!svg || !link) return;
  const style = getComputedStyle(root);
  const mark = Mark.make(WIDTH, HEIGHT, style.getPropertyValue('--lt-blob') || '#171717', style.getPropertyValue('--lt-blob-face') || '#ffffff');
  if (!mark) return;
  const loopy = new Loopy(mark, root, svg, low);
  svg.unpauseAnimations();
  svg.pauseAnimations();

  const perform = (asked: boolean) => import('./gags').then(({ next }) => next(loopy, asked));
  let timer = 0;
  const come = () => {
    loopy.hover = true;
    clearTimeout(timer);
    timer = window.setTimeout(() => void perform(true), DWELL_MS);
  };
  const go = () => {
    loopy.hover = false;
    loopy.pressed = false;
    clearTimeout(timer);
  };
  if (matchMedia('(hover: hover)').matches) {
    link.addEventListener('pointerenter', come);
    link.addEventListener('pointerleave', go);
  }
  link.addEventListener('focus', () => link.matches(':focus-visible') && come());
  link.addEventListener('blur', go);
  link.addEventListener('pointerdown', () => (loopy.pressed = true));
  addEventListener('pointerup', () => (loopy.pressed = false));

  if (!low) {
    // Somebody else on the screen can have the turn, so it tries again.
    const attempt = async (left: number): Promise<void> => {
      if (!(await perform(false)) && left > 0) setTimeout(() => void attempt(left - 1), 1500);
    };
    return void setTimeout(() => void attempt(8), 900);
  }
  // Back at the top after a trip down the page.
  let deep = false;
  let done = false;
  addEventListener('scroll', () => {
    if (scrollY > innerHeight * 2) deep = true;
    if (!deep || done || scrollY > 40) return;
    done = true;
    setTimeout(() => void perform(false), 500);
  }, { passive: true });
}
