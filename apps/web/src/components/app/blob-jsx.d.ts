/** JSX types for `<lt-blob>`, the mascot element from `lib/blob.ts`. */
import type { DetailedHTMLProps, HTMLAttributes } from 'react';
import type { LoopBlob, Mood, Reaction } from '../../lib/blob';

declare module 'react' {
  namespace JSX {
    interface IntrinsicElements {
      'lt-blob': DetailedHTMLProps<HTMLAttributes<LoopBlob>, LoopBlob> & {
        mood?: Mood;
        size?: number | string;
        color?: string;
        party?: boolean;
        still?: boolean;
        track?: boolean;
        reaction?: Reaction;
      };
    }
  }
}
