/**
 * Grok stands on the moving row of clips and rides it. When her clip nears the left edge she jumps back
 * to a later one. When a clip gets the sound she jumps to it. When the row stops under the pointer she
 * feels it, because her hair and her balance follow the speed of the row.
 */
import { ease, onFirstView, play, type Cut } from '../../cast/director';
import { dip, edges, enter } from './stage';

export async function strip(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'strip', 'grok/lost', 'grok/squint');
  if (!her) return;
  const clips = [...root.querySelectorAll<HTMLElement>('.lt-tile')];
  let on: HTMLElement | null = null;
  /** Her place on the clip, as a part of its width. */
  let share = 0.5;
  let jumping = false;
  let last = 0;
  let lean = 0;

  const x = (clip: HTMLElement, at = 0.5) => {
    const box = edges(her, clip);
    return box.left + box.width * at;
  };
  const room = () => {
    const box = edges(her, root);
    return { left: box.left + her.size * 0.5, right: box.right - her.size * 0.5 };
  };
  /** The clip under a point of the row. */
  const under = (at: number) => clips.find((clip) => {
    const box = edges(her, clip);
    return at >= box.left && at <= box.right;
  });

  const jump = (to: HTMLElement, height: number) => async (cut: Cut) => {
    jumping = true;
    try {
      await cut.move(her, { tall: 0.84, wide: 1.1 }, 90, ease.out);
      Object.assign(her.at, { tall: 1, wide: 1 });
      const way = Math.sign(x(to) - her.at.x);
      her.flip = way > 0;
      await her.pose('grok/lost', 0.4);
      const start = { x: her.at.x };
      const ms = 340 + Math.min(300, Math.abs(x(to) - start.x) * 0.35);
      // The clip moves while she is in the air, so she aims at where it is now.
      await cut.run(ms, (t) => {
        her.at.x = start.x + (x(to) - start.x) * t;
        her.at.y = -height * 4 * t * (1 - t);
        her.at.turn = way * Math.sin(t * Math.PI) * 0.16;
      });
      on = to;
      share = 0.5;
      her.knock(-0.8);
      dip(to, 9, way * 0.8);
      await cut.wait(150);
      her.flip = false;
      await her.pose('grok/squint', 0.5);
    } finally {
      on = under(her.at.x) ?? to;
      share = (her.at.x - edges(her, on).left) / Math.max(1, on.offsetWidth);
      her.flip = false;
      jumping = false;
      Object.assign(her.at, { y: 0, turn: 0, tall: 1, wide: 1 });
      void her.pose('grok/squint', 0);
    }
  };

  // She rides while the row is on screen.
  let frame = 0;
  const ride = () => {
    frame = requestAnimationFrame(ride);
    if (jumping) return;
    on ??= under(0) ?? null;
    if (!on) return;
    const now = x(on, share);
    const { left, right } = room();
    if (now < left || now > right) {
      // The middle of the clip after next, or the last one that still fits.
      const target = clips.filter((clip) => x(clip) > left + her.size && x(clip) < right).pop();
      const next = target ?? under(0);
      if (next && next !== on) void play(root, jump(next, her.size * 0.45), false).then((done) => {
        if (!done && !jumping) {
          on = null;
          her.at.x = 0;
        }
      });
      else her.at.x = Math.min(right, Math.max(left, now));
      return;
    }
    const speed = now - last;
    lean += (Math.max(-0.12, Math.min(0.12, speed * 0.03)) - lean) * 0.08;
    her.at.turn = lean;
    her.at.x = now;
    last = now;
  };
  new IntersectionObserver(([entry]) => {
    cancelAnimationFrame(frame);
    if (entry.isIntersecting) {
      on = null;
      ride();
    }
  }).observe(root);

  document.addEventListener('lt-sound', (event) => {
    const { host } = (event as CustomEvent<{ host: HTMLElement | null }>).detail;
    if (!host || !root.contains(host) || host === on) return;
    const { left, right } = room();
    if (x(host) > left && x(host) < right) void play(root, jump(host, her.size * 0.55));
    else her.knock(0.6);
  });

  // The first time, the row slides out from under her and she has to run after it.
  onFirstView(root, () => {
    void play(root, async (cut) => {
      const to = clips.filter((clip) => x(clip) < room().right && x(clip) > room().left).pop();
      if (!to) return;
      const { right } = room();
      Object.assign(her.at, { x: right + her.size * 1.4, y: 0 });
      await jump(to, her.size * 0.6)(cut);
    }, false);
  }, 0.35);
}
