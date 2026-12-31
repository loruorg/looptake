/**
 * The last row of clips moves like a train, and Gemini and DeepSeek ride on it. Before it takes them off the
 * page they go to a later clip. When both stand, Gemini cannot keep her finger to herself.
 */
import { duet, nowAndThen, scene, type Pair } from '../../cast/scene';
import { Resident, type Spot } from '../../cast/resident';
import { beats, dip, host, shared } from './stage';

export function strip(root: HTMLElement): void {
  const clips = [...root.querySelectorAll<HTMLElement>('.lt-tile')];
  /** The clip under a place on the screen. */
  const at = (x: number): Spot => {
    const under = clips.find((clip) => {
      const { left, right } = clip.getBoundingClientRect();
      return x >= left - 8 && x <= right + 8;
    }) ?? clips[0];
    const { left, width } = under.getBoundingClientRect();
    return { on: under, share: Math.min(0.92, Math.max(0.08, (x - left) / width)) };
  };
  const small = matchMedia('(max-width: 64rem)').matches;
  /** The part of the screen where each of them lives. On a wide one the words are on the left, on a narrow one above.
   * They meet further right, because the row moves to the left under them during the scene. */
  const [near, far, meet] = small ? [0.24, 0.8, 0.69] : [0.54, 0.88, 0.74];
  const [left, right] = (['gemini', 'deepseek'] as const).map(
    (who, i) => new Resident(host(root, who), { who, edges: () => clips, home: () => at(innerWidth * (i ? far : near)), habits: small ? ['hop'] : ['sit', 'hop'] }),
  );
  const pair: Pair = [left, right];

  // The row carries them to the left. Each goes back in time, one after the other.
  let until = 0;
  setInterval(() => {
    if (performance.now() < until) return;
    const late = pair.findIndex((one, i) => one.home && root.getBoundingClientRect().left + one.place().x < innerWidth * (i ? far : near) - one.actor.size * (small ? 0.2 : 0.25));
    if (late < 0 || document.hidden) return;
    const one = pair[late];
    // She may have to get up first, and then she jumps.
    until = performance.now() + 2600;
    one.ask((cut) => one.jump(cut, at(innerWidth * (late ? far : near)), { rate: 1 }));
  }, 900);

  const poke = () =>
    scene(root, pair, async (cut) => {
      const both = shared(root, left.actor);
      const floor = (by: number) => () => pair.forEach((one) => dip(one.at.on, by));
      try {
        await duet(cut, { take: 'gemini-deepseek', pair, both, rides: true, x: innerWidth * meet - root.getBoundingClientRect().left, each: beats([[2.85, floor(5)], [3.6, floor(8)], [4.25, floor(6)]]) });
      } finally {
        both.remove();
        both.host.remove();
      }
    });
  nowAndThen(root, 2600, 21000, poke);
}
