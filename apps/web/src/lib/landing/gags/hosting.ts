/**
 * GPT sits on the self-host card. Copy the commands: she points at them, a copy of the lines peels off
 * the card and goes into her hood, and the card gets lighter. Claude stands on the Cloud card. The
 * landing next door makes her start, and she straightens her card.
 */
import { ease, onFirstView, play, type Gag } from '../../cast/director';
import { dip, edges, enter, shove } from './stage';

export async function hosting(root: HTMLElement): Promise<void> {
  const gpt = await enter(root, 'self', 'gpt/point', 'gpt/hang', 'gpt/sit');
  const claude = await enter(root, 'cloud', 'claude/gasp', 'claude/push', 'claude/crossed');
  if (!gpt || !claude) return;
  const [mine, theirs] = [...root.querySelectorAll<HTMLElement>('article')];
  const code = mine.querySelector<HTMLElement>('pre')!;
  const copy = mine.querySelector<HTMLButtonElement>('button[data-copy]')!;
  const cta = theirs.querySelector<HTMLAnchorElement>('a')!;
  const beside = () => Math.abs(mine.getBoundingClientRect().top - theirs.getBoundingClientRect().top) < 8;

  const jolt = async (cut: Parameters<Gag>[0]) => {
    if (!beside()) return;
    shove(theirs, 9, 460, 0, 0.5);
    await claude.pose('claude/gasp', 1);
    claude.knock(0.8);
    await cut.wait(380);
    await claude.pose('claude/crossed', 0.6);
    await cut.wait(520);
  };

  const collect: Gag = async (cut) => {
    const sheet = code.cloneNode(true) as HTMLElement;
    sheet.className = 'lt-code-copy';
    sheet.setAttribute('aria-hidden', 'true');
    sheet.removeAttribute('data-reveal');
    mine.append(sheet);
    const place = code.getBoundingClientRect();
    const card = mine.getBoundingClientRect();
    Object.assign(sheet.style, { left: `${place.left - card.left}px`, top: `${place.top - card.top}px`, width: `${place.width}px` });
    try {
      await cut.leap(gpt, 0, 0, gpt.size * 0.16, 200);
      await gpt.pose('gpt/point', 0.7);
      gpt.at.x = gpt.size * 0.12;
      const hood = edges(gpt, mine);
      const to = { x: -hood.left + gpt.size * 0.12 - (place.left - card.left) - place.width / 2, y: -gpt.size * 0.5 - (place.top - card.top) - place.height / 2 };
      const fly = sheet.animate(
        [
          { transform: 'none', opacity: 1 },
          { transform: 'translate(0, -14px) rotate(-1.5deg) scale(1.02)', opacity: 1, offset: 0.24, easing: 'cubic-bezier(0.6, 0, 0.8, 0.4)' },
          { transform: `translate(${to.x}px, ${to.y}px) rotate(18deg) scale(0.05)`, opacity: 1 },
        ],
        { duration: 620, fill: 'forwards' },
      );
      await cut.wait(600);
      fly.cancel();
      sheet.remove();
      gpt.knock(-1.1);
      dip(mine, 6);
      await cut.wait(240);
      // Heavier than she thought: she lands in her seat and the next card feels it.
      await cut.leap(gpt, 0, 0, gpt.size * 0.3, 300);
      await gpt.pose('gpt/seat', 0);
      gpt.at.x = 0;
      gpt.knock(-1);
      dip(mine, 11, -0.3);
      await jolt(cut);
    } finally {
      sheet.remove();
      gpt.reset();
      claude.reset();
      void gpt.pose('gpt/seat', 0);
      void claude.pose('claude/calm', 0);
    }
  };
  copy.addEventListener('click', () => void play(mine, collect));

  /** GPT hangs from the edge of the card and pulls herself up. */
  const climb: Gag = async (cut) => {
    try {
      await gpt.pose('gpt/hang', 0);
      Object.assign(gpt.at, { x: 0, y: 0, turn: 0.35 });
      await cut.run(780, (t) => (gpt.at.turn = Math.cos(t * Math.PI * 3.5) * 0.34 * (1 - t)));
      gpt.knock(-0.5);
      await cut.move(gpt, { tall: 0.8 }, 170, ease.back);
      gpt.at.tall = 1;
      await gpt.pose('gpt/seat', 0);
      Object.assign(gpt.at, { y: gpt.size * 0.2, turn: 0 });
      await cut.leap(gpt, 0, 0, gpt.size * 0.22, 260);
      gpt.knock(-0.9);
      dip(mine, 9, -0.3);
      await jolt(cut);
    } finally {
      gpt.reset();
      claude.reset();
      void gpt.pose('gpt/seat', 0);
      void claude.pose('claude/calm', 0);
    }
  };
  onFirstView(root, () => void play(mine, climb, false), 0.4);

  // Claude makes way for the button of her card.
  const bow: Gag = async (cut) => {
    try {
      await cut.move(claude, { turn: -0.1, tall: 0.96 }, 160, ease.out);
      await cut.wait(260);
      await cut.move(claude, { turn: 0, tall: 1 }, 220, ease.over);
    } finally {
      claude.reset();
    }
  };
  cta.addEventListener('pointerenter', () => void play(theirs, bow));
  cta.addEventListener('focus', () => void play(theirs, bow));
}
