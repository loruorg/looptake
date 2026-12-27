/** The last frame extractor: where the frames of a clip are, and what a saved one is called. */

/**
 * The time to seek to for the last frame. A seek to the exact end shows nothing in some browsers,
 * so it stops 10 ms short, which is inside the last frame up to 100 frames a second.
 */
export function lastFrameTime(duration: number): number {
  return Math.max(0, duration - 0.01);
}

/** `time` moved by `step` seconds, kept between the first and the last frame. */
export function stepTime(time: number, step: number, duration: number): number {
  return Math.min(Math.max(0, time + step), lastFrameTime(duration));
}

/** "clip-last-frame.png" for the last frame, "clip-2.50s.png" for another. */
export function frameName(file: string, time: number, duration: number): string {
  const base = file.replace(/\.[^.]+$/, '') || 'clip';
  return time >= lastFrameTime(duration) ? `${base}-last-frame.png` : `${base}-${time.toFixed(2)}s.png`;
}
