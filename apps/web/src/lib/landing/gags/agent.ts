/**
 * The storyboard frames are four stepping stones. DeepSeek dives over them when they appear, belly-slides
 * into the last one and pushes them together. They spring back and she ends up on the last frame.
 */
import { ease, onFirstView, play, type Gag } from '../../cast/director';
import { dip, dismiss, edges, shove, summon, warm } from './stage';

export function agent(root: HTMLElement): void {
  const boards = root.querySelector<HTMLElement>('[data-boards]')!;
  const frames = [...boards.querySelectorAll<HTMLElement>(':scope > span')];
  warm('deepseek/dive', 'deepseek/slide', 'deepseek/sulk', 'deepseek/crouch');

  const slide: Gag = async (cut) => {
    // The frames of the example come in first.
    await cut.wait(2900);
    const her = await summon(boards, 'deepseek/crouch', 'clamp(5rem, 4rem + 2.5vw, 7rem)');
    her.flip = true;
    let stays = false;
    try {
      const spots = frames.map((frame) => edges(her, frame));
      const size = her.size;
      Object.assign(her.at, { x: spots[0].mid, y: spots[0].top - size * 1.2, alpha: 0 });
      void cut.move(her, { alpha: 1 }, 90).catch(() => {});
      await cut.move(her, { y: spots[0].top + 2 }, 230, ease.in);
      her.knock(-1);
      dip(frames[0], 11, -2);
      await cut.wait(230);
      await cut.move(her, { tall: 0.8, wide: 1.12 }, 110, ease.out);
      Object.assign(her.at, { tall: 1, wide: 1 });
      await her.pose('deepseek/dive', 0);
      await cut.leap(her, spots[2].left, spots[2].top + size * 0.02, size * 0.5, 420, 0.14);
      await her.pose('deepseek/slide', 0);
      her.at.turn = 0;
      her.at.y = spots[2].top + 2;
      her.knock(-0.7);
      dip(frames[2], 9, 2);
      const push = (frame: number, by: number) => shove(frames[frame], by, 640, 0, by / 5);
      await cut.move(her, { x: spots[3].left + size * 0.1 }, 240, ease.line);
      push(3, 13);
      push(2, 9);
      push(1, 5);
      await cut.move(her, { x: spots[3].mid }, 300, ease.out);
      await cut.wait(200);
      her.flip = false;
      await her.pose('deepseek/sulk', 0.9);
      her.at.y = spots[3].top + 2;
      dip(frames[3], 6);
      stays = true;
    } finally {
      if (!stays) dismiss(her);
      else {
        const { x, y } = her.at;
        her.host.style.left = `${(x / boards.clientWidth) * 100}%`;
        her.host.style.top = `${y}px`;
        her.host.removeAttribute('data-flip');
        her.reset();
        frames[3].addEventListener('pointerenter', () => her.knock(0.6));
      }
    }
  };
  onFirstView(boards, () => void play(root, slide, false), 0.6);
}
