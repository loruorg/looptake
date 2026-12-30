/**
 * The features of the studio, tried out on the cast. A camera move flies round Gemini. An effect hits
 * DeepSeek when its clip passes under her feet. GPT judges the six images, and pushes the ad into
 * another format. Claude holds the caption in place while its language changes.
 */
import type { Effect } from '../../cast/painter';
import { busy, ease, onFirstView, play, type Cut, type Gag } from '../../cast/director';
import { dip, edges, enter, shove, warm } from './stage';

export function studio(root: HTMLElement): void {
  const tile = (name: string) => root.querySelector<HTMLElement>(`[data-tile="${name}"]`)!;
  void moves(tile('moves'));
  void dub(tile('dub'));
  void compare(tile('compare'));
  void effects(tile('effects'));
  void ads(tile('ads'));
}

const seen = (target: Element) => {
  const box = target.getBoundingClientRect();
  return box.top < innerHeight * 0.85 && box.bottom > innerHeight * 0.2;
};

// ── camera moves ──

async function moves(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'moves', 'gemini/front', 'gemini/side', 'gemini/back');
  if (!her) return;
  const clips = [...root.querySelectorAll<HTMLElement>('[data-move]')];
  const size = () => her.size;

  const back = () => {
    her.reset();
    void her.pose('gemini/cheer', 0);
  };

  /** She jumps, time stops, and the camera goes round her twice. */
  const bullet: Gag = async (cut) => {
    try {
      await cut.move(her, { tall: 0.78, wide: 1.14 }, 130, ease.out);
      Object.assign(her.at, { tall: 1, wide: 1 });
      await cut.move(her, { y: -size() * 0.24 }, 190, ease.out);
      her.stiff = true;
      const views = ['gemini/front', 'gemini/side', 'gemini/back', 'gemini/side'] as const;
      for (let i = 0; i < 9; i += 1) {
        const quarter = i % 4;
        her.flip = quarter === 3;
        await her.pose(views[quarter], 0);
        await cut.run(105, (t) => {
          her.at.wide = 1 - 0.26 * Math.abs(Math.sin((t - 0.5) * Math.PI)) * (t < 0.5 ? 1 : 0.9);
          her.at.y = -size() * (0.24 + 0.02 * (i + t));
        });
      }
      her.flip = false;
      her.stiff = false;
      her.at.wide = 1;
      await her.pose('gemini/cheer', 0);
      await cut.move(her, { y: 0 }, 170, ease.in);
      her.knock(-0.9);
      dip(clips[0], 6);
      await cut.wait(160);
    } finally {
      back();
    }
  };

  /** Two short steps in, and a third that is far too close. */
  const crash: Gag = async (cut) => {
    try {
      for (const near of [1.12, 1.24]) {
        await cut.move(her, { tall: near, wide: near }, 60, ease.out);
        await cut.wait(90);
      }
      const near = 2.5;
      await cut.move(her, { tall: near, wide: near, y: size() * 1.15 }, 110, ease.in);
      her.knock(0.5);
      await cut.wait(520);
      await cut.move(her, { tall: 1, wide: 1, y: 0 }, 260, ease.over);
      her.knock(-0.8);
      dip(clips[1], 5);
      await cut.wait(120);
    } finally {
      back();
    }
  };

  /** The drone goes under her, over her and round behind her. */
  const drone: Gag = async (cut) => {
    try {
      await cut.run(1050, (t) => {
        const round = t * Math.PI * 2;
        her.at.x = Math.sin(round * 2) * size() * 0.24;
        her.at.y = -Math.sin(t * Math.PI) * size() * 0.3;
        her.at.turn = -round;
        const near = 1 + Math.sin(round) * 0.35;
        her.at.tall = near;
        her.at.wide = near;
        her.wind = Math.sin(round * 2) * 1.2;
      }, ease.both);
      Object.assign(her.at, { turn: 0, x: 0, y: 0, tall: 1, wide: 1 });
      her.knock(-1);
      shove(clips[2], 6, 360);
      await cut.wait(180);
    } finally {
      back();
    }
  };

  const gags: Readonly<Record<string, Gag>> = { 'bullet-time-effect': bullet, 'crash-zoom': crash, 'fpv-drone-shot': drone };
  clips.forEach((clip) => {
    const gag = gags[clip.dataset.move ?? ''];
    if (!gag) return;
    let timer = 0;
    clip.addEventListener('pointerenter', () => (timer = window.setTimeout(() => void play(root, gag), 90)));
    clip.addEventListener('pointerleave', () => clearTimeout(timer));
    clip.addEventListener('focusin', () => void play(root, gag));
  });
  let next = 0;
  setInterval(() => {
    if (busy() || !seen(root) || root.matches(':hover')) return;
    const clip = clips[next % clips.length];
    next += 1;
    dip(clip, 4);
    void play(root, gags[clip.dataset.move ?? ''], false);
  }, 6200);
}

// ── the caption that changes its language ──

async function dub(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'dub', 'claude/push', 'claude/gasp');
  const lines = [...root.querySelectorAll<HTMLElement>('[data-dub-lines] span')];
  if (!her || !lines.length) return;
  /** Her palms are this far in front of her feet. */
  const palm = () => her.size * 0.43;
  let edge = lines[0].offsetWidth;
  const stand = (width: number) => width + palm();
  her.at.x = stand(edge);
  let token = 0;
  const say = async (line: HTMLElement) => {
    const wide = line.offsetWidth;
    const by = wide - edge;
    edge = wide;
    const mine = (token += 1);
    // A longer line pushes her back. A shorter one lets her fall forward.
    const from = her.at.x;
    const to = stand(wide);
    const start = performance.now();
    if (by > 24) void her.pose('claude/gasp', 0.5);
    const step = (now: number) => {
      if (mine !== token) return;
      const t = Math.min(1, (now - start) / 460);
      her.at.x = from + (to - from) * ease.over(t);
      her.at.turn = Math.sin(t * Math.PI) * (by > 0 ? 0.12 : -0.14);
      if (t > 0.45) void her.pose('claude/push', 0.4);
      if (t < 1) requestAnimationFrame(step);
      else {
        her.at.turn = 0;
        if (her.onScreen) line.animate([{ translate: '0 0' }, { translate: '-5px 0' }, { translate: '0 0' }], { duration: 240, easing: 'ease-out' });
      }
    };
    requestAnimationFrame(step);
  };
  for (const line of lines) {
    line.addEventListener('animationstart', () => void say(line));
    line.addEventListener('animationiteration', () => void say(line));
  }
}

// ── six images ──

async function compare(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'compare', 'gpt/point');
  const grid = root.querySelector<HTMLElement>('[data-compare]')!;
  const images = [...grid.querySelectorAll<HTMLElement>(':scope > img')];
  if (!her) return;
  let on = 1;
  const spot = (i: number) => {
    const box = edges(her, images[i]);
    return { x: box.mid, y: box.top + 4 };
  };
  her.reset(spot(on));

  /** In straight lines: up, across, down. Her hair takes the corner later. */
  const go = (i: number): Gag => async (cut) => {
    const to = spot(i);
    const high = Math.min(her.at.y, to.y) - her.size * 0.28;
    try {
      await cut.move(her, { y: high }, 110, ease.out);
      her.flip = to.x > her.at.x;
      if (Math.abs(to.x - her.at.x) > 4) await cut.move(her, { x: to.x }, 170, ease.line);
      await cut.wait(50);
      await cut.move(her, { y: to.y }, 120, ease.in);
      on = i;
      her.knock(-0.8);
      dip(images[i], 6, i % 2 ? -1.5 : 1.5);
      await cut.wait(200);
    } finally {
      her.flip = false;
      her.reset(spot(on));
    }
  };
  let timer = 0;
  grid.addEventListener('pointermove', (event) => {
    const i = images.findIndex((image) => {
      const box = image.getBoundingClientRect();
      return event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom;
    });
    if (i < 0 || i === on) return;
    clearTimeout(timer);
    timer = window.setTimeout(() => void play(root, go(i)), 90);
  });
  setInterval(() => {
    if (!busy() && seen(root) && !root.matches(':hover')) void play(root, go((on + (on % 2 ? 1 : 2)) % images.length), false);
  }, 3400);
  addEventListener('resize', () => {
    her.measure();
    her.reset(spot(on));
  });
}

// ── effects ──

const EFFECT_OF: Readonly<Record<string, Effect | 'giant'>> = {
  'preset-turn-to-gold': 'gold',
  'preset-shatter': 'shatter',
  'preset-claymation': 'clay',
  'preset-set-on-fire': 'fire',
  'preset-giant-product': 'giant',
  'preset-freeze': 'freeze',
  'preset-disintegrate': 'disintegrate',
  'preset-explode': 'explode',
};

async function effects(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'effects', 'deepseek/crouch', 'deepseek/sulk', 'deepseek/slide');
  const wall = root.querySelector<HTMLElement>('.lt-wall')!;
  const clips = [...root.querySelectorAll<HTMLElement>('[data-clip]')];
  if (!her) return;
  let last = '';

  const paint = (cut: Cut, to: number, ms: number) => {
    const from = her.amount;
    return cut.run(ms, (t) => (her.amount = from + (to - from) * t));
  };
  const drop = async (cut: Cut) => {
    her.effect = 'none';
    her.amount = 0;
    Object.assign(her.at, { y: -her.size * 0.9, alpha: 1 });
    await cut.move(her, { y: 0 }, 210, ease.in);
    her.knock(-1);
  };

  const hit = (effect: Effect | 'giant', clip: HTMLElement): Gag => async (cut) => {
    try {
      if (effect === 'giant') {
        // She grows down into the row as well, or the tile would cut off her head.
        const big = 2.1;
        await cut.move(her, { tall: 0.8, wide: 1.15 }, 140, ease.out);
        await cut.move(her, { tall: big, wide: big, y: her.size * (big - 1), x: -her.size * 0.3 }, 420, ease.over);
        dip(clip, 16, 1);
        her.knock(-0.5);
        await cut.wait(1000);
        await cut.move(her, { tall: 1, wide: 1, x: 0, y: 0 }, 260, ease.back);
        her.knock(0.7);
        await cut.wait(200);
        return;
      }
      her.effect = effect;
      if (effect === 'gold') {
        await paint(cut, 1, 650);
        her.stiff = true;
        // Gold is heavy.
        await cut.move(her, { y: 5 }, 60, ease.in);
        dip(clip, 15, 0.8);
        await cut.wait(1300);
        her.stiff = false;
        await paint(cut, 0, 380);
        her.at.y = 0;
        her.knock(0.8);
      } else if (effect === 'freeze') {
        her.knock(0.6);
        await paint(cut, 1, 420);
        her.stiff = true;
        await cut.wait(1000);
        await cut.run(320, (t) => (her.at.x = Math.sin(t * Math.PI * 14) * 2.5));
        her.at.x = 0;
        her.stiff = false;
        await paint(cut, 0, 150);
        her.knock(1);
      } else if (effect === 'fire') {
        await paint(cut, 1, 380);
        await her.pose('deepseek/crouch', 0.8);
        for (let i = 0; i < 4; i += 1) {
          await cut.leap(her, i % 2 ? -her.size * 0.1 : her.size * 0.1, 0, her.size * 0.2, 210);
          her.knock(-0.4);
          dip(clip, 4);
        }
        her.at.x = 0;
        await paint(cut, 0, 300);
        await her.pose('deepseek/sulk', 0.7);
        await cut.wait(900);
        await her.pose('deepseek/stand', 0.7);
      } else if (effect === 'clay') {
        her.amount = 1;
        for (const [tall, wide, turn] of [[0.8, 1.15, 0], [1.2, 0.86, 0.06], [0.72, 1.24, -0.05], [1.1, 0.92, 0.08], [0.9, 1.06, -0.06], [1, 1, 0]] as const) {
          Object.assign(her.at, { tall, wide, turn });
          await cut.wait(190);
        }
        await paint(cut, 0, 200);
      } else {
        if (effect === 'explode') await cut.run(260, (t) => Object.assign(her.at, { tall: 1 + Math.sin(t * 40) * 0.05, wide: 1 + t * 0.16 }));
        Object.assign(her.at, { tall: 1, wide: 1 });
        await paint(cut, 1, effect === 'disintegrate' ? 1100 : 820);
        if (effect !== 'disintegrate') dip(clip, 6);
        await cut.wait(260);
        await drop(cut);
        dip(clip, 10, -1);
        await cut.wait(140);
      }
    } finally {
      her.reset();
      void her.pose('deepseek/stand', 0);
    }
  };

  const at = (x: number) => clips.find((clip) => {
    const box = clip.getBoundingClientRect();
    return x >= box.left && x <= box.right;
  });
  const run = (clip: HTMLElement | undefined, asked: boolean) => {
    const effect = clip && EFFECT_OF[clip.dataset.clip ?? ''];
    if (!clip || !effect) return;
    last = clip.dataset.clip ?? '';
    void play(root, hit(effect, clip), asked);
  };
  // The clip under her feet changes as the row drifts.
  setInterval(() => {
    if (busy() || !seen(wall) || wall.matches(':hover')) return;
    const clip = at(her.host.getBoundingClientRect().left);
    if (clip && clip.dataset.clip !== last) run(clip, false);
  }, 450);
  let timer = 0;
  for (const clip of clips) {
    clip.addEventListener('pointerenter', () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => run(clip, true), 110);
    });
    clip.addEventListener('focusin', () => run(clip, true));
  }
  wall.addEventListener('pointerleave', () => clearTimeout(timer));
}

// ── the ad in another format ──

async function ads(root: HTMLElement): Promise<void> {
  const box = root.querySelector<HTMLElement>('[data-ad]')!;
  const frame = root.querySelector<HTMLElement>('[data-ad-frame]')!;
  const her = await enter(root, 'ad', 'gpt/push', 'gpt/hang', 'gpt/point');
  if (!her) return;
  warm('gpt/seat');

  const push: Gag = async (cut) => {
    const full = box.clientWidth;
    const slim = Math.min(full * 0.62, (box.clientHeight * 9) / 16);
    /** From her feet to her palms. */
    const arm = her.size * 0.4;
    const hold = (width: number) => {
      frame.style.width = `${width}px`;
      her.at.x = width + arm;
    };
    try {
      her.show(true);
      her.reset({ x: full + her.size * 0.9 });
      await her.pose('gpt/push', 0);
      await cut.move(her, { x: full + arm }, 230, ease.line);
      her.knock(-0.5);
      // Three shoves, each one a feed format further.
      const steps = [full - (full - slim) * 0.35, full - (full - slim) * 0.7, slim];
      let now = full;
      for (const next of steps) {
        const from = now;
        await cut.run(230, (t) => hold(from + (next - from) * t), ease.out);
        her.knock(-0.35);
        await cut.wait(120);
        now = next;
      }
      await cut.wait(260);
      // She points at the narrow frame, which is on her left.
      her.flip = false;
      await her.pose('gpt/point', 0.7);
      her.at.x = slim + her.size * 0.52;
      await cut.wait(760);
      // The frame springs back and takes her along.
      await her.pose('gpt/hang', 0);
      const back = cut.run(380, (t) => (frame.style.width = `${slim + (full - slim) * t}px`), ease.over);
      Object.assign(her.at, { y: -her.size * 0.9 });
      await Promise.all([back, cut.leap(her, full + her.size, -her.size * 0.2, her.size * 0.4, 420, 1.6)]);
    } finally {
      frame.style.removeProperty('width');
      her.show(false);
      her.reset();
    }
  };
  onFirstView(root, () => void play(root, push, false), 0.7);
  let timer = 0;
  root.addEventListener('pointerenter', () => (timer = window.setTimeout(() => void play(root, push), 200)));
  root.addEventListener('pointerleave', () => clearTimeout(timer));
}
