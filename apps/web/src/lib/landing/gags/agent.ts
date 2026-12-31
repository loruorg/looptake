/**
 * The storyboard comes in frame by frame, and DeepSeek jumps from each one to the next as it lands. She misses
 * the last one, hangs from it, climbs up and sits there as if she meant it.
 */
import { hop, rise } from '../../cast/moves';
import { firstTurn, type Gag } from '../../cast/director';
import { Ledge } from '../../cast/ledge';
import { beats, dip, dismiss, edges, summon } from './stage';

export function agent(root: HTMLElement): void {
  const boards = root.querySelector<HTMLElement>('[data-boards]')!;
  const frames = [...boards.querySelectorAll<HTMLElement>(':scope > span')];
  const last = frames[frames.length - 1];
  const climb: Gag = async (cut) => {
    const her = summon(boards, 'clamp(5.5rem, 4.5rem + 2.5vw, 7.5rem)');
    const on = (frame: HTMLElement) => () => {
      const box = edges(her, frame);
      const ledge = Ledge.of(frame);
      return { x: box.mid, y: box.top - ledge.lift + ledge.sag(0.5) + 1 };
    };
    let stays = false;
    try {
      await Promise.all([cut.wait(2150), cut.until(her.load('deepseek-hop').catch(() => null))]);
      await rise(cut, her, 'deepseek', on(frames[0]), () => dip(frames[0], 9));
      await hop(cut, her, 'deepseek', { from: on(frames[0]), to: on(frames[1]), on: () => dip(frames[1], 9, 1), rate: 1.3, skip: 0.15 });
      await hop(cut, her, 'deepseek', { from: on(frames[1]), to: on(frames[2]), on: () => dip(frames[2], 9, -1), rate: 1.3, skip: 0.15 });
      await cut.until(her.load('deepseek-miss').catch(() => null));
      // In the drawing she jumps from below the edge, so she drops behind the frame for it.
      const box = edges(her, last);
      Object.assign(her.at, { x: box.mid, y: box.top + 2 });
      stays = await cut.take(her, 'deepseek-miss', { blend: true, each: beats([[0.79, () => dip(last, 12, 1.6)], [3.1, () => dip(last, 7)]]) });
    } finally {
      if (!stays) dismiss(her);
      else {
        her.host.style.left = `${(her.at.x / boards.clientWidth) * 100}%`;
        her.host.style.top = `${her.at.y}px`;
        her.reset();
        void her.start('deepseek-rest');
      }
    }
  };
  firstTurn(boards, root, climb, 0.6);
}
