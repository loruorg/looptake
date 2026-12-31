/**
 * GPT lives on the self-host card and Claude on the Cloud card. They meet at the gap for a high five, which
 * needs two tries, and both cards feel it. Copy the commands and they do it again.
 */
import { duet, nowAndThen, scene, type Pair } from '../../cast/scene';
import { Resident } from '../../cast/resident';
import { beats, dip, host, shared } from './stage';

export function hosting(root: HTMLElement): void {
  const [mine, theirs] = [...root.querySelectorAll<HTMLElement>('article')];
  const [gpt, claude] = ([['gpt', mine, 0.72], ['claude', theirs, 0.7]] as const).map(
    ([who, card, share]) => new Resident(host(root, who), { who, box: root, edges: () => [card], home: () => ({ on: card, share }), margin: 0.6 }),
  );
  const pair: Pair = [gpt, claude];
  const beside = () => Math.abs(mine.getBoundingClientRect().top - theirs.getBoundingClientRect().top) < 8;

  const clap = async () => {
    if (!beside()) return false;
    return scene(root, pair, async (cut) => {
      const both = shared(root, gpt.actor);
      const [a, b] = [gpt.place({ on: mine, share: 1 }).x, claude.place({ on: theirs, share: 0 }).x];
      try {
        await duet(cut, {
          take: 'gpt-claude',
          pair,
          both,
          x: (a + b) / 2,
          each: beats([
            [1.55, () => dip(mine, 9)],
            [2.05, () => dip(theirs, 9)],
            [4.45, () => (dip(mine, 13), dip(theirs, 13))],
          ]),
        });
      } finally {
        both.remove();
        both.host.remove();
      }
    });
  };
  nowAndThen(root, 5000, 24000, clap);
  mine.querySelector('button[data-copy]')?.addEventListener('click', () => void clap());
}
