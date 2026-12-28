/**
 * The hero feed: one clip in the middle, its neighbours beside it, and a swipe to the next one every
 * few seconds. Each card carries `data-place`, its distance from the middle, and the stylesheet
 * moves it. A tap on a neighbour brings it to the middle. With sound on, a clip plays to its end and
 * then the feed swipes on.
 *
 * It waits while the pointer is over it, while it is paused, off screen or in a hidden tab. Under
 * reduced motion or Save-Data nothing plays by itself: the visitor taps.
 */
import { prefersReducedMotion } from '../motion';

const STAY_MS = 6500;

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
  let loud = false;
  let paused = still;
  let hovered = false;
  let onScreen = false;
  let timer = 0;

  const running = () => onScreen && !document.hidden;

  const schedule = () => {
    clearTimeout(timer);
    if (paused || hovered || loud || !running()) return;
    timer = window.setTimeout(() => go(at + 1), STAY_MS);
  };

  const play = (video: HTMLVideoElement) => {
    if (!video.src) video.src = (small ? video.dataset.preview : video.dataset.medium) ?? '';
    video.play().catch(() => {});
  };

  const sync = () => {
    cards.forEach((card, index) => {
      const video = videos[index];
      const place = placeOf(index, at, cards.length);
      const active = place === 0;
      if (active && loud) {
        const full = video.dataset.full ?? '';
        if (video.getAttribute('src') !== full) video.src = full;
        video.muted = false;
        video.loop = false;
      } else {
        video.muted = true;
        video.loop = true;
      }
      if (running() && Math.abs(place) <= reach && (!paused || (active && loud))) play(video);
      else video.pause();
    });
    schedule();
  };

  const go = (next: number) => {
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
    if (loud) videos[at].currentTime = 0;
    sync();
  };

  const setLoud = (on: boolean) => {
    loud = on;
    soundButton.setAttribute('aria-pressed', String(on));
    feed.toggleAttribute('data-loud', on);
    if (on) videos[at].currentTime = 0;
    sync();
  };

  const setPaused = (on: boolean) => {
    paused = on;
    pauseButton.setAttribute('aria-pressed', String(on));
    feed.toggleAttribute('data-paused', on);
    if (on && loud) return setLoud(false);
    sync();
  };

  cards.forEach((card, index) => {
    videos[index].addEventListener('playing', () => (videos[index].dataset.on = ''), { once: true });
    videos[index].addEventListener('ended', () => index === at && loud && go(at + 1));
    card.addEventListener('click', () => (index === at ? setLoud(!loud) : go(index)));
  });
  soundButton.addEventListener('click', () => setLoud(!loud));
  pauseButton.addEventListener('click', () => setPaused(!paused));

  if (matchMedia('(hover: hover)').matches) {
    feed.addEventListener('pointerenter', () => ((hovered = true), schedule()));
    feed.addEventListener('pointerleave', () => ((hovered = false), schedule()));
  }
  let touch = 0;
  feed.addEventListener('touchstart', (event) => (touch = event.touches[0].clientX), { passive: true });
  feed.addEventListener('touchend', (event) => {
    const moved = event.changedTouches[0].clientX - touch;
    if (Math.abs(moved) > 40) go(at + (moved < 0 ? 1 : -1));
  });

  feed.toggleAttribute('data-paused', paused);
  pauseButton.setAttribute('aria-pressed', String(paused));
  document.addEventListener('visibilitychange', sync);
  const begin = () =>
    new IntersectionObserver(
      ([entry]) => {
        onScreen = entry.isIntersecting;
        if (!onScreen && loud) setLoud(false);
        else sync();
      },
      { threshold: 0.2 },
    ).observe(feed);
  if (document.readyState === 'complete') begin();
  else addEventListener('load', begin, { once: true });
}
