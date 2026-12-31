/**
 * DeepSeek and Grok live on the first row of clips. The nearer one comes to the clip under the pointer. A new
 * tab changes the floor under them, and they jump. Now and then both want the same place.
 */
import { duet, nowAndThen, scene, type Pair } from '../../cast/scene';
import { followPointer, Resident } from '../../cast/resident';
import { dip, firstRow, host, shared } from './stage';

export function trends(root: HTMLElement): void {
  const list = root.querySelector<HTMLElement>('ul')!;
  const wall = root.querySelector<HTMLElement>('[data-wall]')!;
  const head = root.querySelector<HTMLElement>('.lt-trends-head')!;
  const tabs = root.querySelector<HTMLElement>('.lt-tabs')!;
  const pills = [...tabs.querySelectorAll<HTMLInputElement>('input')];
  const row = () => firstRow(list);
  const [left, right] = (['deepseek', 'grok'] as const).map((who, i) => {
    return new Resident(host(wall, who), { who, edges: row, home: () => ({ on: i ? row().at(-1)! : row()[0], share: 0.5 }) });
  });
  const pair: Pair = [left, right];
  followPointer(list, row, pair);

  /** Both go for the same clip, in the middle between them. */
  const bump = () =>
    scene(head, pair, async (cut) => {
      const both = shared(wall, left.actor);
      const cards = row();
      const card = cards[Math.floor((cards.length - 1) / 2)];
      // The one on the left plays the left part.
      if (left.x > right.x) await Promise.all([left.jump(cut, right.at), right.jump(cut, left.at)]);
      const x = left.place({ on: card, share: 0.5 }).x;
      let sat = false;
      try {
        await duet(cut, {
          take: 'deepseek-grok',
          pair,
          both,
          x,
          each: (time) => {
            if (sat || time < 2.05) return;
            sat = true;
            dip(card, 13);
          },
        });
      } finally {
        both.remove();
        both.host.remove();
      }
    });
  // The heading is as near to the first row as anything that a phone shows in one piece.
  nowAndThen(head, 5000, 24000, bump);

  let old = pills.find((pill) => pill.checked)!;
  for (const pill of pills) {
    pill.addEventListener('change', () => {
      if (!pill.checked) return;
      slide(tabs, old, pill);
      old = pill;
      // The clip under her feet is another one now, at the same place.
      const cards = row();
      pair.forEach((one, i) => {
        const place = Math.min(cards.length - 1, Math.max(0, cards.findIndex((card) => one.x < one.place({ on: card, share: 1 }).x)));
        one.putAt({ on: cards[place], share: one.at.share });
        setTimeout(() => one.ask((cut) => one.jump(cut, one.at, { skip: 0.35 })), i * 110);
      });
    });
  }
}

/** The dark highlight slides from the old tab to the new one. */
function slide(tabs: HTMLElement, from: HTMLInputElement, to: HTMLInputElement): void {
  const head = tabs.parentElement!;
  const base = head.getBoundingClientRect();
  const [a, b] = [from, to].map((pill) => pill.closest('label')!.getBoundingClientRect());
  const ghost = document.createElement('i');
  ghost.className = 'lt-tab-ghost';
  Object.assign(ghost.style, { left: `${b.left - base.left}px`, top: `${b.top - base.top}px`, width: `${b.width}px`, height: `${b.height}px` });
  head.append(ghost);
  ghost
    .animate([{ translate: `${a.left - b.left}px 0`, width: `${a.width}px` }, { translate: '0 0', width: `${b.width}px` }], { duration: 420, easing: 'cubic-bezier(0.3, 1.25, 0.5, 1)' })
    .finished.catch(() => {})
    .then(() => ghost.remove());
}
