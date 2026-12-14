/**
 * Scroll reveal. `[data-reveal]` fades and rises in once; children of `[data-stagger]` follow
 * one after another. CSS in global.css does the motion; this only flips `data-in`.
 */
const io = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const el = entry.target as HTMLElement;
      el.dataset.in = '';
      io.unobserve(el);
    }
  },
  { rootMargin: '0px 0px -8% 0px', threshold: 0.08 },
);

function scan(): void {
  document.querySelectorAll<HTMLElement>('[data-stagger]').forEach((group) => {
    Array.from(group.children).forEach((child, i) => {
      const el = child as HTMLElement;
      if (!el.hasAttribute('data-reveal')) el.setAttribute('data-reveal', '');
      el.style.setProperty('--lt-stagger', `${Math.min(i, 12) * 60}ms`);
    });
  });
  document.querySelectorAll<HTMLElement>('[data-reveal]:not([data-in])').forEach((el) => io.observe(el));
}

document.documentElement.classList.add('lt-js');
scan();
document.addEventListener('astro:page-load', scan);
