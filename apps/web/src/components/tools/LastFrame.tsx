/**
 * The last frame extractor: opens a video in the tab, stops on its last frame and saves the frame
 * on screen as a full-size PNG. The file is read through an object URL and never leaves the tab.
 */
import { useEffect, useRef, useState } from 'react';
import { frameName, lastFrameTime, stepTime } from '../../lib/tools/frames';
import { saveBlob } from '../app/download';
import FileDrop from './FileDrop';

/** One frame at 25 frames a second. Browsers do not say the frame rate of a file. */
const STEP = 0.04;

interface Opened {
  readonly name: string;
  readonly url: string;
}

const UNREADABLE = 'This browser cannot read that video. Try an MP4 with H.264 video.';

export default function LastFrame() {
  const video = useRef<HTMLVideoElement>(null);
  const [opened, setOpened] = useState<Opened | null>(null);
  const [size, setSize] = useState<{ readonly width: number; readonly height: number; readonly duration: number } | null>(null);
  const [time, setTime] = useState(0);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!opened) return;
    return () => URL.revokeObjectURL(opened.url);
  }, [opened]);

  function open(file: File) {
    setSize(null);
    setReady(false);
    setError(null);
    setOpened({ name: file.name, url: URL.createObjectURL(file) });
  }

  function go(to: number) {
    if (!video.current) return;
    setReady(false);
    setTime(to);
    video.current.currentTime = to;
  }

  function measure() {
    const element = video.current;
    if (!element) return;
    if (!element.videoWidth || !Number.isFinite(element.duration)) {
      setError(UNREADABLE);
      setOpened(null);
      return;
    }
    setSize({ width: element.videoWidth, height: element.videoHeight, duration: element.duration });
    go(lastFrameTime(element.duration));
  }

  function save() {
    const element = video.current;
    if (!element || !size || !opened) return;
    const canvas = document.createElement('canvas');
    canvas.width = size.width;
    canvas.height = size.height;
    canvas.getContext('2d')?.drawImage(element, 0, 0);
    canvas.toBlob((blob) => {
      if (blob) saveBlob(blob, frameName(opened.name, time, size.duration));
      else setError('The frame could not be saved. The video may be too large for this browser.');
    }, 'image/png');
  }

  const drop = (
    <FileDrop
      accept="video/*"
      title={opened ? 'Open another video' : 'Drop a video, or choose one'}
      hint="MP4, MOV or WebM. It stays in this tab."
      onFile={open}
    />
  );

  return (
    <div className="lt-tool" data-empty={opened ? undefined : ''}>
      {opened && (
        <div className="lt-tool-frame">
          <video
            ref={video}
            key={opened.url}
            src={opened.url}
            muted
            playsInline
            preload="auto"
            aria-label={`The frame at ${time.toFixed(2)} seconds of ${opened.name}`}
            onLoadedMetadata={measure}
            onSeeked={() => setReady(true)}
            onError={() => {
              setError(UNREADABLE);
              setOpened(null);
            }}
          />
        </div>
      )}
      <div className="lt-tool-in">
        {opened && size && (
          <>
            <div className="lt-field">
              <label htmlFor="lt-frame-time">
                Frame at {time.toFixed(2)} s of {size.duration.toFixed(2)} s
              </label>
              <input
                id="lt-frame-time"
                className="lt-tool-range"
                type="range"
                min={0}
                max={lastFrameTime(size.duration)}
                step={0.01}
                value={time}
                onChange={(event) => go(Number(event.target.value))}
              />
            </div>
            <div className="lt-actions">
              <button type="button" className="lt-btn lt-btn-quiet" onClick={() => go(0)}>
                First
              </button>
              <button type="button" className="lt-btn lt-btn-quiet" onClick={() => go(stepTime(time, -STEP, size.duration))}>
                Back
              </button>
              <button type="button" className="lt-btn lt-btn-quiet" onClick={() => go(stepTime(time, STEP, size.duration))}>
                Forward
              </button>
              <button type="button" className="lt-btn lt-btn-quiet" onClick={() => go(lastFrameTime(size.duration))}>
                Last
              </button>
            </div>
            <div className="lt-actions">
              <button type="button" className="lt-btn lt-btn-primary lt-btn-xl" disabled={!ready} onClick={save}>
                Save this frame
              </button>
              <span className="lt-dim">
                PNG, {size.width} by {size.height}
              </span>
            </div>
          </>
        )}
        {error && (
          <p className="lt-tool-error" role="alert">
            {error}
          </p>
        )}
        {drop}
      </div>
    </div>
  );
}
