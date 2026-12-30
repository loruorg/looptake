/**
 * The episode on its timeline: the playhead follows the video, the scene and the line on air are
 * marked, and a tap on a scene plays the episode from there. The clock is the video that the visitor
 * sees: the silent preview, or the one with sound (`sound.ts`). A storyboard has a clock of its own.
 */
import { sound } from './sound';

/** The item on air at `time`: the last one that has started, or -1 before the first. */
export function onAir(starts: readonly number[], time: number): number {
  let index = -1;
  while (index + 1 < starts.length && starts[index + 1] <= time) index += 1;
  return index;
}

/** What the characters around the timeline hear. */
export type EpisodeEvent =
  | { readonly kind: 'pause' | 'play' }
  | { readonly kind: 'jump'; readonly from: number; readonly to: number }
  | { readonly kind: 'line'; readonly who: string };

interface Clock {
  time: number;
  readonly paused: boolean;
  play(): void;
  pause(): void;
}

/** The clock of a storyboard: it runs with no video. */
function storyClock(seconds: number, still: boolean): Clock {
  let at = 0;
  let since = still ? 0 : performance.now();
  const now = () => (since ? (at + (performance.now() - since) / 1000) % seconds : at);
  return {
    get time() {
      return now();
    },
    set time(value) {
      at = value;
      if (since) since = performance.now();
    },
    get paused() {
      return since === 0;
    },
    play() {
      since ||= performance.now();
    },
    pause() {
      at = now();
      since = 0;
    },
  };
}

function videoClock(host: HTMLElement, preview: HTMLVideoElement): Clock {
  const seen = () => sound.clock(host, preview);
  return {
    get time() {
      return seen().currentTime;
    },
    set time(value) {
      for (const video of new Set([preview, seen()])) {
        if (!video.getAttribute('src') && video.dataset.src) video.src = video.dataset.src;
        const seek = () => (video.currentTime = value);
        if (video.readyState >= HTMLMediaElement.HAVE_METADATA) seek();
        else video.addEventListener('loadedmetadata', seek, { once: true });
      }
    },
    get paused() {
      return seen().paused;
    },
    play() {
      delete preview.dataset.held;
      if (!preview.getAttribute('src') && preview.dataset.src) preview.src = preview.dataset.src;
      for (const video of new Set([preview, seen()])) video.play().catch(() => {});
    },
    pause() {
      preview.dataset.held = '';
      for (const video of new Set([preview, seen()])) video.pause();
    },
  };
}

export function startTimeline(): void {
  const root = document.querySelector<HTMLElement>('[data-timeline]');
  const host = root?.querySelector<HTMLElement>('figure');
  const playButton = root?.querySelector<HTMLButtonElement>('[data-episode-play]');
  if (!root || !host || !playButton) return;
  const seconds = Number(root.dataset.seconds);
  const preview = host.querySelector<HTMLVideoElement>('video[data-lazy-video]');
  const clock = preview ? videoClock(host, preview) : storyClock(seconds, matchMedia('(prefers-reduced-motion: reduce)').matches);
  const scenes = [...root.querySelectorAll<HTMLButtonElement>('[data-scene]')];
  const boards = [...root.querySelectorAll<HTMLElement>('[data-board]')];
  const lines = [...root.querySelectorAll<HTMLElement>('[data-line]')];
  const portraits = [...root.querySelectorAll<HTMLElement>('[data-portrait]')];
  const starts = scenes.map((scene) => Number(scene.dataset.scene));
  const tell = (event: EpisodeEvent) => root.dispatchEvent(new CustomEvent('lt-episode', { detail: event }));

  let shown = -2;
  let speaker = '';
  const show = (time: number) => {
    root.style.setProperty('--at', String(Math.min(time / seconds, 1)));
    const scene = onAir(starts, time);
    if (scene !== shown) {
      scenes.forEach((el, i) => el.setAttribute('aria-pressed', String(i === scene)));
      boards.forEach((el, i) => (el.hidden = i !== scene));
      shown = scene;
    }
    let who = '';
    for (const line of lines) {
      const on = time >= Number(line.dataset.line) && time < Number(line.dataset.to);
      line.toggleAttribute('data-on', on);
      if (on && line.dataset.who) who = line.dataset.who;
    }
    if (who === speaker) return;
    speaker = who;
    for (const portrait of portraits) portrait.toggleAttribute('data-on', portrait.dataset.portrait === who);
    if (who) tell({ kind: 'line', who });
  };

  let frame = 0;
  let onScreen = false;
  /** The visitor paused it. A video that left the screen is not held. */
  let held = false;
  const hold = (on: boolean) => {
    if (on) clock.pause();
    else clock.play();
    if (on === held) return;
    held = on;
    tell({ kind: on ? 'pause' : 'play' });
  };
  /** Where the visitor jumped to, until the video is there. */
  let target: { readonly time: number; readonly until: number } | null = null;
  const follow = () => {
    frame = 0;
    const now = clock.time;
    if (target && (Math.abs(now - target.time) < 1 || performance.now() > target.until)) target = null;
    show(target?.time ?? now);
    playButton.setAttribute('aria-pressed', String(clock.paused));
    if (onScreen && !document.hidden && (target || !clock.paused)) frame = requestAnimationFrame(follow);
  };
  const kick = () => {
    if (!frame) frame = requestAnimationFrame(follow);
  };

  preview?.addEventListener('playing', kick);
  preview?.addEventListener('seeked', kick);
  document.addEventListener('lt-sound', () => {
    // A tap on the speaker of a paused episode plays it.
    if (sound.has(host) && held) hold(false);
    kick();
  });
  document.addEventListener('visibilitychange', kick);
  new IntersectionObserver(([entry]) => {
    onScreen = entry.isIntersecting;
    if (onScreen) kick();
  }).observe(root);

  playButton.addEventListener('click', (event) => {
    // The clip around the button turns the sound on and off.
    event.stopPropagation();
    hold(!clock.paused);
    kick();
  });

  scenes.forEach((scene, index) =>
    scene.addEventListener('click', () => {
      const from = clock.time;
      const time = starts[index] + 0.05;
      target = { time, until: performance.now() + 6000 };
      clock.time = time;
      show(time);
      hold(false);
      kick();
      tell({ kind: 'jump', from: from / seconds, to: starts[index] / seconds });
    }),
  );
}
