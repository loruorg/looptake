/** What the gags share: finding or making a character, and touching the page. */
import { Actor } from '../../cast/actor';
import { load } from '../../cast/painter';
import type { PoseId } from '../../cast/rigs';

/** The living version of a character that the markup placed. */
export async function enter(root: ParentNode, part: string, ...later: PoseId[]): Promise<Actor | null> {
  const host = root.querySelector<HTMLElement>(`[data-chibi="${part}"]`);
  if (!host) return null;
  const pose = host.dataset.pose as PoseId;
  const actor = new Actor(host);
  await actor.pose(pose, 0);
  if (!actor.current) {
    actor.remove();
    return null;
  }
  warm(...later);
  return actor;
}

/** Loads drawings before a gag needs them. */
export const warm = (...poses: PoseId[]): void => void Promise.allSettled(poses.map(load));

/** A character for one gag, at the top left corner of `parent`. `behind` puts her behind its children. */
export async function summon(parent: HTMLElement, pose: PoseId, stand: string, behind = false): Promise<Actor> {
  const host = document.createElement('span');
  host.className = 'lt-chibi';
  host.setAttribute('aria-hidden', 'true');
  host.style.setProperty('--stand', stand);
  Object.assign(host.style, { left: '0', top: '0', zIndex: behind ? '-1' : '5' });
  parent.append(host);
  const actor = new Actor(host);
  actor.at.alpha = 0;
  await actor.pose(pose, 0);
  return actor;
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

/** The page gives way under a foot and comes back. It moves the picture only, never the layout. */
export function dip(target: Element, by = 6, turn = 0): void {
  target.animate(
    [
      { translate: '0 0', rotate: '0deg' },
      { translate: `0 ${by}px`, rotate: `${turn}deg`, offset: 0.22, easing: 'cubic-bezier(0.23, 1, 0.32, 1)' },
      { translate: `0 ${-by * 0.25}px`, rotate: `${-turn * 0.3}deg`, offset: 0.62 },
      { translate: '0 0', rotate: '0deg' },
    ],
    { duration: 380, easing: 'ease-out' },
  );
}

/** Pushes a part of the page aside for a moment. */
export function shove(target: Element, x: number, ms = 420, y = 0, turn = 0): Animation {
  return target.animate(
    [
      { translate: '0 0', rotate: '0deg' },
      { translate: `${x}px ${y}px`, rotate: `${turn}deg`, offset: 0.3, easing: 'ease-out' },
      { translate: `${-x * 0.18}px ${-y * 0.18}px`, rotate: `${-turn * 0.2}deg`, offset: 0.72 },
      { translate: '0 0', rotate: '0deg' },
    ],
    { duration: ms, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)' },
  );
}

/** The children that show, in the first row. */
export function firstRow(list: Element): HTMLElement[] {
  const shown = [...list.children].filter((child): child is HTMLElement => child instanceof HTMLElement && child.offsetWidth > 0 && !child.classList.contains('lt-chibi'));
  return shown.filter((child) => Math.abs(child.offsetTop - shown[0].offsetTop) < 4);
}
