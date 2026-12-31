/**
 * The sound of the page. One `<video>` carries it and moves into the clip that the visitor hears, on
 * top of the silent preview and at the same moment, so two clips can never sound at the same time.
 * It is always the same element: a browser that allows sound after a tap keeps allowing it here.
 *
 * A tap on a clip (`[data-sound-host]`) or its speaker starts its sound. The page control
 * (`[data-page-sound]`) starts the clip in the middle of the screen. Once sound is on, it follows the
 * visitor: to the clip under the pointer, and to the next clip in view when this one leaves.
 */

/** Something that can be heard. */
export interface Source {
  readonly host: HTMLElement;
  readonly preview: HTMLVideoElement;
  /** The file with the sound. */
  readonly full: string;
  readonly title: string;
  readonly button?: HTMLButtonElement | null;
  /** Called at the end of the clip. Without it the clip loops. */
  readonly ended?: () => void;
  /** Whether the page may choose it by itself. */
  readonly ready?: () => boolean;
}

export interface View {
  /** The part of the clip on screen, 0 to 1. */
  readonly share: number;
  /** How far its middle is from the middle of the screen, in screen heights. */
  readonly away: number;
}

/** A clip loses the sound when less than this is on screen. */
export const KEEP = 0.15;
const TAKE = 0.6;
/** A click this soon after the sound came to a clip by itself means "sound", not "off". */
const CAME_MS = 1000;

/**
 * The clip to hear: the one that has the sound while enough of it shows, else the most central one.
 * `asked` says that the visitor pressed the control: then a clip that only partly shows will do.
 */
export function choose(views: readonly View[], now: number, asked = false): number {
  if (now >= 0 && (views[now]?.share ?? 0) >= KEEP) return now;
  let best = -1;
  views.forEach((view, i) => {
    if (view.share >= TAKE && (best < 0 || view.away < views[best].away)) best = i;
  });
  if (best < 0 && asked) {
    views.forEach((view, i) => {
      if (view.share >= KEEP && (best < 0 || view.share > views[best].share)) best = i;
    });
  }
  return best;
}

function viewOf(host: HTMLElement): View {
  const box = host.getBoundingClientRect();
  const wide = Math.max(0, Math.min(box.right, innerWidth) - Math.max(box.left, 0));
  const tall = Math.max(0, Math.min(box.bottom, innerHeight) - Math.max(box.top, 0));
  const across = (box.left + box.width / 2 - innerWidth / 2) / innerHeight;
  const down = (box.top + box.height / 2 - innerHeight / 2) / innerHeight;
  return { share: box.width && box.height ? (wide * tall) / (box.width * box.height) : 0, away: Math.hypot(across * 0.6, down) };
}

const sources: Source[] = [];
let player: HTMLVideoElement | null = null;
let current: Source | null = null;
/** When the sound came to its clip with no click: by a scroll or under the pointer. */
let came = -CAME_MS;
/** The visitor wants sound on this page. */
let on = false;
/** The browser refused to start the sound. The next tap tries again. */
let refused = false;
let control: HTMLButtonElement | null = null;

function show(): void {
  for (const { host, button } of sources) {
    const mine = current?.host === host;
    host.toggleAttribute('data-loud', mine);
    button?.setAttribute('aria-pressed', String(mine));
  }
  if (control) {
    control.setAttribute('aria-pressed', String(on && !refused));
    const name = control.querySelector('[data-page-sound-title]');
    if (name) name.textContent = on && current ? current.title : '';
  }
  document.dispatchEvent(new CustomEvent('lt-sound', { detail: { host: current?.host ?? null } }));
}

function make(): HTMLVideoElement {
  const video = document.createElement('video');
  video.playsInline = true;
  video.className = 'lt-loud';
  video.setAttribute('aria-hidden', 'true');
  video.tabIndex = -1;
  video.addEventListener('playing', () => {
    video.dataset.on = '';
    current?.host.removeAttribute('data-buffering');
  });
  video.addEventListener('waiting', () => current?.host.setAttribute('data-buffering', ''));
  video.addEventListener('ended', () => current?.ended?.());
  return video;
}

/** Takes the sound away from the clip that has it. */
function release(): void {
  if (!player || !current) return;
  player.pause();
  const { preview, host } = current;
  host.removeAttribute('data-buffering');
  if (!preview.paused && Number.isFinite(player.currentTime)) preview.currentTime = player.currentTime;
  delete player.dataset.on;
  player.remove();
  current = null;
}

/** Gives the sound to a clip, from where its picture is, or from `at` seconds. */
function hear(source: Source, at?: number): void {
  const same = current?.host === source.host;
  if (!same) release();
  player ??= make();
  const video = player;
  const from = at ?? (same ? video.currentTime : source.preview.currentTime);
  current = source;
  on = true;
  refused = false;
  if (!same) source.preview.after(video);
  if (!same) source.host.setAttribute('data-buffering', '');
  video.loop = !source.ended;
  if (video.getAttribute('src') !== source.full) video.src = source.full;
  const seek = () => {
    if (current === source && Math.abs(video.currentTime - from) > 0.05) video.currentTime = from;
  };
  if (video.readyState >= HTMLMediaElement.HAVE_METADATA) seek();
  else video.addEventListener('loadedmetadata', seek, { once: true });
  show();
  video.play().catch((error: unknown) => {
    // A newer choice also ends a play request. Only a refusal by the browser stops the sound.
    if (current !== source || !(error instanceof DOMException) || error.name === 'AbortError') return;
    release();
    refused = true;
    show();
  });
}

function hush(): void {
  on = false;
  release();
  show();
}

/** Looks at the screen and moves the sound if its clip has left. */
function follow(asked = false): void {
  if (!on || document.hidden) return;
  const able = sources.filter((source) => source === current || (source.ready?.() ?? true));
  const next = choose(able.map(({ host }) => viewOf(host)), current ? able.indexOf(current) : -1, asked);
  if (next < 0) {
    if (current) {
      release();
      show();
    }
  } else if (able[next] !== current && !refused) {
    came = performance.now();
    hear(able[next]);
  }
}

export const sound = {
  add(source: Source): void {
    sources.push(source);
  },
  hear,
  hush,
  /** A click at `when`, on the clock of the page. */
  toggle(source: Source, when: number): void {
    if (current?.host !== source.host) hear(source);
    else if (when - came >= CAME_MS) hush();
  },
  /** Whether this clip has the sound now. */
  has: (host: Element): boolean => current?.host === host,
  get on(): boolean {
    return on;
  },
  /** The video that the visitor sees on a clip: the one with sound, else its preview. */
  clock: (host: Element, preview: HTMLVideoElement): HTMLVideoElement => (player && current?.host === host ? player : preview),
};

/** Finds the clips and the page control. The feed adds its own cards. */
export function startSound(): void {
  const canHover = matchMedia('(hover: hover) and (pointer: fine)').matches;
  for (const host of document.querySelectorAll<HTMLElement>('[data-sound-host]')) {
    const preview = host.querySelector('video');
    const full = preview?.dataset.soundSrc;
    if (!preview || !full) continue;
    const source: Source = { host, preview, full, title: host.dataset.title ?? '', button: host.querySelector<HTMLButtonElement>('[data-sound]') };
    sound.add(source);
    host.addEventListener('click', (event) => {
      if (!(event.target as Element).closest('a')) sound.toggle(source, event.timeStamp);
    });
    if (canHover) {
      host.addEventListener('pointerenter', (event) => {
        if (!on || current === source) return;
        came = event.timeStamp;
        hear(source);
      });
    }
  }

  control = document.querySelector<HTMLButtonElement>('[data-page-sound]');
  control?.addEventListener('click', () => {
    if (on && !refused) return hush();
    on = true;
    refused = false;
    follow(true);
    show();
  });

  // A clip can leave by a scroll, or because its row drifts or its tab closes.
  let timer = 0;
  addEventListener('scroll', () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => follow(), 140);
  }, { passive: true });
  setInterval(() => follow(), 700);
  document.addEventListener('visibilitychange', () => {
    if (!player || !current) return;
    if (document.hidden) player.pause();
    else if (current.preview.dataset.held === undefined) player.play().catch(() => {});
  });
  show();
}
