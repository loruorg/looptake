/**
 * Keeps the characters apart. Each one says where she stands or where she goes, in pixels of the page, and
 * nobody picks a place too near to another. Only a shared scene brings two of them together.
 */
export interface Body {
  readonly x: number;
  readonly y: number;
  /** Her standing height. */
  readonly size: number;
}

/** The least distance between the middles of two characters, in standing heights. */
export const APART = 1.6;

const apart = (a: Body, b: Body): number => Math.hypot(a.x - b.x, a.y - b.y) / ((a.size + b.size) / 2);

/** Whether a place is far enough from everybody else. */
export const roomy = (spot: Body, others: readonly Body[], least = APART): boolean => others.every((other) => apart(spot, other) >= least);

/** Whether somebody stands on the way from one place to another along the same edge. */
export const crossed = (from: Body, to: Body, others: readonly Body[]): boolean =>
  others.some((other) => Math.abs(other.y - from.y) < from.size && other.x > Math.min(from.x, to.x) - from.size * 0.6 && other.x < Math.max(from.x, to.x) + from.size * 0.6);

const bodies = new Map<object, Body>();

export const crowd = {
  put: (who: object, body: Body): void => void bodies.set(who, body),
  drop: (who: object): void => void bodies.delete(who),
  /** Everybody but `who`. */
  others: (who: object): Body[] => [...bodies].filter(([key]) => key !== who).map(([, body]) => body),
};
