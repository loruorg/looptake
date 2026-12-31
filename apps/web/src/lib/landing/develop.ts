/**
 * Pictures of clips come up like a print that develops: the tile shows the colours of the picture, and the
 * picture comes out of them when it is there. One that is there already when the page starts does not move.
 */
export function startDevelop(): void {
  for (const image of document.querySelectorAll<HTMLImageElement>('.lt-tile > img, [data-card] img')) {
    if (image.complete) continue;
    image.dataset.wait = '';
    const show = () => delete image.dataset.wait;
    image.addEventListener('load', () => void image.decode().then(show, show), { once: true });
    image.addEventListener('error', show, { once: true });
  }
}
