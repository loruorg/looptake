/**
 * GPT climbs up behind the self-host card and sits down on it. Claude stands on the Cloud card. Copy the
 * commands and a copy of the lines jumps up to GPT.
 */
import { onFirstView, play, type Gag } from '../../cast/director';
import { beats, dip, edges, enter } from './stage';

export async function hosting(root: HTMLElement): Promise<void> {
  const [gpt, claude] = await Promise.all([enter(root, 'self', 'gpt-climb'), enter(root, 'cloud')]);
  if (!gpt || !claude) return;
  const [mine, theirs] = [...root.querySelectorAll<HTMLElement>('article')];
  const code = mine.querySelector<HTMLElement>('pre')!;
  const copy = mine.querySelector<HTMLButtonElement>('button[data-copy]')!;

  const climb: Gag = async (cut) => {
    try {
      await cut.take(gpt, 'gpt-climb', { each: beats([[0.1, () => dip(mine, 3)], [1.9, () => (dip(mine, 9, -0.3), dip(theirs, 4, 0.3))]]) });
    } finally {
      void gpt.start('gpt-seat');
    }
  };
  onFirstView(root, () => void play(mine, climb, false), 0.4);

  copy.addEventListener('click', () => {
    const sheet = code.cloneNode(true) as HTMLElement;
    sheet.className = 'lt-code-copy';
    sheet.setAttribute('aria-hidden', 'true');
    sheet.removeAttribute('data-reveal');
    mine.append(sheet);
    const place = code.getBoundingClientRect();
    const card = mine.getBoundingClientRect();
    Object.assign(sheet.style, { left: `${place.left - card.left}px`, top: `${place.top - card.top}px`, width: `${place.width}px` });
    const from = edges(gpt, sheet);
    sheet
      .animate(
        [
          { transform: 'none' },
          { transform: 'translate(0, -14px) rotate(-1.5deg) scale(1.02)', offset: 0.24, easing: 'cubic-bezier(0.6, 0, 0.8, 0.4)' },
          { transform: `translate(${-from.mid}px, ${-from.top - from.height / 2 - gpt.size * 0.3}px) rotate(18deg) scale(0.05)` },
        ],
        { duration: 620 },
      )
      .finished.catch(() => {})
      .then(() => {
        sheet.remove();
        dip(mine, 7);
      });
  });
}
