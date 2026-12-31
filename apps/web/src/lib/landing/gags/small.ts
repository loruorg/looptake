/** Two small ones: the free tools and the questions. */
import { ease, play } from '../../cast/director';
import { followPointer, Resident } from '../../cast/resident';
import type { TakeId } from '../../cast/takes.gen';
import { dismiss, edges, host, summon } from './stage';

/** Gemini lives on the first row of the tools and comes to the one that you point at. */
export function tools(root: HTMLElement): void {
  const pills = [...root.querySelectorAll<HTMLElement>('a')];
  const row = () => pills.filter((pill) => pill.offsetParent && Math.abs(pill.getBoundingClientRect().bottom - pills[0].getBoundingClientRect().bottom) < 12);
  const her = new Resident(host(root, 'gemini'), { who: 'gemini', edges: row, home: () => ({ on: row()[0], share: 0.5 }), habits: ['stroll', 'sit', 'stroll', 'hop'] });
  followPointer(root, row, [her]);
}

const HEADS = ['claude-idle', 'deepseek-idle', 'grok-idle', 'gpt-idle'] as const satisfies readonly TakeId[];

/** Open a question and somebody comes up behind it, reads the answer and leaves. */
export function faq(root: HTMLElement): void {
  const items = [...root.querySelectorAll<HTMLDetailsElement>('details')];
  items.forEach((item, i) =>
    item.addEventListener('toggle', () => {
      if (!item.open) return;
      void play(item, async (cut) => {
        const her = summon(item.parentElement!, 'clamp(5.5rem, 4.5rem + 3vw, 7.5rem)');
        try {
          const box = edges(her, item);
          Object.assign(her.at, { x: box.right - her.size * 0.9, y: box.top + her.size * 1.06 });
          await her.start(HEADS[i % HEADS.length]);
          // She is in front of the question above and behind her own.
          item.style.zIndex = '6';
          await cut.move(her, { y: box.top + her.size * 0.46 }, 380, ease.over);
          await cut.wait(3200);
          await cut.move(her, { y: box.top + her.size * 1.06 }, 260, ease.back);
        } finally {
          item.style.removeProperty('z-index');
          dismiss(her);
        }
      });
    }),
  );
}
