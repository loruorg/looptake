/** Two small ones: the free tools and the questions. */
import { ease, onFirstView, play, type Cut } from '../../cast/director';
import type { PoseId } from '../../cast/rigs';
import { dip, dismiss, edges, summon } from './stage';

/** Gemini jumps from pill to pill after the pointer or the focus, and each one gives way under her. */
export async function tools(root: HTMLElement): Promise<void> {
  const pills = [...root.querySelectorAll<HTMLElement>('a')];
  const her = await summon(root, 'gemini/pin', '4.75rem');
  /** Lower rows have no room above them, so she goes to the pill of the first row that is nearest. */
  const above = (i: number) => {
    if (pills[i].offsetTop === pills[0].offsetTop) return i;
    const x = edges(her, pills[i]).mid;
    const first = pills.filter((pill) => pill.offsetTop === pills[0].offsetTop);
    return first.reduce((best, pill, j) => (Math.abs(edges(her, pill).mid - x) < Math.abs(edges(her, first[best]).mid - x) ? j : best), 0);
  };
  let on = 0;
  const place = (i: number) => {
    const { mid, top } = edges(her, pills[i]);
    return { x: mid, y: top + 3 };
  };
  const rest = () => her.reset({ ...place(on), alpha: 1 });
  rest();
  addEventListener('resize', () => {
    her.measure();
    on = above(on);
    rest();
  });

  const hop = (i: number) => async (cut: Cut) => {
    const to = place(i);
    try {
      her.flip = to.x < her.at.x;
      await her.pose('gemini/run0', 0.3);
      await cut.leap(her, to.x, to.y, her.size * 0.5, 230 + Math.min(260, Math.abs(to.x - her.at.x) * 0.45));
      on = i;
      her.flip = false;
      await her.pose('gemini/pin', 0);
      her.knock(-0.9);
      dip(pills[i], 5, (to.x - edges(her, root).mid) / 300);
      await cut.wait(180);
    } finally {
      her.flip = false;
      rest();
      void her.pose('gemini/pin', 0);
    }
  };
  let timer = 0;
  pills.forEach((pill, i) => {
    const call = () => {
      clearTimeout(timer);
      const to = above(i);
      if (to !== on) timer = window.setTimeout(() => void play(root, hop(to)), 70);
    };
    pill.addEventListener('pointerenter', call);
    pill.addEventListener('focus', call);
  });
  onFirstView(root, () => {
    void play(root, async (cut) => {
      for (const i of [1, 2, 3].filter((n) => n < pills.length && above(n) === n)) await hop(i)(cut);
    }, false);
  }, 0.6);
}

const HEADS: readonly PoseId[] = ['grok/lost', 'claude/crossed', 'gemini/front', 'deepseek/stand', 'gpt/point', 'grok/squint', 'claude/gasp', 'deepseek/crouch'];

/** Open a question and somebody looks over its top edge. A different one for each. */
export function faq(root: HTMLElement): void {
  const items = [...root.querySelectorAll<HTMLDetailsElement>('details')];
  items.forEach((item, i) =>
    item.addEventListener('toggle', () => {
      if (!item.open) return;
      const list = item.parentElement!;
      void play(item, async (cut) => {
        const her = await summon(list, HEADS[i % HEADS.length], '5.75rem', true);
        try {
          const box = edges(her, item);
          const x = box.right - her.size * (i % 2 ? 1.9 : 1.05);
          Object.assign(her.at, { x, y: box.top + her.size * 1.06, alpha: 1 });
          await cut.move(her, { y: box.top + her.size * 0.5, turn: i % 2 ? -0.1 : 0.1 }, 280, ease.over);
          dip(item, 4);
          await cut.wait(900);
          her.knock(0.4);
          await cut.wait(260);
          await cut.move(her, { y: box.top + her.size * 1.06, turn: 0 }, 170, ease.in);
        } finally {
          dismiss(her);
        }
      });
    }),
  );
}
