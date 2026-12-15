/**
 * Showcase videos: `<video data-lazy-video data-src>` gets its source when it nears the viewport,
 * plays while it is on screen and pauses when it leaves. Nothing loads before the page has, so the
 * posters paint first. A few play at once (fewer on a phone), the rest show their poster. A
 * `[data-play-max]` container (and `data-play-max-phone`) sets its own limit for the videos in it. Under reduced motion, or with Save-Data, none autoplays: each gets
 * controls instead, except one marked `data-poster-only`, which keeps its poster.
 *
 * Hover to play: a video that also has `data-hover-play` shows its poster at rest. On a device
 * with a fine pointer that can hover, it loads and plays while the pointer is over its host (the
 * closest `[data-hover-host]`, else the video) or while focus is inside the host, and pauses when
 * either leaves. The host carries `data-playing` while it plays. On a touch screen it follows the
 * in-view rule above. Under reduced motion or Save-Data it never plays and never gets controls.
 */

import { prefersReducedMotion } from '../motion';

export function startMedia(): void {
  if (document.readyState === 'complete') runMedia();
  else addEventListener('load', runMedia, { once: true });
}

/** Videos that share one limit: those in one `[data-play-max]` container, or all the others. */
interface Pool {
  max: number;
  playing: Set<HTMLVideoElement>;
  /** On screen but over the limit: played as soon as a slot frees. */
  waiting: Set<HTMLVideoElement>;
}

function runMedia(): void {
  const videos = [...document.querySelectorAll<HTMLVideoElement>('video[data-lazy-video]')];
  if (!videos.length) return;

  const connection = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection;
  const still = prefersReducedMotion() || connection?.saveData === true;
  const canHover = matchMedia('(hover: hover) and (pointer: fine)').matches;
  const phone = matchMedia('(max-width: 40rem)').matches;
  const pools = new Map<Element | null, Pool>();
  const poolOf = (v: HTMLVideoElement): Pool => {
    const box = v.closest<HTMLElement>('[data-play-max]');
    let pool = pools.get(box);
    if (!pool) {
      const max = Number((phone && box?.dataset.playMaxPhone) || box?.dataset.playMax) || (phone ? 4 : 8);
      pool = { max, playing: new Set(), waiting: new Set() };
      pools.set(box, pool);
    }
    return pool;
  };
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
    const { playing } = poolOf(v);
    load(v);
    playing.add(v);
    v.play().catch(() => playing.delete(v));
  };
  const free = (v: HTMLVideoElement) => {
    const { playing, waiting } = poolOf(v);
    playing.delete(v);
    v.pause();
    const next = waiting.values().next().value;
    if (next) {
      waiting.delete(next);
      start(next);
    }
  };

  const seen = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const v = entry.target as HTMLVideoElement;
        if (still) continue;
        const { max, playing, waiting } = poolOf(v);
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
    seen.observe(v);
  }
  document.addEventListener('visibilitychange', () => {
    for (const { playing } of pools.values()) {
      for (const v of playing) {
        if (document.hidden) v.pause();
        else v.play().catch(() => {});
      }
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

/**
 * Sound on tap. A tap on a `[data-sound-host]` (or its `[data-sound]` button) plays its video with
 * sound: it swaps the silent preview for the full clip (`data-sound-src`) at the same moment and
 * unmutes it. One clip has sound at a time. Once the visitor has turned sound on, hovering another
 * clip with sound moves the sound there. A clip that leaves the screen goes quiet.
 */
export function startSound(): void {
  const hosts = [...document.querySelectorAll<HTMLElement>('[data-sound-host]')];
  if (!hosts.length) return;
  const canHover = matchMedia('(hover: hover) and (pointer: fine)').matches;
  let loud: HTMLElement | null = null;
  let soundMode = false;

  const parts = (host: HTMLElement) => ({
    video: host.querySelector<HTMLVideoElement>('video')!,
    button: host.querySelector<HTMLButtonElement>('[data-sound]')!,
  });

  const quiet = (host: HTMLElement) => {
    const { video, button } = parts(host);
    video.muted = true;
    button.setAttribute('aria-pressed', 'false');
    delete host.dataset.loud;
    if (loud === host) loud = null;
  };

  const unmute = (host: HTMLElement) => {
    if (loud && loud !== host) quiet(loud);
    const { video, button } = parts(host);
    const full = video.dataset.soundSrc;
    if (full && video.getAttribute('src') !== full) {
      const at = video.currentTime;
      video.src = full;
      video.addEventListener('loadedmetadata', () => (video.currentTime = at), { once: true });
    }
    video.muted = false;
    video.dataset.on = '';
    video.play().catch(() => quiet(host));
    button.setAttribute('aria-pressed', 'true');
    host.dataset.loud = '';
    loud = host;
  };

  const away = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) if (!entry.isIntersecting && entry.target === loud) quiet(loud);
    },
    { threshold: 0 },
  );

  for (const host of hosts) {
    // A tap anywhere on the clip toggles its sound, except on a link the clip carries.
    host.addEventListener('click', (event) => {
      if ((event.target as Element).closest('a')) return;
      if (loud === host) {
        quiet(host);
        soundMode = false;
      } else {
        unmute(host);
        soundMode = true;
      }
    });
    if (canHover) host.addEventListener('pointerenter', () => soundMode && loud !== host && unmute(host));
    away.observe(host);
  }
}
