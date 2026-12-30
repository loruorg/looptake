/** Two small ones: the free tools and the questions. */
import { ease, play } from '../../cast/director';
import type { TakeId } from '../../cast/takes.gen';
import { dip, dismiss, edges, summon } from './stage';

/** Gemini lies on the pills and looks down at them. */
export async function tools(root: HTMLElement): Promise<void> {
  const pills = [...root.querySelectorAll<HTMLElement>('a')];
  /** The last pill of the first row: the line of text above the pills is on the left. */
  const bed = () => pills.filter((pill) => pill.offsetTop === pills[0].offsetTop).pop() ?? pills[0];
  const her = summon(root, '4.75rem');
  const place = () => {
    const box = edges(her, bed());
    her.reset({ x: box.mid, y: box.top - 1 });
  };
  place();
  if (!(await her.start('gemini-lie'))) return dismiss(her);
  addEventListener('resize', () => {
    her.measure();
    place();
  });
  pills.forEach((pill) => pill.addEventListener('pointerenter', () => dip(pill, 3)));
}

const HEADS = ['claude-stand', 'deepseek-stand', 'grok-ride'] as const satisfies readonly TakeId[];

/** Open a question and somebody comes up behind it, reads the answer and leaves. */
export function faq(root: HTMLElement): void {
  const items = [...root.querySelectorAll<HTMLDetailsElement>('details')];
  items.forEach((item, i) =>
    item.addEventListener('toggle', () => {
      if (!item.open) return;
      void play(item, async (cut) => {
        const her = summon(item.parentElement!, 'clamp(5.5rem, 4.5rem + 3vw, 7.5rem)');
        try {
          await her.start(HEADS[i % HEADS.length]);
          // She is in front of the question above and behind her own.
          item.style.zIndex = '6';
          const box = edges(her, item);
          Object.assign(her.at, { x: box.right - her.size * 0.9, y: box.top + her.size * 1.06 });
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
