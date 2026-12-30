/**
 * DeepSeek sits on the middle card. When the visitor swipes, the old card takes her away: she drops,
 * jumps for the new one, hangs from its edge, climbs up and sits down as if she meant it.
 */
import { ease, play, type Gag } from '../../cast/director';
import type { FeedMove } from '../feed';
import { beats, dip, enter } from './stage';

export async function feed(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'feed', 'deepseek-miss');
  if (!her) return;
  const card = () => root.querySelector<HTMLElement>('[data-middle]')!;

  const miss = (way: number): Gag => async (cut) => {
    try {
      await cut.move(her, { x: -way * her.size * 0.5, y: her.size * 0.5 }, 150, ease.in);
      const marks = beats([[0.79, () => dip(card(), 7, way * 0.6)], [3.1, () => dip(card(), 6)]]);
      Object.assign(her.at, { x: 0, y: 0 });
      await cut.take(her, 'deepseek-miss', { rate: 1.15, each: marks });
    } finally {
      her.reset();
      void her.start('deepseek-sit');
    }
  };

  root.addEventListener('lt-feed', (event) => {
    const { steps, asked } = (event as CustomEvent<FeedMove>).detail;
    if (asked) void play(root, miss(Math.sign(steps) || 1));
  });
}
