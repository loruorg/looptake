/**
 * Parts the clip tools share: the source clip with its preview and length, and a picture field
 * that also offers the saved references. Both take an upload or a pasted link. The page shows media from this site and the CDN only, so
 * any other link gets a plain frame and the length is typed by hand.
 */
import { useEffect, useState } from 'react';
import type { CSSProperties, ReactNode } from 'react';
import type { Reference } from '../../../lib/lab';
import { clipLength } from '../../../lib/lab';
import { SecondsField, UrlField } from './EditPanel';
import { displayable, isHttpsUrl, prefersReducedMotion } from './shared';

/** The source clip fields every tool shares, as `EditFields` keeps them. */
export interface SourceFields {
  readonly url: string;
  /** Whole seconds, as typed. */
  readonly seconds: string;
}

/** Whether the page may play or show this link inline. */
export function shows(url: string): boolean {
  return isHttpsUrl(url) && displayable(url.trim());
}

/**
 * The clip a tool works on: its link and length, then a preview that fills in the length once the
 * clip loads, with the tool's own controls (`side`) beside it. `overlay` is drawn over the frame
 * (the caption preview) with the playhead in seconds, or null when no clip plays.
 */
export function SourceClip({
  id,
  source,
  max,
  onSource,
  overlay,
  hint,
  side,
  workspaceId,
  priced = true,
}: {
  readonly id: string;
  readonly source: SourceFields;
  readonly max: number;
  /** Whether the length sets the price. A clip tool costs nothing at any length. */
  readonly priced?: boolean;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly overlay?: (time: number | null) => ReactNode;
  readonly hint: string;
  readonly side: ReactNode;
  readonly workspaceId: string | null;
}) {
  const url = source.url.trim();
  const [ratio, setRatio] = useState<{ width: number; height: number } | null>(null);
  const [time, setTime] = useState<number | null>(null);
  const live = shows(url);

  useEffect(() => {
    setRatio(null);
    setTime(null);
  }, [url]);

  return (
    <div className="lt-tool-source">
      <div className="lt-tool-source-fields">
        <UrlField
          id={`${id}-source`}
          label="Source clip"
          hint={hint}
          value={source.url}
          onChange={(sourceUrl) => onSource({ sourceUrl })}
          upload={{ accept: ['video'], workspaceId, onSeconds: (seconds) => onSource({ seconds: String(seconds) }) }}
        />
        <SecondsField
          id={`${id}-seconds`}
          label="Clip length"
          hint={live ? `Read from the clip. 1 to ${max} seconds.` : `Seconds, 1 to ${max}.${priced ? ' The price follows it.' : ''}`}
          value={source.seconds}
          onChange={(seconds) => onSource({ seconds })}
        />
      </div>
      <div className="lt-tool-split">
        <div
          className="lt-tool-frame"
          data-empty={!live}
          style={
            ratio
              ? ({ '--lt-tool-ratio': `${ratio.width} / ${ratio.height}`, '--lt-tool-ratio-n': ratio.width / ratio.height } as CSSProperties)
              : undefined
          }
        >
          {live ? (
            <video
              key={url}
              className="lt-tool-frame-media"
              src={`${url}#t=0.1`}
              muted
              loop
              playsInline
              autoPlay={!prefersReducedMotion()}
              preload="metadata"
              aria-label="The source clip"
              onTimeUpdate={(event) => setTime(event.currentTarget.currentTime)}
              onLoadedMetadata={(event) => {
                const video = event.currentTarget;
                if (video.videoWidth > 0 && video.videoHeight > 0) setRatio({ width: video.videoWidth, height: video.videoHeight });
                const seconds = clipLength(video.duration, null);
                if (seconds !== null) onSource({ seconds: String(seconds) });
              }}
            />
          ) : (
            <span className="lt-tool-frame-note">
              {url === '' ? 'The clip plays here.' : 'Clips from cdn.looptake.com play here. This one runs all the same.'}
            </span>
          )}
          {overlay?.(live ? time : null)}
        </div>
        <div className="lt-tool-controls">{side}</div>
      </div>
    </div>
  );
}

/** A picture: its link, a thumbnail, and the saved references to pick from in one press. */
export function PictureField({
  id,
  label,
  hint,
  value,
  onChange,
  picks,
  optional = false,
  workspaceId,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly value: string;
  readonly onChange: (next: string) => void;
  readonly picks: readonly Reference[];
  readonly optional?: boolean;
  readonly workspaceId: string | null;
}) {
  const shown = shows(value);
  const usable = picks.filter((pick) => pick.imageUrl !== null && shows(pick.imageUrl));
  return (
    <div className="lt-tool-picture lt-lab-wide">
      <span className="lt-tool-thumb" data-empty={!shown} aria-hidden="true">
        {shown && <img src={value.trim()} alt="" width={96} height={96} loading="lazy" />}
      </span>
      <div className="lt-tool-picture-body">
        <UrlField
          id={id}
          label={optional ? `${label} (optional)` : label}
          hint={hint}
          value={value}
          onChange={onChange}
          upload={{ accept: ['image'], workspaceId }}
        />
        {usable.length > 0 && (
          <div className="lt-tool-picks" role="group" aria-label={`${label} from Cast & Sets`}>
            {usable.slice(0, 8).map((pick) => {
              const on = pick.imageUrl === value.trim();
              return (
                <button
                  key={pick.id}
                  type="button"
                  className="lt-tool-pick"
                  aria-pressed={on}
                  title={pick.label}
                  onClick={() => onChange(on ? '' : (pick.imageUrl ?? ''))}
                >
                  <img src={pick.imageUrl ?? ''} alt="" width={40} height={40} loading="lazy" />
                  <span className="lt-sr-only">{pick.label}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

/**
 * The index of the word a timed preview is on, stepping every `stepMs` through `count` words and
 * holding the whole line for two steps. -1 under reduced motion: the line shows still.
 */
export function useWordTick(count: number, stepMs = 420): number {
  const [tick, setTick] = useState(0);
  const [still, setStill] = useState(false);
  useEffect(() => {
    const reduced = prefersReducedMotion();
    setStill(reduced);
    if (reduced || count <= 0) return;
    const timer = window.setInterval(() => setTick((value) => (value + 1) % (count + 2)), stepMs);
    return () => window.clearInterval(timer);
  }, [count, stepMs]);
  return still ? -1 : Math.min(tick, count);
}
