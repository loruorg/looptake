/**
 * DeepSeek sits on the middle card. When the visitor swipes, she jumps for the next card, misses, hangs
 * from its top edge by her tail, kicks twice and pulls herself up. When the feed moves by itself she
 * only hops.
 */
import { ease, play, type Gag } from '../../cast/director';
import { dip, edges, enter } from './stage';
import type { FeedMove } from '../feed';

/** Her fluke in the belly-slide drawing, from her foot point, in standing heights. */
const FLUKE = { x: 0.435, y: -0.628 };

export async function feed(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'feed', 'deepseek/crouch', 'deepseek/dive', 'deepseek/slide');
  if (!her) return;
  const middle = () => root.querySelector<HTMLElement>('[data-middle]')!;
  const icon = root.querySelector('.lt-feed-network')!;

  const missed = (way: number): Gag => async (cut) => {
    const card = middle();
    const wide = edges(her, root).width;
    const step = Math.min(card.offsetWidth * 0.5, wide * 0.3);
    const size = her.size;
    try {
      her.flip = way > 0;
      await her.pose('deepseek/crouch', 0.5);
      // The old card carries her away while she gets ready.
      await cut.move(her, { x: -way * step, tall: 0.82, wide: 1.1 }, 170, ease.out);
      Object.assign(her.at, { tall: 1, wide: 1 });
      await her.pose('deepseek/dive', 0);
      const hook = { x: -way * card.offsetWidth * 0.12, y: 2 };
      await cut.leap(her, hook.x - way * size * 0.1, size * 0.62, size * 0.45, 330, way * 0.5);
      await her.pose('deepseek/slide', 0);
      her.knock(0.7);
      dip(card, 7, way * 0.8);
      // The tail holds the edge. She swings under it.
      await cut.run(620, (t) => {
        const swing = Math.cos(t * Math.PI * 4) * (1 - t) * 0.55;
        const turn = way * (1.12 + swing);
        const fx = -way * FLUKE.x * size;
        const fy = FLUKE.y * size;
        her.at.turn = turn;
        her.at.x = hook.x - (fx * Math.cos(turn) - fy * Math.sin(turn));
        her.at.y = hook.y - (fx * Math.sin(turn) + fy * Math.cos(turn));
      });
      her.knock(-0.5);
      await cut.wait(60);
      void her.pose('deepseek/crouch', 0);
      await cut.leap(her, 0, 0, size * 0.5, 340, 0);
      her.flip = false;
      await her.pose('deepseek/sulk', 0);
      her.knock(-0.9);
      dip(middle(), 8, 0.6);
      dip(icon, -12);
      await cut.wait(260);
    } finally {
      her.reset();
      void her.pose('deepseek/sulk', 0);
    }
  };

  /** The card changes under her: one small hop. */
  const hop: Gag = async (cut) => {
    try {
      await cut.leap(her, 0, 0, her.size * 0.22, 380);
      her.knock(-0.5);
      dip(middle(), 4);
    } finally {
      her.reset();
    }
  };

  root.addEventListener('lt-feed', (event) => {
    const { steps, asked } = (event as CustomEvent<FeedMove>).detail;
    void play(root, asked ? missed(Math.sign(steps) || 1) : hop, asked);
  });
}
