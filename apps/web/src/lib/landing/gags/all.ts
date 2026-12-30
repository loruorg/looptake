/** Starts each section's characters when the section comes near. */
import { agent } from './agent';
import { episode } from './episode';
import { feed } from './feed';
import { faq, tools } from './small';
import { hosting } from './hosting';
import { start } from './start';
import { strip } from './strip';
import { sheet } from './sheet';
import { studio } from './studio';
import { trends } from './trends';
import { week } from './week';

const SECTIONS: readonly (readonly [string, (root: HTMLElement) => unknown])[] = [
  ['[data-start]', start],
  ['[data-feed]', feed],
  ['[data-trends]', trends],
  ['[data-timeline]', episode],
  ['[data-sheet]', sheet],
  ['[data-studio]', studio],
  ['[data-week]', week],
  ['[data-hosting]', hosting],
  ['.lt-agent', agent],
  ['[data-tools]', tools],
  ['#faq', faq],
  ['[data-strip]', strip],
];

export function startAll(): void {
  const near = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (!isIntersecting) continue;
        near.unobserve(target);
        SECTIONS.find(([name]) => target.matches(name))?.[1](target as HTMLElement);
      }
    },
    { rootMargin: '500px 0px' },
  );
  for (const [name] of SECTIONS) {
    const root = document.querySelector(name);
    if (root) near.observe(root);
  }
}
