/**
 * The arithmetic of a drawing that bends: springs for its hair, ears and tail, and how much each point
 * of the drawing follows each bone. No DOM here, so the tests can run it.
 */
import type { Bone, BoneKind } from './rigs';

export interface Spring {
  /** Radians away from the drawing, and radians per second. */
  angle: number;
  speed: number;
}

interface Feel {
  /** Stiffness and damping, per second squared and per second. */
  readonly k: number;
  readonly d: number;
  /** How hard a change of speed throws it. */
  readonly throw: number;
  /** How far it hangs down when the body turns: 1 hangs like a rope. */
  readonly hang: number;
  /** Its breath at rest, in radians, and breaths per second. */
  readonly sway: number;
  readonly rate: number;
  /** How far the wind carries it. */
  readonly wind: number;
  readonly limit: number;
}

export const FEEL: Readonly<Record<BoneKind, Feel>> = {
  head: { k: 210, d: 17, throw: 0.1, hang: 0.08, sway: 0.012, rate: 0.27, wind: 0.05, limit: 0.3 },
  hair: { k: 62, d: 7.5, throw: 0.34, hang: 0.5, sway: 0.035, rate: 0.34, wind: 0.7, limit: 0.95 },
  tail: { k: 88, d: 6.5, throw: 0.42, hang: 0.3, sway: 0.09, rate: 0.42, wind: 0.35, limit: 1.1 },
  ear: { k: 260, d: 12, throw: 0.3, hang: 0.2, sway: 0.03, rate: 0.6, wind: 0.5, limit: 0.7 },
  cloth: { k: 120, d: 9, throw: 0.26, hang: 0.45, sway: 0.03, rate: 0.5, wind: 0.4, limit: 0.7 },
};

/** What the body does to a bone in one step, seen from inside the drawing. */
export interface Push {
  /** The acceleration of the body, in body heights per second squared. */
  readonly ax: number;
  readonly ay: number;
  /** The turn of the body, in radians. */
  readonly turn: number;
  /** -1 to 1. Positive blows towards the right of the drawing. */
  readonly wind: number;
  /** Seconds since the stage started, plus a number of its own for each bone. */
  readonly time: number;
}

const STEP = 1 / 120;
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Moves one spring by `seconds`. `along` is the direction of the bone in the drawing, in radians. */
export function swing(spring: Spring, kind: BoneKind, along: number, push: Push, seconds: number): void {
  const feel = FEEL[kind];
  // The part of a push that is across the bone turns it, against the push.
  const across = push.ax * Math.sin(along) - push.ay * Math.cos(along);
  // Across a bone that points down, wind to the right turns it one way. Across one that points up, the other.
  const blown = -push.wind * Math.sin(along) * feel.wind * (1 + 0.18 * Math.sin(push.time * 23));
  const rest = feel.sway * Math.sin(push.time * feel.rate * Math.PI * 2) - clamp(push.turn, -2, 2) * feel.hang + blown;
  for (let left = Math.min(seconds, 0.1); left > 0; left -= STEP) {
    const dt = Math.min(STEP, left);
    spring.speed += ((rest - spring.angle) * feel.k - spring.speed * feel.d + across * feel.throw * 10) * dt;
    spring.angle += spring.speed * dt;
    if (Math.abs(spring.angle) > feel.limit) {
      spring.angle = clamp(spring.angle, -feel.limit, feel.limit);
      spring.speed *= -0.2;
    }
  }
}

const smooth = (a: number, b: number, n: number) => {
  const t = clamp((n - a) / (b - a), 0, 1);
  return t * t * (3 - 2 * t);
};

/** How much a point follows a bone, 0 to 1. Points and bones share one scale. */
export function weigh(bone: Bone, x: number, y: number, unitX: number, unitY: number): number {
  const fx = bone.from[0] * unitX;
  const fy = bone.from[1] * unitY;
  const dx = bone.to[0] * unitX - fx;
  const dy = bone.to[1] * unitY - fy;
  const length = Math.hypot(dx, dy);
  const t = ((x - fx) * dx + (y - fy) * dy) / (length * length);
  const near = clamp(t, 0, 1);
  const away = Math.hypot(x - fx - dx * near, y - fy - dy * near);
  const reach = bone.reach * Math.min(unitX, unitY);
  const side = 1 - smooth(reach * 0.7, reach * 1.25, away);
  // A head turns as one piece above the neck. Everything else bends more towards its tip.
  return side * (bone.kind === 'head' ? smooth(-0.05, 0.3, t) : clamp(t, 0, 1.15) ** 1.35);
}
