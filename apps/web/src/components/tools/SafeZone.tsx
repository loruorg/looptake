/**
 * The safe zone checker: a 9:16 frame with what one app covers shaded over it, and a text box to
 * drag. The verdict for all three apps updates as the box moves.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { KeyboardEvent, PointerEvent } from 'react';
import { FRAME, SAFE_ZONES, coveredAreas, insideFrame, isClear, type Rect, type SafeZone } from '../../lib/tools/safeZones';
import { saveBlob } from '../app/download';
import FileDrop from './FileDrop';

interface Props {
  /** The frame shown before the visitor adds one. */
  readonly sample: string;
}

interface Media {
  readonly kind: 'image' | 'video';
  readonly url: string;
}

/** Clear in Reels and Shorts, under the buttons in TikTok. */
const START: Rect = { x: 180, y: 1000, width: 700, height: 200 };
/** One press of an arrow key, in frame pixels. */
const NUDGE = 20;
const ARROWS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowLeft: [-NUDGE, 0],
  ArrowRight: [NUDGE, 0],
  ArrowUp: [0, -NUDGE],
  ArrowDown: [0, NUDGE],
};

const place = ({ x, y, width, height }: Rect) => ({
  left: `${(x / FRAME.width) * 100}%`,
  top: `${(y / FRAME.height) * 100}%`,
  width: `${(width / FRAME.width) * 100}%`,
  height: `${(height / FRAME.height) * 100}%`,
});

/** The covered areas as a see-through 1080 by 1920 PNG, to lay over a cut in an editor. */
function saveOverlay(zone: SafeZone) {
  const canvas = document.createElement('canvas');
  canvas.width = FRAME.width;
  canvas.height = FRAME.height;
  const context = canvas.getContext('2d');
  if (!context) return;
  context.fillStyle = 'rgb(248 113 113 / 0.5)';
  for (const area of coveredAreas(zone)) context.fillRect(area.x, area.y, area.width, area.height);
  canvas.toBlob((blob) => blob && saveBlob(blob, `${zone.id}-safe-zone-1080x1920.png`), 'image/png');
}

export default function SafeZone({ sample }: Props) {
  const id = useId();
  const frame = useRef<HTMLDivElement>(null);
  const grab = useRef<{ readonly x: number; readonly y: number } | null>(null);
  const [zone, setZone] = useState<SafeZone>(SAFE_ZONES[0]);
  const [box, setBox] = useState<Rect>(START);
  const [media, setMedia] = useState<Media>({ kind: 'image', url: sample });
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (media.url.startsWith('blob:')) return () => URL.revokeObjectURL(media.url);
  }, [media]);

  /** A pointer position in frame pixels. */
  function at(event: PointerEvent) {
    const bounds = frame.current!.getBoundingClientRect();
    const scale = FRAME.width / bounds.width;
    return { x: (event.clientX - bounds.left) * scale, y: (event.clientY - bounds.top) * scale };
  }

  function press(event: PointerEvent<HTMLButtonElement>) {
    const point = at(event);
    grab.current = { x: point.x - box.x, y: point.y - box.y };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function drag(event: PointerEvent) {
    if (!grab.current) return;
    const point = at(event);
    setBox(insideFrame({ ...box, x: point.x - grab.current.x, y: point.y - grab.current.y }));
  }

  function nudge(event: KeyboardEvent) {
    const move = ARROWS[event.key];
    if (!move) return;
    event.preventDefault();
    setBox(insideFrame({ ...box, x: box.x + move[0], y: box.y + move[1] }));
  }

  function open(file: File) {
    const kind = file.type.startsWith('image/') ? 'image' : file.type.startsWith('video/') ? 'video' : null;
    setError(kind ? null : 'Add an image or a video.');
    if (kind) setMedia({ kind, url: URL.createObjectURL(file) });
  }

  const resize = (side: 'width' | 'height', value: number) => setBox(insideFrame({ ...box, [side]: value }));

  return (
    <div className="lt-tool" data-tool="zones">
      <div className="lt-zone" ref={frame}>
        {media.kind === 'image' ? (
          <img src={media.url} alt="Your frame" width={FRAME.width} height={FRAME.height} />
        ) : (
          <video src={media.url} autoPlay muted loop playsInline aria-label="Your video" />
        )}
        {coveredAreas(zone).map((area) => (
          <span key={`${area.x}-${area.y}`} className="lt-zone-area" style={place(area)} aria-hidden="true" />
        ))}
        <button
          type="button"
          className="lt-zone-box"
          data-clear={isClear(box, zone) ? '' : undefined}
          style={place(box)}
          aria-describedby={`${id}-keys`}
          onPointerDown={press}
          onPointerMove={drag}
          onPointerUp={() => (grab.current = null)}
          onPointerCancel={() => (grab.current = null)}
          onKeyDown={nudge}
        >
          Your text
        </button>
      </div>

      <div className="lt-tool-in">
        <fieldset className="lt-zone-apps">
          <legend className="lt-sr-only">Show the safe zone of</legend>
          {SAFE_ZONES.map((entry) => {
            const clear = isClear(box, entry);
            return (
              <label key={entry.id}>
                <input
                  className="lt-sr-only"
                  type="radio"
                  name={`${id}-app`}
                  checked={entry.id === zone.id}
                  onChange={() => setZone(entry)}
                />
                <b>{entry.name}</b>
                <span data-clear={clear ? '' : undefined}>{clear ? 'Text is clear' : 'Text is covered'}</span>
              </label>
            );
          })}
        </fieldset>
        <p className="lt-dim" id={`${id}-keys`}>
          Drag the text on the frame, or select it and use the arrow keys.
        </p>
        <div className="lt-tool-pair">
          {(['width', 'height'] as const).map((side) => (
            <div className="lt-field" key={side}>
              <label htmlFor={`${id}-${side}`}>
                Text {side}: {box[side]} px
              </label>
              <input
                id={`${id}-${side}`}
                className="lt-tool-range"
                type="range"
                min={side === 'width' ? 200 : 60}
                max={side === 'width' ? FRAME.width : 960}
                step={10}
                value={box[side]}
                onChange={(event) => resize(side, Number(event.target.value))}
              />
            </div>
          ))}
        </div>
        <FileDrop accept="image/*,video/*" title="Drop your frame or video" hint="It stays in this tab." onFile={open} />
        {error && (
          <p className="lt-tool-error" role="alert">
            {error}
          </p>
        )}
        <div className="lt-actions">
          <button type="button" className="lt-btn lt-btn-primary" onClick={() => saveOverlay(zone)}>
            Save the {zone.name} overlay
          </button>
          <span className="lt-dim">PNG, 1080 by 1920</span>
        </div>
      </div>
    </div>
  );
}
