/**
 * GPT and Claude stand on the cards beside the middle one. Each time the feed swipes, the floor leaves: they
 * jump, their card slides away below them, and they land on the next one. A narrow screen has room for GPT
 * alone, on the middle card.
 */
import { Resident, type Spot } from '../../cast/resident';
import type { FeedMove } from '../feed';
import { host } from './stage';

export function feed(root: HTMLElement): void {
  const cards = [...root.querySelectorAll<HTMLElement>('[data-card]')];
  const small = matchMedia('(max-width: 40rem)').matches;
  const cardAt = (place: number) => cards.find((card) => card.dataset.place === String(place))!;

  const live = (who: 'gpt' | 'claude', place: number, share: number, late: number) => {
    const home = (steps = 0): Spot => ({ on: cardAt(place + steps), share });
    const one = new Resident(host(root, who), { who, edges: () => [cardAt(place)], home, habits: small ? ['hop'] : ['hop', 'stroll'] });
    root.addEventListener('lt-feed', (event) => {
      const { steps, asked, soon } = (event as CustomEvent<FeedMove>).detail;
      // She hears of a swipe that the feed makes itself a moment before it, and has time to crouch.
      if (asked === soon) return;
      const next = home(soon ? steps : 0);
      setTimeout(() => one.ask((cut) => one.jump(cut, next, { skip: asked ? 0.45 : 0.1 })), late);
    });
  };

  live('gpt', small ? 0 : -1, small ? 0.8 : 0.45, 0);
  if (!small) live('claude', 1, 0.55, 90);
}
