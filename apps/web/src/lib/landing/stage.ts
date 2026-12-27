/**
 * The episode in the hero: as it plays, the storyboard marks the shot on screen and the light
 * behind it takes that shot's colours. A tap on a still plays the episode from that shot.
 */

export function startStage(): void {
  for (const stage of document.querySelectorAll<HTMLElement>('[data-stage]')) {
    const video = stage.querySelector('video');
    const shots = [...stage.querySelectorAll<HTMLButtonElement>('[data-at]')];
    if (!video || !shots.length) continue;
    // The 360p preview is enough for a phone and a third of the size.
    if (stage.dataset.phoneSrc && matchMedia('(max-width: 40rem)').matches) video.dataset.src = stage.dataset.phoneSrc;
    const starts = shots.map((shot) => Number(shot.dataset.at));

    const mark = (index: number) => {
      if (stage.dataset.shot === String(index)) return;
      stage.dataset.shot = String(index);
      const { lightA, lightB } = shots[index].dataset;
      if (lightA && lightB) {
        stage.style.setProperty('--lt-light-a', lightA);
        stage.style.setProperty('--lt-light-b', lightB);
      }
      shots.forEach((shot, i) => shot.setAttribute('aria-pressed', String(i === index)));
    };

    video.addEventListener('timeupdate', () => mark(shotAt(starts, video.currentTime)));
    shots.forEach((shot, index) =>
      shot.addEventListener('click', () => {
        if (!video.getAttribute('src') && video.dataset.src) video.src = video.dataset.src;
        const seek = () => (video.currentTime = starts[index]);
        if (video.readyState >= HTMLMediaElement.HAVE_METADATA) seek();
        else video.addEventListener('loadedmetadata', seek, { once: true });
        mark(index);
        video.play().catch(() => {});
      }),
    );
  }
}

/** The shot on screen at `time`: the last one that has started. */
export function shotAt(starts: readonly number[], time: number): number {
  let index = 0;
  while (index + 1 < starts.length && starts[index + 1] <= time) index += 1;
  return index;
}
