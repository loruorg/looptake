/**
 * Lip re-sync: a clip gets new audio. One frame of the clip is animated to that audio by the
 * lip-sync model: the head and face move, the hands and a product in them can move and lose
 * detail, and the clothes and background come from that frame. The frame is the best one
 * Looptake finds, or the time set here. The audio is a file, a speech take or a script that a
 * speech model voices first.
 */
import { useEffect, useId, useRef, useState } from 'react';
import { formatTime } from '../../../lib/lab';
import type { ResyncFields, SpeechTake } from '../../../lib/lips';
import { MAX_LIPS_SECONDS, audioLength } from '../../../lib/lips';
import SpokenAudio from './SpokenAudio';
import type { SourceFields } from './ToolParts';
import { SourceClip, shows } from './ToolParts';
import { wholeSeconds } from './shared';

/** The range steps in twentieths of a second: finer than any frame a viewer picks by hand. */
const SCRUB_STEP = 0.05;

function FramePicker({
  id,
  url,
  length,
  fields,
  onFields,
}: {
  readonly id: string;
  readonly url: string;
  /** The clip length as typed, in whole seconds, or null. */
  readonly length: number | null;
  readonly fields: ResyncFields;
  readonly onFields: (patch: Partial<ResyncFields>) => void;
}) {
  const live = shows(url);
  const still = useRef<HTMLVideoElement>(null);
  const [duration, setDuration] = useState<number | null>(null);
  const end = Math.max(0, (duration ?? length ?? 0) - SCRUB_STEP);
  const at = Math.min(fields.frameSeconds, end);
  const timed = fields.frame === 'time';

  useEffect(() => setDuration(null), [url]);

  // The still follows the range: a paused clip shows the frame at its current time.
  useEffect(() => {
    const video = still.current;
    if (timed && video && video.readyState >= 1 && Math.abs(video.currentTime - at) > 0.01) video.currentTime = at;
  }, [timed, at]);

  return (
    <fieldset className="lt-field lt-lab-wide lt-lips-frame">
      <legend>Frame to animate</legend>
      <div className="lt-lab-chips">
        <label className="lt-lab-chip" data-on={!timed}>
          <input type="radio" name={`${id}-frame`} checked={!timed} onChange={() => onFields({ frame: 'best' })} />
          Pick the best frame
        </label>
        <label className="lt-lab-chip" data-on={timed}>
          <input type="radio" name={`${id}-frame`} checked={timed} onChange={() => onFields({ frame: 'time' })} />
          Set a time
        </label>
      </div>
      <p className="lt-field-hint lt-faint">
        {timed
          ? 'Scrub to a frame with the face in view, front on, mouth closed.'
          : 'Looptake picks the sharpest frame where the face is largest and nearest the centre. Finding it is free.'}
      </p>
      {timed && (
        <div className="lt-lips-scrub">
          {live && (
            <video
              key={url}
              ref={still}
              className="lt-lips-still"
              src={url.trim()}
              muted
              playsInline
              preload="auto"
              aria-label={`The frame at ${formatTime(at)}`}
              onLoadedMetadata={(event) => {
                const video = event.currentTarget;
                if (Number.isFinite(video.duration) && video.duration > 0) setDuration(video.duration);
                video.currentTime = at;
              }}
            />
          )}
          <div className="lt-lips-range">
            <input
              id={`${id}-time`}
              type="range"
              min={0}
              max={end}
              step={SCRUB_STEP}
              value={at}
              disabled={end <= 0}
              aria-label="Frame time"
              aria-valuetext={formatTime(at)}
              onChange={(event) => onFields({ frameSeconds: Number(event.target.value) })}
            />
            <output htmlFor={`${id}-time`} className="lt-num">
              {formatTime(at)}
            </output>
          </div>
        </div>
      )}
    </fieldset>
  );
}

interface Props {
  readonly source: SourceFields;
  readonly onSource: (patch: { sourceUrl?: string; seconds?: string }) => void;
  readonly fields: ResyncFields;
  readonly onFields: (patch: Partial<ResyncFields>) => void;
  /** Speech takes the Lab shows, offered as the new audio. */
  readonly takes: readonly SpeechTake[];
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function ResyncPanel({ source, onSource, fields, onFields, takes, workspaceId }: Props) {
  const ids = useId();
  const heard = audioLength(fields.audio);

  return (
    <div className="lt-tool" data-tool="resync">
      <ol className="lt-tool-steps" aria-label="How Lip re-sync works">
        <li>
          <span className="lt-tool-step-n">1</span> Add a clip with one face in view.
        </li>
        <li>
          <span className="lt-tool-step-n">2</span> Add the new audio: a file, a speech take or a script.
        </li>
        <li>
          <span className="lt-tool-step-n">3</span> Run animates one frame of the clip to that audio.
        </li>
      </ol>

      <p className="lt-lips-limit">
        The result is re-animated from one frame of the clip. The head and face move with the speech, and the
        hands can move too. A product in the hand can move and lose detail. The clothes and the background come
        from that frame. The clip’s own motion is not kept, and the new clip is as long as the new audio.
      </p>

      <SourceClip
        id={ids}
        source={source}
        workspaceId={workspaceId}
        max={MAX_LIPS_SECONDS}
        onSource={onSource}
        hint={`An MP4, MOV or WebM up to ${MAX_LIPS_SECONDS} seconds, with one face in view.`}
        side={
          <>
            <FramePicker
              id={`${ids}-frame`}
              url={source.url}
              length={wholeSeconds(source.seconds, MAX_LIPS_SECONDS)}
              fields={fields}
              onFields={onFields}
            />
            <SpokenAudio
              id={`${ids}-audio`}
              legend="New audio"
              audio={fields.audio}
              onAudio={(audio) => onFields({ audio })}
              takes={takes}
              workspaceId={workspaceId}
            />
            {heard !== null && (
              <p className="lt-field-hint lt-faint lt-lab-wide">
                Priced on <span className="lt-num">{heard}</span> s of new audio.
              </p>
            )}
          </>
        }
      />
    </div>
  );
}
