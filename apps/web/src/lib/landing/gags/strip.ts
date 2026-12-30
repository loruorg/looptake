/**
 * Grok rides the moving row of clips like a board. When her clip nears the left edge she jumps back to a
 * later one. When a clip gets the sound she jumps to it.
 */
import { play, type Cut } from '../../cast/director';
import { beats, dip, edges, enter } from './stage';

/** When she leaves the row in `grok-jump`, and when she lands, in seconds. */
const LEAVES = 1.03;
const LANDS = 1.88;

export async function strip(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'strip', 'grok-jump');
  if (!her) return;
  const clips = [...root.querySelectorAll<HTMLElement>('.lt-tile')];
  let on: HTMLElement | null = null;
  /** Her place on the clip, as a part of its width. */
  let share = 0.5;
  let jumping = false;

  const x = (clip: HTMLElement, at = 0.5) => {
    const box = edges(her, clip);
    return box.left + box.width * at;
  };
  const room = () => {
    const box = edges(her, root);
    return { left: box.left + her.size * 0.5, right: box.right - her.size * 0.5 };
  };
  const under = (at: number) => clips.find((clip) => {
    const box = edges(her, clip);
    return at >= box.left && at <= box.right;
  });

  const jump = (to: HTMLElement) => async (cut: Cut) => {
    jumping = true;
    const from = on;
    const place = share;
    her.flip = x(to) < her.at.x;
    try {
      const landed = beats([[LANDS, () => dip(to, 9, 0.8)]]);
      await cut.take(her, 'grok-jump', {
        each: (time) => {
          // The clips move while she is in the air, so she leaves one where it is and lands where the other is.
          const t = Math.min(1, Math.max(0, (time - LEAVES) / (LANDS - LEAVES)));
          const start = from ? x(from, place) : her.at.x;
          her.at.x = start + (x(to) - start) * t;
          landed(time);
        },
      });
    } finally {
      on = under(her.at.x) ?? to;
      share = (her.at.x - edges(her, on).left) / Math.max(1, on.offsetWidth);
      her.flip = false;
      jumping = false;
      void her.start('grok-ride');
    }
  };

  let frame = 0;
  const ride = () => {
    frame = requestAnimationFrame(ride);
    if (jumping) return;
    on ??= under(0) ?? null;
    if (!on) return;
    const now = x(on, share);
    const { left, right } = room();
    her.at.x = Math.min(right, Math.max(left, now));
    // She jumps in time: the jump needs a second before she leaves the clip.
    if (now > left + her.size) return;
    const next = clips.filter((clip) => x(clip) > left + her.size * 2 && x(clip) < right).pop();
    if (next && next !== on) void play(root, jump(next), false);
  };
  new IntersectionObserver(([entry]) => {
    cancelAnimationFrame(frame);
    if (!entry.isIntersecting) return;
    if (!jumping) on = null;
    ride();
  }).observe(root);

  document.addEventListener('lt-sound', (event) => {
    const { host } = (event as CustomEvent<{ host: HTMLElement | null }>).detail;
    if (!host || !root.contains(host) || host === on) return;
    const { left, right } = room();
    if (x(host) > left && x(host) < right) void play(root, jump(host));
  });
}
