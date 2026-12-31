/** What the gags share: finding or making a character, and touching the page. */
import { Actor } from '../../cast/actor';
import { Ledge } from '../../cast/ledge';
import type { TakeId } from '../../cast/takes.gen';

/** The living version of a character that the markup placed. Loads the takes that she needs later. */
export async function enter(root: ParentNode, part: string, ...later: TakeId[]): Promise<Actor | null> {
  const host = root.querySelector<HTMLElement>(`[data-chibi="${part}"]`);
  if (!host) return null;
  const actor = new Actor(host);
  if (!(await actor.start(host.dataset.take as TakeId))) {
    actor.remove();
    return null;
  }
  void Promise.allSettled(later.map((take) => actor.load(take)));
  return actor;
}

function corner(parent: HTMLElement, stand: string): HTMLElement {
  const host = document.createElement('span');
  host.className = 'lt-chibi';
  host.setAttribute('aria-hidden', 'true');
  host.style.setProperty('--stand', stand);
  Object.assign(host.style, { left: '0', top: '0', zIndex: '5' });
  parent.append(host);
  return host;
}

/** A character for one gag, at the top left corner of `parent`. */
export const summon = (parent: HTMLElement, stand: string): Actor => new Actor(corner(parent, stand));

/** An actor for a scene of two, as large as one of them. */
export const shared = (parent: HTMLElement, like: Actor): Actor => summon(parent, `${like.size}px`);

/** The place in the markup of a character who lives in a part of the page. */
export function host(root: ParentNode, who: string): HTMLElement {
  const found = root.querySelector<HTMLElement>(`[data-chibi="${who}"]`);
  if (!found) throw new Error(`cast: ${who} is not in the markup of this section`);
  return found;
}

export function dismiss(...actors: Actor[]): void {
  for (const actor of actors) {
    actor.remove();
    actor.host.remove();
  }
}

export interface Edges {
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
  readonly width: number;
  readonly height: number;
  readonly mid: number;
}

/** Where a part of the page is, measured from the point where the actor stands at rest. */
export function edges(actor: Actor, target: Element): Edges {
  const from = actor.host.getBoundingClientRect();
  const box = target.getBoundingClientRect();
  const left = box.left - from.left;
  const top = box.top - from.top;
  return { left, top, right: left + box.width, bottom: top + box.height, width: box.width, height: box.height, mid: left + box.width / 2 };
}

/** The page gives way under a foot and springs back. `turn` tips it to the right. */
export function dip(target: HTMLElement, by = 6, turn = 0): void {
  Ledge.of(target).hit(0.5 + Math.max(-0.5, Math.min(0.5, turn / 3)), by / 9);
}

/** Pushes a part of the page aside for a moment. */
export function shove(target: Element, x: number, ms = 420): void {
  target.animate([{ translate: '0 0' }, { translate: `${x}px 0`, offset: 0.3, easing: 'ease-out' }, { translate: `${-x * 0.18}px 0`, offset: 0.72 }, { translate: '0 0' }], { duration: ms, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)' });
}

/** Calls each act once, when the take passes its time or she passes its place. */
export function beats(marks: readonly (readonly [at: number, act: () => void])[]): (now: number) => void {
  const left = [...marks].sort((a, b) => a[0] - b[0]);
  return (now) => {
    while (left.length && now >= left[0][0]) left.shift()?.[1]();
  };
}

/** The children that show, in the first row. */
export function firstRow(list: Element): HTMLElement[] {
  const shown = [...list.children].filter((child): child is HTMLElement => child instanceof HTMLElement && child.offsetWidth > 0 && !child.classList.contains('lt-chibi'));
  return shown.filter((child) => Math.abs(child.offsetTop - shown[0].offsetTop) < 4);
}
