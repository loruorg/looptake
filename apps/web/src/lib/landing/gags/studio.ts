/**
 * The features of the studio, tried out on the cast. A camera move flies round Gemini, who is drawn from
 * all sides. Claude pushes back at every new caption, and an effect hits her other self when its clip passes
 * under her feet. GPT sits on the images that she compares. DeepSeek and Grok both want the ad.
 */
import { along, edgeAt, lengthOf, takeOf } from '../../cast/actor';
import type { Effect } from '../../cast/painter';
import { busy, ease, firstTurn, play, type Cut, type Gag } from '../../cast/director';
import { FPS } from '../../cast/takes.gen';
import { Resident } from '../../cast/resident';
import { duet, nowAndThen, scene, type Pair } from '../../cast/scene';
import { beats, dip, edges, enter, host, shared, shove } from './stage';

export function studio(root: HTMLElement): void {
  const tile = (name: string) => root.querySelector<HTMLElement>(`[data-tile="${name}"]`)!;
  void moves(tile('moves'));
  void dub(tile('dub'));
  void compare(tile('compare'));
  void effects(tile('effects'));
  ads(tile('ads'));
}

const seen = (target: Element) => {
  const box = target.getBoundingClientRect();
  return box.top < innerHeight * 0.85 && box.bottom > innerHeight * 0.2;
};

// ── camera moves ──

async function moves(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'moves');
  if (!her) return;
  const clips = [...root.querySelectorAll<HTMLElement>('[data-move]')];
  her.hold(true);
  const seconds = lengthOf('gemini-turn');
  /** The side that the camera sees, in turns. */
  const look = (turn: number) => her.seek((((turn % 1) + 1) % 1) * seconds);
  let turning = false;
  // At rest the camera drifts a little to each side of her.
  const drift = (now: number) => {
    if (!turning && her.onScreen) look(Math.sin(now / 1500) * 0.05);
    requestAnimationFrame(drift);
  };
  requestAnimationFrame(drift);

  const shoot = (gag: Gag): Gag => async (cut) => {
    turning = true;
    try {
      await gag(cut);
    } finally {
      turning = false;
      her.reset();
      her.hold(true);
    }
  };
  /** She jumps, time stops, and the camera goes round her twice. */
  const bullet = shoot(async (cut) => {
    await cut.move(her, { y: -her.size * 0.26 }, 200, ease.out);
    await cut.run(2100, (t) => look(2 * t), ease.both);
    await cut.move(her, { y: 0 }, 180, ease.in);
    dip(clips[0], 7);
    await cut.wait(200);
  });
  /** Two short steps in, and a third that is far too close. */
  const crash = shoot(async (cut) => {
    look(0);
    for (const near of [1.12, 1.24]) {
      await cut.move(her, { size: near }, 60, ease.out);
      await cut.wait(90);
    }
    await cut.move(her, { size: 2.6, y: her.size * 1.25 }, 110, ease.in);
    await cut.wait(560);
    await cut.move(her, { size: 1, y: 0 }, 260, ease.over);
    dip(clips[1], 5);
    await cut.wait(160);
  });
  /** The drone goes round behind her while it rolls. */
  const drone = shoot(async (cut) => {
    await cut.run(1500, (t) => {
      const round = t * Math.PI * 2;
      look(t);
      her.at.x = Math.sin(round * 2) * her.size * 0.22;
      her.at.y = -Math.sin(t * Math.PI) * her.size * 0.22;
      her.at.turn = Math.sin(round) * 0.7;
      her.at.size = 1 + Math.sin(round) * 0.32;
    }, ease.both);
    shove(clips[2], 6, 360);
    await cut.wait(180);
  });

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
    void play(root, gags[clip.dataset.move ?? ''], false);
  }, 6200);
}

// ── the caption that changes its language ──

async function dub(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'dub');
  const box = root.querySelector<HTMLElement>('[data-dub-lines]');
  const lines = [...(box?.querySelectorAll<HTMLElement>('span') ?? [])];
  if (!her || !box || !lines.length) return;
  box.dataset.live = '';
  const { unit } = her;
  /** Where the edge of the caption is when her palms first touch it. */
  const touch = Math.max(...lines.map((line) => line.offsetWidth)) + 4;
  let at = 0;
  const say = async () => {
    const line = lines[at % lines.length];
    at += 1;
    lines.forEach((other) => other.toggleAttribute('data-on', other === line));
    const place = (time: number) => (line.style.translate = `${touch - line.offsetWidth + edgeAt('claude-push', time) * unit}px 0`);
    place(0);
    if (!line.lang || her.onScreen) line.animate([{ transform: 'translateX(-1.5rem)' }, { transform: 'none' }], { duration: 160, easing: 'ease-in' });
    her.at.x = touch;
    const video = await her.start('claude-push');
    if (!video) return void setTimeout(() => void say(), 4000);
    const follow = () => {
      place(video.currentTime);
      if (!video.ended) requestAnimationFrame(follow);
      else setTimeout(() => void say(), 900);
    };
    follow();
  };
  void say();
}

// ── six images ──

async function compare(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'compare', 'gpt-climb');
  const grid = root.querySelector<HTMLElement>('[data-compare]')!;
  const images = [...grid.querySelectorAll<HTMLElement>(':scope > img')];
  if (!her) return;
  // Only the top row has room above it.
  const places = images.filter((image) => image.offsetTop === images[0].offsetTop);
  let on = places.length - 1;
  const spot = (i: number) => {
    const box = edges(her, places[i]);
    return { x: box.mid, y: box.top + 2 };
  };
  her.reset(spot(on));

  /** She lets herself down behind one image and comes up behind another. */
  const go = (i: number): Gag => async (cut) => {
    try {
      await cut.move(her, { alpha: 0, y: her.at.y + her.size * 0.2 }, 140, ease.in);
      on = i;
      her.reset(spot(i));
      await cut.take(her, 'gpt-climb', { each: beats([[1.75, () => dip(places[i], 6, i ? -1 : 1)]]) });
    } finally {
      her.reset(spot(on));
      void her.start('gpt-seat');
    }
  };
  firstTurn(grid, root, go(on), 0.6);
  places.forEach((image, i) => image.addEventListener('pointerenter', () => i !== on && void play(root, go(i))));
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
  const her = await enter(root, 'effects');
  const wall = root.querySelector<HTMLElement>('.lt-wall')!;
  const clips = [...root.querySelectorAll<HTMLElement>('[data-clip]')];
  if (!her) return;
  let last = '';

  const paint = (cut: Cut, to: number, ms: number) => {
    const from = her.amount;
    return cut.run(ms, (t) => (her.amount = from + (to - from) * t));
  };
  const hit = (effect: Effect | 'giant', clip: HTMLElement): Gag => async (cut) => {
    try {
      if (effect === 'giant') {
        // She grows down into the row as well, or the tile would cut off her head.
        const big = 2.1;
        await cut.move(her, { size: 0.86 }, 140, ease.out);
        await cut.move(her, { size: big, y: her.size * (big - 1), x: -her.size * 0.3 }, 420, ease.over);
        dip(clip, 16, 1);
        await cut.wait(1400);
        await cut.move(her, { size: 1, x: 0, y: 0 }, 300, ease.back);
        await cut.wait(200);
        return;
      }
      her.effect = effect;
      if (effect === 'gold') {
        await paint(cut, 1, 650);
        her.hold(true);
        // Gold is heavy.
        await cut.move(her, { y: 5 }, 60, ease.in);
        dip(clip, 15, 0.8);
        await cut.wait(1500);
        her.hold(false);
        await paint(cut, 0, 380);
      } else if (effect === 'freeze') {
        await paint(cut, 1, 420);
        her.hold(true);
        await cut.wait(1100);
        await cut.run(320, (t) => (her.at.x = Math.sin(t * Math.PI * 14) * 2.5));
        her.at.x = 0;
        her.hold(false);
        await paint(cut, 0, 150);
      } else if (effect === 'fire') {
        her.rate(1.9);
        await paint(cut, 1, 380);
        await cut.wait(1300);
        await paint(cut, 0, 420);
      } else if (effect === 'clay') {
        // Clay moves in steps: a new picture seven times a second.
        her.amount = 1;
        for (let i = 0; i < 12; i += 1) {
          her.hold(i % 2 === 0);
          await cut.wait(i % 2 === 0 ? 120 : 34);
        }
        her.hold(false);
        await paint(cut, 0, 200);
      } else {
        if (effect === 'explode') await cut.run(260, (t) => (her.at.size = 1 + t * 0.12 + Math.sin(t * 40) * 0.03));
        her.at.size = 1;
        await paint(cut, 1, effect === 'disintegrate' ? 1100 : 820);
        if (effect !== 'disintegrate') dip(clip, 6);
        await cut.wait(260);
        her.effect = 'none';
        her.amount = 0;
        her.at.y = -her.size * 1.2;
        await cut.move(her, { y: 0 }, 240, ease.in);
        dip(clip, 11, -1);
        await cut.wait(140);
      }
    } finally {
      her.rate(1);
      her.reset();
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

// ── the ad that two of them want ──

function ads(root: HTMLElement): void {
  const box = root.querySelector<HTMLElement>('[data-ad]')!;
  const frame = root.querySelector<HTMLElement>('[data-ad-frame]')!;
  const floor = root.querySelector<HTMLElement>('[data-ad-floor]')!;
  const TAKE = 'deepseek-grok-tug';
  const { cast = {}, card = [], unit: tall } = takeOf(TAKE);
  /** The middle of the scene, for one of this height. It is where the stylesheet has the ad. */
  const middle = (size: number) => box.clientWidth / 2 - size * 0.2;
  const [left, right] = (['deepseek', 'grok'] as const).map((who) => {
    const at = host(box, who);
    const size = Number.parseFloat(getComputedStyle(at).fontSize);
    const share = (middle(size) + ((cast[who] ?? 0) * size) / tall) / box.clientWidth;
    return new Resident(at, { who, edges: () => [floor], home: () => ({ on: floor, share }), habits: ['hop'] });
  });
  const pair: Pair = [left, right];

  const tug = () =>
    scene(box, pair, async (cut) => {
      const both = shared(box, left.actor);
      const unit = both.unitOf(TAKE);
      const at = (time: number) => along(card.map(([l]) => l), (time * FPS) / 2) * unit;
      const rest = at(0);
      try {
        await duet(cut, { take: TAKE, pair, both, x: middle(left.actor.size), each: (time) => (frame.style.translate = `${(at(time) - rest).toFixed(2)}px 0`) });
      } finally {
        frame.style.removeProperty('translate');
        both.remove();
        both.host.remove();
      }
    });
  nowAndThen(box, 1800, 12000, tug);
}
