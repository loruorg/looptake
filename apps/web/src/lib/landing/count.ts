/**
 * Big figures count up from zero the first time they scroll into view. The HTML holds the real
 * number, so without JavaScript, under reduced motion, or before the script runs, it is right.
 */
import { prefersReducedMotion } from '../motion';

const DURATION_MS = 1200;

export function startCounts(): void {
  const figures = [...document.querySelectorAll<HTMLElement>('[data-count]')];
  if (!figures.length || prefersReducedMotion()) return;

  const run = (el: HTMLElement) => {
    const target = Number(el.dataset.count);
    const format = new Intl.NumberFormat(el.dataset.lang || undefined);
    const start = performance.now();
    const tick = (now: number) => {
      const p = Math.min(1, (now - start) / DURATION_MS);
      const eased = 1 - (1 - p) ** 3;
      el.textContent = format.format(Math.round(target * eased));
      if (p < 1) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  };

  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        io.unobserve(entry.target);
        run(entry.target as HTMLElement);
      }
    },
    { threshold: 0.6 },
  );
  for (const el of figures) io.observe(el);
}
