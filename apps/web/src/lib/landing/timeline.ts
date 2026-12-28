/**
 * The episode on its timeline: the playhead follows the video, the scene and the line on air are
 * marked, and a tap on a scene plays the episode from there.
 */

/** The item on air at `time`: the last one that has started, or -1 before the first. */
export function onAir(starts: readonly number[], time: number): number {
  let index = -1;
  while (index + 1 < starts.length && starts[index + 1] <= time) index += 1;
  return index;
}

export function startTimeline(): void {
  const root = document.querySelector<HTMLElement>('[data-timeline]');
  const video = root?.querySelector('video');
  if (!root || !video) return;
  const seconds = Number(root.dataset.seconds);
  const scenes = [...root.querySelectorAll<HTMLButtonElement>('[data-scene]')];
  const lines = [...root.querySelectorAll<HTMLElement>('[data-line]')];
  const starts = scenes.map((scene) => Number(scene.dataset.scene));

  const show = (time: number) => {
    root.style.setProperty('--at', String(Math.min(time / seconds, 1)));
    const scene = onAir(starts, time);
    scenes.forEach((el, i) => el.setAttribute('aria-pressed', String(i === scene)));
    for (const line of lines) line.toggleAttribute('data-on', time >= Number(line.dataset.line) && time < Number(line.dataset.to));
  };

  let frame = 0;
  const follow = () => {
    show(video.currentTime);
    if (!video.paused) frame = requestAnimationFrame(follow);
  };
  video.addEventListener('playing', () => {
    cancelAnimationFrame(frame);
    follow();
  });
  video.addEventListener('seeked', () => show(video.currentTime));

  scenes.forEach((scene, index) =>
    scene.addEventListener('click', () => {
      if (!video.getAttribute('src') && video.dataset.src) video.src = video.dataset.src;
      const seek = () => (video.currentTime = starts[index] + 0.05);
      if (video.readyState >= HTMLMediaElement.HAVE_METADATA) seek();
      else video.addEventListener('loadedmetadata', seek, { once: true });
      video.play().catch(() => {});
    }),
  );
}
