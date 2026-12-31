/**
 * The living logo. The flat mark (`components/Wordmark.astro`) is in the page and stays for visitors
 * with no script, no WebGL or reduced motion. Here a solid Loopy takes its place, at the same size.
 *
 * He does little: he breathes, blinks, looks at his own name now and then and turns a few degrees to a
 * pointer that comes near. Under the pointer he winks and his smile widens. A press makes him duck. While
 * the next page loads, a wave runs round him. After a quiet minute he shuts his eyes. He never gets
 * bigger, never leaves his place, and nobody touches him.
 */
import { prefersReducedMotion } from '../motion';
import { FLAT, Mark, type Look } from './mark';
import { FLOOR, MID } from './shape';

/** The canvas around the 28 pixel mark: room for the breath, no more. */
const SIDE = 44;
/** How far he turns, in radians. More, and he stops looking like the logo. */
const TURN = 0.3;
const TAU = Math.PI * 2;
/** One breath loop, at rest and while a page loads. */
const LOOP_S = 8;
const BUSY_S = 1.1;
const DOZE_MS = 60_000;

const ease = (from: number, to: number, rate: number, seconds: number) => from + (to - from) * (1 - Math.exp(-seconds * rate));
const within = (value: number) => Math.max(-TURN, Math.min(TURN, value));

class Loopy {
  private readonly look: Look = { ...FLAT };
  private readonly mark: Mark;
  private readonly root: HTMLElement;
  private hover = false;
  private pressed = false;
  private busy = false;
  private pointer: { readonly x: number; readonly y: number } | null = null;
  private lastPointer = performance.now();
  private seen = true;
  private frame = 0;
  private before = 0;
  private drawn = 0;
  private clock = 0;
  private nextBlink = 2;
  private blinkAt = -1;
  private winkAt = -1;
  private nextLook = 6;
  private lookUntil = 0;
  private lookTo = 0;
  private yawSpeed = 0;

  constructor(mark: Mark, root: HTMLElement, svg: SVGElement) {
    this.mark = mark;
    this.root = root;
    const box = svg.getBoundingClientRect();
    const from = root.getBoundingClientRect();
    const scale = box.width / 32;
    Object.assign(this.look, { x: SIDE / 2, y: SIDE / 2 + (FLOOR - 16) * scale, scale });
    Object.assign(mark.canvas.style, {
      position: 'absolute',
      left: `${box.left - from.left + MID[0] * scale - SIDE / 2}px`,
      top: `${box.top - from.top + 16 * scale - SIDE / 2}px`,
      pointerEvents: 'none',
    });
    mark.canvas.setAttribute('aria-hidden', 'true');
    root.append(mark.canvas);
    root.dataset.solid = '';
    this.listen(root.closest('a') ?? root);
    this.wake();
  }

  private listen(link: HTMLElement): void {
    addEventListener('pointermove', (event) => {
      this.pointer = { x: event.clientX, y: event.clientY };
      this.lastPointer = performance.now();
    }, { passive: true });
    const come = () => {
      if (!this.hover) this.winkAt = -0.14;
      this.hover = true;
    };
    const go = () => {
      this.hover = false;
      this.pressed = false;
    };
    if (matchMedia('(hover: hover)').matches) {
      link.addEventListener('pointerenter', come);
      link.addEventListener('pointerleave', go);
    }
    link.addEventListener('focus', () => link.matches(':focus-visible') && come());
    link.addEventListener('blur', go);
    link.addEventListener('pointerdown', () => (this.pressed = true));
    addEventListener('pointerup', () => (this.pressed = false));
    addEventListener('beforeunload', () => (this.busy = true));
    addEventListener('pageshow', () => (this.busy = false));
    new IntersectionObserver(([entry]) => {
      this.seen = entry.isIntersecting;
      this.wake();
    }).observe(this.root);
    document.addEventListener('visibilitychange', () => this.wake());
  }

  private wake(): void {
    if (this.frame || !this.seen || document.hidden) return;
    this.before = performance.now();
    this.frame = requestAnimationFrame(this.tick);
  }

  private readonly tick = (now: number): void => {
    this.frame = 0;
    const seconds = Math.min(0.06, (now - this.before) / 1000);
    this.before = now;
    this.clock += seconds;
    this.live(seconds, now);
    // 30 pictures a second are enough for a breath.
    const lively = this.hover || this.busy || this.pressed || this.blinkAt >= 0 || Math.abs(this.look.yaw) > 0.004;
    if (lively || now - this.drawn > 31) {
      this.mark.draw(this.look);
      this.drawn = now;
    }
    this.wake();
  };

  private live(seconds: number, now: number): void {
    const { look } = this;
    look.phase += (seconds / (this.busy ? BUSY_S : LOOP_S)) * TAU;
    look.live = ease(look.live, this.busy ? 1.6 : 1, 3, seconds);
    this.lids(seconds, now);

    const { yaw, pitch } = this.aim(seconds, now);
    // The eyes lead and the body follows on a spring that stops with no swing.
    look.gazeX = ease(look.gazeX, yaw * 1.1, 14, seconds);
    look.gazeY = ease(look.gazeY, pitch * 1.4, 14, seconds);
    this.yawSpeed += ((yaw - look.yaw) * 60 - this.yawSpeed * 15) * seconds;
    look.yaw += this.yawSpeed * seconds;
    look.pitch = ease(look.pitch, pitch, 7, seconds);
    look.smile = ease(look.smile, this.hover ? 1 : 0, 9, seconds);
    look.tall = ease(look.tall, this.pressed ? 0.95 : 1, 22, seconds);
  }

  /** Where he looks: at a pointer that moves near him, or for a moment at his own name. */
  private aim(seconds: number, now: number): { yaw: number; pitch: number } {
    if (this.pointer && now - this.lastPointer < 1600) {
      const box = this.root.getBoundingClientRect();
      const x = this.pointer.x - box.left - 14;
      const y = this.pointer.y - box.top - box.height / 2;
      const pull = Math.max(0, 1 - Math.hypot(x, y) / 900);
      return { yaw: within(x / 500) * pull, pitch: within(y / 700) * pull };
    }
    this.nextLook -= seconds;
    if (this.nextLook < 0) {
      this.lookTo = Math.random() < 0.25 ? -TURN : TURN;
      this.lookUntil = this.clock + 1.3;
      this.nextLook = 8 + Math.random() * 7;
    }
    return { yaw: this.clock < this.lookUntil ? this.lookTo : 0, pitch: 0 };
  }

  private lids(seconds: number, now: number): void {
    const { look } = this;
    if (now - this.lastPointer > DOZE_MS) {
      look.blink = ease(look.blink, 1, 2.5, seconds);
      return;
    }
    this.nextBlink -= seconds;
    if (this.nextBlink < 0 && this.blinkAt < 0) this.blinkAt = 0;
    if (this.blinkAt >= 0) {
      this.blinkAt += seconds;
      look.blink = lid(this.blinkAt / 0.2);
      if (this.blinkAt >= 0.2) {
        this.blinkAt = -1;
        // Now and then he blinks twice.
        this.nextBlink = Math.random() < 0.2 ? 0.12 : 2.6 + Math.random() * 4;
      }
    } else look.blink = ease(look.blink, 0, 12, seconds);
    if (this.winkAt > -1) {
      this.winkAt += seconds;
      look.wink = lid(this.winkAt / 0.34);
      if (this.winkAt >= 0.34) this.winkAt = -1;
    }
  }
}

/** One close of the eye: quick down, slower up. `t` runs from 0 to 1. */
const lid = (t: number) => (t <= 0 ? 0 : t < 0.35 ? t / 0.35 : Math.max(0, 1 - (t - 0.35) / 0.65));

/** Makes the logos of the page solid, each one when it comes on screen. */
export function startLogo(): void {
  if (prefersReducedMotion()) return;
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      seen.unobserve(target);
      wakeUp(target as HTMLElement);
    }
  });
  document.querySelectorAll('.lt-wordmark').forEach((root) => seen.observe(root));
}

function wakeUp(root: HTMLElement): void {
  const svg = root.querySelector<SVGSVGElement>('.lt-mark');
  if (!svg) return;
  const style = getComputedStyle(root);
  const mark = Mark.make(SIDE, SIDE, style.getPropertyValue('--lt-blob') || '#171717', style.getPropertyValue('--lt-blob-face') || '#ffffff');
  if (!mark) return;
  new Loopy(mark, root, svg);
  svg.pauseAnimations();
}
