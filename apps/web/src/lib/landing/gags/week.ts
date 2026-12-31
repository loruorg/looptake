/**
 * Gemini and Grok live on the week. Now and then they move a post to another day: the post comes up out of its
 * column, they lift it, carry it along the row and drop it on its new day, and the posts between make room.
 */
import { along, takeOf } from '../../cast/actor';
import { FPS } from '../../cast/takes.gen';
import { duet, marks, nowAndThen, scene, type Pair } from '../../cast/scene';
import { followPointer, Resident } from '../../cast/resident';
import { dip, host, shared } from './stage';

const TAKE = 'gemini-grok-carry';
/** When they have put the card down, in seconds of the take. */
const DOWN = 5.55;
const SPRING = 'cubic-bezier(0.3, 1.3, 0.5, 1)';

export function week(root: HTMLElement): void {
  const days = [...root.querySelectorAll<HTMLElement>('li')].filter((day) => day.offsetWidth > 0);
  const posts = () => days.map((day) => day.querySelector<HTMLElement>('[data-post]')!);
  const [left, right] = (['gemini', 'grok'] as const).map(
    (who, i) => new Resident(host(root, who), { who, edges: posts, home: () => ({ on: posts()[i ? days.length - 1 : 0], share: 0.5 }) }),
  );
  const pair: Pair = [left, right];
  followPointer(root, posts, pair);

  const carry = () =>
    scene(root, pair, async (cut) => {
      const both = shared(root, left.actor);
      const base = root.getBoundingClientRect();
      const middle = (day: HTMLElement) => day.getBoundingClientRect().left - base.left + day.offsetWidth / 2;
      const unit = both.unitOf(TAKE);
      const take = takeOf(TAKE);
      const { path = [0], card = [] } = take;
      const way = along(path, Infinity) * unit;
      const column = middle(days[1]) - middle(days[0]);
      const steps = Math.max(1, Math.round(way / column));
      const stretch = (steps * column) / way;
      // The post stands a little beside the middle of the two.
      const beside = ((card[0][0] + card[0][2]) / 2) * unit;
      const from = days.findIndex((day, i) => {
        if (i + steps >= days.length) return false;
        const x = middle(day) - beside;
        const [first] = marks({ take: TAKE, both, pair, x });
        const last = marks({ take: TAKE, both, pair, x: x + (stretch - 1) * way }, 'ends')[1];
        return first > left.actor.size * 0.3 && last < root.clientWidth - right.actor.size * 0.25 && (Math.random() < 0.5 || i + steps + 1 >= days.length - 1);
      });
      if (from < 0 || stretch < 0.72 || stretch > 1.35) return;
      const post = posts()[from];
      const picture = post.querySelector('img')!;
      const copy = document.createElement('span');
      copy.className = 'lt-week-carried';
      copy.append(picture.cloneNode());
      if (left.x > right.x) await Promise.all([left.jump(cut, right.at), right.jump(cut, left.at)]);

      /** Where the take has the card, on the page. */
      const cardAt = (time: number, x: number, y: number) => {
        const at = (side: number) => along(card.map((box) => box[side]), (time * FPS) / 2) * unit;
        const moved = along(path, time * FPS) * unit;
        return { left: x + at(0) + moved * (stretch - 1), top: y + at(1), width: at(2) - at(0), height: at(3) - at(1) };
      };
      const put = (box: { left: number; top: number; width: number; height: number }) => {
        copy.style.width = `${box.width}px`;
        copy.style.height = `${box.height}px`;
        copy.style.transform = `translate(${box.left}px, ${box.top}px)`;
      };
      const x = middle(days[from]) - beside;
      let moved = false;
      try {
        // They come first. Then the post comes up between them.
        await Promise.all(pair.map((one, i) => one.go(cut, one.spotAt(marks({ take: TAKE, both, pair, x })[i]), 1.2)));
        const box = post.getBoundingClientRect();
        const start = { left: box.left - base.left, top: box.top - root.getBoundingClientRect().top, width: box.width, height: box.height };
        const goal = cardAt(0, x, left.place().y);
        root.append(copy);
        post.style.visibility = 'hidden';
        days[from].dataset.open = '';
        await cut.run(420, (t) => put({
          left: start.left + (goal.left - start.left) * t,
          top: start.top + (goal.top - start.top) * t - Math.sin(Math.min(1, t) * Math.PI) * 18,
          width: start.width + (goal.width - start.width) * t,
          height: start.height + (goal.height - start.height) * t,
        }), (t) => 1 - (1 - t) ** 3);
        dip(posts()[from], 8);
        await duet(cut, {
          take: TAKE,
          pair,
          both,
          x,
          stretch,
          each: (time, { y }) => {
            if (moved) return;
            put(cardAt(time, x, y));
            if (time < DOWN) return;
            moved = true;
            drop(copy, post, from, from + steps);
          },
        });
      } finally {
        delete days[from].dataset.open;
        if (!moved) {
          copy.remove();
          post.style.removeProperty('visibility');
        }
        both.remove();
        both.host.remove();
      }
    });

  /** The post falls into its new day, and the ones between move up. */
  const drop = (copy: HTMLElement, post: HTMLElement, from: number, to: number) => {
    const all = posts();
    const before = new Map(all.map((one) => [one, one.getBoundingClientRect().left]));
    const start = copy.getBoundingClientRect();
    all.splice(from, 1);
    all.splice(to, 0, post);
    days.forEach((day, i) => day.prepend(all[i]));
    for (const one of all) {
      const by = (before.get(one) ?? 0) - one.getBoundingClientRect().left;
      if (one !== post && Math.abs(by) > 1) one.animate([{ transform: `translateX(${by}px)` }, { transform: 'none' }], { duration: 520, easing: SPRING });
    }
    const end = post.getBoundingClientRect();
    post.style.removeProperty('visibility');
    post.animate(
      [
        { transform: `translate(${start.left - end.left}px, ${start.top - end.top}px) scale(${start.width / end.width})`, transformOrigin: '0 0' },
        { transform: 'none', transformOrigin: '0 0' },
      ],
      { duration: 460, easing: SPRING },
    );
    copy.remove();
    delete days[from].dataset.open;
    setTimeout(() => dip(post, 12), 300);
  };
  nowAndThen(root, 4000, 15000, carry);
}
