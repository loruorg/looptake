/**
 * A wait of a minute or more: one of the cast runs on the spot, and the floor goes by as fast as she runs.
 * Loopy's mark stays under reduced motion, and until her drawings are there.
 */
import { useEffect, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import type { CastId } from '../../data/episodes';
import { reducedMotion } from './media';
import { LoopMark } from './ScreenState';

const CAST: readonly CastId[] = ['gemini', 'grok', 'claude', 'deepseek', 'gpt'];

/** The same job always has the same runner. */
const runnerOf = (seed: string): CastId => CAST[[...seed].reduce((sum, letter) => sum + letter.charCodeAt(0), 0) % CAST.length];

export default function Runner({ seed }: { readonly seed: string }) {
  const host = useRef<HTMLSpanElement>(null);
  const [pace, setPace] = useState<number | null>(null);
  const who = runnerOf(seed);

  useEffect(() => {
    if (reducedMotion() || !host.current) return;
    const place = host.current;
    let gone = false;
    let leave = () => {};
    void Promise.all([import('../../lib/cast/actor'), import('../../lib/cast/moves')]).then(async ([{ Actor, lengthOf, takeOf }, { moveOf }]) => {
      if (gone) return;
      const her = new Actor(place);
      leave = () => her.remove();
      const take = moveOf(who, 'trot');
      if (!(await her.start(take))) return leave();
      if (!gone) setPace(((takeOf(take).path?.at(-1) ?? 0) * her.unit) / lengthOf(take));
    });
    return () => {
      gone = true;
      leave();
    };
  }, [who]);

  return (
    <span className="lt-runner" data-live={pace === null ? undefined : ''} style={pace === null ? undefined : ({ '--pace': `${Math.round(pace)}px` } as CSSProperties)}>
      {pace === null && <LoopMark />}
      <span ref={host} className="lt-chibi" aria-hidden="true" />
      <span className="lt-runner-floor" aria-hidden="true" />
    </span>
  );
}
