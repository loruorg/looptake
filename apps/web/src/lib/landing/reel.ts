/**
 * The hero reel: one full-bleed stage that hard-cuts from clip to clip, like a trailer. The poster
 * is in the HTML and paints first. The first clip starts as soon as this runs; the next clip loads
 * in the back video while the front one plays, so a cut is never black.
 *
 * The stage holds two pools: wide clips for a landscape screen, tall clips for a portrait one.
 * Under reduced motion or Save-Data nothing loads and the poster stays.
 */
import { prefersReducedMotion } from '../motion';

type Connection = { saveData?: boolean };

function still(): boolean {
  const c = (navigator as Navigator & { connection?: Connection }).connection;
  return prefersReducedMotion() || c?.saveData === true;
}

export function startReel(root: HTMLElement): void {
  if (still()) return;
  const wide = matchMedia('(min-aspect-ratio: 1/1)').matches;
  const pool: string[] = JSON.parse((wide ? root.dataset.wide : root.dataset.tall) ?? '[]');
  const cutMs = Number(root.dataset.cut) || 1200;
  const videos = [...root.querySelectorAll<HTMLVideoElement>('video')];
  if (pool.length < 2 || videos.length < 2) return;

  let front = 0;
  let index = 0;
  let timer = 0;
  let running = false;

  const load = (v: HTMLVideoElement, i: number) => {
    v.src = pool[i % pool.length];
    v.load();
  };

  /** Brings the back video to the front once it can play, then loads the next clip behind it. */
  const cut = () => {
    const back = videos[1 - front];
    if (back.readyState < 2) return;
    back.currentTime = 0;
    back
      .play()
      .then(() => {
        back.dataset.front = '';
        delete videos[front].dataset.front;
        videos[front].pause();
        front = 1 - front;
        index += 1;
        load(videos[1 - front], index + 1);
      })
      .catch(() => {});
  };

  const run = (on: boolean) => {
    if (on === running) return;
    running = on;
    clearInterval(timer);
    if (on) {
      timer = window.setInterval(cut, cutMs);
      videos[front].play().catch(() => {});
    } else videos[front].pause();
  };

  const first = videos[0];
  first.addEventListener(
    'playing',
    () => {
      first.dataset.front = '';
      load(videos[1], 1);
    },
    { once: true },
  );
  load(first, 0);
  first.play().catch(() => {});

  let visible = true;
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    run(visible && !document.hidden);
  }).observe(root);
  document.addEventListener('visibilitychange', () => run(visible && !document.hidden));
  run(true);
}
