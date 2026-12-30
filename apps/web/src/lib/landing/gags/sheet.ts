/**
 * The model sheet as a turntable. Drag her, or use the slider, and she turns through the views of her
 * sheet; her hair follows the turn. Pick another character and she jumps out of her own photo.
 */
import { load } from '../../cast/painter';
import { ease, play, type Gag } from '../../cast/director';
import type { PoseId } from '../../cast/rigs';
import type { CastId } from '../../../data/episodes';
import { dip, edges, enter, shove, warm } from './stage';

const VIEWS = ['front', 'side', 'back', 'side'] as const;
const TAU = Math.PI * 2;

/** The view at an angle, and whether it is mirrored. The side view of the sheet looks to the left. */
export function viewAt(angle: number): { view: (typeof VIEWS)[number]; flip: boolean; wide: number } {
  const turned = ((angle % TAU) + TAU) % TAU;
  const quarter = Math.round(turned / (TAU / 4)) % 4;
  const off = turned - quarter * (TAU / 4);
  const away = Math.abs(((off + Math.PI) % TAU) - Math.PI);
  return { view: VIEWS[quarter], flip: quarter === 3, wide: 1 - 0.3 * Math.sin(Math.min(away, Math.PI / 4) * 2) };
}

export async function sheet(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'sheet');
  const stage = root.querySelector<HTMLElement>('[data-sheet-stage]')!;
  const shots = root.querySelector<HTMLElement>('[data-sheet-shots]')!;
  const slider = root.querySelector<HTMLInputElement>('[data-sheet-turn]')!;
  if (!her) return;
  let who: CastId = 'deepseek';
  let angle = 0;
  let speed = 0;
  let wanted: number | null = null;
  let held = false;
  let frame = 0;
  let before = 0;
  let turned = 0;
  let jumping = false;

  const views = (id: CastId) => (['front', 'side', 'back'] as const).map((view): PoseId => `${id}/${view}`);
  const pictures = new Map<PoseId, HTMLImageElement>();
  const ready = (id: CastId) => Promise.allSettled(views(id).map(async (pose) => pictures.set(pose, await load(pose))));
  await ready(who);

  const draw = () => {
    const { view, flip, wide } = viewAt(angle);
    const pose: PoseId = `${who}/${view}`;
    const picture = pictures.get(pose);
    if (!picture) return;
    her.flip = flip;
    her.use(pose, picture);
    her.at.wide = wide;
    her.wind = Math.max(-1.6, Math.min(1.6, -speed * 0.22));
  };

  const step = (now: number) => {
    const dt = Math.min(0.05, (now - before) / 1000);
    before = now;
    if (wanted !== null) {
      speed = (wanted - angle) * 9;
      if (Math.abs(wanted - angle) < 0.004) wanted = null;
    } else if (!held) {
      // It runs out, and comes to rest on a view and not between two.
      const near = Math.round(angle / (TAU / 4)) * (TAU / 4);
      speed += (near - angle) * 14 * dt * (Math.abs(speed) < 3 ? 1 : 0);
      speed *= Math.exp(-dt * (Math.abs(speed) < 3 ? 5 : 1.5));
      if (Math.abs(speed) < 0.02 && Math.abs(near - angle) < 0.01) {
        angle = near;
        speed = 0;
      }
    }
    if (!held || wanted !== null) angle += speed * dt;
    turned += Math.abs(speed) * dt;
    draw();
    slider.value = String(Math.round((((angle % TAU) + TAU) % TAU) * (360 / TAU)));
    if (held || speed || wanted !== null) return void (frame = requestAnimationFrame(step));
    frame = 0;
    her.wind = 0;
    // Three fast turns: she needs a moment.
    if (turned > TAU * 3) void play(root, dizzy);
    turned = 0;
  };
  const go = () => {
    if (frame || jumping) return;
    before = performance.now();
    frame = requestAnimationFrame(step);
  };

  const dizzy: Gag = async (cut) => {
    try {
      await cut.run(1100, (t) => {
        her.at.turn = Math.sin(t * Math.PI * 5) * 0.2 * (1 - t);
        her.at.x = Math.sin(t * Math.PI * 2.5) * her.size * 0.12 * (1 - t);
      });
      her.knock(-0.8);
    } finally {
      her.at.turn = 0;
      her.at.x = 0;
    }
  };

  let from = 0;
  let last = 0;
  stage.addEventListener('pointerdown', (event) => {
    if (jumping) return;
    held = true;
    wanted = null;
    from = event.clientX;
    last = performance.now();
    speed = 0;
    stage.setPointerCapture(event.pointerId);
    her.knock(-0.3);
    go();
  });
  stage.addEventListener('pointermove', (event) => {
    if (!held) return;
    const now = performance.now();
    const by = ((event.clientX - from) / her.size) * 2.6;
    angle -= by;
    speed = speed * 0.6 + (-by / Math.max(0.008, (now - last) / 1000)) * 0.4;
    from = event.clientX;
    last = now;
  });
  const drop = () => (held = false);
  stage.addEventListener('pointerup', drop);
  stage.addEventListener('pointercancel', drop);
  slider.addEventListener('input', () => {
    const target = (Number(slider.value) / 360) * TAU;
    // The short way round.
    const now = ((angle % TAU) + TAU) % TAU;
    let way = target - now;
    if (way > Math.PI) way -= TAU;
    if (way < -Math.PI) way += TAU;
    wanted = angle + way;
    go();
  });

  /** Out of the photo, over its edge and on to the stage. */
  const arrive = (id: CastId): Gag => async (cut) => {
    jumping = true;
    cancelAnimationFrame(frame);
    frame = 0;
    held = false;
    wanted = null;
    const loaded = ready(id);
    try {
      const photo = edges(her, shots);
      const size = her.size;
      // The one who stands there makes room first.
      await cut.move(her, { tall: 0.8, wide: 1.12 }, 70, ease.out);
      Object.assign(her.at, { tall: 1, wide: 1 });
      await cut.leap(her, -size * 0.9, size * 0.5, size * 0.3, 240, -1.4);
      her.at.alpha = 0;
      await loaded;
      who = id;
      angle = 0;
      speed = 0;
      draw();
      Object.assign(her.at, { x: photo.mid, y: photo.top + photo.height * 0.7, tall: 0.45, wide: 0.45, turn: 0.25, alpha: 1 });
      shove(shots, 12, 460, 0, 3);
      const grow = cut.run(400, (t) => {
        her.at.tall = 0.45 + 0.55 * t;
        her.at.wide = 0.45 + 0.55 * t;
      }, ease.out);
      await Promise.all([cut.leap(her, 0, 0, size * 0.35, 400, 0), grow]);
      her.knock(-1);
      dip(stage, 4);
      await cut.wait(200);
    } finally {
      who = id;
      angle = 0;
      speed = 0;
      her.reset();
      jumping = false;
      draw();
    }
  };
  for (const input of root.querySelectorAll<HTMLInputElement>('input[name="sheet"]')) {
    input.addEventListener('change', () => input.checked && void play(root, arrive(input.value as CastId)).then((done) => {
      // Dropped before it began: the choice still counts.
      if (!done && who !== input.value && input.checked) void ready((who = input.value as CastId)).then(draw);
    }));
  }

  // One turn when the tile comes into view, so a visitor sees that she turns.
  const seen = new IntersectionObserver(([entry]) => {
    if (entry.intersectionRatio < 0.7) return;
    seen.disconnect();
    wanted = angle + TAU;
    go();
    // The others are ready before somebody picks them.
    (['claude', 'gpt', 'gemini', 'grok'] as const).forEach((id) => warm(...views(id)));
  }, { threshold: 0.7 });
  seen.observe(stage);
}
