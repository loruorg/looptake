/**
 * Toasts: one short line at the bottom of the screen that says what just happened. Plain DOM, so
 * any island or page script can call it. The region is a polite live region; a toast never carries
 * the only copy of an error a person must act on.
 */

export type ToastTone = 'info' | 'good' | 'bad';

const SHOWN_MS = 4_000;
/** The longest exit transition in `app-screen.css`, plus a frame. */
const EXIT_MS = 260;
/** More than this and the oldest goes first. */
const MAX_SHOWN = 3;

function region(): HTMLElement {
  const found = document.querySelector<HTMLElement>('.lt-toasts');
  if (found) return found;
  const created = document.createElement('div');
  created.className = 'lt-toasts';
  created.setAttribute('role', 'status');
  created.setAttribute('aria-live', 'polite');
  document.body.append(created);
  return created;
}

function dismiss(node: HTMLElement): void {
  if (node.dataset.leaving === 'true') return;
  node.dataset.leaving = 'true';
  node.dataset.on = 'false';
  window.setTimeout(() => node.remove(), EXIT_MS);
}

export function toast(message: string, tone: ToastTone = 'info', ms = SHOWN_MS): void {
  if (typeof document === 'undefined') return;
  const list = region();
  const live = [...list.querySelectorAll<HTMLElement>('.lt-toast:not([data-leaving="true"])')];
  if (live.length >= MAX_SHOWN) dismiss(live[0]);

  const node = document.createElement('p');
  node.className = 'lt-toast';
  node.dataset.tone = tone;
  node.textContent = message;
  list.append(node);
  // Two frames, so the starting state is painted before the transition runs.
  requestAnimationFrame(() => requestAnimationFrame(() => (node.dataset.on = 'true')));

  let timer = window.setTimeout(() => dismiss(node), ms);
  // Hovering holds a toast, so it can be read to the end.
  node.addEventListener('pointerenter', () => window.clearTimeout(timer));
  node.addEventListener('pointerleave', () => {
    timer = window.setTimeout(() => dismiss(node), ms / 2);
  });
}
