/**
 * Gemini lies on the start bar and watches the caret, the way a cat watches a dot. When the typing
 * stops she wiggles and pounces on it. She sits on the start button when it has the pointer or focus.
 */
import { ease, play, type Gag } from '../../cast/director';
import { dip, edges, enter } from './stage';

/** Where the caret is, from the left edge of the input. */
function caret(input: HTMLInputElement): number {
  const style = getComputedStyle(input);
  const pen = document.createElement('canvas').getContext('2d')!;
  pen.font = style.font;
  const wide = pen.measureText(input.value.slice(0, input.selectionEnd ?? input.value.length)).width;
  return Math.min(Number.parseFloat(style.paddingLeft) + wide - input.scrollLeft, input.clientWidth - 12);
}

export async function start(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'start', 'gemini/run0', 'gemini/cheer');
  const form = root.querySelector<HTMLFormElement>('form');
  const input = form?.querySelector<HTMLInputElement>('input[name="idea"]');
  const button = form?.querySelector<HTMLButtonElement>('button[type="submit"]');
  if (!her || !form || !input || !button) return;

  const pounce = (to: () => number, land: Element, paws: number): Gag => async (cut) => {
    const bar = edges(her, form);
    const half = her.size * 0.42;
    const x = Math.min(bar.right - half, Math.max(bar.left + half, to()));
    try {
      // The wiggle before the jump.
      await cut.run(300, (t) => (her.at.turn = Math.sin(t * Math.PI * 6) * 0.07));
      her.at.turn = 0;
      if (Math.abs(x - her.at.x) > 24) {
        her.flip = x < her.at.x;
        await her.pose('gemini/run0', 0.4);
        await cut.leap(her, x, 0, her.size * 0.42, 240 + Math.min(220, Math.abs(x - her.at.x) * 0.5));
        her.flip = false;
        await her.pose('gemini/pin', 0);
      }
      her.knock(-0.8);
      dip(form, 3, Math.max(-0.35, Math.min(0.35, ((x - bar.mid) / bar.width) * 0.8)));
      if (land !== form) dip(land, 4);
      for (let i = 0; i < paws; i += 1) {
        await cut.move(her, { y: 5, wide: 1.05 }, 70, ease.out);
        await cut.move(her, { y: 0, wide: 1 }, 110, ease.out);
      }
      await cut.wait(620);
      if (Math.abs(her.at.x) < 24) return;
      // Home again, so she does not lie in front of the text above the bar.
      her.flip = her.at.x > 0;
      await her.pose('gemini/run0', 0.3);
      await cut.leap(her, 0, 0, her.size * 0.3, 300);
      her.knock(-0.6);
    } finally {
      her.reset();
      void her.pose('gemini/pin', 0);
    }
  };
  const box = (target: Element) => edges(her, target);

  let timer = 0;
  input.addEventListener('input', () => {
    clearTimeout(timer);
    her.knock(0.12);
    timer = window.setTimeout(() => void play(root, pounce(() => box(input).left + caret(input), form, 2)), 750);
  });
  input.addEventListener('focus', () => her.knock(0.5));
  const toButton = () => {
    clearTimeout(timer);
    void play(root, pounce(() => box(button).mid, button, 1));
  };
  button.addEventListener('focus', toButton);
  if (matchMedia('(hover: hover)').matches) button.addEventListener('pointerenter', toButton);
  form.querySelector('select')?.addEventListener('change', (event) => void play(root, pounce(() => box(event.target as Element).mid, form, 1)));

  // She looks at the pointer when it is near.
  root.addEventListener('pointermove', (event) => {
    const eye = her.host.getBoundingClientRect();
    her.wind = Math.max(-0.5, Math.min(0.5, (event.clientX - eye.left - her.at.x) / 600));
  });
}
