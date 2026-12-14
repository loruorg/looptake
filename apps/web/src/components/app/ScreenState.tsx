/**
 * The four states every application screen renders: loading, empty, error and content.
 *
 * Errors carry the API's own sentence through `apiErrorMessage`. Loading is the shape of the
 * answer, not a spinner, so nothing moves when data lands.
 */
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { apiErrorMessage, isRetryable } from '../../lib/api';
import type { Mood } from '../../lib/blob';
import Mascot from './Mascot';
import type { EmptyMedia } from '../../data/toolMedia';
import { reducedMotion } from './media';

/**
 * A sentence that is announced rather than merely present: the region is committed empty and the
 * text arrives on the next tick, so screen readers hear it.
 */
function Announced({ children }: { readonly children: string }) {
  const [spoken, setSpoken] = useState('');

  useEffect(() => {
    const timer = setTimeout(() => setSpoken(children), 0);
    return () => clearTimeout(timer);
  }, [children]);

  return (
    <span className="lt-sr-only" role="status">
      {spoken}
    </span>
  );
}

/**
 * The loop, as a progress mark for longer waits (re-reading a website, contacting ViceVox).
 *
 * Animated by `.lt-loop-path` in `global.css` with `--lt-loop-cycle`. Radius 42 gives a
 * circumference of 264 against the keyframes' 268, so the dash completes one lap per cycle.
 */
export function LoopMark() {
  return (
    <svg className="lt-loop-mark" viewBox="0 0 96 96" aria-hidden="true" focusable="false">
      <circle className="lt-loop-track" cx="48" cy="48" r="42" />
      <circle className="lt-loop-run lt-loop-path" cx="48" cy="48" r="42" />
    </svg>
  );
}

/**
 * Work in flight, with the loop beside it. The visible words are `aria-hidden`; `Announced`
 * speaks them once.
 */
export function Working({ label }: { readonly label: string }) {
  return (
    <p className="lt-working">
      <LoopMark />
      <span aria-hidden="true">{label}</span>
      <Announced>{label}</Announced>
    </p>
  );
}

interface LoadingProps {
  /** What is being fetched. Announced, never only drawn. */
  readonly label: string;
  /** How many placeholder rows to draw. Match the usual answer, not the maximum. */
  readonly rows?: number;
  /** Height of each placeholder row, as a CSS length. */
  readonly height?: string;
}

/**
 * The skeleton, with a hidden sentence through `Announced`. The blocks are `aria-hidden`.
 */
export function Loading({ label, rows = 3, height = '3.5rem' }: LoadingProps) {
  return (
    <div>
      <Announced>{label}</Announced>
      <div className="lt-skel-rows" aria-hidden="true">
        {Array.from({ length: rows }, (_, index) => (
          <div key={index} className="lt-skel" style={{ height }} />
        ))}
      </div>
    </div>
  );
}

interface FailedProps {
  readonly error: unknown;
  /** Rendered as a button when the failure is one a person can retry. */
  readonly onRetry?: () => void;
  /** What failed, in the product's words. "Analytics could not load." */
  readonly title?: string;
  /** Replaces the shared sentence, for a screen whose failures read differently. */
  readonly message?: string;
}

/**
 * The error state: `role="alert"` and focusable. Retry appears only for failures a retry can fix.
 */
export function Failed({ error, onRetry, title = 'That did not load.', message }: FailedProps) {
  return (
    <div className="lt-error" role="alert" tabIndex={-1}>
      <p className="lt-error-title">{title}</p>
      <p>{message ?? apiErrorMessage(error)}</p>
      {onRetry && isRetryable(error) && (
        <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onRetry}>
          Try again
        </button>
      )}
    </div>
  );
}

interface EmptyProps {
  /** The heading level to render. A section inside a screen is an h3, a whole screen an h2. */
  readonly as?: 'h2' | 'h3';
  readonly title: string;
  /** What to do next. Not a consolation: an instruction. */
  readonly children: ReactNode;
  readonly action?: ReactNode;
  /** Shows the mascot in this mood above the title. */
  readonly mascot?: Mood;
  /** Up to three clips or stills fanned above the title: what this screen fills with. */
  readonly media?: readonly EmptyMedia[];
}

/** The middle card plays its loop while on screen; the side cards and reduced motion show posters. */
function Fan({ media }: { readonly media: readonly EmptyMedia[] }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const video = ref.current;
    if (!video || reducedMotion()) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) void video.play().catch(() => {});
      else video.pause();
    });
    observer.observe(video);
    return () => observer.disconnect();
  }, []);
  const cards = media.slice(0, 3);
  const middle = Math.floor(cards.length / 2);
  return (
    <div className="lt-state-fan" data-count={cards.length} aria-hidden="true">
      {cards.map((item, index) => (
        <figure key={item.poster} className="lt-state-card" data-tone={item.tone} style={{ '--i': index - middle } as React.CSSProperties}>
          {index === middle && item.preview ? (
            <video ref={ref} src={item.preview} poster={item.poster} muted loop playsInline preload="none" />
          ) : (
            <img src={item.poster} alt="" loading="lazy" decoding="async" />
          )}
          {item.label && <figcaption className="lt-chip-light">{item.label}</figcaption>}
        </figure>
      ))}
    </div>
  );
}

/**
 * The empty state, written for a first run, always saying what to do next.
 */
export function Empty({ as = 'h3', title, children, action, mascot, media }: EmptyProps) {
  const Heading = as;
  return (
    <div className="lt-state" data-media={media && media.length > 0 ? 'true' : undefined}>
      {media && media.length > 0 ? <Fan media={media} /> : mascot && <Mascot mood={mascot} size={72} />}
      <Heading>{title}</Heading>
      <p>{children}</p>
      {action}
    </div>
  );
}
