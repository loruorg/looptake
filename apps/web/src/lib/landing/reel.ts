/**
 * The hero reel: a strip of vertical clips that cut to new ones in turn, like a trailer. The
 * posters are in the HTML and paint first; the videos start after the page has loaded. Each tile
 * holds two videos and swaps them only when the next one has a frame, so a cut is never black.
 *
 * Under reduced motion, Save-Data or a slow connection nothing loads: the posters stay, a still.
 */
import { prefersReducedMotion } from '../motion';

interface ReelClip {
  src: string;
  model: string;
}


type Connection = { saveData?: boolean; effectiveType?: string };

function still(): boolean {
  const c = (navigator as Navigator & { connection?: Connection }).connection;
  return prefersReducedMotion() || c?.saveData === true || /(^|-)2g|3g/.test(c?.effectiveType ?? '');
}

export function startReel(root: HTMLElement): void {
  const pool: ReelClip[] = JSON.parse(root.dataset.reel ?? '[]');
  /** One cut somewhere in the reel this often. */
  const cutMs = Number(root.dataset.cut) || 1000;
  if (!pool.length || still()) return;

  const tiles = [...root.querySelectorAll<HTMLElement>('[data-reel-tile]')].filter((t) => t.offsetParent !== null);
  if (!tiles.length) return;

  const showing = tiles.map((_, i) => i % pool.length);
  let next = tiles.length % pool.length;
  let turn = 0;
  let timer = 0;

  const videosOf = (tile: HTMLElement) => [...tile.querySelectorAll('video')] as [HTMLVideoElement, HTMLVideoElement];
  const label = (tile: HTMLElement, clip: ReelClip) => {
    const el = tile.querySelector('[data-reel-model]');
    if (el) el.textContent = clip.model;
  };

  /** Plays `clip` in `video` and brings it to the front of `tile` once it has a frame. */
  const show = (tile: HTMLElement, video: HTMLVideoElement, clip: ReelClip, done: () => void) => {
    const go = () =>
      video
        .play()
        .then(() => {
          for (const v of videosOf(tile)) {
            if (v === video) v.dataset.front = '';
            else {
              delete v.dataset.front;
              v.pause();
            }
          }
          label(tile, clip);
          done();
        })
        .catch(() => {});
    if (video.getAttribute('src') !== clip.src) video.src = clip.src;
    if (video.readyState >= 2) go();
    else video.addEventListener('loadeddata', go, { once: true });
  };

  tiles.forEach((tile, i) => show(tile, videosOf(tile)[0], pool[showing[i]], () => {}));

  const cut = () => {
    const i = turn % tiles.length;
    turn += 1;
    const tile = tiles[i];
    const [a, b] = videosOf(tile);
    const back = a.dataset.front !== undefined ? b : a;
    let k = next;
    for (let tries = 0; tries < pool.length && showing.includes(k); tries += 1) k = (k + 1) % pool.length;
    next = (k + 1) % pool.length;
    show(tile, back, pool[k], () => {
      showing[i] = k;
    });
  };

  const run = (on: boolean) => {
    clearInterval(timer);
    if (on) timer = window.setInterval(cut, cutMs);
    for (const tile of tiles) {
      const front = videosOf(tile).find((v) => v.dataset.front !== undefined);
      if (!front) continue;
      if (on) front.play().catch(() => {});
      else front.pause();
    }
  };

  let visible = true;
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    run(visible && !document.hidden);
  }).observe(root);
  document.addEventListener('visibilitychange', () => run(visible && !document.hidden));
}
