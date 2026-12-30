/**
 * Gemini runs along the seven posts and stamps the network icons on as she passes. She runs past
 * Sunday, scrambles back and stands there out of breath.
 */
import { onFirstView, play, type Gag } from '../../cast/director';
import { runTo } from './run';
import { dip, edges, enter } from './stage';

export async function week(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'week', 'gemini-run', 'gemini-stop');
  if (!her) return;
  const posts = [...root.querySelectorAll<HTMLElement>('[data-post]')].filter((post) => post.offsetWidth > 0);
  const icons = posts.map((post) => post.querySelector<HTMLElement>('[data-icon]')!);

  const stamp = (i: number) => {
    icons[i].style.scale = '1';
    icons[i].animate([{ scale: '1.9', rotate: '-22deg' }, { scale: '0.86', rotate: '4deg', offset: 0.55 }, { scale: '1', rotate: '0deg' }], { duration: 320, easing: 'ease-out' });
    dip(posts[i], 11, i % 2 ? -1.4 : 1.4);
  };

  const run: Gag = async (cut) => {
    const spots = posts.map((post) => edges(her, post));
    const last = spots[spots.length - 1];
    icons.forEach((icon) => (icon.style.scale = '0'));
    try {
      await runTo(cut, her, { from: spots[0].left - her.size, to: last.right, y: 0, over: posts.map((_, i) => ({ x: spots[i].mid, act: () => stamp(i) })) });
    } finally {
      icons.forEach((icon) => icon.style.removeProperty('scale'));
      her.reset();
      void her.start('gemini-rest');
    }
  };
  onFirstView(root, () => void play(root, run, false), 0.5);
  posts.forEach((post, i) => post.addEventListener('pointerenter', () => stamp(i)));
}
