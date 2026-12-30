/**
 * Loopy jumps out of the logo and somebody is there. One gag at a time, a different one each time; then
 * he jumps back and is the logo again. The letters and the link never move.
 */
import type { Actor } from '../cast/actor';
import { edgeAt } from '../cast/actor';
import { ease, play, type Cut, type Gag } from '../cast/director';
import type { TakeId } from '../cast/takes.gen';
import { beats, dismiss, summon } from '../landing/gags/stage';
import type { Loopy } from './index';
import { FLOOR } from './shape';

type Stand = { readonly loopy: Loopy; readonly size: string };

/** A point of his outline in the layers, from the middle of his floor, at his present size and lean. */
const spot = ({ look }: Loopy, x: number, y: number) => ({
  x: look.x + (x * look.wide + look.lean * -y * look.tall) * look.scale,
  y: look.y + y * look.tall * look.scale,
});
/** The top of him, a little sunk in, so that she sits in him and not on him. */
const crown = (loopy: Loopy) => spot(loopy, 2.2, 5.4 - FLOOR);

async function out(cut: Cut, loopy: Loopy): Promise<void> {
  const { look, home, stage } = loopy;
  await cut.run(130, (t) => Object.assign(look, { tall: 1 - 0.24 * t, wide: 1 + 0.12 * t, live: 1 - t }), ease.out);
  const high = Math.max(14, (home.y - stage.y) * -0.1 + 22);
  await cut.run(400, (t) => {
    Object.assign(look, { tall: 1.12, wide: 0.94, smile: 1 - t });
    look.scale = home.scale + (stage.scale - home.scale) * ease.both(t);
    look.x = home.x + (stage.x - home.x) * t;
    look.y = home.y + (stage.y - home.y) * t * t - high * 4 * t * (1 - t);
    look.yaw = Math.PI * 2 * ease.both(t);
  });
  Object.assign(look, { tall: 1, wide: 1, yaw: 0 }, stage);
  loopy.knock(-0.9);
  await cut.wait(140);
}

async function back(cut: Cut, loopy: Loopy): Promise<void> {
  const { look, home, stage } = loopy;
  await cut.run(110, (t) => Object.assign(look, { tall: 1 - 0.22 * t, wide: 1 + 0.1 * t }), ease.out);
  await cut.run(330, (t) => {
    Object.assign(look, { tall: 1.1, wide: 0.95 });
    look.scale = stage.scale + (home.scale - stage.scale) * ease.both(t);
    look.x = stage.x + (home.x - stage.x) * t;
    look.y = stage.y + (home.y - stage.y) * t - 18 * 4 * t * (1 - t);
    look.yaw = -Math.PI * 2 * ease.both(t);
  });
}

const gaze = (loopy: Loopy, x: number, y: number) => Object.assign(loopy.look, { gazeX: x, gazeY: y, yaw: x * 0.35, pitch: y * 0.12 });

/** He sinks in at the top and comes back, slowly at the end. */
const sink = (cut: Cut, loopy: Loopy, by: number) => void cut.run(520, (t) => Object.assign(loopy.look, { dent: by * Math.sin(Math.min(1, t * 1.4) * Math.PI * 0.72), dentX: 2.2 })).catch(() => {});

/** DeepSeek jumps for his crown, hangs from it and climbs on him. */
const climb = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = summon(loopy.front, size);
  try {
    await Promise.all([her.load('deepseek-miss').catch(() => null), out(cut, loopy)]);
    Object.assign(her.at, crown(loopy));
    gaze(loopy, 0.2, 1.2);
    const marks = beats([[0.79, () => (loopy.knock(-0.7), sink(cut, loopy, 2.4), gaze(loopy, 0.1, -1.4))], [1.9, () => loopy.knock(-0.3)], [3.1, () => (loopy.knock(-0.6), sink(cut, loopy, 3))]]);
    await cut.take(her, 'deepseek-miss', { rate: 1.1, each: marks });
    await her.start('deepseek-sit');
    loopy.look.smile = 1;
    await cut.wait(1900);
    loopy.knock(1.1);
    await cut.leap(her, her.at.x + her.size * 0.9, loopy.look.y + her.size * 0.4, her.size * 0.5, 420, 1.6);
    her.at.alpha = 0;
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** GPT comes up behind him, looks over his head and sits down on it. */
const over = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = summon(loopy.front, size);
  try {
    await Promise.all([her.load('gpt-climb').catch(() => null), out(cut, loopy)]);
    Object.assign(her.at, crown(loopy));
    await cut.take(her, 'gpt-climb', { each: beats([[0.1, () => gaze(loopy, 0.1, -1.6)], [1.75, () => (loopy.knock(-0.6), sink(cut, loopy, 2.6))]]) });
    await her.start('gpt-seat');
    loopy.look.smile = 1;
    await cut.wait(2200);
    loopy.knock(1.1);
    await cut.leap(her, her.at.x + her.size * 0.9, loopy.look.y + her.size * 0.4, her.size * 0.5, 420, 1.6);
    her.at.alpha = 0;
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** He leans on Claude. She pushes him back where he belongs. */
const push = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = summon(loopy.front, size);
  try {
    await Promise.all([her.load('claude-push').catch(() => null), out(cut, loopy)]);
    const { look, stage } = loopy;
    await her.start('claude-push');
    const { unit } = her;
    const end = edgeAt('claude-push', Infinity) * unit;
    const side = 14.4 * look.scale;
    look.x = stage.x - end;
    Object.assign(her.at, { x: look.x + side, y: look.y - (604 - 359) * unit });
    gaze(loopy, 1.4, 0.2);
    await cut.take(her, 'claude-push', {
      each: (time) => {
        const by = edgeAt('claude-push', time) * unit;
        look.x = stage.x - end + by;
        look.lean = Math.max(-0.14, Math.min(0.14, by / 90));
      },
    });
    look.lean = 0;
    look.smile = 1;
    await cut.wait(1100);
    await cut.move(her, { alpha: 0 }, 200, ease.in);
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** They all hide behind him. He is not wide enough. */
const hide = ({ loopy, size }: Stand): Gag => async (cut) => {
  const crew: readonly (readonly [TakeId, number, number])[] = [['claude-stand', -10, 0], ['deepseek-stand', 10.5, 260]];
  const group: Actor[] = crew.map(() => summon(loopy.behind, size));
  try {
    await Promise.all([...group.map((actor, i) => actor.start(crew[i][0])), out(cut, loopy)]);
    const { look } = loopy;
    group.forEach((actor, i) => Object.assign(actor.at, { x: look.x + crew[i][1] * look.scale, y: look.y + actor.size * 0.3 }));
    await Promise.all(group.map(async (actor, i) => {
      await cut.wait(crew[i][2]);
      gaze(loopy, crew[i][1] < 0 ? -1.3 : 1.3, -1.3);
      await cut.move(actor, { y: look.y - 24.3 * look.scale + actor.size * 0.6 }, 420, ease.over);
    }));
    await cut.wait(1500);
    gaze(loopy, 0, 0);
    await cut.run(210, (t) => Object.assign(look, { tall: 1 - 0.24 * t, wide: 1 + 0.13 * t }), ease.out);
    await cut.wait(500);
    Object.assign(look, { tall: 1, wide: 1, smile: 1 });
    loopy.knock(1.3);
    await Promise.all(group.map((actor) => cut.move(actor, { y: look.y + actor.size * 0.3, alpha: 0 }, 150, ease.in)));
    await cut.wait(500);
    await back(cut, loopy);
  } finally {
    dismiss(...group);
    loopy.settle();
  }
};

const GAGS = [climb, push, over, hide];
let turn = 0;

/** Plays the next gag. Returns whether it ran to its end. */
export async function next(loopy: Loopy, asked: boolean): Promise<boolean> {
  if (loopy.held) return false;
  const gag = GAGS[turn % GAGS.length];
  const size = `${Math.round(loopy.stage.scale * 18)}px`;
  return play(loopy.root, async (cut) => {
    loopy.held = true;
    turn += 1;
    await gag({ loopy, size })(cut);
  }, asked);
}
