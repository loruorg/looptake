/** The storyboard is ready: DeepSeek jumps for the last frame, hangs from it, climbs up and stays there. */
import { onFirstView, play, type Gag } from '../../cast/director';
import { beats, dip, dismiss, edges, summon } from './stage';

export function agent(root: HTMLElement): void {
  const boards = root.querySelector<HTMLElement>('[data-boards]')!;
  const last = [...boards.querySelectorAll<HTMLElement>(':scope > span')].pop()!;
  const climb: Gag = async (cut) => {
    // The frames of the example come in first.
    await cut.wait(2900);
    const her = summon(boards, 'clamp(5.5rem, 4.5rem + 2.5vw, 7.5rem)');
    let stays = false;
    try {
      const box = edges(her, last);
      Object.assign(her.at, { x: box.mid, y: box.top + 2 });
      stays = await cut.take(her, 'deepseek-miss', { each: beats([[0.75, () => dip(last, 11, 1.6)], [3.1, () => dip(last, 7)]]) });
    } finally {
      if (!stays) dismiss(her);
      else {
        her.host.style.left = `${(her.at.x / boards.clientWidth) * 100}%`;
        her.host.style.top = `${her.at.y}px`;
        her.reset();
        void her.start('deepseek-sit');
      }
    }
  };
  onFirstView(boards, () => void play(root, climb, false), 0.6);
}
