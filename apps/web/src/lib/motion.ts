/**
 * Motion that JavaScript has to know about. CSS motion reads tokens from `theme.css`, which
 * collapse to 1ms under `prefers-reduced-motion`.
 *
 * Handles JS-driven animations (they read the token, so reduced motion gets the final value) and
 * callbacks after a transition (`transitionend` or a timeout, whichever comes first).
 */

/** The media query, asked at the moment it matters rather than cached at module load. */
export function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * The current value of a duration token, in milliseconds.
 *
 * Resolved from the document element so it picks up the reduced-motion overrides in
 * `theme.css`. The fallback is used during server rendering and if the stylesheet has not
 * arrived, where the honest answer is "the design's value" rather than zero.
 */
export function durationToken(name: string, fallbackMs: number): number {
  if (typeof window === 'undefined' || typeof document === 'undefined') return fallbackMs;
  const raw = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  if (raw.endsWith('ms')) {
    const ms = Number.parseFloat(raw);
    return Number.isFinite(ms) ? ms : fallbackMs;
  }
  if (raw.endsWith('s')) {
    const s = Number.parseFloat(raw);
    return Number.isFinite(s) ? s * 1000 : fallbackMs;
  }
  return fallbackMs;
}

/**
 * Runs `onFrame(progress)` from 0 to 1 over `durationMs` with `easeOutCubic`, then `onDone`.
 * Returns the cancel function. A duration of one frame or less delivers the final value at once.
 */
export function animateProgress(
  durationMs: number,
  onFrame: (progress: number) => void,
  onDone?: () => void,
): () => void {
  if (durationMs <= 16 || typeof requestAnimationFrame !== 'function') {
    onFrame(1);
    onDone?.();
    return () => {};
  }

  let raf = 0;
  const start = performance.now();

  const tick = (now: number) => {
    const linear = Math.min(1, (now - start) / durationMs);
    const eased = 1 - (1 - linear) ** 3;
    onFrame(linear === 1 ? 1 : eased);
    if (linear < 1) raf = requestAnimationFrame(tick);
    else onDone?.();
  };

  raf = requestAnimationFrame(tick);
  return () => cancelAnimationFrame(raf);
}

/**
 * Calls `done` once, when `element`'s transition ends or when `timeoutMs` elapses.
 *
 * The timeout is the whole point. `transitionend` does not fire when the property never
 * changed, when the element is display:none, or when the browser drops the transition under
 * load, and a UI that only reveals a result on that event stays on its loading state forever.
 */
export function afterTransition(
  element: Element | null,
  timeoutMs: number,
  done: () => void,
): () => void {
  let settled = false;
  const finish = () => {
    if (settled) return;
    settled = true;
    element?.removeEventListener('transitionend', finish);
    clearTimeout(timer);
    done();
  };
  const timer = setTimeout(finish, timeoutMs);
  element?.addEventListener('transitionend', finish);
  return () => {
    settled = true;
    element?.removeEventListener('transitionend', finish);
    clearTimeout(timer);
  };
}
