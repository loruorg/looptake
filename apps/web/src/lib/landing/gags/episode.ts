/**
 * Around the episode. A jump to another scene: the red playhead is there at once, and Gemini runs after
 * it along the top of the scenes. A pause: Claude comes up behind the player and waits until it plays.
 */
import { ease, play, type Gag } from '../../cast/director';
import type { EpisodeEvent } from '../timeline';
import { dip, dismiss, edges, enter, summon } from './stage';
import { runTo } from './run';

export async function episode(root: HTMLElement): Promise<void> {
  const player = root.querySelector<HTMLElement>('figure')!;
  const lane = root.querySelector<HTMLElement>('.lt-lane-scenes')!;
  const tracks = root.querySelector<HTMLElement>('[data-tracks]')!;
  const scenes = [...root.querySelectorAll<HTMLElement>('[data-scene]')];
  const claude = await enter(root, 'episode-claude');
  if (!claude) return;
  const hidden = () => ({ y: claude.size * 1.05 });
  const waiting = () => ({ y: claude.size * 0.58 });
  let up = false;
  claude.reset(hidden());
  claude.show(false);

  const come: Gag = async (cut) => {
    try {
      claude.show(true);
      claude.reset(hidden());
      await cut.wait(260);
      await cut.move(claude, waiting(), 420, ease.over);
      up = true;
    } finally {
      claude.reset(up ? waiting() : hidden());
      claude.show(up);
    }
  };
  const leave: Gag = async (cut) => {
    if (!up) return;
    try {
      await cut.move(claude, hidden(), 260, ease.back);
      dip(player, 3);
    } finally {
      up = false;
      claude.reset(hidden());
      claude.show(false);
    }
  };

  const chase = (from: number, to: number): Gag => async (cut) => {
    const her = summon(tracks, 'clamp(3.5rem, 3rem + 1.4vw, 4.25rem)');
    try {
      const rail = edges(her, lane);
      // The name of the track is above the corner of the first scene, so she stays to the right of it.
      const x = (share: number) => rail.left + Math.max(rail.width * share, her.size * 1.35);
      await runTo(cut, her, { from: x(from), to: x(to), y: rail.top + 2 });
      const scene = scenes.find((el) => el.getAttribute('aria-pressed') === 'true');
      if (scene) dip(scene, 6, to > from ? 1 : -1);
      await her.start('gemini-rest');
      await cut.wait(1800);
      await cut.move(her, { alpha: 0 }, 200, ease.in);
    } finally {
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
