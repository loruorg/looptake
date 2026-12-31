/**
 * Showcase videos: `<video data-lazy-video data-src>` gets its source when it nears the viewport,
 * plays while it is on screen and pauses when it leaves. Nothing loads before the page has, so the
 * posters paint first. A few play at once (fewer on a phone), the rest show their poster. Under
 * reduced motion, or with Save-Data, none autoplays: each gets controls instead, except one marked
 * `data-poster-only`, which keeps its poster. A video that the visitor paused carries `data-held`.
 *
 * Hover to play: a video that also has `data-hover-play` shows its poster at rest. On a device
 * with a fine pointer that can hover, it loads and plays while the pointer is over its host (the
 * closest `[data-hover-host]`, else the video) or while focus is inside the host, and pauses when
 * either leaves. The host carries `data-playing` while it plays. On a touch screen it follows the
 * in-view rule above. Under reduced motion or Save-Data it never plays and never gets controls.
 */

import { prefersReducedMotion } from '../motion';
import { onScreen } from './screen';

export function startMedia(): void {
  if (document.readyState === 'complete') runMedia();
  else addEventListener('load', runMedia, { once: true });
}

function runMedia(): void {
  const videos = [...document.querySelectorAll<HTMLVideoElement>('video[data-lazy-video]')];
  if (!videos.length) return;

  const connection = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection;
  const still = prefersReducedMotion() || connection?.saveData === true;
  const canHover = matchMedia('(hover: hover) and (pointer: fine)').matches;
  const max = matchMedia('(max-width: 40rem)').matches ? 4 : 12;
  const playing = new Set<HTMLVideoElement>();
  /** On screen but over the limit: played as soon as a slot frees. */
  const waiting = new Set<HTMLVideoElement>();
  const hoverOnly = (v: HTMLVideoElement) => canHover && v.dataset.hoverPlay !== undefined;

  const load = (v: HTMLVideoElement) => {
    if (v.src || !v.dataset.src) return;
    v.src = v.dataset.src;
    v.preload = still ? 'none' : 'metadata';
  };

  if (still) {
    for (const v of videos) v.controls = v.dataset.posterOnly === undefined && v.dataset.hoverPlay === undefined;
  }

  // A video shows over its poster only once it has a frame, so a slow network never flashes black.
  for (const v of videos) v.addEventListener('playing', () => (v.dataset.on = ''), { once: true });

  const near = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        load(entry.target as HTMLVideoElement);
        near.unobserve(entry.target);
      }
    },
    { rootMargin: '300px 0px' },
  );

  const start = (v: HTMLVideoElement) => {
    load(v);
    playing.add(v);
    if (v.closest('.lt-tile')) onScreen(v);
    if (v.dataset.held !== undefined) return;
    v.play().catch(() => playing.delete(v));
  };
  const free = (v: HTMLVideoElement) => {
    playing.delete(v);
    v.pause();
    const next = waiting.values().next().value;
    if (next) {
      waiting.delete(next);
      start(next);
    }
  };

  /** The episode plays while any part of its timeline is on screen: on a phone the player is above it. */
  const stageOf = (v: HTMLVideoElement): Element => v.closest('[data-timeline]') ?? v;
  const videoOf = new Map<Element, HTMLVideoElement>();

  const seen = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const v = videoOf.get(entry.target);
        if (still || !v) continue;
        if (entry.isIntersecting) {
          if (playing.size < max) start(v);
          else waiting.add(v);
        } else {
          waiting.delete(v);
          if (playing.has(v)) free(v);
        }
      }
    },
    { threshold: 0.25 },
  );

  for (const v of videos) {
    if (hoverOnly(v)) {
      if (!still) hover(v);
      continue;
    }
    near.observe(v);
    videoOf.set(stageOf(v), v);
    seen.observe(stageOf(v));
  }
  document.addEventListener('visibilitychange', () => {
    for (const v of playing) {
      if (document.hidden) v.pause();
      else if (v.dataset.held === undefined) v.play().catch(() => {});
    }
  });
}

/** Plays `v` while the pointer or focus is inside its host, and pauses it when both have left. */
function hover(v: HTMLVideoElement): void {
  const host = v.closest<HTMLElement>('[data-hover-host]') ?? v;
  let pointer = false;
  let focus = false;
  const sync = () => {
    if (pointer || focus) {
      if (!v.src && v.dataset.src) {
        v.src = v.dataset.src;
        v.preload = 'auto';
      }
      host.dataset.playing = '';
      v.play().catch(() => delete host.dataset.playing);
    } else {
      delete host.dataset.playing;
      v.pause();
    }
  };
  host.addEventListener('pointerenter', () => {
    pointer = true;
    sync();
  });
  host.addEventListener('pointerleave', () => {
    pointer = false;
    sync();
  });
  host.addEventListener('focusin', () => {
    focus = true;
    sync();
  });
  host.addEventListener('focusout', (e) => {
    if (host.contains(e.relatedTarget as Node | null)) return;
    focus = false;
    sync();
  });
}
