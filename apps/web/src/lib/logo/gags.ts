/**
 * Loopy jumps out of the logo and somebody is there. One gag at a time, a different one each time; then
 * he jumps back and is the logo again. The letters and the link never move.
 */
import type { Actor } from '../cast/actor';
import { ease, play, type Cut, type Gag } from '../cast/director';
import type { PoseId } from '../cast/rigs';
import { dismiss, summon, warm } from '../landing/gags/stage';
import type { Loopy } from './index';
import { FLOOR, MID, outlinePoints } from './shape';

const BLUE = [0.25, 0.42, 1] as const;
const LILAC = [0.72, 0.55, 1] as const;
const ORANGE = [1, 0.5, 0.22] as const;

/** The left side of the outline from the crown to the floor: the slope. */
const SLOPE = outlinePoints(24).slice(72).reverse().map(([x, y]) => [x - MID[0], y - FLOOR] as const);

type Stand = { readonly loopy: Loopy; readonly size: string };

/** A point of his outline in the layers, at his present size and lean. */
const spot = ({ look }: Loopy, [x, y]: readonly [number, number]) => ({
  x: look.x + (x * look.wide + look.lean * -y * look.tall) * look.scale,
  y: look.y + y * look.tall * look.scale,
});

async function out(cut: Cut, loopy: Loopy): Promise<void> {
  const { look, home, stage } = loopy;
  await cut.run(130, (t) => Object.assign(look, { tall: 1 - 0.24 * t, wide: 1 + 0.12 * t, live: 1 - t }), ease.out);
  const high = Math.max(14, (home.y - stage.y) * -0.1 + 22);
  await cut.run(400, (t) => {
    Object.assign(look, { tall: 1.12, wide: 0.94, light: t * 0.9, smile: 1 - t });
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
    Object.assign(look, { tall: 1.1, wide: 0.95, light: 0.9 * (1 - t) });
    look.scale = stage.scale + (home.scale - stage.scale) * ease.both(t);
    look.x = stage.x + (home.x - stage.x) * t;
    look.y = stage.y + (home.y - stage.y) * t - 18 * 4 * t * (1 - t);
    look.yaw = -Math.PI * 2 * ease.both(t);
  });
}

const gaze = (loopy: Loopy, x: number, y: number) => Object.assign(loopy.look, { gazeX: x, gazeY: y, yaw: x * 0.35, pitch: y * 0.12 });

/** DeepSeek lands on his crown and goes down his long side on her belly. */
const slide = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = await summon(loopy.front, 'deepseek/crouch', size);
  try {
    await out(cut, loopy);
    loopy.look.glow = BLUE;
    const crown = spot(loopy, [2, 3.8 - FLOOR]);
    Object.assign(her.at, { x: crown.x + 4, y: crown.y - her.size * 1.5, alpha: 1 });
    gaze(loopy, 0.1, -1.5);
    await cut.move(her, { x: crown.x, y: crown.y + 2 }, 210, ease.in);
    her.knock(-0.9);
    loopy.knock(-0.8);
    await cut.run(200, (t) => Object.assign(loopy.look, { dent: 3.2 * Math.sin(t * Math.PI), dentX: 2 }));
    await cut.wait(170);
    await her.pose('deepseek/slide', 0.3);
    await cut.run(520, (t) => {
      const along = ease.in(t) * (SLOPE.length - 1.01);
      const i = Math.floor(along);
      const a = spot(loopy, SLOPE[i]);
      const b = spot(loopy, SLOPE[i + 1]);
      const part = along - i;
      her.at.x = a.x + (b.x - a.x) * part;
      her.at.y = a.y + (b.y - a.y) * part;
      const turn = Math.atan2(b.y - a.y, b.x - a.x) + Math.PI;
      her.at.turn = Math.max(-1.25, turn > Math.PI ? turn - Math.PI * 2 : turn);
      gaze(loopy, -1.5 * t, -1 + 2 * t);
      // He leans after her.
      loopy.look.lean = 0.16 * t;
    });
    const floor = loopy.look.y;
    await cut.leap(her, her.at.x - her.size * 0.32, floor, her.size * 0.1, 200, 0);
    her.knock(-0.8);
    void cut.run(300, (t) => (loopy.look.lean = 0.16 * (1 - t)), ease.over).catch(() => {});
    await cut.move(her, { x: her.at.x - her.size * 0.24 }, 240, ease.out);
    await her.pose('deepseek/sulk', 0.8);
    loopy.look.smile = 1;
    loopy.knock(0.5);
    await cut.wait(700);
    await cut.move(her, { tall: 0.4, wide: 1.2, alpha: 0 }, 140, ease.in);
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** GPT hangs from his edge. He tips under her weight and looks down. She swings up and sits on him. */
const hang = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = await summon(loopy.front, 'gpt/hang', size);
  warm('gpt/seat');
  try {
    await out(cut, loopy);
    loopy.look.glow = LILAC;
    const edge = (): { x: number; y: number } => spot(loopy, [14.4, 11.5 - FLOOR]);
    Object.assign(her.at, edge(), { alpha: 1, turn: -0.5 });
    loopy.knock(-0.5);
    gaze(loopy, 1.4, 1.3);
    await cut.run(900, (t) => {
      loopy.look.lean = -0.12 * Math.min(1, t * 4) * (1 + 0.25 * Math.sin(t * 16) * (1 - t));
      her.at.turn = Math.cos(t * Math.PI * 4) * -0.45 * (1 - t);
      Object.assign(her.at, edge());
    });
    her.knock(-0.5);
    await cut.run(130, (t) => (her.at.turn = 0.35 * t), ease.out);
    const crown = () => spot(loopy, [2.4, 3.8 - FLOOR]);
    await her.pose('gpt/seat', 0);
    her.at.y += her.size * 0.5;
    gaze(loopy, 0.3, -1.6);
    loopy.look.lean = 0;
    await cut.leap(her, crown().x, crown().y, her.size * 0.4, 330, 0);
    her.knock(-0.9);
    // The crown gives way, and she sinks in with it.
    await cut.run(420, (t) => {
      loopy.look.dent = 4 * ease.over(Math.min(1, t * 1.6)) - 1.2 * t;
      loopy.look.dentX = 2.4;
      her.at.y = crown().y + loopy.look.dent * loopy.look.scale * 0.95;
    });
    loopy.look.smile = 1;
    await cut.wait(760);
    // He shakes her off.
    loopy.knock(0.9);
    await her.pose('gpt/hang', 0);
    void cut.run(160, (t) => (loopy.look.dent = 2.8 * (1 - t))).catch(() => {});
    await cut.leap(her, her.at.x + her.size * 0.9, loopy.look.y + her.size * 0.2, her.size * 0.7, 380, 2.4);
    her.at.alpha = 0;
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** He spins and cannot stop. Claude puts both hands on him. His face goes on for a moment. */
const stop = ({ loopy, size }: Stand): Gag => async (cut) => {
  const her = await summon(loopy.front, 'claude/push', size);
  try {
    await out(cut, loopy);
    const { look } = loopy;
    look.glow = ORANGE;
    let angle = 0;
    await cut.run(850, (t) => {
      angle = 30 * t * t;
      Object.assign(look, { yaw: angle, tall: 1 + 0.1 * t, wide: 1 - 0.08 * t, light: 1 });
    });
    const rim = () => spot(loopy, [14.6, 17 - FLOOR]);
    const palm = her.size * 0.44;
    Object.assign(her.at, { x: rim().x + her.size * 1.5, y: look.y + 1, alpha: 1 });
    const speed = 60 / 0.85;
    const from = angle;
    // Full speed until her hands are on him.
    await cut.run(190, (t) => {
      look.yaw = from + speed * 0.19 * t;
      her.at.x = rim().x + palm + her.size * (1.5 - 0.44) * (1 - t);
    });
    loopy.knock(-0.5);
    her.knock(-0.7);
    const now = look.yaw;
    const end = Math.ceil((now + 12) / (Math.PI * 2)) * Math.PI * 2;
    await cut.run(620, (t) => {
      look.yaw = now + (end + 0.55 - now) * ease.out(t);
      her.at.x = rim().x + palm + her.size * 0.14 * Math.sin(t * Math.PI);
      her.at.turn = 0.06 * Math.sin(t * Math.PI * 9) * (1 - t);
    });
    her.at.turn = 0;
    look.yaw = 0.55;
    await cut.wait(230);
    await cut.run(260, (t) => (look.yaw = 0.55 * (1 - t)), ease.over);
    look.gazeX = 1.2;
    look.cross = 0.5;
    await her.pose('claude/crossed', 0.7);
    await cut.wait(620);
    look.cross = 0;
    look.smile = 1;
    await cut.wait(240);
    await cut.move(her, { x: her.at.x + her.size * 0.3, alpha: 0 }, 170, ease.in);
    await back(cut, loopy);
  } finally {
    dismiss(her);
    loopy.settle();
  }
};

/** Everybody hides behind him. The tail does not fit. */
const hide = ({ loopy, size }: Stand): Gag => async (cut) => {
  const crew: readonly (readonly [PoseId, number, number, number])[] = [['claude/calm', -9.5, 0, 0.62], ['gemini/front', 8.5, 170, 0.66], ['deepseek/tail', 0.5, 430, 0.9]];
  const group: Actor[] = await Promise.all(crew.map(([pose]) => summon(loopy.behind, pose, size)));
  try {
    await out(cut, loopy);
    const { look } = loopy;
    look.glow = [0.6, 0.6, 0.7];
    group.forEach((actor, i) => Object.assign(actor.at, { x: look.x + crew[i][1] * look.scale, y: look.y - 2, alpha: 1 }));
    // They start behind him: he is wide enough for that.
    const low = group.map((actor) => look.y + actor.size * 0.3);
    group.forEach((actor, i) => (actor.at.y = low[i]));
    await Promise.all(group.map(async (actor, i) => {
      const [pose, x, late, up] = crew[i];
      await cut.wait(late);
      gaze(loopy, x < 0 ? -1.3 : x > 5 ? 1.3 : 0, -1.3);
      const top = look.y - 24.3 * look.scale;
      const to = pose === 'deepseek/tail' ? top + 10 : top + actor.size * up;
      await cut.move(actor, { y: to }, 230, ease.over);
      actor.knock(0.6);
    }));
    await cut.wait(560);
    gaze(loopy, 0, 0);
    await cut.run(210, (t) => Object.assign(look, { tall: 1 - 0.24 * t, wide: 1 + 0.13 * t }), ease.out);
    await cut.wait(300);
    Object.assign(look, { tall: 1, wide: 1, smile: 1 });
    loopy.knock(1.3);
    await Promise.all(group.map((actor, i) => cut.move(actor, { y: low[i] }, 130, ease.in)));
    group.forEach((actor) => (actor.at.alpha = 0));
    await cut.wait(420);
    await back(cut, loopy);
  } finally {
    dismiss(...group);
    loopy.settle();
  }
};

const GAGS = [slide, hang, stop, hide];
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
