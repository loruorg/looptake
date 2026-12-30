/**
 * The model sheet as a turntable: a full turn of every character, drawn from all sides. Drag her, or
 * use the slider. She keeps her speed when you let go, runs out and faces you again.
 */
import { ease, play } from '../../cast/director';
import { FPS, TAKES, type TakeId } from '../../cast/takes.gen';
import type { CastId } from '../../../data/episodes';
import { enter } from './stage';

const TAU = Math.PI * 2;
const wrap = (angle: number) => ((angle % TAU) + TAU) % TAU;
const turnOf = (id: CastId): TakeId => `${id}-turn`;

export async function sheet(root: HTMLElement): Promise<void> {
  const her = await enter(root, 'sheet');
  const stage = root.querySelector<HTMLElement>('[data-sheet-stage]')!;
  const slider = root.querySelector<HTMLInputElement>('[data-sheet-turn]')!;
  if (!her) return;
  her.hold(true);
  let who: CastId = 'deepseek';
  let angle = 0;
  let speed = 0;
  let wanted: number | null = null;
  let held = false;
  let frame = 0;
  let before = 0;

  const draw = () => {
    const { frames } = TAKES[turnOf(who)];
    her.seek((wrap(angle) / TAU) * (frames / FPS));
  };
  const step = (now: number) => {
    const dt = Math.min(0.05, (now - before) / 1000);
    before = now;
    const front = Math.round(angle / TAU) * TAU;
    if (wanted !== null) {
      speed = (wanted - angle) * 9;
      if (Math.abs(wanted - angle) < 0.004) wanted = null;
    } else if (!held) {
      speed *= Math.exp(-dt * 1.5);
      if (Math.abs(speed) < 2.2) speed += ((front - angle) * 7 - speed * 4) * dt;
      if (Math.abs(speed) < 0.03 && Math.abs(front - angle) < 0.012) {
        angle = front;
        speed = 0;
      }
    }
    if (!held || wanted !== null) angle += speed * dt;
    draw();
    slider.value = String(Math.round(wrap(angle) * (360 / TAU)));
    frame = held || speed || wanted !== null ? requestAnimationFrame(step) : 0;
  };
  const go = () => {
    if (frame) return;
    before = performance.now();
    frame = requestAnimationFrame(step);
  };

  let from = 0;
  let last = 0;
  stage.addEventListener('pointerdown', (event) => {
    held = true;
    wanted = null;
    speed = 0;
    from = event.clientX;
    last = performance.now();
    stage.setPointerCapture(event.pointerId);
    go();
  });
  stage.addEventListener('pointermove', (event) => {
    if (!held) return;
    const now = performance.now();
    // She turns with the hand: a drag to the left shows her right side.
    const by = ((from - event.clientX) / her.size) * 2.6;
    angle += by;
    speed = speed * 0.6 + (by / Math.max(0.008, (now - last) / 1000)) * 0.4;
    from = event.clientX;
    last = now;
  });
  const drop = () => (held = false);
  stage.addEventListener('pointerup', drop);
  stage.addEventListener('pointercancel', drop);
  slider.addEventListener('input', () => {
    let way = (Number(slider.value) / 360) * TAU - wrap(angle);
    // The short way round.
    if (way > Math.PI) way -= TAU;
    if (way < -Math.PI) way += TAU;
    wanted = angle + way;
    go();
  });

  for (const input of root.querySelectorAll<HTMLInputElement>('input[name="sheet"]')) {
    input.closest('label')?.addEventListener('pointerenter', () => void her.load(turnOf(input.value as CastId)).catch(() => null), { once: true });
    input.addEventListener('change', () => {
      if (!input.checked) return;
      who = input.value as CastId;
      void play(root, async (cut) => {
        const mine = who;
        try {
          await Promise.all([cut.move(her, { alpha: 0 }, 110, ease.in), her.load(turnOf(mine)).catch(() => null)]);
        } finally {
          if (mine === who && (await her.start(turnOf(who)))) {
            her.hold(true);
            angle = -TAU;
            speed = 0;
            draw();
          }
          her.at.alpha = 1;
        }
        // The new one comes in with a turn.
        wanted = 0;
        go();
      });
    });
  }

  // One turn when the tile comes into view, so a visitor sees that she turns.
  const seen = new IntersectionObserver(([entry]) => {
    if (entry.intersectionRatio < 0.7) return;
    seen.disconnect();
    wanted = angle + TAU;
    go();
  }, { threshold: 0.7 });
  seen.observe(stage);
}
