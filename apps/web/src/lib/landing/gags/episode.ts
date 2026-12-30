/**
 * Around the episode. A jump to another scene: the red playhead is there at once, and DeepSeek dives
 * after a copy of it along the top of the scenes. A pause: Claude comes up behind the player and waits
 * with her arms crossed until it plays again.
 */
import { ease, play, type Gag } from '../../cast/director';
import type { EpisodeEvent } from '../timeline';
import { dip, dismiss, edges, enter, summon, warm } from './stage';

export async function episode(root: HTMLElement): Promise<void> {
  const player = root.querySelector<HTMLElement>('figure')!;
  const lane = root.querySelector<HTMLElement>('.lt-lane-scenes')!;
  const tracks = root.querySelector<HTMLElement>('[data-tracks]')!;
  const scenes = [...root.querySelectorAll<HTMLElement>('[data-scene]')];
  warm('deepseek/dive', 'deepseek/slide', 'deepseek/sulk');
  const claude = await enter(root, 'episode-claude', 'claude/gasp', 'claude/push');
  if (!claude) return;
  const hidden = () => ({ y: claude.size * 1.08 });
  const waiting = () => ({ y: claude.size * 0.5 });
  claude.reset(hidden());
  claude.show(false);
  let up = false;

  const come: Gag = async (cut) => {
    try {
      claude.show(true);
      claude.reset(hidden());
      await claude.pose('claude/crossed', 0);
      await cut.wait(320);
      await cut.move(claude, waiting(), 420, ease.over);
      up = true;
      // An impatient foot, twice. The player feels it.
      for (let i = 0; i < 2; i += 1) {
        await cut.wait(520);
        claude.knock(0.25);
        dip(player, 2);
      }
    } finally {
      claude.reset(up ? waiting() : hidden());
      claude.show(up);
    }
  };

  const leave: Gag = async (cut) => {
    if (!up) return;
    try {
      await claude.pose('claude/gasp', 0.9);
      await cut.move(claude, { y: claude.size * 0.42 }, 90, ease.out);
      await cut.move(claude, hidden(), 190, ease.in);
      dip(player, 4);
    } finally {
      up = false;
      claude.reset(hidden());
      claude.show(false);
    }
  };

  const chase = (from: number, to: number): Gag => async (cut) => {
    const her = await summon(tracks, 'deepseek/dive', '6.25rem');
    const cap = document.createElement('i');
    cap.className = 'lt-playhead-copy';
    tracks.append(cap);
    try {
      const rail = edges(her, lane);
      const size = her.size;
      const way = Math.sign(to - from) || 1;
      const x = (share: number) => rail.left + rail.width * share;
      const end = Math.min(rail.right - size * 0.4, Math.max(rail.left + size * 0.4, x(to) - way * size * 0.1));
      // The drawing dives to the left.
      her.flip = way > 0;
      const reach = way * size * 0.62;
      const start = x(from) - reach;
      Object.assign(her.at, { x: start, y: rail.top + size * 0.05, alpha: 1 });
      const carry = () => (cap.style.translate = `${her.at.x + reach}px ${her.at.y - size * 0.02}px`);
      const far = Math.abs(end - start);
      const travel = cut.leap(her, end, rail.top - size * 0.02, size * 0.34, 300 + Math.min(260, far * 0.4), way * 0.12);
      const follow = cut.run(300 + Math.min(260, far * 0.4), carry);
      await Promise.all([travel, follow]);
      // It slips out of her hands and is where it always was.
      await her.pose('deepseek/slide', 0);
      her.at.turn = 0;
      her.at.y = rail.top + 2;
      her.knock(-0.8);
      const scene = scenes.find((el) => el.getAttribute('aria-pressed') === 'true');
      if (scene) dip(scene, 7, way);
      cap.animate([{ opacity: 1 }, { opacity: 1, scale: 1.7, offset: 0.4 }, { opacity: 0, scale: 0.4 }], { duration: 260, fill: 'forwards' });
      await cut.move(her, { x: end + way * size * 0.26 }, 360, ease.out);
      await cut.wait(260);
      await her.pose('deepseek/sulk', 0.8);
      await cut.wait(520);
      await cut.move(her, { y: rail.top + 10, tall: 0.55, alpha: 0 }, 150, ease.in);
    } finally {
      cap.remove();
      dismiss(her);
    }
  };

  root.addEventListener('lt-episode', (event) => {
    const detail = (event as CustomEvent<EpisodeEvent>).detail;
    if (detail.kind === 'pause') void play(player, come);
    if (detail.kind === 'play') void play(player, leave);
    if (detail.kind === 'jump' && Math.abs(detail.to - detail.from) > 0.02) void play(lane, chase(detail.from, detail.to));
  });
}
