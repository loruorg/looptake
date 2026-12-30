/**
 * Each kind of clip has its own scene on the first row. The new clips show at once; the scene uses the
 * cards that are there. A dark copy of the chosen tab slides behind the labels.
 */
import type { Actor } from '../../cast/actor';
import { ease, play, type Cut, type Gag } from '../../cast/director';
import type { PoseId } from '../../cast/rigs';
import { dip, dismiss, edges, firstRow, shove, summon, warm } from './stage';

const STAND = 'clamp(6rem, 4.5rem + 3vw, 7.5rem)';
/** How far the highlight slides past the last tab, in pixels. */
const PAST = 30;

export function trends(root: HTMLElement): void {
  const list = root.querySelector<HTMLElement>('ul')!;
  const tabs = root.querySelector<HTMLElement>('.lt-tabs')!;
  const pills = [...tabs.querySelectorAll<HTMLInputElement>('input')];
  let old = pills.find((pill) => pill.checked)!;
  warm('deepseek/stand', 'deepseek/tail', 'gemini/cheer', 'gemini/pin', 'claude/push', 'claude/calm', 'deepseek/front', 'gpt/front', 'gemini/front', 'grok/lost');

  const cards = () => firstRow(list).map((item) => item.querySelector<HTMLElement>('figure')!);

  /** The highlight, as a thing that can slide and be pushed. */
  const slide = (to: HTMLInputElement, past: number): Animation => {
    const head = tabs.parentElement!;
    const base = head.getBoundingClientRect();
    const [a, b] = [old, to].map((pill) => pill.closest('label')!.getBoundingClientRect());
    const ghost = document.createElement('i');
    ghost.className = 'lt-tab-ghost';
    Object.assign(ghost.style, { left: `${b.left - base.left}px`, top: `${b.top - base.top}px`, width: `${b.width}px`, height: `${b.height}px` });
    head.append(ghost);
    const from = `${a.left - b.left}px 0`;
    const move = past
      ? ghost.animate([{ translate: from }, { translate: `${past}px 0`, offset: 0.36, easing: 'ease-out' }, { translate: `${past * 1.2}px 0`, offset: 0.5 }, { translate: `${past * 0.4}px 0`, offset: 0.66 }, { translate: `${past * 0.55}px 0`, offset: 0.76 }, { translate: '0 0', offset: 0.97 }, { translate: '0 0' }], { duration: 1150, easing: 'ease-in-out' })
      : ghost.animate([{ translate: from }, { translate: '0 0' }], { duration: 420, easing: 'cubic-bezier(0.3, 1.4, 0.5, 1)' });
    move.finished.catch(() => {}).then(() => ghost.remove());
    return move;
  };

  /** Chaos: her face is at the first card and her tail at the last. She pulls. */
  const chaos: Gag = async (cut) => {
    const row = cards();
    const [face, tail] = await Promise.all([summon(list, 'deepseek/stand', STAND, true), summon(list, 'deepseek/tail', STAND, true)]);
    try {
      const first = edges(face, row[0]);
      const end = edges(tail, row[row.length - 1]);
      const size = face.size;
      const low = first.top + size * 1.02;
      const peek = first.top + size * 0.5;
      Object.assign(face.at, { x: first.mid, y: low, alpha: 1 });
      Object.assign(tail.at, { x: end.mid, y: end.top + size * 0.55, alpha: 1 });
      await Promise.all([
        cut.move(face, { y: peek }, 260, ease.over),
        cut.wait(110).then(() => cut.move(tail, { y: end.top + 3 }, 240, ease.over)),
      ]);
      tail.knock(0.7);
      await cut.wait(260);
      face.knock(0.5);
      // Two pulls. Both ends move together, five cards apart.
      for (const pull of [10, 20]) {
        void cut.move(tail, { y: end.top + 3 + pull, tall: 0.9 }, 90, ease.in).catch(() => {});
        await cut.move(face, { y: peek + pull * 0.5, turn: -0.08 }, 90, ease.in);
        void cut.move(tail, { y: end.top + 3, tall: 1 }, 130, ease.out).catch(() => {});
        await cut.move(face, { y: peek - 2, turn: 0.04 }, 130, ease.out);
      }
      await cut.move(tail, { y: end.top + size * 0.6 }, 90, ease.in);
      dip(row[row.length - 1], 10, 1.2);
      // The pull runs through the row and comes out at her end.
      for (const card of [...row].reverse()) {
        shove(card, -6, 300, -3);
        await cut.wait(42);
      }
      face.knock(1);
      await cut.leap(face, first.mid, peek, size * 0.14, 300);
      dip(row[0], 7);
      await cut.wait(260);
      await cut.move(face, { y: low }, 170, ease.in);
    } finally {
      dismiss(face, tail);
    }
  };

  /** Anime: Gemini forces two cards apart from behind, and they shut on her. */
  const anime: Gag = async (cut) => {
    const row = cards();
    const at = row.length > 3 ? 2 : 1;
    const her = await summon(list, 'gemini/cheer', STAND, true);
    const apart: Animation[] = [];
    try {
      const left = edges(her, row[at - 1]);
      const right = edges(her, row[at]);
      const seam = (left.right + right.left) / 2;
      const size = her.size;
      Object.assign(her.at, { x: seam, y: left.top + size * 1.05, alpha: 1 });
      const gap = Math.min(size * 0.34, left.width * 0.24);
      row.forEach((card, i) => {
        const way = i < at ? -1 : 1;
        const near = i === at - 1 || i === at;
        if (!near && row.length < 4) return;
        const by = near ? gap : gap * 0.35;
        apart.push(card.animate(
          [
            { translate: '0 0', rotate: '0deg' },
            { translate: `${way * by * 0.4}px 0`, rotate: `${way * 1.5}deg`, offset: 0.16 },
            { translate: `${way * by * 0.25}px 0`, rotate: `${way}deg`, offset: 0.24 },
            { translate: `${way * by}px 0`, rotate: `${way * (near ? 4 : 1)}deg`, offset: 0.4, easing: 'ease-out' },
            { translate: `${way * by}px 0`, rotate: `${way * (near ? 4 : 1)}deg`, offset: 0.66, easing: 'cubic-bezier(0.7, 0, 1, 0.6)' },
            { translate: '0 0', rotate: '0deg', offset: 0.76 },
            { translate: `${way * 5}px 0`, offset: 0.84 },
            { translate: '0 0', rotate: '0deg' },
          ],
          { duration: 1300 },
        ));
      });
      await cut.move(her, { y: left.top + size * 0.72 }, 220, ease.out);
      await cut.wait(120);
      await cut.move(her, { y: left.top + size * 0.34 }, 230, ease.over);
      her.knock(0.6);
      await cut.wait(330);
      // The cards shut and squeeze her out like toothpaste.
      await cut.move(her, { tall: 1.32, wide: 0.55 }, 90, ease.in);
      her.host.style.zIndex = '5';
      Object.assign(her.at, { tall: 1, wide: 1 });
      her.knock(1.2);
      await cut.leap(her, right.mid, right.top + 2, size * 0.55, 460, Math.PI * 2);
      her.at.turn = 0;
      await her.pose('gemini/pin', 0);
      her.knock(-1);
      dip(row[at], 10, 1.4);
      await cut.wait(620);
      await cut.move(her, { y: right.top + size * 0.1, tall: 0.6, alpha: 0 }, 140, ease.in);
    } finally {
      apart.forEach((move) => move.cancel());
      dismiss(her);
    }
  };

  /** Ads: the highlight slides too far. Claude stops it with both hands and pushes it back under its label. */
  const ads: Gag = async (cut) => {
    const label = pills[pills.length - 1].closest('label')!;
    const her = await summon(tabs.parentElement!, 'claude/push', '5rem');
    try {
      const pill = edges(her, label);
      const size = her.size;
      const palm = size * 0.44;
      const floor = pill.bottom + size * 0.2;
      /** The edge that she holds, as the highlight moves it. */
      const hold = (share: number, turn: number, ms: number, curve = ease.both) => cut.move(her, { x: pill.right + PAST * share + palm, turn }, ms, curve);
      Object.assign(her.at, { x: pill.right + PAST + palm + 18, y: floor, alpha: 1 });
      her.knock(0.4);
      await hold(1, 0, 200, ease.out);
      await cut.wait(150);
      // It hits her palms.
      her.knock(-0.6);
      await hold(1.2, 0.08, 160, ease.out);
      await hold(0.4, -0.1, 185);
      await hold(0.55, 0, 115);
      await hold(0, -0.07, 240);
      await her.pose('claude/calm', 0.8);
      her.at.turn = 0;
      await cut.wait(560);
      await cut.move(her, { alpha: 0, y: floor + 6 }, 160, ease.in);
    } finally {
      dismiss(her);
    }
  };

  /** All: a group photo behind the first cards. Each one comes up in her own way, and Grok is late. */
  const all: Gag = async (cut) => {
    const row = cards();
    const crew: readonly PoseId[] = ['deepseek/front', 'claude/calm', 'gpt/front', 'gemini/front', 'grok/lost'];
    const poses = crew.slice(0, Math.min(row.length, crew.length)).map((pose, i, kept) => (i === kept.length - 1 ? 'grok/lost' : pose));
    const group = await Promise.all(poses.map((pose) => summon(list, pose, STAND, true)));
    try {
      const rise = async (actor: Actor, i: number, clock: Cut) => {
        const card = edges(actor, row[i]);
        const size = actor.size;
        const up = card.top + size * 0.46;
        Object.assign(actor.at, { x: card.mid, y: card.top + size * 1.1, alpha: 1 });
        if (i === poses.length - 1) {
          await clock.wait(760);
          await clock.move(actor, { y: up, turn: -0.2 }, 160, ease.out);
          actor.knock(0.8);
        } else if (poses[i] === 'claude/calm') {
          await clock.move(actor, { y: up }, 520, ease.both);
        } else if (poses[i] === 'gpt/front') {
          await clock.wait(180);
          await clock.move(actor, { y: up }, 180, ease.line);
        } else if (poses[i] === 'gemini/front') {
          await clock.wait(90);
          await clock.leap(actor, card.mid, up, size * 0.24, 330);
          await clock.leap(actor, card.mid, up, size * 0.1, 210);
        } else {
          await clock.move(actor, { y: up }, 330, ease.over);
          actor.knock(-0.5);
        }
      };
      await Promise.all(group.map((actor, i) => rise(actor, i, cut)));
      await cut.wait(420);
      await Promise.all(group.map(async (actor, i) => {
        await cut.wait(i === poses.length - 1 ? 330 : i * 45);
        dip(row[i], 5);
        await cut.move(actor, { y: actor.at.y + actor.size * 0.7, turn: 0 }, 150, ease.in);
      }));
    } finally {
      dismiss(...group);
    }
  };

  const SCENES: Readonly<Record<string, Gag>> = { all, anime, chaos, ads };
  for (const pill of pills) {
    pill.addEventListener('change', () => {
      if (!pill.checked) return;
      // With the keyboard or the pointer: the highlight slides first, the scene follows.
      const past = pill.value === 'ads' && tabs.scrollWidth <= tabs.clientWidth ? PAST : 0;
      slide(pill, past);
      old = pill;
      if (pill.value === 'ads' && !past) return;
      void play(pill.value === 'ads' ? tabs : list, SCENES[pill.value]);
    });
  }
}
