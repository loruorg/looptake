/**
 * Around the episode. Grok pushes the red playhead along the scenes by hand, as fast as the episode plays. A
 * jump to another scene takes it out of his hands, and he runs or leaps after it. On a pause he lets go, and
 * GPT comes up behind the player to see why.
 */
import { along, Actor, everyFrame, takeOf } from '../../cast/actor';
import { Cut, Dropped, ease, play, type Gag } from '../../cast/director';
import { hop, trot } from '../../cast/moves';
import { FPS, type TakeId } from '../../cast/takes.gen';
import type { EpisodeEvent } from '../timeline';
import { dip, enter, host } from './stage';

export function episode(root: HTMLElement): void {
  void push(root);
  void peek(root);
}

async function push(root: HTMLElement): Promise<void> {
  const tracks = root.querySelector<HTMLElement>('[data-tracks]')!;
  const lane = root.querySelector<HTMLElement>('.lt-lane-scenes')!;
  const head = root.querySelector<HTMLElement>('[data-head]')!;
  const scenes = [...root.querySelectorAll<HTMLElement>('[data-scene]')];
  const him = new Actor(host(tracks, 'episode'));
  if (!(await him.start('grok-idle'))) return him.remove();
  Object.assign(him.host.style, { left: '0', top: '0' });

  const here = (el: Element) => {
    const from = him.host.getBoundingClientRect();
    const box = el.getBoundingClientRect();
    return { x: box.left - from.left + box.width / 2, top: box.top - from.top, width: box.width };
  };
  const unit = () => him.unitOf('grok-bar');
  /** How far the bar is from him in a take. */
  const reach = (take: TakeId, time: number) => along(takeOf(take).bar ?? [0], (time * FPS) / 2) * unit();
  const arm = () => reach('grok-bar-in', 0);
  /** Beside the playhead, but always on the scenes: at the start of the episode it first has to pass him. */
  const beside = () => Math.max(last - arm(), here(lane).x - here(lane).width / 2 + him.size * 0.3);
  const reachable = () => last - arm() > beside() - 1;
  const speed = () => here(lane).width / Number(root.dataset.seconds);
  const floor = () => here(lane).top + 2;
  const under = () => scenes.find((scene) => {
    const { x, width } = here(scene);
    return Math.abs(him.at.x - x) <= width / 2;
  });

  // Whether the playhead moves, and whether it has just jumped away.
  let last = here(head).x;
  let movedAt = 0;
  let cut = new Cut();
  let seen = false;
  let wake = () => {};
  const look = (now: number) => {
    const x = here(head).x;
    if (Math.abs(x - last) > 0.02) movedAt = now;
    if (Math.abs(x - last) > him.size * 0.6) cut.drop();
    last = x;
  };
  let stop = () => {};
  new IntersectionObserver(([entry]) => {
    seen = entry.isIntersecting;
    stop();
    if (!seen) return cut.drop();
    last = here(head).x;
    stop = everyFrame(look);
    wake();
  }).observe(tracks);
  const moves = () => performance.now() - movedAt < 260;

  const hold = (take: TakeId) => (time: number) => Object.assign(him.at, { x: last - reach(take, time), y: floor() });
  const work = async () => {
    await cut.take(him, 'grok-bar-in', { rate: 1.5, blend: true, each: hold('grok-bar-in') });
    const { frames, cycle = frames, path = [0] } = takeOf('grok-bar');
    const drawn = ((path.at(-1)! / (frames / cycle)) * unit()) / (cycle / FPS);
    let feet = 0;
    await cut.rounds(him, 'grok-bar', Infinity, {
      rate: Math.min(1.6, Math.max(0.55, speed() / drawn)),
      done: () => !moves(),
      each: (pictures) => {
        hold('grok-bar')((pictures % frames) / FPS);
        if (Math.floor((pictures / cycle) * 2) <= feet) return;
        feet += 1;
        const scene = under();
        if (scene) dip(scene, 1.6);
      },
    });
    await cut.take(him, 'grok-bar-out', { each: hold('grok-bar-out') });
  };
  const chase = async (goal: number) => {
    const far = Math.abs(goal - him.at.x);
    const step = () => {
      const scene = under();
      if (scene) dip(scene, 1.8);
    };
    if (far > him.size * 1.2 && far < him.size * 5) return trot(cut, him, 'grok', goal + speed() * 1.5, (x) => Object.assign(him.at, { x, y: floor() }), step);
    const from = him.at.x;
    await hop(cut, him, 'grok', { from: () => ({ x: from, y: floor() }), to: () => ({ x: beside(), y: floor() }), on: () => (step(), dip(under() ?? scenes[0], 9)), skip: 0.3 });
  };

  Object.assign(him.at, { x: beside(), y: floor() });
  for (;;) {
    if (!seen || document.hidden) await new Promise<void>((resolve) => (wake = resolve));
    cut = new Cut();
    try {
      const goal = beside();
      if (Math.abs(goal - him.at.x) > him.size * 0.5) await chase(goal);
      else if (moves() && reachable()) await work();
      else {
        if (him.current !== 'grok-idle') await cut.take(him, 'grok-idle', { to: 0 });
        Object.assign(him.at, { x: goal, y: floor() });
        await cut.wait(150);
      }
    } catch (error) {
      if (!(error instanceof Dropped)) throw error;
    }
  }
}

/** GPT stands behind the player while it is paused. */
async function peek(root: HTMLElement): Promise<void> {
  const player = root.querySelector<HTMLElement>('figure')!;
  const gpt = await enter(root, 'episode-gpt');
  if (!gpt) return;
  const hidden = () => ({ y: gpt.size * 1.05 });
  const waiting = () => ({ y: gpt.size * 0.58 });
  let up = false;
  gpt.reset(hidden());
  gpt.show(false);

  const come: Gag = async (cut) => {
    try {
      gpt.show(true);
      gpt.reset(hidden());
      await cut.wait(260);
      await cut.move(gpt, waiting(), 420, ease.over);
      up = true;
    } finally {
      gpt.reset(up ? waiting() : hidden());
      gpt.show(up);
    }
  };
  const leave: Gag = async (cut) => {
    if (!up) return;
    try {
      await cut.move(gpt, hidden(), 260, ease.back);
      dip(player, 3);
    } finally {
      up = false;
      gpt.reset(hidden());
      gpt.show(false);
    }
  };

  root.addEventListener('lt-episode', (event) => {
    const { kind } = (event as CustomEvent<EpisodeEvent>).detail;
    if (kind === 'pause') void play(player, come);
    if (kind === 'play') void play(player, leave);
  });
}
