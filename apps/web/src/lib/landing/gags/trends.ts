/**
 * Each kind of clip has its own scene on the first row. The new clips show at once; the scene uses the
 * cards that are there. A dark copy of the chosen tab slides behind the labels.
 */
import { edgeAt } from '../../cast/actor';
import { ease, play, type Gag } from '../../cast/director';
import { beats, dip, dismiss, edges, firstRow, summon } from './stage';
import { runTo } from './run';

const STAND = 'clamp(6.5rem, 5rem + 3vw, 8.5rem)';

export function trends(root: HTMLElement): void {
  const list = root.querySelector<HTMLElement>('ul')!;
  const tabs = root.querySelector<HTMLElement>('.lt-tabs')!;
  const pills = [...tabs.querySelectorAll<HTMLInputElement>('input')];
  let old = pills.find((pill) => pill.checked)!;
  const cards = () => firstRow(list).map((item) => item.querySelector<HTMLElement>('figure')!);

  /** The card with nothing above it: the heading is on its left and the tabs are on its right. */
  const free = () => {
    const row = cards();
    return row[Math.floor(row.length / 3)];
  };

  /** The highlight, as a thing that can slide and be pushed. */
  const highlight = (from: HTMLInputElement, to: HTMLInputElement) => {
    const head = tabs.parentElement!;
    const base = head.getBoundingClientRect();
    const [a, b] = [from, to].map((pill) => pill.closest('label')!.getBoundingClientRect());
    const ghost = document.createElement('i');
    ghost.className = 'lt-tab-ghost';
    Object.assign(ghost.style, { left: `${b.left - base.left}px`, top: `${b.top - base.top}px`, width: `${b.width}px`, height: `${b.height}px` });
    head.append(ghost);
    return { ghost, start: a.left - b.left };
  };

  /** Caught on camera: DeepSeek jumps for a card in the middle of the row, hangs, climbs and sits. */
  const caught: Gag = async (cut) => {
    const card = free();
    const her = summon(list, STAND);
    try {
      const box = edges(her, card);
      Object.assign(her.at, { x: box.mid, y: box.top + 2 });
      const marks = beats([[0.79, () => dip(card, 11, 1.4)], [1.4, () => dip(card, 5, -1)], [3.1, () => dip(card, 8)]]);
      await cut.take(her, 'deepseek-miss', { rate: 1.1, each: marks });
      await her.start('deepseek-sit');
      await cut.wait(2600);
      await cut.move(her, { y: her.at.y + her.size * 0.3, alpha: 0 }, 200, ease.in);
    } finally {
      dismiss(her);
    }
  };

  /** Anime: Gemini runs along the top of the row and nearly over its end. */
  const anime: Gag = async (cut) => {
    // As far as the tabs above the right half of the row.
    const row = cards().slice(0, 3);
    const her = summon(list, STAND);
    try {
      const spots = row.map((card) => edges(her, card));
      const end = spots[spots.length - 1];
      await runTo(cut, her, { from: spots[0].left - her.size * 0.4, to: end.right, y: end.top + 2, over: row.map((card, i) => ({ x: spots[i].mid, act: () => dip(card, 8, i % 2 ? 1 : -1) })) });
      await her.start('gemini-rest');
      await cut.wait(2400);
      await cut.move(her, { alpha: 0 }, 200, ease.in);
    } finally {
      dismiss(her);
    }
  };

  /** The last tab: the highlight comes too fast. It pushes Claude back, and she pushes it under its label. */
  const push = (from: HTMLInputElement, to: HTMLInputElement): Gag => async (cut) => {
    const { ghost, start } = highlight(from, to);
    const her = summon(tabs.parentElement!, '6.5rem');
    try {
      await her.load('claude-push').catch(() => null);
      const pill = edges(her, to.closest('label')!);
      await her.start('claude-push');
      her.hold(true);
      const { unit } = her;
      const end = edgeAt('claude-push', Infinity) * unit;
      /** The right edge of the highlight, from where it ends. The take ends with the block moved by `end`. */
      const past = -end;
      // Her palms are on the edge: the anchor of the take is the edge of the block at the start.
      Object.assign(her.at, { x: pill.right + past, y: pill.top + pill.height * 0.5, alpha: 1 });
      await cut.run(240, (t) => (ghost.style.translate = `${start + (past - start) * t}px 0`), ease.in);
      await cut.take(her, 'claude-push', { each: (time) => (ghost.style.translate = `${past + edgeAt('claude-push', time) * unit}px 0`) });
      ghost.remove();
      await cut.wait(1200);
      await cut.move(her, { alpha: 0 }, 220, ease.in);
    } finally {
      ghost.remove();
      dismiss(her);
    }
  };

  /** All: GPT comes up behind a card, looks over it and sits down on it. */
  const all: Gag = async (cut) => {
    const card = free();
    const her = summon(list, STAND);
    try {
      const box = edges(her, card);
      Object.assign(her.at, { x: box.mid, y: box.top + 2 });
      await cut.take(her, 'gpt-climb', { each: beats([[0.1, () => dip(card, 4)], [1.75, () => dip(card, 9, -1)]]) });
      await her.start('gpt-seat');
      await cut.wait(3000);
      await cut.move(her, { y: her.at.y + her.size * 0.3, alpha: 0 }, 200, ease.in);
    } finally {
      dismiss(her);
    }
  };

  const SCENES: Readonly<Record<string, Gag>> = { all, anime, camera: caught };
  const last = pills[pills.length - 1];
  for (const pill of pills) {
    pill.addEventListener('change', () => {
      if (!pill.checked) return;
      const from = old;
      old = pill;
      // On a narrow screen the tabs scroll, and there is no room beside them.
      if (pill === last && tabs.scrollWidth <= tabs.clientWidth) return void play(tabs, push(from, pill));
      const { ghost, start } = highlight(from, pill);
      ghost.animate([{ translate: `${start}px 0` }, { translate: '0 0' }], { duration: 420, easing: 'cubic-bezier(0.3, 1.4, 0.5, 1)' }).finished.catch(() => {}).then(() => ghost.remove());
      void play(list, SCENES[pill.value] ?? caught);
    });
  }
}
