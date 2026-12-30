/**
 * Gemini runs along the seven posts and stamps the network icons on with her feet. Each post gives way
 * under her. She misses Sunday, runs on air, scrambles back and lands on it, and its icon lands on her.
 */
import { ease, onFirstView, play, type Gag } from '../../cast/director';
import type { PoseId } from '../../cast/rigs';
import { dip, edges, enter, shove } from './stage';

const RUN = ['gemini/run0', 'gemini/run1', 'gemini/run2', 'gemini/run3'] as const satisfies readonly PoseId[];

export async function week(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'week', ...RUN, 'gemini/pin', 'gemini/front');
  if (!her) return;
  const posts = [...root.querySelectorAll<HTMLElement>('[data-post]')].filter((post) => post.offsetWidth > 0);
  const icons = posts.map((post) => post.querySelector<HTMLElement>('[data-icon]')!);
  const last = posts.length - 1;

  /** An icon that a foot stamps on. */
  const stamp = (i: number) => {
    icons[i].style.scale = '1';
    icons[i].animate([{ scale: '1.9', rotate: '-22deg' }, { scale: '0.86', rotate: '4deg', offset: 0.55 }, { scale: '1', rotate: '0deg' }], { duration: 320, easing: 'ease-out' });
    dip(posts[i], 12, i % 2 ? -1.6 : 1.6);
  };

  const run: Gag = async (cut) => {
    const spots = posts.map((post) => edges(her, post));
    const size = her.size;
    const lift = size * 0.3;
    const pace = 175;
    icons.forEach((icon) => (icon.style.scale = '0'));
    try {
      Object.assign(her.at, { x: spots[0].left - size * 1.6, y: 0 });
      await her.pose('gemini/run0', 0);
      let foot = 0;
      for (let i = 0; i < last; i += 1) {
        // In the air, then on the post: the drawing with the foot down shows only while it touches.
        await her.pose(RUN[foot % 2 ? 2 : 0], 0);
        await cut.leap(her, spots[i].mid, 0, lift, i ? pace : pace * 1.7, 0.05);
        await her.pose(RUN[foot % 2 ? 3 : 1], 0);
        her.knock(-0.35);
        stamp(i);
        foot += 1;
        await cut.move(her, { x: spots[i].mid + size * 0.1, y: 6 }, 55, ease.line);
      }
      // Past Sunday. There is no post there.
      await her.pose('gemini/run2', 0);
      const beyond = Math.min(spots[last].right + size * 0.25, spots[last].mid + size * 0.95);
      await cut.leap(her, beyond, -size * 0.12, lift * 1.1, 300, 0.06);
      for (let i = 0; i < 6; i += 1) {
        await her.pose(RUN[(i % 2 ? 3 : 1)], 0);
        her.at.y = -size * 0.12 + (i % 2 ? 3 : 0);
        await cut.wait(52);
      }
      her.at.turn = 0;
      await her.pose('gemini/front', 0.6);
      await cut.wait(300);
      her.flip = true;
      await her.pose('gemini/run1', 0);
      await cut.move(her, { y: size * 0.24, turn: -0.12 }, 150, ease.in);
      await her.pose('gemini/run0', 0);
      await cut.leap(her, spots[last].mid, 0, size * 0.5, 330, 0);
      her.flip = false;
      await her.pose('gemini/pin', 0);
      her.knock(-1);
      stamp(last);
      shove(posts[last - 1], -7, 420);
      await cut.wait(420);
      await her.pose('gemini/cheer', 1);
      her.knock(0.8);
      await cut.leap(her, 0, 0, size * 0.14, 260);
    } finally {
      icons.forEach((icon) => icon.style.removeProperty('scale'));
      her.reset();
      void her.pose('gemini/cheer', 0);
    }
  };

  onFirstView(root, () => void play(root, run, false), 0.5);
  // The pointer on a post brings her there, and she stamps it again.
  let stay = 0;
  posts.forEach((post, i) =>
    post.addEventListener('pointerenter', () => {
      clearTimeout(stay);
      stay = window.setTimeout(() => {
        void play(root, async (cut) => {
          const { mid } = edges(her, post);
          try {
            her.flip = mid < her.at.x;
            await her.pose('gemini/run0', 0.3);
            await cut.leap(her, mid, 0, her.size * 0.35, 260 + Math.abs(mid - her.at.x) * 0.25);
            her.flip = false;
            await her.pose('gemini/cheer', 0);
            her.knock(-0.8);
            stamp(i);
            await cut.wait(900);
          } finally {
            her.reset({ x: her.at.x });
            void her.pose('gemini/cheer', 0);
          }
        });
      }, 140);
    }),
  );
}
