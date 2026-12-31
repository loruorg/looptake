/**
 * The hero feed: one clip in the middle, its neighbours beside it, and a swipe to the next one every
 * few seconds. Each card carries `data-place`, its distance from the middle, and the stylesheet
 * moves it. A tap on a neighbour brings it to the middle. With sound on, a clip plays to its end and
 * then the feed swipes on; `sound.ts` owns the sound.
 *
 * It waits while the pointer is over it, while it is paused, off screen or in a hidden tab. Under
 * reduced motion or Save-Data nothing plays by itself: the visitor taps.
 */
import { prefersReducedMotion } from '../motion';
import { onScreen as onCanvas } from './screen';
import { sound, type Source } from './sound';

const STAY_MS = 6500;
/** The characters on the cards hear of a swipe this long before it. */
const WARN_MS = 420;

/** What `lt-feed` tells the characters: how many cards the feed moves, and who moves it. */
export interface FeedMove {
  readonly steps: number;
  /** The visitor did it. */
  readonly asked: boolean;
  /** It has not happened yet: it comes in a moment. */
  readonly soon: boolean;
}

/** The signed distance from `at` to `index` around a ring of `count`: -3 to 3 for seven cards. */
export function placeOf(index: number, at: number, count: number): number {
  const ahead = (((index - at) % count) + count) % count;
  return ahead > count / 2 ? ahead - count : ahead;
}

export function startFeed(): void {
  const feed = document.querySelector<HTMLElement>('[data-feed]');
  if (!feed) return;
  const cards = [...feed.querySelectorAll<HTMLElement>('[data-card]')];
  const videos = cards.map((card) => card.querySelector('video')!);
  const chats = [...feed.querySelectorAll<HTMLElement>('[data-chat]')];
  const chrome = feed.querySelector<HTMLElement>('[data-chrome]')!;
  const soundButton = feed.querySelector<HTMLButtonElement>('[data-feed-sound]')!;
  const pauseButton = feed.querySelector<HTMLButtonElement>('[data-feed-pause]')!;

  const connection = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection;
  const still = prefersReducedMotion() || connection?.saveData === true;
  const small = matchMedia('(max-width: 40rem)').matches;
  /** How far from the middle a clip still plays. */
  const reach = small ? 1 : 2;

  let at = 0;
  let paused = still;
  let hovered = false;
  let onScreen = false;
  let timer = 0;

  const running = () => onScreen && !document.hidden;
  const loud = () => sound.has(cards[at]);

  const tell = (detail: FeedMove) => feed.dispatchEvent(new CustomEvent<FeedMove>('lt-feed', { detail }));

  const schedule = () => {
    clearTimeout(timer);
    if (paused || hovered || loud() || !running()) return;
    timer = window.setTimeout(() => {
      tell({ steps: 1, asked: false, soon: true });
      timer = window.setTimeout(() => go(at + 1, false), WARN_MS);
    }, STAY_MS);
  };

  const play = (video: HTMLVideoElement) => {
    if (!video.src) video.src = (small ? video.dataset.preview : video.dataset.medium) ?? '';
    onCanvas(video);
    video.play().catch(() => {});
  };

  const sync = () => {
    cards.forEach((_, index) => {
      if (running() && !paused && Math.abs(placeOf(index, at, cards.length)) <= reach) play(videos[index]);
      else videos[index].pause();
    });
    schedule();
  };

  const sources = cards.map((card, index): Source => ({
    host: card,
    preview: videos[index],
    full: videos[index].dataset.full ?? '',
    title: card.dataset.title ?? '',
    ready: () => index === at && !paused,
    ended: () => index === at && go(at + 1, false),
  }));
  sources.forEach(sound.add);

  const go = (next: number, asked: boolean) => {
    const heard = loud();
    const steps = placeOf(((next % cards.length) + cards.length) % cards.length, at, cards.length);
    at = ((next % cards.length) + cards.length) % cards.length;
    cards.forEach((card, index) => {
      const place = placeOf(index, at, cards.length);
      // A card that goes round from one end to the other does not fly across the middle.
      card.toggleAttribute('data-wrap', Math.abs(place - Number(card.dataset.place)) > 1 && Math.abs(place) === Math.floor(cards.length / 2));
      card.dataset.place = String(place);
      card.toggleAttribute('data-middle', place === 0);
    });
    chats.forEach((chat, index) => (chat.hidden = index !== at));
    chrome.dataset.network = cards[at].dataset.network;
    if (heard) sound.hear(sources[at], 0);
    sync();
    tell({ steps, asked, soon: false });
  };

  const setPaused = (on: boolean) => {
    paused = on;
    pauseButton.setAttribute('aria-pressed', String(on));
    feed.toggleAttribute('data-paused', on);
    if (on && loud()) sound.hush();
    sync();
  };

  const toggle = (event: Event) => {
    if (paused && !still) setPaused(false);
    sound.toggle(sources[at], event.timeStamp);
  };
  cards.forEach((card, index) => {
    videos[index].addEventListener('playing', () => (videos[index].dataset.on = ''), { once: true });
    card.addEventListener('click', (event) => (index === at ? toggle(event) : go(index, true)));
  });
  soundButton.addEventListener('click', toggle);
  pauseButton.addEventListener('click', () => setPaused(!paused));
  document.addEventListener('lt-sound', () => {
    soundButton.setAttribute('aria-pressed', String(loud()));
    feed.toggleAttribute('data-loud', loud());
    schedule();
  });

  if (matchMedia('(hover: hover)').matches) {
    feed.addEventListener('pointerenter', () => ((hovered = true), schedule()));
    feed.addEventListener('pointerleave', () => ((hovered = false), schedule()));
  }
  let touch = 0;
  feed.addEventListener('touchstart', (event) => (touch = event.touches[0].clientX), { passive: true });
  feed.addEventListener('touchend', (event) => {
    const moved = event.changedTouches[0].clientX - touch;
    if (Math.abs(moved) > 40) go(at + (moved < 0 ? 1 : -1), true);
  });

  feed.toggleAttribute('data-paused', paused);
  pauseButton.setAttribute('aria-pressed', String(paused));
  document.addEventListener('visibilitychange', sync);
  const begin = () =>
    new IntersectionObserver(
      ([entry]) => {
        onScreen = entry.isIntersecting;
        sync();
      },
      { threshold: 0.2 },
    ).observe(feed);
  if (document.readyState === 'complete') begin();
  else addEventListener('load', begin, { once: true });
}
