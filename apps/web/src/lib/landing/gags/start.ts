/** Gemini lies on the start bar and watches the caret below her. The faster you type, the faster she looks. */
import { dip, enter } from './stage';

export async function start(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'start');
  const form = root.querySelector<HTMLFormElement>('form');
  const input = form?.querySelector<HTMLInputElement>('input[name="idea"]');
  if (!her || !form || !input) return;
  let last = 0;
  let calm = 0;
  input.addEventListener('input', () => {
    const now = performance.now();
    her.rate(now - last < 220 ? 2.2 : 1.6);
    last = now;
    clearTimeout(calm);
    calm = window.setTimeout(() => her.rate(1), 700);
  });
  form.querySelector('select')?.addEventListener('change', () => dip(form, 3));
}
