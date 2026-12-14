/**
 * Loopy, the mascot, for React islands. Decorative only. See `lib/blob.ts` for the behaviour.
 *
 *   <Mascot mood="happy" />
 *   <Mascot party size={32} />                      rainbow party mode
 *   <Mascot reaction={done ? 'party' : undefined} /> plays once each time `reaction` changes
 *
 * To replay the same reaction, take a ref and call `ref.current?.react('hop')`. Reactions: hop,
 * spin, flip, wave, melt, peek, wow, party.
 */
import type { Ref } from 'react';
import '../../lib/blob';
import type { LoopBlob, Mood, Reaction } from '../../lib/blob';

interface Props {
  readonly mood?: Mood;
  readonly size?: number;
  /** Rainbow party mode on top of the mood. */
  readonly party?: boolean;
  /** Eyes follow the pointer. */
  readonly track?: boolean;
  /** A static pose. */
  readonly still?: boolean;
  readonly reaction?: Reaction;
  readonly className?: string;
  readonly ref?: Ref<LoopBlob>;
}

export default function Mascot({ mood = 'idle', size = 96, party, track, still, reaction, className, ref }: Props) {
  return (
    <lt-blob
      ref={ref}
      className={className ? `lt-mascot ${className}` : 'lt-mascot'}
      mood={mood}
      size={size}
      party={party}
      track={track}
      still={still}
      reaction={reaction}
      aria-hidden="true"
      style={{ width: `${size}px`, height: `${size}px` }}
    />
  );
}
